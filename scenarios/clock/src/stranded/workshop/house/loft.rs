//! A watched flood can justify a second trip up into the tree. The
//! grove supplies the bearings, including their motion and breakage.
mod mill;
mod visit;

use super::*;
use engine_rapier::spaceling::shelter::loft::{BoardWork, Loft, LoftBuilder, LoftSite};
use engine_rapier::spaceling::shelter::mill::MillView;
use mill::{Mill, MillStop};
use visit::{Crossing, MillVisit};

pub(super) struct Treehouse {
    pub(super) site: LoftSite,
    pub(super) builder: LoftBuilder,
    high_water: f32,
    landing: Landing,
    visit: MillVisit,
    missed_warning: bool,
    pub(super) job: TimberJob,
}

#[derive(Clone, Copy, PartialEq)]
enum Landing {
    Direct,
    Stock,
    Mill(MillStop),
    Log(ColliderId),
}

/// Keep the unfinished job separate from the builder's movements.
/// Once occupied, a house that loses a pin needs a different repair.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum TimberJob {
    Building,
    Interrupted,
    Replacing(BodyId),
    Complete,
}

impl Treehouse {
    pub(super) fn clear_landing(&mut self) {
        self.landing = Landing::Direct;
    }

    pub(super) fn leaving_mill(&self) -> bool {
        matches!(self.landing, Landing::Mill(MillStop::Leave))
    }

    pub(super) fn survey(
        pilot: &Stranded,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        bench: TestStand,
        side: f32,
    ) -> Option<Self> {
        let floor = pilot.layout.floor_y;
        let saw = world.motion(bench.timber.body)?.position.x;
        // Two boards laid out by the sawyer, with one clear stance beyond.
        let stock = Vec2::new(saw - side * 2.5, floor);
        let end = saw - side * 3.5;
        let crest = |x| pilot.shelter.bank.level(x, pilot.layout.pitch);
        if crest(stock.x)? < pilot.spaceling.spec().half_height()
            || bench.timber.half != Vec2::new(0.25, 0.25)
            || !around
                .grove
                .iter()
                .any(|t| t.can_saw_floor(world, bench.timber.body))
            || !pilot.safe_workshop_spot(Vec2::new(end, floor), around)
            || !scavenging::lane_clear(
                world,
                &[body().entity, bench.timber.body.entity, bench.clamp.entity],
                end,
                saw,
                floor,
                3.2,
            )
        {
            return None;
        }
        let site = LoftSite::survey(
            world,
            &pilot.spaceling,
            stock,
            side,
            around.grove.iter().flat_map(|tree| tree.boughs(world)),
            |at| crest(at.x),
        )?;
        let at = world.motion(world.collider_body(site.deck)?)?.position;
        if around.near_crow(at, pilot.layout.pitch) {
            return None;
        }
        Some(Self {
            site,
            builder: LoftBuilder::default(),
            job: TimberJob::Building,
            landing: Landing::Direct,
            visit: MillVisit::default(),
            missed_warning: false,
            high_water: floor + crest(at.x)?,
        })
    }

    pub(super) fn loft(&self, planks: &[LooseWood], ground: ColliderId) -> Option<Loft> {
        let [deck, roof] = *planks else {
            return None;
        };
        let peg = |timber: LooseWood, support| TimberPeg {
            timber,
            foot: pin(timber.body),
            support,
        };
        Some(Loft {
            deck: peg(deck, self.site.deck),
            roof: peg(roof, self.site.roof),
            ground,
            side: self.site.side,
            drift: Vec2::ZERO,
        })
    }

    fn rooted(&self, world: &PhysicsWorld, around: Surroundings<'_>) -> bool {
        [self.site.deck, self.site.roof]
            .into_iter()
            .all(|id| around.grove.iter().any(|tree| tree.bears(world, id)))
    }

    pub(super) fn at_mill(&self) -> bool {
        matches!(self.landing, Landing::Mill(_))
    }

    /// Finish braking to recharge and secure the spare. Never
    /// commit to freeing or dragging the mill as the rain starts.
    pub(super) fn securing_mill(&self) -> bool {
        matches!(
            self.landing,
            Landing::Mill(MillStop::Secure | MillStop::Refasten)
        )
    }

    pub(super) fn evacuate(&mut self) {
        if self.visit == MillVisit::Leaving {
            self.visit = MillVisit::Idle;
        }
        if self.at_mill() {
            self.landing = Landing::Mill(MillStop::Leave);
        } else {
            self.builder.evacuate();
        }
    }

