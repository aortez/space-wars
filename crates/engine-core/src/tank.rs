//! The sprung tank as seen in Scorched Earth, Clock and Spacewars.
//! Use the actual hull, wheel poses and barrel endpoints. A wheel can
//! travel on its spring and the turret can pan while the hull reverses.

use crate::Vec2;
use engine_common::{
    RenderCircle, RenderColor, RenderFrame, RenderPoint, RenderPolygon, RenderPrimitive,
};
use std::f32::consts::TAU;

pub const TURRET_RADIUS: f32 = 0.65;
pub const BARREL_WIDTH: f32 = 0.45;
pub const TIRE: RenderColor = RenderColor::rgb(0.08, 0.11, 0.12);

/// Silhouette in fractions of the hull's half width and half height.
/// Start at the bottom left and go counterclockwise.
pub const HULL_OUTLINE: [Vec2; 6] = [
    Vec2::new(-0.79, -1.0),
    Vec2::new(0.79, -1.0),
    Vec2::new(1.0, -0.05),
    Vec2::new(0.76, 1.0),
    Vec2::new(-0.76, 1.0),
    Vec2::new(-1.0, -0.05),
];

/// A host can clip these two shapes to the part of the room the tank occupies.
pub trait Canvas {
    fn polygon(&mut self, vertices: &[Vec2], color: RenderColor);
    fn disc(&mut self, center: Vec2, radius: f32, color: RenderColor);
}

struct Layer<'a>(&'a mut RenderFrame, i32);

