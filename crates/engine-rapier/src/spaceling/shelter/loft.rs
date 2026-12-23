//! Two trips to a pair of shelves. The top plank turns aside rain,
//! the lower one carries the boots. Leave by walking off the lip so
//! a jump never drives the helmet into the shelf overhead.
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
mod recovery;
mod site;
use super::build::FLOORBOARD_HALF;
use approach::ApproachView;
pub use recovery::BoardWork;
pub use site::LoftSite;
use site::top;

/// Approach slowly enough for the free end of a board to swing
/// forward as the pilot brakes.
const SPEED: f32 = 2.6;
const PICKUP: f32 = 0.41;
const LIP_CLEAR: f32 = 1.95;
/// Extra room for the two supports to flex under load after fastening.
const SWAY: f32 = 0.02;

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
}

use LoftStage::*;

#[derive(Default, Clone, Copy, Debug)]
pub struct LoftBuilder {
    stage: LoftStage,
    deck: bool,
    elapsed: f32,
    goal: Option<NavigationGoal>,
    press: bool,
    correcting: bool,
    cruise: bool,
    realigned: bool,
}

impl LoftBuilder {
    /// A player may have stopped at either bearing or finished one
    /// delivery by hand. Resume from actual contacts and surviving pins.
    pub fn resume(loft: Loft, pilot: &SpacelingAssembly, world: &PhysicsWorld) -> Self {
        let on = pilot
            .snapshot(world)
            .and_then(|s| s.support)
            .map(|s| s.collider);
        let roof = loft.roof.anchored(world);
        let deck = roof && on != Some(loft.roof.support);
        let peg = if deck { loft.deck } else { loft.roof };
        let stage = if pilot.grip(world).is_some() && on == Some(loft.ground) {
            // The next decision checks the held piece before jumping.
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
                Some(BoardWork::Fasten) => Rejoin,
                Some(BoardWork::PullFree(_)) => ReachAround,
                _ => Approach,
            }
        } else if on == Some(peg.support) {
            Settle
        } else {
            Approach
        };
        Self {
            stage,
            deck,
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
        self.deck
    }

    /// Stop the delivery when weather cuts it short. If the pilot
    /// is already over the lip with little charge left, finish landing
    /// empty-handed. A broken support still calls for immediate escape.
    pub fn interrupt_delivery(&mut self) {
        match self.stage {
            Carry | Settle | Fasten | Recharge | Rejoin | Align | Slide | LiftBoots | StepAside => {
                self.begin(Divert)
            }
            Divert => {}
            _ => self.evacuate(),
        }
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
        self.deck = true;
        self.begin(Return);
        true
    }

    fn begin(&mut self, stage: LoftStage) {
        self.stage = stage;
        self.elapsed = 0.;
    }

    /// Call before the ordinary hand and suit controls. The host runs
    /// the same fastening action for a player or an automatic builder.
    pub fn decide(
        &mut self,
        loft: Loft,
        pilot: &SpacelingAssembly,
        world: &PhysicsWorld,
        facing: f32,
        dt: f32,
    ) -> HandAction {
        self.goal = None;
        self.press = false;
        if !dt.is_finite() || dt <= 0. || matches!(self.stage, Outside | Stopped) {
            return HandAction::default();
        }
        self.elapsed += dt;
        self.work(loft, pilot, world, facing, dt)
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
    ) -> Option<HandAction> {
        let suit = pilot.snapshot(world)?;
        if suit.swimming || suit.needs_get_up() || (self.stage != Inside && self.elapsed > 8.) {
            return None;
        }
        let peg = if self.deck { loft.deck } else { loft.roof };
        let grip = pilot.grip(world);
        if self.deck && !loft.roof.anchored(world) {
            self.evacuate();
        }
        let mut view = ApproachView::new(loft, peg, world, suit, pilot.jetpack()?, self, dt)?;
        if self.stage == Divert {
            // A dropped board can slide, or the boots can settle on a
            // neighbouring limb. Any real foothold allows a recharge.
            if suit.grounded() && suit.energy < 0.95 {
                return Some(HandAction {
                    toggle: grip.is_some(),
                    ..Default::default()
                });
            }
            // On a long return we may need a recharge well before
            // the final approach. Once level with the ledge, the
            // rest of the planned crossing costs less without cargo.
            let near = view.x < 4.5;
            if !suit.grounded() && view.y >= 0.35 && suit.energy < 0.75 && (near || self.cruise) {
                let height = if view.x > 0.7 { 0.66 } else { 0.41 };
                let speed = if near { 3. } else { recovery::CRUISE };
                let mut action = view.fly(0.38, height, speed, 5.);
                action.toggle = grip.is_some();
                self.goal = view.goal;
                return Some(action);
            }
            self.evacuate();
        }
        if matches!(self.stage, WalkOff | Evacuate) {
            let a = view.leave();
            self.goal = view.goal;
            if view.x >= LIP_CLEAR {
                if self.stage == WalkOff {
                    self.realigned = false;
                    if loft.deck_on_ledge(world, suit.up) {
                        self.deck = true;
                        self.begin(Rejoin);
                    } else {
                        self.begin(Descend);
                    }
                } else {
                    self.begin(Outside);
                }
            }
            return Some(HandAction {
                toggle: grip.is_some(),
                ..a
            });
        }
        let out = loft.side;
        let id = peg.timber.body;
        let carrying = matches!(self.stage, Grip | Carry | PullFree | Slide);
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
                input = view.pickup(pilot, world, ground, peg, face, self.elapsed)?;
                if input.toggle {
                    self.begin(Grip);
                }
            }
            Grip => {
                if self.elapsed >= 0.58 && suit.relative_speed.abs() < 0.12 {
                    self.cruise = view.x - PICKUP > recovery::LONG_HAUL;
                    self.begin(Carry);
                    input.jump_held = true;
                }
            }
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
                input = view.settle(self, pilot, world, loft, peg, facing)?;
            }
            Recharge => {
                if !peg.anchored(world) {
                    return None;
                }
                if suit.energy >= 0.989 {
                    self.begin(WalkOff);
                } else if view.x > 0.45 {
                    input.walk = -out * 0.025;
                }
            }
            Descend => {
                let next = world.motion(loft.deck.timber.body)?.position;
                let x = view.across(next) + PICKUP;
                let height = view.height(next) + 0.38;
                if suit.grounded() {
                    self.deck = true;
                    self.begin(Approach);
                } else {
                    input = view.fly(
                        x,
                        if (x - view.x).abs() > 0.10 {
                            height + 1.22
                        } else {
                            height
                        },
                        if (x - view.x).abs() > 8. {
                            recovery::CRUISE
                        } else {
                            4.
                        },
                        5.,
                    );
                }
            }
            Enter | Inside | Return => {
                input = self.occupy(loft, pilot.spec(), world, &mut view);
            }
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
