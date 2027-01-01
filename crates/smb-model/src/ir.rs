//! The world in one language: what one frame of RAM says, and what it refuses to say.
//!
//! This is the top layer. Everything under it answers a question about one channel —
//! [`crate::profile`] a byte, [`crate::frame`] a drawn pixel, [`crate::ring`] a cell the
//! game kept, [`crate::resistance`] a step it refused — and each of those has its own
//! alphabet. A bot that reads them directly ends up holding five alphabets and one hunch
//! about how they line up, which is how a model comes to be wrong in ways nobody can
//! point at. So a bot reads [`Snapshot::observe`] instead and gets one `Snapshot`, in
//! which every claim names the byte it came from and every gap is a value with a reason
//! on it.
//!
//! Three rules, each learned from a measurement that went wrong without it:
//!
//! - **A claim names its byte.** A surface nobody can trace to an address is a bug.
//!   The census that reported 55 invisible walls merged channels and could not say
//!   which one it had read (SMB-125).
//! - **A gap is a value.** [`UnknownWhy`] sits where a claim would, so "this has not
//!   been mapped" cannot arrive wearing a wall. `blocks_side` in
//!   `crates/smb-ai/src/sketch.rs` already behaves this way, and the rule survives
//!   into this page.
//! - **A byte is named only when a store names it.** [`Mode`] and [`Float`] have
//!   names because the ROM's own stores give their values meanings. [`Body::facing`]
//!   and [`Body::allowed`] are raw bytes because nothing here has earned them names.
//!   Inherited labels are how `$0770` has been carrying four invented values in
//!   `docs/smb-facts.md`.
//!
//! **What this is not.** A reading, not a law of motion: nothing here steps a frame
//! forward. `SIM-0` in `docs/smb-world-ir.md` is where the mover's arithmetic goes, and
//! it goes there because that arithmetic has to be scored against recorded trails, which
//! a representation cannot fail at. `IR-2` is where the live planner starts reading this
//! instead of the picture. Until then this is a second opinion nobody has to answer to,
//! and it is written cheap and honest so that the expensive step is the only one left.

use crate::frame::{
    AbsBox, Carrier, LIFT_CARRY_GAP, carried_by_slot, object_box_row, rider_says_slot,
    some_box_reaches,
};
use crate::motion::{Car, MotionBytes};
use crate::profile::{
    ALLOWED, ASKED_DX, BUTTONS_P1, CAMERA_HIGH, CAMERA_LOW, ENEMY_ACTIVE, ENEMY_BOX_INDEX,
    ENEMY_FACING, ENEMY_MOTION, ENEMY_RIDER, ENEMY_STATE, ENEMY_TYPE, ENEMY_VELOCITY_HI,
    ENEMY_VELOCITY_LO, ENEMY_X_PAGE, ENEMY_X_REMAINDER, ENEMY_X_SCREEN, ENEMY_Y_PAGE,
    ENEMY_Y_REMAINDER, ENEMY_Y_SCREEN, FACING, FLOAT_STATE, FRAME_COUNTER, H_SPEED,
    LIFT_RIDER_BY_SLOT_MAX, PLAYER_BOX_INDEX, PLAYER_STATE, POWERUP, SCREEN_X, SCRIPT_STEP,
    SPEED_FRAC, V_FRAC, V_SPEED, WALL_LATCH, WORLD_FREEZE, X_PAGE, X_SCREEN, Y_PAGE, Y_SCREEN,
    is_lift_type,
};
use crate::ring::{self, FEET_X_OFFS, FEET_Y_OFF, SIDE_BACK_X_OFF, SIDE_X_OFF};
use engine_nes::NesMachine;

/// Which end of the screen a body is against, and which way a probe looks.
///
/// One type for both, because they are the same axis and the interesting fact about it is
/// that the two ends behave differently: the west end is where a cell can block him, and
/// the east end is where the placer does and no cell is involved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    /// Lower X. The camera's own edge.
    West,
    /// Higher X. Sixteen px inside the screen, and it arms no latch.
    East,
}

/// What his own mode byte says he is.
///
/// Named one value at a time, off the stores that write them, which is why the un-sighted
/// values are [`Mode::Other`] rather than four more labels: `$09`, `$0A` and `$0C` exist
/// in the ROM and have never been seen in a run (SMB-130, `docs/smb-facts.md` "Player
/// mode").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// `$00`. Not spawned: every frame that reads 0 follows a 0, a 6 or a `$0B`.
    NotSpawned,
    /// `$06`.
    Dies,
    /// `$07`.
    Travel,
    /// `$08`. The only mode that both physics and the pad reach.
    Normal,
    /// `$0B`. Dying, and still falling: `$0747` steps around the test that stops gravity.
    Dying,
    /// Anything else, kept raw rather than labelled.
    Other(u8),
}

impl Mode {
    /// The reading of the byte that the store list supports.
    pub fn of(byte: u8) -> Self {
        match byte {
            0x00 => Self::NotSpawned,
            0x06 => Self::Dies,
            0x07 => Self::Travel,
            0x08 => Self::Normal,
            0x0B => Self::Dying,
            other => Self::Other(other),
        }
    }
}

/// How he last left the ground, from `$001D`.
///
/// Not where he is. SMB-127 retracted the old "2 = walked off" label, and SMB-130 read
/// the ten stores and found `$D94A` writing 1 on a death and 0 on a grow — so this is a
/// history byte whose value depends on which caller wrote it, which is also why it is not
/// a readout of where his feet are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Float {
    /// 0. Supported.
    Supported,
    /// 1. Took off under his own power; under water, any no-floor frame.
    Jumped,
    /// 2. No floor and no jump, latched from a previous 0 or 3.
    NoFloor,
    /// 3. A pole or vine grab.
    PoleGrab,
    /// Kept raw.
    Other(u8),
}

impl Float {
    /// The four values the store list supports.
    pub fn of(byte: u8) -> Self {
        match byte {
            0 => Self::Supported,
            1 => Self::Jumped,
            2 => Self::NoFloor,
            3 => Self::PoleGrab,
            other => Self::Other(other),
        }
    }
}

/// Whether the mover is running for him at all, and whether the pad reaches it.
///
/// Three gates sit in front of the physics, and a model that folds them into one
/// mechanism gets a different wrong answer for each. The order below is the ROM's: the
/// mover tests `$0747` first and steps around the `$070E` test when it is set (SMB-130).
///
/// An earlier draft of this design took `$001D == 0` as a fourth gate and called it "in
/// control". It is not one, and SMB-130 is the entry that shows why: `$001D` is the float
/// byte above, and a *grow* writes it 0. Reading it as control would make every growing
/// frame in the game look like a frame he is standing and steering.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    /// `$0747 == 0`, `$070E == 0`, `$000E == $08`: gravity runs, the pad is read.
    InControl,
    /// `$0747 != 0`. Every other object is stopped, and he still falls.
    WorldFrozen,
    /// `$070E != 0`. The mover returns at `$BF57` without adding gravity at all.
    Scripted,
    /// `$000E` is not `$08`. He is not a normal body this frame.
    ModeGated(Mode),
}

impl Control {
    /// The three gates, in the order the mover meets them.
    pub fn of(freeze: u8, script: u8, mode: Mode) -> Self {
        if freeze != 0 {
            Self::WorldFrozen
        } else if script != 0 {
            Self::Scripted
        } else if mode != Mode::Normal {
            Self::ModeGated(mode)
        } else {
            Self::InControl
        }
    }

    /// Whether a frame like this is worth stepping.
    ///
    /// [`Control::WorldFrozen`] counts, and counts alone: he moves, so a step exists, but
    /// nothing else in the world moves with it, and a rollout that assumes a running
    /// world is a rollout about a world that is not this one.
    pub fn physics_runs(self) -> bool {
        matches!(self, Self::InControl | Self::WorldFrozen)
    }
}

/// One half of a speed, exactly as the mover reads it.
///
/// Deliberately not a number. `$0057` is in sixteenths of a pixel a frame and `$0705` is
/// the remainder below it; `$009F` and `$0433` are the same shape vertically. How to fold
/// a pair into px a frame is a law and not a read: SMB-119 took a cadence on the sideways
/// word and found the residue keeps its sign, and `docs/smb-facts.md` still carries the
/// vertical word as one no cadence has been taken on. Composing a pair here would put an
/// unfalsifiable number in the one place every caller would trust it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Speed {
    /// The byte the game adds to position, in 1/16 px a frame.
    pub byte: i8,
    /// The remainder below it, which carries into the byte and is not signed the same
    /// way.
    pub remainder: u8,
}

