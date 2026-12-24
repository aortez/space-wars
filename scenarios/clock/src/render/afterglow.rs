//! A quiet second reading while the face is away. Only the fade depends on
//! the event. The light follows the latest display, even if the moving pieces
//! still spell an earlier time. It creates no surfaces or sunlight occluders.

use super::*;
use crate::{
    ClockReading, ClockScenario, DisplaySnapshot,
    events::{ActiveEvent, EventPhase, explosion::REASSEMBLY_TICKS},
    fonts,
    meridiem::{Glyph, PIXEL_SIZE},
    presentation::effects::{blend, smoothstep},
    theme::Appearance,
};
use engine_common::{ClockAfterglow, ClockSettings, ClockTimeFormat};
use rand::{Rng, SeedableRng, rngs::StdRng};

// Over the scattered pieces, below visitors. Rain uses this depth for lightning.
pub(super) const LAYER: i32 = 7;

/// Draw from the event seed on admission, independently of the schedule,
/// the moving pieces and any visitors that join the event later.
pub(crate) fn random_afterglow(seed: u64) -> ClockAfterglow {
    let mut rng = StdRng::seed_from_u64(seed ^ 0x4146_5445_5247_4c4f);
    if rng.random_ratio(1, 20) {
        return ClockAfterglow::Constellations;
    }
    let common = [
        ClockAfterglow::Pinpoints,
        ClockAfterglow::Embers,
        ClockAfterglow::GhostDigits,
    ];
    common[rng.random_range(0..common.len())]
}

fn strength(event: &ActiveEvent) -> f32 {
    // Come up over half a second as the first pieces leave. On the way
    // back, keep the reading until the returning digits are close to home.
    let rise = |tick: u64| smoothstep(tick as f32 / 30.0);
    let returning =
        |tick: u64, duration: u64| smoothstep((1.0 - tick as f32 / duration as f32) * 2.0);
    match event {
        ActiveEvent::Life(life) => life.strength(),
        ActiveEvent::Falling(fall) => match fall.phase() {
            EventPhase::Reforming => returning(fall.phase_tick(), fall.reforming_ticks()),
            _ => rise(fall.phase_tick()),
        },
        ActiveEvent::Explosion(burst) | ActiveEvent::Coins(burst) => match burst.phase() {
            EventPhase::Warning | EventPhase::Minting => 0.0,
            EventPhase::Gathering => 1.0,
            EventPhase::Reforming => returning(burst.phase_tick(), REASSEMBLY_TICKS),
            _ => rise(burst.phase_tick()),
        },
        ActiveEvent::Meltdown(melt) if !melt.lab => match melt.phase() {
            EventPhase::Melting => rise(melt.tick.saturating_sub(melt.release_start())),
            EventPhase::Draining => 1.0,
            _ => melt.floor_opacity(),
        },
        _ => 0.0,
    }
}

/// The colon sits on the wall when pieces move across it. Use the event
/// phase even with Afterglow off, so the plant occluders keep their order
/// when someone switches styles.
pub(super) fn colon_behind(state: &ClockState) -> bool {
    state.display().colon_lit
        && state
            .active_event
            .as_ref()
            .is_some_and(|e| strength(e) > 0.0)
}

fn opacity(state: &ClockState) -> f32 {
    if state.config.afterglow == ClockAfterglow::Off {
        return 0.0;
    }
    state.active_event.as_ref().map_or(0.0, strength)
}

/// The colon stays in the room during these events. Bring its bright beat
/// down to a quiet pulse behind the two marks, keeping its geometry intact.
pub(super) fn colon_palette(state: &ClockState) -> DigitPalette {
    let palette = state.palette();
    let dim = 0.95 * opacity(state);
    DigitPalette {
        fill: blend(palette.fill, palette.unlit, dim),
        edge: blend(palette.edge, palette.unlit, dim),
        ..palette
    }
}

pub(super) fn render(frame: &mut RenderFrame, state: &ClockState, layout: Layout) {
    let opacity = opacity(state);
    if opacity > 0.0 {
        let digits = match &state.active_event {
            Some(ActiveEvent::Life(event)) if event.phase == EventPhase::Reforming => {
                super::life::digit_returns(event).map(|digit| 1.0 - digit.solid)
            }
            _ => [opacity; crate::DIGIT_SLOT_COUNT],
        };
        Afterglow {
            style: match state.config.afterglow {
                ClockAfterglow::Random => state.random_afterglow,
                fixed => fixed,
            },
            opacity,
            look: state.appearance(),
            tick: state.simulation_tick(),
        }
        .draw(frame, layout, state.display(), digits);
    }
}

struct Afterglow {
    style: ClockAfterglow,
    opacity: f32,
    look: Appearance,
    tick: u64,
}

