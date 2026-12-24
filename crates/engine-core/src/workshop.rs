//! The same small jet in its bay, in a hand and on a sled.
use crate::{
    Vec2,
    canvas::{Canvas, strip},
};
use engine_common::RenderColor;

pub const STEEL: RenderColor = RenderColor::rgb(0.16, 0.22, 0.28);
pub const EDGE: RenderColor = RenderColor::rgb(0.72, 0.86, 0.88);
pub const BRASS: RenderColor = RenderColor::rgb(1., 0.70, 0.21);

pub fn engine(canvas: &mut impl Canvas, center: Vec2, angle: f32, half_length: f32, hot: bool) {
    // +X is the direction of thrust. The bell opens to the left.
    let at = |x, y| center + Vec2::new(x, y).rotate_radians(angle);
    let bell = -half_length;
    let tank = at(0.066, 0.);
    canvas.disc(tank, 0.114, STEEL);
    canvas.disc(tank, 0.097, RenderColor::rgb(0.87, 0.31, 0.08));
    canvas.disc(at(0.07, 0.014), 0.081, BRASS);
    strip(canvas, at(0.065, -0.11), at(0.065, 0.11), 0.033, STEEL);
    // Feed line, valve and flared nozzle.
    strip(canvas, at(-0.13, 0.), at(0.006, 0.), 0.092, STEEL);
    strip(canvas, at(-0.062, -0.07), at(-0.062, 0.086), 0.033, EDGE);
    canvas.disc(at(-0.06, 0.085), 0.031, RenderColor::rgb(0.99, 0.24, 0.10));
    canvas.polygon(
        &[
            at(bell, -0.107),
            at(-0.093, -0.043),
            at(-0.093, 0.043),
            at(bell, 0.107),
        ],
        STEEL,
    );
    strip(
        canvas,
        at(bell + 0.014, -0.106),
        at(bell + 0.014, 0.106),
        0.028,
        if hot { BRASS } else { EDGE },
    );
}

pub fn clamp(canvas: &mut impl Canvas, root: Vec2, angle: f32, engine_angle: f32, half: Vec2) {
    let axis = Vec2::from_radians(angle);
    let anchor = root - axis * 0.085;
    // An end clamp stops at the tank band. Keep the valve and
    // exhaust bell clear when the pilot turns the motor on its side.
    let end_mounted = axis.dot(Vec2::from_radians(engine_angle)).abs() > 0.9;
    let length = if end_mounted {
        half.x - 0.065
    } else {
        2. * half.y
    };
    let end = root + axis * length;
    strip(canvas, anchor, end, 0.062, STEEL);
    strip(canvas, anchor, end, 0.025, EDGE);
    canvas.disc(anchor, 0.049, STEEL);
    canvas.disc(anchor, 0.025, BRASS);
    if end_mounted {
        canvas.disc(end, 0.04, STEEL);
        canvas.disc(end, 0.019, EDGE);
    }
}

pub fn saw(canvas: &mut impl Canvas, entry: Vec2, along: Vec2, progress: f32) {
    // Saw through from the motor end, just above the casing.
    let stroke = libm::sinf(progress * 5. * std::f32::consts::TAU);
    let grip = entry - along * (0.13 + stroke * 0.055);
    let tip = entry + along * (progress * 0.5);
    strip(canvas, grip, tip, 0.052, STEEL);
    strip(canvas, grip, tip, 0.023, EDGE);
    canvas.disc(grip, 0.05, BRASS);
}
