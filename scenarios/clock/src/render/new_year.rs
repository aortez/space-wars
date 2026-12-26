//! New Year's Eve countdown, allied-tank demolition of the outgoing year,
//! mechanical champagne-gold new year arrival, and multi-salvo fireworks rendering.

use std::f32::consts::TAU;

use engine_common::{Fill, RenderLine, Stroke};
use engine_core::tank;

use super::{
    digit_slide::clipped_cell,
    tanks::{TEAMS, canvas, disc, faded, polygon},
    *,
};
use crate::{
    events::new_year::{
        AlliedTank, BurstPalette, ExplodedShard, NewYearEvent, OldYearCell, Rocket, SkyFlash,
        SlotPresentation, SmokePuff, Spark, SparkKind, Stage, TANK_HULL_HALF, TANK_WHEEL_OFFSET_X,
        TANK_WHEEL_OFFSET_Y, TANK_WHEEL_RADIUS, TankBlast, TankShell,
    },
    fonts,
    layout::DIGIT_ORIGINS,
    presentation::Bounds,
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

fn mix_color(a: RenderColor, b: RenderColor, t: f32) -> RenderColor {
    let u = t.clamp(0.0, 1.0);
    RenderColor::rgba(
        a.r + (b.r - a.r) * u,
        a.g + (b.g - a.g) * u,
        a.b + (b.b - a.b) * u,
        a.a + (b.a - a.a) * u,
    )
}

/// Renders the custom face during the 10-second countdown (`10..1`), the
/// solid outgoing year (`2026`) being blasted apart block-by-block, and the
/// solid mechanical arrival & roll-back of the incoming year (`2027`).
pub(crate) fn render_face(
    frame: &mut RenderFrame,
    state: &ClockState,
    event: &NewYearEvent,
    layout: Layout,
) {
    let font = state.display.font;
    let base_palette = state.palette();

    // Soft unlit face grid guides keep the clock's physical identity grounded.
    let guides = fonts::guides(font);
    for &origin_x in &DIGIT_ORIGINS {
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
    }

    match event.stage {
        Stage::Countdown => render_countdown_digits(frame, font, event, layout, base_palette),
        Stage::Show => render_year_handover(frame, state, event, layout, base_palette),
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

    if beat < 1.0 {
        let ring_r = layout.pitch * (4.2 + beat * (5.5 + urgency * 3.0));
        let alpha = (1.0 - beat) * (0.28 + 0.22 * urgency);
        let ring_color = RenderColor {
            a: alpha.clamp(0.0, 0.6),
            ..RenderColor::rgb(1.0, 0.84, 0.36)
        };
        let stroke_w = layout.pitch * (0.24 + 0.16 * pulse);
        let pad = stroke_w * 0.5;
        let ring_bounds = Bounds {
            min: Vec2::new(
                layout.bounds_min.x + layout.frame_width + pad,
                layout.floor_y + pad,
            ),
            max: Vec2::new(
                layout.bounds_max.x - layout.frame_width - pad,
                layout.canopy_y - pad,
            ),
        };
        if ring_bounds.min.x < ring_bounds.max.x && ring_bounds.min.y < ring_bounds.max.y {
            let stroke = Stroke::new(ring_color, stroke_w);
            let steps = 28usize;
            let mut prev = Vec2::new(face_center.x + ring_r, face_center.y);
            for k in 1..=steps {
                let a = k as f32 * TAU / steps as f32;
                let next = Vec2::new(
                    face_center.x + libm::cosf(a) * ring_r,
                    face_center.y + libm::sinf(a) * ring_r,
                );
                if let Some((s, e)) = clip_segment(prev, next, ring_bounds) {
                    frame.push_primitive(
                        GLOW_LAYER,
                        RenderPrimitive::Line(RenderLine::new(
                            RenderPoint::new(s.x, s.y),
                            RenderPoint::new(e.x, e.y),
                            stroke,
                        )),
                    );
                }
                prev = next;
            }
        }
    }

    let room_h = (layout.canopy_y - layout.floor_y).max(layout.pitch * 9.0);
    // Keep countdown digits and their 2.4x outer glow halos strictly inside
    // ultra-wide (e.g. 4:1) room heights while staying bold on 16:9 / 4:3.
    let max_cell_pitch = (room_h / 10.6).max(layout.pitch * 0.8);
    let cell_pitch =
        (layout.pitch * (if num == 10 { 1.06 } else { 1.24 } + 0.10 * pulse)).min(max_cell_pitch);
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

fn render_year_handover(
    frame: &mut RenderFrame,
    state: &ClockState,
    event: &NewYearEvent,
    layout: Layout,
    base_palette: DigitPalette,
) {
    let font = state.display.font;
    let shimmer = 0.5 + 0.5 * libm::sinf(event.stage_tick as f32 * 0.22);
    let gold_palette = DigitPalette {
        fill: RenderColor::rgb(1.0, 0.87 + 0.08 * shimmer, 0.42 + 0.22 * shimmer),
        edge: RenderColor::rgb(1.0, 0.99, 0.88),
        unlit: base_palette.unlit,
    };

    // 1. Outgoing year (`2026`): solid vintage steel-blue blocks (shifting
    //    scorched amber near hits) that stay strictly in place until shot out.
    let cool_fill = RenderColor::rgb(0.46, 0.68, 0.86);
    let scorched_fill = RenderColor::rgb(0.96, 0.42, 0.16);
    let cool_edge = RenderColor::rgb(0.76, 0.90, 1.0);
    let scorched_edge = RenderColor::rgb(1.0, 0.84, 0.44);
    for cell in &event.old_cells {
        if !cell.alive {
            continue;
        }
        render_old_year_cell(
            frame,
            layout,
            *cell,
            DigitPalette {
                fill: mix_color(cool_fill, scorched_fill, cell.charred),
                edge: mix_color(cool_edge, scorched_edge, cell.charred),
                unlit: base_palette.unlit,
            },
        );
    }

    // 2. Celebratory single-pass Marquee banner ("2027, AHH YEAHHH!"):
    //    sweeps champagne-gold `2027` off to the left at full ink, scrolls the
    //    real Marquee ribbon once across the face during the fireworks show,
    //    and sweeps live `HH:MM` back in from the right behind its tail.
    let year_digits = event.year_digits();
    let live_digits = state.display.digits;
    if let Some(marquee) = &event.marquee {
        let face = marquee.face(layout);
        if face.ink > 0.0 {
            let room_bounds = Bounds {
                min: Vec2::new(layout.bounds_min.x + layout.frame_width, layout.floor_y),
                max: Vec2::new(layout.bounds_max.x - layout.frame_width, layout.canopy_y),
            };
            let entering_live = marquee.tick * 2 >= crate::events::marquee::MARQUEE_TICKS;
            let (digits, palette) = if entering_live {
                (live_digits, base_palette)
            } else {
                (year_digits, gold_palette)
            };
            for (slot, &origin_x) in DIGIT_ORIGINS.iter().enumerate() {
                let mask = fonts::glyph(font, digits[slot]);
                for cell in mask.cells() {
                    let center = Vec2::new(
                        layout.face_origin.x
                            + (origin_x + f32::from(cell.x) + 0.5) * layout.pitch
                            + face.offset,
                        layout.face_origin.y + (f32::from(cell.y) + 0.5) * layout.pitch,
                    );
                    render_clipped_swept_cell(frame, center, layout.pitch, room_bounds, palette);
                }
            }
            if entering_live && state.display.colon_lit {
                let colon_palette = afterglow::colon_palette(state);
                for center in colon_centers(layout) {
                    render_clipped_swept_cell(
                        frame,
                        Vec2::new(center.x + face.offset, center.y),
                        layout.pitch,
                        room_bounds,
                        colon_palette,
                    );
                }
            }
        }
        super::marquee::render(frame, marquee, layout, base_palette);
        return;
    }

    // 3. Incoming new year (`2027`) and live `HH:MM`: 100% solid full-opacity
    //    mechanical rolls clipped to the digit band (zero alpha fading!).
    for (slot, &origin_x) in DIGIT_ORIGINS.iter().enumerate() {
        match event.slot_presentation(slot) {
            SlotPresentation::DemolishingOld
            | SlotPresentation::Empty
            | SlotPresentation::Marquee => {}
            SlotPresentation::NewYearRolling { offset_pitches } => {
                let mask = fonts::glyph(font, year_digits[slot]);
                for cell in mask.cells() {
                    let center = Vec2::new(
                        layout.face_origin.x + (origin_x + f32::from(cell.x) + 0.5) * layout.pitch,
                        layout.face_origin.y
                            + (f32::from(cell.y) + 0.5 + offset_pitches) * layout.pitch,
                    );
                    clipped_cell(frame, center, layout, gold_palette);
                }
            }
            SlotPresentation::NewYearLocked => {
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
                        1.0,
                        gold_palette,
                    );
                }
            }
            SlotPresentation::Live => {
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
                        1.0,
                        base_palette,
                    );
                }
            }
        }
    }
}

