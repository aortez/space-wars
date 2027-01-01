//! The level as the cartridge answers from it, keyed by place instead of by slot.
//!
//! [`crate::ring`] reads one frame of the collision array at `$0500`-`$069F`. That array
//! is a sliding window: [`crate::ring::pixel_column`] addresses it from bits 4-8 of an
//! absolute pixel, so a slot says nothing about *which* 512 px of the level it is holding,
//! and the columns past the right edge still hold what was written there 512 px earlier.
//! A planner needs the terrain ahead of the player, and the window cannot answer that
//! question about itself.
//!
//! A [`Ledger`] is the window, emptied. Every frame it copies each cell whose column the
//! camera is showing into a map keyed by `(16 px column, ring row)` -- a place in the
//! level, not a slot -- and keeps the byte the cartridge was answering with. What comes
//! out is the terrain the game actually refused the player against, in the only grid the
//! game's own probes use, and it says the things the picture cannot: that this cell is
//! air, that this one is a wall the art does not draw, and that over there nobody has
//! looked yet.
//!
//! ## Why a cell on screen is terrain and a cell off screen might not be
//!
//! The level parser writes a column as it scrolls onto the screen, so a cell the camera is
//! showing has been written for *this* place: its byte is the level's answer, whether or
//! not the art agrees with it (SMB-109's census: one drawn cell read solid in 17 152
//! cell-frames and air in 34 538). A cell one screen ahead of the camera is a slot the
//! parser has not reached for this place yet, and its byte belongs to whoever held that
//! slot 512 px back. So a cell is recorded in two strengths:
//!
//! * **confirmed** -- its column was on screen at least once. This is terrain. A later
//!   on-screen read overwrites it, which is how a used block that changes identity stays
//!   honest, and the overwrite is counted as a rewrite.
//! * **provisional** -- seen only while off screen. Recorded so a planner can be told what
//!   the window *claims* about the dark, never allowed to overrule a confirmed cell, and
//!   checked the moment its column arrives: a provisional byte that disagrees with the
//!   confirmed one is counted as a conflict, so "trust the ahead-reads" is a number and not
//!   a hope.
//!
//! A cell neither shown nor claimed is absent, and absent is [`None`] rather than air.
//! That distinction is the whole reason a ledger is safer than a raw window: an unmapped
//! cell must never read as a wall, and it must never read as a pit either.
//!
//! ## The ruler
//!
//! `ring::probe_row` answers a probe from a screen byte, and this module states the same
//! ruler as a place: [`py_for_row`] / [`row_for_py`], tested against the ROM's own
//! arithmetic. Ring rows are *screen* rows -- the probes add the player's screen Y, not a
//! level Y -- so a ledger whose scroll Y moved is a ledger of screen rows, and it says so
//! in its own header rather than silently lying about the level.

use std::collections::{BTreeMap, BTreeSet};

use crate::ring::{COLS, ROWS, Ring, WINDOW_COLS};

/// The screen's worth of 16 px columns: what a camera shows, and the only part of the
/// window the level parser has written for the place it covers.
///
/// The window is twice this wide ([`crate::ring::WINDOW_PIXELS`] / 16 = 32), and reading
/// the first test of this file before it was written is the cheap way to see why the two
/// numbers are not the same thing: divide the window by the screen and every off-screen
/// claim silently becomes terrain.
pub const SCREEN_COLUMNS: u16 = 256 / 16;

/// How far past the screen's right edge a look still reads the level's own bytes: six
/// 16 px columns, whose last cell ends at `camera + 351` px.
///
/// SMB-223 measured the number by census instead of assuming it. Over 18 832 reads of
/// cells east of the screen, not one disagreed with what the camera reported once that
/// cell arrived, up to 351 px east of the camera; the first band of disagreement starts
/// at 352 px, and 4 430 of the 18 832 reads past it are not `$00` air but stale terrain
/// from 512 px earlier -- plausible, wrong, and recorded as if it were ground.
///
/// The reason is the painter. The window is 32 columns and the loader runs one to two
/// pages ahead of the camera and no further, so a column east of its head still holds
/// whatever was there 512 px ago; SMB-226 read the head itself out of `$0725:$0726` at
/// 340 to 384 px east of the camera. Six columns is the widest window that cannot reach
/// past a head that close, and the seventh is where the array stops being a map.
///
/// [`Ledger::look`] therefore refuses a wider window rather than trusting a flag, because
/// a provisional cell is invisible until the camera arrives: `examples/terrain.rs` shipped
/// `--ahead 8` -- 368 px, one column past the front -- and every route planned against it
/// was planned against a cell nobody had written.
pub const MAX_AHEAD: u16 = 6;

/// The top screen pixel a given ring row answers. Row 0 begins at `$20`, which is where
/// `probe_row` starts counting.
pub const ROW_TOP_PY: usize = 0x20;

/// One cell of the ledger: a 16 px column of the level and a ring row.
pub type Place = (u32, usize);

/// The screen row a ring row occupies, and its inverse.
///
/// The forward direction is `probe_row`'s band arithmetic read the other way: the ROM
/// takes `(Y + y_off) & $F0 - $20` over the row stride, so a row is a 16 px band starting
/// at [`ROW_TOP_PY`]. The tests tie the two together, because every caller that places a
/// wall in the level is trusting this ruler against a probe that never mentions it.
pub fn py_for_row(row: usize) -> usize {
    ROW_TOP_PY + row * 16
}

/// Which ring row answers the cell whose screen pixel is `py`, or `None` outside the 13.
pub fn row_for_py(py: usize) -> Option<usize> {
    let row = py.checked_sub(ROW_TOP_PY)? / 16;
    (row < ROWS).then_some(row)
}

