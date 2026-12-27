//! The shelf marks the gust footprint from orbit. Near the ground the same
//! front picks up dust or spray. None of these marks mutate terrain or water.
use super::*;
use crate::atmosphere::{Layer, Storm};
use engine_water::planetary::PolarPlanet;

const SHELF: i32 = PLANET_LAYER - 6;
const DUST: i32 = PLANET_LAYER - 2;

pub(super) fn draw(
    frame: &mut RenderFrame,
    state: &SurfaceSortieState,
    layer: &Layer,
    front: Storm,
    detailed: bool,
) {
    let time = state.tick() as f32 * state.world.config.delta_time();
    let sign = front.gust_m_s.signum();
    let opacity = (front.gust_m_s.abs() / 4.).min(1.);
    let height = layer.profile.v1().height;
    let point = |x: f32, y: f32| {
        let up = Vec2::from_radians(front.angle + x * front.half_arc * sign);
        layer.center + up * (layer.radius + y * height)
    };
    // Nested silhouettes share an edge. The scallops roll downwind and
    // taper to wisps at either end of the front.
    let band = |x: f32, row: usize| {
        let width = 1. - x * x;
        let curl = libm::sinf(x * 15. - time * 1.7);
        let crest = libm::sinf(x * 27. - time * 2.4);
        let base = 0.52 + 0.04 * x;
        let offset = match row {
            0 => -0.17 + 0.02 * curl,
            1 => -0.04 + 0.04 * curl,
            2 => 0.12 + 0.052 * curl + 0.025 * crest,
            _ => 0.17 + 0.06 * curl + 0.033 * crest,
        };
        render_point(point(x, base + width * offset))
    };
    let mut strip = |bottom: usize, top: usize, steps: i32, color| {
        let at = |i| 2. * i as f32 / steps as f32 - 1.;
        let points = (0..=steps)
            .map(|i| band(at(i), top))
            .chain((1..steps).rev().map(|i| band(at(i), bottom)))
            .collect();
        frame.push_primitive(
            SHELF,
            RenderPrimitive::Polygon(RenderPolygon::filled(points, color)),
        );
    };
    if !detailed {
        strip(0, 3, 12, RenderColor::rgba(0.74, 0.75, 1., opacity));
        return;
    }
    strip(
        0,
        1,
        48,
        RenderColor::rgba(0.21, 0.24, 0.44, opacity * 0.95),
    );
    strip(
        1,
        2,
        48,
        RenderColor::rgba(0.44, 0.50, 0.72, opacity * 0.94),
    );
    strip(2, 3, 48, RenderColor::rgba(0.78, 0.83, 1., opacity));
    // Bright filaments cross the darker underside, even on bare planets.
    for i in 0..9 {
        let t = (time * (0.20 + 0.03 * (i % 3) as f32) + i as f32 * 0.381).fract();
        let x = 1.6 * t - 0.8;
        let y = 0.25 + (i * 7 % 9) as f32 * 0.033;
        let light = RenderColor::rgba(0.87, 0.92, 1., opacity * 2.6 * t * (1. - t));
        line(
            frame,
            SHELF,
            point(x - 0.16, y + 0.02),
            point(x, y),
            light,
            1.25,
        );
    }
    let planet = layer.planet.index();
    let pool = state.world.planetary_water.as_ref().and_then(|water| {
        let slot = water.slots.iter().find(|s| s.planet_index == planet)?;
        Some(&water.world.planets()[slot.water_index])
    });
    let rotation = state.planets()[planet].wrapper_angle;
    let terrain = state.world.planet_terrain(planet);
    for i in 0..24 {
        let t = (time * (0.42 + 0.05 * (i % 4) as f32) + i as f32 * 0.618).fract();
        let x = (i * 17 % 24) as f32 / 15. - 0.84 + 0.16 * t;
        let angle = front.angle + sign * x * front.half_arc;
        let up = Vec2::from_radians(angle);
        let along = Vec2::new(-up.y, up.x) * sign;
        let strength = front.gust_at(angle).abs() / 6.;
        let fade = 4. * t * (1. - t) * strength;
        let local = angle - rotation;
        if let Some(water) = pool {
            let col = water.angle_to_column(f64::from(local));
            if water.depth_at(col) > 0.02 {
                let speed = water.column_tangential_velocity(col).abs() as f32;
                let base = layer.center + up * water.surface_radius_at(col) as f32;
                let spray = base + up * (0.10 + 4. * t * (1. - t) * speed.min(1.6));
                let white = RenderColor::rgba(0.83, 0.98, 1., fade * (2. * speed).min(1.));
                // Short flecks leap off the actual surface, just over the rim.
                for j in 0..3 {
                    let start = spray + along * (j as f32 * 0.27) - up * (j as f32 * 0.08);
                    line(
                        frame,
                        PLANET_LAYER + 4,
                        start,
                        start + along * (0.14 + 0.2 * t),
                        white,
                        1.5,
                    );
                }
                continue;
            }
        }
        let Some(radius) = dry_surface(pool, terrain, local, layer.radius) else {
            continue;
        };
        let size = (1.1 + (i % 5) as f32 * 0.44) * (0.6 + t);
        let lift = t * (2. + (i % 5) as f32) * strength;
        let p = layer.center + up * (radius + lift);
        // A long low tail feeds a rising curl. As the puff rises its
        // leading edge rolls forward and the trail thins behind it.
        let point = |x: f32, y: f32| p + along * ((x + y * t) * size) + up * (y * size);
        let mut plume = |outline: &[(f32, f32)], color| {
            let points = outline
                .iter()
                .map(|&(x, y)| render_point(point(x, y)))
                .collect();
            frame.push_primitive(
                DUST,
                RenderPrimitive::Polygon(RenderPolygon::filled(points, color)),
            );
        };
        plume(
            &[
                (-2.1, -0.32),
                (-0.85, -0.12),
                (-0.3, 0.04),
                (0.03, 0.43),
                (0.44, 0.61),
                (0.84, 0.54),
                (1.22, 0.3),
                (1.42, 0.02),
                (1.28, -0.26),
                (0.84, -0.47),
                (-0.2, -0.54),
            ],
            RenderColor::rgba(0.91, 0.54, 0.23, fade * 0.58),
        );
        plume(
            &[
                (-0.77, -0.14),
                (-0.1, 0.18),
                (0.18, 0.55),
                (0.57, 0.67),
                (0.92, 0.57),
                (1.14, 0.34),
                (0.63, 0.45),
                (0.35, 0.32),
                (0.11, 0.11),
            ],
            RenderColor::rgba(1., 0.78, 0.43, fade * 0.69),
        );
        let grain = RenderColor::rgba(1., 0.83, 0.50, fade);
        line(
            frame,
            DUST,
            point(-1.5, -0.22),
            point(0.25, -0.08),
            grain,
            1.1,
        );
        circle(frame, DUST, point(1.25, 0.51), 0.07, grain);
    }
}

// The water grid tracks the live bed even in dry columns. Elsewhere look
// for exposed rock or dirt near the nominal surface, skipping deep voids.
fn dry_surface(
    pool: Option<&PolarPlanet>,
    terrain: Option<&engine_terrain::Terrain>,
    angle: f32,
    radius: f32,
) -> Option<f32> {
    if let Some(pool) = pool {
        let col = pool.angle_to_column(f64::from(angle));
        if pool.depth_at(col) > 0. || pool.soil_water(col) > 0. {
            return None;
        }
        return Some(pool.bed_radii()[col] as f32);
    }
    let terrain = terrain?;
    let up = Vec2::from_radians(angle);
    (0..12).map(|i| radius + 1. - i as f32).find(|&r| {
        r > 0.
            && terrain
                .local_to_cell(up * r)
                .and_then(|cell| terrain.cell(cell))
                .is_some_and(|hit| hit.material != engine_terrain::MaterialId::VOID)
    })
}