    pub(super) fn over_wood(&self, on_bank: bool) -> bool {
        on_bank && (self.job == TimberJob::Interrupted || self.at_mill())
    }

    pub(super) fn landing(
        &mut self,
        mill: MillView,
        pilot: &Stranded,
        world: &PhysicsWorld,
        around: Surroundings<'_>,
        old: Option<f32>,
        on_bank: bool,
    ) -> Option<Vec2> {
        let crossing = self.over_wood(on_bank);
        let from_mill = on_bank && self.at_mill();
        let previous = self.landing;
        self.landing = Landing::Direct;
        if !self.rooted(world, around) {
            return None;
        }
        let loft = self.loft(mill.planks, mill.stand.support)?;
        let side = loft.side;
        let lip = world
            .motion(world.collider_body(loft.deck.support)?)?
            .position
            .x;
        let clear = |x| {
            if crossing {
                // Check the route over loose wood at takeoff, once the
                // next stop is known. Only the landing has to be clear here.
                pilot.house_footing(world, around, x)
            } else {
                pilot.house_landing(world, around, x)
            }
        };
        let near = || {
            [4.5, 3.5, 5.5, 6.5, 7.5, 8.5]
                .into_iter()
                .find_map(|d| clear(lip + side * d))
        };
        if self.job == TimberJob::Complete {
            if !loft.intact(world) {
                return None;
            }
            // A released log can roll back into the gap. Survey again,
            // taking at most the one remaining pull we planned on.
            if on_bank
                && let Landing::Mill(MillStop::CrossLog(next)) = previous
                && let Some((stop, to)) = Self::mill_landing(mill, pilot, world, around)
                && (stop == MillStop::Refasten
                    || matches!(stop, MillStop::Uncover { log, next: None, .. } if Some(log) == next))
            {
                self.landing = Landing::Mill(stop);
                return Some(to);
            }
            // Try the last takeoff spot first. A flood can wash a log
            // over it or leave it too far from the branch to climb.
            return old
                .filter(|x| (x - lip).abs() < 12.)
                .and_then(clear)
                .or_else(near);
        }
        let pickup = |at: Vec2| {
            [0.2, 0.4, 0.65, 0.9, 0.12]
                .into_iter()
                .find_map(|d| clear(at.x + side * d))
        };
        let work = loft.inspect(&pilot.spaceling, world)?;
        let bench = || {
            Mill::survey(mill, world, pilot.layout.floor_y).filter(|m| m.has_spare(world, around))
        };
        let direct = match work {
            BoardWork::Fasten => near(),
            // From the bank the approach crosses above loose wood.
            // Check that route at launch, once the stock stop is known.
            BoardWork::FromLog { feet, .. } => (pilot.safe_workshop_spot(feet, around)
                && pilot.reachable(world, feet)
                && (on_bank || pilot.clear_crossing(world, feet + Vec2::Y * 1.5)))
            .then_some(feet),
            BoardWork::Fetch(at) | BoardWork::Uncover(at) => pickup(at),
            BoardWork::StoreDeck(at) => pickup(at).or_else(near),
            BoardWork::PullFree(at) => [0.2, 0.4, 0.65]
                .into_iter()
                .find_map(|d| clear(at.x - side * d)),
            BoardWork::Replace => {
                let (landing, x) = bench()?.for_spare(pilot, world, from_mill)?;
                self.landing = landing;
                clear(x)
            }
        }?;
        if self.at_mill() {
            return Some(direct);
        }
        // Secure a spare while the suit recharges beside loose timber.
        // A loaded pilot or a loose roof takes priority over the mill.
        if !on_bank
            && matches!(work, BoardWork::Fetch(_))
            && loft.roof.anchored(world)
            && !loft.stock_peg().anchored(world)
            && let Some(x) = bench().and_then(|m| m.nearby(pilot, world, direct))
            && let Some(feet) = clear(x)
        {
            self.landing = Landing::Mill(MillStop::Secure);
            return Some(feet);
        }
        if let Some(at) = loft.stock_stop(&pilot.spaceling, world, work, direct)
            && let Some(feet) = clear(at.x)
        {
            self.landing = Landing::Stock;
            return Some(feet);
        }
        if let BoardWork::FromLog { support, .. } = work {
            self.landing = Landing::Log(support);
        }
        Some(direct)
    }

