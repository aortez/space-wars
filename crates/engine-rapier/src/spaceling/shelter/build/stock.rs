//! Prepare a real footing and fetch a second block for a wall. The host
//! identifies suitable loose wood, times the peg and saw, and reports the
//! result of crosscutting the log. The pilot only gets its boots and hand.
use super::{
    ColliderId, ColliderRole, HandAction, LooseWood, NavigationGoal, PhysicsWorld,
    SpacelingAssembly, TimberPeg, Vec2, flight, right,
};
use crate::world::BodyId;

mod chock;
pub use chock::Chock;

#[derive(Clone, Copy, Debug)]
pub struct Yard {
    pub base: TimberPeg,
    /// First board pulled from the mill, nearest the proposed wall.
    pub first: LooseWood,
    pub log: BodyId,
    pub block: Option<LooseWood>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GatherStage {
    #[default]
    CrossPost,
    MakeRoom,
    CrossLog,
    Cut,
    Catch,
    Haul,
    Settle,
    Ready,
    Stopped,
}

use GatherStage::*;

#[derive(Clone, Copy, Debug, Default)]
pub struct Gatherer {
    stage: GatherStage,
    elapsed: f32,
    steady: f32,
    airborne: bool,
    hand: Option<Vec2>,
    goal: Option<NavigationGoal>,
}

impl Gatherer {
    pub fn stage(&self) -> GatherStage {
        self.stage
    }

    pub fn goal(&self) -> Option<NavigationGoal> {
        self.goal
    }

    /// A continuous press is possible only while this returns a point.
    pub fn hand(&self) -> Option<Vec2> {
        self.hand
    }

    fn begin(&mut self, stage: GatherStage) {
        self.stage = stage;
        self.steady = 0.;
        self.elapsed = 0.;
        self.airborne = false;
    }

    pub fn decide(
        &mut self,
        yard: Yard,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        facing: f32,
        dt: f32,
    ) -> HandAction {
        if matches!(self.stage, Ready | Stopped) || !dt.is_finite() || dt <= 0. {
            return HandAction::default();
        }
        self.hand = None;
        self.goal = None;
        self.elapsed += dt;
        self.work(yard, pilot, world, facing, dt)
            .unwrap_or_else(|| {
                self.begin(Stopped);
                HandAction {
                    toggle: pilot.grip(world).is_some(),
                    ..Default::default()
                }
            })
    }

    fn work(
        &mut self,
        yard: Yard,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        facing: f32,
        dt: f32,
    ) -> Option<HandAction> {
        let suit = pilot.snapshot(world)?;
        let up = suit.up;
        let base = yard.base;
        let support = world.collider_body(base.support)?;
        let post = world.motion(base.timber.body)?.position;
        let origin = world.nearest_boundary_point(base.support, post)?.0;
        let wood = yard.block.map_or(yard.log, |b| b.body);
        let solid = ColliderId::new(wood.entity, ColliderRole::PRIMARY, 0);
        let load = world.motion(wood)?;
        let side = (load.position - post).dot(right(up)).signum();
        let out = right(up) * side;
        let gap = (load.position - post).dot(out);
        let here = suit.motion.position - origin;
        let grip = pilot.grip(world);
        if self.elapsed > 8.
            || suit.needs_get_up()
            || suit.swimming
            || grip.map(|g| g.collider) != (self.stage == Haul).then_some(solid)
            || (!matches!(self.stage, CrossPost | MakeRoom) && !base.anchored(world))
        {
            return None;
        }
        let mut input = HandAction::default();
        match self.stage {
            CrossPost | CrossLog => {
                if suit.grounded() {
                    if self.airborne {
                        self.begin(if self.stage == CrossPost {
                            MakeRoom
                        } else {
                            Cut
                        });
                    } else if self.steady > 0. {
                        self.steady = 0.;
                    } else if suit.energy >= 0.99 && suit.relative_speed.abs() < 0.1 {
                        self.steady = self.elapsed;
                        input.jump_held = true;
                    }
                } else {
                    self.airborne = true;
                    let x = if self.stage == CrossPost {
                        // Put the boots between the first board and the post.
                        -0.5 * base.size(world, up)?.x - pilot.spec().radius - 0.09
                    } else {
                        gap - 1.25
                    };
                    let y = flight::crossing_height(
                        (x - here.dot(out)).abs(),
                        pilot.spec().half_height(),
                    );
                    let target = origin + out * x + up * y;
                    let velocity = world.velocity_at_point(support, target)?;
                    let id = if self.stage == CrossPost {
                        base.timber.body
                    } else {
                        wood
                    };
                    let goal = NavigationGoal::target(id.entity.value(), target, velocity);
                    self.goal = Some(goal);
                    input = flight::cross_empty(
                        suit,
                        pilot.jetpack()?,
                        goal,
                        here.dot(up),
                        self.elapsed - self.steady,
                    );
                }
            }
            MakeRoom => {
                if base.anchored(world) {
                    self.begin(CrossLog);
                } else {
                    let first = world.motion(yard.first.body)?.position;
                    // Leave space to land beside the wall and turn around.
                    // A heavy stump can slide under a boot even when a hand
                    // cannot lift it. Pin from this side once it settles.
                    let width = 0.5 * base.size(world, up)?.x;
                    if (post - first).dot(out) < 1.22 {
                        input.walk = side * 0.16;
                    } else if let Some(hand) = base.fastening_point(pilot, world, facing) {
                        self.hand = Some(hand);
                    } else if facing * side < 0.
                        || suit.support.is_some_and(|s| s.collider != base.support)
                        || -here.dot(out) > width + pilot.spec().radius + 0.10
                    {
                        input.walk = side * 0.05;
                    }
                }
            }
            Cut | Catch => {
                if self.stage == Cut && yard.block.is_some() {
                    self.begin(Catch);
                }
                let point = pilot.grip_point(world, solid, facing);
                if facing * side < 0. || point.is_none() {
                    input.walk = side * if self.stage == Cut { 0.20 } else { 0.10 };
                } else if self.stage == Catch {
                    input.toggle = true;
                    self.begin(Haul);
                } else if suit.support.is_some_and(|s| s.collider == base.support)
                    && suit.relative_speed.abs() < 0.1
                {
                    self.hand = point;
                }
            }
            Haul => {
                // Back away with the same grip. Leave the builder a strip
                // of clear ground on which to stand for the lifting grip.
                if gap > 1.9 {
                    input.walk = -side * 0.35;
                } else {
                    input.toggle = true;
                    self.begin(Settle);
                }
            }
            Settle => {
                let slip =
                    load.linear_velocity - world.velocity_at_point(support, load.position)?;
                if suit.grounded() && suit.relative_speed.abs() < 0.12 && slip.length() < 0.08 {
                    self.steady += dt;
                    if self.steady >= 0.4 {
                        self.begin(Ready);
                    }
                } else {
                    self.steady = 0.;
                }
            }
            Ready | Stopped => unreachable!(),
        }
        Some(input)
    }
}
