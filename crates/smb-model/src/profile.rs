//! L1 profile: one cartridge's address map, its decoders, and the scripted
//! setup that gets a cartridge into play.
//!
//! Nothing here knows what a tile is. The map is DirtSim's
//! `NesSuperMarioBrosRamExtractor.cpp`, itself from the Data Crystal Super Mario
//! Bros. RAM map, retargeted at the `engine-nes` read surface. The address
//! constants stay raw because the map *is* the artifact: a reader that hides them
//! cannot be checked against the game.
//!
//! The profile binds to the core's own `CartridgeIdentity`, which is what a
//! running machine can answer cheaply; `cartridge` holds that check and the
//! pinned revision. A different cartridge is refused rather than misread.

use crate::cartridge;
use engine_nes::{ControllerButtons, CpuBus, NesMachine};

// Player and progression state. DirtSim NesSuperMarioBrosRamExtractor.cpp,
// from the Data Crystal Super Mario Bros. RAM map.
pub const GAME_MODE: u16 = 0x0770;

pub const WORLD: u16 = 0x075F;

pub const LEVEL: u16 = 0x0760;

/// Zero-based level number used by the HUD, difficulty selection and respawn.
/// Unlike [`LEVEL`], this counter does not count pipe-travel slots.
pub const LEVEL_COUNTER: u16 = 0x075C;

pub const LIVES: u16 = 0x075A;

pub const POWERUP: u16 = 0x0756;

pub const PLAYER_STATE: u16 = 0x000E;

pub const FLOAT_STATE: u16 = 0x001D;

pub const H_SPEED: u16 = 0x0057;

/// The half of the speed word that has not carried into `H_SPEED` yet.
///
/// The sideways routine adds the frame's acceleration into the pair `$0057:$0705` as
/// one 16-bit number, low byte first and with the carry left in C for the byte, at
/// `$B5DE`. Three consequences matter to a rollout. The ceiling clamp at `$B5EF` compares
/// and copies the BYTE ONLY, so this byte keeps walking while the speed sits pinned at
/// its ceiling. Second, a standing Mario leaves the routine before either add, so a
/// residue he was left with SURVIVES rest: a ramp taken straight off a stop starts at
/// `$30` and not zero, which is a two-frame freeze of the register, not a zeroing.
/// Third, and the reason to read rather than infer this byte: that is not what a LEVEL
/// starts on. Init zeroes the pair and he has never moved at a level handover, so the
/// byte reads 0 there, measured on four legs. Only a low-speed turnaround at `$B5C0` and
/// that init clear it.
pub const SPEED_FRAC: u16 = 0x0705;

/// Where his position keeps the pixels it has not been paid yet, in 1/256ths.
///
/// The move routine at `$BF09` adds `H_SPEED << 4` here and carries the overflow into
/// `X_SCREEN` in the same frame, through a `PHA / ROR A / PLA` that exists precisely so
/// the fraction's carry is not dropped. Because it is fed by `<< 4` its low nibble is
/// always zero -- zero in all 6392 sightings in the recorded traces -- so the useful
/// half is the high nibble: sixteenths of a pixel, which is what [`SmbState::sub_x`]
/// reports. Note that this is a SECOND accumulator, not another name for
/// [`SPEED_FRAC`]: one counts distance, the other counts speed, and they cycle on
/// different lengths.
pub const POS_FRAC: u16 = 0x0400;

/// The ceiling the sideways clamp compares against and copies from.
///
/// Not a literal in the code: the clamp is `CMP $0456 / BMI / LDA $0456 / STA $0057`,
/// and the byte is written from the table at `$B443` (`28 18 10 0c` = 40, 24, 16, 12)
/// by whichever routine is in charge. Signed the way `H_SPEED` is. Reading it settles
/// which ceiling a frame is under without re-deriving it from the speed.
pub const SIDE_CEILING: u16 = 0x0456;

pub const V_SPEED: u16 = 0x009F;

pub const FACING: u16 = 0x0033;

pub const X_PAGE: u16 = 0x006D;

pub const X_SCREEN: u16 = 0x0086;

pub const Y_SCREEN: u16 = 0x00CE;

// The five enemy slots the game keeps live at once.
pub const ENEMY_ACTIVE: [u16; 5] = [0x000F, 0x0010, 0x0011, 0x0012, 0x0013];

pub const ENEMY_TYPE: [u16; 5] = [0x0016, 0x0017, 0x0018, 0x0019, 0x001A];

pub const ENEMY_X_PAGE: [u16; 5] = [0x006E, 0x006F, 0x0070, 0x0071, 0x0072];

pub const ENEMY_X_SCREEN: [u16; 5] = [0x0087, 0x0088, 0x0089, 0x008A, 0x008B];

pub const ENEMY_Y_SCREEN: [u16; 5] = [0x00CF, 0x00D0, 0x00D1, 0x00D2, 0x00D3];

/// The high half of each enemy's Y, the carry the low byte at [`ENEMY_Y_SCREEN`] does not
/// say for itself.
///
/// The map lists it because a lift ride needs it: the two rides SMB-123 witnessed sit at car
/// Y 400 (1-3, slot #3) and car Y 352 (6-3, slot #0), and 400 is not a byte.
pub const ENEMY_Y_PAGE: [u16; 5] = [0x00B6, 0x00B7, 0x00B8, 0x00B9, 0x00BA];

/// The high half of the player's Y, beside [`Y_SCREEN`] the way [`ENEMY_Y_PAGE`] is beside
/// [`ENEMY_Y_SCREEN`].
pub const Y_PAGE: u16 = 0x00B5;

/// Who each slot says it is carrying, one byte per slot.
///
/// The slot's own index `n` while slot `n` holds him. SMB-113 withdrew this address for want
/// of a witnessed ride and SMB-123 re-established it on 40 ridden frames over two traces
/// (`docs/smb-facts.md` "Riding a lift", "Rider byte").
///
/// **SMB-129 read the law, and it is two conventions in one byte**, one per lift class.
/// `$24`-`$2A` run `$DB45`, which stamps `$FF` at the head of every processed frame, so a
/// free car idles at `$FF`, and its ride tail `$DBED` stores the car's own slot index.
/// `$2B`/`$2C` run `$DB7B`, which falls through with A = 0, so a free car idles at `$00`,
/// and its ride stores a pass flag of 1 or 2. So `$00` is *ridden* for a `$28` in slot 0 —
/// the byte 6-3's ride actually carries — and *free* for a `$2B` in any slot. The game's
/// own test is bit 7 clear: every carry gate reads `lda $03A2,x / bmi`.
///
/// Which is to say class-blind reading is what breaks, not the byte. "Nonzero means
/// ridden" turns 593 idle `$24`-`$2A` frames in the 2-4 traces into 593 phantom rides, and
/// "zero means idle" erases the witnessed 7-4 ride, a `$29` in slot 0. Read on its own it
/// over-counts as well, the sentence that got the address withdrawn in SMB-113: a birth or
/// a reset writes the slot index too. It has to be read with the rest of
/// [`crate::frame::carried_by_slot`].
pub const ENEMY_RIDER: [u16; 5] = [0x03A2, 0x03A3, 0x03A4, 0x03A5, 0x03A6];

