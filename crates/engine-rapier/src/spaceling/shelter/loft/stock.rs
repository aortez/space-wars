//! Protect the waiting deck while freeing the roof or cutting a spare.
//! The same peg will travel with the board when it goes up the tree.
use super::*;
use crate::spaceling::{ENERGY_RECHARGE_SECONDS, shelter::build::Fastening};
use crate::world::BodyMotion;

const SETBACK: f32 = PICKUP + 0.20;
/// Time allowed to tip a standing board before opening the hand.
const TIP_SECONDS: f32 = 0.2;

impl Loft {
    /// Try a stop beside the deck before a slow job on the bank. The
    /// host has already checked a landing for the job itself. Keep
    /// that option if the deck would block the way there or back.
    pub fn stock_stop(
        self,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        work: BoardWork,
        destination: Vec2,
    ) -> Option<Vec2> {
        if !matches!(
            work,
            BoardWork::Fetch(_)
                | BoardWork::PullFree(_)
                | BoardWork::Replace
                | BoardWork::FromLog { pull: true, .. }
        ) || self.roof.anchored(world)
            || world.joints_on(self.deck.timber.body).next().is_some()
        {
            return None;
        }
        let up = pilot.snapshot(world)?.up;
        let out = right(up) * self.side;
        let board = self.stock_peg().floor_contact(world, up)?;
        if (board - top(world, self.deck.support, up)?).dot(out) < recovery::LONG_HAUL {
            return None;
        }
        let gap = (destination - board).dot(out);
        let radius = pilot.spec().radius;
        let room = SETBACK + radius;
        // The return flight lands on the stock side so the load can
        // swing under the hand on takeoff, even after a cut.
        if !recovery::space(world, pilot, self.deck, board, up, out, room) {
            return None;
        }
        if matches!(work, BoardWork::Fetch(_) | BoardWork::FromLog { .. }) {
            // A distant roof or a pickup on another support needs a
            // separate crossing. Leave room to launch beside the peg.
            return (gap.abs() >= 2.).then_some(board + out * SETBACK);
        }
        if gap > 0. {
            // Both stances are in the same gap between the boards.
            if !(PICKUP..=2.).contains(&gap)
                || !recovery::space(world, pilot, self.deck, board, up, out, gap + radius)
            {
                return None;
            }
        } else {
            // The only grip may be on the far side of a fallen log.
            // Check the space above it and room to land at the grip.
            if work == BoardWork::Replace
                || !(2.0..=7.).contains(&-gap)
                || !recovery::space(world, pilot, self.deck, board, up, -out, room)
                || !world.current_cuboid_is_clear(
                    (board + destination) * 0.5 + up * 1.7,
                    -out.angle_radians(),
                    Vec2::new(0.5 * gap.abs() + radius, 1.),
                    pilot.spec().collision_groups,
                    &[pilot.body().entity],
                )
            {
                return None;
            }
        }
        Some(board + out * gap.signum() * SETBACK)
    }
}

impl LoftBuilder {
    /// Start after landing at a surveyed stock stop.
    pub fn secure_stock() -> Self {
        Self {
            stage: SecureStock,
            ..Self::default()
        }
    }

    pub(super) fn free_stock(
        &mut self,
        loft: Loft,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        facing: f32,
        view: &mut ApproachView,
    ) -> Option<HandAction> {
        let peg = loft.on_bank(self.board(loft));
        let at = world.motion(peg.timber.body)?.position;
        // The first press counts immediately. Only the time between
        // presses recharges the suit before the peg comes out.
        let recharge = (Fastening::PRESS_SECONDS - view.dt).max(0.) / ENERGY_RECHARGE_SECONDS;
        let mut action = HandAction::default();
        let end = if self.stage == ReachAround { -1. } else { 1. };
        if let Some(walk) = view.line_up(view.across(at), end, loft.side * facing) {
            action.walk = walk;
        } else if view.suit.energy >= EXIT_CHARGE - recharge {
            // Leave enough charge to put it back if rain starts then.
            peg.floor_unpin_point(pilot, world, facing)?;
            self.withdrawing = true;
            self.press = true;
        }
        Some(action)
    }

