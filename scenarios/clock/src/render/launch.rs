//! Draw the elevated timber launch trestle, pegged cradle guides, live
//! refillable propellant tank, workshop floorboards, salvaged pod thruster,
//! and blazing ascent plume all the way past the Clock digits and out the top
//! of the frame.
use super::{
    tanks::{canvas, disc, polygon, strip},
    workshop, *,
};
use crate::{
    presentation::Bounds,
    stranded::{
        Stranded,
        launch::{LEFT_TRESTLE_PARTS, RIGHT_TRESTLE_PARTS},
    },
};
use engine_core::workshop::{self as tools, BRASS, EDGE, STEEL};
use engine_rapier::{
    thruster::{self, tank},
    tree::LooseWood,
    world::PhysicsWorld,
};

const TIMBER_BODY: RenderColor = RenderColor::rgb(0.47, 0.30, 0.16);
const TIMBER_TRIM: RenderColor = RenderColor::rgb(0.32, 0.19, 0.09);
const BOARD_BODY: RenderColor = RenderColor::rgb(0.62, 0.43, 0.24);
const TANK_SHELL: RenderColor = RenderColor::rgb(0.36, 0.42, 0.48);
const TANK_WINDOW: RenderColor = RenderColor::rgb(0.10, 0.14, 0.18);
const FUEL_CYAN: RenderColor = RenderColor::rgb(0.24, 0.90, 0.88);
const AMBER: RenderColor = RenderColor::rgb(1.0, 0.78, 0.25);

fn draw_box(
    frame: &mut RenderFrame,
    bounds: Bounds,
    center: Vec2,
    angle: f32,
    half: Vec2,
    fill: RenderColor,
    trim: Option<RenderColor>,
) {
    let corners = [
        Vec2::new(-half.x, -half.y),
        Vec2::new(half.x, -half.y),
        Vec2::new(half.x, half.y),
        Vec2::new(-half.x, half.y),
    ]
    .map(|local| center + local.rotate_radians(angle));
    if let Some(border) = trim {
        polygon(frame, CREATURE_LAYER, corners.to_vec(), bounds, border);
        let inset = Vec2::new(
            (half.x - 0.025).max(half.x * 0.65),
            (half.y - 0.025).max(half.y * 0.65),
        );
        let inner = [
            Vec2::new(-inset.x, -inset.y),
            Vec2::new(inset.x, -inset.y),
            Vec2::new(inset.x, inset.y),
            Vec2::new(-inset.x, inset.y),
        ]
        .map(|local| center + local.rotate_radians(angle));
        polygon(frame, CREATURE_LAYER, inner.to_vec(), bounds, fill);
    } else {
        polygon(frame, CREATURE_LAYER, corners.to_vec(), bounds, fill);
    }
}

fn draw_timber(
    frame: &mut RenderFrame,
    world: &PhysicsWorld,
    bounds: Bounds,
    wood: LooseWood,
    fill: RenderColor,
) {
    let Some(pose) = world.motion(wood.body) else {
        return;
    };
    draw_box(
        frame,
        bounds,
        pose.position,
        pose.angle,
        wood.half,
        fill,
        Some(TIMBER_TRIM),
    );
}

fn draw_bolt(frame: &mut RenderFrame, bounds: Bounds, at: Vec2, angle: f32, length: f32) {
    let axis = Vec2::from_radians(angle);
    let foot = at - axis * (length * 0.5);
    let head = at + axis * (length * 0.5);
    strip(frame, CREATURE_LAYER, foot, head, 0.08, bounds, STEEL);
    strip(frame, CREATURE_LAYER, foot, head, 0.045, bounds, BRASS);
    disc(frame, CREATURE_LAYER, head, 0.055, bounds, STEEL);
    disc(frame, CREATURE_LAYER, head, 0.032, bounds, EDGE);
}

