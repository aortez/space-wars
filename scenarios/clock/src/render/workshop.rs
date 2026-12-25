//! The same small engine in its bay, in a hand and on a stand.
//! Follow the body and the two real joints, including if either lets go.
use super::{
    tanks::{canvas, disc, faded, polygon, strip},
    *,
};
use crate::{presentation::Bounds, stranded::Stranded};
use engine_rapier::{thruster, world::PhysicsWorld};

use engine_core::workshop::{self as tools, BRASS, EDGE, STEEL};

const CERAMIC: RenderColor = RenderColor::rgb(0.95, 0.98, 1.);

pub(super) fn engine(
    frame: &mut RenderFrame,
    layer: i32,
    bounds: Bounds,
    center: Vec2,
    angle: f32,
    hot: bool,
) {
    tools::engine(
        &mut canvas(frame, layer, bounds),
        center,
        angle,
        thruster::HALF.x,
        hot,
    );
}

pub(super) fn exhaust(frame: &mut RenderFrame, bounds: Bounds, nozzle: Vec2, out: Vec2, tick: u64) {
    let t = tick as f32;
    let across = Vec2::new(-out.y, out.x);
    let height =
        thruster::EXHAUST_LENGTH * (0.83 + 0.09 * libm::sinf(t * 1.6) + 0.05 * libm::cosf(t * 2.7));
    let sway = 0.034 * libm::sinf(t * 1.37);
    let at = |x, y| nozzle + out * (height * y) + across * (x + sway * y);
    for (width, length, color) in [
        (0.11, 1., faded(RenderColor::rgb(0.15, 0.57, 1.), 0.34)),
        (0.095, 0.92, RenderColor::rgb(0.12, 0.74, 1.)),
        (0.069, 0.68, RenderColor::rgb(0.51, 0.97, 1.)),
        (0.047, 0.44, CERAMIC),
    ] {
        polygon(
            frame,
            CREATURE_LAYER,
            vec![
                at(-width * 0.7, 0.),
                at(-width, 0.18 * length),
                at(0., length),
                at(width, 0.18 * length),
                at(width * 0.7, 0.),
            ],
            bounds,
            color,
        );
    }
}

pub(super) fn render(
    frame: &mut RenderFrame,
    world: &PhysicsWorld,
    pilot: &Stranded,
    bounds: Bounds,
) {
    let Some(shop) = &pilot.workshop else {
        return;
    };
    let layer = CREATURE_LAYER;
    if let Some((entry, progress)) = shop.saw_progress() {
        tools::saw(
            &mut canvas(frame, layer, bounds),
            entry,
            Vec2::X * pilot.facing,
            progress,
        );
    }
    if let Some(stand) = shop.stand
        && let Some((foot, _)) = world.connection_pose(stand.foot)
        && let Some(head) = stand.peg_head(world)
    {
        strip(frame, layer, foot, head, 0.09, bounds, STEEL);
        strip(frame, layer, foot, head, 0.052, bounds, BRASS);
        disc(frame, layer, head, 0.067, bounds, STEEL);
        disc(frame, layer, head, 0.04, bounds, EDGE);
    }
    let Some(pose) = world.motion(shop.jet.body()) else {
        return;
    };
    let hot = shop
        .last_pulse
        .is_some_and(|tick| pilot.age.saturating_sub(tick) < 30);
    if shop.last_pulse == Some(pilot.age) {
        let out = -Vec2::from_radians(pose.angle);
        exhaust(
            frame,
            bounds,
            pose.position + out * thruster::HALF.x,
            out,
            shop.fired,
        );
    }
    engine(frame, layer, bounds, pose.position, pose.angle, hot);
    if let Some(stand) = shop.stand
        && let Some((root, angle)) = world.connection_pose(stand.clamp)
    {
        tools::clamp(
            &mut canvas(frame, layer, bounds),
            root,
            angle,
            pose.angle,
            thruster::HALF,
        );
    }
}
