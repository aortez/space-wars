//! Reels drawn as travelling cells clipped to their own slot, then a chase over
//! the settled reading. Nothing is faded into place: a slot only ever shows
//! glyphs on their way through it, and the dim anchors stay put behind them.

use engine_common::RenderFrame;
use engine_core::Vec2;

use crate::{
    DIGIT_SLOT_COUNT, DigitPalette,
    events::slot_machine::{LOCK_STOP, STOP_PITCH, SlotMachineEvent},
    layout::Layout,
    presentation::content::Content,
};

pub(super) fn render(
    frame: &mut RenderFrame,
    event: &SlotMachineEvent,
    layout: Layout,
    palette: DigitPalette,
) {
    // The anchors are the substrate and never move, exactly as a fall or an
    // explosion leaves them.
    let guides = crate::fonts::guides(event.font());
    for slot in 0..DIGIT_SLOT_COUNT {
        for cell in guides.cells() {
            super::render_square(
                frame,
                layout.room_unit(),
                layout.slot_cell_center(slot, cell),
                layout.pitch,
                0.0,
                0.0,
                palette,
            );
        }
    }
    if event.paying_out() {
        payout(frame, event, layout, palette);
        return;
    }
    let [lower, upper] = layout.digit_band();
    for slot in 0..DIGIT_SLOT_COUNT {
        let travel = event.travel(slot);
        let first = travel.floor() as u32;
        // A slot window is one glyph tall, so at most the glyph leaving it and
        // the one arriving are ever visible.
        for index in first..=(first + 1).min(LOCK_STOP) {
            let offset = Vec2::new(0.0, (index as f32 - travel) * STOP_PITCH * layout.pitch);
            for cell in event.glyph(slot, index).cells() {
                let at = layout.slot_cell_center(slot, cell) + offset;
                // Only a cell straddling the band's edge needs the clipped path,
                // which costs an extra primitive and trades its stroke for two
                // rectangles. The interior of a reel is most of it, so the
                // ordinary cell is both cheaper and better drawn.
                let half = layout.pitch * 0.4;
                if at.y - half < lower || at.y + half > upper {
                    super::digit_slide::clipped_cell(frame, at, layout, palette);
                } else {
                    super::render_square(
                        frame,
                        layout.room_unit(),
                        at,
                        layout.pitch,
                        0.0,
                        1.0,
                        palette,
                    );
                }
            }
        }
    }
}

/// The reading the reels landed on, lit by the chase the Marquee already uses.
/// The cells sit at their resting places with their own brightness sampled per
/// cell, which is a lighting pattern rather than the reading being put out.
fn payout(frame: &mut RenderFrame, event: &SlotMachineEvent, layout: Layout, base: DigitPalette) {
    let content = Content::clock(event.settled());
    for cell in &content.cells {
        // The colon and the label follow live time and are drawn by the ordinary
        // face, so only the digit groups pay out.
        if usize::from(cell.group) >= DIGIT_SLOT_COUNT {
            continue;
        }
        let (palette, brightness) = event.payout_light(base, *cell);
        super::render_square(
            frame,
            layout.room_unit(),
            Vec2::new(
                layout.face_origin.x + cell.center.x * layout.pitch,
                layout.face_origin.y + cell.center.y * layout.pitch,
            ),
            layout.pitch,
            0.0,
            brightness,
            palette,
        );
    }
}
