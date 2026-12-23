//! Mill three roof planks from one half log on a grounded motor sled.
//! The host assigns each new deck its identity and keeps the loose cuts.
use super::super::{SpacelingAssembly, grip::HandAction, jetpack, joinery::TestStand, right};
use crate::{
    navigation::NavigationGoal,
    thruster::{self, Thruster},
    tree::LooseWood,
    world::{ColliderId, ColliderRole, PhysicsWorld},
};
use engine_core::Vec2;

pub struct RoofMill {
    pub stand: TestStand,
    pub jet: Thruster,
    pub planks: Vec<LooseWood>,
}

/// A working mill may share the stand and motor with another job.
/// The host retains ownership, including charge and earlier cuts.
#[derive(Clone, Copy)]
pub struct MillView<'a> {
    pub stand: TestStand,
    pub jet: &'a Thruster,
    pub planks: &'a [LooseWood],
}

impl RoofMill {
    pub fn new(stand: TestStand, jet: Thruster) -> Self {
        Self {
            stand,
            jet,
            planks: Vec::with_capacity(3),
        }
    }

    pub fn view(&self) -> MillView<'_> {
        MillView {
            stand: self.stand,
            jet: &self.jet,
            planks: &self.planks,
        }
    }

    pub fn full(&self) -> bool {
        self.view().full()
    }
}