/// The frame counter, and the one thing a reader must know before gating on it.
///
/// Every 4th and 8th frame in the object engine is decided by this byte: the `$28` ramp
/// opens `$CB49 LDA $0009` / `$CB4B AND #$03` / `$CB4D BNE $CB5C`, so a car's magnitude
/// changes only on a frame where `$0009 & 3 == 0`, and the idle `$25` sinks one px when
/// `$0009 & 7 == 0`.
///
/// **A dump names this byte one frame earlier than the mover sees it.** SMB-143
/// swept the offset over every phase (`out-sweep2.txt`) and only `+1` predicts a
/// `$28`'s X exactly on 1 026 of 1 026 steps; the offsets that share its phase get
/// 96.2 %. So a law transcribed from the ROM takes `counter + 1` when the state
/// came from a dump, which is what [`crate::motion::Car::seed`] does and does
/// exactly once.
pub const FRAME_COUNTER: u16 = 0x0009;

/// The row `$0058+n`, which is **two things chosen by object id** and nothing else.
///
/// On a `$25` the spawn code `$C812 ldy #$40` / `sta $58,x` at `$C826` writes a
/// *target row*: the handler at `$D5F1` compares it against the car's own Y low byte
/// to decide which way to accelerate. On a `$28` or `$2A` the same row holds a
/// *rate*, sixteenths of a pixel per frame, ramped by `$CB47` and read by the
/// horizontal mover `$BF02`. Census: the rate reading holds on 105 857 steps and the
/// row reading on 62 288 (`docs/smb-facts.md` "`$0058+n` is two things by kind").
///
/// A row name is not a fact about a byte, which is why nothing in this crate reads
/// it without first reading [`ENEMY_TYPE`] for the same slot.
pub const ENEMY_MOTION: [u16; 5] = [0x0058, 0x0059, 0x005A, 0x005B, 0x005C];

/// The row `$00A0+n`: the high half of a car's vertical velocity, and a phase byte
/// on the one id that has no vertical law.
///
/// The vertical mover `$BFD7` reads `$009F,x`, which under the object loop's index is
/// this row: `$BFE2` takes its sign, `$BFEB` adds it into the Y low byte, `$BFFE`
/// folds a carry back in. A `$28` has no vertical law at all - SMB-143 walked
/// `$D607` and found nothing that touches Y, and its Y is unmoved on all 106 499
/// live slot-frames SMB-170 scored - and its handler re-uses this row as the ramp's
/// phase: bit 0 the direction of the ramp, bit 1 which leg of the trip, changed only
/// by `$CB5D inc $a0,x` (SMB-143, "`$00A0+n` on a `$28` slot is a phase byte": 1 579
/// changes in 105 857 steps, every one at `$0009 & 3 == 0`).
pub const ENEMY_VELOCITY_HI: [u16; 5] = [0x00A0, 0x00A1, 0x00A2, 0x00A3, 0x00A4];

/// The row `$0434+n`: the low half of that velocity, in 1/256 px per frame.
///
/// The mover adds it into the position remainder `$0417+n` first and carries the
/// overflow into the px step, so a car can sit still for three frames and move one
/// px on the fourth with this byte unchanged. It is also the byte the `$D5D3` test
/// `LDA $a0,x / ORA $0434,x / BNE $d5ef` reads to decide "at rest".
///
/// The player's own half of the same fixed point is [`V_FRAC`]; the two rows are one
/// byte apart and that offset is a fact, not a coincidence
/// (`docs/smb-facts.md` "Two index conventions").
pub const ENEMY_VELOCITY_LO: [u16; 5] = [0x0434, 0x0435, 0x0436, 0x0437, 0x0438];

/// The row `$0417+n`: the position remainder under the Y, in 1/256 px.
///
/// `$BFD8` steps it as `LDA $0416,X / ADC $0433,X / STA $0416,X` and keeps the carry
/// as the px the car actually moved, so this byte is what makes a lift's motion
/// *non-integer*: a `$25` accelerating at 5/256 px per frame per frame spends most of
/// its frames not moving at all and moves two when the remainder runs over.
///
/// It is also the byte a cheap world loses first. SMB-170 scored the sketch's
/// integer-only floor at 1.51 % exact twenty frames ahead where this row's law is
/// 99.99 %, and `$D5DA STA $0417,x` clears it wholesale on a frame whose velocity has
/// just reached zero.
pub const ENEMY_Y_REMAINDER: [u16; 5] = [0x0417, 0x0418, 0x0419, 0x041A, 0x041B];

/// The row `$0401+n`: the X remainder on the ids that move sideways, and the home row
/// on the id that chases one.
///
/// `$BF2E` adds the horizontal mover's sub-pixel here exactly as `$BFD8` does the Y
/// one, so a `$28` at its peak 14/16 px per frame walks 1, 1, 1, 1, 0 px and so on.
/// A `$25` never touches it as a remainder: `$D5DD` compares it against the car's Y
/// low byte as the *home* row the spawn code wrote there, and an idle car at or below
/// home sinks one px every eighth frame. Two things by kind, like [`ENEMY_MOTION`],
/// and the pair of them is why "read `$0016+n` before any of these".
pub const ENEMY_X_REMAINDER: [u16; 5] = [0x0401, 0x0402, 0x0403, 0x0404, 0x0405];

/// Which object box his own body selects, out of the table at ROM `$E1FD` (see
/// [`crate::frame::OBJECT_BOX_TABLE`]).
///
/// The box is not a property of an object id. It is a byte the game keeps beside the body, in
/// one six-byte array with him at the front and the five slots behind, and it is chosen when
/// the object is created. Read it rather than deriving it: SMB-138 had to *fit* a carry window
/// out of 686 recorded frames because nothing in this tree had ever read this byte, and a fit
/// cannot tell a 32 px car from a 48 px one, or say where the window ends on a car nobody has
/// ridden.
///
/// 1 on all 2 426 alive slot rows dumped for SMB-139, and no other value on a body the game
/// was acting on.
pub const PLAYER_BOX_INDEX: u16 = 0x0499;

/// The same byte for each of the five enemy slots, `$049A+n`.
///
/// A lift is in neither the nametable nor the `$0500` ring, and this byte is the one place its
/// size is written down. The witnessed rides read 5, a box 32 px wide, and the horizontal `$28`
/// read 6, 48 px; 3 of the `$28` rows read 0, which is row 0 (a real 12 x 24 box) and not an
/// absence - see [`crate::frame::object_box_row`] for why that difference is kept.
pub const ENEMY_BOX_INDEX: [u16; 5] = [0x049A, 0x049B, 0x049C, 0x049D, 0x049E];

/// Where the cartridge keeps the boxes it has already built, four bytes each.
///
/// `$04AC + 4 * i`, where `i` is 0 for him and `slot + 1` for an enemy slot, and the four
/// bytes are the box's west, north, east and south as screen coordinates. `$E325` reads its
/// two boxes from here and nowhere else, which is what makes the array worth naming: it is
/// the pair of rectangles the carry test really compared.
///
/// Ordinary enemies and lifts rebuild this cache during their object pass.
/// Five ridden cars read `(0, 0, 0, 0)` while their anchors were 191 px away,
/// so their cached rectangles cannot stand in for current geometry. Place
/// [`ENEMY_BOX_INDEX`] through [`crate::frame::object_box_row`] instead.
/// Hammers consume their preceding cached box before rebuilding it. Their
/// rectangles therefore are simulation state, carried by
/// [`crate::projectile::Field`].
pub const BUILT_BOX_BASE: u16 = 0x04AC;

