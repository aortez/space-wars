//! Deterministic Stage 1B curved rotating-planet courses for Spaceling training.
//!
//! All geometry uses Spacewars' canonical world scale (meters, tonnes, seconds,
//! `engine_rapier::SURFACE_GRAVITY = 18 m/s²`, 0.9 m spaceling).

use engine_common::SpacelingPlanetCoursePattern;
use engine_rapier::rover::{BumpSpec, PlanetSpec};
use rand::{Rng, SeedableRng, rngs::StdRng};

/// Planet-local starting surface angle (12 o'clock top of planet).
pub const START_ANGLE: f32 = std::f32::consts::FRAC_PI_2;

/// A deterministic shove trigger on Tier 3 (`PlanetShove`): fires once the
/// spaceling passes `trigger_arc` (fraction `0..1` along `leg`) while grounded.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlanetShoveTrigger {
    pub leg: u8,
    pub trigger_fraction: f32,
    pub tangent_sign: f32,
}

#[derive(Debug, Clone)]
pub struct PlanetCourse {
    pub pattern: SpacelingPlanetCoursePattern,
    pub entrance_right: bool,
    pub planet: PlanetSpec,
    /// Planet angular velocity in rad/s (signed, negated on mirrored courses).
    pub omega: f32,
    /// Unsigned angular span from start to far beacon in radians.
    pub arc_span: f32,
    /// Outbound travel direction in local tangent sign (`+1.0` = CW / decreasing
    /// angle when `!entrance_right`, `-1.0` = CCW / increasing angle when `entrance_right`).
    pub outbound_walk: f32,
    /// Planet-local surface angle of the start / exit beacon.
    pub start_angle: f32,
    /// Planet-local surface angle of the far turnaround beacon.
    pub waypoint_angle: f32,
    /// Ridges/bumps placed along the active arc (ordered from start toward waypoint).
    pub bumps: Vec<BumpSpec>,
    /// Unsigned angular distance from `start_angle` along the outbound direction for each bump.
    pub bump_offsets: Vec<f32>,
    pub jetpack: bool,
    pub shoves: Vec<PlanetShoveTrigger>,
}