/// The window slot that holds the level's `16 px column`, stated from the absolute pixel.
///
/// This is [`crate::ring::pixel_column`] on a `u32`, so a caller that is predicting a
/// position past 65 535 cannot silently wrap. The test below checks the two agree for
/// every pixel a `u16` can hold.
pub fn slot_for_column(column: u32) -> usize {
    usize::try_from((column >> 4) & 1).unwrap_or(0) * COLS
        + usize::try_from(column & 0x0F).unwrap_or(0)
}

/// What one look at the ring added to a [`Ledger`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Looked {
    /// Cells whose column was on screen, new or not.
    pub on_screen: usize,
    /// Confirmed cells whose byte a later on-screen read disagreed with. Terrain that
    /// changes under the player -- a used block, a coin block emptied, a vine.
    pub rewrites: usize,
    /// Cells recorded only from off screen, new or not.
    pub claims: usize,
    /// Provisional bytes that the camera contradicted when the column arrived.
    pub conflicts: usize,
    /// The frame's whole window read `$00`, which is a cleared cache and not a level, so
    /// nothing was written. See [`Ledger::look`].
    pub cleared: bool,
}

/// The level's terrain, as the collision array said it.
#[derive(Clone, Debug, Default)]
pub struct Ledger {
    /// Terrain: cells at least one on-screen look has written.
    confirmed: BTreeMap<Place, u8>,
    /// What the window claimed about cells it was showing no one.
    provisional: BTreeMap<Place, u8>,
    /// The provisional cells that were contradicted, kept so the count can be audited.
    contradicted: BTreeSet<Place>,
    totals: Looked,
    clears: usize,
    lowest_scroll_y: u16,
    highest_scroll_y: u16,
    looks: u64,
}

impl Ledger {
    /// An empty ledger: no cell of the level has been looked at.
    pub fn new() -> Self {
        Self::default()
    }

    /// Copy what the ring says about the level into the ledger, from a frame whose camera
    /// left edge is `camera` and whose vertical scroll is `scroll_y`.
    ///
    /// `ahead` widens the read past the right edge by that many 16 px columns, and is
    /// refused above [`MAX_AHEAD`]. Those cells go in as provisional: they cannot overwrite
    /// terrain, and they are marked the moment the camera arrives, which is what makes
    /// [`Looked::conflicts`] a measurement of how much the parser streams ahead of the
    /// screen rather than an assumption about it. The refusal exists because the stream has
    /// an end: past the loader's head the array answers with ground seen 512 px earlier, and
    /// a claim is not visibly wrong until the camera gets there.
    ///
    /// Fails when `ahead` is wider than [`MAX_AHEAD`], which is a caller bug and not a
    /// reading: nothing is recorded, so a refused look leaves the ledger exactly as it was.
    ///
    /// The window's own slot for a column is a function of the column and nothing else, so
    /// the same cell read on two frames two hundred pixels apart is the same cell here.
    pub fn look(
        &mut self,
        ring: &Ring,
        camera: u16,
        scroll_y: u16,
        ahead: u16,
    ) -> Result<Looked, String> {
        if ahead > MAX_AHEAD {
            return Err(format!(
                "ahead {ahead} reads past the honest front: {MAX_AHEAD} columns is the widest \
                 window the loader can guarantee without a head to read (its last cell ends at \
                 camera + {} px), and column {} sits at camera + {} px where SMB-223 measured \
                 the first dishonest byte. A caller holding this frame's loader head should be \
                 calling look_front with the front it names.",
                u32::from(SCREEN_COLUMNS + MAX_AHEAD) * 16 - 1,
                SCREEN_COLUMNS + ahead - 1,
                u32::from(SCREEN_COLUMNS + ahead - 1) * 16,
            ));
        }
        Ok(self.look_window(ring, camera, scroll_y, ahead, false))
    }

    /// The mechanism, with the bound left to the caller: read the screen's 16 columns and
    /// `ahead` more, and record them.
    ///
    /// [`Ledger::look`] and [`Ledger::look_front`] are the two doors. Both check a bound
    /// before they get here, which is why this one is private: the bound is the finding
    /// (SMB-223, SMB-229) and the mechanism is not, so nothing should be able to reach the
    /// mechanism without passing a door.
    fn look_window(
        &mut self,
        ring: &Ring,
        camera: u16,
        scroll_y: u16,
        ahead: u16,
        wraps_origin: bool,
    ) -> Looked {
        let mut now = Looked::default();
        // A ring whose 416 bytes all read `$00` is not a level with no terrain in it. On a
        // death or a level change the game writes `$00` across the whole array and leaves it
        // that way for around 145 frames before priming the first columns again (SMB-133,
        // SMB-135, and 139 such frames in this file's own 900-frame walk of 1-1). Recording
        // those frames would rewrite every wall the camera had ever seen to air, which is
        // worse than not looking: the first pipe in 1-1 came back `$00` in the first version
        // of this code precisely because the run died beside it.
        if (0..WINDOW_COLS).all(|column| (0..ROWS).all(|row| ring.byte(column, row) == 0)) {
            now.cleared = true;
            self.totals.cleared = true;
            self.clears += 1;
            self.looks += 1;
            return now;
        }
        self.lowest_scroll_y = self.lowest_scroll_y.min(scroll_y);
        self.highest_scroll_y = self.highest_scroll_y.max(scroll_y);
        self.looks += 1;
        for step in 0..u32::from(SCREEN_COLUMNS + ahead) {
            let absolute = u32::from(camera) + step * 16;
            let absolute = if wraps_origin {
                // Negative camera columns are not another level near X65536.
                let Some(positive) = absolute.checked_sub(65536) else {
                    continue;
                };
                positive
            } else {
                absolute
            };
            let column = absolute / 16;
            let slot = slot_for_column(column);
            // Only bit 8 of the pixel selects the block, so a column past 512 px shares a
            // slot with the column 512 px before it. `absolute` says which of the two this
            // look is about; the slot does not, and neither does the ring.
            for row in 0..ROWS {
                let byte = ring.byte(slot, row);
                let place = (column, row);
                if step < u32::from(SCREEN_COLUMNS) {
                    now.on_screen += 1;
                    if self
                        .confirmed
                        .insert(place, byte)
                        .is_some_and(|was| was != byte)
                    {
                        now.rewrites += 1;
                    }
                    if let Some(claim) = self.provisional.remove(&place)
                        && claim != byte
                    {
                        now.conflicts += 1;
                        self.contradicted.insert(place);
                    }
                } else if !self.confirmed.contains_key(&place) {
                    now.claims += 1;
                    self.provisional.insert(place, byte);
                }
            }
        }
        self.totals.on_screen += now.on_screen;
        self.totals.rewrites += now.rewrites;
        self.totals.claims += now.claims;
        self.totals.conflicts += now.conflicts;
        now
    }

