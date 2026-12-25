//! Crosscut and fly a light piece when there's room, or pull on foot.
//! A stuck log can yield a smaller tip. The grove owns both pieces.
//! A lost step can prompt a repair. A flooded one can be moved.
mod repair;
mod salvage;
mod step;

use super::*;
use crate::evergreen::{Cut, Evergreen};
use engine_common::{ClockWoodStage as Stage, ClockWoodTrip};
use engine_rapier::spaceling::{
    fetch::Fetch,
    grip::{GripLoss, GripMotion, HAND_OFFSET, Haul},
    jetpack::Carry,
};
use engine_rapier::tree::{Crosscut, LooseWood};

// All distances are in meters.
const APPROACH_PACE: f32 = 0.25;
const HAUL: f32 = 4.0;
pub(super) const WALK_HEIGHT: f32 = 1.14;
// Leave space for the pilot beyond the drop and for floor contact slop.
const ROOM_BEYOND: f32 = 1.5;
const FLOOR_GAP: f32 = 0.03;
const TOLERANCE: f32 = 0.35;
// A log that slips out of the hand may roll before coming to rest.
const MAX_ROLL: f32 = 1.;
const REST_TICKS: u64 = SECOND / 2;
const STILL_SPEED: f32 = 0.12;
const APPROACH_TICKS: u64 = 3 * SECOND;
const CUT_TICKS: u64 = SECOND;
const FIT_TICKS: u64 = SECOND;
// Rest between legs of the same build. Starting another trip still
// requires a full pack and stable footing.
pub(super) const WORK_PAUSE: u64 = 2 * SECOND;
const SETTLE_TICKS: u64 = 3 * SECOND;
// Include the crossing and a possible recharge on the way to the wood.
pub(super) const LIMIT: u64 = 30 * SECOND;

// A storm can stop the return for the original block. If both
// boards landed on the shelf, try one pull after the drain.
#[derive(Clone, Copy)]
enum Reclaim {
    Collecting,
    Interrupted(u64),
    Positioning(f32),
    Pulled(u64),
}

// Only the first pull on a whole log gets a second chance. After a cut,
// the tip keeps its original body and the trip remembers both pieces.
#[derive(Clone, Copy)]
enum Plan {
    FirstPickup,
    Retry,
    PullTip {
        offcut: BodyId,
        cut_at: f32,
    },
    FindBase {
        log: BodyId,
        search: Fetch,
        original: Block,
        block: Option<BodyId>,
    },
    // Stand on the fallen cleat and lift from that side of the step.
    Salvage {
        log: BodyId,
        block: BodyId,
        side: f32,
        /// Half the space the suit can occupy at takeoff.
        stance: f32,
    },
    FlyBase {
        log: BodyId,
    },
    // A second cut from the original log. The block is hardware for
    // the old step, never a third shelter in its own right.
    Brace {
        log: BodyId,
        step: BodyId,
        center: Vec2,
        /// On a tight ledge or with a reclaimed block, land on the step
        /// and work over this corner, back toward the approach.
        lip: Option<Vec2>,
        reclaimed: Option<Reclaim>,
        refuge: BodyId,
        watch_until: u64,
    },
    // A loose board on the cleat, leaving the plank available.
    Riser {
        log: BodyId,
        step: BodyId,
        cleat: BodyId,
        center: Vec2,
        lip: Vec2,
    },
    // Remember the last delivery until the pilot takes off.
    MoveStep {
        log: BodyId,
        source: Block,
        from: f32,
        goal: f32,
    },
}

#[derive(Clone, Copy)]
pub(super) struct Trip {
    stage: Stage,
    wood: BodyId,
    plan: Plan,
    site: Option<Block>,
    haul: Haul,
    from: f32,
    goal: f32,
    landing: Vec2,
    at: f32,
    started: u64,
    progress: (u64, f32),
    resting: u64,
    hand: Option<Vec2>,
    first_foothold: Option<f32>,
    /// Stays with this offcut through an unsuccessful search and one
    /// return. A replacement or a different job starts with no sighting.
    recall: Option<repair::Recall>,
}

/// Remember where to look for a missing step. A new digit still
/// needs a fresh landing check and its own runoff readings.
#[derive(Clone, Copy)]
pub(super) struct StepMark {
    wood: BodyId,
    log: BodyId,
    site: Block,
    at: f32,
    goal: f32,
}

impl Trip {
    /// The unliftable end left behind by a delivery to the workshop.
    pub(super) fn stump(self) -> Option<BodyId> {
        match self.plan {
            Plan::FlyBase { log } if self.stage == Stage::Delivered && self.site.is_none() => {
                Some(log)
            }
            _ => None,
        }
    }

    pub(super) fn floor_board(self, grove: &[Evergreen]) -> Option<LooseWood> {
        if self.stage != Stage::Delivered || self.site.is_some() {
            return None;
        }
        offcut(grove, self.wood)
    }

