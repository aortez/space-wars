//! Sparkling in flight, soft-edged and blue in the shade once piled.
//! Every mark travels with its own parcel, including on a falling branch.
//! Deep winter storms accumulate a real bottom-up granular snowpack directly
//! where flakes land and pack under an angle of repose.
use super::*;
use crate::events::snow::{HALF, PACK_COLUMNS, Snow, Snowpack, Support};

pub(super) fn render_backdrop(frame: &mut RenderFrame, snow: &Snow) {
    if let Some(pack) = &snow.snowpack {
        render_snowpack(frame, pack, snow.tick, BACKGROUND_LAYER);
    }
}

pub(super) fn render(frame: &mut RenderFrame, snow: &Snow, layout: Layout, duck_present: bool) {
    if !duck_present && let Some(pack) = &snow.snowpack {
        render_snowpack(frame, pack, snow.tick, SHOT_LAYER);
    }
    let white = RenderColor::rgb(0.97, 1., 1.);
    let shade = RenderColor::rgb(0.74, 0.88, 1.0);
    for f in &snow.flakes {
        let point = |x: f32, y: f32| {
            let p = f.position + Vec2::new(x, y).rotate_radians(f.angle);
            RenderPoint::new(p.x, p.y)
        };
        let mut draw = |points, color| {
            frame.push_primitive(
                SHOT_LAYER,
                RenderPrimitive::Polygon(RenderPolygon::filled(points, color)),
            );
        };
        if f.support == Support::Air && f.drifting {
            // Six tips and a bright core in a single silhouette.
            let points = (0..12)
                .map(|i| {
                    let angle = i as f32 * std::f32::consts::FRAC_PI_6;
                    let size = 0.74 + 0.08 * (f.variant % 4) as f32;
                    let r = size * if i % 2 == 0 { HALF.x } else { HALF.y * 0.65 };
                    point(angle.cos() * r, angle.sin() * r)
                })
                .collect();
            draw(points, white);
            // A few grains on the edge of the same loose clump, within
            // one body width. They pack into its cap when it lands.
            let d = if f.variant % 2 == 0 { 1. } else { -1. };
            for (x, y, r) in [(d * 0.91, 0.47, 0.15), (-d * 0.75, -0.62, 0.10)] {
                frame.push_primitive(
                    SHOT_LAYER,
                    RenderPrimitive::Circle(RenderCircle::filled(point(x, y), r, shade)),
                );
            }
        } else {
            let x = HALF.x;
            let y = HALF.y;
            let crown = 0.06 * (f.variant % 3) as f32;
            // A continuous powdery lip across adjacent clumps, with a
            // shallow shadow under the exposed bottom edge.
            let cap = |depth: f32| {
                [
                    (-x - 0.08, -depth * 0.3),
                    (-x * 0.65, -depth),
                    (x * 0.57, -depth),
                    (x + 0.08, -depth * 0.45),
                    (x + 0.10, y * 0.32),
                    (x * 0.9, y * 0.8),
                    (x * 0.5, y + crown),
                    (-x * 0.16, y + 0.11),
                    (-x * 0.66, y + 0.08 - crown),
                    (-x - 0.12, y * 0.43),
                ]
                .map(|(x, y)| point(x, y))
                .to_vec()
            };
            draw(cap(y + 0.03), shade);
            draw(cap(0.23), white);
        }
    }
    meltdown::render_water(frame, &snow.water, layout.room_unit(), SHOT_LAYER, 1.0);
}

