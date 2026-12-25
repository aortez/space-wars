//! Carry the plank from the saw if possible. Otherwise send the sled
//! to a clear pickup at the foot of the climb. Keep the mark fixed.
mod survey;

use super::*;
use crate::evergreen::Evergreen;
use engine_common::{ClockPlankDelivery, ClockPlankRoute as Route};
use engine_rapier::{
    navigation::{ArrivalCriteria, GoalOutcome, GoalProgress, NavigationGoal, NavigationSample},
    spaceling::joinery::{PLANK_THICKNESS, PlankCut},
    tree::LooseWood,
};

pub(super) struct Delivery {
    pub(super) plank: LooseWood,
    start: Vec2,
    site: Block,
    route: Route,
    pickup: Vec2,
    target: NavigationGoal,
    progress: GoalProgress,
    error_mm: Option<i32>,
}

impl Delivery {
    pub(super) fn direct(&self) -> bool {
        self.route == Route::Direct
    }

    pub(super) fn reset_dwell(&mut self) {
        self.progress = GoalProgress::default();
        self.error_mm = None;
    }

    pub(super) fn present(&self, layout: Layout, around: Surroundings<'_>) -> bool {
        blocks(layout, around.surfaces).contains(&self.site)
    }

    pub(super) fn safe(&self, layout: Layout, around: Surroundings<'_>) -> bool {
        !around.near_crow(self.pickup, layout.pitch)
            && !around.near_crow(self.site.feet, layout.pitch)
            && !around.wet(self.pickup)
    }

    pub(super) fn diagnostics(&self) -> ClockPlankDelivery {
        ClockPlankDelivery {
            route: self.route,
            site: self.site.key,
            plank: self.plank.body.entity.value(),
            target_mm: (self.target.position.x * 1000.).round() as i32,
            pickup_mm: (self.pickup.x * 1000.).round() as i32,
            error_mm: self.error_mm,
        }
    }

    pub(super) fn direction(&self) -> f32 {
        (self.pickup.x - self.target.position.x).signum()
    }

    /// Keep the signed miss relative to the original pickup. If the
    /// load comes off the deck, its last reading is no longer valid.
    fn sample(&mut self, world: &PhysicsWorld, run: SledRun) -> Option<NavigationSample> {
        let sample = run.load_sample(world);
        self.error_mm = sample.map(|s| {
            ((s.position.x - self.target.position.x) * self.direction() * 1000.).round() as i32
        });
        sample
    }

    /// Recheck the load on landing and until the hand actually closes.
    fn ready(&mut self, world: &PhysicsWorld, run: SledRun, jet: &Thruster) -> bool {
        self.sample(world, run)
            .is_some_and(|s| self.target.qualifies(s))
            && self.resting(world, run, jet)
    }

    fn resting(&self, world: &PhysicsWorld, run: SledRun, jet: &Thruster) -> bool {
        match self.route {
            Route::Direct => run.at_start(world, jet),
            Route::Sled => run.parked(world, jet),
        }
    }

    pub(super) fn unload(
        &mut self,
        pilot: &mut Stranded,
        world: &mut PhysicsWorld,
        run: SledRun,
        jet: &Thruster,
        bench: TestStand,
        around: Surroundings<'_>,
    ) -> Option<Stage> {
        if !self.ready(world, run, jet) {
            return None;
        }
        if !self.present(pilot.layout, around) {
            pilot.pause_on_floor();
            return Some(Stage::AwaitingPickup);
        }
        let side = self.direction();
        pilot.facing = -side;
        let dx = self.pickup.x - pilot.feet.x;
        if dx.abs() > 0.01 {
            if pilot.phase != Phase::Walking {
                pilot.enter(Phase::Walking);
            }
            pilot.control.walk = (1.4 * dx).clamp(-0.15, 0.15);
        } else if pilot.phase != Phase::Standing {
            pilot.enter(Phase::Standing);
        } else if pilot.still >= STAND_TICKS {
            if pilot.spaceling.snapshot(world)?.support?.collider != bench.support {
                return None;
            }
            self.check_takeoff(pilot, world, self.site)?;
            pilot.take_plank(world, self.site, self.plank.body, self.pickup)?;
            return Some(Stage::Parked);
        }
        Some(Stage::Unloading)
    }