fn render_clipped_swept_cell(
    frame: &mut RenderFrame,
    center: Vec2,
    pitch: f32,
    bounds: Bounds,
    palette: DigitPalette,
) {
    let half = pitch * 0.4;
    let quad = [
        center + Vec2::new(-half, -half),
        center + Vec2::new(half, -half),
        center + Vec2::new(half, half),
        center + Vec2::new(-half, half),
    ];
    let (points, count) = crate::presentation::clip_quad(quad, bounds);
    if count < 3 {
        return;
    }
    super::glow::quad(
        frame,
        quad.map(|p| RenderPoint::new(p.x, p.y)),
        palette.fill,
        Some(bounds),
    );
    frame.push_primitive(
        ACTIVE_CELL_LAYER,
        RenderPrimitive::Polygon(RenderPolygon {
            points: points[..count]
                .iter()
                .map(|p| RenderPoint::new(p.x, p.y))
                .collect(),
            fill: Some(Fill::new(palette.fill)),
            stroke: None,
        }),
    );
}

fn render_old_year_cell(
    frame: &mut RenderFrame,
    layout: Layout,
    cell: OldYearCell,
    palette: DigitPalette,
) {
    render_square(
        frame,
        layout.room_unit(),
        cell.pos,
        layout.pitch,
        0.0,
        1.0,
        palette,
    );
}

