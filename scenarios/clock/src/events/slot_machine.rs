//! Four number wheels turn twice in the face's font and lock left to right
//! onto the live reading. The tick determines each wheel's position, so a
//! paused or replayed event cannot drift.
//!
//! The face's own surfaces ride the opening glyph out of each slot and are
//! retired as each cell leaves it. The glyph a reel locks on is new surfaces
//! from when its frame reaches the window. The frames between are texture and
//! carry nothing.

use engine_common::{ClockFont, ClockSlotMachinePhase, ClockSlotMachineState};
use engine_core::Vec2;

use crate::{
    DASH, DIGIT_SLOT_COUNT, DigitPalette, DisplaySnapshot, GridCell,
    digit_surfaces::{
        GRID_CELLS, Glyph, Retirement, SlotIds, SurfaceId, SurfaceLedger, SurfacePose,
        SurfaceSource, bit,
    },
    fonts::CellMask,
    layout::{FACE_HEIGHT_UNITS, Layout},
    presentation::{
        content::{CLOCK_BOUNDS, Cell, Content},
        effects::Lighting,
    },
};

pub const SPIN_UP_TICKS: u64 = 60;
pub const SPINNING_TICKS: u64 = 120;
pub const DECELERATION_TICKS: u64 = 24;
/// Each slot begins stopping this long after the one on its left, so the lock
/// order is the thing that actually reads as a slot machine.
pub const LOCK_STAGGER_TICKS: u64 = 22;
pub const PAYOUT_TICKS: u64 = 30;
const DIGITS_PER_TURN: u32 = 10;
pub(crate) const LOCK_STOP: u32 = 2 * DIGITS_PER_TURN;
/// One unlit row separates neighboring digits on the strip. The window
/// remains one digit tall.
pub(crate) const STOP_PITCH: f32 = FACE_HEIGHT_UNITS + 1.0;
/// `Lighting::Chase` advances 0.45 of its trail a second, a clock path spans one
/// unit, and each slot sits a further tenth behind the one on its left. Carrying
/// the head that whole distance across the payout lights every cell once.
const PAYOUT_SWEEP: f32 = 1.0 + 0.1 * (DIGIT_SLOT_COUNT as f32 - 1.0);
const CHASE_RATE: f32 = 0.45;
pub const SLOT_MACHINE_TICKS: u64 = SPIN_UP_TICKS
    + SPINNING_TICKS
    + LOCK_STAGGER_TICKS * (DIGIT_SLOT_COUNT as u64 - 1)
    + DECELERATION_TICKS
    + PAYOUT_TICKS;

pub(crate) struct SlotMachineEvent {
    pub tick: u64,
    opening: DisplaySnapshot,
    display: DisplaySnapshot,
    /// The digit a slot settled on, which a later reading cannot move. Blank is
    /// a real outcome in 12-hour mode, hence the inner option.
    locked: [Option<Option<u8>>; DIGIT_SLOT_COUNT],
    retargets: u32,
    preview: bool,
    /// The face's surfaces the opening glyph carries, until each cell is out.
    outgoing: [SlotIds; DIGIT_SLOT_COUNT],
    /// The surfaces of the glyph each reel will lock on, and that glyph.
    incoming: [SlotIds; DIGIT_SLOT_COUNT],
    incoming_glyph: [Option<Glyph>; DIGIT_SLOT_COUNT],
}

/// When a slot stops accelerating and starts easing to a halt.
const fn deceleration_start(slot: usize) -> u64 {
    SPIN_UP_TICKS + SPINNING_TICKS + LOCK_STAGGER_TICKS * slot as u64
}

const fn locked_at(slot: usize) -> u64 {
    deceleration_start(slot) + DECELERATION_TICKS
}

impl SlotMachineEvent {
    pub fn new(display: DisplaySnapshot, preview: bool) -> Self {
        Self {
            tick: 0,
            opening: display,
            display,
            locked: [None; DIGIT_SLOT_COUNT],
            retargets: 0,
            preview,
            outgoing: [[None; GRID_CELLS]; DIGIT_SLOT_COUNT],
            incoming: [[None; GRID_CELLS]; DIGIT_SLOT_COUNT],
            incoming_glyph: [None; DIGIT_SLOT_COUNT],
        }
    }

    /// Takes every slot from the face, whose surfaces ride the opening glyph.
    pub fn hold(mut self, surfaces: &mut SurfaceLedger) -> Self {
        self.outgoing = std::array::from_fn(|slot| {
            surfaces.take(
                slot,
                Glyph::new(self.opening.font, self.opening.digits[slot]),
                SurfaceSource::Reel,
            )
        });
        self
    }