    // The top plank sheds drops. It cannot stop water coming up from
    // below. Keep a margin for walking out from under the roof.
    fn threatened(
        &mut self,
        at: Vec2,
        around: Surroundings<'_>,
        recharging: bool,
        pilot: &Stranded,
        world: &PhysicsWorld,
    ) -> bool {
        let reaches = |y| {
            [at.x, at.x + self.site.side * 1.5]
                .into_iter()
                .any(|x| around.wet(Vec2::new(x, y)))
        };
        if reaches(at.y - 0.75) {
            return true;
        }
        // A wave can reach the takeoff lane before the deck. Look
        // just past the lip when ready to walk out from under the eave.
        let warning = self.high_water + 0.5;
        let at_exit = !recharging
            && self.builder.stage() == LoftStage::Inside
            && around.wet(Vec2::new(at.x + self.site.side * 2.5, warning));
        if !at_exit && !reaches(warning) {
            return false;
        }
        if self.ready_to_leave(pilot, world, around) {
            return true;
        }
        // A charged pilot can leave ahead of a flood. If the warning
        // came during the landing, reaching full charge later says
        // nothing about the water outside. Watch the exit itself for
        // the rest of this storm instead of walking out into a surge.
        if self.missed_warning {
            return false;
        }
        if recharging {
            self.missed_warning = self.builder.working_on_deck() && !self.builder.storing_deck();
            return false;
        }
        true
    }
}

impl Workshop {
    pub(in crate::stranded::workshop) fn clear_mill_landing(&mut self) {
        if let Some(plan) = &mut self.house
            && let Home::Tree(tree) = &mut plan.home
            && matches!(tree.landing, Landing::Mill(_))
        {
            tree.clear_landing();
        }
    }

    /// An empty flight interrupted by rain leaves the boards in
    /// place. Inspect both again once the water has drained.
    pub(in crate::stranded) fn defer_pickup(&mut self, age: u64) {
        if self.stage == Stage::Returning
            && let Some(plan) = &mut self.house
            && let Home::Tree(tree) = &mut plan.home
            && (tree.job == TimberJob::Interrupted || tree.visiting_mill())
        {
            if matches!(tree.landing, Landing::Mill(_)) {
                tree.clear_landing();
            }
            self.enter(Stage::Away, age);
        }
    }

    pub(in crate::stranded) fn landing_log(&self) -> Option<ColliderId> {
        if !matches!(self.stage, Stage::Returning | Stage::Away) {
            return None;
        }
        let Home::Tree(tree) = &self.house.as_ref()?.home else {
            return None;
        };
        match tree.landing {
            Landing::Log(log) => Some(log),
            Landing::Direct | Landing::Stock | Landing::Mill(_) => None,
        }
    }

    #[cfg(test)]
    pub(in crate::stranded) fn house_exit(&self) -> Option<f32> {
        self.house.as_ref()?.exit
    }

    #[cfg(test)]
    pub(in crate::stranded) fn loft(&self) -> Option<Loft> {
        let plan = self.house.as_ref()?;
        let Home::Tree(tree) = &plan.home else {
            return None;
        };
        tree.loft(&plan.planks, self.stand?.support)
    }

