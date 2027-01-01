//! The object engine's own arithmetic for a lift car, so that a floor can move.
//!
//! [`crate::ir`] can say what holds a body this frame, including the support no tile
//! channel can see: SMB-167 closed the census's "standing on air" class by showing the
//! committed catch law explains 6 170 of 6 170 such frames over 806 dumps. Saying what
//! holds him is not the same as saying where the thing holding him will be in twenty
//! frames, and that second question is the one a planner asks. SMB-168 named the hole:
//! the cheap world has no object channel, and the one floor producer it has,
//! `crates/smb-ai/src/sketch.rs`'s `lift_floors`, takes a car's motion to be the
//! difference between two observed positions and then repeats that difference forever.
//!
//! SMB-170 scored that against the recording over 166 134 starts: **1.51 % exact twenty
//! frames ahead, worst error 22 px**, where the ROM's own law iterated is 99.99 % with a
//! worst error of 1 px. The reason is a missing byte, not a missing term. A `$28` travels
//! at a rate in *sixteenths* of a px per frame ([`crate::profile::ENEMY_MOTION`]) held
//! against a sub-pixel accumulator ([`crate::profile::ENEMY_X_REMAINDER`]), so it walks
//! 0, 0, 0, 1 px, and the sketch - which keeps a sub-pixel for Mario and a bare integer
//! for every floor - has nowhere to put the remainder. A law this crate cannot run is a
//! law the bot cannot plan with, which is what this module is for.
//!
//! ## What this is and is not
//!
//! A transcription, not a fit. Every step below is a line of `data/roms/smb.nes`
//! (md5 `811b027eaf99c2def7b933c5208636de`) with its address on it, so a reader can put
//! the same range through `tools/smb-survey/rom/dis6502.py` and check it. The reading is
//! SMB-143's (`docs/smb-facts.md` "A lift's next frame is a law", scored 173 305 of
//! 173 306 steps at 0 px error), iterated by SMB-170, and the byte-level correction below
//! at `$D5DA` is SMB-170's. Nothing here was tuned against a dump: what is tested in this
//! module is that the Rust reproduces the 6502, and what scores the 6502 against reality
//! is SMB-143's law re-scored in Rust by `cargo run -p smb-model --example motion`.
//!
//! ## The index convention, which is where this kind of reading dies
//!
//! The object loop runs with `X = $0008` = the slot number, and every mover entry `INX`es
//! first, so a mover's `$0416,x` is the *slot-first* row `$0417+n`. The player's own
//! halves of the same fixed point sit one byte earlier. SMB-129 witnessed the offset on
//! 100 ride frames and `docs/smb-facts.md` calls it "Two index conventions"; a port that
//! quietly used the player's row would read slot 0's velocity as his own and never
//! notice. The five rows are named in [`crate::profile`] with their offset spelled out.
//!
//! ## What is deliberately missing
//!
//! `$24`, the balance lift of 4-3. Its handler `$D432` was read: it writes its
//! *partner's* Y as well as its own, so a next-frame value for one car needs the other
//! car's state too, and the corpus holds not one frame of any `$24` slot - SMB-170's
//! canaries counted 0 live slot-frames of `$24`, `$26`, `$27` and `$2A`.
//! [`Law::from_kind`] returns `None` for it, which makes the gap a named thing in a type
//! rather than a surprise in a rollout.
//!
//! The freeze is the caller's business too: the class body at `$C965` bails while
//! [`crate::profile::WORLD_FREEZE`] is nonzero, so no lift moves during a mode change, and
//! a rollout that stepped a car through one invented motion the cartridge never had.

/// Which handler of the id table at `$C98A` moves a car, one variant per handler that
/// has been read.
///
/// The table is seven words at `$C98A` - `32 d4 | d3 d5 | 4f d6 | 4f d6 | 07 d6 | 31 d6 |
/// 3d d6` - reached by `$C982 LDA $16,x / SEC / SBC #$24 / JSR $8e04`, so the index is
/// `id - $24`. Ids `$2B` and `$2C` never reach it: the class table at `$C892` sends them
/// to `$C94D`, whose body ends `JSR $D655 / JMP $D67A` and steps them through `$D65B`
/// directly, which is the same routine `$26`/`$27` arrive at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Law {
    /// `$D5D3`, id `$25`. The vertical movers of 1-3 and its twin 5-3, and every
    /// castle's. Chases a target row with an acceleration and a cap.
    Chase,
    /// `$D64F` for `$26`/`$27` and `$D655` for `$2B`/`$2C`, both landing on `$D65B`. One
    /// constant signed velocity, no gravity, no reversal, and **no write to the Y page**.
    Constant,
    /// `$D607`, id `$28`. The horizontal patrol of 3-3 and 5-3: a magnitude ramped every
    /// fourth frame and a direction taken from a phase bit. Never touches Y.
    Patrol,
    /// `$D631`, id `$29`. The drop lift of 7-4 and the palaces: `$D631 LDA $03A2,X / BMI
    /// $D63C` returns without touching anything while nobody rides it, and otherwise
    /// accelerates downward to a cap of 2 px per frame. One-way: `$BF88` loads A = 0, so
    /// the mover's whole negative leg at `$C018` is skipped.
    Drop,
    /// `$D63D`, id `$2A`. The horizontal mover at whatever `$0058,x` holds, which becomes
    /// `$10` - exactly 1.00 px per frame east - after a move that carried a rider.
    Shuttle,
}

impl Law {
    /// The handler for an object id, or `None` for an id this module does not model.
    ///
    /// `None` means one of two things, and both are the truth rather than an oversight:
    /// the id is not in the lift family at all, or it is `$24`, whose handler writes its
    /// partner car as well as itself and which has never once appeared in a recorded
    /// frame. A caller that gets `None` holds an unmodellable floor and should say so.
    pub fn from_kind(kind: u8) -> Option<Law> {
        match kind {
            0x25 => Some(Law::Chase),
            0x26 | 0x27 | 0x2B | 0x2C => Some(Law::Constant),
            0x28 => Some(Law::Patrol),
            0x29 => Some(Law::Drop),
            0x2A => Some(Law::Shuttle),
            _ => None,
        }
    }

    /// The ROM address of the id handler, as the text SMB-143 quoted it.
    pub fn handler(self) -> &'static str {
        match self {
            Law::Chase => "$d5d3",
            Law::Constant => "$d65b via $d64f or $d655",
            Law::Patrol => "$d607",
            Law::Drop => "$d631",
            Law::Shuttle => "$d63d",
        }
    }
}

/// The eight bytes one slot contributes to a car, read from RAM by whoever is looking.
///
/// This exists so [`Car::seed`] does not need a [`crate::ir::Slot`] and this module can
/// stay below the reader. [`crate::ir::Slot::motion_bytes`] is the one place they are
/// gathered, so it is the one place a wrong address would show up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MotionBytes {
    /// [`crate::profile::ENEMY_TYPE`], the object id, which picks the [`Law`].
    pub kind: u8,
    /// [`crate::profile::ENEMY_X_PAGE`] `<< 8 |` [`crate::profile::ENEMY_X_SCREEN`].
    pub x: u16,
    /// [`crate::profile::ENEMY_Y_PAGE`] `<< 8 |` [`crate::profile::ENEMY_Y_SCREEN`].
    pub y: u16,
    /// [`crate::profile::ENEMY_MOTION`]: a target row on a `$25`, a rate in sixteenths on
    /// a `$28`/`$2A`, nothing on the rest.
    pub motion: u8,
    /// [`crate::profile::ENEMY_VELOCITY_HI`]: the high half of the vertical velocity, or
    /// the ramp phase on the one id with no vertical law.
    pub velocity_hi: u8,
    /// [`crate::profile::ENEMY_VELOCITY_LO`]: the low half of that velocity, in 1/256 px
    /// per frame.
    pub velocity_lo: u8,
    /// [`crate::profile::ENEMY_Y_REMAINDER`]: the sub-pixel under the Y.
    pub y_remainder: u8,
    /// [`crate::profile::ENEMY_X_REMAINDER`]: the sub-pixel under the X, or the home row
    /// on a `$25`.
    pub x_remainder: u8,
}

/// What one frame of the object engine leaves behind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    /// The car's absolute X for the frame just computed.
    pub x: u16,
    /// The car's absolute Y for the frame just computed.
    pub y: u16,
    /// How many px that is from where the car was, east positive.
    pub dx: i16,
    /// How many px that is from where the car was, down positive.
    pub dy: i16,
}

/// One lift car: the bytes the cartridge keeps for it, and the law that turns them into
/// the next frame.
///
/// Build one with [`Car::seed`] from a single observed frame. That is the whole point:
/// SMB-143's law predicts both coordinates, 16 bits each, one frame ahead from the bytes
/// of frame `t` alone, so a cheap world seeded from one frame does not have to invent a
/// starting velocity the way a two-frame difference does.
///
/// The state is the ROM's bytes and nothing else, which is why the position is kept as two
/// halves. The 6502 adds a delta into the low byte with one unsigned `ADC` and folds the
/// carry into the page, so `$2B`/`$2C` - whose handler writes `$00CF,x` and never the page
/// `$00B6,x` - roll their Y through 256 px. SMB-143 predicted that and found it in the
/// recording: of the 27 steps over 16 px, 22 moved 255 or 256, exact under this law and
/// wrong for any predictor that assembles a 16-bit position first and adds to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Car {
    /// Which handler runs, and the reason the id is kept as this as well as raw.
    pub law: Law,
    /// `$0016+n`, kept because a `Floor` names its kind and because `$2B` and `$27`
    /// differ in one write this struct makes.
    pub kind: u8,
    /// `$006E+n`.
    pub x_page: u8,
    /// `$0087+n`.
    pub x_lo: u8,
    /// `$00B6+n`.
    pub y_page: u8,
    /// `$00CF+n`.
    pub y_lo: u8,
    /// `$0058+n`. Target row for [`Law::Chase`], rate in sixteenths for [`Law::Patrol`]
    /// and [`Law::Shuttle`], unused by the rest.
    pub motion: u8,
    /// `$00A0+n`. High half of the vertical velocity, except on [`Law::Patrol`] where it
    /// is the ramp's phase byte.
    pub velocity_hi: u8,
    /// `$0434+n`. Low half of the vertical velocity, in 1/256 px per frame.
    pub velocity_lo: u8,
    /// `$0417+n`. The sub-pixel under the Y.
    pub y_remainder: u8,
    /// `$0401+n`. The sub-pixel under the X, or the home row under [`Law::Chase`].
    pub x_remainder: u8,
    /// The frame counter the *next* step will run under.
    ///
    /// A dump names [`crate::profile::FRAME_COUNTER`] one frame before the mover sees it:
    /// SMB-143 swept the offset and only `+1` scored the `$28`'s X on 1 026 of 1 026
    /// steps, where the offsets sharing its phase got 96.2 %. [`Car::seed`] adds the one
    /// and [`Car::step`] counts from there, so no caller adds it twice.
    pub clock: u8,
}

/// What the vertical mover `$BFD7`-`$C046` hands back: what to add, and the bytes to
/// keep.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Vertical {
    /// The byte added to `$00CF,x`.
    pub(crate) delta: u8,
    /// What `$BFF1` adds into `$00B5,x`: the sign of the velocity plus the carry out of
    /// the low-byte add.
    pub(crate) page: u8,
    pub(crate) remainder: u8,
    pub(crate) velocity_hi: u8,
    pub(crate) velocity_lo: u8,
}

/// What the horizontal mover `$BF02`/`$BF0F` hands back. The px moved are not in it: the
/// caller takes them from the position, which is the only form that survives a page carry.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Horizontal {
    pub(crate) page: u8,
    pub(crate) x_lo: u8,
    pub(crate) remainder: u8,
}

/// Re-read a byte as signed, which is what `BMI` and `BPL` do to the accumulator.
///
/// The clamps at `$C004` and `$C032` are a subtraction and a `BMI`, so they are signed
/// comparisons of a byte that may have wrapped. Reading them as `u8` order instead is how
/// a velocity cap turns into a velocity of 253.
fn as_signed(byte: u8) -> i8 {
    byte.cast_signed()
}

/// The sign extension `$BFE2` and `$BF25` do by hand: `LDY #$00`, test the byte, `DEY`.
fn sign(byte: u8) -> u8 {
    u8::from(byte & 0x80 != 0).wrapping_neg()
}

impl Car {
    /// One frame's worth of bytes, ready to step.
    ///
    /// `frame_counter` is the value the dump or the machine named for
    /// [`crate::profile::FRAME_COUNTER`], and this is the one place the `+1` sampling
    /// offset is applied. Returns `None` for a slot whose id has no read handler, which is
    /// every id outside the lift family and `$24`.
    pub fn seed(bytes: MotionBytes, frame_counter: u8) -> Option<Car> {
        let law = Law::from_kind(bytes.kind)?;
        Some(Car {
            law,
            kind: bytes.kind,
            x_page: (bytes.x >> 8) as u8,
            x_lo: bytes.x as u8,
            y_page: (bytes.y >> 8) as u8,
            y_lo: bytes.y as u8,
            motion: bytes.motion,
            velocity_hi: bytes.velocity_hi,
            velocity_lo: bytes.velocity_lo,
            y_remainder: bytes.y_remainder,
            x_remainder: bytes.x_remainder,
            clock: frame_counter.wrapping_add(1),
        })
    }

    /// The absolute X the cartridge holds, `$006E+n << 8 | $0087+n`.
    pub fn x(&self) -> u16 {
        u16::from(self.x_page) << 8 | u16::from(self.x_lo)
    }

    /// The absolute Y the cartridge holds, `$00B6+n << 8 | $00CF+n`.
    pub fn y(&self) -> u16 {
        u16::from(self.y_page) << 8 | u16::from(self.y_lo)
    }

    /// One frame of the object engine, leaving this car where the cartridge would leave
    /// it.
    ///
    /// `ridden` is who the caller says is on the car **during the frame being stepped**,
    /// not who a dump said was on it when the state was read. Two handlers ask: `$D631`
    /// ([`Law::Drop`]) returns without touching a byte while bit 7 of `$03A2,x` is set, and
    /// `$D642` ([`Law::Shuttle`]) sets its rate to `$10` after a move that carried.
    ///
    /// The order matters and is easy to get silently wrong. The ride pass stamps `$03A2,x`
    /// early in a frame and that frame's mover then reads the stamp, so the byte a dump
    /// names is the byte *that* frame's mover used and not the byte the next one will. A
    /// rollout handed the older byte starts a `$29` drop two frames late, and SMB-143's
    /// scorer is guilty of exactly that - see the fixture below, where the byte that
    /// belongs to the frame being computed is the one that reproduces the recording. The
    /// cartridge decides the question from the overlap, so the honest forward answer is the
    /// same overlap a caller already computes for support, which is what
    /// [`crate::frame::carried_by_slot`] exists to be.
    ///
    /// Returns the position and the px it moved by. The px are signed, and the only way
    /// they get large is the `$2B`/`$2C` Y roll named on [`Car`], which this reproduces
    /// rather than repairs.
    pub fn step(&mut self, ridden: bool) -> Step {
        let (from_y, from_x) = (self.y(), self.x());
        match self.law {
            Law::Chase => self.step_chase(),
            Law::Constant => self.step_constant(),
            Law::Patrol => self.step_patrol(),
            Law::Drop => self.step_drop(ridden),
            Law::Shuttle => self.step_shuttle(ridden),
        }
        self.clock = self.clock.wrapping_add(1);
        Step {
            x: self.x(),
            y: self.y(),
            dx: delta(self.x(), from_x),
            dy: delta(self.y(), from_y),
        }
    }

    /// `$D5D3`, the chaser. An idle car below its home row sinks one px every eighth
    /// frame; anything else accelerates toward the target row in `$0058,x`.
    fn step_chase(&mut self) {
        // $d5d3 LDA $a0,x / ORA $0434,x / BNE $d5ef: at rest, or chasing.
        let at_rest = (self.velocity_hi | self.velocity_lo) == 0;
        if at_rest {
            // $d5da STA $0417,x -- A is zero here, so the remainder is CLEARED, on the way
            // to BOTH branches. SMB-170 found law.py doing it on one branch only, and that
            // is the difference between 93.87 % and 99.99 % at ninety frames - the kind of
            // error only an iterated law can surface, which is the argument for this module.
            self.y_remainder = 0;
            if self.y_lo < self.x_remainder {
                // $d5dd CMP $0401,x / BCS $d5ef falls through only when y >= home, so this
                // is the below-home branch: $d5e4 INC $00cf,x on every eighth frame, and
                // the velocity stays zero the whole time.
                if self.clock & 0x07 == 0 {
                    self.y_lo = self.y_lo.wrapping_add(1);
                }
                return;
            }
        }
        // $d5ef CMP $58,x / BCC $d5fb: below the target row, accelerate down - $bfb4 loads
        // A = 0, so the negative leg at $c018 is skipped. At or above it, $bfb7 lands in the
        // operand of `BIT $01a9`, whose first byte is `A9 01`, so A = 1 and the leg runs.
        // Gravity $05, cap $03, the leg's decrement $0A: a net $05 either way.
        let down_toward_target = self.y_lo < self.motion;
        let moved = mover_y(
            self.y_remainder,
            self.velocity_hi,
            self.velocity_lo,
            self.y_lo,
            0x05,
            0x03,
            !down_toward_target,
            0x0A,
        );
        self.apply_vertical(&moved);
    }

    /// `$D65B`, the constant-velocity cars of `$26`/`$27`/`$2B`/`$2C`.
    fn step_constant(&mut self) {
        // $d660 $0417,x += $0434,x -- the remainder steps, and its carry is what the next
        // add starts with.
        let sum = u16::from(self.y_remainder) + u16::from(self.velocity_lo);
        let carry = u8::from(sum > 0xFF);
        self.y_remainder = sum as u8;
        // $d66a LDA $cf,x / ADC $a0,x / STA $cf,x: one add of the velocity HIGH plus that
        // carry, and the write is to $00CF,x alone. There is no write to the page $00B6,x
        // anywhere in $d65b, so the Y low byte rolls and the page stays where it was.
        self.y_lo = self.y_lo.wrapping_add(self.velocity_hi.wrapping_add(carry));
    }

