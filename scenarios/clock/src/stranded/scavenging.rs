//! One delivery on a quiet floor. Only the spaceling travels by jetpack.
//! The wood stays in the grove and the hand does all the hauling.
use super::*;
use engine_common::{ClockWoodStage as Stage, ClockWoodTrip};

// Walk slowly enough to keep the hand on a heavy tip and ease off
// over the last part of the pull. All distances are in meters.
const PACE: f32 = 0.25;
const HAUL: f32 = 4.0;
const TOLERANCE: f32 = 0.35;
const REST_TICKS: u64 = SECOND / 2;
const APPROACH_TICKS: u64 = 3 * SECOND;
const SETTLE_TICKS: u64 = 3 * SECOND;
// Include the crossing and a possible recharge on the way to the wood.
const LIMIT: u64 = 30 * SECOND;

#[derive(Clone, Copy)]
pub(super) struct Trip {
    stage: Stage,
    wood: BodyId,
    from: f32,
    goal: f32,
    landing: Vec2,
    at: f32,
    started: u64,
    progress: (u64, f32),
    resting: u64,
    hand: Option<Vec2>,
}

impl Trip {
    fn active(&self) -> bool {
        !matches!(self.stage, Stage::Delivered | Stage::Abandoned)
    }

    pub(super) fn diagnostics(self) -> ClockWoodTrip {
        let mm = |v: f32| (v * 1000.).round() as i32;
        ClockWoodTrip {
            stage: self.stage,
            entity: self.wood.entity.value(),
            from_milli: mm(self.from),
            goal_milli: mm(self.goal),
            at_milli: mm(self.at),
        }
    }
}

fn solid(body: BodyId) -> ColliderId {
    ColliderId::new(body.entity, ColliderRole::PRIMARY, 0)
}

fn resting(world: &PhysicsWorld, wood: BodyId, motion: BodyMotion) -> bool {
    motion.linear_velocity.length() < 0.12
        && motion.angular_velocity.abs() < 0.25
        && world.surface_contacts(solid(wood)).any(|c| {
            canonical::ARENA_FLOOR.contains(&c.collider.entity.value()) && c.normal.y > 0.8
        })
}

impl Stranded {
    pub(crate) fn hand(&self) -> Option<Vec2> {
        self.trip?.hand
    }

    /// Prefer hauling toward the middle. Leave room beyond the drop for
    /// the pilot's feet. Check a strip just above the floor up to a little
    /// over helmet height, ignoring the two bodies that will use it.
    fn route(
        &self,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        wood: BodyId,
    ) -> Option<(BodyId, f32, f32, Vec2)> {
        let motion = world.motion(wood)?;
        if !resting(world, wood, motion) {
            return None;
        }
        let [left, right] = self.floor_span();
        let floor = self.layout.floor_y;
        let from = motion.position.x;
        let inward = if from < 0. { 1. } else { -1. };
        for way in [inward, -inward] {
            let goal = from + way * HAUL;
            let end = goal + way * 1.5;
            let landing = Vec2::new(from + way * 2., floor);
            if (left..=right).contains(&end)
                && around
                    .birds
                    .iter()
                    .flatten()
                    .all(|bird| bird.distance_to(landing) > BIRD_CLEAR * self.layout.pitch)
                && world.current_cuboid_is_clear(
                    Vec2::new((from + end) * 0.5, floor + 0.57),
                    0.,
                    Vec2::new((end - from).abs() * 0.5, 0.54),
                    CollisionGroups::ALL,
                    &[body().entity, wood.entity],
                )
            {
                return Some((wood, from, goal, landing));
            }
        }
        None
    }

