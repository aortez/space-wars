//! An optional pilot for this bank. Only the ordinary walk, jump and grip
//! inputs cross back into the simulation. The gauges are for the observer.
use super::*;

const SECOND: u64 = FIXED_HZ as u64;
// Stop walking a little before the target. The moving wood coasts while
// the hand is still under load. This is a prediction, never a position fix.
const BOUGH_COAST: f32 = 0.18;
const LOADED_COAST: f32 = 0.06;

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
    Plan,
    Load,
    CheckBalance,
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
    pub(crate) fn new(tick: u64, layout: Layout) -> Self {
        Self {
            stage: match layout {
                Layout::Bough => Stage::Enter,
                Layout::Counterweight => Stage::Plan,
            },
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
            Stage::Settle => "Letting the wood settle",
            Stage::Stopped => "Stopped    Walk or grip to take over",
            Stage::Plan => "Checking how far the branch can reach",
            Stage::Load => "Moving the half log onto the branch",
            Stage::CheckBalance => "Checking the balance with hands free",
        }
        .into()
    }

    fn test(&mut self, state: &SpacelingLabState, trial: &Trial, overhang: f32) {
        // A full cycle from any starting phase includes all seven seconds
        // of rain and all three seconds of runoff. Ignore the walk in.
        if self.stage == Stage::Dry && trial.hit {
            self.start(Stage::Test, state.tick);
        }
        let elapsed = state.tick - self.since;
        self.wet += u64::from(trial.hit);
        // Stay put for at least a second to sample the spot. A sustained
        // leak warrants an early trip back. Even one hit fails a full test.
        if (elapsed >= SECOND && self.wet >= SECOND / 5) || (self.wet > 0 && elapsed >= CYCLE) {
            // The return climb relies on the hinged bough as a step.
            // Landing on the cantilever risks bringing it down.
            if trial.layout == Layout::Counterweight {
                self.start(Stage::Stopped, state.tick);
                return;
            }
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

    fn plan(&mut self, state: &SpacelingLabState, trial: &Trial) -> SpacelingLabAction {
        let mut input = SpacelingLabAction::default();
        let suit = state.spaceling_snapshot();
        if !suit.grounded() || state.tick - self.since < SECOND / 2 {
            return input;
        }
        let [branch, block] = TIMBER;
        if suit.motion.position.y < HEIGHT {
            self.start(Stage::Enter, state.tick);
        } else if trial.log_support(&state.physics).is_some() && state.grip().is_none() {
            self.start(Stage::CheckBalance, state.tick);
        } else {
            // To cover one suit width past the step, the branch alone
            // would tip. Could the half log at its rear keep it balanced?
            self.target = trial.layout.foot() + 2. * state.spaceling_spec.radius;
            let branch_x = self.target - branch.half.x;
            let block_x = branch_x - branch.half.x + block.half.x;
            let handle = state
                .grip()
                .map(|g| g.collider)
                .or_else(|| state.target().map(|(id, _)| id));
            if branch_x > 0.
                && pair_center(&state.physics, branch_x, block_x) < 0.
                && handle.is_some_and(|id| id.entity == block.body.entity)
            {
                input.grip_held = state.grip().is_none();
                self.start(Stage::Load, state.tick);
            } else {
                self.start(Stage::Stopped, state.tick);
            }
        }
        input
    }

    pub(crate) fn decide(
        &mut self,
        state: &SpacelingLabState,
        trial: &Trial,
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
        let weighted = trial.layout == Layout::Counterweight;
        let foot = trial.layout.foot();
        let [rear, other] = *trial.layout.wood();
        let front = if weighted { rear } else { other };
        let (back, top) = state.physics.body_solid_bounds(rear.body).unwrap();
        let tip = state.physics.body_solid_bounds(front.body).unwrap().1.x;
        let edge = tip.max(foot);
        let takeoff = edge + 0.5;
        let at_bank = floor && p.x <= foot + WIDTH * 0.5 && still;

        // A dry tray can be blocked. Require an upright path from the
        // pocket all the way out to the takeoff point beside the roof.
        let half = Vec2::new(
            (takeoff - foot + radius) * 0.5,
            state.spaceling_spec.half_height(),
        );
        let timed_out = !matches!(self.stage, Stage::Test | Stage::Dry) && elapsed > 5 * SECOND;
        if timed_out
            || suit.needs_get_up()
            || !state.physics.current_cuboid_is_clear(
                half + Vec2::new(foot + 0.005, 0.005),
                0.,
                half,
                CollisionGroups::ALL,
                &[SPACELING_ID],
            )
        {
            self.stage = Stage::Stopped;
        }

        match self.stage {
            Stage::Plan => return self.plan(state, trial),
            Stage::CheckBalance => {
                // Both bodies must settle under gravity after release.
                if elapsed >= SECOND
                    && still
                    && TIMBER.iter().all(|piece| {
                        let m = state.physics.motion(piece.body).unwrap();
                        m.linear_velocity.length() < 0.05 && m.angular_velocity.abs() < 0.05
                    })
                {
                    let balanced = match trial.log_support(&state.physics) {
                        Some(LogSupport::Branch { combined_center }) => combined_center < 0.,
                        Some(LogSupport::Braced) => true,
                        None => false,
                    };
                    if balanced
                        && edge > foot + radius
                        && p.x < 0.
                        && suit.support.is_some_and(|s| s.collider.entity == PLANET_ID)
                    {
                        self.start(Stage::Enter, now);
                    } else {
                        self.start(Stage::Stopped, now);
                    }
                }
            }
            Stage::Enter => {
                if holding {
                    input.grip_held = !state.grip_was_held;
                } else if at_bank {
                    self.wet = 0;
                    self.start(Stage::Test, now);
                } else if floor {
                    if p.x > foot + WIDTH * 0.5 {
                        input.walk = -0.42;
                    }
                } else if weighted && suit.grounded() && p.x < 0. {
                    // If we stepped back to free the log, approach the
                    // shelf first. A short jump lands on the overhang.
                    if p.x < SHELF - 3. * radius {
                        input.walk = 0.4;
                    } else if still {
                        input.jump_held = true;
                        input.walk = 1.;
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
                    self.test(state, trial, edge);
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
            Stage::Load | Stage::Push => {
                // The short branch stops sooner with a block on top.
                let (coast, grip_time, walk) = if weighted {
                    (LOADED_COAST, SECOND, 1.)
                } else {
                    (BOUGH_COAST, SECOND / 3, 0.3)
                };
                let speed = state.physics.motion(front.body).unwrap().linear_velocity.x;
                if !holding {
                    self.start(Stage::Stopped, now);
                } else if tip + coast * speed >= self.target {
                    self.start(Stage::Settle, now);
                } else if elapsed >= grip_time {
                    input.walk = walk;
                }
            }
            Stage::Settle => {
                let (delay, next) = if weighted {
                    (SECOND, Stage::CheckBalance)
                } else {
                    (SECOND / 2, Stage::Enter)
                };
                if elapsed >= delay && still {
                    input.grip_held = holding;
                    self.start(next, now);
                }
            }
            Stage::Stopped => input.grip_held = holding && !state.grip_was_held,
        }
        input
    }
}