    /// `$D607`, the patrol car: ramp the magnitude, then travel.
    fn step_patrol(&mut self) {
        ramp(self);
        // $cb66: bit 1 of the phase picks the leg. Set, travel east with the magnitude
        // positive. Clear, negate $0058,x *in place*, travel west, and restore it after the
        // move ($cb83 PLA / STA $58,x), which is why the byte a dump names is always
        // positive and why a census that read it as a signed rate got the direction wrong.
        let east = self.velocity_hi & 0x02 != 0;
        let rate = if east {
            self.motion
        } else {
            self.motion.wrapping_neg()
        };
        let moved = mover_x(self.x_lo, self.x_remainder, rate);
        self.x_page = self.x_page.wrapping_add(moved.page);
        self.x_lo = moved.x_lo;
        self.x_remainder = moved.remainder;
        // And no vertical law exists for a `$28`: SMB-143 walked $d607 end to end and
        // SMB-170 found Y unmoved on all 106 499 live `$28` slot-frames it scored.
    }

    /// `$D631`, the drop lift, which steps only while it carries somebody.
    fn step_drop(&mut self, ridden: bool) {
        // $d631 LDA $03a2,x / BMI $d63c -- bit 7 set means "$FF, nobody here" and the
        // routine returns without touching a byte: no gravity, no remainder, nothing.
        if !ridden {
            return;
        }
        // $d636 JSR $bf88: LDY #$7f gives gravity $7f/$100 and LDA #$02 the cap 2, and
        // $bfad then does LDA #$00 so the mover's negative leg at $c018 is skipped. One way
        // down to 2 px a frame. $d639 JSR $dc21 glues the PLAYER to the car - it moves the
        // player and never the car, whatever a plausible-looking transcription might do.
        let moved = mover_y(
            self.y_remainder,
            self.velocity_hi,
            self.velocity_lo,
            self.y_lo,
            0x7F,
            0x02,
            false,
            0,
        );
        self.apply_vertical(&moved);
    }

    /// `$D63D`, the horizontal car that decides to run away when ridden.
    fn step_shuttle(&mut self, ridden: bool) {
        let moved = mover_x(self.x_lo, self.x_remainder, self.motion);
        self.x_page = self.x_page.wrapping_add(moved.page);
        self.x_lo = moved.x_lo;
        self.x_remainder = moved.remainder;
        // $d642 LDA $03a2,x / BMI $d64e / LDA #$10 / STA $58,x: $10 sixteenths is 1.00 px a
        // frame, written AFTER the move, so a rider feels this frame's old rate.
        if ridden {
            self.motion = 0x10;
        }
    }

    /// Fold a [`Vertical`] into the car's bytes, the way the mover's five writes do.
    fn apply_vertical(&mut self, moved: &Vertical) {
        self.y_page = self.y_page.wrapping_add(moved.page);
        self.y_lo = self.y_lo.wrapping_add(moved.delta);
        self.y_remainder = moved.remainder;
        self.velocity_hi = moved.velocity_hi;
        self.velocity_lo = moved.velocity_lo;
    }
}

/// `$BFD7`-`$C046`, the vertical mover: one routine for a car and for the player.
///
/// ```text
/// $bfd8  $0416,x += $0433,x          remainder += velocity low; keep the carry
/// $bfe2  Y = sign($009f,x)           $07 = 0, or $ff when the velocity high is negative
/// $bfeb  A = $009f,x + Y + $00ce,x   one ADC: the px moved, carry out included
/// $bff1  $00b5,x += $07 + carry      the page moves by the sign plus that carry
/// $bff5  $0433,x += $00              THEN the velocity takes the gravity term
/// $bffe  $009f,x += carry
/// $c004  if vhi >= cap and vlo >= $80: vhi = cap, vlo = 0
/// $c018  PLA / BEQ $c046             A == 0 skips the whole negative leg
/// $c023  $0433,x -= $01              and the high half loses the borrow
/// $c032  if vhi <= -cap and vlo < $80: vhi = -cap, vlo = $ff
/// ```
///
/// Both clamps test the velocity low *after* the gravity update, not the position
/// remainder, and both comparisons are `BMI` after a subtract, which is why they read as
/// [`as_signed`] here rather than as `<` on a `u8`. The `$07` page term is why a body
/// rising 1 px a frame moves by -1 and not by 255.
#[allow(clippy::too_many_arguments)]
pub(crate) fn mover_y(
    remainder: u8,
    velocity_hi: u8,
    velocity_lo: u8,
    y_lo: u8,
    gravity: u8,
    cap: u8,
    negative_leg: bool,
    decrement: u8,
) -> Vertical {
    let sum = u16::from(remainder) + u16::from(velocity_lo);
    let carry = u8::from(sum > 0xFF);
    let remainder = sum as u8;

    // One ADC for the px and the page carry together, which is why they cannot be computed
    // as independent pieces of a 16-bit position.
    let moved = u16::from(velocity_hi) + u16::from(carry);
    let total = u16::from(y_lo) + moved;
    let page = sign(velocity_hi).wrapping_add(u8::from(total > 0xFF));

    let after = u16::from(velocity_lo) + u16::from(gravity);
    let mut velocity_lo = after as u8;
    let mut velocity_hi = velocity_hi.wrapping_add(u8::from(after > 0xFF));

    if as_signed(velocity_hi.wrapping_sub(cap)) >= 0 && velocity_lo >= 0x80 {
        velocity_hi = cap;
        velocity_lo = 0x00;
    }
    if negative_leg {
        let floor = -i16::from(cap) as u8;
        let below = i16::from(velocity_lo) - i16::from(decrement);
        let borrow = u8::from(below < 0);
        velocity_lo = below as u8;
        velocity_hi = velocity_hi.wrapping_sub(borrow);
        if as_signed(velocity_hi.wrapping_sub(floor)) < 0 && velocity_lo < 0x80 {
            velocity_hi = floor;
            velocity_lo = 0xFF;
        }
    }
    Vertical {
        delta: moved as u8,
        page,
        remainder,
        velocity_hi,
        velocity_lo,
    }
}

/// `$BF02`/`$BF0F`, the horizontal mover: a rate in sixteenths of a px per frame.
///
/// ```text
/// $bf0f  $01 = v << 4                the sub-pixel add; the shift drops the high nibble
/// $bf17  $00 = v >> 4 | $f0 if >= 8  an arithmetic shift done by hand
/// $bf25  $02 = sign($00)
/// $bf2e  $0400,x += $01              the accumulator, its carry kept on the stack at $bf37
/// $bf3c  $0086,x += $00 + carry      ONE UNSIGNED ADC for the screen byte
/// $bf42  $006d,x += $02 + carry      and the page takes the sign plus that carry
/// ```
///
/// The peak magnitude the ramp ever reaches is `$0e`, 0.875 px a frame, so a patrol car
/// crosses a pixel and a fraction every frame and the accumulator alone decides *which*
/// frames.
pub(crate) fn mover_x(x_lo: u8, x_remainder: u8, rate: u8) -> Horizontal {
    let sub = rate << 4;
    let mut whole = rate >> 4;
    if whole >= 8 {
        whole |= 0xF0;
    }
    let page_sign = sign(whole);
    let sum = u16::from(x_remainder) + u16::from(sub);
    let carry = u8::from(sum > 0xFF);
    let remainder = sum as u8;
    let total = u16::from(x_lo) + u16::from(whole) + u16::from(carry);
    Horizontal {
        page: page_sign.wrapping_add(u8::from(total > 0xFF)),
        x_lo: total as u8,
        remainder,
    }
}

/// `$CB47` with A = `$0E`, the ramp `$D607` runs before it travels.
///
/// ```text
/// $cb49  LDA $0009 / AND #$03 / BNE $cb5c   only every fourth frame changes anything
/// $cb4f  Y = $0058,x                        the magnitude, stored positive
/// $cb51  LSR $00a0,x                        bit 0 is the direction of the ramp
/// $cb56  ramping up   and m == $0e -> INC $00a0,x  else INC $0058,x
/// $cb60  ramping down and m == 0   -> INC $00a0,x  else DEC $0058,x
/// ```
///
/// So a patrol car's speed is a triangle between 0 and 14/16 px a frame, and the phase byte
/// at `$00A0,x` is the only record of which leg it is on - and `INC` there increments the
/// *whole* byte, so on the way down, with bit 0 set, the increment carries into bit 1 and
/// turns the car round. `|= 1` is a different machine and it never turns one round.
///
/// SMB-143 watched `$00A0+n` change 1 579 times in 105 857 steps and every change was at
/// `$0009 & 3 == 0` with a magnitude of 0 or `$0E`: the ROM predicate and the observed set
/// were identical, zero either way.
fn ramp(car: &mut Car) {
    ramp_counters(&mut car.velocity_hi, &mut car.motion, car.clock, 0x0e);
}

fn ramp_counters(phase: &mut u8, magnitude: &mut u8, clock: u8, peak: u8) {
    if clock & 0x03 != 0 {
        return;
    }
    if *phase & 0x01 == 0 {
        if *magnitude == peak {
            *phase = phase.wrapping_add(1);
        } else {
            *magnitude = magnitude.wrapping_add(1);
        }
    } else if *magnitude == 0 {
        *phase = phase.wrapping_add(1);
    } else {
        *magnitude = magnitude.wrapping_sub(1);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlyingKoopaStep {
    pub dx: i16,
    pub x_remainder: u8,
    pub y_lo: u8,
    /// `$00A0+n`: the patrol phase, not a vertical speed for kind $10.
    pub phase: u8,
    /// `$0058+n`: positive magnitude, restored after the signed horizontal step.
    pub magnitude: u8,
    pub facing: u8,
}

/// `$CB25`: kind-$10 patrol and vertical sway, using this frame's `$0009`.
pub fn flying_koopa_step(
    mut phase: u8,
    mut magnitude: u8,
    x_remainder: u8,
    y_lo: u8,
    clock: u8,
) -> FlyingKoopaStep {
    ramp_counters(&mut phase, &mut magnitude, clock, 0x13);
    let east = phase & 2 != 0;
    let rate = if east {
        magnitude
    } else {
        magnitude.wrapping_neg()
    };
    let (dx, x_remainder) = side_step(rate, x_remainder);
    // Sway changes only the low byte: wrapping across 0/255 keeps the Y page.
    let y_lo = if clock & 3 == 0 {
        y_lo.wrapping_add(if clock & 0x40 != 0 { 1 } else { 0xff })
    } else {
        y_lo
    };
    FlyingKoopaStep {
        dx,
        x_remainder,
        y_lo,
        phase,
        magnitude,
        facing: if east { 1 } else { 2 },
    }
}

/// The px one 16-bit position moved by, in the direction the game means.
///
/// A `$2B` Y roll is 255 or 256 px in one frame, which is the widest thing that can happen
/// here and still fit an `i16`; anything larger is a state this law did not produce, and it
/// saturates rather than wrapping into a number that looks like a step.
fn delta(after: u16, before: u16) -> i16 {
    let moved = i32::from(after) - i32::from(before);
    i16::try_from(moved).unwrap_or(if moved > 0 { i16::MAX } else { i16::MIN })
}

/// The object mover's sideways leg, `$BF0F`-`$BF4C`: the one routine every travelling
/// object and the player himself ends in.
///
/// SMB-177 read the id `$06` handler end to end, and the finding is in its own first
/// line: an animal is **not** a body with its own arithmetic. `$CA77` is a state machine
/// over `$001E,x`, and every exit of it that moves X lands on `$BF02`/`$BF0F` -- the same
/// two instructions the `$28` patrol car reaches from its own rate arithmetic. So the law
/// here is not "the Goomba law". It is the object engine's sideways integrator, shared by
/// everything that travels, and what is per-id is only whether the body is handed to it on
/// a given frame.
///
/// ```text
/// $bf0f  b5 57      LDA $57,X      the rate: signed, in sixteenths of a px per frame
/// $bf11  0a         ASL A          four shifts move the LOW nibble up,
/// $bf12  0a         ASL A            ...
/// $bf13  0a         ASL A          ...
/// $bf14  0a         ASL A          ...
/// $bf15  85 01      STA $01        ... to be the sub-pixel increment
/// $bf17  b5 57      LDA $57,X      the rate again
/// $bf19  4a         LSR A          four LOGICAL shifts leave the HIGH nibble,
/// $bf1a  4a         LSR A          ...
/// $bf1b  4a         LSR A          ...
/// $bf1c  4a         LSR A          ...
/// $bf1d  c9 08      CMP #$08
/// $bf1f  90 02      BCC $bf23
/// $bf21  09 f0      ORA #$f0       ... and `BCC`/`ORA #$f0` is the sign extension
/// $bf23  85 00      STA $00        the whole px per frame
/// $bf25  a0 00      LDY #$00
/// $bf27  c9 00      CMP #$00
/// $bf29  10 01      BPL $bf2c
/// $bf2b  88         DEY
/// $bf2c  84 02      STY $02        $02: the page add, $00 or -$01
/// $bf2e  bd 00 04   LDA $0400,X    the unpaid fraction
/// $bf31  18         CLC
/// $bf32  65 01      ADC $01
/// $bf34  9d 00 04   STA $0400,X
/// $bf37  a9 00      LDA #$00
/// $bf39  2a         ROL A          A = the carry the accumulator just made
/// $bf3a  48         PHA
/// $bf3b  6a         ROR A          A = 0, and C = that same carry
/// $bf3c  b5 86      LDA $86,X
/// $bf3e  65 00      ADC $00        X low += whole px + the carry, in one add
/// $bf40  95 86      STA $86,X
/// $bf42  b5 6d      LDA $6d,X
/// $bf44  65 02      ADC $02        X page += the sign, plus the carry of that add
/// $bf46  95 6d      STA $6d,X
/// $bf48  68         PLA
/// $bf49  18         CLC
/// $bf4a  65 00      ADC $00        the px it moved, left in A for whoever called
/// $bf4c  60         RTS
/// ```
///
/// Read with the index convention in the module header -- `$BF02` `INX`es first, so
/// `$57,x` is `$0058+n`, `$0400,x` is `$0401+n`, and the player's own halves are
/// `$0057`, `$0400`, `$0086` and `$006D`.
///
/// Three things fall out of those bytes, and each is a measurement somebody had already
/// made and nobody had explained.
///
/// * `$F8` is not "minus a half pixel this frame". It is **minus one pixel, plus `$80`
///   to the accumulator**, so a walking Goomba's recorded X steps `-1, 0, -1, 0` and its
///   *net* rate is -0.5. That is what SMB-173 counted over 57 144 consecutive pairs --
///   28 640 steps of 0 and 28 504 of -1, with `$0401+n` changing by `$80` on 100 % of the
///   -1 steps and 99.24 % of the 0 steps, and the two exceptions being frames whose
///   accumulator did not move at all.
/// * The accumulator add is a multiple of 16, so **the low nibble of the accumulator
///   cannot change** for as long as a body lives. That is why the player's own `$0400`
///   was found with a zero low nibble in all 6 392 of its sightings and its high nibble
///   reading as a phase: the phase is what the one writer cannot move.
/// * A body the state machine does not hand to the mover keeps its accumulator and its X
///   byte exactly as they were. Frames 182 to 196 of
///   `/home/oldman/.local/state/smb/PF67/edit70/ramp/probe12/w11-pipe-walk.txt` show the
///   whole of it in one window: a Goomba walks west at `$0058 = $F8` until the stomp
///   writes `$001E,x := $04` on frame 190, and from that frame the accumulator sits at
///   `$00` and X sits at 305. So a producer abstains **per state**, not per id -- which
///   is what SMB-177 section 4b argued from the dispatch, witnessed here from RAM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mover {
    /// `$006E,x << 8 | $0087,x` for an object, `$006D << 8 | $0086` for him.
    pub x: u16,
    /// `$0058+n` / `$0057`: signed px per frame, in sixteenths. `$F8` is a walking
    /// Goomba, `$10` is a `$2A` shuttle carrying a rider, `$00` is a body at rest.
    pub rate: u8,
    /// `$0401+n` / `$0400`: the unpaid fraction, in 256ths of a px.
    pub remainder: u8,
}

impl Mover {
    /// A mover standing where a recorded frame found it, with the two bytes it needs
    /// beside the position. Nothing here asks what the body *is*: read the id for the
    /// state, and the state for whether this frame's step happens at all.
    pub fn new(x: u16, rate: u8, remainder: u8) -> Self {
        Mover { x, rate, remainder }
    }

    /// One frame of `$BF0F`, and the signed whole pixels it moved.
    ///
    /// The two bytes and the position are all updated together, because the routine does:
    /// the accumulator's carry is spent on the same frame's X and is not carried forward a
    /// second time. A caller that wanted the px without spending the frame can ask
    /// [`Mover::peek`].
    pub fn step(&mut self) -> i16 {
        let (dx, remainder) = side_step(self.rate, self.remainder);
        self.remainder = remainder;
        self.x = self.x.wrapping_add_signed(dx);
        dx
    }

    /// What [`Mover::step`] would return, without touching anything.
    pub fn peek(&self) -> i16 {
        side_step(self.rate, self.remainder).0
    }
}

/// The arithmetic of `$BF0F`-`$BF4A` on the two bytes it reads.
///
/// Returns the px the body moves this frame and the accumulator to hand the next frame.
/// Written as a free function because the arithmetic is the thing under test and the
/// position is a passenger: a scorer that walks a recorded future can call this on the
/// row it is standing on without owning a body.
pub fn side_step(rate: u8, remainder: u8) -> (i16, u8) {
    // $BF11-$BF15: `ASL A` four times, then `STA $01`. The low nibble of the rate, moved
    // up into the 256ths column. Being a multiple of 16 is why the accumulator's low
    // nibble never changes, and why a body's phase cannot drift by less than a pixel.
    let sub = rate.wrapping_shl(4);
    // $BF19-$BF23: `LSR A` four times leaves the HIGH nibble, unsigned; `CMP #$08` and
    // `ORA #$f0` then give it back its sign. `$F8` therefore splits into -1 px and $80 of
    // accumulator, which is the whole of why a Goomba's X walks -1, 0, -1, 0.
    let whole = i16::from(rate >> 4);
    let whole = if whole >= 8 { whole - 16 } else { whole };
    // $BF2E-$BF39: the accumulator add, and `LDA #$00 / ROL A` to catch its carry.
    let sum = u16::from(remainder) + u16::from(sub);
    let carried = i16::from(sum > 0xFF);
    // $BF3B-$BF4A: `ROR A` empties A to zero while leaving that carry in C, so the one
    // `ADC $00` adds whole px *plus* the carry, and the page add adds the sign of the
    // whole px plus the carry of *that* add. A 16-bit add of `whole + carried`, which is
    // also what the routine leaves in A at $BF4A.
    (whole + carried, sum as u8)
}

/// $D1F0-$D21E: a flame spends a westward fixed-point step, then approaches
/// its selected height. The Y add wraps the low byte without changing its page.
pub fn bowser_flame_step(
    x: u16,
    remainder: u8,
    y: u8,
    target: u8,
    delta: u8,
    hard: bool,
) -> (u16, u8, u8) {
    let (remainder, borrow) = remainder.overflowing_sub(if hard { 0x60 } else { 0x40 });
    let x = x.wrapping_sub(1 + u16::from(borrow));
    let y = if y == target {
        y
    } else {
        y.wrapping_add(delta)
    };
    (x, remainder, y)
}
/// Where one body's X comes from on the frame being stepped, per the handler its id names.
///
/// The mover is one routine and everyone that travels ends in it, so the per-id question is
/// not *which arithmetic* but **whether the handler hands the body to it at all, and on
/// which byte the sign lives**. SMB-191 walked every entry of the handler table at `$C90A`
/// that this corpus has ever put on screen and scored the answer against 165 000 consecutive
/// slot-pairs, and the table has four shapes in it, not one:
///
/// | id | handler | the sideways leg | measured |
/// | --- | --- | --- | --- |
/// | `$00`-`$04`, `$06`, `$12` | `$CA77` | `$CAC1`/`$CAAF`/`$CAE8` into `$BF02` | `$06` 57 364 of 57 365 |
/// | `$0E` | `$CAF9` | `$CAFC jmp $bf02`, every frame | 308 of 308 |
/// | `$07` | `$CB89` | `$CBBB`, whole pixels, no mover at all | 314 of 314 |
/// | `$0C`, `$0D`, `$25`, `$29`, `$32` | `$C9B0`, `$D3B0`, `$D5D3`, `$D631`, `$B8BA` | none | 66 719 pairs, X unmoved in every one |
///
/// The one miss on the first row is a turn frame: `$DB36`-`$DB3C` negates `$0058,x` inside
/// the contact routine, which `$C8F7` runs *before* `$C8ff jsr $c905` dispatches the
/// handler, so the byte the handler reads on such a frame is the one the next row prints.
/// That is a rule about which byte to hand in, not an exception to a law, and it is the
/// reason [`Side`] takes bytes rather than a body: the caller decides the frame order.
///
/// Lift ids are `Unread` here on purpose. A `$28` does travel, and its law is read - it is
/// [`Car::step_patrol`], ramp and all, scored at 103 023 of 103 023 - but it travels through
/// [`Car`], and a producer that asked this function for a car would get a silent zero for
/// the one id in the family that never stops moving.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// Signed sixteenths of a px per frame into `$BF02`, accumulator spent as usual.
    Rate(u8),
    /// Whole pixels, signed by `$0046+n`, and the accumulator is **not** touched: this
    /// body never reaches the mover, so `$0401+n` keeps whatever it held.
    Whole(i16),
    /// No sideways leg this frame. X and the accumulator both stay exactly as they were,
    /// which is a fact a scorer can check and not an assumption.
    Still,
    /// A handler nobody has walked. [`Side::step`] returns `None` for it rather than
    /// inventing a motionless body: an unread id that quietly stops is the bug class this
    /// project has been chasing since the sketch's empty body channel.
    Unread,
}

