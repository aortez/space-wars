//! New Year's Eve countdown, celebratory year reveal, and fireworks rendering.

use std::f32::consts::TAU;

use engine_common::{RenderLine, Stroke};

use super::*;
use crate::{
    events::new_year::{BurstPalette, NewYearEvent, Rocket, SkyFlash, Spark, Stage},
    fonts,
    layout::DIGIT_ORIGINS,
};

fn burst_colors(palette: BurstPalette) -> (RenderColor, RenderColor, RenderColor) {
    // `(bright_core, main_trail, ambient_glow)`
    match palette {
        BurstPalette::ChampagneGold => (
            RenderColor::rgb(1.0, 0.98, 0.84),
            RenderColor::rgb(1.0, 0.80, 0.28),
            RenderColor::rgb(1.0, 0.72, 0.20),
        ),
        BurstPalette::RubyCrimson => (
            RenderColor::rgb(1.0, 0.82, 0.84),
            RenderColor::rgb(0.98, 0.22, 0.30),
            RenderColor::rgb(0.95, 0.16, 0.24),
        ),
        BurstPalette::ElectricCyan => (
            RenderColor::rgb(0.84, 0.99, 1.0),
            RenderColor::rgb(0.18, 0.86, 1.0),
            RenderColor::rgb(0.14, 0.74, 0.98),
        ),
        BurstPalette::EmeraldMint => (
            RenderColor::rgb(0.84, 1.0, 0.88),
            RenderColor::rgb(0.22, 0.92, 0.48),
            RenderColor::rgb(0.14, 0.82, 0.38),
        ),
        BurstPalette::RoyalViolet => (
            RenderColor::rgb(0.94, 0.86, 1.0),
            RenderColor::rgb(0.72, 0.36, 1.0),
            RenderColor::rgb(0.62, 0.26, 0.98),
        ),
        BurstPalette::RoseGold => (
            RenderColor::rgb(1.0, 0.92, 0.90),
            RenderColor::rgb(1.0, 0.48, 0.62),
            RenderColor::rgb(0.98, 0.38, 0.56),
        ),
    }
}

/// Renders the custom face during the 10-second countdown (`10..1`) and the
/// celebratory 4-digit year reveal (`2027`) with smooth cross-fade back to live time.
pub(super) fn render_face(
    frame: &mut RenderFrame,
    state: &ClockState,
    event: &NewYearEvent,
    layout: Layout,
) {
    let font = state.display.font;
    let base_palette = state.palette();

    // Soft unlit face grid guides keep the clock's physical identity grounded.
    let guides = fonts::guides(font);
    for (slot, &origin_x) in DIGIT_ORIGINS.iter().enumerate() {
        for cell in guides.cells() {
            let center = Vec2::new(
                layout.face_origin.x + (origin_x + f32::from(cell.x) + 0.5) * layout.pitch,
                layout.face_origin.y + (f32::from(cell.y) + 0.5) * layout.pitch,
            );
            render_square(
                frame,
                layout.room_unit(),
                center,
                layout.pitch,
                0.0,
                0.0,
                base_palette,
            );
        }
        let _ = slot;
    }

    match event.stage {
        Stage::Countdown => render_countdown_digits(frame, font, event, layout, base_palette),
        Stage::Show => render_year_reveal(frame, state, event, layout, base_palette),
    }
}