/// The object ids that are a lift rather than an enemy: `$24`-`$2C`, nine ids in two
/// classes, kept in the five enemy slots and drawn as sprites.
///
/// SMB-129 read the split out of the ROM: `$24`-`$2A` share one class body at `$C965`,
/// whose handler table `$C98A` carries seven entries, while `$2B` and `$2C` take `$C94D`
/// and a second motion law at `$DB7B`. Both witnessed rides so far were `$28`, from the
/// first class, and nobody has ridden an id from the second at all — which is the reason
/// this is a range and not one id. See `docs/smb-facts.md` "Riding a lift".
pub const LIFT_TYPE_FIRST: u8 = 0x24;
pub const LIFT_TYPE_LAST: u8 = 0x2C;

/// Whether an enemy slot's type byte names one of the lifts.
pub fn is_lift_type(kind: u8) -> bool {
    (LIFT_TYPE_FIRST..=LIFT_TYPE_LAST).contains(&kind)
}

/// The highest lift id whose rider byte at `$03A2+n` holds the car's **own slot index**.
///
/// The cartridge splits the nine ids in two at exactly this byte, with the same
/// comparison it uses everywhere else in the lift code: `$DBDE LDA $00`, `$DBE0 LDY $16,x`,
/// `$DBE2 CPY #$2B`, `$DBE4 BEQ $DBEB`, `$DBE6 CPY #$2C`, `$DBE8 BEQ $DBEB`, `$DBEA TXA` --
/// so ids up to here take the `txa` that stamps the slot number and `$2B`/`$2C` keep the
/// value the pass head left in A. The pass heads stamp the idle value the other way too:
/// `$DB45` writes `$FF` to `$03A2,x` for the first class before anything else, and `$DB80`
/// writes `$00` (A after `LDA $0747`) for the second. SMB-129 read the split; SMB-297 read
/// both stamps; `docs/smb-facts.md` "the nine classes do not read the rider byte the same
/// way" carries the row. See [`crate::frame::rider_says_slot`].
pub const LIFT_RIDER_BY_SLOT_MAX: u8 = 0x2A;

/// His X within the screen, as the game itself computes it.
///
/// Sole writer `sta $0755` at `$EFC3`, read only at `$AFA2` and `$AFBA`. It equals
/// `abs_x − camera` on 12 108 of 12 108 spawned frames and is stale on every frame where
/// `$000E` is not `$08`, which is why [`crate::ir`] reads the byte instead of subtracting
/// the camera: raw `X − $071C` reads one band high on 971 frames.
/// `docs/smb-facts.md` "Screen X", SMB-128.
pub const SCREEN_X: u16 = 0x0755;

/// The camera's left edge, low byte.
///
/// The camera is 16-bit and its two bytes are **not adjacent**. `$AFD1 adc $071c` and
/// `$AFD4 sta $071c` are the only absolute writer of this one, and the byte above it is
/// that add's carry (`$AFDA lda $071a` / `$AFDD adc #0` / `$AFDF sta $071a`), which is
/// what makes the high byte a byte at all. Read both: `$071A` is 1 on 963 of 13 164
/// frames, so a one-byte camera is 256 px wrong about 7 % of the time.
/// `docs/smb-facts.md` "Camera, left edge", SMB-128.
pub const CAMERA_LOW: u16 = 0x071C;

/// The camera's left edge, high byte. Read it with [`CAMERA_LOW`], not instead of it.
pub const CAMERA_HIGH: u16 = 0x071A;

/// The screen's right edge, low byte.
///
/// Not a second quantity. `$B038` is the only writer of `$071B:$071D`, and it stores
/// `left + $FF` and nothing else, so reading these bytes and deriving them from
/// [`CAMERA_LOW`] are the same claim — which is why [`crate::ir::World::right_edge`] is
/// derived, so no snapshot can hold an edge that disagrees with its own camera.
/// `docs/smb-facts.md` "Camera, right edge", SMB-128.
pub const RIGHT_EDGE_LOW: u16 = 0x071D;

/// The screen's right edge, high byte. See [`RIGHT_EDGE_LOW`].
pub const RIGHT_EDGE_HIGH: u16 = 0x071B;

/// Which way the pad is still allowed to move him.
///
/// A mask AND-ed with the direction byte the mover uses (`$B5CC`; up and down at
/// `$B458`). A refusing wall clears bit 0 for east or bit 1 for west at `$DF87`,
/// including when the velocity guard skips the shove. The native ledge gym in
/// `smb-ai/tests/pit_y_page.rs` checks both bits with and without the shove.
/// `docs/smb-facts.md` "Allowed directions".
pub const ALLOWED: u16 = 0x0490;

/// The sideways step the mover asked for on the frame just read.
///
/// Asked != got is a face refusing it — always a shortfall, never an overshoot, and only
/// while `$000E` is `$08`. Of the 102 frame-pairs that asked and did not get, 52 were the
/// death animation holding a stale ask, so a reader that takes this byte at face value
/// reports 99 refusals where 47 happened.
/// `docs/smb-facts.md` "Asked-for X delta", SMB-125.
pub const ASKED_DX: u16 = 0x06FF;

/// The wall latch: an arm, not a contact, and not a timer that counts contact.
///
/// Armed with `$10` by the push at `$DF66` and decremented by the frame sweep, so one arm
/// lasts 16 frames and a push he keeps holding re-arms it — 321 frames have shared one
/// contact. The `DEC $0785` at `$F242` that looks like a second writer is not one.
/// `docs/smb-facts.md` "Wall side timer", SMB-116 retracted, SMB-122 settled.
pub const WALL_LATCH: u16 = 0x0785;

/// The script step — one byte with two witnessed readings.
///
/// Nonzero, and the mover returns at `$BF57` without touching a byte: no gravity at all
/// that frame, which is what the level-end walk does (SMB-130, "Gravity stops on the
/// level-end walk", with its timer `$0786`). Nonzero also means a pole or vine is held:
/// the jump gate returns no-jump while it is set and cells stop blocking at `$DDB3`
/// (SMB-127, "Vine and pole latch"). Both stop the physics; only the first was ever seen
/// counting down, and the counter reading is **inferred**, not sighted.
pub const SCRIPT_STEP: u16 = 0x070E;

/// The mode-change freeze, one latch with two opposite polarities.
///
/// Five object routines bail while this is **nonzero**, so the object world stops; his
/// own mode-8 body skips the test that would stop gravity, so he goes on falling while
/// nothing else moves. `sty $0747` at `$D94E` sits in the shared tail at `$D946`, the
/// one write that reaches both. A rollout that assumes a running world is about a world
/// that is not this one. `docs/smb-facts.md` "Mode-change freeze", SMB-130.
pub const WORLD_FREEZE: u16 = 0x0747;

/// The vertical remainder under [`V_SPEED`], the low half of the same fixed point.
///
/// `$BFD7` steps Y per object as `LDA $0416,X` / `ADC $0433,X` / `STA $0416,X`, one
/// routine for him and for a lift car. No cadence has ever been taken on this pair the
/// way SMB-119 took one on [`H_SPEED`]/[`SPEED_FRAC`] and found the residue keeps its
/// sign, so nothing composes a pair into px a frame.
/// `docs/smb-facts.md` "Vertical speed".
pub const V_FRAC: u16 = 0x0433;

