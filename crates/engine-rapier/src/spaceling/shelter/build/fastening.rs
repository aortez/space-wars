//! A held, interruptible action. Only this part of the build writes
//! to the physics world. A player and a scripted pilot use it alike.
use super::*;

/// Time on one joint does not count toward any other joint. Releasing
/// the control, losing the bearing face or taking a grip resets the fit.
#[derive(Clone, Copy, Debug, Default)]
pub struct Fastening {
    joint: Option<JointId>,
    hand: Option<Vec2>,
    // Accumulating 60 steps of 1/60 in f32 can cost a whole extra tick.
    elapsed: f64,
}

impl Fastening {
    pub fn hand(&self) -> Option<Vec2> {
        self.hand
    }

    pub fn progress(&self) -> f32 {
        self.elapsed as f32
    }

    pub fn apply(
        &mut self,
        site: ShelterSite,
        pilot: &SpacelingAssembly,
        world: &mut PhysicsWorld,
        facing: f32,
        held: bool,
        dt: f32,
    ) {
        if !held || dt <= 0. || !dt.is_finite() || site.intact(world) {
            *self = Self::default();
            return;
        }
        let anchored = site.base.anchored(world);
        let wall = site.wall_up(world);
        let (stack, seam) = site.layer(wall);
        let floor = site.floor.filter(|_| wall && !site.floor_down(world));
        let (joint, hand) = if let Some(board) = floor {
            (board.foot, site.floor_point(board, pilot, world, facing))
        } else if anchored {
            (seam, stack.fitting_point(pilot, world, facing))
        } else {
            (
                site.base.foot,
                site.base.fastening_point(pilot, world, facing),
            )
        };
        let Some(hand) = hand else {
            *self = Self::default();
            return;
        };
        if self.joint != Some(joint) {
            self.elapsed = 0.;
            self.joint = Some(joint);
        }
        self.hand = Some(hand);
        self.elapsed += f64::from(dt);
        // The caller's step can be rounded to the nearest nanosecond.
        if self.elapsed >= 1. - f64::from(f32::EPSILON) {
            if let Some(board) = floor {
                board.fasten_floor(pilot, world, facing);
            } else if anchored {
                stack.fasten(pilot, world, facing, seam);
            } else {
                site.base.fasten(pilot, world, facing);
            }
            *self = Self::default();
        }
    }
}

impl ShelterBuilder {
    /// Nudge the upper block flush with a slow walk. A recessed top
    /// block puts the roof seam out of reach on a moving board.
    pub(super) fn align_wall(&mut self, v: &SiteView, raised: bool) -> f32 {
        let flush = if self.alignment > 0. && raised {
            0.01
        } else {
            0.03
        };
        if v.wall.x * self.alignment > flush {
            -0.075 * self.alignment * v.side
        } else {
            self.begin(Fit);
            0.
        }
    }

    /// The suit must be stationary for the full second of work.
    /// On a moving board, start a little closer to the wall so the
    /// hand is still in reach as the boots drift back.
    pub(super) fn fit_roof(
        &mut self,
        v: &SiteView,
        inside: f32,
        spec: SpacelingSpec,
        facing: f32,
        reachable: bool,
    ) -> HandAction {
        let target = inside + 0.5 * v.trim.max(0.) * spec.walk_speed;
        let close = v.here.x >= target - 0.005;
        if v.deck.is_none() {
            if reachable || v.there(inside) {
                return HandAction::default();
            }
        } else if (close || self.steady > 0.) && reachable {
            self.steady = self.elapsed;
            return HandAction::default();
        }
        self.steady = 0.;
        self.aim(v, target, spec.half_height() + v.deck_height);
        if v.deck.is_some() && close && facing * v.side < 0. {
            HandAction {
                walk: v.side * 0.015,
                ..Default::default()
            }
        } else {
            v.walk(target)
        }
    }
}