fn render_countdown_digits(
    frame: &mut RenderFrame,
    font: engine_common::ClockFont,
    event: &NewYearEvent,
    layout: Layout,
    base_palette: DigitPalette,
) {
    let num = event.countdown_number.clamp(1, 10);
    // Warm progressively from bright champagne-silver at 10 to blazing gold at 1.
    let urgency = (10.0 - f32::from(num)) / 9.0;
    let beat = (f32::from(event.beat_tick) / 28.0).clamp(0.0, 1.0);
    let pulse = (1.0 - beat) * (1.0 - beat);

    let fill = RenderColor::rgb(
        0.92 + 0.08 * urgency,
        0.90 - 0.06 * urgency + 0.10 * pulse,
        0.74 - 0.36 * urgency + 0.22 * pulse,
    );
    let edge = RenderColor::rgb(1.0, 0.97, 0.86 + 0.14 * pulse);
    let countdown_palette = DigitPalette {
        fill,
        edge,
        unlit: base_palette.unlit,
    };

    let face_center = Vec2::new(
        layout.face_origin.x + crate::layout::FACE_WIDTH_UNITS * 0.5 * layout.pitch,
        layout.face_origin.y + 4.5 * layout.pitch,
    );

    // Expanding champagne pulse ring behind the countdown digit on each second beat.
    if beat < 1.0 {
        let ring_r = layout.pitch * (4.2 + beat * (5.5 + urgency * 3.0));
        let alpha = (1.0 - beat) * (0.28 + 0.22 * urgency);
        let ring_color = RenderColor {
            a: alpha.clamp(0.0, 0.6),
            ..RenderColor::rgb(1.0, 0.84, 0.36)
        };
        let pts: Vec<_> = (0..28)
            .map(|k| {
                let a = k as f32 * TAU / 28.0;
                RenderPoint::new(
                    face_center.x + libm::cosf(a) * ring_r,
                    face_center.y + libm::sinf(a) * ring_r,
                )
            })
            .collect();
        frame.push_primitive(
            GLOW_LAYER,
            RenderPrimitive::Polygon(RenderPolygon {
                points: pts,
                fill: None,
                stroke: Some(Stroke::new(
                    ring_color,
                    layout.pitch * (0.24 + 0.16 * pulse),
                )),
            }),
        );
    }

    // Draw `10` as two centered digits, or `9..1` as a single bold centered digit.
    let cell_pitch = layout.pitch * (if num == 10 { 1.06 } else { 1.24 } + 0.10 * pulse);
    let digits: &[u8] = if num == 10 { &[1, 0] } else { &[num] };
    let glyph_w = 6.0 * cell_pitch;
    let gap = 1.6 * cell_pitch;
    let total_w = digits.len() as f32 * glyph_w + (digits.len() - 1) as f32 * gap;
    let start_x = face_center.x - total_w * 0.5;
    let start_y = face_center.y - 4.5 * cell_pitch;

    for (idx, &d) in digits.iter().enumerate() {
        let mask = fonts::glyph(font, Some(d));
        let origin_x = start_x + idx as f32 * (glyph_w + gap);
        for cell in mask.cells() {
            let center = Vec2::new(
                origin_x + (f32::from(cell.x) + 0.5) * cell_pitch,
                start_y + (f32::from(cell.y) + 0.5) * cell_pitch,
            );
            render_square(
                frame,
                layout.room_unit(),
                center,
                cell_pitch,
                0.0,
                1.0,
                countdown_palette,
            );
        }
    }
}

fn render_year_reveal(
    frame: &mut RenderFrame,
    state: &ClockState,
    event: &NewYearEvent,
    layout: Layout,
    base_palette: DigitPalette,
) {
    let font = state.display.font;
    let blend = event.year_reveal_blend();
    let shimmer = 0.5 + 0.5 * libm::sinf(event.stage_tick as f32 * 0.22);
    let gold_palette = DigitPalette {
        fill: RenderColor::rgb(1.0, 0.87 + 0.08 * shimmer, 0.42 + 0.22 * shimmer),
        edge: RenderColor::rgb(1.0, 0.99, 0.88),
        unlit: base_palette.unlit,
    };

    let year_digits = event.year_digits();
    let live_digits = state.display.digits;

    // Cross-fade smoothly from celebratory gold `2027` back to live `00:00`.
    let show_live = 1.0 - blend;
    for (slot, &origin_x) in DIGIT_ORIGINS.iter().enumerate() {
        if blend > 0.02 {
            let mask = fonts::glyph(font, year_digits[slot]);
            for cell in mask.cells() {
                let center = Vec2::new(
                    layout.face_origin.x + (origin_x + f32::from(cell.x) + 0.5) * layout.pitch,
                    layout.face_origin.y + (f32::from(cell.y) + 0.5) * layout.pitch,
                );
                render_square(
                    frame,
                    layout.room_unit(),
                    center,
                    layout.pitch,
                    0.0,
                    blend,
                    gold_palette,
                );
            }
        }
        if show_live > 0.02 {
            let mask = fonts::glyph(font, live_digits[slot]);
            for cell in mask.cells() {
                let center = Vec2::new(
                    layout.face_origin.x + (origin_x + f32::from(cell.x) + 0.5) * layout.pitch,
                    layout.face_origin.y + (f32::from(cell.y) + 0.5) * layout.pitch,
                );
                render_square(
                    frame,
                    layout.room_unit(),
                    center,
                    layout.pitch,
                    0.0,
                    show_live,
                    base_palette,
                );
            }
        }
    }
}

/// Renders the firework flashes, climbing rockets, burst trails, and sparkles.
pub(super) fn render_fireworks(frame: &mut RenderFrame, event: &NewYearEvent, layout: Layout) {
    let floor_y = layout.floor_y;

    // 1. Subtle midnight flash wash at the instant the year turns.
    if event.midnight_flash > 0.01 {
        let wash = RenderColor {
            a: (event.midnight_flash * 0.20).clamp(0.0, 0.25),
            ..RenderColor::rgb(1.0, 0.90, 0.55)
        };
        frame.push_primitive(
            GLOW_LAYER,
            rectangle(
                RenderPoint::new(layout.bounds_min.x, floor_y),
                RenderPoint::new(layout.bounds_max.x, layout.canopy_y),
                wash,
                None,
            ),
        );
    }

    // 2. Soft radial sky flashes illuminating the dark wall behind each burst.
    for flash in &event.flashes {
        render_sky_flash(frame, *flash, floor_y);
    }

    // 3. Climbing launch rockets with bright glowing tips and amber tails.
    for rocket in &event.rockets {
        render_rocket(frame, *rocket);
    }

    // 4. Firework burst trails, glowing heads, and crackle twinkles.
    for spark in &event.sparks {
        render_spark(frame, *spark);
    }
}

