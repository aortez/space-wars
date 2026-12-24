use super::*;
use crate::events::duck::{ArenaTerrain, DuckView};

pub(super) const CHRISTMAS_SCARF: RenderColor = RenderColor::rgb(0.86, 0.17, 0.19);

pub(super) fn render(
    frame: &mut RenderFrame,
    event: &DuckView<'_>,
    debug: bool,
    layout: Layout,
    christmas_lights: f32,
    flash: f32,
) {
    render_with_course(frame, event, debug, true, layout, christmas_lights, flash);
}

pub(super) fn render_with_course(
    frame: &mut RenderFrame,
    event: &DuckView<'_>,
    debug: bool,
    draw_course: bool,
    layout: Layout,
    christmas_lights: f32,
    flash: f32,
) {
    if draw_course {
        render_arena(frame, &event.terrain, event.arena_opacity());
    }
    let opacity = event.course_opacity();
    if opacity <= 0.0 {
        return;
    }
    render_portals_and_waypoints(frame, event, opacity, layout);
    render_actor(
        frame,
        event,
        debug,
        opacity,
        layout,
        christmas_lights,
        flash,
    );
}

pub(super) fn render_arena(frame: &mut RenderFrame, terrain: &ArenaTerrain, opacity: f32) {
    if opacity <= 0.0 {
        return;
    }
    if let Some(drain) = terrain.drain_floor {
        // Preserve the original bank geometry and edge styling on handoff.
        render_floor(frame, drain.geometry(), terrain.layout, opacity);
        return;
    }
    let layout = terrain.layout;
    if let Some(course) = &terrain.course {
        let layer = if course.portals.is_some() {
            LABEL_LAYER
        } else {
            ARENA_LAYER
        };
        let spans = course.surfaces.iter().map(|surface| {
            let a = terrain
                .render_position(Vec2::new(surface.start.max(0.0), 0.0))
                .x;
            let b = terrain
                .render_position(Vec2::new(surface.end.min(terrain.width), 0.0))
                .x;
            (
                a.min(b),
                a.max(b),
                surface.bottom_y(layout.floor_y, layout.bounds_min.y),
                layout.floor_y + surface.height,
            )
        });
        course_slabs_on_layer(frame, layout, opacity, layer, spans);
    } else {
        let pit = terrain.obstacles[1];
        for (start, end) in [(0.0, pit.start), (pit.end, terrain.width)] {
            slab(
                frame,
                terrain,
                Vec2::new(start, layout.bounds_min.y),
                Vec2::new(end, layout.floor_y),
                opacity,
            );
        }
        for obstacle in terrain.obstacles.iter().filter(|o| o.height > 0.0) {
            slab(
                frame,
                terrain,
                Vec2::new(obstacle.start, layout.floor_y),
                Vec2::new(obstacle.end, layout.floor_y + obstacle.height),
                opacity,
            );
        }
    }
}