/// The buttons the game itself believes player 1 is holding.
///
/// Every other address here is the game's opinion about the world. This one is its
/// opinion about the controller, and it is the only place the frame a button
/// actually arrived on can be read: the buttons handed to
/// [`engine_nes::NesMachine::run_frame`] are a host-side argument that vanishes when
/// the call returns.
pub const BUTTONS_P1: u16 = 0x074A;

// Player modes at `PLAYER_STATE`.
pub const STATE_LEFTMOST: u8 = 0x00;

/// The flagpole slide entered by `$DE75`; vine grabs do not enter this state.
pub const STATE_FLAGPOLE: u8 = 0x04;

pub const STATE_PLAYER_DIES: u8 = 0x06;

/// The game is moving him between areas, and his buttons do not reach him.
///
/// DirtSim's extractor names three of the thirteen modes this byte takes — `$00`,
/// `$06` and `$0b` — and leaves the rest to whoever reads them, which is how this one
/// went unnamed here while being the longest thing that happens to a level start. The
/// name is the reader's, from what the byte does. Measured on a start patched into
/// world 1's pipe slot, frame by frame from the Start press: 157 frames of load, then
/// `$07` for 334 frames while he walks right over the *previous* level's screen under his
/// own power, the level byte advancing to `$02` two frames before that walk ends, 24 more
/// frames of load, 17 more of `$07`, and his own area from there. Buttons during it are
/// ignored, so `is_in_control` has to exclude it and a handover wait sized for a plain
/// level load gives up inside it — which is the only reason four of the eight worlds ever
/// looked like levels that never started.
///
/// It is not a marker for travel alone. The same byte appears for one frame in the middle
/// of a plain level load and for seventeen in the load of a pipe world's second level,
/// always between the load and the handover, so the length is what separates a walk from
/// a flicker. What a caller actually needs is the shorter question — is he in control —
/// which [`SmbState::is_in_control`] answers for every one of these frames, and how long
/// the wait for it could take, which is [`LEVEL_LOAD_FRAMES`].
pub const STATE_TRAVEL: u8 = 0x07;

pub const STATE_NORMAL: u8 = 0x08;

pub const STATE_GROWING: u8 = 0x09;

pub const STATE_SHRINKING: u8 = 0x0A;

pub const STATE_DYING: u8 = 0x0B;

// Game modes at `GAME_MODE`.
pub const MODE_ATTRACT: u8 = 0x00;

pub const MODE_PLAYING: u8 = 0x01;

pub const MODE_END_WORLD: u8 = 0x02;

pub const MODE_END_GAME: u8 = 0x03;

// Float state at `FLOAT_STATE`.
pub const FLOAT_GROUNDED: u8 = 0x00;

pub const FLOAT_JUMPING: u8 = 0x01;

pub const FLOAT_WALKED_OFF: u8 = 0x02;

/// A pole or vine grab. The historical name alone does not establish a flagpole;
/// use [`SmbState::is_on_flagpole`] to distinguish it from an ordinary climb.
pub const FLOAT_FLAGPOLE: u8 = 0x03;

// DirtSim's setup policy: one Start press, then watch for normal play.
pub const SETUP_START_FRAME: u64 = 120;

pub const SETUP_SCRIPT_END_FRAME: u64 = 300;

pub const SETUP_FAILURE_FRAME: u64 = 500;

/// A decoded enemy slot. `delta_x` is signed distance from the player inside
/// the 512-pixel nametable period, which is what the PPU and the game both see.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Enemy {
    pub slot: usize,
    pub kind: u8,
    pub absolute_x: u16,
    pub screen_y: u8,
    /// `$00B6+n << 8 | $00CF+n`, both halves.
    ///
    /// [`Enemy::screen_y`] is one byte of a 16-bit position, and a car one page below him is
    /// 288 px away and not 32: SMB-139's own witnesses are Y 400 with him at 368 and Y 352
    /// with him at 320, both across a page line. Any window on the carry gap has to be
    /// measured here, which is what SMB-297's `levels.rs` filter was not.
    pub absolute_y: u16,
    pub delta_x: i16,
}

/// Semantic game state, decoded from CPU RAM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SmbState {
    pub game_mode: u8,
    pub world: u8,
    pub level: u8,
    pub lives: u8,
    pub powerup: u8,
    pub player_state: u8,
    pub float_state: u8,
    pub h_speed: i8,
    /// The half of the sideways speed that has not carried yet, at `SPEED_FRAC`.
    pub speed_frac: u8,
    /// `POS_FRAC`'s high nibble: sixteenths of a pixel carried and unpaid.
    pub sub_x: u8,
    /// The ceiling the sideways clamp is using, at `SIDE_CEILING`, signed like
    /// `h_speed`. Zero means the clamp is not constraining this frame.
    pub side_ceiling: i8,
    pub v_speed: i8,
    pub facing: u8,
    pub absolute_x: u16,
    pub screen_x: u8,
    pub screen_y: u8,
    /// `$00B5:$00CE`, including the page that the low Y byte wraps through in a pit.
    /// The visible field starts at absolute Y 256; use [`Self::field_y`] for its ruler.
    pub absolute_y: u16,
}

impl SmbState {
    /// Vertical position relative to the visible field's page-1 origin.
    /// Unlike `screen_y`, this stays below the field after a pit fall wraps the low byte.
    pub fn field_y(&self) -> i32 {
        i32::from(self.absolute_y) - 256
    }

    pub fn is_playing(&self) -> bool {
        self.game_mode == MODE_PLAYING
    }

    /// Whether the game has placed him in the level and is taking his input.
    ///
    /// `is_playing` alone does not answer that. `$0770` reads play from the first
    /// frame of a level load, and for the ~150 frames after it he is pinned to
    /// absolute X 0 in player state 0x00 while the level is placed and the scroll
    /// set. A policy started on `is_playing` spends its first two seconds pushing
    /// at a world that has not handed him over, and any stuck detector measured in
    /// frames reads that as the bot giving up.
    ///
    /// The states it excludes are the load (`$00`), the two deaths (`$06`, `$0b`), the
    /// changing-size frames (`$09`, `$0a`) and the game's own travel between areas
    /// (`$07`, [`STATE_TRAVEL`]). The last is the expensive one to get wrong: it is not
    /// a short pause but a several-hundred-frame walk during which the level byte moves
    /// under the player, so a caller that treats it as play starts a policy two screens
    /// early and then has to explain a bot that ran right through a level it never saw.
    ///
    /// This byte can stay normal long after a pit fall becomes unrecoverable: at world
    /// pixel 1379 he leaves the ground on frame 1100 and the state only leaves `$08`
    /// on frame 1379. Consult [`Self::field_y`] to locate him vertically; `screen_y`
    /// alone wraps every 256 pixels. This method describes the state byte, not whether
    /// a route back to the field exists.
    pub fn is_in_control(&self) -> bool {
        self.is_playing() && self.player_state == STATE_NORMAL
    }

    pub fn is_grounded(&self) -> bool {
        self.float_state == FLOAT_GROUNDED && self.player_state == STATE_NORMAL
    }

