//! Shared convex primitives keep the software and GPU aquarium identical.
use super::creature_art::{Artwork, Sprite};
use super::*;
use crate::events::aquarium::{AquariumEvent, Fish, Species, fish_radius};
use engine_core::fish::SwimPose;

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

fn render_fish(frame: &mut RenderFrame, fish: &Fish, layout: Layout) {
    let sprite = match fish.species {
        Species::Tetra => Sprite::NeonTetra,
        Species::Danio => Sprite::ZebraDanio,
        Species::Cory => Sprite::Corydoras,
    };
    sprite.with_art(|art| {
        draw(
            frame,
            layout,
            fish.position,
            fish.pose,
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
    let mut pose = SwimPose::new(phase * 3.);
    pose.facing = if sample.left { -turn } else { turn };
    pose.pitch = libm::sinf(phase) * 0.32 * turn.abs();
    draw(frame, layout, Vec2::ZERO, pose, Appearance::Pixels(art));
}

fn draw(
    frame: &mut RenderFrame,
    layout: Layout,
    center: Vec2,
    pose: SwimPose,
    appearance: Appearance<'_>,
) {
    let scale = layout.pitch * 0.08;
    let fin = pose.fin();
    let transform = |x, y| center + pose.offset(x, y, scale);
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
    engine_core::fish::native_polygons(species, fin, polygon);
}
