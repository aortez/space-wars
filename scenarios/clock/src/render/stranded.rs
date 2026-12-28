use super::{
    tanks::{Pilot, Pose, STICK, TEAMS, faded, narrow_beam, pilot, polygon, strip, trail},
    *,
};
use crate::{
    events::{FIXED_HZ, tanks::survivor::SUIT_SCALE},
    presentation::Bounds,
    stranded::Phase,
};
use std::f32::consts::TAU;

/// How tall a planted flag's stick stands, how far down it its cloth
/// reaches, and how far out the cloth flies, in spaceling sizes.
const STICK_HEIGHT: f32 = 3.0;
const CLOTH_DROP: f32 = 1.1;
const CLOTH_REACH: f32 = 1.7;

/// The share of its suit's color a dead spaceling keeps, and the earthy
/// color the rest goes to as it turns to dirt.
const DEAD_TINT: f32 = 0.55;
const EARTH: RenderColor = RenderColor::rgb(0.36, 0.25, 0.15);

/// `color` gone `share` of the way to `to`.
fn toward(color: RenderColor, to: RenderColor, share: f32) -> RenderColor {
    let mix = |a: f32, b: f32| a + (b - a) * share;
    RenderColor {
        r: mix(color.r, to.r),
        g: mix(color.g, to.g),
        b: mix(color.b, to.b),
        a: color.a,
    }
}

/// A flag on a digit block, its stick's foot at `foot`, `raised` of the way
/// up from the block to standing: the stick, and a cloth of its side's
/// `color` out the way it `facing`, fluttering `seconds` into the run. Its
/// spaceling was `size` tall to the shoulder.
fn planted_flag(
    frame: &mut RenderFrame,
    (foot, facing, raised): (Vec2, f32, f32),
    seconds: f32,
    size: f32,
    color: RenderColor,
    bounds: Bounds,
) {
    let top = foot + Vec2::Y * (STICK_HEIGHT * size * raised);
    strip(frame, CREATURE_LAYER, foot, top, 0.16 * size, bounds, STICK);
    let out = Vec2::X * (facing * CLOTH_REACH * size * raised);
    let down = Vec2::Y * (-CLOTH_DROP * size * raised);
    let flutter = Vec2::Y * (0.1 * size * libm::sinf(seconds * TAU * 2.5));
    polygon(
        frame,
        CREATURE_LAYER,
        vec![top, top + out + down * 0.5 + flutter, top + down],
        bounds,
        color,
    );
}

/// Two flared ends of a wooden butterfly key. The long axis
/// crosses the seam, or runs through the foot into the ledge.
pub(super) fn inlay(frame: &mut RenderFrame, at: Vec2, angle: f32) {
    let axis = Vec2::from_radians(angle);
    let side = Vec2::new(-axis.y, axis.x);
    for (length, neck, tip, color) in [
        (0.098, 0.031, 0.064, RenderColor::rgb(0.29, 0.13, 0.065)),
        (0.078, 0.013, 0.040, RenderColor::rgb(1., 0.79, 0.4)),
    ] {
        for end in [at + axis * length, at - axis * length] {
            let points = [
                at - side * neck,
                end - side * tip,
                end + side * tip,
                at + side * neck,
            ];
            frame.push_primitive(
                CREATURE_LAYER,
                RenderPrimitive::Polygon(RenderPolygon::filled(
                    points.map(|p| RenderPoint::new(p.x, p.y)).to_vec(),
                    color,
                )),
            );
        }
    }
}

/// The spaceling a Tanks fight's hills left behind, and the flag one
/// planted: the flag on its block, the one the spaceling is planting, the
/// smoke its jetpack left, the beam that comes for it, and the spaceling
/// itself, standing, walking, running, planting, riding its jetpack, fading
/// as its beam lifts it out, or dead, going the color of the earth as it
/// turns to dirt. They are drawn in front of the face, at `tick` of the run.
pub(super) fn render(frame: &mut RenderFrame, state: &ClockState, layout: Layout) {
    let scene = &state.stranded;
    let tick = state.simulation_tick();
    let bounds = Bounds {
        min: Vec2::new(layout.bounds_min.x + layout.frame_width, layout.floor_y),
        max: Vec2::new(layout.bounds_max.x - layout.frame_width, layout.canopy_y),
    };
    let seconds = tick as f32 / FIXED_HZ as f32;
    if let Some(flag) = scene.flag {
        planted_flag(
            frame,
            (flag.foot, flag.facing, 1.0),
            seconds,
            SUIT_SCALE * flag.scale,
            TEAMS[flag.slot],
            bounds,
        );
    }
    let world = state.arena.world();
    let launch_bounds = Bounds {
        min: Vec2::new(bounds.min.x, layout.bounds_min.y),
        max: Vec2::new(bounds.max.x, layout.bounds_max.y + 4.0),
    };
    if let Some(world) = world {
        launch::render_scene(frame, world, scene, launch_bounds, tick);
    }
    let Some(spaceling) = &scene.spaceling else {
        return;
    };
    if let Some(world) = world {
        // A motor on a tilting panel can lie below the closed bank.
        // Follow it to the edge of the display, like its timber.
        let mut workshop_bounds = bounds;
        workshop_bounds.min.y = layout.bounds_min.y;
        workshop::render(frame, world, spaceling, workshop_bounds);
        launch::render(frame, world, spaceling, launch_bounds);
        launch::render_heavy(frame, world, spaceling, launch_bounds);
    }
    let scale = spaceling.scale;
    let color = TEAMS[spaceling.slot];
    // Dead, its suit dulls, and goes the color of the earth as it turns to
    // dirt.
    let suit = if spaceling.phase == Phase::Dead {
        toward(color, EARTH, 1.0 - DEAD_TINT * (1.0 - spaceling.fade()))
    } else {
        color
    };
    if let Some((foot, raised)) = spaceling.planting() {
        planted_flag(
            frame,
            (foot, spaceling.facing, raised),
            seconds,
            SUIT_SCALE * scale,
            color,
            bounds,
        );
    }
    let ascending = spaceling.heavy_launch.is_some();
    let trail_bounds = if spaceling.launch.is_some() || ascending || scene.recovery_drop.is_some() {
        launch_bounds
    } else {
        bounds
    };
    let pilot_bounds = if ascending { launch_bounds } else { bounds };
    trail(
        frame,
        CREATURE_LAYER,
        &spaceling.puffs,
        spaceling.age,
        scale,
        trail_bounds,
    );
    if let Some((feet, descent)) = spaceling.beam() {
        let mut beam = color;
        beam.a = 0.16 + 0.06 * libm::sinf(spaceling.age as f32 * 0.4).abs();
        narrow_beam(frame, feet, descent, beam, scale, bounds);
    }
    let pose = Pose {
        look: match (&state.active_event, spaceling.swimmer_hull()) {
            (Some(crate::events::ActiveEvent::Aquarium(aquarium)), Some((center, _))) => {
                aquarium.watch_school(center, spaceling.angle)
            }
            _ => None,
        },
        hand: spaceling.hand_pose(world),
        stride: spaceling.stride(),
        swim: (spaceling.phase == Phase::Swimming)
            .then(|| (spaceling.age - spaceling.since) as f32 / FIXED_HZ as f32),
        jet: spaceling.jet(),
        plant: spaceling.planting().map(|(_, raised)| raised),
        ..Pose::default()
    };
    pilot(
        frame,
        CREATURE_LAYER,
        Pilot {
            motion: spaceling.motion(),
            facing: spaceling.facing,
            pose,
            color: faded(suit, 1.0 - spaceling.fade()),
            scale,
        },
        pilot_bounds,
    );
}
