//! Shared convex primitives keep the software and GPU aquarium identical.
use super::creature_art::{Artwork, Sprite};
use super::*;
use crate::events::aquarium::{AquariumEvent, Fish, Species, fish_radius};

const WATER: RenderColor = RenderColor::rgb(0.022, 0.13, 0.20);
const SURFACE: RenderColor = RenderColor::rgb(0.20, 0.65, 0.73);

pub(super) fn water(frame: &mut RenderFrame, event: &AquariumEvent, layout: Layout) {
    // Use the same sloped-bed surfaces and conserved spill silhouettes throughout
    // the event. Drawing the pools again when the hatch opens changes their tint.
    meltdown::render_water_colors(
        frame,
        &event.water,
        layout.room_unit(),
        BACKGROUND_LAYER,
        [WATER, SURFACE],
    );
}

pub(super) fn residents(frame: &mut RenderFrame, event: &AquariumEvent) {
    let layout = event.layout;
    let radius = fish_radius(layout);
    let wet_port = event
        .water
        .sample(event.port)
        .is_some_and(|s| s.surface_y as f32 > event.port.y + radius);
    if wet_port {
        // A visible water-filled side passage explains both arrival and exit.
        let x = layout.bounds_min.x;
        frame.push_primitive(
            13,
            rectangle(
                RenderPoint::new(x, event.port.y - radius * 1.45),
                RenderPoint::new(x + layout.frame_width * 1.8, event.port.y + radius * 1.45),
                RenderColor::rgb(0.06, 0.29, 0.34),
                None,
            ),
        );
        frame.push_primitive(
            13,
            rectangle(
                RenderPoint::new(x, event.port.y - radius * 1.12),
                RenderPoint::new(x + layout.frame_width * 1.8, event.port.y + radius * 1.12),
                WATER,
                None,
            ),
        );
    }
    for fish in event.fish().iter().filter(|f| f.visible()) {
        render_fish(frame, fish, layout);
    }
}

pub(super) const PIXEL: f32 = 0.04;

enum Appearance<'a> {
    Native(Species),
    Pixels(&'a Artwork),
}

struct Pose {
    position: Vec2,
    facing: f32,
    pitch: f32,
    tail_phase: f32,
}

fn render_fish(frame: &mut RenderFrame, fish: &Fish, layout: Layout) {
    let sprite = match fish.species {
        Species::Tetra => Sprite::NeonTetra,
        Species::Danio => Sprite::ZebraDanio,
        Species::Cory => Sprite::Corydoras,
    };
    let pose = Pose {
        position: fish.position,
        facing: fish.facing,
        pitch: fish.pitch,
        tail_phase: fish.tail_phase,
    };
    sprite.with_art(|art| {
        draw(
            frame,
            layout,
            pose,
            art.map_or(Appearance::Native(fish.species), Appearance::Pixels),
        )
    });
}

pub(super) fn preview(
    frame: &mut RenderFrame,
    layout: Layout,
    art: &Artwork,
    sample: creature_art::Pose,
) {
    let phase = sample.motion.unwrap_or(0.0);
    let turn = if sample.accessory {
        sample.motion.map(libm::cosf).unwrap_or(0.45)
    } else {
        1.0
    };
    let pose = Pose {
        position: Vec2::ZERO,
        facing: if sample.left { -turn } else { turn },
        pitch: libm::sinf(phase) * 0.32 * turn.abs(),
        tail_phase: phase * 3.0,
    };
    draw(frame, layout, pose, Appearance::Pixels(art));
}