fn render_portals_and_waypoints(
    frame: &mut RenderFrame,
    event: &DuckView<'_>,
    opacity: f32,
    _layout: Layout,
) {
    let Some(course) = &event.terrain.course else {
        return;
    };
    let Some(portals) = course.portals else {
        return;
    };
    let place = |point: Vec2| event.render_position(point);
    let r = event.radius;
    let floor = event.layout.floor_y;
    let (ent_open, exit_open) = event.door_openness();

    let draw_portal = |frame: &mut RenderFrame,
                       x: f32,
                       slab_top: f32,
                       open: f32,
                       frame_color: RenderColor,
                       glow_color: RenderColor,
                       closed_hint: bool| {
        if open <= 0.0 && !closed_hint {
            return;
        }
        let half_w = r * 1.45;
        let height = r * 3.85;
        let border = r * 0.24;
        if closed_hint && open <= 0.0 {
            // Subtle closed outline showing where the exit portal will materialize.
            let hint_alpha = opacity * 0.28;
            rect(
                frame,
                &place,
                Vec2::new(x - half_w, slab_top),
                Vec2::new(x - half_w + border, slab_top + height),
                frame_color,
                SHOT_LAYER,
                hint_alpha,
            );
            rect(
                frame,
                &place,
                Vec2::new(x + half_w - border, slab_top),
                Vec2::new(x + half_w, slab_top + height),
                frame_color,
                SHOT_LAYER,
                hint_alpha,
            );
            rect(
                frame,
                &place,
                Vec2::new(x - half_w, slab_top + height - border),
                Vec2::new(x + half_w, slab_top + height),
                frame_color,
                SHOT_LAYER,
                hint_alpha,
            );
            return;
        }
        let scale = open.clamp(0.0, 1.0);
        let w = half_w * (0.2 + 0.8 * scale);
        let h = height * (0.2 + 0.8 * scale);
        // Outer magic frame + inner luminous doorway.
        rect(
            frame,
            &place,
            Vec2::new(x - w, slab_top),
            Vec2::new(x + w, slab_top + h),
            frame_color,
            SHOT_LAYER,
            opacity * (0.4 + 0.55 * scale),
        );
        rect(
            frame,
            &place,
            Vec2::new(x - (w - border).max(0.0), slab_top + border * 0.5),
            Vec2::new(x + (w - border).max(0.0), slab_top + (h - border).max(0.0)),
            glow_color,
            SHOT_LAYER,
            opacity * (0.35 + 0.55 * scale),
        );
    };

    if let Some(s) = course.surfaces.get(portals.entrance.surface) {
        draw_portal(
            frame,
            portals.entrance.x,
            floor + s.height,
            ent_open,
            RenderColor::rgb(0.92, 0.64, 0.18),
            RenderColor::rgb(0.28, 0.19, 0.08),
            false,
        );
    }
    if let Some(s) = course.surfaces.get(portals.exit.surface) {
        draw_portal(
            frame,
            portals.exit.x,
            floor + s.height,
            exit_open,
            RenderColor::rgb(0.22, 0.92, 0.72),
            RenderColor::rgb(0.08, 0.36, 0.34),
            true,
        );
    }

    let active = event.active_waypoint();
    for (idx, wp) in course.waypoints.iter().enumerate() {
        if idx < active {
            continue;
        }
        let Some(s) = course.surfaces.get(wp.surface) else {
            continue;
        };
        let top = floor + s.height;
        if idx == active {
            // Active waypoint: bright gold beacon hovering above its platform.
            rect(
                frame,
                &place,
                Vec2::new(wp.x - r * 0.12, top),
                Vec2::new(wp.x + r * 0.12, top + r * 1.15),
                RenderColor::rgb(0.85, 0.65, 0.15),
                SHOT_LAYER,
                opacity * 0.85,
            );
            let center = Vec2::new(wp.x, top + r * 1.45);
            let size = r * 0.55;
            let pts = [
                place(center + Vec2::new(0.0, size)),
                place(center + Vec2::new(size, 0.0)),
                place(center + Vec2::new(0.0, -size)),
                place(center + Vec2::new(-size, 0.0)),
            ];
            frame.push_primitive(
                SHOT_LAYER,
                RenderPrimitive::Polygon(RenderPolygon::filled(
                    pts.map(|p| RenderPoint::new(p.x, p.y)).to_vec(),
                    RenderColor {
                        a: opacity * 0.95,
                        ..YELLOW
                    },
                )),
            );
        } else {
            // Upcoming waypoint pip.
            rect(
                frame,
                &place,
                Vec2::new(wp.x - r * 0.25, top + r * 0.9),
                Vec2::new(wp.x + r * 0.25, top + r * 1.4),
                RenderColor::rgb(0.75, 0.62, 0.22),
                SHOT_LAYER,
                opacity * 0.45,
            );
        }
    }
}