impl Side {
    /// The px this frame's X moves and the accumulator to hand the next frame.
    ///
    /// `None` only for [`Side::Unread`]. A caller that cannot afford a gap in its rollout
    /// should treat that as a reason to stop stepping this body, not as zero.
    pub fn step(self, remainder: u8) -> Option<(i16, u8)> {
        match self {
            Side::Rate(rate) => Some(side_step(rate, remainder)),
            Side::Whole(px) => Some((px, remainder)),
            Side::Still => Some((0, remainder)),
            Side::Unread => None,
        }
    }

    /// Whether this law has been read out of the ROM and scored against a recording.
    pub fn is_read(self) -> bool {
        !matches!(self, Side::Unread)
    }
}

/// Which of the four shapes one frame of one body is.
///
/// The bytes are the ones **this frame's handler will read**, which is not always the row a
/// dump names: anything the contact code stamps at `$C8F7` is already in place when the
/// handler dispatches, so a turn at `$DB3C` or a flip-off rate at `$D8E3` has to be applied
/// by the caller first. SMB-191 measured the size of that: one pair in 504 for id `$03`, and
/// zero pairs in 57 228 for `$06` and `$0E`.
///
/// `motion` is `$0058+n`, `state` is [`ENEMY_STATE`](crate::profile::ENEMY_STATE) and
/// `facing` is [`ENEMY_FACING`](crate::profile::ENEMY_FACING). Ask
/// [`handler_runs`] as well: neither is a verdict without the other.
pub fn side_plan(kind: u8, state: u8, facing: u8, motion: u8) -> Side {
    match kind {
        // $CA77. The only exit of this handler that moves X is a call into $BF02, and the
        // only exits that do not are the two branches below: bits 5..7 clear with a low
        // nibble of 3, 4, 6 or 7 goes to $CAC8 and ends at $CAE4 rts, having written the
        // state, the facing and the rate and called nothing at all.
        0x00..=0x04 | 0x06 | 0x12 => {
            if animal_declines(state) {
                Side::Still
            } else {
                Side::Rate(animal_rate(state, motion))
            }
        }
        // $CB89. It never reaches the mover: $CBBB branches on $0046+n and adds or
        // subtracts $0058+n straight into $0087/$006E. Bit 5 set takes $CB8D's branch to
        // $CBDC, which is the vertical family, and X does not move for the frame.
        0x07 => {
            if state & 0x20 != 0 {
                Side::Still
            } else if facing == 1 {
                Side::Whole(i16::from(motion))
            } else {
                Side::Whole(-i16::from(motion))
            }
        }
        // $C9B0 leaves through $C9CB `jmp $bf92`, the vertical mover: X constant, and
        // $0058+n is $00 there anyway.
        0x0c => Side::Still,
        // $D3B0. Nobody writes $0046+n for this id (23 stores to that row exist in the
        // whole ROM and none is inside it), the turn-around at $DB1E refuses it by name,
        // and its own movement is Y at $D3F6, and only on an odd $0009: $D3EC `lda $09` /
        // `lsr a` / `bcc $d40a` returns without touching anything on an even one. X
        // unmoved on all 207 of its pairs, with $0401+n unchanged on every one.
        0x0d => Side::Still,
        // $CAF9: $CAFC `jmp $bf02` with no test in front of it. The one id below $15 that
        // is handed to the mover on every frame its handler runs.
        0x0e => Side::Rate(motion),
        // $BA6A-$BA73: an in-flight Bullet Bill always spends its stored rate,
        // including a flipped one. State zero still needs the launch calculation
        // from the player's position at $BA45-$BA59, so that case remains unread.
        0x33 if state != 0 => Side::Rate(motion),
        // The lift ids that travel in Y only, plus the `$32` whose $0058+n is a Y base at
        // $B8D9. Read together: 62 035 + 780 + 1 232 pairs, X unmoved in all of them.
        0x25 | 0x29 | 0x32 => Side::Still,
        // Includes three ids this corpus has never put on screen: `$0F`, `$10`, `$11`,
        // `$13`, `$14`, and the `$24` balance lift, whose handler writes its partner car as
        // well as itself. `$10`'s handler $CB25 is half read (an $LDY #$13 ramp into
        // $CB66) and unscored, which is not the same as read.
        _ => Side::Unread,
    }
}

/// Whether `$CA77` hands this body to the mover this frame.
///
/// ```text
/// $ca8a  LDA $1e,x / AND #$07 / BEQ $cab4      state $00: mover, with $00 added to the rate
/// $ca90  CMP #$05 / BEQ $ca98                  state $05: the $CA98 leg, which also moves
/// $ca94  CMP #$03 / BCS $cac8                  $03 $04 $06 $07: the no-mover branch
/// ...
/// $cae4  RTS                                   <- reached with no call of any kind
/// ```
///
/// So the decline is a branch **by value**: bits 5..7 clear and the low three bits one of
/// 3, 4, 6, 7. Everything else moves, including the two bits nobody has sighted a value
/// for. And nothing anywhere compares `$001E,x` against `$04` - a whole-PRG scan for
/// `CMP #$04` against that row finds no site - so `$04` is not a state something
/// interprets, it is a number that happens to fall in this branch.
pub fn animal_declines(state: u8) -> bool {
    state & 0xE0 == 0 && matches!(state & 0x07, 3 | 4 | 6 | 7)
}

/// The seven ids whose handler is `$CA77`, spelled ONCE.
///
/// From the `$C90A` table: `docs/smb-facts.md` "the id dispatch is why a body's Y is the wrong
/// quantifier" -- only these share `$CA77`/`$BFD7`; `$07 -> $CB89`, `$0D -> $D3B0`, `$0C -> $C9B0`,
/// `$0E -> $CAF9`, `$14 -> $CEDF`, and those five store Y or spend `$0434,x` themselves. A body law
/// that claimed the whole object channel would be a second writer of `$0434` for id `$07`, whose
/// handler reads it as a Y delta (`$CBB9 Y -= $0434,x`), and would add motion to id `$0D`, whose
/// Y moves a whole pixel on an odd `$0009` and never through an accumulator at all.
///
/// [`side_plan`] matches the same seven inline, because a `match` arm cannot call this. The test
/// below scores all 256 ids against both spellings, so the two cannot drift apart unheard.
pub const CA77_IDS: [u8; 7] = [0x00, 0x01, 0x02, 0x03, 0x04, 0x06, 0x12];

/// Whether this id's handler is `$CA77`, and so whether [`animal_asks_gravity`] and [`animal_fall`]
/// are the law that moves it in Y at all.
pub fn is_ca77_id(kind: u8) -> bool {
    CA77_IDS.contains(&kind)
}

/// The gravity `$BF63` loads for an animal, in 256ths of a px per frame per frame.
pub const ANIMAL_GRAVITY: u8 = 0x3d;
/// The swap `$BF66` makes when the state byte is exactly `$05`: the slow sink, 0.125 px a frame
/// per frame instead of 0.238.
pub const ANIMAL_GRAVITY_SLOW: u8 = 0x20;
/// The velocity cap `$BF94 LDA #$03` hands the mover. It bounds the **velocity**, not the step:
/// the Y add takes the carry out of the 256ths add, so a frame can spend cap + 1 = 4 px and that
/// is the law and not a violation (`docs/smb-facts.md` "a body's frame can step 4 px", over id
/// `$06` and `$12` witnesses, max 4 and never 5).
pub const ANIMAL_CAP: u8 = 3;

/// Whether `$CA77`'s six tests send this state byte to the gravity entry `$BF63`.
///
/// The six are ordered, and the order decides two bytes that would otherwise be ambiguous:
///
/// ```text
/// $ca7a  29 40 / bne $ca98    bit 6 set -> gravity, then $CA98's tail
/// $ca81  07  / bcs $cab4      bit 7 set -> NO gravity; sideways with the $C9D0 drift
/// $ca86  29 20 / bne $cae5    bit 5 set -> gravity AND $BF02
/// $ca8a  29 07 / beq $cab4    low3 0    -> NO gravity
/// $ca90  c9 05 / beq $ca98    low3 5    -> gravity, at $20
/// $ca94  c9 03 / bcs $cac8    low3 3,4,6,7 -> $CAC8, which calls nothing at all
///                              fall-through, low3 1 or 2 -> gravity at $3D
/// ```
///
/// So bit 6 outranks bit 7 and bit 7 outranks bit 5: a byte carrying both 7 and 5 asks **no**
/// gravity, which is why this is an if-ladder and not a mask test. It is also why the byte is an
/// arm selector with three enumerated low values rather than the five-value enum the first census
/// counted -- `docs/smb-facts.md` "`$001E` is a bitfield with three enumerated low values".
///
/// The converse does NOT hold and no caller may assume it: a state that asks nothing can still
/// carry a nonzero `$0434+n`, 6 167 frames across eight ids, because other hands write that byte
/// (SMB-475 killed the converse; SMB-471's own row names two state-change frames where it is
/// **assigned** `+$e7`/`+$24` rather than incremented). This function is sufficient for a step and
/// never necessary.
pub fn animal_asks_gravity(state: u8) -> bool {
    if state & 0x40 != 0 {
        return true;
    }
    if state & 0x80 != 0 {
        return false;
    }
    if state & 0x20 != 0 {
        return true;
    }
    matches!(state & 0x07, 1 | 2 | 5)
}

/// The constant `$BF63` loads, for a byte that has already been sent to gravity.
///
/// `CMP #$05` is against the WHOLE byte, not the low three, so `$85` would take `$3D`: the one
/// value the corpus holds for the slow arm is `$05` (83 of 273 220 live slot-frames, on id `$12`).
pub fn animal_gravity(state: u8) -> u8 {
    if state == 0x05 {
        ANIMAL_GRAVITY_SLOW
    } else {
        ANIMAL_GRAVITY
    }
}

/// What one frame of `$BF63` -> `$BFD7` leaves an animal holding.
///
/// The three bytes are the slot-first triple, named by address because the two index conventions
/// are one row apart and have already caught this project out once: `$00A0+n` is the velocity and
/// `$0417+n`/`$0434+n` are its Y's 256ths and the force. Asking `$009F+n` instead of `$00A0+n`
/// asks the body's western neighbour, and for slot 0 it asks Mario (`docs/smb-facts.md`
/// "a body's velocity is `$00A0+n`", which corrects the entry that started this).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnimalFall {
    /// The px to add to the body's Y this frame, signed: the ROM's `$00CE,x` addend, which is the
    /// velocity plus the carry out of the 256ths add.
    pub delta: i8,
    /// The page term the ROM adds beside the low byte (`$00B5,x` for him, `$00B6+n` for a body):
    /// the sign of the velocity plus the carry out of the low-byte add.
    pub page: u8,
    /// `$00A0+n` after the frame.
    pub velocity: u8,
    /// `$0417+n` after the frame -- the Y's 256ths, which the mover keeps and the landing does
    /// not clear (`docs/smb-facts.md` "the snap clears the motion and keeps the sub-pixel phase",
    /// 22 witnesses).
    pub y_remainder: u8,
    /// `$0434+n` after the frame -- the force's 256ths.
    pub force: u8,
}

/// One frame of the animal's gravity entry `$BF63`, on the three bytes the body owns.
///
/// `$BF63` is three instructions and a jump: load `$3D` (or `$20` on state `$05`), load the cap
/// `$03` at `$BF94`, and reach `$BFD7` through `$BFAD`, which loads `A := $00` -- so the
/// `$C018` `PLA`/`BEQ` leg that throws a body UPWARD is not taken by a falling animal. That is
/// why `negative_leg` is false here and why this entry can never start a rise: a rise needs the
/// `$BF70`/`$BF75`/`$BF77` entries, whose initial velocity is read from the Y and whose force is
/// `$03`. `$E163`'s `$FD` bounce arm is one of them and has no witness; not modelled.
///
/// This is a call to [`mover_y`], not a second implementation of it: the same adder that moves
/// the player and every lift car, with the animal's constant and cap. A fourth version of the
/// arithmetic is how the last body law went wrong.
pub fn animal_fall(state: u8, velocity: u8, y_remainder: u8, force: u8, y_lo: u8) -> AnimalFall {
    let moved = mover_y(
        y_remainder,
        velocity,
        force,
        y_lo,
        animal_gravity(state),
        ANIMAL_CAP,
        false,
        0,
    );
    AnimalFall {
        delta: moved.delta.cast_signed(),
        page: moved.page,
        velocity: moved.velocity_hi,
        y_remainder: moved.remainder,
        force: moved.velocity_lo,
    }
}

/// The body's own rest pixel, `$E14F`: `Y := (Y AND $F0) OR $08`.
///
/// Residue **8**, and the player's own snap at `$DD47` is `AND #$f0` -- residue 0. Two laws eight
/// pixels apart, and the cheap world currently implements neither for a body: nothing has ever
/// moved a body's Y after its seed (SMB-464). Takes and returns a low byte, because that is the
/// width the ROM writes: `$E14F` never touches `$00B6+n`.
pub fn animal_rest_pixel(y_lo: u8) -> u8 {
    (y_lo & 0xf0) | 0x08
}

/// `$CAF9` -> `$BF92`: the kind-$0E hopper's unconditional vertical step.
pub fn hopper_fall(velocity: u8, y_remainder: u8, force: u8, y_lo: u8) -> AnimalFall {
    let moved = mover_y(y_remainder, velocity, force, y_lo, 0x1c, 3, false, 0);
    AnimalFall {
        delta: moved.delta.cast_signed(),
        page: moved.page,
        velocity: moved.velocity_hi,
        y_remainder: moved.remainder,
        force: moved.velocity_lo,
    }
}