/// Where he is and what he holds, off the body's own bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Body {
    /// `$000E`.
    pub mode: Mode,
    /// `$001D`.
    pub float: Float,
    /// The three gates in front of the mover.
    pub control: Control,
    /// `$006D << 8 | $0086`. Not monotone: a death or a block restore moves it in a
    /// frame.
    pub x: u16,
    /// `$0086`, the byte the ROM's own probes do their column arithmetic with.
    pub probe_x: u8,
    /// `$0755`. The game's own screen X, read and never computed: it equals `x - camera`
    /// on every frame with `$000E == $08` and is stale on every frame without it
    /// (SMB-128).
    pub game_screen_x: u8,
    /// `$00B5 << 8 | $00CE`. Sixteen bits and not the eight the design sketch carried:
    /// the mover's own step is `$00B5 += sign($009F)`, so the high half is part of his
    /// position.
    pub y: u16,
    /// The sideways pair, `$0057:$0705`.
    pub side_speed: Speed,
    /// The vertical pair, `$009F:$0433`.
    pub vert_speed: Speed,
    /// `$0033`, raw. It follows the stick and not the speed, and nothing has named its
    /// values, so this page has no opinion about which way he faces.
    pub facing: u8,
    /// `$0756`, raw. "0 small, 1 big, 2 and over fire" is the reading `docs/smb-facts.md`
    /// carries; the word behind it has never been read out of the ROM, so this is a byte.
    pub power: u8,
    /// `$074A`, NES bit order (Right `$01`, B `$40`, A `$80`), which is not the harness
    /// order — the one place this layer reports the player rather than the world.
    pub pad: u8,
    /// `$0490`, raw. Bit 0 is the only bit with a measurement on it;
    /// [`Body::east_allowed`].
    pub allowed: u8,
    /// `$0499`, raw. Which row of [`crate::frame::OBJECT_BOX_TABLE`] his body is colliding
    /// with; 1 on every frame ever read of a body the game was acting on, which is why it is
    /// still a byte and not a name.
    pub box_row: u8,
}

impl Body {
    /// Read every body byte through one surface.
    pub fn read(peek: &impl Fn(u16) -> u8) -> Self {
        let mode = Mode::of(peek(PLAYER_STATE));
        Self {
            mode,
            float: Float::of(peek(FLOAT_STATE)),
            control: Control::of(peek(WORLD_FREEZE), peek(SCRIPT_STEP), mode),
            x: u16::from(peek(X_PAGE)) << 8 | u16::from(peek(X_SCREEN)),
            probe_x: peek(X_SCREEN),
            game_screen_x: peek(SCREEN_X),
            y: u16::from(peek(Y_PAGE)) << 8 | u16::from(peek(Y_SCREEN)),
            side_speed: Speed {
                byte: peek(H_SPEED) as i8,
                remainder: peek(SPEED_FRAC),
            },
            vert_speed: Speed {
                byte: peek(V_SPEED) as i8,
                remainder: peek(V_FRAC),
            },
            facing: peek(FACING),
            power: peek(POWERUP),
            pad: peek(BUTTONS_P1),
            allowed: peek(ALLOWED),
            box_row: peek(PLAYER_BOX_INDEX),
        }
    }

    /// The rectangle his body presents, at where his body is, or `None` for a row above the
    /// table.
    ///
    /// Placed the way the cartridge places every box: inset from the owner, both ends included.
    /// [`crate::frame::player_box`] is the same rectangle for a caller that has not read the
    /// byte and is content to assume row 1.
    pub fn box_at(&self) -> Option<AbsBox> {
        object_box_row(self.box_row).map(|row| row.placed(i32::from(self.x), i32::from(self.y)))
    }

    /// The top edge of whatever holds him.
    ///
    /// [`LIFT_CARRY_GAP`] rather than [`crate::frame::PLAYER_FEET_OFFSET_PIXELS`] because
    /// they are one number stated twice — a test in [`crate::frame`] fails if they drift
    /// — and the lift constant is the `u16` of the two.
    pub fn feet_y(&self) -> u16 {
        self.y + LIFT_CARRY_GAP
    }

    /// Whether the mask still allows east.
    ///
    /// The only bit of `$0490` with a measurement on it: all 47 push frames in SMB-120's
    /// census read `$fe`, one bit cleared, on a frame where what stopped him was to the
    /// east. The other three bits are reads waiting for their own census, which is why
    /// there is no matching `west_allowed`.
    pub fn east_allowed(&self) -> bool {
        self.allowed & 0x01 != 0
    }
}

/// One cell of the `$0500` buffer, addressed the way the ROM addresses it.
///
/// The address is in here because a report that cannot name one cannot be checked against
/// a dump. The block is in here because the window is 32 columns wide and aliases every
/// 512 px: a cell is *a* cell, and saying which needs the block and the wrap rather than
/// a guess at an absolute column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    /// 0 or 1: which of the two 16 x 13 halves of the window.
    pub block: u8,
    /// 0 to 15, within that half.
    pub column: u8,
    /// 0 to 12, top to bottom.
    pub row: u8,
    /// The RAM address the probe read.
    pub ram: u16,
    /// The byte it held.
    pub byte: u8,
}

impl Cell {
    /// The cell the ROM's probe addresses at `x_off`, `y_off` from his own bytes, or
    /// `None` when that row lies outside the ring — a statement about his Y, not about a
    /// wall, and the difference is the reason the return type is not `bool`.
    pub fn probe(peek: &impl Fn(u16) -> u8, x_off: u16, y_off: u16) -> Option<Self> {
        let screen_x = peek(X_SCREEN);
        let parity = u16::from(peek(X_PAGE) & 1);
        let column = ring::probe_column(screen_x, parity, x_off);
        let row = ring::probe_row(peek(Y_SCREEN), y_off)?;
        let ram = ring::cell_address(column, row);
        Some(Self {
            block: u8::try_from(column / ring::COLS).unwrap_or(u8::MAX),
            column: u8::try_from(column % ring::COLS).unwrap_or(u8::MAX),
            row: u8::try_from(row).unwrap_or(u8::MAX),
            byte: peek(ram),
            ram,
        })
    }

    /// Whether this byte carries him: `$DF9A`'s rule, exact over 8,038 standing frames.
    ///
    /// Two bytes pass it and do not hold him anyway (`$5F`/`$60`, the water of 6-2 and
    /// 7-2), so this reads "the game answers here", not "he can stand here". See
    /// [`crate::ring`].
    pub fn carries(&self) -> bool {
        ring::feet_solid(self.byte)
    }

    /// Whether this is the raw zero the ring writes where it answers nothing at all.
    pub fn is_mute(&self) -> bool {
        self.byte == 0
    }
}

/// What the tile ring says about his two foot points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Feet {
    /// The row both feet are read on.
    pub row: u8,
    /// The cell at `x + $03`.
    pub west: Cell,
    /// The cell at `x + $0C`.
    pub east: Cell,
}

impl Feet {
    /// Whether *either* foot holds him, which is the ROM's own test.
    ///
    /// `any`, not `all` — and it disagrees with the game's grounded byte in both
    /// directions, by numbers measured rather than estimated: 7 of the 8,038 frames the
    /// game called standing read air here (a body pressed into a wall corner, where the
    /// cell his east edge overlaps is solid and neither foot column is), and 1,866 frames
    /// it called airborne read held (the latched "no floor" state, which is a state and
    /// not a shape). Both are [`crate::ring::Ring::supported`]'s, quoted and not
    /// re-derived, and they are the reason [`Support`] keeps the float byte beside this.
    pub fn holds(&self) -> bool {
        self.west.carries() || self.east.carries()
    }

    /// Whether the ring is silent under both feet, which is what a lift needs it to be.
    pub fn is_mute(&self) -> bool {
        self.west.is_mute() && self.east.is_mute()
    }
}

/// What could be holding him up this frame, one entry per channel that can say so.
///
/// Two channels, not one: they answer different questions and only one of them can see a
/// lift, and since SMB-302 they can both speak on the same frame. They used to be shut
/// out of each other by construction — [`carried_by_slot`] asked the ring to be mute under
/// both feet as one of its six bytes — and that construction was the defect: the adoption
/// path at `$DBF2` writes *standing* with no ring read, so a car that happens to pass over
/// drawn ground, and any car above the ring's thirteenth row, was a ride this page denied.
///
/// The two channels still disagree about what they are answering, and the disagreement is
/// the useful part. A ring byte that is nonzero but not feet-solid (a `$5F` water cell,
/// say) is a frame where the tile channel is *not* holding him, which [`Cell::carries`]
/// says and `Carrier::tiles == Occupied` does not; [`Support::verdict`] therefore asks
/// `holds`, not `is_mute`, and reads the car only when the tiles fail to carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Support {
    /// The ring's answer. `None` is not "air": his feet row fell outside the ring.
    pub tile: Option<Feet>,
    /// The slot's answer, with the slot's name attached. A lift has a slot and no tile
    /// address, so a reader that cannot say which slot has not read one.
    pub lift: Option<Carrier>,
}