fn render_actor(
    frame: &mut RenderFrame,
    event: &DuckView<'_>,
    debug: bool,
    opacity: f32,
    layout: Layout,
    christmas_lights: f32,
    flash: f32,
) {
    let radius = event.radius;
    if debug && let Some(arc) = event.debug_arc() {
        for (index, point) in arc.into_iter().enumerate() {
            let size = radius * if index == 0 || index == 24 { 0.5 } else { 0.15 };
            let color = if index == 24 {
                RenderColor::rgb(0.15, 1.0, 0.4)
            } else if index == 0 {
                RenderColor::rgb(0.15, 0.85, 1.0)
            } else {
                RenderColor::rgb(0.85, 0.4, 1.0)
            };
            rect(
                frame,
                &|point| event.render_position(point),
                point - Vec2::splat(size),
                point + Vec2::splat(size),
                color,
                LABEL_LAYER,
                opacity,
            );
        }
    }
    // The wooden surround owns the hinged entry/exit panels and their occlusion.
    let Some(position) = event.position() else {
        return;
    };
    let place = |point: Vec2| event.render_position(point);
    let pixel = radius * PIXEL;
    // A spent dive or grip shows a bar, the grip's above the dive's when both do.
    let meters = [
        event.dive_meter().map(|(remaining, recovering)| {
            let color = if recovering {
                ORANGE
            } else {
                RenderColor::rgb(0.25, 0.85, 1.0)
            };
            (remaining, color)
        }),
        event.energy_meter().map(|remaining| {
            let color = if remaining < 0.20 { ORANGE } else { YELLOW };
            (remaining, color)
        }),
    ];
    for (row, (remaining, color)) in meters.into_iter().flatten().enumerate() {
        let min = position + Vec2::new(-radius * 1.5, radius * 2.5 + row as f32 * pixel * 2.0);
        let size = Vec2::new(radius * 3.0, pixel);
        rect(
            frame,
            &place,
            min - Vec2::splat(pixel * 0.3),
            min + size + Vec2::splat(pixel * 0.3),
            RenderColor::rgb(0.05, 0.12, 0.18),
            LABEL_LAYER,
            opacity,
        );
        rect(
            frame,
            &place,
            min,
            min + Vec2::new(size.x * remaining, size.y),
            color,
            LABEL_LAYER,
            opacity,
        );
    }
    let actor_layer = if event.uses_portals() {
        CREATURE_LAYER
    } else {
        ACTIVE_CELL_LAYER
    };
    let ledge = event.ledge_state();
    let attached = event.ledge_anchor().is_some();
    let wall_normal = if attached {
        0.0
    } else {
        event.wall_touch_normal()
    };
    let wall_sliding = !attached && wall_normal != 0.0 && event.wall_sliding();
    // Pose-only wall bracing: pull the wider pixel silhouette 1 art-pixel off
    // the touched face and tuck the head back when facing into a wall so the
    // duck reads cleanly at the exact physical contact boundary.
    let pose_position = position + Vec2::new(wall_normal * pixel, 0.0);
    let wall_lean = if wall_normal != 0.0 && event.facing() * wall_normal < 0.0 {
        -1.0
    } else {
        0.0
    };
    silhouette_on_layer(
        frame,
        &Pose {
            position: pose_position,
            radius,
            facing: event.facing(),
            stride: if !attached && !wall_sliding && event.feet_moving() {
                ((event.tick / 6) % 2) as f32
            } else {
                0.0
            },
            hanging: attached || wall_sliding,
            lean: wall_lean,
            hop: 0.0,
            scarf: event
                .visitor()
                .filter(|v| !v.returning)
                .map(|v| visitor_scarf_color(v.scarf))
                .or_else(|| {
                    (christmas_lights > 0.0).then(|| {
                        let scarf = RenderColor {
                            a: christmas_lights,
                            ..CHRISTMAS_SCARF
                        };
                        // `lightning::flash` skips translucent fills, so light
                        // a fading scarf once here to match opaque lighting.
                        if scarf.a < 1.0 {
                            lightning::lit(scarf, actor_layer, flash)
                        } else {
                            scarf
                        }
                    })
                }),
        },
        actor_layer,
        &place,
    );
    if wall_sliding {
        let shoulder = pose_position + Vec2::new(-wall_normal * radius * 0.35, radius * 0.25);
        let hand = position + Vec2::new(-wall_normal * radius, radius * 0.45);
        let from = event.render_position(shoulder);
        let to = event.render_position(hand);
        frame.push_primitive(
            actor_layer,
            RenderPrimitive::Line(engine_common::RenderLine::new(
                RenderPoint::new(from.x, from.y),
                RenderPoint::new(to.x, to.y),
                Stroke::new(YELLOW, pixel / layout.room_unit()),
            )),
        );
        rect(
            frame,
            &place,
            hand - Vec2::splat(pixel * 0.45),
            hand + Vec2::splat(pixel * 0.45),
            ORANGE,
            actor_layer,
            1.0,
        );
    }
    // Pose-only wings meet the authoritative anchor; they add no collision hull
    // or animation-driven movement. Both adapters consume these same primitives.
    if ledge.phase != engine_common::ClockDuckLedgePhase::Free {
        let shoulder = position + Vec2::new(event.facing() * radius * 0.2, radius * 0.3);
        let hand = event.ledge_anchor().map_or_else(
            || {
                position
                    + Vec2::new(
                        event.facing() * radius * 1.3,
                        if ledge.phase == engine_common::ClockDuckLedgePhase::Reaching {
                            radius * 2.0
                        } else {
                            0.0
                        },
                    )
            },
            |anchor| Vec2::new(anchor.x * event.direction + event.width * 0.5, anchor.y),
        );
        let elbow = (shoulder + hand) * 0.5 + Vec2::new(-event.facing() * pixel, -pixel);
        for (from, to) in [(shoulder, elbow), (elbow, hand)] {
            let from = event.render_position(from);
            let to = event.render_position(to);
            frame.push_primitive(
                actor_layer,
                RenderPrimitive::Line(engine_common::RenderLine::new(
                    RenderPoint::new(from.x, from.y),
                    RenderPoint::new(to.x, to.y),
                    Stroke::new(YELLOW, pixel / layout.room_unit()),
                )),
            );
        }
        rect(
            frame,
            &place,
            hand - Vec2::splat(pixel * 0.5),
            hand + Vec2::splat(pixel * 0.5),
            ORANGE,
            actor_layer,
            1.0,
        );
    }
}