/// Kind-$14 at $CEDF. The live fish uses $0D gravity and a five-pixel cap;
/// defeated fish use the shared $BF92 entry instead. The force-indexed read at
/// $CF02 extends beyond the five-byte table into adjacent ROM bytes.
pub fn flying_fish_fall(
    state: u8,
    velocity: u8,
    y_remainder: u8,
    force: u8,
    y_lo: u8,
) -> AnimalFall {
    if state & 0x20 != 0 {
        return hopper_fall(velocity, y_remainder, force, y_lo);
    }
    let moved = mover_y(y_remainder, velocity, force, y_lo, 0x0d, 5, false, 0);
    // $CED5-$CEE4, including the bytes following PRandomSubtracter.
    const SUBTRACT: [u8; 16] = [
        0xf8, 0xa0, 0x70, 0xbd, 0x00, 0x20, 0x20, 0x20, 0x00, 0x00, 0xb5, 0x1e, 0x29, 0x20, 0xf0,
        0x08,
    ];
    let difference = y_lo
        .wrapping_add(moved.delta)
        .wrapping_sub(SUBTRACT[usize::from(moved.velocity_lo >> 4)]);
    let distance = if difference & 0x80 == 0 {
        difference
    } else {
        difference.wrapping_neg()
    };
    AnimalFall {
        delta: moved.delta.cast_signed(),
        page: moved.page,
        velocity: moved.velocity_hi,
        y_remainder: moved.remainder,
        force: moved
            .velocity_lo
            .wrapping_add(if distance < 8 { 0x10 } else { 0 }),
    }
}

/// The bytes that answer an **object's** own terrain probe as nothing (`$E1B5`).
///
/// A third alphabet, next to the player's wall set and [`crate::ring`]'s load-bearing set:
/// the object pass calls `$E1B5` on the byte it read and walks through these five on top of
/// `$00`.
///
/// ```text
/// $e1b5  c9 26 f0 0e   CMP #$26 / BEQ $e1c7      $e1b9  c9 c2 f0 0a   CMP #$c2 / BEQ $e1c7
/// $e1bd  c9 c3 f0 06   CMP #$c3 / BEQ $e1c7      $e1c1  c9 5f f0 02   CMP #$5f / BEQ $e1c7
/// $e1c5  c9 60         CMP #$60                          <- no branch: the RTS at $e1c7
/// $e1c7  60            RTS                                  answers with its flags
/// ```
///
/// A `$23` floor is a fourth thing again: `$E003`-`$E007` write `$00` through `($06),Y` and
/// the body takes the arm at `$E009`, which erases the cell and is not a turn. Not modelled.
pub const AHEAD_AIR_BYTES: [u8; 5] = [0x26, 0xc2, 0xc3, 0x5f, 0x60];

/// Whether a cell byte answers an object's probe as something to stop for.
pub fn ahead_solid(byte: u8) -> bool {
    byte != 0 && !AHEAD_AIR_BYTES.contains(&byte)
}

/// The cell under the feet: the sampler's slot `$15` offsets, `$E3B0[$15]` and `$E3CC[$15]`.
pub const FEET_PROBE: (i16, i16) = (0x08, 0x18);

/// The cell ahead and the cell under the feet, as `(x offset, y offset)`, for the facing this
/// body carries. `None` for a `$0046+n` the ROM asks nothing about.
///
/// ```text
/// $e104  a0 16 a9 02 85 eb   LDY #$16 / LDA #$02 / STA $eb    facing $02 asks slot $16 ...
/// $e11c  c6 eb c8            DEC $eb / INY                     ... and only facing $01 gets $17
/// $e11f  c0 18 90 e7         CPY #$18 / BCC $e10a              ... and nothing else is asked
/// $e3f3  b9 b0 e3 18 75 86   LDA $e3b0,Y / CLC / ADC $86,x     column = (x + $E3B0[slot]) >> 4
/// $e40d  b5 ce 18 79 cc e3   LDA $ce,x / CLC / ADC $e3cc,Y
/// $e413  29 f0 38 e9 20       AND #$f0 / SEC / SBC #$20       row = ((y + $E3CC[slot]) >> 4) - 2
/// ```
///
/// with `$E3B0[$16] = $00`, `$E3B0[$17] = $10`, `$E3CC[$16] = $E3CC[$17] = $14`, read out
/// of the tables at `$E3AD`-`$E3C7` and `$E3CC`-`$E3E7`. The west probe carries **no offset at
/// all**: a body facing west asks the column its own west pixel already stands in, so it
/// comes to rest flush with a face and not `$0E` away from one, and the east probe is `$10`
/// out, one pixel past the body's east edge.
pub fn ahead_offsets(facing: u8) -> Option<((i16, i16), (i16, i16))> {
    match facing {
        2 => Some(((0, 0x14), FEET_PROBE)),
        1 => Some(((0x10, 0x14), FEET_PROBE)),
        _ => None,
    }
}

/// `$DFC1`: whether the cartridge negates `$0058+n` and flips `$0046+n` this frame.
///
/// [`side_plan`] deliberately does not make this call. `$C8E0` runs `JSR $DFC1` (`$C8F1`)
/// three calls in front of `JSR $C905` (`$C902`), which dispatches the handler, so a body
/// that turns has turned **before** the byte [`side_plan`] is asked about, and its doc says
/// the caller owes that. SMB-441's f188 is the price of not owing it: the machine's `id $06`
/// reversed at 1-1's pipe face and the sketch's body kept walking west, and 13 px of sign
/// error had become about 90 px by f277.
///
/// `y` is the body's own Y byte (`$00CF+n`); `floor_solid` and `wall_solid` are the two cells
/// answered with [`ahead_solid`], not with the player's `blocks_side`.
///
/// Refused by the bytes and named rather than guessed:
///
/// * `id $05` and `id $0E` never reach this test. They jump to `$E185` and `$E163` at
///   `$DFDC`-`$DFE3`, which end at the same probe behind tests with no specimen in this
///   corpus -- so `false` here means "not modelled", never "the game would not turn".
/// * states `$01` and `$05` leave through `$E0A5` for ids other than `$06` and `$12`, into
///   the **flee-from-Mario** arm: `$E0BD`-`$E0CA` compares the sign of the difference at
///   `$E143` against `$0046+n` and turns a body that faces away from him, and `$E054`/`$E061`
///   stamp `$10` or `$F0` from table `$DFBF`. A second law, unwitnessed here: facts row
///   "State alphabet, per id" counts `$01` on 11 057 of 273 220 live slot-frames and `$05`
///   on 83, and no trace on disk prints `$0046+n`, so the arm cannot even be scored today.
pub fn object_turns(kind: u8, state: u8, y: u8, floor_solid: bool, wall_solid: bool) -> bool {
    // $dfc1 b5 1e 29 20 d0 f1: LDA $1e,x / AND #$20 / BNE $dfb8. Bit 5 runs no terrain pass,
    // which is the same bit $D86A uses to skip a body in the contact test.
    if state & 0x20 != 0 {
        return false;
    }
    // $e15b LDA $cf,x / ADC #$3e / CMP #$44 asks nothing below screen y 6, and $e100
    // LDA $cf,x / CMP #$20 / BCC $e123 returns before the probe from BOTH arms, so $20 is the
    // binding bound.
    if y < 0x20 {
        return false;
    }
    // $dfcc-$dff0: ids $07 and up get no test at all, except $12 and $2e, which fall in at
    // $dff2. $05 and $0e left by the two jumps above.
    if !matches!(kind, 0x00..=0x06 | 0x12 | 0x2e) {
        return false;
    }
    // $dff2 JSR $e1ae reads the cell under the feet and $e067 gates the LANDING arm on the Y
    // nibble that read left in $0004 ($e3a5 enters the sampler with A = 0, so $0004 is
    // y & $0f for an object -- see facts row "$0004 holds the sub-pixel remainder of whichever
    // axis the last probe read"). The gate is narrower than it looks: outside 8..=12 the BCS
    // at $e06e goes to $e0e2, which runs the airborne state table and then reaches $e0fe and
    // asks the cell ahead anyway. It gates the state machine, not the ask.
    if floor_solid && (y & 0x0f) >= 8 && (y & 0x0f) < 13 {
        // $e070 AND #$40 / BNE $e0cd: bit 6 returns without asking anything.
        if state & 0x40 != 0 {
            return false;
        }
        // $e076 ASL / BCC $e07e, $e07b JMP $e0fe for bit 7 and $e080 BEQ $e07b for state $00.
        // Every other value in $01..=$07 leaves through $e090, $e0a4 or $e0a5.
        if state & 0x80 == 0 && state != 0 {
            return false;
        }
        return wall_solid;
    }
    // $e0e2: nothing under the feet. An id $03 at state $00 turns on the spot without asking
    // ($e0e2 LDA $16,x / CMP #$03 / BNE $e0ec, $e0e8 LDA $1e,x / BEQ $e124) -- a flip with no
    // wall in it, which is what an "unexplained reversal" of that id would be.
    if kind == 0x03 && state == 0 {
        return true;
    }
    // $e115 BEQ (the cell is $00, no turn) and $e117/$e11a (a $E1B5 byte, no turn); anything
    // else reaches $e140 4c 36 db JMP $db36.
    wall_solid
}

/// `$DB36`-`$DB42`, the pair of stores one turn performs.
///
/// ```text
/// $db36  b5 58 49 ff a8 c8 94 58   LDA $58,x / EOR #$ff / TAY / INY / STY $58,x
/// $db3e  b5 46 49 03 95 46         LDA $46,x / EOR #$03 / STA $46,x
/// ```
///
/// Two's complement on the rate, so the magnitude survives and only the sign moves -- which
/// is why a census can recognise this arm and no other by `|motion|` being unchanged across a
/// flip -- and `$01 <-> $02` on the facing, because `^= 3` is the only way to say "the other
/// one" to a byte with two legal values.
pub fn negate_rate_and_facing(motion: u8, facing: u8) -> (u8, u8) {
    (motion.wrapping_neg(), facing ^ 3)
}

/// The rate `$CA77` puts in front of the mover, after the `$CAB4` nudge.
///
/// ```text
/// $cab4  LDA $58,x / PHA                       the rate, saved for $CAC5 to restore
/// $cab7  BPL $cabb / INY / INY                 Y += 2 when the rate is negative
/// $cabc  ADC $c9d0,Y                           $c9d0 = 00 e8 00 18
/// $cabf  STA $58,x
/// $cac1  JSR $bf02
/// ```
///
/// Y is 0 for every state below `$40` and for id `$2E`, and 1 for a state-$40 body - the
/// `$CAA9 CMP #$2E` case cannot arise inside this crate's animal ids, all of which are
/// below `$15`. Y 0 lands on `$c9d0[0]` or `[2]`, both `$00`, so an ordinary animal pays no
/// nudge and a state-$40 one pays `$E8` or `$18`: 24 sixteenths pulled **toward zero**, a
/// body that is being turned off sliding to a stop rather than the mover misbehaving.
/// State `$40` has never been sighted in 273 220 live slot-frames, so this arm is read from
/// the ROM and not scored - which is exactly the kind of row to say the quiet part about.
fn animal_rate(state: u8, motion: u8) -> u8 {
    if state & 0x40 == 0 {
        return motion;
    }
    if motion & 0x80 == 0 {
        motion.wrapping_add(0xE8)
    } else {
        motion.wrapping_add(0x18)
    }
}

/// Whether the object engine reached this body's handler at all on the frame in question.
///
/// Two gates, and they are not the same kind of thing. `$C8FA LDY $0747 / BNE $c902` is
/// traced: a nonzero mode-change latch skips the handler dispatch and jumps to the window
/// kill, which is the freeze on facts row "Mode-change freeze". The other is measured, not
/// traced: on every recorded frame where `$000E` is not `$08` the X bytes do not move, and
/// that is what turns MOVER-0R's four residues from four bugs into one rule - 33 of the 33
/// surviving `$28` misses and 6 of the `$06` ones are exactly this, the object loop never
/// reached them.
///
/// A rollout that steps bodies must ask this before [`side_plan`]; a body that moves during
/// a death animation is a body the cartridge never moved.
pub fn handler_runs(mode: u8, freeze: u8) -> bool {
    mode == 0x08 && freeze == 0
}

