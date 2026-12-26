//! Spacewars-scale renderer for flat Spaceling training episodes
//! (steps, overhangs, real water basin, dynamic cargo crate, dwell gauge).

use engine_common::{
    Camera2, Fill, RenderCircle, RenderColor, RenderFrame, RenderLine, RenderPoint, RenderPolygon,
    RenderPrimitive, RenderText, Stroke, TextAnchor,
};
use engine_core::Vec2;
use engine_rapier::spaceling::SpacelingBalance;

use super::{
    FlatEpisode,
    courses::{ARENA_HALF_WIDTH, CEILING_Y, DECK_BOTTOM_Y},
};

const BG_SKY: RenderColor = RenderColor::rgb(0.05, 0.08, 0.13);
const WALL_FILL: RenderColor = RenderColor::rgb(0.08, 0.13, 0.20);
const DECK_FILL: RenderColor = RenderColor::rgb(0.11, 0.20, 0.29);
const DECK_TOP: RenderColor = RenderColor::rgb(0.32, 0.62, 0.72);
const OVERHANG_FILL: RenderColor = RenderColor::rgb(0.20, 0.24, 0.34);
const OVERHANG_EDGE: RenderColor = RenderColor::rgb(0.62, 0.72, 0.88);
const BOULDER_FILL: RenderColor = RenderColor::rgb(0.24, 0.26, 0.30);
const BOULDER_EDGE: RenderColor = RenderColor::rgb(0.55, 0.60, 0.66);
const WATER_FILL: RenderColor = RenderColor::rgba(0.10, 0.56, 0.84, 0.52);
const WATER_SURFACE: RenderColor = RenderColor::rgba(0.45, 0.88, 1.0, 0.90);
const CARGO_FILL: RenderColor = RenderColor::rgb(0.76, 0.52, 0.24);
const CARGO_EDGE: RenderColor = RenderColor::rgb(1.0, 0.82, 0.44);
const SUIT: RenderColor = RenderColor::rgb(1.0, 0.58, 0.23);
const LIGHT: RenderColor = RenderColor::rgb(0.88, 0.94, 0.98);
const CYAN: RenderColor = RenderColor::rgb(0.25, 0.93, 0.80);
const GOLD: RenderColor = RenderColor::rgb(1.0, 0.82, 0.28);
const GREEN: RenderColor = RenderColor::rgb(0.35, 0.92, 0.52);
const RED: RenderColor = RenderColor::rgb(1.0, 0.30, 0.30);
const FLAME: RenderColor = RenderColor::rgb(0.35, 0.88, 1.0);
const FLAME_CORE: RenderColor = RenderColor::rgb(1.0, 0.95, 0.65);
const DARK: RenderColor = RenderColor::rgb(0.07, 0.12, 0.18);
const SUIT_SCALE: f32 = 0.5;

