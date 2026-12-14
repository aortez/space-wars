//! An optional pilot for this bank. Only the ordinary walk, jump and grip
//! inputs cross back into the simulation. The gauges are for the observer.
use super::*;

const SECOND: u64 = FIXED_HZ as u64;
// Stop walking a little before the target. The moving wood coasts while
// the hand is still under load. This is a prediction, never a position fix.
const COAST_SECONDS: f32 = 0.18;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum Stage {
    Enter,
    Test,
    Dry,
    StepOut,
    Climb,
    Reach,
    Push,
    Settle,
    Stopped,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Builder {
    pub(super) stage: Stage,
    since: u64,
    wet: u64,
    target: f32,
    attempts: u8,
}

impl Builder {
    pub(crate) fn new(tick: u64) -> Self {
        Self {
            stage: Stage::Enter,
            since: tick,
            wet: 0,
            target: 0.,
            attempts: 0,
        }
    }

    fn start(&mut self, stage: Stage, tick: u64) {
        self.stage = stage;
        self.since = tick;
    }

    pub(crate) fn observe(self, out: &mut Vec<u8>) {
        out.extend([self.stage as u8, self.attempts]);
        out.extend(self.since.to_le_bytes());
        out.extend(self.wet.to_le_bytes());
        out.extend(self.target.to_le_bytes());
    }

    pub(crate) fn hint(self, tick: u64) -> String {
        let seconds = |ticks: u64| ticks as f32 / FIXED_HZ as f32;
        match self.stage {
            Stage::Enter => "Checking the foot of the bank",
            Stage::Test => {
                return format!(
                    "Standing test    {:.1} / {:.0} s    {:.2} s wet",
                    seconds(tick - self.since),
                    seconds(CYCLE),
                    seconds(self.wet)
                );
            }
            Stage::Dry => "Dry through a full shower",
            Stage::StepOut => "Wet suit    Stepping out to climb back up",
            Stage::Climb => "Wet suit    Climbing back over the bough",
            Stage::Reach => "Reaching for the back of the bough",
            Stage::Push => "Sliding the bough out over the bank",
            Stage::Settle => "Letting the bough settle",
            Stage::Stopped => "Stopped    Take over or tap K twice to reset",
        }
        .into()
    }

    fn test(&mut self, state: &SpacelingLabState, hit: bool, overhang: f32) {
        // A full cycle from any starting phase includes all seven seconds
        // of rain and all three seconds of runoff. Ignore the walk in.
        if self.stage == Stage::Dry && hit {
            self.start(Stage::Test, state.tick);
        }
        let elapsed = state.tick - self.since;
        self.wet += u64::from(hit);
        // Stay put for at least a second to sample the spot. A sustained
        // leak warrants an early trip back. Even one hit fails a full test.
        if (elapsed >= SECOND && self.wet >= SECOND / 5) || (self.wet > 0 && elapsed >= CYCLE) {
            // Try one suit width, or extend a leaky roof by a radius.
            // Aim to keep the center of the outer segment on the bank.
            let radius = state.spaceling_spec.radius;
            self.target = (2. * radius).max(overhang + radius);
            if self.attempts >= 2
                || self.target > BOUGH[1].half.x
                || !state.physics.contains_joint(HINGE)
            {
                self.start(Stage::Stopped, state.tick);
            } else {
                self.attempts += 1;
                self.start(Stage::StepOut, state.tick);
            }
        } else if self.stage == Stage::Test && elapsed >= CYCLE {
            self.attempts = 0;
            self.start(Stage::Dry, state.tick);
        }
    }

    pub(crate) fn decide(
        &mut self,
        state: &SpacelingLabState,
        suit_hit: bool,
    ) -> SpacelingLabAction {
        let mut input = SpacelingLabAction::default();
        let now = state.tick;
        let elapsed = now - self.since;
        let suit = state.spaceling_snapshot();
        let p = suit.motion.position;
        let vx = suit.motion.linear_velocity.x;
        let feet = p.y - state.spaceling_spec.half_height();
        let radius = state.spaceling_spec.radius;
        let floor = suit.grounded() && feet.abs() < 0.04;
        let still = suit.grounded() && vx.abs() < 0.1;
        let holding = state.grip().is_some();
        let [(back, top), (_, tip)] =
            BOUGH.map(|piece| state.physics.body_solid_bounds(piece.body).unwrap());
        let edge = tip.x.max(0.);
        let takeoff = edge + 0.5;
        let at_bank = floor && p.x <= WIDTH * 0.5 && still;

        // A dry tray can be blocked. Require an upright path from the
        // pocket all the way out to the takeoff point beside the roof.
        let half = Vec2::new((takeoff + radius) * 0.5, state.spaceling_spec.half_height());
        let timed_out = !matches!(self.stage, Stage::Test | Stage::Dry) && elapsed > 5 * SECOND;
        if timed_out
            || suit.needs_get_up()
            || !state.physics.current_cuboid_is_clear(
                half + Vec2::new(0.005, 0.005),
                0.,
                half,
                CollisionGroups::ALL,
                &[SPACELING_ID],
            )
        {
            self.stage = Stage::Stopped;
        }

        match self.stage {
            Stage::Enter => {
                if holding {
                    input.grip_held = !state.grip_was_held;
                } else if at_bank {
                    self.wet = 0;
                    self.start(Stage::Test, now);
                } else if floor {
                    if p.x > WIDTH * 0.5 {
                        input.walk = -0.42;
                    }
                } else if p.x < back.x && feet < top.y {
                    // Jump vertically until our boots clear the near end.
                    input.jump_held = still;
                } else if p.x < edge + radius {
                    input.walk = 1.;
                } else if vx > 0. {
                    input.walk = -0.35;
                }
            }
            Stage::Test | Stage::Dry => {
                if at_bank {
                    self.test(state, suit_hit, edge);
                } else {
                    self.start(Stage::Enter, now);
                }
            }
            Stage::StepOut => {
                // Leave enough room to rise beside the overhang.
                let gap = takeoff - p.x;
                if gap.abs() > 0.04 {
                    input.walk = (gap * 3.).clamp(-0.45, 0.45);
                } else if floor && still {
                    input.jump_held = true;
                    self.start(Stage::Climb, now);
                }
            }
            Stage::Climb => {
                // Use the bough itself as a step, then drop down behind it.
                if p.x < back.x - 0.4 {
                    if still {
                        self.start(Stage::Reach, now);
                    }
                } else if feet > 0.7 {
                    input.walk = -1.;
                }
            }
            Stage::Reach => {
                let distance = back.x - p.x;
                input.walk = ((distance - 0.43) * 2.).clamp(-0.5, 0.5);
                if still
                    && distance < 0.55
                    && state
                        .target()
                        .is_some_and(|(id, _)| id.entity == BOUGH[0].body.entity)
                {
                    input.grip_held = true;
                    self.start(Stage::Push, now);
                }
            }
            Stage::Push => {
                let speed = state
                    .physics
                    .motion(BOUGH[1].body)
                    .unwrap()
                    .linear_velocity
                    .x;
                if !holding {
                    self.start(Stage::Stopped, now);
                } else if tip.x + COAST_SECONDS * speed >= self.target {
                    self.start(Stage::Settle, now);
                } else if elapsed >= SECOND / 3 {
                    input.walk = 0.3;
                }
            }
            Stage::Settle => {
                if elapsed >= SECOND / 2 && still {
                    input.grip_held = holding;
                    self.start(Stage::Enter, now);
                }
            }
            Stage::Stopped => input.grip_held = holding && !state.grip_was_held,
        }
        input
    }
}