    pub(super) fn drive(
        &mut self,
        pilot: &mut Stranded,
        world: &PhysicsWorld,
        run: SledRun,
        jet: &Thruster,
        stage: Stage,
    ) -> Option<Stage> {
        let sample = self.sample(world, run)?;
        self.progress.observe(pilot.age, self.target, sample).ok()?;
        match self.progress.outcome {
            Some(GoalOutcome::Arrived) => {
                if !self.resting(world, run, jet) {
                    return None;
                }
                pilot.pause_on_floor();
                Some(Stage::AwaitingPickup)
            }
            Some(GoalOutcome::Deadline) => None,
            None if stage == Stage::Driving
                && (jet.remaining() <= 0.
                    || run.should_coast(world, self.target.position, world.gravity(), DT)?) =>
            {
                Some(Stage::Coasting)
            }
            None => Some(stage),
        }
    }
}

impl Workshop {
    /// The operator is now clear of the exhaust. A stationary pickup
    /// uses the same load, footing and dwell checks as a powered one.
    pub(super) fn dispatch(
        &mut self,
        pilot: &mut Stranded,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        bench: TestStand,
    ) -> Option<()> {
        let time_to_fire = self.time_to_fire(pilot.age);
        let job = self.delivery.as_mut()?;
        let staged = match self.run {
            Some(run) if run.at_start(world, &self.jet) => run,
            Some(_) => return None,
            None => bench.staged(&pilot.spaceling, world, &self.jet, job.plank)?,
        };
        // A shove during the retreat must not redefine the starting
        // mark, even on the first inspection after the cut.
        let start = NavigationGoal {
            position: job.start,
            ..job.target
        };
        if !start.qualifies(staged.load_sample(world)?) {
            return None;
        }
        self.run = Some(staged);
        let route = if job.present(pilot.layout, around) {
            job.resurvey(pilot, world, around, job.site, staged)
        } else {
            None
        };
        let Some(route) = route else {
            job.reset_dwell();
            self.enter(Stage::AwaitingLedge, pilot.age);
            pilot.pause_on_floor();
            return Some(());
        };
        if !job.direct() || !route.direct() {
            *job = route;
        }
        if job.direct() {
            let next = job.drive(pilot, world, staged, &self.jet, self.stage)?;
            if next != self.stage {
                self.enter(next, pilot.age);
            }
        } else {
            // The route can change right up to ignition. A hand lift
            // needs time for its dwell alone.
            if !time_to_fire {
                return None;
            }
            self.run = Some(bench.launch(&pilot.spaceling, world, &self.jet, Some(job.plank))?);
            self.travel_mm = Some(0);
            self.enter(Stage::Driving, pilot.age);
        }
        Some(())
    }

    /// Look again at the end of a pause. If the minute digit is about
    /// to turn, leave the load on the sled. Return when a fresh, covered
    /// ledge offers the same takeoff, even if it belongs to another glyph.
    pub(super) fn revisit(
        &mut self,
        pilot: &mut Stranded,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
    ) -> Option<()> {
        let delivery = self.delivery.as_mut()?;
        let wood = delivery.plank.body;
        let side = delivery.direction();
        let run = self.run?;
        let waiting = self.stage == Stage::AwaitingLedge;
        let in_place = if waiting {
            run.at_start(world, &self.jet)
        } else {
            delivery.ready(world, run, &self.jet)
        };
        if !in_place
            || pilot
                .trip
                .and_then(|t| t.floor_board(around.grove))
                .is_none_or(|w| w.body != wood)
        {
            self.enter(Stage::Stopped, pilot.age);
            return None;
        }
        if usize::from(delivery.site.key[0]) == DIGIT_SLOT_COUNT - 1
            && let Some(changed) = self.last_minute
            && (45 * SECOND..60 * SECOND).contains(&(pilot.age - changed))
        {
            return None;
        }
        let site = blocks(pilot.layout, around.surfaces)
            .into_iter()
            .find(|b| b.key == delivery.site.key && b.covered)?;
        // Before a motor pulse the pilot can still change its mind.
        // After launch a new ledge has to fit the original pickup mark.
        let alternative = if self.travel_mm.is_none() {
            Some(delivery.resurvey(pilot, world, around, site, run)?)
        } else {
            delivery.check_takeoff(pilot, world, site)?;
            None
        };
        let job = alternative.as_ref().unwrap_or(delivery);
        let half = job.plank.half.x.max(job.plank.half.y);
        let (land, next) = if waiting || (delivery.direct() && !job.direct()) {
            // Return to the controls. Check the rig, runway and exhaust
            // afresh, including after a change from a lift to a launch.
            let deck = world.motion(self.stand?.timber.body)?.position;
            (
                Vec2::new(deck.x - side * (RETREAT + half), job.pickup.y),
                Stage::Clearing,
            )
        } else {
            // Touch down beyond the mark to clear the plank with both boots.
            (job.pickup + Vec2::X * (side * half), Stage::Unloading)
        };
        if !job.safe(pilot.layout, around) || !pilot.safe_workshop_spot(land, around) {
            return None;
        }
        // The missing digit may have sent the pilot across the clock.
        // Stop on real ground and check the job again after recharging.
        if !pilot.reachable(world, land) {
            let stop = pilot.pickup_stop(world, around, pilot.feet.x, land)?;
            return (pilot.reachable(world, stop) && pilot.approach_wood(world, stop, true))
                .then_some(());
        }
        if !pilot.approach_wood(world, land, true) {
            return None;
        }
        if next == Stage::Unloading && !job.direct() {
            pilot.cross_gate(land);
        }
        if let Some(job) = alternative
            && (waiting || delivery.direct() != job.direct())
        {
            *delivery = job;
        }
        delivery.site = site;
        self.started = pilot.age;
        self.enter(next, pilot.age);
        Some(())
    }

