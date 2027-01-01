//! The tile-buffer ring: the collision the game actually answers from, and nothing else.
//!
//! [`crate::frame`] reads what the cartridge *drew*. This module reads what it *kept*. For a bot
//! the two are not interchangeable, and the difference is measured rather than argued.
//! The census of all 32 levels (SMB-109) — every ring cell read beside the art that draws it,
//! every frame of an eastward walk — found one and the same drawn cell, four nametable ids
//! `$47 $47 $47 $47`, read over 51,690 cell-frames. The ring calls 17,152 of them solid and
//! 34,538 air. A picture is therefore not a function of solidity, and any predicate over the
//! picture inherits that error at a third of the cells of that class. The ring byte is:
//! within that class only those two bytes ever appear, and the ROM's own predicate over them
//! decides every one of the 51,690. Out in the open, that predicate missed 0 of the 8,038
//! frames in which the game said it was holding him.
//!
//! That is the whole argument for this layer. The picture is still the only place that says
//! what a thing *looks like*, which is a different question, and [`crate::frame`] keeps it.
//!
//! ## The geometry, from the probe itself
//!
//! `$E3F0` is the probe. Walked (file 0x63F8, and the address notes beside each line are
//! `PF67/edit70/q8/q11-feet-pred.txt` §1):
//!
//! ```text
//! E3F3  b9 b0 e3   lda $e3b0,y     ; x offset of this probe slot, out of a table
//! E3F7  75 86      adc $86,x       ; + his screen X          (LOW BYTE ARITHMETIC)
//! E3FB  b5 6d      lda $6d,x       ; + his X page
//! E3FD  69 00      adc #$00        ;      ... with the carry out of the line above
//! E3FF  29 01      and #$01        ; only page bit 0 survives: it selects the block
//! E405  4a 4a      lsr / lsr       ; -> column within the block
//! E408  20 e1 9b   jsr $9be1       ; base $0500 or $05D0, + column + 16 * row
//! E40D  b5 ce      lda $ce,x       ; his screen Y (low byte only)
//! E410  79 cc e3   adc $e3cc,y     ; + y offset of this probe slot
//! E413  29 f0      and #$f0        ; row band
//! E416  e9 20      sbc #$20        ; ring row 0 is addressed Y in [$20,$2F]
//! E41B  b1 06      lda ($06),y     ; <- THE RING BYTE, returned in $0003 with Z = "air"
//! ```
//!
//! Two things in that listing are load-bearing and both were paid for.
//!
//! **The block select is a carry, not a mask.** The address's bit 8 comes out of the ADC
//! between the screen byte and the probe's own x offset, so an offset that overflows the
//! screen byte flips blocks: at screen X 253 with the feet offset 3, the addressed pixel is
//! 256 and the cell lives in the *far* block. Masking the sum back to eight bits, which is
//! what this project's own probe did until SMB-108, reads the near block's column 0 and
//! reports solid ground as air. Six frames of a 3-4 walk were that error. [`probe_column`]
//! carries it properly, and [`pixel_column`] is the same law stated from the absolute pixel
//! instead of the screen byte, so the two can be checked against each other.
//!
//! **The row is his screen Y plus the slot's y offset, banded, and the band starts at $20.**
//! [`probe_row`] is that arithmetic and nothing else.
//!
//! ## The predicate
//!
//! The probe does not decide solidity; it hands back a byte and a zero flag. The player's
//! collision routine (`$DC64`-`$DE02`) decides it with one of three helpers, and the one
//! under his feet is `$DF9A`: compare the byte against a four-byte table indexed by its top
//! two bits.
//!
//! ```text
//! DF96  24 6d 8a c6                 FEET_T, file 0x5FA6
//! DF9A  20 b0 df    jsr $DFB0       ; X = id >> 6
//! DF9D  dd 96 df    cmp $DF96,x     ; carry set when id >= FEET_T[id >> 6]
//! ```
//!
//! so `id` carries him when it is not zero and is under its table entry. [`feet_solid`] is
//! that rule. It is exact: over 32 levels walked for 900 frames each, the 8,038 frames in
//! which the game called itself holding him all answered solid.
//!
//! ## Where the byte comes from
//!
//! The ring is not a second description of the level that might disagree with the picture.
//! One authored byte per cell feeds both, and the ROM reads that byte twice:
//!
//! ```text
//! 88D2  bd a1 06   lda $06a1,x     ; MetatileBuffer - the byte authored for this cell
//! 88DD  b9 08 8b   lda $8b08,y     ; the band's graphics table -> two tile ids -> nametable
//! 94E2  bd a1 06   lda $06a1,x     ; the SAME byte, one pass later
//! 94EE  d9 04 95   cmp $9504,y     ; BlockBuffLowBounds for that band: 10 51 88 c0
//! 94F1  b0 02      bcs $94f5       ; at or above the floor -> the ring keeps the byte
//! 94F3  a9 00      lda #$00        ; below it -> the ring gets air, and the tiles stay put
//! 94F7  91 06      sta ($06),y     ; <- THE RING WRITE
//! ```
//!
//! Two consequences, and both cost a measurement to see.
//!
//! **A picture can be floor or air, and only the byte knows which.** Tile pair `$47,$47` is
//! painted by authored `$47` (castle brick wall, under its band-1 floor `$51`, so the ring
//! holds `$00`) and by authored `$52` (the underground's terrain metatile, at or above the
//! floor, so the ring holds `$52` and [`feet_solid`] calls it solid). Scored over 32 levels
//! walked 900 frames each, that one picture fills 51,690 cell-frames, 34,538 of them over
//! ring `$00` and 17,152 over ring `$52` - 33 % of the cells a tile-only reader calls ground
//! are air. No set of tile ids can split them, because the split is a comparison in `$9504`
//! and not something in the pixels. Gödel rebuilt all 256 entries of the paired table at
//! `PF67/edit70/q8/q14-table-out.txt`, and scored against the same census it predicts 997,320
//! cell-frames' picture class with 0 mismatched classes.
//!
//! **Which is also where a simulator's world comes from.** The byte the ring stores is a
//! function of the level data and of nothing else at run time, so a level's collision map is
//! computable from the cartridge without booting it, which is the argument for the stored
//! world array this project keeps deferring. Reaching that needs the authoring interpreter
//! (`$9508` and the object commands that write `$06A1,x`) ported, not just this table, so it
//! is an argument and not a plan yet.
//!
//! The floor rule is not the whole story either: 976 cell-frames in the four `x-4` areas show
//! the white-wall picture over ring `$00` while 419,247 cells show it over `$62`, and the
//! writers that store `$00` into a live ring (`$BE35`, `$DE20`) have not been walked. SMB-109
//! carries that residue.
//!
//! ## What this layer still cannot say
//!
//! * **That he is standing.** [`Ring::supported`] is a claim about the map; the game's
//!   grounded flag is a claim about a state machine. SMB-109 measured the difference in both
//!   directions: 7 standing frames the map cannot see, and 1,866 airborne frames it cannot
//!   refuse, because the game had already committed him to falling. A caller that wants the
//!   flag must carry the state. The seven are one shape - a wall corner, his speed at zero -
//!   and which branch of the collision routine holds him there is still open.
//! * **What the ring will hold ahead of him.** This module reads a window; it does not
//!   reproduce the loader that fills it. The front of authored collision sits about 354 to
//!   370 pixels east of the camera, so the window is wider than the picture but nowhere near
//!   a search horizon, and a caller that needs ground it has not been shown must say
//!   `Unknown` rather than `Air`.
//! * **Lifts.** A lift lives in an object slot and is drawn as a sprite, so it is in neither
//!   the ring nor the picture. A supported frame over a ring cell reading `$00` is the
//!   signature, and this module reports it as unsupported, which is correct about the ring
//!   and incomplete about the world.
//! * **Which way a cell resists him.** One ring byte answers all seven probes, and the
//!   caller's branch decides whether the answer meant a floor, a wall or a ceiling; the feet
//!   test, the head test and the fill masks are three different tables over the same byte,
//!   and `$5F`/`$60` prove they can disagree. So [`feet_solid`] is not "solid", it is "solid
//!   underfoot", and a caller that needs the lateral answer has to go and read the side
//!   tests (`$DD80`, `$DDA1`) rather than borrow this one.
//! * **The head.** [`crate::blocks`] applies the head table after the coin, upward
//!   velocity and Y-residue gates. At or above its threshold the tile reverses
//!   the rise; lower nonzero ids enter the bump/break routine on dry terrain.

