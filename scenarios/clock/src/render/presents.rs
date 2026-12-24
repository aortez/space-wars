//! Wrapped physical Christmas presents rendered directly from their live
//! `ClockArena` rigid-body poses (position + rotation).

use engine_common::{Fill, RenderLine, Stroke};

use super::*;
use crate::presents::{Present, PresentStyle, Presents};

struct WrapPalette {
    paper: RenderColor,
    shade: RenderColor,
    edge: RenderColor,
    ribbon: RenderColor,
    ribbon_hi: RenderColor,
}

fn palette(style: PresentStyle) -> WrapPalette {
    match style {
        PresentStyle::CrimsonGold => WrapPalette {
            paper: RenderColor::rgb(0.82, 0.16, 0.20),
            shade: RenderColor::rgb(0.60, 0.10, 0.13),
            edge: RenderColor::rgb(0.45, 0.07, 0.10),
            ribbon: RenderColor::rgb(0.96, 0.78, 0.24),
            ribbon_hi: RenderColor::rgb(1.0, 0.92, 0.56),
        },
        PresentStyle::PineCream => WrapPalette {
            paper: RenderColor::rgb(0.15, 0.52, 0.29),
            shade: RenderColor::rgb(0.10, 0.36, 0.19),
            edge: RenderColor::rgb(0.07, 0.25, 0.13),
            ribbon: RenderColor::rgb(0.95, 0.88, 0.72),
            ribbon_hi: RenderColor::rgb(1.0, 0.97, 0.89),
        },
        PresentStyle::MidnightSilver => WrapPalette {
            paper: RenderColor::rgb(0.18, 0.34, 0.68),
            shade: RenderColor::rgb(0.12, 0.23, 0.48),
            edge: RenderColor::rgb(0.08, 0.15, 0.34),
            ribbon: RenderColor::rgb(0.84, 0.90, 0.97),
            ribbon_hi: RenderColor::rgb(0.97, 0.99, 1.0),
        },
        PresentStyle::GoldHolly => WrapPalette {
            paper: RenderColor::rgb(0.88, 0.67, 0.20),
            shade: RenderColor::rgb(0.68, 0.48, 0.12),
            edge: RenderColor::rgb(0.49, 0.34, 0.08),
            ribbon: RenderColor::rgb(0.84, 0.15, 0.19),
            ribbon_hi: RenderColor::rgb(0.98, 0.34, 0.34),
        },
        PresentStyle::PlumChampagne => WrapPalette {
            paper: RenderColor::rgb(0.56, 0.22, 0.54),
            shade: RenderColor::rgb(0.39, 0.14, 0.38),
            edge: RenderColor::rgb(0.27, 0.09, 0.26),
            ribbon: RenderColor::rgb(0.96, 0.84, 0.54),
            ribbon_hi: RenderColor::rgb(1.0, 0.94, 0.76),
        },
    }
}

pub(super) fn render(
    frame: &mut RenderFrame,
    presents: &Presents,
    world: &engine_rapier::world::PhysicsWorld,
    capture: bool,
    tick: u64,
) {
    for (present, pos, angle) in presents.poses(world) {
        render_box(frame, present, pos, angle, capture, tick);
    }
}

