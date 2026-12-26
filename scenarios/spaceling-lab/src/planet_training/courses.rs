//! Deterministic curved rotating-planet courses for the unified Spaceling
//! trainer (T0 Footing & Stops through T4 Hand & Carry).
//!
//! All geometry uses Spacewars' canonical world scale (meters, tonnes, seconds,
//! `engine_rapier::SURFACE_GRAVITY = 18 m/s²`, 0.9 m spaceling).

use engine_common::SpacelingCoursePattern;
use engine_rapier::rover::{BumpSpec, PlanetSpec};
use rand::{Rng, SeedableRng, rngs::StdRng};

use crate::training::courses::DWELL_REQUIRED_TICKS;

/// Planet-local starting surface angle (12 o'clock top of planet).
pub const START_ANGLE: f32 = std::f32::consts::FRAC_PI_2;

/// A deterministic shove trigger on Tier 3 (`SpacelingRecovery`): fires once
/// the spaceling passes `trigger_fraction` along `leg` while grounded.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlanetShoveTrigger {
    pub leg: u8,
    pub trigger_fraction: f32,
    pub tangent_sign: f32,
}

/// Movable dynamic cargo crate + drop zone on a rotating planet (Tier 4).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlanetCargoSpec {
    pub spawn_angle: f32,
    pub drop_angle: f32,
    pub half_size: f32,
    pub density: f32,
}

#[derive(Debug, Clone)]
pub struct PlanetCourse {
    pub pattern: SpacelingCoursePattern,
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
    /// Required balanced dwell ticks at the far waypoint (`0` = Reach).
    pub dwell_ticks: u32,
    pub jetpack: bool,
    pub shoves: Vec<PlanetShoveTrigger>,
    pub cargo: Option<PlanetCargoSpec>,
}

impl PlanetCourse {
    /// Generates a deterministic rotating-planet course for `(seed, pattern)`.
    /// When `entrance_right` is true, every angle, bump, spin, and cargo goal
    /// is strictly mirrored across `START_ANGLE = FRAC_PI_2`.
    pub fn generate(seed: u64, pattern: SpacelingCoursePattern, entrance_right: bool) -> Self {
        let salt = 0x51A1_0001_u64.wrapping_add(u64::from(pattern.tier()) * 0x101);
        let mut rng = StdRng::seed_from_u64(seed ^ salt);

        let spin_sign = if rng.random_bool(0.5) { 1.0 } else { -1.0 };
        let mirror_sign = if entrance_right { -1.0 } else { 1.0 };
        let outbound_walk = mirror_sign;
        let angle_step_sign = -mirror_sign;

        if pattern == SpacelingCoursePattern::SpacelingCarry {
            let radius = rng.random_range(19.0_f32..23.0);
            let omega = rng.random_range(0.012_f32..0.022) * spin_sign * mirror_sign;
            let pull_back = rng.random_bool(0.5);
            let crate_arc = rng.random_range(0.22_f32..0.30);
            let drop_arc = if pull_back {
                0.02_f32
            } else {
                crate_arc + rng.random_range(0.24_f32..0.34)
            };
            let spawn_angle =
                (START_ANGLE + angle_step_sign * crate_arc).rem_euclid(std::f32::consts::TAU);
            let drop_angle =
                (START_ANGLE + angle_step_sign * drop_arc).rem_euclid(std::f32::consts::TAU);
            return Self {
                pattern,
                planet: PlanetSpec {
                    center: engine_core::Vec2::ZERO,
                    radius,
                    angle: 0.0,
                },
                omega,
                arc_span: crate_arc.max(drop_arc),
                outbound_walk,
                start_angle: START_ANGLE,
                waypoint_angle: spawn_angle,
                bumps: Vec::new(),
                bump_offsets: Vec::new(),
                dwell_ticks: 0,
                jetpack: false,
                shoves: Vec::new(),
                cargo: Some(PlanetCargoSpec {
                    spawn_angle,
                    drop_angle,
                    half_size: 0.26,
                    density: 0.16,
                }),
            };
        }

        let jetpack = match pattern {
            SpacelingCoursePattern::SpacelingFooting | SpacelingCoursePattern::SpacelingGaps => {
                false
            }
            SpacelingCoursePattern::SpacelingJetpack => rng.random_bool(0.70),
            SpacelingCoursePattern::SpacelingRecovery => true,
            SpacelingCoursePattern::SpacelingCarry => false,
        };

        let (radius, omega_mag, arc_span, bump_count, height_range, width_range, dwell_prob) =
            match pattern {
                // T0 ridges (0.48 - 0.76 m) genuinely require jumping instead of walking over!
                SpacelingCoursePattern::SpacelingFooting => (
                    rng.random_range(16.0_f32..22.0),
                    rng.random_range(0.018_f32..0.032),
                    rng.random_range(1.35_f32..1.65),
                    rng.random_range(2_usize..=3),
                    0.48_f32..0.76,
                    1.3_f32..1.8,
                    0.50,
                ),
                SpacelingCoursePattern::SpacelingGaps => (
                    rng.random_range(14.5_f32..19.5),
                    rng.random_range(0.025_f32..0.045),
                    rng.random_range(1.45_f32..1.75),
                    rng.random_range(3_usize..=4),
                    0.58_f32..0.88,
                    1.3_f32..1.8,
                    0.40,
                ),
                SpacelingCoursePattern::SpacelingJetpack if jetpack => (
                    rng.random_range(16.0_f32..22.0),
                    rng.random_range(0.022_f32..0.042),
                    rng.random_range(1.55_f32..1.85),
                    rng.random_range(3_usize..=4),
                    1.10_f32..1.60,
                    1.5_f32..2.2,
                    0.50,
                ),
                SpacelingCoursePattern::SpacelingJetpack => (
                    rng.random_range(15.5_f32..21.0),
                    rng.random_range(0.022_f32..0.038),
                    rng.random_range(1.45_f32..1.75),
                    rng.random_range(3_usize..=4),
                    0.55_f32..0.80,
                    1.3_f32..1.9,
                    0.50,
                ),
                SpacelingCoursePattern::SpacelingRecovery => (
                    rng.random_range(15.0_f32..21.0),
                    rng.random_range(0.030_f32..0.055),
                    rng.random_range(1.55_f32..1.85),
                    rng.random_range(3_usize..=4),
                    0.95_f32..1.45,
                    1.5_f32..2.1,
                    0.45,
                ),
                SpacelingCoursePattern::SpacelingCarry => unreachable!(),
            };

        let omega = omega_mag * spin_sign * mirror_sign;
        let dwell_ticks = if rng.random_bool(dwell_prob) {
            DWELL_REQUIRED_TICKS
        } else {
            0
        };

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

        let shoves = if pattern == SpacelingCoursePattern::SpacelingRecovery {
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
            dwell_ticks,
            jetpack,
            shoves,
            cargo: None,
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
        -delta * self.outbound_walk
    }
}