    /// The game has taken control for a flagpole slide. `$DE75` selects state 4
    /// for flagpole cells; `$DE8A` writes float 3 for both poles and vines.
    pub fn is_on_flagpole(&self) -> bool {
        self.is_playing()
            && self.player_state == STATE_FLAGPOLE
            && self.float_state == FLOAT_FLAGPOLE
    }

    /// The level the game is playing, as its own status bar numbers it.
    ///
    /// `level + 1` is not this, and the difference is not cosmetic. In the four worlds
    /// entered by pipe the byte runs one ahead of the label from the pipe level onward,
    /// so a bot that reads `level + 1` after clearing 1-1 believes it is in world 1-3
    /// while the status bar the game drew during the travel says 1-2 — measured, byte
    /// `$02` against a status-bar field of `01 28 02`. `None` is an honest answer too:
    /// a byte one past the world's last level still hands the player over, on an area
    /// that is not one of the world's four, and inventing a label for it is how a
    /// measurement quietly becomes a name.
    pub fn level_number(&self) -> Option<u8> {
        level_at_slot(self.world, self.level)
    }

    /// The same answer as [`SmbState::level_number`], spelled the way a reader wants it:
    /// `2-1` rather than "byte 1".
    ///
    /// This exists because `boot_to_level`'s first argument is the world *byte*, so asking
    /// for `1 1` asks for World 2, and a tool that prints its own argument as a label prints
    /// a level it is not running (SMB-121; the first run of the mission's step-8 test walked
    /// into it, and `docs/smb-facts.md` carries the row). Print this rather than an
    /// arithmetic guess, and print it from the frame the machine is on: the world digit is
    /// the byte plus one and the level digit is `level_number`, not the slot plus one,
    /// because the four worlds entered by pipe run one apart from the pipe level on.
    /// `None` is the honest answer for a slot that is not one of the world's four.
    pub fn level_label(&self) -> Option<String> {
        self.level_number()
            .map(|level| format!("{}-{}", self.world + 1, level))
    }

    /// Whether this frame has cost him a life.
    ///
    /// Not the same question as the state byte read on its own, and DirtSim decodes
    /// it as its own value for the same reason. Two different bytes mean dying, and
    /// the life counter lags both: measured here, falling down the pit at world pixel
    /// 1379 puts `$06` in the byte a frame before the counter moves, and a Goomba at
    /// world pixel 1236 puts `$0b` there and never moves the counter at all on that
    /// frame. A caller that waits for the counter is late, and one that compares
    /// against `$06` alone misses a death outright.
    pub fn is_dying(&self) -> bool {
        matches!(self.player_state, STATE_PLAYER_DIES | STATE_DYING)
    }
}

/// Absolute horizontal position: SMB splits it across a page byte and an
/// on-screen byte because a level is wider than one nametable.
pub fn absolute_x(machine: &NesMachine, page: u16, screen: u16) -> u16 {
    (u16::from(machine.bus().peek(page)) << 8) | u16::from(machine.bus().peek(screen))
}

/// Decode the whole map in one pass. Reads are side-effect free, so this can
/// run every frame without disturbing the game.
pub fn read_state(machine: &NesMachine) -> SmbState {
    let peek = |address| machine.bus().peek(address);
    SmbState {
        game_mode: peek(GAME_MODE),
        world: peek(WORLD),
        level: peek(LEVEL),
        lives: peek(LIVES),
        powerup: peek(POWERUP),
        player_state: peek(PLAYER_STATE),
        float_state: peek(FLOAT_STATE),
        h_speed: peek(H_SPEED) as i8,
        speed_frac: peek(SPEED_FRAC),
        sub_x: peek(POS_FRAC) >> 4,
        side_ceiling: peek(SIDE_CEILING) as i8,
        v_speed: peek(V_SPEED) as i8,
        facing: peek(FACING),
        absolute_x: absolute_x(machine, X_PAGE, X_SCREEN),
        screen_x: peek(X_SCREEN),
        screen_y: peek(Y_SCREEN),
        absolute_y: (u16::from(peek(Y_PAGE)) << 8) | u16::from(peek(Y_SCREEN)),
    }
}

/// What the game says it was asked to do, as opposed to what a caller asked.
///
/// The byte is in the order the controller's serial register shifts buttons out — A
/// in the high bit down to Right in the low one — which is the reverse of
/// [`ControllerButtons`], so the decode reverses it. Measured against a press
/// pattern that touches all eight: asking A and Right reads `$81`, asking Left reads
/// `$02`, asking Select and Right reads `$21`, and reversing reproduces all three.
///
/// The reason to carry it is that every envelope in this project is a claim about
/// what a button program did, and such a claim is only worth the assumption under it:
/// that the buttons handed to a frame are the buttons the game acted on *that* frame.
/// Nothing in the tree could see that assumption. The execution plan records a bug
/// where a hold set after the frame's buttons had been built landed A one frame late
/// and moved a run by more than two thousand pixels, and every decoded state along the
/// way looked reasonable, because the state is the game's and the buttons were the
/// caller's. This byte is where the two are compared, which is DirtSim's response
/// probe doing exactly that: it refuses to time a jump response until the game's own
/// input mask has moved to what it asked for (`gameInputCopiedFrameId` in
/// `NesSuperMarioBrosResponseProbe.cpp`).
///
/// Read from RAM rather than from the port, because reading `$4016` shifts the
/// register and would disturb the game.
///
/// `tests/reader.rs` is the consumer today, and it is the check: the byte equals the
/// buttons the frame was handed, on that frame, once the game has handed the player
/// over.
pub fn buttons_the_game_read(machine: &NesMachine) -> ControllerButtons {
    ControllerButtons::from_bits(machine.bus().peek(BUTTONS_P1).reverse_bits())
}

/// The frame a level start has to write its two bytes on: one before the Start press.
///
/// The game reads them when it builds the level, and it builds the level as part of
/// starting the game, so a write that lands on the Start frame itself arrives after the
/// loader looked. Swept both ways against all thirty-two level starts, and the late one
/// is the instructive failure: it gives eight distinct screens in total, one per world,
/// each of them that world's own first level, while the byte reads back exactly what was
/// asked for. A patch can therefore be in place, verifiable, and completely unread by the
/// game — which is the same reason the byte is not evidence about a start and the screen
/// is. Writing here instead gives a start whose screen differs for every slot the mapping
/// asks for.
pub const SETUP_PATCH_FRAME: u64 = SETUP_START_FRAME - 1;

/// The worlds whose second level is entered through a pipe rather than at its own start.
///
/// World *bytes*, so `0` is world 1, the way [`WORLD`] and [`SmbState::world`] read it.
/// Measured rather than recalled: a start patched at level byte `$01` in these four
/// spends 334 frames in [`STATE_TRAVEL`] walking over the previous level's screen before
/// any area is drawn, and the other four draw an area after 167. They are the four
/// worlds whose second level is reached by taking the pipe at the end of the first —
/// 1-2, 2-2, 4-2 and 7-2 — and the walk is the game's own and not something the patch
/// invented: clearing 1-1 with the scripted driver runs through the same frames.
pub const WORLDS_ENTERED_BY_PIPE: [u8; 4] = [0, 1, 3, 6];