    /// A stuck log can leave the clean half behind. If there is room
    /// to carry it over the tip, set it down one haul farther along.
    /// Aim at the cut mark. The usual approach checks catch a shifted
    /// or missing piece before the hand can close.
    fn stand_trip(
        self,
        pilot: &Stranded,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
    ) -> Option<Self> {
        let Plan::PullTip { offcut, cut_at } = self.plan else {
            return None;
        };
        if self.site.is_some()
            || self.stage != Stage::Delivered
            || !matches!(pilot.place, Place::Floor(_))
        {
            return None;
        }
        let shop = pilot.workshop.as_ref()?;
        let way = self.way();
        let floor = pilot.layout.floor_y;
        let goal = self.at + way * HAUL;
        let landing = Vec2::new(cut_at + way * 2., floor);
        let end = goal + way * ROOM_BEYOND;
        let [left, right] = pilot.floor_span();
        let load = world.body_mass(offcut)?;
        let gravity = world.gravity().length();
        let energy = Carry::ascent_energy(
            goal - cut_at,
            0.,
            0.,
            gravity,
            load / world.body_mass(body())?,
        );
        let except = [body().entity, offcut.entity];
        if !(left..=right).contains(&end)
            || !(left..=right).contains(&landing.x)
            || !Carry::can_lift(load, gravity)
            || energy + flight::RESERVE > 1.
            || !pilot.reachable(world, landing)
            || around.wet(landing)
            || around.near_crow(landing, pilot.layout.pitch)
            || !shop.can_retrieve(pilot, world, around, offcut, goal)
            || !lane_clear(world, &except, cut_at, landing.x, floor, WALK_HEIGHT)
            || !lane_clear(
                world,
                &except,
                goal - way * ROOM_BEYOND,
                end,
                floor,
                WALK_HEIGHT,
            )
            || !lane_clear(
                world,
                &except,
                cut_at,
                end,
                floor + flight::CLEARANCE,
                Carry::RISE + 1.5 - flight::CLEARANCE,
            )
        {
            return None;
        }
        let mut trip = Self::pickup(offcut, cut_at, goal, landing, pilot.age);
        trip.plan = Plan::FlyBase { log: self.wood };
        Some(trip)
    }

    fn step_mark(self) -> Option<StepMark> {
        if !matches!(
            (self.stage, self.recall),
            (Stage::Delivered, _) | (Stage::Abandoned, Some(repair::Recall::Sheltered))
        ) {
            return None;
        }
        let (Plan::FlyBase { log } | Plan::Salvage { log, .. }) = self.plan else {
            return None;
        };
        Some(StepMark {
            wood: self.wood,
            log,
            site: self.site?,
            at: self.at,
            goal: self.goal,
        })
    }

    fn pickup(wood: BodyId, from: f32, goal: f32, landing: Vec2, started: u64) -> Self {
        Self {
            stage: Stage::Approaching,
            wood,
            plan: Plan::FirstPickup,
            site: None,
            haul: Haul::default(),
            from,
            goal,
            landing,
            at: from,
            started,
            progress: (started, from),
            resting: 0,
            hand: None,
            first_foothold: None,
            recall: None,
        }
    }

    fn needs_cut(&self) -> bool {
        matches!(self.plan, Plan::FirstPickup)
            || matches!(self.plan, Plan::Brace { log, .. } | Plan::Riser { log, .. } if log == self.wood)
    }

    fn cut(&self) -> Cut {
        match self.plan {
            Plan::Brace { step, .. } => Cut::Cleat(step),
            Plan::Riser { step, cleat, .. } => Cut::Riser { plank: step, cleat },
            _ if self.site.is_some() => Cut::Log(Crosscut::Quarter),
            _ => Cut::Log(Crosscut::Half),
        }
    }

    fn active(&self) -> bool {
        !matches!(self.stage, Stage::Delivered | Stage::Abandoned)
    }

    pub(super) fn diagnostics(self) -> ClockWoodTrip {
        let mm = |v: f32| (v * 1000.).round() as i32;
        let (cut_from, offcut) = match self.plan {
            Plan::FirstPickup | Plan::Retry => (None, None),
            Plan::Brace { log, .. } | Plan::Riser { log, .. } => {
                ((log != self.wood).then_some(log.entity.value()), None)
            }
            Plan::PullTip { offcut, .. } => (None, Some(offcut.entity.value())),
            Plan::Salvage { log, .. }
            | Plan::FindBase { log, .. }
            | Plan::MoveStep { log, .. }
            | Plan::FlyBase { log } => (Some(log.entity.value()), None),
        };
        ClockWoodTrip {
            stage: self.stage,
            entity: self.wood.entity.value(),
            cut_from,
            offcut,
            step_on: self.site.map(|block| block.key),
            from_milli: mm(self.from),
            goal_milli: mm(self.goal),
            at_milli: mm(self.at),
        }
    }

    fn way(&self) -> f32 {
        match self.plan {
            Plan::Salvage { side, .. } => side,
            // A reclaimed block can lie directly below the step.
            // The approach side determines how to carry it.
            Plan::Brace {
                center,
                lip: Some(lip),
                ..
            }
            | Plan::Riser { center, lip, .. } => (center.x - lip.x).signum(),
            _ => (self.goal - self.from).signum(),
        }
    }

