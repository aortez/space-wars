//! Leave a working ledge, either to change shelves or to take cover.
use super::*;
use crate::spaceling::{ENERGY_RECHARGE_SECONDS, shelter::build::Fastening};

impl LoftBuilder {
    /// A loose deck already within reach can go straight under a
    /// fixed roof. The caller watches the bank and limits time on it.
    /// Leave stored wood pegged, and divert normally once airborne.
    pub fn finish_pickup(
        &mut self,
        loft: Loft,
        world: &PhysicsWorld,
        suit: SpacelingSnapshot,
    ) -> bool {
        if self.delivery != Delivery::Deck
            || !matches!(self.stage, Approach | Grip | Carry)
            || self.withdrawing
            || loft.stock_peg().anchored(world)
            || !loft.roof.anchored(world)
            || suit.energy < 1. - 1. / ENERGY_RECHARGE_SECONDS
        {
            return false;
        }
        // Only a long crossing keeps the load on diversion. On a
        // short lift, turning for cover would drop the board at once.
        let Some(ledge) = top(world, loft.deck.support, suit.up) else {
            return false;
        };
        let Some(board) = world.motion(loft.deck.timber.body) else {
            return false;
        };
        let out = right(suit.up) * loft.side;
        if (suit.motion.position - ledge).dot(out) - PICKUP <= recovery::LONG_HAUL
            || (board.position - suit.motion.position).dot(out).abs() >= 2. * PICKUP
        {
            return false;
        }
        let on_bank = match suit.support {
            Some(contact) => contact.collider == loft.ground,
            // A skipped jump can still give the jetpack a short pulse.
            None => matches!(self.stage, Grip | Carry) && suit.energy > EXIT_CHARGE,
        };
        if on_bank && self.stage == Carry {
            if suit.jumps != self.launch_jumps {
                return false;
            }
            // The bank was replaced between pressing jump and takeoff.
            // Release the button and settle with the load still in hand.
            self.begin(Grip);
        }
        on_bank
    }

    /// Commit to a safe landing, or leave immediately for other cover.
    fn divert(
        &mut self,
        loft: Loft,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        facing: f32,
        view: &mut ApproachView,
    ) -> Option<HandAction> {
        let suit = view.suit;
        let grip = pilot.grip(world);
        // Already on the sheltered ledge with an empty hand.
        // If the plank settles within reach, spend the recharge
        // here driving the last peg. Never pull or lift in rain.
        let covered = self.delivery == Delivery::Deck && loft.roof.anchored(world);
        if covered
            && grip.is_none()
            && suit
                .support
                .is_some_and(|s| s.collider == loft.deck.support)
            && loft.berth(world, suit.up, pilot.spec(), SWAY).is_some()
        {
            if loft.deck.anchored(world) {
                self.begin(Enter);
                return Some(HandAction::default());
            }
            if loft.deck.floor_point(pilot, world, facing).is_some() {
                self.press = true;
                return Some(HandAction::default());
            }
            // The board can settle a few centimetres beyond tool
            // reach. Step closer only while a full press fits into
            // the time we would spend here recharging anyway.
            if suit.energy + Fastening::PRESS_SECONDS / ENERGY_RECHARGE_SECONDS < EXIT_CHARGE
                && suit.relative_speed.abs() < 0.5
                && let Some(target) = loft
                    .deck
                    .floor_contact(world, suit.up)
                    .map(|bottom| view.across(bottom) + PICKUP)
                && (SWAY..PICKUP * 0.5).contains(&(view.x - target))
            {
                return Some(HandAction {
                    walk: view.walk(target).clamp(-0.08, 0.08),
                    ..Default::default()
                });
            }
        }
        // A neighbouring limb or the dropped board itself can
        // provide the only footing within reach for a recharge.
        if suit.grounded() && suit.energy < EXIT_CHARGE {
            return Some(HandAction {
                toggle: grip.is_some(),
                ..Default::default()
            });
        }
        let near = view.x < 4.5;
        let recharge = !suit.grounded()
            && view.y >= 0.35
            && ((suit.energy < 0.75 && (near || self.cruise))
                || (self.needs_landing && suit.energy < EXIT_CHARGE));
        let landing_under_roof =
            covered && grip.is_none() && !suit.grounded() && view.y >= 0.35 && near;
        // The deck can land under its roof. On final approach to the
        // upper branch, dropping the roof can put it under the boots.
        // Set it down normally if we need to land there anyway.
        let deck = self.working_on_deck();
        // A loose roof can still leave a dry ledge for the deck.
        // Store it there without treating the roof as shelter.
        let set_down = covered || self.storing_deck();
        let board = self.board(loft);
        if !suit.grounded()
            && self.cruise
            && (deck || (0.0..=recovery::FINAL).contains(&view.x))
            && (set_down || recharge)
            && grip.is_some_and(|g| g.collider.entity == board.timber.body.entity)
            && let Some(load) = world.body_mass(board.timber.body)
        {
            // Rain can catch the deck during the initial swing.
            // Budget the rest of the swing and keep ten percent in hand.
            let elapsed = if set_down {
                self.elapsed
            } else {
                SWING_SECONDS
            };
            let seconds = recovery::crossing_time(view.x) + (SWING_SECONDS - elapsed).max(0.);
            if site::burn(world, pilot, seconds, load).is_some_and(|cost| suit.energy > cost + 0.1)
            {
                return Some(view.deliver(elapsed, true));
            }
        }
        if recharge || landing_under_roof {
            let height = if view.x > 0.7 { 0.66 } else { 0.41 };
            let speed = if near { 3. } else { recovery::CRUISE };
            let mut action = view.fly(0.38, height, speed, 5.);
            action.toggle = grip.is_some();
            return Some(action);
        }
        None
    }

