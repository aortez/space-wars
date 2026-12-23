//! A delivered block on the bank can hold a small engine. Leave the
//! digit steps alone. Work only in quiet weather, with a clear path back.
mod freight;
mod house;
mod sled;
mod turn;

use super::*;
use engine_common::ClockWorkshop;
pub(super) use engine_common::ClockWorkshopStage as Stage;
use engine_rapier::{
    spaceling::{
        grip::HAND_OFFSET,
        jetpack,
        joinery::{SledRun, TestStand},
    },
    thruster::Thruster,
    world::{JointId, JointRole},
};

const SET_PIN: u64 = SECOND;
const SET_CLAMP: u64 = 3 * SECOND / 10;
const TEST: u64 = SECOND / 2;
const RETREAT: f32 = 2.5;
/// Allow for the slow approach, clamp, retreat and proof burn.
const FINISH: u64 = 5 * SECOND;

pub(crate) struct Workshop {
    pub jet: Thruster,
    /// The spot where the pilot left its pod. The part can roll away.
    mark: f32,
    /// Where to resume the search after touching down to recharge.
    after_stop: Option<Vec2>,
    pub(super) stage: Stage,
    pub stand: Option<TestStand>,
    started: u64,
    since: u64,
    steady: u64,
    pub(super) hand: Option<Vec2>,
    /// Angle of the casing when the pilot took the turning grip.
    turn_from: f32,
    pub fired: u64,
    pub last_pulse: Option<u64>,
    /// Last time the minute digit changed in sight of the pilot.
    pub(super) last_minute: Option<u64>,
    delivery: Option<freight::Delivery>,
    house: Option<Box<house::House>>,
    run: Option<SledRun>,
    travel_mm: Option<i32>,
}

impl Workshop {
    pub(super) fn new(jet: Thruster, world: &PhysicsWorld) -> Self {
        let mark = world
            .motion(jet.body())
            .expect("newly released jet")
            .position
            .x;
        Self {
            jet,
            mark,
            after_stop: None,
            stage: Stage::Loose,
            stand: None,
            started: 0,
            since: 0,
            steady: 0,
            hand: None,
            turn_from: 0.,
            fired: 0,
            last_pulse: None,
            run: None,
            last_minute: None,
            delivery: None,
            house: None,
            travel_mm: None,
        }
    }

    pub(super) fn diagnostics(&self, age: u64) -> ClockWorkshop {
        ClockWorkshop {
            stage: self.stage,
            engine: self.jet.body().entity.value(),
            timber: self.stand.map(|s| s.timber.body.entity.value()),
            remaining_ms: (self.jet.remaining() * 1000.).round() as u16,
            firing: self.last_pulse == Some(age),
            travel_mm: self.travel_mm,
            delivery: self.delivery.as_ref().map(freight::Delivery::diagnostics),
        }
    }

    fn enter(&mut self, stage: Stage, age: u64) {
        self.stage = stage;
        self.since = age;
        self.reset_action();
    }

    fn reset_action(&mut self) {
        self.steady = 0;
        self.hand = None;
    }

    fn ready(&mut self, still: bool, ticks: u64) -> bool {
        self.steady = if still { self.steady + 1 } else { 0 };
        self.steady >= ticks
    }

    fn active(&self) -> bool {
        !matches!(
            self.stage,
            Stage::Loose
                | Stage::Tested
                | Stage::AwaitingLedge
                | Stage::AwaitingPickup
                | Stage::Away
                | Stage::Parked
                | Stage::Stopped
        )
    }

    // Both the proof burn and launch need a steady operator behind
    // the motor. Give the pilot a second to watch the settled rig.
    fn clear_of_exhaust(&mut self, pilot: &mut Stranded, edge: f32, side: f32) -> bool {
        let dx = edge - side * RETREAT - pilot.feet.x;
        let near = dx.abs() < 0.1;
        if !near && pilot.phase != Phase::Walking {
            pilot.enter(Phase::Walking);
        }
        pilot.control.walk = (dx * 1.4).clamp(-0.45, 0.45);
        if near && pilot.phase != Phase::Standing {
            pilot.enter(Phase::Standing);
        }
        self.ready(near && pilot.still >= STAND_TICKS, SECOND)
    }

    // Even a short powered run must allow for the full half-second.
    fn time_to_fire(&self, age: u64) -> bool {
        age - self.started + TEST <= scavenging::LIMIT
    }