    /// The byte recorded for one cell, terrain first and claim second.
    pub fn byte_at(&self, place: Place) -> Option<u8> {
        self.confirmed
            .get(&place)
            .or_else(|| self.provisional.get(&place))
            .copied()
    }

    /// The byte for the cell holding an absolute pixel and a screen pixel row.
    pub fn byte(&self, absolute_x: u32, py: usize) -> Option<u8> {
        self.byte_at((absolute_x / 16, row_for_py(py)?))
    }

    /// Whether a cell is terrain rather than a claim about the dark.
    pub fn is_terrain(&self, place: Place) -> bool {
        self.confirmed.contains_key(&place)
    }

    /// Whether the camera ever contradicted what the window claimed about this cell.
    pub fn was_contradicted(&self, place: Place) -> bool {
        self.contradicted.contains(&place)
    }

    /// Every cell recorded, terrain and claim together.
    pub fn cells(&self) -> impl Iterator<Item = (Place, u8, bool)> + '_ {
        let known = self
            .confirmed
            .iter()
            .map(|(place, byte)| (*place, *byte, true));
        let claims = self
            .provisional
            .iter()
            .map(|(place, byte)| (*place, *byte, false));
        known.chain(claims)
    }

    /// The first and last 16 px column recorded, either strength.
    pub fn span(&self) -> Option<(u32, u32)> {
        let first = self
            .confirmed
            .keys()
            .chain(self.provisional.keys())
            .map(|(column, _)| *column)
            .min()?;
        let last = self
            .confirmed
            .keys()
            .chain(self.provisional.keys())
            .map(|(column, _)| *column)
            .max()?;
        Some((first, last))
    }

    /// The first level pixel east of ground a camera has actually answered, or `None` while
    /// nothing at all is confirmed.
    ///
    /// Only [`Ledger::confirmed`] counts. A provisional column is the parser's guess about a
    /// cell nobody has seen and a ring probe abstains on it, so a number that mixed the two
    /// would answer a question the collision code never asks -- and the whole point of this
    /// accessor is to be subtractable from an ask to find out how much of that ask was
    /// unanswered. SMB-487 needed exactly that difference per decision and no live instrument
    /// printed it, so its 96-128 px band between the ask and the answered edge had to be
    /// measured off page files after the legs had finished.
    ///
    /// The edge is *exclusive*, `(column + 1) * 16`: the east-most confirmed column is answered
    /// through its last pixel, so the first pixel that is not answered is one column on. A
    /// page file prints the inclusive last pixel of its span, which is this minus one AND
    /// includes claim columns, so a page's `map->` and this number answer different questions
    /// by more than an off-by-one. Say which one a table holds; do not reconcile them by hand.
    ///
    /// Costs a walk of the confirmed keys, so it belongs on a decision or footer line and not
    /// inside a search.
    pub fn confirmed_east_px(&self) -> Option<u32> {
        self.confirmed
            .keys()
            .map(|(column, _)| *column)
            .max()
            .map(|column| column.saturating_add(1).saturating_mul(16))
    }

    /// How many cells are known, and how many of those are terrain.
    pub fn len(&self) -> usize {
        self.confirmed.len() + self.provisional.len()
    }

    /// Whether nothing at all has been recorded.
    pub fn is_empty(&self) -> bool {
        self.confirmed.is_empty() && self.provisional.is_empty()
    }

    /// Frames looked at, cells written, cells contradicted, and whether the scroll stayed
    /// where it was -- which is the difference between a map of the level and a map of a
    /// screen.
    pub fn tally(&self) -> Looked {
        self.totals
    }

    /// Frames `look` has been called on.
    pub fn looks(&self) -> u64 {
        self.looks
    }

    /// Frames that were skipped because the whole window read `$00`.
    pub fn clears(&self) -> usize {
        self.clears
    }

    /// Forget the level. A ledger keyed by place is only honest about one level at a time:
    /// the cell at column 40 of 1-1 and the cell at column 40 of 1-2 are the same key.
    pub fn reset(&mut self) {
        *self = Self::new();
    }

    /// The scroll Y the ledger saw, as a pair. Equal means its rows are the level's.
    pub fn scroll_y_span(&self) -> (u16, u16) {
        if self.looks == 0 {
            return (0, 0);
        }
        (self.lowest_scroll_y, self.highest_scroll_y)
    }

    /// The ledger as a page, in the format [`Ledger::read_page`] reads.
    ///
    /// Columns run contiguously from the first to the last with `..` where nothing was
    /// recorded, so a reader cannot mistake a gap for a hole. A provisional byte is printed
    /// prefixed with `!`, which is the only difference between "the camera never showed
    /// this" and "the camera never showed this but the window had a byte for it". A byte
    /// cannot carry the difference itself: half of them have no letters to capitalise.
    pub fn page(&self, label: &str) -> String {
        let Some((first, last)) = self.span() else {
            return format!("ring-page: {label} 0 -1 {ROWS}\n");
        };
        let mut out = format!("ring-page: {label} {} {} {ROWS}\n", first * 16, last * 16);
        for row in 0..ROWS {
            out.push_str(&format!("ring-page-row {row}"));
            for column in first..=last {
                let cell = match self.confirmed.get(&(column, row)) {
                    Some(byte) => format!(" {byte:02x}"),
                    None => match self.provisional.get(&(column, row)) {
                        Some(byte) => format!(" !{byte:02x}"),
                        None => String::from(" .."),
                    },
                };
                out.push_str(&cell);
            }
            out.push('\n');
        }
        out
    }

    /// Read a page back. An unlisted column is absent, a `..` is absent, and a `!`-prefixed
    /// byte comes back provisional exactly as it went out. A page written by anything else
    /// is a page of terrain, which is the safe reading of somebody else's silence.
    pub fn read_page(text: &str) -> Result<Self, String> {
        let mut ledger = Self::new();
        let mut rows = ROWS;
        let mut shift = 0u32;
        let mut header = false;
        for line in text.lines() {
            let line = line.trim_end();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(rest) = line.strip_prefix("ring-page-row") {
                let mut fields = rest.split_whitespace();
                let Some(row) = fields.next() else {
                    return Err(format!("ring-page-row without a row number: {line}"));
                };
                let row: usize = row
                    .parse()
                    .map_err(|_| format!("ring-page-row number is not a count: {line}"))?;
                if row >= rows {
                    return Err(format!("ring-page row {row} is past the header's {rows}"));
                }
                let rest: Vec<&str> = fields.collect();
                // A packed row -- one token of two hex digits a cell, the shape
                // RING-LEDGER-01 wrote -- is this row with the spaces taken out. Both
                // shapes are read, so a page one tool wrote can be scored by another:
                // that exchange is the only way a page ever gets checked. A packed row
                // cannot carry a `!`, so everything in it reads as confirmed, which is
                // all a page written from on-screen columns holds out to be.
                let packed: Vec<&str> =
                    if rest.len() == 1 && rest[0].len() > 2 && rest[0].len().is_multiple_of(2) {
                        let one = rest[0];
                        let mut cells = Vec::with_capacity(one.len() / 2);
                        for at in (0..one.len()).step_by(2) {
                            // `get` rather than a slice: a page is text somebody wrote, and a
                            // row of hex digits has no business panicking on a byte.
                            let cell = one.get(at..at + 2).ok_or_else(|| {
                                format!("packed ring-page row is not hex: {line}")
                            })?;
                            cells.push(cell);
                        }
                        cells
                    } else {
                        rest
                    };
                for (step, cell) in packed.into_iter().enumerate() {
                    if cell == ".." {
                        continue;
                    }
                    let column = u32::try_from(step).map_err(|_| "a page wider than u32")? + shift;
                    let (digits, provisional) = match cell.strip_prefix('!') {
                        Some(digits) => (digits, true),
                        None => (cell, false),
                    };
                    let byte = u8::from_str_radix(digits, 16)
                        .map_err(|_| format!("ring-page cell is not a byte: {cell}"))?;
                    if provisional {
                        ledger.provisional.insert((column, row), byte);
                    } else {
                        ledger.confirmed.insert((column, row), byte);
                    }
                }
                continue;
            }
            if let Some(rest) = line.strip_prefix("ring-page:") {
                let fields: Vec<&str> = rest.split_whitespace().collect();
                // The header's tail is `first last [rows]` and everything before it is the
                // label, so the tail is read from the right. That is what lets a label hold
                // a space: `Ledger::page` writes whatever label it is handed, and the
                // cadence example hands it "cadence 2-1", so until SMB-234 the reader took
                // "cadence" for the label, "2-1" for the first pixel, and refused the page
                // the cadence had just written. A label that ends in bare numbers is still
                // ambiguous -- the last three numeric tokens are the tail whoever wrote
                // them -- so name a page after a level, not after a count.
                let tail = fields
                    .iter()
                    .rev()
                    .take_while(|field| field.parse::<i64>().is_ok())
                    .count()
                    .min(3);
                if tail < 2 || fields.len() <= tail {
                    return Err(format!("ring-page header: {line}"));
                }
                let at = fields.len() - tail;
                // `i64` and not `u32`, because the header `page` writes for a ledger that
                // saw nothing is `0 -1 {ROWS}`, and a reader that could not hold the `-1`
                // refused the page of an empty ledger as though it were malformed.
                let first: i64 = fields[at]
                    .parse()
                    .map_err(|_| format!("ring-page first pixel is not one: {line}"))?;
                let last: i64 = fields[at + 1]
                    .parse()
                    .map_err(|_| format!("ring-page last pixel is not one: {line}"))?;
                if let Some(count) = fields.get(at + 2) {
                    rows = count
                        .parse()
                        .map_err(|_| format!("ring-page row count: {line}"))?;
                }
                if first >= 0 && last >= first {
                    shift = (first / 16) as u32;
                }
                if header {
                    // Two headers would be two levels superimposed on one grid, which is
                    // the exact mistake SMB-219 was written about: column 40 of 1-1 and
                    // column 40 of 2-1 are the same key. Concatenating pages is how that
                    // happens by accident, so a page holds one level and says so.
                    return Err(format!("a ring-page is one level; a second header: {line}"));
                }
                header = true;
                continue;
            }
            return Err(format!("not a ring-page line: {line}"));
        }
        if !header {
            return Err("a ring-page needs a `ring-page:` header".into());
        }
        Ok(ledger)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ring::{FEET_Y_OFF, pixel_column, probe_row};

    /// The side probe's own y offset, from `$E3CC` (SMB-124, docs/smb-facts.md:164).
    const SIDE_Y_OFF: u16 = 0x18;

    /// This ruler and the cartridge's band arithmetic answer for the same row.
    ///
    /// Every wall placed in the level lands here, and every wall the game refuses a player
    /// lands in `probe_row`, so the two have to be one ruler. Checked for both probe offsets
    /// the player's collision uses -- feet and side -- over every screen Y byte, including
    /// the ones where the addition passes `$FF` and the ROM's own row leaves the ring.
    #[test]
    fn the_ruler_matches_the_probes_band() {
        for y in 0..=255u8 {
            for off in [FEET_Y_OFF, SIDE_Y_OFF] {
                let band = usize::from(((u16::from(y) + off) & 0xF0) as u8);
                assert_eq!(
                    row_for_py(band),
                    probe_row(y, off),
                    "screen Y {y} at offset {off:#04x}"
                );
            }
        }
    }

    /// The slot law stated from a level column is the probe's law stated from a pixel.
    #[test]
    fn the_slot_law_agrees_with_the_probe() {
        for absolute in 0..=u16::MAX {
            assert_eq!(
                slot_for_column(u32::from(absolute) / 16),
                pixel_column(absolute),
                "absolute pixel {absolute}"
            );
        }
    }

    /// A column the camera is showing is terrain; the same byte read past its right edge is
    /// a claim, whatever the window happens to be holding there.
    #[test]
    fn a_column_off_screen_is_a_claim_and_not_a_fact() {
        let mut ring = Ring::blank();
        ring.set(20, 3, 0x54);
        let mut ledger = Ledger::new();
        // Camera 0: columns 0-15 are on screen, so slot 20 is only reachable by looking
        // ahead, and the byte found there cannot become terrain.
        let looked = ledger
            .look(&ring, 0, 0, MAX_AHEAD)
            .expect("six is the shipped window");
        assert_eq!(looked.on_screen, usize::from(SCREEN_COLUMNS) * ROWS);
        assert_eq!(
            looked.claims,
            usize::from(MAX_AHEAD) * ROWS,
            "a look claims exactly the columns it asked for, and no more"
        );
        assert_eq!(ledger.byte_at((20, 3)), Some(0x54));
        assert!(!ledger.is_terrain((20, 3)));
        assert_eq!(ledger.tally().conflicts, 0);
    }

    /// When the camera arrives it is right. The claim is checked there, counted if it was
    /// wrong, and replaced by terrain -- which is the whole reason ahead-reads are allowed
    /// in the ledger at all.
    #[test]
    fn the_camera_settles_a_claim() {
        let mut ring = Ring::blank();
        ring.set(20, 3, 0x54);
        let mut ledger = Ledger::new();
        ledger
            .look(&ring, 0, 0, MAX_AHEAD)
            .expect("six is the shipped window");
        assert_eq!(ledger.byte_at((20, 3)), Some(0x54));
        ring.set(20, 3, 0x61);
        let looked = ledger.look(&ring, 320, 0, 0).unwrap();
        assert!(ledger.is_terrain((20, 3)));
        assert_eq!(ledger.byte_at((20, 3)), Some(0x61));
        assert_eq!(
            looked.conflicts, 1,
            "the window's byte for that column was wrong"
        );
        assert!(ledger.was_contradicted((20, 3)));
    }

    /// A byte seen past the right edge never overwrites terrain, so a stale slot 512 px
    /// away cannot rewrite a wall the camera has already seen.
    #[test]
    fn a_claim_never_overrules_terrain() {
        let mut ring = Ring::blank();
        ring.set(4, 11, 0x61);
        let mut ledger = Ledger::new();
        ledger.look(&ring, 0, 0, 0).unwrap();
        ring.set(4, 11, 0x00);
        // Camera 512: the window's slot 4 is now somebody else's column 36, and the byte in
        // it says nothing about column 4, which the camera has seen.
        let looked = ledger
            .look(&ring, 512, 0, MAX_AHEAD)
            .expect("six is the shipped window");
        assert_eq!(ledger.byte_at((4, 11)), Some(0x61));
        assert_eq!(looked.conflicts, 0);
    }

    /// A death clears the whole array, and a ledger that believed that frame would call
    /// every wall it had ever seen air.
    #[test]
    fn a_cleared_window_is_not_a_level() {
        let mut ring = Ring::blank();
        ring.set(4, 11, 0x54);
        let mut ledger = Ledger::new();
        ledger.look(&ring, 0, 0, 0).unwrap();
        assert_eq!(ledger.byte_at((4, 11)), Some(0x54));
        let mut dead = Ring::blank();
        dead.set(0, 0, 0x00);
        let looked = ledger.look(&dead, 0, 0, 0).unwrap();
        assert!(looked.cleared, "an all-zero window is the death clear");
        assert_eq!(
            ledger.byte_at((4, 11)),
            Some(0x54),
            "the wall survived the death"
        );
        assert_eq!(ledger.tally().rewrites, 0);
        assert_eq!(ledger.clears(), 1);
    }

    /// The answered edge follows the camera and ignores claims, and a ledger that has seen
    /// nothing answers `None` rather than a plausible zero.
    ///
    /// This is the number EDGE-01 prints per decision (`--decision-edge`), and the reason it is
    /// an accessor with a test rather than a `.max()` at the print site: three different edges
    /// are reachable on one ledger (the screen's, the window's, the page's) and only one of them
    /// is what `stands_on` can answer. Getting that wrong is a band off by six columns, which is
    /// wider than the band.
    #[test]
    fn the_answered_edge_follows_the_camera_and_ignores_claims() {
        let mut ring = Ring::blank();
        // Column 20 is off screen at camera 0, so it can only ever be a claim there.
        ring.set(20, 3, 0x54);
        // Column 30 is inside the 32-column window but outside every look below, so it is not
        // even claimed: unseen, which a `$00` sighting is not.
        ring.set(30, 3, 0x23);
        let mut ledger = Ledger::new();
        assert_eq!(
            ledger.confirmed_east_px(),
            None,
            "nothing has been seen yet"
        );

        ledger
            .look(&ring, 0, 0, MAX_AHEAD)
            .expect("six is the shipped window");
        // The screen's 16 columns are all confirmed -- air included, because an on-screen `$00`
        // is a sighting and not a silence -- so the edge is the screen's right edge, and neither
        // column 20's claim nor column 30's silence has moved it.
        assert_eq!(
            ledger.confirmed_east_px(),
            Some(u32::from(SCREEN_COLUMNS) * 16),
            "the edge is the camera's answered window, not the window it read"
        );
        assert_eq!(
            ledger.span().map(|(_, last)| (last + 1) * 16),
            Some(u32::from(SCREEN_COLUMNS + MAX_AHEAD) * 16),
            "the span DOES reach the claims: that is exactly why the span is not this number"
        );

        // The camera moves eight columns east with no widening, so the edge moves eight and the
        // claim at column 20 becomes terrain inside it rather than stretching it.
        ledger.look(&ring, 128, 0, 0).expect("no lookahead asked");
        assert_eq!(ledger.confirmed_east_px(), Some(24 * 16));
        assert!(ledger.is_terrain((20, 3)), "the claim arrived on screen");

        // A page round-trips the strength, so the edge survives being written and read back.
        let again = Ledger::read_page(&ledger.page("edge")).expect("the page this file writes");
        assert_eq!(again.confirmed_east_px(), Some(24 * 16));
        let brute = again
            .cells()
            .filter(|(_, _, confirmed)| *confirmed)
            .map(|(place, _, _)| place.0)
            .max()
            .map(|column| (column + 1) * 16);
        assert_eq!(again.confirmed_east_px(), brute);

        // A page of claims and no sightings has no answered edge at all, and says so rather
        // than printing the page's own east pixel.
        let claims = Ledger::read_page("ring-page: claims-only 320 335 13\nring-page-row 3 !54\n")
            .expect("one claimed cell is a readable page");
        assert_eq!(claims.confirmed_east_px(), None, "a claim is not an answer");
        assert_eq!(
            claims.span().map(|(_, last)| (last + 1) * 16),
            Some(21 * 16)
        );
    }

    /// Terrain that changes identity is recorded and counted, because the only way a
    /// planner finds out a cell is not what it was is that somebody counted it.
    #[test]
    fn a_cell_that_changes_under_him_is_counted() {
        let mut ring = Ring::blank();
        ring.set(4, 11, 0x61);
        let mut ledger = Ledger::new();
        ledger.look(&ring, 0, 0, 0).unwrap();
        ring.set(4, 11, 0x22);
        let looked = ledger.look(&ring, 0, 0, 0).unwrap();
        assert_eq!(looked.rewrites, 1);
        assert_eq!(ledger.byte_at((4, 11)), Some(0x22));
        assert_eq!(ledger.tally().rewrites, 1);
    }

    /// A page round-trips, including the difference between a cell nobody looked at and a
    /// cell only the window claimed.
    #[test]
    fn a_page_survives_the_round_trip() {
        let mut ring = Ring::blank();
        ring.set(2, 5, 0x00);
        ring.set(3, 5, 0xb4);
        ring.set(20, 5, 0x54);
        let mut ledger = Ledger::new();
        ledger
            .look(&ring, 32, 0, MAX_AHEAD)
            .expect("six is the shipped window");
        let page = ledger.page("1-1");
        let again = Ledger::read_page(&page).expect("the page this file writes is readable");
        let before: Vec<_> = ledger.cells().collect();
        let after: Vec<_> = again.cells().collect();
        assert_eq!(before, after);
        assert!(before.len() > 100, "a page of one row is not a round trip");
        assert!(page.contains("ring-page: 1-1 "), "{page}");
    }

    /// A label may hold a space, and a page of an empty ledger may hold a `-1`. Both are
    /// shapes `Ledger::page` writes and `read_page` refused: the header was read from the
    /// left, so "cadence 2-1 0 752 13" gave a label of "cadence" and a first pixel of
    /// "2-1", and the empty header's `-1` was not a `u32`. SMB-234, and the cadence
    /// example's own page is what caught it.
    #[test]
    fn a_page_survives_a_label_with_a_space() {
        let mut ring = Ring::blank();
        ring.set(2, 5, 0x54);
        ring.set(3, 5, 0x00);
        let mut ledger = Ledger::new();
        ledger
            .look(&ring, 32, 0, MAX_AHEAD)
            .expect("six is the shipped window");
        let spaced = ledger.page("cadence 2-1");
        assert!(spaced.starts_with("ring-page: cadence 2-1 "), "{spaced}");
        let again = Ledger::read_page(&spaced).expect("a label may hold a space");
        assert_eq!(
            ledger.cells().collect::<Vec<_>>(),
            again.cells().collect::<Vec<_>>(),
            "the header's tail must be sliced from the right"
        );
        let empty = Ledger::new().page("cadence 2-1");
        Ledger::read_page(&empty).expect("the page of a ledger that saw nothing is readable");
        // A label is not a count: with three bare numbers after it the slice is still the
        // last three, so the label keeps what is left. Name a page after a level.
        let ambiguous = Ledger::read_page("ring-page: run 12 0 47 13\nring-page-row 11 54\n")
            .expect("three numeric tokens end the header");
        assert_eq!(ambiguous.byte_at((0, 11)), Some(0x54));
    }

    /// A packed row -- the shape RING-LEDGER-01 wrote, one token of two hex digits a cell
    /// -- is read as the same row, and only as the same row.
    #[test]
    fn a_packed_row_is_the_same_page() {
        let spaced = "ring-page: a 0 47 13\nring-page-row 11 54 00 !14\n";
        // A packed row cannot carry a `!`, so the claim in the spaced row above has to
        // come back as a plain byte: the one thing the packed form loses.
        let again = Ledger::read_page(spaced).expect("the spaced page");
        let squashed = Ledger::read_page("ring-page: a 0 47 13\nring-page-row 11 540014\n")
            .expect("the packed page");
        assert_eq!(again.byte_at((0, 11)), Some(0x54));
        assert_eq!(again.byte_at((1, 11)), Some(0x00));
        assert_eq!(again.byte_at((2, 11)), Some(0x14));
        assert_eq!(squashed.byte_at((0, 11)), Some(0x54));
        assert_eq!(squashed.byte_at((1, 11)), Some(0x00));
        assert_eq!(squashed.byte_at((2, 11)), Some(0x14));
        // The polarity is the point: the spaced row's `!14` is a claim, the same digits
        // packed are a sighting. `read_page` cannot tell a packed `00` from a claimed one,
        // which is why a page written from ahead columns must not be fed to a planner as
        // if it were one written from the screen.
        assert!(!again.is_terrain((2, 11)), "the `!` mark is a claim");
        assert!(
            squashed.is_terrain((2, 11)),
            "a packed row arrives as confirmed"
        );
        assert!(squashed.is_terrain((0, 11)));
        assert_eq!(
            squashed.span(),
            again.span(),
            "the two shapes must cover the same columns"
        );
    }

    /// Two headers are two levels on one grid, which is the mistake this whole module is
    /// arranged to make impossible, so the reader refuses it instead of averaging them.
    #[test]
    fn two_pages_are_not_one_page() {
        let one = "ring-page: 1-1 0 15 13\nring-page-row 11 54\n";
        let two = format!("{one}ring-page: 2-1 0 15 13\nring-page-row 11 61\n");
        assert!(Ledger::read_page(one).is_ok());
        let why = Ledger::read_page(&two).expect_err("two headers cannot be one page");
        assert!(why.contains("one level"), "{why}");
    }

    /// The guard itself: a seventh column is refused by name, and a refused look records
    /// nothing.
    ///
    /// This is not a hypothetical window. `examples/terrain.rs` shipped `--ahead 8` for a
    /// day and printed it in its own usage line, which is 368 px east of the camera -- one
    /// column into the band where SMB-223 found the array holding ground seen 512 px ago,
    /// and 4 430 of those wrong reads are terrain rather than air, so nothing downstream
    /// looks surprising. The ledger is where a window is chosen, so it is where the bound
    /// belongs; a flag in an example stops nobody who has not read the example.
    #[test]
    fn a_window_past_the_front_is_refused() {
        let mut ring = Ring::blank();
        ring.set(21, 3, 0x61);
        let mut ledger = Ledger::new();
        // Six columns reaches column 21 and no further, which is the last cell ending at
        // camera + 351 px.
        assert!(ledger.look(&ring, 0, 0, MAX_AHEAD).is_ok());
        assert_eq!(ledger.byte_at((21, 3)), Some(0x61));
        let cells_at_the_bound = ledger.cells().count();
        let why = ledger
            .look(&ring, 0, 0, MAX_AHEAD + 1)
            .expect_err("a seventh column is past the loader's head");
        assert!(why.contains("6"), "the message names the bound: {why}");
        assert!(why.contains("352"), "and the front it comes from: {why}");
        assert_eq!(
            ledger.cells().count(),
            cells_at_the_bound,
            "a refused look must not have written anything first"
        );
        // The refusal is about the window, not about the machine: a ring of all zeroes is a
        // cleared cache and is still a cleared cache when the window is too wide.
        assert!(Ledger::new().look(&Ring::blank(), 0, 0, 64).is_err());
    }

    /// A page whose first column is not column 0 still puts its cells in the right places.
    #[test]
    fn a_page_starts_where_it_says() {
        let mut ring = Ring::blank();
        ring.set(0, 0, 0x61);
        let mut ledger = Ledger::new();
        ledger.look(&ring, 4096, 0, 0).unwrap();
        let page = ledger.page("late");
        assert!(page.starts_with("ring-page: late 4096 "), "{page}");
        let again = Ledger::read_page(&page).expect("readable");
        assert_eq!(again.byte_at((256, 0)), Some(0x61));
        assert!(again.is_terrain((256, 0)));
    }
}

