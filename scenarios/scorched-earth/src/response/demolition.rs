//! Quasi-static loads through independent pieces of masonry. Rapier still
//! handles motion, including all slips, impacts, rotations and jams.
use super::*;
use beam::{self, Force, Sample};
use engine_terrain::CellCoord;
use std::collections::{BTreeMap, BTreeSet};
mod site;
pub use site::Site;

#[derive(Clone, Copy, Debug, Serialize)]
pub struct LoadPath {
    pub point: [f32; 2],
    pub tonnes: f32,
    pub ground: bool,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct DemolitionReport {
    pub site: Site,
    pub initial: [u64; 3],
    /// Contact reactions grouped along contiguous bearings for display.
    pub paths: Vec<LoadPath>,
    /// Longest chain of balanced moving bodies, excluding ground.
    pub depth: usize,
    /// Largest incoming load carried by any one piece, in tonnes.
    pub borne: f32,
    pub peak_load: f32,
    pub ratio: f32,
    pub peak: f32,
    pub axis: [f32; 2],
    pub damage: u32,
    pub shed: u32,
    /// First wear and split as absolute ticks, zero while absent.
    pub cracked: u64,
    pub split: u64,
    pub breaks: u32,
    pub refused: bool,
}

#[derive(Clone, Default, Serialize)]
pub(crate) struct Structure {
    report: DemolitionReport,
    #[serde(flatten)]
    crack: beam::Crack,
}

// Traverse upwards starting at fixed ground. Reverse dependencies by
// finishing children before their supports. For interlocking pieces we
// ignore back edges to prevent a stack ever carrying its own weight.
fn order(base: PhysicsId, above: &BTreeMap<PhysicsId, Vec<PhysicsId>>) -> Vec<PhysicsId> {
    let mut seen = BTreeSet::new();
    let mut list = Vec::new();
    let mut pending = vec![(base, false)];
    while let Some((id, done)) = pending.pop() {
        if done {
            list.push(id);
        } else if seen.insert(id) {
            pending.push((id, true));
            if let Some(children) = above.get(&id) {
                pending.extend(children.iter().map(|&other| (other, false)));
            }
        }
    }
    list.pop();
    list
}

impl Duel {
    pub fn demolition_report(&self) -> Option<&DemolitionReport> {
        Some(&self.response.as_ref()?.demolition.as_ref()?.report)
    }

