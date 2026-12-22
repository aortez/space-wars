//! Radial buoyancy, local ocean velocity, and hydrodynamic drag queries for
//! ships, tanks, and spacelings immersed in planetary polar oceans (#1044).

use std::f64::consts::{PI, TAU};

use engine_core::Vec2;

use super::{
    PlanetaryWaterConfig, PlanetaryWaterWorld, PolarPlanet, polar::radial_gravity, wrap_angle_delta,
};

const WET_EPSILON: f64 = 1e-12;

// 8-point Gauss-Legendre quadrature nodes and weights on [-1, 1] (exact through degree 15).
const GL8_NODES: [f64; 8] = [
    -0.960_289_856_497_536_3,
    -0.796_666_477_413_626_7,
    -0.525_532_409_916_329,
    -0.183_434_642_495_649_8,
    0.183_434_642_495_649_8,
    0.525_532_409_916_329,
    0.796_666_477_413_626_7,
    0.960_289_856_497_536_3,
];
const GL8_WEIGHTS: [f64; 8] = [
    0.101_228_536_290_376_26,
    0.222_381_034_453_374_47,
    0.313_706_645_877_887_3,
    0.362_683_783_378_362,
    0.362_683_783_378_362,
    0.313_706_645_877_887_3,
    0.222_381_034_453_374_47,
    0.101_228_536_290_376_26,
];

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
    /// Hydrodynamic drag integrated over the wetted region against the local
    /// rigid-body velocity `v_body(p) - v_water(p)`.
    pub drag_force: Vec2,
    /// Hydrodynamic angular drag torque resisting local relative motion and spin.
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
    let covers_origin = body_r <= radius;
    let alpha = if covers_origin {
        PI
    } else {
        libm::asin((radius / body_r).clamp(0.0, 1.0))
    };

    let (col_count, start_offset) = if covers_origin {
        (n, 0isize)
    } else {
        let steps = ((alpha / dtheta).ceil() as usize + 1).min(n / 2);
        if steps * 2 + 1 >= n {
            (n, 0isize)
        } else {
            (steps * 2 + 1, -(steps as isize))
        }
    };
    let center_col = planet.angle_to_column(body_angle);

    let planet_cx = f64::from(planet.pose.center.x);
    let planet_cy = f64::from(planet.pose.center.y);
    let planet_vx = f64::from(planet.pose.velocity.x);
    let planet_vy = f64::from(planet.pose.velocity.y);
    let planet_angle = planet.pose.angle;
    let planet_omega = planet.pose.omega;

    let body_cx = f64::from(body.center.x);
    let body_cy = f64::from(body.center.y);
    let body_vx = f64::from(body.velocity.x);
    let body_vy = f64::from(body.velocity.y);
    let body_omega = f64::from(body.angular_velocity);

    let mut raw_submerged = 0.0_f64;
    let mut cob_x = 0.0_f64;
    let mut cob_y = 0.0_f64;
    let mut weighted_r = 0.0_f64;
    let mut sum_vwx = 0.0_f64;
    let mut sum_vwy = 0.0_f64;
    let mut drag_fx = 0.0_f64;
    let mut drag_fy = 0.0_f64;
    let mut drag_torque_arm = 0.0_f64;
    let mut wet_columns = 0usize;

    for offset in 0..col_count {
        let col = if col_count == n {
            offset
        } else {
            (center_col as isize + start_offset + offset as isize).rem_euclid(n as isize) as usize
        };
        let bed = planet.bed_radius[col];
        let surf = planet.surface_radius_at(col);
        if bed <= 0.0 || planet.volume[col] <= WET_EPSILON || surf <= bed {
            continue;
        }
        // Fast radial rejection against this column's annular shell `[bed, surf]`.
        if body_r - radius >= surf || body_r + radius <= bed {
            continue;
        }

        // Exact angular overlap between sector `col` and the hull's angular
        // span `[-alpha, +alpha]` around `body_angle`, guaranteeing full
        // coverage even for hulls far narrower than one column.
        let col_center_delta = wrap_angle_delta((col as f64 + 0.5) * dtheta, body_angle);
        let col_lo = col_center_delta - 0.5 * dtheta;
        let col_hi = col_center_delta + 0.5 * dtheta;
        let (delta_lo, delta_hi) = if covers_origin {
            (col_lo, col_hi)
        } else {
            (col_lo.max(-alpha), col_hi.min(alpha))
        };
        if delta_hi <= delta_lo + 1e-15 {
            continue;
        }

        // Split `[delta_lo, delta_hi]` at exact Law-of-Cosines intersections
        // with `bed` and `surf` so each quadrature sub-interval is smooth.
        let mut knots = [0.0_f64; 6];
        knots[0] = delta_lo;
        knots[1] = delta_hi;
        let mut knot_count = 2usize;
        if body_r > 1e-9 {
            for r_ring in [bed, surf] {
                if r_ring <= 0.0 {
                    continue;
                }
                let cos_x =
                    (body_r * body_r + r_ring * r_ring - radius * radius) / (2.0 * body_r * r_ring);
                if cos_x > -1.0 && cos_x < 1.0 {
                    let x = libm::acos(cos_x);
                    for raw in [-x, x] {
                        let candidate = col_center_delta + wrap_angle_delta(raw, col_center_delta);
                        if candidate > delta_lo + 1e-12 && candidate < delta_hi - 1e-12 {
                            knots[knot_count] = candidate;
                            knot_count += 1;
                        }
                    }
                }
            }
        }
        knots[..knot_count].sort_by(f64::total_cmp);

        let col_tang_v = planet.column_tangential_velocity(col);
        let mut col_hit = false;

        for seg in knots[..knot_count].windows(2) {
            let a = seg[0];
            let b = seg[1];
            if b <= a + 1e-15 {
                continue;
            }
            // When the hull does not cover the planet center, substitute
            // `body_r * sin(d) = radius * sin(phi)` to remove the endpoint
            // square-root singularity at `d = ±alpha` completely.
            let (u_a, u_b) = if !covers_origin {
                (
                    libm::asin((body_r * libm::sin(a) / radius).clamp(-1.0, 1.0)),
                    libm::asin((body_r * libm::sin(b) / radius).clamp(-1.0, 1.0)),
                )
            } else {
                (a, b)
            };
            let mid = 0.5 * (u_a + u_b);
            let half = 0.5 * (u_b - u_a);
            for k in 0..8 {
                let u = mid + half * GL8_NODES[k];
                let weight_u = half * GL8_WEIGHTS[k];
                let (d, cos_d, half_chord, weight) = if !covers_origin {
                    let (sin_phi, cos_phi) = libm::sincos(u);
                    let sin_d = (radius / body_r) * sin_phi;
                    let cos_d = (1.0 - sin_d * sin_d).max(1e-18).sqrt();
                    let d = libm::asin(sin_d);
                    let half_chord = radius * cos_phi;
                    let weight = weight_u * (radius * cos_phi) / (body_r * cos_d);
                    (d, cos_d, half_chord, weight)
                } else {
                    let (sin_d, cos_d) = libm::sincos(u);
                    let perp = body_r * sin_d;
                    let half_chord = (radius * radius - perp * perp).max(0.0).sqrt();
                    (u, cos_d, half_chord, weight_u)
                };
                let r_lo_circle = (body_r * cos_d - half_chord).max(0.0);
                let r_hi_circle = (body_r * cos_d + half_chord).max(0.0);
                let r_lo = r_lo_circle.max(bed);
                let r_hi = r_hi_circle.min(surf);
                if r_hi <= r_lo {
                    continue;
                }

                let slice_sub = 0.5 * (r_hi * r_hi - r_lo * r_lo) * weight;
                if slice_sub <= 0.0 {
                    continue;
                }
                raw_submerged += slice_sub;
                col_hit = true;

                // Exact annular-wedge radial centroid `(2/3) * (r_hi³ - r_lo³) / (r_hi² - r_lo²)`.
                let r_c = (2.0 / 3.0) * (r_hi * r_hi + r_hi * r_lo + r_lo * r_lo) / (r_hi + r_lo);
                let theta = (body_angle + d).rem_euclid(TAU);
                let (sin_w, cos_w) = libm::sincos(planet_angle + theta);
                let px = planet_cx + r_c * cos_w;
                let py = planet_cy + r_c * sin_w;

                cob_x += px * slice_sub;
                cob_y += py * slice_sub;
                weighted_r += r_c * slice_sub;

                // Evaluate both water velocity and rigid-body velocity at the
                // same wetted material point `(px, py)` so rigid co-rotation
                // experiences zero artificial drag.
                let v_tang = planet_omega * r_c + col_tang_v;
                let vwx = planet_vx - sin_w * v_tang;
                let vwy = planet_vy + cos_w * v_tang;
                sum_vwx += vwx * slice_sub;
                sum_vwy += vwy * slice_sub;

                let arm_x = px - body_cx;
                let arm_y = py - body_cy;
                let vbx = body_vx - body_omega * arm_y;
                let vby = body_vy + body_omega * arm_x;
                let rel_x = vbx - vwx;
                let rel_y = vby - vwy;
                let rel_speed = libm::hypot(rel_x, rel_y);
                let coeff = config.density
                    * (config.linear_drag + config.quadratic_drag * rel_speed)
                    * slice_sub;
                let dfx = -coeff * rel_x;
                let dfy = -coeff * rel_y;
                drag_fx += dfx;
                drag_fy += dfy;
                drag_torque_arm += arm_x * dfy - arm_y * dfx;
            }
        }
        if col_hit {
            wet_columns += 1;
        }
    }

    if raw_submerged <= WET_EPSILON {
        return PlanetaryImmersion::default();
    }

    let submerged_area = raw_submerged.min(body_area);
    let submerged_fraction = (submerged_area / body_area).clamp(0.0, 1.0);
    let center_of_buoyancy = Vec2::new(
        (cob_x / raw_submerged) as f32,
        (cob_y / raw_submerged) as f32,
    );
    let avg_r = weighted_r / raw_submerged;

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
    let effective_gravity = (g_r - planet_omega * planet_omega * avg_r).max(0.0);

    let water_velocity = Vec2::new(
        (sum_vwx / raw_submerged) as f32,
        (sum_vwy / raw_submerged) as f32,
    );
    let buoyancy_mag = config.density * submerged_area * effective_gravity;
    let buoyancy_force = radial_up * buoyancy_mag as f32;
    let drag_force = Vec2::new(drag_fx as f32, drag_fy as f32);

    let rel_omega = body_omega - planet_omega;
    let drag_torque = (drag_torque_arm
        - config.density * submerged_area * radius * radius * config.angular_drag * rel_omega)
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