impl Support {
    /// The one verdict a caller that has to choose acts on.
    ///
    /// Tile first, and only because a caller choosing between two true answers wants the
    /// one that does not move: a car under a body the ring is also holding is a car he is
    /// not going to ride anywhere, and SMB-139's own census found 9 of 67 footing rows in
    /// exactly that shape on a leg where the car *was* the support — which is why the car
    /// is still named here rather than dropped. Read [`Support::lift`] beside this when the
    /// question is "what is under him" and not "which one do I trust".
    pub fn verdict(&self) -> Verdict {
        match self.tile {
            Some(feet) if feet.holds() => Verdict::Tile,
            tile => {
                if self.lift.is_some() {
                    Verdict::Lift
                } else if tile.is_some() {
                    Verdict::Nothing
                } else {
                    Verdict::OffField
                }
            }
        }
    }
}

/// [`Support::verdict`], as one value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// A ring cell under one foot carries him.
    Tile,
    /// An enemy slot says it is carrying him and no ring cell carries his feet. Standing
    /// on air, which is the only reason this channel exists.
    Lift,
    /// The ring can answer here and does: nothing holds him.
    Nothing,
    /// His feet row is outside the ring. Ask about his Y, not about the floor.
    OffField,
}

/// The two lift classes, which disagree about the rider byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiftClass {
    /// `$24`-`$2A`. Idles at `$FF`; a ride stores the car's own slot index.
    RiderBySlot,
    /// `$2B`/`$2C`. Idles at `$00`; a ride stores a pass flag of 1 or 2.
    RiderByFlag,
}

/// What one of the five object slots says it is, this frame.
///
/// A lift is not a tile and never will be: it lives here, is drawn as a sprite, and
/// appears in neither the nametable nor the `$0500` buffer. This array is therefore the
/// only place a floor can come from that the tile channel cannot see (SMB-123).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    /// $0796+n, the slow timer used by the stopped-enemy handler.
    pub wake_timer: u8,
    /// Bit 0 of $0491+n: overlap already handled, cleared by a separating contact check.
    pub contact_latched: bool,
    /// 0 to 4 — and for the first lift class this is what a rider byte has to equal.
    pub index: usize,
    /// `$0016+n`, the object id.
    pub kind: u8,
    /// `$000F+n`. A dead slot keeps its type and rider bytes for a frame or two, which is
    /// the over-count SMB-113 and SMB-123 both argued about; this is why the carry test
    /// reads it and why it is a guard rather than one of the six published rows.
    pub active: bool,
    /// `$001E+n`: what the handler is doing to this body, as a branch value.
    ///
    /// Not a state machine of ours: `$CA77` branches on it four times before it decides
    /// whether to call the mover at all, and `$CB89` tests bit 5 of it to choose Y over X.
    /// Read it with [`crate::motion::side_plan`], which is the ROM's branch and not a
    /// guess at one.
    pub state: u8,
    /// `$0046+n`: the direction the handler will step in for an id whose rate carries no
    /// sign. Four stampers write it and two of them disagree about the sense - see
    /// [`ENEMY_FACING`](crate::profile::ENEMY_FACING).
    pub facing: u8,
    /// `$006E+n << 8 | $0087+n`.
    pub x: u16,
    /// `$00B6+n << 8 | $00CF+n`. The high half is not decoration: a 1-3 car sat at Y 400.
    pub y: u16,
    /// `$03A2+n`, raw. Two conventions share this byte; read [`Slot::class`] before it.
    pub rider: u8,
    /// `$049A+n`, raw: which row of [`crate::frame::OBJECT_BOX_TABLE`] this slot collides
    /// with, and therefore how wide the thing in it is. 5 for both witnessed rides and 6 for
    /// the horizontal `$28`; 0 is a real 12 x 24 box, not an absence.
    pub box_row: u8,
    /// `$0058+n`: a target row on a `$25`, a rate in sixteenths of a px per frame on a
    /// `$28`/`$2A`, nothing on the rest. Raw on purpose - read [`Slot::kind`] first, because
    /// `docs/smb-facts.md` "`$0058+n` is two things by kind" is the whole warning.
    pub motion: u8,
    /// `$00A0+n`: the high half of the vertical velocity, and the ramp's phase byte on a
    /// `$28` - the one id in the family with no vertical law to need it.
    pub velocity_hi: u8,
    /// `$0434+n`: the low half of that velocity, 1/256 px per frame.
    pub velocity_lo: u8,
    /// `$0417+n`: the sub-pixel under the Y. The byte a cheap world loses first, and the
    /// reason an integer floor step is 1.51 % exact twenty frames ahead where the law is
    /// 99.99 % (SMB-170).
    pub y_remainder: u8,
    /// `$0401+n`: the sub-pixel under the X on the ids that travel sideways, and the
    /// *home row* on the id that chases one. Two things by kind, like [`Slot::motion`].
    pub x_remainder: u8,
}

impl Slot {
    /// Read one slot through a surface.
    fn read(peek: &impl Fn(u16) -> u8, index: usize) -> Self {
        Self {
            wake_timer: peek(0x0796 + index as u16),
            contact_latched: peek(0x0491 + index as u16) & 1 != 0,
            index,
            kind: peek(ENEMY_TYPE[0] + index as u16),
            active: peek(ENEMY_ACTIVE[0] + index as u16) != 0,
            state: peek(ENEMY_STATE[0] + index as u16),
            facing: peek(ENEMY_FACING[0] + index as u16),
            x: u16::from(peek(ENEMY_X_PAGE[0] + index as u16)) << 8
                | u16::from(peek(ENEMY_X_SCREEN[0] + index as u16)),
            y: u16::from(peek(ENEMY_Y_PAGE[0] + index as u16)) << 8
                | u16::from(peek(ENEMY_Y_SCREEN[0] + index as u16)),
            rider: peek(ENEMY_RIDER[0] + index as u16),
            box_row: peek(ENEMY_BOX_INDEX[0] + index as u16),
            motion: peek(ENEMY_MOTION[0] + index as u16),
            velocity_hi: peek(ENEMY_VELOCITY_HI[0] + index as u16),
            velocity_lo: peek(ENEMY_VELOCITY_LO[0] + index as u16),
            y_remainder: peek(ENEMY_Y_REMAINDER[0] + index as u16),
            x_remainder: peek(ENEMY_X_REMAINDER[0] + index as u16),
        }
    }

    /// The rectangle this slot presents, at where the slot is, or `None` for a row above the
    /// table.
    ///
    /// Placed from the slot's **absolute** X and Y. The cartridge places it from screen X
    /// (`$E252`, `$E29C`), so the two agree on the test that matters - the difference of the
    /// two bases - whenever the car and the body share an X page, and differ by exactly 256 px
    /// when they do not. The disagreement can only ever make this say *no overlap* where the
    /// game says overlap, which is the safe direction for a floor: no phantom surface appears.
    pub fn box_at(&self) -> Option<AbsBox> {
        object_box_row(self.box_row).map(|row| row.placed(i32::from(self.x), i32::from(self.y)))
    }

    /// Whether this slot holds one of the nine lift ids.
    pub fn is_lift(&self) -> bool {
        is_lift_type(self.kind)
    }

    /// The eight bytes [`crate::motion::Car`] is built from, gathered in the one place
    /// that knows the addresses.
    pub fn motion_bytes(&self) -> MotionBytes {
        MotionBytes {
            kind: self.kind,
            x: self.x,
            y: self.y,
            motion: self.motion,
            velocity_hi: self.velocity_hi,
            velocity_lo: self.velocity_lo,
            y_remainder: self.y_remainder,
            x_remainder: self.x_remainder,
        }
    }

    /// Where this car goes next, as the cartridge's own object engine would compute it.
    ///
    /// `frame_counter` is this frame's [`FRAME_COUNTER`]; the sampling offset belongs to
    /// [`Car::seed`] and is applied there once. `None` is a real answer and a named gap:
    /// an id with no read handler, which today means `$24`, the balance lift whose
    /// handler writes its partner car as well as itself.
    ///
    /// A slot that is not a lift at all still returns a `Car` for the ids the law covers,
    /// because the law is about the object engine and not about support; a caller wanting
    /// floors asks [`Slot::is_lift`] as well, the way
    /// `crates/smb-ai/src/sketch.rs`'s `lift_floors` does.
    pub fn car(&self, frame_counter: u8) -> Option<Car> {
        Car::seed(self.motion_bytes(), frame_counter)
    }