    /// Aim a meter past the remembered location to leave the hand
    /// room to lower. If the far side is unsafe or out of range, approach
    /// from the near side and allow one recharge on the way there.
    fn pickup(
        &self,
        pilot: &Stranded,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        from: Vec2,
    ) -> Option<(Vec2, Option<Vec2>)> {
        let side = (from.x - self.mark).signum();
        let far = Vec2::new(self.mark - side, pilot.layout.floor_y);
        if pilot.safe_workshop_spot(far, around) && pilot.departure_energy(far - from) <= 1. {
            return Some((far, None));
        }
        let landing = Vec2::new(self.mark + side, pilot.layout.floor_y);
        if !pilot.safe_workshop_spot(landing, around) {
            return None;
        }
        if pilot.departure_energy(landing - from) <= 1. {
            return Some((landing, None));
        }
        let stop = pilot.pickup_stop(world, around, from.x, landing)?;
        let first = pilot.departure_energy(stop - from);
        if first > 1. {
            return None;
        }
        // A recharge stop buys range, but the pilot still has to walk
        // the engine back. Budget for accelerating and braking on each
        // leg, one second to find a grip, and just one landing reserve.
        let charge = first - flight::RESERVE + pilot.departure_energy(landing - stop);
        let recharge = (charge - 1.).max(0.) * jetpack::RECHARGE_SECONDS;
        let fly = (landing.x - from.x).abs() / jetpack::AIR_SPEED
            + 2. * jetpack::AIR_SPEED / jetpack::AIR_ACCELERATION;
        let walk = (self.mark - from.x).abs() / pilot.spaceling.spec().walk_speed;
        let budget = (scavenging::LIMIT - SET_PIN - SECOND - FINISH) as f32 * DT;
        (fly + recharge + walk <= budget).then_some((stop, Some(landing)))
    }

    /// Check the trip back to the pod before committing either the
    /// timber or a second flight to collect it.
    pub(super) fn can_retrieve(
        &self,
        pilot: &Stranded,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        wood: BodyId,
        at: f32,
    ) -> bool {
        let side = (at - self.mark).signum();
        let from = Vec2::new(at, pilot.layout.floor_y);
        self.stage == Stage::Loose
            && world.contains_body(self.jet.body())
            && (self.mark - at).abs() >= RETREAT + 1.
            && self.pickup(pilot, world, around, from).is_some()
            && scavenging::lane_clear(
                world,
                &[body().entity, self.jet.body().entity, wood.entity],
                self.mark - side * 1.5,
                at,
                from.y,
                scavenging::WALK_HEIGHT,
            )
    }

    fn plan(
        &self,
        pilot: &Stranded,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        suit: SpacelingSnapshot,
    ) -> Option<TestStand> {
        let timber = pilot.trip?.floor_board(around.grove)?;
        let support = suit.support?.collider;
        let at = world.motion(timber.body)?.position.x;
        if !around.floor_surface(support)
            || !self.can_retrieve(pilot, world, around, timber.body, at)
        {
            return None;
        }
        let id = self.jet.body().entity;
        Some(TestStand {
            timber,
            support,
            foot: JointId::new(id, JointRole::new(1)),
            clamp: JointId::new(id, JointRole::PRIMARY),
        })
    }