pub(super) fn render_episode(ep: &FlatEpisode) -> RenderFrame {
    let aspect = (f32::from(ep.case.width) / f32::from(ep.case.height).max(1.0)).clamp(1.0, 2.5);
    let view_width = 2.0 * ARENA_HALF_WIDTH + 1.6;
    let view_height = (view_width / aspect).max(11.5);
    let mut frame = RenderFrame::new(Camera2::new(RenderPoint::new(0.0, 2.4), view_height));

    // Backdrop sky rectangle.
    rect(
        &mut frame,
        -10,
        -ARENA_HALF_WIDTH - 4.0,
        ARENA_HALF_WIDTH + 4.0,
        DECK_BOTTOM_Y - 4.0,
        CEILING_Y + 4.0,
        BG_SKY,
        None,
    );

    // Side walls.
    rect(
        &mut frame,
        -2,
        -ARENA_HALF_WIDTH - 2.0,
        -ARENA_HALF_WIDTH,
        DECK_BOTTOM_Y,
        CEILING_Y,
        WALL_FILL,
        Some(Stroke::new(DECK_TOP, 1.2)),
    );
    rect(
        &mut frame,
        -2,
        ARENA_HALF_WIDTH,
        ARENA_HALF_WIDTH + 2.0,
        DECK_BOTTOM_Y,
        CEILING_Y,
        WALL_FILL,
        Some(Stroke::new(DECK_TOP, 1.2)),
    );

    // Real water pool (T3).
    if let Some(w) = ep.course.water {
        rect(
            &mut frame,
            -1,
            w.x0,
            w.x1,
            w.bed_y,
            w.surface_y,
            WATER_FILL,
            None,
        );
        line(
            &mut frame,
            3,
            Vec2::new(w.x0, w.surface_y),
            Vec2::new(w.x1, w.surface_y),
            WATER_SURFACE,
            2.0,
        );
    }

    // Terrain segments with crisp top edge highlight.
    for seg in &ep.course.segments {
        rect(
            &mut frame,
            -1,
            seg.x0,
            seg.x1,
            seg.bottom_y,
            seg.top_y,
            DECK_FILL,
            Some(Stroke::new(DECK_TOP, 1.4)),
        );
        line(
            &mut frame,
            0,
            Vec2::new(seg.x0, seg.top_y),
            Vec2::new(seg.x1, seg.top_y),
            DECK_TOP,
            2.2,
        );
    }

    // Clock-style overhead beams.
    for oh in &ep.course.overhangs {
        rect(
            &mut frame,
            0,
            oh.x0,
            oh.x1,
            oh.bottom_y,
            oh.top_y,
            OVERHANG_FILL,
            Some(Stroke::new(OVERHANG_EDGE, 1.6)),
        );
    }

    // Solid boulders.
    for b in &ep.course.boulders {
        rect(
            &mut frame,
            0,
            b.x0,
            b.x1,
            b.base_y,
            b.top_y,
            BOULDER_FILL,
            Some(Stroke::new(BOULDER_EDGE, 1.6)),
        );
    }

    // T4 dynamic cargo crate & drop zone.
    if let Some(cargo) = ep.course.cargo {
        draw_beacon(&mut frame, cargo.drop_zone, GREEN, true);
        label(
            &mut frame,
            cargo.drop_zone + Vec2::new(0.0, 1.35),
            "DROP",
            GREEN,
            11.0,
        );
        if let Some(body) = ep.cargo_body
            && let Some(motion) = ep.physics.motion(body)
        {
            let h = cargo.half_size;
            let pts = [(-h, -h), (h, -h), (h, h), (-h, h)]
                .into_iter()
                .map(|(x, y)| point(motion.position + Vec2::new(x, y).rotate_radians(motion.angle)))
                .collect();
            frame.push_primitive(
                2,
                RenderPrimitive::Polygon(RenderPolygon {
                    points: pts,
                    fill: Some(Fill::new(CARGO_FILL)),
                    stroke: Some(Stroke::new(CARGO_EDGE, 1.8)),
                }),
            );
        }
    } else {
        // Entrance / Exit portal arch at start deck.
        let exit_open = ep.progress.crossings >= 1;
        let portal_color = if exit_open { GREEN } else { CYAN };
        draw_beacon(&mut frame, ep.course.entrance, portal_color, exit_open);
        if exit_open {
            label(
                &mut frame,
                ep.course.exit + Vec2::new(0.0, 1.35),
                "EXIT",
                GREEN,
                11.0,
            );
        }

        // Far waypoint beacon (active on Leg 0, dimmed once collected).
        let wp_color = if exit_open {
            RenderColor::rgb(0.26, 0.36, 0.44)
        } else {
            GOLD
        };
        draw_beacon(&mut frame, ep.course.waypoint, wp_color, !exit_open);
        if !exit_open {
            let tag = if ep.goal_is_dwell() { "HOLD" } else { "GOAL" };
            label(
                &mut frame,
                ep.course.waypoint + Vec2::new(0.0, 1.35),
                tag,
                GOLD,
                11.0,
            );
            if ep.goal_is_dwell() && ep.dwell_ticks > 0 {
                let bw = 1.6;
                let by = ep.course.waypoint.y + 0.90;
                let x0 = ep.course.waypoint.x - 0.5 * bw;
                line(
                    &mut frame,
                    6,
                    Vec2::new(x0, by),
                    Vec2::new(x0 + bw, by),
                    DARK,
                    3.2,
                );
                line(
                    &mut frame,
                    7,
                    Vec2::new(x0, by),
                    Vec2::new(x0 + bw * ep.dwell_progress(), by),
                    GREEN,
                    2.4,
                );
            }
        }
    }

    // Spaceling suit, limbs, jetpack plume, grip tether, and charge bar.
    if let Some(snap) = ep.spaceling.snapshot(&ep.physics) {
        let center = snap.motion.position;
        let angle = snap.motion.angle;
        let local = |x, y| center + (Vec2::new(x, y) * SUIT_SCALE).rotate_radians(angle);
        let suit = match snap.balance {
            SpacelingBalance::Balanced => SUIT,
            SpacelingBalance::KnockedDown => RED,
            SpacelingBalance::Recovering => GOLD,
        };

        if let Some(grip) = ep.spaceling.grip(&ep.physics) {
            line(
                &mut frame,
                4,
                local(grip.side * 0.24, 0.16),
                grip.point,
                GOLD,
                2.2,
            );
            circle(&mut frame, 5, grip.point, 0.10, GOLD);
        }

        if let Some(pack) = ep.spaceling.jetpack() {
            let tank_c = local(-ep.facing * 0.28, 0.14);
            circle(&mut frame, 1, tank_c, 0.11, LIGHT);
            if pack.active {
                let nozzle = local(-ep.facing * 0.28, -0.05);
                let tail = local(
                    -ep.facing * 0.35,
                    -0.95 - (ep.progress.tick % 3) as f32 * 0.12,
                );
                limb(&mut frame, nozzle, tail, FLAME, 0.16);
                limb(&mut frame, nozzle, nozzle.midpoint(tail), FLAME_CORE, 0.08);
            }
        }
        if ep.spaceling.jetpack().is_some() || snap.energy < 0.999 {
            let bar_w = 0.72;
            let bar_y = center.y + 0.78;
            line(
                &mut frame,
                6,
                Vec2::new(center.x - 0.5 * bar_w, bar_y),
                Vec2::new(center.x + 0.5 * bar_w, bar_y),
                DARK,
                3.2,
            );
            line(
                &mut frame,
                7,
                Vec2::new(center.x - 0.5 * bar_w, bar_y),
                Vec2::new(
                    center.x - 0.5 * bar_w + bar_w * snap.energy.clamp(0.0, 1.0),
                    bar_y,
                ),
                if snap.energy > 0.25 { FLAME } else { RED },
                2.2,
            );
        }

        let stride = if snap.balance != SpacelingBalance::Balanced {
            0.2
        } else if snap.grounded() {
            libm::sinf(ep.gait_phase) * (snap.relative_speed.abs() / ep.spec.walk_speed).min(1.0)
        } else {
            0.45
        };
        for side in [-1.0_f32, 1.0] {
            let swing = stride * side;
            let hip = local(side * 0.1, -0.15);
            let knee = local(side * 0.12 + swing * 0.18, -0.48);
            let foot = local(side * 0.12 + swing * 0.3, -0.82 + swing.abs() * 0.1);
            limb(&mut frame, hip, knee, suit, 0.13 * SUIT_SCALE);
            limb(&mut frame, knee, foot, LIGHT, 0.12 * SUIT_SCALE);
            limb(
                &mut frame,
                foot,
                foot + local(ep.facing * 0.12, 0.0) - center,
                LIGHT,
                0.13 * SUIT_SCALE,
            );
            let shoulder = local(side * 0.22, 0.32);
            limb(
                &mut frame,
                shoulder,
                local(side * 0.36 - swing * 0.12, -0.1),
                suit,
                0.12 * SUIT_SCALE,
            );
        }
        frame.push_primitive(
            2,
            RenderPrimitive::Polygon(RenderPolygon {
                points: [(-0.23, -0.2), (0.23, -0.2), (0.26, 0.4), (-0.26, 0.4)]
                    .map(|(x, y)| point(local(x, y)))
                    .to_vec(),
                fill: Some(Fill::new(suit)),
                stroke: Some(Stroke::new(LIGHT, 1.2)),
            }),
        );
        circle(&mut frame, 3, local(0.0, 0.63), 0.25 * SUIT_SCALE, LIGHT);
        circle(
            &mut frame,
            4,
            local(ep.facing * 0.1, 0.65),
            0.14 * SUIT_SCALE,
            DARK,
        );

        if let Some((shove_tick, shove_pos, shove_dir)) = ep.last_shove
            && ep.progress.tick.saturating_sub(shove_tick) < 30
        {
            circle(&mut frame, 5, shove_pos, 0.18, RED);
            line(
                &mut frame,
                5,
                shove_pos,
                shove_pos + Vec2::new(shove_dir * 1.1, 0.35),
                RED,
                2.8,
            );
        }
    }

    frame
}