    /// Which convention this slot's rider byte is written under, or `None` if it is an
    /// enemy.
    ///
    /// This is the law "read `$0016+n` before `$03A2+n`", and it is the reason the rider
    /// byte is never exposed as a bare bool anywhere in this module.
    pub fn class(&self) -> Option<LiftClass> {
        if !self.is_lift() {
            return None;
        }
        if self.kind <= LIFT_RIDER_BY_SLOT_MAX {
            Some(LiftClass::RiderBySlot)
        } else {
            Some(LiftClass::RiderByFlag)
        }
    }

    /// What the rider byte claims, with the class read first.
    ///
    /// `Some(false)` for a non-lift, because `$03A2+n` is also used by objects that are not
    /// lifts at all and a claim from one of those means nothing.
    ///
    /// The class-2 answer is SMB-302's and it is **inferred, not witnessed**: `$DB80`
    /// stamps `$00` through that byte on every processed frame and `$DBED` stores the pass
    /// flag left in `$00` (`$DB8A` writes `$02`), so nonzero can only be a ride. SMB-129
    /// declined to answer here because no `$2B`/`$2C` has ever been seen carrying anybody,
    /// and that is still true; what changed is that refusing to answer was itself an
    /// answer, and the wrong one — a class-2 ride was invisible to every reader in this
    /// tree. Both class-blind readings are still counted in 2-4: 593 idle `$24`-`$2A`
    /// slot-frames become phantom rides if nonzero means ridden, and a witnessed 27-frame
    /// ride at 7-4 vanishes if zero means idle.
    ///
    /// This is a *claim* about one byte. The frame that actually carries him is
    /// [`carried_by_slot`], which asks five bytes and labels with a sixth.
    pub fn says_it_carries_him(&self) -> Option<bool> {
        // `class` is the guard as much as the discriminator: `Some` here means the id is one
        // of the nine, which is the only thing `rider_says_slot` needs to pick a convention.
        self.class()
            .map(|_| rider_says_slot(self.kind, self.rider, self.index))
    }

    /// Whether this slot's box overlaps a body's box: the geometry arm of the carry test, and
    /// the geometry arm only.
    ///
    /// `None` means the row byte is past the end of the table and nothing can be said. This is
    /// emphatically **not** "he is riding". The chain at `$DC41` and `$E325` asks three more
    /// things of the same frame - a body the world is not freezing, a slot that is not held
    /// back, a feet byte within five pixels of the car's top and a body that is not rising -
    /// and SMB-139 counted the arms over 2 429 alive lift-slot rows from six traces: 1 058
    /// never get past `$DC41`, 1 749 fail the boxes, 15 fail the feet byte and 1 is rising.
    /// A car that overlaps him and is not his floor is the ordinary case, not the rare one.
    ///
    /// What it answers instead is the question [`carried_by_slot`] cannot, because that
    /// conjunction is written to fire only on the frame the game is already carrying him:
    /// *where does this surface stop holding him*. Sweeping the built boxes over the corpus
    /// answers it exactly - a row-5 car and a row-1 body overlap on the X arm for
    /// `dx` in `[-29, +13]` and fail at `-30` and `+14`, which is the window SMB-138 had to
    /// fit out of 686 frames. A planner choosing a landing spot asks this about a frame nobody
    /// has recorded.
    pub fn overlaps_box(&self, his: &AbsBox) -> Option<bool> {
        match self.box_at() {
            Some(placed) => Some(placed.overlaps(his)),
            None => {
                let reaches = some_box_reaches(i32::from(self.x), i32::from(self.y), his);
                if reaches { None } else { Some(false) }
            }
        }
    }
}

/// What the world did about his last step.
///
/// One frame old, and worthless without his mode: `$000E` is what separates a wall from a
/// corpse. Of the 102 frame-pairs where the mover asked for a step and did not get one,
/// 52 were the death animation holding a stale ask (SMB-125), so [`Events::credible`] is
/// not a nicety. It is the difference between reporting 47 refusals and reporting 99.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Events {
    /// `$06FF`, the sideways step the mover asked for. Raw: it is a signed step in play
    /// and a stale one in a death, and the law that reads it compares it against
    /// `$0057:$0705`.
    pub asked_dx: u8,
    /// `$0785`, the wall latch. A latch and not a contact: one arm lasts 16 frames, and a
    /// held push re-arms it, so 321 frames can share one contact.
    pub wall_latch: u8,
    /// Whether these bytes describe a body the world is acting on: `$000E == $08`.
    pub credible: bool,
}

impl Events {
    /// The two event bytes, and the mode that decides whether they mean anything.
    fn read(peek: &impl Fn(u16) -> u8) -> Self {
        Self {
            asked_dx: peek(ASKED_DX),
            wall_latch: peek(WALL_LATCH),
            credible: Mode::of(peek(PLAYER_STATE)) == Mode::Normal,
        }
    }
}

/// The part of the screen he is allowed to be on, in absolute pixels, both ends included.
///
/// 240 px wide, not 256, and neither end is a wall. The placer at `$B000` runs every
/// frame: at the west end it stores `X := camera`, near the east end `X := right_edge -
/// $10`, and it takes his walk velocity with it. It arms no `$0785` latch and clears no
/// `$0490` bit, so no ring or event rule in this repository can ever report it. A grid of
/// solid and empty cells has nowhere to put a body held at screen X 239 for 160 frames
/// while every byte the mover uses reads as a walk (SMB-128).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Band {
    /// The camera's own X: the west end, where `X <= camera` is replaced by `camera`.
    pub lo: u16,
    /// `right_edge - 16`: the east end, 16 px inside the screen.
    pub hi: u16,
}

impl Band {
    /// Whether a stored X is the mark of a clamp.
    ///
    /// Past tense, on purpose. The placer runs after the mover and stores the clamped X,
    /// so reading X at `hi` is the mark one left, not a prediction of the next.
    /// Predicting needs the destination X, which is `SIM` work.
    pub fn clamped_at(&self, x: u16) -> Option<Edge> {
        if x >= self.hi {
            Some(Edge::East)
        } else if x <= self.lo {
            Some(Edge::West)
        } else {
            None
        }
    }
}

/// Why this page refuses, as a value a planner can read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnknownWhy {
    /// No atlas and no ring has ever been read for this area.
    UnmappedLevel,
    /// Past the 512 px window the ring covers, which is also what triggers spawns.
    OffCamera,
    /// A lift has no future: the best cheap predictor of a car's next cell scored 73 %,
    /// and a 20-frame constant-velocity extrapolation missed it by 23 px (SMB-123).
    LiftFuture,
    /// Nobody has measured the byte that would answer it. Killability is the standing
    /// case.
    UnmeasuredKind,
    /// A law read out of the ROM and never scored against a run. The west side probe is
    /// the standing case: SMB-125 derived the mirror of the east rest law and has yet to
    /// re-measure it on a leg of its own.
    UnmeasuredLaw,
    /// The exit has no decoded pixel, so nothing here can rank a route by distance.
    NoGoalPixel,
    /// Wall jump, bounce, duck, flagpole: not modelled, typed rather than approximated.
    UnmodelledMotion,
    /// A body the world is holding rather than placing: at the east clamp, or falling
    /// past the end of the world (SMB-128), or with his feet row below the field
    /// (SMB-121).
    OffWorld,
    /// No physics, or not the usual physics: `$000E` not `$08`, or the script at `$070E`,
    /// or the freeze at `$0747`.
    ModeGated,
}

/// A refusal, with a line about the frame it is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Blank {
    /// Which kind of not-knowing.
    pub why: UnknownWhy,
    /// So a report reads as a sentence and not as an enum.
    pub about: &'static str,
}

/// What this reader refuses about *every* frame, so a caller can be told once.
///
/// These are not observations of a run; they are the shape of the reader. They sit beside
/// [`UnknownWhy`] and not inside a snapshot because a per-frame list that never changes
/// is noise, and because a caller deciding what it cannot plan needs them before it has a
/// frame.
pub const STANDING_BLANKS: [Blank; 5] = [
    Blank {
        why: UnknownWhy::NoGoalPixel,
        about: "no level's exit pixel has ever been decoded, so nothing here ranks a route",
    },
    Blank {
        why: UnknownWhy::UnmeasuredKind,
        about: "killability has no byte, so no body here knows whether he can be jumped on",
    },
    Blank {
        why: UnknownWhy::UnmodelledMotion,
        about: "wall jump, bounce, duck and flagpole are not modelled",
    },
    Blank {
        why: UnknownWhy::OffCamera,
        about: "the ring is a 512 px window that aliases every 32 columns",
    },
    Blank {
        why: UnknownWhy::UnmeasuredLaw,
        about: "the west side-probe law is derived and has never been scored on a leg",
    },
];