    pub(crate) fn saw_progress(&self) -> Option<(Vec2, f32)> {
        if self.stage == Stage::Milling {
            return self.roof_saw();
        }
        if self.stage != Stage::Sawing {
            return None;
        }
        Some((self.hand?, self.steady as f32 / SECOND as f32))
    }

    pub(super) fn saw(
        &mut self,
        pilot: &mut Stranded,
        world: &PhysicsWorld,
        bench: TestStand,
        back: f32,
        side: f32,
    ) {
        let reach = 2. * engine_rapier::thruster::HALF.x + pilot.spaceling.spec().radius + 0.04;
        let dx = back - side * reach - pilot.feet.x;
        // A boot touching the motor can prevent the last centimeter.
        // The saw still needs a full second of actual, uninterrupted reach.
        if dx.abs() > 0.02 {
            self.reset_action();
            if pilot.phase != Phase::Walking {
                pilot.enter(Phase::Walking);
            }
            pilot.control.walk = (1.4 * dx).clamp(-0.35, 0.35);
        } else {
            if pilot.phase != Phase::Standing {
                pilot.enter(Phase::Standing);
            }
            if self.house.is_some() {
                self.enter(Stage::Milling, pilot.age);
            } else {
                self.hand =
                    bench.sawing_point(&pilot.spaceling, world, &self.jet, side, PlankCut::Tread);
                self.ready(self.hand.is_some(), SECOND);
            }
        }
    }
}

impl Stranded {
    /// The grove becomes mutable after the decisions for this tick.
    pub(crate) fn finish_plank(&mut self, world: &mut PhysicsWorld, grove: &mut [Evergreen]) {
        if let Some(prep) = self.launch_prep.as_mut() {
            if !prep.cut_stock(&self.spaceling, world, grove, self.facing) {
                self.pause_launch_prep(world);
            }
            return;
        }
        let Some(shop) = self.workshop.as_mut() else {
            return;
        };
        if matches!(shop.stage, Stage::Milling | Stage::Gathering) {
            if shop
                .cut_stock(&self.spaceling, world, grove, self.facing)
                .is_none()
            {
                self.interrupt_workshop(world);
            }
            return;
        }
        if shop.stage != Stage::Sawing || shop.steady < SECOND {
            return;
        }
        let bench = shop.stand.as_mut().expect("working sled");
        if let Some(plank) = grove.iter_mut().find_map(|tree| {
            tree.saw_plank(
                world,
                &self.spaceling,
                bench,
                &shop.jet,
                self.facing,
                PlankCut::Tread,
            )
        }) {
            shop.delivery.as_mut().expect("planned cut").plank = plank;
            shop.enter(Stage::Clearing, self.age);
        } else {
            self.interrupt_workshop(world);
        }
    }
}