    fn walk_clear(&self, world: &PhysicsWorld, floor: f32) -> bool {
        lane_clear(
            world,
            &[body().entity, self.wood.entity],
            self.at,
            self.goal + self.way() * ROOM_BEYOND,
            floor,
            WALK_HEIGHT,
        )
    }

    fn lift_clear(&self, world: &PhysicsWorld, floor: f32, start: f32) -> bool {
        let (mark, rise) = self.site.map_or((self.at + self.way() * HAUL, 0.), |site| {
            let height = match self.plan {
                Plan::Brace { lip: Some(lip), .. } | Plan::Riser { lip, .. } => lip.y,
                _ => site.feet.y,
            };
            (self.goal, height - floor)
        });
        // Exclude the work and its actual footing. The pilot may be
        // standing on the block at launch or the step during the survey.
        let except: &[PhysicsId] = match (self.plan, self.site) {
            (Plan::Salvage { block, .. }, _) => &[body().entity, self.wood.entity, block.entity],
            (
                Plan::Brace {
                    step,
                    reclaimed,
                    refuge,
                    ..
                },
                Some(site),
            ) if reclaimed.is_some() || step == refuge => &[
                body().entity,
                self.wood.entity,
                step.entity,
                site.ledge(),
                perch(),
            ],
            (Plan::Riser { step, cleat, .. }, Some(site)) => &[
                body().entity,
                self.wood.entity,
                step.entity,
                cleat.entity,
                site.ledge(),
                perch(),
            ],
            (Plan::Brace { step, .. }, Some(site)) => {
                &[body().entity, self.wood.entity, step.entity, site.ledge()]
            }
            _ => &[body().entity, self.wood.entity],
        };
        // The grip fixes which edge to climb past. A fallen pair may
        // have drifted beyond the landing mark. Check the full sweep
        // from takeoff to the edge and back in over the ledge.
        let way = self.way();
        let far = if matches!(self.plan, Plan::Salvage { .. }) && (self.at - mark) * way > 0. {
            self.at
        } else {
            mark
        };
        let end = far + way * ROOM_BEYOND;
        let height = rise + Carry::RISE + 1.5;
        if lane_clear(world, except, start, end, floor, height) {
            return true;
        }
        // On a lift from under the ledge the suit first gains height,
        // then crosses the bank and swings the load over the lip.
        if (self.at - start) * way <= ROOM_BEYOND || rise <= Carry::RISE {
            return false;
        }
        let (launch, back) = match self.plan {
            Plan::Salvage { block, stance, .. } => {
                // The pilot centers its boots on the block and climbs
                // away from it. Allow the same space for the hanging
                // step as at the lip. The wider swing happens up top.
                let Some(base) = world.motion(block) else {
                    return false;
                };
                (
                    self.at - way * step::EDGE_GAP,
                    base.position.x + way * stance,
                )
            }
            Plan::Brace {
                reclaimed: Some(_), ..
            } => (self.at - way * ROOM_BEYOND, end),
            _ => return false,
        };
        let bank = flight::CLEARANCE - FLOOR_GAP;
        let swing = rise - Carry::RISE;
        lane_clear(world, except, launch, back, floor, height)
            && lane_clear(world, except, start, back, floor + bank, height - bank)
            && lane_clear(world, except, start, end, floor + swing, height - swing)
    }

    fn can_cut(
        &self,
        world: &PhysicsWorld,
        grove: &[Evergreen],
        floor: f32,
        motion: BodyMotion,
    ) -> bool {
        // Only take the exposed end. The tip can be pulled under a
        // ceiling too low for the pack to carry the bare end away.
        let axis = Vec2::Y.rotate_radians(motion.angle);
        let toward_hand = axis.x * self.way();
        if !(self.needs_cut() || matches!(self.plan, Plan::Retry))
            || !resting(world, self.wood, motion)
        {
            return false;
        }
        let Some(piece) = grove
            .iter()
            .find_map(|tree| tree.offcut(world, self.wood, self.cut()))
        else {
            return false;
        };
        match self.plan {
            Plan::FirstPickup | Plan::Brace { .. } | Plan::Riser { .. } if toward_hand < -0.98 => {
                let launch = self.haul_to_launch();
                if let Some(x) = launch {
                    // The hand reaches under the bough. The short piece
                    // must clear the whole lane from the cut face, but
                    // only the pilot's side needs standing height.
                    let half = piece.length * 0.5 / self.cut().at().fraction();
                    let face = self.at - axis.x * half;
                    let shoulder =
                        face + self.way() * (HAND_OFFSET - engine_rapier::spaceling::RADIUS);
                    let except = [body().entity, self.wood.entity];
                    if !lane_clear(
                        world,
                        &except,
                        face,
                        x,
                        floor,
                        piece.width.max(piece.length) + FLOOR_GAP,
                    ) || !lane_clear(world, &except, shoulder, x, floor, WALK_HEIGHT)
                    {
                        return false;
                    }
                }
                Carry::can_lift(piece.mass.mass, world.gravity().length())
                    && self.lift_clear(world, floor, launch.unwrap_or(self.at))
            }
            // Leave a meter to haul so the shift in the tip's center
            // cannot put it in the delivery zone by itself.
            Plan::Retry if toward_hand > 0.98 => {
                (self.goal - self.at) * self.way() > 1. && self.walk_clear(world, floor)
            }
            _ => false,
        }
    }

