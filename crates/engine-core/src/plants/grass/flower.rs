//! Shared grass artwork in the host's local blade frame. The stem and husks
//! are part of the shoot, never extra tissues or collision objects.
use super::seeds::{LAST_SHED, RIPE, SPENT};
use super::*;
use crate::Vec2;
use engine_common::{RenderColor, RenderFrame, RenderPoint, RenderPolygon, RenderPrimitive};

pub(super) const HEIGHT: f32 = 1.36;

#[derive(Clone, Copy)]
pub struct Flower {
    age: f32,
    wilt: f32,
}

impl Seeds {
    pub fn flower(&self, t: &Tissue, tick: u64, fraction: f32) -> Option<Flower> {
        let head = self.head.as_ref()?;
        if head.shoot != t.id || t.health == 0 || t.support.is_none() || t.size < 2 {
            return None;
        }
        let age = tick.saturating_sub(head.started) as f32 + fraction;
        let wilt = ((age - LAST_SHED as f32) / (SPENT - LAST_SHED) as f32).clamp(0., 1.);
        Some(Flower { age, wilt })
    }
}

impl Flower {
    pub fn blade(&self, green: RenderColor) -> RenderColor {
        blend(green, RenderColor::rgb(0.56, 0.33, 0.13), self.wilt)
    }

    /// `tip` is the end of the blade, `up` is one local cell, and `sway` is
    /// the lateral deflection of the stem in cells.
    pub fn draw(&self, frame: &mut RenderFrame, layer: i32, tip: Vec2, up: Vec2, sway: f32) {
        let growth = (self.age / RIPE as f32).min(1.);
        if growth == 0. {
            return;
        }
        let gold = RenderColor::rgb(1., 0.78, 0.15);
        let straw = RenderColor::rgb(0.67, 0.42, 0.13);
        let green = RenderColor::rgb(0.49, 0.79, 0.19);
        let ripe = (growth * 2. - 1.).max(0.);
        let grain = blend(blend(green, gold, ripe), straw, self.wilt);
        let stem = self.blade(blend(green, straw, ripe * 0.65));
        let right = Vec2::new(up.y, -up.x);
        let bend = self.wilt * self.wilt;
        let at = |x: f32, y: f32| {
            let p = tip
                + up * ((y - bend * y * y * 0.92) * growth)
                + right * ((x + (sway + bend * 0.55) * y * y) * growth);
            RenderPoint::new(p.x, p.y)
        };
        let mut fill = |points, color| {
            frame.push_primitive(
                layer,
                RenderPrimitive::Polygon(RenderPolygon::filled(points, color)),
            );
        };
        // A tapered stalk and overlapping pairs of pointed husks. The upper
        // grains empty first and the husks fold back against the stalk.
        for i in 0..4 {
            let y = i as f32 * 0.32 - 0.05;
            fill(
                vec![
                    at(-0.034, y),
                    at(0.034, y),
                    at(0.028, y + 0.33),
                    at(-0.028, y + 0.33),
                ],
                stem,
            );
        }
        for i in 0..7 {
            let side = if i % 2 == 0 { -1. } else { 1. };
            let y = 0.49 + i as f32 * 0.112;
            let shed = if i >= 4 { RIPE } else { LAST_SHED };
            let empty = ((self.age - shed as f32) * 0.9).clamp(0., 1.);
            let x = side * (0.18 - 0.11 * empty);
            let color = blend(grain, stem, empty * 0.85);
            fill(
                vec![
                    at(0., y),
                    at(x * 0.96, y + 0.11),
                    at(x * 1.15, y + 0.28),
                    at(x * 0.23, y + 0.2),
                ],
                color,
            );
            fill(
                vec![
                    at(x * 0.76, y + 0.18),
                    at(x * 1.15, y + 0.25),
                    at(x * 1.47, y + 0.41),
                ],
                blend(
                    color,
                    RenderColor::rgb(1., 0.93, 0.62),
                    0.4 * (1. - self.wilt),
                ),
            );
        }
    }
}

fn blend(a: RenderColor, b: RenderColor, t: f32) -> RenderColor {
    RenderColor::rgb(
        a.r + (b.r - a.r) * t,
        a.g + (b.g - a.g) * t,
        a.b + (b.b - a.b) * t,
    )
}
