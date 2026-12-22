//! Sparkling in flight, soft-edged and blue in the shade once piled.
//! Every mark travels with its own parcel, including on a falling branch.
use super::*;
use crate::events::snow::{HALF, Snow, Support};

pub(super) fn render(frame: &mut RenderFrame, snow: &Snow, layout: Layout) {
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
    meltdown::render_water(frame, &snow.water, layout.room_unit(), SHOT_LAYER, 1.0);
}