    fn approach(&mut self, age: u64, at: f32) {
        self.stage = Stage::Approaching;
        self.hand = None;
        self.at = at;
        self.progress = (age, at);
    }

    fn rested(&mut self, still: bool) -> bool {
        self.resting = if still { self.resting + 1 } else { 0 };
        self.resting >= REST_TICKS
    }
}

pub(super) fn lane_clear(
    world: &PhysicsWorld,
    except: &[PhysicsId],
    from: f32,
    end: f32,
    floor: f32,
    height: f32,
) -> bool {
    world.current_cuboid_is_clear(
        Vec2::new((from + end) * 0.5, floor + height * 0.5),
        0.,
        Vec2::new((end - from).abs() * 0.5, height * 0.5 - FLOOR_GAP),
        CollisionGroups::ALL,
        except,
    )
}

fn solid(body: BodyId) -> ColliderId {
    ColliderId::new(body.entity, ColliderRole::PRIMARY, 0)
}

fn still(motion: BodyMotion) -> bool {
    motion.linear_velocity.length() < STILL_SPEED && motion.angular_velocity.abs() < 0.25
}

fn offcut(grove: &[Evergreen], wood: BodyId) -> Option<LooseWood> {
    grove
        .iter()
        .flat_map(Evergreen::offcuts)
        .find(|p| p.body == wood)
        .copied()
}

pub(super) fn resting(world: &PhysicsWorld, wood: BodyId, motion: BodyMotion) -> bool {
    still(motion)
        && world.surface_contacts(solid(wood)).any(|c| {
            canonical::ARENA_FLOOR.contains(&c.collider.entity.value()) && c.normal.y > 0.8
        })
}

impl Stranded {
    /// Draw the arm at the live joint even while walking or flying.
    /// An empty hand can still be working a tool or driving a peg.
    pub(crate) fn hand_pose(&self, world: Option<&PhysicsWorld>) -> Option<Vec2> {
        world
            .and_then(|physics| self.spaceling.grip(physics))
            .map(|grip| grip.point)
            .or_else(|| self.hand())
    }

    pub(super) fn hand(&self) -> Option<Vec2> {
        self.heavy_launch
            .as_ref()
            .and_then(|heavy| heavy.tool.hand())
            .or_else(|| self.launch.as_ref().and_then(|pad| pad.tool.hand()))
            .or_else(|| self.launch_prep.as_ref().and_then(|prep| prep.hand))
            .or_else(|| self.workshop.as_ref().and_then(|shop| shop.hand))
            .or_else(|| self.trip?.hand)
    }

    pub(crate) fn cutting(&self) -> Option<(BodyId, Vec2, f32, Crosscut)> {
        if let Some(cut) = self
            .workshop
            .as_ref()
            .and_then(workshop::Workshop::crosscut)
        {
            return Some(cut);
        }
        let trip = self.trip.filter(|t| t.stage == Stage::Cutting)?;
        let progress = (self.age - self.since) as f32 / CUT_TICKS as f32;
        Some((trip.wood, trip.hand?, progress, trip.cut().at()))
    }

    /// When the digits are out of reach the pilot may leave on foot.
    /// Check the actual piece, since it can move after the hand opens.
    pub(super) fn crosses_delivery(&self, world: &PhysicsWorld, step: f32) -> bool {
        let Some((low, high)) = self
            .trip
            .filter(|t| t.stage == Stage::Delivered)
            .and_then(|t| world.body_solid_bounds(t.wood))
        else {
            return false;
        };
        let suit = self.spaceling.spec();
        let offset = (low.x + high.x) * 0.5 - self.feet.x;
        high.y > self.feet.y
            && low.y < self.feet.y + 2. * suit.half_height()
            && offset * step > 0.
            && offset.abs() <= step.abs() + suit.radius + (high.x - low.x) * 0.5
    }

    /// Prefer hauling toward the middle. Leave room beyond the drop for
    /// the pilot's feet. Check a strip just above the floor up to a little
    /// over helmet height, ignoring the two bodies that will use it.
    fn route(
        &self,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        wood: BodyId,
        sites: &[Block],
    ) -> Option<Trip> {
        let motion = world.motion(wood)?;
        if !resting(world, wood, motion) {
            return None;
        }
        let [left, right] = self.floor_span();
        let floor = self.layout.floor_y;
        let from = motion.position.x;
        let inward = if from < 0. { 1. } else { -1. };
        let mut fallback = None;
        for way in [inward, -inward] {
            let goal = from + way * HAUL;
            let end = goal + way * ROOM_BEYOND;
            let landing = Vec2::new(from + way * 2., floor);
            if (left..=right).contains(&end)
                && around
                    .birds
                    .iter()
                    .flatten()
                    .all(|bird| bird.distance_to(landing) > BIRD_CLEAR * self.layout.pitch)
                && lane_clear(
                    world,
                    &[body().entity, wood.entity],
                    from,
                    end,
                    floor,
                    WALK_HEIGHT,
                )
            {
                let mut trip = Trip::pickup(wood, from, goal, landing, self.age);
                // A useful step can justify approaching from the other end.
                // Otherwise keep the original inward route.
                if Vec2::Y.rotate_radians(motion.angle).x * way < -0.98 {
                    trip.plan_step(world, around.grove, self, sites);
                    if trip.site.is_some() {
                        return Some(trip);
                    }
                }
                if sites.is_empty() {
                    return Some(trip);
                }
                fallback.get_or_insert(trip);
            }
        }
        fallback
    }