/// Renders each contiguous non-empty span of the granular snowpack so early
/// mounds sprout cleanly where flakes land and merge organically into rolling
/// drifts as the storm deepens.
fn render_snowpack(frame: &mut RenderFrame, pack: &Snowpack, tick: u64, layer: i32) {
    const MIN_VISIBLE_H: f32 = 0.06;
    if pack.max_height() < MIN_VISIBLE_H {
        return;
    }
    let floor_y = pack.floor_y;
    let mut i = 0usize;
    while i < PACK_COLUMNS {
        if pack.heights[i] < MIN_VISIBLE_H {
            i += 1;
            continue;
        }
        let start = i;
        while i < PACK_COLUMNS && pack.heights[i] >= MIN_VISIBLE_H {
            i += 1;
        }
        let end = i; // exclusive

        // Build raw ridge control points for this contiguous span.
        let mut raw: Vec<Vec2> = Vec::with_capacity(end - start + 2);
        let left_x = if start == 0 {
            pack.left
        } else {
            (pack.left + start as f32 * pack.dx - pack.dx * 0.35).max(pack.left)
        };
        let left_h = if start == 0 { pack.heights[0] } else { 0.0 };
        raw.push(Vec2::new(left_x, floor_y + left_h));
        for col in start..end {
            raw.push(Vec2::new(
                pack.column_center_x(col),
                floor_y + pack.heights[col],
            ));
        }
        let right_x = if end == PACK_COLUMNS {
            pack.right
        } else {
            (pack.left + end as f32 * pack.dx + pack.dx * 0.35).min(pack.right)
        };
        let right_h = if end == PACK_COLUMNS {
            pack.heights[PACK_COLUMNS - 1]
        } else {
            0.0
        };
        raw.push(Vec2::new(right_x, floor_y + right_h));

        // One Chaikin corner-cutting pass rounds discrete columns into soft
        // powdery snow slopes while preserving exact span endpoints.
        let mut ridge: Vec<Vec2> = Vec::with_capacity(raw.len() * 2);
        ridge.push(raw[0]);
        for pair in raw.windows(2) {
            let a = pair[0];
            let b = pair[1];
            ridge.push(a * 0.75 + b * 0.25);
            ridge.push(a * 0.25 + b * 0.75);
        }
        ridge.push(*raw.last().unwrap());

        // Main snowbank body (slightly translucent so lit digits glow softly
        // behind the buried lower snowbank).
        let mut body = Vec::with_capacity(ridge.len() + 2);
        body.push(RenderPoint::new(left_x, floor_y));
        for p in &ridge {
            body.push(RenderPoint::new(p.x, p.y));
        }
        body.push(RenderPoint::new(right_x, floor_y));
        frame.push_primitive(
            layer,
            RenderPrimitive::Polygon(RenderPolygon::filled(
                body,
                RenderColor::rgba(0.75, 0.87, 0.99, 0.85),
            )),
        );

        // Compacted inner snow stratum following the real packed profile.
        let span_peak = pack.heights[start..end]
            .iter()
            .copied()
            .fold(0.0_f32, f32::max);
        if span_peak >= 1.5 {
            let mut inner = Vec::with_capacity(ridge.len() + 2);
            inner.push(RenderPoint::new(left_x, floor_y));
            for p in &ridge {
                let h = (p.y - floor_y).max(0.0);
                inner.push(RenderPoint::new(p.x, floor_y + h * 0.56));
            }
            inner.push(RenderPoint::new(right_x, floor_y));
            frame.push_primitive(
                layer,
                RenderPrimitive::Polygon(RenderPolygon::filled(
                    inner,
                    RenderColor::rgba(0.84, 0.93, 1.0, 0.46),
                )),
            );
        }

        // Crisp sunlit powdery top crust ribbon hugging the real snow ridge.
        let mut crust = Vec::with_capacity(ridge.len() * 2);
        for p in &ridge {
            let h = (p.y - floor_y).max(0.0);
            let lift = (h * 0.25).min(0.22);
            crust.push(RenderPoint::new(p.x, p.y + lift));
        }
        for p in ridge.iter().rev() {
            let h = (p.y - floor_y).max(0.0);
            let thickness = 1.9_f32.min(h * 0.58);
            crust.push(RenderPoint::new(p.x, (p.y - thickness).max(floor_y)));
        }
        frame.push_primitive(
            layer,
            RenderPrimitive::Polygon(RenderPolygon::filled(
                crust,
                RenderColor::rgba(0.96, 0.99, 1.0, 0.96),
            )),
        );
    }

    // Subtle icy crystalline glints scattered deterministically across deep columns.
    let t = tick as f32 / 60.0;
    for col in (2..PACK_COLUMNS).step_by(5) {
        let h = pack.heights[col];
        if h < 4.5 {
            continue;
        }
        let x = pack.column_center_x(col);
        let y_frac = 0.34 + 0.44 * ((col * 7) % 5) as f32 / 4.0;
        let y = floor_y + h * y_frac;
        let shimmer = 0.5 + 0.5 * (t * 1.4 + col as f32 * 1.3).sin();
        let alpha = (0.18 + 0.42 * shimmer) * (h / 12.0).min(1.0);
        let s = 0.30 + 0.16 * shimmer;
        frame.push_primitive(
            layer,
            RenderPrimitive::Polygon(RenderPolygon::filled(
                vec![
                    RenderPoint::new(x, y + s),
                    RenderPoint::new(x + s * 0.7, y),
                    RenderPoint::new(x, y - s),
                    RenderPoint::new(x - s * 0.7, y),
                ],
                RenderColor::rgba(1.0, 1.0, 1.0, alpha),
            )),
        );
    }
}
