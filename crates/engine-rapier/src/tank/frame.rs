//! Compression through a sprung tank. Plate can survive a contact while
//! the members carrying its roof to the running gear buckle underneath it.
use super::{ARMOR_SECTION, CHASSIS_HEIGHT};
use crate::{
    rover::RoverAssembly,
    world::{
        BodyId, ColliderId, PhysicsWorld,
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

/// Live tanks use AllContacts. The other policies are opt-in material trials.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameSupport {
    AllContacts,
    /// Permit a spent wheel contact to roll away from its footprint.
    LoadedWheels,
    /// Check both faces at every point that carried a positive normal impulse.
    LoadedContacts,
}

/// Contact readings for one successful solve, in the tank's own units.
/// The two faces follow the chassis even when it turns upside down.
#[derive(Debug, Clone, Copy, serde::Serialize)]
pub struct FrameLoad {
    /// Mean inward forces over this step, including every collision substep.
    pub roof_kn: f32,
    pub underside_kn: f32,
    /// Only a completed transfer window can spend work on the frame.
    pub window: Option<FrameWindow>,
}

#[derive(Debug, Clone, Copy, serde::Serialize)]
pub struct FrameWindow {
    pub seconds: f32,
    /// The smaller of the two accumulated impulses divided by elapsed time.
    pub transmitted_kn: f32,
    /// Every step had steady support on both faces.
    pub steady: bool,
    /// Work actually absorbed after the impact budget and frame limits.
    pub work_kj: f32,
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
    /// Combined yield load of both frame members, in kN.
    pub const YIELD_KN: f32 = SAFE_FORCE;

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
        let _ = self.advance_measured(world, gear, charges, scale, FrameSupport::AllContacts);
    }

    /// Advance once and return the same loads used for damage. This consumes
    /// the observation in place of `advance`. Re-reading it returns `None`.
    pub fn advance_measured(
        &mut self,
        world: &mut PhysicsWorld,
        gear: &RoverAssembly,
        charges: &[ContactCharge],
        scale: f32,
        support: FrameSupport,
    ) -> Option<FrameLoad> {
        let root = gear.bodies()[0];
        let inward = world.take_compression(root)?;
        if self.failed() || world.loading_diagnostics().rejected_batches > 0 {
            self.pulse = Pulse::default();
            return None;
        }
        let seconds: f32 = world.loading_batches().iter().map(|b| b.duration).sum();
        if seconds <= 0.0 || !(scale.is_finite() && scale > 0.0) {
            self.pulse = Pulse::default();
            return None;
        }
        // A hosted duel's mass varies with area. Speeds vary with length,
        // so an impulse varies with length cubed and work with its fourth power.
        let scale = f64::from(scale);
        let inward = inward.map(|j| j / scale.powi(3));
        let [roof_kn, underside_kn] = inward.map(|j| (j / f64::from(seconds)) as f32);
        let mut reading = FrameLoad {
            roof_kn,
            underside_kn,
            window: None,
        };
        if self.pulse.seconds == 0.0 && inward.iter().all(|&j| j <= f64::from(SAFE_FORCE * seconds))
        {
            return Some(reading);
        }
        let pose = world.motion(root).expect("measured chassis");
        let up = Vec2::Y.rotate_radians(pose.angle);
        let excess = charges
            .iter()
            .map(|c| surplus(world, root, up, c))
            .sum::<f64>()
            / scale.powi(4);
        let steady = !self.pulse.moving
            && steady_press(
                world,
                root,
                pose.position,
                up,
                support,
                gear.wheel_colliders(),
            );
        reading.window = self.integrate(seconds, inward, excess, steady);
        Some(reading)
    }

    fn integrate(
        &mut self,
        seconds: f32,
        inward: [f64; 2],
        excess: f64,
        steady: bool,
    ) -> Option<FrameWindow> {
        self.pulse.seconds += seconds;
        self.pulse.inward[0] += inward[0];
        self.pulse.inward[1] += inward[1];
        self.pulse.excess += excess;
        self.pulse.moving |= !steady;
        if self.pulse.seconds < TRANSFER_SECONDS {
            return None;
        }
        let pulse = std::mem::take(&mut self.pulse);
        let [roof, wheels] = pulse.inward;
        // The unmatched part accelerates or turns the tank. Only the
        // part transmitted across it can do work on its frame.
        let force = (roof.min(wheels) / f64::from(pulse.seconds)) as f32;
        let mut window = FrameWindow {
            seconds: pulse.seconds,
            transmitted_kn: force,
            steady: !pulse.moving,
            work_kj: 0.,
        };
        if force <= SAFE_FORCE {
            return Some(window);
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
            window.work_kj = work;
        }
        Some(window)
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
fn steady_press(
    world: &PhysicsWorld,
    root: BodyId,
    center: Vec2,
    up: Vec2,
    support: FrameSupport,
    wheels: [ColliderId; 2],
) -> bool {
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
        if support == FrameSupport::LoadedContacts {
            match world.contact_loaded(r) {
                Some(false) => continue,
                None => return false,
                Some(true) => {}
            }
        }
        if r.episode.is_none() {
            return false;
        }
        if !r.steady_contact(world.length_unit()) {
            // A point leaving the ground can remain in the manifold
            // alongside the new footprint as the wheel turns.
            if direction < 0.
                && r.rolling_off(world.length_unit())
                && support == FrameSupport::LoadedWheels
                && wheels.contains(&r.colliders[side])
                && world.contact_loaded(r) == Some(false)
            {
                continue;
            }
            return false;
        }
        faces[usize::from(direction < 0.0)] = true;
    }
    faces == [true; 2]
}

#[cfg(test)]
mod tests;
