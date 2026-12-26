//! Wrapped, opened, and crumbling-to-dirt physical Christmas presents rendered
//! directly from their live `ClockArena` rigid-body poses.

use engine_common::{Fill, RenderLine, Stroke};

use super::*;
use crate::presents::{
    Confetti, DIRT_TICKS, DirtMote, FlyingLid, OPENING_TICKS, Present, PresentState, PresentStyle,
    Presents,
};

const EARTH: RenderColor = RenderColor::rgb(0.36, 0.25, 0.15);
const EARTH_DARK: RenderColor = RenderColor::rgb(0.24, 0.16, 0.09);
const INTERIOR: RenderColor = RenderColor::rgb(0.14, 0.10, 0.08);
const TISSUE: RenderColor = RenderColor::rgb(0.98, 0.94, 0.84);
const CONFETTI_COLORS: [RenderColor; 6] = [
    RenderColor::rgb(0.98, 0.82, 0.26),
    RenderColor::rgb(0.94, 0.24, 0.30),
    RenderColor::rgb(0.22, 0.82, 0.44),
    RenderColor::rgb(0.30, 0.72, 0.98),
    RenderColor::rgb(0.98, 0.96, 0.90),
    RenderColor::rgb(0.86, 0.44, 0.92),
];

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

fn toward(color: RenderColor, to: RenderColor, t: f32) -> RenderColor {
    let u = t.clamp(0.0, 1.0);
    RenderColor {
        r: color.r + (to.r - color.r) * u,
        g: color.g + (to.g - color.g) * u,
        b: color.b + (to.b - color.b) * u,
        a: color.a,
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
    if !capture {
        render_effects(frame, presents);
    }
}

/// Draw trailing unwrapping lids, confetti, and dirt motes even after the last
/// present body has finished turning into floor soil.
pub(super) fn render_effects(frame: &mut RenderFrame, presents: &Presents) {
    for lid in &presents.lids {
        render_flying_lid(frame, *lid);
    }
    for c in &presents.confetti {
        render_confetti(frame, *c);
    }
    for m in &presents.dirt_motes {
        render_dirt_mote(frame, *m);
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
    let raw = palette(present.style);
    let dirt_progress = match present.state {
        PresentState::TurningToDirt { delay: 0, tick } => {
            (f32::from(tick) / f32::from(DIRT_TICKS)).clamp(0.0, 1.0)
        }
        _ => 0.0,
    };
    let opened = matches!(
        present.state,
        PresentState::Opening { .. } | PresentState::Opened
    );

    let pal = WrapPalette {
        paper: toward(raw.paper, EARTH, dirt_progress * 0.92),
        shade: toward(raw.shade, EARTH_DARK, dirt_progress * 0.95),
        edge: toward(raw.edge, EARTH_DARK, dirt_progress * 0.95),
        ribbon: toward(raw.ribbon, EARTH, dirt_progress * 0.95),
        ribbon_hi: toward(raw.ribbon_hi, EARTH, dirt_progress * 0.95),
    };

    let hx = present.half.x * (1.0 + 0.14 * dirt_progress);
    let full_hy = present.half.y;
    let hy_top = -full_hy + (2.0 * full_hy) * (1.0 - 0.56 * dirt_progress);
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

    // Main wrapped box body with crisp border.
    frame.push_primitive(
        ARENA_LAYER,
        quad(
            -hx,
            -full_hy,
            hx,
            hy_top,
            pal.paper,
            Some(Stroke::new(pal.edge, 0.12)),
        ),
    );
    // Subtle lower-right shading strip for cozy depth.
    frame.push_primitive(
        ARENA_LAYER,
        quad(hx * 0.55, -full_hy, hx, hy_top, pal.shade, None),
    );
    frame.push_primitive(
        ARENA_LAYER,
        quad(
            -hx,
            -full_hy,
            hx,
            -full_hy + (hy_top + full_hy) * 0.22,
            pal.shade,
            None,
        ),
    );

    let rw = (hx.min(full_hy) * 0.25).clamp(0.18, 0.30);
    let mid_y = (-full_hy + hy_top) * 0.5;
    if !opened {
        // Closed wrapped box: overhang lid + full cross ribbons + two-loop bow.
        let lid_y0 = hy_top - (hy_top + full_hy) * 0.24;
        frame.push_primitive(
            ARENA_LAYER,
            quad(
                -hx * 1.04,
                lid_y0,
                hx * 1.04,
                hy_top + 0.03,
                pal.paper,
                Some(Stroke::new(pal.edge, 0.10)),
            ),
        );
        frame.push_primitive(
            ARENA_LAYER,
            quad(-hx, mid_y - rw, hx, mid_y + rw, pal.ribbon, None),
        );
        frame.push_primitive(
            ARENA_LAYER,
            quad(-rw, -full_hy, rw, hy_top + 0.03, pal.ribbon, None),
        );
        frame.push_primitive(
            ARENA_LAYER,
            quad(
                -rw * 0.38,
                -full_hy,
                rw * 0.38,
                hy_top + 0.03,
                pal.ribbon_hi,
                None,
            ),
        );

        // Two-loop festive bow sitting cleanly on top of the lid (fades as dirt forms).
        if dirt_progress < 0.75 {
            let bow_scale = 1.0 - dirt_progress;
            let bow_y = hy_top + 0.03;
            let loop_w = (hx * 0.42).clamp(0.32, 0.56) * bow_scale;
            let loop_h = (full_hy * 0.40).clamp(0.28, 0.46) * bow_scale;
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
            let knot = rw * 0.72 * bow_scale;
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
        }
    } else {
        // Opened box: lower satin ribbon + dark hollow rim + flared open flaps +
        // warm cream tissue paper peeking out of the open top.
        frame.push_primitive(
            ARENA_LAYER,
            quad(
                -hx,
                mid_y - rw * 0.85,
                hx,
                mid_y + rw * 0.85,
                pal.ribbon,
                None,
            ),
        );
        frame.push_primitive(
            ARENA_LAYER,
            quad(
                -rw * 0.9,
                -full_hy,
                rw * 0.9,
                hy_top - 0.12,
                pal.ribbon,
                None,
            ),
        );

        let open_anim = match present.state {
            PresentState::Opening { tick } => (f32::from(tick) / 14.0).clamp(0.0, 1.0),
            _ => 1.0,
        };
        // Dark hollow opening along the top rim.
        let rim_h = (full_hy * 0.24).clamp(0.18, 0.32);
        frame.push_primitive(
            ARENA_LAYER,
            quad(
                -hx * 0.92,
                hy_top - rim_h,
                hx * 0.92,
                hy_top + 0.02,
                toward(INTERIOR, EARTH_DARK, dirt_progress),
                None,
            ),
        );
        // Fluffy crumpled tissue paper peeking out of the open box.
        let tissue_c = toward(TISSUE, EARTH, dirt_progress * 0.92);
        let tissue_pts = vec![
            to_world(-hx * 0.68, hy_top - rim_h * 0.4),
            to_world(-hx * 0.42, hy_top + rim_h * (1.25 * open_anim)),
            to_world(-hx * 0.08, hy_top + rim_h * (0.65 * open_anim)),
            to_world(hx * 0.26, hy_top + rim_h * (1.40 * open_anim)),
            to_world(hx * 0.64, hy_top - rim_h * 0.35),
        ];
        frame.push_primitive(
            ARENA_LAYER,
            RenderPrimitive::Polygon(RenderPolygon {
                points: tissue_pts,
                fill: Some(Fill::new(tissue_c)),
                stroke: Some(Stroke::new(pal.edge, 0.06)),
            }),
        );
        // Two folded-out top flaps flaring from the left and right edges.
        let flap_len = hx * (0.48 + 0.22 * open_anim);
        let flap_rise = full_hy * (0.34 * open_anim);
        for dir in [-1.0_f32, 1.0_f32] {
            let edge_x = dir * hx;
            let pts = vec![
                to_world(edge_x, hy_top),
                to_world(edge_x + dir * flap_len, hy_top + flap_rise),
                to_world(edge_x + dir * (flap_len * 0.94), hy_top + flap_rise - 0.16),
                to_world(edge_x, hy_top - 0.16),
            ];
            frame.push_primitive(
                ARENA_LAYER,
                RenderPrimitive::Polygon(RenderPolygon {
                    points: pts,
                    fill: Some(Fill::new(pal.shade)),
                    stroke: Some(Stroke::new(pal.edge, 0.08)),
                }),
            );
        }

        // Celebratory rising golden star shimmer right while popping open.
        if !capture && let PresentState::Opening { tick: ot } = present.state {
            let u = (f32::from(ot) / f32::from(OPENING_TICKS)).clamp(0.0, 1.0);
            let fade = (1.0 - u) * (1.0 - u);
            let star_c = to_world(0.0, hy_top + 0.6 + u * 2.2);
            let star_r = (0.55 + 0.25 * (1.0 - u)) * fade.max(0.2);
            let gold = RenderColor {
                a: (0.95 * fade).clamp(0.0, 1.0),
                ..RenderColor::rgb(1.0, 0.94, 0.50)
            };
            for (dx, dy) in [
                (star_r, 0.0),
                (0.0, star_r),
                (star_r * 0.65, star_r * 0.65),
                (star_r * 0.65, -star_r * 0.65),
            ] {
                frame.push_primitive(
                    SHOT_LAYER,
                    RenderPrimitive::Line(RenderLine::new(
                        RenderPoint::new(star_c.x - dx, star_c.y - dy),
                        RenderPoint::new(star_c.x + dx, star_c.y + dy),
                        Stroke::new(gold, 0.14),
                    )),
                );
            }
        }
    }

    // Gentle golden arrival shimmer right after Santa sets the gift down.
    if !capture && present.sparkle_ticks > 0 && !opened && dirt_progress == 0.0 {
        let fade = (f32::from(present.sparkle_ticks) / 90.0).clamp(0.0, 1.0);
        let pulse = 0.65 + 0.35 * libm::sinf(tick as f32 * 0.32 + present.slot as f32 * 1.7);
        let star_r = (0.38 + 0.22 * pulse) * fade;
        let star_c = to_world(hx * 0.55, hy_top + 0.55);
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

fn render_flying_lid(frame: &mut RenderFrame, lid: FlyingLid) {
    let fade = (1.0 - (f32::from(lid.age) / f32::from(lid.life)).powi(2)).clamp(0.0, 1.0);
    if fade <= 0.02 {
        return;
    }
    let pal = palette(lid.style);
    let cos = libm::cosf(lid.angle);
    let sin = libm::sinf(lid.angle);
    let to_world = |lx: f32, ly: f32| {
        RenderPoint::new(
            lid.pos.x + lx * cos - ly * sin,
            lid.pos.y + lx * sin + ly * cos,
        )
    };
    let with_a = |mut c: RenderColor| {
        c.a = fade;
        c
    };
    let hx = lid.half_x;
    let hy = lid.half_y;
    frame.push_primitive(
        SHOT_LAYER,
        RenderPrimitive::Polygon(RenderPolygon {
            points: vec![
                to_world(-hx, -hy),
                to_world(hx, -hy),
                to_world(hx, hy),
                to_world(-hx, hy),
            ],
            fill: Some(Fill::new(with_a(pal.paper))),
            stroke: Some(Stroke::new(with_a(pal.edge), 0.09)),
        }),
    );
    let rw = (hx * 0.20).clamp(0.16, 0.26);
    frame.push_primitive(
        SHOT_LAYER,
        RenderPrimitive::Polygon(RenderPolygon::filled(
            vec![
                to_world(-rw, -hy),
                to_world(rw, -hy),
                to_world(rw, hy),
                to_world(-rw, hy),
            ],
            with_a(pal.ribbon),
        )),
    );
    // Bow loops still attached to the spinning lid!
    let loop_w = (hx * 0.38).clamp(0.28, 0.50);
    let loop_h = (hy * 1.45).clamp(0.24, 0.42);
    for dir in [-1.0_f32, 1.0_f32] {
        frame.push_primitive(
            SHOT_LAYER,
            RenderPrimitive::Polygon(RenderPolygon::filled(
                vec![
                    to_world(0.0, hy),
                    to_world(dir * loop_w * 0.72, hy + loop_h),
                    to_world(dir * loop_w, hy + loop_h * 0.45),
                    to_world(dir * loop_w * 0.55, hy),
                ],
                with_a(pal.ribbon_hi),
            )),
        );
    }
}

fn render_confetti(frame: &mut RenderFrame, c: Confetti) {
    let fade = (1.0 - f32::from(c.age) / f32::from(c.life)).clamp(0.0, 1.0);
    if fade <= 0.02 {
        return;
    }
    let mut color = CONFETTI_COLORS[c.color_idx as usize % CONFETTI_COLORS.len()];
    color.a = fade;
    let cos = libm::cosf(c.angle);
    let sin = libm::sinf(c.angle);
    let hx = c.size;
    let hy = c.size * 0.62;
    let to_world = |lx: f32, ly: f32| {
        RenderPoint::new(c.pos.x + lx * cos - ly * sin, c.pos.y + lx * sin + ly * cos)
    };
    frame.push_primitive(
        SHOT_LAYER,
        RenderPrimitive::Polygon(RenderPolygon::filled(
            vec![
                to_world(-hx, -hy),
                to_world(hx, -hy),
                to_world(hx, hy),
                to_world(-hx, hy),
            ],
            color,
        )),
    );
}

fn render_dirt_mote(frame: &mut RenderFrame, m: DirtMote) {
    let fade = (1.0 - f32::from(m.age) / f32::from(m.life)).clamp(0.0, 1.0);
    if fade <= 0.02 {
        return;
    }
    let color = RenderColor { a: fade, ..EARTH };
    frame.push_primitive(
        SHOT_LAYER,
        RenderPrimitive::Circle(RenderCircle::filled(
            RenderPoint::new(m.pos.x, m.pos.y),
            m.size,
            color,
        )),
    );
}