fn render_sky_flash(frame: &mut RenderFrame, flash: SkyFlash, floor_y: f32) {
    let t = f32::from(flash.age) / f32::from(flash.life.max(1));
    if !(0.0..1.0).contains(&t) {
        return;
    }
    let fade = (1.0 - t) * (1.0 - t);
    let (_, _, glow_rgb) = burst_colors(flash.palette);
    for (scale, base_a) in [
        (1.00_f32, 0.022),
        (0.82, 0.028),
        (0.65, 0.036),
        (0.49, 0.048),
        (0.35, 0.064),
        (0.22, 0.085),
    ] {
        let r = flash.radius * scale * (0.65 + 0.45 * t);
        let pts: Vec<_> = (0..22)
            .map(|k| {
                let a = k as f32 * TAU / 22.0;
                RenderPoint::new(
                    flash.origin.x + libm::cosf(a) * r,
                    (flash.origin.y + libm::sinf(a) * r).max(floor_y),
                )
            })
            .collect();
        frame.push_primitive(
            GLOW_LAYER,
            RenderPrimitive::Polygon(RenderPolygon::filled(
                pts,
                RenderColor {
                    a: (base_a * fade).clamp(0.0, 0.30),
                    ..glow_rgb
                },
            )),
        );
    }
}

fn render_rocket(frame: &mut RenderFrame, rocket: Rocket) {
    let dir = rocket.pos - rocket.prev;
    let tail_end = rocket.pos - dir * 3.4;
    frame.push_primitive(
        SHOT_LAYER,
        RenderPrimitive::Line(RenderLine::new(
            RenderPoint::new(tail_end.x, tail_end.y),
            RenderPoint::new(rocket.pos.x, rocket.pos.y),
            Stroke::new(
                RenderColor {
                    a: 0.78,
                    ..RenderColor::rgb(1.0, 0.78, 0.30)
                },
                0.28,
            ),
        )),
    );
    frame.push_primitive(
        SHOT_LAYER,
        RenderPrimitive::Circle(RenderCircle::filled(
            RenderPoint::new(rocket.pos.x, rocket.pos.y),
            0.34,
            RenderColor::rgb(1.0, 0.98, 0.88),
        )),
    );
}

fn render_spark(frame: &mut RenderFrame, spark: Spark) {
    let t = f32::from(spark.age) / f32::from(spark.life.max(1));
    if !(0.0..1.0).contains(&t) {
        return;
    }
    let (core, main, _) = burst_colors(spark.palette);

    // Optional crackle strobe in the final 35% of life.
    let mut alpha = (1.0 - t) * (1.0 - t * 0.25);
    let mut tip_color = if t < 0.22 { core } else { main };
    if spark.crackle && t > 0.62 {
        let phase = (spark.age.wrapping_add(spark.seed)) % 6;
        if phase < 2 {
            tip_color = RenderColor::rgb(1.0, 0.99, 0.92);
            alpha = (alpha * 1.45).min(1.0);
        } else {
            alpha *= 0.28;
        }
    }

    // Motion-streaked ember trail (keep a silky minimum streak near burst apex).
    let delta = spark.pos - spark.prev;
    let streak = 5.2 + 3.4 * (1.0 - t);
    let trail_start = spark.pos - delta * streak;
    let trail_color = RenderColor {
        a: (alpha * 0.86).clamp(0.0, 1.0),
        ..if spark.secondary { core } else { main }
    };
    frame.push_primitive(
        SHOT_LAYER,
        RenderPrimitive::Line(RenderLine::new(
            RenderPoint::new(trail_start.x, trail_start.y),
            RenderPoint::new(spark.pos.x, spark.pos.y),
            Stroke::new(trail_color, (spark.size * 1.22).max(0.24)),
        )),
    );

    // Glowing spark head.
    let head_r = spark.size * (0.72 + 0.45 * (1.0 - t));
    frame.push_primitive(
        SHOT_LAYER,
        RenderPrimitive::Circle(RenderCircle::filled(
            RenderPoint::new(spark.pos.x, spark.pos.y),
            head_r,
            RenderColor {
                a: alpha.clamp(0.0, 1.0),
                ..tip_color
            },
        )),
    );
}
