//! Curved rotating-planet Spacewars-scale renderer for unified Spaceling
//! episodes (rotating ridges, dwell bar, dynamic cargo crate, grip tether).

use engine_common::{
    Camera2, Fill, RenderCircle, RenderColor, RenderFrame, RenderLine, RenderPoint, RenderPolygon,
    RenderPrimitive, RenderText, Stroke, TextAnchor,
};
use engine_core::Vec2;
use engine_rapier::spaceling::SpacelingBalance;

use super::PlanetEpisode;

const BG_SPACE: RenderColor = RenderColor::rgb(0.04, 0.06, 0.11);
const PLANET_FILL: RenderColor = RenderColor::rgb(0.10, 0.18, 0.27);
const PLANET_RIM: RenderColor = RenderColor::rgb(0.32, 0.62, 0.72);
const BUMP_FILL: RenderColor = RenderColor::rgb(0.17, 0.28, 0.38);
const BUMP_EDGE: RenderColor = RenderColor::rgb(0.45, 0.72, 0.80);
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

pub(super) fn render_episode(ep: &PlanetEpisode) -> RenderFrame {
    let snap = ep.spaceling.snapshot(&ep.physics);
    let pos = snap.map_or_else(
        || {
            ep.course
                .world_surface_point(ep.planet_angle, ep.course.start_angle, 0.6)
        },
        |s| s.motion.position,
    );
    let up = snap.map_or_else(|| (pos - ep.course.planet.center).normalized(), |s| s.up);
    let rotation = Camera2::rotation_for_up(up.x, up.y);
    let view_height = 14.0_f32;
    let mut frame = RenderFrame::new(Camera2::with_rotation(
        RenderPoint::new(pos.x, pos.y),
        view_height,
        rotation,
    ));

    let pad = view_height * 2.5;
    rect(
        &mut frame,
        -10,
        pos.x - pad,
        pos.x + pad,
        pos.y - pad,
        pos.y + pad,
        BG_SPACE,
        None,
    );

    let r = ep.course.planet.radius;
    frame.push_primitive(
        -3,
        RenderPrimitive::Circle(RenderCircle {
            center: pt(ep.course.planet.center),
            radius: r,
            fill: Some(Fill::new(PLANET_FILL)),
            stroke: Some(Stroke::new(PLANET_RIM, 2.0)),
        }),
    );

    for i in 0..12 {
        let angle = ep.planet_angle + i as f32 * (std::f32::consts::TAU / 12.0);
        let dir = Vec2::new(libm::cosf(angle), libm::sinf(angle));
        line(
            &mut frame,
            -2,
            ep.course.planet.center + dir * (r * 0.55),
            ep.course.planet.center + dir * (r * 0.96),
            RenderColor::rgb(0.16, 0.27, 0.38),
            1.0,
        );
    }

    for bump in &ep.course.bumps {
        let world_angle = ep.planet_angle + bump.surface_angle;
        let up = Vec2::new(libm::cosf(world_angle), libm::sinf(world_angle));
        let center = ep.course.planet.center + up * bump.radial_center_distance(r);
        let rot = world_angle - std::f32::consts::FRAC_PI_2;
        let pts: Vec<RenderPoint> = bump
            .local_vertices()
            .into_iter()
            .map(|v| pt(center + v.rotate_radians(rot)))
            .collect();
        frame.push_primitive(
            -1,
            RenderPrimitive::Polygon(RenderPolygon {
                points: pts,
                fill: Some(Fill::new(BUMP_FILL)),
                stroke: Some(Stroke::new(BUMP_EDGE, 1.6)),
            }),
        );
    }

    // Beacons or T4 cargo + drop zone.
    if let Some(cargo) = ep.course.cargo {
        let drop_pos = ep
            .course
            .world_surface_point(ep.planet_angle, cargo.drop_angle, 0.65);
        draw_beacon(&mut frame, drop_pos, GREEN, true);
        if let Some(body) = ep.cargo_body
            && let Some(motion) = ep.physics.motion(body)
        {
            let h = cargo.half_size;
            let pts = [(-h, -h), (h, -h), (h, h), (-h, h)]
                .into_iter()
                .map(|(x, y)| pt(motion.position + Vec2::new(x, y).rotate_radians(motion.angle)))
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
        let start_pos = ep
            .course
            .world_surface_point(ep.planet_angle, ep.course.start_angle, 0.65);
        let waypoint_pos =
            ep.course
                .world_surface_point(ep.planet_angle, ep.course.waypoint_angle, 0.65);
        let exit_open = ep.progress.crossings >= 1;
        draw_beacon(
            &mut frame,
            start_pos,
            if exit_open { GREEN } else { CYAN },
            exit_open,
        );
        draw_beacon(
            &mut frame,
            waypoint_pos,
            if !exit_open {
                GOLD
            } else {
                RenderColor::rgb(0.28, 0.38, 0.42)
            },
            !exit_open,
        );
        if ep.goal_is_dwell() && ep.dwell_ticks > 0 {
            let up = (waypoint_pos - ep.course.planet.center).normalized();
            let right = Vec2::new(up.y, -up.x);
            let bar_c = waypoint_pos + up * 1.1;
            let hw = 0.8;
            line(
                &mut frame,
                8,
                bar_c - right * hw,
                bar_c + right * hw,
                DARK,
                3.0,
            );
            line(
                &mut frame,
                9,
                bar_c - right * hw,
                bar_c + right * (-hw + 2.0 * hw * ep.dwell_progress()),
                GREEN,
                2.4,
            );
        }
    }

    let exit_open = ep.progress.crossings >= 1;
    let goal = ep.goal();
    let to_goal = goal - pos;
    if to_goal.length() > 4.0 {
        let dir = to_goal.normalized();
        let tip = pos + dir * 2.4;
        line(
            &mut frame,
            2,
            pos + dir * 1.4,
            tip,
            if exit_open { GREEN } else { GOLD },
            1.8,
        );
        circle(
            &mut frame,
            3,
            tip,
            0.14,
            if exit_open { GREEN } else { GOLD },
        );
    }

    if let Some((tick, point, _dir)) = ep.last_shove
        && ep.progress.tick.saturating_sub(tick) < 24
    {
        frame.push_primitive(
            4,
            RenderPrimitive::Circle(RenderCircle {
                center: pt(point),
                radius: 0.55,
                fill: None,
                stroke: Some(Stroke::new(RED, 2.2)),
            }),
        );
    }

    if let Some(snap) = snap {
        let center = snap.motion.position;
        let local = |x: f32, y: f32| {
            center + (Vec2::new(x, y) * SUIT_SCALE).rotate_radians(snap.motion.angle)
        };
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
            let nozzle = local(-ep.facing * 0.26, -0.05);
            circle(&mut frame, 3, nozzle, 0.08, LIGHT);
            if pack.active {
                let tail = local(-ep.facing * 0.28, -0.82);
                line(&mut frame, 2, nozzle, tail, FLAME, 3.2);
                line(
                    &mut frame,
                    3,
                    nozzle,
                    local(-ep.facing * 0.27, -0.46),
                    FLAME_CORE,
                    1.8,
                );
            }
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
            let hip = local(side * 0.10, -0.15);
            let knee = local(side * 0.12 + swing * 0.18, -0.48);
            let foot = local(side * 0.12 + swing * 0.30, -0.82 + swing.abs() * 0.10);
            line(&mut frame, 4, hip, knee, suit, 2.2);
            line(&mut frame, 4, knee, foot, LIGHT, 2.0);
            let shoulder = local(side * 0.22, 0.32);
            let hand = local(side * 0.34, -0.05 - swing * 0.18);
            line(&mut frame, 4, shoulder, hand, suit, 1.8);
        }
        line(
            &mut frame,
            5,
            local(0.0, -0.18),
            local(0.0, 0.42),
            suit,
            4.5,
        );
        circle(&mut frame, 6, local(0.0, 0.56), 0.19, LIGHT);
        circle(&mut frame, 7, local(ep.facing * 0.07, 0.58), 0.10, DARK);

        if ep.spaceling.jetpack().is_some() || snap.energy < 0.999 {
            let up = snap.up;
            let right = Vec2::new(up.y, -up.x);
            let bar_center = center + up * 0.95;
            let half_w = 0.45;
            line(
                &mut frame,
                8,
                bar_center - right * half_w,
                bar_center + right * half_w,
                DARK,
                3.0,
            );
            line(
                &mut frame,
                9,
                bar_center - right * half_w,
                bar_center + right * (-half_w + 2.0 * half_w * snap.energy.clamp(0.0, 1.0)),
                CYAN,
                2.2,
            );
        }
    }

    let hud_pos = pos + Vec2::new(-view_height * 0.65, view_height * 0.43).rotate_radians(rotation);
    let mode_tag = if ep.course.cargo.is_some() {
        "Carry"
    } else if ep.goal_is_dwell() {
        "Hold"
    } else {
        "Reach"
    };
    frame.push_primitive(
        10,
        RenderPrimitive::Text(RenderText {
            position: pt(hud_pos),
            text: format!(
                "{} ({mode_tag}) · R={:.0}m · Leg {}/2",
                ep.course.pattern.short_label(),
                r,
                (ep.progress.crossings + 1).min(2),
            ),
            color: LIGHT,
            size: 11.0,
            anchor: TextAnchor::TopLeft,
        }),
    );

    frame
}

