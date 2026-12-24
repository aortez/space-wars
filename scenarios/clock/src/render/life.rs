//! The large face breaks into a mosaic. Stable digits settle first, then
//! the changed places carry from right to left. Neither creates a surface.
use super::*;
use crate::{
    DIGIT_SLOT_COUNT,
    events::{
        EventPhase,
        life::{LifeEvent, TRANSITION},
    },
    fonts,
    layout::DIGIT_ORIGINS,
    meridiem::{Glyph, PIXEL_SIZE},
    presentation::effects::{blend, smoothstep},
};

#[derive(Clone, Copy)]
pub(super) struct DigitReturn {
    gather: f32,
    pub solid: f32,
}

pub(super) fn digit_returns(event: &LifeEvent) -> [DigitReturn; DIGIT_SLOT_COUNT] {
    let t = event.phase_tick as f32 / TRANSITION as f32;
    let changed = event.target.changing;
    let count = changed.iter().filter(|&&v| v).count();
    std::array::from_fn(|slot| {
        if !changed[slot] || event.lost_time() {
            // With no carry, let the entire face settle in one gentle fade.
            let p = if count == 0 || event.lost_time() {
                t
            } else {
                t / 0.35
            };
            return DigitReturn {
                gather: if event.lost_time() {
                    1.0
                } else {
                    smoothstep(p * 1.8)
                },
                solid: smoothstep(p),
            };
        }
        // Give unchanged digits 700 ms. Start each successive place 140 ms
        // later, sharing the same two-second deadline even at midnight.
        let right = changed[slot + 1..].iter().filter(|&&v| v).count();
        let start = if count == DIGIT_SLOT_COUNT { 0.0 } else { 0.35 } + 0.07 * right as f32;
        let p = (t - start) / (1.0 - start);
        DigitReturn {
            gather: smoothstep(p * 1.8),
            solid: smoothstep((p - 0.4) / 0.6),
        }
    })
}

fn digit_at(layout: Layout, center: Vec2) -> Option<usize> {
    let y = (center.y - layout.face_origin.y) / layout.pitch;
    if !(0.0..9.0).contains(&y) {
        return None;
    }
    let x = (center.x - layout.face_origin.x) / layout.pitch;
    DIGIT_ORIGINS
        .iter()
        .position(|&left| (left..left + 6.0).contains(&x))
}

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
    let digits = if returning {
        digit_returns(event)
    } else {
        [DigitReturn {
            gather: 0.0,
            solid: 1.0 - strength,
        }; DIGIT_SLOT_COUNT]
    };
    if strength < 1.0 {
        let mut room = RenderFrame::default();
        residents(&mut room, state, false);
        fade_into(frame, room, 1.0 - strength);
    }
    if opening || returning {
        face(frame, state, event, layout, digits);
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
        // The old reading fills in from the edges toward the colon.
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
            let DigitReturn { gather, solid } = digit_at(layout, center)
                .map(|slot| digits[slot])
                .unwrap_or_else(|| DigitReturn {
                    gather: if event.lost_time() {
                        1.0
                    } else {
                        smoothstep((t - delay) * 3.2)
                    },
                    solid: 1.0 - strength,
                });
            size += (target - size) * gather;
            color = blend(palette.fill, palette.edge, gather * (1.0 - solid));
            size *= 1.0 - solid;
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
    digits: [DigitReturn; DIGIT_SLOT_COUNT],
) {
    let opening = event.phase == EventPhase::Opening;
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
        if digits[slot].solid == 0.0 {
            continue;
        }
        let mut part = RenderFrame::default();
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
            square(&mut part, layout.slot_cell_center(slot, cell), brightness);
        }
        fade_into(frame, part, digits[slot].solid);
    }
    if event.strength() == 1.0 {
        return;
    }
    let mut marks = RenderFrame::default();
    for center in colon_centers(layout) {
        square(&mut marks, center, f32::from(display.colon_lit));
    }
    for glyph in display.meridiem.map(Glyph::for_label).into_iter().flatten() {
        for cell in glyph.cells() {
            meridiem::pixel(
                &mut marks,
                glyph.cell_center(layout, cell),
                layout.pitch * PIXEL_SIZE,
                0.0,
                1.0,
                state.appearance().label,
            );
        }
    }
    fade_into(frame, marks, 1.0 - event.strength());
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