pub(super) fn render(
    frame: &mut RenderFrame,
    world: &PhysicsWorld,
    pilot: &Stranded,
    bounds: Bounds,
) {
    let layer = CREATURE_LAYER;
    if let Some(prep) = &pilot.launch_prep {
        if let Some((entry, progress)) = prep.saw_progress() {
            tools::saw(
                &mut canvas(frame, layer, bounds),
                entry,
                Vec2::X * pilot.facing,
                progress,
            );
        }
        if let Some((foot, _)) = world.connection_pose(prep.stand.foot)
            && let Some(head) = prep.stand.peg_head(world)
        {
            strip(frame, layer, foot, head, 0.09, bounds, STEEL);
            strip(frame, layer, foot, head, 0.052, bounds, BRASS);
            disc(frame, layer, head, 0.067, bounds, STEEL);
            disc(frame, layer, head, 0.04, bounds, EDGE);
        }
        if let Some(pose) = world.motion(prep.jet.body()) {
            workshop::engine(frame, layer, bounds, pose.position, pose.angle, false);
            if let Some((root, angle)) = world.connection_pose(prep.stand.clamp) {
                tools::clamp(
                    &mut canvas(frame, layer, bounds),
                    root,
                    angle,
                    pose.angle,
                    thruster::HALF,
                );
            }
        }
        return;
    }
    let Some(pad) = &pilot.launch else {
        return;
    };

    // 1. Compound timber trestle bents (piers + split deck sills), cheek, and cradle guides.
    if let Some(pose) = world.motion(pad.trestles[0]) {
        for &(offset, half) in &LEFT_TRESTLE_PARTS {
            draw_box(
                frame,
                bounds,
                pose.position + offset.rotate_radians(pose.angle),
                pose.angle,
                half,
                TIMBER_BODY,
                Some(TIMBER_TRIM),
            );
        }
    }
    if let Some(pose) = world.motion(pad.trestles[1]) {
        for &(offset, half) in &RIGHT_TRESTLE_PARTS {
            draw_box(
                frame,
                bounds,
                pose.position + offset.rotate_radians(pose.angle),
                pose.angle,
                half,
                TIMBER_BODY,
                Some(TIMBER_TRIM),
            );
        }
    }
    draw_timber(frame, world, bounds, pad.cheek, TIMBER_BODY);
    for guide in pad.cradle.guides {
        draw_timber(frame, world, bounds, guide.timber, BOARD_BODY);
    }

    // 2. Structural floor bolts and pegged guide pins.
    for pin in pad.trestle_pins {
        if let Some((root, angle)) = world.connection_pose(pin) {
            draw_bolt(frame, bounds, root, angle, 0.24);
        }
    }
    for guide in pad.cradle.guides {
        if let Some((root, angle)) = world.connection_pose(guide.foot) {
            draw_bolt(frame, bounds, root, angle, 0.24);
        }
    }

    // 3. Remaining loose workshop floorboards staged on the loading deck.
    for &board in &pad.feedstock {
        draw_timber(frame, world, bounds, board, BOARD_BODY);
    }

    // 4. PropellantTank with live cyan fuel sight-glass (follows the rocket up!).
    if let Some(pose) = world.motion(pad.tank.body()) {
        draw_box(
            frame,
            bounds,
            pose.position,
            pose.angle,
            tank::HALF,
            TANK_SHELL,
            Some(EDGE),
        );
        let up = Vec2::from_radians(pose.angle);
        let across = Vec2::new(-up.y, up.x);
        // Brass end collars.
        for sign in [-1.0_f32, 1.0] {
            let cap = pose.position + up * (sign * (tank::HALF.x - 0.025));
            strip(
                frame,
                layer,
                cap - across * (tank::HALF.y - 0.01),
                cap + across * (tank::HALF.y - 0.01),
                0.04,
                bounds,
                BRASS,
            );
        }
        // Sight-glass slot + live fuel column.
        let glass_half = Vec2::new(tank::HALF.x * 0.62, tank::HALF.y * 0.40);
        draw_box(
            frame,
            bounds,
            pose.position,
            pose.angle,
            glass_half,
            TANK_WINDOW,
            None,
        );
        let fill = (pad.tank.fuel() / pad.tank.capacity()).clamp(0.0, 1.0);
        if fill > 0.01 {
            let filled_half_x = glass_half.x * fill;
            let fill_center = pose.position - up * (glass_half.x - filled_half_x);
            draw_box(
                frame,
                bounds,
                fill_center,
                pose.angle,
                Vec2::new(filled_half_x, glass_half.y * 0.78),
                FUEL_CYAN,
                None,
            );
        }
    }

    // 5. Salvaged pod thruster + blazing exhaust plume + nose clamp.
    if let Some(pose) = world.motion(pad.jet.body()) {
        let hot = pad
            .last_pulse
            .is_some_and(|tick| pilot.age.saturating_sub(tick) < 45);
        if pad.firing || pad.last_pulse == Some(pilot.age) {
            let out = -Vec2::from_radians(pose.angle);
            workshop::exhaust(
                frame,
                bounds,
                pose.position + out * thruster::HALF.x,
                out,
                pad.fired,
            );
        }
        workshop::engine(frame, layer, bounds, pose.position, pose.angle, hot);
        if let Some((root, angle)) = world.connection_pose(pad.cradle.clamp) {
            tools::clamp(
                &mut canvas(frame, layer, bounds),
                root,
                angle,
                pose.angle,
                thruster::HALF,
            );
        }
    }

    // 6. Active tool work progress indicator at the pilot's hand.
    if let Some(hand) = pad.tool.hand() {
        let progress = pad.tool.progress().clamp(0.0, 1.0);
        let color = if pad.tool.pressing_fuel() {
            FUEL_CYAN
        } else {
            AMBER
        };
        disc(frame, layer, hand, 0.06 + 0.05 * progress, bounds, color);
    }
}
