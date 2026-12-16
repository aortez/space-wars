//! One short, low flight with a load already in hand. The caller picks a
//! clear route and controls the grip. These are ordinary suit inputs.
use super::*;
use crate::navigation::NavigationGoal;

#[derive(Clone, Copy, Debug, Default)]
pub struct Carry {
    steady: f32,
    airborne: Option<f32>,
}

impl Carry {
    /// Clearance above the destination while crossing, in meters.
    pub const RISE: f32 = 1.5;

    /// Reserve a third of the vertical grip force for accelerating the load.
    pub fn can_lift(mass: f32, gravity: f32) -> bool {
        mass > 0. && gravity > 0. && mass * gravity <= grip::MAX_FORCE * (2. / 3.)
    }

    pub fn launched(self) -> bool {
        self.airborne.is_some()
    }

    /// Update the destination and its velocity with the local surface.
    /// Keep the same hand on the same material until the caller accepts
    /// the landing. Never issue a second launch if the pilot lands short.
    pub fn control(
        &mut self,
        suit: &SpacelingSnapshot,
        pack: JetpackSnapshot,
        goal: NavigationGoal,
        dt: f32,
    ) -> SpacelingControl {
        let idle = SpacelingControl::default();
        if suit.needs_get_up() || !dt.is_finite() || dt <= 0. {
            return idle;
        }
        let Some(elapsed) = &mut self.airborne else {
            // Take up the slack before the launch impulse. A depleted suit
            // can recharge here while the hand is supporting the wood.
            if !suit.grounded() || suit.relative_speed.abs() > 0.25 {
                self.steady = 0.;
                return idle;
            }
            self.steady += dt;
            if self.steady < 0.5 || suit.energy < 0.70 {
                return idle;
            }
            self.airborne = Some(0.);
            return SpacelingControl {
                jump_held: true,
                ..idle
            };
        };
        *elapsed += dt;
        // Tap jump, then coast briefly. Holding through takeoff can tear
        // the hand loose before the wood has caught up with the suit.
        if *elapsed < 0.08 {
            return idle;
        }
        let up = suit.up;
        let right = Vec2::new(up.y, -up.x);
        let offset = goal.position - suit.motion.position;
        let across = offset.dot(right);
        if suit.grounded() {
            return SpacelingControl {
                walk: (across * 0.6).clamp(-0.2, 0.2),
                ..idle
            };
        }
        // A slow approach limits the swing. Descend as the landing draws
        // near, then let the boots make contact instead of hovering.
        let delta = offset.dot(up) + across.abs().min(Self::RISE);
        let climb = (suit.motion.linear_velocity - goal.velocity).dot(up);
        let near = across.abs() < 0.15 && offset.dot(up) > -0.15 && climb > -1.8;
        let burn = if delta > 0. {
            climb < (20. * delta).sqrt()
        } else {
            climb < -(-12. * delta).sqrt()
        };
        let speed = (3. * across).clamp(-3., 3.);
        let frame = (goal.velocity - pack.reference_velocity).dot(right);
        SpacelingControl {
            walk: ((speed + frame) / AIR_SPEED).clamp(-1., 1.),
            jump_held: !near && burn,
        }
    }
}
