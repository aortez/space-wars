//! The upper plank turns aside rain and the lower one carries the boots.
//! Either can wait loose on a shelf while the pilot fetches the other.
//! Fasten the roof first so the pilot can check the fit before moving in.
use super::super::{
    SpacelingAssembly, SpacelingSnapshot, SpacelingSpec, grip::HandAction, jetpack,
    joinery::TimberPeg, right,
};
use crate::{
    navigation::NavigationGoal,
    world::{ColliderId, ColliderRole, PhysicsWorld},
};
use engine_core::Vec2;

mod approach;
mod clearance;
mod crossing;
mod departure;
mod recovery;
mod site;
mod stock;
use super::build::FLOORBOARD_HALF;
use approach::ApproachView;
use clearance::Stance;
use crossing::Route;
pub use recovery::BoardWork;
pub use site::LoftSite;
use site::top;

/// Approach slowly enough for the free end of a board to swing
/// forward as the pilot brakes.
const SPEED: f32 = 2.6;
const PICKUP: f32 = 0.41;
/// Maximum walking effort while lining up a hand or stepping clear.
const CAREFUL_WALK: f32 = 0.16;
const LIP_CLEAR: f32 = 1.95;
/// Extra room for the two supports to flex under load after fastening.
const SWAY: f32 = 0.02;
/// Let a load swing under the hand before accelerating sideways.
const SWING_SECONDS: f32 = 0.53;
/// Leave enough charge to reach cover from the bank or branch.
const EXIT_CHARGE: f32 = 0.95;

#[derive(Clone, Copy, Debug)]
pub struct Loft {
    pub roof: TimberPeg,
    pub deck: TimberPeg,
    /// The ground the loose boards rest on at the workshop.
    pub ground: ColliderId,
    pub side: f32,
    /// Expected horizontal travel of a drop between the roof and deck.
    pub drift: Vec2,
}

impl Loft {
    /// The waiting deck can use its own peg while it rests on the bank.
    /// This joint cannot count as fastening it to the lower ledge.
    pub fn stock_peg(self) -> TimberPeg {
        self.on_bank(self.deck)
    }

    /// A second shower can catch the roof on the bank beside an
    /// already secured deck. Each board takes its own peg up the tree.
    pub(super) fn on_bank(self, board: TimberPeg) -> TimberPeg {
        TimberPeg {
            support: self.ground,
            ..board
        }
    }

    pub fn intact(self, world: &PhysicsWorld) -> bool {
        self.roof.anchored(world) && self.deck.anchored(world)
    }

    fn floor(self) -> ColliderId {
        ColliderId::new(self.deck.timber.body.entity, ColliderRole::PRIMARY, 0)
    }

    /// Check the overlap before pegging the deck and again while
    /// living there. The supports can move relative to one another.
    fn berth(self, world: &PhysicsWorld, up: Vec2, spec: SpacelingSpec, sway: f32) -> Option<Vec2> {
        let floor = world.motion(self.deck.timber.body)?.position;
        let roof = world.motion(self.roof.timber.body)?.position;
        // Aim midway between the shadow at the helmet and the boots.
        let gap = (roof - floor).dot(up);
        if gap <= 2. * spec.half_height() + 0.1 {
            return None;
        }
        let offset = (roof - floor + self.drift * (1. - spec.half_height() / gap)).dot(right(up));
        let margin = FLOORBOARD_HALF.y - spec.radius - 0.02;
        (offset.abs() + sway < 2. * margin)
            .then(|| floor + right(up) * offset.clamp(-margin, margin))
    }
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum LoftStage {
    #[default]
    Approach,
    Grip,
    Carry,
    Settle,
    Fasten,
    Recharge,
    WalkOff,
    Descend,
    Enter,
    Inside,
    Divert,
    Evacuate,
    Outside,
    Return,
    Stopped,
    Rejoin,
    ReachAround,
    PullFree,
    ChangeSides,
    Align,
    Slide,
    LiftBoots,
    StepAside,
    /// Fasten the waiting deck while the roof still needs work.
    SecureStock,
    /// Jump from the temporary peg to the far end of a blocked roof.
    CrossBank,
    /// The deck is safe. The host can now start cutting a new roof.
    NeedSpare,
    /// Set a just-released board back down before leaving for cover.
    SaveStock,
    /// Walk to the end of the log covering the deck.
    ReachLog,
    /// Push until the deck has an exposed grip.
    PushAside,
    /// Cross to a clear patch with the board still in hand.
    BankFlight,
    /// Recharge on solid ground before the last leg.
    BankRecharge,
}

use LoftStage::*;

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
enum Delivery {
    #[default]
    Roof,
    /// Leave the loose deck on the lower shelf until the roof is pegged.
    StoreDeck,
    Deck,
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
enum Pull {
    #[default]
    Across,
    /// A hop exposed the other end. Allow one full pull from there.
    Opposite,
    Upwind,
    Retry,
    Centre,
    /// Both ends are supported but there is too little overlap with the roof.
    Fit,
}

impl Pull {
    /// A second swing can carry the board past the middle of the
    /// shelf. Only pull again if it would move back towards the middle.
    fn for_berth(self, board: f32, feet: f32) -> Option<Self> {
        match self {
            Self::Across => Some(Self::Retry),
            Self::Retry | Self::Centre | Self::Opposite if board * (feet - board) < 0. => {
                Some(Self::Fit)
            }
            _ => None,
        }
    }

