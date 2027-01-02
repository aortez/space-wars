//! L2 frame: what is drawn, where it is, and an identity for it that survives a
//! bank switch or a re-release.
//!
//! Terrain comes from the PPU, not RAM. The snapshot is taken at a frame
//! boundary, the scroll latch `t` rather than the current address `v` is the
//! reliable origin, tiles are identified by CHR pattern hash rather than tile
//! number, and a cell named by a *world* pixel is resolved through the
//! cartridge's own mirroring. Each of those is a decode trap documented in
//! `docs/nes-world-model-reader.md`, and each one is here because the alternative
//! was measured to be wrong.
//!
//! The enemy slots are here rather than in the profile for the same reason the
//! nametable period is: an enemy's position is only meaningful relative to the
//! camera, so reading one needs L2's arithmetic and not just L1's addresses.

use crate::profile::{
    ENEMY_ACTIVE, ENEMY_RIDER, ENEMY_TYPE, ENEMY_X_PAGE, ENEMY_X_SCREEN, ENEMY_Y_PAGE,
    ENEMY_Y_SCREEN, Enemy, FLOAT_GROUNDED, FLOAT_STATE, LIFT_RIDER_BY_SLOT_MAX, SmbState, V_SPEED,
    X_PAGE, X_SCREEN, Y_PAGE, Y_SCREEN, absolute_x, is_lift_type,
};
use crate::ring;
use engine_nes::{CHR_MEMORY_BYTES, FRAME_PIXELS, FRAME_WIDTH, Mirroring, NesMachine};

/// `$00CE` to the top edge of the block the player stands on, in framebuffer
/// pixels. The drawn sprite sits 32 pixels below the stored Y; see `player_tile`.
pub const PLAYER_FEET_OFFSET_PIXELS: i16 = 32;

// Terrain geometry. The NES renders 256x240 of a 32x30-tile nametable pair,
// and SMB crops the top 8 pixels, so 28 tile rows are on screen.
pub const TILE_COLUMNS: usize = 32;

pub const TILE_ROWS: usize = 28;

pub const TILE_CELLS: usize = TILE_COLUMNS * TILE_ROWS;

pub const TOP_CROP_PIXELS: i16 = 8;

pub const NAMETABLE_PIXEL_PERIOD: u16 = 512;

pub const NAMETABLE_ROW_PERIOD: u16 = 480;

/// Tile rows on one vertical nametable page.
///
/// `NAMETABLE_ROW_PERIOD` counts the pair of them: 480 pixels is two pages of 30
/// rows of 8, which is why `tile_id_at` takes its page bit from `tile_y / 30`.
const NAMETABLE_PAGE_ROWS: i16 = 30;

/// Everything DirtSim's `NesPpuSnapshot` holds, read out of the Rust core at
/// one instant. Borrowing the machine instead would let a later frame move the
/// state under a reader that compares pixels with tiles.
pub struct PpuBytes {
    pub frame_id: u64,
    pub v: u16,
    pub t: u16,
    pub fine_x: u8,
    pub control: u8,
    pub chr: [u8; CHR_MEMORY_BYTES],
    pub oam: [u8; 0x100],
    pub palette: [u8; 0x20],
    pub vram: [u8; 0x1000],
    pub mirroring: Mirroring,
}

/// Snapshot the PPU side of the world model.
///
/// The core finishes a frame inside vblank, before the cartridge has written
/// the next scroll, so a snapshot taken after `run_frame` pairs with the
/// framebuffer that frame left behind.
pub fn snapshot(machine: &NesMachine) -> PpuBytes {
    let registers = machine.ppu().registers();
    let mut chr = [0u8; CHR_MEMORY_BYTES];
    for (index, byte) in chr.iter_mut().enumerate() {
        // $0000-$1fff is the pattern table; NROM answers it from CHR ROM.
        *byte = machine
            .bus()
            .ppu_memory_peek(u16::try_from(index).expect("CHR fits in u16"));
    }
    PpuBytes {
        frame_id: machine.ppu().timing().frame_id,
        v: registers.vram_address,
        t: registers.temporary_address,
        fine_x: registers.fine_x,
        control: registers.control,
        chr,
        oam: *machine.ppu().oam(),
        palette: *machine.ppu().palette_ram(),
        vram: *machine.ppu().nametables(),
        mirroring: machine.bus().cartridge().mirroring(),
    }
}

