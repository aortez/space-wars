//! Make room for a pull. The host picks a reachable load, the direction
//! away from the goal and a physical test of whether the space is clear.
//! This controller can only walk and press the same grip button as a person.
use super::grip::{GripMotion, HandObservation};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ClearanceStep {
    Pull,
    Recheck,
    LookAhead,
    PushAside,
    Return,
    Retry,
    Clear,
    Blocked,
}

#[derive(Default, Debug, Clone, Copy, PartialEq)]
pub struct ClearanceAction {
    pub walk: f32,
    pub toggle: bool,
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
                    // A short shove can free a suit width of room even when
                    // the object stops again within one grip measurement.
                    let space = (along - start) * self.away;
                    if pushing && (motion == GripMotion::Moving || space >= 2. * super::RADIUS) {
                        self.enter(Return);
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
                if let Some(other) = reachable.filter(|id| *id != self.load) {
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
        if holding && !matches!(self.step, Pull | PushAside | Retry) {
            action.toggle = !self.pressed;
        }
        self.pressed = action.toggle;
        action
    }
}

#[cfg(test)]
mod tests;