    /// A board that landed on end can fall flat beyond the middle
    /// of its support. Allow one last pull to bring it back across.
    fn correction(self, offset: f32, height: f32) -> Option<Self> {
        let off_centre = offset.abs() > FLOORBOARD_HALF.y;
        match self {
            Self::Across if off_centre || height > 0.20 => Some(Self::Retry),
            Self::Retry if off_centre && height < 0.10 => Some(Self::Centre),
            _ => None,
        }
    }
}

#[derive(Default, Clone, Copy, Debug)]
pub struct LoftBuilder {
    stage: LoftStage,
    delivery: Delivery,
    elapsed: f32,
    goal: Option<NavigationGoal>,
    press: bool,
    correcting: bool,
    cruise: bool,
    needs_landing: bool,
    /// Count before asking for takeoff. The floor can change under
    /// the boots before the suit gets to act on the request.
    launch_jumps: u64,
    /// Landing offset along the branch, chosen once under the roof.
    deck_shift: Option<f32>,
    pull: Pull,
    withdrawing: bool,
    stance: Stance,
    route: Route,
}

impl LoftBuilder {
    /// Wait off site with no unfinished grip or press. Inspect the
    /// surviving boards on return before resuming either delivery.
    pub fn away() -> Self {
        Self {
            stage: Outside,
            ..Self::default()
        }
    }

    /// A player may have stopped at either bearing or finished one
    /// delivery by hand. Resume from actual contacts and surviving pins.
    pub fn resume(loft: Loft, pilot: &SpacelingAssembly, world: &PhysicsWorld) -> Self {
        let suit = pilot.snapshot(world);
        let on = suit.and_then(|s| s.support).map(|s| s.collider);
        let roof = loft.roof.anchored(world);
        let mut delivery = if roof && on != Some(loft.roof.support) {
            Delivery::Deck
        } else {
            Delivery::Roof
        };
        let mut stance = Stance::Near;
        let stage = if let Some(grip) = pilot.grip(world)
            && on == Some(loft.ground)
        {
            // A player may hand over the lift with the deck already
            // in hand. Keep the roof first if it still needs a flight.
            if !roof
                && grip.collider.entity == loft.deck.timber.body.entity
                && world.joints_on(loft.roof.timber.body).next().is_none()
                && suit.is_some_and(|s| loft.roof.floor_contact(world, s.up).is_some())
            {
                delivery = Delivery::StoreDeck;
            }
            Grip
        } else if on == Some(loft.roof.support) && roof {
            Recharge
        } else if loft.intact(world) {
            if on == Some(loft.ground) {
                Return
            } else {
                Enter
            }
        } else if on == Some(loft.ground) {
            match loft.inspect(pilot, world) {
                // The approach to the loose board can be blocked on
                // landing. A pilot beside the tree can still go up.
                Some(BoardWork::StoreDeck(mark))
                    if suit.is_some_and(|s| {
                        (s.motion.position - mark).dot(right(s.up)).abs() < LIP_CLEAR
                    }) =>
                {
                    delivery = Delivery::StoreDeck;
                    Approach
                }
                Some(BoardWork::Fasten | BoardWork::StoreDeck(_)) => Rejoin,
                Some(BoardWork::PullFree(_)) => ReachAround,
                Some(BoardWork::Uncover(_)) => ReachLog,
                _ => Approach,
            }
        } else if !roof
            && on == Some(loft.deck.support)
            && suit.is_some_and(|s| loft.deck.floor_contact(world, s.up).is_some())
            && loft.inspect(pilot, world) == Some(BoardWork::Fasten)
        {
            // A player left the deck loose and handed back control.
            delivery = Delivery::StoreDeck;
            Recharge
        } else if on
            == Some(if roof {
                loft.deck.support
            } else {
                loft.roof.support
            })
        {
            Settle
        } else if let Some(footing) = on
            && let Some(BoardWork::FromLog {
                support,
                pull: true,
                ..
            }) = loft.inspect(pilot, world)
            && footing == support
        {
            stance = Stance::OnLog(footing);
            ReachAround
        } else {
            Approach
        };
        Self {
            stage,
            delivery,
            stance,
            ..Self::default()
        }
    }