/// The [`LEVEL`] byte that puts the game at a world's level.
///
/// `world` is the byte — 0 for world 1 — and `level` is the number the game's own status
/// bar prints, 1 for the first level of a world. That asymmetry is the whole point of
/// the function: it is the seam between the label a person or a bot uses and the slot
/// the game indexes, and the two are not the same arithmetic in every world.
///
/// In the four worlds that are not entered by pipe the slot is the level minus one,
/// which is what the map looks like from a boot: `$0760` reads 0 while the status bar
/// reads 1-1. In the four that are, the game spends a slot on the pipe travel between
/// the first and second levels, so every level from the pipe level onward sits one
/// higher than its number: `$00` is 1-1, `$01` is the travel, `$02` is 1-2, `$03` is
/// 1-3 and `$04` is 1-4.
///
/// Three readings of the screen, not of the byte, hold that up. The area the travel
/// delivers is the area a start patched at `$02` draws, tile for tile, and the status
/// bar the game draws during the travel reads "1-2". The castle — black backdrop, a
/// ceiling across the whole screen, the alternating brick pattern — is at `$04` in the
/// four pipe worlds and at `$03` in the other four, and nowhere else in the forty slots
/// swept. And in world 1 slot `$03` is not a castle, so it cannot be the world's last
/// level, which is what rules out the simpler reading where the byte is the level minus
/// one everywhere.
pub fn level_slot(world: u8, level: u8) -> Option<u8> {
    if world >= 8 || level == 0 || level > 4 {
        return None;
    }
    Some(if WORLDS_ENTERED_BY_PIPE.contains(&world) && level > 1 {
        level
    } else {
        level - 1
    })
}

/// The level a [`LEVEL`] byte value is playing, as the status bar numbers it.
///
/// The inverse of [`level_slot`], with the one thing an inverse cannot undo: slot `$01`
/// in a pipe world is the travel, which is not a level and reports the level it is
/// travelling to. Bytes past a world's last slot answer `None` rather than a label,
/// because the game really does accept them — a start at `$04` in world 3 hands the
/// player over on an area that is not one of world 3's four.
pub fn level_at_slot(world: u8, slot: u8) -> Option<u8> {
    if world >= 8 {
        return None;
    }
    if WORLDS_ENTERED_BY_PIPE.contains(&world) {
        match slot {
            0 => Some(1),
            1 => Some(2),
            2..=4 => Some(slot),
            _ => None,
        }
    } else if slot <= 3 {
        Some(slot + 1)
    } else {
        None
    }
}

/// The DirtSim setup script: nothing until frame 120, one Start press there.
pub fn setup_buttons(frame: u64) -> ControllerButtons {
    if frame == SETUP_START_FRAME {
        ControllerButtons::START
    } else {
        ControllerButtons::NONE
    }
}

/// Boot the cartridge this profile decodes and run the setup script until normal
/// play begins.
///
/// Returns the frame gameplay appeared on. A cartridge that is not the pinned
/// revision fails in [`cartridge::machine`] before a single frame runs, so the
/// only way to get the error this returns is a core that boots the right
/// cartridge and still never reaches play.
pub fn boot_to_gameplay(rom: &[u8]) -> Result<(NesMachine, u64), Box<dyn std::error::Error>> {
    boot_with_start(rom, None)
}

/// Boot the cartridge and start it at one particular level, then wait for the game to
/// hand the player over.
///
/// The world and area slot go in on [`SETUP_PATCH_FRAME`]. The level counter is
/// initialized before the area loads, so the HUD, difficulty and respawn agree with
/// the requested level. The wait is
/// [`wait_for_handover`] rather than the mode byte, because the mode byte says play from
/// the first frame of a load and the load then takes another 167 to 231 frames before he
/// is anyone's to control; a policy started at the mode byte spends all of them pushing
/// at a world that has not let go of him. `world` is the byte and `level` the status-bar
/// number, as in [`level_slot`]; the slot the byte is written with is that function's
/// answer, so a caller asks for 4-2 and does not need to know that is slot `$02`.
///
/// Returns the machine and the frame the handover was confirmed on.
pub fn boot_to_level(
    rom: &[u8],
    world: u8,
    level: u8,
) -> Result<(NesMachine, u64), Box<dyn std::error::Error>> {
    let (mut machine, _) = boot_to_level_load(rom, world, level)?;
    let handed_over = wait_for_handover(&mut machine)?;
    Ok((machine, handed_over))
}

/// [`boot_to_level`] stopped one step earlier: the patch is in and the mode byte says
/// play, but the level has not been placed and the player has not been handed over.
///
/// The instrument that watches a load needs this and the one that plays a level needs
/// the other, and the frames in between are not idle time to a reader: the level byte
/// moves during them in the pipe worlds, and the screen under the camera still belongs
/// to the level before this one.
pub fn boot_to_level_load(
    rom: &[u8],
    world: u8,
    level: u8,
) -> Result<(NesMachine, u64), Box<dyn std::error::Error>> {
    let slot = level_slot(world, level).ok_or("no such world or level")?;
    let (mut machine, frame) = boot_with_start(rom, Some((world, slot)))?;
    // The area loader reads this counter when selecting World 5's difficulty.
    // Setting it after handover would correct the HUD but leave the wrong mode.
    machine.bus_mut().write(LEVEL_COUNTER, level - 1);
    Ok((machine, frame))
}

/// Boot with a raw world and area slot, preserving the original two-byte setup.
///
/// For a caller that recorded the write rather than the label it stood for. A gym tape
/// keeps the two bytes it put in RAM, because a tape is the bytes that produced a verdict
/// and the mapping from a level number to a slot is a second thing that could move under
/// it; this is the entry point that lets such a tape boot the same way. It does not
/// initialize [`LEVEL_COUNTER`]; named starts should use [`boot_to_level_load`].
pub fn boot_to_level_slot(
    rom: &[u8],
    world: u8,
    slot: u8,
) -> Result<(NesMachine, u64), Box<dyn std::error::Error>> {
    boot_with_start(rom, Some((world, slot)))
}

/// The setup script, with an optional level start written one frame before the press.
fn boot_with_start(
    rom: &[u8],
    start: Option<(u8, u8)>,
) -> Result<(NesMachine, u64), Box<dyn std::error::Error>> {
    run_setup(cartridge::machine(rom)?, start)
}

/// The setup script run on a machine the caller built, which is how an image other than
/// the pinned one gets to gameplay.
///
/// Every start in this file goes through [`cartridge::machine`], and that gate is the
/// reason a start is reproducible: it refuses any image whose length and FNV-1a are not
/// [`cartridge::SMB_IDENTITY`], so a reader never decodes a revision it was not written
/// for. The same gate is what makes a *changed* cartridge unbootable through them, and a
/// fabricated level is by definition an image that fails it — one patched byte of level
/// data moves the hash as surely as the wrong game does. Loosening the gate would undo
/// the reason it exists, so the loop that presses Start moves here instead: the pinned
/// path builds the machine and hands it over, and a caller that built its own machine for
/// a reason arrives at the same frame 120 with the same two bytes.
pub fn run_setup(
    mut machine: NesMachine,
    start: Option<(u8, u8)>,
) -> Result<(NesMachine, u64), Box<dyn std::error::Error>> {
    for frame in 1..=SETUP_FAILURE_FRAME {
        if frame == SETUP_PATCH_FRAME
            && let Some((world, slot)) = start
        {
            machine.bus_mut().write(WORLD, world);
            machine.bus_mut().write(LEVEL, slot);
        }
        machine.run_frame([setup_buttons(frame), ControllerButtons::NONE])?;
        if machine.bus().peek(GAME_MODE) == MODE_PLAYING {
            return Ok((machine, frame));
        }
    }
    Err("setup script never reached normal play".into())
}