/// Where the ring starts in page zero-plus. The ring runs `$0500`-`$069F` (`$9BDD`-`$9BE6`).
pub const RING_BASE: usize = 0x0500;
/// Bytes between the near block and the far block.
pub const BLOCK_BYTES: usize = 0x00D0;
/// Bytes between one ring row and the next, which is also a cell's height in pixels.
pub const ROW_BYTES: usize = 0x0010;
/// Rows in the ring. Row 0 answers addressed Y in `$20`-`$2F`; row 12 the band above it.
pub const ROWS: usize = 13;
/// Columns in one block.
pub const COLS: usize = 16;
/// Columns in both blocks: the window's width in cells.
pub const WINDOW_COLS: usize = 32;
/// Pixels the window is wide. The indexing wraps here, so a world cell keeps a fixed byte
/// address only modulo this distance.
pub const WINDOW_PIXELS: u16 = 512;
/// The whole ring, in bytes.
pub const RING_BYTES: usize = WINDOW_COLS * ROWS;

/// The feet probe's x offset, out of the table at `$E3B0`. Slot 1 of seven.
pub const FEET_X_OFF: u16 = 0x03;
/// The feet probe's y offset, out of the table at `$E3CC`, for the shape group that answers
/// a small Mario.
pub const FEET_Y_OFF: u16 = 0x20;

/// Which two columns his feet are: the ROM's own pair, from its offset table.
///
/// `$E3B0` (file 0x63C0) holds the seven x offsets `08 03 0c 02 02 0d 0d`, shared by all
/// three shape groups, and the call sites name two of them:
///
/// ```text
/// DCFE  ...  ; feet point 1: x+$03, y+$20
/// DD07  ...  ; feet point 2: x+$0C, y+$20
/// ```
///
/// Slot 5 (`$0D`) is the one that *looks* like a second foot and is not: it is the side
/// probe, paired with y offsets `$08` and `$18` rather than with `$20`, which is why an
/// earlier note of mine called `$0D` a foot. Both feet share the y offset `$20` in the table
/// at `$E3CC` (`04 20 20 08 18 08 18 02 20 20 08 18 08 18 12`).
///
/// Scored against 8,038 frames in which the game called itself holding him, all 32 levels,
/// 900 frames each: read alone at the feet row, `$03` calls 166 of them air and `$0C` calls
/// 431 air. A frame counts as a miss only when *both* columns read `$00`, which is the
/// "either foot" shape of [`Ring::supported`], and then `$03|$0C` misses 7, while `$03|$0D` misses
/// 0. Exactly 24 of the 256 pairs answer the whole population, and they are precisely the
/// combinations of `{00 01 02 03}` with `{0d 0e 0f}`; the same 24 hold at lag 1, one frame
/// earlier.
///
/// So the pair the ROM walks is 7 frames worse than the best pair on this evidence. I keep
/// the ROM's pair. `$0D` scoring perfectly is a fact about one walk, and 7 of 8,038 is 0.09 %
/// of frames in which the emulator says he stands and both of the game's own feet probes say
/// there is nothing there, which is not noise: it is a branch somewhere that sets the
/// grounded flag without asking the feet test. Adopting `$0D` to make the number look clean
/// would hide the one interesting thing in the table. The candidate is the side/corner path
/// reached at `$DD13` and `$DD5E`, which sets `$001D` from a side or corner probe rather
/// than from a foot; unwalked, so stated as a suspect and not as an answer.
pub const FEET_X_OFFS: [u16; 2] = [FEET_X_OFF, 0x0C];

