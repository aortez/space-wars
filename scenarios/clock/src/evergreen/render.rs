//! Both adapters draw these polygons in world meters. In particular the
//! trunk never snaps upright when its root ball tips.
use super::*;
use engine_common::{
    RenderColor as Color, RenderFrame, RenderPoint, RenderPolygon, RenderPrimitive,
};

fn draw(frame: &mut RenderFrame, points: &[Vec2], color: Color) {
    frame.push_primitive(
        crate::render::INACTIVE_CELL_LAYER,
        RenderPrimitive::Polygon(RenderPolygon::filled(
            points.iter().map(|v| RenderPoint::new(v.x, v.y)).collect(),
            color,
        )),
    );
}
fn block(frame: &mut RenderFrame, pose: Frame, half: Vec2, color: Color) {
    let other = Vec2::new(half.x, -half.y);
    draw(
        frame,
        &[-half, other, half, -other].map(|p| pose.point(p)),
        color,
    )
}
impl Evergreen {
    pub(crate) fn draw(&self, world: &PhysicsWorld, frame: &mut RenderFrame) {
        let ball = Frame::of(world, BALL);
        block(frame, ball, HALF, Color::rgb(0.35, 0.21, 0.13));
        let roots = Frame::of(world, PLATE);
        for &(a, b) in &self.root_links {
            let normal = Vec2::new(b.y - a.y, a.x - b.x).normalized();
            draw(
                frame,
                &[
                    a - normal * 0.14,
                    a + normal * 0.14,
                    b + normal * 0.08,
                    b - normal * 0.08,
                ]
                .map(|p| roots.point(p)),
                Color::rgb(0.59, 0.39, 0.21),
            );
        }
        for t in &self.roots {
            let p = roots.point(cell(t.cell));
            let width = 0.09 * f32::from(t.size).sqrt();
            block(
                frame,
                Frame {
                    at: p,
                    angle: roots.angle + 0.5,
                },
                Vec2::new(width, 0.14),
                if self.anchors.contains_key(&t.id) {
                    Color::rgb(0.58, 0.37, 0.18)
                } else {
                    Color::rgb(0.23, 0.14, 0.1)
                },
            );
        }
        for b in self.wood.values() {
            let color = if b.alive {
                Color::rgb(0.56, 0.34, 0.17)
            } else {
                Color::rgb(0.41, 0.39, 0.35)
            };
            block(
                frame,
                Frame::of(world, b.body),
                Vec2::new(b.shape.width, b.shape.length) * 0.5,
                color,
            );
        }
        for b in self.wood.values() {
            let pose = b.frame(world);
            for t in &b.foliage {
                let color = if !b.alive || t.health == 0 {
                    Color::rgb(0.44, 0.38, 0.28)
                } else if t.role == Role::Cone {
                    Color::rgb(0.84, 0.48, 0.18)
                } else {
                    Color::rgb(0.09, 0.43 + 0.09 * f32::from(t.size), 0.33)
                };
                draw(frame, &spray(b, pose, t), color);
            }
        }
    }
}

/// A cone or a fan of needles on the end of its carrying segment. Point
/// one is the light receiver at the outer tip.
pub(super) fn spray(b: &Branch, pose: Frame, t: &Tissue) -> Vec<Vec2> {
    let center = cell(t.cell);
    let end = b.shape.rest.0 + (Vec2::Y * b.shape.length * 0.5).rotate_radians(b.shape.rest.1);
    let along = (center - end).normalized();
    let across = Vec2::new(along.y, -along.x);
    let (base, span, reach) = if t.role == Role::Cone {
        (center - along * 0.4, 0.27, 0.36)
    } else {
        (end, 0.52, 0.15 * f32::from(t.size))
    };
    [
        center + across * span,
        center + along * reach,
        center - across * span,
        base,
    ]
    .map(|p| pose.point(p))
    .to_vec()
}