/// Frames to wait for a level to place the player, from the mode byte saying play.
///
/// Counted the way [`wait_for_handover`] counts: from the frame the mode byte is first
/// seen on to the frame the handover is confirmed. That anchor is the Start press itself
/// — the mode byte flips to play on the frame the press runs on, so "from the mode byte"
/// and "from the press" are the same number here — and the count includes the
/// [`HANDOVER_FRAMES`] of standing still the confirmation needs, which is why a plain
/// level's 167 is more than the 157 frames the game spends loading it.
///
/// Measured against every start this reader can ask for, and there are three kinds. A
/// plain level load takes 167 of them, in all eight worlds. A start at the second level
/// of one of the four pipe worlds takes 217 or 231, because the game still has to place
/// an area the world was entered past its own beginning. A start written at the travel
/// slot itself — `$01` in those worlds, which [`level_slot`] never returns but a caller
/// holding a byte can easily write — takes 577 or 591, because the game walks him over
/// the *previous* level's screen before it draws his own. The mode byte says play for all
/// three, so the wait cannot know which it is behind and the constant is the largest of
/// the three. The margin costs anything only on a start that never hands over at all, and
/// the number that used to be here, 300, is exactly why four worlds once looked like
/// levels that never started: the obvious mapping writes the travel slot in them.
pub const LEVEL_LOAD_FRAMES: u64 = 720;

/// Consecutive frames of "in control and grounded" that count as a handover.
pub const HANDOVER_FRAMES: u64 = 8;

/// Run idle frames until the game has put the player in the level and let go.
///
/// `boot_to_gameplay` stops at the mode byte, and the mode byte says play from the
/// very first frame of the level load. The load then takes about 150 more frames to
/// place the level, and through the first two of those the player bytes still hold
/// the *previous* screen's values, so a single frame of "normal, grounded, at X 40"
/// is the ghost of a level that is already gone. Wait for the state to hold rather
/// than for it to flicker: a policy started on the mode byte spends its first two
/// seconds pushing at a world that is not listening, and a stall detector counted in
/// frames then reads the run as giving up before it has moved.
///
/// Returns the frame id the handover was confirmed on.
pub fn wait_for_handover(machine: &mut NesMachine) -> Result<u64, Box<dyn std::error::Error>> {
    let mut in_control_for = 0;
    for _ in 0..LEVEL_LOAD_FRAMES {
        let state = read_state(machine);
        in_control_for = if state.is_in_control() && state.is_grounded() {
            in_control_for + 1
        } else {
            0
        };
        if in_control_for >= HANDOVER_FRAMES {
            return Ok(machine.ppu().frame_id());
        }
        machine.run_frame([ControllerButtons::NONE, ControllerButtons::NONE])?;
    }
    Err("the game never handed the player over".into())
}

// The three rows SMB-191 named, appended at the end of the file rather than beside their
// neighbours. The reason is not aesthetic: the docs cite this file by line number, and
// twenty-odd of those citations live in the journal, which is append-only and cannot be
// re-pointed. An insertion at line 72 would have quietly moved them all.

/// The row `$001E+n`: what the object engine is doing to a body, as a branch value.
///
/// Every handler that can decline to move asks this byte. `$CA77` reads it four times in
/// its first nine instructions and its only no-mover exit is a branch by value here: bits
/// 5..7 clear and `$001E,x & $07` in {3, 4, 6, 7} reaches `$CAC8` and ends at `$CAE4 rts`
/// with no call at all. `$CB89` asks one bit of it instead - `AND #$20 / bne $cbdc` at
/// `$CB8B`/`$CB8D` sends a `$07` to the vertical mover and leaves X alone for the frame.
///
/// The row is the object half of an array whose player half is [`FLOAT_STATE`] at `$001D`,
/// and it is why `$C8F7 jsr $d853` running *before* `$C8ff jsr $c905` matters: a stomp
/// writes `$04` here at `$D9D6`, and the same frame's handler then declines to move. A
/// frame is therefore scored from the state this frame's contact code left behind, not
/// from the state the previous frame printed (SMB-191).
pub const ENEMY_STATE: [u16; 5] = [0x001E, 0x001F, 0x0020, 0x0021, 0x0022];

/// The row `$0046+n`: which way this frame's handler will step, for the ids whose rate
/// carries no sign.
///
/// Four stampers write it and they do **not** agree on the sense:
///
/// * `$CB7C sty $46,x` inside `$CB66` stores 1 when bit 1 of [`ENEMY_VELOCITY_HI`] is set
///   and 2 when it is clear, every frame a `$28` handler runs;
/// * `$DA0D sty $46,x` stores `$DA05`'s answer for a body the contact code turned him
///   against: 1 when `$E143`'s page difference is non-negative, 2 when it is negative;
/// * `$CBAA sty $46,x` inside a `$07` handler stores **2** on that same non-negative
///   difference and 1 only when it is negative - the mirror sense, on the same helper
///   (`$CBA2 ldy #$02 / $cba4 jsr $e143 / $cba7 bpl $cbaa / $cba9 dey` against
///   `$DA05 ldy #$01 / $da07 jsr $e143 / $da0a bpl $da0d / $da0c iny`);
/// * and an odd slot of that same `$07` path takes `$CB9E ldy $45` instead of computing
///   anything, so it copies his own [`MOTION_DIRECTION`]. All 315 of the corpus's `$07`
///   pairs sit on slot 0, so that last path is read out of the ROM and never exercised.
///
/// One value, four writers, two senses: never read this byte as "the direction the object
/// came from", and never reuse one stamper's table for the other's id.
pub const ENEMY_FACING: [u16; 5] = [0x0046, 0x0047, 0x0048, 0x0049, 0x004A];

/// The byte `$0045`: which way the **speed** says the body is going, as against
/// [`FACING`], which says which way the stick was last pushed.
///
/// Two writers that hold at different moments: `$B14A` stores the sign of [`H_SPEED`]
/// as 1 for east or 2 for west,
/// behind the `beq` at `$B145`, so it freezes at speed 0, and `$B5BC` copies [`FACING`]
/// into it inside the pivot. SMB-114 and SMB-115 each read one of them and both were
/// right; `docs/smb-facts.md` "`$0033` against `$0045`" is the settlement.
///
/// It earned a name with a reader outside the player: a `$07` handler with an odd slot
/// index takes `$CB9E ldy $45` and stores his direction into [`ENEMY_FACING`] at `$CBAA`,
/// which is the one place an object's facing is his.
pub const MOTION_DIRECTION: u16 = 0x0045;

