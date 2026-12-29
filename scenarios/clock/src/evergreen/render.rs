//! Both adapters draw these polygons in world meters. In particular the
//! trunk never snaps upright when its root ball tips.
use super::*;
use engine_common::{
    RenderCircle, RenderColor as Color, RenderFrame, RenderPoint, RenderPolygon, RenderPrimitive,
};

fn polygon(points: &[Vec2], color: Color) -> RenderPrimitive {
    RenderPrimitive::Polygon(RenderPolygon::filled(
        points.iter().map(|v| RenderPoint::new(v.x, v.y)).collect(),
        color,
    ))
}

fn draw(frame: &mut RenderFrame, points: &[Vec2], color: Color) {
    frame.push_primitive(crate::render::INACTIVE_CELL_LAYER, polygon(points, color));
}

fn board(pose: Frame, half: Vec2, color: Color) -> RenderPrimitive {
    let other = Vec2::new(half.x, -half.y);
    polygon(&[-half, other, half, -other].map(|p| pose.point(p)), color)
}

fn draw_pin(frame: &mut RenderFrame, pose: Frame) {
    use engine_core::workshop::{BRASS, STEEL};
    let layer = crate::render::CREATURE_LAYER;
    let center = RenderPoint::new(pose.at.x, pose.at.y);
    for (radius, color) in [(0.059, STEEL), (0.046, BRASS)] {
        frame.push_primitive(
            layer,
            RenderPrimitive::Circle(RenderCircle::filled(center, radius, color)),
        );
    }
    frame.push_primitive(layer, board(pose, Vec2::new(0.035, 0.009), STEEL));
}

fn block(frame: &mut RenderFrame, pose: Frame, half: Vec2, color: Color) {
    frame.push_primitive(crate::render::INACTIVE_CELL_LAYER, board(pose, half, color));
}

const CUT_FACE: Color = Color::rgb(0.97, 0.75, 0.4);

/// Work from the upper edge down the actual cross section. The bright
/// line on the log becomes the exposed end of the loose piece.
fn crosscut(frame: &mut RenderFrame, log: Frame, width: f32, hand: Vec2, progress: f32) {
    let side = Vec2::X.rotate_radians(log.angle);
    let up = side * side.y.signum();
    let edge = log.at + up * (width * 0.5);
    let tip = edge - up * (width * progress);
    let mark = Frame {
        at: (edge + tip) * 0.5,
        ..log
    };
    block(
        frame,
        mark,
        Vec2::new(width * progress * 0.5, 0.035),
        CUT_FACE,
    );

    let reach = tip - hand;
    let stroke = 0.08 + 0.06 * libm::sinf(progress * 5. * std::f32::consts::TAU);
    let blade = Frame {
        at: (hand + tip + reach.normalized() * stroke) * 0.5,
        angle: libm::atan2f(reach.y, reach.x),
    };
    block(
        frame,
        blade,
        Vec2::new((reach.length() + stroke) * 0.5, 0.028),
        Color::rgb(0.82, 0.89, 0.94),
    );
}

impl Evergreen {
    fn draw_roots(&self, world: &PhysicsWorld, frame: &mut RenderFrame) {
        let ball = self.soil(world);
        block(frame, ball, HALF, Color::rgb(0.35, 0.21, 0.13));
        let roots = Frame::of(world, self.plate());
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
    }