impl Afterglow {
    fn draw(
        mut self,
        frame: &mut RenderFrame,
        layout: Layout,
        display: DisplaySnapshot,
        digits: [f32; crate::DIGIT_SLOT_COUNT],
    ) {
        let opacity = self.opacity;
        for (slot, digit) in display.digits.into_iter().enumerate() {
            self.opacity = digits[slot];
            if self.opacity == 0.0 {
                continue;
            }
            for cell in fonts::glyph(display.font, digit).cells() {
                let center = layout.slot_cell_center(slot, cell);
                // A stable phase per lamp, independent of which cells are lit.
                let index = slot * 54 + cell.y as usize * 6 + cell.x as usize;
                self.mark(frame, center, layout.pitch, index);
            }
        }
        self.opacity = opacity;
        for (i, center) in colon_centers(layout).into_iter().enumerate() {
            self.mark(frame, center, layout.pitch, fonts::MAX_DIGIT_CELLS + i);
        }
        // The tiny AM/PM pixels need their whole area even in a dotted style.
        for glyph in display.meridiem.map(Glyph::for_label).into_iter().flatten() {
            for cell in glyph.cells() {
                self.square(
                    frame,
                    glyph.cell_center(layout, cell),
                    layout.pitch * PIXEL_SIZE,
                    self.look.label,
                    0.50,
                );
            }
        }
    }

    fn square(
        &self,
        frame: &mut RenderFrame,
        center: Vec2,
        side: f32,
        color: RenderColor,
        alpha: f32,
    ) {
        let half = 0.5 * side;
        frame.push_primitive(
            LAYER,
            rectangle(
                RenderPoint::new(center.x - half, center.y - half),
                RenderPoint::new(center.x + half, center.y + half),
                RenderColor {
                    a: self.opacity * alpha,
                    ..color
                },
                None,
            ),
        );
    }

    fn mark(&self, frame: &mut RenderFrame, center: Vec2, pitch: f32, index: usize) {
        let ink = self.look.digits.fill;
        let point = RenderPoint::new(center.x, center.y);
        let mut dot = |radius: f32, alpha: f32| {
            frame.push_primitive(
                LAYER,
                RenderPrimitive::Circle(RenderCircle::filled(
                    point,
                    pitch * radius,
                    RenderColor {
                        a: self.opacity * alpha,
                        ..ink
                    },
                )),
            );
        };
        // Sample the simulation clock so pausing freezes the lights, and no
        // frame consumes randomness from an event.
        let pulse = |period: u64| {
            let phase = (self.tick % period + index as u64 * 47) % period;
            smoothstep(1.0 - (phase as f32 * 2.0 / period as f32 - 1.0).abs())
        };
        match self.style {
            ClockAfterglow::Off => {}
            // The menu uses Pinpoints for its fixed Random sample. In the
            // room Random has already resolved to the event's own draw.
            ClockAfterglow::Pinpoints | ClockAfterglow::Random => dot(0.105, 0.52),
            ClockAfterglow::Embers => {
                let warmth = 0.65 + 0.35 * pulse(139);
                dot(0.59, 0.048 * warmth);
                dot(0.39, 0.095 * warmth);
                dot(0.22, 0.25 * warmth);
            }
            ClockAfterglow::GhostDigits => self.square(frame, center, pitch * 0.8, ink, 0.15),
            ClockAfterglow::Constellations => {
                // Alternate guide stars with much smaller points along each
                // stroke. A few briefly catch the light at any one time.
                if (index + index / 6).is_multiple_of(2) {
                    dot(0.065, 0.35);
                } else {
                    let twinkle = smoothstep((pulse(217) - 0.93) / 0.07);
                    let r = pitch * (0.19 + 0.09 * twinkle);
                    frame.push_primitive(
                        LAYER,
                        RenderPrimitive::Polygon(RenderPolygon::filled(
                            vec![
                                RenderPoint::new(center.x, center.y - r),
                                RenderPoint::new(center.x + r * 0.72, center.y),
                                RenderPoint::new(center.x, center.y + r),
                                RenderPoint::new(center.x - r * 0.72, center.y),
                            ],
                            RenderColor {
                                a: self.opacity * (0.48 + 0.36 * twinkle),
                                ..self.look.digits.edge
                            },
                        )),
                    );
                }
            }
        }
    }
}

impl ClockScenario {
    /// A fixed sample for comparing styles in Look without starting an event.
    pub fn afterglow_preview(settings: &ClockSettings) -> RenderFrame {
        let layout = Layout::new(3.4);
        let look = Appearance::of(crate::theme::resolve(settings.theme, None));
        let mut frame = RenderFrame::new(Camera2::new(RenderPoint::ZERO, layout.pitch * 10.0));
        frame.push_primitive(
            BACKGROUND_LAYER,
            rectangle(layout.bounds_min, layout.bounds_max, BACKGROUND_COLOR, None),
        );
        let mut display = digits::snapshot(
            ClockReading::new(12, 34, 0).unwrap(),
            ClockTimeFormat::TwentyFourHour,
        );
        display.font = settings.fonts.selected;
        for slot in 0..display.digits.len() {
            for cell in fonts::guides(display.font).cells() {
                render_square(
                    &mut frame,
                    layout.room_unit(),
                    layout.slot_cell_center(slot, cell),
                    layout.pitch,
                    0.0,
                    0.0,
                    look.digits,
                );
            }
        }
        if settings.afterglow != ClockAfterglow::Off {
            Afterglow {
                style: settings.afterglow,
                opacity: 1.0,
                look,
                tick: 0,
            }
            .draw(&mut frame, layout, display, [1.0; crate::DIGIT_SLOT_COUNT]);
        }
        frame
    }
}

#[cfg(test)]
mod tests;