    pub fn stage(self) -> LoftStage {
        self.stage
    }

    pub fn goal(self) -> Option<NavigationGoal> {
        self.goal
    }

    pub fn fasten_held(self) -> bool {
        self.press
    }

    pub fn working_on_deck(self) -> bool {
        self.delivery != Delivery::Roof
    }

    fn board(self, loft: Loft) -> TimberPeg {
        if self.working_on_deck() {
            loft.deck
        } else {
            loft.roof
        }
    }

    /// This trip puts the deck somewhere safe without fastening it.
    pub fn storing_deck(self) -> bool {
        self.delivery == Delivery::StoreDeck
    }

    /// Break off a delivery for weather. The pilot may be able to
    /// land with the deck under an anchored roof, or on a loose
    /// shelf to recharge. A broken support calls for immediate escape.
    pub fn interrupt_delivery(&mut self, needs_landing: bool, deck_stored: bool) {
        // Even on a short delivery the climb to cover can exceed the
        // remaining charge. Use the faster approach to the branch.
        if self.stage == Carry && needs_landing {
            self.cruise = true;
        }
        match self.stage {
            SecureStock => self.begin(SaveStock),
            // Finish protecting a nearby pair, or put down the deck
            // that was about to go up under a loose roof.
            ReachAround | PullFree if deck_stored && !self.working_on_deck() => {
                self.begin(SaveStock)
            }
            Approach | Grip if self.withdrawing || self.storing_deck() => self.begin(SaveStock),
            Carry if self.working_on_deck() && self.cruise => {
                // Finish the swing if the gust caught takeoff. At the
                // other end of the flight keep the chosen deck landing.
                // Changing aim at release can trap the board underfoot.
                self.stage = Divert;
                self.elapsed = self.elapsed.min(SWING_SECONDS);
            }
            Carry | Settle | Fasten | Recharge | Rejoin | Align | Slide | LiftBoots | StepAside => {
                self.begin(Divert)
            }
            Divert | SaveStock => {}
            _ => self.evacuate(),
        }
        if needs_landing && self.stage == Divert {
            self.needs_landing = true;
        }
    }

    /// A flood can cross the old high-water mark between releasing
    /// the load and touching down. Keep aiming for the dry landing
    /// until the pilot has enough charge to fly out again.
    pub fn charging_for_exit(self, suit: SpacelingSnapshot) -> bool {
        suit.energy < EXIT_CHARGE
            && ((self.stage == Divert && suit.grounded())
                || (self.delivery == Delivery::Deck
                    && matches!(self.stage, Divert | Enter | Inside)))
    }

    pub fn evacuate(&mut self) {
        if !matches!(self.stage, Evacuate | Outside | Stopped) {
            self.begin(Evacuate);
        }
    }

    pub fn revisit(&mut self, loft: Loft, world: &PhysicsWorld) -> bool {
        if self.stage != Outside || !loft.intact(world) {
            return false;
        }
        self.delivery = Delivery::Deck;
        self.cruise = false;
        self.begin(Return);
        true
    }

    fn begin(&mut self, stage: LoftStage) {
        self.stage = stage;
        self.deck_shift = None;
        self.elapsed = 0.;
        if stage != Divert {
            self.needs_landing = false;
        }
        if stage == Outside {
            self.withdrawing = false;
            self.stance = Stance::Near;
            self.pull = Pull::Across;
            self.route = Route::Direct;
        }
    }

