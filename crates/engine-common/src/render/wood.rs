//! Draw the same loose stick, branch or beam in the Lab and on a planet.
use super::*;

/// Half extents include the ends of a rounded stick. The long axis is local X.
pub fn draw_loose_wood(
    frame: &mut RenderFrame,
    center: RenderPoint,
    angle: f32,
    half: RenderPoint,
    rounded: bool,
    outline: Stroke,
) {
    let (sin, cos) = libm::sincosf(angle);
    let at = |x: f32, y: f32| {
        let (x, y) = (x * half.x, y * half.y);
        RenderPoint::new(
            center.x + (x * cos - y * sin),
            center.y + (x * sin + y * cos),
        )
    };
    let points = if rounded {
        // Two semicircles around the same endpoints as the capsule.
        [1.0, -1.0]
            .into_iter()
            .flat_map(|side| {
                (0..=6).map(move |i| {
                    let angle = (i as f32 - 3.0) * std::f32::consts::PI / 6.0;
                    let x = 1.0 + (libm::cosf(angle) - 1.0) * half.y / half.x;
                    at(x * side, libm::sinf(angle) * side)
                })
            })
            .collect()
    } else {
        [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)]
            .map(|(x, y)| at(x, y))
            .to_vec()
    };
    frame.push_primitive(
        -4,
        RenderPrimitive::Polygon(RenderPolygon {
            points,
            fill: Some(Fill::new(RenderColor::rgb(0.55, 0.29, 0.16))),
            stroke: Some(outline),
        }),
    );
    let grain = RenderColor::rgb(0.91, 0.60, 0.32);
    for (x, y, end) in [(-0.9, 0.42, 0.20), (-0.25, -0.36, 0.85)] {
        frame.push_primitive(
            -3,
            RenderPrimitive::Line(RenderLine::new(
                at(x, y),
                at(end, y),
                Stroke::new(grain, 1.3),
            )),
        );
    }
    frame.push_primitive(
        -3,
        RenderPrimitive::Circle(RenderCircle::filled(at(0.46, 0.32), half.y * 0.22, grain)),
    );
}