/// The widest window a *live* head can honestly ask for: eight columns, whose last cell
/// ends at `camera + 383` px.
///
/// SMB-229 measured the head 22, 23 or 24 whole columns past the camera's column and
/// never 21, so `head - 1` is 6, 7 or 8 columns past the visible 16. Six is therefore the
/// safe constant and eight is the safe ceiling -- safe *with a head read this frame*, which
/// is the whole difference. As a constant, eight over-claims: it walks past the head on
/// 27 800 of 246 023 frames, which is why [`MAX_AHEAD`] stayed at six and why a caller has
/// to hand [`Ledger::look_front`] a front rather than ask for eight columns.
pub const MAX_AHEAD_LIVE: u16 = 8;

impl Ledger {
    /// A viewport crossing unsigned X zero after a camera rewind. Keep screen
    /// and provisional provenance while omitting negative world columns.
    pub fn look_front_wrapped(
        &mut self,
        ring: &Ring,
        camera: u16,
        scroll_y: u16,
        front: u16,
    ) -> Result<Looked, String> {
        if front >= camera
            || u32::from(front.wrapping_sub(camera)) > crate::profile::LOADER_MAX_LEAD_PX
        {
            return Err("wrapped viewport must cross zero within the loader window".into());
        }
        let ahead = columns_up_to(u32::from(front) + 65536, camera);
        Ok(self.look_window(ring, camera, scroll_y, ahead as u16, true))
    }

