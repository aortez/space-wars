//! One flight with a load already in hand. The caller picks a
//! clear route and controls the grip. These are ordinary suit inputs.
use super::*;
use crate::navigation::NavigationGoal;

#[derive(Clone, Copy, Debug, Default)]
pub struct Carry {
    /// Tangential offset from the landing to a clear ascent beside it.
    approach: Option<f32>,
    steady: f32,
    airborne: Option<f32>,
}

impl Carry {
    /// Clearance above the destination while crossing, in meters.
    pub const RISE: f32 = 1.5;

    /// Slow enough to keep the load close to the pilot.
    const SPEED: f32 = 3.;

    /// Climb beside a solid shelf before crossing onto it. The signed
    /// offset is in meters along the pilot's local right, from the goal.
    pub fn over_ledge(approach: f32) -> Self {
        Self {
            approach: Some(approach),
            ..Self::default()
        }
    }

    /// Budget for a loaded ascent, crossing and braking from a full pack.
    /// The climb and the approach to the edge can happen together.
    pub fn ascent_energy(
        across: f32,
        rise: f32,
        approach: f32,
        gravity: f32,
        load_ratio: f32,
    ) -> f32 {
        let climb = (rise + Self::RISE) / RISE_SPEED;
        let to_edge = (across + approach).abs() / Self::SPEED;
        let seconds = climb.max(to_edge) + approach.abs() / Self::SPEED + 0.35;
        JUMP_TAKEOFF_ENERGY + seconds * gravity * (1. + load_ratio) / (THRUST * BURN_SECONDS)
    }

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
            let charge = if self.approach.is_some() { 0.99 } else { 0.70 };
            if self.steady < 0.5 || suit.energy < charge {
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
        let mut offset = goal.position - suit.motion.position;
        if let Some(side) = self.approach {
            // Start moving inward just before the boots clear the lip.
            // Commit to the landing even when dipping back down to it.
            if offset.dot(up) > 0.6 {
                offset += right * side + up * Self::RISE;
            } else {
                self.approach = None;
            }
        }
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
        // Being directly under a high shelf still calls for thrust.
        let near = across.abs() < 0.15 && offset.dot(up).abs() < 0.15 && climb > -1.8;
        let burn = if delta > 0. {
            climb < (20. * delta).sqrt()
        } else {
            climb < -(-12. * delta).sqrt()
        };
        let speed = (3. * across).clamp(-Self::SPEED, Self::SPEED);
        let frame = (goal.velocity - pack.reference_velocity).dot(right);
        SpacelingControl {
            walk: ((speed + frame) / AIR_SPEED).clamp(-1., 1.),
            jump_held: !near && burn,
        }
    }
}
