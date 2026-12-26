//! Show surface shoots in play and the full cross-section in the fixture.
use super::*;
use engine_common::RenderLine;

impl Bed {
    pub(in crate::surface_sortie) fn draw(&self, frame: &mut RenderFrame, cross_section: bool) {
        #[cfg(feature = "plant-qualification")]
        let _draw = qualification::DRAW.start();
        let o = self.plants.observe();
        let layer = PLANET_LAYER + 1;
        let fiber = RenderColor::rgb(0.94, 0.73, 0.39);
        let mut strand = |a, b, width| {
            frame.push_primitive(
                layer,
                RenderPrimitive::Line(RenderLine::new(
                    render_point(a),
                    render_point(b),
                    Stroke::new(fiber, width),
                )),
            );
        };
        // Draw the paid links up to the surface, never up the blade itself.
        let joint = |t: &Tissue| {
            let Pose {
                position: p, up, ..
            } = self.poses[&t.id];
            if t.role == Role::Shoot {
                p - up * 0.5
            } else {
                p
            }
        };
        if cross_section {
            let by_id: BTreeMap<_, _> = o.tissues.iter().map(|t| (t.id, t)).collect();
            for (a, b) in o.connections {
                strand(joint(by_id[&a]), joint(by_id[&b]), 2.0);
            }
            for t in &o.tissues {
                let up = self.poses[&t.id].up;
                let right = Vec2::new(up.y, -up.x);
                if t.role == Role::Root {
                    let p = joint(t);
                    for side in [-1., 1.] {
                        let fork = p + right * (side * 0.21) - up * 0.18;
                        strand(p, fork, 1.5);
                        strand(fork, fork + right * (side * 0.09) - up * 0.2, 1.);
                    }
                }
            }
        }
        for t in &o.tissues {
            if !cross_section && t.role != Role::Shoot {
                continue;
            }
            let up = self.poses[&t.id].up;
            let right = Vec2::new(up.y, -up.x);
            let p = joint(t);
            if t.role != Role::Shoot {
                frame.push_primitive(
                    layer,
                    RenderPrimitive::Circle(RenderCircle::filled(
                        render_point(p),
                        if t.role == Role::Root { 0.074 } else { 0.042 },
                        fiber,
                    )),
                );
                continue;
            }
            // Show paid development as length and a stable lean per shoot.
            let vigor = f32::from(t.health) * 0.01;
            let h = damage::shoot_height(t);
            let lean = (t.id % 7) as f32 * 0.025 - 0.075;
            for (offset, length, color) in [
                (-0.38, 0.61, RenderColor::rgb(0.15, 0.59, 0.30)),
                (0.38, 0.71, RenderColor::rgb(0.40, 0.78, 0.22)),
                (-0.13, 1., RenderColor::rgb(0.68, 0.91, 0.27)),
                (0.14, 0.81, RenderColor::rgb(0.27, 0.71, 0.29)),
            ] {
                let point = |x, y| render_point(p + right * x + up * y);
                let x = offset + lean;
                let y = length * h;
                // Show the last physiological sample, independent of camera
                // and renderer. A shaded blade is still alive.
                let color = if t.shade_ticks > 0 {
                    RenderColor::rgb(0.25 * color.r, 0.55 * color.g, 0.75 * color.b + 0.18)
                } else {
                    color
                };
                let fill = RenderColor::rgb(
                    color.r * vigor + 0.69 * (1. - vigor),
                    color.g * vigor + 0.41 * (1. - vigor),
                    color.b * vigor + 0.12 * (1. - vigor),
                );
                frame.push_primitive(
                    layer,
                    RenderPrimitive::Polygon(RenderPolygon::filled(
                        vec![
                            point(-0.07, 0.),
                            point(x * 0.32 - 0.05, y * 0.57),
                            point(x, y),
                            point(x * 0.32 + 0.05, y * 0.57),
                            point(0.07, 0.),
                        ],
                        fill,
                    )),
                );
            }
        }
    }
}
