//! A peg that kept the mill on a moving panel can come out as it
//! closes. After moving in, watch for a reason to go back to the mill.
use super::*;
use engine_rapier::spaceling::{ENERGY_RECHARGE_SECONDS, jetpack};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum MillVisit {
    #[default]
    Idle,
    Watch,
    Leaving,
    Visiting,
    Secured,
}

impl MillVisit {
    pub(super) fn finish(&mut self) {
        // Watch the new peg too. Don't immediately repeat a failed trip.
        *self = if *self == Self::Secured {
            Self::Watch
        } else {
            Self::Idle
        };
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Crossing {
    Wait,
    Home,
    Cover,
}

impl Crossing {
    /// A half-second sample distinguishes drizzle from a flood. Spread
    /// the water admitted so far over the width of the bank. If a full
    /// recharge at this rate would add a suit width of water, turn for
    /// higher cover while it is still in reach.
    pub(super) fn weather(pilot: &Stranded, around: Surroundings<'_>) -> Self {
        if !around.raining() {
            return Self::Home;
        }
        let Some(rain) = around.rain_step else {
            // The event can be announced between physics ticks.
            return Self::Wait;
        };
        if rain.tick < SECOND / 2 {
            return Self::Wait;
        }
        let seconds = rain.tick as f64 * f64::from(DT);
        let span = f64::from(rain.layout.bounds_max.x - rain.layout.bounds_min.x);
        let rate = rain.water.stats().injected / (span * seconds);
        if rate * f64::from(ENERGY_RECHARGE_SECONDS) < f64::from(2. * pilot.spaceling.spec().radius)
        {
            Self::Home
        } else {
            Self::Cover
        }
    }
}

impl Treehouse {
    pub(in super::super) fn visiting_mill(&self) -> bool {
        matches!(self.visit, MillVisit::Visiting | MillVisit::Secured)
    }

    pub(super) fn mill_landing(
        view: MillView<'_>,
        pilot: &Stranded,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
    ) -> Option<(MillStop, Vec2)> {
        let mill = Mill::survey(view, world, pilot.layout.floor_y)?;
        let x = mill.bare_end(pilot, world)?;
        if let Some(to) = pilot.house_footing(world, around, x) {
            return Some((MillStop::Refasten, to));
        }
        mill.clear_peg_stance(pilot, world, around, x)
    }

    pub(super) fn check_mill(
        &mut self,
        view: MillView<'_>,
        pilot: &Stranded,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        settled: bool,
    ) {
        // Sometimes the pilot moved in before the first flood, without
        // ever pegging the mill. Seeing the water reach it is reason
        // enough to protect it once the floor closes.
        if self.visit == MillVisit::Idle
            && around.raining()
            && !view.stand.anchored(world)
            && view.stand.clamped(world, view.jet)
            && world
                .motion(view.stand.timber.body)
                .is_some_and(|b| around.wet(b.position))
        {
            self.visit = MillVisit::Watch;
        }
        if self.visit != MillVisit::Watch
            || !settled
            || self.builder.stage() != LoftStage::Inside
            || !around.quiet_floor()
            || pilot.spaceling.energy() < 0.99
            || view.stand.anchored(world)
        {
            return;
        }
        // The block can take a moment to settle after the panel closes.
        // A lost motor, in contrast, ends this job.
        if !view.stand.clamped(world, view.jet) {
            self.visit = MillVisit::Idle;
        } else if Self::mill_landing(view, pilot, world, around).is_some() {
            self.visit = MillVisit::Leaving;
            self.builder.evacuate();
        }
    }

    /// The pilot has walked clear of the eave. Check the actual landing
    /// and crossing once more at the lip, before handing off the suit.
    pub(in super::super) fn leave_for_mill(
        &mut self,
        view: MillView<'_>,
        pilot: &mut Stranded,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
    ) -> bool {
        if self.visit != MillVisit::Leaving {
            return false;
        }
        self.visit = MillVisit::Idle;
        if !around.quiet_floor() && !around.raining() {
            return false;
        }
        if around.quiet_floor()
            && !view.stand.anchored(world)
            && let Some((stop, to)) = Self::mill_landing(view, pilot, world, around)
            && pilot.can_divert_to(world, to)
            && pilot.approach_wood(world, to, true)
        {
            pilot.cross_gate(to);
            self.landing = Landing::Mill(stop);
            self.visit = MillVisit::Visiting;
            return true;
        }
        // Rain or a new obstruction can cancel the errand while the
        // pilot is already off the edge. Fly back under the eave.
        self.loft(view.planks, view.stand.support)
            .is_some_and(|loft| self.builder.revisit(loft, world))
    }

    /// Stop pulling when rain starts. A dry foothold can still
    /// supply the charge for the trip home. Water at the boots
    /// hands control back to the ordinary escape immediately.
    pub(super) fn stop_pulling(
        &mut self,
        loft: Loft,
        pilot: &Stranded,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        elapsed: u64,
    ) -> (Stage, HandAction) {
        let leave = (Stage::Away, HandAction::default());
        let suit = &pilot.spaceling;
        let Some(state) = suit.snapshot(world) else {
            return leave;
        };
        if elapsed >= 5 * SECOND
            || state.needs_get_up()
            || !state
                .support
                .is_some_and(|s| around.floor_surface(s.collider))
            || around.wet(pilot.feet + Vec2::Y * 0.03)
        {
            return leave;
        }
        let weather = Crossing::weather(pilot, around);
        let release = suit.grip(world).is_some();
        if release || weather == Crossing::Wait || state.energy < 0.99 {
            return (
                Stage::Building,
                HandAction {
                    toggle: release,
                    ..HandAction::default()
                },
            );
        }
        if weather == Crossing::Home && self.builder.return_across_bank(loft, suit, world) {
            self.landing = Landing::Direct;
            return (Stage::Returning, HandAction::default());
        }
        leave
    }

    /// Keep the empty crossing if the pilot can land under its own
    /// roof but can no longer climb to a digit. Never spend the
    /// braking reserve on a turn.
    pub(super) fn divert_on_return(
        &mut self,
        pilot: &Stranded,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        state: SpacelingSnapshot,
    ) -> Option<Stage> {
        if !self.visiting_mill() || self.builder.stage() != LoftStage::Return {
            return None;
        }
        let weather = Crossing::weather(pilot, around);
        if state
            .support
            .is_some_and(|s| around.floor_surface(s.collider))
        {
            if !around.wet(pilot.feet + Vec2::Y * 0.03) {
                if weather == Crossing::Home {
                    return None;
                }
                if weather == Crossing::Wait || state.energy < 0.98 {
                    return Some(Stage::Returning);
                }
            }
        } else if state.grounded()
            || weather != Crossing::Cover
            || !can_reach_cover(pilot, world, around, true)
        {
            return None;
        }
        self.visit.finish();
        self.builder = LoftBuilder::away();
        Some(Stage::Away)
    }

    /// If a flood started during the crossing, budget the exit against
    /// the roof the pilot can actually reach. Waiting for a full charge
    /// can give the water time to overtake the doorway.
    pub(super) fn ready_to_leave(
        &self,
        pilot: &Stranded,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
    ) -> bool {
        self.visiting_mill()
            && self.builder.stage() == LoftStage::Inside
            && can_reach_cover(pilot, world, around, false)
    }
}

impl Workshop {
    /// Rain can cover the landing before the pilot gets there.
    /// In light rain turn back if the deck is closer. In a flood
    /// use a digit while it is still reachable.
    pub(in crate::stranded) fn rain_on_crossing(
        &mut self,
        pilot: &mut Stranded,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
    ) {
        if self.stage != Stage::Returning {
            return;
        }
        let (Some(plan), Some(stand)) = (&mut self.house, self.stand) else {
            return;
        };
        let Home::Tree(tree) = &mut plan.home else {
            return;
        };
        // Clearing logs needs dry ground. At an open peg stance the
        // pilot can still secure the block while recharging. Commit
        // the last second of cruise to that landing if it stays dry.
        const FINAL_APPROACH_SECONDS: f32 = 1.;
        match tree.landing {
            Landing::Mill(MillStop::Uncover { .. }) => {}
            Landing::Mill(MillStop::Refasten)
                if (pilot.place.feet().x - pilot.feet.x).abs()
                    > jetpack::AIR_SPEED * FINAL_APPROACH_SECONDS => {}
            _ => return,
        }
        match Crossing::weather(pilot, around) {
            Crossing::Cover if can_reach_cover(pilot, world, around, true) => {
                self.defer_pickup(pilot.age);
            }
            Crossing::Home => {
                if tree.rooted(world, around)
                    && let Some(loft) = tree.loft(&plan.planks, stand.support)
                    && let Some(deck) = world.motion(loft.deck.timber.body)
                    && (deck.position.x - pilot.feet.x).abs()
                        <= (pilot.place.feet().x - pilot.feet.x).abs()
                    && pilot.can_divert_to(world, deck.position)
                    && tree
                        .builder
                        .return_across_bank(loft, &pilot.spaceling, world)
                {
                    tree.landing = Landing::Direct;
                    pilot.flight = None;
                    pilot.enter(Phase::Standing);
                }
            }
            _ => {}
        }
    }
}

pub(super) fn can_reach_cover(
    pilot: &Stranded,
    world: &PhysicsWorld,
    around: Surroundings<'_>,
    airborne: bool,
) -> bool {
    pilot
        .rain_cover(world, &blocks(pilot.layout, around.surfaces), around)
        .is_some_and(|roof| {
            pilot.departure_energy(roof.feet - pilot.feet) <= pilot.spaceling.energy()
                && (!airborne || pilot.can_divert_to(world, roof.feet))
        })
}