    /// Look when a normal pause ends, never on every tick of a visit.
    pub(super) fn seek_wood(&mut self, world: &mut PhysicsWorld, around: Surroundings<'_>) -> bool {
        if !around.floor || around.event.is_some() {
            return false;
        }
        if let Some(trip) = self.trip {
            if let Some(spare) = trip.stand_trip(self, world, around)
                && self.approach_wood(world, spare.landing, true)
            {
                self.trip = Some(spare);
                return true;
            }
            if self.resume_fitting(world, around, trip)
                || self.return_from_build(world, around, trip)
            {
                return true;
            }
            if self.improve_storage(world, around, trip) {
                return true;
            }
            if let Some(roof) = self.scout_shelter(world, around) {
                self.fly(Place::Block(roof));
                return true;
            }
            if let Some(relocation) = self.relocate_step(world, around) {
                self.shelter.attempted_move(relocation.wood);
                self.trip = Some(relocation);
                self.enter(Phase::Walking);
                return true;
            }
            return trip
                .step_mark()
                .is_some_and(|mark| self.repair_step(world, around, mark, None))
                || self.seek_pair(world, around);
        }
        let Some(trip) = self.pick_wood(world, around) else {
            return false;
        };
        self.send_for_wood(world, around, trip)
    }

    fn pick_wood(&self, world: &PhysicsWorld, around: Surroundings<'_>) -> Option<Trip> {
        let sites = self.shelter.step_sites(self.layout, around);
        around
            .grove
            .iter()
            .flat_map(|tree| tree.loose_segments(world))
            .filter_map(|wood| self.route(world, around, wood, &sites))
            .min_by(|a, b| {
                a.site.is_none().cmp(&b.site.is_none()).then_with(|| {
                    a.landing
                        .distance_to(self.feet)
                        .total_cmp(&b.landing.distance_to(self.feet))
                })
            })
    }

    /// A long pickup flight can stop on real ground halfway. The
    /// caller checks the first leg from the current or planned takeoff.
    pub(super) fn pickup_stop(
        &self,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        from_x: f32,
        landing: Vec2,
    ) -> Option<Vec2> {
        let stop = self.ground(world, around, (from_x + landing.x) * 0.5)?;
        (self.departure_energy(landing - stop) <= 1.
            && !around.wet(stop)
            && !around.near_crow(stop, self.layout.pitch))
        .then_some(stop)
    }

    fn send_for_wood(
        &mut self,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        trip: Trip,
    ) -> bool {
        let landing = trip.landing;
        // A low search flight can run straight into the fallen tree.
        // Climb via the other step or insist on a clear crossing.
        let low_search = matches!(trip.plan, Plan::FindBase { .. })
            && (self.feet.y - landing.y).abs() < flight::CLEARANCE;
        if low_search && self.stop_above_search(world, around, landing) {
            self.trip = Some(trip);
            return true;
        }
        // Split a long crossing at a real patch of floor where the pilot
        // can recharge. Only commit if both legs are within reach.
        let first = if self.reachable(world, landing) {
            landing
        } else {
            let Some(stop) = self.pickup_stop(world, around, self.feet.x, landing) else {
                return false;
            };
            if !self.reachable(world, stop) {
                return false;
            }
            stop
        };
        if !self.approach_wood(world, first, low_search) {
            return false;
        }
        self.trip = Some(trip);
        true
    }

    /// Called once the visitor has read the scene and the grove may be
    /// edited. An interruption on the last tick still cancels the cut.
    pub(crate) fn finish_cut(&mut self, world: &mut PhysicsWorld, grove: &mut [Evergreen]) {
        let Some(trip) = self.trip.as_mut().filter(|t| t.stage == Stage::Cutting) else {
            return;
        };
        if self.age - self.since < CUT_TICKS {
            return;
        }
        let log = trip.wood;
        let way = trip.way();
        let piece = world
            .motion(log)
            .filter(|&m| trip.can_cut(world, grove, self.layout.floor_y, m))
            .and_then(|_| {
                grove
                    .iter_mut()
                    .find_map(|tree| tree.split_log(world, log, trip.cut()))
            });
        let Some(piece) = piece else {
            return self.abandon_wood(world);
        };
        let at = if matches!(trip.plan, Plan::Retry) {
            // Keep the old mark and the original body, now a shorter tip.
            trip.plan = Plan::PullTip {
                offcut: piece.body,
                cut_at: world.motion(piece.body).unwrap().position.x,
            };
            world.motion(log).unwrap().position.x
        } else {
            if !matches!(trip.plan, Plan::Brace { .. } | Plan::Riser { .. }) {
                trip.plan = Plan::FlyBase { log };
            }
            trip.wood = piece.body;
            trip.from = world.motion(piece.body).unwrap().position.x;
            if trip.site.is_none() {
                trip.goal = trip.from + way * HAUL;
            }
            trip.from
        };
        // Wait for fresh contacts and a fresh reach check on the new piece.
        trip.approach(self.age, at);
        self.enter(Phase::Standing);
    }