/// FNV-1a over a tile's 16 pattern bytes.
///
/// Tiles are identified by pattern hash rather than tile number: a number is
/// bank- and game-specific, a pattern is not, so a vocabulary built on hashes
/// survives a CHR bank switch and a different ROM revision.
pub fn pattern_hash(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in bytes {
        hash = (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Coarse X of the top-left visible pixel inside the 512-pixel nametable period.
///
/// The scroll latch `t`, not the current address `v`, is the reliable source at
/// a frame boundary: `v`'s Y field is incremented on every visible scanline and
/// only reloaded from `t` during vblank, so sampling `v` reports a Y nametable
/// one table away from the one just rendered. DirtSim's `NesTileFrame` reads
/// `v`; against rendered pixels that error is 57 mismatched tile shapes.
pub fn scroll_x(state: &PpuBytes) -> u16 {
    ((state.t >> 10) & 1) * 256 + (state.t & 0x1f) * 8 + u16::from(state.fine_x & 7)
}

/// Coarse Y of the top-left visible pixel inside the 480-pixel nametable period.
pub fn scroll_y(state: &PpuBytes) -> u16 {
    ((state.t >> 11) & 1) * 240 + ((state.t >> 5) & 0x1f) * 8 + ((state.t >> 12) & 7)
}

/// Tile number for one world pixel, following the cartridge's nametable
/// mirroring exactly as the PPU does when it renders.
pub fn tile_id_at(state: &PpuBytes, origin_x: u16, origin_y: u16, x: u16, y: u16) -> u8 {
    let world_x = (origin_x + x) % NAMETABLE_PIXEL_PERIOD;
    let world_y = (origin_y + y) % NAMETABLE_ROW_PERIOD;
    let (tile_x, tile_y) = (world_x / 8, world_y / 8);
    let logical = ((tile_y / 30) & 1) * 0x800
        + ((tile_x / 32) & 1) * 0x400
        + (tile_y % 30) * 32
        + tile_x % 32;
    state.vram[state.mirroring.map_nametable_address(0x2000 + logical)]
}

/// The 16 pattern bytes behind a tile number, honouring the pattern-table select bit.
pub fn pattern_bytes(state: &PpuBytes, tile: u8) -> &[u8] {
    let table = usize::from(state.control & 0x10 != 0) * 0x1000;
    let start = table + usize::from(tile) * 16;
    &state.chr[start..start + 16]
}

/// True when a tile draws nothing. Derived from pixels, not from a tile number,
/// because SMB's blank-sky filler is `$24` rather than `$00`: a reader that
/// only trusts `$00` sees a wall of solid tiles across the whole sky.
pub fn is_blank_tile(state: &PpuBytes, tile: u8) -> bool {
    pattern_bytes(state, tile).iter().all(|&byte| byte == 0)
}

/// Tile ids that have been seen carrying the player's weight, over all
/// thirty-two starts.
///
/// **This is not a solidity oracle and must not be used as one.** It answers one
/// question, "is this the surface he is standing on", and it is only trustworthy
/// there. See [`is_load_bearing`] for why the two directions of solidity cannot
/// share a set.
///
/// The nametable records what is drawn, not what is solid, and the two disagree
/// in the worst possible direction for a bot: the hill and bush decoration is
/// fully opaque, so `is_blank_tile` calls it solid. So every id here is earned by
/// observation, and the observation is the sweep in `tests/reader.rs` named
/// `the_thirty_two_starts_name_the_row_that_carries_him`. Each of the thirty-two
/// starts is patched in, run 900 frames of one scripted input, and on every
/// frame the game reports as grounded the sweep records the ids drawn at his own
/// pixel in the four rows `[row-2, row-1, row, row+1]`, `row` being
/// [`player_tile`]'s row.
///
/// That table settles which row holds a landing, which is where the two
/// instruments used to disagree. It is `row` itself, and the body is `row+1`,
/// pair for pair and count for count where the tile has a body: `$b4` 3092 over
/// `$b6` 3092, `$5d` 1077 over `$5e` 1077, `$ab` 519 over `$ac` 519, and the
/// `$60`-`$63` pipe tops over `$64`-`$67`. `--landings` reads the same row, but
/// only on frames where the grounded flag changed, and on a `left the ground`
/// frame he has already risen a row, so its `feet` clause sits one row above the
/// surface and the surface has dropped into its `below` clause. The two lines
/// that looked contradictory were both measured correctly; they were two kinds
/// of frame.
///
/// The rejection rule is the control, and it is what makes the additions safe.
/// An id joins the set only if it held his feet on some grounded frame, appeared
/// at `row-1` or `row-2` on no grounded frame of any start, and draws something.
/// Sixteen ids pass it -- `$2c $4b $4d $5d $6b $6c $6d $6e $6f $82 $84 $ab $ad
/// $c1 $c6 $c7` -- and the sweep offers the same sixteen whichever of its two
/// tile channels reads the rows. Two candidates do not pass: `$24`, the sky
/// filler, draws nothing and is above his feet row on 10078 frames; `$bf`, an
/// underground block, is above it on 168 of them and at his feet on none,
/// though the drifting grid channel misreads it at his feet on 56 frames of
/// 5-2.
///
/// `$26` is why the control is worth having. It is above his feet row, at
/// `row-1` or `row-2`, on 1277 grounded frames of six starts, and at his feet
/// row on none of the 7946 the sweep sampled, in any of the thirty-two starts.
/// It is still the id a `--landings` `feet` clause prints in 1-1: that frame is
/// `v 0->-5`, `left the ground`, and its own `below` clause names `$b5` and
/// `$b4`, which are the surface. 2-2 and 7-2 hold it over his head on 189
/// grounded frames each. Put `$26` in this set and the model reads those
/// ceilings as floor.
///
/// Four limits, each of them a trap.
///
/// 1. It is what was seen under his feet, not what is solid. `$b6` and `$b7` are
///    the same ground pattern one row lower, which he can never stand on, so
///    they are absent without being passable.
/// 2. Standing on something and being stopped by it are different observations,
///    and this method can only make the first. A pipe is `$60`-`$63` on its top
///    row, which is in the set, over `$64`-`$6a` for its body, which is not, so
///    every row that actually stops him reads as scenery. The
///    reader-driven bot in `smb-ai`'s `bot` walks into a pipe body at absolute
///    X 899, is stopped by the game, and stands there pushing right with
///    `wall_ahead` false; the grid it prints at that frame is the evidence.
///    Learning the wall ids needs a different experiment, walking into things,
///    or the ROM's own collision table.
/// 3. It is still observation rather than the ROM's own collision tables, and
///    the sample is one scripted input per start. Thirty-two starts reach the
///    castles, the underground and the sky levels, but a path the script never
///    walks stays unmeasured. `$45`, `$57` and `$58` are kept on the older 1-1
///    observation, not on this sweep: the sweep does not draw any of the three
///    at any of its four rows, and `--landings` names `$45` only in the `+8`
///    and `+15` columns of his box, never at his own pixel. None of the three
///    is contradicted -- none appears at `row-1` or `row-2` anywhere -- but
///    this sweep did not earn them.
/// 4. The sweep reads one column, at his own pixel, and the game stops a fall on
///    any part of his sixteen-pixel box. `--landings` reads three columns of
///    that box and they disagree: a 1-3 pipe top lands as `+0 $4d, +8 $50,
///    +15 blank`. `$50` is the right half of the top whose left half is `$4d`,
///    and the set holds only the half the script's own pixel stood on, so the
///    1-3 planner run still reports one pattern that carried him and is not
///    held. Sampling the whole box is the next measurement, not this one.
pub const LOAD_BEARING_TILES: [u8; 25] = [
    0x2c, 0x45, 0x4b, 0x4d, 0x57, 0x58, 0x5d, 0x60, 0x61, 0x62, 0x63, 0x6b, 0x6c, 0x6d, 0x6e, 0x6f,
    0x82, 0x84, 0xab, 0xad, 0xb4, 0xb5, 0xc1, 0xc6, 0xc7,
];

/// Whether a tile has ever been seen holding the player up.
///
/// Neither half of "is this tile solid" is a property of a tile id alone. The
/// opposite of [`is_blank_tile`] is not this, because the decoration is opaque
/// and passable. And this is not "blocks him sideways", because a set learned by
/// watching what he stands on cannot contain a wall he has only ever walked
/// into: the pipe's top row is in here and its body is not. Solidity is a
/// relation over tile, direction, player state and time, and used blocks change
/// id when hit. Treat this as the narrow feet-row predicate it is.
pub fn is_load_bearing(tile: u8) -> bool {
    LOAD_BEARING_TILES.contains(&tile)
}

/// The 32x28 grid of tile numbers actually on screen, sampled at cell centres.
///
/// SMB scrolls at pixel granularity, so this grid is a sampling of a pixel-exact
/// field and drifts up to seven pixels while the camera moves. `tile_id_at` is
/// the exact channel.
pub fn tile_grid(state: &PpuBytes, origin_x: u16, origin_y: u16) -> [u8; TILE_CELLS] {
    let mut tiles = [0u8; TILE_CELLS];
    for (row, grid_row) in tiles.chunks_exact_mut(TILE_COLUMNS).enumerate() {
        for (column, cell) in grid_row.iter_mut().enumerate() {
            let x = u16::try_from(column * 8 + 4).expect("screen fits in u16");
            let y =
                u16::try_from(row * 8 + 4 + TOP_CROP_PIXELS as usize).expect("screen fits in u16");
            *cell = tile_id_at(state, origin_x, origin_y, x, y);
        }
    }
    tiles
}

/// One cell of the decoded grid, or `None` off its edges.
pub fn tile_at(tiles: &[u8; TILE_CELLS], column: i16, row: i16) -> Option<u8> {
    let column = usize::try_from(column).ok()?;
    let row = usize::try_from(row).ok()?;
    tiles.get(row * TILE_COLUMNS + column).copied()
}

/// Tile index of a screen pixel, rounding towards negative infinity.
pub fn floor_div_tile(pixel: i16) -> i16 {
    if pixel >= 0 {
        pixel / 8
    } else {
        -(((-pixel) + 7) / 8)
    }
}

/// The tile the player is standing on, in the decoded grid's coordinates.
///
/// The horizontal half is a wrapped delta: absolute X runs to 512 while the
/// camera wraps, so a plain subtraction puts Mario on the wrong page.
///
/// The vertical half needs an offset that is not obvious from either RAM or the
/// nametable. `$00CE` is not a screen coordinate in the sense the PPU means:
/// the sprite the player sees is drawn 32 pixels below the value, so the block
/// under his feet is the row whose top edge sits at `y_screen + 32`, which the
/// 8-pixel status-bar crop turns into `y_screen + 24`. Two measurements agree:
/// on flat ground the rendered surface is framebuffer row 208 while `$00CE`
/// reads 176, and sweeping every 8-pixel offset across 297 grounded frames puts
/// the only consistent surface at `+24`.
///
/// DirtSim's `makeNesSuperMarioBrosPlayerTileScreenY` subtracts the crop
/// instead, a four-row error. It never bites there because that value anchors a
/// player-relative window, where a constant bias is absorbed by training. It
/// bites badly the moment a bot asks "is there ground under me".
///
/// The row half is [`feet_row_at`], shared with [`Depth`], so a reading that
/// has his `y` and not his column still answers in these units and the two
/// cannot drift apart.
pub fn player_tile(state: &SmbState, origin_x: u16) -> (i16, i16) {
    (
        floor_div_tile(wrapped_delta(state.absolute_x, origin_x)),
        feet_row_at(i16::from(state.screen_y)),
    )
}

/// The row his feet must reach before this model says he is below the world.
///
/// [`TILE_ROWS`] rows are decoded, numbered 0 to `TILE_ROWS - 1`, so this is the first
/// row the grid does not have. It is *not* the row where tiles stop existing:
/// [`tile_at_world_pixel`] answers for row 28 and refuses 29, and a level's ground fill
/// is drawn on 28, so a body with his feet there is inside a level's ground rather than
/// below it. The number is earned off the archive instead. Across the 32 films the
/// deepest feet row reached by any of the 831 descents that ended with his feet back on
/// the ground is row 25, and every one of the 14 falls that ended in a death state walks
/// past 28. Every row from 26 up separates those two classes equally, so the row is
/// bought with margin rather than with accuracy: it sits two rows clear of the
/// separating line and arrives a median of five frames later than a line drawn at
/// row 26 would, frames 27 of the fall against 22.
/// `tools/smb-survey/solidity/doomlook.py` is the reader that says so.
pub const BELOW_THE_FIELD_ROW: i16 = TILE_ROWS as i16;

/// The largest vertical step [`Depth`] accepts as his own motion.
///
/// Carrying the wraps decides which way his byte crossed 0 from the size of the step
/// alone, so the reading is right only while his real step stays under half the byte's
/// range of 128. Measured across the 33 808 frame pairs in which he is in control and off
/// the ground, that step reaches 5 px down and 7 px up and never more. The bound is set
/// at 16 for the two ends of that gap: twice the measured envelope, and eight times under
/// the point where a crossing could be read the wrong way. Every step in the films larger
/// than this is the game placing him rather than him moving — a pipe travel takes `y`
/// from 0 to 176 in one frame — and those frames are already outside the window [`Depth`]
/// carries in. `tools/smb-survey/solidity/ydelta.py` measures it.
pub const MAX_STEP_PIXELS: i16 = 16;

/// Pixels in one turn of his Y byte, and half of it: the point past which a step between
/// two frames stops having one explanation.
const Y_BYTE_PIXELS: i16 = 256;
const HALF_BYTE_PIXELS: i16 = Y_BYTE_PIXELS / 2;

/// Pixels in one frame that count as "moving under gravity" rather than through water.
///
/// Four is not a round number chosen for comfort: it is the game's own terminal speed, and
/// the census that separates a swim from a fall has no margin to spare. Over the films that
/// end in a lost life, the fastest frame of the whole fall is 5 px in six of seven legs and
/// 7 px in the seventh (6-3, a balance-lift level, where the floor under him is itself
/// moving), and the slowest frame the reading still calls a fatal fall is 4. A threshold of
/// 8 or 16 — what "a fall is fast" would suggest to somebody who had not measured one — arms
/// on nothing at all and would retire the alarm while the code still read as armed.
pub const FAST_STEP_PIXELS: i16 = 4;

/// How many frames the [`Depth::falls_fast`] window looks back over, and how many of them
/// have to be moving at [`FAST_STEP_PIXELS`] or faster to call the interval a fall.
///
/// Seven of eight rather than eight of eight because one dropped frame is a frame the reading
/// differenced across a PPU stall, and because the strict version was not the one measured.
/// The measurement: this arms on 2 778 of the 2 778 airborne frames the air clock arms today,
/// on 0 of 1 624 swim frames and on 0 of the 466 frames of the sink-and-wrap loop at the end
/// of 2-2 and 7-2, which is the population a floor-under-him question cannot answer at all.
const FAST_STEP_WINDOW: u32 = 8;
const FAST_STEP_FRAMES: u32 = 7;

/// The window [`Depth::falls_fast`] counts bits over is `u8` wide, and that is the same
/// `FAST_STEP_WINDOW` and not a coincidence about a byte. This says so at compile time, so a
/// one-frame change to the look-back cannot arrive by editing one of the two numbers.
const _: () = assert!(u8::BITS == FAST_STEP_WINDOW);

/// The row his feet are on, given a `y` in the units `screen_y` is in.
///
/// Split out of [`player_tile`] so that a reading which does not know his column can
/// still answer in the same units as one that does, and so the two cannot drift. The
/// offset itself is [`player_tile`]'s to explain; see [`PLAYER_FEET_OFFSET_PIXELS`] and
/// [`TOP_CROP_PIXELS`]. Nothing here asks whether the `y` has had its wraps carried:
/// the arithmetic is the same, and a row past 27 is a row past 27 either way.
pub fn feet_row_at(y: i16) -> i16 {
    floor_div_tile(y + PLAYER_FEET_OFFSET_PIXELS - TOP_CROP_PIXELS)
}

/// His Y byte with every pass through 0 carried, so one number says how deep he is.
///
/// The model has no absolute Y. It has absolute X, because a level is wider than the
/// screen and the game splits X across two bytes to say so, and for everything measured
/// on this cartridge the screen was enough for Y. It is not enough for a fall: the byte
/// wraps every 256 pixels of one, so a body two hundred frames into a fall carries a Y
/// that reads 3 again, and nothing in a single frame can tell that from the top of the
/// screen. That is why a leaf is priced today on how long he has been in the air rather
/// than on where he has got to: the game's own death state arrives 279 to 331 frames
/// after he leaves the lip, and the raw byte has nothing to say in between. Carried, the
/// same byte says it between frames 9 and 60 of the fall, median 27, which is inside the
/// two-second horizon a decision is taken on.
///
/// The reading is anchored to his feet. It starts on the first airborne frame of an
/// interval and is dropped the moment his feet arrive or the game takes the controller
/// back, so a wrong carry cannot live past one jump — and the frames where the byte
/// moves further than [`MAX_STEP_PIXELS`] are exactly the frames the game keeps, which is
/// why this window and no wider one is carried. It reports the deepest point the interval
/// has held rather than the current one: a body that has passed every row he could stand
/// on does not become un-doomed because the byte came back up.
///
/// What it is *not* is a counter of passes through 0. Nine flagpole descents and four
/// landed ones on these films carry a byte that crosses 0 on the way up, where a body
/// reading the same crossing as a fall would be below the world from its second frame.
/// The difference is the sign, the sign comes from the step, and the step only exists
/// between two frames: hence [`Depth::observe`] taking every frame, in order.
///
/// What it cannot do is predict. It answers once he has left the lip, and not before.
///
/// It carries one more thing while it is at it, because the same `step` answers a second
/// question and the second one is cheaper than the first: how *fast* is this body moving.
/// A fall reaches the game's terminal speed and stays there, a swim never gets near it, and
/// the census says the two populations do not overlap — see [`Depth::falls_fast`]. That is a
/// window over the last eight steps rather than a depth, so it is a bit of history on the
/// struct and not a second opinion about where he is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Depth {
    /// His `y` with the wraps undone, at the last frame of the current airborne
    /// interval. `None` is "no interval", and the next airborne frame anchors one.
    ///
    /// Unwrapped rather than a separate offset, so that the reading cannot be asked for a
    /// position it has not actually arrived at: every frame moves this by one step, and
    /// the byte it implies is [`wrapped_step`]'s other argument.
    unwrapped_y: Option<i16>,
    /// The deepest unwrapped `y` this interval has held, or [`Depth::NONE`] for a body
    /// the reading is not tracking.
    deepest: i16,
    /// The last eight steps this interval has taken, oldest bit first, each one set when that
    /// frame moved at least [`FAST_STEP_PIXELS`]. A shift register and not a counter because
    /// the question is "seven of the last eight", which a counter cannot answer without
    /// forgetting an old frame at the wrong moment. Only the frames this reading actually
    /// differenced are in it, so an interval's anchor frame is not in the window: eight
    /// stepped frames fill it, and they are frames 2 to 9 of the interval.
    step_window: u8,
}

impl Default for Depth {
    /// A body this reading is not tracking: no anchor, a deepest point deliberately below
    /// anything a row can be asked about, and an empty step window — "not moving fast" is the
    /// answer for a body this reading has never seen, in the same direction that `NONE` is.
    fn default() -> Self {
        Self {
            unwrapped_y: None,
            deepest: Self::NONE,
            step_window: 0,
        }
    }
}

impl Depth {
    /// The value of [`Depth::deepest`] for a body this reading is not tracking, chosen
    /// so that every question about it answers "nowhere near the line".
    const NONE: i16 = i16::MIN;

    /// All a run with no history can say about the frame it was handed.
    pub fn observed(state: &SmbState) -> Self {
        let mut depth = Self::default();
        depth.observe(state);
        depth
    }

    /// Feed the next frame. Call this once per frame, in frame order: the reading is a
    /// difference between neighbours, and a skipped frame is a difference it cannot make.
    pub fn observe(&mut self, state: &SmbState) {
        // This is the window on the struct, negated: his feet have arrived, or the game
        // has taken the controller back. Either way the interval is over, and anything the
        // reading carried about the body that was falling is not knowledge about this one.
        if !state.is_in_control() || state.is_grounded() {
            *self = Self::default();
            return;
        }
        let y = i16::from(state.screen_y);
        match self.unwrapped_y {
            Some(previous) => {
                // The byte this step starts from is the one the previous frame was
                // carrying, which is the low byte of where the reading had put him.
                let step = wrapped_step(y, previous.rem_euclid(Y_BYTE_PIXELS));
                if step.abs() > MAX_STEP_PIXELS {
                    // No body moves that far in a frame, so something put him there, and
                    // what this reading knew about a body is not knowledge about this one.
                    // It forgets, which is the one direction that can cost him a doom and
                    // cannot cost him a route.
                    *self = Self::default();
                    return;
                }
                let now = previous.saturating_add(step);
                self.unwrapped_y = Some(now);
                if now > self.deepest {
                    self.deepest = now;
                }
                // The same difference, asked a second way. Sign is deliberately not part of
                // this: the arm that reads it is gated behind a clock longer than the longest
                // jump the envelope ever measured, so a body rising too fast to be a swim is
                // not a frame this predicate is ever consulted about, and adding a direction
                // test here would be a refinement nobody has measured.
                self.step_window =
                    (self.step_window << 1) | u8::from(step.abs() >= FAST_STEP_PIXELS);
            }
            None => {
                self.unwrapped_y = Some(y);
                self.deepest = y;
            }
        }
    }

    /// His feet row at the deepest point of this airborne interval, or `None` for a body
    /// the reading is not tracking. Unwrapped, so it names rows the grid has not got.
    pub fn deepest_feet_row(&self) -> Option<i16> {
        (self.deepest != Self::NONE).then(|| feet_row_at(self.deepest))
    }

    /// Whether his feet have been below every row the decoded grid has.
    ///
    /// This is the closest thing on this body to a sighting of his own death, and it is
    /// worth the care that takes: on the films it is right about it 14 times out of 14,
    /// and it is wrong about the 831 descents that ended on their feet zero times out of
    /// those, arriving a median of 27 frames into the fall. It is not the same claim as
    /// "there is no floor under him", which the map cannot make here — the map will tell
    /// a body at row 28 that there is ground under it, because that is where ground is
    /// drawn.
    pub fn is_below_the_field(&self) -> bool {
        self.deepest_feet_row()
            .is_some_and(|row| row >= BELOW_THE_FIELD_ROW)
    }

    /// Whether this body is moving the way a falling body moves: at least
    /// [`FAST_STEP_FRAMES`] of the last [`FAST_STEP_WINDOW`] differenced frames each moved
    /// [`FAST_STEP_PIXELS`] or more.
    ///
    /// Read it as the answer to a question the depth cannot ask. `is_below_the_field` knows he
    /// has passed every row the grid holds, which on 2-2 and 7-2 is the difference between a
    /// swim and a drowning — and knows nothing at all about a body still above row 28, which
    /// is where every frame of a real pool is spent. This knows about the motion and nothing
    /// about the map, so the two are not competing readings of one fact: a pit fall is fast
    /// *and* ends below the field, a swim is neither, and the sink loop that actually kills him
    /// in the water is slow and below the field.
    ///
    /// It is a window and not a latch, which is the part to think about before arming it on
    /// something. A latch would survive a body that dove once early in a 437-frame airborne
    /// interval — the whole of 2-2's first swim is one interval — and price the rest of that
    /// interval as a fall. What is measured is the per-frame predicate, so that is what is
    /// here. The unpaid bill is the same one the census left: a bounded down-stroke has never
    /// been filmed, so how fast the game will let a deliberate dive go is an inference from
    /// frames where nobody was trying.
    pub fn falls_fast(&self) -> bool {
        self.step_window.count_ones() >= FAST_STEP_FRAMES
    }
}

/// The step from one `y` byte to the next, taking the short way round the byte.
///
/// A wrap is 256 pixels of his body moving, not an event with its own flag, so the only
/// way to read one is to assume the smaller of the two explanations: 253 to 2 is 5 down,
/// not 251 up. That assumption is sound while his real step stays under
/// [`HALF_BYTE_PIXELS`], which is what [`MAX_STEP_PIXELS`] holds him to. The centre is
/// shifted before the modulo so the answer lands in `-128..127` rather than needing a
/// branch; note that the range is therefore not symmetric, and a step of exactly 128 has
/// no answer here at all — one frame of the films reads exactly that, and it is a load.
fn wrapped_step(now: i16, then: i16) -> i16 {
    (now - then + HALF_BYTE_PIXELS).rem_euclid(Y_BYTE_PIXELS) - HALF_BYTE_PIXELS
}

/// The tile drawn at one world pixel and one grid row.
///
/// `None` is the answer for a lookup that left the picture, and it now means
/// that on the row axis as well as the column axis. It used to mean nothing
/// there, because no row answered it: a row past the bottom of the field changed
/// nametable page and came back with the neighbour's artwork and a confident
/// `Some`. A grid row `r` is sampled at `y = r * 8 + TOP_CROP_PIXELS + 4`, which
/// against a vertical origin of zero is nametable row `r + 1`, and one page is 30
/// rows, so row 29 answered row 0 of the page below it and row 34 — the feet row
/// the stop probe read at every one of the five stuck starts — answered its
/// row 5. Row 57 answered its row 28, which on 1-1's flat ground is `$b5`, the
/// ground itself, so a reader that asked about a row twenty-nine rows below the
/// last one the field holds was told there was floor there.
///
/// The bound is the page, not [`TILE_ROWS`]. The grid stops at row 27 and so
/// leaves out row 28, which is nametable row 29, is on screen, and is where 1-1's
/// ground body is actually drawn; a bound taken from the grid would have taken
/// that read away from `carries_weight_at`, which asks for it from an ordinary
/// feet row of 26. [`tile_at`] still refuses row 28, because the grid is 28 cells
/// deep and cannot answer for a row it does not hold. The two channels agree on
/// everything the grid can see and differ on the one row only the pixel channel
/// can reach.
///
/// The top of the field is the crop. Row `-1` is nametable row 0: the PPU renders
/// it and the model does not, [`TOP_CROP_PIXELS`] being there to keep that line
/// out. Reading it was the same class of answer as reading the neighbour — a
/// `wall_ahead` that counted status-bar artwork as something at his head height —
/// and `tile_at` has never answered it either.
///
/// This is the exact horizontal channel, and the difference between it and
/// [`tile_at`] is not cosmetic. [`tile_grid`] samples the screen at cell centres, so
/// its column 14 is the tile under screen pixel 116, and screen pixel 116 is world
/// pixel `origin + 116` for whatever the fine scroll happens to be. The level's own
/// cells sit on world multiples of eight. The two agree only when the fine scroll is
/// zero, so a cell looked up through the grid is up to one column away from the cell
/// the pixel actually falls in, on seven frames out of eight.
///
/// That is the whole reason a pipe stopped the bot with `wall_ahead` false: the
/// refusal was attributed to the right artwork but the look-ahead was measured
/// against the wrong grid.
pub fn tile_at_world_pixel(frame: &PpuBytes, origin_x: u16, world_x: u16, row: i16) -> Option<u8> {
    // The nametable row this samples is `row + 1`, one below the row its number
    // names, because the crop shifts the grid down by a row. Past the page the
    // read would change page and answer about the neighbour, and above the crop
    // the model has agreed not to look.
    if row < 0 || row + 1 >= NAMETABLE_PAGE_ROWS {
        return None;
    }
    let screen_x = wrapped_delta(world_x, origin_x);
    if screen_x < 0 {
        return None;
    }
    let y = i32::from(row) * 8 + i32::from(TOP_CROP_PIXELS) + 4;
    let y = u16::try_from(y).ok()?;
    Some(tile_id_at(
        frame,
        origin_x,
        0,
        u16::try_from(screen_x).ok()?,
        y,
    ))
}

/// The tile row the player's own sprite is standing on, measured from OAM.
///
/// [`player_tile`] needs `PLAYER_FEET_OFFSET_PIXELS`, and that number is the one
/// thing in this reader no RAM byte states outright. This derives the same row
/// without it, so a test can hold the two against each other instead of trusting
/// the constant.
///
/// SMB writes the player's sprite parts at OAM X = `$0086` and lays them out as a
/// column of 8-pixel parts starting at OAM Y = `$00CE`, unused parts left as the
/// blank `$fc` pattern. So the group is identified by the entry at `$00CE` and
/// measured from the entry at the other end of it: a sprite at OAM y covers
/// screen rows y+1 to y+height, the surface starts on the row below that, and the
/// status-bar crop shifts it again. On a grounded frame that lands on `$00CE + 32`
/// either way, which is the whole argument for the offset, arrived at from the
/// picture rather than from the number.
///
/// `None` when nothing is drawn at the player's X, or when only something else
/// is: the game hides him during pipe transitions and death, and an enemy can
/// share his column.
pub fn player_surface_row_from_sprites(state: &SmbState, frame: &PpuBytes) -> Option<i16> {
    let height: i16 = if frame.control & 0x20 != 0 { 16 } else { 8 };
    let group: Vec<i16> = frame
        .oam
        .chunks_exact(4)
        .filter(|part| i16::from(part[3]) == i16::from(state.screen_x) && part[1] != 0xff)
        .map(|part| i16::from(part[0]))
        .collect();
    if !group.contains(&i16::from(state.screen_y)) {
        return None;
    }
    let lowest = *group.iter().max()?;
    Some(floor_div_tile(lowest + height + 1 - TOP_CROP_PIXELS))
}

/// Cells a sprite is drawn over, so they can be set aside before comparing a
/// reconstructed background with the framebuffer.
///
/// Two cells of margin: a sprite straddles cell boundaries and is drawn on top
/// of whatever the background put there. Note that OAM read after a frame is the
/// list the *next* frame draws, so a sprite that moved or despawned leaves this
/// mask slightly wrong; that is the sprite channel's skew, not the background's.
pub fn sprite_covered_cells(state: &PpuBytes) -> [[bool; TILE_COLUMNS]; TILE_ROWS] {
    let sprite_rows: i32 = if state.control & 0x20 != 0 { 2 } else { 1 };
    let mut covered = [[false; TILE_COLUMNS]; TILE_ROWS];
    for sprite in state.oam.chunks_exact(4) {
        let (y, pattern, x) = (i32::from(sprite[1]), sprite[2], i32::from(sprite[3]));
        if pattern == 0xff && x == 0 {
            continue;
        }
        for offset_y in (-16..sprite_rows * 8 + 16).step_by(8) {
            for offset_x in (-16..24).step_by(8) {
                let screen_x = x + offset_x;
                let crop = i32::from(TOP_CROP_PIXELS);
                let screen_y = y + offset_y - 1 + crop;
                if screen_x < 0 || screen_y < crop {
                    continue;
                }
                let column = usize::try_from(screen_x / 8).unwrap_or(0) % TILE_COLUMNS;
                let row = usize::try_from((screen_y - crop) / 8).unwrap_or(0) % TILE_ROWS;
                covered[row][column] = true;
            }
        }
    }
    covered
}

/// Outcome of rebuilding the background from nametables and CHR and comparing
/// the transparency mask with the pixels the core actually rendered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reconstruction {
    pub cells: u32,
    pub pixels: u32,
    pub wrong_pixels: u32,
    pub affected_cells: u32,
    pub wrong_pixels_by_column: [u32; TILE_COLUMNS],
}

/// Reconstruct the background pixel by pixel and count the pixels whose
/// transparency disagrees with the framebuffer.
///
/// Palette is deliberately ignored: the attribute table recolours a pattern
/// without changing its shape, so only the mask is compared. `shift` skews the
/// assumed scroll X, which separates a decode error from a one-pixel sampling
/// skew. Returns `None` when video output is off and there is nothing to
/// compare against.
pub fn reconstruct_background(
    state: &PpuBytes,
    framebuffer: &[u8; FRAME_PIXELS],
    covered: &[[bool; TILE_COLUMNS]; TILE_ROWS],
    shift: i16,
) -> Reconstruction {
    let origin_x = i16::try_from(scroll_x(state)).expect("scroll fits in i16") + shift;
    let origin_x = u16::try_from((origin_x + 512) % 512).expect("scroll fits in u16");
    let origin_y = scroll_y(state);
    let transparent = state.palette[0];
    let mut result = Reconstruction::default();
    for (row, covered_row) in covered.iter().enumerate() {
        for (column, covered_cell) in covered_row.iter().enumerate() {
            if *covered_cell {
                continue;
            }
            result.cells += 1;
            let mut cell_bad = 0u32;
            for py in 0..8usize {
                for px in 0..8usize {
                    let (screen_x, screen_y) =
                        (column * 8 + px, row * 8 + TOP_CROP_PIXELS as usize + py);
                    let (dx, dy) = (
                        u16::try_from(screen_x).expect("screen fits in u16"),
                        u16::try_from(screen_y).expect("screen fits in u16"),
                    );
                    let tile = tile_id_at(state, origin_x, origin_y, dx, dy);
                    let pattern = pattern_bytes(state, tile);
                    let bit = 7 - ((origin_x + dx) % 8);
                    let pattern_row = usize::from((origin_y + dy) % 8);
                    let (lo, hi) = (
                        u16::from(pattern[pattern_row]),
                        u16::from(pattern[8 + pattern_row]),
                    );
                    let drawn = (lo >> bit) & 1 != 0 || (hi >> bit) & 1 != 0;
                    let rendered = framebuffer[screen_y * FRAME_WIDTH + screen_x] != transparent;
                    result.pixels += 1;
                    if drawn != rendered {
                        result.wrong_pixels += 1;
                        cell_bad += 1;
                    }
                }
            }
            if cell_bad > 0 {
                result.affected_cells += 1;
                result.wrong_pixels_by_column[column] += cell_bad;
            }
        }
    }
    result
}

/// Two-character vocabulary label, as DirtSim prints it.
pub fn label(token: u16) -> String {
    const LABELS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let first = LABELS[usize::from(token / 36) % 36] as char;
    let second = LABELS[usize::from(token % 36) % 36] as char;
    format!("{first}{second}")
}

// A reader-driven policy, kept next to the reader so the bot example and the
// optional test act on the same sense data and cannot drift apart. It is the
// smallest policy that uses nothing the reader has not decoded.

/// Signed distance inside the 512-pixel nametable period, as the PPU sees it.
pub fn wrapped_delta(value: u16, origin: u16) -> i16 {
    let period = i16::try_from(NAMETABLE_PIXEL_PERIOD).expect("nametable period fits in i16");
    let mut delta = i16::try_from(i32::from(value & 0x1ff) - i32::from(origin & 0x1ff))
        .expect("one nametable period fits in i16");
    if delta < -(period / 2) {
        delta += period;
    }
    if delta > period / 2 - 1 {
        delta -= period;
    }
    delta
}

// An inherent block for a profile type, kept here because reading an
// enemy needs this layer's camera arithmetic. Rust lets the impl live in
// any module of the crate, so the call site does not have to know which
// layer the method came from.
impl SmbState {
    /// Live enemy slots, nearest first by squared distance from the player.
    /// DirtSim reports only the closest two so its sense vector stays fixed
    /// width; a reader that wants more can take the whole slice.
    pub fn enemies(&self, machine: &NesMachine) -> Vec<Enemy> {
        let mut enemies = Vec::new();
        for slot in 0..ENEMY_ACTIVE.len() {
            if machine.bus().peek(ENEMY_ACTIVE[slot]) == 0 {
                continue;
            }
            let absolute_x = absolute_x(machine, ENEMY_X_PAGE[slot], ENEMY_X_SCREEN[slot]);
            enemies.push(Enemy {
                slot,
                kind: machine.bus().peek(ENEMY_TYPE[slot]),
                absolute_x,
                screen_y: machine.bus().peek(ENEMY_Y_SCREEN[slot]),
                absolute_y: crate::profile::absolute_x(
                    machine,
                    ENEMY_Y_PAGE[slot],
                    ENEMY_Y_SCREEN[slot],
                ),
                delta_x: wrapped_delta(absolute_x, self.absolute_x),
            });
        }
        enemies.sort_by_key(|enemy| {
            let dx = i32::from(enemy.delta_x);
            let dy = i32::from(enemy.screen_y) - i32::from(self.screen_y);
            dx * dx + dy * dy
        });
        enemies
    }
}

/// How far above his own Y a car's Y sits on the frame that car is carrying him.
///
/// SMB-123's ride test `hisY == carY - 32` is [`PLAYER_FEET_OFFSET_PIXELS`] read from the car
/// instead of from the tile: the top edge of whatever holds him is 32 framebuffer pixels below
/// his stored Y, whether that is a block the nametable can show or a lift it cannot. The two
/// witnesses are the 6-3 car at Y 352 with him at 320 and the 1-3 car at Y 400 with him at 368.
/// A test below holds this against the constant it restates, so the two cannot drift apart.
pub const LIFT_CARRY_GAP: u16 = 32;

/// One row of the cartridge's object box table, ROM `$E1FD`-`$E22C`.
///
/// Twelve rows of four bytes - west, north, east, south - each an inset from the owner's own
/// X and Y. Anything that can be touched owns one, and it owns it *by index*, out of RAM that
/// sits beside the body rather than inside the table: [`crate::profile::PLAYER_BOX_INDEX`] for
/// him and [`crate::profile::ENEMY_BOX_INDEX`] for enemy slot `n`. That is why this table is in
/// the model at all. SMB-138 measured the window a 32 px car carries him over as
/// `dx` in `[-29, +13]` by sweeping recorded frames, which is a fit with 686 frames behind it;
/// a row and an index turn the same window back into arithmetic anyone can re-do without a
/// trace, and they say the thing a fit cannot - that a 48 px car reaches 45 px west, because
/// its row is 48 wide and the east end is set by his own box and not by the car's.
///
/// The bytes are a read of `data/roms/smb.nes` at `$E1FD`, the image whose identity is
/// [`crate::cartridge::SMB_IDENTITY`]. `tools/smb-survey/rom/object-boxes.py` holds these
/// twelve rows against the cartridge whenever one is present, and refuses to pass a mismatch.
///
/// Both witnessed rides take row 5, `(0, 0, 32, 13)`; the horizontal `$28` was read at row 6,
/// `(0, 0, 48, 13)`. Rows 4, 5 and 6 are the three whose north inset is 0, which is exactly the
/// sense in which a car's own Y byte *is* the top edge of what holds him.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ObjBox {
    /// Inset from the owner's X to the box's west edge.
    pub west: u16,
    /// Inset from the owner's Y to the box's north edge.
    pub north: u16,
    /// Inset from the owner's X to the box's east edge.
    pub east: u16,
    /// Inset from the owner's Y to the box's south edge.
    pub south: u16,
}