fn draw(frame: &mut RenderFrame, layout: Layout, fish: Pose, appearance: Appearance<'_>) {
    let scale = layout.pitch * 0.08;
    let fin = libm::sinf(fish.tail_phase) * 0.7;
    // Foreshorten the silhouette during a turn, retaining a sliver edge-on.
    let direction = if fish.facing < 0.0 { -1.0 } else { 1.0 };
    let facing = direction * fish.facing.abs().max(0.18);
    let transform = |x: f32, y: f32| {
        fish.position + (Vec2::new(x * facing, y) * scale).rotate_radians(fish.pitch * direction)
    };
    let mut polygon = |points: &[(f32, f32)], color| {
        // Clip the tail and body alike as they cross the side passage.
        let left = layout.bounds_min.x;
        let mut vertices = Vec::with_capacity(points.len() + 1);
        let (x, y) = points[points.len() - 1];
        let mut previous = transform(x, y);
        for &(x, y) in points {
            let current = transform(x, y);
            if (previous.x >= left) != (current.x >= left) {
                let t = (left - previous.x) / (current.x - previous.x);
                let cut = previous + (current - previous) * t;
                vertices.push(RenderPoint::new(cut.x, cut.y));
            }
            if current.x >= left {
                vertices.push(RenderPoint::new(current.x, current.y));
            }
            previous = current;
        }
        if vertices.len() >= 3 {
            frame.push_primitive(
                14,
                RenderPrimitive::Polygon(RenderPolygon::filled(vertices, color)),
            );
        }
    };
    let species = match appearance {
        Appearance::Native(species) => species,
        Appearance::Pixels(art) => {
            // Two PNG pixels to a model unit. Adjacent strips share the same
            // displaced corners, including at the fixed joint in column five.
            art.strips(5, |start, end, row, color| {
                let point = |x: usize, y: usize| {
                    let bend = (5.0 - x as f32).max(0.0) / 5.0;
                    ((x as f32 - 10.0) * 0.5, (5.0 - y as f32) * 0.5 + fin * bend)
                };
                polygon(
                    &[
                        point(start, row + 1),
                        point(end, row + 1),
                        point(end, row),
                        point(start, row),
                    ],
                    color,
                );
            });
            return;
        }
    };
    let (body, dark, light) = match species {
        Species::Tetra => (
            RenderColor::rgb(0.13, 0.39, 0.51),
            RenderColor::rgb(0.88, 0.10, 0.19),
            RenderColor::rgb(0.22, 0.92, 1.0),
        ),
        Species::Danio => (
            RenderColor::rgb(0.76, 0.75, 0.48),
            RenderColor::rgb(0.08, 0.23, 0.39),
            RenderColor::rgb(0.92, 0.93, 0.72),
        ),
        Species::Cory => (
            RenderColor::rgb(0.64, 0.55, 0.36),
            RenderColor::rgb(0.23, 0.27, 0.24),
            RenderColor::rgb(0.91, 0.81, 0.57),
        ),
    };
    polygon(
        &[
            (-5.2, -2.0 + fin),
            (-2.5, -0.4),
            (-2.5, 0.4),
            (-5.2, 2.0 + fin),
        ],
        body,
    );
    polygon(&[(-2.0, 1.2), (0.0, 2.8), (1.2, 1.2)], body);
    polygon(
        &[
            (-3.2, -0.6),
            (-2.2, -1.5),
            (2.5, -1.5),
            (4.5, -0.5),
            (4.5, 0.5),
            (2.3, 1.5),
            (-2.2, 1.5),
            (-3.2, 0.6),
        ],
        body,
    );
    match species {
        Species::Tetra => {
            polygon(&[(-3.0, 0.0), (3.6, 0.0), (3.6, 0.8), (-3.0, 0.8)], light);
            polygon(
                &[(-2.9, -0.9), (0.8, -1.1), (0.8, -0.05), (-2.9, -0.05)],
                dark,
            );
            polygon(
                &[(0.8, -1.1), (3.0, -0.9), (3.0, -0.1), (0.8, -0.1)],
                RenderColor::rgb(0.64, 0.81, 0.81),
            );
        }
        Species::Danio => {
            for y in [-0.9, 0.0, 0.9] {
                polygon(
                    &[
                        (-2.8, y - 0.2),
                        (3.2, y - 0.2),
                        (3.2, y + 0.2),
                        (-2.8, y + 0.2),
                    ],
                    dark,
                );
            }
            polygon(
                &[
                    (-4.9, -1.2 + fin),
                    (-2.8, -0.2),
                    (-2.8, 0.2),
                    (-4.9, 0.5 + fin),
                ],
                light,
            );
        }
        Species::Cory => {
            polygon(
                &[(-2.0, -1.35), (3.2, -1.35), (3.2, -0.7), (-2.0, -0.7)],
                light,
            );
            for x in [-1.8, 0.2, 2.0] {
                polygon(
                    &[(x, -0.4), (x + 0.8, -0.4), (x + 0.8, 0.6), (x, 0.6)],
                    dark,
                );
            }
            polygon(&[(3.6, -0.6), (5.2, -1.7), (5.4, -1.4), (3.9, -0.3)], light);
            polygon(&[(-0.5, -0.7), (0.8, -2.5), (1.5, -2.2), (1.0, -0.6)], body);
        }
    }
    polygon(&[(2.7, 0.1), (3.7, 0.1), (3.7, 1.05), (2.7, 1.05)], light);
    polygon(
        &[(3.1, 0.25), (3.7, 0.25), (3.7, 0.85), (3.1, 0.85)],
        RenderColor::rgb(0.01, 0.035, 0.045),
    );
}