    pub(super) fn tend_stock(
        &mut self,
        loft: Loft,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        facing: f32,
        view: &mut ApproachView,
    ) -> Option<HandAction> {
        let suit = view.suit;
        // If the shower catches the last press on the deck, spend
        // only the remainder of the same two seconds on a nearby roof.
        let deck = loft.stock_peg();
        let second = self.stage == SaveStock
            && !self.working_on_deck()
            && (deck.anchored(world) || self.withdrawing);
        let peg = if second {
            loft.on_bank(loft.roof)
        } else {
            deck
        };
        let mut input = HandAction::default();
        let grounded = suit.support.is_some_and(|s| s.collider == loft.ground);
        if self.stage == SaveStock {
            // Give the wood at most two seconds on the dry bank.
            // On the first visit the pilot needs to recharge here
            // anyway and can finish driving the peg while waiting.
            // After withdrawal, only put it back with exit charge.
            // A cancelled jump can bounce the boots clear
            // briefly while tipping the board. Allow this only within
            // three centimetres of the bank, without firing the pack.
            let grip = pilot.grip(world);
            let feet = suit.motion.position - suit.up * pilot.spec().half_height();
            let tipping = grip.is_some()
                && self.elapsed < TIP_SECONDS
                && !suit.grounded()
                && world
                    .nearest_boundary_point(loft.ground, feet)
                    .is_some_and(|(at, _)| at.distance_to(feet) < 0.03);
            if (!grounded && !tipping)
                || grip.is_some_and(|g| g.collider.entity != peg.timber.body.entity)
                || (self.withdrawing && suit.energy < EXIT_CHARGE)
                || self.elapsed > 2.
                || peg.anchored(world)
                || world.motion(peg.timber.body).is_none()
            {
                self.evacuate();
                return self.depart(loft, pilot, world, facing, view);
            }
            // A shower can start on the very tick after withdrawal.
            // Release the tool before asking it to drive the peg again.
            if self.withdrawing && grip.is_none() && self.elapsed <= view.dt {
                return Some(input);
            }
            if let Some(grip) = grip {
                return Some(self.lower_stock(
                    suit,
                    grip.side,
                    pilot.spec().walk_speed,
                    world.motion(peg.timber.body)?,
                    peg.timber.half,
                ));
            }
        } else if self.stage == CrossBank {
            return self.cross_bank(loft, pilot.spec(), world, view);
        } else if !grounded || pilot.grip(world).is_some() {
            return None;
        } else if peg.anchored(world) {
            let deck_x = view.across(world.motion(deck.timber.body)?.position);
            match loft.inspect(pilot, world)? {
                BoardWork::PullFree(mark) if view.across(mark) < deck_x => {
                    if suit.energy >= 0.995 {
                        self.begin(CrossBank);
                        input.jump_held = true;
                    }
                }
                BoardWork::PullFree(_) => self.begin(ReachAround),
                BoardWork::Replace => self.begin(NeedSpare),
                // Wait for enough charge to divert if rain starts
                // during the crossing to the other board.
                BoardWork::Fetch(_) => {
                    if suit.energy >= 0.99 {
                        self.begin(Outside);
                    }
                }
                BoardWork::FromLog { .. } => self.begin(Outside),
                _ => return None,
            }
            return Some(input);
        }

        let at = world.motion(peg.timber.body)?.position;
        let x = view.across(at);
        // The mark was surveyed before the flight. Don't chase a board
        // that has since rolled beyond the landing stance.
        let reach = if second {
            1.5
        } else {
            SETBACK + pilot.spec().radius
        };
        if (view.x - x).abs() > reach {
            if self.stage == SaveStock {
                self.evacuate();
                return self.depart(loft, pilot, world, facing, view);
            }
            return None;
        }
        let side = (view.x - x).signum();
        if peg.floor_point(pilot, world, facing).is_some() {
            self.press = true;
        } else if self.stage == SaveStock
            && view.height(at) - view.y + pilot.spec().half_height() > 0.13
        {
            // A tilted board can be leaning on the boot. Step clear.
            if self.elapsed >= 0.06 && (view.x - x).abs() < 0.46 {
                input.walk = loft.side * side * CAREFUL_WALK;
            }
        } else if let Some(walk) = view.line_up(x, side, facing * loft.side) {
            // Cross the gap at a brisk walk. Use the ordinary slow
            // approach for the last boot length and the turn.
            input.walk = if second && (view.x - x).abs() > PICKUP + 0.18 {
                -side * loft.side * 0.40
            } else {
                walk
            };
        }
        Some(input)
    }

    fn lower_stock(
        &self,
        suit: SpacelingSnapshot,
        side: f32,
        speed: f32,
        motion: BodyMotion,
        half: Vec2,
    ) -> HandAction {
        let mut input = HandAction::default();
        if self.elapsed < TIP_SECONDS {
            let out = right(suit.up) * side;
            let swing = (motion.linear_velocity - suit.motion.linear_velocity).dot(out);
            if swing > speed * CAREFUL_WALK {
                // Opening the hand now would throw the board beyond
                // reach. Wait until the pilot can keep up with it.
                return input;
            }
            // A board released upright can balance on its end.
            // Back up until its centre is past that narrow foot.
            let axis = Vec2::Y.rotate_radians(motion.angle);
            if axis.dot(out).abs() * half.y < half.x {
                input.walk = -side * CAREFUL_WALK;
                return input;
            }
        }
        input.toggle = true;
        input
    }

    fn cross_bank(
        &mut self,
        loft: Loft,
        spec: SpacelingSpec,
        world: &PhysicsWorld,
        view: &mut ApproachView,
    ) -> Option<HandAction> {
        let at = world.motion(loft.roof.timber.body)?.position;
        let feet = world.nearest_boundary_point(loft.ground, at)?.0;
        let x = view.across(feet) - SETBACK;
        let suit = view.suit;
        if suit.grounded() {
            if suit.support?.collider != loft.ground || (x - view.x).abs() > 0.3 {
                return None;
            }
            self.begin(ReachAround);
            return Some(HandAction::default());
        }
        let ground = world.collider_body(loft.ground)?;
        // Follow the bank here. The branch we will eventually
        // deliver to can sway independently of this landing.
        view.velocity = world.velocity_at_point(ground, feet)?;
        let height = view.height(feet) + 1.55 + spec.half_height();
        let climb = (suit.motion.linear_velocity - view.velocity).dot(suit.up);
        let mut input = view.fly(x, height, 4., 5.);
        input.jump_held = (x - view.x).abs() > 0.16 && climb < ((height - view.y) * 5.).min(4.);
        Some(input)
    }
}