fn render_box(
    frame: &mut RenderFrame,
    present: Present,
    pos: Vec2,
    angle: f32,
    capture: bool,
    tick: u64,
) {
    let pal = palette(present.style);
    let hx = present.half.x;
    let hy = present.half.y;
    let cos = libm::cosf(angle);
    let sin = libm::sinf(angle);
    let to_world = |lx: f32, ly: f32| {
        RenderPoint::new(pos.x + lx * cos - ly * sin, pos.y + lx * sin + ly * cos)
    };
    let quad = |x0: f32, y0: f32, x1: f32, y1: f32, color: RenderColor, stroke: Option<Stroke>| {
        let points = vec![
            to_world(x0, y0),
            to_world(x1, y0),
            to_world(x1, y1),
            to_world(x0, y1),
        ];
        RenderPrimitive::Polygon(RenderPolygon {
            points,
            fill: Some(Fill::new(color)),
            stroke,
        })
    };

    // Main wrapped box with crisp border.
    frame.push_primitive(
        ARENA_LAYER,
        quad(
            -hx,
            -hy,
            hx,
            hy,
            pal.paper,
            Some(Stroke::new(pal.edge, 0.12)),
        ),
    );
    // Subtle lower-right shading strip for cozy depth.
    frame.push_primitive(ARENA_LAYER, quad(hx * 0.55, -hy, hx, hy, pal.shade, None));
    frame.push_primitive(ARENA_LAYER, quad(-hx, -hy, hx, -hy * 0.62, pal.shade, None));

    // Lid overhang rim near the top of the gift box.
    let lid_y0 = hy * 0.54;
    frame.push_primitive(
        ARENA_LAYER,
        quad(
            -hx * 1.04,
            lid_y0,
            hx * 1.04,
            hy * 1.02,
            pal.paper,
            Some(Stroke::new(pal.edge, 0.10)),
        ),
    );

    // Horizontal and vertical satin ribbon bands.
    let rw = (hx.min(hy) * 0.25).clamp(0.18, 0.30);
    frame.push_primitive(ARENA_LAYER, quad(-hx, -rw, hx, rw, pal.ribbon, None));
    frame.push_primitive(ARENA_LAYER, quad(-rw, -hy, rw, hy * 1.02, pal.ribbon, None));
    // Bright center sheen along the vertical ribbon.
    frame.push_primitive(
        ARENA_LAYER,
        quad(-rw * 0.38, -hy, rw * 0.38, hy * 1.02, pal.ribbon_hi, None),
    );

    // Festive two-loop bow sitting cleanly on top of the lid.
    let bow_y = hy * 1.02;
    let loop_w = (hx * 0.42).clamp(0.32, 0.56);
    let loop_h = (hy * 0.40).clamp(0.28, 0.46);
    for dir in [-1.0_f32, 1.0_f32] {
        let points = vec![
            to_world(0.0, bow_y + 0.04),
            to_world(dir * loop_w * 0.72, bow_y + loop_h * 1.05),
            to_world(dir * loop_w * 1.12, bow_y + loop_h * 0.56),
            to_world(dir * loop_w * 0.68, bow_y + 0.02),
        ];
        frame.push_primitive(
            ARENA_LAYER,
            RenderPrimitive::Polygon(RenderPolygon {
                points,
                fill: Some(Fill::new(pal.ribbon)),
                stroke: Some(Stroke::new(pal.ribbon_hi, 0.08)),
            }),
        );
    }
    // Center bow knot.
    let knot = rw * 0.72;
    frame.push_primitive(
        ARENA_LAYER,
        quad(
            -knot,
            bow_y - knot * 0.35,
            knot,
            bow_y + knot * 0.85,
            pal.ribbon_hi,
            None,
        ),
    );

    // Gentle golden arrival shimmer right after Santa sets the gift down.
    if !capture && present.sparkle_ticks > 0 {
        let fade = (f32::from(present.sparkle_ticks) / 90.0).clamp(0.0, 1.0);
        let pulse = 0.65 + 0.35 * libm::sinf(tick as f32 * 0.32 + present.slot as f32 * 1.7);
        let star_r = (0.38 + 0.22 * pulse) * fade;
        let star_c = to_world(hx * 0.55, hy + loop_h * 0.75);
        let gold = RenderColor {
            a: (0.85 * fade * pulse).clamp(0.0, 1.0),
            ..RenderColor::rgb(1.0, 0.94, 0.58)
        };
        let cross = [
            (
                RenderPoint::new(star_c.x - star_r, star_c.y),
                RenderPoint::new(star_c.x + star_r, star_c.y),
            ),
            (
                RenderPoint::new(star_c.x, star_c.y - star_r),
                RenderPoint::new(star_c.x, star_c.y + star_r),
            ),
        ];
        for (a, b) in cross {
            frame.push_primitive(
                GLOW_LAYER,
                RenderPrimitive::Line(RenderLine::new(a, b, Stroke::new(gold, 0.14))),
            );
        }
    }
}
