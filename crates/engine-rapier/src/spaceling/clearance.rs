//! Make room for a pull. The host picks a reachable load, the direction
//! away from the goal and a physical test of whether the space is clear.
//! Walk, grip and jump use the same buttons as the player.
pub use super::grip::HandAction as ClearanceAction;
use super::grip::{GripMotion, HAND_OFFSET, HandObservation};
use super::{RADIUS, SpacelingSnapshot};
use engine_core::Vec2;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum ClearanceStep {
    Pull,
    Recheck,
    LookAhead,
    PushAside,
    Return,
    Retry,
    Clear,
    Blocked,
    Lift,
}

#[derive(Debug, Clone, Copy)]
pub struct Clearance {
    load: u64,
    obstacle: Option<u64>,
    away: f32,
    step: ClearanceStep,
    elapsed: f32,
    took_hold_at: Option<f32>,
    pressed: bool,
}

impl Clearance {
    pub fn new(load: u64, away: f32) -> Self {
        Self {
            load,
            obstacle: None,
            away: away.signum(),
            step: ClearanceStep::Pull,
            elapsed: 0.,
            took_hold_at: None,
            pressed: false,
        }
    }

    /// Continue a pull that stalled in another task. Only try the obstruction
    /// that task saw in its path, even if something else moves into reach.
    pub(super) fn after_stall(load: u64, away: f32, obstacle: u64) -> Self {
        Self {
            step: ClearanceStep::Recheck,
            obstacle: Some(obstacle),
            pressed: true, // The caller just pressed grip to release the load.
            ..Self::new(load, away)
        }
    }

    /// The object to push, distinct from the load we want to retrieve.
    pub fn obstacle(&self) -> Option<u64> {
        self.obstacle
    }

    pub fn step(&self) -> ClearanceStep {
        self.step
    }

    pub fn finished(&self) -> bool {
        matches!(self.step, ClearanceStep::Clear | ClearanceStep::Blocked)
    }

    /// The host withdrew the objective. Send one last action to let go.
    pub fn abandon(&mut self) {
        self.enter(ClearanceStep::Blocked);
    }

    fn enter(&mut self, step: ClearanceStep) {
        self.step = step;
        self.elapsed = 0.;
        self.took_hold_at = None;
    }

    /// Call once per physics step with a fresh hand reading. A released load
    /// can still slide, so check the objective again before taking another.
    /// `along` measures the suit's position in meters along the local ground,
    /// increasing to the right, relative to the work site.
    pub fn decide(
        &mut self,
        hand: Option<HandObservation>,
        clear: bool,
        footing: bool,
        along: f32,
        dt: f32,
    ) -> ClearanceAction {
        self.advance(hand, clear, footing, along, None, dt)
    }

    /// Make room to resume a stalled fetch. The obstruction can roll away
    /// while we turn. Only a fresh reading of that piece can cancel the push.
    pub(super) fn clear_path(
        &mut self,
        suit: &SpacelingSnapshot,
        hand: Option<HandObservation>,
        along: impl Fn(Vec2) -> f32,
        dt: f32,
    ) -> ClearanceAction {
        let here = along(suit.motion.position);
        let footing = suit.grounded() && !suit.needs_get_up();
        let clear = footing
            && matches!(
                self.step,
                ClearanceStep::LookAhead | ClearanceStep::PushAside
            )
            && matches!(hand, Some(HandObservation::Reachable { object, point })
                if Some(object) == self.obstacle && (along(point) - here) * self.away > 2. * RADIUS);

        // The face of a tipping obstacle can move well before its center
        // does. Follow the contact the hand actually caught.
        let face = match hand {
            Some(HandObservation::Holding { point, .. }) => Some(along(point)),
            _ => None,
        };
        let reach = face.map(|at| (at - here) * self.away);
        self.advance(hand, clear, footing, face.unwrap_or(here), reach, dt)
    }

