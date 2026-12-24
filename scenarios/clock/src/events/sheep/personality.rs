//! A visit chooses the running order once. These are requests to the
//! grounded actor. Neither a pause nor a change of pace moves its body.

use super::{Course, FLOCK, HALF, HZ, Sheep};
use rand::{Rng, SeedableRng, rngs::StdRng, seq::SliceRandom};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Style {
    Steady,
    Eager,
    Cautious,
    Sleepy,
    ShowOff,
    Peek,
    Doze,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Jump {
    pub pace: f32,
    pub rise: f32,
}

impl Jump {
    /// Vertical speed at takeoff and horizontal distance to the apex.
    /// Route checks and the gather pose use the same arc as the actor.
    pub(super) fn launch(self, gravity: f32) -> (f32, f32) {
        let speed = (2.0 * gravity * self.rise).sqrt();
        (speed, self.pace * speed / gravity)
    }
}

pub(super) const ORDINARY: Jump = Jump {
    pace: 12.5,
    rise: 4.65,
};
pub(super) const BIGGEST: Jump = Jump {
    pace: 18.5,
    rise: 7.85,
};
pub(crate) const NAP: f32 = 1.35;

impl Style {
    pub(super) fn stops_at_fence(self) -> bool {
        matches!(self, Self::Cautious | Self::Doze)
    }

    pub(super) fn jump(self, course: Course) -> Jump {
        if !course.high {
            return ORDINARY;
        }
        match self {
            Self::Steady => ORDINARY,
            Self::Eager => Jump {
                pace: 14.5,
                rise: 5.45,
            },
            Self::Cautious => Jump {
                pace: 13.5,
                rise: 4.75,
            },
            Self::Sleepy => Jump {
                pace: 12.0,
                rise: 4.45,
            },
            Self::ShowOff => Jump {
                pace: 12.75,
                rise: 7.45,
            },
            Self::Peek => BIGGEST,
            Self::Doze => Jump {
                pace: 15.0,
                rise: 6.15,
            },
        }
    }

    pub(super) fn entrance_speed(self) -> f32 {
        match self {
            Self::Peek => 6.0,
            Self::Sleepy => 9.25,
            Self::Doze | Self::Cautious => 15.0,
            Self::Eager => 14.5,
            _ => ORDINARY.pace,
        }
    }

    /// Ground covered between successive plants of the same hoof, in metres.
    pub(crate) fn stride_length(self) -> f32 {
        match self {
            Self::Eager => 3.2,
            Self::Sleepy | Self::Peek => 4.0,
            _ => 3.6,
        }
    }

    pub(super) fn exit_speed(self) -> f32 {
        match self {
            Self::Peek => 17.0,
            Self::Doze => 16.5,
            Self::Eager => 14.5,
            Self::Sleepy => ORDINARY.pace,
            _ => 13.5,
        }
    }
}

pub(super) fn cast(seed: u64, course: Course) -> [Style; FLOCK] {
    use Style::*;
    let mut rng = StdRng::seed_from_u64(seed);
    // A very long stretch of floor leaves no time for a stop and a
    // second run-up. Send the quicker runners at either end of the line.
    if course.entry_interval() < 3 * HZ + HZ / 5 {
        return [Eager, Eager, Steady, ShowOff, Eager, Eager];
    }
    let finale = course.high && course.fence_x == 0.0;
    let last = match rng.random_range(0..16) {
        0 if finale => Peek,
        1 if finale => Doze,
        2..=5 => ShowOff,
        _ => Steady,
    };
    if matches!(last, Peek | Doze) {
        // One long hesitation per visit. Save it for the last sheep.
        return [Eager, Steady, ShowOff, Steady, Eager, last];
    }
    let mut flock = [Eager, Cautious, Sleepy, ShowOff, Eager, last];
    flock[1..4].shuffle(&mut rng);
    flock[if rng.random_bool(0.5) { 0 } else { 4 }] = Steady;
    flock
}

/// Grounded stages before the ordinary run-up. Only the actual door,
/// fence, rail contact and distance to the takeoff point cue each move.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Approach {
    Enter,
    Look(f32),
    Reverse,
    Hidden(f32),
    Run,
}

impl Sheep {
    pub(super) fn approach_speed(&mut self, course: Course, lead: f32, dt: f32) -> f32 {
        use Approach::*;
        let distance = -course.along(self.at.x);
        let inside = self.at.x * course.direction + course.edge + HALF.x;
        let style = self.style;
        match self.approach {
            Enter => match style {
                Style::Peek if inside >= 3.75 => {
                    self.approach = Look(0.62);
                    0.0
                }
                Style::Cautious if distance <= 12.25 => {
                    self.approach = Look(0.95);
                    0.0
                }
                Style::Doze if self.on_rail => {
                    self.approach = Look(NAP);
                    0.0
                }
                Style::Doze if distance < 9.5 => 2.25,
                Style::Peek | Style::Doze | Style::Cautious => style.entrance_speed(),
                _ if distance > 26.0 => style.entrance_speed(),
                _ => {
                    self.approach = Run;
                    self.jump.pace
                }
            },
            Look(left) => {
                self.approach = if left > dt { Look(left - dt) } else { Reverse };
                0.0
            }
            Reverse if style == Style::Peek => {
                // Back just out of sight, retaining a toehold on the slab.
                if inside <= 0.65 {
                    self.approach = Hidden(0.32);
                    0.0
                } else {
                    -(2.0 * 24.0 * (inside - 0.5)).sqrt().min(8.0)
                }
            }
            Hidden(left) => {
                self.approach = if left > dt { Hidden(left - dt) } else { Run };
                0.0
            }
            Reverse if distance < lead + super::actor::RUN_UP => -8.5,
            Reverse | Run => {
                self.approach = Run;
                self.jump.pace
            }
        }
    }
}