    /// Call before the ordinary hand and suit controls. The host runs
    /// the same fastening action for a player or an automatic builder.
    /// Use the same eligible handles as the host's grip button.
    pub fn decide(
        &mut self,
        loft: Loft,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        facing: f32,
        dt: f32,
        eligible: impl Fn(ColliderId) -> bool,
    ) -> HandAction {
        self.goal = None;
        self.press = false;
        if !dt.is_finite() || dt <= 0. || matches!(self.stage, Outside | Stopped) {
            return HandAction::default();
        }
        self.elapsed += dt;
        self.work(loft, pilot, world, facing, dt, eligible)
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
        loft: Loft,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        facing: f32,
        dt: f32,
        eligible: impl Fn(ColliderId) -> bool,
    ) -> Option<HandAction> {
        let suit = pilot.snapshot(world)?;
        if suit.swimming || suit.needs_get_up() || (self.stage != Inside && self.elapsed > 8.) {
            return None;
        }
        let peg = self.board(loft);
        let grip = pilot.grip(world);
        if self.delivery == Delivery::Deck && !loft.roof.anchored(world) {
            self.evacuate();
        }
        // The launch command can precede actual liftoff. Under
        // pressure, trust the boots before committing to the flight.
        if self.stage == Divert
            && self.withdrawing
            && grip.is_some()
            && suit.support.is_some_and(|s| s.collider == loft.ground)
        {
            self.begin(SaveStock);
        }
        let mut view = ApproachView::new(loft, peg, world, suit, pilot.jetpack()?, self, dt)?;
        if matches!(self.stage, ReachLog | PushAside) {
            let action = self.uncover(loft, pilot, world, facing, eligible, &mut view)?;
            self.goal = view.goal;
            return Some(action);
        }
        if matches!(self.stage, SecureStock | CrossBank | SaveStock) {
            let action = self.tend_stock(loft, pilot, world, facing, &mut view)?;
            self.goal = view.goal;
            return Some(action);
        }
        if matches!(self.stage, Divert | WalkOff | Evacuate) {
            let action = self.depart(loft, pilot, world, facing, &mut view)?;
            self.goal = view.goal;
            return Some(action);
        }
        let out = loft.side;
        let id = peg.timber.body;
        let carrying = matches!(
            self.stage,
            Grip | Carry | PullFree | Slide | BankFlight | BankRecharge
        );
        if grip.map(|g| g.collider.entity) != carrying.then_some(id.entity) {
            return None;
        }
        let mut input = HandAction::default();
        let face = facing * out;
        match self.stage {
            Approach => {
                let mut ground = loft.ground;
                if suit.support.is_some_and(|s| s.collider != ground)
                    && let Some(BoardWork::FromLog { support, .. }) = loft.inspect(pilot, world)
                {
                    ground = support;
                }
                if loft.on_bank(peg).anchored(world) {
                    input = self.free_stock(loft, pilot, world, facing, &mut view)?;
                } else if !self.withdrawing || recovery::rests(world, peg, ground, suit.up) {
                    // The peg suppresses collisions with the bank. Wait for
                    // the solver to restore the board's bearing after release.
                    input = view.pickup(pilot, world, ground, peg, face, self)?;
                }
                if input.toggle {
                    if !loft.can_lift(world, peg, ground, suit.up) {
                        return None;
                    }
                    loft.route(world, pilot, peg, suit.up)?;
                    let (handle, _) = pilot.grip_target(world, facing, eligible)?;
                    if handle.entity == id.entity {
                        self.stance = Stance::Near;
                        self.begin(Grip);
                    } else {
                        // A log on the far end can be nearer to the hand.
                        // Try once from farther out on the bank.
                        if ground != loft.ground {
                            return None;
                        }
                        match self.stance {
                            Stance::Near if view.can_step_back(pilot, world, ground, peg) => {
                                self.stance = Stance::Wide;
                            }
                            Stance::Wide
                                if loft.obstruction(pilot, world, suit.up)?.0 == handle =>
                            {
                                self.begin(ReachLog);
                            }
                            _ => return None,
                        }
                        input.toggle = false;
                    }
                }
            }
            Grip | BankRecharge => {
                if self.stage == BankRecharge && suit.support?.collider != self.route.ground()? {
                    return None;
                }
                // A player can hand over a load halfway through a
                // recharge. Check the actual charge before either leg.
                if self.elapsed >= 0.58
                    && suit.grounded()
                    && suit.energy >= 0.999
                    && suit.relative_speed.abs() < 0.12
                {
                    self.route = loft.route(world, pilot, peg, suit.up)?;
                    self.cruise = view.x - PICKUP > recovery::LONG_HAUL;
                    if self.route == Route::Direct {
                        self.launch_jumps = suit.jumps;
                        self.begin(Carry);
                    } else if self.stage == Grip {
                        self.begin(BankFlight);
                    } else {
                        // The survey budgeted one stop. Don't chain
                        // short hops if the last leg is no longer safe.
                        return None;
                    }
                    input.jump_held = true;
                }
            }
            BankFlight => input = self.fly_to_bank(pilot, world, &mut view)?,
            Carry => {
                if suit.energy <= 0.01 {
                    return None;
                }
                input = view.deliver(self.elapsed, self.cruise);
                if input.toggle {
                    self.begin(Settle);
                }
            }
            ReachAround | PullFree | ChangeSides => {
                input = self.free_board(loft, pilot, world, face, &mut view)?;
            }
            Rejoin | Align | Slide => {
                input = self.seat_board(loft, peg, pilot, world, face, &mut view)?;
            }
            Settle | Fasten | LiftBoots | StepAside => {
                input = view.settle(self, pilot, world, loft, facing, eligible)?;
            }
            Recharge => {
                let safe = if self.storing_deck() {
                    loft.deck_on_ledge(world, suit.up)
                } else {
                    peg.anchored(world)
                };
                if !safe {
                    return None;
                }
                if suit.energy >= 0.989 {
                    self.begin(WalkOff);
                } else if view.x > 0.45 {
                    input.walk = -out * 0.025;
                }
            }
            Descend if self.route != Route::Direct => {
                input = self.fly_to_bank(pilot, world, &mut view)?
            }
            Descend => {
                if suit.grounded() {
                    self.delivery = Delivery::Deck;
                    self.begin(Approach);
                } else {
                    input = view.descend(loft, world)?;
                }
            }
            Enter | Inside | Return => {
                input = self.occupy(loft, pilot.spec(), world, &mut view);
            }
            NeedSpare => return None,
            _ => unreachable!(),
        }
        self.goal = view.goal;
        Some(input)
    }

