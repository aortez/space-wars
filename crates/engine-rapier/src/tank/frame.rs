//! Compression through a sprung tank. Plate can survive a contact while
//! the members carrying its roof to the running gear buckle underneath it.
use super::{ARMOR_SECTION, CHASSIS_HEIGHT};
use crate::{
    rover::RoverAssembly,
    world::{
        BodyId, PhysicsWorld,
        loading::{EpisodeTransition, charges::ContactCharge},
    },
};
use engine_core::Vec2;
use engine_material::{HULL, Region, Section, SustainedLoad, sustained};

// Two plate-width members spanning the chassis. These describe a load
// path within its existing mass. They add no body, joint or extra armor.
const WIDTH: f32 = 2.0 * ARMOR_SECTION.depth;
const SECTION: Section = Section::new(ARMOR_SECTION.thickness, CHASSIS_HEIGHT);
const SAFE_FORCE: f32 = HULL.strength * WIDTH * SECTION.thickness;
// A blow can reach the sprung wheels a step after it strikes the roof.
// Give it 1/30 s to travel, then retire both impulses and any unused work.
const TRANSFER_SECONDS: f32 = 1.0 / 30.0;

#[derive(Clone, Copy, Debug, Default)]
struct Pulse {
    seconds: f32,
    inward: [f64; 2],
    excess: f64,
    moving: bool,
}

/// A tank keeps its own frame beside its armor. A new or rebuilt tank
/// starts with both members intact and no load in transit.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    members: Region,
    pulse: Pulse,
}

impl Default for Frame {
    fn default() -> Self {
        Self {
            members: Region::new(HULL, WIDTH * SECTION.thickness * SECTION.depth)
                .expect("valid tank frame"),
            pulse: Pulse::default(),
        }
    }
}

impl Frame {
    /// Before the step, include the chassis and both wheels in one reading.
    pub fn observe(world: &mut PhysicsWorld, gear: &RoverAssembly) {
        let [left, right] = gear.wheel_colliders();
        world.watch_compression(gear.bodies()[0], [gear.chassis_collider(), left, right]);
    }

    pub fn integrity(&self) -> f32 {
        self.members.integrity()
    }

    pub fn failed(&self) -> bool {
        self.members.failed()
    }

    /// After the step's one contact pass. Only work left over after pricing
    /// both faces can pay for a transient squeeze. A steady press has its
    /// own sustained load. Neither drains the plate a second time.
    pub fn advance(
        &mut self,
        world: &mut PhysicsWorld,
        gear: &RoverAssembly,
        charges: &[ContactCharge],
        scale: f32,
    ) {
        let root = gear.bodies()[0];
        let Some(inward) = world.take_compression(root) else {
            return;
        };
        if self.failed() || world.loading_diagnostics().rejected_batches > 0 {
            self.pulse = Pulse::default();
            return;
        }
        let seconds: f32 = world.loading_batches().iter().map(|b| b.duration).sum();
        if seconds <= 0.0 || !(scale.is_finite() && scale > 0.0) {
            self.pulse = Pulse::default();
            return;
        }
        // A hosted duel's mass varies with area. Speeds vary with length,
        // so an impulse varies with length cubed and work with its fourth power.
        let scale = f64::from(scale);
        let inward = inward.map(|j| j / scale.powi(3));
        if self.pulse.seconds == 0.0 && inward.iter().all(|&j| j <= f64::from(SAFE_FORCE * seconds))
        {
            return;
        }
        let pose = world.motion(root).expect("measured chassis");
        let up = Vec2::Y.rotate_radians(pose.angle);
        let excess = charges
            .iter()
            .map(|c| surplus(world, root, up, c))
            .sum::<f64>()
            / scale.powi(4);
        let steady = !self.pulse.moving && steady_press(world, root, pose.position, up);
        self.integrate(seconds, inward, excess, steady);
    }

    fn integrate(&mut self, seconds: f32, inward: [f64; 2], excess: f64, steady: bool) {
        self.pulse.seconds += seconds;
        self.pulse.inward[0] += inward[0];
        self.pulse.inward[1] += inward[1];
        self.pulse.excess += excess;
        self.pulse.moving |= !steady;
        if self.pulse.seconds < TRANSFER_SECONDS {
            return;
        }
        let pulse = std::mem::take(&mut self.pulse);
        let [roof, wheels] = pulse.inward;
        // The unmatched part accelerates or turns the tank. Only the
        // part transmitted across it can do work on its frame.
        let force = (roof.min(wheels) / f64::from(pulse.seconds)) as f32;
        if force <= SAFE_FORCE {
            return;
        }
        let load = SustainedLoad {
            force,
            width: WIDTH,
            section: SECTION,
            duration: pulse.seconds,
            measured_plastic_displacement: None,
        };
        if let Ok(outcome) = sustained(&self.members, load) {
            let mut work = outcome.consumed[0];
            if pulse.moving {
                work = work.min(pulse.excess as f32);
            }
            self.members.absorb(work).expect("bounded frame work");
        }
    }
}

/// Project unclaimed work along the load path. When two tanks meet, each
/// may use at most half the surplus, regardless of who reads the hit first.
fn surplus(world: &PhysicsWorld, root: BodyId, up: Vec2, charge: &ContactCharge) -> f64 {
    let ContactCharge::Charged {
        episode,
        sources,
        protected,
        outcome,
        ..
    } = charge
    else {
        return 0.0;
    };
    let Some(side) = sources
        .iter()
        .position(|s| s.region.id.entity == root.entity)
    else {
        return 0.0;
    };
    if protected[side] || outcome.ledger.excess <= 0.0 {
        return 0.0;
    }
    let share = if world.measures_compression(sources[1 - side].region.id.entity) {
        0.5
    } else {
        1.0
    };
    // Follow the approach that opened the episode. A later CCD slice
    // can keep the contact but turn its normal away from the blow.
    let axis = world
        .loading_batches()
        .iter()
        .filter(|b| {
            b.events
                .iter()
                .any(|e| e.id == *episode && e.transition == EpisodeTransition::Impact)
        })
        .flat_map(|b| &b.contacts)
        .filter(|r| r.episode == Some(*episode))
        .max_by(|a, b| a.closing_speed.total_cmp(&b.closing_speed))
        .map_or(0.0, |r| r.normal.dot(up).clamp(-1.0, 1.0));
    f64::from(outcome.ledger.excess) * share * f64::from(axis).powi(2)
}

/// A stationary weight may keep the frame yielding after the impact
/// has ended. Do not treat a landing, slide or rebound as a new press.
fn steady_press(world: &PhysicsWorld, root: BodyId, center: Vec2, up: Vec2) -> bool {
    let [batch] = world.loading_batches() else {
        return false;
    };
    if batch.events.iter().any(|e| {
        e.transition == EpisodeTransition::Impact
            && e.sources.iter().any(|s| s.region.id.entity == root.entity)
    }) {
        return false;
    }
    let mut faces = [false; 2];
    for r in &batch.contacts {
        let Some(side) = r.bodies.iter().position(|b| b.body.entity == root.entity) else {
            continue;
        };
        let direction = r.normal.dot(up) * if side == 0 { 1.0 } else { -1.0 };
        if (r.point - center).dot(up) * direction <= 0.0 {
            continue;
        }
        if r.episode.is_none() || !r.steady_contact(world.length_unit()) {
            return false;
        }
        faces[usize::from(direction < 0.0)] = true;
    }
    faces == [true; 2]
}

#[cfg(test)]
mod tests;