impl PlanetCourse {
    /// Generates a deterministic rotating-planet course for `(seed, pattern)`.
    /// When `entrance_right` is true, every bump angle, beacon direction, and
    /// planet spin is strictly mirrored across `START_ANGLE = FRAC_PI_2`.
    pub fn generate(
        seed: u64,
        pattern: SpacelingPlanetCoursePattern,
        entrance_right: bool,
    ) -> Self {
        let salt = match pattern {
            SpacelingPlanetCoursePattern::PlanetLoop => 0x51A1_0001_u64,
            SpacelingPlanetCoursePattern::PlanetRidges => 0x51A1_0002_u64,
            SpacelingPlanetCoursePattern::PlanetJetpack => 0x51A1_0003_u64,
            SpacelingPlanetCoursePattern::PlanetShove => 0x51A1_0004_u64,
        };
        let mut rng = StdRng::seed_from_u64(seed ^ salt);

        let (radius, omega_mag, arc_span, bump_count, height_range, width_range) = match pattern {
            SpacelingPlanetCoursePattern::PlanetLoop => (
                rng.random_range(18.0_f32..24.0),
                rng.random_range(0.015_f32..0.030),
                rng.random_range(1.40_f32..1.70),
                rng.random_range(2_usize..=3),
                0.20_f32..0.38,
                1.4_f32..2.0,
            ),
            SpacelingPlanetCoursePattern::PlanetRidges => (
                rng.random_range(15.0_f32..21.0),
                rng.random_range(0.022_f32..0.042),
                rng.random_range(1.50_f32..1.80),
                rng.random_range(3_usize..=4),
                0.45_f32..0.78,
                1.3_f32..1.9,
            ),
            SpacelingPlanetCoursePattern::PlanetJetpack => (
                rng.random_range(16.0_f32..22.0),
                rng.random_range(0.022_f32..0.042),
                rng.random_range(1.55_f32..1.85),
                rng.random_range(3_usize..=4),
                1.10_f32..1.65,
                1.5_f32..2.2,
            ),
            SpacelingPlanetCoursePattern::PlanetShove => (
                rng.random_range(15.0_f32..21.0),
                rng.random_range(0.030_f32..0.055),
                rng.random_range(1.55_f32..1.85),
                rng.random_range(3_usize..=4),
                0.95_f32..1.50,
                1.5_f32..2.1,
            ),
        };

        let spin_sign = if rng.random_bool(0.5) { 1.0 } else { -1.0 };
        let mirror_sign = if entrance_right { -1.0 } else { 1.0 };
        // When !entrance_right, outbound walks right (+1.0), which is CW (decreasing angle).
        // When entrance_right, outbound walks left (-1.0), which is CCW (increasing angle).
        let outbound_walk = mirror_sign;
        let angle_step_sign = -mirror_sign;
        let omega = omega_mag * spin_sign * mirror_sign;

        // Place bumps evenly with seeded jitter along [0.18 * arc_span, 0.82 * arc_span]
        // so both start and far beacons always have clean level landing ground.
        let mut bumps = Vec::with_capacity(bump_count);
        let mut bump_offsets = Vec::with_capacity(bump_count);
        let usable_start = 0.20 * arc_span;
        let usable_span = 0.60 * arc_span;
        let slot_width = usable_span / bump_count as f32;
        for i in 0..bump_count {
            let jitter = rng.random_range(-0.18_f32..0.18) * slot_width;
            let offset = (usable_start + (i as f32 + 0.5) * slot_width + jitter)
                .clamp(0.16 * arc_span, 0.84 * arc_span);
            let half_height = rng.random_range(height_range.clone());
            let half_width = rng.random_range(width_range.clone());
            let surface_angle =
                (START_ANGLE + angle_step_sign * offset).rem_euclid(std::f32::consts::TAU);
            bumps.push(BumpSpec {
                surface_angle,
                half_width,
                half_height,
            });
            bump_offsets.push(offset);
        }

        let shoves = if pattern.shoves_enabled() {
            let s0 = if rng.random_bool(0.5) { 1.0 } else { -1.0 };
            let s1 = if rng.random_bool(0.5) { 1.0 } else { -1.0 };
            vec![
                PlanetShoveTrigger {
                    leg: 0,
                    trigger_fraction: rng.random_range(0.32_f32..0.52),
                    tangent_sign: s0 * mirror_sign,
                },
                PlanetShoveTrigger {
                    leg: 1,
                    trigger_fraction: rng.random_range(0.32_f32..0.52),
                    tangent_sign: s1 * mirror_sign,
                },
            ]
        } else {
            Vec::new()
        };

        let waypoint_angle =
            (START_ANGLE + angle_step_sign * arc_span).rem_euclid(std::f32::consts::TAU);

        Self {
            pattern,
            entrance_right,
            planet: PlanetSpec {
                center: engine_core::Vec2::ZERO,
                radius,
                angle: 0.0,
            },
            omega,
            arc_span,
            outbound_walk,
            start_angle: START_ANGLE,
            waypoint_angle,
            bumps,
            bump_offsets,
            jetpack: pattern.jetpack_equipped(),
            shoves,
        }
    }

    /// World-space surface point at planet-local `local_angle` plus `clearance` above the rim.
    pub fn world_surface_point(
        &self,
        planet_angle: f32,
        local_angle: f32,
        clearance: f32,
    ) -> engine_core::Vec2 {
        let world_angle = planet_angle + local_angle;
        self.planet.center
            + engine_core::Vec2::new(libm::cosf(world_angle), libm::sinf(world_angle))
                * (self.planet.radius + clearance)
    }

    /// Signed planet-local angular displacement from `start_angle` along the outbound direction.
    pub fn outbound_arc_of(&self, planet_angle: f32, world_pos: engine_core::Vec2) -> f32 {
        let local = world_pos - self.planet.center;
        let local_angle = libm::atan2f(local.y, local.x) - planet_angle;
        let mut delta = local_angle - self.start_angle;
        while delta > std::f32::consts::PI {
            delta -= std::f32::consts::TAU;
        }
        while delta < -std::f32::consts::PI {
            delta += std::f32::consts::TAU;
        }
        // Outbound moves toward decreasing angle when outbound_walk > 0, increasing when < 0.
        -delta * self.outbound_walk
    }
}
