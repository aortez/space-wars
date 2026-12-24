//! Judge a pull by the load's travel. Both a loose branch and a wedged
//! rock can take the hand to full force as the suit starts walking.
use super::*;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize)]
#[repr(u8)]
pub enum GripMotion {
    #[default]
    Holding,
    NeedFooting,
    Trying,
    Moving,
    Stalled,
}

impl GripMotion {
    pub fn label(self) -> &'static str {
        match self {
            Self::Holding => "Holding",
            Self::NeedFooting => "Find footing",
            Self::Trying => "Pulling",
            Self::Moving => "Load moving",
            Self::Stalled => "Load stalled",
        }
    }
}

/// Back up with a load on foot. Start a fresh controller for each grip.
/// A stall can be a heavy load just starting to slide. Let the arm shorten
/// before taking another step, even after travel resumes.
#[derive(Debug, Default, Clone, Copy)]
pub struct Haul {
    ease_off: bool,
}

impl Haul {
    /// Estimate whether a hand can lift one end of a loose, uniform log
    /// with the other end on the ground. The caller checks the footing
    /// and the route. The grip still has to move the load.
    pub fn can_drag_end(world: &PhysicsWorld, log: BodyId, gravity: f32) -> bool {
        gravity > 0.
            && world.body_kind(log) == Some(crate::world::BodyKind::Dynamic)
            && world.joints_on(log).next().is_none()
            && world
                .body_mass(log)
                .is_some_and(|mass| mass > 0. && mass * gravity <= 2. * MAX_FORCE)
    }

    /// On a second grip of the same load, take up the weight gently from
    /// the first step instead of waiting for another stall.
    pub fn retry() -> Self {
        Self { ease_off: true }
    }

    /// `reach` is the distance from the suit's center to the held point.
    /// `gap` is the signed distance left along the ground, positive to the
    /// right. The caller decides when to release or try a different load.
    pub fn walk(&mut self, motion: GripMotion, reach: f32, gap: f32) -> f32 {
        self.ease_off |= motion == GripMotion::Stalled;
        if gap == 0. {
            return 0.;
        }
        let mut pace = (gap.abs() * 0.4).clamp(0.08, 0.25);
        if self.ease_off {
            // Leave five centimeters of reach for the suit to slow down.
            // With the hand another 10 cm closer, allow 0.20 walk input.
            pace = pace.min(((REACH - 0.05 - reach) * 2.).max(0.));
        }
        pace.copysign(gap)
    }
}

#[derive(Default, Clone, Copy)]
pub(in crate::spaceling) struct Pull {
    pub(super) motion: GripMotion,
    window: Option<Window>,
}

#[derive(Clone, Copy)]
struct Window {
    support: BodyId,
    start: Vec2,
    direction: Vec2,
    sign: f32,
    seconds: f32,
    unsupported: f32,
}

impl SpacelingAssembly {
    pub(super) fn measure_pull(
        &self,
        world: &PhysicsWorld,
        snapshot: &SpacelingSnapshot,
        collider: ColliderId,
        walk: f32,
        dt: f32,
    ) -> Option<Pull> {
        if !walk.is_finite() || walk.abs() <= 0.01 {
            return None;
        }
        let sign = walk.signum();
        let continuing = self.pull.window.filter(|w| w.sign == sign);
        let Some((contact, support)) = snapshot
            .support
            .and_then(|c| Some((c, world.collider_body(c.collider)?)))
        else {
            // A one-step gap need not erase a good reading. This grace only
            // affects feedback. Walking still needs real contact every step.
            if let Some(mut window) = continuing {
                window.unsupported += dt;
                if window.unsupported <= self.spec.balance.support_grace_seconds {
                    return Some(Pull {
                        window: Some(window),
                        ..self.pull
                    });
                }
            }
            return Some(Pull {
                motion: GripMotion::NeedFooting,
                window: None,
            });
        };
        let center = world.center_of_mass(world.collider_body(collider)?)?;
        // The ground carries both the pilot and the load. Measure in its
        // coordinates, including the direction at the start of the pull.
        let position = world.world_point_to_body(support, center)?;
        let direction = right(contact.normal).rotate_radians(-world.motion(support)?.angle) * sign;
        let fresh = Window {
            support,
            start: position,
            direction,
            sign,
            seconds: 0.0,
            unsupported: 0.0,
        };
        let Some(mut window) = continuing.filter(|w| w.support == support) else {
            return Some(Pull {
                motion: GripMotion::Trying,
                window: Some(fresh),
            });
        };
        window.unsupported = 0.0;
        window.seconds += dt;
        let travel = (position - window.start).dot(window.direction);
        // One suit width is clear progress. Scale that for a gentle walk.
        // Allow a slow start another half second before reporting a snag.
        let goal = (2.0 * self.spec.radius).min(self.spec.walk_speed * walk.abs() * 0.25);
        let motion = if travel >= goal {
            GripMotion::Moving
        } else if window.seconds >= 1.0 || (window.seconds >= 0.5 && travel < goal * 0.5) {
            GripMotion::Stalled
        } else {
            return Some(Pull {
                window: Some(window),
                ..self.pull
            });
        };
        Some(Pull {
            motion,
            window: Some(fresh),
        })
    }
}
