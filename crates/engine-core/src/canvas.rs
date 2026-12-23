//! World-space shapes shared by the plain and clipped views of a vehicle.
use crate::Vec2;
use engine_common::{
    RenderCircle, RenderColor, RenderFrame, RenderPoint, RenderPolygon, RenderPrimitive,
};

/// A host can clip these two shapes to the part of the room a vehicle occupies.
pub trait Canvas {
    fn polygon(&mut self, vertices: &[Vec2], color: RenderColor);
    fn disc(&mut self, center: Vec2, radius: f32, color: RenderColor);
}

pub struct Layer<'a>(pub &'a mut RenderFrame, pub i32);

pub(crate) fn point(p: Vec2) -> RenderPoint {
    RenderPoint::new(p.x, p.y)
}

impl Canvas for Layer<'_> {
    fn polygon(&mut self, vertices: &[Vec2], color: RenderColor) {
        let points = vertices.iter().copied().map(point).collect();
        self.0.push_primitive(
            self.1,
            RenderPrimitive::Polygon(RenderPolygon::filled(points, color)),
        );
    }

    fn disc(&mut self, center: Vec2, radius: f32, color: RenderColor) {
        self.0.push_primitive(
            self.1,
            RenderPrimitive::Circle(RenderCircle::filled(point(center), radius, color)),
        );
    }
}

pub(crate) fn strip(canvas: &mut impl Canvas, a: Vec2, b: Vec2, width: f32, color: RenderColor) {
    let direction = (b - a).normalized();
    let side = Vec2::new(-direction.y, direction.x) * (0.5 * width);
    canvas.polygon(&[a - side, b - side, b + side, a + side], color);
}