/// The side/leading-edge probe, x offset `$0D` in the same table at `$E3B0`, used with y
/// offsets `$08` and `$18` and not with the feet offset.
///
/// Named here because it is the column a planner most wants to look at - the cell he is
/// about to be clamped against - and because it is easy to mistake for a foot. It is not:
/// see [`FEET_X_OFFS`].
pub const SIDE_X_OFF: u16 = 0x0D;

/// The side/trailing-edge probe, x offset `$02`, read with the same y offsets as
/// [`SIDE_X_OFF`] and in the same table at `$E3B0` (slots 3 and 4 are both `$02`).
///
/// The pair is read west first, then east, and the first hit owns the frame; SMB-119
/// watched both.  `x+$02` rather than `x+$00` is why the body box is `[x, x+14)` and not
/// `[x, x+16)`: the two probes are inset from the 16-px cell he stands in by 2 and 3.
pub const SIDE_BACK_X_OFF: u16 = 0x02;

/// The feet-solid table, `$DF96` (file 0x5FA6), indexed by `id >> 6`.
pub const FEET_T: [u8; 4] = [0x24, 0x6D, 0x8A, 0xC6];
/// The head table, `$DF8B` (file 0x5F9B), same indexing, reached through `$DF8F`.
///
/// `$DCD8` takes carry-set to the hard-ceiling response.
pub const HEAD_T: [u8; 4] = [0x10, 0x61, 0x88, 0xC4];

/// The two ids `$DEBD` refuses on **both** paths: `CMP #$5f / BEQ / CMP #$60 / RTS`, called at
/// `$DD2D` before a landing and at `$DD9C` inside the corner loop. They are the water of 6-2 and
/// 7-2, under `$6D` and so feet-solid by the table alone, and never the floor of anything.
/// SMB-108 had this veto for the feet path; SMB-284 read the `$DD9C` call site and found the side
/// path shares it, which is why SMB-157's probe census has no `$5F`/`$60` in either of its sets.
pub const DEBD_VETO: [u8; 2] = [0x5F, 0x60];

/// The one-way lid, `$1C`/`$6B`: the corner loop skips these outright at `$DD78`/`$DD7C`, before
/// the bound is ever taken, so a body walks through a cell the feet law stands on. SMB-157
/// enumerated exactly this pair as the only difference between its upper and lower probe censuses;
/// SMB-282 decoded the drawing and found it is the lid over a `$1F`/`$6C` pipe mouth at pixel 2 656
/// in 1-2 and 2 992 in 4-2, and what opens it is still untested.
pub const ONE_WAY_LID: [u8; 2] = [0x1C, 0x6B];

/// The authoring mask at `$9504` (SMB-108): the id from which each class is *laid* at all. A ring
/// id at or above its class's entry is a cell some level actually fills, which is the denominator
/// SMB-284 counted its 54 and 52 over. It is a statement about level data and not about solidity,
/// so neither [`feet_solid`] nor [`feet_solid_by_rule`] consults it.
pub const FLOOR_MASK: [u8; 4] = [0x10, 0x51, 0x88, 0xC0];

/// The row that answers a probe at screen Y `y` with slot offset `y_off`, or `None` when the
/// addressed band falls outside the ring.
///
/// This is `$E40D`-`$E418`: `(Y + y_off) & $F0 - $20`, divided by the row stride. Only the
/// low byte of his Y takes part and the carry out of that addition is thrown away, so once
/// `Y + y_off` passes `$FF` the subtraction underflows and the ROM's own row lands outside
/// the ring. This function answers `None` for any band outside the 13 rows.
///
/// The ROM does not have that answer. Its row byte is an 8-bit `Y` index onto a 208-byte
/// block, so the band `$F0` indexes `$D0` past the start of the block, which is the start of
/// the *other* block: the arithmetic says a body answered at that band is read from the far
/// half of the ring, same column, its row 0. That is arithmetic off the listing and not an
/// observation. Nobody has been seen standing there, and a body low enough to reach it is a
/// body the game is already killing.
pub fn probe_row(y: u8, y_off: u16) -> Option<usize> {
    let band = usize::from(((u16::from(y) + y_off) & 0xF0) as u8);
    let row = band.checked_sub(0x20)? / ROW_BYTES;
    (row < ROWS).then_some(row)
}

/// Which ring cell holds the absolute pixel `x`, as `(block, column)` folded into one index.
///
/// The ROM computes this from a screen byte and a page parity; this is the same address
/// stated from the pixel, which is the form a caller that is *predicting* a position needs.
/// Only bit 8 of `x` selects the block, so the window wraps every [`WINDOW_PIXELS`].
pub fn pixel_column(x: u16) -> usize {
    usize::from((x >> 8) & 1) * COLS + usize::from((x >> 4) & 0x0F)
}