    /// Search the last known location. Once within sight,
    /// approach the nozzle end so that it hangs above the pressure vessel.
    fn fetch(
        &mut self,
        pilot: &mut Stranded,
        world: &mut PhysicsWorld,
        suit: SpacelingSnapshot,
        bench: TestStand,
        around: Surroundings<'_>,
    ) -> Option<()> {
        let floor = pilot.layout.floor_y;
        let id = self.jet.collider();
        let spotted = !pilot
            .spaceling
            .visible_material(world, |c| c == id)
            .is_empty();
        if !spotted {
            let dx = self.mark - pilot.feet.x;
            if dx.abs() < 0.1
                || dx.abs() > 3.
                || !pilot.safe_workshop_spot(Vec2::new(self.mark, floor), around)
            {
                return None;
            }
            pilot.facing = dx.signum();
            if pilot.phase != Phase::Walking {
                pilot.enter(Phase::Walking);
            }
            pilot.control.walk = dx.clamp(-0.35, 0.35);
            return Some(());
        }
        let motion = world.motion(self.jet.body())?;
        let axis = Vec2::from_radians(motion.angle);
        if axis.x.abs() < 0.95 {
            return self.tip_for_pickup(pilot, world, suit, bench, motion, around);
        }
        let side = axis.x.signum();
        let gap = (motion.position.x - pilot.feet.x) * side;
        if gap < 0.25 {
            let landing = Vec2::new(motion.position.x - 1.1 * side, floor);
            let clear = pilot.safe_workshop_spot(landing, around)
                && scavenging::lane_clear(
                    world,
                    &[body().entity],
                    landing.x - 0.4,
                    landing.x + 0.4,
                    floor,
                    1.4,
                );
            return (clear && pilot.approach_wood(world, landing, true)).then_some(());
        }
        pilot.facing = side;
        if pilot.phase != Phase::Walking {
            pilot.enter(Phase::Walking);
        }
        if gap <= 0.64 && suit.grounded() {
            let x = world.motion(bench.timber.body)?.position.x;
            // With the nozzle toward the bench, the grip will trail
            // the pilot. Check space to hop over and work from that side.
            if (x - pilot.feet.x) * side < 0.
                && !scavenging::lane_clear(
                    world,
                    &[body().entity, bench.timber.body.entity],
                    x + side * 1.75,
                    x - side * 3.25,
                    floor,
                    3.2,
                )
            {
                return None;
            }
            if pilot.spaceling.try_grip(world, id, side) {
                self.enter(Stage::Carrying, pilot.age);
                self.hand = Some(pilot.spaceling.grip(world)?.point);
                return Some(());
            }
        }
        pilot.control.walk = side * (gap - 0.54).clamp(0.04, 0.35);
        Some(())
    }

    // A long return may need a faster walk while the way is clear.
    fn haul_walk(&self, pilot: &Stranded, dx: f32, reserve: u64) -> f32 {
        let left = scavenging::LIMIT - (pilot.age - self.started);
        let ticks = left.saturating_sub(reserve).max(1);
        let distance = (dx.abs() - RETREAT).max(0.);
        let speed = distance * SECOND as f32 / ticks as f32;
        let pace = (speed / pilot.spaceling.spec().walk_speed).clamp(0.6, 1.);
        (dx * 1.4).clamp(-pace, pace)
    }

    fn carry(
        &mut self,
        pilot: &mut Stranded,
        world: &mut PhysicsWorld,
        bench: TestStand,
        left: f32,
        right: f32,
    ) -> Option<()> {
        let grip = pilot.spaceling.grip(world)?;
        if grip.collider != self.jet.collider() {
            return None;
        }
        self.hand = Some(grip.point);
        let side = grip.side;
        pilot.facing = side;
        if pilot.phase != Phase::Walking {
            pilot.enter(Phase::Walking);
        }
        let (edge, far) = if side > 0. {
            (left, right)
        } else {
            (right, left)
        };
        if side * (edge - pilot.feet.x) < 0. {
            // Walk backwards to the bench, then lift the load over
            // the wood. Keep the same hand closed throughout.
            let dx = far + side * 1.15 - pilot.feet.x;
            if dx.abs() > 0.12 {
                // Allow time to steady the load, fly across the block
                // and settle on the floor before the final approach.
                pilot.control.walk = self.haul_walk(pilot, dx, FINISH + 3 * SECOND);
            } else {
                let landing = Vec2::new(edge - side * 1.35, pilot.layout.floor_y);
                pilot.start_flight(Place::Floor(landing), Some(jetpack::Carry::default()));
            }
            return Some(());
        }
        // A light push with the hand against the side of the
        // pegged timber turns the suspended engine nozzle up.
        let dx = edge - side * (HAND_OFFSET - 0.01) - pilot.feet.x;
        pilot.control.walk = self.haul_walk(pilot, dx, FINISH);
        if self.ready(bench.fits(&pilot.spaceling, world, &self.jet), SET_CLAMP) {
            if !bench.mount(&mut pilot.spaceling, world, &self.jet) {
                return None;
            }
            self.enter(Stage::Retreating, pilot.age);
        }
        Some(())
    }