    pub(super) fn depart(
        &mut self,
        loft: Loft,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        facing: f32,
        view: &mut ApproachView,
    ) -> Option<HandAction> {
        if self.stage == Divert {
            if let Some(action) = self.divert(loft, pilot, world, facing, view) {
                return Some(action);
            }
            self.evacuate();
        }
        let grip = pilot.grip(world);
        let suit = view.suit;
        // Drop the board at once, but finish a short step off the log
        // before handing the suit back. Taking off while falling can
        // spend the last of the charge before reaching shelter. Allow
        // time to slide over the edge and fall up to one suit height.
        if self.stage == Evacuate
            && matches!(self.stance, Stance::OnLog(_))
            && self.elapsed
                < 0.4 + (4. * pilot.spec().half_height() / crate::SURFACE_GRAVITY).sqrt()
            && suit
                .support
                .is_none_or(|s| (suit.motion.linear_velocity - s.velocity).length() > 0.1)
        {
            return Some(HandAction {
                toggle: grip.is_some(),
                ..Default::default()
            });
        }
        // A pull can leave the pilot between the trunk and a loose
        // roof. A single tap clears it without kicking it off the limb.
        if self.stage == Evacuate
            && grip.is_none()
            && self.delivery == Delivery::Roof
            && view.x < 0.
            && suit.energy > 0.9
            && suit
                .support
                .is_some_and(|s| s.collider == loft.roof.support)
            && loft.deck_on_ledge(world, suit.up)
            && !loft.roof.anchored(world)
            && let Some(at) = loft.roof.floor_contact(world, suit.up)
            && view.across(at) > view.x
            && view.room_to_hop(pilot, world)
        {
            return Some(HandAction {
                jump_held: true,
                ..Default::default()
            });
        }
        let action = if self.stage == WalkOff
            && self.delivery == Delivery::Roof
            && loft.stock_peg().anchored(world)
        {
            view.leave_for_stock(world.motion(loft.deck.timber.body)?.position)
        } else {
            view.leave()
        };
        if view.x >= LIP_CLEAR {
            if self.stage == Evacuate {
                self.begin(Outside);
            } else {
                self.pull = Pull::Across;
                self.withdrawing = false;
                if loft.intact(world) {
                    self.delivery = Delivery::Deck;
                    self.cruise = false;
                    self.begin(Return);
                } else if self.storing_deck() {
                    if !loft.deck_on_ledge(world, suit.up) {
                        return None;
                    }
                    self.delivery = Delivery::Roof;
                    self.cruise = false;
                    self.begin(Rejoin);
                } else if loft.deck_on_ledge(world, suit.up) {
                    self.delivery = Delivery::Deck;
                    self.begin(Rejoin);
                } else {
                    self.route = Route::Direct;
                    self.begin(Descend);
                }
            }
        }
        Some(HandAction {
            toggle: grip.is_some(),
            ..action
        })
    }
}
