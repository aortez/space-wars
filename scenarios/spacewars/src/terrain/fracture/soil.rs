//! Dry fill in the soil trial. Only actual tire contacts can work the
//! bed. The affected cells stay with the rotating planet.
use super::*;
use engine_rapier::{
    terrain::fines::{DIVISIONS, WIDTH},
    world::{ColliderId, ContactEvent},
};

// Use the Dam trial's dead band and tangential force estimate. The loose
// layer stiffens from 2 to 6 kJ/cell over 50 kN s of normal impulse.
const SLIP_FLOOR: f32 = 0.12;
const TRACTION: f32 = 0.38;
const TAMP: f32 = 50.;
const FILL: MaterialId = MaterialId(2);

#[derive(Clone, Debug, Default)]
struct Patch {
    compact: f32,
    work: f32,
}

impl Patch {
    fn strength(&self, durability: u8) -> f32 {
        (2. + 4. * self.compact) * (f32::from(durability) / 100.).max(0.25)
    }
    fn press(&mut self, load: f32, slip: f32) -> f32 {
        self.compact = (self.compact + load / TAMP).min(1.);
        let spent = TRACTION * load * (slip.abs() - SLIP_FLOOR).max(0.);
        self.work += spent;
        spent
    }
}

#[derive(Default, Clone, Debug)]
pub struct Soil {
    patches: BTreeMap<(i32, i32), Patch>,
    holes: Vec<CellCoord>,
    /// Cumulative cuts, including a second pass through a refilled rut.
    pub cuts: u32,
    /// Total estimated shear work and the share spent on ejecta, in kJ.
    pub work: f32,
    pub kinetic: f32,
    /// First release tick, then latest tick, local centre and slip sign.
    pub first: Option<u64>,
    pub last: Option<(u64, Vec2, f32)>,
}

/// A solver point can precede the final body poses by an entire step.
/// In orbit that is over 10 cm. Reconstruct the patch on the current
/// wheel, then compare both velocities at that one world point.
pub(crate) fn rim_slip(w: &PhysicsWorld, e: &ContactEvent, wheel: ColliderId) -> Option<f32> {
    let (other, normal) = if e.collider_a == wheel {
        (e.collider_b, -e.normal)
    } else {
        (e.collider_a, e.normal)
    };
    let tire = w.collider_body(wheel)?;
    let ground = w.collider_body(other)?;
    let point = w.motion(tire)?.position - normal * physics::tank_spec().wheel_radius;
    let relative = w.velocity_at_point(tire, point)? - w.velocity_at_point(ground, point)?;
    Some(relative.dot(Vec2::new(normal.y, -normal.x)))
}

// Loose surface grains leave fastest on the trailing edge. Scale the
// entire velocity field together to spend at most a quarter of the work.
fn eject(direction: f32, work: f32) -> [Vec2; PER_CELL] {
    let edge = if direction < 0. { 0 } else { DIVISIONS - 1 };
    let weights: [f32; PER_CELL] = std::array::from_fn(|i| {
        let depth = DIVISIONS - 1 - i / DIVISIONS;
        let side = edge.abs_diff(i % DIVISIONS);
        1. / ((1 << depth) as f32 * (1 + side) as f32)
    });
    let squared = weights.iter().map(|v| v * v).sum::<f32>();
    let speed = (0.5 * work / (WIDTH * WIDTH * squared)).sqrt().min(12.);
    weights.map(|v| Vec2::new(0.6 * direction, 0.8) * (speed * v))
}

struct Cut {
    at: CellCoord,
    damage: u8,
    direction: f32,
    work: f32,
}

impl Soil {
    /// Local centres of wheel cuts that have not filled with solid material.
    pub fn open(&self) -> impl ExactSizeIterator<Item = Vec2> + '_ {
        self.holes.iter().map(|at| center(*at))
    }
    /// Local centre, compaction and accumulated shear work on surviving cells.
    pub fn patches(&self) -> impl Iterator<Item = (Vec2, f32, f32)> + '_ {
        self.patches
            .iter()
            .map(|(&(x, y), p)| (center(CellCoord::new(x, y)), p.compact, p.work))
    }

    pub(crate) fn refresh(&mut self, s: &SpacewarsState) {
        let field = &s.terrain.planets[&0].field;
        self.patches.retain(|&(x, y), _| {
            field
                .cell(CellCoord::new(x, y))
                .is_some_and(|c| c.material == FILL)
        });
        self.holes.retain(|&at| {
            field
                .cell(at)
                .is_some_and(|c| c.material == MaterialId::VOID)
        });
    }

    fn press(&mut self, s: &SpacewarsState, tank: tanks::TankId) -> Option<Cut> {
        let p = &s.terrain.planets[&0];
        let w = &s.physics.world;
        let id = physics::planet_entity(0);
        let wheels = s.physics.tanks.wheel_colliders(tank)?;
        let mut cut: Option<Cut> = None;
        for e in w.contact_events() {
            let (other, hit) = if e.collider_a.entity == id {
                (e.collider_b, e.local_contact_a)
            } else if e.collider_b.entity == id {
                (e.collider_a, e.local_contact_b)
            } else {
                continue;
            };
            let Some(hit) = hit else { continue };
            let load = e.impulse.dot(e.normal);
            if !wheels.contains(&other) || load <= 0. || hit.normal.y < 0.35 {
                continue;
            }
            let Some(at) = p.geometry.contact_cell(&p.field, hit.position, hit.normal) else {
                continue;
            };
            let cell = p.field.cell(at).unwrap();
            if cell.material != FILL {
                continue;
            }
            let Some(slip) = rim_slip(w, e, other) else {
                continue;
            };
            let patch = self.patches.entry((at.x, at.y)).or_default();
            let work = patch.press(load, slip);
            self.work += work;
            if work > 0.
                && patch.work >= patch.strength(cell.durability)
                && cut.as_ref().is_none_or(|c| patch.work > c.work)
            {
                cut = Some(Cut {
                    at,
                    damage: cell.durability,
                    direction: slip.signum(),
                    work: patch.work,
                });
            }
        }
        cut
    }

    pub(crate) fn step(&mut self, s: &mut SpacewarsState, tank: tanks::TankId) {
        // The physics step can already have packed grains or fired a shell.
        self.refresh(s);
        let Some(cut) = self.press(s, tank) else {
            return;
        };
        let mut trial = s.terrain.fracture.take().unwrap();
        let jet = cutter::Launch::Grains(eject(cut.direction, cut.work));
        if let Some(r) = cutter::abrade(
            s,
            &mut trial.dust,
            physics::planet_entity(0),
            cut.at,
            cut.damage,
            jet,
        ) {
            self.patches.remove(&(cut.at.x, cut.at.y));
            self.cuts += 1;
            self.holes.push(cut.at);
            self.kinetic += r.kinetic;
            let tick = s.tick - siege::WARMUP;
            self.first.get_or_insert(tick);
            self.last = Some((tick, center(cut.at), cut.direction));
        }
        s.terrain.fracture = Some(trial);
    }
}

fn center(at: CellCoord) -> Vec2 {
    Vec2::new((at.x - 96) as f32, (at.y - 132) as f32) * 0.5
}

#[cfg(test)]
mod tests;
