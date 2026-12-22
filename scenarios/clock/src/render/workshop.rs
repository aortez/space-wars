//! The same small engine in its bay, in a hand and on a stand.
//! Follow the body and the two real joints, including if either lets go.
use super::{
    tanks::{disc, faded, polygon, strip},
    *,
};
use crate::{presentation::Bounds, stranded::Stranded};
use engine_rapier::{thruster, world::PhysicsWorld};

const STEEL: RenderColor = RenderColor::rgb(0.16, 0.22, 0.28);
const EDGE: RenderColor = RenderColor::rgb(0.72, 0.86, 0.88);
const BRASS: RenderColor = RenderColor::rgb(1., 0.70, 0.21);
const CERAMIC: RenderColor = RenderColor::rgb(0.95, 0.98, 1.);

pub(super) fn engine(
    frame: &mut RenderFrame,
    layer: i32,
    bounds: Bounds,
    center: Vec2,
    angle: f32,
    hot: bool,
) {
    // +X is the direction of thrust. The bell opens to the left.
    let at = |x, y| center + Vec2::new(x, y).rotate_radians(angle);
    let bell = -thruster::HALF.x;
    let tank = at(0.066, 0.);
    disc(frame, layer, tank, 0.114, bounds, STEEL);
    disc(
        frame,
        layer,
        tank,
        0.097,
        bounds,
        RenderColor::rgb(0.87, 0.31, 0.08),
    );
    disc(frame, layer, at(0.07, 0.014), 0.081, bounds, BRASS);
    strip(
        frame,
        layer,
        at(0.065, -0.11),
        at(0.065, 0.11),
        0.033,
        bounds,
        STEEL,
    );
    // Feed line, valve and flared nozzle.
    strip(
        frame,
        layer,
        at(-0.13, 0.),
        at(0.006, 0.),
        0.092,
        bounds,
        STEEL,
    );
    strip(
        frame,
        layer,
        at(-0.062, -0.07),
        at(-0.062, 0.086),
        0.033,
        bounds,
        EDGE,
    );
    disc(
        frame,
        layer,
        at(-0.06, 0.085),
        0.031,
        bounds,
        RenderColor::rgb(0.99, 0.24, 0.10),
    );
    polygon(
        frame,
        layer,
        vec![
            at(bell, -0.107),
            at(-0.093, -0.043),
            at(-0.093, 0.043),
            at(bell, 0.107),
        ],
        bounds,
        STEEL,
    );
    strip(
        frame,
        layer,
        at(bell + 0.014, -0.106),
        at(bell + 0.014, 0.106),
        0.028,
        bounds,
        if hot { BRASS } else { EDGE },
    );
}

fn exhaust(frame: &mut RenderFrame, bounds: Bounds, nozzle: Vec2, out: Vec2, tick: u64) {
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
        // Saw through from the motor end, just above the casing.
        let along = Vec2::X * pilot.facing;
        let stroke = libm::sinf(progress * 5. * std::f32::consts::TAU);
        let grip = entry - along * (0.13 + stroke * 0.055);
        let tip = entry + along * (progress * 0.5);
        strip(frame, layer, grip, tip, 0.052, bounds, STEEL);
        strip(frame, layer, grip, tip, 0.023, bounds, EDGE);
        disc(frame, layer, grip, 0.05, bounds, BRASS);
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
        let axis = Vec2::from_radians(angle);
        let anchor = root - axis * 0.085;
        // An end clamp stops at the tank band. Keep the valve and
        // exhaust bell clear when the pilot turns the motor on its side.
        let end_mounted = axis.dot(Vec2::from_radians(pose.angle)).abs() > 0.9;
        let length = if end_mounted {
            thruster::HALF.x - 0.065
        } else {
            2. * thruster::HALF.y
        };
        let end = root + axis * length;
        strip(frame, layer, anchor, end, 0.062, bounds, STEEL);
        strip(frame, layer, anchor, end, 0.025, bounds, EDGE);
        disc(frame, layer, anchor, 0.049, bounds, STEEL);
        disc(frame, layer, anchor, 0.025, bounds, BRASS);
        if end_mounted {
            disc(frame, layer, end, 0.04, bounds, STEEL);
            disc(frame, layer, end, 0.019, bounds, EDGE);
        }
    }
}