/// Renders the two allied tanks, transporter beams, shells, blasts, mid-air
/// exploded old-year shards, gunsmoke, and firework salvos.
pub(crate) fn render_fireworks(frame: &mut RenderFrame, event: &NewYearEvent, layout: Layout) {
    let floor_y = layout.floor_y;
    let bounds = Bounds {
        min: Vec2::new(layout.bounds_min.x + layout.frame_width, floor_y),
        max: Vec2::new(layout.bounds_max.x - layout.frame_width, layout.canopy_y),
    };
    let beam_bounds = Bounds {
        max: Vec2::new(bounds.max.x, layout.face_origin.y),
        ..bounds
    };

    if event.midnight_flash > 0.01 {
        let wash = RenderColor {
            a: (event.midnight_flash * 0.20).clamp(0.0, 0.25),
            ..RenderColor::rgb(1.0, 0.90, 0.55)
        };
        frame.push_primitive(
            GLOW_LAYER,
            rectangle(
                RenderPoint::new(bounds.min.x, bounds.min.y),
                RenderPoint::new(bounds.max.x, bounds.max.y),
                wash,
                None,
            ),
        );
    }

    for flash in &event.flashes {
        render_sky_flash(frame, *flash, bounds);
    }

    for tank_state in &event.tanks {
        if tank_state.visible {
            render_allied_tank(
                frame,
                *tank_state,
                floor_y,
                event.stage_tick,
                bounds,
                beam_bounds,
            );
        }
    }

    for puff in &event.smoke {
        render_smoke(frame, *puff, bounds);
    }

    for shard in &event.shards {
        render_exploded_shard(frame, *shard, bounds);
    }

    for shell in &event.shells {
        render_tank_shell(frame, *shell, bounds);
    }

    for blast in &event.blasts {
        render_tank_blast(frame, *blast, bounds);
    }

    for rocket in &event.rockets {
        render_rocket(frame, *rocket, bounds);
    }
    for spark in &event.sparks {
        render_spark(frame, *spark, bounds);
    }
}