    /// Look as far east as `front_px`, an absolute level pixel the caller read from the
    /// machine this frame -- for the cartridge, `profile::loader_front_px` of `$0725` and
    /// `$0726`.
    ///
    /// The columns are chosen by the same rule [`look_window`] uses, so a front of
    /// `camera + 352` records exactly what `look(.., MAX_AHEAD)` records; a wider front
    /// records more, and a narrower one less. A column joins the look when its right edge
    /// is at or west of `front_px`, because SMB-229's front is the left edge of the byte
    /// the loader is still painting.
    ///
    /// A cell east of the screen is a claim either way, never terrain: widening the window
    /// buys knowledge, it does not launder a provisional cell into a sighting.
    ///
    /// Fails when the front is wider than [`MAX_AHEAD_LIVE`], which means the caller
    /// handed a front that was not clamped to the farthest head the game has ever been
    /// seen to reach. Nothing is recorded when it fails.
    pub fn look_front(
        &mut self,
        ring: &Ring,
        camera: u16,
        scroll_y: u16,
        front_px: u32,
    ) -> Result<Looked, String> {
        let ahead = columns_up_to(front_px, camera);
        if ahead > u32::from(MAX_AHEAD_LIVE) {
            let ceiling_px = crate::profile::LOADER_MAX_LEAD_PX;
            return Err(format!(
                "a front of {front_px} px is {ahead} columns past a camera at {camera}, and \
                 {MAX_AHEAD_LIVE} is as wide as this frame's loader head could honestly be \
                 (the farthest head ever measured is camera + {ceiling_px} px). Clamp the \
                 front, or call look with {MAX_AHEAD} columns and no head.",
            ));
        }
        Ok(self.look_window(
            ring,
            camera,
            scroll_y,
            u16::try_from(ahead).unwrap_or(u16::MAX),
            false,
        ))
    }
}

