//! Radial buoyancy, local ocean velocity, and hydrodynamic drag queries for
//! ships, tanks, and spacelings immersed in planetary polar oceans (#1044).

use std::f64::consts::PI;

use engine_core::Vec2;

use super::{
    PlanetaryWaterConfig, PlanetaryWaterWorld, PolarPlanet, polar::radial_gravity, wrap_angle_delta,
};

const WET_EPSILON: f64 = 1e-12;

/// Rigid circular/bounding hull query in world space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlanetaryBodyQuery {
    pub center: Vec2,
    pub radius: f32,
    pub velocity: Vec2,
    pub angular_velocity: f32,
}

/// Hydrostatic and hydrodynamic immersion result around a round planet.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct PlanetaryImmersion {
    pub planet: Option<usize>,
    /// Submerged cross-sectional area (m²).
    pub submerged_area: f64,
    /// Fraction of the body's circular area submerged (`0.0..=1.0`).
    pub submerged_fraction: f64,
    /// World-space center of buoyancy of the submerged area.
    pub center_of_buoyancy: Vec2,
    /// Outward unit radial vector from the planet center through the body.
    pub radial_up: Vec2,
    /// Effective radial gravity `max(g_radial - omega² * r, 0)` at the body (m/s²).
    pub effective_gravity: f64,
    /// World-space water velocity (planet motion + rotation + tangential wave flow).
    pub water_velocity: Vec2,
    /// Upward radial buoyancy force `density * submerged_area * g_eff * radial_up`.
    pub buoyancy_force: Vec2,
    /// Hydrodynamic drag opposing `(body.velocity - water_velocity)`.
    pub drag_force: Vec2,
    /// Hydrodynamic angular drag torque opposing `(body.angular_velocity - planet.omega)`.
    pub drag_torque: f32,
    pub wet_columns: usize,
}

pub(super) fn query_world(
    world: &PlanetaryWaterWorld,
    body: PlanetaryBodyQuery,
) -> PlanetaryImmersion {
    let mut best = PlanetaryImmersion::default();
    for (idx, planet) in world.planets.iter().enumerate() {
        let candidate = query_planet(idx, planet, world.config, body);
        if candidate.submerged_area > best.submerged_area {
            best = candidate;
        }
    }
    best
}