/// Which ring cell the ROM's probe addresses, from his screen byte and his page parity.
///
/// `parity` is bit 0 of the X page byte (`$006D`), `x_off` the slot's own offset. The carry
/// out of `screen + x_off` belongs to the block select: see the module header, and
/// [`pixel_column`] for the equivalent statement that cannot get it wrong.
pub fn probe_column(screen: u8, parity: u16, x_off: u16) -> usize {
    let sum = u16::from(screen) + x_off;
    let carried = u16::from(sum > 0xFF);
    usize::from((parity ^ carried) & 1) * COLS + usize::from((sum & 0xFF) >> 4)
}

/// The byte offset of one ring cell inside the [`RING_BYTES`] window.
pub fn offset(column: usize, row: usize) -> usize {
    column / COLS * BLOCK_BYTES + column % COLS + row * ROW_BYTES
}

/// The RAM address of one ring cell, for a reader holding a pair and no window.
///
/// [`offset`] is written for the [`Ring`] window, whose layout is the raw layout: block
/// base, then `row * $10 + col`. A probe that addressed one cell by hand and never built
/// a window needs the same arithmetic, and this is the only place it is written -- the
/// address belongs to the geometry, not to whichever reader happens to need it.
pub fn cell_address(column: usize, row: usize) -> u16 {
    u16::try_from(RING_BASE + offset(column, row))
        .expect("the ring runs $0500-$069F, inside 16-bit RAM")
}

/// Whether a ring byte carries him. `$DF9A`'s rule, and exact over 8,038 standing frames.
///
/// Two bytes are solid here and do not hold him anyway, because a different routine answers
/// them: `$5F`/`$60`, the water of 6-2 and 7-2, which `$DD2D` sends to `$DEBD` instead of
/// letting him stand. Neither is ever the floor of anything, so a caller that reads this as
/// "walkable" is making its own claim.
pub fn feet_solid(id: u8) -> bool {
    id != 0 && id < FEET_T[usize::from(id >> 6)]
}

/// Whether the cartridge's **feet law** stands on this id, stated as the rule the cartridge
/// actually runs rather than as the table: [`DEBD_VETO`] first, then `$DF9A`'s bound
/// `id < FEET_T[id >> 6]`. SMB-284 derived the four tests from the call sites (`$DD2D JSR $DEBD`,
/// then `$DF9A` reached from `$DD1D`, `$DD80` and `$DDA1`) and counted 54 live ids under it.
///
/// It differs from [`feet_solid`] on exactly two ids, `$5F` and `$60`. The old predicate is the
/// table alone and was measured over 8,038 standing frames, none of which stood on water, so the
/// two have never been seen to disagree in play; the veto is a call-site read, not a frame.
/// **No caller uses this one yet** — SUPPORT-ID-01 step 1 lands the rule and its table test, and
/// the caller that needs it is decided by step 2's divergence count.
///
/// The air test belongs to the caller, not to this rule: SMB-284's statement of the feet law has
/// no `id != 0` because the feet pass tests air before calling and `$00` sits under every bound.
/// The guard is kept here so a reader holding a bare byte is never told that a hole in the world
/// is a floor; over live ids ([`FLOOR_MASK`]) it changes no count, because no live id is `$00`.
pub fn feet_solid_by_rule(id: u8) -> bool {
    id != 0 && !DEBD_VETO.contains(&id) && id < FEET_T[usize::from(id >> 6)]
}

/// Whether the cartridge's **corner/side loop** resists him on this id: air resists nothing
/// (`$DD73`), the one-way lid is skipped before the bound (`$DD78`/`$DD7C`), `$DEBD` vetoes the
/// water (`$DD9C`), and then the same bound the feet path takes (`$DD80`/`$DDA1`).
///
/// 52 live ids pass it — [`feet_solid_by_rule`]'s 54 less [`ONE_WAY_LID`], which is SMB-157's
/// upper-vs-lower probe difference read off the code instead of off the bytes.
///
/// Two escapes are deliberately **not** modelled, because both are state and not id: `$1F`/`$6C`
/// stop resisting and become a pipe entry at `$DDFA` (SMB-157's conditional class, measured by
/// SMB-283 — painting it under a grounded right-facing walk takes him into mode `$02`), and
/// `$67`/`$68` resist only while `$070E` is zero (`$DDAE`/`$DEDD`, SMB-157 and SMB-281 — the class
/// that ends 1-2 and 4-2). Both read `true` here: that is the answer for the state every one of
/// our runs has been in, and the wrong answer the moment that state moves. A caller that needs
/// them has to carry the state, exactly as [`Ring::supported`] cannot carry the grounded flag.
pub fn side_solid_by_rule(id: u8) -> bool {
    feet_solid_by_rule(id) && !ONE_WAY_LID.contains(&id)
}

/// Threshold separating a hard head response from the block handler. Coin and
/// motion gates precede this comparison in [`crate::blocks::State::head`].
pub fn head_t(id: u8) -> u8 {
    HEAD_T[usize::from(id >> 6)]
}

/// What the machine's feet law sees on one frame: the byte at the left foot column, the
/// byte at the right foot column, and the byte it actually consults (`None` when both are
/// air). Produced by [`Ring::rom_feet`]; the letter says which column it came from.
pub type FeetReading = (u8, u8, Option<(u8, char)>);

/// A frame of the ring, copied out of RAM.
///
/// A copy rather than a borrow, because the game rewrites columns of it while a caller
/// thinks, and a plan that reads a moving buffer gets an answer about a world that has
/// already moved. Copying also makes the window's contents a value that a test can build.
#[derive(Clone, Debug, PartialEq, Eq)]