    fn structure_loads(&self, world: &PhysicsWorld, r: &mut DemolitionReport) -> (usize, Sample) {
        let base = self.terrain[0].id;
        let fixed = self.resting_rubble(world);
        let mut pieces = BTreeMap::new();
        for (i, p) in self.terrain.iter().enumerate().skip(1) {
            if world.motion(p.assembly.body()).is_some_and(beam::slow) {
                pieces.insert(p.id, i);
            }
        }
        let mut above: BTreeMap<_, Vec<_>> = BTreeMap::new();
        let mut bearings: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for key in world
            .collider_ids()
            .filter(|id| pieces.contains_key(&id.entity))
        {
            for c in world
                .surface_contacts(key)
                .filter(|c| c.normal.y > 0.5 && c.separation <= 0.025)
            {
                let mut foot = c.collider.entity;
                if fixed.contains(&foot) {
                    foot = base
                } else if !pieces.contains_key(&foot) {
                    continue;
                }
                above.entry(foot).or_default().push(key.entity);
                bearings
                    .entry(key.entity)
                    .or_default()
                    .push((foot, c.position));
            }
        }
        let mut loads: BTreeMap<_, Vec<_>> = BTreeMap::new();
        self.supported_wheels(world, |c, mass| {
            loads.entry(c.collider.entity).or_default().push(Force {
                x: c.position.x,
                mass,
            });
        });
        let mut depth = BTreeMap::new();
        let mut done = BTreeSet::new();
        let mut best = (0, Sample::default());
        for id in order(base, &above) {
            done.insert(id);
            let i = pieces[&id];
            let p = &self.terrain[i];
            let body = p.assembly.body();
            let carried = loads.remove(&id).unwrap_or_default();
            let borne = carried.iter().map(|a| a.mass).sum::<f32>();
            let mass = world.body_mass(body).unwrap();
            let first = world.center_of_mass(body).unwrap().x * mass
                + carried.iter().map(|a| a.mass * a.x).sum::<f32>();
            let supports = &bearings[&id];
            let mut feet: Vec<_> = supports
                .iter()
                .filter(|(k, _)| !done.contains(k))
                .map(|(_, pt)| *pt)
                .collect();
            let Some(reactions) = beam::reactions(&mut feet, mass + borne, first) else {
                continue;
            };
            let levels = depth.get(&id).copied().unwrap_or(0) + 1;
            r.borne = r.borne.max(borne);
            r.depth = r.depth.max(levels);
            // Individual forces, with their original moment arms, go to
            // the next piece. Only the overlay combines adjacent points.
            let mut last = None;
            for (foot, f) in feet.iter().zip(&reactions) {
                let target = supports
                    .iter()
                    .find(|(id, at)| !done.contains(id) && at == foot)
                    .unwrap()
                    .0;
                if target != base {
                    loads.entry(target).or_default().push(*f);
                    let n = depth.entry(target).or_insert(0);
                    *n = (*n).max(levels);
                }
                let join = last.is_some_and(|(id, prev): (PhysicsId, Vec2)| {
                    id == target && (prev - *foot).length_squared() <= CELL_SIZE * CELL_SIZE * 1.1
                });
                last = Some((target, *foot));
                if join && f.mass > 0. {
                    let path = r.paths.last_mut().unwrap();
                    path.tonnes += f.mass;
                    for (p, v) in path.point.iter_mut().zip([foot.x, foot.y]) {
                        *p += (v - *p) * f.mass / path.tonnes;
                    }
                    continue;
                }
                r.paths.push(LoadPath {
                    point: [foot.x, foot.y],
                    tonnes: f.mass,
                    ground: target == base,
                });
            }
            if let Some(v) = beam::section(p, world, carried, &feet, &reactions)
                && v.ratio > best.1.ratio
            {
                best = (i, v);
            }
        }
        best
    }

    pub(crate) fn load_structure(&mut self, world: &mut PhysicsWorld) {
        let Some(previous) = self.demolition_report() else {
            return;
        };
        let mut report = DemolitionReport {
            paths: vec![],
            depth: 0,
            borne: 0.,
            ..*previous
        };
        let (i, best) = self.structure_loads(world, &mut report);
        let tick = self.tick + 1;
        let (mut g, Some(trial)) = self.materials() else {
            return;
        };
        let s = trial.demolition.as_mut().unwrap();
        s.report = report;
        let r = &mut s.report;
        r.peak_load = r.peak_load.max(r.borne);
        r.ratio = best.ratio;
        r.peak = r.peak.max(r.ratio);
        r.axis = [best.center.x, best.center.y];
        let damage = match s.crack.grow(&best, i, &mut g, world, &mut trial.dust) {
            Ok(Some(damage)) => damage,
            Ok(None) => return,
            Err(()) => {
                r.refused = true;
                return;
            }
        };
        if r.cracked == 0 {
            r.cracked = tick;
        }
        r.damage += u32::from(damage.amount);
        r.shed += u32::from(damage.shed);
        let out = damage.release;
        if out.detached > 0 {
            if r.split == 0 {
                r.split = tick;
            }
            r.breaks += out.detached;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_interlock_does_not_feed_weight_back_or_anchor_a_floating_cycle() {
        let [base, a, b, c, d] = [1, 2, 3, 4, 5].map(PhysicsId::new);
        let above = BTreeMap::from([
            (base, vec![a, a]),
            (a, vec![b]),
            (b, vec![a]),
            (c, vec![d]),
            (d, vec![c]),
        ]);
        assert_eq!(order(base, &above), vec![b, a]);
    }
}