    /// Flights skip the walking controller. Read back the actual grip and
    /// wood pose every step, including when the hand slips in the air.
    pub(super) fn track_load(&mut self, world: &mut PhysicsWorld) {
        if let Some(trip) = self.trip.as_mut().filter(|t| t.stage == Stage::Carrying) {
            if let Some(grip) = self.spaceling.grip(world)
                && grip.collider == solid(trip.wood)
                && let Some(motion) = world.motion(trip.wood)
                && self.age - trip.started < LIMIT
            {
                trip.at = motion.position.x;
                trip.hand = Some(grip.point);
                self.facing = grip.side;
            } else {
                self.abandon_wood(world);
            }
        }
    }

    /// A shower can catch the pilot between two roofs. Before the grip,
    /// step back onto the old footing. Once the wood is in hand, finish
    /// the crossing if the new ledge is still dry. All the usual reasons
    /// to divert in flight (a crow, a changing digit) still apply.
    pub(super) fn interrupt_work(
        &mut self,
        world: &mut PhysicsWorld,
        around: Surroundings<'_>,
    ) -> bool {
        if around.quiet_floor() {
            return false;
        }
        if around.raining() && around.rain_panels {
            if self.flight.is_some_and(|f| f.launched)
                && let Some(mut shop) = self.workshop.take()
            {
                shop.rain_on_crossing(self, world, around);
                self.workshop = Some(shop);
            }
            if self
                .workshop
                .as_ref()
                .is_some_and(|shop| shop.manages_exit(self, world, around))
            {
                return false;
            }
        } else if self
            .workshop
            .as_ref()
            .is_some_and(|shop| shop.manages_exit(self, world, around))
        {
            if let Some(shop) = &mut self.workshop {
                shop.evacuate();
            }
            return false;
        }
        if around.raining()
            && let Some(shop) = &mut self.workshop
        {
            shop.defer_pickup(self.age);
        }
        let mut step_back = false;
        if around.raining()
            && let Some(trip) = self.trip.as_mut()
            && let Some(site) = trip.site
        {
            // Work can stop when rain arrives. A pilot in midair
            // must finish braking onto a tread already pinned in place.
            if trip.stage == Stage::Climbing
                && matches!(trip.plan, Plan::Riser { .. })
                && self.perch == Some(site)
                && site.braced(world, trip.wood)
            {
                return false;
            }
            // A recovered step already over the lip can still be put
            // down. Let the boots settle into contact before judging
            // the height. On the return trip the mark is for tipping
            // the block, so aim for actual footing after letting go.
            step_back = match &mut trip.plan {
                Plan::MoveStep { .. } => trip.stage == Stage::Approaching,
                Plan::Salvage { .. } => {
                    trip.stage == Stage::Carrying && self.feet.y + LANDING_GAP < site.feet.y
                }
                Plan::Brace {
                    reclaimed: Some(work @ Reclaim::Collecting),
                    ..
                } if matches!(
                    trip.stage,
                    Stage::Carrying | Stage::Settling | Stage::Climbing | Stage::Fitting
                ) =>
                {
                    *work = Reclaim::Interrupted(self.age);
                    trip.stage == Stage::Carrying
                }
                _ => false,
            };
            // A recalled piece can arrive just as it starts raining.
            // Finish only over the dry mark, never out on the crossing.
            let arrived = matches!(trip.recall, Some(repair::Recall::Returning { .. }))
                && self.perch == Some(site)
                && self.feet.y + LANDING_GAP >= site.feet.y
                && (trip.at - trip.goal).abs() <= TOLERANCE;
            let placing = matches!(
                trip.stage,
                Stage::Carrying | Stage::Settling | Stage::Climbing
            ) && (arrived || self.shelter.steps().any(|(id, _)| id != trip.wood));
            if !step_back
                && !matches!(trip.plan, Plan::Brace { .. } | Plan::Riser { .. })
                && (matches!(trip.plan, Plan::MoveStep { .. }) || placing)
            {
                let mark = Vec2::new(trip.goal, site.feet.y);
                if around
                    .rain_step
                    .is_none_or(|rain| !site.wet_boot(rain, mark, 0.))
                {
                    return false;
                }
            }
        }
        self.abandon_work(world);
        step_back
    }