/// The table in ROM order, so an index byte selects a row by counting.
///
/// Row 1 is the one his body has carried on every frame ever dumped, and rows 5 and 6 are the
/// two a lift has been read at. Comments give each row's own ROM address.
pub const OBJECT_BOX_TABLE: [ObjBox; 12] = [
    ObjBox {
        west: 2,
        north: 8,
        east: 14,
        south: 32,
    }, // $E1FD
    ObjBox {
        west: 3,
        north: 20,
        east: 13,
        south: 32,
    }, // $E201  his row
    ObjBox {
        west: 2,
        north: 20,
        east: 14,
        south: 32,
    }, // $E205
    ObjBox {
        west: 2,
        north: 9,
        east: 14,
        south: 21,
    }, // $E209
    ObjBox {
        west: 0,
        north: 0,
        east: 24,
        south: 6,
    }, // $E20D
    ObjBox {
        west: 0,
        north: 0,
        east: 32,
        south: 13,
    }, // $E211  the witnessed car
    ObjBox {
        west: 0,
        north: 0,
        east: 48,
        south: 13,
    }, // $E215  the wide car
    ObjBox {
        west: 0,
        north: 0,
        east: 8,
        south: 8,
    }, // $E219
    ObjBox {
        west: 6,
        north: 4,
        east: 10,
        south: 8,
    }, // $E21D
    ObjBox {
        west: 3,
        north: 14,
        east: 13,
        south: 20,
    }, // $E221
    ObjBox {
        west: 0,
        north: 2,
        east: 16,
        south: 21,
    }, // $E225
    ObjBox {
        west: 4,
        north: 4,
        east: 12,
        south: 28,
    }, // $E229
];

