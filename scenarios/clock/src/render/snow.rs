//! Sparkling in flight, soft-edged and blue in the shade once piled.
//! Every mark travels with its own parcel, including on a falling branch.
//! Deep winter storms accumulate a real bottom-up granular snowpack directly
//! where flakes land and pack under an angle of repose, followed by Duck and
//! Crow carving real snow from the drift to build a solid pixel-art snowman.
use super::*;
use crate::events::snow::{
    DUCK_RADIUS, HALF, PACK_COLUMNS, Snow, Snowpack, Support,
    snowman::{PIXEL as SNOWMAN_PIXEL, RollingBall, Snowman, TIER_SPECS, Tier},
};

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
                    point(libm::cosf(angle) * r, libm::sinf(angle) * r)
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
    if let Some(snowman) = &snow.snowman {
        render_snowman(frame, snowman, layout);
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
        let left_x = if start == 0 || !pack.supported[start - 1] {
            pack.left + start as f32 * pack.dx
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
        let right_x = if end == PACK_COLUMNS || !pack.supported[end] {
            pack.left + end as f32 * pack.dx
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
        let shimmer = 0.5 + 0.5 * libm::sinf(t * 1.4 + col as f32 * 1.3);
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

// --- CRISP PIXEL-ART SNOWMAN (CLOCK PIXEL-GRID AESTHETIC) ---

const SNOW_WHITE: RenderColor = RenderColor::rgb(0.97, 0.99, 1.0);
const SNOW_SHADE: RenderColor = RenderColor::rgb(0.75, 0.88, 0.99);
const SNOW_ROLL_RIM: RenderColor = RenderColor::rgb(0.58, 0.74, 0.90);
const COAL: RenderColor = RenderColor::rgb(0.11, 0.13, 0.17);
const CARROT: RenderColor = RenderColor::rgb(0.97, 0.44, 0.09);
const SCARF_RED: RenderColor = RenderColor::rgb(0.86, 0.16, 0.19);
const SCARF_GOLD: RenderColor = RenderColor::rgb(0.98, 0.78, 0.24);
const TWIG_WOOD: RenderColor = RenderColor::rgb(0.45, 0.27, 0.14);
const HAT_DARK: RenderColor = RenderColor::rgb(0.14, 0.16, 0.21);
const HAT_HI: RenderColor = RenderColor::rgb(0.25, 0.28, 0.35);
const HOLLY_GREEN: RenderColor = RenderColor::rgb(0.16, 0.68, 0.32);

// Exact-area Clock pixel-grid sprites: every cell is filled so rendered snow
// pixel area (224 * 0.375^2 = 31.50 m^2) equals both Rapier cuboid collider
// area and carved snowpack area (14 * 2.25 m^2 = 31.50 m^2).
const BASE_ART: [&str; 8] = [
    "SSWWWWWWWWSS",
    "SWWWWWWWWWWS",
    "SSWWWWWWWWWW",
    "SSWWWWWWBWWW",
    "SSWWWWWWWWWW",
    "SSWWWWWWBWWW",
    "SSWWWWWWWWWS",
    "SSSSSSSSSSSS",
];

const TORSO_ART: [&str; 8] = [
    "RRRRRRGGRR",
    "SSWWWWWWWS",
    "SSWWWWBWWW",
    "SSWWWWWWWW",
    "SSWWWWBWWW",
    "SSWWWWWWWW",
    "SSWWWWWWWS",
    "SSSSSSSSSS",
];

const HEAD_ART: [&str; 6] = [
    "SWWWWWWS", "SSWKWKWW", "SSWWWWWC", "SSWWKKWW", "SSWWWWWS", "SSSSSSSS",
];

const HAT_ART: [&str; 5] = [
    "  DDDDDD  ",
    "  DDHHDD  ",
    "  DDRGDD  ",
    "  RRRRRR  ",
    "DDDDDDDDDD",
];

/// Push one crisp rotated art-pixel run (`width_cells` wide by `1` cell tall)
/// in world coordinates. Merging horizontal same-color runs cuts primitive
/// count by ~4x on Pi 4 and avoids hairline subpixel seams on rotated tiers.
#[allow(clippy::too_many_arguments)]
fn push_pixel_run(
    frame: &mut RenderFrame,
    center: Vec2,
    angle: f32,
    facing: f32,
    lx: f32,
    ly: f32,
    width: f32,
    height: f32,
    color: RenderColor,
) {
    let x0 = if facing >= 0.0 { lx } else { -lx - width };
    let x1 = x0 + width;
    let y0 = ly;
    let y1 = ly + height;
    let corners = [
        Vec2::new(x0, y0),
        Vec2::new(x1, y0),
        Vec2::new(x1, y1),
        Vec2::new(x0, y1),
    ]
    .map(|p| {
        let w = center + p.rotate_radians(angle);
        RenderPoint::new(w.x, w.y)
    })
    .to_vec();
    frame.push_primitive(
        CREATURE_LAYER,
        RenderPrimitive::Polygon(RenderPolygon::filled(corners, color)),
    );
}

#[allow(clippy::too_many_arguments)]
fn push_pixel(
    frame: &mut RenderFrame,
    center: Vec2,
    angle: f32,
    facing: f32,
    lx: f32,
    ly: f32,
    size: f32,
    color: RenderColor,
) {
    push_pixel_run(frame, center, angle, facing, lx, ly, size, size, color);
}

fn render_snowman(frame: &mut RenderFrame, snowman: &Snowman, layout: Layout) {
    let acc = snowman.accessories;
    let facing = snowman.facing;

    // Draw the 3 solid physics pixel snow tiers bottom-to-top.
    for tier in snowman.tiers.iter().flatten() {
        render_tier(frame, *tier, facing, acc);
    }

    // Draw the chunky pixel top hat riding on top of Head (or Torso/Base while melting).
    if snowman.hat_placed
        && let Some(anchor) = snowman.tiers[2].or(snowman.tiers[1]).or(snowman.tiers[0])
    {
        let hat_base = anchor.position + Vec2::new(0.0, anchor.half.y).rotate_radians(anchor.angle);
        render_pixel_hat(
            frame,
            hat_base,
            anchor.angle + snowman.hat_tilt,
            facing,
            SNOWMAN_PIXEL,
        );
    }

    // Draw the rolling/lifted pixel snowball while Duck is actively carving & rolling.
    if let Some(ball) = snowman.rolling {
        render_rolling_ball(frame, ball, facing);
    }

    // Draw helper Duck (wearing cozy holly-red winter scarf!) while building & admiring.
    if snowman.duck.present {
        let d = snowman.duck;
        duck::silhouette_on_layer(
            frame,
            &duck::Pose {
                position: d.position,
                radius: DUCK_RADIUS,
                facing: d.facing,
                stride: d.stride,
                hanging: false,
                lean: d.lean,
                hop: d.hop,
                scarf: Some(duck::CHRISTMAS_SCARF),
            },
            CREATURE_LAYER,
            &|p| p,
        );
    }

    // Draw helper Crow (wearing cozy pine-green scarf, carrying carrot & pixel top hat!).
    if snowman.crow.present {
        let c = snowman.crow;
        let dir = if c.facing_right { 1.0 } else { -1.0 };
        crow::silhouette(
            frame,
            &crow::Pose {
                position: c.position,
                pitch: layout.pitch,
                facing_right: c.facing_right,
                pecking: false,
                wing: c.wing,
                lean: c.lean,
                hop: c.hop,
                scarf: Some(crow::CHRISTMAS_SCARF),
            },
        );
        let pixel = layout.pitch * crow::PIXEL;
        let beak = c.position + Vec2::new(dir * 6.5 * pixel, (7.5 + c.hop) * pixel);
        if c.carrying_carrot {
            for k in 0..3 {
                push_pixel(
                    frame,
                    beak,
                    0.0,
                    dir,
                    k as f32 * SNOWMAN_PIXEL * 0.72,
                    -SNOWMAN_PIXEL * 0.36,
                    SNOWMAN_PIXEL * 0.72,
                    CARROT,
                );
            }
        }
        if c.carrying_hat {
            // Miniature pixel top hat carried neatly under Crow's claws.
            let under = c.position + Vec2::new(dir * 0.2, (c.hop - 1.5) * pixel);
            render_pixel_hat(frame, under, 0.0, dir, SNOWMAN_PIXEL * 0.72);
        }
    }
}

fn render_tier(frame: &mut RenderFrame, tier: Tier, facing: f32, acc: f32) {
    let spec = TIER_SPECS[tier.index];
    let visible = tier.visible_rows.clamp(1, spec.rows);
    let art: &[&str] = match tier.index {
        0 => &BASE_ART,
        1 => &TORSO_ART,
        _ => &HEAD_ART,
    };
    let start_row = spec.rows - visible;
    let half_w = spec.cols as f32 * SNOWMAN_PIXEL * 0.5;
    let half_h = visible as f32 * SNOWMAN_PIXEL * 0.5;

    // Optional blocky pixel twig arms on the torso (before body pixels so shoulder joins cleanly).
    if tier.index == 1 && acc > 0.38 && visible >= 5 {
        let arm_row_y = -half_h + (visible.saturating_sub(3)) as f32 * SNOWMAN_PIXEL;
        for side in [-1.0_f32, 1.0] {
            for (dx, dy) in [
                (0.0, 0.0),
                (1.0, 0.0),
                (2.0, 1.0),
                (3.0, 2.0),
                (3.0, 0.0),
                (4.0, 2.0),
            ] {
                let lx = if side > 0.0 {
                    half_w + dx * SNOWMAN_PIXEL * 0.85
                } else {
                    -half_w - (dx + 1.0) * SNOWMAN_PIXEL * 0.85
                };
                push_pixel(
                    frame,
                    tier.position,
                    tier.angle,
                    facing,
                    lx,
                    arm_row_y + dy * SNOWMAN_PIXEL * 0.75,
                    SNOWMAN_PIXEL * 0.85,
                    TWIG_WOOD,
                );
            }
        }
    }

    for (vis_idx, row_str) in art[start_row..].iter().enumerate() {
        let row = start_row + vis_idx;
        let ly = half_h - (vis_idx + 1) as f32 * SNOWMAN_PIXEL;
        let bytes = row_str.as_bytes();
        let pixel_color = |ch: u8| -> Option<RenderColor> {
            Some(match ch {
                b'W' => SNOW_WHITE,
                b'S' => SNOW_SHADE,
                b'B' => {
                    if acc > 0.25 {
                        COAL
                    } else {
                        SNOW_WHITE
                    }
                }
                b'R' => {
                    if acc > 0.12 {
                        SCARF_RED
                    } else {
                        SNOW_WHITE
                    }
                }
                b'G' => {
                    if acc > 0.12 {
                        SCARF_GOLD
                    } else {
                        SNOW_WHITE
                    }
                }
                b'K' => {
                    if acc > 0.52 {
                        COAL
                    } else {
                        SNOW_WHITE
                    }
                }
                b'C' => {
                    if acc > 0.65 {
                        CARROT
                    } else {
                        SNOW_WHITE
                    }
                }
                _ => return None,
            })
        };
        let mut col = 0usize;
        while col < bytes.len() {
            let Some(color) = pixel_color(bytes[col]) else {
                col += 1;
                continue;
            };
            let run_start = col;
            while col < bytes.len() && pixel_color(bytes[col]) == Some(color) {
                col += 1;
            }
            let lx = -half_w + run_start as f32 * SNOWMAN_PIXEL;
            push_pixel_run(
                frame,
                tier.position,
                tier.angle,
                facing,
                lx,
                ly,
                (col - run_start) as f32 * SNOWMAN_PIXEL,
                SNOWMAN_PIXEL,
                color,
            );
        }
        // Hanging pixel scarf tail dangling beside the torso neck when scarf row is visible.
        if tier.index == 1 && row == 1 && acc > 0.18 {
            for (tail_dy, tail_color) in [(0.0, SCARF_RED), (-1.0, SCARF_GOLD), (-2.0, SCARF_RED)] {
                push_pixel(
                    frame,
                    tier.position,
                    tier.angle,
                    facing,
                    half_w - 2.0 * SNOWMAN_PIXEL,
                    ly + tail_dy * SNOWMAN_PIXEL,
                    SNOWMAN_PIXEL,
                    tail_color,
                );
            }
        }
        // 3-pixel bright orange carrot sticking straight out past the head's nose row!
        if tier.index == 2 && row == 2 && acc > 0.65 {
            push_pixel_run(
                frame,
                tier.position,
                tier.angle,
                facing,
                half_w,
                ly,
                2.0 * SNOWMAN_PIXEL,
                SNOWMAN_PIXEL,
                CARROT,
            );
        }
    }
}

fn render_pixel_hat(frame: &mut RenderFrame, base_center: Vec2, angle: f32, facing: f32, px: f32) {
    let cols = HAT_ART[0].len();
    let rows = HAT_ART.len();
    let half_w = cols as f32 * px * 0.5;
    let hat_color = |ch: u8| -> Option<RenderColor> {
        Some(match ch {
            b'D' => HAT_DARK,
            b'H' => HAT_HI,
            b'R' => SCARF_RED,
            b'G' => HOLLY_GREEN,
            _ => return None,
        })
    };
    for (row, pattern) in HAT_ART.iter().enumerate() {
        let ly = (rows - 1 - row) as f32 * px;
        let bytes = pattern.as_bytes();
        let mut col = 0usize;
        while col < bytes.len() {
            let Some(color) = hat_color(bytes[col]) else {
                col += 1;
                continue;
            };
            let run_start = col;
            while col < bytes.len() && hat_color(bytes[col]) == Some(color) {
                col += 1;
            }
            let lx = -half_w + run_start as f32 * px;
            push_pixel_run(
                frame,
                base_center,
                angle,
                facing,
                lx,
                ly,
                (col - run_start) as f32 * px,
                px,
                color,
            );
        }
    }
}

/// Exact-area pixel snowball for `ball.units` (`1..=6` carved clumps = `16 * k`
/// cells = `k * PACK_AREA` m^2).
fn render_rolling_ball(frame: &mut RenderFrame, ball: RollingBall, facing: f32) {
    let (cols, rows, trim_corners) = match ball.units {
        0 | 1 => (4usize, 4usize, false), // 16 cells = 2.25 m^2
        2 => (6, 6, true),                // 32 cells = 4.50 m^2
        3 => (8, 6, false),               // 48 cells = 6.75 m^2
        4 => (8, 8, false),               // 64 cells = 9.00 m^2
        5 => (10, 8, false),              // 80 cells = 11.25 m^2
        _ => (10, 10, true),              // 96 cells = 13.50 m^2
    };
    let half_w = cols as f32 * SNOWMAN_PIXEL * 0.5;
    let half_h = rows as f32 * SNOWMAN_PIXEL * 0.5;
    for row in 0..rows {
        let trim = trim_corners && (row == 0 || row + 1 == rows);
        let c0 = usize::from(trim);
        let c1 = cols - usize::from(trim);
        let ly = half_h - (row + 1) as f32 * SNOWMAN_PIXEL;
        if row + 1 == rows {
            push_pixel_run(
                frame,
                ball.position,
                ball.angle,
                facing,
                -half_w + c0 as f32 * SNOWMAN_PIXEL,
                ly,
                (c1 - c0) as f32 * SNOWMAN_PIXEL,
                SNOWMAN_PIXEL,
                SNOW_ROLL_RIM,
            );
        } else {
            let shade_end = (c0 + 2).min(c1);
            if shade_end > c0 {
                push_pixel_run(
                    frame,
                    ball.position,
                    ball.angle,
                    facing,
                    -half_w + c0 as f32 * SNOWMAN_PIXEL,
                    ly,
                    (shade_end - c0) as f32 * SNOWMAN_PIXEL,
                    SNOWMAN_PIXEL,
                    if row + 2 == rows {
                        SNOW_ROLL_RIM
                    } else {
                        SNOW_SHADE
                    },
                );
            }
            if c1 > shade_end {
                push_pixel_run(
                    frame,
                    ball.position,
                    ball.angle,
                    facing,
                    -half_w + shade_end as f32 * SNOWMAN_PIXEL,
                    ly,
                    (c1 - shade_end) as f32 * SNOWMAN_PIXEL,
                    SNOWMAN_PIXEL,
                    SNOW_WHITE,
                );
            }
        }
    }
}