    /// Retires each opening cell once its reel has carried it out of the slot,
    /// and admits the glyph a reel will lock on once that frame reaches the
    /// window. A reading that changes before the reel locks replaces it.
    pub fn carry_surfaces(&mut self, surfaces: &mut SurfaceLedger) {
        for slot in 0..DIGIT_SLOT_COUNT {
            let travel = self.travel(slot);
            for (bit, id) in self.outgoing[slot].iter_mut().enumerate() {
                if let Some(gone) = id.take_if(|_| !visible(bit, -travel * STOP_PITCH)) {
                    surfaces.retire(gone, Retirement::Replaced);
                }
            }
            if (LOCK_STOP as f32 - travel) * STOP_PITCH >= FACE_HEIGHT_UNITS {
                continue;
            }
            let glyph = Glyph::new(self.display.font, self.target(slot));
            if self.incoming_glyph[slot] == Some(glyph) {
                continue;
            }
            surfaces.retire_all(
                self.incoming[slot].iter_mut().filter_map(Option::take),
                Retirement::Replaced,
            );
            for cell in glyph.mask.cells() {
                self.incoming[slot][bit(cell)] =
                    Some(surfaces.admit(slot as u8, cell, SurfaceSource::Reel));
            }
            self.incoming_glyph[slot] = Some(glyph);
        }
    }

    /// Each reel's surfaces where its strip is: the opening glyph on its way
    /// out, the locking glyph on its way in, clipped to the slot like the
    /// cells they are. The payout lights the settled glyph with its chase.
    pub fn surfaces(&self, layout: Layout, out: &mut Vec<(SurfaceId, SurfacePose)>) {
        for slot in 0..DIGIT_SLOT_COUNT {
            let travel = self.travel(slot);
            for (ids, index, departing) in [
                (&self.outgoing[slot], 0.0, true),
                (&self.incoming[slot], LOCK_STOP as f32, false),
            ] {
                for (bit, id) in ids.iter().enumerate() {
                    let Some(id) = *id else {
                        continue;
                    };
                    let cell = GridCell {
                        x: (bit % 6) as i8,
                        y: (bit / 6) as i8,
                    };
                    let anchored = SurfacePose::anchored(layout, slot, cell);
                    out.push((
                        id,
                        SurfacePose {
                            origin: anchored.origin
                                + Vec2::new(0.0, (index - travel) * STOP_PITCH * layout.pitch),
                            source: SurfaceSource::Reel,
                            departing,
                            opacity: if departing || !self.paying_out() {
                                1.0
                            } else {
                                self.payout_brightness(self.settled_cell(slot, cell))
                            },
                            clip: Some(layout.digit_band()),
                            ..anchored
                        },
                    ));
                }
            }
        }
    }

    /// Gives each slot back to the face with the glyph its reel locked on. A
    /// reel cut short before it locked leaves that glyph part way, so its
    /// surfaces are retired rather than snapped home, and the opening glyph's
    /// are retired either way.
    pub fn release_surfaces(&mut self, surfaces: &mut SurfaceLedger) {
        for slot in 0..DIGIT_SLOT_COUNT {
            surfaces.retire_all(
                self.outgoing[slot].iter_mut().filter_map(Option::take),
                Retirement::Replaced,
            );
            let mut incoming = std::mem::replace(&mut self.incoming[slot], [None; GRID_CELLS]);
            match (self.locked[slot], self.incoming_glyph[slot]) {
                (Some(_), Some(glyph)) => surfaces.hand_back(slot, glyph, incoming),
                _ => {
                    surfaces.retire_all(
                        incoming.iter_mut().filter_map(Option::take),
                        Retirement::Interrupted,
                    );
                    surfaces.release(slot);
                }
            }
        }
    }

    /// A reel still turning adopts a new reading without restarting, so a minute
    /// rolling over mid-spin is invisible and the event lands on live time. A
    /// slot that has already locked keeps what it landed on and follows the
    /// ordinary face once the event completes, unless the time is lost: then
    /// it shows the dash at once, so no digits outlast the time they told.
    /// When the time returns, a slot locked on the dash shows its new digit
    /// at once, so no dash outlasts the unknown time either.
    pub fn synchronize(&mut self, display: DisplaySnapshot) {
        if self.display.digits == display.digits && self.display.font == display.font {
            self.display = display;
            return;
        }
        let turning = (0..DIGIT_SLOT_COUNT).any(|slot| self.locked[slot].is_none());
        self.display = display;
        for (slot, locked) in self.locked.iter_mut().enumerate() {
            let follows = if display.is_unknown() {
                locked.is_some()
            } else {
                *locked == Some(Some(DASH))
            };
            if follows {
                *locked = Some(display.digits[slot]);
            }
        }
        if turning {
            self.retargets += 1;
        }
    }

    pub fn step(&mut self) -> bool {
        self.tick += 1;
        for slot in 0..DIGIT_SLOT_COUNT {
            if self.locked[slot].is_none() && self.tick >= locked_at(slot) {
                self.locked[slot] = Some(self.display.digits[slot]);
            }
        }
        self.tick >= SLOT_MACHINE_TICKS
    }

    pub fn phase(&self) -> ClockSlotMachinePhase {
        if self.tick < SPIN_UP_TICKS {
            ClockSlotMachinePhase::SpinUp
        } else if self.tick < deceleration_start(0) {
            ClockSlotMachinePhase::Spinning
        } else if self.tick < locked_at(DIGIT_SLOT_COUNT - 1) {
            ClockSlotMachinePhase::Settling
        } else {
            ClockSlotMachinePhase::Payout
        }
    }