/// The side of a pixel of the duck's art, in radii of its body.
pub(super) const PIXEL: f32 = 0.33;
const YELLOW: RenderColor = RenderColor::rgb(1.0, 0.88, 0.12);
const ORANGE: RenderColor = RenderColor::rgb(1.0, 0.48, 0.08);
const SCARF_PALETTE: [RenderColor; 8] = [
    RenderColor::rgb(0.18, 0.82, 0.86),
    RenderColor::rgb(0.94, 0.28, 0.34),
    RenderColor::rgb(0.32, 0.56, 0.98),
    RenderColor::rgb(0.24, 0.84, 0.44),
    RenderColor::rgb(0.90, 0.34, 0.84),
    RenderColor::rgb(0.98, 0.48, 0.38),
    RenderColor::rgb(0.64, 0.44, 0.96),
    RenderColor::rgb(0.28, 0.78, 0.98),
];

pub(super) fn visitor_scarf_color(index: u8) -> RenderColor {
    SCARF_PALETTE[usize::from(index) % SCARF_PALETTE.len()]
}
/// The duck's art, a row of pixels to a line from its head down: yellow,
/// its orange bill, and its eye. Its body's middle is at the left of the
/// seventh column, a radius above the foot of the last row.
pub(super) const ART: [&str; 8] = [
    "       YYYY  ",
    "      YYYYY  ",
    "      YYKYYOO",
    "     YYYYYOO ",
    " YY YYYYYY   ",
    "YYYYYYYYYY   ",
    " YYYYYYYY    ",
    "  YYYYYY     ",
];
/// The column the middle of the duck's body is at the left of.
const MIDDLE: f32 = 6.0;
/// How far each row of the art goes the way the duck faces when it leans
/// all the way, in pixels, from its head down: its head and neck go, and its
/// body stays.
const LEAN: [f32; 8] = [2.0, 2.0, 2.0, 2.0, 1.0, 0.0, 0.0, 0.0];
/// How far the rows of the duck's head come down when it leans all the way,
/// in pixels.
const DIP: [f32; 8] = [1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0];