pub struct Ring {
    /// Row-major over [`offset`].
    bytes: [u8; RING_BYTES],
    /// Bit 0 of the X page byte at capture time, kept so [`Ring::feet`] can address cells the
    /// way the ROM's probe does instead of trusting a caller's arithmetic.
    parity: u16,
    /// His screen X at capture time.
    screen_x: u8,
    /// His screen Y at capture time.
    screen_y: u8,
}

impl Ring {
    /// Copy the ring out of a RAM image. `ram` must reach `$069F`; `parity` is bit 0 of
    /// `$006D`, and the two screen bytes are `$0086` and `$00CE`.
    pub fn capture(ram: &[u8], parity: u16, screen_x: u8, screen_y: u8) -> Option<Self> {
        let end = RING_BASE + RING_BYTES;
        let window = ram.get(RING_BASE..end)?;
        let mut bytes = [0u8; RING_BYTES];
        for (at, row) in window.chunks(BLOCK_BYTES).take(2).enumerate() {
            let block = at * COLS;
            for r in 0..ROWS {
                let src = r * ROW_BYTES;
                let dst = offset(block, r);
                if let Some(cells) = row.get(src..src + COLS) {
                    bytes[dst..dst + COLS].copy_from_slice(cells);
                }
            }
        }
        Some(Self {
            bytes,
            parity: parity & 1,
            screen_x,
            screen_y,
        })
    }

    /// A ring built cell by cell, for a caller that is fabricating a level.
    pub fn blank() -> Self {
        Self {
            bytes: [0u8; RING_BYTES],
            parity: 0,
            screen_x: 0,
            screen_y: 0,
        }
    }

    /// An empty ring with a probe position attached: the form a caller needs to ask "would
    /// this fabricated level hold him here".
    pub fn at(parity: u16, screen_x: u8, screen_y: u8) -> Self {
        Self {
            bytes: [0u8; RING_BYTES],
            parity: parity & 1,
            screen_x,
            screen_y,
        }
    }

    /// The byte at one cell of the window.
    pub fn byte(&self, column: usize, row: usize) -> u8 {
        self.bytes[offset(column % WINDOW_COLS, row)]
    }

    /// Write one cell of the window.
    pub fn set(&mut self, column: usize, row: usize, id: u8) {
        let at = offset(column % WINDOW_COLS, row);
        self.bytes[at] = id;
    }

    /// The byte the feet probe reads at slot offset `x_off`: solid means the game answers
    /// there, whatever the picture says about it.
    pub fn feet_cell(&self, x_off: u16, y_off: u16) -> Option<u8> {
        let row = probe_row(self.screen_y, y_off)?;
        Some(self.byte(probe_column(self.screen_x, self.parity, x_off), row))
    }

    /// Whether either foot point holds him: the ROM's feet probes over its own map.
    ///
    /// This is NOT the game's grounded flag, and the gap is measured, both ways, over 8,038
    /// frames the game called itself holding him and 10,492 frames it called him airborne:
    ///
    /// * 7 of the standing frames it answers as air. All seven are one shape: he is pressed
    ///   against a wall with his speed at zero, and the cell his east edge overlaps is solid
    ///   while both foot columns are air. The game holds him on that corner; the feet probes
    ///   cannot see it.
    /// * 1,866 of the airborne frames it answers as held, and the game's own state byte names
    ///   them: "walked off an edge", a decision that he has left the surface, latched until
    ///   something catches him. Geometrically those frames are the same as standing - same
    ///   cell under the foot, air above it - so no predicate on the ring can separate them,
    ///   because the ring is a map and the flag is a state.
    ///
    /// Read it as "a surface is under one of his feet", which is what a planner wants when it
    /// asks where he could stand, and not as "the game is holding him this frame".
    ///
    /// `Some(false)` means the ring refuses him; that is weaker than "he falls", because a
    /// lift is not in the ring and a ledge behind his heel is not either. `None` means the
    /// probe's row fell outside the ring, which is a question about his Y and not about the
    /// floor.
    pub fn supported(&self) -> Option<bool> {
        let row = probe_row(self.screen_y, FEET_Y_OFF)?;
        Some(
            FEET_X_OFFS
                .iter()
                .any(|off| self.feet_solid_at(probe_column(self.screen_x, self.parity, *off), row)),
        )
    }

    /// The two foot bytes and which one the machine actually consults.
    ///
    /// SMB-156 read the law out of `$DD06`-`$DD18`: the routine probes the left foot, saves
    /// it, probes the right foot into `$00`, then `pla`/`bne $dd1d` -- so the **left** byte
    /// is the one that reaches the ladder at `$DF9A`, the right byte answers only when the
    /// left is `$00`, and `beq $dd5e` leaves when both are `$00`. The ladder is therefore
    /// never consulted with a zero byte, and the byte that decides is the first non-zero
    /// column rather than any predicate over the pair.
    ///
    /// `(left, right, decides)`; `decides` is `None` only when both columns are air, and the
    /// outer `None` means his feet row fell outside the ring.
    pub fn rom_feet(&self) -> Option<FeetReading> {
        let row = probe_row(self.screen_y, FEET_Y_OFF)?;
        let col = |off: u16| self.byte(probe_column(self.screen_x, self.parity, off), row);
        let (left, right) = (col(FEET_X_OFFS[0]), col(FEET_X_OFFS[1]));
        let decides = if left != 0 {
            Some((left, 'L'))
        } else if right != 0 {
            Some((right, 'R'))
        } else {
            None
        };
        Some((left, right, decides))
    }