/// Boot to a level named the way a person names it, and refuse to return a machine that
/// is standing somewhere else.
///
/// `world_number` and `level_number` are the two digits the status bar prints, so `1, 1`
/// is World 1-1. [`boot_to_level`] is different in a way that has now cost the same class
/// of mistake three separate times: its first argument is the world *byte* at [`WORLD`],
/// where `1` is World 2. SMB-121's first step-8 rollout searched a stitched 1-1 and
/// played 2-1; SMB-106 later found that a "pinned 1-1" trace everyone had been reading
/// was 2-1; and the ledger study that wrote this function ran `walk 1 1` for 900 frames
/// whose header printed `1-1` while the machine played 2-1 (SMB-219).
///
/// [`SmbState::level_label`] already exists to stop this and was not called, which is the
/// lesson here rather than the off-by-one: a helper that has to be remembered stops
/// nothing. So this boots by the human pair, reads the label back out of the machine, and
/// makes the mismatch an error instead of a sentence in a report. The returned `String` is
/// the read-back label, so a caller prints what it measured.
///
/// A start the game itself will not name -- slot `$01` in a world entered by pipe is the
/// pipe travel, not a level -- is refused here too. Use [`boot_to_level_slot`] for that.
pub fn boot_to_status_level(
    rom: &[u8],
    world_number: u8,
    level_number: u8,
) -> Result<(NesMachine, u64, String), Box<dyn std::error::Error>> {
    // Eight worlds, and the status bar counts them from 1.
    if world_number == 0 || world_number > 8 {
        return Err(format!("world {world_number} is not a number the status bar prints").into());
    }
    let asked = format!("{world_number}-{level_number}");
    let (machine, handed_over) = boot_to_level(rom, world_number - 1, level_number)?;
    let seen = read_state(&machine);
    let label = seen.level_label().ok_or(format!(
        "booted to world byte {} slot {} and the game will not name it",
        seen.world, seen.level
    ))?;
    let counter = machine.bus().peek(LEVEL_COUNTER);
    let native_label = format!("{}-{}", u16::from(seen.world) + 1, u16::from(counter) + 1);
    if label != asked || native_label != asked {
        return Err(format!(
            "asked for {asked}; area is {label}, native counter names {native_label}: $075F reads {}, $0760 reads {}, $075C reads {counter}",
            seen.world, seen.level
        )
        .into());
    }
    Ok((machine, handed_over, label))
}

#[cfg(test)]
mod status_level_tests {
    use super::boot_to_status_level;

    /// The argument check runs before the ROM is touched, so it is the one half of this
    /// function that can be tested without an image. The other half is exercised by every
    /// run of `examples/terrain.rs walk`, which prints the label it read back.
    #[test]
    fn a_world_number_off_the_status_bar_is_refused() {
        for world in [0, 9, 255] {
            let error = boot_to_status_level(&[], world, 1).unwrap_err().to_string();
            assert!(error.contains("status bar"), "{error}");
        }
    }
}

/// The terrain loader's paint head, high half: which 256 px page it is writing.
///
/// SMB-226 read the pair out of the ROM's own carry rule at `$92DB`-`$92EB`: every call
/// does `inc $0726`, `and #$0f`, `bne`, and on the wrap zeroes `$0726` and does
/// `inc $0725`. So `$0726` counts 16 px columns inside a page and `$0725` counts pages --
/// which is the opposite of what facts row 190 said until that entry corrected it, and
/// the difference is a factor of 16 on one byte and 256 on the other.
pub const LOADER_PAGE: u16 = 0x0725;

/// The terrain loader's paint head, low half: the 16 px column inside [`LOADER_PAGE`].
pub const LOADER_COLUMN: u16 = 0x0726;

/// The camera's own page, the high byte of the pair the PPU is not given.
///
/// [`CAMERA_HIGH`] is that high byte and [`CAMERA_LOW`] the low one; this names the same
/// address from the loader's side, because the interesting quantity is `LOADER_PAGE -
/// CAMERA_PAGE`, which SMB-226 found is 1 or 2 on every frame of play and never 0.
pub const CAMERA_PAGE: u16 = CAMERA_HIGH;

/// The head's absolute 16 px column: 16 columns to a page, as [`LOADER_PAGE`] and
/// [`LOADER_COLUMN`] count them.
pub fn loader_head_column(page: u8, column_in_page: u8) -> u32 {
    u32::from(page) * 16 + u32::from(column_in_page)
}

/// How far east a planner may look on this frame, as an absolute pixel.
///
/// SMB-229 settled the column: reading the head's own column came back wrong on 9.86 % of
/// reads and it is the first dishonest column on 82 % of the frames that can tell, while
/// the column one behind it was wrong 0 times in 1 157 832 reads east of the screen. The
/// front is therefore the head's left edge, which is the right edge of the column behind
/// it -- everything strictly west of the byte the painter is working on.
///
/// The clamp is not decoration. The head has never been observed further than 384 px east
/// of the camera in 265 573 frames (SMB-226), so a pair reading further than that is a
/// page boundary, a load, or a wrong byte, and each of those is a worse map than a
/// shorter one. A caller that has no head to read passes [`crate::terrain::MAX_AHEAD`]
/// columns of camera instead, which is the widest *constant* window the census supports.
pub fn loader_front_px(page: u8, column_in_page: u8, camera: u16) -> u32 {
    let head = loader_head_column(page, column_in_page) * 16;
    head.min(u32::from(camera) + LOADER_MAX_LEAD_PX)
}

/// The farthest east the paint head has ever been seen, over 265 573 frames of 944 dumps.
pub const LOADER_MAX_LEAD_PX: u32 = 384;

/// The head minus the camera's page, which is the invariant SMB-226 used to tell the two
/// readings of the pair apart: 1 or 2 in play, 0 on no frame of play.
pub fn loader_lead_pages(page: u8, camera_page: u8) -> i16 {
    i16::from(page) - i16::from(camera_page)
}

#[cfg(test)]
mod loader_head_tests {
    use super::*;

    /// At a level load the head reads 24 columns, which is the number of columns SMB-108
    /// counted being primed at camera 0 -- the reason the pair cannot be px-in-column.
    #[test]
    fn a_load_puts_the_head_at_column_24() {
        assert_eq!(loader_head_column(1, 8), 24);
        assert_eq!(loader_front_px(1, 8, 0), 24 * 16);
    }

    /// The front is the head's left edge, so it is 16 px short of the head's column.
    #[test]
    fn the_front_is_the_head_minus_one_column() {
        for page in 0..4u8 {
            for column in 0..16u8 {
                let head = loader_head_column(page, column) * 16;
                let front = loader_front_px(page, column, 0);
                assert!(front <= head, "{page}:{column} front {front} head {head}");
            }
        }
    }

    /// No pair, however absurd, opens the whole page: the clamp is per-camera, not global.
    #[test]
    fn a_head_past_the_observed_ceiling_is_clamped_to_the_camera() {
        assert_eq!(loader_front_px(255, 15, 0), LOADER_MAX_LEAD_PX);
        assert_eq!(loader_front_px(255, 15, 1000), 1000 + LOADER_MAX_LEAD_PX);
        // A camera east of the head is impossible in play and harmless here: the front
        // never sits west of the screen's right edge by construction of the caller, which
        // takes the min with its own honest window.
        assert!(loader_front_px(0, 0, 0) == 0);
    }

    /// The invariant that settled the naming: pages, not columns, and always ahead.
    #[test]
    fn the_head_tracks_the_camera_page_by_one_or_two() {
        assert_eq!(loader_lead_pages(2, 1), 1);
        assert_eq!(loader_lead_pages(1, 1), 0);
        assert_eq!(loader_lead_pages(0, 2), -2);
    }
}