/// One side probe's cell, and which way it was looking.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SideCell {
    /// Which way.
    pub edge: Edge,
    /// The offset from his X that the ROM's probe slot used.
    pub x_off: u16,
    /// The offset from his Y.
    pub y_off: u16,
    /// The cell it read.
    pub cell: Cell,
}

/// The body row every side probe reads, and the extra row a body that is not small adds.
///
/// `y + $18` and `y + $08`, with `x + $02` west and `x + $0D` east: SMB-125's side-probe
/// row, which is also where `ring::SIDE_BACK_X_OFF` and `ring::SIDE_X_OFF` come from.
const SIDE_ROW_BASE: u16 = 0x18;
const SIDE_ROW_TALL: u16 = 0x08;

/// What the world says about where he is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct World {
    /// `$071A << 8 | $071C`. Both bytes or neither: the high one is 1 on 963 of 13 164
    /// frames, so a one-byte camera is 256 px wrong about 7 % of the time. The two bytes
    /// are not adjacent, and `$AFDA lda $071a / $AFDF adc #0` is what makes the high one
    /// a byte at all.
    pub camera: u16,
    /// `camera + 255`, **derived**. `$B038` is the only writer of `$071B:$071D` and it
    /// stores exactly this sum, so reading those bytes and computing them are the same
    /// claim — and a snapshot that held both could disagree with itself.
    pub right_edge: u16,
    /// The band the placer lets him stand on.
    pub band: Band,
    /// Whether his stored X is the mark of a clamp, and which end made it.
    pub clamp: Option<Edge>,
    /// What could hold him, one entry per channel.
    pub support: Support,
    /// The side probes at his body rows, which is where a wall gets answered.
    ///
    /// Read at *his* X. Blockage is about the cell at the destination of a step, and
    /// asking these about a step he has not taken is the law SMB-126 scored, not this
    /// page's job.
    pub side: Vec<SideCell>,
    /// `$0009`, the frame counter as this frame named it.
    ///
    /// Kept because two object laws gate on it - a `$28`'s magnitude changes on
    /// `$0009 & 3 == 0` and an idle `$25` sinks on `$0009 & 7 == 0` - and because the
    /// value a dump holds is one frame behind the value the mover of that frame used. That
    /// offset is [`Car::seed`]'s to apply, so nothing else should add one to this.
    pub frame_counter: u8,
    /// The five object slots, alive or not.
    pub slots: [Slot; 5],
    /// The reserved sixth slot can also hold a springboard.
    pub reserved_slot: Slot,
    /// The nine miscellaneous slots, including held and flying hammers. Their
    /// stored collision boxes belong to the preceding object pass.
    pub projectiles: crate::projectile::Field,
    /// The freeze and immunity timers used by projectile contact.
    pub protection: crate::projectile::Protection,
    /// Hammer Bro decisions, timers and the shared random shift register.
    pub hammer_bros: crate::hammer_bro::State,
    /// Observed cannon records and their selection clock; future terrain records are not inferred.
    pub cannons: crate::cannon::State,
    /// Background task timing, including the ordinary enemy-birth gate.
    pub paint: crate::paint::State,
    /// The background stream has its own cursor and can create pipe occupants.
    pub layout: crate::layout::State,
    /// Player head gates, bumped blocks and their pending terrain writes.
    pub blocks: crate::blocks::State,
    /// Spring compression and launch shared by player and kind-$32 slots.
    pub spring: crate::spring::State,
    /// What the last frame did about him.
    pub events: Events,
    /// What this frame refuses, and why.
    pub blank: Vec<Blank>,
}

impl World {
    /// Read the world beside a body already read from the same surface.
    pub fn read(peek: &impl Fn(u16) -> u8, body: &Body) -> Self {
        let camera = u16::from(peek(CAMERA_HIGH)) << 8 | u16::from(peek(CAMERA_LOW));
        let right_edge = camera + 255;
        let band = Band {
            lo: camera,
            hi: right_edge - 16,
        };
        let tile = match (
            Cell::probe(peek, FEET_X_OFFS[0], FEET_Y_OFF),
            Cell::probe(peek, FEET_X_OFFS[1], FEET_Y_OFF),
        ) {
            (Some(west), Some(east)) => Some(Feet {
                row: west.row,
                west,
                east,
            }),
            _ => None,
        };
        let support = Support {
            tile,
            lift: carried_by_slot(peek),
        };
        let frame_counter = peek(FRAME_COUNTER);
        let rows: [u16; 2] = [SIDE_ROW_BASE, SIDE_ROW_TALL];
        let rows = if body.power == 0 {
            &rows[..1]
        } else {
            &rows[..]
        };
        let mut side = Vec::new();
        for (edge, x_off) in [(Edge::West, SIDE_BACK_X_OFF), (Edge::East, SIDE_X_OFF)] {
            for y_off in rows {
                if let Some(cell) = Cell::probe(peek, x_off, *y_off) {
                    side.push(SideCell {
                        edge,
                        x_off,
                        y_off: *y_off,
                        cell,
                    });
                }
            }
        }
        let mut blank = Vec::new();
        match body.control {
            Control::InControl => {}
            Control::WorldFrozen => blank.push(Blank {
                why: UnknownWhy::ModeGated,
                about: "$0747 is set: every other object is stopped while he falls",
            }),
            Control::Scripted => blank.push(Blank {
                why: UnknownWhy::ModeGated,
                about: "$070E is set: the mover returns without adding gravity at all",
            }),
            Control::ModeGated(_) => blank.push(Blank {
                why: UnknownWhy::ModeGated,
                about: "$000E is not $08: he is not a normal body this frame",
            }),
        }
        if support.verdict() == Verdict::OffField {
            blank.push(Blank {
                why: UnknownWhy::OffWorld,
                about: "his feet row is outside the ring, which is a fact about his Y",
            });
        }
        if support.lift.is_some() {
            blank.push(Blank {
                why: UnknownWhy::LiftFuture,
                about: "the slot that holds him says nothing about where it will be",
            });
        }
        if band.clamped_at(body.x) == Some(Edge::East) {
            blank.push(Blank {
                why: UnknownWhy::OffWorld,
                about: "he is at the east clamp, where the placer holds a body with no cell",
            });
        }
        Self {
            camera,
            right_edge,
            band,
            clamp: band.clamped_at(body.x),
            support,
            side,
            frame_counter,
            slots: std::array::from_fn(|index| Slot::read(peek, index)),
            reserved_slot: Slot::read(peek, 5),
            projectiles: crate::projectile::Field::read(peek),
            protection: crate::projectile::Protection::read(peek),
            hammer_bros: crate::hammer_bro::State::read(peek),
            cannons: crate::cannon::State::read(peek),
            paint: crate::paint::State::read(peek),
            layout: crate::layout::State::read(peek),
            blocks: crate::blocks::State::read(peek),
            spring: crate::spring::State::read(peek),
            events: Events::read(peek),
            blank,
        }
    }

    /// Which slot claims it carries him, by rider byte alone.
    ///
    /// Weaker than [`World::support`]'s lift arm, which is the six-byte conjunction. It
    /// exists so a caller can ask what the slots *say* even on a frame the conjunction
    /// refuses, which is how a phantom ride gets noticed instead of published.
    pub fn slot_claiming_him(&self) -> Option<&Slot> {
        self.slots
            .iter()
            .find(|slot| slot.active && slot.says_it_carries_him() == Some(true))
    }
}

/// One frame, in the one language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    /// The body.
    pub body: Body,
    /// Everything else.
    pub world: World,
}

impl Snapshot {
    /// Read a frame through any RAM surface, so a recorded dump and a running machine are
    /// one call. Nothing here needs the emulator, which is what makes the perception
    /// gates of `docs/smb-world-ir.md` half A cost seconds rather than runs.
    pub fn observe(peek: impl Fn(u16) -> u8) -> Self {
        let body = Body::read(&peek);
        let world = World::read(&peek, &body);
        Self { body, world }
    }

    /// [`Snapshot::observe`] over a running machine. Side-effect free, so it can run
    /// every frame of a bot's turn.
    pub fn observe_on(machine: &NesMachine) -> Self {
        Self::observe(|address| machine.bus().peek(address))
    }