    fn work(
        &mut self,
        pilot: &mut Stranded,
        world: &mut PhysicsWorld,
        suit: SpacelingSnapshot,
        around: Surroundings<'_>,
    ) -> Option<()> {
        let bench = self.stand?;
        let age = pilot.age;
        if matches!(
            self.stage,
            Stage::Milling
                | Stage::Gathering
                | Stage::Securing
                | Stage::Building
                | Stage::Inside
                | Stage::Evacuating
                | Stage::Returning
        ) {
            return self.build(pilot, world, around);
        }
        if age - self.started > scavenging::LIMIT
            || !around.quiet_floor()
            || !matches!(pilot.place, Place::Floor(_))
            || !world.contains_body(self.jet.body())
        {
            return None;
        }
        if self.converting() {
            return self.work_on_sled(pilot, world, suit, bench, around);
        }
        if self.stage != Stage::Pinning && !bench.anchored(world) {
            return None;
        }
        let (left, right) = world.body_solid_bounds(bench.timber.body)?;
        match self.stage {
            Stage::Pinning => {
                pilot.facing = (0.5 * (left.x + right.x) - pilot.feet.x).signum();
                self.hand = bench.fastening_point(&pilot.spaceling, world, pilot.facing);
                if self.hand.is_none() {
                    // The block can settle just beyond arm's reach. Step in
                    // from the landing spot and start the pin again at rest.
                    let edge = if pilot.facing > 0. { left.x } else { right.x };
                    let gap = (edge - pilot.feet.x) * pilot.facing;
                    if !suit.grounded() || gap > 1. || age - self.started >= 3 * SECOND {
                        return None;
                    }
                    if pilot.phase != Phase::Walking {
                        pilot.enter(Phase::Walking);
                    }
                    pilot.control.walk = pilot.facing * (gap - 0.32).clamp(0., 0.15);
                    self.since = age;
                    return Some(());
                }
                if pilot.phase != Phase::Standing {
                    pilot.enter(Phase::Standing);
                }
                if age - self.since >= SET_PIN {
                    let (first, next) = self.pickup(pilot, world, around, pilot.feet)?;
                    if !bench.fasten(&pilot.spaceling, world, pilot.facing)
                        || !pilot.approach_wood(world, first, true)
                    {
                        return None;
                    }
                    self.after_stop = next;
                    self.enter(Stage::Fetching, age);
                }
            }
            Stage::Fetching => {
                if let Some(landing) = self.after_stop.take() {
                    if !suit.grounded()
                        || !pilot.reachable(world, landing)
                        || !pilot.safe_workshop_spot(landing, around)
                        || !pilot.approach_wood(world, landing, true)
                    {
                        return None;
                    }
                } else {
                    self.fetch(pilot, world, suit, bench, around)?;
                }
            }
            Stage::Tipping => self.turn(pilot, world, None)?,
            Stage::Carrying => self.carry(pilot, world, bench, left.x, right.x)?,
            Stage::Retreating => {
                let side = pilot.facing;
                let edge = if side > 0. { left.x } else { right.x };
                if !bench.secured(world, &self.jet) {
                    return None;
                }
                if self.clear_of_exhaust(pilot, edge, side) && self.time_to_fire(age) {
                    self.enter(Stage::Firing, age);
                }
            }
            Stage::Firing => {
                if !bench.secured(world, &self.jet) {
                    return None;
                }
                if self.fired >= TEST {
                    // The first survey guided the fetch. Retire it until
                    // the pilot inspects the actual mount and bank.
                    self.delivery = None;
                    self.enter(Stage::Tested, age);
                    pilot.pause_on_floor();
                }
            }
            _ => unreachable!(),
        }
        Some(())
    }
}

impl Stranded {
    fn safe_workshop_spot(&self, at: Vec2, around: Surroundings<'_>) -> bool {
        let [low, high] = self.floor_span();
        (low..=high).contains(&at.x) && !around.wet(at) && !around.near_crow(at, self.layout.pitch)
    }

