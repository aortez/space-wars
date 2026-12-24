//! A quasi-static beam calculation on the current body-local grid.
use super::*;
use engine_terrain::CellCoord;
use std::collections::{BTreeMap, BTreeSet};
use stress::{COMPRESSION, TENSION};
mod frame;
pub(super) use frame::{Reference, Tangent};

#[derive(Clone, Copy)]
pub(super) struct Force {
    pub(super) x: f32,
    pub(super) mass: f32,
}

#[derive(Default)]
pub(super) struct Sample {
    pub(super) ratio: f32,
    pub(super) moment: f32,
    pub(super) center: Vec2,
    pub(super) at: Option<CellCoord>,
    pub(super) left: Vec2,
    pub(super) right: Vec2,
    pub(super) borne: f32,
}

// Equal stiffness at the contacts gives a linear distribution of
// reactions. Balance total weight and its first moment about the mean
// contact position. A bearing can push but cannot pull. Discard a
// lifting end and solve again. A single point cannot span a gap.
pub(super) fn reactions(sites: &mut Vec<Vec2>, mass: f32, first: f32) -> Option<Vec<Force>> {
    sites.sort_by(|a, b| a.x.total_cmp(&b.x));
    sites.dedup_by(|a, b| (a.x - b.x).abs() < 0.05);
    while sites.len() >= 2 {
        let n = sites.len() as f32;
        let mean = sites.iter().map(|p| p.x).sum::<f32>() / n;
        let inertia = sites.iter().map(|p| (p.x - mean).powi(2)).sum::<f32>();
        let slope = (first - mass * mean) / inertia;
        let reaction = |x: f32| mass / n + slope * (x - mean);
        if reaction(sites[0].x) < 0. {
            sites.remove(0);
        } else if reaction(sites.last()?.x) < 0. {
            sites.pop();
        } else {
            return Some(
                sites
                    .iter()
                    .map(|p| Force {
                        x: p.x,
                        mass: reaction(p.x),
                    })
                    .collect(),
            );
        }
    }
    None
}

pub(super) fn measure(
    p: &TerrainFragment,
    anchored: &BTreeSet<PhysicsId>,
    world: &PhysicsWorld,
    loads: &[(PhysicsId, Force)],
) -> Option<Sample> {
    let body = p.assembly.body();
    let pose = world.motion(body)?;
    if !slow(pose) {
        return None;
    }
    let mut feet = Vec::new();
    for id in world.collider_ids().filter(|c| c.entity == p.id) {
        for c in world.surface_contacts(id).filter(|c| {
            c.normal.y > 0.5 && c.separation <= 0.025 && anchored.contains(&c.collider.entity)
        }) {
            feet.push(c.position);
        }
    }
    if feet.len() < 2 {
        return None;
    }
    let mass = world.body_mass(body)?;
    let carried: Vec<_> = loads.iter().filter(|l| l.0 == p.id).map(|l| l.1).collect();
    let borne = carried.iter().fold(0., |v, w| v + w.mass);
    let first =
        world.center_of_mass(body)?.x * mass + carried.iter().map(|w| w.x * w.mass).sum::<f32>();
    let reactions = reactions(&mut feet, mass + borne, first)?;
    section(p, world, carried, &feet, &reactions, Tangent::LEVEL)
}

pub(super) fn section(
    p: &TerrainFragment,
    world: &PhysicsWorld,
    carried: Vec<Force>,
    feet: &[Vec2],
    reactions: &[Force],
    basis: Tangent,
) -> Option<Sample> {
    let pose = world.motion(p.assembly.body())?;
    let borne = carried.iter().fold(0., |v, w| v + w.mass);
    let left = feet[0];
    let right = *feet.last()?;
    if right.x - left.x < 2. * CELL_SIZE {
        return None;
    }
    let f = &p.terrain;
    // Choose the local axis closest to horizontal. Use tangential x for
    // vertical force arms, and signed local depth for bending stress.
    let turn = basis.vector(Vec2::X.rotate_radians(pose.angle));
    let swap = turn.y.abs() > turn.x.abs();
    let up = if swap { turn.y } else { turn.x };
    let (wide, high) = if swap {
        (f.height(), f.width())
    } else {
        (f.width(), f.height())
    };
    let mut best = Sample {
        left,
        right,
        borne,
        ..Default::default()
    };
    let mut bands = vec![Vec::new(); wide as usize];
    let mut gravity = carried;
    for a in 0..wide as i32 {
        for b in 0..high as i32 {
            let at = if swap {
                CellCoord::new(b, a)
            } else {
                CellCoord::new(a, b)
            };
            let cell = f.cell(at)?;
            if cell.material == MaterialId::VOID {
                continue;
            }
            let pos = pose.position + f.cell_center(at).rotate_radians(pose.angle);
            bands[a as usize].push((at, pos, cell, b as f32 * CELL_SIZE));
            gravity.push(Force {
                x: basis.point(pos).x,
                mass: CELL_SIZE * CELL_SIZE * basis.weight,
            });
        }
    }
    // At each section sum moments from one side only. Use the
    // parallel axis theorem so a missing cell adds no stiffness.
    for band in bands.iter().filter(|r| !r.is_empty()) {
        let count = band.len() as f32;
        let x = band.iter().map(|e| basis.point(e.1).x).sum::<f32>() / count;
        if x <= left.x || x >= right.x {
            continue;
        }
        let sum = |load: &[Force]| load.iter().map(|a| (x - a.x).max(0.) * a.mass).sum::<f32>();
        let moment = (sum(reactions) - sum(&gravity)) * GRAVITY;
        let axis = band.iter().map(|e| e.3).sum::<f32>() / count;
        let inertia = band
            .iter()
            .map(|e| CELL_SIZE * ((e.3 - axis).powi(2) + CELL_SIZE * CELL_SIZE / 12.))
            .sum::<f32>();
        for &(at, pos, cell, z) in band {
            let mean = moment * (z - axis) * up.signum() / inertia;
            let edge = moment.abs() * CELL_SIZE * 0.5 / inertia;
            let ratio = ((edge - mean) / TENSION).max((edge + mean) / COMPRESSION)
                * HARDNESS as f32
                / cell.durability as f32
                * seam::compliance(cell.material);
            if ratio > best.ratio {
                best.ratio = ratio;
                best.moment = moment;
                best.center = pos;
                best.at = Some(at);
            }
        }
    }
    Some(best)
}