pub(super) fn query_planet(
    planet_idx: usize,
    planet: &PolarPlanet,
    config: PlanetaryWaterConfig,
    body: PlanetaryBodyQuery,
) -> PlanetaryImmersion {
    if !body.center.x.is_finite()
        || !body.center.y.is_finite()
        || !body.radius.is_finite()
        || body.radius <= 0.0
    {
        return PlanetaryImmersion::default();
    }

    let (body_r, body_angle) = planet.pose.world_to_local_polar(body.center);
    let radius = f64::from(body.radius);
    let body_area = PI * radius * radius;
    let dtheta = planet.dtheta();
    let n = planet.columns();

    // Angular window of columns that could intersect the circle of `radius` at `body_r`.
    let half_span = if body_r <= radius {
        PI
    } else {
        (radius / body_r).clamp(0.0, 1.0).asin() + dtheta
    };
    let steps = ((half_span / dtheta).ceil() as usize).min(n / 2);
    let center_col = planet.angle_to_column(body_angle);

    let mut raw_circle_area = 0.0;
    let mut raw_submerged = 0.0;
    let mut cob_x = 0.0;
    let mut cob_y = 0.0;
    let mut weighted_tang_v = 0.0;
    let mut weighted_r = 0.0;
    let mut wet_columns = 0usize;

    // Sample sub-slices across intersecting columns so even small hulls
    // spanning 1-2 angular sectors integrate smooth, exact submerged area.
    let sub_samples = 4usize;
    let sub_dtheta = dtheta / sub_samples as f64;
    let col_count = if steps * 2 + 1 >= n { n } else { steps * 2 + 1 };
    let start_offset = if col_count == n {
        0isize
    } else {
        -(steps as isize)
    };

    for offset in 0..col_count {
        let col =
            (center_col as isize + start_offset + offset as isize).rem_euclid(n as isize) as usize;
        let bed = planet.bed_radius[col];
        let surf = planet.surface_radius_at(col);
        let col_wet = bed > 0.0 && planet.volume[col] > WET_EPSILON && surf > bed;
        let col_start = col as f64 * dtheta;
        let mut col_hit = false;

        for s in 0..sub_samples {
            let theta = col_start + (s as f64 + 0.5) * sub_dtheta;
            let d = wrap_angle_delta(theta, body_angle);
            let (sin_d, cos_d) = d.sin_cos();
            let perp = body_r * sin_d;
            let disc = radius * radius - perp * perp;
            if disc <= 0.0 {
                continue;
            }
            let half_chord = disc.sqrt();
            let r_lo_circle = (body_r * cos_d - half_chord).max(0.0);
            let r_hi_circle = (body_r * cos_d + half_chord).max(0.0);
            if r_hi_circle <= r_lo_circle {
                continue;
            }
            let slice_circle =
                0.5 * (r_hi_circle * r_hi_circle - r_lo_circle * r_lo_circle) * sub_dtheta;
            raw_circle_area += slice_circle;

            if !col_wet {
                continue;
            }
            let r_lo = r_lo_circle.max(bed);
            let r_hi = r_hi_circle.min(surf);
            if r_hi <= r_lo {
                continue;
            }
            let slice_sub = 0.5 * (r_hi * r_hi - r_lo * r_lo) * sub_dtheta;
            raw_submerged += slice_sub;
            col_hit = true;

            let r_mid = 0.5 * (r_lo + r_hi);
            let p = planet.pose.world_point(r_mid, theta);
            cob_x += f64::from(p.x) * slice_sub;
            cob_y += f64::from(p.y) * slice_sub;
            weighted_tang_v += planet.column_tangential_velocity(col) * slice_sub;
            weighted_r += r_mid * slice_sub;
        }
        if col_hit {
            wet_columns += 1;
        }
    }

    if raw_submerged <= WET_EPSILON || raw_circle_area <= WET_EPSILON {
        return PlanetaryImmersion::default();
    }

    // Normalize against exact analytical circle area so full submersion matches
    // `pi * r²` regardless of angular discretization.
    let submerged_fraction = (raw_submerged / raw_circle_area).clamp(0.0, 1.0);
    let submerged_area = body_area * submerged_fraction;
    let center_of_buoyancy = Vec2::new(
        (cob_x / raw_submerged) as f32,
        (cob_y / raw_submerged) as f32,
    );
    let avg_r = weighted_r / raw_submerged;
    let avg_tang_v = weighted_tang_v / raw_submerged;

    let radial_up = if body_r > 1e-6 {
        planet.pose.radial_dir(body_angle)
    } else {
        Vec2::new(0.0, 1.0)
    };
    let g_r = radial_gravity(
        planet.reference_radius(),
        planet.surface_gravity(),
        avg_r.max(planet.min_bed_radius()),
    );
    let effective_gravity = (g_r - planet.pose.omega * planet.pose.omega * avg_r).max(0.0);

    let water_velocity = planet.pose.surface_velocity(avg_r, body_angle)
        + planet.pose.tangent_dir(body_angle) * avg_tang_v as f32;

    let buoyancy_mag = config.density * submerged_area * effective_gravity;
    let buoyancy_force = radial_up * buoyancy_mag as f32;

    let rel_vel = body.velocity - water_velocity;
    let rel_speed = f64::from(rel_vel.length());
    let drag_scale =
        config.density * submerged_area * (config.linear_drag + config.quadratic_drag * rel_speed);
    let drag_force = -rel_vel * drag_scale as f32;

    let rel_omega = f64::from(body.angular_velocity) - planet.pose.omega;
    let drag_torque =
        -(config.density * submerged_area * radius * radius * config.angular_drag * rel_omega)
            as f32;

    PlanetaryImmersion {
        planet: Some(planet_idx),
        submerged_area,
        submerged_fraction,
        center_of_buoyancy,
        radial_up,
        effective_gravity,
        water_velocity,
        buoyancy_force,
        drag_force,
        drag_torque,
        wet_columns,
    }
}