    pub(super) fn tend_loft(
        &mut self,
        pilot: &Stranded,
        world: &mut PhysicsWorld,
        around: Surroundings<'_>,
    ) -> Option<(Stage, HandAction)> {
        let plan = self.house.as_mut()?;
        let Home::Tree(tree) = &mut plan.home else {
            return None;
        };
        let suit = &pilot.spaceling;
        let mut loft = tree.loft(&plan.planks, self.stand?.support)?;
        let anchor_floor = |joint, body| {
            let anchor = world.connection(joint)?;
            if anchor.failure.is_some() || anchor.body != body {
                return None;
            }
            let floor = ColliderId::new(anchor.root_body.entity, ColliderRole::PRIMARY, 0);
            around.floor_surface(floor).then_some(floor)
        };
        // Rain can replace the bank under both a peg and the pilot.
        // Work against the live panel supporting the boots, the pegged
        // wood, or the nearest active floor panel when airborne. The
        // permanent landing plan still refers to the closed bank.
        if around.raining() {
            if let Some(footing) = suit.snapshot(world)?.support
                && around.floor_surface(footing.collider)
            {
                loft.ground = footing.collider;
            } else if let Some(floor) = anchor_floor(loft.deck.foot, loft.deck.timber.body)
                .or_else(|| anchor_floor(loft.roof.foot, loft.roof.timber.body))
            {
                loft.ground = floor;
            } else if world.collider_body(loft.ground).is_none() {
                if let Some(panel) = world
                    .collider_ids()
                    .filter(|&id| around.floor_surface(id))
                    .min_by(|&a, &b| {
                        let dist = |c| {
                            world
                                .nearest_boundary_point(c, pilot.feet)
                                .map_or(f32::INFINITY, |(p, _)| p.distance_to(pilot.feet))
                        };
                        dist(a).total_cmp(&dist(b))
                    })
                {
                    loft.ground = panel;
                }
            }
        }
        let rooted = tree.rooted(world, around);
        if let Landing::Mill(stop) = &mut tree.landing {
            let elapsed = if self.stage == Stage::Returning {
                plan.fastening = Fastening::default();
                0
            } else {
                pilot.age - self.since
            };
            if !rooted || (stop.maintenance() && !loft.intact(world)) {
                *stop = MillStop::Leave;
            }
            if stop.clearing() && around.raining() {
                return Some(tree.stop_pulling(loft, pilot, world, around, elapsed));
            }
            let stand = self.stand?;
            let support = if around.raining() {
                anchor_floor(stand.foot, stand.timber.body).unwrap_or(loft.ground)
            } else {
                loft.ground
            };
            let mill = MillView {
                stand: TestStand { support, ..stand },
                jet: &self.jet,
                planks: &plan.planks,
            };
            let step = stop.work(mill, &mut plan.fastening, pilot, world, around, elapsed)?;
            self.hand = plan.fastening.hand();
            if mill.stand.anchored(world) {
                match *stop {
                    MillStop::Secure => tree.visit = MillVisit::Watch,
                    MillStop::Refasten => tree.visit = MillVisit::Secured,
                    _ => {}
                }
            }
            if *stop == MillStop::Refasten
                && step.0 == Stage::Returning
                && tree.builder.return_across_bank(loft, suit, world)
            {
                tree.landing = Landing::Direct;
            }
            return Some(step);
        }
        if self.stage == Stage::Returning && tree.builder.stage() == LoftStage::Outside {
            if !rooted {
                return None;
            }
            if tree.job == TimberJob::Interrupted {
                let footing = suit.snapshot(world)?.support?.collider;
                let work = loft.inspect(suit, world);
                // A landing impulse can briefly rock the very log that
                // passed inspection. Keep both boots on it and inspect
                // again before committing to a lift or a replacement.
                if tree.landing == Landing::Log(footing)
                    && matches!(work, None | Some(BoardWork::Replace))
                    && !around.raining()
                    && pilot.age - pilot.since < SECOND / 5
                {
                    return Some((Stage::Returning, HandAction::default()));
                }
                let work = work?;
                let support = match work {
                    BoardWork::FromLog { support, .. } if tree.landing != Landing::Stock => support,
                    _ => loft.ground,
                };
                if footing != support {
                    return None;
                }
                tree.job = TimberJob::Building;
                plan.exit = Some(pilot.feet.x);
                plan.fastening = Fastening::default();
                if tree.landing == Landing::Stock
                    && matches!(
                        work,
                        BoardWork::Fetch(_)
                            | BoardWork::PullFree(_)
                            | BoardWork::Replace
                            | BoardWork::FromLog { .. }
                    )
                {
                    tree.builder = LoftBuilder::secure_stock();
                    return Some((Stage::Building, HandAction::default()));
                }
                if work == BoardWork::Replace {
                    tree.job = TimberJob::Replacing(loft.next_board(world).timber.body);
                    plan.sawyer = Sawyer::replacement();
                    return Some((Stage::Milling, HandAction::default()));
                }
                tree.builder = LoftBuilder::resume(loft, suit, world);
            } else if !tree.builder.revisit(loft, world) {
                return None;
            }
        }
        if loft.intact(world) {
            tree.job = TimberJob::Complete;
        }
        if !rooted {
            tree.builder.evacuate();
        } else if around.raining() {
            // Check the ledge itself during a delivery. Its plank may
            // still be at the saw or swinging from the pilot's hand.
            let at = world
                .motion(world.collider_body(loft.deck.support)?)?
                .position;
            // Both the empty descent and a loaded crossing can leave
            // too little charge for a turn up to a digit. Commit to a
            // bank landing until the boots actually make contact.
            let snapshot = suit.snapshot(world)?;
            if let Some(stage) = tree.divert_on_return(pilot, world, around, snapshot) {
                return Some((stage, HandAction::default()));
            }
            let stage = tree.builder.stage();
            let bank_flight = stage == LoftStage::BankFlight && !snapshot.grounded();
            // With or without a load, keep a landing in reach unless
            // the diversion also fits a fresh departure's budget.
            // The boots still have to cross over the digit after
            // clearing its edge.
            let needs_stop = || {
                pilot
                    .rain_cover(world, &blocks(pilot.layout, around.surfaces), around)
                    .map_or(bank_flight, |roof| {
                        !pilot.can_divert_to(world, roof.feet)
                            || pilot.departure_energy(roof.feet - pilot.feet) > snapshot.energy
                    })
            };
            let finish_descent = (bank_flight || stage == LoftStage::Descend)
                && (tree.job == TimberJob::Interrupted || needs_stop());
            if self.stage == Stage::Building && tree.job == TimberJob::Building {
                if finish_descent {
                    let floors = world.collider_ids().filter(|&id| around.floor_surface(id));
                    tree.builder.land_early(loft, suit, world, floors);
                }
                tree.job = TimberJob::Interrupted;
            }
            let recharging = pilot.feet.y >= at.y && tree.builder.charging_for_exit(snapshot);
            let wet_stock = matches!(
                tree.builder.stage(),
                LoftStage::Approach
                    | LoftStage::Grip
                    | LoftStage::Carry
                    | LoftStage::SecureStock
                    | LoftStage::ReachAround
                    | LoftStage::PullFree
                    | LoftStage::SaveStock
            ) && around.wet(pilot.feet + Vec2::Y * 0.03);
            // A loose roof cannot protect a stored board in deep water.
            // Turn up while the digit is reachable. Once committed to a
            // recharge, finish the landing before attempting that climb.
            let leave_storage = stage == LoftStage::Divert
                && tree.builder.storing_deck()
                && !snapshot.grounded()
                && suit.grip(world).is_some()
                && Crossing::weather(pilot, around) == Crossing::Cover
                && visit::can_reach_cover(pilot, world, around, true);
            if leave_storage || wet_stock || tree.threatened(at, around, recharging, pilot, world) {
                tree.builder.evacuate();
            } else if !loft.intact(world)
                && !finish_descent
                && !(around.rain_step.is_some_and(|rain| rain.tick < 2 * SECOND)
                    && tree.builder.finish_pickup(loft, world, snapshot))
            {
                let needs_landing =
                    stage == LoftStage::Carry && !snapshot.grounded() && needs_stop();
                tree.builder
                    .interrupt_delivery(needs_landing, loft.stock_peg().anchored(world));
            }
        } else {
            tree.missed_warning = false;
        }
        // Let the house settle and the suit recover before going back
        // for equipment. Construction and evacuation both come first.
        if self.stage == Stage::Inside && tree.job == TimberJob::Complete {
            tree.check_mill(
                MillView {
                    stand: self.stand?,
                    jet: &self.jet,
                    planks: &plan.planks,
                },
                pilot,
                world,
                around,
                pilot.age - self.since >= 8 * SECOND,
            );
        }
        let at_stock = tree.builder.stage() == LoftStage::SecureStock;
        let action = tree
            .builder
            .decide(loft, suit, world, pilot.facing, DT, timber_handle);
        // A flood can roll debris into a board's old footprint. Remember
        // where the pilot actually stood to lift it for the last trip.
        if tree.builder.working_on_deck() && tree.builder.stage() == LoftStage::Grip {
            plan.exit = Some(pilot.feet.x);
        }
        let stage = match tree.builder.stage() {
            LoftStage::Stopped => return None,
            // The peg is in. A pickup on another support needs a
            // fresh survey and an empty flight by the host.
            LoftStage::Outside if at_stock => {
                tree.job = TimberJob::Interrupted;
                Stage::Returning
            }
            LoftStage::Outside => {
                if !rooted || (tree.job != TimberJob::Interrupted && !loft.intact(world)) {
                    return None;
                }
                Stage::Away
            }
            LoftStage::Inside => {
                if tree.visiting_mill() && !around.raining() {
                    tree.visit.finish();
                }
                Stage::Inside
            }
            LoftStage::NeedSpare => {
                tree.job = TimberJob::Replacing(loft.next_board(world).timber.body);
                plan.sawyer = Sawyer::replacement();
                Stage::Milling
            }
            LoftStage::Divert | LoftStage::Evacuate | LoftStage::SaveStock => Stage::Evacuating,
            LoftStage::Return => Stage::Returning,
            _ => Stage::Building,
        };
        let held = tree.builder.fasten_held() && action == HandAction::default();
        plan.fastening
            .loft(loft, suit, world, pilot.facing, held, DT);
        self.hand = plan.fastening.hand();
        Some((stage, action))
    }
}