pub(super) fn slow(pose: engine_rapier::world::BodyMotion) -> bool {
    pose.linear_velocity.length_squared() <= 0.8 * 0.8 && pose.angular_velocity.abs() <= 0.35
}

impl Reference {
    // Debris can hold an end off the bank. Follow upward contacts from
    // fixed ground through resting grains. Never let the slab complete
    // its own support path through a loose grain riding on it.
    pub(super) fn resting_rubble(
        self,
        world: &PhysicsWorld,
        base: PhysicsId,
        loose: &LooseTerrain,
        dust: &dust::Dust,
    ) -> BTreeSet<PhysicsId> {
        let mut anchored = BTreeSet::from([base]);
        let grains: BTreeSet<_> = loose
            .iter()
            .map(|g| g.body())
            .chain(dust.packets.iter().map(|p| p.grain.body()))
            .filter(|&id| self.resting(world, id))
            .map(|b| b.entity)
            .collect();
        if grains.is_empty() {
            return anchored;
        }
        let mut above: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for id in world
            .collider_ids()
            .filter(|id| grains.contains(&id.entity))
        {
            for c in world.surface_contacts(id).filter(|c| self.support(c)) {
                above.entry(c.collider.entity).or_default().push(id.entity);
            }
        }
        let mut todo = vec![base];
        while let Some(id) = todo.pop() {
            for &next in above.get(&id).into_iter().flatten() {
                if anchored.insert(next) {
                    todo.push(next);
                }
            }
        }
        anchored
    }
}

#[derive(Clone, Default, Serialize)]
pub(super) struct Crack {
    front: Option<(PhysicsId, CellCoord)>,
    progress: f32,
}
pub(super) struct Damage {
    pub amount: u8,
    pub shed: bool,
    pub release: release::Abrasion,
}

impl Crack {
    // Fractional wear belongs to one actual cell. Unloading arrests
    // growth. Committed damage persists on the moving field.
    pub(super) fn grow(
        &mut self,
        best: &Sample,
        i: usize,
        g: &mut crate::material::Ground<'_>,
        world: &mut PhysicsWorld,
        dust: &mut dust::Dust,
    ) -> Result<Option<Damage>, ()> {
        let tip = best
            .at
            .filter(|_| best.ratio > 1.)
            .map(|at| (g.terrain[i].id, at));
        if self.front != tip {
            self.front = tip;
            self.progress = 0.;
        }
        let Some((_, at)) = tip else { return Ok(None) };
        self.progress = (self.progress + stress::wear(best.ratio)).min(8.);
        let cell = g.terrain[i].terrain.cell(at).unwrap();
        let amount = cell.durability.min(stress::QUANTUM);
        if self.progress < f32::from(amount) {
            return Ok(None);
        }
        let release = g.abrade(world, dust, i, at, amount, Vec2::ZERO).ok_or(())?;
        self.progress -= f32::from(amount);
        let shed = cell.durability == amount;
        if shed {
            *self = Self::default();
        }
        Ok(Some(Damage {
            amount,
            shed,
            release,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bearings_balance_weight_and_moment_without_pulling_down() {
        let mut seats = [-6., -6., 0., 6.].map(|x| Vec2::new(x, 1.)).to_vec();
        let f = reactions(&mut seats, 60., 300.).unwrap();
        assert_eq!(seats.len(), 2);
        assert!(f.iter().all(|w| w.mass >= 0.));
        assert!((f.iter().map(|w| w.mass).sum::<f32>() - 60.).abs() < 1e-4);
        assert!((f.iter().map(|w| w.mass * w.x).sum::<f32>() - 300.).abs() < 1e-4);
        assert!(reactions(&mut seats, 60., 420.).is_none());
    }
}
