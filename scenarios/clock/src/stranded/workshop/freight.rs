//! Use a short sled run to stage a lighter step at the foot of a climb.
//! The pickup mark comes from the ledge and never follows the sled.
use super::*;
use crate::evergreen::Evergreen;
use engine_common::ClockSledDelivery;
use engine_rapier::{
    navigation::{ArrivalCriteria, GoalOutcome, GoalProgress, NavigationGoal, NavigationSample},
    spaceling::joinery::PLANK_THICKNESS,
    tree::LooseWood,
};

pub(super) struct Delivery {
    pub(super) plank: LooseWood,
    site: Block,
    pickup: Vec2,
    target: NavigationGoal,
    progress: GoalProgress,
    error_mm: Option<i32>,
}

impl Delivery {
    /// Bring the forward end to the relaxed hand position, with room
    /// for the pilot's boots beyond it. The half-second charge can
    /// move this stock about a meter on the bank.
    pub(super) fn plan(
        pilot: &Stranded,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        stand: TestStand,
        side: f32,
    ) -> Option<Self> {
        let plank = stand.timber;
        if !around.grove.iter().any(|t| t.can_saw(world, plank.body))
            || plank.half.x != plank.half.y
        {
            return None;
        }
        let length = 2. * plank.half.x;
        let mass = world.body_mass(plank.body)? * PLANK_THICKNESS / length;
        let from = world.motion(plank.body)?.position.x;
        blocks(pilot.layout, around.surfaces)
            .into_iter()
            .filter(|site| site.covered && (site.feet.x - from) * side > 0.)
            .find_map(|site| {
                let pickup = pilot.plank_takeoff(world, site, side, mass)?;
                let x = pickup.x - side * (HAND_OFFSET + plank.half.x);
                let distance = (x - from) * side;
                if !(length..=1.).contains(&distance)
                    || around.wet(pickup)
                    || around.near_crow(pickup, pilot.layout.pitch)
                    || around.near_crow(site.feet, pilot.layout.pitch)
                    || !scavenging::lane_clear(
                        world,
                        &[body().entity],
                        pickup.x - 0.25,
                        pickup.x + 0.25,
                        pickup.y,
                        scavenging::WALK_HEIGHT,
                    )
                {
                    return None;
                }
                Some(Self {
                    plank,
                    site,
                    pickup,
                    target: NavigationGoal {
                        id: plank.body.entity.value(),
                        position: Vec2::new(x, pickup.y + length - 0.5 * PLANK_THICKNESS),
                        velocity: Vec2::ZERO,
                        arrival: Some(ArrivalCriteria {
                            max_speed: Some(0.05),
                            max_spin: Some(0.25),
                            require_grounded: true,
                            require_balanced: true,
                            dwell_ticks: FIXED_HZ / 4,
                            ..ArrivalCriteria::within(0.07)
                        }),
                        deadline_ticks: Some(2 * FIXED_HZ),
                    },
                    progress: GoalProgress::default(),
                    error_mm: None,
                })
            })
    }

    pub(super) fn present(&self, layout: Layout, around: Surroundings<'_>) -> bool {
        blocks(layout, around.surfaces).contains(&self.site)
    }

    pub(super) fn safe(&self, layout: Layout, around: Surroundings<'_>) -> bool {
        !around.near_crow(self.pickup, layout.pitch)
            && !around.near_crow(self.site.feet, layout.pitch)
            && !around.wet(self.pickup)
    }

    pub(super) fn diagnostics(&self) -> ClockSledDelivery {
        ClockSledDelivery {
            site: self.site.key,
            plank: self.plank.body.entity.value(),
            target_mm: (self.target.position.x * 1000.).round() as i32,
            pickup_mm: (self.pickup.x * 1000.).round() as i32,
            error_mm: self.error_mm,
        }
    }

    // The operator may be away long enough for the sled to be bumped.
    pub(super) fn at_start(world: &PhysicsWorld, run: SledRun) -> bool {
        run.motion(world).is_some_and(|(x, _)| x.abs() < 0.01) && run.load_sample(world).is_some()
    }

    fn direction(&self) -> f32 {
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
            .is_some_and(|s| self.target.qualifies(s) && run.parked(world, jet))
    }