/// How many columns wholly east of the screen fit inside `front_px`, counted the way
/// [`Ledger::look_window`] lays its window out -- public, because a live caller that reports
/// the width of the window it was given must report the *same* number the ledger recorded,
/// and two rules that differ by one column on a camera that is mid-column is how a printed
/// statistic stops meaning anything: column `camera / 16 + step` for step `0..`,
/// so the screen is the first 16 and a column counts when its right edge is at or west of
/// the front.
pub fn columns_up_to(front_px: u32, camera: u16) -> u32 {
    let camera_column = u32::from(camera) / 16;
    if front_px < 16 {
        return 0;
    }
    let last_honest = (front_px - 16) / 16;
    last_honest.saturating_sub(camera_column + u32::from(SCREEN_COLUMNS - 1))
}

#[cfg(test)]
mod live_front_tests {
    use super::*;
    use crate::profile::loader_front_px;

    /// The rule SMB-229 published, in columns: a head 22, 23 or 24 columns out makes the
    /// honest window 6, 7 or 8 columns past the visible 16 -- and never 5, which is what a
    /// pixel-distance division suggested for a day.
    #[test]
    fn a_head_22_to_24_columns_out_buys_6_to_8_columns() {
        for camera in [0u16, 8, 255, 256, 313, 1000] {
            for head_column in [22u8, 23, 24] {
                let front = loader_front_px(
                    u8::try_from((u32::from(camera) / 16 + u32::from(head_column)) / 16).unwrap(),
                    ((u32::from(camera) / 16 + u32::from(head_column)) % 16) as u8,
                    camera,
                );
                let want = u32::from(head_column) - 16;
                assert_eq!(columns_up_to(front, camera), want, "camera {camera}");
            }
        }
    }