/// The row an index byte selects, or `None` for an index past the end of the table.
///
/// `None` is not "no box", and that distinction is the reason it is not a zero: index 0 *is* a
/// box, a 12 x 24 one, and three of the dumped `$28` rows read 0 because the car's box had not
/// been built yet. Nothing has ever read an index above 11, so the `None` arm has no witness;
/// a caller should read it as "cannot say" and not as row 0.
pub fn object_box_row(index: u8) -> Option<ObjBox> {
    OBJECT_BOX_TABLE.get(usize::from(index)).copied()
}

/// The row his body carries. `$0499` read 1 on all 2 426 slot rows dumped for SMB-139, and no
/// other value has been seen on a body the game was acting on.
pub const PLAYER_BOX_ROW: u8 = 1;

/// [`PLAYER_BOX_ROW`]'s row as a value, so a caller cannot ask for a different one by accident.
pub const PLAYER_BOX: ObjBox = OBJECT_BOX_TABLE[PLAYER_BOX_ROW as usize];

/// A box where it actually is, on the two rulers every other reading in this crate uses:
/// absolute X from the level's west end, and the framebuffer Y that `page << 8 | screen` means.
///
/// Edges, not insets, and both ends included: this is the shape an overlap test wants, and
/// writing it as four edges is what keeps a caller from mixing an inset table with a position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AbsBox {
    /// West edge.
    pub left: i32,
    /// East edge, included.
    pub right: i32,
    /// North edge.
    pub top: i32,
    /// South edge, included.
    pub bottom: i32,
}

