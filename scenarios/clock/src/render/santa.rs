//! Santa Duck visit rendering: warm arrival sparkle bursts, Santa's velvet
//! gift sack slung across his back, the Clock duck in his festive red scarf,
//! and a pixel-art red-and-white Santa hat perched on his crown.

use engine_common::{Fill, RenderLine, Stroke};

use super::*;
use crate::events::santa::{DUCK_RADIUS, SantaVisit, SparkleBurst};

const SACK_BASE: RenderColor = RenderColor::rgb(0.68, 0.11, 0.14);
const SACK_SHADE: RenderColor = RenderColor::rgb(0.46, 0.07, 0.10);
const SACK_HI: RenderColor = RenderColor::rgb(0.84, 0.20, 0.21);
const SACK_TIE: RenderColor = RenderColor::rgb(0.96, 0.80, 0.26);

pub(super) fn render(frame: &mut RenderFrame, visit: &SantaVisit) {
    // 1. Subtle golden twinkle bursts around placed gifts & hops.
    for burst in &visit.sparkles {
        render_sparkle_burst(frame, *burst);
    }

    if !visit.duck.present {
        return;
    }

    // 2. Plump velvet gift sack slung behind Santa Duck's back (drawn just
    //    behind the duck silhouette so it tucks naturally behind the neck).
    if visit.carrying_sack {
        render_sack(frame, visit);
    }

    // 3. Real Clock Duck silhouette wearing festive red scarf + Santa hat!
    let pose = super::duck::Pose {
        position: visit.duck.position,
        radius: DUCK_RADIUS,
        facing: visit.duck.facing,
        stride: visit.duck.stride,
        hanging: false,
        lean: visit.duck.lean,
        hop: visit.duck.hop,
        scarf: Some(super::duck::CHRISTMAS_SCARF),
    };
    super::duck::silhouette_on_layer(frame, &pose, CREATURE_LAYER, &|p| p);
    super::duck::render_santa_hat(frame, &pose, CREATURE_LAYER, &|p| p);
}

fn render_sack(frame: &mut RenderFrame, visit: &SantaVisit) {
    let f = visit.duck.facing;
    let r = DUCK_RADIUS;
    let rise = visit.duck.hop * r * super::duck::PIXEL;
    let fullness = visit.sack_fullness.clamp(0.30, 1.0);
    let bob = if visit.duck.stride > 0.0 { 0.14 } else { 0.0 };

    // Anchor the bulging velvet gift sack clearly behind and above Santa Duck's back.
    let center = Vec2::new(
        visit.duck.position.x - f * (r * (1.28 + 0.42 * fullness)),
        visit.duck.position.y + r * (0.62 + 0.34 * fullness) + rise + bob
            - visit.duck.lean * r * 0.20,
    );
    let rx = r * (0.68 + 0.72 * fullness);
    let ry = r * (0.62 + 0.66 * fullness);
    let tilt = f * (0.28 + 0.18 * visit.duck.lean);
    let cos = libm::cosf(tilt);
    let sin = libm::sinf(tilt);
    let pt = |lx: f32, ly: f32| {
        RenderPoint::new(
            center.x + lx * cos - ly * sin,
            center.y + lx * sin + ly * cos,
        )
    };

    // Rounded velvet pouch polygon.
    let pouch: Vec<_> = (0..12)
        .map(|k| {
            let a = k as f32 * std::f32::consts::TAU / 12.0;
            let squash = if libm::sinf(a) < 0.0 { 1.08 } else { 0.88 };
            pt(libm::cosf(a) * rx * squash, libm::sinf(a) * ry)
        })
        .collect();
    frame.push_primitive(
        CREATURE_LAYER,
        RenderPrimitive::Polygon(RenderPolygon {
            points: pouch,
            fill: Some(Fill::new(SACK_BASE)),
            stroke: Some(Stroke::new(SACK_SHADE, 0.12)),
        }),
    );

    // Highlight fold on upper sack surface.
    let highlight = vec![
        pt(-rx * 0.35, ry * 0.15),
        pt(rx * 0.12, ry * 0.62),
        pt(rx * 0.42, ry * 0.36),
        pt(rx * 0.02, -ry * 0.08),
    ];
    frame.push_primitive(
        CREATURE_LAYER,
        RenderPrimitive::Polygon(RenderPolygon::filled(highlight, SACK_HI)),
    );

    // Gathered sack neck and golden drawstring cord near Santa's shoulder.
    let neck_x = f * rx * 0.58;
    let neck_y = ry * 0.52;
    let cuff = vec![
        pt(neck_x - 0.15, neck_y - 0.16),
        pt(neck_x + f * 0.42, neck_y + 0.16),
        pt(neck_x + f * 0.24, neck_y + 0.42),
        pt(neck_x - 0.22, neck_y + 0.14),
    ];
    frame.push_primitive(
        CREATURE_LAYER,
        RenderPrimitive::Polygon(RenderPolygon::filled(cuff, SACK_BASE)),
    );
    frame.push_primitive(
        CREATURE_LAYER,
        RenderPrimitive::Line(RenderLine::new(
            pt(neck_x - 0.16, neck_y - 0.08),
            pt(neck_x + f * 0.12, neck_y + 0.24),
            Stroke::new(SACK_TIE, 0.16),
        )),
    );
}

fn render_sparkle_burst(frame: &mut RenderFrame, burst: SparkleBurst) {
    let t = f32::from(burst.age) / f32::from(SparkleBurst::LIFETIME);
    if !(0.0..1.0).contains(&t) {
        return;
    }
    let alpha = (1.0 - t) * (1.0 - t * 0.35);
    let stars = 7usize;
    for i in 0..stars {
        let h = burst
            .seed
            .wrapping_mul(2654435761)
            .wrapping_add(i as u32 * 40503);
        let frac_a = (h & 0xFFFF) as f32 / 65535.0;
        let frac_r = ((h >> 16) & 0xFFFF) as f32 / 65535.0;
        let angle = (i as f32 / stars as f32) * std::f32::consts::TAU + frac_a * 0.65;
        let speed = 1.6 + frac_r * 2.6;
        let drift_y = 1.2 * t - 0.7 * t * t;
        let cx = burst.origin.x + libm::cosf(angle) * speed * t;
        let cy = burst.origin.y + libm::sinf(angle) * speed * t * 0.8 + drift_y;
        let size = (0.34 + 0.18 * (1.0 - t)) * (0.7 + 0.3 * libm::sinf(t * 14.0 + i as f32));
        let color = if i % 3 == 0 {
            RenderColor {
                a: (alpha * 0.92).clamp(0.0, 1.0),
                ..RenderColor::rgb(1.0, 0.96, 0.72)
            }
        } else if i % 3 == 1 {
            RenderColor {
                a: (alpha * 0.85).clamp(0.0, 1.0),
                ..RenderColor::rgb(1.0, 0.82, 0.30)
            }
        } else {
            RenderColor {
                a: (alpha * 0.78).clamp(0.0, 1.0),
                ..RenderColor::rgb(0.98, 0.42, 0.40)
            }
        };
        frame.push_primitive(
            GLOW_LAYER,
            RenderPrimitive::Line(RenderLine::new(
                RenderPoint::new(cx - size, cy),
                RenderPoint::new(cx + size, cy),
                Stroke::new(color, 0.13),
            )),
        );
        frame.push_primitive(
            GLOW_LAYER,
            RenderPrimitive::Line(RenderLine::new(
                RenderPoint::new(cx, cy - size),
                RenderPoint::new(cx, cy + size),
                Stroke::new(color, 0.13),
            )),
        );
    }
}