    /// Whether anything at all holds him this frame.
    pub fn supported(&self) -> bool {
        matches!(self.world.support.verdict(), Verdict::Tile | Verdict::Lift)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::{
        ALLOWED, ASKED_DX, CAMERA_HIGH, CAMERA_LOW, ENEMY_ACTIVE, ENEMY_BOX_INDEX, ENEMY_RIDER,
        ENEMY_TYPE, ENEMY_X_PAGE, ENEMY_X_SCREEN, ENEMY_Y_PAGE, ENEMY_Y_SCREEN, FLOAT_STATE,
        PLAYER_BOX_INDEX, PLAYER_STATE, POWERUP, SCREEN_X, SCRIPT_STEP, STATE_DYING, STATE_GROWING,
        STATE_NORMAL, WORLD_FREEZE, X_PAGE, X_SCREEN, Y_PAGE, Y_SCREEN,
    };

    /// His feet cells at `standing()`'s X, hand-computed rather than derived from the
    /// code.
    ///
    /// X page 5, screen X `$64`. Page 5 is **odd**, so the block select is the second
    /// block: `probe_column` gives `$67 >> 4` = 6 and `$70 >> 4` = 7 within block 1, and
    /// row 7 sits at `7 * $10`. The two bytes are therefore `$0500 + 208 + 118` and
    /// `$0500 + 208 + 119`. Spelled out on purpose: a test that computed these with
    /// [`ring::cell_address`] would pass whatever that function did, and the address is
    /// the claim this module promises a caller can check against a dump.
    const WEST_FEET: u16 = 0x0646;
    const EAST_FEET: u16 = 0x0647;

    /// The even-page twin of [`WEST_FEET`]: page 4 puts the same column and row in the
    /// first block, 208 bytes earlier. The pair together is the block-select law.
    const WEST_FEET_EVEN_PAGE: u16 = 0x0576;

    /// A body standing on a row the ring answers, on air, with nothing else in RAM.
    ///
    /// Zeroed RAM is not a false claim here: every byte this module reads has some value,
    /// and what a test needs is one difference per row rather than a fixture that happens
    /// to be right. `X $0564, Y $0170` puts his feet on row 7, columns 6 and 7 — the two
    /// feet land in *different* columns at this X, which is what makes a test of `any` vs
    /// `all` mean something.
    fn standing() -> Vec<u8> {
        let mut ram = vec![0u8; 0x0800];
        ram[PLAYER_STATE as usize] = STATE_NORMAL;
        ram[X_PAGE as usize] = 5;
        ram[X_SCREEN as usize] = 0x64;
        ram[Y_PAGE as usize] = 1;
        ram[Y_SCREEN as usize] = 0x70;
        ram[ALLOWED as usize] = 0xff;
        // A camera, because he is standing 100 px into the screen and a reader that left it
        // at 0 would be right to report him at the east clamp instead of on a floor.
        ram[CAMERA_HIGH as usize] = 5;
        ram[CAMERA_LOW as usize] = 0x00;
        ram
    }

    /// `standing()` with a car under him: the 1-3 witness of SMB-123, slot #3 and `$28`.
    ///
    /// Car Y 400, his Y 368, so the gap is the 32 px the tile law also uses, and both
    /// feet cells stay raw zero — which is the whole point of the frame.
    fn riding() -> Vec<u8> {
        let mut ram = standing();
        ram[ENEMY_ACTIVE[3] as usize] = 1;
        ram[ENEMY_TYPE[3] as usize] = 0x28;
        ram[ENEMY_RIDER[3] as usize] = 3;
        ram[ENEMY_X_PAGE[3] as usize] = 5;
        ram[ENEMY_X_SCREEN[3] as usize] = 0xC0;
        ram[ENEMY_Y_PAGE[3] as usize] = 1;
        ram[ENEMY_Y_SCREEN[3] as usize] = 0x90;
        ram
    }

    /// A floor under both feet, read as two named cells rather than as a bool.
    #[test]
    fn a_tile_floor_names_both_cells() {
        let mut ram = standing();
        ram[WEST_FEET as usize] = 0x54;
        ram[EAST_FEET as usize] = 0x54;
        let snap = Snapshot::observe(|a| ram[usize::from(a)]);
        let feet = snap.world.support.tile.expect("row 7 is inside the ring");
        assert_eq!(feet.row, 7, "row 7 is where Y $70 + $20 lands");
        assert_eq!(
            (feet.west.ram, feet.west.byte, feet.west.column),
            (WEST_FEET, 0x54, 6)
        );
        assert_eq!(
            (feet.east.ram, feet.east.byte, feet.east.column),
            (EAST_FEET, 0x54, 7)
        );
        assert_eq!((feet.west.block, feet.east.block), (1, 1), "page 5 is odd");
        assert!(feet.holds() && snap.supported());
        assert_eq!(snap.world.support.verdict(), Verdict::Tile);
        assert!(
            snap.world.blank.is_empty(),
            "a plain standing frame refuses nothing"
        );
    }

    /// An even X page selects the *other* 16-column half, 208 bytes earlier.
    ///
    /// `standing()` is on an odd page; this is the same body on page 4, where the same
    /// column and row answer 208 bytes lower. A reader that folded the block into the
    /// column reads a cell in the wrong half and still gets a byte back.
    #[test]
    fn an_even_page_moves_the_cell_to_the_first_block() {
        let mut ram = standing();
        ram[X_PAGE as usize] = 4;
        ram[WEST_FEET_EVEN_PAGE as usize] = 0x54;
        let snap = Snapshot::observe(|a| ram[usize::from(a)]);
        let feet = snap.world.support.tile.expect("row 7 is inside the ring");
        assert_eq!((feet.west.block, feet.west.column), (0, 6));
        assert_eq!(feet.west.ram, WEST_FEET_EVEN_PAGE);
        assert!(feet.holds(), "the first block is read, not skipped");
    }

    /// Air under both feet with no slot is [`Verdict::Nothing`] — an answer, not a gap.
    #[test]
    fn air_under_both_feet_is_an_answer() {
        let ram = standing();
        let snap = Snapshot::observe(|a| ram[usize::from(a)]);
        assert!(
            snap.world.support.tile.is_some(),
            "the ring can answer row 7"
        );
        assert!(!snap.world.support.tile.expect("just checked").holds());
        assert_eq!(snap.world.support.verdict(), Verdict::Nothing);
        assert!(!snap.supported());
        assert!(snap.world.blank.is_empty(), "nothing here is unmapped");
    }

    /// One foot on solid and one on air still holds: the ROM's test is `any`.
    ///
    /// Written as the half-ledge case, because that is the shape that made the census
    /// wrong: sampling one pixel at his left edge misses a landing where only his front
    /// half is over the ledge.
    #[test]
    fn half_a_ledge_still_holds_him() {
        for (label, cell) in [("west", WEST_FEET), ("east", EAST_FEET)] {
            let mut ram = standing();
            ram[cell as usize] = 0x54;
            let snap = Snapshot::observe(|a| ram[usize::from(a)]);
            assert_eq!(
                snap.world.support.verdict(),
                Verdict::Tile,
                "only the {label} foot is over the ledge"
            );
        }
    }

    /// A feet row outside the ring is [`Verdict::OffField`], never [`Verdict::Nothing`].
    ///
    /// Y screen `$F0`: `probe_row` underflows and the ring cannot answer, which is a fact
    /// about his Y and not about a floor. Collapsing the two is how a fall past the end
    /// of the world becomes "there is no floor here" — and note the side probes go quiet
    /// too.
    #[test]
    fn a_row_below_the_field_is_not_air() {
        let mut ram = standing();
        ram[Y_SCREEN as usize] = 0xF0;
        let snap = Snapshot::observe(|a| ram[usize::from(a)]);
        assert!(snap.world.support.tile.is_none());
        assert_eq!(snap.world.support.verdict(), Verdict::OffField);
        assert!(snap.world.side.is_empty(), "his body rows fall outside too");
        assert!(
            snap.world
                .blank
                .iter()
                .any(|b| b.why == UnknownWhy::OffWorld),
            "the gap has to arrive as a value: {:?}",
            snap.world.blank
        );
    }

    /// The 1-3 ride: the tiles are mute, a slot claims him, and the verdict is a lift.
    ///
    /// This is the frame no nametable and no `$0500` rule can ever show — support that is
    /// in neither the picture nor the table — so it is also the frame that has to carry a
    /// [`UnknownWhy::LiftFuture`] with it.
    #[test]
    fn a_ride_reads_as_a_lift_with_the_tiles_mute() {
        let ram = riding();
        let snap = Snapshot::observe(|a| ram[usize::from(a)]);
        let feet = snap.world.support.tile.expect("row 7 is inside the ring");
        assert!(
            feet.is_mute(),
            "both feet cells must be raw zero, not merely not solid"
        );
        let car = snap.world.support.lift.expect("slot #3 carries him");
        assert_eq!(
            (car.slot, car.kind, car.absolute_x, car.car_y),
            (3, 0x28, 1472, 400)
        );
        assert_eq!(snap.world.support.verdict(), Verdict::Lift);
        assert!(snap.supported(), "standing on air is still being supported");
        let claim = snap
            .world
            .slot_claiming_him()
            .expect("the rider byte names slot 3");
        assert_eq!(claim.index, 3);
        assert_eq!(claim.class(), Some(LiftClass::RiderBySlot));
        assert_eq!(claim.says_it_carries_him(), Some(true));
        assert!(
            snap.world
                .blank
                .iter()
                .any(|b| b.why == UnknownWhy::LiftFuture)
        );
    }

    /// A class-2 car answers the rider byte by its pass flag, and slot 0 is the case the
    /// first class's law got backwards.
    ///
    /// The answer is **inferred and not witnessed** — see [`crate::ir::Slot::says_it_carries_him`]
    /// for the ROM read behind it and for the fact that no `$2B`/`$2C` has been seen carrying
    /// anybody yet. What is witnessed is the other half: 0 of 472 class-2 slot-frames in
    /// 2-4 read `rider == slot`, so the law this replaces was silent on every one of them.
    #[test]
    fn a_class_2_slot_reads_the_pass_flag_and_not_the_slot() {
        let mut ram = riding();
        ram[ENEMY_TYPE[3] as usize] = 0x2B;
        let snap = Snapshot::observe(|a| ram[usize::from(a)]);
        let slot = &snap.world.slots[3];
        assert!(slot.is_lift());
        assert_eq!(slot.class(), Some(LiftClass::RiderByFlag));
        assert_eq!(
            slot.says_it_carries_him(),
            Some(true),
            "the witness byte is `$03`, which for this class is a pass flag and not slot 3"
        );
        assert_eq!(
            snap.world.slot_claiming_him().map(|claim| claim.index),
            Some(3),
            "a class-2 car that says it carries him has to be findable"
        );

        // The idle stamp. `$DB80` writes `$00` through this byte every processed frame, so a
        // zero is the absence of a ride -- and in slot 0 that is exactly the value the old
        // `== slot` law read as a ride.
        ram[ENEMY_RIDER[3] as usize] = 0;
        let idle = Snapshot::observe(|a| ram[usize::from(a)]);
        assert_eq!(
            idle.world.slots[3].says_it_carries_him(),
            Some(false),
            "$00 is this class's idle stamp, not a claim"
        );
        assert_eq!(
            idle.world.slots[0].class(),
            None,
            "an empty slot is not a lift either"
        );
        assert_eq!(idle.world.slot_claiming_him(), None);
    }

    /// The right edge is derived, and the derivation carries.
    ///
    /// Camera `$01FF` is the case a one-byte reader loses: the edge is `$02FE`, not
    /// `$FE`, and the band's east end is 16 px inside that.
    #[test]
    fn the_right_edge_is_derived_and_carries() {
        let mut ram = standing();
        ram[CAMERA_HIGH as usize] = 1;
        ram[CAMERA_LOW as usize] = 0xFF;
        let snap = Snapshot::observe(|a| ram[usize::from(a)]);
        assert_eq!(snap.world.camera, 0x01FF);
        assert_eq!(snap.world.right_edge, 0x02FE);
        assert_eq!(snap.world.band.lo, 0x01FF);
        assert_eq!(snap.world.band.hi, 0x02EE);
        assert_eq!(snap.world.right_edge, snap.world.camera + 255);
    }

    /// The clamp reads at the mark the placer stores, and not one px inside it.
    #[test]
    fn the_band_clamps_at_its_marks_and_not_inside_them() {
        for (page, screen, want) in [
            (2u8, 0xEEu8, Some(Edge::East)),
            (2, 0xED, None),
            (1, 0xFF, Some(Edge::West)),
            (2, 0x00, None),
        ] {
            let mut ram = standing();
            ram[CAMERA_HIGH as usize] = 1;
            ram[CAMERA_LOW as usize] = 0xFF;
            ram[X_PAGE as usize] = page;
            ram[X_SCREEN as usize] = screen;
            let snap = Snapshot::observe(|a| ram[usize::from(a)]);
            assert_eq!(snap.world.clamp, want, "X $0{page:02X}{screen:02X}");
        }
    }

    /// A frame with nobody on him still reports a west mark, and the mode says so.
    ///
    /// Found in the census rather than in a fixture: 1 049 of the corpus's 1 352 west
    /// marks sit on frames whose `$000E` is 0, where X 0 against a camera of 0 *is*
    /// the band's west mark and there is no body there to be clamped. `clamped_at` is
    /// a geometric predicate and stays one -- a mark is a fact about a stored X. The
    /// mode byte is what tells a caller the mark is about somebody, and the frame
    /// refuses itself, so a report that reads the refusals cannot count it as one.
    #[test]
    fn an_unspawned_frame_marks_the_band_and_names_its_mode() {
        let ram = vec![0u8; 0x0800];
        let snap = Snapshot::observe(|a| ram[usize::from(a)]);
        assert_eq!((snap.world.camera, snap.body.x), (0, 0));
        assert_eq!(
            snap.world.clamp,
            Some(Edge::West),
            "X 0 is at or west of camera 0"
        );
        assert_eq!(snap.body.mode, Mode::NotSpawned);
        assert_eq!(snap.body.control, Control::ModeGated(Mode::NotSpawned));
        assert!(!snap.supported(), "raw zero cells hold nobody up");
        assert!(
            snap.world
                .blank
                .iter()
                .any(|blank| blank.why == UnknownWhy::ModeGated),
            "the frame carries its own reason not to be counted"
        );
    }

    /// The three gates keep the ROM's order: freeze, then script, then mode.
    ///
    /// Folded into one mechanism each of the three produces a different wrong answer, so
    /// the order is the thing being pinned, not the labels.
    #[test]
    fn the_gates_keep_their_order() {
        assert_eq!(Control::of(1, 1, Mode::Dies), Control::WorldFrozen);
        assert_eq!(Control::of(0, 1, Mode::Dies), Control::Scripted);
        assert_eq!(
            Control::of(0, 0, Mode::Dies),
            Control::ModeGated(Mode::Dies),
            "the freeze and the script both let the mode through when they are clear"
        );
        assert_eq!(Control::of(0, 0, Mode::Normal), Control::InControl);
        assert!(Control::InControl.physics_runs());
        assert!(
            Control::WorldFrozen.physics_runs(),
            "he moves while the world is stopped, so a step does exist"
        );
        assert!(!Control::Scripted.physics_runs());
        assert!(!Control::ModeGated(Mode::Dies).physics_runs());
    }

    /// `$001D` is history, not a gate — the clause an earlier draft carried and SMB-130
    /// cut.
    ///
    /// Two frames differing only in the float byte read the same control, because a
    /// *grow* writes 0 there and reading it as control would call every growing frame a
    /// standing, steerable one.
    #[test]
    fn the_float_byte_gates_nothing() {
        for (float, label) in [
            (0u8, "grounded"),
            (1, "jumped"),
            (2, "no floor"),
            (3, "pole"),
        ] {
            let mut ram = standing();
            ram[WEST_FEET as usize] = 0x54;
            ram[EAST_FEET as usize] = 0x54;
            ram[FLOAT_STATE as usize] = float;
            let snap = Snapshot::observe(|a| ram[usize::from(a)]);
            assert_eq!(
                snap.body.control,
                Control::InControl,
                "float {label} is not a gate"
            );
            assert_eq!(
                snap.world.blank,
                Vec::new(),
                "{label} is not a refusal either"
            );
        }
    }

    /// His screen X is the game's byte, not a subtraction the reader performs.
    ///
    /// X `$0564` in front of a camera at `$0500` subtracts to `$64`, but the byte says
    /// `$7E` — a frame the game would never show (SMB-128: the two agree on all 12 108
    /// spawned frames) and the only shape that tells the two readings apart. What is
    /// pinned is which one the snapshot reports, so there is no second copy that could
    /// disagree.
    #[test]
    fn screen_x_is_the_byte_and_not_the_subtraction() {
        let mut ram = standing();
        ram[SCREEN_X as usize] = 0x7E;
        let snap = Snapshot::observe(|a| ram[usize::from(a)]);
        assert_eq!(snap.body.x, 0x0564);
        assert_eq!(snap.body.game_screen_x, 0x7E);
        assert_ne!(
            snap.body.game_screen_x,
            (snap.body.x - snap.world.camera) as u8
        );
    }

    /// A body that is not small adds a second side row, and small reads one.
    ///
    /// `$0756` is raw here, so the law pinned is the *shape*: one row at power 0, two at
    /// any other value, and the two rows are `y + $18` and `y + $08` — rows 6 and 5 at
    /// his Y.
    #[test]
    fn a_bigger_body_reads_two_side_rows() {
        for (power, want) in [(0u8, vec![6u8]), (1, vec![6, 5]), (2, vec![6, 5])] {
            let mut ram = standing();
            ram[POWERUP as usize] = power;
            let snap = Snapshot::observe(|a| ram[usize::from(a)]);
            let west: Vec<u8> = snap
                .world
                .side
                .iter()
                .filter(|c| c.edge == Edge::West)
                .map(|c| c.cell.row)
                .collect();
            assert_eq!(west, want, "power {power}");
            assert_eq!(
                snap.world.side.len(),
                want.len() * 2,
                "both edges, same rows"
            );
        }
    }

    /// A dying frame reports its event bytes and refuses to be believed about them.
    ///
    /// 52 of the 102 asked-and-refused pairs were this: the animation holding a stale
    /// ask. The bytes stay raw, because the law that reads them compares them against the
    /// speed.
    #[test]
    fn a_dying_frame_reports_and_is_not_credible() {
        let mut ram = standing();
        ram[PLAYER_STATE as usize] = STATE_DYING;
        ram[ASKED_DX as usize] = 0xF0;
        ram[WALL_LATCH as usize] = 0x10;
        let snap = Snapshot::observe(|a| ram[usize::from(a)]);
        assert_eq!(snap.body.mode, Mode::Dying);
        assert_eq!(snap.body.control, Control::ModeGated(Mode::Dying));
        assert_eq!(snap.world.events.asked_dx, 0xF0, "raw, not zeroed");
        assert_eq!(snap.world.events.wall_latch, 0x10);
        assert!(!snap.world.events.credible);
        assert!(
            snap.world
                .blank
                .iter()
                .any(|b| b.why == UnknownWhy::ModeGated)
        );
    }

    /// The mode byte is named one value at a time, and the unsighted ones stay raw.
    ///
    /// `$09` has a name in the ROM (`STATE_GROWING`) and has never been sighted in a run,
    /// so this module has no label for it: a name earned by the ROM and not by a frame is
    /// exactly the inheritance this page refuses.
    #[test]
    fn unsighted_modes_stay_raw() {
        assert_eq!(Mode::of(STATE_NORMAL), Mode::Normal);
        assert_eq!(Mode::of(STATE_GROWING), Mode::Other(0x09));
        assert_eq!(Mode::of(0x0C), Mode::Other(0x0C));
        assert!(!Mode::of(0x09).eq(&Mode::Normal));
    }

    /// The gates are read from the bytes the ROM names, in the order it meets them.
    #[test]
    fn the_world_gates_come_from_their_own_bytes() {
        let mut ram = standing();
        ram[WORLD_FREEZE as usize] = 1;
        ram[SCRIPT_STEP as usize] = 2;
        let snap = Snapshot::observe(|a| ram[usize::from(a)]);
        assert_eq!(snap.body.control, Control::WorldFrozen, "$0747 goes first");
        ram[WORLD_FREEZE as usize] = 0;
        let snap = Snapshot::observe(|a| ram[usize::from(a)]);
        assert_eq!(snap.body.control, Control::Scripted);
    }

    /// What this reader refuses always, and nothing that belongs to a single frame.
    ///
    /// The standing list is the shape of the reader, so a per-frame gap such as
    /// [`UnknownWhy::LiftFuture`] must not leak into it: a caller reads this before it
    /// has a frame, and a list that changes with the frame cannot be read that way.
    #[test]
    fn the_standing_blanks_are_the_published_five() {
        let why: Vec<UnknownWhy> = STANDING_BLANKS.iter().map(|b| b.why).collect();
        assert_eq!(
            why,
            vec![
                UnknownWhy::NoGoalPixel,
                UnknownWhy::UnmeasuredKind,
                UnknownWhy::UnmodelledMotion,
                UnknownWhy::OffCamera,
                UnknownWhy::UnmeasuredLaw,
            ]
        );
        assert!(!why.contains(&UnknownWhy::LiftFuture));
        for blank in STANDING_BLANKS {
            assert!(blank.about.split_whitespace().count() > 5, "{blank:?}");
        }
    }

    /// A frame built to the numbers Bohr read off the executed carry test for the two edge
    /// frames of the 6-3 ride, with both bodies on **X page 0** so the absolute X this crate
    /// places boxes from equals the screen X the cartridge places them from. `f181` is the
    /// last frame he is caught, at `dx = +13`; `f810` is the first frame he is not, at
    /// `dx = -30`. Page 0 is not a dodge: the two conventions differ by exactly 256 px and
    /// the test compares the two boxes, so only a page *change* between them could matter.
    fn specimen(his_x: u16, his_y: u16, car_x: u16, car_y: u16, box_row: u8) -> Vec<u8> {
        let mut ram = vec![0u8; 0x0800];
        ram[PLAYER_STATE as usize] = STATE_NORMAL;
        ram[PLAYER_BOX_INDEX as usize] = 1;
        ram[X_PAGE as usize] = (his_x >> 8) as u8;
        ram[X_SCREEN as usize] = his_x as u8;
        ram[Y_PAGE as usize] = (his_y >> 8) as u8;
        ram[Y_SCREEN as usize] = his_y as u8;
        ram[ENEMY_ACTIVE[3] as usize] = 1;
        ram[ENEMY_TYPE[3] as usize] = 0x25;
        ram[ENEMY_BOX_INDEX[3] as usize] = box_row;
        ram[ENEMY_X_PAGE[3] as usize] = (car_x >> 8) as u8;
        ram[ENEMY_X_SCREEN[3] as usize] = car_x as u8;
        ram[ENEMY_Y_PAGE[3] as usize] = (car_y >> 8) as u8;
        ram[ENEMY_Y_SCREEN[3] as usize] = car_y as u8;
        ram
    }

    /// Both boxes are placed the way the cartridge places them - the four numbers the
    /// built-box array held on those frames, reproduced from an index and an anchor - and
    /// the geometry arm answers the two edge frames in the directions they happened.
    #[test]
    fn the_two_recorded_edge_frames_landing_and_letting_go_are_both_answered() {
        let mount = Snapshot::observe(|a| specimen(112, 131, 125, 159, 5)[usize::from(a)]);
        assert_eq!(
            mount.body.box_row, 1,
            "he carries row 1, and it was read not assumed"
        );
        assert_eq!(
            mount.body.box_at(),
            Some(AbsBox {
                left: 115,
                right: 125,
                top: 151,
                bottom: 163,
            }),
            "f181: his built box was (115, 151, 125, 163)"
        );
        assert_eq!(
            mount.world.slots[3].box_at(),
            Some(AbsBox {
                left: 125,
                right: 157,
                top: 159,
                bottom: 172,
            }),
            "f181: the car's built box was (125, 159, 157, 172)"
        );
        let his = mount.body.box_at().expect("row 1 is in the table");
        assert_eq!(
            mount.world.slots[3].overlaps_box(&his),
            Some(true),
            "f181 is a ride: the boxes share the column at x 125"
        );

        let release = Snapshot::observe(|a| specimen(112, 180, 82, 212, 5)[usize::from(a)]);
        assert_eq!(
            release.world.slots[3].box_row, 5,
            "the same car, eleven rows of RAM on"
        );
        let his = release.body.box_at().expect("row 1 is in the table");
        assert_eq!(
            release.world.slots[3].overlaps_box(&his),
            Some(false),
            "f810: dx is -30, one pixel outside the window, and the geometry says so"
        );
    }

    /// A box byte the table has no row for abstains **near** him and proves a **no** far
    /// from him, which is the difference between an honest third answer and a picture that
    /// has given up.
    #[test]
    fn an_unread_box_row_abstains_close_and_proves_a_no_from_afar() {
        let near = Snapshot::observe(|a| specimen(1000, 208, 1000, 208, 12)[usize::from(a)]);
        assert_eq!(
            near.world.slots[3].box_at(),
            None,
            "row 12 is not a box, and it is not row 0 either"
        );
        let mut his_row_too = specimen(1000, 208, 1000, 208, 12);
        his_row_too[PLAYER_BOX_INDEX as usize] = 12;
        let unread_him = Snapshot::observe(|a| his_row_too[usize::from(a)]);
        assert_eq!(
            unread_him.body.box_at(),
            None,
            "the same answer for his own byte: an index the table has no row for is not a              zero-sized box"
        );
        let his = crate::frame::player_box(1000, 240);
        assert_eq!(
            near.world.slots[3].overlaps_box(&his),
            None,
            "a car under him with an unread row cannot say whether it holds him"
        );

        let far = Snapshot::observe(|a| specimen(1000, 208, 1600, 208, 12)[usize::from(a)]);
        assert_eq!(
            far.world.slots[3].overlaps_box(&his),
            Some(false),
            "600 px east is past every row in ROM, so the same unread byte still answers"
        );
    }
}
