use super::Tissue;
use crate::Vec2;
use engine_common::{RenderColor, RenderFrame, RenderPoint, RenderPolygon, RenderPrimitive};

/// Draw a low cushion at its surface contact. The outward vector spans
/// one cell in the host's view. At a corner, fold both halves down the faces.
pub fn cushion(
    frame: &mut RenderFrame,
    layer: i32,
    t: &Tissue,
    foot: Vec2,
    up: Vec2,
    corner: bool,
) {
    let right = Vec2::new(up.y, -up.x);
    let point = |x: f32, y: f32| {
        let y = if corner { y - x.abs() } else { y };
        let p = foot + right * x + up * y;
        RenderPoint::new(p.x, p.y)
    };
    let vigor = f32::from(t.health) / 100.;
    let tint = |r, g, b| {
        let (r, g, b) = if t.shade_ticks > 0 {
            (r * 0.52, g * 0.65, b * 0.9 + 0.08)
        } else {
            (r, g, b)
        };
        RenderColor::rgb(
            r * vigor + 0.46 * (1. - vigor),
            g * vigor + 0.30 * (1. - vigor),
            b * vigor + 0.16 * (1. - vigor),
        )
    };
    let mut polygon = |points, fill| {
        frame.push_primitive(
            layer,
            RenderPrimitive::Polygon(RenderPolygon::filled(points, fill)),
        )
    };
    let base = tint(0.035, 0.32, 0.24);
    let leaf = tint(0.10, 0.66, 0.40);
    let tip = tint(0.61, 0.89, 0.33);
    polygon(
        vec![
            point(-0.51, -0.02),
            point(-0.47, 0.12),
            point(0., 0.13),
            point(0.45, 0.13),
            point(0.51, -0.02),
            point(0., -0.02),
        ],
        base,
    );
    for i in 0..4 {
        let x = -0.375 + i as f32 * 0.25;
        let height = (0.19 + ((t.id * 13 + i * 7) % 5) as f32 * 0.026) * (0.65 + 0.35 * vigor);
        for (dy, color) in [(0., base), (0.045, leaf)] {
            let y = height + dy;
            polygon(
                vec![
                    point(x - 0.16, 0.02 + dy),
                    point(x - 0.145, y * 0.66),
                    point(x - 0.08, y * 0.93),
                    point(x + 0.025, y),
                    point(x + 0.12, y * 0.77),
                    point(x + 0.155, 0.05 + dy),
                ],
                color,
            );
        }
        polygon(
            vec![
                point(x - 0.126, height * 0.8 + 0.04),
                point(x - 0.08, height * 0.94 + 0.045),
                point(x + 0.025, height + 0.045),
                point(x + 0.075, height * 0.89 + 0.045),
                point(x - 0.05, height * 0.86 + 0.045),
            ],
            tip,
        );
    }
}