/// Liang-Barsky line segment clip against the interior room `bounds` so
/// firework tails, fountain streams, and shockwaves never poke into the floor
/// or cabinet frame.
fn clip_segment(a: Vec2, b: Vec2, bounds: Bounds) -> Option<(Vec2, Vec2)> {
    let d = b - a;
    let mut t0 = 0.0_f32;
    let mut t1 = 1.0_f32;
    for (p, q) in [
        (-d.x, a.x - bounds.min.x),
        (d.x, bounds.max.x - a.x),
        (-d.y, a.y - bounds.min.y),
        (d.y, bounds.max.y - a.y),
    ] {
        if p.abs() <= 1e-6 {
            if q < 0.0 {
                return None;
            }
        } else {
            let t = q / p;
            if p < 0.0 {
                t0 = t0.max(t);
            } else {
                t1 = t1.min(t);
            }
            if t0 > t1 {
                return None;
            }
        }
    }
    Some((a + d * t0, a + d * t1))
}

/// Draws a filled circle fast when strictly inside `bounds`, or clips it as a
/// polygon along `floor_y` and cabinet walls when touching an edge.
fn draw_clipped_circle(
    frame: &mut RenderFrame,
    layer: i32,
    center: Vec2,
    radius: f32,
    bounds: Bounds,
    color: RenderColor,
) {
    if radius <= 0.0 || color.a <= 0.002 {
        return;
    }
    if center.x - radius >= bounds.min.x
        && center.x + radius <= bounds.max.x
        && center.y - radius >= bounds.min.y
        && center.y + radius <= bounds.max.y
    {
        frame.push_primitive(
            layer,
            RenderPrimitive::Circle(RenderCircle::filled(
                RenderPoint::new(center.x, center.y),
                radius,
                color,
            )),
        );
    } else {
        disc(frame, layer, center, radius, bounds, color);
    }
}

fn render_allied_tank(
    frame: &mut RenderFrame,
    t: AlliedTank,
    floor_y: f32,
    tick: u64,
    bounds: Bounds,
    beam_bounds: Bounds,
) {
    let center = t.center(floor_y);
    let team = TEAMS[t.slot % TEAMS.len()];
    if t.beaming {
        let mut beam = team;
        beam.a = 0.14 + 0.06 * libm::sinf(tick as f32 * 0.4).abs();
        let width = 2.1;
        polygon(
            frame,
            ARENA_LAYER,
            vec![
                Vec2::new(center.x - width, floor_y),
                Vec2::new(center.x + width, floor_y),
                Vec2::new(center.x + width, beam_bounds.max.y),
                Vec2::new(center.x - width, beam_bounds.max.y),
            ],
            beam_bounds,
            beam,
        );
    }

    let pivot = t.turret_pivot(floor_y);
    let muzzle = t.muzzle(floor_y);
    let wheels = [
        (
            center + Vec2::new(-TANK_WHEEL_OFFSET_X, TANK_WHEEL_OFFSET_Y),
            t.wheel_angle,
        ),
        (
            center + Vec2::new(TANK_WHEEL_OFFSET_X, TANK_WHEEL_OFFSET_Y),
            t.wheel_angle,
        ),
    ];
    let drawing = tank::Drawing {
        center,
        angle: 0.0,
        half_extents: TANK_HULL_HALF,
        wheels,
        wheel_radius: TANK_WHEEL_RADIUS,
        barrel: [pivot, muzzle],
        color: faded(team, t.alpha),
        frame_integrity: 1.0,
    };
    {
        let mut c = canvas(frame, ARENA_LAYER, bounds);
        drawing.hull(&mut c);
        drawing.gear(&mut c);
    }

    if t.muzzle_flash > 0 {
        let u = f32::from(t.muzzle_flash) / 4.0;
        let dir = Vec2::from_radians(t.barrel_angle);
        let flare_c = muzzle + dir * 0.55;
        draw_clipped_circle(
            frame,
            SHOT_LAYER,
            flare_c,
            0.75 * u + 0.35,
            bounds,
            RenderColor::rgba(1.0, 0.72, 0.22, 0.75 * u),
        );
        draw_clipped_circle(
            frame,
            SHOT_LAYER,
            muzzle,
            0.42 * u + 0.18,
            bounds,
            RenderColor::rgba(1.0, 0.98, 0.82, 0.95 * u),
        );
    }
}