fn draw_beacon(frame: &mut RenderFrame, pos: Vec2, color: RenderColor, active: bool) {
    let base_y = pos.y - 0.85;
    line(
        frame,
        1,
        Vec2::new(pos.x, base_y),
        Vec2::new(pos.x, pos.y + 0.55),
        color,
        if active { 2.4 } else { 1.4 },
    );
    frame.push_primitive(
        2,
        RenderPrimitive::Circle(RenderCircle {
            center: point(pos + Vec2::new(0.0, 0.25)),
            radius: if active { 0.42 } else { 0.28 },
            fill: Some(Fill::new(RenderColor::rgba(
                color.r,
                color.g,
                color.b,
                if active { 0.28 } else { 0.10 },
            ))),
            stroke: Some(Stroke::new(color, if active { 2.0 } else { 1.1 })),
        }),
    );
}

#[allow(clippy::too_many_arguments)]
fn rect(
    frame: &mut RenderFrame,
    layer: i32,
    x0: f32,
    x1: f32,
    y0: f32,
    y1: f32,
    fill: RenderColor,
    stroke: Option<Stroke>,
) {
    frame.push_primitive(
        layer,
        RenderPrimitive::Polygon(RenderPolygon {
            points: [
                RenderPoint::new(x0, y0),
                RenderPoint::new(x1, y0),
                RenderPoint::new(x1, y1),
                RenderPoint::new(x0, y1),
            ]
            .to_vec(),
            fill: Some(Fill::new(fill)),
            stroke,
        }),
    );
}