/// How a duck stands, for its silhouette: the visiting duck on its course,
/// or the duck at the chess board.
pub(super) struct Pose {
    /// The middle of the duck's round body.
    pub position: Vec2,
    pub radius: f32,
    /// Which way the duck faces along x, as a sign.
    pub facing: f32,
    /// How far each foot is from where it rests, in pixels of the art: none
    /// standing, and none or one by turns walking.
    pub stride: f32,
    /// Its feet are drawn up, as when it hangs from a ledge.
    pub hanging: bool,
    /// How far its head leans the way it faces, from 0, upright, to 1.
    pub lean: f32,
    /// How far off the ground it is drawn, in pixels of the art.
    pub hop: f32,
    /// Optional neck scarf accent worn while visiting another Clock.
    pub scarf: Option<RenderColor>,
}

/// Draws a duck as `pose` has it. The pose is in whatever frame `place`
/// takes to the world: a visiting duck's is its course's, which may be
/// mirrored. Code-native pixel art renders identically through both
/// presentation paths.
pub(super) fn silhouette(frame: &mut RenderFrame, pose: &Pose, place: &impl Fn(Vec2) -> Vec2) {
    silhouette_on_layer(frame, pose, ACTIVE_CELL_LAYER, place);
}

pub(super) fn silhouette_on_layer(
    frame: &mut RenderFrame,
    pose: &Pose,
    layer: i32,
    place: &impl Fn(Vec2) -> Vec2,
) {
    super::creature_art::Sprite::Duck.with_ink(color, |ink| draw(frame, pose, layer, place, ink));
}

pub(super) fn color(cell: u8) -> Option<RenderColor> {
    match cell {
        b'Y' => Some(YELLOW),
        b'O' => Some(ORANGE),
        b'K' => Some(BACKGROUND_COLOR),
        _ => None,
    }
}

pub(super) fn draw(
    frame: &mut RenderFrame,
    pose: &Pose,
    layer: i32,
    place: &impl Fn(Vec2) -> Vec2,
    pixel_color: impl Fn(usize, usize, u8) -> Option<RenderColor>,
) {
    let (position, radius) = (pose.position, pose.radius);
    let pixel = radius * PIXEL;
    let rise = pose.hop * pixel;
    for (row, cells) in ART.into_iter().enumerate() {
        let lean = pose.lean * LEAN[row] * pixel;
        let dip = pose.lean * DIP[row] * pixel;
        for (column, cell) in cells.bytes().enumerate() {
            let Some(color) = pixel_color(row, column, cell) else {
                continue;
            };
            let offset_x = (column as f32 - MIDDLE) * pixel + lean;
            let min = position
                + Vec2::new(
                    if pose.facing > 0.0 {
                        offset_x
                    } else {
                        -offset_x - pixel
                    },
                    -radius + (8 - row) as f32 * pixel + rise - dip,
                );
            rect(
                frame,
                place,
                min,
                min + Vec2::new(pixel, pixel),
                color,
                layer,
                1.0,
            );
        }
    }
    let stride = pose.stride * pixel;
    for (x, offset) in [(-2.0, stride), (1.0, -stride)] {
        let offset_x = x * pixel + offset;
        let min = position
            + Vec2::new(
                if pose.facing > 0.0 {
                    offset_x
                } else {
                    -offset_x - pixel * 2.0
                },
                if pose.hanging {
                    -radius * 0.45
                } else {
                    -radius + rise
                },
            );
        rect(
            frame,
            place,
            min,
            min + Vec2::new(pixel * 2.0, pixel),
            ORANGE,
            layer,
            1.0,
        );
    }
    if let Some(scarf) = pose.scarf {
        // Traveler scarf across the neck (row 4, cols 5..=8) plus trailing tail (row 5, col 4).
        for (row, column) in [(4usize, 5usize), (4, 6), (4, 7), (4, 8), (5, 4)] {
            let lean = pose.lean * LEAN[row] * pixel;
            let dip = pose.lean * DIP[row] * pixel;
            let offset_x = (column as f32 - MIDDLE) * pixel + lean;
            let min = position
                + Vec2::new(
                    if pose.facing > 0.0 {
                        offset_x
                    } else {
                        -offset_x - pixel
                    },
                    -radius + (8 - row) as f32 * pixel + rise - dip,
                );
            rect(
                frame,
                place,
                min,
                min + Vec2::new(pixel, pixel),
                scarf,
                layer,
                1.0,
            );
        }
    }
}