    pub(crate) fn draw(
        &self,
        world: &PhysicsWorld,
        frame: &mut RenderFrame,
        inspect: bool,
        lights: f32,
        tick: u64,
        cut: Option<(BodyId, Vec2, f32, Option<Crosscut>)>,
    ) {
        if inspect {
            self.draw_roots(world, frame);
        }
        // The bank hides the roots. A low ridge of soil meets the trunk
        // and travels with the surface that supports it.
        let soil = Frame::of(world, self.ball());
        let Vec2 { x, y } = SURFACE;
        draw(
            frame,
            &[
                Vec2::new(-x, -y),
                Vec2::new(x, -y),
                Vec2::new(x * 0.65, y * 0.6),
                Vec2::new(x * 0.25, y),
                Vec2::new(-x * 0.4, y),
                Vec2::new(-x * 0.75, 0.),
            ]
            .map(|p| soil.point(p)),
            Color::rgb(0.38, 0.24, 0.14),
        );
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
        for piece in &self.offcuts {
            let Some(motion) = world.motion(piece.body) else {
                continue;
            };
            let pose = Frame {
                at: motion.position,
                angle: motion.angle,
            };
            // Loose cargo crosses the face in the same plane as the hand.
            let layer = crate::render::CREATURE_LAYER;
            // A plank can come off either face of a quarter-turned block.
            // Keep the grain along the long edge as the cargo turns.
            let (pose, half) = if piece.half.x < piece.half.y {
                (
                    Frame {
                        angle: pose.angle + std::f32::consts::FRAC_PI_2,
                        ..pose
                    },
                    Vec2::new(piece.half.y, piece.half.x),
                )
            } else {
                (pose, piece.half)
            };
            let plank = half.y <= 0.5 * engine_rapier::spaceling::joinery::PLANK_THICKNESS;
            let color = if plank {
                Color::rgb(0.87, 0.54, 0.22)
            } else {
                Color::rgb(0.67, 0.41, 0.20)
            };
            frame.push_primitive(layer, board(pose, half, color));
            if plank {
                for (y, color) in [(0.75, CUT_FACE), (-0.75, Color::rgb(0.47, 0.24, 0.11))] {
                    let line = Frame {
                        at: pose.point(Vec2::Y * (half.y * y)),
                        ..pose
                    };
                    frame.push_primitive(layer, board(line, Vec2::new(half.x, 0.012), color));
                }
            }
            let end = Frame {
                at: pose.point(Vec2::X * (half.x - 0.035)),
                ..pose
            };
            frame.push_primitive(layer, board(end, Vec2::new(0.035, half.y), CUT_FACE));
        }
        // Follow the actual head of each pin. A lost foot or broken
        // seam leaves visible wood but no brass holding it together.
        if self.loose_wood || !self.offcuts.is_empty() {
            let pieces = self
                .wood
                .values()
                .map(|b| b.body)
                .chain(self.offcuts.iter().map(|p| p.body));
            for body in pieces {
                if let Some((at, angle)) = world.connection_pose(house_pin(body)) {
                    draw_pin(frame, Frame { at, angle });
                }
            }
        }
        let mut bulbs = Vec::new();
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
                if lights > 0.0
                    && b.alive
                    && t.health > 0
                    && t.role == Role::Shoot
                    && self.has_bulb(b, t.cell)
                    && self.connected(world, b)
                {
                    let key = (self.slot as u64)
                        .wrapping_mul(31)
                        .wrapping_add((t.cell[0] as u32) as u64)
                        .wrapping_mul(131)
                        .wrapping_add((t.cell[1] as u32) as u64);
                    bulbs.push((pose.point(cell(t.cell)), key));
                }
            }
        }
        if let Some((id, hand, progress, choice)) = cut
            && let Some(b) = self.wood.values().find(|b| b.body == id)
        {
            let frac = choice.map_or(0.0, Crosscut::fraction);
            let mut mark = Frame::of(world, id);
            mark.at += Vec2::Y.rotate_radians(mark.angle) * (b.shape.length * (frac - 0.5));
            crosscut(frame, mark, b.shape.width, hand, progress);
        }
        if !bulbs.is_empty() {
            glow(frame, &bulbs, lights, tick);
        }
    }

    /// The trunk carries one light on its tip. Count across the boughs
    /// skipping the trunk column, offsetting every third light by tier and
    /// tree. Using resting cells keeps the pattern stable as limbs come and go.
    fn has_bulb(&self, branch: &Branch, [x, y]: [i32; 2]) -> bool {
        if branch.shape.rest.0.x == 0.0 {
            return x == 0;
        }
        let column = x - i32::from(x > 0);
        (column + y / 2 + self.slot as i32) % 3 == 0
    }
}

/// Lay the amber light over the foliage first, then the little warm-white
/// centers, all behind the snow. Radii are in the same meters as the fans.
/// Outer amber halos shimmer gently with scene `tick` (held still when paused),
/// keyed by each bulb's stable resting cell so a broken branch never shifts
/// another bulb's phase.
fn glow(frame: &mut RenderFrame, bulbs: &[(Vec2, u64)], lights: f32, tick: u64) {
    const AMBER: Color = Color::rgb(1.0, 0.54, 0.10);
    const GOLD: Color = Color::rgb(1.0, 0.73, 0.24);
    const WARM_WHITE: Color = Color::rgb(1.0, 0.97, 0.79);
    let seconds = tick as f32 / 60.0;
    for (ring, (radius, alpha, color)) in [
        (1.70, 0.055, AMBER),
        (1.10, 0.095, AMBER),
        (0.64, 0.20, AMBER),
        (0.34, 0.94, GOLD),
        (0.19, 0.98, WARM_WHITE),
    ]
    .into_iter()
    .enumerate()
    {
        for &(bulb, key) in bulbs {
            let (r, a) = if ring < 3 {
                let speed = 1.05 + 0.19 * (key % 5) as f32;
                let phase = (key % 97) as f32 * 2.399_963;
                let wave = 0.5 + 0.5 * libm::sinf(seconds * speed + phase);
                (radius * (0.94 + 0.12 * wave), alpha * (0.78 + 0.30 * wave))
            } else {
                (radius, alpha)
            };
            let fill = Color {
                a: (a * lights).min(1.0),
                ..color
            };
            frame.push_primitive(
                crate::render::INACTIVE_CELL_LAYER,
                RenderPrimitive::Circle(RenderCircle::filled(
                    RenderPoint::new(bulb.x, bulb.y),
                    r,
                    fill,
                )),
            );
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
    let (base, center, span, reach) = if t.role == Role::Cone {
        let radii = engine_rapier::tree::cone_radii(t, &plants::grass::physiology());
        let top = end + along * (0.5 * b.shape.width);
        (top, top + along * radii.y, radii.x, radii.y)
    } else {
        (end, center, 0.52, 0.15 * f32::from(t.size))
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