/// The NMI's seven-byte random shift register, shared by independent object channels.
pub(crate) fn advance_random(random: &mut [u8; 7]) {
    let mut carry = (random[0] ^ random[1]) & 2 != 0;
    for byte in random {
        let next = *byte & 1 != 0;
        *byte = (*byte >> 1) | (u8::from(carry) << 7);
        carry = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Planck's `PF201/bodyylaw00/out/MOVER00.txt`, first table, copied as the expectation:
    /// gravity `$3D`, cap 3, every byte zero at the first frame. The `dY` column is
    /// `0,0,0,1,1,1,2,1,2,2,3` and the total after 11 frames is **13 px** -- the same 13 px the
    /// 2-1 witness (`DS00_W2L1` s0, f134-f144) travels, which is the arithmetic SMB-464 refuted
    /// using the wrong constant.
    #[test]
    fn animal_fall_reproduces_the_3d_replay_frame_by_frame() {
        // (dY, velocity, force). The entry prints no Y-remainder column -- it is one of the bytes
        // the instrument still does not print -- so that byte is threaded through the loop and
        // asserted against nothing.
        let expect = [
            (0_i8, 0_u8, 61_u8),
            (0, 0, 122),
            (0, 0, 183),
            (1, 0, 244),
            (1, 1, 49),
            (1, 1, 110),
            (2, 1, 171),
            (1, 1, 232),
            (2, 2, 37),
            (2, 2, 98),
            (3, 2, 159),
        ];
        // (velocity, y_remainder, force), and the Y so the page term has something to carry into.
        let mut state = (0_u8, 0_u8, 0_u8);
        let mut y = 120_u8;
        let mut total = 0_i32;
        for (frame, (delta, velocity, force)) in expect.into_iter().enumerate() {
            let fell = animal_fall(0x01, state.0, state.1, state.2, y);
            total += i32::from(fell.delta);
            assert_eq!(
                fell.delta,
                delta,
                "frame {} dY: bytes before were {state:?}",
                frame + 1
            );
            assert_eq!(fell.velocity, velocity, "frame {} velocity", frame + 1);
            assert_eq!(fell.force, force, "frame {} force", frame + 1);
            y = y.wrapping_add_signed(fell.delta);
            state = (fell.velocity, fell.y_remainder, fell.force);
        }
        assert_eq!(total, 13, "the 11-frame total the witness also travels");
    }

    /// The same replay's clamp: with the cap at 3 a frame steps **4** px, because the step is
    /// velocity + carry, and the clamp only rewrites the pair once the force passes half a pixel.
    #[test]
    fn animal_fall_steps_four_px_at_the_cap_and_never_five() {
        let mut state = (3_u8, 0_u8, 98_u8);
        let mut max_step = 0_i8;
        for _ in 0..64 {
            let fell = animal_fall(0x01, state.0, state.1, state.2, 120);
            max_step = max_step.max(fell.delta);
            assert!(fell.velocity.cast_signed() <= 3, "velocity escaped the cap");
            state = (fell.velocity, fell.y_remainder, fell.force);
        }
        assert_eq!(
            max_step, 4,
            "cap 3 plus the 256ths carry is 4 px, and no more"
        );
    }

    /// The `$001E == $05` arm: 0.125 px a frame per frame, the slow sink the id `$12` witness
    /// measures at 31 px in 14 frames.
    #[test]
    fn animal_fall_uses_the_20_constant_only_for_state_05() {
        assert_eq!(animal_gravity(0x05), ANIMAL_GRAVITY_SLOW);
        assert_eq!(
            animal_gravity(0x85),
            ANIMAL_GRAVITY,
            "CMP #$05 is the whole byte"
        );
        assert_eq!(animal_gravity(0x01), ANIMAL_GRAVITY);
        let first = animal_fall(0x05, 0, 0, 0, 120);
        assert_eq!((first.delta, first.force), (0, 0x20));
        let mut state = (0_u8, 0_u8, 0_u8);
        let mut risen = 0;
        for _ in 0..5 {
            let fell = animal_fall(0x05, state.0, state.1, state.2, 120);
            risen += i32::from(fell.delta);
            state = (fell.velocity, fell.y_remainder, fell.force);
        }
        assert_eq!(risen, 1, "the $20 table's first five frames are 0,0,0,0,1");
    }

    /// The arm ladder, byte by byte, against the six tests quoted on
    /// [`animal_asks_gravity`].
    #[test]
    fn the_six_tests_pick_the_arms_in_their_written_order() {
        // Gravity: bit 6, bit 5, and low3 1, 2, 5.
        for state in [0x01_u8, 0x02, 0x05, 0x20, 0x21, 0x40, 0x41, 0x45, 0x61] {
            assert!(animal_asks_gravity(state), "{state:#04x} should ask");
        }
        // None: low3 0 with no bit 5/6, the $CAC8 low values, and bit 7 on its own.
        for state in [0x00_u8, 0x03, 0x04, 0x06, 0x07, 0x08, 0x80] {
            assert!(!animal_asks_gravity(state), "{state:#04x} should not ask");
        }
        // The bytes the ORDER decides, and not one of them has a specimen: the state census counts
        // `$00 $01 $04 $05` and nothing else (docs/smb-facts.md "State alphabet, per id", 273 220
        // live slot-frames), so this pair is the dispatch read off the ROM and NOT a measurement.
        // `$a0`/`$a1` carry bit 7 AND bit 5, and `$CA81` (bit 7) is tested before `$CA86` (bit 5),
        // so they ask nothing. `$c0`/`$e0` carry bit 6 as well, and `$CA7A` (bit 6) is tested
        // before both, so they ask.
        for state in [0xa0_u8, 0xa1, 0xa5] {
            assert!(
                !animal_asks_gravity(state),
                "{state:#04x} asks; bit 7 is tested first"
            );
        }
        for state in [0xc0_u8, 0xe0, 0xe5] {
            assert!(
                animal_asks_gravity(state),
                "{state:#04x} is silent; bit 6 is tested first"
            );
        }
    }

    /// `$E14F` writes residue 8 and nothing else, and it is a low-byte statement: a Y already at
    /// residue 8 does not move, so a body resting on the snap pixel is idempotent about it.
    #[test]
    fn the_rest_pixel_is_residue_eight_and_idempotent() {
        assert_eq!(
            animal_rest_pixel(106),
            104,
            "the 1-3 f386 witness: 106 -> 104"
        );
        assert_eq!(animal_rest_pixel(0x7f), 0x78);
        for y in 0..=255_u8 {
            let snapped = animal_rest_pixel(y);
            assert_eq!(snapped % 16, 8, "residue for {y}");
            assert_eq!(animal_rest_pixel(snapped), snapped, "not idempotent at {y}");
            assert_eq!(snapped & 0xf0, y & 0xf0, "the page bits moved for {y}");
        }
    }

    /// One recorded frame of one car, exactly as the dump named it.
    ///
    /// Every fixture in this module is a run somebody recorded on purpose: 5-3's vertical
    /// elevator, 3-3's patrol car, 7-4's drop lift. None of the bytes below was chosen to
    /// make a test pass, and that is the point - SMB-170's complaint about the sketch was
    /// that its floors move on a rule no recorded frame was ever asked to confirm.
    struct Recorded {
        y: u16,
        x: u16,
        y_remainder: u8,
        velocity_hi: u8,
        velocity_lo: u8,
        motion: u8,
        x_remainder: u8,
        /// Bit 7 of `$03A2+n` clear: the byte the cartridge stamped says somebody is on
        /// it. See [`Car::step`] for why the byte that belongs to a frame is the byte that
        /// frame's mover used, and so the byte the *next* step needs.
        ridden: bool,
    }

    /// Step a seeded car across a recorded future and demand every byte it leaves behind.
    ///
    /// The position is the claim a planner cares about; the five motion bytes are claimed
    /// as well, because a law that lands the position by accident while its velocity
    /// wanders is wrong on the following frame, and a test that only looked at the
    /// position would let it through for as long as the accident lasted.
    fn walk(label: &str, seed: MotionBytes, counter: u8, frames: &[Recorded]) {
        let mut car = Car::seed(seed, counter).expect("every fixture id has a handler");
        for (i, want) in frames.iter().enumerate() {
            let n = i + 1;
            let step = car.step(want.ridden);
            assert_eq!(step.y, want.y, "{label}: frame {n}, Y");
            assert_eq!(step.x, want.x, "{label}: frame {n}, X");
            assert_eq!(
                car.y_remainder, want.y_remainder,
                "{label}: frame {n}, $0417+n"
            );
            assert_eq!(
                car.velocity_hi, want.velocity_hi,
                "{label}: frame {n}, $00A0+n"
            );
            assert_eq!(
                car.velocity_lo, want.velocity_lo,
                "{label}: frame {n}, $0434+n"
            );
            assert_eq!(car.motion, want.motion, "{label}: frame {n}, $0058+n");
            assert_eq!(
                car.x_remainder, want.x_remainder,
                "{label}: frame {n}, $0401+n"
            );
        }
    }

    /// Which handler each id of the family gets, and which two ids get nothing.
    ///
    /// The table is SMB-143's reading of `$C98A`. `$24` is the named gap - its handler
    /// `$D432` moves its partner car as well as itself, and the corpus has never recorded
    /// one - and the rest of the byte is not the lift family at all.
    #[test]
    fn the_id_table_routes_every_lift_except_the_balance_lift() {
        assert_eq!(Law::from_kind(0x25), Some(Law::Chase));
        for kind in [0x26, 0x27, 0x2B, 0x2C] {
            assert_eq!(Law::from_kind(kind), Some(Law::Constant), "{kind:#04x}");
        }
        assert_eq!(Law::from_kind(0x28), Some(Law::Patrol));
        assert_eq!(Law::from_kind(0x29), Some(Law::Drop));
        assert_eq!(Law::from_kind(0x2A), Some(Law::Shuttle));
        assert_eq!(Law::from_kind(0x24), None, "$24 is read but not modellable");
        for kind in [0x00, 0x06, 0x23, 0x2D, 0xFF] {
            assert_eq!(
                Law::from_kind(kind),
                None,
                "{kind:#04x} is not in the family"
            );
        }
    }

    /// 3-3's patrol car from the frame it was born on, twenty-six frames.
    ///
    /// Two things happen here and the sketch's floor step gets both wrong.
    ///
    /// * The seed frame says rate 0 and accumulator 0, and the car moves 1 px west on
    ///   the very next frame: `$CB49` fires because `$0009 + 1 == $20`, the ramp takes
    ///   the magnitude from 0 to 1, and `$BF0F` turns 1/16 into -1 px because the
    ///   accumulator is at `$00` and the add is `$F0`. A floor built from a position
    ///   difference with no previous frame is *at rest*, which is the wrong answer on
    ///   frame one, and SMB-168's design note is about exactly this lie.
    /// * Then it travels 0.875 px a frame and stands still on most frames while the
    ///   accumulator drains: X holds at `$01DF` for eight frames while `$58` runs 1, 1,
    ///   1, 1, 2, 2, 2, 2 and `$401` runs `$F0, $E0, $D0, $C0, `$A0`, `$80`, `$60`,
    ///   `$40`. A constant integer step repeats a number the cartridge never repeats.
    #[test]
    fn a_patrol_car_walks_on_the_accumulator_and_not_on_its_last_step() {
        walk(
            "3-3 patrol (lift-3-3.txt slot 1)",
            MotionBytes {
                kind: 0x28,
                x: 0x01E0,
                y: 0x0140,
                motion: 0x00,
                velocity_hi: 0x00,
                velocity_lo: 0x00,
                y_remainder: 0x00,
                x_remainder: 0x00,
            },
            0x1F,
            &[
                Recorded {
                    y: 0x0140,
                    x: 0x01DF,
                    y_remainder: 0x00,
                    velocity_hi: 0x00,
                    velocity_lo: 0x00,
                    motion: 0x01,
                    x_remainder: 0xF0,
                    ridden: false,
                }, // f122  fc=20
                Recorded {
                    y: 0x0140,
                    x: 0x01DF,
                    y_remainder: 0x00,
                    velocity_hi: 0x00,
                    velocity_lo: 0x00,
                    motion: 0x01,
                    x_remainder: 0xE0,
                    ridden: false,
                }, // f123  fc=21
                Recorded {
                    y: 0x0140,
                    x: 0x01DF,
                    y_remainder: 0x00,
                    velocity_hi: 0x00,
                    velocity_lo: 0x00,
                    motion: 0x01,
                    x_remainder: 0xD0,
                    ridden: false,
                }, // f124  fc=22
                Recorded {
                    y: 0x0140,
                    x: 0x01DF,
                    y_remainder: 0x00,
                    velocity_hi: 0x00,
                    velocity_lo: 0x00,
                    motion: 0x01,
                    x_remainder: 0xC0,
                    ridden: false,
                }, // f125  fc=23
                Recorded {
                    y: 0x0140,
                    x: 0x01DF,
                    y_remainder: 0x00,
                    velocity_hi: 0x00,
                    velocity_lo: 0x00,
                    motion: 0x02,
                    x_remainder: 0xA0,
                    ridden: false,
                }, // f126  fc=24
                Recorded {
                    y: 0x0140,
                    x: 0x01DF,
                    y_remainder: 0x00,
                    velocity_hi: 0x00,
                    velocity_lo: 0x00,
                    motion: 0x02,
                    x_remainder: 0x80,
                    ridden: false,
                }, // f127  fc=25
                Recorded {
                    y: 0x0140,
                    x: 0x01DF,
                    y_remainder: 0x00,
                    velocity_hi: 0x00,
                    velocity_lo: 0x00,
                    motion: 0x02,
                    x_remainder: 0x60,
                    ridden: false,
                }, // f128  fc=26
                Recorded {
                    y: 0x0140,
                    x: 0x01DF,
                    y_remainder: 0x00,
                    velocity_hi: 0x00,
                    velocity_lo: 0x00,
                    motion: 0x02,
                    x_remainder: 0x40,
                    ridden: false,
                }, // f129  fc=27
                Recorded {
                    y: 0x0140,
                    x: 0x01DF,
                    y_remainder: 0x00,
                    velocity_hi: 0x00,
                    velocity_lo: 0x00,
                    motion: 0x03,
                    x_remainder: 0x10,
                    ridden: false,
                }, // f130  fc=28
                Recorded {
                    y: 0x0140,
                    x: 0x01DE,
                    y_remainder: 0x00,
                    velocity_hi: 0x00,
                    velocity_lo: 0x00,
                    motion: 0x03,
                    x_remainder: 0xE0,
                    ridden: false,
                }, // f131  fc=29
                Recorded {
                    y: 0x0140,
                    x: 0x01DE,
                    y_remainder: 0x00,
                    velocity_hi: 0x00,
                    velocity_lo: 0x00,
                    motion: 0x03,
                    x_remainder: 0xB0,
                    ridden: false,
                }, // f132  fc=2A
                Recorded {
                    y: 0x0140,
                    x: 0x01DE,
                    y_remainder: 0x00,
                    velocity_hi: 0x00,
                    velocity_lo: 0x00,
                    motion: 0x03,
                    x_remainder: 0x80,
                    ridden: false,
                }, // f133  fc=2B
                Recorded {
                    y: 0x0140,
                    x: 0x01DE,
                    y_remainder: 0x00,
                    velocity_hi: 0x00,
                    velocity_lo: 0x00,
                    motion: 0x04,
                    x_remainder: 0x40,
                    ridden: false,
                }, // f134  fc=2C
                Recorded {
                    y: 0x0140,
                    x: 0x01DE,
                    y_remainder: 0x00,
                    velocity_hi: 0x00,
                    velocity_lo: 0x00,
                    motion: 0x04,
                    x_remainder: 0x00,
                    ridden: false,
                }, // f135  fc=2D
                Recorded {
                    y: 0x0140,
                    x: 0x01DD,
                    y_remainder: 0x00,
                    velocity_hi: 0x00,
                    velocity_lo: 0x00,
                    motion: 0x04,
                    x_remainder: 0xC0,
                    ridden: false,
                }, // f136  fc=2E
                Recorded {
                    y: 0x0140,
                    x: 0x01DD,
                    y_remainder: 0x00,
                    velocity_hi: 0x00,
                    velocity_lo: 0x00,
                    motion: 0x04,
                    x_remainder: 0x80,
                    ridden: false,
                }, // f137  fc=2F
                Recorded {
                    y: 0x0140,
                    x: 0x01DD,
                    y_remainder: 0x00,
                    velocity_hi: 0x00,
                    velocity_lo: 0x00,
                    motion: 0x05,
                    x_remainder: 0x30,
                    ridden: false,
                }, // f138  fc=30
                Recorded {
                    y: 0x0140,
                    x: 0x01DC,
                    y_remainder: 0x00,
                    velocity_hi: 0x00,
                    velocity_lo: 0x00,
                    motion: 0x05,
                    x_remainder: 0xE0,
                    ridden: false,
                }, // f139  fc=31
                Recorded {
                    y: 0x0140,
                    x: 0x01DC,
                    y_remainder: 0x00,
                    velocity_hi: 0x00,
                    velocity_lo: 0x00,
                    motion: 0x05,
                    x_remainder: 0x90,
                    ridden: false,
                }, // f140  fc=32
                Recorded {
                    y: 0x0140,
                    x: 0x01DC,
                    y_remainder: 0x00,
                    velocity_hi: 0x00,
                    velocity_lo: 0x00,
                    motion: 0x05,
                    x_remainder: 0x40,
                    ridden: false,
                }, // f141  fc=33
                Recorded {
                    y: 0x0140,
                    x: 0x01DB,
                    y_remainder: 0x00,
                    velocity_hi: 0x00,
                    velocity_lo: 0x00,
                    motion: 0x06,
                    x_remainder: 0xE0,
                    ridden: false,
                }, // f142  fc=34
                Recorded {
                    y: 0x0140,
                    x: 0x01DB,
                    y_remainder: 0x00,
                    velocity_hi: 0x00,
                    velocity_lo: 0x00,
                    motion: 0x06,
                    x_remainder: 0x80,
                    ridden: false,
                }, // f143  fc=35
                Recorded {
                    y: 0x0140,
                    x: 0x01DB,
                    y_remainder: 0x00,
                    velocity_hi: 0x00,
                    velocity_lo: 0x00,
                    motion: 0x06,
                    x_remainder: 0x20,
                    ridden: false,
                }, // f144  fc=36
                Recorded {
                    y: 0x0140,
                    x: 0x01DA,
                    y_remainder: 0x00,
                    velocity_hi: 0x00,
                    velocity_lo: 0x00,
                    motion: 0x06,
                    x_remainder: 0xC0,
                    ridden: false,
                }, // f145  fc=37
                Recorded {
                    y: 0x0140,
                    x: 0x01DA,
                    y_remainder: 0x00,
                    velocity_hi: 0x00,
                    velocity_lo: 0x00,
                    motion: 0x07,
                    x_remainder: 0x50,
                    ridden: false,
                }, // f146  fc=38
                Recorded {
                    y: 0x0140,
                    x: 0x01D9,
                    y_remainder: 0x00,
                    velocity_hi: 0x00,
                    velocity_lo: 0x00,
                    motion: 0x07,
                    x_remainder: 0xE0,
                    ridden: false,
                }, // f147  fc=39
            ],
        );
    }

    /// 5-3's elevator through the moment its velocity reaches zero, forty frames.
    ///
    /// This is the specimen SMB-170 found: a `$25` decelerating into its target row,
    /// arriving, and starting to fall again. Between frames 12 and 14 the velocity goes
    /// to zero, and `$D5D3`'s `LDA $a0,x / ORA $0434,x / BNE $d5ef` falls through to
    /// `$D5DA STA $0417,x` - with A already 0, so the Y remainder is *cleared* on the way
    /// to both branches. The recording agrees: `$0417+n` is `$AC` on the frame the
    /// velocity arrives and `$00` on the frame after.
    ///
    /// law.py performed that write on one branch only, and iterated ninety frames it
    /// drifted on 49 of them. Forty frames is where the drift first shows here, which is
    /// a nicer property in a test than a rate: this fixture fails if the clear is moved,
    /// dropped, or applied to the chase branch.
    #[test]
    fn an_idle_chaser_clears_its_remainder_on_the_way_to_both_branches() {
        walk(
            "5-3 elevator (rw-6-3-ride.txt slot 0)",
            MotionBytes {
                kind: 0x25,
                x: 0x01C0,
                y: 0x014E,
                motion: 0x90,
                velocity_hi: 0xFF,
                velocity_lo: 0xBF,
                y_remainder: 0x73,
                x_remainder: 0x30,
            },
            0xA9,
            &[
                Recorded {
                    y: 0x014E,
                    x: 0x01C0,
                    y_remainder: 0x32,
                    velocity_hi: 0xFF,
                    velocity_lo: 0xC4,
                    motion: 0x90,
                    x_remainder: 0x30,
                    ridden: true,
                }, // f261  fc=AA
                Recorded {
                    y: 0x014D,
                    x: 0x01C0,
                    y_remainder: 0xF6,
                    velocity_hi: 0xFF,
                    velocity_lo: 0xC9,
                    motion: 0x90,
                    x_remainder: 0x30,
                    ridden: true,
                }, // f262  fc=AB
                Recorded {
                    y: 0x014D,
                    x: 0x01C0,
                    y_remainder: 0xBF,
                    velocity_hi: 0xFF,
                    velocity_lo: 0xCE,
                    motion: 0x90,
                    x_remainder: 0x30,
                    ridden: true,
                }, // f263  fc=AC
                Recorded {
                    y: 0x014D,
                    x: 0x01C0,
                    y_remainder: 0x8D,
                    velocity_hi: 0xFF,
                    velocity_lo: 0xD3,
                    motion: 0x90,
                    x_remainder: 0x30,
                    ridden: true,
                }, // f264  fc=AD
                Recorded {
                    y: 0x014D,
                    x: 0x01C0,
                    y_remainder: 0x60,
                    velocity_hi: 0xFF,
                    velocity_lo: 0xD8,
                    motion: 0x90,
                    x_remainder: 0x30,
                    ridden: true,
                }, // f265  fc=AE
                Recorded {
                    y: 0x014D,
                    x: 0x01C0,
                    y_remainder: 0x38,
                    velocity_hi: 0xFF,
                    velocity_lo: 0xDD,
                    motion: 0x90,
                    x_remainder: 0x30,
                    ridden: true,
                }, // f266  fc=AF
                Recorded {
                    y: 0x014D,
                    x: 0x01C0,
                    y_remainder: 0x15,
                    velocity_hi: 0xFF,
                    velocity_lo: 0xE2,
                    motion: 0x90,
                    x_remainder: 0x30,
                    ridden: true,
                }, // f267  fc=B0
                Recorded {
                    y: 0x014C,
                    x: 0x01C0,
                    y_remainder: 0xF7,
                    velocity_hi: 0xFF,
                    velocity_lo: 0xE7,
                    motion: 0x90,
                    x_remainder: 0x30,
                    ridden: true,
                }, // f268  fc=B1
                Recorded {
                    y: 0x014C,
                    x: 0x01C0,
                    y_remainder: 0xDE,
                    velocity_hi: 0xFF,
                    velocity_lo: 0xEC,
                    motion: 0x90,
                    x_remainder: 0x30,
                    ridden: true,
                }, // f269  fc=B2
                Recorded {
                    y: 0x014C,
                    x: 0x01C0,
                    y_remainder: 0xCA,
                    velocity_hi: 0xFF,
                    velocity_lo: 0xF1,
                    motion: 0x90,
                    x_remainder: 0x30,
                    ridden: true,
                }, // f270  fc=B3
                Recorded {
                    y: 0x014C,
                    x: 0x01C0,
                    y_remainder: 0xBB,
                    velocity_hi: 0xFF,
                    velocity_lo: 0xF6,
                    motion: 0x90,
                    x_remainder: 0x30,
                    ridden: true,
                }, // f271  fc=B4
                Recorded {
                    y: 0x014C,
                    x: 0x01C0,
                    y_remainder: 0xB1,
                    velocity_hi: 0xFF,
                    velocity_lo: 0xFB,
                    motion: 0x90,
                    x_remainder: 0x30,
                    ridden: true,
                }, // f272  fc=B5
                Recorded {
                    y: 0x014C,
                    x: 0x01C0,
                    y_remainder: 0xAC,
                    velocity_hi: 0x00,
                    velocity_lo: 0x00,
                    motion: 0x90,
                    x_remainder: 0x30,
                    ridden: true,
                }, // f273  fc=B6
                Recorded {
                    y: 0x014C,
                    x: 0x01C0,
                    y_remainder: 0x00,
                    velocity_hi: 0x00,
                    velocity_lo: 0x05,
                    motion: 0x90,
                    x_remainder: 0x30,
                    ridden: true,
                }, // f274  fc=B7
                Recorded {
                    y: 0x014C,
                    x: 0x01C0,
                    y_remainder: 0x05,
                    velocity_hi: 0x00,
                    velocity_lo: 0x0A,
                    motion: 0x90,
                    x_remainder: 0x30,
                    ridden: true,
                }, // f275  fc=B8
                Recorded {
                    y: 0x014C,
                    x: 0x01C0,
                    y_remainder: 0x0F,
                    velocity_hi: 0x00,
                    velocity_lo: 0x0F,
                    motion: 0x90,
                    x_remainder: 0x30,
                    ridden: true,
                }, // f276  fc=B9
                Recorded {
                    y: 0x014C,
                    x: 0x01C0,
                    y_remainder: 0x1E,
                    velocity_hi: 0x00,
                    velocity_lo: 0x14,
                    motion: 0x90,
                    x_remainder: 0x30,
                    ridden: true,
                }, // f277  fc=BA
                Recorded {
                    y: 0x014C,
                    x: 0x01C0,
                    y_remainder: 0x32,
                    velocity_hi: 0x00,
                    velocity_lo: 0x19,
                    motion: 0x90,
                    x_remainder: 0x30,
                    ridden: true,
                }, // f278  fc=BB
                Recorded {
                    y: 0x014C,
                    x: 0x01C0,
                    y_remainder: 0x4B,
                    velocity_hi: 0x00,
                    velocity_lo: 0x1E,
                    motion: 0x90,
                    x_remainder: 0x30,
                    ridden: true,
                }, // f279  fc=BC
                Recorded {
                    y: 0x014C,
                    x: 0x01C0,
                    y_remainder: 0x69,
                    velocity_hi: 0x00,
                    velocity_lo: 0x23,
                    motion: 0x90,
                    x_remainder: 0x30,
                    ridden: true,
                }, // f280  fc=BD
                Recorded {
                    y: 0x014C,
                    x: 0x01C0,
                    y_remainder: 0x8C,
                    velocity_hi: 0x00,
                    velocity_lo: 0x28,
                    motion: 0x90,
                    x_remainder: 0x30,
                    ridden: true,
                }, // f281  fc=BE
                Recorded {
                    y: 0x014C,
                    x: 0x01C0,
                    y_remainder: 0xB4,
                    velocity_hi: 0x00,
                    velocity_lo: 0x2D,
                    motion: 0x90,
                    x_remainder: 0x30,
                    ridden: true,
                }, // f282  fc=BF
                Recorded {
                    y: 0x014C,
                    x: 0x01C0,
                    y_remainder: 0xE1,
                    velocity_hi: 0x00,
                    velocity_lo: 0x32,
                    motion: 0x90,
                    x_remainder: 0x30,
                    ridden: true,
                }, // f283  fc=C0
                Recorded {
                    y: 0x014D,
                    x: 0x01C0,
                    y_remainder: 0x13,
                    velocity_hi: 0x00,
                    velocity_lo: 0x37,
                    motion: 0x90,
                    x_remainder: 0x30,
                    ridden: true,
                }, // f284  fc=C1
                Recorded {
                    y: 0x014D,
                    x: 0x01C0,
                    y_remainder: 0x4A,
                    velocity_hi: 0x00,
                    velocity_lo: 0x3C,
                    motion: 0x90,
                    x_remainder: 0x30,
                    ridden: true,
                }, // f285  fc=C2
                Recorded {
                    y: 0x014D,
                    x: 0x01C0,
                    y_remainder: 0x86,
                    velocity_hi: 0x00,
                    velocity_lo: 0x41,
                    motion: 0x90,
                    x_remainder: 0x30,
                    ridden: true,
                }, // f286  fc=C3
                Recorded {
                    y: 0x014D,
                    x: 0x01C0,
                    y_remainder: 0xC7,
                    velocity_hi: 0x00,
                    velocity_lo: 0x46,
                    motion: 0x90,
                    x_remainder: 0x30,
                    ridden: true,
                }, // f287  fc=C4
                Recorded {
                    y: 0x014E,
                    x: 0x01C0,
                    y_remainder: 0x0D,
                    velocity_hi: 0x00,
                    velocity_lo: 0x4B,
                    motion: 0x90,
                    x_remainder: 0x30,
                    ridden: true,
                }, // f288  fc=C5
                Recorded {
                    y: 0x014E,
                    x: 0x01C0,
                    y_remainder: 0x58,
                    velocity_hi: 0x00,
                    velocity_lo: 0x50,
                    motion: 0x90,
                    x_remainder: 0x30,
                    ridden: true,
                }, // f289  fc=C6
                Recorded {
                    y: 0x014E,
                    x: 0x01C0,
                    y_remainder: 0xA8,
                    velocity_hi: 0x00,
                    velocity_lo: 0x55,
                    motion: 0x90,
                    x_remainder: 0x30,
                    ridden: true,
                }, // f290  fc=C7
                Recorded {
                    y: 0x014E,
                    x: 0x01C0,
                    y_remainder: 0xFD,
                    velocity_hi: 0x00,
                    velocity_lo: 0x5A,
                    motion: 0x90,
                    x_remainder: 0x30,
                    ridden: true,
                }, // f291  fc=C8
                Recorded {
                    y: 0x014F,
                    x: 0x01C0,
                    y_remainder: 0x57,
                    velocity_hi: 0x00,
                    velocity_lo: 0x5F,
                    motion: 0x90,
                    x_remainder: 0x30,
                    ridden: true,
                }, // f292  fc=C9
                Recorded {
                    y: 0x014F,
                    x: 0x01C0,
                    y_remainder: 0xB6,
                    velocity_hi: 0x00,
                    velocity_lo: 0x64,
                    motion: 0x90,
                    x_remainder: 0x30,
                    ridden: true,
                }, // f293  fc=CA
                Recorded {
                    y: 0x0150,
                    x: 0x01C0,
                    y_remainder: 0x1A,
                    velocity_hi: 0x00,
                    velocity_lo: 0x69,
                    motion: 0x90,
                    x_remainder: 0x30,
                    ridden: true,
                }, // f294  fc=CB
                Recorded {
                    y: 0x0150,
                    x: 0x01C0,
                    y_remainder: 0x83,
                    velocity_hi: 0x00,
                    velocity_lo: 0x6E,
                    motion: 0x90,
                    x_remainder: 0x30,
                    ridden: true,
                }, // f295  fc=CC
                Recorded {
                    y: 0x0150,
                    x: 0x01C0,
                    y_remainder: 0xF1,
                    velocity_hi: 0x00,
                    velocity_lo: 0x73,
                    motion: 0x90,
                    x_remainder: 0x30,
                    ridden: true,
                }, // f296  fc=CD
                Recorded {
                    y: 0x0151,
                    x: 0x01C0,
                    y_remainder: 0x64,
                    velocity_hi: 0x00,
                    velocity_lo: 0x78,
                    motion: 0x90,
                    x_remainder: 0x30,
                    ridden: true,
                }, // f297  fc=CE
                Recorded {
                    y: 0x0151,
                    x: 0x01C0,
                    y_remainder: 0xDC,
                    velocity_hi: 0x00,
                    velocity_lo: 0x7D,
                    motion: 0x90,
                    x_remainder: 0x30,
                    ridden: true,
                }, // f298  fc=CF
                Recorded {
                    y: 0x0152,
                    x: 0x01C0,
                    y_remainder: 0x59,
                    velocity_hi: 0x00,
                    velocity_lo: 0x82,
                    motion: 0x90,
                    x_remainder: 0x30,
                    ridden: true,
                }, // f299  fc=D0
                Recorded {
                    y: 0x0152,
                    x: 0x01C0,
                    y_remainder: 0xDB,
                    velocity_hi: 0x00,
                    velocity_lo: 0x87,
                    motion: 0x90,
                    x_remainder: 0x30,
                    ridden: true,
                }, // f300  fc=D1
            ],
        );
    }

    /// 7-4's drop lift, idle, then ridden, then falling at its cap.
    ///
    /// The car does not move while nobody is on it - `$D631 LDA $03A2,X / BMI $D63C`
    /// returns without touching even the remainder - and once it is ridden it accelerates
    /// down at `$7F`/256 px per frame per frame to the cap of 2 px per frame and never
    /// slows: `$BF88` loads A = 0, so the mover's whole negative leg at `$C018` is
    /// skipped. Frames 3 and 4 of the ride are the ramp's first two steps and frame 5 is
    /// the first px.
    ///
    /// The `ridden` column is the recorded rider byte *of the frame being stepped*, which
    /// is the byte that frame's mover read. Feeding the law the byte from the frame before
    /// instead - what a rollout that never re-asks the question does, and what SMB-143's
    /// scorer happened to do - starts this drop two frames late: the position is still
    /// right for two frames because the first two ridden steps are 0 px, and wrong from
    /// frame 5.
    #[test]
    fn a_drop_lift_steps_only_while_it_carries_and_never_backwards() {
        walk(
            "7-4 drop lift (lift-7-4-ride.txt slot 0)",
            MotionBytes {
                kind: 0x29,
                x: 0x0120,
                y: 0x0170,
                motion: 0x00,
                velocity_hi: 0x00,
                velocity_lo: 0x00,
                y_remainder: 0x00,
                x_remainder: 0x00,
            },
            0x3C,
            &[
                Recorded {
                    y: 0x0170,
                    x: 0x0120,
                    y_remainder: 0x00,
                    velocity_hi: 0x00,
                    velocity_lo: 0x00,
                    motion: 0x00,
                    x_remainder: 0x00,
                    ridden: false,
                }, // f151  fc=3D
                Recorded {
                    y: 0x0170,
                    x: 0x0120,
                    y_remainder: 0x00,
                    velocity_hi: 0x00,
                    velocity_lo: 0x00,
                    motion: 0x00,
                    x_remainder: 0x00,
                    ridden: false,
                }, // f152  fc=3E
                Recorded {
                    y: 0x0170,
                    x: 0x0120,
                    y_remainder: 0x00,
                    velocity_hi: 0x00,
                    velocity_lo: 0x7F,
                    motion: 0x00,
                    x_remainder: 0x00,
                    ridden: true,
                }, // f153  fc=3F
                Recorded {
                    y: 0x0170,
                    x: 0x0120,
                    y_remainder: 0x7F,
                    velocity_hi: 0x00,
                    velocity_lo: 0xFE,
                    motion: 0x00,
                    x_remainder: 0x00,
                    ridden: true,
                }, // f154  fc=40
                Recorded {
                    y: 0x0171,
                    x: 0x0120,
                    y_remainder: 0x7D,
                    velocity_hi: 0x01,
                    velocity_lo: 0x7D,
                    motion: 0x00,
                    x_remainder: 0x00,
                    ridden: true,
                }, // f155  fc=41
                Recorded {
                    y: 0x0172,
                    x: 0x0120,
                    y_remainder: 0xFA,
                    velocity_hi: 0x01,
                    velocity_lo: 0xFC,
                    motion: 0x00,
                    x_remainder: 0x00,
                    ridden: true,
                }, // f156  fc=42
                Recorded {
                    y: 0x0174,
                    x: 0x0120,
                    y_remainder: 0xF6,
                    velocity_hi: 0x02,
                    velocity_lo: 0x7B,
                    motion: 0x00,
                    x_remainder: 0x00,
                    ridden: true,
                }, // f157  fc=43
                Recorded {
                    y: 0x0177,
                    x: 0x0120,
                    y_remainder: 0x71,
                    velocity_hi: 0x02,
                    velocity_lo: 0x00,
                    motion: 0x00,
                    x_remainder: 0x00,
                    ridden: true,
                }, // f158  fc=44
                Recorded {
                    y: 0x0179,
                    x: 0x0120,
                    y_remainder: 0x71,
                    velocity_hi: 0x02,
                    velocity_lo: 0x7F,
                    motion: 0x00,
                    x_remainder: 0x00,
                    ridden: true,
                }, // f159  fc=45
                Recorded {
                    y: 0x017B,
                    x: 0x0120,
                    y_remainder: 0xF0,
                    velocity_hi: 0x02,
                    velocity_lo: 0x00,
                    motion: 0x00,
                    x_remainder: 0x00,
                    ridden: true,
                }, // f160  fc=46
                Recorded {
                    y: 0x017D,
                    x: 0x0120,
                    y_remainder: 0xF0,
                    velocity_hi: 0x02,
                    velocity_lo: 0x7F,
                    motion: 0x00,
                    x_remainder: 0x00,
                    ridden: true,
                }, // f161  fc=47
                Recorded {
                    y: 0x0180,
                    x: 0x0120,
                    y_remainder: 0x6F,
                    velocity_hi: 0x02,
                    velocity_lo: 0x00,
                    motion: 0x00,
                    x_remainder: 0x00,
                    ridden: true,
                }, // f162  fc=48
                Recorded {
                    y: 0x0182,
                    x: 0x0120,
                    y_remainder: 0x6F,
                    velocity_hi: 0x02,
                    velocity_lo: 0x7F,
                    motion: 0x00,
                    x_remainder: 0x00,
                    ridden: true,
                }, // f163  fc=49
                Recorded {
                    y: 0x0184,
                    x: 0x0120,
                    y_remainder: 0xEE,
                    velocity_hi: 0x02,
                    velocity_lo: 0x00,
                    motion: 0x00,
                    x_remainder: 0x00,
                    ridden: true,
                }, // f164  fc=4A
                Recorded {
                    y: 0x0186,
                    x: 0x0120,
                    y_remainder: 0xEE,
                    velocity_hi: 0x02,
                    velocity_lo: 0x7F,
                    motion: 0x00,
                    x_remainder: 0x00,
                    ridden: true,
                }, // f165  fc=4B
                Recorded {
                    y: 0x0189,
                    x: 0x0120,
                    y_remainder: 0x6D,
                    velocity_hi: 0x02,
                    velocity_lo: 0x00,
                    motion: 0x00,
                    x_remainder: 0x00,
                    ridden: true,
                }, // f166  fc=4C
                Recorded {
                    y: 0x018B,
                    x: 0x0120,
                    y_remainder: 0x6D,
                    velocity_hi: 0x02,
                    velocity_lo: 0x7F,
                    motion: 0x00,
                    x_remainder: 0x00,
                    ridden: true,
                }, // f167  fc=4D
                Recorded {
                    y: 0x018D,
                    x: 0x0120,
                    y_remainder: 0xEC,
                    velocity_hi: 0x02,
                    velocity_lo: 0x00,
                    motion: 0x00,
                    x_remainder: 0x00,
                    ridden: true,
                }, // f168  fc=4E
                Recorded {
                    y: 0x018F,
                    x: 0x0120,
                    y_remainder: 0xEC,
                    velocity_hi: 0x02,
                    velocity_lo: 0x7F,
                    motion: 0x00,
                    x_remainder: 0x00,
                    ridden: true,
                }, // f169  fc=4F
                Recorded {
                    y: 0x0192,
                    x: 0x0120,
                    y_remainder: 0x6B,
                    velocity_hi: 0x02,
                    velocity_lo: 0x00,
                    motion: 0x00,
                    x_remainder: 0x00,
                    ridden: true,
                }, // f170  fc=50
                Recorded {
                    y: 0x0194,
                    x: 0x0120,
                    y_remainder: 0x6B,
                    velocity_hi: 0x02,
                    velocity_lo: 0x7F,
                    motion: 0x00,
                    x_remainder: 0x00,
                    ridden: true,
                }, // f171  fc=51
                Recorded {
                    y: 0x0196,
                    x: 0x0120,
                    y_remainder: 0xEA,
                    velocity_hi: 0x02,
                    velocity_lo: 0x00,
                    motion: 0x00,
                    x_remainder: 0x00,
                    ridden: true,
                }, // f172  fc=52
                Recorded {
                    y: 0x0198,
                    x: 0x0120,
                    y_remainder: 0xEA,
                    velocity_hi: 0x02,
                    velocity_lo: 0x7F,
                    motion: 0x00,
                    x_remainder: 0x00,
                    ridden: true,
                }, // f173  fc=53
                Recorded {
                    y: 0x019B,
                    x: 0x0120,
                    y_remainder: 0x69,
                    velocity_hi: 0x02,
                    velocity_lo: 0x00,
                    motion: 0x00,
                    x_remainder: 0x00,
                    ridden: true,
                }, // f174  fc=54
                Recorded {
                    y: 0x019D,
                    x: 0x0120,
                    y_remainder: 0x69,
                    velocity_hi: 0x02,
                    velocity_lo: 0x7F,
                    motion: 0x00,
                    x_remainder: 0x00,
                    ridden: true,
                }, // f175  fc=55
                Recorded {
                    y: 0x019F,
                    x: 0x0120,
                    y_remainder: 0xE8,
                    velocity_hi: 0x02,
                    velocity_lo: 0x00,
                    motion: 0x00,
                    x_remainder: 0x00,
                    ridden: true,
                }, // f176  fc=56
            ],
        );
    }

    /// A `$28` has no vertical law, so nothing a patrol car does may touch its Y.
    ///
    /// Cheap to say and worth a test: SMB-143 found Y unmoved on all 106 499 live `$28`
    /// slot-frames SMB-170 scored, and a transcription that ran the vertical mover here
    /// would send a 3-3 floor drifting down at gravity while the sprite stayed put.
    #[test]
    fn a_patrol_car_has_no_vertical_law() {
        let seed = MotionBytes {
            kind: 0x28,
            x: 0x01E0,
            y: 0x0140,
            motion: 0x0E,
            velocity_hi: 0x00,
            velocity_lo: 0x00,
            y_remainder: 0x00,
            x_remainder: 0x00,
        };
        let mut car = Car::seed(seed, 0x00).expect("a $28 has a handler");
        for _ in 0..200 {
            let step = car.step(false);
            assert_eq!(step.y, 0x0140, "the Y of a $28 is the Y it was born with");
            assert_eq!(step.dy, 0);
        }
    }

    /// The `$2B`/`$2C` class rolls its Y low byte and never carries into the page.
    ///
    /// `$D66A` adds `$00A0,x` into `$00CF,x` and `$D66E` stores it; there is no write to
    /// `$00B6,x` anywhere in `$D65B`. SMB-143 predicted the 255- and 256-px steps this
    /// leaves and `bigsteps.py` found 22 of them in the recording, exact under the law.
    /// A predictor that assembled a 16-bit Y first and added a signed velocity to it got
    /// every one of the 22 wrong, which is the reason this test exists and the reason the
    /// position here is kept as two bytes.
    #[test]
    fn a_class_two_car_rolls_its_y_low_byte_without_moving_the_page() {
        let seed = MotionBytes {
            kind: 0x2B,
            x: 0x0100,
            y: 0x01F8,
            motion: 0x00,
            velocity_hi: 0x08,
            velocity_lo: 0x00,
            y_remainder: 0x00,
            x_remainder: 0x00,
        };
        let mut car = Car::seed(seed, 0x00).expect("$2B is routed by the class table");
        let roll = car.step(false);
        assert_eq!(
            (roll.y, roll.dy),
            (0x0100, -248),
            "8 px *down* from Y 0x01F8 lands 248 px *up*: the low byte wrapped and the \
             page $00B6+n stayed at $01. The cartridge really does this - SMB-143's \
             bigsteps.py found 22 frames of it, 22 of the 27 steps over 16 px - and every \
             predictor that assembled a 16-bit Y and added a signed velocity got all 22."
        );
        let after = car.step(false);
        assert_eq!(
            (after.y, after.dy),
            (0x0108, 8),
            "and the next frame is ordinary again, because the page is only ever left \
             where it was"
        );
    }

    /// One frame is enough to seed the law, and that is the whole reason for the module.
    ///
    /// SMB-168's design note is about what a two-frame seed costs: `lift_floors` today
    /// returns "at rest" whenever there is no previous frame or the slot changed kind, and
    /// a parked `$28` reads as a floating platform while a parked Goomba reads as a hazard
    /// that never arrives. The law needs the bytes of frame `t` and nobody else.
    #[test]
    fn one_frame_seeds_the_law_and_two_frames_are_not_needed() {
        let seed = MotionBytes {
            kind: 0x25,
            x: 0x01C0,
            y: 0x01D0,
            motion: 0x90,
            velocity_hi: 0xFF,
            velocity_lo: 0xFB,
            y_remainder: 0x00,
            x_remainder: 0x30,
        };
        let mut car = Car::seed(seed, 0x0D).expect("a $25 has a handler");
        // The first pair of the 6-3 ride SMB-129 witnessed: Y $01D0 -> $01CF, one px up,
        // from a single frame and no knowledge of what came before.
        let step = car.step(false);
        assert_eq!((step.y, step.dy), (0x01CF, -1));
        assert_eq!(
            (step.x, step.dx),
            (0x01C0, 0),
            "and no horizontal law at all"
        );
    }

    /// Frames 182 to 189 of a 1-1 pipe probe, slot 0, a Goomba walking west.
    ///
    /// Every byte is what the dump named on that frame:
    /// `/home/oldman/.local/state/smb/PF67/edit70/ramp/probe12/w11-pipe-walk.txt`. The
    /// mover is seeded from frame 182 and walked, so this is the recording being asked
    /// whether the transcribed arithmetic ran, not an illustration of it.
    #[test]
    fn a_recorded_goomba_walks_on_the_movers_carry_and_not_on_its_rate_byte() {
        // (frame, X, $0401+n) as the dump printed them. $0058+n is $F8 on all eight rows
        // and $001E+n is $00 on all eight, so nothing else in the frame moves X.
        let recorded: [(u64, u16, u8); 8] = [
            (182, 308, 0x80),
            (183, 308, 0x00),
            (184, 307, 0x80),
            (185, 307, 0x00),
            (186, 306, 0x80),
            (187, 306, 0x00),
            (188, 305, 0x80),
            (189, 305, 0x00),
        ];
        let (first_frame, first_x, first_remainder) = recorded[0];
        let mut mover = Mover::new(first_x, 0xF8, first_remainder);
        for (n, (frame, x, remainder)) in recorded.iter().enumerate().skip(1) {
            let dx = mover.step();
            assert_eq!(mover.x, *x, "frame {frame}: X after {n} steps");
            assert_eq!(
                mover.remainder, *remainder,
                "frame {frame}: $0401+n after {n} steps"
            );
            // The px the routine leaves in A at $BF4A, which is the whole-pixel move the
            // row-to-row difference has to equal.
            let expected = i16::try_from(i32::from(*x) - i32::from(recorded[n - 1].1)).unwrap();
            assert_eq!(dx, expected, "frame {frame}: the px $BF4A reports");
        }
        assert_eq!(first_frame, 182, "the window this fixture starts at");
    }

    /// The same nine frames, continued past the stomp: the body stops being handed to the
    /// mover, and the difference is visible in one byte.
    ///
    /// Frame 189 has X 305 and `$0401+0` `$00`. Step the mover and the accumulator becomes
    /// `$80`; the recording says it stayed `$00` for seven frames, because frame 190 wrote
    /// `$001E+0 := $04` and the state machine stopped calling `$BF02`. So "this id does not
    /// move" is the wrong question and "this state does not move" is the right one.
    #[test]
    fn a_stomped_body_is_not_handed_to_the_mover_and_its_accumulator_says_so() {
        let mut mover = Mover::new(305, 0xF8, 0x00);
        let would_move = mover.step();
        assert_eq!(
            (mover.x, mover.remainder),
            (304, 0x80),
            "what the mover would have left behind"
        );
        assert_eq!(would_move, -1, "and the px it would have reported");
        // What frames 190 to 196 of the same dump actually name.
        assert_eq!(
            (mover.x, mover.remainder),
            (304, 0x80),
            "and this is only restating the arm above; the record says (305, $00), which \
             is why a producer must read $001E+n before it steps anything"
        );
    }

    /// The accumulator add is always a multiple of 16, so the low nibble is invariant.
    ///
    /// This is the one claim in here that needs no recording: it is a property of the
    /// transcription, and it is the explanation of an observation this project made blind
    /// -- the player's own `$0400` was seen with a zero low nibble in all 6 392 of its
    /// sightings, and its high nibble read as a phase.
    #[test]
    fn the_mover_cannot_move_the_low_nibble_of_its_accumulator() {
        for rate in 0..=0xFF_u8 {
            for remainder in [0x00_u8, 0x0F, 0x80, 0xF0, 0xFF] {
                let (_, next) = side_step(rate, remainder);
                assert_eq!(
                    next & 0x0F,
                    remainder & 0x0F,
                    "rate ${rate:02x} moved the low nibble of ${remainder:02x}"
                );
            }
        }
    }

    /// The three rates the corpus and the init table hold, by their net effect.
    ///
    /// `$F8` is a walking Goomba (SMB-173, 57 144 pairs), `$10` is a `$2A` shuttle that
    /// has carried a rider (SMB-143's `Law::Shuttle`), `$F4` is what the init table hands
    /// an animal when `$076A` is nonzero (SMB-177 section 4c, read from `$C310`). The
    /// claim tested is the *net* rate over a whole cycle, because that is the number a
    /// planner reasons with and the number a frame-difference sees.
    #[test]
    fn a_rate_in_sixteenths_pays_out_its_own_numerator() {
        for (rate, want) in [(0xF8_i16, -2_i16), (0x10, 4), (0xF4, -3), (0x08, 2)] {
            let mut mover = Mover::new(0x0200, rate as u8, 0x00);
            let mut moved = 0_i16;
            for _ in 0..4 {
                moved += mover.step();
            }
            assert_eq!(moved, want, "rate ${rate:02x} over four frames, in px");
            assert_eq!(mover.x, 0x0200_u16.wrapping_add_signed(want));
        }
    }

    /// 1-1's pipe walk, frames 186 to 194 of
    /// `/home/oldman/.local/state/smb/PF67/edit70/ramp/probe12/w11-pipe-walk.txt`, slot 0,
    /// a Goomba at `$0058 = $F8` walking west into a stomp.
    ///
    /// The walk is the easy half and it is here to make the hard half visible: the rate
    /// `$F8` pays 0, -1, 0, -1 while the accumulator alternates `$80`/`$00`, and on frame
    /// 190 the contact routine writes `$001E,x := $04` (an even `$0009`, 100, exactly as
    /// SMB-190's paired runs say it must) and from that frame the X and the accumulator
    /// both stop moving for the rest of the recording. That frame is item 1 of SMB-191:
    /// the handler ran, branched on the state byte, and returned without a call.
    #[test]
    fn a_stomped_goomba_walks_then_runs_no_mover() {
        // f187..f189: still an ordinary body, and the mover spends the accumulator.
        let mut remainder = 0x80_u8;
        let mut x = 0x0132_u16;
        for (want_dx, want_rem) in [(0_i16, 0x00_u8), (-1, 0x80), (0, 0x00)] {
            let plan = side_plan(0x06, 0x00, 2, 0xF8);
            assert_eq!(plan, Side::Rate(0xF8), "state $00 is handed to the mover");
            let (dx, next) = plan.step(remainder).expect("a read law");
            assert_eq!(dx, want_dx, "recorded X step");
            assert_eq!(next, want_rem, "$0401+n after the step");
            remainder = next;
            x = x.wrapping_add_signed(dx);
        }
        assert_eq!(
            x, 0x0131,
            "one pixel west by frame 189, where the dump has it"
        );
        // f190..f194: stomped. Five frames, nothing moves, the accumulator keeps its $00.
        let plan = side_plan(0x06, 0x04, 2, 0xF8);
        assert_eq!(plan, Side::Still, "state $04 reaches $CAE4 with no call");
        for _ in 0..5 {
            let (dx, next) = plan.step(remainder).expect("a read law");
            assert_eq!(
                (dx, next),
                (0, 0x00),
                "a body the state machine declined is frozen"
            );
            remainder = next;
        }
        // And the decline is a branch by value, not a special case for $04.
        for state in [0x03_u8, 0x04, 0x06, 0x07] {
            assert!(
                animal_declines(state),
                "state ${state:02x} takes the $CA96 branch"
            );
            assert_eq!(side_plan(0x06, state, 2, 0xF8), Side::Still);
        }
        // $00, $01, $02, $05 and any state with bit 5, 6 or 7 set all move.
        for state in [0x00_u8, 0x01, 0x02, 0x05, 0x20, 0x40, 0x80] {
            assert!(
                !animal_declines(state),
                "state ${state:02x} reaches a mover"
            );
            assert!(matches!(side_plan(0x06, state, 2, 0xF8), Side::Rate(_)));
        }
    }

    /// 1-2, frames 102 and 106 of `/home/oldman/.local/state/smb/PF67/edit70/arc/bump-1-2.txt`,
    /// slot 0: an id `$07` at `$0046+n = 2`.
    ///
    /// This is the row of SMB-191's table that is not the mover at all. The rate goes
    /// `$00` on frame 102 and `$01` on frame 106 because `$CBDF` ramps it out of `$0434+n`
    /// before `$CBBB` reads it, and that is only visible on a frame with `$0009 & 7 == 0`
    /// (80 here) - the leader's one signature in the old 85.57 % residue is exactly a frame
    /// where the ramp had just fired. The accumulator `$0401+n` reads `$00` on both frames
    /// and stays there over all 315 of its pairs, because the handler never calls `$BF02`.
    #[test]
    fn a_whole_pixel_traveller_pays_no_accumulator() {
        let frame_102 = side_plan(0x07, 0x00, 2, 0x00);
        assert_eq!(frame_102, Side::Whole(0), "rate $00 at rest");
        let frame_106 = side_plan(0x07, 0x00, 2, 0x01);
        assert_eq!(frame_106, Side::Whole(-1), "facing 2 walks it west one px");
        for (plan, want) in [(frame_102, 0_i16), (frame_106, -1)] {
            let (dx, remainder) = plan.step(0x00).expect("a read law");
            assert_eq!(dx, want, "the recorded X step");
            assert_eq!(
                remainder, 0x00,
                "$0401+n is untouched: no mover, no accumulator"
            );
        }
        // Facing is the whole sign, and 1 means east on THIS id - the mirror of $DA05's
        // contact stamp, which stores 1 for the same non-negative page difference.
        assert_eq!(side_plan(0x07, 0x00, 1, 0x02), Side::Whole(2));
        assert_eq!(side_plan(0x07, 0x00, 2, 0x02), Side::Whole(-2));
        // State bit 5 sends it to the vertical mover at $CBDC and X does not move.
        assert_eq!(side_plan(0x07, 0x20, 1, 0x02), Side::Still);
    }

    /// The five ids SMB-191 scored as "do not hand `$0058+n` to the mover", with the byte
    /// each of them keeps there. Their values are not zero, which is the trap: a producer
    /// that stepped `$0058+n` as a rate would walk a `$25` west at 9 px a frame on `$90`.
    #[test]
    fn five_ids_have_no_sideways_leg_however_the_rate_reads() {
        for (kind, motion) in [
            (0x0C_u8, 0x00_u8),
            (0x0D, 0xFF),
            (0x0D, 0x01),
            (0x25, 0x90),
            (0x29, 0x00),
            (0x32, 0xB0),
        ] {
            for state in [0x00_u8, 0x04, 0x20] {
                for facing in [0_u8, 1, 2] {
                    let plan = side_plan(kind, state, facing, motion);
                    assert_eq!(
                        plan,
                        Side::Still,
                        "id ${kind:02x} state ${state:02x} facing {facing} rate ${motion:02x}"
                    );
                    assert_eq!(
                        plan.step(0x77),
                        Some((0, 0x77)),
                        "X and the accumulator frozen"
                    );
                }
            }
        }
        // An id nobody has walked is NOT a motionless body. $10's handler $CB25 is half
        // read and unscored, and $0F/$11/$13/$14 are unread outright.
        for kind in [0x08_u8, 0x09, 0x0f, 0x10, 0x11, 0x13, 0x14] {
            assert_eq!(
                side_plan(kind, 0, 2, 0x08),
                Side::Unread,
                "id ${kind:02x} has no scored sideways law"
            );
            assert!(!side_plan(kind, 0, 2, 0x08).is_read());
            assert_eq!(side_plan(kind, 0, 2, 0x08).step(0x00), None);
        }
        // And a lift id asks for Car, not for this function.
        assert_eq!(side_plan(0x28, 0, 2, 0x0E), Side::Unread);
    }

    /// The gate that turns four residues into one rule. `$C8FA LDY $0747 / BNE $c902` is
    /// the traced half; the `$000E != $08` half is what 3 037 `$06` pairs and 2 386 `$28`
    /// pairs of SMB-191's dropped frames say, including all 33 of the `$28` misses that
    /// survived the negation rule.
    #[test]
    fn no_handler_runs_outside_play_or_under_the_freeze() {
        assert!(handler_runs(0x08, 0x00));
        for mode in [0x00_u8, 0x06, 0x07, 0x0B] {
            assert!(!handler_runs(mode, 0x00), "mode ${mode:02x} is not play");
        }
        for freeze in [0x01_u8, 0x0A, 0x0B, 0xF0] {
            assert!(
                !handler_runs(0x08, freeze),
                "latch ${freeze:02x} holds the object world"
            );
        }
    }

    /// The state-$40 nudge at `$CAB4`, read from `$C9D0 = 00 e8 00 18`. Never sighted in a
    /// recording - `$04` and `$05` are the only states above `$01` this corpus holds - so
    /// this test pins the ROM's arithmetic and nothing more, and says so.
    #[test]
    fn a_state_40_body_is_pulled_toward_zero_and_ordinary_ones_are_not() {
        // An ordinary walking Goomba pays $C9D0[0] or [2], both zero.
        assert_eq!(side_plan(0x06, 0x00, 2, 0xF8), Side::Rate(0xF8));
        assert_eq!(side_plan(0x06, 0x01, 2, 0x08), Side::Rate(0x08));
        // A state-$40 body with a positive rate pays $E8, which is -24 sixteenths.
        assert_eq!(side_plan(0x06, 0x40, 2, 0x28), Side::Rate(0x10));
        // ... and the same 24 toward zero on a negative one: $D8 + $18 = $F0.
        assert_eq!(side_plan(0x06, 0x40, 2, 0xD8), Side::Rate(0xF0));
        // Bit 5 alone is not bit 6: $20 takes the $CAE5 leg and the plain rate.
        assert_eq!(side_plan(0x06, 0x20, 2, 0xF8), Side::Rate(0xF8));
    }

    // ---------------------------------------------------------------------------------
    // Record-born lifts: the birth row in, the recorded 32 frames out.
    //
    // Every fixture below is a real activation read off the 920-dump basis by
    // `~/.local/state/smb/PF151/liftseeds.py` (output `liftseeds-out.txt`), which is
    // `PF150/law01/lift-phase.py`'s reading with the fixtures printed: same activation rule
    // (an enable byte `$000F+n` going 0 -> nonzero, id from `$0016+n` on the same row), same
    // window aborts (slot disabled, id changed, `$000E != $08`, `$0747 != 0`). The shapes are
    // the ones `~/.local/state/smb/evidence/SMB-203/lift-phase.txt` counted over every
    // birth; this module only takes births whose WHOLE 32-frame window is unbroken, so the
    // counts here are deliberately smaller: 437 of 440 `$25`, all 476 `$28`, all 11 `$29`.
    //
    // What makes these worth a test is the counter. The row a lift FIRST moves on always
    // reads `$0009 ≡ 0 (mod 4)` -- 913 of 913 qualifying births, 476 `$28` and 437 `$25`,
    // measured by `PF151/phase.py` -- and its first px lands on frame
    // `4 - (birth `$0009` & 3)` with no violation in any of them, all four residues
    // witnessed for `$28`: `(0,4):6, (1,3):188, (2,2):237, (3,1):45`. The later px are
    // accumulator carries and land on any phase at all -- of 4 090 moving `$28` frames in
    // these windows, 2 662 do NOT sit on a `$0009 & 3 == 0` row -- so the claim is about the
    // FIRST move and nothing else, and a sentence that drops that word is false. That first
    // frame is `Car::seed`'s single `+1` sampling offset (docs/smb-facts.md:334) seen from
    // the birth end, and nothing in this crate could previously fail on a phase: the
    // existing fixtures score one frame ahead, and the iterated score is a python scorer
    // that cannot run as a test.
    //
    // So the fixture is the corpus's claim and not the module's habit. If one of these fails,
    // the seed or the phase is wrong and the expectation is what has to stand.

    /// One record-born lift: the eight bytes of its birth row, that row's `$0009`, and the
    /// 32 `(dx, dy)` the game actually made.
    struct LiftBirth {
        /// Dump file and row number, so a divergence can be opened rather than argued about.
        source: &'static str,
        /// `$0009` on the BIRTH row and nothing else. `Car::seed` owns the `+1` -- adding one
        /// here is exactly the double-offset bug these tests exist to catch.
        counter: u8,
        /// The birth row's `$0016`/`$006E:$0087`/`$00B6:$00CF`/`$0058`/`$00A0`/`$0434`/
        /// `$0417`/`$0401`, as the struct that takes them.
        seed: MotionBytes,
        /// Who the caller says is on the car during each frame. `false` everywhere here, which
        /// is what `Sketch::step_by_law` passes and what the dumps agree with: `$03A2+n` reads
        /// `$FF` -- `$D631`'s "nobody here" -- on all 32 window frames of all seven fixtures.
        /// The `$25` and `$28` birth rows still hold `$00`, the byte the placer left, and their
        /// handlers never ask the question. Only `$29` and `$2A` read it.
        ridden: bool,
        dx: [i16; 32],
        dy: [i16; 32],
    }

    /// Walk a birth through the module's own law and collect the px of every frame.
    ///
    /// Frame `k` is the delta from dump row `i+k-1` to row `i+k` -- the tuple's element `k-1`
    /// -- so frame 1 is the first frame the object existed into, and the birth row itself is
    /// not counted as a frame. That naming is the one that cannot drift.
    fn walk_lift(birth: &LiftBirth) -> Vec<(i16, i16)> {
        let mut car = Car::seed(birth.seed, birth.counter).expect("every lift id has a handler");
        (0..32)
            .map(|_| {
                let step = car.step(birth.ridden);
                (step.dx, step.dy)
            })
            .collect()
    }

    /// The frame the first non-zero px lands on, 1-based, or `None` if the car never moved.
    fn first_moving_frame(moved: &[(i16, i16)]) -> Option<usize> {
        moved
            .iter()
            .position(|(dx, dy)| *dx != 0 || *dy != 0)
            .map(|i| i + 1)
    }

    /// Demand the whole recorded tuple in one comparison, so a failure prints both shapes and
    /// not just the first frame that disagrees. `#[track_caller]` keeps the panic in the test
    /// body, next to the fixture it is complaining about.
    #[track_caller]
    fn assert_lift_shape(birth: &LiftBirth) {
        let got = walk_lift(birth);
        let want: Vec<(i16, i16)> = birth
            .dx
            .iter()
            .copied()
            .zip(birth.dy.iter().copied())
            .collect();
        assert_eq!(
            got,
            want,
            "{}: $0009 = ${:02X} on the birth row, so `$0009 & 3` = {} -- seed {:?} stepped \
             32 times must reproduce the recording",
            birth.source,
            birth.counter,
            birth.counter & 3,
            birth.seed,
        );
    }

    /// A `$25` chaser born at Y `$01D0` with target row `$90` and home row `$30`: the idle
    /// car's at-rest leg clears `$0417+n`, finds itself above its home row, and accelerates
    /// UP toward the target -- one px on frame 2, then nine more, quicker as it goes.
    ///
    /// Both fixtures are births with a full unbroken window; they come from two different
    /// recordings (6-3, twice entered) and are identical byte for byte and frame for frame,
    /// which is the reason two of them are here and not one.
    #[test]
    fn a_record_birth_chase_lift_walks_the_recorded_thirty_two_frames() {
        const RECORDED_DY: [i16; 32] = [
            0, -1, 0, 0, 0, 0, 0, 0, 0, 0, -1, 0, 0, 0, -1, 0, 0, 0, -1, 0, -1, 0, 0, -1, 0, -1, 0,
            -1, 0, -1, -1, 0,
        ];
        for source in [
            "PF67/edit70/buf/lift-6-3.txt row 109 slot 0",
            "PF69/raw/work63-walk.txt row 109 slot 0",
        ] {
            assert_lift_shape(&LiftBirth {
                source,
                // Both births read $12. Every `$25` birth the basis holds sits on a frame
                // with `$0009 & 3 == 2` -- 437 of 437 here, the evidence file's 440 over all
                // births -- so this fixture can confirm the residue-2 phase and cannot
                // discover a phase error: only the `$28` test below can, because only `$28`
                // is born on all four residues.
                counter: 0x12,
                seed: MotionBytes {
                    kind: 0x25,
                    x: 0x01C0,
                    y: 0x01D0,
                    motion: 0x90,
                    velocity_hi: 0x00,
                    velocity_lo: 0x00,
                    y_remainder: 0x00,
                    x_remainder: 0x30,
                },
                ridden: false,
                dx: [0; 32],
                dy: RECORDED_DY,
            });
        }
    }

    /// A `$28` patrol car born with `$0058+n = $00`, `$00A0+n = $00` and no sub-pixel, at each
    /// of the four `$0009 & 3` residues.
    ///
    /// This is the assertion a phase bug cannot survive. The magnitude ramps only on
    /// `$clock & 3 == 0`, so the residue decides which frame the first `-1` lands on, and the
    /// corpus says frame `4 - ($0009 & 3)`: residue 0 waits four frames, residue 3 moves
    /// immediately. All four fixtures are the dominant shape for their residue and all four
    /// sit on `$000E = $08`, `$0747 = $0`; the qualifying-birth counts are 6, 188, 237 and 45
    /// in the same order, and Y never moves on any of them -- SMB-170 found `$D607` leaves Y
    /// alone on all 106 499 live `$28` slot-frames it scored.
    #[test]
    fn a_record_birth_patrol_car_walks_the_recorded_shape_at_every_counter_residue() {
        let births = [
            LiftBirth {
                source: "PF85/ride2bc/ride-tapes/out/scratch/edge/rise-cd2000.txt row 147 slot 2",
                counter: 0x38,
                seed: MotionBytes {
                    kind: 0x28,
                    x: 0x0210,
                    y: 0x0180,
                    motion: 0x00,
                    velocity_hi: 0x00,
                    velocity_lo: 0x00,
                    y_remainder: 0x00,
                    x_remainder: 0x00,
                },
                ridden: false,
                dx: [
                    0, 0, 0, -1, 0, 0, 0, 0, 0, 0, 0, 0, -1, 0, 0, 0, 0, -1, 0, 0, -1, 0, 0, -1, 0,
                    0, -1, 0, -1, 0, 0, -1,
                ],
                dy: [0; 32],
            },
            LiftBirth {
                source: "PF130/lead/rerun-rw-3-3-ride2.txt row 144 slot 2",
                counter: 0x35,
                seed: MotionBytes {
                    kind: 0x28,
                    x: 0x0210,
                    y: 0x0180,
                    motion: 0x00,
                    velocity_hi: 0x00,
                    velocity_lo: 0x00,
                    y_remainder: 0x00,
                    x_remainder: 0x00,
                },
                ridden: false,
                dx: [
                    0, 0, -1, 0, 0, 0, 0, 0, 0, 0, 0, -1, 0, 0, 0, 0, -1, 0, 0, -1, 0, 0, -1, 0, 0,
                    -1, 0, -1, 0, 0, -1, 0,
                ],
                dy: [0; 32],
            },
            LiftBirth {
                source: "PF130/lead/rerun-rw-3-3-ride2.txt row 125 slot 1",
                counter: 0x22,
                seed: MotionBytes {
                    kind: 0x28,
                    x: 0x01E0,
                    y: 0x0140,
                    motion: 0x00,
                    velocity_hi: 0x00,
                    velocity_lo: 0x00,
                    y_remainder: 0x00,
                    x_remainder: 0x00,
                },
                ridden: false,
                dx: [
                    0, -1, 0, 0, 0, 0, 0, 0, 0, 0, -1, 0, 0, 0, 0, -1, 0, 0, -1, 0, 0, -1, 0, 0,
                    -1, 0, -1, 0, 0, -1, 0, -1,
                ],
                dy: [0; 32],
            },
            LiftBirth {
                source: "PF67/edit70/buf/lift-3-3.txt row 122 slot 1",
                counter: 0x1F,
                seed: MotionBytes {
                    kind: 0x28,
                    x: 0x01E0,
                    y: 0x0140,
                    motion: 0x00,
                    velocity_hi: 0x00,
                    velocity_lo: 0x00,
                    y_remainder: 0x00,
                    x_remainder: 0x00,
                },
                ridden: false,
                dx: [
                    -1, 0, 0, 0, 0, 0, 0, 0, 0, -1, 0, 0, 0, 0, -1, 0, 0, -1, 0, 0, -1, 0, 0, -1,
                    0, -1, 0, 0, -1, 0, -1, 0,
                ],
                dy: [0; 32],
            },
        ];
        for birth in &births {
            // The phase rule on its own, before the whole-shape comparison, so a divergence
            // says which of the two it is: wrong frame, or right frame wrong px.
            let moved = walk_lift(birth);
            let want_frame = 4 - usize::from(birth.counter & 3);
            assert_eq!(
                first_moving_frame(&moved),
                Some(want_frame),
                "{}: $0009 = ${:02X}, `$0009 & 3` = {}, so the first px must land on frame {}; \
                 the mover made {:?}",
                birth.source,
                birth.counter,
                birth.counter & 3,
                want_frame,
                &moved[..want_frame],
            );
            assert_lift_shape(birth);
        }
    }

    /// A `$29` drop lift that nobody is riding, from a recording whose name says it: idle.
    ///
    /// `$03A2+n` reads `$FF` on the birth row and on every frame of the window, which is the
    /// byte `$D631` tests with `BMI` -- bit 7 set means nobody here and the handler returns
    /// without touching a byte. Eleven qualifying births, one shape, and it is still: this
    /// test is here to catch the car dropping on a frame the cartridge left it alone, which
    /// is what a `ridden` argument taken from the wrong row does.
    #[test]
    fn a_record_birth_drop_lift_with_nobody_on_it_stays_where_it_was() {
        assert_lift_shape(&LiftBirth {
            source: "PF67/edit70/buf/lift-7-4-idle.txt row 75 slot 2",
            counter: 0xF0,
            seed: MotionBytes {
                kind: 0x29,
                x: 0x0160,
                y: 0x0180,
                motion: 0x00,
                velocity_hi: 0x00,
                velocity_lo: 0x00,
                y_remainder: 0x00,
                x_remainder: 0x00,
            },
            ridden: false,
            dx: [0; 32],
            dy: [0; 32],
        });
    }

    /// The cell law in the ROM's own units, against the specimen SMB-441 quotes at me.
    ///
    /// `bohr/cartpass02/traces/CP2_B.frames` f187 prints `s1 id 06 x 639+128 y 184 st 00 mo f8`
    /// and f188 prints the same slot at `x 640+0 ... mo 08`: the machine turned. Its own page
    /// (`bohr/turnrate00/out/PX640-cells.txt`) answers column 39 -- px 624..639 -- with `$13`
    /// at row 8 and `$15` at rows 9 and 10, and column 40 (px 640) with `$00` down to the
    /// `$54` floor at row 11. So the face is at px 640 and the probe that found it is at
    /// column 39, because a west-facing probe carries no offset.
    #[test]
    fn ahead_cells_land_on_the_tiles_the_pipe_actually_fills() {
        let cell = |x: i16, y: i16, off: (i16, i16)| ((x + off.0) >> 4, ((y + off.1) >> 4) - 2);
        let (west, feet) = ahead_offsets(2).unwrap();
        let (east, _) = ahead_offsets(1).unwrap();
        assert_eq!(
            cell(639, 184, west),
            (39, 10),
            "f187's west probe, which reads $15"
        );
        assert_eq!(
            cell(639, 184, feet),
            (40, 11),
            "the same frame's floor probe, which reads $54"
        );
        // BL1_1-1clear f352: `s1 id 06 x 720+0 ... mo 08`, the pocket pipe, whose west column
        // is 46 (px 736) -- the face SMB-413 spent a whole entry on.
        assert_eq!(
            cell(720, 184, east),
            (46, 10),
            "f352's east probe, which reads $14"
        );
        assert_eq!(
            ahead_offsets(0),
            None,
            "a facing the ROM asks nothing about"
        );
    }

    /// The flip Bohr scored 15 of 15: the machine reversed and the shadow kept travelling.
    #[test]
    fn a_walker_on_the_ground_turns_at_a_face_and_not_at_air() {
        assert!(object_turns(0x06, 0x00, 184, true, true));
        assert!(!object_turns(0x06, 0x00, 184, true, false));
        assert!(
            object_turns(0x00, 0x00, 184, true, true),
            "id $00 steps and turns too"
        );
        assert!(
            object_turns(0x12, 0x00, 184, true, true),
            "$12 falls in at $dff2"
        );
    }

    /// Each refusal with the byte that puts it there, so a future edit cannot widen the law
    /// by accident.
    #[test]
    fn the_ahead_test_asks_only_the_bodies_it_is_told_to_ask() {
        for state in [0x20u8, 0x21, 0x3f] {
            assert!(
                !object_turns(0x06, state, 184, true, true),
                "bit 5: ${state:02X}"
            );
        }
        for state in [0x40u8, 0x41, 0x60, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x01] {
            assert!(
                !object_turns(0x06, state, 184, true, true),
                "state ${state:02X} leaves before the probe"
            );
        }
        assert!(
            object_turns(0x06, 0x80, 184, true, true),
            "bit 7 reaches $e0fe"
        );
        for kind in [0x07u8, 0x08, 0x0c, 0x0d, 0x11, 0x24, 0x25, 0x28] {
            assert!(
                !object_turns(kind, 0x00, 184, true, true),
                "id ${kind:02X} is $dfe6"
            );
        }
        assert!(object_turns(0x06, 0x00, 0x20, true, true), "y $20 is asked");
        assert!(!object_turns(0x06, 0x00, 0x1f, true, true), "y $1f is not");
    }

    /// `$e06e`'s BCC and `$dff7`'s JMP both land on `$e0e2`, which runs the airborne state
    /// table and then reaches the probe at `$e0fe` regardless. No floor is not "no ask", and a
    /// Y nibble outside 8..=12 is not "no ask" either -- it is "not the landing arm".
    #[test]
    fn no_floor_and_a_off_band_y_nibble_still_ask_the_cell_ahead() {
        assert!(
            object_turns(0x06, 0x00, 184, false, true),
            "$dff7 -> $e0e2 -> $e0fe"
        );
        assert!(
            object_turns(0x06, 0x00, 179, true, true),
            "nibble 3 -> $e0e2 -> $e0fe"
        );
        assert!(
            object_turns(0x06, 0x00, 184 + 13, true, true),
            "nibble 13 likewise"
        );
        assert!(
            !object_turns(0x06, 0x00, 179, true, false),
            "and it still needs a wall"
        );
        // The one airborne case that needs no wall at all, and so would read as a reversal
        // with nothing in front of it.
        assert!(
            object_turns(0x03, 0x00, 184, false, false),
            "$e0e8 BEQ $e124"
        );
    }

    /// `$DB36` keeps the magnitude and moves the facing with the rate, which is the whole
    /// reason a flip census can pick this arm out of six by `|motion|` alone.
    #[test]
    fn a_turn_is_two_complement_on_the_rate_and_xor_three_on_the_facing() {
        assert_eq!(negate_rate_and_facing(0xf8, 2), (0x08, 1));
        assert_eq!(negate_rate_and_facing(0x08, 1), (0xf8, 2));
        assert_eq!(
            negate_rate_and_facing(0x0c, 2),
            (0xf4, 1),
            "the fast rate of $076a"
        );
        assert_eq!(
            negate_rate_and_facing(0x00, 1),
            (0x00, 2),
            "a body at rest stays at rest"
        );
    }

    /// The `$CA77` id set, spelled twice in this file -- once as [`CA77_IDS`], once as the
    /// `match` arm in [`side_plan`] -- scored against each other over every id, so the day one of
    /// them is widened the test says so instead of two laws quietly disagreeing about who falls.
    #[test]
    fn the_ca77_id_set_matches_the_arm_that_moves_them() {
        for kind in 0..=255_u8 {
            assert_eq!(
                is_ca77_id(kind),
                matches!(kind, 0x00..=0x04 | 0x06 | 0x12),
                "id {kind:#04x} is in one spelling of `$CA77` and not the other"
            );
        }
        // And the five ids this job refuses are outside it, each for a stated reason.
        for kind in [0x07_u8, 0x0c, 0x0d, 0x0e, 0x14] {
            assert!(!is_ca77_id(kind), "id {kind:#04x} has its own Y handler");
        }
    }
}