    fn advance(
        &mut self,
        hand: Option<HandObservation>,
        clear: bool,
        footing: bool,
        along: f32,
        reach: Option<f32>,
        dt: f32,
    ) -> ClearanceAction {
        let mut action = ClearanceAction::default();
        self.elapsed += dt;
        let holding = matches!(hand, Some(HandObservation::Holding { .. }));
        if clear && !self.finished() {
            // Closing at full reach can open the spot immediately. The grip
            // button must first come up before we can press it to let go.
            if holding && self.pressed {
                self.pressed = false;
                return action;
            }
            self.enter(ClearanceStep::Clear);
        }
        let reachable = match hand {
            Some(HandObservation::Reachable { object, .. }) => Some(object),
            _ => None,
        };
        use ClearanceStep::*;
        match self.step {
            Clear | Blocked => {}
            Lift => {
                // The lift deliberately leaves the ground. Release as soon
                // as the face moves a suit width, before it can swing back.
                let travel = (along - self.took_hold_at.unwrap()) * self.away;
                if !matches!(hand, Some(HandObservation::Holding { object, .. }) if Some(object) == self.obstacle)
                {
                    self.enter(Blocked);
                } else if travel >= 2. * RADIUS {
                    self.enter(Return);
                } else if self.elapsed >= 0.5 {
                    self.enter(Blocked);
                }
            }
            _ if !footing => {
                // Losing support says nothing about how heavy the load is.
                if self.elapsed > 3. {
                    self.enter(Blocked);
                }
            }
            Pull | PushAside | Retry => {
                let pushing = self.step == PushAside;
                let goal = if pushing {
                    self.obstacle
                } else {
                    Some(self.load)
                };
                let pace = if pushing { 0.60 } else { 0.33 };
                if let Some(HandObservation::Holding { object, motion, .. }) = hand
                    && Some(object) == goal
                {
                    if self.took_hold_at.is_none() {
                        self.elapsed = 0.;
                    }
                    let start = *self.took_hold_at.get_or_insert(along);
                    let space = (along - start) * self.away;
                    let moved = motion == GripMotion::Moving || space >= 2. * RADIUS;
                    // If the wood is still pressed against the suit, follow
                    // through until the arm opens or one arm's length at most.
                    let crowded = reach.is_some_and(|r| r < HAND_OFFSET * 0.5);
                    if pushing && moved && (!crowded || space >= HAND_OFFSET) {
                        self.enter(Return);
                    } else if pushing
                        && motion == GripMotion::Stalled
                        && space > 0.
                        && reach.is_some_and(|r| r > 0. && r < 2. * RADIUS)
                    {
                        // The near end gave a little, then caught under the
                        // compressed arm. Lift it once with the grip intact.
                        self.enter(Lift);
                        self.took_hold_at = Some(along);
                    } else if motion == GripMotion::Stalled || self.elapsed > 2.5 {
                        self.enter(if self.step == Pull { Recheck } else { Blocked });
                    } else if pushing || self.elapsed >= 0.28 {
                        // Step into a push. Before backing away for a pull,
                        // let the arm take up the load so the hand won't slip.
                        action.walk = self.away * pace;
                    }
                } else if self.took_hold_at.is_none() && reachable == goal && !self.pressed {
                    action.toggle = true;
                } else {
                    self.enter(if self.step == Pull { Recheck } else { Blocked });
                }
            }
            // The hand reports a slip briefly instead of what is in reach.
            // Let the reading clear before deciding there is nothing to move.
            Recheck if matches!(hand, Some(HandObservation::Lost(_))) => {
                if self.elapsed > 1.25 {
                    self.enter(Blocked);
                }
            }
            Recheck if self.elapsed >= 0.5 => {
                // Turn once. Only the next reading can tell us what is
                // within reach on the other side of the suit.
                self.enter(LookAhead);
                action.walk = 0.2 * self.away;
            }
            Recheck => {}
            LookAhead => {
                if let Some(other) = reachable.filter(|id| {
                    *id != self.load && self.obstacle.is_none_or(|expected| expected == *id)
                }) {
                    self.obstacle = Some(other);
                    self.enter(PushAside);
                } else {
                    self.enter(Blocked);
                }
            }
            Return => {
                if reachable == Some(self.load) {
                    self.enter(Retry);
                } else if self.elapsed > 2. {
                    self.enter(Blocked);
                } else if self.elapsed >= 0.35 {
                    action.walk = -0.30 * self.away;
                }
            }
        }
        if self.step == Lift {
            // Two ticks at 60 Hz. The same short hop gets one tick of
            // thrust if a pack is equipped, armed and has energy.
            action.jump_held = self.elapsed < 1. / 30.;
            action.walk = 0.2 * self.away;
        } else if holding && !matches!(self.step, Pull | PushAside | Retry) {
            action.toggle = !self.pressed;
        }
        self.pressed = action.toggle;
        action
    }
}

#[cfg(test)]
mod tests;