fn point(p: Vec2) -> RenderPoint {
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

/// Positions in the host's world, angles in radians.
pub struct Drawing {
    pub center: Vec2,
    pub angle: f32,
    pub half_extents: Vec2,
    pub wheels: [(Vec2, f32); 2],
    pub wheel_radius: f32,
    pub barrel: [Vec2; 2],
    pub color: RenderColor,
    /// The frame under the plate. Intact at 1, buckled at 0.
    pub frame_integrity: f32,
}

impl Drawing {
    pub fn draw(&self, frame: &mut RenderFrame, layer: i32) {
        let mut canvas = Layer(frame, layer);
        self.hull(&mut canvas);
        self.gear(&mut canvas);
    }

    /// Clock paints patches of recovered earth on the hull before fitting the gear.
    pub fn hull(&self, canvas: &mut impl Canvas) {
        let local = |p: Vec2| {
            self.center
                + p.component_mul(self.half_extents)
                    .rotate_radians(self.angle)
        };
        let hull = HULL_OUTLINE.map(local);
        canvas.polygon(&hull, self.color);
        canvas.polygon(&[hull[0], hull[1], hull[2], hull[5]], self.shade());
        canvas.polygon(
            &[
                local(Vec2::new(-0.82, 0.72)),
                local(Vec2::new(0.82, 0.72)),
                hull[3],
                hull[4],
            ],
            self.highlight(),
        );
        // A crease runs down each side of the turret mount as the
        // members yield. Keep the undamaged silhouette unchanged.
        let depth = (1.0 - self.frame_integrity).clamp(0.0, 1.0);
        if depth > 0.0 {
            let seam = RenderColor {
                a: self.color.a,
                ..TIRE
            };
            for side in [-1.0, 1.0] {
                let top = local(Vec2::new(0.5 * side, 1.0));
                let bottom = local(Vec2::new(0.25 * side, -1.0));
                strip(
                    canvas,
                    top,
                    top + (bottom - top) * depth,
                    0.2 * self.half_extents.y,
                    seam,
                );
            }
        }
    }

    /// Full running gear and hull, before a turret is fitted.
    pub fn draw_chassis(&self, frame: &mut RenderFrame, layer: i32) {
        let mut canvas = Layer(frame, layer);
        self.hull(&mut canvas);
        self.wheels(&mut canvas);
    }

    fn wheels(&self, canvas: &mut impl Canvas) {
        let tire = RenderColor {
            a: self.color.a,
            ..TIRE
        };
        let along = Vec2::X.rotate_radians(self.angle);
        for (center, angle) in self.wheels {
            if self.frame_integrity > 0.0 {
                let mount = self.center + along * (center - self.center).dot(along);
                strip(
                    canvas,
                    mount,
                    center,
                    self.wheel_radius * 0.36,
                    self.shade(),
                );
            }
            wheel(canvas, center, angle, self.wheel_radius, tire, self.color);
        }
    }

    pub fn gear(&self, canvas: &mut impl Canvas) {
        self.wheels(canvas);
        if self.frame_integrity == 0.0 {
            return;
        }
        let [pivot, muzzle] = self.barrel;
        let direction = (muzzle - pivot).normalized();
        strip(canvas, pivot, muzzle, BARREL_WIDTH * 0.68, self.color);
        strip(
            canvas,
            muzzle - direction * 0.44,
            muzzle,
            BARREL_WIDTH,
            self.highlight(),
        );
        canvas.disc(pivot, TURRET_RADIUS, self.color);
        canvas.disc(pivot, TURRET_RADIUS * 0.54, self.shade());
        canvas.disc(pivot, TURRET_RADIUS * 0.26, self.highlight());
    }

    fn shade(&self) -> RenderColor {
        let c = self.color;
        RenderColor::rgba(0.53 * c.r, 0.53 * c.g, 0.53 * c.b, c.a)
    }

    fn highlight(&self) -> RenderColor {
        let c = self.color;
        RenderColor::rgba(0.44 + 0.56 * c.r, 0.44 + 0.56 * c.g, 0.44 + 0.56 * c.b, c.a)
    }
}

/// Clock's wrecks keep the same wheels as they cool.
pub fn wheel(
    canvas: &mut impl Canvas,
    center: Vec2,
    angle: f32,
    radius: f32,
    tire: RenderColor,
    color: RenderColor,
) {
    canvas.disc(center, radius, color);
    canvas.disc(center, radius * 0.85, tire);
    for spoke in 0..3 {
        let end = center + Vec2::from_radians(angle + spoke as f32 * TAU / 3.0) * (0.8 * radius);
        strip(canvas, center, end, radius * 0.2, color);
    }
    canvas.disc(center, radius * 0.3, color);
}

fn strip(canvas: &mut impl Canvas, a: Vec2, b: Vec2, width: f32, color: RenderColor) {
    let direction = (b - a).normalized();
    let side = Vec2::new(-direction.y, direction.x) * (0.5 * width);
    canvas.polygon(&[a - side, b - side, b + side, a + side], color);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tipped_hull_keeps_the_wheel_positions_and_independent_aim() {
        let tank = Drawing {
            center: Vec2::new(5.0, 7.0),
            angle: std::f32::consts::PI,
            half_extents: Vec2::new(1.6, 0.45),
            wheels: [(Vec2::new(6.2, 7.5), 0.9), (Vec2::new(3.8, 7.8), -1.2)],
            wheel_radius: 0.65,
            barrel: [Vec2::new(5.0, 6.15), Vec2::new(2.2, 6.15)],
            color: RenderColor::rgba(0.2, 0.8, 0.7, 0.4),
            frame_integrity: 0.5,
        };
        let mut frame = RenderFrame::default();
        tank.draw(&mut frame, 2);
        let mut centers = Vec::new();
        let mut muzzle = false;
        for primitive in &frame.layers[0].primitives {
            let fill = match primitive {
                RenderPrimitive::Polygon(polygon) => {
                    let points = &polygon.points;
                    for (a, b) in points.iter().zip(points.iter().cycle().skip(1)) {
                        let mid = Vec2::new(a.x + b.x, a.y + b.y) * 0.5;
                        muzzle |= mid.distance_to(tank.barrel[1]) < 1e-5;
                    }
                    polygon.fill
                }
                RenderPrimitive::Circle(disc) => {
                    if disc.fill.unwrap().color == tank.color {
                        centers.push(disc.center);
                    }
                    disc.fill
                }
                _ => panic!("unexpected tank primitive"),
            };
            // Every detail fades with the tank when Clock beams it out.
            assert_eq!(fill.unwrap().color.a, tank.color.a);
        }
        for (center, _) in tank.wheels {
            assert!(centers.contains(&point(center)));
        }
        assert!(centers.contains(&point(tank.barrel[0])));
        assert!(muzzle);
    }
}