    pub(super) fn abandon_wood(&mut self, world: &mut PhysicsWorld) {
        let Some(trip) = self.trip.as_mut().filter(|trip| trip.active()) else {
            return;
        };
        trip.stage = Stage::Abandoned;
        trip.hand = None;
        self.spaceling.release_grip(world);
        if let Some(flight) = &mut self.flight {
            flight.carry = None;
        }
        if let Plan::MoveStep {
            log,
            source,
            from,
            goal,
        } = trip.plan
        {
            trip.plan = Plan::FlyBase { log };
            if self.perch == Some(source) && self.flight.is_none_or(|f| !f.launched) {
                // The pilot has only stepped aside. Keep the last delivery.
                // Ordinary support checks still apply on return.
                trip.site = Some(source);
                trip.from = from;
                trip.goal = goal;
                trip.stage = Stage::Delivered;
                self.place = Place::Block(source);
                self.flight = None;
                return self.settle(false, false);
            }
        }
        if matches!(self.phase, Phase::Walking | Phase::Standing) {
            if self.place.block().is_some() {
                self.settle(false, false);
            } else {
                self.pause_on_floor();
            }
        }
    }

    fn pick_up(&mut self, world: &mut PhysicsWorld, mut job: Trip, motion: BodyMotion) -> bool {
        if matches!(
            job.plan,
            Plan::Brace {
                reclaimed: Some(_),
                ..
            }
        ) && !self.can_reclaim(world, job, motion)
        {
            self.abandon_wood(world);
            return false;
        }
        if !self.spaceling.try_grip(world, solid(job.wood), self.facing) {
            self.abandon_wood(world);
            return false;
        }
        job.hand = self.spaceling.grip(world).map(|g| g.point);
        if matches!(
            job.plan,
            Plan::FlyBase { .. } | Plan::Brace { .. } | Plan::Riser { .. }
        ) && job.haul_to_launch().is_none()
        {
            job.stage = Stage::Carrying;
            self.lift(job);
        } else {
            job.stage = Stage::Pulling;
            job.haul = if matches!(job.plan, Plan::Retry) {
                Haul::retry()
            } else {
                Haul::default()
            };
            job.progress = (self.age, job.at);
        }
        self.trip = Some(job);
        true
    }