    fn occupy(
        &mut self,
        loft: Loft,
        spec: SpacelingSpec,
        world: &PhysicsWorld,
        view: &mut ApproachView,
    ) -> HandAction {
        let suit = view.suit;
        let Some(mark) = loft
            .berth(world, suit.up, spec, 0.)
            .filter(|_| loft.intact(world))
        else {
            self.evacuate();
            return view.leave();
        };
        let support = suit.support.map(|s| s.collider);
        let x = view.across(mark);
        let distance = (view.x - x).abs();
        let mut input = HandAction::default();
        if self.stage == Return {
            if support == Some(loft.ground) {
                input = view.launch_empty();
            } else if self.cruise && !suit.grounded() && view.x - x > 3. {
                // No load to swing. Leave three metres to brake and
                // join the same final approach as a short climb.
                input = view.fly(1., approach::APPROACH_HEIGHT, jetpack::AIR_SPEED, 5.);
            } else if !suit.grounded() {
                input = view.climb_empty(x, 0.50);
            } else {
                self.begin(Enter);
            }
            return input;
        }
        // A small shift of the wood calls for a step in place. Losing
        // the deck or the shelter of the eave means entering again.
        if self.stage == Inside
            && (support != Some(loft.floor()) || distance > FLOORBOARD_HALF.y - spec.radius)
        {
            self.begin(Enter);
        }
        if self.stage == Enter && support == Some(loft.floor()) && distance < 0.012 {
            self.begin(Inside);
        }
        // Allow the limb to sway without shuffling on every tick.
        if self.stage == Enter || distance > 0.035 {
            self.correcting = true;
        }
        if distance < 0.008 {
            self.correcting = false;
        }
        if self.correcting {
            input.walk = view.walk(x);
        }
        input
    }
}