fn inset_bounds(bounds: Bounds, pad: f32) -> Bounds {
    Bounds {
        min: Vec2::new(bounds.min.x + pad, bounds.min.y + pad),
        max: Vec2::new(bounds.max.x - pad, bounds.max.y - pad),
    }
}

fn render_tank_shell(frame: &mut RenderFrame, shell: TankShell, bounds: Bounds) {
    let delta = shell.pos - shell.prev;
    let tail = shell.pos - delta * 4.5;
    let team = TEAMS[shell.slot % TEAMS.len()];
    let stroke_w = 0.38;
    if let Some((start, end)) = clip_segment(tail, shell.pos, inset_bounds(bounds, stroke_w * 0.5))
    {
        frame.push_primitive(
            SHOT_LAYER,
            RenderPrimitive::Line(RenderLine::new(
                RenderPoint::new(start.x, start.y),
                RenderPoint::new(end.x, end.y),
                Stroke::new(RenderColor::rgba(1.0, 0.68, 0.22, 0.85), stroke_w),
            )),
        );
    }
    draw_clipped_circle(
        frame,
        SHOT_LAYER,
        shell.pos,
        0.78,
        bounds,
        faded(team, 0.32),
    );
    draw_clipped_circle(
        frame,
        SHOT_LAYER,
        shell.pos,
        0.40,
        bounds,
        RenderColor::rgb(1.0, 0.95, 0.72),
    );
}

fn render_tank_blast(frame: &mut RenderFrame, blast: TankBlast, bounds: Bounds) {
    let t = f32::from(blast.age) / f32::from(blast.life.max(1));
    if !(0.0..1.0).contains(&t) {
        return;
    }
    let inv = 1.0 - t;
    let ring_r = blast.radius * (0.35 + 1.15 * t);
    let stroke_w = 0.30 * inv + 0.10;
    let ring_stroke = Stroke::new(
        RenderColor::rgba(1.0, 0.78, 0.28, (0.72 * inv).clamp(0.0, 1.0)),
        stroke_w,
    );
    let ring_bounds = inset_bounds(bounds, stroke_w * 0.5);
    let steps = 22usize;
    let mut prev = Vec2::new(blast.origin.x + ring_r, blast.origin.y);
    for k in 1..=steps {
        let a = k as f32 * TAU / steps as f32;
        let next = Vec2::new(
            blast.origin.x + libm::cosf(a) * ring_r,
            blast.origin.y + libm::sinf(a) * ring_r,
        );
        if let Some((s, e)) = clip_segment(prev, next, ring_bounds) {
            frame.push_primitive(
                SHOT_LAYER,
                RenderPrimitive::Line(RenderLine::new(
                    RenderPoint::new(s.x, s.y),
                    RenderPoint::new(e.x, e.y),
                    ring_stroke,
                )),
            );
        }
        prev = next;
    }
    let fire_r = blast.radius * (0.52 + 0.42 * t) * libm::sqrtf(inv);
    let fire_color = mix_color(
        RenderColor::rgb(1.0, 0.84, 0.34),
        RenderColor::rgb(0.92, 0.24, 0.08),
        t,
    );
    disc(
        frame,
        SHOT_LAYER,
        blast.origin,
        fire_r,
        bounds,
        faded(fire_color, (0.82 * inv * inv).clamp(0.0, 1.0)),
    );
    if t < 0.55 {
        let core_inv = 1.0 - t / 0.55;
        disc(
            frame,
            SHOT_LAYER,
            blast.origin,
            blast.radius * 0.42 * core_inv,
            bounds,
            RenderColor::rgba(1.0, 0.97, 0.78, 0.92 * core_inv),
        );
    }
}

