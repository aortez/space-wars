//! The large face breaks into a mosaic, the mosaic plays, then a wave
//! rebuilds the target glyphs. Life never supplies a physical surface.
use super::*;
use crate::{
    events::{
        EventPhase,
        life::{LifeEvent, TRANSITION},
    },
    fonts,
    meridiem::{Glyph, PIXEL_SIZE},
    presentation::effects::{blend, smoothstep},
};

pub(super) fn render(
    frame: &mut RenderFrame,
    state: &ClockState,
    event: &LifeEvent,
    layout: Layout,
) {
    let t = event.phase_tick as f32 / TRANSITION as f32;
    let opening = event.phase == EventPhase::Opening;
    let returning = event.phase == EventPhase::Reforming;
    let strength = event.strength();
    if strength < 1.0 {
        let mut room = RenderFrame::default();
        residents(&mut room, state, false);
        face(&mut room, state, event, layout, opening);
        fade_into(frame, room, 1.0 - strength);
    }
    if strength == 0.0 {
        return;
    }

    let palette = state.palette();
    let rewinding = event.phase == EventPhase::Rewinding;
    let flash = if rewinding {
        RenderColor::rgb(0.81, 0.64, 1.0)
    } else {
        RenderColor::rgb(1.0, 0.85, 0.44)
    };
    let progress = event.generation_mix();
    for (i, alive, was_alive) in event.cells() {
        let target = if returning {
            event.target.ink(i, event.phase_tick)
        } else {
            0.0
        };
        if !alive && !was_alive && target == 0.0 {
            continue;
        }
        let center = event.grid.center(i);
        // The old reading fills in from the edges toward the colon. Let it
        // settle briefly before the current reading spreads back out.
        let distance = 0.22 * center.x.abs() / layout.bounds_max.x;
        let jitter = 0.09 * ((i * 73) % 101) as f32 / 100.0;
        let delay = distance + jitter;
        let mix = if event.restoring_seed() {
            smoothstep((progress - (0.22 - distance + jitter)) * 2.0)
        } else {
            progress
        };
        let (mut size, mut color) = match (alive, was_alive) {
            (true, true) => (1.0, palette.fill),
            (true, false) if rewinding => (mix, blend(flash, palette.fill, mix)),
            (true, false) => (0.68 + 0.32 * mix, blend(flash, palette.edge, mix)),
            (false, true) => (1.0 - mix, blend(palette.fill, palette.unlit, mix)),
            (false, false) => (0.0, palette.fill),
        };
        if opening {
            let split = smoothstep((t - delay) * 3.0);
            size *= split;
            color = blend(palette.edge, palette.fill, split);
        }
        if returning {
            let gather = if event.lost_time() {
                1.0
            } else {
                smoothstep((t - delay) * 3.2)
            };
            size += (target - size) * gather;
            color = blend(palette.fill, palette.edge, gather);
            size *= strength;
        }
        if size < 0.02 {
            continue;
        }
        let half = event.grid.pitch * 0.365 * size;
        frame.push_primitive(
            ACTIVE_CELL_LAYER,
            rectangle(
                RenderPoint::new(center.x - half, center.y - half),
                RenderPoint::new(center.x + half, center.y + half),
                color,
                None,
            ),
        );
    }
}

fn face(
    frame: &mut RenderFrame,
    state: &ClockState,
    event: &LifeEvent,
    layout: Layout,
    opening: bool,
) {
    let display = if opening {
        event.original
    } else {
        state.display()
    };
    let square = |frame: &mut RenderFrame, center, brightness| {
        render_square(
            frame,
            layout.room_unit(),
            center,
            layout.pitch,
            0.0,
            brightness,
            state.palette(),
        );
    };
    for (slot, digit) in display.digits.into_iter().enumerate() {
        let glyph = fonts::glyph(display.font, digit);
        for cell in fonts::guides(display.font).cells() {
            let brightness = if opening {
                f32::from(glyph.contains(cell))
            } else {
                let offset = slot * 54 + (cell.y * 6 + cell.x) as usize;
                event
                    .target
                    .ink(event.grid.len() + offset, event.phase_tick)
            };
            square(frame, layout.slot_cell_center(slot, cell), brightness);
        }
    }
    for center in colon_centers(layout) {
        square(frame, center, f32::from(display.colon_lit));
    }
    for glyph in display.meridiem.map(Glyph::for_label).into_iter().flatten() {
        for cell in glyph.cells() {
            meridiem::pixel(
                frame,
                glyph.cell_center(layout, cell),
                layout.pitch * PIXEL_SIZE,
                0.0,
                1.0,
                state.appearance().label,
            );
        }
    }
}

// Fade the foreground only. The frame, lamps, canopy and date stay in place.
fn fade_into(frame: &mut RenderFrame, room: RenderFrame, opacity: f32) {
    for layer in room.layers {
        for mut primitive in layer.primitives {
            let (fill, stroke) = match &mut primitive {
                RenderPrimitive::Circle(c) => (&mut c.fill, &mut c.stroke),
                RenderPrimitive::Polygon(p) => (&mut p.fill, &mut p.stroke),
                RenderPrimitive::Line(l) => {
                    l.stroke.color.a *= opacity;
                    frame.push_primitive(layer.z, primitive);
                    continue;
                }
                RenderPrimitive::Text(_) => continue,
            };
            if let Some(fill) = fill {
                fill.color.a *= opacity;
            }
            if let Some(stroke) = stroke {
                stroke.color.a *= opacity;
            }
            frame.push_primitive(layer.z, primitive);
        }
    }
}