/// Draws a pixel-art red-and-white Santa hat perched snugly on the duck's
/// crown, tracking `pose.facing`, `pose.lean`, and `pose.hop` on the same
/// pixel grid as [`silhouette_on_layer`].
pub(super) fn render_santa_hat(
    frame: &mut RenderFrame,
    pose: &Pose,
    layer: i32,
    place: &impl Fn(Vec2) -> Vec2,
) {
    let (position, radius) = (pose.position, pose.radius);
    let pixel = radius * PIXEL;
    let rise = pose.hop * pixel;
    let lean = pose.lean * LEAN[0] * pixel;
    let dip = pose.lean * DIP[0] * pixel;

    let trim = RenderColor::rgb(0.97, 0.97, 0.99);
    let red = RenderColor::rgb(0.88, 0.13, 0.16);
    let red_hi = RenderColor::rgb(0.97, 0.25, 0.24);
    let red_dark = RenderColor::rgb(0.68, 0.09, 0.12);

    // Coordinates are `(row_above_body_bottom, column, color)`.
    // Duck head top (`ART[0]`) sits at `y_row = 8`, cols `7..=10`.
    let pixels: [(i32, i32, RenderColor); 21] = [
        // White fluffy fur brim along the crown (`y_row = 9`).
        (9, 6, trim),
        (9, 7, trim),
        (9, 8, trim),
        (9, 9, trim),
        (9, 10, trim),
        (9, 11, trim),
        // Red cap lower tier (`y_row = 10`).
        (10, 6, red_dark),
        (10, 7, red),
        (10, 8, red),
        (10, 9, red_hi),
        (10, 10, red),
        // Red cap upper tier (`y_row = 11`).
        (11, 6, red),
        (11, 7, red),
        (11, 8, red_hi),
        (11, 9, red),
        // Crown peak & playful backward droop (`y_row = 12` & trailing tail).
        (12, 6, red),
        (12, 7, red_hi),
        (11, 5, red_dark),
        (10, 4, red_dark),
        // Fluffy dangling white pom-pom behind the head.
        (9, 3, trim),
        (9, 4, trim),
    ];

    for (y_row, column, color) in pixels {
        let offset_x = (column as f32 - MIDDLE) * pixel + lean;
        let min = position
            + Vec2::new(
                if pose.facing > 0.0 {
                    offset_x
                } else {
                    -offset_x - pixel
                },
                -radius + y_row as f32 * pixel + rise - dip,
            );
        rect(
            frame,
            place,
            min,
            min + Vec2::new(pixel, pixel),
            color,
            layer,
            1.0,
        );
    }
}