fn render_exploded_shard(frame: &mut RenderFrame, shard: ExplodedShard, bounds: Bounds) {
    let t = f32::from(shard.age) / f32::from(shard.life.max(1));
    if !(0.0..1.0).contains(&t) {
        return;
    }
    let fade = (1.0 - t * t).clamp(0.0, 1.0);
    let scale = 1.0 - 0.55 * t;
    let half = shard.size * 0.5 * scale;
    let cos = libm::cosf(shard.angle);
    let sin = libm::sinf(shard.angle);
    let to_world = |lx: f32, ly: f32| {
        Vec2::new(
            shard.pos.x + lx * cos - ly * sin,
            shard.pos.y + lx * sin + ly * cos,
        )
    };
    let fill = if t < 0.35 {
        mix_color(
            RenderColor::rgb(1.0, 0.96, 0.72),
            RenderColor::rgb(1.0, 0.48, 0.14),
            t / 0.35,
        )
    } else {
        mix_color(
            RenderColor::rgb(1.0, 0.48, 0.14),
            RenderColor::rgb(0.32, 0.20, 0.18),
            (t - 0.35) / 0.65,
        )
    };
    polygon(
        frame,
        SHOT_LAYER,
        vec![
            to_world(-half, -half),
            to_world(half, -half),
            to_world(half, half),
            to_world(-half, half),
        ],
        bounds,
        faded(fill, fade),
    );
}

fn render_smoke(frame: &mut RenderFrame, puff: SmokePuff, bounds: Bounds) {
    let t = f32::from(puff.age) / f32::from(puff.life.max(1));
    if !(0.0..1.0).contains(&t) {
        return;
    }
    let r = puff.radius * (0.75 + 1.15 * t);
    disc(
        frame,
        SHOT_LAYER,
        puff.pos,
        r,
        bounds,
        RenderColor::rgba(0.46, 0.44, 0.42, (0.34 * (1.0 - t)).clamp(0.0, 0.4)),
    );
}

fn render_sky_flash(frame: &mut RenderFrame, flash: SkyFlash, bounds: Bounds) {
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
        disc(
            frame,
            GLOW_LAYER,
            flash.origin,
            r,
            bounds,
            RenderColor {
                a: (base_a * fade).clamp(0.0, 0.30),
                ..glow_rgb
            },
        );
    }
}

fn render_rocket(frame: &mut RenderFrame, rocket: Rocket, bounds: Bounds) {
    let dir = rocket.pos - rocket.prev;
    let tail_end = rocket.pos - dir * 3.6;
    let stroke_w = 0.28;
    if let Some((start, end)) =
        clip_segment(tail_end, rocket.pos, inset_bounds(bounds, stroke_w * 0.5))
    {
        frame.push_primitive(
            SHOT_LAYER,
            RenderPrimitive::Line(RenderLine::new(
                RenderPoint::new(start.x, start.y),
                RenderPoint::new(end.x, end.y),
                Stroke::new(
                    RenderColor {
                        a: 0.82,
                        ..RenderColor::rgb(1.0, 0.78, 0.30)
                    },
                    stroke_w,
                ),
            )),
        );
    }
    draw_clipped_circle(
        frame,
        SHOT_LAYER,
        rocket.pos,
        0.34,
        bounds,
        RenderColor::rgb(1.0, 0.98, 0.88),
    );
}