/// How far below a surface's own top a body may be and still be caught by it.
///
/// From the ride routine, not from a fit. `$DBBC` computes `LDA $04AF / SBC $04AD,Y` - his
/// box's south edge, which is his feet pixel, less the candidate box's north edge - and
/// `CMP #$06 / BCS $DBF5` leaves the moment that difference reaches 6. So the window is
/// `feet - carTop` in `[0, 5]`, and the closed end at 0 is not a second rule: it is the
/// overlap test above, which already refuses a body whose feet sit above the car's top.
///
/// SMB-138 read the number the other way round, from recorded rides, as a symmetric
/// two-pixel slack, because every frame it could see was a frame *already* being carried -
/// a rider's feet and his car's top are the same pixel, so the width of the catch window is
/// invisible from inside a ride. Bohr's executed run over 2 429 alive lift slot-rows shows
/// the width instead: 15 rows fail this one arm with their boxes in overlap, and one more
/// fails the rising clause below.
pub const CATCH_BELOW_PIXELS: i32 = 5;

impl ObjBox {
    /// The same box with an owner at `(x, y)`.
    pub fn placed(&self, x: i32, y: i32) -> AbsBox {
        AbsBox {
            left: x + i32::from(self.west),
            right: x + i32::from(self.east),
            top: y + i32::from(self.north),
            bottom: y + i32::from(self.south),
        }
    }
}

impl AbsBox {
    /// Whether two boxes overlap, **inclusive on both edges of both axes**.
    ///
    /// The inclusiveness is the cartridge's, not a convention chosen here. SMB-139 ran
    /// `$E325` itself on a 6502 over 2 429 alive slot rows and the executed code agreed with
    /// this inequality on every row whose two boxes were both in order; it disagreed only on
    /// inverted boxes (west past east), which the table above cannot produce. The two edge
    /// frames SMB-138 watched him carried (`dx == +13`, and on the wide car the far west end)
    /// are the frames an *exclusive* overlap loses, and this crate's own `Floor::carries` was
    /// exclusive until SMB-139 replaced it with this.
    pub fn overlaps(&self, other: &Self) -> bool {
        self.left <= other.right
            && other.left <= self.right
            && self.top <= other.bottom
            && other.top <= self.bottom
    }

    /// Whether a body arriving at this box is **caught** by it, which is more than overlap.
    ///
    /// Three arms, all of them read: the two boxes share a pixel ([`AbsBox::overlaps`]), his
    /// feet are no more than [`CATCH_BELOW_PIXELS`] below this box's top, and he is not
    /// rising. The last is `$DBBC`'s own `LDA $9F / BMI $DBF5` - a body with a negative
    /// velocity byte is refused a ride no matter how well its boxes line up.
    ///
    /// Overlap alone is the wrong question on its own, and by a wide margin: of the 2 429
    /// alive lift slot-rows SMB-139 counted, 1 749 fail even the boxes, which means a car
    /// sharing his space without holding him is the ordinary case rather than the exception.
    /// The pair of arms matters most where the two disagree: a car's box reaches 13 px below
    /// its own top and his reaches 12 px above his feet, so the boxes overlap while he is
    /// still 12 px clear of the surface, and the cartridge lets him fall past.
    ///
    /// `rising` is the caller's reading of the velocity byte, not a sign taken from a
    /// position change. The touch rule in [`crate::sketch`] was settled the hard way - the
    /// game reads the byte and not the movement, and `smb-ai`'s touch rule is the proof: a
    /// frame that had moved down by one pixel while its byte read `-4` was treated as rising.
    pub fn catches(&self, other: &Self, rising: bool) -> bool {
        !rising && self.overlaps(other) && other.bottom - self.top <= CATCH_BELOW_PIXELS
    }
}