    pub fn phase_tick(&self) -> u64 {
        let start = match self.phase() {
            ClockSlotMachinePhase::SpinUp => 0,
            ClockSlotMachinePhase::Spinning => SPIN_UP_TICKS,
            ClockSlotMachinePhase::Settling => deceleration_start(0),
            ClockSlotMachinePhase::Payout => locked_at(DIGIT_SLOT_COUNT - 1),
        };
        self.tick - start
    }

    /// True once every reel has stopped and the settled reading is on show.
    pub fn paying_out(&self) -> bool {
        self.phase() == ClockSlotMachinePhase::Payout
    }

    /// Position in stops. Integrate the two linear speed ramps and the
    /// cruise between them. Each ramp covers half its duration at cruise
    /// speed. The later a wheel locks, the slower it can take its two turns.
    pub fn travel(&self, slot: usize) -> f32 {
        let up = SPIN_UP_TICKS as f32;
        let down = DECELERATION_TICKS as f32;
        let brake = deceleration_start(slot) as f32;
        let total = brake - up * 0.5 + down * 0.5;
        let tick = self.tick as f32;
        let distance = if tick < up {
            tick * tick / (2.0 * up)
        } else if tick < brake {
            tick - up * 0.5
        } else {
            let remaining = locked_at(slot).saturating_sub(self.tick) as f32;
            total - remaining * remaining / (2.0 * down)
        };
        distance * LOCK_STOP as f32 / total
    }

    fn target(&self, slot: usize) -> Option<u8> {
        self.locked[slot].unwrap_or(self.display.digits[slot])
    }

    /// Number the strip from the opening digit. A minute change can replace
    /// the landing digit without changing the numbers already passing by.
    pub fn glyph(&self, slot: usize, index: u32) -> CellMask {
        if index == 0 {
            return crate::fonts::glyph(self.opening.font, self.opening.digits[slot]);
        }
        let digit = if index < LOCK_STOP {
            // A blank leading slot turns from the zero position.
            let start = u32::from(self.opening.digits[slot].unwrap_or(0));
            Some(((start + index) % DIGITS_PER_TURN) as u8)
        } else {
            self.target(slot)
        };
        crate::fonts::glyph(self.display.font, digit)
    }

    /// The reading the reels actually landed on. A minute rolling over after a
    /// slot has locked cannot move it; the ordinary face takes over again when
    /// the event completes.
    pub fn settled(&self) -> DisplaySnapshot {
        let mut settled = self.display;
        settled.digits = std::array::from_fn(|slot| self.target(slot));
        settled
    }

    pub fn font(&self) -> ClockFont {
        self.display.font
    }

    /// A cell of the settled reading as clock content.
    fn settled_cell(&self, slot: usize, cell: GridCell) -> Cell {
        let font = self.display.font;
        let kind = crate::fonts::segment_at(font, cell);
        debug_assert!(kind.is_some(), "a lit cell lies in a segment");
        Content::digit_cell(font, slot, kind.unwrap_or(crate::SegmentKind::Top), cell)
    }

    /// The chase the Marquee already uses, carried across every cell of the
    /// settled reading once over the payout, over the look's `base`.
    pub fn payout_light(&self, base: DigitPalette, cell: Cell) -> (DigitPalette, f32) {
        Lighting::Chase.sample(base, cell, CLOCK_BOUNDS, self.payout_seconds(), 1.0)
    }

    /// How bright the payout's chase leaves `cell`, whatever its colors.
    pub fn payout_brightness(&self, cell: Cell) -> f32 {
        Lighting::Chase.brightness(cell, CLOCK_BOUNDS, self.payout_seconds())
    }

    /// The chase's clock: one sweep over the payout.
    fn payout_seconds(&self) -> f32 {
        (self.phase_tick() as f32 / PAYOUT_TICKS as f32) * PAYOUT_SWEEP / CHASE_RATE
    }

    pub fn diagnostics(&self) -> ClockSlotMachineState {
        ClockSlotMachineState {
            phase: self.phase(),
            target_digits: std::array::from_fn(|slot| self.target(slot)),
            locked_slots: std::array::from_fn(|slot| self.locked[slot].is_some()),
            reel_offset_milli: std::array::from_fn(|slot| {
                let travel = self.travel(slot);
                ((travel - travel.floor()) * 1000.0).round() as u32
            }),
            glyphs_passed: std::array::from_fn(|slot| self.travel(slot).floor() as u32),
            retargets: self.retargets,
            preview: self.preview,
        }
    }
}

/// Whether a cell still shows inside its slot, `offset` cells from its place.
fn visible(bit: usize, offset: f32) -> bool {
    let centre = (bit / 6) as f32 + 0.5 + offset;
    centre + crate::digit_surfaces::CELL_HALF > 0.0
        && centre - crate::digit_surfaces::CELL_HALF < FACE_HEIGHT_UNITS
}

#[cfg(test)]
mod tests;