fn draw_beacon(frame: &mut RenderFrame, pos: Vec2, color: RenderColor, active: bool) {
    frame.push_primitive(
        2,
        RenderPrimitive::Circle(RenderCircle {
            center: pt(pos),
            radius: if active { 0.72 } else { 0.48 },
            fill: None,
            stroke: Some(Stroke::new(color, if active { 2.4 } else { 1.4 })),
        }),
    );
    if active {
        circle(frame, 3, pos, 0.18, color);
    }
}

fn pt(v: Vec2) -> RenderPoint {
    RenderPoint::new(v.x, v.y)
}

fn circle(frame: &mut RenderFrame, layer: i32, center: Vec2, radius: f32, color: RenderColor) {
    frame.push_primitive(
        layer,
        RenderPrimitive::Circle(RenderCircle {
            center: pt(center),
            radius,
            fill: Some(Fill::new(color)),
            stroke: None,
        }),
    );
}

fn line(frame: &mut RenderFrame, layer: i32, a: Vec2, b: Vec2, color: RenderColor, width: f32) {
    frame.push_primitive(
        layer,
        RenderPrimitive::Line(RenderLine {
            start: pt(a),
            end: pt(b),
            stroke: Stroke::new(color, width),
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
    color: RenderColor,
    stroke: Option<Stroke>,
) {
    frame.push_primitive(
        layer,
        RenderPrimitive::Polygon(RenderPolygon {
            points: vec![
                RenderPoint::new(x0, y0),
                RenderPoint::new(x1, y0),
                RenderPoint::new(x1, y1),
                RenderPoint::new(x0, y1),
            ],
            fill: Some(Fill::new(color)),
            stroke,
        }),
    );
}