/// Whether **some** row of the table would overlap `his` if placed at `(x, y)`.
///
/// The fallback for an unread index byte, and the reason an unread byte need not cost a
/// whole frame of ignorance. Two facts make it worth having: index 0 is a real box (SMB-139
/// read three live `$28` rows as 0, and row 0 is 12 x 24, not an absence), and the table is
/// only twelve rows wide, none of which reaches further than 48 px east or 32 px south of
/// its anchor. So a car two screens away cannot reach him under *any* row, and "this is not
/// holding him" is a proved answer there rather than a shrug.
///
/// `true` is therefore **not** a claim that he is held. It is the claim that some row would
/// hold him if that row were the one in RAM, which is exactly and only the case in which a
/// caller should abstain.
pub fn some_box_reaches(x: i32, y: i32, his: &AbsBox) -> bool {
    OBJECT_BOX_TABLE
        .iter()
        .any(|row| row.placed(x, y).overlaps(his))
}

/// His own box, from his X and the pixel his feet are on.
///
/// [`PLAYER_BOX`] is `(3, 20, 13, 32)` and his feet sit 32 px below his stored Y
/// ([`PLAYER_FEET_OFFSET_PIXELS`]), so the box is `x + 3 ..= x + 13` by `feet - 12 ..= feet`.
/// **Its south edge is his feet pixel**, which is the same fact [`LIFT_CARRY_GAP`] states from
/// the car's side: on a ride the car's own Y byte and his feet are one number.
///
/// This is the fixed-box helper. A caller holding a body that has *read* its index - [`crate::
/// ir::Body::box_row`] - should place that row instead, because a value no trace has shown is
/// a value a trace could still contradict.
pub fn player_box(x: i32, feet_y: i32) -> AbsBox {
    PLAYER_BOX.placed(x, feet_y - i32::from(PLAYER_FEET_OFFSET_PIXELS))
}

/// What the tile ring said about his feet on the frame a [`Carrier`] was read.
///
/// A **label**, and not one of the tests. SMB-139 read the adoption path out of the ROM --
/// `$DB5F`'s box test, `$DBBC`'s snap, `$DBED`'s rider stamp, `$DBF2`'s `LDA #$00 / STA $1D`
/// -- and none of it reads the `$0500` buffer: the game writes *standing* into `$001D` with
/// no reference to the tile channels. This reader used to ask the ring for permission, which
/// lost the answer twice over. Once where a car and a tile are both under him: SMB-297's 2-4
/// leg prints 12 of 67 footing rows with no tile at all between X 2 157 and X 2 212, 9 of
/// them carry frames. Once at every frame with `$00CE >= $D0`, where [`ring::probe_row`]
/// abstains for the same arithmetic the cartridge's own refusal at `$DC41` uses -- which is
/// how a blind spot in our instrument came to be read as a fact about world 8's heights.
///
/// `Occupied` is weaker than "a tile holds him": it says a feet cell was not the raw zero,
/// and `$5F`/`$60`, the water of 6-2 and 7-2, are nonzero without carrying. `Blind` is not
/// `Occupied` either; it is no answer at all, and a caller that treats it as one is the
/// mistake this enum exists to prevent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TileChannel {
    /// Both feet cells read `$00`: the ring agrees that no tile is under him.
    Mute,
    /// A feet cell was nonzero: the nametable has ground here as well as the car.
    Occupied,
    /// His feet row is outside the ring's thirteen rows, so the channel never answered.
    Blind,
}

/// Whether a lift slot's rider byte says it is carrying him -- which is class-dependent.
///
/// | class | stamp, every frame it is processed | what a ride stores | so *ridden* is |
/// | --- | --- | --- | --- |
/// | `$24`-`$2A` | `$DB45` `LDA #$FF / STA $03A2,x` | `$DBEA TXA`: the slot's own index | `rider == slot` |
/// | `$2B`/`$2C` | `$DB80` `STA $03A2,x`, A = 0 | `$DBED` storing `$00`, which `$DB8A` set to `$02` | `rider != 0` |
///
/// Read the first row's consequence for the old single test: `rider == slot` is wrong for the
/// second class in both directions, and SMB-129's census saw the loud half of it -- 0 of 472
/// `$2B`/`$2C` slot-frames read `rider == slot` at all, because a ridden one stores 1 or 2.
/// The quiet half needs one of the two sitting in slot 0, where the idle stamp and a ride
/// agree on `$00`; no trace holds one, so that direction is ROM-inferred and unwitnessed.
///
/// **One staleness window, recorded rather than gated.** `$DB45` stamps and only then bails
/// while `$0747 != 0`; `$DB80` sits *after* that same test and so never stamps during it.
/// `$0747` is SMB-129's mode-change freeze -- `$D94E` writes `$FF` on the death tail and
/// `$80FB` decrements it once a frame -- so for up to 255 frames after a death a `$2B`/`$2C`
/// keeps whatever rider byte it had. The standing and no-vertical-speed tests in
/// [`carried_by_slot`] refuse the death frames themselves, and adding a third veto here would
/// be one more way for this reader to be silent about a ride, which is the failure it exists
/// to fix.
pub fn rider_says_slot(kind: u8, rider: u8, slot: usize) -> bool {
    if is_lift_type(kind) && kind > LIFT_RIDER_BY_SLOT_MAX {
        rider != 0
    } else {
        usize::from(rider) == slot
    }
}

/// One enemy slot that says, this frame, that it is holding him up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Carrier {
    /// Which of the five slots. The whole point of the reading is that a lift has a slot name
    /// and no tile address, so a caller that cannot say `slot` has not read one.
    pub slot: usize,
    /// The object id at `$0016+n`: which of the five lifts.
    pub kind: u8,
    /// The car's absolute X, `page << 8 | screen` the same way the player's own X is.
    pub absolute_x: u16,
    /// The car's absolute Y, high half included — 400 is not a byte.
    pub car_y: u16,
    /// What the tile channel said about his feet this frame. A label, not a permission:
    /// see [`TileChannel`].
    pub tiles: TileChannel,
}

/// Whether an enemy slot is carrying him on this frame, from a RAM read surface.
///
/// A lift lives in exactly one place — an enemy slot — so no nametable cell and no `$0500`
/// ring cell can ever hold one. That is not the tile channels being inaccurate there, it is
/// them being mute: the ring answers `$00` under a body standing on a car, and every
/// tile-rule `Ground` predicate in this repository reads that `$00` as air. The consequence
/// is measured, not inferred — SMB-121's six push frames, where the game refused him sideways
/// and the ring said air at both feet probes, are the same shape read from the other side.
///
/// So the slot is the only channel that can say "there is ground here", and six bytes have to
/// agree before this says it. Each one closes a hole the others leave open, and SMB-123
/// scored the whole conjunction against 40 ridden frames across two traces (1-3 slot #3, 3 of
/// 3; 6-3 slot #0, 37 of 37) — `docs/smb-facts.md` "Riding a lift":
///
/// | test | byte | what it rules out alone |
/// | --- | --- | --- |
/// | it is a lift | `$0016+n` in `$24`-`$2C` | every goomba and every koopa |
/// | it says so | `$03A2+n`, read by class: [`rider_says_slot`] | a car that is merely near him |
/// | he is standing | `$001D == $00` | a jump that happens to line up with a car |
/// | his feet are its top | `hisY == carY - 32` | a car one tile above or below him |
/// | he is not sliding off | `$009F == $00` | the frame he leaves the car from |
///
/// A sixth reading, the ring under his feet, is taken for the **label** on
/// [`Carrier::tiles`] and no longer for permission. It used to be the sixth row of that
/// table, and SMB-297 §1 is what moved it: the adoption path writes `$001D := 0` at `$DBF2`
/// without reading `$0500` at all, so the ring's objection was never the game's objection,
/// and asking it cost the reader every frame a car shared with a drawn tile and every frame
/// above the ring's thirteenth row. See [`TileChannel`].
///
/// **The second row is class-dependent, and SMB-129 is the entry that says so.**
/// `$03A2+n` holds the car's own slot index for the `$24`-`$2A` class only: `$DB45`
/// stamps `$FF` at the head of every processed frame and the ride tail `$DBED` stores
/// `txa`. `$2B` and `$2C` never run `$DB45` — `$DB80` falls through with A = 0, so those
/// idle at `$00` where the first class idles at `$FF`, and a ride stores the pass flag 1
/// or 2 instead of a slot. `rider_says_slot` is that split, and until SMB-302 this reader
/// used the first class's rule for both: it could not see a ridden `$2B`/`$2C` outside slot
/// 0, and could see an idle one parked there. Measured, not argued: on the 2-4 traces 0 of
/// 472 `$2B`/`$2C` slot-frames read `rider == slot` at all. `Carrier::kind` is in the struct
/// so that a caller can still branch on the class itself.
///
/// The ring is the row that made this about a lift rather than about a floor, and it still
/// is, read as a label: the frames where a decision needs new information are the ones where
/// the tiles say air, and `Carrier::tiles` is now how a caller is told which those were
/// instead of being handed a silence that looks like a refutation.
///
/// **Nothing here predicts.** SMB-123 measured the same bytes against their own future and
/// the future is not in them: pooled over the moving axis of every alive lift slot, a slot is
/// frozen 52.4 % / 40.1 % of the time, "same place next frame" scores 48.6 % / 46.2 %, the
/// slot's own motion bytes 57.8 % / 52.3 %, the best cheap predictor (a three-frame
/// consensus) 73.1 % / 68.8 %, and constant velocity 20 frames out misses by up to 23 px. So
/// a `Carrier` is good for the frame it was read on and a caller that wants it again has to
/// pay for it again. A support set that latches is the failure mode this is written against.
///
/// `slot` is returned as soon as one slot qualifies: two cars carrying one body is not a
/// thing this cartridge does, and a second opinion would not change what a caller does with
/// the first.
///
/// The live-enemy byte at `$000F+n` is read as a guard and is not one of the six published
/// rows. A slot the game has stopped maintaining keeps its type byte and its rider byte for a
/// frame or two after the car is gone, and "birth and reset frames" is precisely the
/// over-count SMB-113 and SMB-123 both argued about; refusing those frames is the safe side of
/// an argument this reader does not need to win.
pub fn carried_by_slot(peek: impl Fn(u16) -> u8) -> Option<Carrier> {
    // He has to be standing and not moving vertically. A car at the right height under a body
    // in mid-jump, or under a body already sliding off it, is geometry and not a ride.
    if peek(FLOAT_STATE) != FLOAT_GROUNDED || peek(V_SPEED) != 0 {
        return None;
    }
    // The tile channel is read for the label and not for permission, and the third state is
    // the reason it cannot be a bool: `probe_row` answers `None` for a body whose band falls
    // outside the ring, which is not "mute" and not "occupied" either.
    let (screen_x, screen_y) = (peek(X_SCREEN), peek(Y_SCREEN));
    let parity = u16::from(peek(X_PAGE) & 1);
    let tiles = match ring::probe_row(screen_y, ring::FEET_Y_OFF) {
        None => TileChannel::Blind,
        Some(row) => {
            let solid =
                |x_off| peek(ring_cell(ring::probe_column(screen_x, parity, x_off), row)) != 0;
            if ring::FEET_X_OFFS.iter().any(|off| solid(*off)) {
                TileChannel::Occupied
            } else {
                TileChannel::Mute
            }
        }
    };
    // Both halves, because a car at Y 400 and a body at Y 144 are 64 pixels apart and not 112.
    let his_y = (u16::from(peek(Y_PAGE)) << 8) | u16::from(peek(Y_SCREEN));
    for slot in 0..ENEMY_ACTIVE.len() {
        if peek(ENEMY_ACTIVE[slot]) == 0 {
            continue;
        }
        let kind = peek(ENEMY_TYPE[slot]);
        if !is_lift_type(kind) || !rider_says_slot(kind, peek(ENEMY_RIDER[slot]), slot) {
            continue;
        }
        let car_y =
            (u16::from(peek(ENEMY_Y_PAGE[slot])) << 8) | u16::from(peek(ENEMY_Y_SCREEN[slot]));
        if car_y != his_y + LIFT_CARRY_GAP {
            continue;
        }
        return Some(Carrier {
            slot,
            kind,
            absolute_x: absolute_x_pair(&peek, ENEMY_X_PAGE[slot], ENEMY_X_SCREEN[slot]),
            car_y,
            tiles,
        });
    }
    None
}