/// Exact world-space `(min, max)` rectangles of every rendered duck pixel for
/// silhouette clearance tests.
#[cfg(test)]
pub(crate) fn silhouette_rects(
    position: Vec2,
    radius: f32,
    facing: f32,
    stride: f32,
    lean: f32,
    hop: f32,
) -> Vec<(Vec2, Vec2)> {
    let pixel = radius * PIXEL;
    let rise = hop * pixel;
    let mut out = Vec::new();
    for (row, cells) in ART.into_iter().enumerate() {
        let lean_dx = lean * LEAN[row] * pixel;
        let dip = lean * DIP[row] * pixel;
        for (column, cell) in cells.bytes().enumerate() {
            if !matches!(cell, b'Y' | b'O' | b'K') {
                continue;
            }
            let offset_x = (column as f32 - MIDDLE) * pixel + lean_dx;
            let min = position
                + Vec2::new(
                    if facing > 0.0 {
                        offset_x
                    } else {
                        -offset_x - pixel
                    },
                    -radius + (8 - row) as f32 * pixel + rise - dip,
                );
            out.push((min, min + Vec2::new(pixel, pixel)));
        }
    }
    let stride_dx = stride * pixel;
    for (x, offset) in [(-2.0, stride_dx), (1.0, -stride_dx)] {
        let offset_x = x * pixel + offset;
        let min = position
            + Vec2::new(
                if facing > 0.0 {
                    offset_x
                } else {
                    -offset_x - pixel * 2.0
                },
                -radius + rise,
            );
        out.push((min, min + Vec2::new(pixel * 2.0, pixel)));
    }
    out
}

/// Rain retains this shared geometry even after the player leaves. It is drawn
/// before water, with the exact same slab heights, gaps and mirroring.
pub(super) fn shared_course(
    frame: &mut RenderFrame,
    geometry: &crate::events::duck::arena::CourseGeometry,
    opacity: f32,
) {
    let layout = geometry.layout;
    let spans = geometry.course.surfaces.iter().map(|surface| {
        let a = geometry
            .screen_position(Vec2::new(surface.start.max(0.0), 0.0))
            .x;
        let b = geometry
            .screen_position(Vec2::new(surface.end.min(geometry.width), 0.0))
            .x;
        (
            a.min(b),
            a.max(b),
            surface.bottom_y(layout.floor_y, layout.bounds_min.y),
            layout.floor_y + surface.height,
        )
    });
    course_slabs_on_layer(frame, layout, opacity, ARENA_LAYER, spans);
}

fn course_slabs_on_layer(
    frame: &mut RenderFrame,
    layout: Layout,
    opacity: f32,
    layer: i32,
    spans: impl Iterator<Item = (f32, f32, f32, f32)>,
) {
    for (left, right, bottom, top) in spans {
        floor::slab_on_layer(
            frame,
            Vec2::new(left, bottom),
            Vec2::new(right, top),
            layout,
            opacity,
            layer,
        );
    }
}

fn slab(frame: &mut RenderFrame, terrain: &ArenaTerrain, min: Vec2, max: Vec2, opacity: f32) {
    let a = terrain.render_position(min);
    let b = terrain.render_position(max);
    floor::slab(
        frame,
        Vec2::new(a.x.min(b.x), a.y),
        Vec2::new(a.x.max(b.x), b.y),
        terrain.layout,
        opacity,
    );
}

/// A rectangle between `min` and `max`, which `place` takes to the world.
fn rect(
    frame: &mut RenderFrame,
    place: &impl Fn(Vec2) -> Vec2,
    min: Vec2,
    max: Vec2,
    color: RenderColor,
    layer: i32,
    opacity: f32,
) {
    let a = place(min);
    let b = place(max);
    frame.push_primitive(
        layer,
        rectangle(
            RenderPoint::new(a.x.min(b.x), a.y),
            RenderPoint::new(a.x.max(b.x), b.y),
            RenderColor {
                a: color.a * opacity,
                ..color
            },
            None,
        ),
    );
}
