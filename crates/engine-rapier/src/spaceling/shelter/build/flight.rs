//! Approach with a clear jump, then make each lift with one continuous
//! grip. Brake relative to the site even after a swinging load touches
//! the boots and changes the jetpack's takeoff frame.
use super::*;

impl SiteView {
    /// A suspended load tilts by roughly drag acceleration divided by
    /// gravity. Its centre trails the hand by half the tip's offset.
    fn trail(&self) -> f32 {
        self.half_length * self.drag / crate::SURFACE_GRAVITY
    }

    /// Draw the roof farther over the board. An exposed lip catches
    /// wind-driven drops and carries them straight to the boots.
    fn eave(&self) -> f32 {
        if self.deck.is_some() { 0.11 } else { 0. }
    }
}

// A short jump, then pulse the pack once the boots clear the stock.
// Wait until overhead before descending to the landing.
pub(super) fn crossing_height(across: f32, floor: f32) -> f32 {
    if across < 0.10 { floor - 0.03 } else { 2.05 }
}

pub(super) fn cross_empty(
    suit: SpacelingSnapshot,
    pack: JetpackSnapshot,
    goal: NavigationGoal,
    height: f32,
    airborne: f32,
) -> HandAction {
    let up = suit.up;
    let delta = goal.position - suit.motion.position;
    let across = delta.dot(right(up));
    let frame = (goal.velocity - pack.reference_velocity).dot(right(up));
    let speed = (across * 6.).clamp(-3.3, 3.3);
    let climb = (suit.motion.linear_velocity - goal.velocity).dot(up);
    HandAction {
        walk: if height < 1.8 && across.abs() > 0.1 {
            0.
        } else {
            ((speed + frame) / jetpack::AIR_SPEED).clamp(-1., 1.)
        },
        jump_held: airborne >= 0.08 && climb < super::super::climb_speed(delta.dot(up)),
        toggle: false,
    }
}

impl ShelterBuilder {
    fn steer(&mut self, v: &SiteView, target: Vec2, speed: f32, gain: f32) -> HandAction {
        let goal = self.aim(v, target.x, target.y);
        let delta = goal.position - v.suit.motion.position;
        let frame = (goal.velocity - v.pack.reference_velocity).dot(v.out);
        let mut along = (delta.dot(v.out) * gain).clamp(-speed, speed);
        if self.stage == Lift && self.roof {
            // Damp the swing about its trailing position.
            let swing = v.load.x - v.here.x - HAND_OFFSET + v.trail();
            along = (along + 4. * swing).clamp(-4., 4.);
        }
        let rise = delta.dot(v.up);
        let climb = (v.suit.motion.linear_velocity - goal.velocity).dot(v.up);
        let mut vertical = super::super::climb_speed(rise);
        if v.spliced {
            match self.stage {
                // The beam can swing back into the boots hard enough
                // to snap the splice at the hand.
                Lift => vertical = vertical.min(2.25),
                // When the post moves toward us, drag carries the far
                // seam past its edge. Ease it over the corner. In the
                // other direction a slow descent falls short of the post.
                Pull if v.velocity.dot(v.out) < -0.1 => vertical = vertical.max(-1.65),
                _ => {}
            }
        }
        HandAction {
            walk: v.side * ((along + frame) / jetpack::AIR_SPEED).clamp(-1., 1.),
            jump_held: !v.suit.grounded() && climb < vertical,
            toggle: false,
        }
    }

    /// Unladen crossing to the far side of a pickup or a misplaced block.
    pub(super) fn cross(&mut self, v: &SiteView, x: f32, floor: f32) -> HandAction {
        if v.suit.grounded() {
            if self.airborne {
                self.begin(match self.stage {
                    CrossBase => Peg,
                    GoAround => Align,
                    CrossFloor => PushFloor,
                    CrossStock => PushStock,
                    Mount => Splice,
                    _ => Approach,
                });
            } else if self.steady > 0. {
                // Takeoff did not leave the ground (e.g. jump was already held
                // on manual handoff). Release for one tick to get a fresh edge.
                self.steady = 0.;
            } else if v.suit.energy >= 0.99 && v.suit.relative_speed.abs() < 0.1 {
                self.steady = self.elapsed;
                return HandAction {
                    jump_held: true,
                    ..Default::default()
                };
            }
            return HandAction::default();
        }
        self.airborne = true;
        let y = crossing_height((x - v.here.x).abs(), floor);
        let goal = self.aim(v, x, y);
        cross_empty(v.suit, v.pack, goal, v.here.y, self.elapsed - self.steady)
    }

    fn loaded(&mut self, v: &SiteView, target: Vec2, speed: f32, gain: f32) -> HandAction {
        let mut input = self.steer(v, target, speed, gain);
        if self.stage == Lift {
            // Tap jump, let the load take up the slack, then build
            // horizontal speed once it has swung clear of the ground.
            if self.elapsed < if self.roof { 0.08 } else { 0.10 } {
                input.jump_held = false;
            }
            // Let the spliced beam swing past the boots before
            // accelerating sideways with its weight on one seam.
            let clearance = if v.spliced { 0.60 } else { 0.47 };
            if self.elapsed < clearance {
                // Move toward the heavy block as the line tightens.
                // Pulling straight up by a corner can topple the suit.
                input.walk = if self.roof {
                    0.
                } else {
                    // Follow the speed the load loses to drag during
                    // the first eighth of a second of the lift.
                    let speed = 0.9 + v.drag * 0.125;
                    -v.side * (speed / jetpack::AIR_SPEED).min(1.)
                };
            }
        }
        input
    }