fn render_spark(frame: &mut RenderFrame, spark: Spark, bounds: Bounds) {
    let t = f32::from(spark.age) / f32::from(spark.life.max(1));
    if !(0.0..1.0).contains(&t) {
        return;
    }
    let (core, main, _) = burst_colors(spark.palette);

    let mut alpha = match spark.kind {
        SparkKind::Willow => (1.0 - t * t) * 0.96,
        SparkKind::Glitter => (1.0 - t) * (1.0 - t * 0.15),
        SparkKind::Burst | SparkKind::Crackle => (1.0 - t) * (1.0 - t * 0.25),
    };
    let mut tip_color = if t < 0.22 { core } else { main };

    match spark.kind {
        SparkKind::Crackle if t > 0.60 => {
            let phase = (spark.age.wrapping_add(spark.seed)) % 6;
            if phase < 2 {
                tip_color = RenderColor::rgb(1.0, 0.99, 0.92);
                alpha = (alpha * 1.45).min(1.0);
            } else {
                alpha *= 0.28;
            }
        }
        SparkKind::Glitter => {
            // Twinkling falling stardust: alternates bright champagne/white flash
            // with warm ember glow as it drifts down across the sky.
            let phase = (spark.age.wrapping_add(spark.seed)) % 8;
            if phase < 3 {
                tip_color = RenderColor::rgb(1.0, 0.99, 0.90);
                alpha = (alpha * 1.25).min(1.0);
            } else if phase < 6 {
                alpha *= 0.58;
            } else {
                alpha *= 0.22;
            }
        }
        SparkKind::Willow => {
            // Molten gold cooling softly toward warm amber as streamers drape downward.
            tip_color = mix_color(core, main, (t * 1.25).clamp(0.0, 1.0));
        }
        SparkKind::Burst | SparkKind::Crackle => {}
    }

    let delta = spark.pos - spark.prev;
    let streak = match spark.kind {
        SparkKind::Willow => 8.0 + 5.2 * (1.0 - t),
        SparkKind::Glitter => 3.2 + 2.0 * (1.0 - t),
        SparkKind::Burst | SparkKind::Crackle => 5.4 + 3.6 * (1.0 - t),
    };
    let trail_start = spark.pos - delta * streak;
    let trail_color = RenderColor {
        a: (alpha
            * match spark.kind {
                SparkKind::Willow => 0.80,
                SparkKind::Glitter => 0.70,
                SparkKind::Burst | SparkKind::Crackle => 0.86,
            })
        .clamp(0.0, 1.0),
        ..if spark.secondary { core } else { main }
    };
    let stroke_w = (spark.size * 1.18).max(0.20);
    if let Some((start, end)) =
        clip_segment(trail_start, spark.pos, inset_bounds(bounds, stroke_w * 0.5))
    {
        frame.push_primitive(
            SHOT_LAYER,
            RenderPrimitive::Line(RenderLine::new(
                RenderPoint::new(start.x, start.y),
                RenderPoint::new(end.x, end.y),
                Stroke::new(trail_color, stroke_w),
            )),
        );
    }

    let head_r = spark.size
        * match spark.kind {
            SparkKind::Willow => 0.68 + 0.42 * (1.0 - t),
            SparkKind::Glitter => 0.65 + 0.45 * (1.0 - t),
            SparkKind::Burst | SparkKind::Crackle => 0.72 + 0.45 * (1.0 - t),
        };
    draw_clipped_circle(
        frame,
        SHOT_LAYER,
        spark.pos,
        head_r,
        bounds,
        RenderColor {
            a: alpha.clamp(0.0, 1.0),
            ..tip_color
        },
    );
}