    pub(super) fn tend_workshop(
        &mut self,
        world: &mut PhysicsWorld,
        suit: SpacelingSnapshot,
        around: Surroundings<'_>,
    ) -> bool {
        let Some(shop) = &self.workshop else {
            return false;
        };
        let free = self.phase == Phase::Standing && self.age >= self.until && around.quiet_floor();
        if free && shop.stage == Stage::Away && self.trip.is_some_and(|t| t.stump().is_some()) {
            let mut shop = self.workshop.take().expect("a remembered house");
            let going = shop.return_home(self, world, around).is_some();
            self.workshop = Some(shop);
            return going;
        }
        if free && matches!(shop.stage, Stage::AwaitingLedge | Stage::AwaitingPickup) {
            let mut shop = self.workshop.take().expect("loaded sled");
            let going = shop.revisit(self, world, around).is_some();
            self.workshop = Some(shop);
            return going;
        }
        let idle = free && matches!(self.place, Place::Floor(_));
        let plan = if idle && shop.stage == Stage::Loose {
            shop.plan(self, world, around, suit)
        } else {
            None
        };
        let order = if idle && shop.stage == Stage::Tested {
            shop.plan_conversion(self, world, around)
        } else {
            None
        };
        if plan.is_none() && order.is_none() && !shop.active() {
            return false;
        }
        // The job can direct the suit and launch a flight.
        let mut shop = self.workshop.take().expect("a released jet");
        if let Some(stand) = plan {
            shop.delivery = freight::Delivery::plan(self, world, around, stand, None, None);
            shop.stand = Some(stand);
            shop.started = self.age;
            shop.enter(Stage::Pinning, self.age);
        } else if let Some(order) = order {
            match order {
                sled::Order::Tread(job) => shop.delivery = Some(job),
                sled::Order::Shelter(house) => {
                    shop.delivery = None;
                    shop.house = Some(house);
                }
            }
            shop.started = self.age;
            shop.enter(Stage::Unclamping, self.age);
        }
        let ongoing = shop.work(self, world, suit, around).is_some();
        let leaving = matches!(
            shop.stage,
            Stage::Evacuating | Stage::Building | Stage::Returning
        );
        self.workshop = Some(shop);
        if !ongoing {
            self.interrupt_workshop(world);
            if leaving && !suit.grounded() {
                self.finish_exit(world, around);
            }
        }
        true
    }

    /// Loaded flights skip the walking controller. A slipping grip
    /// must still release the load and cancel the job in midair.
    pub(super) fn track_engine(&mut self, world: &mut PhysicsWorld) {
        if let Some(work) = &mut self.workshop
            && work.stage == Stage::Carrying
        {
            if let Some(grip) = self.spaceling.grip(world)
                && grip.collider == work.jet.collider()
            {
                work.hand = Some(grip.point);
                self.facing = grip.side;
            } else {
                self.interrupt_workshop(world);
            }
        }
    }

    pub(super) fn interrupt_workshop(&mut self, world: &mut PhysicsWorld) {
        let Some(shop) = self.workshop.as_mut().filter(|s| s.active()) else {
            return;
        };
        // Only the temporary test stand comes apart on interruption.
        // The grove owns any peg the builder put through a block.
        if shop.house.is_none()
            && !shop.converting()
            && let Some(stand) = shop.stand
            && !stand.secured(world, &shop.jet)
        {
            world.remove_connection(stand.foot);
        }
        let next = if shop.interrupt_replacement() {
            Stage::Away
        } else {
            Stage::Stopped
        };
        shop.clear_mill_landing();
        shop.enter(next, self.age);
        self.spaceling.release_grip(world);
        if let Some(flight) = &mut self.flight {
            flight.carry = None;
        }
        if matches!(self.phase, Phase::Standing | Phase::Walking) {
            self.pause_on_floor();
        }
    }

    /// Check again at the step boundary. Another event may have
    /// started, or a joint broken, since the decision to fire.
    pub(super) fn run_engine(&mut self, world: &mut PhysicsWorld, around: Surroundings<'_>) {
        let Some(shop) = self.workshop.as_mut() else {
            return;
        };
        let ready = around.quiet_floor() && self.still >= STAND_TICKS;
        let fired = match shop.stage {
            Stage::Firing => {
                ready
                    && shop.fired < TEST
                    && shop.stand.is_some_and(|stand| {
                        stand.test_fire(&self.spaceling, world, &mut shop.jet, DT) > 0.
                    })
            }
            Stage::Driving => {
                ready
                    && shop
                        .run
                        .is_some_and(|run| run.fire(&self.spaceling, world, &mut shop.jet, DT) > 0.)
            }
            _ => return,
        };
        if fired {
            shop.last_pulse = Some(self.age + 1);
            shop.fired += 1;
        } else {
            self.interrupt_workshop(world);
        }
    }
}
