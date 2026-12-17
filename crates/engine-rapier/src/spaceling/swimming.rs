//! Shared spaceling swimming kinematics and buoyancy sizing for Clock and Spacewars.
//!
//! A spaceling suit displaces its own weight when fully submerged in unit-density
//! water (`equivalent_water_radius` matches the capsule's exact cross-sectional
//! area). Kicking rises briskly through still water and tapers smoothly to zero
//! at half submersion so the swimmer treads water with its visor clear. The
//! jetpack can lift off from the surface once the visor clears, but cannot fire
//! underwater.

use std::f32::consts::PI;

use engine_core::Vec2;

use crate::world::BodyMotion;

use super::{SpacelingSpec, right};

/// Suit air reserve while the visor is submerged, in seconds.
pub const AIR_SECONDS: f32 = 24.0;
/// Maximum upward swimming acceleration (m/s²). A full kick rises at ~4.6 m/s
/// against water drag.
pub const KICK_ACCELERATION: f32 = 20.0;
/// Maximum lateral paddling acceleration (m/s²).
pub const PADDLE_ACCELERATION: f32 = 6.0;
/// Submerged fraction below which upward kick eases to zero so the swimmer
/// treads water with its visor clear instead of bobbing out of the pool.
pub const SURFACE_THRESHOLD: f32 = 0.5;
/// Gentle treading effort applied when submerged without an explicit climb
/// input so an idle swimmer steadily surfaces rather than sinking blind.
pub const IDLE_TREAD_EFFORT: f32 = 0.45;
/// Waist-deep submersion threshold that enters swimming mode.
pub const ENTRY_SUBMERGED: f32 = 0.35;
/// Submersion threshold below which an unsubmerged visor exits swimming mode.
pub const EXIT_SUBMERGED: f32 = 0.12;
/// Maximum submerged fraction at which the jetpack may lift off from the
/// surface (provided the visor is clear of water).
pub const JETPACK_MAX_SUBMERGED: f32 = 0.72;

/// Instantaneous water immersion sample fed into a spaceling from either flat
/// pools (`up = Vec2::Y`) or planetary oceans (`up = radial_up`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SwimSample {
    pub up: Vec2,
    pub submerged_fraction: f32,
    pub visor_submerged: bool,
    pub water_velocity: Vec2,
}

/// Internal swimming state carried by [`super::SpacelingAssembly`].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct SwimState {
    pub active: bool,
    pub visor_submerged: bool,
    pub submerged_fraction: f32,
    pub seconds: f32,
    pub water_up: Vec2,
    pub water_velocity: Vec2,
}

impl SwimState {
    pub(super) fn update(&mut self, sample: Option<SwimSample>, jetpack_active: bool, dt: f32) {
        let Some(sample) = sample else {
            *self = Self::default();
            return;
        };
        let wet = if sample.submerged_fraction.is_finite() {
            sample.submerged_fraction.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if !sample.visor_submerged && wet <= 0.0 {
            *self = Self::default();
            return;
        }
        self.visor_submerged = sample.visor_submerged;
        self.submerged_fraction = wet;
        self.water_up = if sample.up.length_squared() > 1e-6 {
            sample.up.normalized()
        } else {
            Vec2::Y
        };
        self.water_velocity =
            if sample.water_velocity.x.is_finite() && sample.water_velocity.y.is_finite() {
                sample.water_velocity
            } else {
                Vec2::ZERO
            };

        if self.active {
            if !self.visor_submerged && (wet < EXIT_SUBMERGED || jetpack_active) {
                self.active = false;
                self.seconds = 0.0;
            } else if dt.is_finite() && dt > 0.0 {
                self.seconds += dt;
            }
        } else if self.visor_submerged || (!jetpack_active && wet >= ENTRY_SUBMERGED) {
            self.active = true;
            self.seconds = 0.0;
        }
    }

    /// Deep immersion or a submerged visor prevents jetpack ignition.
    pub(super) fn blocks_jetpack(self) -> bool {
        self.visor_submerged || (self.active && self.submerged_fraction > JETPACK_MAX_SUBMERGED)
    }
}

/// World-space visor position at the top of the spaceling's capsule segment.
pub fn visor_position(spec: SpacelingSpec, motion: BodyMotion) -> Vec2 {
    motion.position + Vec2::Y.rotate_radians(motion.angle) * spec.half_segment
}

/// Radius of a disk whose area equals the spaceling capsule's exact cross
/// section (`4 * r * half_segment + pi * r^2`), so circular planetary-water
/// queries match capsule neutral buoyancy in unit-density water.
pub fn equivalent_water_radius(spec: SpacelingSpec) -> f32 {
    let area = 4.0 * spec.radius * spec.half_segment + PI * spec.radius * spec.radius;
    (area / PI).sqrt()
}

/// Swimming stroke acceleration (m/s²) in the local `(right(up), up)` frame.
///
/// For flat pools (`up = Vec2::Y`), `right(up)` is `Vec2::X`, matching Clock's
/// horizontal paddle and vertical kick exactly; on round planets, `up` is
/// outward radial up and `right(up)` follows the planet's surface tangent.
pub fn stroke_acceleration(
    up: Vec2,
    across: f32,
    submerged_fraction: f32,
    kick_effort: f32,
) -> Vec2 {
    let up = if up.length_squared() > 1e-6 {
        up.normalized()
    } else {
        Vec2::Y
    };
    let wet = if submerged_fraction.is_finite() {
        submerged_fraction.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let across = if across.is_finite() {
        across.clamp(-1.0, 1.0)
    } else {
        0.0
    };
    let kick_effort = if kick_effort.is_finite() {
        kick_effort.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let kick = ((wet - SURFACE_THRESHOLD) * 2.0).clamp(0.0, 1.0) * kick_effort;
    right(up) * (across * PADDLE_ACCELERATION * wet) + up * (kick * KICK_ACCELERATION)
}