    /// The front and the column count agree cell for cell, which is what lets the cadence
    /// hand a byte to a ledger that was built around a flag.
    #[test]
    fn a_front_of_352_is_exactly_the_old_six_columns() {
        let mut ring = Ring::blank();
        for column in 0..32 {
            ring.set(column, 11, if column == 21 { 0x61 } else { 0x00 });
        }
        let mut by_front = Ledger::new();
        let mut by_count = Ledger::new();
        by_front
            .look_front(&ring, 0, 0, 352)
            .expect("352 px is six columns");
        by_count.look(&ring, 0, 0, MAX_AHEAD).unwrap();
        assert_eq!(
            by_front.cells().collect::<Vec<_>>(),
            by_count.cells().collect::<Vec<_>>(),
            "one rule, two doors"
        );
        assert!(by_front.is_terrain((0, 11)), "the screen is still terrain");
        assert!(
            !by_front.is_terrain((21, 11)),
            "the window is still a claim"
        );
    }

    /// A wider front buys the extra columns, and a head at the ceiling buys exactly two.
    #[test]
    fn a_farther_head_buys_the_columns_it_earned() {
        let mut ring = Ring::blank();
        ring.set(23, 3, 0x54);
        let mut ledger = Ledger::new();
        assert!(ledger.look_front(&ring, 0, 0, 352).is_ok());
        assert_eq!(ledger.byte_at((23, 3)), None, "352 px stops at column 21");
        ledger
            .look_front(&ring, 0, 0, 384)
            .expect("384 px is eight");
        assert_eq!(ledger.byte_at((23, 3)), Some(0x54));
        assert!(!ledger.is_terrain((23, 3)));
    }

    /// The ceiling bites, and a refused look records nothing.
    #[test]
    fn a_front_past_the_farthest_head_is_refused() {
        let mut ledger = Ledger::new();
        let why = ledger
            .look_front(&Ring::blank(), 0, 0, 400)
            .expect_err("no head has ever been 400 px out");
        assert!(why.contains("400"), "{why}");
        assert!(why.contains("8"), "the message names the ceiling: {why}");
        assert_eq!(ledger.cells().count(), 0, "a refused look wrote nothing");
    }
}