    fn release(&mut self, v: &SiteView) -> HandAction {
        self.begin(Land);
        let mut action = self.land(v);
        action.toggle = true;
        action
    }

    pub(super) fn fly_block(&mut self, v: &SiteView) -> HandAction {
        let clear = v.load.y > 0.90 || v.here.x < 1.12;
        // Let the load trail the hand without changing when we start
        // descending. Keep the whole release window over the wall.
        let descent = 0.60;
        let tolerance = 0.03;
        let x = if clear {
            (0.52 + v.trail()).min(descent - tolerance)
        } else {
            1.27
        };
        let y = (if v.here.x > descent { 1.71 } else { 1.26 }) + v.rise();
        let climb = (v.suit.motion.linear_velocity - v.velocity).dot(v.up);
        if clear
            && (v.here.x - x).abs() < tolerance
            && (v.here.y - y).abs() < 0.10
            && climb.abs() < 0.5
            && v.load.x.abs() < 0.21
            && v.load.y > 0.70 + v.rise()
        {
            return self.release(v);
        }
        // A block swinging under the boots can tip the suit past
        // its recovery angle. Ease off before the final approach.
        let lean = v.side * Vec2::from_radians(v.suit.motion.angle).dot(v.up);
        let speed = if lean.abs() > 0.60 && v.here.x > descent {
            0.9
        } else {
            1.2
        };
        let mut input = self.loaded(v, Vec2::new(x, y), speed, 2.5);
        // At about 40° toward the block the suit has only 5° left
        // before it loses balance. Brake by 1 m/s, even on descent.
        if lean > 0.64 {
            input.walk = (input.walk + v.side / jetpack::AIR_SPEED).clamp(-1., 1.);
        }
        input
    }

    /// Approach with the branch hanging. Lower its far end onto the
    /// wall and back away so that the long face lies across the top.
    pub(super) fn fly_branch(&mut self, v: &SiteView, tip: Vec2) -> HandAction {
        // Lead the wall with the hand until the free end is above it.
        // As the end lands, pivot about the real wall again.
        let aim = v.wall.x - 0.35 + 2. * v.trail();
        let span = 2. * v.half_length;
        let dx = aim - v.here.x;
        let speed = (v.suit.motion.linear_velocity - v.velocity).dot(v.out);
        if self.stage == Lift && dx.abs() < 0.18 && speed.abs() < 1.2 && tip.x.abs() < 0.65 {
            self.begin(Lower);
        }
        // Brake with the end just above the post. Pulling while the
        // branch is still dropping can hammer the joint out of the wall.
        if self.stage == Lower && tip.y < 1.20 + v.rise() {
            self.begin(Pull);
        }
        match self.stage {
            Lift => self.loaded(
                v,
                Vec2::new(aim, 3.05 + v.rise() + (span - 1.60)),
                2.15,
                2.5,
            ),
            Lower => {
                // On a short approach the branch hangs almost upright.
                // Ease it down until the tip swings past the far edge of
                // the post so it cannot drive straight into the seam.
                let mut height = 2.60 + v.rise() + (span - 1.60);
                if tip.x < v.wall.x + v.base_size.x * 0.5 {
                    height += (v.here.y - height).max(0.) * 0.5;
                }
                self.loaded(v, Vec2::new(v.wall.x - 0.34, height), 1.2, 4.)
            }
            Pull => {
                // Keep the open end over the same spot on the ground
                // even when the assembled roof is shorter than a branch.
                let resting = 1. + 0.5 * v.thickness + v.rise();
                let target = Vec2::new(v.wall.x - 1.20 - v.eave(), resting + 0.085);
                let margin = if v.spliced { v.thickness } else { 0.125 };
                let climb = (v.suit.motion.linear_velocity - v.velocity).dot(v.up);
                if (v.here.x - target.x).abs() < 0.04
                    && (v.here.y - target.y).abs() < 0.13
                    && climb.abs() < 0.8
                    && (v.load.x - v.wall.x).abs() < v.base_size.x * 0.5 - margin
                    && (v.load.y - resting).abs() < 0.06
                {
                    return self.release(v);
                }
                self.loaded(v, target, 2.5, 4.)
            }
            _ => unreachable!(),
        }
    }

    pub(super) fn land(&mut self, v: &SiteView) -> HandAction {
        let x = if self.roof {
            v.wall.x - 1.27 - v.eave()
        } else {
            0.78
        };
        let mut input = self.steer(v, Vec2::new(x, 0.45), 2., 4.);
        let climb = (v.suit.motion.linear_velocity - v.velocity).dot(v.up);
        input.jump_held = !v.suit.grounded()
            && if self.roof {
                climb < -4.
            } else {
                self.elapsed < 0.2 && climb < 0.
            };
        input
    }
}