    pub(super) fn tend_wood(
        &mut self,
        world: &mut PhysicsWorld,
        snapshot: SpacelingSnapshot,
        around: Surroundings<'_>,
    ) -> bool {
        if self
            .trip
            .as_ref()
            .is_some_and(|t| t.active() && self.age - t.started >= LIMIT)
        {
            self.abandon_wood(world);
            return true;
        }
        // A missing piece is a reason to search. Once seen and selected
        // for pickup, it must remain in the world like any other load.
        if self.find_wood(world, &snapshot, around) {
            return true;
        }
        let Some(trip) = self.trip.as_mut().filter(|t| t.active()) else {
            return false;
        };
        let Some(motion) = world.motion(trip.wood) else {
            self.abandon_wood(world);
            return true;
        };
        trip.at = motion.position.x;
        let way = trip.way();
        self.facing = -way;
        match trip.stage {
            Stage::Approaching if matches!(trip.plan, Plan::MoveStep { .. }) => {
                let step = *trip;
                self.take_up_step(world, snapshot, step, motion, around);
            }
            Stage::Approaching | Stage::Dismantling => {
                if matches!(trip.plan, Plan::Salvage { .. }) {
                    if let Some(job) = self.work_seam(world, snapshot, around.grove) {
                        self.trip = Some(job);
                    } else {
                        self.abandon_wood(world);
                    }
                    return true;
                }
                let retry = matches!(trip.plan, Plan::Retry);
                let drift = if retry { MAX_ROLL } else { TOLERANCE };
                let recharge =
                    self.phase == Phase::Standing && self.place != Place::Floor(trip.landing);
                let wrong_side = (self.feet.x - trip.at) * way < 0.;
                if (trip.at - trip.progress.1).abs() > drift
                    || (wrong_side && !recharge)
                    || self.age - self.since > APPROACH_TICKS
                {
                    self.abandon_wood(world);
                    return true;
                }
                // A recharge stop can be short of the log. To land on
                // its far side the suit must be able to fly over the pile.
                if recharge {
                    let landing = trip.landing;
                    if !self.approach_wood(world, landing, wrong_side) {
                        self.abandon_wood(world);
                    }
                    return true;
                }
                if self.phase == Phase::Standing {
                    // A rolling log can pause on a corner. Wait for the
                    // hand reading to clear and for sustained floor contact.
                    let still = resting(world, trip.wood, motion);
                    let ready = if retry {
                        trip.rested(still && self.spaceling.grip_loss().is_none())
                    } else {
                        still
                    };
                    if self.still >= STAND_TICKS && ready {
                        trip.resting = 0;
                        self.enter(Phase::Walking);
                    }
                    return true;
                }
                let target = solid(trip.wood);
                let Some(point) = self
                    .spaceling
                    .grip_point(world, target, self.facing)
                    .filter(|_| snapshot.grounded())
                else {
                    self.control.walk = self.facing * APPROACH_PACE;
                    return true;
                };
                if retry && !trip.walk_clear(world, self.layout.floor_y) {
                    self.abandon_wood(world);
                } else if trip.can_cut(world, around.grove, self.layout.floor_y, motion) {
                    let mut cutting = *trip;
                    // The last moving digit may only have settled while
                    // the pilot was walking up to the wood.
                    if matches!(cutting.plan, Plan::FirstPickup) && cutting.site.is_none() {
                        let sites = self.shelter.step_sites(self.layout, around);
                        cutting.plan_step(world, around.grove, self, &sites);
                    }
                    cutting.hand = Some(point);
                    cutting.stage = Stage::Cutting;
                    self.trip = Some(cutting);
                    self.enter(Phase::Standing);
                } else if trip.site.is_some() && trip.needs_cut() {
                    // Don't turn a lost cutting opportunity into a long drag.
                    self.abandon_wood(world);
                } else {
                    let pickup = *trip;
                    self.pick_up(world, pickup, motion);
                }
            }
            Stage::Cutting => {
                trip.hand = self
                    .spaceling
                    .grip_point(world, solid(trip.wood), self.facing);
                if trip.hand.is_none() || !snapshot.grounded() || !resting(world, trip.wood, motion)
                {
                    self.abandon_wood(world);
                }
            }
            Stage::Carrying => {
                // The flight landed. Keep checking the footing while
                // walking the suspended load into its final position.
                match trip.release_walk(world, snapshot, self.spaceling.spec()) {
                    Some(0.) => {
                        self.spaceling.release_grip(world);
                        trip.hand = None;
                        trip.stage = Stage::Settling;
                        self.enter(Phase::Standing);
                    }
                    Some(walk) if self.age - self.since <= SETTLE_TICKS => {
                        self.control.walk = walk;
                    }
                    _ => self.abandon_wood(world),
                }
            }
            Stage::Pulling => {
                let grip = self.spaceling.grip(world);
                let slipped =
                    grip.is_none() && self.spaceling.grip_loss() == Some(GripLoss::Slipped);
                let stalled = grip.is_some_and(|g| g.motion == GripMotion::Stalled);
                // A slip may expose a different face. Give up a live grip
                // only if the near end can be cut free.
                if (slipped || stalled)
                    && snapshot.grounded()
                    && matches!(trip.plan, Plan::FirstPickup)
                {
                    let mut retry = Trip {
                        plan: Plan::Retry,
                        ..*trip
                    };
                    if slipped || retry.can_cut(world, around.grove, self.layout.floor_y, motion) {
                        self.spaceling.release_grip(world);
                        retry.approach(self.age, trip.at);
                        *trip = retry;
                        self.enter(Phase::Standing);
                        return true;
                    }
                }
                let Some(grip) = grip else {
                    self.abandon_wood(world);
                    return true;
                };
                trip.hand = Some(grip.point);
                if (trip.at - trip.progress.1) * way > 0.15 {
                    trip.progress = (self.age, trip.at);
                }
                let gap = trip.goal - trip.at;
                if let Some(x) = trip.haul_to_launch()
                    && (trip.at - x) * way >= 0.
                {
                    let load = *trip;
                    self.launch_after_pull(world, load, snapshot);
                } else if gap * way < 0.08 {
                    self.spaceling.release_grip(world);
                    trip.hand = None;
                    trip.stage = Stage::Settling;
                    self.enter(Phase::Standing);
                } else if self.age - trip.progress.0 > STUCK_TICKS {
                    self.abandon_wood(world);
                    return true;
                } else {
                    let reach = grip.point.distance_to(snapshot.motion.position);
                    self.control.walk = trip.haul.walk(grip.motion, reach, gap);
                }
            }
            Stage::Settling => {
                if trip.rested(trip.supported(world, motion)) {
                    if trip.site.is_some() {
                        if !snapshot.grounded() {
                            self.abandon_wood(world);
                            return true;
                        }
                        if let Plan::Riser { step, .. } = trip.plan
                            && snapshot
                                .support
                                .is_some_and(|foot| foot.collider == solid(step))
                        {
                            trip.resting = 0;
                            trip.stage = Stage::Fitting;
                            self.enter(Phase::Standing);
                        } else {
                            self.start_climb();
                        }
                        return true;
                    }
                    trip.stage = Stage::Delivered;
                    // Try to leave by jetpack before resuming floor walks.
                    self.walks = 0;
                    self.pause_on_floor();
                } else if self.age - self.since > SETTLE_TICKS {
                    self.abandon_wood(world);
                    return true;
                }
            }
            Stage::Climbing => self.climb_step(world, snapshot, motion, around.grove),
            Stage::Aligning => {
                if !self.align_step(world, snapshot, around.grove) {
                    self.abandon_wood(world);
                }
            }
            Stage::Fitting if matches!(trip.plan, Plan::Riser { .. }) => {
                self.fit_riser(world, snapshot, around.grove)
            }
            Stage::Fitting => self.fit_cleat(world, around.grove),
            Stage::Delivered | Stage::Abandoned => unreachable!(),
        }
        true
    }
}
