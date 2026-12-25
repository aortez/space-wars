//! Foot placement and neck hardware in local sprite pixels, measured up
//! from the ground. Both the studio and the live visit use the same poses.

use super::{Drawing, FACE, GOLD, HOOF, LIGHT, PIXEL, RenderColor, Style, Vec2};
use libm::{cosf, sinf};
use std::f32::consts::{PI, TAU};

#[derive(Clone, Copy, Default)]
pub(super) struct Gait {
    angle: f32,
    pixels: f32,
    amount: f32,
}

impl Gait {
    pub(super) fn new(style: Style, angle: f32, amount: f32) -> Self {
        Self {
            angle,
            pixels: style.stride_length() / PIXEL,
            amount,
        }
    }

    pub(super) fn swing(self) -> f32 {
        self.amount * sinf(self.angle)
    }

    /// Diagonal pairs trot half a stride apart. On the ground the hoof
    /// travels back exactly as far as the shoulder moves forward. It comes
    /// back around in an arc, which also works in reverse.
    fn step(self, alternate: bool) -> Vec2 {
        if self.amount == 0.0 {
            return Vec2::ZERO;
        }
        let cycle = self.angle / TAU + if alternate { 0.5 } else { 0.0 };
        let travel = (cycle - cycle.round()) * self.pixels;
        let reach = 1.5;
        if travel.abs() <= reach {
            return Vec2::new(-travel * self.amount, 0.0);
        }
        let t = (travel - reach).rem_euclid(self.pixels) / (self.pixels - 2.0 * reach);
        Vec2::new(-reach * cosf(t * PI), 1.45 * sinf(t * PI).powi(3)) * self.amount
    }
}

impl Drawing<'_> {
    pub(super) fn legs(&mut self, gait: Gait, bottom: f32, tuck: f32, lift: f32) {
        let a = gait.step(false);
        let b = gait.step(true);
        // Far legs first. The forelegs start under the front edge of the
        // fleece, leaving the space beneath the throat for the bell.
        for (root, step, front, near) in [
            (4.95, b, false, false),
            (9.70, a, true, false),
            (4.0, a, false, true),
            (10.75, b, true, true),
        ] {
            // Hind feet trail the push off. The front knees fold forward,
            // hooves underneath, then reach out first to meet the ground.
            let side = if front { 1.0 } else { -1.0 };
            let reach = if front { -lift } else { lift }.max(0.0);
            let folded = Vec2::new(
                side * (3.2 * reach - if near { 0.95 } else { 0.46 }),
                1.38 + if near { 0.0 } else { 0.44 } - 1.18 * reach,
            );
            // Stagger the far hooves at rest. A running pair tracks a
            // straighter line so the two far feet never cross under the belly.
            let mut planted = step;
            if !near {
                planted.x -= side * 0.88 * (1.0 - gait.amount);
            }
            let foot = planted + (folded - planted) * tuck;
            let bend = (foot.y * 0.42
                + tuck * if front { 0.76 } else { 0.35 }
                + (3.0 - bottom).max(0.0) * 0.46)
                .min(1.36);
            let knee_x = root + foot.x * 0.43 + side * bend;
            let knee_y = foot.y + 0.82 + (bottom - foot.y - 1.08).max(0.0) * 0.47;
            let hoof_x = root + foot.x;
            let leg = if near {
                HOOF
            } else {
                RenderColor::rgb(0.32, 0.29, 0.41)
            };
            let toe = if near {
                FACE
            } else {
                RenderColor::rgb(0.19, 0.17, 0.28)
            };
            self.paint(
                (root + knee_x) * 0.5 - 0.72,
                knee_y,
                1.44,
                bottom + 1.5 - knee_y,
                leg,
            );
            self.paint(knee_x - 0.69, knee_y - 0.49, 1.38, 1.08, leg);
            self.paint(
                (knee_x + hoof_x) * 0.5 - 0.65,
                foot.y + 0.65,
                1.30,
                knee_y - foot.y - 0.5,
                leg,
            );
            let width = if near { 1.6 } else { 1.36 };
            self.paint(hoof_x - width * 0.5 + 0.08, foot.y, width, 1.0, toe);
        }
    }

    pub(super) fn bell(&mut self, bottom: f32, head: f32, swing: f32) {
        // The strap disappears under the fleece just behind the jaw.
        // Its top stays fixed while the brass and clapper swing below it.
        let strap = RenderColor::rgb(0.69, 0.23, 0.16);
        let neck = 12.25;
        let pivot = (bottom + 1.28 + head * 0.70).max(2.48);
        let y = pivot - 2.16 + swing * swing * 0.25;
        let crown = neck + swing * 0.25;
        let rim = neck + swing * 1.05;
        self.paint(neck - 0.59, pivot - 0.24, 1.18, 2.04, strap);
        self.paint(crown - 0.75, y + 1.16, 1.50, 1.0, GOLD);
        self.paint((crown + rim) * 0.5 - 0.88, y + 0.83, 1.76, 0.80, GOLD);
        self.paint(rim - 1.17, y + 0.45, 2.34, 0.69, GOLD);
        self.paint(crown - 0.62, y + 1.48, 0.67, 0.68, LIGHT);
        self.paint(
            rim + swing * 0.30 - 0.44,
            y,
            0.88,
            0.56,
            RenderColor::rgb(0.80, 0.43, 0.16),
        );
    }
}

#[cfg(test)]
mod tests;