    pub(super) fn unload(
        &mut self,
        pilot: &mut Stranded,
        world: &mut PhysicsWorld,
        run: SledRun,
        jet: &Thruster,
        bench: TestStand,
    ) -> Option<Stage> {
        if !self.ready(world, run, jet) {
            return None;
        }
        let side = self.direction();
        pilot.facing = -side;
        let dx = self.pickup.x - pilot.feet.x;
        if dx.abs() > 0.01 {
            if pilot.phase != Phase::Walking {
                pilot.enter(Phase::Walking);
            }
            pilot.control.walk = (1.4 * dx).clamp(-0.15, 0.15);
        } else if pilot.still >= STAND_TICKS {
            if pilot.spaceling.snapshot(world)?.support?.collider != bench.support {
                return None;
            }
            let mass = world.body_mass(self.plank.body)?;
            pilot.plank_takeoff(world, self.site, side, mass)?;
            pilot.take_plank(world, self.site, self.plank.body, self.pickup)?;
            return Some(Stage::Parked);
        }
        Some(Stage::Unloading)
    }

    pub(super) fn drive(
        &mut self,
        pilot: &mut Stranded,
        world: &mut PhysicsWorld,
        run: SledRun,
        jet: &Thruster,
        stage: Stage,
    ) -> Option<Stage> {
        let sample = self.sample(world, run)?;
        self.progress.observe(pilot.age, self.target, sample).ok()?;
        match self.progress.outcome {
            Some(GoalOutcome::Arrived) => {
                if !run.parked(world, jet) {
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
            Delivery::at_start(world, run) && self.stand?.clamped(world, &self.jet)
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
        let pickup = pilot.plank_takeoff(world, site, side, world.body_mass(wood)?)?;
        let half = delivery.plank.half.x.max(delivery.plank.half.y);
        let (land, next) = if waiting {
            // Revisit the firing position. A fresh launch checks the
            // load, runway, operator and exhaust all over again.
            let deck = world.motion(self.stand?.timber.body)?.position;
            (
                Vec2::new(deck.x - side * (RETREAT + half), pickup.y),
                Stage::Clearing,
            )
        } else {
            // Touch down beyond the mark to clear the plank with both boots.
            (pickup + Vec2::X * (side * half), Stage::Unloading)
        };
        if pickup != delivery.pickup
            || !delivery.safe(pilot.layout, around)
            || around.wet(land)
            || around.near_crow(land, pilot.layout.pitch)
            || !pilot.reachable(world, land)
            || !pilot.approach_wood(world, land, true)
        {
            return None;
        }
        delivery.site = site;
        self.started = pilot.age;
        self.enter(next, pilot.age);
        Some(())
    }

    pub(crate) fn saw_progress(&self) -> Option<(Vec2, f32)> {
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
        if dx.abs() > 0.01 {
            self.steady = 0;
            self.hand = None;
            if pilot.phase != Phase::Walking {
                pilot.enter(Phase::Walking);
            }
            pilot.control.walk = (1.4 * dx).clamp(-0.35, 0.35);
        } else {
            if pilot.phase != Phase::Standing {
                pilot.enter(Phase::Standing);
            }
            self.hand = bench.sawing_point(&pilot.spaceling, world, &self.jet, side);
            self.ready(self.hand.is_some(), SECOND);
        }
    }
}

impl Stranded {
    /// The grove becomes mutable after the decisions for this tick.
    pub(crate) fn finish_plank(&mut self, world: &mut PhysicsWorld, grove: &mut [Evergreen]) {
        let Some(shop) = self
            .workshop
            .as_mut()
            .filter(|w| w.stage == Stage::Sawing && w.steady >= SECOND)
        else {
            return;
        };
        let bench = shop.stand.as_mut().expect("working sled");
        if let Some(plank) = grove
            .iter_mut()
            .find_map(|tree| tree.saw_plank(world, &self.spaceling, bench, &shop.jet, self.facing))
        {
            shop.delivery.as_mut().expect("planned cut").plank = plank;
            shop.enter(Stage::Clearing, self.age);
        } else {
            self.interrupt_workshop(world);
        }
    }
}