    /// Whether the byte the machine really reads resists him -- [`Ring::rom_feet`] then
    /// [`feet_solid`], in that order.
    ///
    /// This differs from [`Ring::supported`] on exactly one class of frame: the left column
    /// non-zero and **not** solid while the right column is solid, where the union holds him
    /// up and the cartridge declines him. That class has never been sighted in RAM -- support
    /// measured 98.92 % for either foot against 98.89 % for the left alone over 9 252 frames
    /// (SMB-150) -- and the test below builds it by hand so the difference stays a fact of
    /// this model rather than a rumour about a ROM.
    pub fn supported_rom(&self) -> Option<bool> {
        let (_, _, decides) = self.rom_feet()?;
        Some(decides.is_some_and(|(byte, _)| feet_solid(byte)))
    }

    /// Whether the cell at `column`, `row` carries him.
    pub fn feet_solid_at(&self, column: usize, row: usize) -> bool {
        feet_solid(self.byte(column, row))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The two statements of the address law agree, including where the carry flips blocks.
    ///
    /// Checked over every parity, every screen byte and every offset a probe slot could
    /// hold. A disagreement is a bug in one of them, and until SMB-108 there was one.
    #[test]
    fn probe_law_agrees_with_the_pixel_law() {
        for parity in 0..2u16 {
            for screen in 0..=255u8 {
                for x_off in 0..=0x20u16 {
                    let page = parity * 256;
                    let absolute = page + u16::from(screen);
                    assert_eq!(
                        probe_column(screen, parity, x_off),
                        pixel_column(absolute + x_off),
                        "screen {screen} parity {parity} offset {x_off}"
                    );
                }
            }
        }
    }

    /// SMB-108's bug, kept as a test: masking the sum back to a byte reads the near block.
    #[test]
    fn an_offset_that_overflows_the_screen_byte_changes_block() {
        let carried = probe_column(253, 0, FEET_X_OFF);
        assert_eq!(
            carried, COLS,
            "the far block's column 0, not the near one's"
        );
        assert_ne!(carried, 0, "column 0 of the block he is not standing over");
        // And with the parity already flipped, the same overflow flips it back.
        assert_eq!(probe_column(253, 1, FEET_X_OFF), 0);
    }

    /// Row 11 answers a small Mario standing at screen Y 176, which is the row every
    /// measured standing frame was scored in.
    /// The one frame where the union and the machine disagree, built by hand: SMB-156's law
    /// is `first non-zero foot, then the ladder`, and `.any()` is not that law. `$61` is
    /// feet-solid and `$24` is not (band 0 bounds at `$24`, so `$24 >= $24` fails), which
    /// makes a left `$24` over a right `$61` the discriminating cell pair.
    #[test]
    fn the_union_and_the_rom_law_disagree_on_a_solid_right_foot_over_a_refusing_left_one() {
        let parity = 0;
        let screen_x = 100;
        let row = probe_row(0x40, FEET_Y_OFF).expect("0x40 addresses a ring row");
        let mut ring = Ring::at(parity, screen_x, 0x40);
        ring.set(
            probe_column(screen_x, parity, FEET_X_OFFS[0]),
            row,
            0x24,
            // left foot: non-zero, and at the bound, so the ladder refuses it
        );
        ring.set(probe_column(screen_x, parity, FEET_X_OFFS[1]), row, 0x61);
        // right foot: solid.
        assert!(
            !feet_solid(0x24) && feet_solid(0x61),
            "the pair must be the pair"
        );

        assert_eq!(
            ring.supported(),
            Some(true),
            "the union sees the right foot and holds him up"
        );
        assert_eq!(
            ring.supported_rom(),
            Some(false),
            "the machine consults the left foot, and the left foot declines him"
        );
        let (left, right, decides) = ring.rom_feet().expect("0x40 is inside the ring");
        assert_eq!((left, right), (0x24, 0x61));
        assert_eq!(
            decides,
            Some((0x24, 'L')),
            "the left byte is the one that decides"
        );
    }

    /// And the fallback the other way: an air left column hands the answer to the right one,
    /// which is why the two laws agree on nearly every real frame.
    #[test]
    fn an_air_left_foot_hands_the_answer_to_the_right_one() {
        let parity = 0;
        let screen_x = 100;
        let row = probe_row(0x40, FEET_Y_OFF).expect("0x40 addresses a ring row");
        let mut ring = Ring::at(parity, screen_x, 0x40);
        ring.set(probe_column(screen_x, parity, FEET_X_OFFS[1]), row, 0x61);
        let (left, right, decides) = ring.rom_feet().expect("0x40 is inside the ring");
        assert_eq!((left, right), (0x00, 0x61));
        assert_eq!(
            decides,
            Some((0x61, 'R')),
            "the right byte answers only because the left is air"
        );
        assert_eq!(ring.supported_rom(), Some(true));
        assert_eq!(ring.supported(), Some(true), "and here the two laws agree");
    }

    #[test]
    fn rows_are_the_rom_bands() {
        assert_eq!(probe_row(176, FEET_Y_OFF), Some(11));
        assert_eq!(probe_row(0, FEET_Y_OFF), Some(0), "band $20 is row 0");
        assert_eq!(
            probe_row(0xE0, FEET_Y_OFF),
            None,
            "the addition carries out of the byte, so this is not a row at all"
        );
        // And past the end of the byte the addition carries, the ROM throws that carry away,
        // and its subtraction underflows. The honest answer there is `None`, not a row.
        assert_eq!(probe_row(0xF0, FEET_Y_OFF), None, "Y $F0 + $20 overflows");
        assert_eq!(
            probe_row(0xC0, FEET_Y_OFF),
            Some(12),
            "band $E0 is row 12, the last one the ring has"
        );
        assert_eq!(
            probe_row(0xD0, FEET_Y_OFF),
            None,
            "band $F0 would be row 13, and there is no row 13"
        );
    }

    /// The ids a level actually authors, transcribed from the census of all 32 levels
    /// (`buf2/bridge-*.txt` footers and `buf/bridge-score-out.txt`, which live on the
    /// owner's workstation). Every one of them except `$00` is table-solid, which is why no
    /// standing frame in 8,038 was ever refused.
    #[test]
    fn the_authored_alphabet_is_exactly_the_solid_one() {
        const SEEN: [u8; 24] = [
            0x00, 0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x1b, 0x22,
            0x51, 0x52, 0x54, 0x55, 0x58, 0x5f, 0x60, 0x61, 0x62, 0x65,
        ];
        for id in SEEN {
            assert_eq!(
                feet_solid(id),
                id != 0,
                "{id:02x} disagrees with the census"
            );
        }
        // The five that have actually held him.
        for id in [0x51u8, 0x54, 0x55, 0x61, 0x69] {
            assert!(feet_solid(id), "{id:02x} held him and this table denies it");
        }
        // Present in a ring and inert: the table itself refuses it.
        assert!(!feet_solid(0x24), "art-space $24 is not a floor");
    }

    /// `$5F` and `$60` are the two bytes this predicate gets wrong about the world, and the
    /// reason is a different routine, not a different table entry.
    #[test]
    fn water_is_solid_here_and_walkable_nowhere() {
        assert!(feet_solid(0x5f) && feet_solid(0x60));
    }

    /// Half a body on a ledge is the rule, so one foot alone is enough.
    #[test]
    fn either_foot_holds_him() {
        let west = probe_column(100, 0, FEET_X_OFFS[0]);
        let east = probe_column(100, 0, FEET_X_OFFS[1]);
        assert_ne!(west, east, "the two probes must be able to disagree");
        let row = probe_row(176, FEET_Y_OFF).unwrap_or(11);

        let mut ring = Ring::at(0, 100, 176);
        assert_eq!(ring.supported(), Some(false), "nothing under either foot");

        ring.set(west, row, 0x54);
        assert_eq!(
            ring.supported(),
            Some(true),
            "the western foot alone is enough"
        );
        ring.set(west, row, 0x00);
        ring.set(east, row, 0x54);
        assert_eq!(
            ring.supported(),
            Some(true),
            "and so is the eastern foot alone"
        );

        // A byte the table refuses is not a floor even though the ring holds it.
        ring.set(east, row, 0x24);
        assert_eq!(
            ring.supported(),
            Some(false),
            "a present-but-inert byte holds nobody"
        );
    }

    /// A capture reads the two blocks at their real addresses and nothing else.
    #[test]
    fn a_capture_reads_both_blocks() {
        let mut ram = vec![0u8; RING_BASE + RING_BYTES + 1];
        ram[RING_BASE + 3 + 11 * ROW_BYTES] = 0x54;
        ram[RING_BASE + BLOCK_BYTES + 5 + 11 * ROW_BYTES] = 0x61;
        let ring = Ring::capture(&ram, 0, 0, 176).expect("window");
        assert_eq!(ring.byte(3, 11), 0x54);
        assert_eq!(ring.byte(COLS + 5, 11), 0x61);
        assert_eq!(ring.byte(3, 10), 0);
        // A RAM image one byte short of the window is refused, not read past.
        ram.pop();
        assert!(Ring::capture(&ram[..RING_BASE + RING_BYTES - 1], 0, 0, 176).is_none());
    }

    /// The window wraps: 512 px east of a cell is the same byte, and that is a fact a caller
    /// predicting a position has to survive.
    #[test]
    fn the_window_wraps_at_512_pixels() {
        assert_eq!(pixel_column(80), pixel_column(80 + WINDOW_PIXELS));
        assert_ne!(pixel_column(80), pixel_column(80 + 16));
    }
    /// How many ids a rule calls solid, over the ids a level can actually lay ([`FLOOR_MASK`]).
    /// A local helper on purpose: SUPPORT-ID-01 step 1 adds no behaviour, so the denominator the
    /// assertion needs lives with the assertion.
    fn live_ids(rule: fn(u8) -> bool) -> Vec<u8> {
        (0..=0xFFu8)
            .filter(|id| *id >= FLOOR_MASK[usize::from(id >> 6)] && rule(*id))
            .collect()
    }

    fn expand(ranges: &[(u8, u8)]) -> Vec<u8> {
        ranges.iter().flat_map(|&(lo, hi)| lo..=hi).collect()
    }

    /// The two rules counted the way SMB-284 counted them, and the four ids where the table, the
    /// feet rule and the side rule part company.
    ///
    /// SMB-284 prints "live ring ids: 118" because the ids it walks are the ones the ROM's four
    /// metatile tables draw; `id >= FLOOR[class]` alone is 215 ids over the whole byte. Both
    /// denominators give the same 54 and 52, because every id either rule calls solid is drawn.
    #[test]
    fn the_two_rules_are_54_and_52_live_ids_apart_from_four() {
        let feet = live_ids(feet_solid_by_rule);
        let side = live_ids(side_solid_by_rule);
        let table = live_ids(feet_solid);
        assert_eq!(
            feet.len(),
            54,
            "SMB-284: 54 live ids are feet-solid by the rule"
        );
        assert_eq!(
            side.len(),
            52,
            "SMB-284: 52 live ids resist sideways by the rule"
        );
        assert_eq!(
            table.len(),
            56,
            "the table alone has two more, and they are water"
        );

        let vetoed: Vec<u8> = table
            .iter()
            .copied()
            .filter(|i| !feet_solid_by_rule(*i))
            .collect();
        assert_eq!(vetoed, DEBD_VETO, "the rule drops exactly $DEBD's two ids");
        let lid: Vec<u8> = feet
            .iter()
            .copied()
            .filter(|i| !side_solid_by_rule(*i))
            .collect();
        assert_eq!(lid, ONE_WAY_LID, "the side rule drops exactly the lid pair");
        // The four together, which is the sentence the facts page carries: between the table's
        // live set and the side rule's, the difference is exactly `$1C $5F $60 $6B`.
        let apart: Vec<u8> = table
            .iter()
            .copied()
            .filter(|i| !side_solid_by_rule(*i))
            .collect();
        assert_eq!(apart, vec![0x1C, 0x5F, 0x60, 0x6B]);

        // Over the whole byte: SMB-157's "feet set size 96" for the table, 94 for the feet rule,
        // 92 for the side rule.
        assert_eq!((0..=0xFFu8).filter(|i| feet_solid(*i)).count(), 96);
        assert_eq!((0..=0xFFu8).filter(|i| feet_solid_by_rule(*i)).count(), 94);
        assert_eq!((0..=0xFFu8).filter(|i| side_solid_by_rule(*i)).count(), 92);
    }

    /// Where the old predicate was *measured*, the new rules must not contradict it.
    ///
    /// SMB-157 enumerated both corner probes over every id
    /// (`~/.local/state/smb/evidence/SMB-157/w0-sets2.out`): 88 ids refuse the lower cell whatever
    /// the state, 86 refuse the upper one, and its own footer says the only difference is
    /// `1c 6b`. Those ranges are the census the old law was checked against, so the rules have to
    /// reproduce all three statements — and they do. The one place the rule disagrees with the
    /// table is outside them: `$5F`/`$60` are in neither set (the census files them under
    /// "never refuses … water 2"), so [`DEBD_VETO`] contradicts nothing that was ever measured
    /// with a body standing on it. That is the whole of the difference between the two feet
    /// predicates, and it comes from `$DD2D`'s call site rather than from a frame.
    #[test]
    fn the_rules_reproduce_smb_157s_probe_census() {
        // probe B, lower cell (x+$02 / x+$0D at band(Y+$18)):
        // 01-1e 20-23 40-5e 61-66 69-6b 80-89 c0-c1 c4-c5
        const LOWER: [(u8, u8); 8] = [
            (0x01, 0x1E),
            (0x20, 0x23),
            (0x40, 0x5E),
            (0x61, 0x66),
            (0x69, 0x6B),
            (0x80, 0x89),
            (0xC0, 0xC1),
            (0xC4, 0xC5),
        ];
        // probe A, upper cell (band(Y+$08)): the same set without `$1C` and `$6B`.
        const UPPER: [(u8, u8); 9] = [
            (0x01, 0x1B),
            (0x1D, 0x1E),
            (0x20, 0x23),
            (0x40, 0x5E),
            (0x61, 0x66),
            (0x69, 0x6A),
            (0x80, 0x89),
            (0xC0, 0xC1),
            (0xC4, 0xC5),
        ];
        let lower = expand(&LOWER);
        let upper = expand(&UPPER);
        assert_eq!(
            lower.len(),
            88,
            "probe B's census size, as its footer prints it"
        );
        assert_eq!(
            upper.len(),
            86,
            "probe A's census size, as its footer prints it"
        );

        for id in &lower {
            assert!(
                feet_solid(*id) && feet_solid_by_rule(*id),
                "{id:02x} refused the lower cell in the census; neither feet law may lose it"
            );
        }
        for id in &upper {
            assert!(
                side_solid_by_rule(*id),
                "{id:02x} refused the upper cell in the census; the side rule denies it"
            );
        }
        // The census's own finding, reproduced: the two sets differ by the lid pair, and the rule
        // puts that difference on the side path, where SMB-284 read the skip at $DD78/$DD7C.
        let only_lower: Vec<u8> = lower
            .iter()
            .copied()
            .filter(|i| !upper.contains(i))
            .collect();
        assert_eq!(only_lower, ONE_WAY_LID.to_vec());
        // Neither census contains the water, so the new veto cannot contradict a measured frame.
        assert!(lower.iter().all(|i| !DEBD_VETO.contains(i)));
        assert!(upper.iter().all(|i| !DEBD_VETO.contains(i)));
        // The four conditional ids read solid under both rules: that is the default state, and
        // deliberately not the whole law. See side_solid_by_rule.
        for id in [0x1Fu8, 0x67, 0x68, 0x6C] {
            assert!(
                feet_solid_by_rule(id) && side_solid_by_rule(id),
                "{id:02x} is the conditional class; its escape is state, not id"
            );
        }
    }

    /// The authored alphabet of `the_authored_alphabet_is_exactly_the_solid_one`, read against
    /// the rule: it keeps every id the table kept except the two water bytes, and those were
    /// recorded as authored-but-never-stood-on, which is exactly what `$DEBD` says.
    #[test]
    fn the_rule_keeps_the_authored_alphabet_except_the_water() {
        const SEEN: [u8; 24] = [
            0x00, 0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x1b, 0x22,
            0x51, 0x52, 0x54, 0x55, 0x58, 0x5f, 0x60, 0x61, 0x62, 0x65,
        ];
        let lost: Vec<u8> = SEEN
            .iter()
            .copied()
            .filter(|i| feet_solid(*i) && !feet_solid_by_rule(*i))
            .collect();
        assert_eq!(
            lost,
            DEBD_VETO.to_vec(),
            "water is the only thing the rule takes back"
        );
        for id in SEEN {
            assert_eq!(
                feet_solid_by_rule(id),
                id != 0 && !DEBD_VETO.contains(&id),
                "{id:02x} is authored, so the rule should answer for it"
            );
        }
    }
}