/// [`carried_by_slot`] over a running machine. Side-effect free, so it can run every frame.
pub fn carried_by_slot_on(machine: &NesMachine) -> Option<Carrier> {
    carried_by_slot(|address| machine.bus().peek(address))
}

/// Two bytes of an enemy's X as the one number the camera needs.
///
/// [`absolute_x`] states this over a machine; the predicate is written over a read surface so
/// that a frame nobody is standing in can be tested byte by byte.
fn absolute_x_pair(peek: &impl Fn(u16) -> u8, page: u16, screen: u16) -> u16 {
    (u16::from(peek(page)) << 8) | u16::from(peek(screen))
}

/// The RAM address of one ring cell, from the window geometry in [`ring`].
///
/// A name for [`ring::cell_address`] and nothing more: this module reads cells by hand as
/// well as through a window, and both roads go to the one formula.
fn ring_cell(column: usize, row: usize) -> u16 {
    ring::cell_address(column, row)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame with a car under him, built from the 1-3 witness: slot #3, type `$28`, X 1472,
    /// car Y 400, him at Y 368, both ring feet cells `$00`.
    ///
    /// `player_screen_x` is a parameter because the two feet probes land in one column at the
    /// witness's own X (`$C0 + $03` and `$C0 + $0C` both carry into cell 12) and in two
    /// different columns at `$64`, and the test that the ring row reads *both* feet needs them
    /// apart. `read_state` is not consulted: nothing here is pretending to be a machine.
    fn ride(player_screen_x: u8) -> Vec<u8> {
        let mut ram = vec![0u8; 0x0800];
        // The car: slot #3, `$28`, active, carrying slot #3, X page 5 + $C0, Y page 1 + $90.
        ram[ENEMY_ACTIVE[3] as usize] = 1;
        ram[ENEMY_TYPE[3] as usize] = 0x28;
        ram[ENEMY_RIDER[3] as usize] = 3;
        ram[ENEMY_X_PAGE[3] as usize] = 5;
        ram[ENEMY_X_SCREEN[3] as usize] = 0xC0;
        ram[ENEMY_Y_PAGE[3] as usize] = 1;
        ram[ENEMY_Y_SCREEN[3] as usize] = 0x90;
        // The body: standing, no vertical speed, Y page 1 + $70 = 368, which is 400 - 32.
        ram[FLOAT_STATE as usize] = FLOAT_GROUNDED;
        ram[V_SPEED as usize] = 0;
        ram[Y_PAGE as usize] = 1;
        ram[Y_SCREEN as usize] = 0x70;
        ram[X_PAGE as usize] = 5;
        ram[X_SCREEN as usize] = player_screen_x;
        ram
    }

    /// The two ring addresses his feet read at the `ride()` frame, west then east.
    fn feet_cells(player_screen_x: u8) -> [usize; 2] {
        let parity = u16::from(ride(player_screen_x)[X_PAGE as usize] & 1);
        let row = ring::probe_row(0x70, ring::FEET_Y_OFF).expect("the witness row is in the ring");
        ring::FEET_X_OFFS.map(|off| {
            ring::RING_BASE + ring::offset(ring::probe_column(player_screen_x, parity, off), row)
        })
    }

    /// The two 32s are one number: the tile's feet offset and the car's carry gap.
    #[test]
    fn the_carry_gap_is_the_feet_offset_restated() {
        assert_eq!(
            LIFT_CARRY_GAP,
            u16::try_from(PLAYER_FEET_OFFSET_PIXELS).expect("32 is not negative"),
            "the tile row under him and the car top under him are 32 apart by two constants"
        );
    }

    /// The witness frame reads as a ride, with the numbers the journal printed.
    #[test]
    fn the_1_3_witness_reads_as_a_ride() {
        let ram = ride(0xC0);
        let car = carried_by_slot(|a| ram[usize::from(a)]).expect("slot #3 is carrying him");
        assert_eq!(
            car,
            Carrier {
                slot: 3,
                kind: 0x28,
                absolute_x: 1472,
                car_y: 400,
                tiles: TileChannel::Mute,
            },
            "a ride that decodes to other numbers than the trace printed is a misreading"
        );
        assert!(
            is_lift_type(car.kind),
            "a car this reader found is not a lift id"
        );
    }

    /// Every one of the five bytes carries its weight: break one, and the reading stops.
    ///
    /// This is the test that has to fail when the predicate is broken, so it is written as one
    /// mutation per row rather than as one big negative frame. The `$009F` row and the `$001D`
    /// row are the two that a lazy implementation skips, and the ring rows are the two that
    /// `any` gets wrong where `all` is what the conjunction says.
    #[test]
    fn every_byte_of_the_conjunction_is_load_bearing() {
        let both = |ram: &[u8]| carried_by_slot(|a| ram[usize::from(a)]);
        assert!(both(&ride(0x64)).is_some(), "the untouched frame must read");

        for (what, poke) in [
            ("not a lift id", (ENEMY_TYPE[3], 0x00u8)),
            ("the rider byte names nobody", (ENEMY_RIDER[3], 4)),
            ("the rider byte names another slot", (ENEMY_RIDER[3], 2)),
            ("the first class's idle stamp", (ENEMY_RIDER[3], 0xFF)),
            ("he is in a jump", (FLOAT_STATE, 1)),
            ("he is moving vertically", (V_SPEED, 0xF0)),
            ("the car is one tile higher", (ENEMY_Y_SCREEN[3], 0x10)),
            ("the car is one page higher", (ENEMY_Y_PAGE[3], 2)),
            ("he has been lifted a pixel", (Y_SCREEN, 0x6F)),
            (
                "the game stopped maintaining the slot",
                (ENEMY_ACTIVE[3], 0),
            ),
            ("his Y is in another page", (Y_PAGE, 0)),
        ] {
            let mut ram = ride(0x64);
            ram[usize::from(poke.0)] = poke.1;
            assert!(
                both(&ram).is_none(),
                "{what}: the slot still said it carried him"
            );
        }

        // The ring label has to read both feet. At `$64` the two probes land in adjacent
        // columns, so one solid byte under one foot is enough to change the label, and the
        // reader still has to name the car: the tile is where he would have landed, not a
        // refutation of the ride. SMB-297's 2-4 leg is the specimen this row protects.
        let (west, east) = (feet_cells(0x64)[0], feet_cells(0x64)[1]);
        // Two addresses, or the loop below tests one cell twice and the `any` in the label
        // goes untested.
        assert_ne!(west, east);
        for (which, at) in [("west", west), ("east", east)] {
            let mut ram = ride(0x64);
            ram[at] = 0x54;
            let car = both(&ram).unwrap_or_else(|| panic!("{which}: a tile is a label now"));
            assert_eq!(
                car.tiles,
                TileChannel::Occupied,
                "{which} foot on a solid tile has to say so, and not by staying silent"
            );
            assert_eq!(car.slot, 3);
        }
    }

    /// The second lift class stamps `$00` when idle and stores a pass flag when ridden, so
    /// one byte answers both directions of the defect SMB-297 §4 named.
    #[test]
    fn a_pass_class_car_says_ridden_by_its_flag_and_not_by_its_slot() {
        // Slot 2, id `$2B`, rider `$02`: a ride the old `== slot` test could see only by
        // arithmetic accident, and slot 3 (as witnessed on 2-4's `$2B`/`$2C` pair) it could
        // not see at all.
        for (slot, flag) in [(2, 2), (3, 1), (4, 2)] {
            let mut ram = ride(0x64);
            ram[ENEMY_TYPE[3] as usize] = 0;
            ram[ENEMY_RIDER[3] as usize] = 0xFF;
            ram[ENEMY_ACTIVE[slot] as usize] = 1;
            ram[ENEMY_TYPE[slot] as usize] = 0x2B;
            ram[ENEMY_RIDER[slot] as usize] = flag;
            ram[ENEMY_Y_PAGE[slot] as usize] = 1;
            ram[ENEMY_Y_SCREEN[slot] as usize] = 0x90;
            let car = carried_by_slot(|a| ram[usize::from(a)]).unwrap_or_else(|| {
                panic!("a `$2B` in slot {slot} storing pass flag {flag} is a ride to the ROM")
            });
            assert_eq!((car.slot, car.kind), (slot, 0x2B));
            assert_eq!(car.tiles, TileChannel::Mute);
        }

        // And the same byte idle: the class-2 stamp writes `$00` every processed frame, so in
        // slot 0 that value is *not* a ride. This is the false-positive direction the old
        // test could not refuse, and the reason the split is worth two assertions.
        let mut ram = ride(0x64);
        ram[ENEMY_TYPE[3] as usize] = 0;
        ram[ENEMY_RIDER[3] as usize] = 0xFF;
        ram[ENEMY_ACTIVE[0] as usize] = 1;
        ram[ENEMY_TYPE[0] as usize] = 0x2C;
        ram[ENEMY_RIDER[0] as usize] = 0x00;
        ram[ENEMY_Y_PAGE[0] as usize] = 1;
        ram[ENEMY_Y_SCREEN[0] as usize] = 0x90;
        assert_eq!(
            carried_by_slot(|a| ram[usize::from(a)]),
            None,
            "`$00` in slot 0 is the idle stamp of the second class, not slot 0 carrying him"
        );
    }

    /// Feet 240 and above is outside the ring's thirteen rows -- which is the same byte the
    /// cartridge refuses a ride at (`$DC41`, SMB-297) and the row world 8's three checkpoint
    /// asks want. Blind has to be its own answer, because a `None` here used to read as "a
    /// tile is holding him" to every caller.
    #[test]
    fn a_feet_row_off_the_ring_is_blind_and_not_a_refusal() {
        // His Y 464 (page 1, `$D0`) and the car at 496 (page 1, `$F0`): the feet pixel is
        // 496 & 0xff = 240, band `$F0`, row 13, and `probe_row` abstains.
        let mut ram = ride(0x64);
        ram[Y_SCREEN as usize] = 0xD0;
        ram[ENEMY_Y_SCREEN[3] as usize] = 0xF0;
        assert!(
            ring::probe_row(0xD0, ring::FEET_Y_OFF).is_none(),
            "the witness frame has to be one the ring cannot answer at all"
        );
        let car = carried_by_slot(|a| ram[usize::from(a)]).expect("a car at +32 over a blind row");
        assert_eq!(
            car.tiles,
            TileChannel::Blind,
            "an unanswered ring is neither mute nor occupied, and a caller has to be able to tell"
        );
    }

    /// An empty frame — no slot, no ride, nothing claimed.
    #[test]
    fn a_frame_with_no_slots_reads_as_no_ride() {
        let ram = vec![0u8; 0x0800];
        assert_eq!(carried_by_slot(|a| ram[usize::from(a)]), None);
    }

    /// The window SMB-138 fitted out of 686 recorded frames, re-derived here from two rows
    /// of `$E1FD` and one inequality, with no trace in sight.
    #[test]
    fn a_row_five_car_holds_him_from_twenty_nine_west_to_thirteen_east() {
        let (x, feet) = (1000i32, 208i32);
        let his = player_box(x, feet);
        let car = object_box_row(5).expect("row 5 is in the table");
        let held: Vec<i32> = (-40i32..=25)
            .filter(|dx| car.placed(x + dx, feet).overlaps(&his))
            .collect();
        assert_eq!(
            (held.first(), held.last(), held.len()),
            (Some(&-29), Some(&13), 43),
            "the window SMB-138 measured on `rw-6-3-ride` is [-29, +13], both ends in",
        );
    }

    /// The east end of the window comes from *his* box and not from the car's, so a wider
    /// car buys reach to the west only. SMB-138 could only report "42 px wide, from both
    /// edges", because a fit cannot tell which of the two boxes set which end; the row can.
    #[test]
    fn a_wider_row_reaches_further_west_and_not_one_pixel_further_east() {
        let (x, feet) = (1000i32, 208i32);
        let his = player_box(x, feet);
        for (row, west) in [(5u8, -29i32), (6, -45)] {
            let car = object_box_row(row).expect("both witnessed rows are in the table");
            let held: Vec<i32> = (-70i32..=25)
                .filter(|dx| car.placed(x + dx, feet).overlaps(&his))
                .collect();
            assert_eq!(
                (held.first(), held.last()),
                (Some(&west), Some(&13)),
                "row {row} should span {west}..=+13 and nothing wider",
            );
        }
    }

    /// The Y half of the same inequality, and it is not symmetric the way a tolerance is.
    /// His box's south edge *is* his feet pixel, so the car's top byte is held by
    /// `[feet - 25, feet]`: 25 px of reach below his feet, and none above them. A car whose
    /// anchor is below his feet is a car he has fallen past, which is why SMB-137's
    /// symmetric "two pixels of slack" could hold him up on a frame the game lets him go.
    #[test]
    fn a_car_below_his_feet_is_a_car_he_has_fallen_past() {
        let (x, feet) = (1000i32, 208i32);
        let his = player_box(x, feet);
        let car = object_box_row(5).expect("row 5 is in the table");
        let held: Vec<i32> = (feet - 40..=feet + 20)
            .filter(|car_y| car.placed(x, *car_y).overlaps(&his))
            .collect();
        assert_eq!(
            (held.first(), held.last(), held.len()),
            (Some(&(feet - 25)), Some(&feet), 26),
        );
    }

    /// Index 0 is a box and index 12 is not an answer, and that difference is the whole
    /// reason [`object_box_row`] hands back an `Option` instead of a zeroed row.
    #[test]
    fn index_zero_is_a_box_and_index_twelve_is_not_an_answer() {
        assert_eq!(
            object_box_row(0),
            Some(ObjBox {
                west: 2,
                north: 8,
                east: 14,
                south: 32,
            }),
            "row 0 is a real 12 x 24 box, and three live `$28` rows read 0 for their byte",
        );
        assert!(
            object_box_row(11).is_some(),
            "row 11 is the last row in ROM"
        );
        assert_eq!(
            object_box_row(12),
            None,
            "one past the end cannot say either way"
        );
        assert_eq!(object_box_row(u8::MAX), None);
    }

    /// His own box on the two rulers everything else in this crate uses, with the one fact
    /// a rider depends on spelled out: the box's south edge is the feet pixel itself.
    #[test]
    fn his_own_box_ends_at_his_feet() {
        let b = player_box(100, 208);
        assert_eq!(
            (b.left, b.right),
            (103, 113),
            "row 1 runs x+3 to x+13, both included, so 11 px of it is him"
        );
        assert_eq!(
            (b.top, b.bottom),
            (196, 208),
            "north is feet-12 and south is the feet pixel, which is `LIFT_CARRY_GAP` read              from the other side: on a ride the car's Y byte and his feet are one number"
        );
    }

    /// The bounded abstention. The table is twelve rows wide and no row in it has a west
    /// inset below 0 or an east inset above 48, so most of the frames an unread index byte
    /// touches can still be answered - and the ones that cannot are narrower than "shrug".
    #[test]
    fn no_row_in_the_table_reaches_a_car_two_screens_away() {
        let his = player_box(1000, 208);
        assert!(
            some_box_reaches(1006, 208, &his),
            "a car standing on top of him is what an abstention is *for*"
        );
        assert!(
            some_box_reaches(955, 208, &his),
            "45 px west is row 6's reach, so a car there is still a maybe"
        );
        assert!(
            !some_box_reaches(954, 208, &his),
            "one pixel further and no row in ROM can reach him: proved not holding"
        );
        assert!(
            some_box_reaches(1013, 208, &his),
            "rows 4 to 6 have west inset 0, so a car anchored on his east edge touches him"
        );
        assert!(
            !some_box_reaches(1014, 208, &his),
            "and no row has a negative west inset, so one pixel past it is a proved no"
        );
    }

    /// The mount law over two boxes, held against the two frames a recorded ride supplies.
    ///
    /// `f181` is the last frame of the 6-3 ride SMB-123 rode and the first frame SMB-138
    /// could call a mount: the built boxes at `$04AC`/`$04B4` were his `(115, 151, 125, 163)`
    /// and the car's `(125, 159, 157, 172)`, so his feet sat **4 px** below the car's top -
    /// inside `[0, 5]`, on the strength of a ROM comparison rather than a fit. The frames
    /// around it come from the same arithmetic: 6 px is the first refusal, and rising is a
    /// refusal at any gap the boxes can supply.
    #[test]
    fn the_catch_window_is_five_pixels_and_rising_is_none_of_it() {
        let car = AbsBox {
            left: 125,
            right: 157,
            top: 159,
            bottom: 172,
        };
        let at = |feet: i32| AbsBox {
            left: 115,
            right: 125,
            top: feet - 12,
            bottom: feet,
        };
        assert!(
            car.catches(&at(163), false),
            "f181: feet 4 px below the car's top, boxes sharing the column at x 125"
        );
        assert!(
            car.catches(&at(159), false),
            "the closed end: feet exactly on the car's top is the ordinary riding frame"
        );
        assert!(
            !car.catches(&at(165), false),
            "6 px below is `CMP #$06` with the carry clear - `$DBF5`, not a ride"
        );
        assert!(
            !car.catches(&at(163), true),
            "rising is refused a ride at a gap the game itself accepts"
        );
        assert!(
            !car.catches(&at(147), false),
            "12 px clear of the surface: the boxes overlap, and he falls past anyway"
        );
    }
}