fn point(value: Vec2) -> RenderPoint {
    RenderPoint::new(value.x, value.y)
}

fn limb(frame: &mut RenderFrame, start: Vec2, end: Vec2, color: RenderColor, width: f32) {
    let direction = (end - start).normalized();
    let offset = Vec2::new(-direction.y, direction.x) * (width * 0.5);
    frame.push_primitive(
        1,
        RenderPrimitive::Polygon(RenderPolygon::filled(
            [start + offset, end + offset, end - offset, start - offset]
                .map(point)
                .to_vec(),
            color,
        )),
    );
    circle(frame, 1, start, width * 0.5, color);
    circle(frame, 1, end, width * 0.5, color);
}

fn circle(frame: &mut RenderFrame, layer: i32, center: Vec2, radius: f32, color: RenderColor) {
    frame.push_primitive(
        layer,
        RenderPrimitive::Circle(RenderCircle::filled(point(center), radius, color)),
    );
}

fn line(
    frame: &mut RenderFrame,
    layer: i32,
    start: Vec2,
    end: Vec2,
    color: RenderColor,
    width: f32,
) {
    frame.push_primitive(
        layer,
        RenderPrimitive::Line(RenderLine::new(
            point(start),
            point(end),
            Stroke::new(color, width),
        )),
    );
}

fn label(
    frame: &mut RenderFrame,
    position: Vec2,
    value: impl Into<String>,
    color: RenderColor,
    size: f32,
) {
    let mut text = RenderText::new(point(position), value);
    text.anchor = TextAnchor::Center;
    text.color = color;
    text.size = size;
    frame.push_primitive(10, RenderPrimitive::Text(text));
}