impl MillView<'_> {
    pub fn full(&self) -> bool {
        self.planks.len() >= 3
    }

    fn on_ground(&self, world: &PhysicsWorld, up: Vec2) -> bool {
        self.planks.iter().all(|plank| {
            let id = ColliderId::new(plank.body.entity, ColliderRole::PRIMARY, 0);
            world
                .surface_contacts(id)
                .any(|c| c.collider == self.stand.support && c.normal.dot(up) > 0.99)
        })
    }

    // Pull hardest on the first board to leave room for the next two.
    // (Walking input, release distance past the centre of the motor.)
    fn pull(&self, single: bool) -> Option<(f32, f32)> {
        // A single replacement only needs the short final pull.
        match (self.planks.len(), single) {
            (1, false) => Some((1., 1.15)),
            (2, _) => Some((0.55, 0.82)),
            (3, _) | (1, true) => Some((0.20, 0.65)),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SawStage {
    #[default]
    Saw,
    Pull,
    Clear,
    Return,
    Ready,
    Stopped,
}

use SawStage::*;

const BACK_AWAY: f32 = 0.23;

#[derive(Clone, Copy, Debug, Default)]
pub struct Sawyer {
    stage: SawStage,
    single: bool,
    elapsed: f32,
    goal: Option<NavigationGoal>,
}

impl Sawyer {
    /// Approach an existing mill from the nozzle side and take up
    /// the same stance as after clearing the previous cut.
    pub fn replacement() -> Self {
        Self {
            stage: Return,
            single: true,
            ..Self::default()
        }
    }

    /// A player may have left a fresh cut on the deck, in the hand,
    /// or on the ground. Resume from what the pilot can still handle.
    pub fn resume(mill: &RoofMill, pilot: &SpacelingAssembly, world: &PhysicsWorld) -> Self {
        let mut job = Self::default();
        if mill.planks.is_empty() {
            return job;
        }
        if pilot.grip(world).is_some() {
            // Pull verifies that the grip belongs to the last cut.
            job.stage = Pull;
        } else if let Some(suit) = pilot.snapshot(world)
            && mill.view().on_ground(world, suit.up)
        {
            job.stage = Clear;
            job.elapsed = BACK_AWAY;
        }
        job
    }

    pub fn saw_held(self) -> bool {
        self.stage == Saw
    }

    pub fn stage(self) -> SawStage {
        self.stage
    }

    pub fn goal(self) -> Option<NavigationGoal> {
        self.goal
    }

    fn begin(&mut self, stage: SawStage) {
        self.stage = stage;
        self.elapsed = 0.;
    }

    pub fn decide(
        &mut self,
        mill: MillView<'_>,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        facing: f32,
        dt: f32,
    ) -> HandAction {
        if matches!(self.stage, Ready | Stopped) || !dt.is_finite() || dt <= 0. {
            return HandAction::default();
        }
        self.elapsed += dt;
        self.goal = None;
        self.work(mill, pilot, world, facing).unwrap_or_else(|| {
            self.begin(Stopped);
            HandAction {
                toggle: pilot.grip(world).is_some(),
                ..Default::default()
            }
        })
    }

    fn work(
        &mut self,
        mill: MillView<'_>,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        facing: f32,
    ) -> Option<HandAction> {
        let stand = mill.stand;
        let suit = pilot.snapshot(world)?;
        let jet = world.motion(mill.jet.body())?.position;
        let deck = world.motion(stand.timber.body)?.position;
        let side = (jet - deck).dot(right(suit.up)).signum();
        let out = right(suit.up) * side;
        let mut input = HandAction::default();
        let grip = pilot.grip(world);
        if self.elapsed > 6.
            || suit.needs_get_up()
            || suit.swimming
            || !stand.clamped(world, mill.jet)
            || (self.stage == Pull) != grip.is_some()
        {
            return None;
        }
        match self.stage {
            Saw => {
                if facing * side > 0. {
                    input.walk = -side * 0.02;
                    return Some(input);
                }
                // The upper piece keeps its identity through the cut.
                // Wait for the host to saw it before closing the hand.
                if let Some(last) = mill.planks.last() {
                    let at = world.motion(last.body)?.position;
                    if (at - deck).dot(out).abs() < 0.25 {
                        self.begin(Pull);
                        input.toggle = true;
                    }
                }
            }
            Pull => {
                let plank = mill.planks.last()?;
                if grip?.collider.entity != plank.body.entity {
                    return None;
                }
                let at = world.motion(plank.body)?.position;
                let (pace, clearance) = mill.pull(self.single)?;
                input.walk = side * pace;
                if (at - jet).dot(out) >= clearance {
                    self.begin(Clear);
                    input.toggle = true;
                }
            }
            Clear => {
                // Keep backing away until the trailing end falls clear.
                if self.elapsed < BACK_AWAY {
                    let (pace, _) = mill.pull(self.single)?;
                    input.walk = side * pace;
                } else if self.elapsed >= 0.75
                    && suit.grounded()
                    && suit.relative_speed.abs() < 0.1
                    && suit.energy >= 0.99
                    && mill.on_ground(world, suit.up)
                {
                    if mill.full() {
                        self.begin(Ready);
                    } else {
                        input.jump_held = true;
                        self.begin(Return);
                    }
                }
            }
            Return => {
                let support = world.collider_body(stand.support)?;
                let ground = world.nearest_boundary_point(stand.support, deck)?.0;
                // Stand just beyond the nozzle. Leave six centimetres
                // so the heel does not catch it on the next pull.
                let clearance = thruster::HALF.x + pilot.spec().radius + 0.06;
                let target = ground
                    + out * ((jet - deck).dot(out) + clearance)
                    + suit.up * pilot.spec().half_height();
                let motion = suit.motion;
                let delta = target - motion.position;
                let velocity = world.velocity_at_point(support, target)?;
                let dx = delta.dot(out);
                self.goal = Some(NavigationGoal::target(
                    stand.timber.body.entity.value(),
                    target,
                    velocity,
                ));
                if suit.grounded() {
                    if dx.abs() > 0.01 {
                        input.walk = side * (1.6 * dx).clamp(-0.12, 0.12);
                    } else if facing * side > 0. {
                        input.walk = -side * 0.02;
                    } else if suit.relative_speed.abs() < 0.1 {
                        self.begin(Saw);
                    }
                } else {
                    let frame = (velocity - pilot.jetpack()?.reference_velocity).dot(out);
                    let speed = (7. * dx).clamp(-3.3, 3.3);
                    input.walk = side * ((speed + frame) / jetpack::AIR_SPEED).clamp(-1., 1.);
                    let rise = delta.dot(suit.up) + if dx.abs() > 0.08 { 0.95 } else { -0.025 };
                    let vertical = super::climb_speed(rise);
                    input.jump_held = self.elapsed >= 0.10
                        && (motion.linear_velocity - velocity).dot(suit.up) < vertical;
                }
            }
            Ready | Stopped => unreachable!(),
        }
        Some(input)
    }
}