    /// Look when a normal pause ends, never on every tick of a visit.
    pub(super) fn seek_wood(&mut self, world: &mut PhysicsWorld, around: Surroundings<'_>) -> bool {
        if self.trip.is_some() || !around.floor || around.event.is_some() {
            return false;
        }
        let choice = around
            .grove
            .iter()
            .flat_map(|tree| tree.loose_segments(world))
            .filter_map(|wood| self.route(world, around, wood))
            .min_by(|a, b| {
                a.3.distance_to(self.feet)
                    .total_cmp(&b.3.distance_to(self.feet))
            });
        let Some((wood, from, goal, landing)) = choice else {
            return false;
        };
        // Split a long crossing at a real patch of floor where the pilot
        // can recharge. Only commit if both legs are within reach.
        let first = if self.reachable(world, landing) {
            landing
        } else {
            let Some(stop) = self.ground(world, (self.feet.x + landing.x) * 0.5) else {
                return false;
            };
            if !self.reachable(world, stop)
                || self.departure_energy(landing - stop) > 1.
                || around.wet(stop)
                || around.near_crow(stop, self.layout.pitch)
            {
                return false;
            }
            stop
        };
        self.fly(Place::Floor(first));
        self.trip = Some(Trip {
            stage: Stage::Approaching,
            wood,
            from,
            goal,
            landing,
            at: from,
            started: self.age,
            progress: (self.age, from),
            resting: 0,
            hand: None,
        });
        true
    }

    pub(super) fn abandon_wood(&mut self, world: &mut PhysicsWorld) {
        if let Some(trip) = &mut self.trip
            && trip.active()
        {
            trip.stage = Stage::Abandoned;
            trip.hand = None;
            self.spaceling.release_grip(world);
            if matches!(self.phase, Phase::Walking | Phase::Standing) {
                self.pause_on_floor();
            }
        }
    }

    pub(super) fn tend_wood(
        &mut self,
        world: &mut PhysicsWorld,
        snapshot: SpacelingSnapshot,
    ) -> bool {
        let Some(trip) = self.trip.as_mut().filter(|t| t.active()) else {
            return false;
        };
        let Some(motion) = world.motion(trip.wood) else {
            self.abandon_wood(world);
            return true;
        };
        trip.at = motion.position.x;
        let way = (trip.goal - trip.from).signum();
        self.facing = -way;
        if self.age - trip.started >= LIMIT {
            self.abandon_wood(world);
            return true;
        }
        match trip.stage {
            Stage::Approaching => {
                // The wood may have moved while the visitor was in the air.
                if (trip.at - trip.from).abs() > TOLERANCE
                    || (self.feet.x - trip.at) * way < 0.
                    || self.age - self.since > APPROACH_TICKS
                {
                    self.abandon_wood(world);
                    return true;
                }
                if self.phase == Phase::Standing {
                    if self.place != Place::Floor(trip.landing) {
                        let landing = trip.landing;
                        self.fly(Place::Floor(landing));
                        return true;
                    }
                    if self.still >= STAND_TICKS && resting(world, trip.wood, motion) {
                        self.enter(Phase::Walking);
                    }
                    return true;
                }
                if snapshot.grounded()
                    && self
                        .spaceling
                        .try_grip(world, solid(trip.wood), self.facing)
                {
                    trip.stage = Stage::Pulling;
                    trip.progress = (self.age, trip.at);
                    trip.hand = self.spaceling.grip(world).map(|g| g.point);
                } else {
                    self.control.walk = self.facing * PACE;
                }
            }
            Stage::Pulling => {
                let Some(grip) = self.spaceling.grip(world) else {
                    self.abandon_wood(world);
                    return true;
                };
                trip.hand = Some(grip.point);
                if (trip.at - trip.progress.1) * way > 0.15 {
                    trip.progress = (self.age, trip.at);
                }
                let remaining = (trip.goal - trip.at) * way;
                if remaining < 0.08 {
                    self.spaceling.release_grip(world);
                    trip.hand = None;
                    trip.stage = Stage::Settling;
                    self.enter(Phase::Standing);
                } else if self.age - trip.progress.0 > STUCK_TICKS {
                    self.abandon_wood(world);
                    return true;
                } else {
                    self.control.walk = way * (remaining * 0.4).clamp(0.08, PACE);
                }
            }
            Stage::Settling => {
                if (trip.at - trip.goal).abs() < TOLERANCE && resting(world, trip.wood, motion) {
                    trip.resting += 1;
                } else {
                    trip.resting = 0;
                }
                if trip.resting >= REST_TICKS {
                    trip.stage = Stage::Delivered;
                    // Leave by jetpack after the pause. A walk back through the
                    // drop would shove the delivery straight back to the tree.
                    self.walks = 0;
                    self.pause_on_floor();
                } else if self.age - self.since > SETTLE_TICKS {
                    self.abandon_wood(world);
                    return true;
                }
            }
            Stage::Delivered | Stage::Abandoned => unreachable!(),
        }
        true
    }
}
