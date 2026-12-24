//! All of the secondary movement follows active simulation time. The
//! renderer can draw a paused instant repeatedly without advancing it.

use super::{Gait, HALF, LIGHT, PIXEL, Pose, RenderColor, RenderFrame, Vec2, Visit, block};
use crate::events::{
    FIXED_HZ,
    sheep::{Approach, Landing, NAP, Sheep, Style},
};
use libm::sinf;
use std::f32::consts::PI;

pub(super) fn pose(visit: &Visit, sheep: &Sheep) -> Pose {
    let course = visit.course;
    let h = sheep.at.y - HALF.y - course.ground;
    let nod = sinf(sheep.stride * 0.18);
    let (chin, blink) = match (sheep.style, sheep.approach) {
        (Style::Doze, Approach::Look(left)) => {
            // Drop the nose, then open the eyes just before the startle.
            let dip = ((NAP - left) * 5.0).min(1.0).min(left * 6.0);
            (1.0 - 2.7 * dip, left > 0.19)
        }
        (Style::Cautious | Style::Peek, Approach::Look(left)) => {
            (1.35 * sinf(left * 8.0), (0.18..0.29).contains(&left))
        }
        (_, Approach::Reverse) => (1.25, false),
        (Style::Sleepy, _) if sheep.grounded => (-0.65 + nod * 0.8, nod < -0.72),
        (Style::Eager, _) => (0.55, false),
        (Style::ShowOff, _) if sheep.airborne => (0.9, false),
        _ => (0.0, false),
    };
    let spring = match sheep.style {
        Style::Eager => 1.18,
        Style::Sleepy => 0.33,
        Style::Peek => 0.94,
        _ => 0.62,
    };
    // The hooves stop first. The fleece compresses and springs back with
    // a smaller second wobble. Harder landings get a larger recoil.
    let recoil = sheep.landing.map_or(0.0, |hit| {
        let t = hit.age / 0.6;
        hit.impact * sinf(t * 5.0 * PI) * (1.0 - t).powi(2) * 1.48
    });
    Pose {
        center: sheep.at,
        facing: course.direction,
        gait: Gait::new(sheep.style, sheep.stride, sheep.stride_amount()),
        spring,
        chin,
        blink,
        bell: sheep.bell(),
        tuck: (h * 0.75).clamp(0.0, 1.0),
        lift: sheep.lift(),
        squash: sheep.gather(course) * 0.78 + recoil,
        opacity: if matches!(sheep.approach, Approach::Hidden(_)) {
            0.0
        } else {
            visit.opacity()
        },
    }
}

pub(super) fn rattle(visit: &Visit) -> f32 {
    visit.last_knock.map_or(0.0, |tick| {
        let t = ((visit.tick - tick) as f32 / (0.45 * FIXED_HZ as f32)).min(1.0);
        sinf(t * 6.0 * PI) * (1.0 - t).powi(2) * 0.24
    })
}

pub(super) fn details(frame: &mut RenderFrame, visit: &Visit, sheep: &Sheep) {
    if let Some(hit) = sheep.landing {
        dust(frame, visit, hit);
    }
    if let (Style::Doze, Approach::Look(left)) = (sheep.style, sheep.approach) {
        let nose = sheep.at + Vec2::new(HALF.x * visit.course.direction, HALF.y);
        for delay in [0.0, 0.42] {
            let t = (NAP - left - delay) / 0.85;
            if !(0.0..1.0).contains(&t) {
                continue;
            }
            let pixel = PIXEL * (0.73 + t * 0.48);
            let at = nose + Vec2::new(visit.course.direction * t * 1.8, 0.4 + t * 3.8);
            let ink = RenderColor {
                a: visit.opacity() * ((1.0 - t) * 3.0).min(1.0),
                ..LIGHT
            };
            // Keep the little Z legible whichever way the sheep faces.
            for row in 0..5 {
                let w = if row == 0 || row == 4 { 5.0 } else { 1.0 };
                let x = if w == 5.0 { -2.0 } else { row as f32 - 2.0 };
                block(
                    frame,
                    at + Vec2::new(x, row as f32) * pixel,
                    Vec2::new(w, 1.0) * pixel,
                    ink,
                );
            }
        }
    }
}

fn dust(frame: &mut RenderFrame, visit: &Visit, hit: Landing) {
    let t = hit.age / 0.48;
    if t >= 1.0 {
        return;
    }
    let ground = Vec2::new(hit.x, visit.course.ground);
    let fade = visit.opacity() * (1.0 - t * t);
    for side in [-1.0, 1.0] {
        for (distance, height, size) in [(4.2, 0.5, 1.35), (2.4, 1.25, 1.1), (6.2, 1.6, 0.6)] {
            let width = size * (0.45 + 2.6 * t) * (1.0 - t);
            let x = side * (1.8 + distance * t * hit.impact) - width * 0.5;
            let y = height * t * (2.0 - t) * hit.impact;
            let at = ground + Vec2::new(x, y);
            let shade = RenderColor {
                a: fade * 0.75,
                ..RenderColor::rgb(0.8, 0.60, 0.46)
            };
            block(frame, at, Vec2::new(width, width * 0.58), shade);
            block(
                frame,
                at + Vec2::splat(width * 0.25),
                Vec2::splat(width * 0.52),
                RenderColor {
                    a: fade * 0.82,
                    ..LIGHT
                },
            );
        }
    }
}
