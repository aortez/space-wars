//! A sketch of the world the search can run in before an emulator is spent on it.
//!
//! [The mission](../../../docs/smb-mission.md) asks the model for a second product besides
//! the bot's senses: a simulator built out of its own claims, so a candidate line of play
//! costs a microsecond instead of a frame of the core. That cost is measured, not
//! rhetorical. `examples/bench-rollout.rs` found the core at about 1,193 microseconds a
//! frame, and every horizon the planner can hold is paid for in units of that.
//!
//! Two rules shape everything below, and both come from the mission rather than from
//! convenience.
//!
//! **One language.** The sketch's per-frame output is a [`Situation`], the same eight
//! fields [`crate::skills::Skill::look`] hands a skill on the cartridge. A sketch with its
//! own vocabulary would need a proof that a route found in it means something out there,
//! and no such proof is available. A sketch that emits the reading the bot already consumes
//! needs no proof, because the search cannot tell the two readings apart by type. That is
//! why this module lives in this crate and not beside the readers it imitates: it speaks
//! skills' own type, so it has to be able to name it.
//!
//! **Wrong on purpose, and loud about it.** Every number here is one the project measured
//! and published in [the jump envelope](../../../docs/smb-jump-envelope.md); nothing is
//! fitted to anything new. Where a number does not exist, the sketch says so with a
//! [`Blind`] instead of guessing, and [`Sketch::blinds`] lists what a caller may not
//! conclude from it.
//!
//! ## What a frame of this world is made of
//!
//! Three things, and the third is the reason the module exists.
//!
//! * The **picture**: cells that carry weight or do not, asked through [`Ground`] so a
//!   caller can supply the nametable, the load-bearing set, a ledger or a fabricated level
//!   and the sketch will not care which.
//! * The **bodies**: things with a surface and a box, in one list. This is what the
//!   cartridge's own view lacks. [The bot's eye](../../../docs/smb-bots-eye.md) found that
//!   on the cartridge the geometry channel and the animal channel never meet, so nothing in
//!   that view is simultaneously solid and alive, which is how a body the tile picture
//!   cannot see takes a life. Here a lift and a body and a cell are all floors, so the trap
//!   that ended that run is not expressible.
//! * The **previous frame**: [`Sketch::prev_y`] exists because the game decides a stomp
//!   from the frame before the one it acts on. A one-frame world model cannot represent
//!   that law at all, and a model that cannot represent it cannot reproduce the pair of
//!   byte-identical frames with opposite outcomes recorded in SMB-097. That pair is a test
//!   below, and it is the acceptance test for the whole idea: no rule over geometry alone
//!   can produce it, so if the sketch reproduces it, the sketch carries something the
//!   picture does not contain.

use smb_model::{
    affordances::{Gap, MAX_GAP_PIXELS, REACH_COLUMNS, Wall},
    frame::{
        AbsBox, BELOW_THE_FIELD_ROW, PLAYER_FEET_OFFSET_PIXELS, TOP_CROP_PIXELS, feet_row_at,
        is_load_bearing, object_box_row, player_box, some_box_reaches,
    },
    ir::Slot,
    motion::Car,
    resistance::Side,
    ring::{FEET_X_OFFS, SIDE_BACK_X_OFF, SIDE_X_OFF},
};

use std::collections::BTreeMap;

use crate::skills::Situation;

/// Pixels wide a small Mario's body box is, from the model's own measurement.
pub const BODY_WIDTH_PIXELS: u16 = 14;

/// What the picture says about one cell.
///
/// `Unknown` is a real answer and the only honest one for a cell nobody has been shown. It
/// is not `Air`: a cell drawn as air can hold him, because a lift is drawn as air, and six
/// kinds of it are in thirteen places. Collapsing `Unknown` into `Air` is the single error
/// that has cost this project the most frames, so the type will not let it be done by
/// accident.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Support {
    /// Something here stops him or carries him, depending on which way he arrives.
    Solid,
    /// The picture showed nothing, and the picture is trustworthy here.
    Air,
    /// Nothing can be said. A caller that treats this as `Air` is making its own claim and
    /// should say so in its own name.
    Unknown,
}

impl Support {
    /// Combine independent support answers. A definite surface wins; otherwise
    /// uncertainty survives until every surface answers air. Native tile-foot
    /// selection happens before this fold.
    pub fn strongest(self, other: Self) -> Self {
        if self == Self::Solid || other == Self::Solid {
            Self::Solid
        } else if self == Self::Unknown || other == Self::Unknown {
            Self::Unknown
        } else {
            Self::Air
        }
    }
}

/// Who is holding him up.
///
/// Three sources because the cartridge has three, and the bot's current view can name one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FloorSource {
    /// A cell of the picture.
    Tile,
    /// A platform from an object slot. The byte is the game's own object kind, passed
    /// through unnamed: no table in this repository maps a lift kind to a word yet.
    Lift(u8),
    /// A body that is dying and still holding him. Whether this exists at all is an open
    /// question, recorded as [`Blind::CorpseSupport`] rather than answered.
    Corpse,
}

/// A floor that is not a cell.
///
/// A floor is a **box and an anchor**, the two things the cartridge actually has, because that
/// is what its own carry test compares. `x`/`surface_y` are the anchor - the object's own X and
/// Y bytes for a lift - and [`Floor::box_row`] names which row of
/// [`smb_model::frame::OBJECT_BOX_TABLE`] hangs off it. There is deliberately no width field:
/// SMB-137 wrote one, SMB-138 measured a carry window it could not derive, and SMB-139 found
/// the byte (`$049A+n`) that says which box a slot collides with. A width that nobody read out
/// of RAM is exactly the kind of number this project keeps getting caught fitting.
#[derive(Clone, Copy, Debug)]
pub struct Floor {
    /// Absolute X of the anchor the box is placed from.
    pub x: u16,
    /// The Y the box is placed from. For the two rows a lift has been read at (5 and 6) that
    /// row's own north inset is 0, so this is also the pixel his feet rest on; for a row whose
    /// inset is not 0 it is the anchor and not a surface, and [`Floor::box_at`] is the surface.
    pub surface_y: i16,
    /// Pixels the surface moves on the **next** frame, east positive. A Mario riding it
    /// moves with it.
    ///
    /// The next frame, deliberately, on both axes. What a surface does on the frame it is
    /// read on is not knowable from that frame - the cartridge decides it mid-frame from the
    /// overlap - so the number a caller between frames wants is the one the car's bytes imply
    /// for the frame ahead. `lift_floors` seeds it from the slot's own rider byte and
    /// `Sketch::refresh_floor_steps` restates it from the overlap at the end of every frame
    /// after that, so it never goes stale inside a rollout.
    pub dx: i16,
    /// Pixels the surface moves on the next frame, down positive. See [`Floor::dx`].
    pub dy: i16,
    /// The car, for an id whose object-engine law has been transcribed: the bytes of
    /// [`Car`] as of this frame, so the frame ahead is *computed* and not differenced out of
    /// the last one.
    ///
    /// `None` is a named gap rather than a caller's mistake. Today it is `$24`, the balance
    /// lift, whose handler writes its partner car as well as itself and which has never been
    /// recorded carrying anybody; such a floor answers `dx`/`dy` as 0, the bounded wrong
    /// answer, and the entry that read the id is where that is argued.
    pub car: Option<Car>,
    /// Which row of the cartridge's object box table this surface collides with - the game's
    /// byte, `$049A+n` for a lift slot, and not a size chosen here.
    pub box_row: u8,
    /// Where this came from.
    pub source: FloorSource,
}

impl Floor {
    /// The rectangle this surface presents, or `None` for a row past the end of the table.
    pub fn box_at(&self) -> Option<AbsBox> {
        object_box_row(self.box_row)
            .map(|row| row.placed(i32::from(self.x), i32::from(self.surface_y)))
    }

    /// Whether this surface holds a body at `x` whose feet are at `feet_y`.
    ///
    /// The test is the cartridge's: his own box - row 1, `x + 3 ..= x + 13` by
    /// `feet - 12 ..= feet` - against this floor's box, **inclusive on every edge**
    /// ([`AbsBox::overlaps`]). SMB-137 asked instead "does a 14 px body overlap a width, with
    /// two pixels of slack on Y", which is the same *shape* of question and gets three things
    /// wrong at once: it is exclusive on X, so it drops the frame at `dx = +13` that a recorded
    /// ride stands on; its tolerance is symmetric, while the real window reaches 25 px below
    /// the surface and nowhere above it; and its body width was measured, not read, so it could
    /// not tell a 32 px car from a 48 px one.
    ///
    /// `None` is the third answer and the reason this returns more than a `bool`: a row the
    /// table has no box for cannot say either way, and a floor that answers "no" to save the
    /// code a branch is a hole in the picture. [`Sketch::last_support`] keeps the difference
    /// visible on the frame it happened.
    ///
    /// An anchor whose row byte is past the end of the table is not automatically a shrug:
    /// [`some_box_reaches`] asks all twelve rows, and a car that no row could reach answers
    /// `Some(false)`. `None` is left for the one case that genuinely cannot be answered -
    /// some row would hold him, and the byte that picks the row was not readable.
    pub fn holds(&self, x: u16, feet_y: i16) -> Option<bool> {
        let his = player_box(i32::from(x), i32::from(feet_y));
        match self.box_at() {
            Some(placed) => Some(placed.overlaps(&his)),
            None => self.nothing_reaches(&his),
        }
    }

    /// Whether this surface **catches** a body arriving at `feet_y`, a narrower question
    /// than [`Floor::holds`] and the one a falling body actually asks.
    ///
    /// The cartridge catches with three arms and not one: the boxes share a pixel, his feet
    /// are within [`smb_model::frame::CATCH_BELOW_PIXELS`] of the surface's own top, and he is
    /// not rising ([`AbsBox::catches`]). `holds` keeps the wider test because the two
    /// questions have different witnesses. The catch window is measured from inside a ride -
    /// a rider's feet and his car's top are one pixel - so the ride SMB-138 rode and the
    /// `f181`/`f810` pair of SMB-139 tell us the edges a *rider* is kept inside, which is the
    /// X arm, and nothing about how far below a top a mount begins.
    ///
    /// [`Sketch::land_or_fall`] is where this belongs, and it is nearly inert there today:
    /// that path only runs at the level he left his feet from (the defect recorded by
    /// `the_sketch_hovers_over_a_pit_and_cannot_kill_him_there_yet`), and a surface exactly at
    /// that level puts his feet at this window's closed end. Written now so SMB-140 has one
    /// law to test when it makes the landing path ask where his feet **arrived**.
    pub fn catches(&self, x: u16, feet_y: i16, rising: bool) -> Option<bool> {
        let his = player_box(i32::from(x), i32::from(feet_y));
        match self.box_at() {
            Some(placed) => Some(placed.catches(&his, rising)),
            None => self.nothing_reaches(&his),
        }
    }

    /// What to answer when the row byte names no row at all: a proved `false` once no row in
    /// the table can reach him, and `None` while some row still could.
    fn nothing_reaches(&self, his: &AbsBox) -> Option<bool> {
        if some_box_reaches(i32::from(self.x), i32::from(self.surface_y), his) {
            None
        } else {
            Some(false)
        }
    }
}

/// The floors the object slots offer this frame, and the step each one takes next.
///
/// Built from [`Slot`] and one byte beside it, which is the whole point: every quantity in a
/// `Floor` is a byte someone read. `x` and `surface_y` are the slot's absolute X and Y,
/// `box_row` is `$049A+n`, `source` names the object id, and `dx`/`dy` are one frame of that
/// id's object-engine law - [`Car`] built from the same eight bytes plus the frame counter,
/// the law SMB-143 transcribed from the ROM and SMB-170 re-scored against a recording.
///
/// The law replaces a subtraction, and the difference is one of kind and not of accuracy. A
/// `$28` walking at sixteenths of a pixel a frame spends most of its frames *still*: over the
/// 106 499 live `$28` slot-frames SMB-170 scored, a frame-difference predicted that car's X
/// on 45.75 % of starts and 1.51 % of them twenty frames ahead, where the law held 99.98 %
/// at both. A floor that reads as still and then jumps is worse than a floor that moves a
/// little every frame, because the first is the one a search plans a jump off of.
///
/// One rule the readings still force: **only a live slot becomes a floor**. A dead slot keeps
/// its type byte for a frame or two (SMB-113's over-count), and a floor made from the corpse
/// of a car holds up somebody who is no longer standing there.
///
/// A slot whose row byte is past the end of the table still becomes a floor. It answers
/// [`Floor::holds`] as `None`, which is what a lift whose size nobody has read *should* sound
/// like, and [`Sketch::last_support`] carries that into the frame.
///
/// `frame_counter` is `$0009` as this same frame named it, and it is not decoration: a
/// `$28`'s magnitude changes on `$0009 & 3 == 0` and an idle `$25` sinks on `$0009 & 7 == 0`.
/// What `Car::seed`'s `+1` means is worth stating exactly, because two readings of it
/// differ and only one of them is arithmetic: a car seeded from row `t` is stepped into
/// row `t+1` and tests `D_t + 1`, which is the `$0009` that row `t+1` itself prints. So
/// the byte a dump holds IS the counter of the logic that produced that row -- which is
/// how SMB-143 put it, and why the contact gate at `$D853` shows up on EVEN rows
/// ([`Sketch::frame_counter`], SMB-183). The offset itself belongs to [`Car::seed`] and
/// is applied there, once, so no caller adds it.
///
/// `body_y_page` is `$00B5`, the Y page of the body these floors are offered to, and it is
/// the one question this function cannot answer for itself. A slot's Y is 16-bit; a
/// [`Sketch`] body is seeded from `$00CE` and carries its own page crossings from there, so
/// the two rulers differ by exactly this argument. Asking the caller for it turns a silent
/// 256-pixel error into a parameter nobody gets to omit -- SMB-180 found `--lifts` against
/// `--no-lifts` printing a null on 3-3 for exactly this reason, on a frame where the car was
/// live under a rider. Pass `0` when the body's page is zero, which is every level that
/// never scrolls past Y 255 and every fixture written in the level's own ruler. It is folded
/// here and not at the call site because a `Floor` carries a [`Car`] that restates its own
/// position on the next frame, so half a fold is worse than none.
pub fn lift_floors(now: &[Slot; 5], frame_counter: u8, body_y_page: u8) -> Vec<Floor> {
    now.iter()
        .filter(|slot| slot.active && slot.is_lift())
        .map(|slot| {
            // The law asks who is aboard during the frame it steps, and one observed frame
            // cannot see that decision being made. The slot's own rider byte is the best
            // answer a seed can reach, and it is stale in exactly the way SMB-170 measured:
            // the byte a dump names is the one *that* frame's mover used, so handing a
            // rollout the older byte starts a `$29` drop two frames late. Two handlers ask
            // at all (`$D631` and `$D642`), every frame after this one re-decides it from the
            // overlap in `Sketch::step`, and a class-2 slot has no witnessed reading of the
            // byte to be stale about - see [`Slot::says_it_carries_him`].
            let mut car = slot.car(frame_counter);
            // Fold the car with its anchor. `Sketch::step_inner` restates `surface_y` from
            // `step.y` on the frame that follows the seed, so a car left in the level's
            // ruler puts the 256 straight back and the rider is dropped one frame in.
            if let Some(car) = &mut car {
                car.y_page = car.y_page.wrapping_sub(body_y_page);
            }
            let (dx, dy) = match car {
                Some(mut probe) => {
                    let step = probe.step(slot.says_it_carries_him().unwrap_or(false));
                    (step.dx, step.dy)
                }
                // `$24`: a real floor and an unread law. Its handler writes its partner car
                // as well as itself and has never been seen carrying anybody, so "at rest"
                // here is a gap with a name on it and not a measurement.
                None => (0, 0),
            };
            Floor {
                x: slot.x,
                surface_y: i16::try_from(i32::from(slot.y) - i32::from(body_y_page) * 256)
                    .unwrap_or(i16::MAX),
                dx,
                dy,
                car,
                box_row: slot.box_row,
                source: FloorSource::Lift(slot.kind),
            }
        })
        .collect()
}

/// Which ruler [`Body::y`] was written on, chosen once per hand-over by whatever seeds a body.
///
/// SMB-470 adopted **ruler B**: a body's Y is `$00CF+n` *and its own page* `$00B6+n`. This type
/// is how that ruler gets tried without retiring the old one in the same commit. It travels on
/// the body rather than being re-derived from [`Body::y_page`], because the two arms differ
/// precisely in what `y_page` means next to `y`, and a body born mid-segment must keep the
/// arithmetic it has always had even on a leg seeded with the other ruler.
///
/// [`BodyRuler::Fold`] is today and stays byte-identical: `y = slot.y - 256 * $00B5`, where
/// `$00B5` is the **player's** page at the hand-over, taken through a saturating `i16` cast.
/// Two defects live in that one expression, and both are the reason the other arm exists: the
/// page it subtracts is the player's, not the body's, and it is the page at the LAST hand-over,
/// so it goes stale the frame the player crosses one; and the cast saturates, which is where a
/// `32767` comes from -- a row no level has. 85 such rows sit in SMB-471's 6-3 specimen.
///
/// [`BodyRuler::Own`] stores the slot's low byte and leaves the page in [`Body::y_page`], which
/// already held it. No consumer is rewired by it: nothing in this module learns about the flag
/// except [`Body::step_by_law`]'s car branch, which is the only writer of `y` after the seed.
/// The whole difference between the arms is therefore `256 * (page the fold baked in - the
/// body's own page)` -- which is the quantity worth measuring, and nothing else.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum BodyRuler {
    /// Today, and the default: fold the slot's 16-bit Y by the player's page.
    #[default]
    Fold,
    /// Ruler B: the body keeps its own low byte, and its own page stays in `y_page`.
    Own,
}

/// Motion bytes retained by an enemy slot after `$C998` releases its occupant.
/// The hopper initializer `$C7D1` preserves all four.
#[derive(Clone, Copy, Debug, Default)]
pub struct SlotPhase {
    pub active: u8,
    pub float: u8,
    pub box_row: Option<u8>,
    pub motion: u8,
    pub facing: u8,
    pub contact_latched: bool,
    pub x_remainder: u8,
    pub velocity_hi: u8,
    pub velocity_lo: u8,
    pub y_remainder: u8,
}

impl From<&Body> for SlotPhase {
    fn from(body: &Body) -> Self {
        Self {
            active: 1,
            float: body.float,
            box_row: body.box_row,
            motion: body.motion,
            facing: body.facing,
            contact_latched: body.contact_latched,
            x_remainder: body.remainder,
            velocity_hi: body.velocity_hi,
            velocity_lo: body.velocity_lo,
            y_remainder: body.y_remainder,
        }
    }
}

impl BodyRuler {
    /// The word a person typed, or an error naming the two that are legal.
    pub fn from_word(text: &str) -> Result<Self, String> {
        match text {
            "fold" => Ok(Self::Fold),
            "own" => Ok(Self::Own),
            other => Err(format!(
                "--body-ruler takes fold or own, not {other}: fold is the published ruler, own gives the body its own low byte and leaves its page in Body::y_page"
            )),
        }
    }

    /// The word to print back, so a log names its own ruler.
    pub fn word(self) -> &'static str {
        match self {
            Self::Fold => "fold",
            Self::Own => "own",
        }
    }
}

/// A body in the world: alive, dead, or not yet spawned.
///
/// This is the joined channel the bot's eye asked for: a box *and* a surface *and* a kind,
/// the conjunction that does not exist anywhere on the cartridge side of the boundary.
#[derive(Clone, Copy, Debug)]
pub struct Body {
    /// Slow timer for shell revival and flattened Goomba removal.
    pub wake_timer: u8,
    /// A continuing overlap cannot trigger another ordinary contact until separation.
    pub contact_latched: bool,
    /// The game's object-kind byte, uninterpreted. `None` means the sketch does not know
    /// what this thing is, which is a different claim from knowing it is a Goomba.
    pub kind: Option<u8>,
    /// The slot's collision-box index, when read. Unseeded bodies use the goomba box.
    pub box_row: Option<u8>,
    /// Absolute X of the body's left edge.
    pub x: u16,
    /// The Y of the body's own top, folded onto the player's ruler at the seed and
    /// integrated by nothing.
    ///
    /// "The same ruler as the player's" was the claim, and SMB-464 retired it: the seed
    /// folds `slot.y` by the *player's* page while [`Body::y_page`] below keeps the body's
    /// own, so the two fields describe two rulers and agree only where those pages match.
    /// Whether to fold at all is still open. What is not open is that no mover integrates
    /// this field: the only writer besides the seed is this file's own lift-car branch in
    /// [`Body::step_by_law`], which copies a car's row through a saturating cast -- that is
    /// where a `sh_y` of 32767 comes from when the two rulers disagree. The cartridge
    /// moves an animal through the player's own integrator at
    /// `$BFD7`, force `$3D`/256 (or `$20` when `$001E+n` is `$05`), velocity capped at 3 --
    /// and the cap bounds the *velocity*, so a frame may legitimately step 4 px, because
    /// the Y add takes the carry out of the 256ths add. Its landing writes
    /// `Y := (Y AND $F0) OR $08`, a rest pixel 8 away from the player's own. We do none of
    /// this, so a seeded body hangs at its seeded row while the cartridge walks away from it
    /// (SMB-464, SMB-466).
    pub y: i16,
    /// `$001E+n`, the body's own state byte: a bitfield, not an enum.
    ///
    /// This used to read "0 grounded, 1 airborne, 4 stomped. Nothing has ever seen a fourth
    /// value", and SMB-466 read what `$CA77` actually does with it. Six tests pick an arm:
    /// bit 6 asks for gravity; bit 7 skips gravity and takes the horizontal step at
    /// `$CAB4`; bit 5 asks for gravity *and* sideways motion (`$BF63` then `$BF02`); a low
    /// three of 0 skips gravity and walks, exactly as bit 7 does; a low three of 5 asks for
    /// gravity at `$20`; a low three of 3, 4, 6 or 7 runs `$CAC8`, which clears the byte and
    /// restamps facing and rate once the timer `$0796+n` reads zero. Bit 0 is therefore
    /// literally "ask for gravity" -- set at `$E1A7` when the feet cell is empty, cleared at
    /// `$E19B` when it is solid. On that reading the never-seen fourth value, `$08`, is
    /// ordinary: it is bit 3, and only id `$05`'s own handler sets it. The field carries
    /// the byte uninterpreted, which is the right shape. Two readers do act on it:
    /// [`Body::is_stomped`] asks equality with 4,
    /// which is right for every specimen the corpus holds because a stomp stamps `$04`
    /// exactly (SMB-440), and the turn law tests bits 5, 6 and 7 the way `$DFC1` and `$E070`
    /// do. What neither does is *move* a body from these bits: SMB-466's arms are the
    /// cartridge's, and none of them is in this file.
    pub float: u8,
    /// The last whole pixel step this body took, east positive: `0, -1, 0, -1` for a walker
    /// at `$F8`, `-2` flat for one stamped with that rate.
    ///
    /// Restated by [`Body::step_by_law`] on every frame the body has a read law, and no
    /// longer the thing that carries a body along -- that is [`Body::motion`]. It stayed
    /// because two callers read it as an answer, and a body whose law says "still" has to be
    /// able to say so here too.
    pub dx: i16,
    /// Whether contact costs a life. `None` means the sketch has no word for this kind,
    /// which is the honest answer for most kinds.
    pub lethal: Option<bool>,
    /// Which of the six object slots holds this body, `$000F+n`, or [`Body::SLOT_NONE`] for
    /// a body a caller posed rather than the loader armed.
    ///
    /// The slot is what the corpus invariant is keyed on -- a slot's id never changes while
    /// its enable byte stays nonzero, so a body may be trusted on `kind` for the whole of its
    /// life -- and a rollout needs it because there is no RAM row to look the slot up in.
    pub slot: u8,
    /// `$0058+n`, the one byte three families read three ways: sixteenths of a pixel per
    /// frame for an animal -- the `motion` argument of
    /// [`smb_model::motion::side_plan`] -- a magnitude for a `$28`, a target row for a `$25`.
    ///
    /// One field and not two because it is one byte on the cartridge: a `rate` and a `motion`
    /// would be two names that could disagree about the same store.
    pub motion: u8,
    /// `$0401+n`, the sub-pixel the sideways mover carries from frame to frame in 256ths of a
    /// pixel. The phase of a walk: `$F8` pays out `-1, 0, -1, 0` and only this byte says
    /// which of the four the next frame is.
    pub remainder: u8,
    /// `$0046+n`, the direction byte. Two on every animal birth -- `$C7D1`,
    /// docs/smb-facts.md:295 -- and the sign selector for id `$07`'s whole-pixel handler.
    pub facing: u8,
    /// `$00B6+n`, the Y page -- the body's own, and *not* folded the way `y` above is.
    ///
    /// Two places read it, and neither reads it the way the name suggests.
    /// [`smb_model::death::fell_below`] compares it against 2 -- that is the byte's real
    /// meaning, and the reason [`Blind::FallArm`] exists -- but the live path in this file
    /// asks [`smb_model::death::window_verdict`], which reads id, X and state and ignores
    /// the page, so the fall arm never sees it. Where it does act is `object_ahead_turn`,
    /// which answers `None` for any body whose page is not zero, and that guard is why the
    /// object-turn law has never been asked about a body read off the cartridge: over the
    /// 15 legs of SMB-456's count test the final segments held **370 seeded body-frames and
    /// 52 born ones, and the footer's ask count was 50 -- exactly the born bodies, on 15 of
    /// 15 legs.
    ///
    /// Both uses want a *difference* from the player's `$00B5`, and the seed stores the raw
    /// byte (`objects.rs:258`), so each answers something else: the guard asks "is this
    /// body's own page nonzero" where it needs "is this body on a page my ring probes
    /// cannot reach", and a caller wiring up the fall arm would silently lose every
    /// below-the-world verdict for a body not on page 0. SMB-464's 44 of 157 is those two
    /// questions coming apart. The record stream carries no page for Y either, so a body
    /// born from a record holds 0 and a car keeps whatever its mover left there.
    pub y_page: u8,
    /// `$00A0+n`, the high half of the body's own vertical velocity: the byte the object mover's
    /// Y add spends.
    ///
    /// **Not `$009F+n`.** That row is the player-first one, a byte west of this family, and for
    /// slot 0 it is Mario's own vertical speed -- `docs/smb-facts.md` "a body's velocity is
    /// `$00A0+n`; `$009F+n` is the neighbour one slot west", which corrects the entry that first
    /// wrote the body law. The three bytes below are the slot-first triple the integrator spends,
    /// named exactly as [`crate::ir::Slot`] and [`MotionBytes`] name the same addresses.
    ///
    /// Nothing read or wrote these until `--body-y-law`, because nothing moved a body in Y at all
    /// (SMB-464: `Body::step_by_law` wrote `y` only on its lift-car branch). They are seeded from
    /// the slot so a hand-over starts the cartridge's own state rather than a rest, and with the
    /// flag off they are carried and never read.
    pub velocity_hi: u8,
    /// `$0434+n`, the low half of that velocity: the 256ths the mover adds gravity into
    /// (`$3D` a frame for this family) and which `$C363` clears on a landing.
    ///
    /// It is NOT [`Body::remainder`]: that one is `$0401+n`, the sideways mover's phase. Two
    /// accumulators for two axes, and the byte is the one id `$07`'s handler spends as a Y delta
    /// (`$CBB9 Y -= $0434,x`), which is a second reason that id is outside this law.
    pub velocity_lo: u8,
    /// `$0417+n`, the sub-pixel under the body's Y, into which the mover adds the force and out of
    /// which the Y add takes its carry. The landing does NOT clear it: 22 witnesses and the byte
    /// stood (`docs/smb-facts.md` "the snap clears the motion and keeps the sub-pixel phase").
    pub y_remainder: u8,
    /// The eight bytes a lift handler reads, for the ids that have a [`Car`]; `None` for
    /// everything else.
    ///
    /// The lift family cannot be stepped by `side_plan`, which answers `Unread` for `$28`
    /// precisely so a caller cannot ask it for a car and get a silent zero: the `$28` ramp
    /// tests `$0009 & 3` and the `$25` chase tests an idle car's home row, so the handler's
    /// own state -- clock, velocity pair, Y remainder -- has to live somewhere, and here it
    /// is. Nothing else needs it.
    pub car: Option<Car>,
    /// Which ruler [`Body::y`] is on. [`BodyRuler::Fold`] is the value every body in this file
    /// has always had, so a caller that never hears of the flag changes nothing.
    ///
    /// It is a field and not an argument for one reason: on a leg seeded with `Own`, a body
    /// **born** mid-segment still has to be stepped with the arithmetic it has always had, and
    /// the car cannot tell the two apart -- under `Fold` a seeded car's page is folded and a
    /// born one's is not, while under `Own` neither is, so the page byte no longer identifies
    /// which body came from where.
    pub ruler: BodyRuler,
}

impl Default for Body {
    /// Zero everywhere except [`Body::slot`], which has no honest zero: slot 0 is a real slot
    /// the loader arms, so a body a caller posed has to arrive slotless or it would collide
    /// with a birth into slot 0 and trip the assertion in [`Sketch::arm`].
    fn default() -> Self {
        Body {
            wake_timer: 0,
            contact_latched: false,
            kind: None,
            box_row: None,
            x: 0,
            y: 0,
            float: 0,
            dx: 0,
            lethal: None,
            slot: Body::SLOT_NONE,
            motion: 0,
            remainder: 0,
            facing: 0,
            y_page: 0,
            velocity_hi: 0,
            velocity_lo: 0,
            y_remainder: 0,
            car: None,
            ruler: BodyRuler::Fold,
        }
    }
}

/// The cell an **object's** own terrain probe reads, in the cheap world's 8 px units.
///
/// The ROM answers `(x + $E3B0[slot]) >> 4` and `((y + $E3CC[slot]) >> 4) - 2` in 16 px ring
/// columns; the sampler's units here are 8 px, and the probe pixel is inside the ring cell the ROM
/// reads by construction, so `ring_ground` maps either half back to the same ring row.
///
/// ONE function for the two callers that ask -- `$DFC1`'s ahead/feet test and the body's gravity
/// feet test -- because "the cell under the feet" spelled twice is two answers waiting to disagree.
pub fn object_probe_cell(x: u16, y: i16, xoff: i16, yoff: i16) -> (i16, i16) {
    let px = i32::from(x).saturating_add(i32::from(xoff));
    let py = i32::from(y).saturating_add(i32::from(yoff));
    let column = i16::try_from(px / 8).unwrap_or(i16::MAX);
    let row = i16::try_from(py.saturating_sub(8).div_euclid(8)).unwrap_or(i16::MAX);
    (column, row)
}

impl Body {
    /// The stomped value of the body's own float byte.
    pub const FLOAT_STOMPED: u8 = 4;

    /// Whether this body is currently a corpse rather than an animal.
    pub fn is_stomped(&self) -> bool {
        self.float == Self::FLOAT_STOMPED
    }

    /// `$D973-$D9F5`: apply the body's stomp response and return Mario's bounce byte.
    /// Timers and scoring are not represented here. The force fraction is the caller's.
    fn stomp(&mut self, player_x: u16) -> i8 {
        match self.kind {
            Some(0x05 | 0x07 | 0x08 | 0x0c | 0x11 | 0x14 | 0x33) => {
                // $E02F decrements the low Y byte twice without borrowing from the page.
                self.y = (self.y & !0xff) | i16::from((self.y as u8).wrapping_sub(2));
                self.float = 0x20;
                // $C363 clears both vertical bytes after $E02F, then $D9AC clears X motion.
                self.velocity_hi = 0;
                self.velocity_lo = 0;
                self.motion = 0;
                -3
            }
            Some(id) if id >= 9 => {
                self.kind = Some(id & 1);
                self.float = 0;
                self.velocity_hi = 0;
                self.velocity_lo = 0;
                // $DA05 faces away from Mario; $D851 selects the ordinary walking rate.
                let west = (self.x.wrapping_sub(player_x) as i16) < 0;
                self.facing = if west { 2 } else { 1 };
                self.motion = if west { 0xf8 } else { 0x08 };
                -4
            }
            _ => {
                self.float = Self::FLOAT_STOMPED;
                -4
            }
        }
    }

    /// `$E14F`: `Y := (Y AND $F0) OR $08`, on the ruler this body is on. Returns whether the store
    /// CHANGED the byte, which is what a footer counts as a snap: a body already resting on the
    /// snap pixel has the store run every frame and change nothing, and counting that as a landing
    /// would report a landing on every frame of every rest.
    ///
    /// Two arms, because `y` means two things ([`BodyRuler`]). Under `Fold` it is an `i16` on the
    /// player's ruler and the mask has to leave the bits above the byte alone, which `y & !15 | 8`
    /// does -- and it is the ROM's low-byte formula, because subtracting a page multiple cannot
    /// move a low byte. Under `Own` the field IS `$00CF+n`, so the mask is the byte's own and
    /// `$00B6+n` is left exactly as `$E14F` leaves it: a body inside the first 8 px of a page is
    /// snapped UP within the page rather than across it, which is the cartridge's behaviour and
    /// not a bug this file is fixing (Table I of `PF201/bodyylaw00/BODY-Y-LAW-00.md` names it).
    pub fn snap_to_rest(&mut self) -> bool {
        let before = self.y;
        match self.ruler {
            BodyRuler::Fold => self.y = (self.y & !15) | 8,
            BodyRuler::Own => {
                self.y = i16::from(smb_model::motion::animal_rest_pixel(self.y as u8));
            }
        }
        self.y != before
    }

    /// `y + 256 * y_page`, in the level's own pixels. **Ask this only about a body seeded under
    /// [`BodyRuler::Own`]**, where the two fields are the two bytes of one number.
    ///
    /// On the published `Fold` arm the sum is not the body's height at all: `y` has already had
    /// the player's page taken out of it while `y_page` kept the body's own, which is exactly
    /// the two-rulers-in-one-struct SMB-464 called out. The sum is still computed because a
    /// reader who wants it on that arm has to be able to ask and be told what they got, and the
    /// honest answer is in this paragraph rather than hidden in a caller.
    ///
    /// No law in this module calls it, so adding it changes no behaviour.
    pub fn y_level(&self) -> i32 {
        i32::from(self.y) + i32::from(self.y_page) * 256
    }
}

/// What the sketch declines to answer, so a caller cannot over-read it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blind {
    /// Head contact has no seeded block state. `seed_head_contact` supplies the
    /// optional RomRow law; unknown terrain and reward births remain reported.
    HeadBonk,
    /// Whether a stomped body holds him up, kills him, or is a hole in the picture. It
    /// costs no life for 26 measured frames, which is the only part that is known.
    CorpseSupport,
    /// A body whose kind has not been seen. Support, lethality and stompability go
    /// unanswered together, because all three are properties of a kind.
    UnnamedKind,
    /// Which frame of its cycle one of his two sub-pixel accumulators is in.
    ///
    /// Both are readable, and neither was the mystery it got blamed for: the residue under
    /// the speed byte is at $0705, and the carry under the position is at $0400, whose low
    /// nibble is zero in all 6392 of its sightings, so its high nibble is the phase. What
    /// is left of this blind is the wiring rather than the cartridge -- `Sketch::new`
    /// starts both at zero, and a driver that wants the cartridge's own phase has to seed
    /// them from RAM. Two do: `replay`, and `cadence`'s `seed_from`, which takes both out of
    /// `read_state` at every hand-over. So a rollout of a hand-over window is seeded, and it
    /// is only a rollout built on a bare `Sketch::new` that is guessing. Over 4538 frames in
    /// 48 specimens a guessed position
    /// accumulator reproduced the cartridge's X exactly on 3904 of them and **no specimen
    /// was ever more than two pixels out**, because a phase error in a carry that wraps
    /// every sixteen units cannot accumulate: worth two pixels, forever, and no more.
    SubPixelRemainder,
    /// Whether a body that has fallen below the world is released.
    ///
    /// [`smb_model::death::verdict`] took `$EBA6`'s fall arm whenever it was asked, until
    /// SMB-204 gave it the gate as an argument. The block that deletes, `$EBA0`-`$EBA9`, is
    /// reached only by fall-through from `$EB95 BCC $EBA9`, so it needs bit 6 of `$03D1` set --
    /// and over the 920-dump basis that bit is set on 831 frames of 259 835, a live slot reads
    /// Y page 2 on 1 457, and the two coincide on 7 deletions, with `$03D1` reading 0, 3 or 7
    /// and never bit 6, and 4 of the 7 on the exempt id `$0C`. The arm deletes nothing anywhere
    /// in the corpus, and [`smb_model::death::fell_below`] promises it on 1 457 live frames to
    /// any caller that hands it an armed byte it never read.
    ///
    /// So the sketch asks the window test alone: a body below the world stays until it goes
    /// past a screen edge. The question this blind used to carry -- what law could put a body
    /// down there at all -- now has an answer, and it makes the blind narrower rather than
    /// closing it. SMB-466 read the animal's vertical family, and its clamp is
    /// one-directional: `$C004 CMP $0002 / $C006 BMI` steps over the clamp on *every*
    /// negative velocity, so a body whose `$001E+n` asks for gravity accelerates downward and
    /// can never be pushed back up by this law. Reaching Y page 2 is therefore possible by
    /// falling. What still stops a verdict is the arm's own gate -- bit 6 of `$03D1`, which
    /// the corpus never sets -- and that is why this is a blind and not a fixed line.
    FallArm,
}

/// The hold lengths the published tables were read at.
pub const HOLDS: [u64; 11] = [1, 4, 8, 12, 15, 18, 21, 24, 30, 34, 40];

/// Pixels above the surface left, per regime, at each [`HOLDS`] entry.
pub const RISE_PX: [[u16; 11]; 3] = [
    [24, 31, 41, 49, 54, 58, 61, 64, 66, 66, 66],
    [27, 34, 43, 51, 56, 60, 64, 67, 70, 71, 71],
    [29, 39, 51, 60, 67, 72, 76, 79, 83, 83, 83],
];

/// Frames off the ground, per regime, at each [`HOLDS`] entry.
pub const AIR_F: [[u64; 11]; 3] = [
    [20, 24, 29, 34, 37, 40, 43, 46, 51, 52, 52],
    [23, 27, 32, 37, 40, 43, 46, 49, 53, 56, 57],
    [20, 25, 31, 36, 40, 43, 46, 49, 55, 56, 56],
];

/// One row of the cartridge's vertical table.
///
/// Three tables indexed by one row number, all four read at take-off and never again:
/// `$B432:$B439` is the velocity he leaves the ground with, `$B424` the gravity while the
/// held A owns the frame, `$B42B` the gravity that replaces it. Both bytes are **256ths** --
/// of a pixel per frame and of a pixel per frame squared -- so `$20` is 0.125 and not 0.2,
/// and a kernel that reads them as sixteenths runs 1.6 times too heavy (SMB-150).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AirRow {
    /// The force written into `$009F:$0433` at take-off. Up is negative.
    pub force: i16,
    /// `$0709`, in force while A is held.
    pub hold_gravity: u8,
    /// `$070A`, swapped in once a frame stops earning the hold, and never swapped back.
    pub release_gravity: u8,
}

/// The seven rows, read out of `data/roms/smb.nes` at `$B424`, `$B42B`, `$B432` and `$B439`.
///
/// Rows 0 and 1 are byte-identical, and so are rows 3 and 4. That is why the published
/// document has three regimes while the ROM has five air rows: on land there are three
/// arcs, and [`Regime::air_row`] is the map between them. Rows 5 and 6 are water, selected
/// by `$0704` and `$047D` rather than by speed, and nothing here can reach them: the only
/// production index is [`Regime::air_row`], whose range is 0, 2 and 3, and row 4 is reached
/// only as the byte-for-byte copy of row 3 that [`Regime::from_speed`] collapses. So no
/// rollout of ours has ever stepped a water arc, and those two rows are transcribed, not
/// measured. The cartridge does not agree that this project has never been in water: `$0704`
/// reads 1 on 5 445 printed frames of four 2-2 traces, while `$047D` is read nowhere in this
/// crate at all.
pub const AIR_ROWS: [AirRow; 7] = [
    AirRow {
        force: -1024,
        hold_gravity: 0x20,
        release_gravity: 0x70,
    },
    AirRow {
        force: -1024,
        hold_gravity: 0x20,
        release_gravity: 0x70,
    },
    AirRow {
        force: -1024,
        hold_gravity: 0x1E,
        release_gravity: 0x60,
    },
    AirRow {
        force: -1280,
        hold_gravity: 0x28,
        release_gravity: 0x90,
    },
    AirRow {
        force: -1280,
        hold_gravity: 0x28,
        release_gravity: 0x90,
    },
    AirRow {
        force: -384,
        hold_gravity: 0x0D,
        release_gravity: 0x0A,
    },
    AirRow {
        force: -256,
        hold_gravity: 0x04,
        release_gravity: 0x09,
    },
];

/// The row take-off picks: `$B4BB lda $0700` and then four `CMP`/`BCC` pairs against 9,
/// `$10`, `$19` and `$1C`, one `INY` per pair missed.
///
/// The compares are UNSIGNED, because NMOS compares are. SMB-151 read that correctly and
/// then drew a consequence the bytes do not carry, which is the whole subject of SMB-154:
/// the byte being compared is NOT the signed sideways speed. It is `$0700`, whose one
/// literal writer is `$B620 sta $0700`, and four instructions above that store sit five of
/// a two's complement -- `cmp #$00 / bpl $b620 / eor #$ff / clc / adc #$01` -- so the sign
/// is destroyed before the store ever happens. A body drifting west at one pixel a frame
/// arrives at `$B4BB` holding `$01` and takes the STANDING row, exactly as the same speed
/// east does. Read the magnitude, which is all `$0700` can hold: WEST-JUMP-0 measured
/// `$0057 = $FC` carrying `$0700 = $04` and `$0057 = $E8` carrying `$0700 = $18`, on 55
/// frames of a westward walk and a westward run, with no exception.
pub fn air_row(h_speed: i8) -> usize {
    air_row_magnitude(h_speed.unsigned_abs())
}

fn air_row_magnitude(speed: u8) -> usize {
    match speed {
        0x00..=0x08 => 0,
        0x09..=0x0f => 1,
        0x10..=0x18 => 2,
        0x19..=0x1b => 3,
        _ => 4,
    }
}

/// The cap the player's own call hands the mover: `$BF5E lda #$04`, against the mover's
/// `$C004 cmp $02`.
///
/// It is a cap on the FORCE and not on the frame. The clamp needs the fraction at or above
/// `$80` as well and then zeroes the fraction, so terminal velocity is 4.0 exactly -- and a
/// frame still steps five pixels whenever the residue carries one, which is 14 times across
/// the 21 recorded descents.
pub const TERMINAL_PIXELS_PER_FRAME: i8 = 4;

/// The take-off speed that puts him in each regime. `h_speed` is sixteenths of a pixel per
/// frame, so the cap is 2.5 px a frame.
pub const WALK_MIN_SPEED: i8 = 16;

/// The sideways ceiling `$B443`'s row 2 hands a body standing in water: `$10` = 16 sixteenths =
/// **1.0 px a frame**.
///
/// Facts "Speed ceiling `$0456`, table `$B443` = `28 18 10 0c`": the selector at `$B51C`-`$B56F`
/// picks the ceiling byte, and index 2 is the area test `$074E == 0` -- water. The clamp compares
/// the BYTE at `$B5EF CD 56 04 CMP $0456`, which is why the law below tests [`Sketch::h_speed`]
/// rather than the pixels the frame pays, and why it reuses [`ceiling_write`], which puts the
/// ceiling in the byte and leaves the fraction exactly where it was.
///
/// It is a different byte from [`MAX_SPEED`] and [`WALK_MAX_SPEED`], and it is not a smaller gear:
/// a body holding B in water is capped at 1 px/frame anyway, which is what SMB-580 measured on the
/// cartridge -- 3 305 grounded-and-`fl $00` frame pairs with `$074E == 0` never step more than 1 px
/// and 0 of them reach 2, with B held as well as without, against 29 of 29 dry labels that do reach
/// 2 or more. The cheap world clamps only at 24 and 40, so it over-steps: SMB-580's P5 counted 693
/// of 1 278 paired water frames where our copy stepped 2 px or more.
pub const WATER_MAX_SPEED: i8 = 16;
/// The first speed that jumps in the running regime. Also one past the fastest walking
/// reaches, which is why the 83 px ceiling needs B held from the first frame.
pub const RUN_MIN_SPEED: i8 = 25;
/// The fastest small Mario goes, and the top of the measured table.
pub const MAX_SPEED: i8 = 40;
/// The ceiling while the run routine is not in charge: the top of a flight that took off
/// below it, and the speed a flight that took off exactly *at* it can never leave.
///
/// This is [`RUN_MIN_SPEED`] seen from the other side, and the two together are the sharpest
/// cliff in his body. Measured across 33 cuts: a jump out of byte 24 kept 24 for all 57
/// frames of its air and was carried 85 px; the cut one frame further along took off at 25,
/// climbed to 40 before it landed and was carried 134 px. One unit of take-off speed is
/// worth 49 px of level, so the take-off byte is worth keeping in a search's state rather
/// than deriving from a press.
pub const WALK_MAX_SPEED: i8 = 24;
// The four words below are the whole sideways table at $B447, `e4 98 d0 00`. The pair at
// $0701:$0702 is a MAGNITUDE and the sign comes from the state, which is why there is no
// fifth word: the two magnitudes that look separate, $0130 and $01a0, are [`WALK_WORD`]
// and [`HARD_WORD`] shifted left by the skid at $B585. Predicting the word, not just the
// speed, is part of the claim: the recorded frames name $0702 = $00e4 3634 times, $0098
// 2266, $00d0 649, $01a0 346 and $0130 99, and the predicted word equalled the byte on
// every one of them. Neither $00c8 nor $01c8 occurs, in the table or in a frame.
/// The word for a frame on the walk gear.
pub const WALK_WORD: u16 = 0x0098;
/// The word for a frame on the run gear.
pub const RUN_WORD: u16 = 0x00e4;
/// The word for a hard frame: a clamp that overshot, or a brake from a fast start.
pub const HARD_WORD: u16 = 0x00d0;
/// What $0783 holds after a frame that is standing, holds B, and is not steering against
/// the way he is going. Two instructions write it and nothing else: that frame loads $0A
/// at $B55B, and the decrement in the frame interrupt's timer bank at $8113 takes one off
/// every other frame, down to zero and no further.
///
/// It says nothing about a jump. The load sits behind the grounded test at $B520, so a
/// flight neither loads it nor consults it: the air asks the byte, not the buttons. A
/// jump taken at speed keeps the run gear because its byte is already past 24, not
/// because grace carried it through the air.
pub const GRACE_LOAD: u8 = 0x0a;
/// At or below this byte, steering against the motion ASSIGNS the register instead of
/// adding to it. That is the end of the travel, and it is the reason a doubled skid
/// reaches zero instead of crossing it.
pub const FLIP_BYTE: i8 = 10;
/// The first byte whose own first decelerating frame is run on the hard word.
pub const BRAKE_ON_BYTE: i8 = 29;
/// The first byte whose first decelerating frame LATCHES the hard word onto every frame
/// after it. This is a different compare from [`BRAKE_ON_BYTE`] and not the same one: byte
/// 28 brakes once on the walk word and then skids on the latched hard word, doubled.
pub const BRAKE_LATCH_BYTE: i8 = 28;
/// How far past its own ceiling a clamp has to land to hand the hard word to the next
/// frame, and how far past it a frame has to start to be run on the hard word itself.
///
/// Both compares are CEILING-relative, which is the single constant that mattered most:
/// byte 40 with B held never arms, because 40 *is* the running ceiling. Read as an
/// absolute 29 it armed forty frames in a row and cost 95 disagreements on its own.
pub const OVERSHOOT: i8 = 5;
/// How far the cartridge will ever carry a small Mario off one jump.
pub const MAX_CARRY_PIXELS: u16 = 140;
/// The first hold past which more A buys nothing but a longer wait for the ground.
pub const SATURATING_HOLD: u64 = 34;
/// Frames from a take-off frame to the apex at a full hold, by regime: 28, 32 and 29.
///
/// The published ascent times. The rungs in [`Regime::ladder`] are the same document's
/// other clock and they sum to 31, 34 and 31, which is three frames short here, two
/// frames long there and two short again. Nothing in the document says which one the
/// game counts, so durations come from these three numbers and the ladder is used for
/// shape only. The disagreement is a standing question, not a solved one.
pub const APEX_FRAMES: [u64; 3] = [28, 32, 29];

/// Which of the three jumps he has.
///
/// Indexed by take-off speed alone, which was checked by reaching the middle regime from
/// two directions, walking up to it and running and coasting back to it, and getting the
/// same curve both times.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Regime {
    #[default]
    Standing,
    Walking,
    Running,
}

impl Regime {
    /// The regime a take-off speed buys, which is the ROM's row select read through
    /// [`air_row`] rather than re-derived: rows `[0,1]` are the standing arc, row 2 the
    /// walking arc and rows `[3,4]` the running one.
    ///
    /// It reads the byte's MAGNITUDE, because the byte the machine compares is a magnitude
    /// and not a signed speed -- see [`air_row`], and SMB-154 for how that got away from us
    /// once. Two wrong versions of this line are retired here: the signed compare, which
    /// sent a westward `-40` to `Standing` and underpriced the fast westward jump, and the
    /// `cast_unsigned` SMB-151 put in its place, which sent a westward `-4` to `Running`
    /// and overpriced the slow one. The two numbers below are the ROM's own `$10` and `$19`,
    /// and they now mean the same thing travelling either way.
    pub fn from_speed(h_speed: i8) -> Self {
        Self::from_magnitude(h_speed.unsigned_abs())
    }

    fn from_magnitude(speed: u8) -> Self {
        match air_row_magnitude(speed) {
            0 | 1 => Regime::Standing,
            2 => Regime::Walking,
            _ => Regime::Running,
        }
    }

    /// Which of the ROM's seven rows this arc is: 0, 2 and 3.
    ///
    /// Nothing is lost by the collapse, because row 1 is byte-for-byte row 0 and row 4 is
    /// byte-for-byte row 3. Routing the gravity bytes through here is what keeps them and
    /// the published tables from drifting into two stories about one jump.
    pub fn air_row(self) -> usize {
        match self {
            Regime::Standing => 0,
            Regime::Walking => 2,
            Regime::Running => 3,
        }
    }

    fn row(self) -> usize {
        match self {
            Regime::Standing => 0,
            Regime::Walking => 1,
            Regime::Running => 2,
        }
    }

    /// The ascent rung ladder: velocity byte and frames per rung, as measured.
    ///
    /// Used only for the shape of the stub after a release. The ladder's own sum in pixels
    /// is about ten pixels more than the measured rise over a standing jump, because the
    /// byte is the whole part of a quantity whose remainder lives at $0400 and $0705; see
    /// [`Blind::SubPixelRemainder`].
    pub fn ladder(self) -> &'static [(i8, u32)] {
        match self {
            Regime::Standing => &[(-4, 7), (-3, 8), (-2, 8), (-1, 8)],
            Regime::Walking => &[(-4, 8), (-3, 9), (-2, 8), (-1, 9)],
            Regime::Running => &[(-5, 6), (-4, 6), (-3, 7), (-2, 6), (-1, 6)],
        }
    }

    /// Frames from the take-off frame to the apex, at a full hold: 28, 32 and 29.
    ///
    /// The published ascent times, and deliberately not the sum of [`Regime::ladder`],
    /// which is a different clock on the same jump. See [`APEX_FRAMES`].
    pub fn apex_frames(self) -> u64 {
        APEX_FRAMES[self.row()]
    }

    /// Frames from the take-off frame to the apex at a given hold, using the release rule.
    ///
    /// The rung A was on stops dead and every rung after it runs about a quarter of its full
    /// length, which was measured twice and disagreed with itself by a third of a frame, so
    /// this is good to one frame. The two published released samples are tests.
    pub fn ascent_frames_at(self, hold_frames: u64) -> u64 {
        let mut left = hold_frames;
        let mut frames = 0u64;
        for (_, full) in self.ladder().iter() {
            if left == 0 {
                frames += u64::from((*full + 2) / 4).max(1);
            } else {
                let take = left.min(u64::from(*full));
                frames += take;
                left -= take;
            }
        }
        frames.min(self.apex_frames())
    }

    /// Pixels the release rule still buys after A lifts.
    ///
    /// The rule measured once is that the rung A was on stops dead and each rung after it
    /// runs about a quarter of its full length. In pixels that is this much rise, scaled by
    /// the ratio between the measured total and the ladder's own sum so the units stay
    /// honest. It is the one fitted number in this module, and [`Blind::ArcShape`] names it.
    pub fn release_stub_pixels(self) -> u16 {
        let ladder_px: u32 = self
            .ladder()
            .iter()
            .map(|(byte, frames)| u32::from(byte.unsigned_abs()) * frames)
            .sum();
        let stub_px: u32 = self
            .ladder()
            .iter()
            .map(|(byte, frames)| u32::from(byte.unsigned_abs()) * (frames + 2) / 4)
            .sum();
        let measured = RISE_PX[self.row()][HOLDS.len() - 1];
        u16::try_from(stub_px * u32::from(measured) / ladder_px.max(1)).unwrap_or(0)
    }
}

/// The measured fall profile: byte and frames, then +4 for as long as it takes.
pub const FALL_LADDER: &[(i8, u32)] = &[(1, 2), (2, 2), (3, 3), (4, u32::MAX)];

/// Pixels the fall profile covers in the first `frames` frames of a drop, capped at `rise`.
pub fn fallen_pixels(rise_pixels: u16, frames: u64) -> u16 {
    let mut total = 0u32;
    let mut left = frames;
    for (byte, count) in FALL_LADDER.iter() {
        let cap = u64::from(*count);
        let take = left.min(cap);
        total += u32::from(byte.unsigned_abs()) * u32::try_from(take).unwrap_or(u32::MAX);
        left -= take;
        if total >= u32::from(rise_pixels) || take < cap {
            break;
        }
    }
    u16::try_from(total.min(u32::from(rise_pixels))).unwrap_or(rise_pixels)
}

/// How many rows below his feet one frame's descent may look for something to land on.
///
/// The fastest fall on this cartridge is 4 px a frame, so a frame crosses at most one row
/// boundary; four leaves room for a surface that is not on a boundary (a lift's Y byte is its
/// own) without letting a bad `arriving_y` walk the whole field. A frame that wants to fall
/// further than this has stopped being physics and started being a warp.
const MAX_SWEEP_ROWS: i16 = 4;

/// The `#$05` of `$DD39 CPY #$05`, in pixels: the largest residue under his feet byte that the
/// cartridge's landing path still runs. At this value and above it takes `$DF4B` and keeps
/// falling. See [`Sketch::land_snap`].
const LAND_SNAP_RESIDUE_LIMIT: i16 = 5;

/// Pixels fallen `frames` frames after an apex, with nothing capping the total.
///
/// [`fallen_pixels`] stops the sum at the rise it is paying back. That is right for the
/// envelope the arc study measured, which compares ascent to descent on legs that both stayed
/// above the row they left, and wrong for everything below that row - which is where a pit
/// is. SMB-140 watched 87 falls that passed the row they left from, and the drop is `+4` per
/// frame on every one of them, on every frame, forever. A clamp at `rise_pixels` cannot say
/// that, and the clamp is the whole reason the sketch hovers: it flattened every descending
/// `next` onto the take-off row, so the landing path was handed a height that had already
/// given up.
pub fn fallen_past_apex_pixels(frames: u64) -> i16 {
    let mut total = 0u32;
    let mut left = frames;
    for (byte, count) in FALL_LADDER.iter() {
        let cap = u64::from(*count);
        let take = left.min(cap);
        total = total.saturating_add(
            u32::from(byte.unsigned_abs()) * u32::try_from(take).unwrap_or(u32::MAX),
        );
        left -= take;
        if take < cap {
            break;
        }
    }
    i16::try_from(total).unwrap_or(i16::MAX)
}

/// The row of the cell that carries a body whose feet are at `feet_y`.
///
/// The row is the picture's own, because [`Ground::support`] is asked in nametable cells: a
/// nametable row `n` covers screen pixels `8n + $08` to `8n + $0F`, so the cell whose TOP
/// edge is under his feet is the one at `(feet_y - 8) / 8`. Stated from the `y` he rests at,
/// that is exactly [`feet_row_at`], the function [`Sketch::row`] uses - so the row a
/// [`Situation`] names and the row a support test asks are the same number, which they were
/// not before SMB-140.
///
/// `feet_y / 8` asks the cell one row BELOW the one carrying him, and its pixel answer
/// `row * 8` is then the same pixel again, which is how the pair hid for the whole life of
/// this module: the height was right, the lookup was a row low, so flat ground agreed with
/// the game byte for byte and a ledge one row down did not exist at all.
///
/// The cartridge's own grid is coarser again: the ring cell at `$0500` is a 16 px block
/// ([`smb_model::ring::ROW_BYTES`]), and SMB-140 measured standing `feet_y mod 16 == 0` on
/// 40 124 of 40 124 ring-standing frames, every level, no exception. A carrying row in a
/// real level is therefore always odd, and a model that rests a body on an even row has
/// found an eight-pixel ledge the engine cannot build.
///
/// Euclid, so a body above the top of the field is read at a negative row and
/// [`Ground::support`] answers [`Support::Unknown`] for it. That is the honest answer, and it
/// is the one that keeps him up: see [`Sketch::support_under`].
fn carry_row(feet_y: i16) -> i16 {
    let cropped = i32::from(feet_y).saturating_sub(i32::from(TOP_CROP_PIXELS));
    i16::try_from(cropped.div_euclid(8)).unwrap_or(i16::MAX)
}

/// Exact 6502 `$F1F6` (`GetXOffscreenBits`) for the player (`X = 0`), testing
/// the right edge (`Y = 1`, `cam_right = cam_left + 255`) before the left edge
/// (`Y = 0`, `cam_left`). Returns the first non-zero bitmask from `$F1E3[0..16]`:
/// - bit 7 (`0x80`) set: at or west of `cam_left` (`$B009 ASL A / BCS $B013`)
/// - bit 5 (`0x20`) set: within 16 px of or east of `cam_right` (`$B00F AND #$20`)
fn player_x_offscreen_bits(player_x: u16, cam_left: u16, cam_right: u16) -> u8 {
    const TABLE: [u8; 16] = [
        0x7F, 0x3F, 0x1F, 0x0F, 0x07, 0x03, 0x01, 0x00, 0x80, 0xC0, 0xE0, 0xF0, 0xF8, 0xFC, 0xFE,
        0xFF,
    ];
    for (y, edge) in [(1usize, cam_right), (0usize, cam_left)] {
        let diff = edge.wrapping_sub(player_x);
        let lo = diff as u8;
        let hi = (diff >> 8) as i8;
        let idx = if hi < 0 {
            if y == 1 { 0x0F } else { 0x07 }
        } else if hi >= 1 {
            if y == 1 { 0x07 } else { 0x0F }
        } else if lo < 0x38 {
            usize::from(lo >> 3) + if y == 0 { 8 } else { 0 }
        } else if y == 1 {
            0x07
        } else {
            0x0F
        };
        let bits = TABLE[idx];
        if bits != 0 {
            return bits;
        }
    }
    0
}

/// The pixel his feet come to rest on when the cell on row `row` carries him.
///
/// The inverse of [`carry_row`], written here rather than spelled out at the call site
/// because the two have to agree exactly: a landing this is 1 px wrong is a landing the
/// byte-level diff will call a defect, and the pair wants to be checked against each other.
fn rest_feet_at_row(row: i16) -> i16 {
    let pixel = i32::from(row)
        .saturating_mul(8)
        .saturating_add(i32::from(TOP_CROP_PIXELS));
    i16::try_from(pixel).unwrap_or(i16::MAX)
}

/// The column one of the game's two foot probes reads for a body whose box starts at `x`.
fn foot_column(x: u16, off: u16) -> i16 {
    i16::try_from((u32::from(x) + u32::from(off)) / 8).unwrap_or(i16::MAX)
}

/// A surface's three-way answer, in the same alphabet as a tile's.
fn support_of_surface(answer: Option<bool>) -> Support {
    match answer {
        Some(true) => Support::Solid,
        Some(false) => Support::Air,
        None => Support::Unknown,
    }
}

/// Pixels fallen after `frames` frames, per frame, without going past the rise.
fn fallen_delta(rise_pixels: u16, frame: u64) -> i16 {
    i16::try_from(
        i32::from(fallen_pixels(rise_pixels, frame + 1))
            - i32::from(fallen_pixels(rise_pixels, frame)),
    )
    .unwrap_or(i16::MAX)
}

/// A jump's shape, from the two published tables.
///
/// Built by interpolating the measured columns, which is the operation the envelope
/// document used to predict thirty-nine tapes it had not been built from and came back
/// within 0.7 px on height and on air. So this is not a model of Mario; it is that
/// prediction, in code, with its error already measured by somebody else.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Flight {
    /// The jump's regime, from the take-off speed.
    pub regime: Regime,
    /// Frames A is held.
    pub hold_frames: u64,
    /// Pixels above the surface he left, at the apex.
    pub rise_pixels: u16,
    /// Frames off the ground.
    pub air_frames: u64,
    /// Frames past the apex, and the number that says the two ladders do not close.
    ///
    /// Between the last ascent rung and the first descent rung the published tables leave
    /// one to four frames unaccounted for at the top of a jump. That is a property of the
    /// game this sketch does not explain, so it is reported rather than absorbed.
    pub unaccounted_frames: i16,
    /// Whether the hold is past [`SATURATING_HOLD`].
    pub saturated: bool,
}

impl Flight {
    /// What a hold buys in this regime, interpolating the published columns.
    pub fn measure(regime: Regime, hold_frames: u64) -> Self {
        let hold = hold_frames.clamp(1, HOLDS[HOLDS.len() - 1]);
        let (lo, hi) = bracket(hold);
        let rise = interp(
            u64::from(RISE_PX[regime.row()][lo]),
            u64::from(RISE_PX[regime.row()][hi]),
            hold,
            HOLDS[lo],
            HOLDS[hi],
        );
        let air = interp(
            AIR_F[regime.row()][lo],
            AIR_F[regime.row()][hi],
            hold,
            HOLDS[lo],
            HOLDS[hi],
        );
        let ascent = regime.ascent_frames_at(hold);
        let rise16 = u16::try_from(rise).unwrap_or(u16::MAX);
        let descent = descent_frames(rise16);
        Flight {
            regime,
            hold_frames,
            rise_pixels: rise16,
            air_frames: air,
            unaccounted_frames: i16::try_from(
                i64::try_from(air).unwrap_or(i64::MAX)
                    - i64::try_from(ascent).unwrap_or(i64::MAX)
                    - i64::try_from(descent).unwrap_or(i64::MAX),
            )
            .unwrap_or(i16::MAX),
            saturated: hold_frames >= SATURATING_HOLD,
        }
    }

    /// Pixels he moves east per frame when the direction is released at take-off.
    ///
    /// The law is `dx = air frames x take-off speed / 16`, to within 0.75 px on 42 of 42
    /// arcs, with no drag: a released flight keeps its speed for its whole length. So a
    /// released jump is the only one whose landing is computable from the frame it starts
    /// on, which makes it the regime a jump that has to land somewhere should be in.
    pub fn released_carry_pixels(h_speed: i8, air_frames: u64) -> i32 {
        i32::from(h_speed) * i32::try_from(air_frames).unwrap_or(i32::MAX) / 16
    }

    /// How far he gets while A is held: the rise so far, after `frame` frames of ascent.
    ///
    /// While A is still down the frame index *is* the hold index, so this is the published
    /// table read at the current hold rather than a fit.
    pub fn rise_at_hold(regime: Regime, hold: u64) -> u16 {
        let hold = hold.clamp(1, HOLDS[HOLDS.len() - 1]);
        let (lo, hi) = bracket(hold);
        u16::try_from(interp(
            u64::from(RISE_PX[regime.row()][lo]),
            u64::from(RISE_PX[regime.row()][hi]),
            hold,
            HOLDS[lo],
            HOLDS[hi],
        ))
        .unwrap_or(u16::MAX)
    }

    /// The vertical move for the `frame`-th frame after the apex, down positive.
    pub fn fall_delta(&self, frame: u64) -> i16 {
        fallen_delta(self.rise_pixels, frame)
    }
}

/// Frames the measured fall profile needs to undo a rise.
pub fn descent_frames(rise_pixels: u16) -> u64 {
    let mut frames = 0u64;
    while (frames < 4_096) && fallen_pixels(rise_pixels, frames) < rise_pixels {
        frames += 1;
    }
    frames
}

/// The measured value at a hold length between two published columns: linear, rounded.
pub fn interp(lo: u64, hi: u64, hold: u64, hold_lo: u64, hold_hi: u64) -> u64 {
    if hold <= hold_lo {
        return lo;
    }
    if hold >= hold_hi || hold_hi <= hold_lo {
        return hi;
    }
    let span = hold_hi - hold_lo;
    if hi >= lo {
        lo + ((hi - lo) * (hold - hold_lo) + span / 2) / span
    } else {
        lo - ((lo - hi) * (hold - hold_lo) + span / 2) / span
    }
}

/// Which two published columns a hold falls between, as indexes into [`HOLDS`].
pub fn bracket(hold: u64) -> (usize, usize) {
    if let Some(at) = HOLDS.iter().position(|h| *h == hold) {
        return (at, at);
    }
    let hi = HOLDS
        .iter()
        .position(|h| *h >= hold)
        .unwrap_or(HOLDS.len() - 1);
    (hi.saturating_sub(1), hi)
}

/// The button state for one frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Press {
    /// Down is held; the movement pass decides whether to filter it.
    pub down: bool,
    /// A is down.
    pub jump: bool,
    /// Which way the direction pad is held: -1 west, 0 none, 1 east.
    pub direction: i8,
    /// B is down.
    pub run: bool,
}

impl Press {
    /// Nothing held.
    pub const REST: Press = Press {
        down: false,
        jump: false,
        direction: 0,
        run: false,
    };

    /// East, with B: the button set every skill in the library presses.
    pub const RUN_EAST: Press = Press {
        down: false,
        jump: false,
        direction: 1,
        run: true,
    };

    /// East and A together, which is what `Envelope::buttons` asks for on frame one.
    pub const JUMP_EAST: Press = Press {
        down: false,
        jump: true,
        direction: 1,
        run: true,
    };
}

/// Which of the clock's own branches owned a frame.
///
/// Kept because "the model and the cartridge disagree on frame 88" is only actionable once
/// someone can say which branch was asked, and because the divergence instrument prints a
/// histogram of these as its guess at the cause. It is a diagnosis, not an input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    /// Standing, stick released, byte already zero. Everything resets and nothing is added.
    Stopped,
    /// Steered with the motion on the walk gear.
    Walk,
    /// Steered with the motion on the run gear.
    Run,
    /// Steered with the motion and came out over the ceiling, so the ceiling was written
    /// into the byte and the fraction underneath it was left alone.
    Clamp,
    /// Steered with the motion using the hard word a previous clamp handed over.
    Armed,
    /// Released on the ground, byte not yet zero, and the latch was already set.
    Brake,
    /// The first frame of that same brake, which chooses the magnitude to latch.
    BrakeOnset,
    /// Steered against the motion on a latched magnitude, doubled if he was already skidding.
    Skid,
    /// The first frame of steering against the motion.
    TurnOnset,
    /// Steered against the motion at or below [`FLIP_BYTE`], so the register was assigned
    /// rather than decremented. This is the pivot, and it is not a mechanic: it is a skid
    /// that has run out of travel.
    Pivot,
    /// In the air with nothing on the direction pad. Adds nothing at all.
    AirCoast,
    /// In the air, steering the way he is already going.
    AirGo,
    /// In the air, steering against it.
    AirRev,
    /// In the air and over the ceiling. The air clamps exactly as the ground does.
    AirClamp,
}

/// The sideways register and the four things the game remembers beside it.
///
/// There is no facing in here, because the game does not keep one either. Across every
/// recorded frame that has a non-zero speed byte and a readable $0045, the two agree
/// 4093 times out of 4093 with no exception in any specimen: the "facing" is the sign of
/// the speed byte, held over while the byte is zero. So "steering against the way he
/// faces" is really "steering against the way he is moving", and the field here exists only
/// to carry the sign across a frame at byte zero.
///
/// Held over is not the same as born with, and the difference is one frame long and worth a
/// pixel a frame forever. At a level start $0045 is 0 -- not east, not west, no way he has
/// ever moved -- and the game compares that byte with the way the stick is asking for twice
/// in one routine: once to decide whether to run, once to decide whether to double. Both
/// say no on the frame he starts, which is why his first frame is the walking word twice.
/// Every recorded specimen holds east from its first frame, so not one of the 4093
/// agreements can see this; the evidence is `ramp/rw-cold-2026-11-26.txt` and
/// `ramp/rw-run-2026-11-26.txt`, dumped with `--all` because a dump of changed bytes
/// cannot show a byte that is zero.
///
/// There is also no separate skid magnitude, and no airborne gear to remember at all. A
/// skid is a shift, and the air asks his own byte which routine owns it: at or below the
/// walking ceiling a flight adds the walking word against 24, above it the running word
/// against 40, whatever the buttons were doing on the way up. The fifth draft of the law
/// deleted the last two fields of this struct for that reason, and `ramp/probe10.sh` is the
/// evidence, cut because the corpus held no frame that could tell the two stories apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clock {
    /// `$0700`, captured by the mover before terrain can clear the signed speed.
    /// `None` lets an unseeded body start from its current speed.
    pub magnitude: Option<u8>,
    /// Whether `$0703` selects the hard friction word on the next slow frame.
    pub running_speed: bool,
    /// `$0033`, the last non-neutral direction, as a sign.
    pub input_direction: i8,
    /// $0783, the grace that keeps the run gear one press alive.
    pub grace: u8,
    /// The sign of the byte, held while it is zero. Derived, never pressed.
    pub facing: i8,
    /// The magnitude a deceleration committed to. Zero means no deceleration is in progress.
    /// It survives the byte falling to zero, the air, and a landing.
    pub latch: u16,
    /// Whether a grounded frame has already braked against the motion once, which is what
    /// turns the second frame of a skid into a doubled one. Ground only.
    pub skid: bool,
    /// The hard word a clamp owes to the next frame. One frame, no more.
    pub armed: u16,
}

impl Default for Clock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock {
    /// A clock that has never been run, standing still, with no way he is moving yet.
    ///
    /// `facing` starts at 0 and that is a reading, not a choice. Read out of RAM with
    /// `ramwatch --all` at the 1-1 handover (`ramp/rw-cold-2026-11-26.txt`): $0045 is 0
    /// there and stays 0 through six frames of nothing pressed, and becomes $01 on the way
    /// OUT of the first frame that moves him -- the same frame whose word is doubled. The
    /// earlier value of 1 came from "it reads $01 on frame 1 of every recorded specimen",
    /// which every specimen satisfies for a different reason: they all hold east from
    /// their first frame, so the byte cannot separate "starts at 1" from "starts at 0 and
    /// the frame it turns non-zero is doubled". See the go branch for what that costs.
    pub fn new() -> Self {
        Clock {
            magnitude: None,
            running_speed: false,
            input_direction: 1,
            grace: 0,
            facing: 0,
            latch: 0,
            skid: false,
            armed: 0,
        }
    }

    /// Dry movement in ROM order: select the word, update the ground latch and
    /// pivot, apply the direction mask, then move. The caller publishes the new
    /// magnitude after the jump has consumed the old one.
    fn step_rom(
        &mut self,
        byte: i8,
        frac: u8,
        mode: (bool, bool, bool),
        press: Press,
        want: i8,
        raw: Press,
    ) -> (Move, i8, u8) {
        let (grounded, wet, jumped) = mode;
        let magnitude = self.magnitude.unwrap_or(byte.unsigned_abs());
        self.grace = self.grace.saturating_sub(1);
        let running = if grounded {
            if !wet && press.direction == self.facing {
                if press.run {
                    self.grace = GRACE_LOAD;
                }
                press.run || self.grace != 0
            } else {
                false
            }
        } else {
            magnitude >= 25
        };
        let ceiling = if wet && grounded {
            WATER_MAX_SPEED
        } else if running {
            MAX_SPEED
        } else {
            WALK_MAX_SPEED
        };
        let mut word = if running {
            RUN_WORD
        } else if self.running_speed || magnitude >= 33 {
            HARD_WORD
        } else {
            WALK_WORD
        };
        // $B57F compares the previous input direction, before $B361 replaces it.
        if self.input_direction != self.facing {
            word <<= 1;
        }

        let mut byte = byte;
        let mut frac = frac;
        let mut pivoted = false;
        if grounded || wet && jumped {
            // $B35A runs this latch on ground; $B398 also runs it on the wet
            // jumped arm. The walked-off arm skips it even in water.
            if magnitude >= 28 {
                self.running_speed = true;
            } else if raw.direction != 0 || raw.run || raw.down {
                if raw.direction == self.facing {
                    self.running_speed = false;
                } else if magnitude < 11 {
                    self.facing = self.input_direction;
                    byte = 0;
                    frac = 0;
                    pivoted = true;
                }
            }
            if press.direction != 0 {
                self.input_direction = press.direction;
            }
        }

        if !grounded && press.direction == 0 {
            return (Move::AirCoast, byte, frac);
        }
        let direction = if want != 0 { want } else { -byte.signum() };
        if direction == 0 {
            return (Move::Stopped, byte, frac);
        }
        let mut next = register(byte, frac).wrapping_add(i16::from(direction) * word as i16);
        let mut kind = if pivoted {
            Move::Pivot
        } else if !grounded {
            if direction == self.facing {
                Move::AirGo
            } else {
                Move::AirRev
            }
        } else if want == 0 {
            Move::Brake
        } else if direction != self.facing {
            Move::Skid
        } else if running {
            Move::Run
        } else {
            Move::Walk
        };
        if (direction > 0 && byte_of(next) >= ceiling)
            || (direction < 0 && byte_of(next) < -ceiling)
        {
            next = ceiling_write(next, ceiling);
            kind = if grounded {
                Move::Clamp
            } else {
                Move::AirClamp
            };
        }
        if byte_of(next) != 0 {
            self.facing = byte_of(next).signum();
        }
        (kind, byte_of(next), frac_of(next))
    }

    /// One frame of the register, and the branch that owned it.
    ///
    /// `byte` and `frac` are $0057 and $0705 as the frame starts - the speed in sixteenths
    /// of a pixel and the fraction that rides under it, which is what makes a clamp land on
    /// an odd sixteenth. `want` is the pressed direction and `run` is B.
    ///
    /// `grounded` is honest only if it means standing at *both* ends of the frame, which is
    /// what makes a landing frame belong to the air and hold its byte. See
    /// `docs/smb-sketch-world.md`, "Two edge frames, and the air owns both of them".
    pub fn step(
        &mut self,
        byte: i8,
        frac: u8,
        grounded: bool,
        want: i8,
        run: bool,
    ) -> (Move, i8, u8) {
        let v = register(byte, frac);

        // The facing is refreshed from the byte this frame starts on, so a turn shows up on
        // the same row whose byte changed sign rather than the one after it.  This comes
        // FIRST, before `against`: a frame whose byte has just changed sign is steering with
        // the motion, not against it, and reading the stale sign instead asks the brake
        // branch about a frame that is not braking.
        if byte != 0 {
            self.facing = byte.signum();
        }
        let against = want != 0 && want == -self.facing;

        // $B52E-$B543 gates the grace on `$000C == $0045` beside the B bit: the run gear is
        // offered only to a frame that is already asking to go the way he is moving. That is
        // the same comparison as the doubling below, so it fails on the frame his byte is
        // born on -- B held from before the first step loads nothing, and $0783 is still 0
        // on the doubled frame and $0A on the one after it (`ramp/rw-run-2026-11-26.txt`
        // f4/f5). B with the stick home does still reload it, because the stick byte is held
        // over while it is neutral (`p-b-nodir`), so this is `facing != 0` and not `want`.
        if grounded && run && !against && self.facing != 0 {
            self.grace = GRACE_LOAD;
        } else if self.grace > 0 {
            self.grace -= 1;
        }

        // B, or what is left of the grace it loaded, is the run gear. Nothing else is.
        let run_gear = run || self.grace > 0;
        let gear = if run_gear { RUN_WORD } else { WALK_WORD };
        let ceil: i8 = if run_gear { MAX_SPEED } else { WALK_MAX_SPEED };

        if !grounded {
            // THE AIR ASKS THE BYTE, not the buttons.  At or below the walking ceiling a
            // flight adds the walking word against a ceiling of 24; above it, the running
            // word against 40.  B and the grace are not consulted in the air, and nothing is
            // inherited from the ground, which is why this branch needs no state at all.
            //
            // Three specimens cut at `ramp/probe10.sh` say so, and nothing in the previous
            // 159 could: a20-run takes off at byte 20 with B held and its grace loaded and
            // climbs 20, 21, 22, 23, 24 and then sits on 24 for the rest of the flight;
            // a24-run holds 24 for all 23 of its airborne frames with B held throughout;
            // a24-run2, one frame later and one unit faster, climbs to 40.  The fourth draft
            // froze the last grounded gear into the air instead, and passed every frame the
            // corpus held, because not one recorded frame is airborne with the run gear and a
            // direction held between byte 1 and 24.
            let (air_word, air_ceil) = if byte.abs() <= WALK_MAX_SPEED {
                (WALK_WORD, WALK_MAX_SPEED)
            } else {
                (RUN_WORD, MAX_SPEED)
            };
            if want == 0 {
                return (Move::AirCoast, byte, frac);
            }
            let mut word = air_word;
            let mut kind = if want == self.facing {
                Move::AirGo
            } else {
                Move::AirRev
            };
            if kind == Move::AirRev {
                if self.latch == 0 {
                    self.latch = if byte.abs() >= BRAKE_LATCH_BYTE {
                        HARD_WORD
                    } else {
                        WALK_WORD
                    };
                }
                // A reversal gives the word to the latch once the byte is on or under the
                // walking ceiling: n-air-rev f64 subtracts the latched $00d0 at byte 24 with
                // the run word still sitting in $0701:$0702, and $00d0 again at 22 and 23.
                if byte.abs() <= WALK_MAX_SPEED {
                    word = self.latch;
                }
            }
            let mut nxt = v.wrapping_add(i32::from(want) as i16 * word as i16);
            if byte_of(nxt).abs() > air_ceil {
                nxt = ceiling_write(nxt, air_ceil);
                kind = Move::AirClamp;
            }
            return (kind, byte_of(nxt), frac_of(nxt));
        }

        if want == 0 && byte == 0 {
            self.latch = 0;
            self.skid = false;
            self.armed = 0;
            return (Move::Stopped, 0, frac);
        }

        if want == 0 || against {
            self.armed = 0;
            let onset = self.latch == 0;
            if onset {
                self.latch = if byte.abs() >= BRAKE_LATCH_BYTE {
                    HARD_WORD
                } else {
                    WALK_WORD
                };
            }
            let mut word = if onset {
                if byte.abs() >= BRAKE_ON_BYTE {
                    HARD_WORD
                } else {
                    WALK_WORD
                }
            } else {
                self.latch
            };
            let kind;
            if against {
                if self.skid {
                    word <<= 1;
                }
                if grounded {
                    self.skid = true;
                }
                if byte.abs() <= FLIP_BYTE {
                    let nxt = i32::from(want) as i16 * word as i16;
                    if grounded {
                        // The turn leaves its single magnitude behind for one frame, and the
                        // go branch takes it only where it beats the gear word. It does not
                        // drop the latch or the skid: the go branch clears those.
                        self.armed = self.latch;
                    }
                    if byte_of(nxt) != 0 {
                        self.facing = byte_of(nxt).signum();
                    }
                    return (Move::Pivot, byte_of(nxt), frac_of(nxt));
                }
                kind = if onset { Move::TurnOnset } else { Move::Skid };
            } else {
                kind = if onset { Move::BrakeOnset } else { Move::Brake };
            }
            let nxt = v - signum(v) * word as i16;
            return (kind, byte_of(nxt), frac_of(nxt));
        }

        if want == self.facing || self.facing == 0 {
            self.latch = 0;
            self.skid = false;
            // THE FRAME HIS BYTE IS BORN ON IS NOT A GEAR CHOICE.
            //
            // $B57F loads $0033 (the way the stick was last asking for, held over while it
            // is neutral) and $B581 compares it with $0045 (the way he is moving, held over
            // while the byte is zero); $B585/$B588 shift the 16-bit word left whenever the
            // two differ. The frame after a cold start they differ, because $0045 is 0 and
            // 0 is not a direction. The same compare one block earlier ($B534) is what
            // offers the run gear, so that frame is walking AND doubled, whatever B is doing
            // -- and `gear` cannot be trusted on it, which is why `base` does not read it.
            //
            // Read out of RAM, not inferred: a first frame of RIGHT from the handover takes
            // the register $0000 -> $0130 with $0045 0 -> 1 (`ramp/rw-cold-2026-11-26.txt`),
            // and a first frame of RIGHT+B takes it $0000 -> $0130 too, with $0783 still 0,
            // while the SECOND frame is where $00e4 first appears
            // (`ramp/rw-run-2026-11-26.txt`). Both from `ramwatch --all`, because a zero byte
            // is invisible to a dump that lists only what changed.
            let cold = self.facing == 0;
            debug_assert!(
                !cold || self.armed == 0,
                "a frame with no way he is moving cannot carry a clamp's word"
            );
            let over = byte.abs() >= ceil + OVERSHOOT;
            let base = if over {
                HARD_WORD
            } else if cold {
                WALK_WORD
            } else {
                gear
            };
            // The pending word is a floor and not a replacement: a turn made without B goes
            // on the hard word because it is the bigger of the two, and a turn made with B
            // held goes on the run word for the same reason. A cold frame has no pending
            // word to take (the assert above), so its shift is the whole story there.
            let doubled = base << 1;
            let word = if cold { doubled } else { base.max(self.armed) };
            let mut kind = if cold {
                Move::Walk
            } else if self.armed > base {
                Move::Armed
            } else if run_gear {
                Move::Run
            } else {
                Move::Walk
            };
            self.armed = 0;
            let mut nxt = v.wrapping_add(i32::from(want) as i16 * word as i16);
            if byte_of(nxt).abs() > ceil {
                if byte_of(nxt).abs() >= ceil + OVERSHOOT {
                    self.armed = HARD_WORD;
                }
                kind = Move::Clamp;
                nxt = ceiling_write(nxt, ceil);
            }
            return (kind, byte_of(nxt), frac_of(nxt));
        }

        // Only reachable if the clock has lost its footing: the byte is non-zero, the stick
        // is neither with it, against it, nor released.
        debug_assert!(
            false,
            "unhandled: byte {byte} want {want} facing {}",
            self.facing
        );
        (Move::Stopped, byte, frac)
    }
}

/// The two halves of the sideways register as one signed number, $0057:$0705.
fn register(byte: i8, frac: u8) -> i16 {
    (i16::from(byte) << 8) | i16::from(frac)
}

/// The byte half. An arithmetic shift, so a negative register floors the way the 6502's
/// pair does: -616 reads as byte -3, fraction $98.
fn byte_of(v: i16) -> i8 {
    (v >> 8) as i8
}

/// The fraction half, which the clamp never touches.
fn frac_of(v: i16) -> u8 {
    v as u8
}

/// Sign that never answers zero, because the game subtracts from a register by its own
/// sign and a register of zero never reaches this path.
fn signum(v: i16) -> i16 {
    if v < 0 { -1 } else { 1 }
}

/// The clamp: put the ceiling into the byte and leave the fraction exactly where it was.
///
/// This is the whole of the game's trimming, and it is why a byte lands on odd sixteenths
/// rather than on the ceiling's own fraction.
fn ceiling_write(v: i16, ceil: i8) -> i16 {
    let sign: i8 = if v < 0 { -1 } else { 1 };
    let byte = (sign as i16 * i16::from(ceil)) as u8;
    (((u16::from(byte)) << 8) | u16::from(v as u8)) as i16
}

/// What the sketch says about a touch between his body and an animal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Contact {
    /// His feet win. The body becomes a corpse.
    Stomp,
    /// It costs a life, or a size.
    Harm,
    /// Nothing happened.
    Nothing,
}

/// `$001D` == 0: on the ground. [`Sketch::rest`] writes it, and deliberately keeps
/// [`Sketch::v_residue`] -- the residue a landing does not zero is what 914 of 1 095
/// RESIDUE-01 frames turn on -- so the byte goes to zero and the phase does not.
pub const FLOAT_GROUNDED: u8 = 0;
/// `$001D` == 1: a body that JUMPED. `$B351` sends it to `$B376`, the latch with three tests.
pub const FLOAT_JUMPED: u8 = 1;
/// `$001D` == 2: a body whose floor went away with no press. `$B351` sends it to `$B36D`, which
/// is `LDA $070A / STA $0709` and then the mover -- an unconditional swap, none of the tests.
pub const FLOAT_WALKED_OFF: u8 = 2;

/// Horizontal overlap for the default small-player/goomba box pair (rows 1 and 9).
///
/// Measured with both bodies pinned every frame so nothing moves: kill at every gap from
/// -10 to +10 and nothing at 11, at two different pins, one pixel of margin. The box is
/// symmetric, so a body east of him kills him too, down to gap -10.
pub const KILL_BOX_PIXELS: i16 = 10;
/// Maximum depth for the default small-player/goomba box pair, in pixels.
///
/// Read off the pinned census: at 18 px above the body's top a stomp still happens, and at
/// 19 px nothing happens at all. Other box rows have different limits; a seeded body
/// uses its read row through [`contact_boxes`].
pub const DECIDING_WINDOW_PIXELS: i16 = 18;
/// The law's own vertical measurement: how far a body's top is below his, in pixels.
///
/// One function because two are how a print and a verdict drift apart. The contact record
/// ([`ContactAsk`]) needs the number the law USED, and a reader that subtracted the two fields
/// again would be a second law wearing the first one's clothes -- the failure this lane keeps
/// paying for (SMB-581's `--contact-probe` column is that defect, measured).
pub const fn contact_depth(mario_y: i16, body_y: i16) -> i16 {
    body_y - mario_y
}

/// Why a body that was on the list this frame never reached [`contact_boxes`].
///
/// A corpse or flipped body cannot harm him, an odd `$0009` frame skips contact, and
/// a `$24`-`$2C` id never reaches `$D853`. Keep those refusals separate from a box test
/// that ran and found no overlap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AskSkip {
    /// `float == 4` already: the loop passes a corpse by without judging it.
    Corpse,
    /// `$D868-$D86C` refuses a flipped body while its movement can continue.
    Flipped,
    /// `$0009` odd, so this frame does not reach the contact routine.
    Parity,
    /// An earlier contact changed the player out of normal gameplay.
    Control,
    /// The id class never reaches the dispatcher: a lift is not a contact event.
    Kind,
}

/// One body's contact ask, captured inside the loop that decided, on the values it was given.
///
/// This is the record a print of the model's OWN verdict has to come from. `Sketch::step` moves
/// `x`, `y` and every body before it returns, so anything computed after the call from the same
/// fields can read a body after it moved. The player has completed terrain contact when the
/// law runs. Walkers have not moved yet; Bullet Bills have. `skip` names the refusal when there was no
/// ask, and `verdict` is then [`Contact::Nothing`] because nothing was decided.
#[derive(Clone, Copy, Debug)]
pub struct ContactAsk {
    /// `$000F+n`, or [`Body::SLOT_NONE`] for a body a caller posed rather than the loader armed.
    pub slot: u8,
    /// The id byte, `None` when the sketch has no word for this kind.
    pub kind: Option<u8>,
    /// `None` means the law was asked; `Some` says which gate refused it.
    pub skip: Option<AskSkip>,
    /// Player position at the contact test, after motion and terrain contact.
    pub player_x: u16,
    pub player_y: i16,
    /// The box indices actually used, including defaults for unseeded bodies.
    pub player_box_row: u8,
    pub body_box_row: u8,
    /// `body.x - self.x`, measured when the box test runs.
    pub gap: i16,
    /// [`contact_depth`]: `body.y - self.y`, measured when the box test runs.
    pub depth: i16,
    /// The player's vertical displacement on the preceding frame, retained for diagnostics.
    pub prev_v: i8,
    /// The signed high byte of `$009F:$0433` after terrain contact, used by the verdict.
    pub force: i8,
    /// What the law answered. `Nothing` when `skip` is set.
    pub verdict: Contact,
}

impl ContactAsk {
    /// The value a slot holds before a frame has written it. It never escapes
    /// [`Sketch::contact_asks`], which is bounded by the count of writes; it exists so the
    /// record can be a fixed array and cost a rollout's hot loop nothing to allocate.
    const UNWRITTEN: ContactAsk = ContactAsk {
        slot: u8::MAX,
        kind: None,
        skip: Some(AskSkip::Corpse),
        player_x: 0,
        player_y: 0,
        player_box_row: 0,
        body_box_row: 0,
        gap: 0,
        depth: 0,
        prev_v: 0,
        force: 0,
        verdict: Contact::Nothing,
    };
}

/// Contact using the default small-player and goomba boxes, for callers without read rows.
pub fn contact(mario_y: i16, force: i8, body_y: i16, gap: i16) -> Contact {
    contact_boxes(mario_y, force, body_y, gap, 1, 9, None)
}

/// Inclusive overlap using the two rows read from the world representation.
///
/// `$D8F9` reads the force after the player's terrain pass. The walker arm stomps for
/// positive force and harms otherwise; landing clears that force before contact.
/// `$D8A7-$D8B9` sends hazards to harm; `$33` takes the force branch and `$12` rejects
/// its stomp at `$D96B`. Power-ups take a separate collection path and return no verdict
/// here. Water, shells, immunity and bounce chains remain unmodelled.
/// An unread box row returns no verdict, not evidence of safe space.
pub fn contact_boxes(
    mario_y: i16,
    force: i8,
    body_y: i16,
    gap: i16,
    player_row: u8,
    body_row: u8,
    kind: Option<u8>,
) -> Contact {
    let (Some(player), Some(body)) = (object_box_row(player_row), object_box_row(body_row)) else {
        return Contact::Nothing;
    };
    if !player
        .placed(0, i32::from(mario_y))
        .overlaps(&body.placed(i32::from(gap), i32::from(body_y)))
    {
        return Contact::Nothing;
    }
    if kind == Some(0x2e) {
        return Contact::Nothing; // $D883-$D887: collection bypasses the harm/stomp cascade.
    }
    let harms_on_touch =
        kind.is_some_and(|id| matches!(id, 0x0c | 0x0d | 0x12) || (id >= 0x15 && id != 0x33));
    if force > 0 && !harms_on_touch {
        Contact::Stomp
    } else {
        Contact::Harm
    }
}

/// The movement and terrain-contact rule used by a rollout.
///
/// `Legacy` keeps the original paid-pixel response for comparisons. `RomRow`
/// carries the dry mover's speed magnitude, friction latch and input direction;
/// selects the jump before acceleration; resolves feet before sides; and starts
/// a walk-off's gravity on the following frame.
///
/// The lower side probes ask west (`x+$02`) before east (`x+$0D`). A refusing
/// probe clears its direction bit even when the velocity guard skips the shove.
/// A taken shove moves exactly one pixel and clears the signed speed, preserving
/// its fraction and the magnitude already cached by the mover. The west guard
/// uses the N flag of `speed - 1`, including its asymmetry at `$80`.
///
/// `$0785` pauses camera scrolling at `$AFA9`; it does not suppress another shove.
/// `tests/pit_y_page.rs` checks consecutive shoves, both guard outcomes on both
/// faces, and the jump window at a native ledge. Painted landings use the arriving
/// row and updated force: residues 0..4 stamp the arriving Y; 5..15 redirect to
/// the guarded shove in the motion direction, skipping the normal side probes.
/// Head contact, live-floor ordering and unknown-terrain policy remain incomplete.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SideLaw {
    /// Back out only the pixels paid this frame, then test support.
    #[default]
    Legacy,
    /// Carry the dry motion clock and resolve feet before the guarded side probes.
    RomRow,
}

/// The grid row a sideways probe at this Y asks, under a given law.
///
/// Free rather than a method so the ring module can test the two laws against the sampler's
/// own arithmetic without posing a body. `feet_row_at(y)` is the grid row his feet are on.
pub fn side_grid_row(y: i16, law: SideLaw) -> i16 {
    match law {
        SideLaw::Legacy => feet_row_at(y) - 1,
        SideLaw::RomRow => feet_row_at(y) - i16::from((y & 15) < 8),
    }
}

/// A side probe can end the terrain pass without pushing the player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SideProbe {
    Clear,
    Wall,
    EndPass,
}

/// The picture, however the caller chose to get it.
pub trait Ground {
    /// Which alphabet this map answers from, in the one spelling a trace header carries.
    ///
    /// SMB-499 found the gap. `Ground` has two real implementations answering one question out
    /// of two alphabets: the ring module reads the collision-ring byte the cartridge itself
    /// probes (`$0500`/`$05D0`, judged by `$DF9A`), and [`TileMap`] reads a PPU pattern id
    /// judged by the learned load-bearing set. Their trace headers are byte-identical, only 18
    /// of 188 behaviour legs had a sibling log at all, and no artefact said which one had
    /// answered -- so a support answer could not be attributed to its instrument. A header
    /// token is the cheapest repair, and a TYPE constant is the cheapest honest form of it: the
    /// vocabulary lives here once, each impl names only the alphabet it really reads, and a
    /// driver cannot claim a channel it did not build because it passes the type it built.
    ///
    /// The default is `unknown`, not a guess at one of the two: a closure-backed map and a
    /// synthetic floor answer from neither cartridge alphabet, and a token that filled itself in
    /// would be the exact defect this row exists to close.
    const CHANNEL: &'static str = "unknown";

    /// What the cell at this column and row does.
    fn support(&self, column: i16, row: i16) -> Support;

    /// The byte this map answered `support` from, when it answers from a byte at all.
    ///
    /// Additive, and read by exactly two callers: `--per-frame-support` prints the byte it
    /// answered from, and [`Sketch`]'s body law asks the object's feet question with it, so the
    /// print and the law cannot be two readings of one cell. The rollout records it so a printed
    /// probe names the SAME reading [`Ground::support`] judged instead of a second one taken in
    /// the driver. Two
    /// vocabularies for one ask is the defect this project keeps meeting (the refusals
    /// counter, the kb row radix), and a support print that re-read the map in `cadence`
    /// would be exactly that -- it could print an answer the fall law never got.
    ///
    /// The default is `None` because most maps here are not byte-backed: [`TileMap`]
    /// holds a set of carrying cells and the closure impl holds a function, and neither
    /// has a byte to hand back. Printing `None` as `-` rather than `00` is the point --
    /// an unanswered probe and an answered-empty one are different facts, and collapsing
    /// them is how a census of `$00` cells once counted 352 answers that were never asked.
    fn probe_byte(&self, _column: i16, _row: i16) -> Option<u8> {
        None
    }

    /// Change a collision cell in this simulated world. Immutable maps decline
    /// the write; head contact reports that as an unmodelled terrain change.
    fn write_probe_byte(&mut self, _column: i16, _row: i16, _byte: u8) -> bool {
        false
    }

    /// Whether this cell stops him sideways, which the cartridge asks a different
    /// instrument than the one that answers `support`.
    ///
    /// `support` is about the picture a person reads: a nametable cell, judged by whether
    /// the tile has ever been seen carrying weight.  The sideways test on the cartridge
    /// never reads the nametable at all -- it reads a byte of the collision ring at
    /// `$0500`/`$05D0`, which the level parser fills from metatile range tables, and the
    /// two alphabets disagree in both directions.  Decoration (the 1-1 start hill `$30`
    /// `$26`-`$33`, the bushes at `$24`-`$27`) is drawn and is not a wall, and a lift is a
    /// wall that is drawn as nothing.  SMB-120 watched that happen: `!= Air` refused a
    /// walking leg at column 1 of 1-1, 189 frames early, on a hill.
    ///
    /// The default says only a cell known to carry weight stops him, which is the same
    /// incomplete set `support` was built from, and it is deliberately *permissive* about
    /// `Unknown`: an unmodelled cell lets him walk, and a route that walks through a
    /// picture is a bug a test can see, where a route that refuses to walk is a bug that
    /// reads as the planner being shy.  A caller that reads the ring should override this
    /// with the byte it read -- that is the wall-bearing set, and it is not learned yet.
    fn blocks_side(&self, column: i16, row: i16) -> bool {
        self.support(column, row) == Support::Solid
    }

    /// The response used by the ordered side pass. Geometric maps distinguish
    /// clear space from walls; terrain may also stop the pass without a shove.
    fn side_probe(&self, column: i16, row: i16) -> SideProbe {
        if self.blocks_side(column, row) {
            SideProbe::Wall
        } else {
            SideProbe::Clear
        }
    }

    /// Whether this cell answers an **object's** probe as solid, which is a third question
    /// next to `support` and `blocks_side`.
    ///
    /// The object terrain pass (`$DFC1` for class 0) asks the byte at the cell under the
    /// body's feet and the byte ahead of it, and treats both with `$E1B5`: `$00` plus `$26`,
    /// `$C2`, `$C3`, `$5F`, `$60` answer nothing and everything else stops a body. That is
    /// not the load-bearing set (a `$5F` water cell is feet-solid and object-air) and it is
    /// not the player's wall probe (a different slot, a different row, `x + $00` west rather
    /// than `x + $02`). See [`smb_model::motion::ahead_solid`].
    ///
    /// The default is permissive about `Unknown` for the same reason `blocks_side` is: a
    /// body that walks through a picture is a bug a test can see, and one that will not walk
    /// is a bug that reads as the planner being shy. A caller that reads the ring should
    /// override this with the byte it read, which is exact.
    fn object_solid(&self, column: i16, row: i16) -> bool {
        self.support(column, row) == Support::Solid
    }
}

/// The trace-header token naming which [`Ground`] answered a leg: `ground=ring`, `ground=tile`.
///
/// ONE function rather than a literal in each driver, because the token's whole job is that two
/// binaries cannot spell one fact two ways -- the failure shape already met with the refusals
/// counter and the kb row radix. A caller passes the type it actually built, so `replay
/// --terrain` prints `ring` and `replay --atlas` prints `tile` with no branch on the binary's
/// name, and `cadence` prints `ring` because its shadow is stepped on the ring map.
///
/// What the token cannot say is which page or ledger inside that alphabet answered, or how much
/// of the level that ledger had covered. It names the instrument, not its coverage.
pub fn ground_channel_token<G: Ground>() -> String {
    format!("ground={}", G::CHANNEL)
}

/// A grid of tile ids, asked through the load-bearing set.
///
/// A cell that draws something the load-bearing set has never been shown is `Unknown` and
/// not `Air`, because the set is known incomplete: a tile that carried him in one level is
/// missing from it, and one more is under suspicion as a ceiling.
#[derive(Clone, Debug)]
pub struct TileMap {
    /// Row-major tile ids.
    pub tiles: Vec<u8>,
    /// Cells per row.
    pub columns: usize,
    /// The id that means nothing is drawn. Supplied by the caller, because which id that is
    /// is a fact about the source of this grid and not about the game.
    pub empty: u8,
}

impl Ground for TileMap {
    /// PPU pattern ids through the learned load-bearing set: the other alphabet, and the one
    /// `replay --atlas` builds from a stitched page.
    const CHANNEL: &'static str = "tile";

    fn support(&self, column: i16, row: i16) -> Support {
        if column < 0 || row < 0 {
            return Support::Unknown;
        }
        // Past the end of a row the row-major arithmetic reads the next row's cells,
        // which would let a picture that stops at column 40 answer Solid for a Mario
        // standing at column 54. Off the edge of what was drawn is not air.
        if usize::try_from(column).unwrap_or(usize::MAX) >= self.columns {
            return Support::Unknown;
        }
        let at = usize::try_from(column).unwrap_or(usize::MAX)
            + usize::try_from(row).unwrap_or(usize::MAX) * self.columns;
        match self.tiles.get(at) {
            None => Support::Unknown,
            Some(id) if *id == self.empty => Support::Air,
            Some(id) if is_load_bearing(*id) => Support::Solid,
            Some(_) => Support::Unknown,
        }
    }
}

/// A picture answered by a closure, which is how a ledger or a fabricated level gets in.
impl<F: Fn(i16, i16) -> Support> Ground for F {
    fn support(&self, column: i16, row: i16) -> Support {
        self(column, row)
    }
}

/// One row the descent sweep visited, recorded for `--per-frame-support`.
///
/// A record and not a re-ask: [`Sketch::land_or_fall`] fills this as it judges the row, so the
/// printed byte is the byte the fold acted on. A driver that read the map again to print the
/// same cell would be able to print a reading the fall law never saw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SupportRow {
    /// The row asked, in the cartridge's row numbers.
    pub row: i16,
    /// The two feet, in [`FEET_X_OFFS`] order, from [`Ground::probe_byte`]. `None` on a map
    /// that is not byte-backed, and NOT `Some(0)`: a probe nobody answered and a probe that
    /// answered empty are different facts.
    pub bytes: [Option<u8>; 2],
    /// The two answers in the same order, before the fold. Kept apart from the fold because
    /// the ledge that catches him with one foot is the whole reason there are two columns.
    pub supports: [Support; 2],
}

/// Who chose a rest, which is the other half of "why does the cheap world think there is
/// ground here".
///
/// Deliberately three words and not a fold of [`FloorSource`]: a painted cell and a live
/// surface arrive by different asks -- a sweep of the rows he passed through, against a box
/// test on the feet he arrived with -- and `FloorSource::Tile` would print identically to
/// `Painted` while naming the second of them. A lift's own `FloorSource` byte is NOT carried
/// here either, so `--per-frame-support` cannot tell a lift from a car; that is a named limit
/// of the print, not a zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RestSource {
    /// Nothing said yes, so he went where the fall law put him.
    Nothing,
    /// A painted cell in the descent sweep.
    Painted,
    /// A live surface in [`Sketch::floors`].
    Floor,
}

/// What the ground test asked on the frame it ran, kept so `--per-frame-support` can print
/// the ask instead of inferring it from where he ended up.
///
/// SMB-497 closed the argument for this record with a number: on 50.7 % of legs the game
/// lands him later but somewhere else and never once rests him where the cheap world chose,
/// and no printed column on any artefact on disk carries WHY the cheap world believed a
/// surface existed. The residue test that used to be the answer is retired -- 1.00x against
/// a base rate already at 68.75 % -- so what is left to measure is the ask itself.
///
/// `None` while the frame never reached the ground test, which is a real class and not a
/// miss: `Sketch::step` sends a net climb straight to `self.y = next` without asking the
/// ground at all. `cadence` invalidates this at the top of every `step`, so a stale record
/// cannot be read as this frame's answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SupportProbe {
    /// The pixel the fall law put him at before anything held him.
    pub arriving_y: i16,
    /// [`Sketch::take_off_y`] as this frame found it -- the height every fall law here is
    /// stated from, and the one a reader cannot recover from `y` alone.
    pub take_off_y: i16,
    /// The two foot columns in [`FEET_X_OFFS`] order. They do not depend on the row, so the
    /// sweep names them once rather than five times.
    pub feet_columns: [i16; 2],
    /// The rows the sweep actually visited, in visit order. The sweep breaks on the first
    /// `Solid`, so these are the rows ASKED and not the rows in the range -- which is the
    /// difference between "the cell below was air" and "the cell below was never looked at".
    ///
    /// A fixed array because the bound is a constant: `to` is clamped to `from +
    /// [`MAX_SWEEP_ROWS`], so the range holds at most [`MAX_SWEEP_ROWS`] + 1 rows.
    /// `rows_asked` is how many are filled, and a unit test holds the bound.
    pub rows: [Option<SupportRow>; MAX_SWEEP_ROWS as usize + 1],
    /// How many entries of `rows` are `Some`.
    pub rows_asked: usize,
    /// Whether the sweep ran at all. It is skipped entirely while he is rising, so this is
    /// not the same question as `rows_asked == 0`: a rising frame asks nothing and a falling
    /// frame whose range came out empty asked nothing either, and the two read the same
    /// without this flag.
    pub sweep_ran: bool,
    /// The frame's folded answer -- the two-foot fold against the live-surface fold, which is
    /// exactly what [`Sketch::last_support`] was set to on this frame. Printed beside the
    /// un-folded pair so a reader can check the fold rather than trust it.
    pub folded: Support,
    /// Who chose the rest.
    pub source: RestSource,
    /// The pixel he was left standing at, or `None` when he was not stood up.
    pub rest_y: Option<i16>,
    /// Whether `--land-snap` refused this rest. Kept apart from `rest_y: None` on purpose: a
    /// frame with nothing under it and a frame whose ground was refused by the residue gate
    /// are different stories, and one column would merge the two into "no rest".
    pub snap_refused: bool,
}

/// The world, one frame at a time.
#[derive(Clone, Debug)]
pub struct Sketch<G: Ground> {
    /// Apply raw-direction filtering and carry crouching posture through a flight.
    pub down_input: bool,
    /// Opt-in native `$B000..$B037` horizontal screen-edge clamp (prevents
    /// `u16` wrap-around west of `camera_left` and clamps east of `camera_right - 16`
    /// while preserving `sub_x` and keeping `h_speed` during reversals away from the edge).
    pub screen_edge_clamp: bool,
    pub lakitu: Option<crate::lakitu::Lakitu>,
    /// Player collision-box index, copied from the IR at a hand-over.
    pub player_box_row: u8,
    /// The picture.
    pub ground: G,
    /// Absolute X of his body box's left edge.
    pub x: u16,
    /// His top, on the same ruler as the cartridge's Y.
    pub y: i16,
    /// His top on the frame before this one.
    pub prev_y: i16,
    /// His sideways byte in sixteenths of a pixel per frame. [`Clock::step`] owns the law
    /// that moves it and [`Sketch::step`] spends it; a caller that seeds it seeds a
    /// run-up.
    pub h_speed: i8,
    /// Sixteenths of a pixel carried but not yet spent. The release law is exact to
    /// three quarters of a pixel, which is less than one whole pixel, so an integer X
    /// cannot integrate it faithfully and this is the remainder.
    pub sub_x: u8,
    /// A side refused by the preceding terrain pass. `$B5CC` masks that direction
    /// before motion; `$DC8E` restores the mask before the next terrain pass.
    /// A refusal can skip its shove while still clearing the bit at `$DF81`.
    /// This represents one horizontal refusal; a seed with both bits clear needs
    /// a full mask, which this field does not yet carry.
    pub blocked: Option<Side>,
    /// Which sideways law this body asks. Default is [`SideLaw::Legacy`], so a caller that
    /// says nothing is stepped exactly as every published number was.
    pub side_law: SideLaw,
    /// Frames on which [`SideLaw::RomRow`]'s row refused what the legacy row allowed.
    ///
    /// A counter and not a flag because the claim being tested is a rate: the two rows agree
    /// everywhere a ring page answers, and the honest way to say that is a number that is
    /// zero, printed on a leg where somebody can read it.
    pub side_row_wall: u64,
    /// Frames on which the legacy row refused what [`SideLaw::RomRow`]'s row allows.
    pub side_row_free: u64,
    /// Pixels `$DF4B` took off X, west (an east probe refused him).
    pub side_push_west: u64,
    /// Pixels `$DF4B` gave him east (a west probe refused him).
    pub side_push_east: u64,
    /// Pushes taken on a frame that paid a pixel, and pushes taken on one that paid none.
    ///
    /// The second number is the one the legacy pass can never produce, because it is gated on
    /// `paid != 0`: it is the pixel that lands him at `face - $0E` and not one px east of it.
    pub side_push_paid: u64,
    pub side_push_idle: u64,
    /// `--water-cap`: hold a GROUNDED body in a water area to [`WATER_MAX_SPEED`].
    ///
    /// The key is the byte the cartridge compares and not a level name: the law fires only when
    /// [`Sketch::area_type`] is `Some(0)`, which is `$074E == 0` -- the same condition that makes
    /// `$0704` non-zero (facts "No body state for water": `$0704 := ($074E == 0)` at `$9153`). A
    /// level-name key is what SMB-580 refused to write, because 6-2 turned out to read `$074E = 1`
    /// and be dry by the cartridge's own test.
    ///
    /// **Grounded only, and that is a limit and not a shortcut.** The selector's TEST ORDER between
    /// the area row and the airborne row is not read anywhere in this crate -- the facts row lists
    /// index 1 as "walk (also slow airborne)" and index 2 as the area -- so whether a falling body
    /// in water is also capped is an open ROM question, and the measured class this law was written
    /// against is the grounded one. Water is jump row 5 while airborne, which is
    /// [`Sketch::water_air_row`], a separate flag for a separate byte.
    ///
    /// Default OFF; OFF is every published number, byte for byte: the clamp sits inside one `if`.
    pub water_cap: bool,
    /// Complete opt-in water input and movement state, seeded from native RAM.
    pub swimming: Option<smb_model::swim::State>,
    pub currents: Option<smb_model::current::State>,
    /// `$074E`, the area type, read by the driver at every frame it steps this body. `None` means
    /// the driver never supplied it -- a rollout, or any caller that has no machine -- and then the
    /// law CANNOT fire and says so in [`Sketch::water_cap_missing`] rather than guessing dry.
    pub area_type: Option<u8>,
    /// `--water-air-row`: let a take-off latch jump row 5, the water row.
    ///
    /// Facts "Water is jump row 5, and needs no new integrator": `$B4D7 lda $0704` / `beq` /
    /// `$B4dc ldy #$05`, and `$047d != 0` would add one more for row 6 -- which this does NOT
    /// implement, because `$047D` has never been sighted non-zero. Row 5 is
    /// [`AIR_ROWS`]`[5]` = force `$FE80` (-1.5 px/frame), hold `$0D`, release `$0A`, and the
    /// existing integrator needs no new arm (SMB-158 fit it to 359 of 359 frames).
    ///
    /// [`Regime::air_row`] returns 0..4, so no rollout of ours has ever stepped this arc; SMB-579
    /// measured what that costs -- the machine's first rising step of a flight is exactly -2 px on
    /// 105 of 105 flights in 2-2 and 7-2 while our copy takes -4 or -5, and its rise median is 26 px
    /// against the copy's 42-48.
    ///
    /// **CAUTION, and it is the reason this row was never guessed:** row 5 is the only one of seven
    /// where RELEASE gravity (`$0A`) is LIGHTER than HOLD (`$0D`). Letting go of A lengthens a water
    /// ascent instead of shortening it, which is the opposite of every land row and matches SMB-421's
    /// measurement that a held A rose LESS. So an ON leg is accepted on the whole arc -- impulse,
    /// apex, last rising frame -- and never on the impulse alone.
    ///
    /// Default OFF. A walk-off takes no latch at all (`$B4BB` is reached only from a press), so this
    /// flag cannot change a fall that never jumped.
    pub water_air_row: bool,
    /// `$0704`, the under-water byte, read by the driver on the same frames. `None` = never supplied,
    /// and then the row cannot be chosen: counted in [`Sketch::water_row_missing`].
    pub under_water: Option<u8>,
    /// Grounded water frames the sideways clock was asked about -- the denominator for the clamp.
    pub water_cap_windows: u64,
    /// Frames the water ceiling trimmed the register on, and the whole-pixel part it withheld from
    /// the byte, summed. A frame taken from 3 px to 1 px contributes 1 frame and 2 px/frame.
    pub water_cap_frames: u64,
    pub water_cap_px: i64,
    /// Frames a law was armed on with NO byte to read. Non-zero means the driver forgot to refresh
    /// the byte, which is a rig defect and not a finding about water.
    pub water_cap_missing: u64,
    /// Take-offs that latched row 5, and take-offs the row law was armed on with no `$0704` to read.
    pub water_row_takeoffs: u64,
    pub water_row_missing: u64,
    /// Whether an object answers `$DFC1`'s ahead test and turns at a face.
    ///
    /// Default OFF, and OFF means the body mover every published number was stepped by: it
    /// hands the rate it was given to [`smb_model::motion::side_plan`] and never asks whether
    /// the cartridge would have negated that rate first. Bohr's `turnrate00` scored the
    /// difference -- **15 of 15** machine motion-byte flips left the shadow travelling the old
    /// way, 14 of them paying no pixel on the flip frame itself -- and SMB-441 followed one of
    /// them from 13 px of disagreement at f200 to about 90 px by f277, the frame before the
    /// death, because a sign error compounds where an offset does not.
    ///
    /// ON asks the two cells `$DFC1` asks, through [`Ground::object_solid`], and applies
    /// `$DB36`-`$DB42` before [`Body::step_by_law`] -- the frame order at `$C8E0`, where
    /// `JSR $DFC1` runs three calls in front of `JSR $C905`. The object-vs-object turn at
    /// `$DA33` (ODD `$0009`, where the player's contact pass is EVEN) is NOT modelled, and
    /// neither is the flee-from-Mario arm at `$E0A5`; both are named in
    /// [`smb_model::motion::object_turns`].
    pub object_turn: bool,
    /// Frames the ahead test was asked about, and frames it turned a body on.
    ///
    /// A pair, because "the law fired" alone is not a result: the number that means something
    /// is turns-per-ask, and a law that turns on nothing and a law that turns on everything
    /// both look like a nonzero counter on their own.
    pub object_turns: u64,
    pub object_ahead_asks: u64,
    /// `--car-ridden overlap`: answer `$D631`'s "who is aboard" for a body's OWN car, from the
    /// overlap, the way [`Sketch::step_inner`] has always answered it for a floor.
    ///
    /// Default OFF, and OFF is every published number: the mover is handed `None`, which
    /// [`Body::step_by_law`] reads as the byte `$03A2+n` carries when nobody is aboard. That
    /// literal has been the answer since the call was written, which is why a `$29` in the object
    /// channel COPY is frozen by construction while the machine's car moves ONLY while ridden --
    /// the handler transcription in `smb_model::motion::step_drop` is faithful and its caller
    /// permanently said "nobody here" (SMB-584, CAR-RIDDEN-00).
    pub car_ridden: bool,
    /// Frames a body car was stepped with the flag on (the denominator), and the three answers
    /// the rider question gave.
    pub car_ridden_asks: u64,
    pub car_ridden_aboard: u64,
    pub car_ridden_free: u64,
    /// Counted abstentions, one counter per REASON: "the law could not ask" and "the law asked
    /// and it was nobody aboard" are different findings, and one shared counter would let a
    /// clause look inert for the wrong reason.
    pub car_ridden_no_law: u64,
    pub car_ridden_own_ruler: u64,
    pub car_ridden_sentinel: u64,
    /// Ridden frames on which the drop law paid no whole pixel.
    ///
    /// Printed because the frozen-frame trap is a claim about the accumulator and not about
    /// motion: `$D631` accrues `$7F`/256 into `$0417+n`, so several ridden frames in a row pay
    /// nothing and the car still moves afterwards. A clause that steps on "he is aboard" has to
    /// reproduce the quiet frames as well as the moving ones, and a reader cannot tell that from
    /// a clause that never fired unless the quiet count is printed.
    pub car_ridden_quiet: u64,
    /// Optional Legacy landing experiment: refuse residues 5..15 and stamp an
    /// accepted rest to the 16-pixel boundary, without the refusal's shove.
    /// RomRow always applies the painted-cell chooser, including its guarded
    /// shove, independently of this flag. Live floors keep their own heights.
    pub land_snap: bool,
    /// Landings the gate let through while it was on, so a footer can say the clause was asked
    /// and answered across the leg rather than silently carried through it.
    pub land_snap_frames: u64,
    /// Landings the gate refused: the descent went on past a rest the published world takes.
    pub land_refused: u64,
    /// `--body-y-law`: give a `$CA77` body the cartridge's own vertical life -- the feet cell that
    /// arms and clears `$001E+n`, the gravity entry `$BF63`, the integrator `$BFD7` and the
    /// residue-8 landing `$E14F`.
    ///
    /// Without it a body's Y is written exactly once, at the seed, and nothing ever writes it
    /// again: SMB-464 counted 34 series the machine moves while the shadow holds them frozen, and
    /// the cartridge moves a state-`$00` body of another family on 448 of 1 396 pairs. Some of the
    /// verdicts computed against those bodies -- including the harm the object channel ends on --
    /// are arithmetic about a body hanging in the air.
    ///
    /// **Family 1 only**: the seven ids of [`smb_model::motion::CA77_IDS`]. `$0D` and `$07` have
    /// their own handlers, they write Y themselves, `$07` spends `$0434,x` as a Y delta and `$0D`
    /// has no accumulator to write, and they print a not-implemented counter instead
    /// ([`Sketch::body_y_unimplemented`]). One law per family, or none.
    ///
    /// Default OFF, and OFF is every published number in this project, byte for byte: the law runs
    /// inside one `if`, and the three bytes it reads are seeded but never asked about.
    pub body_y_law: bool,
    /// Optional $0E hopping and $00/$06 walking, terrain, contact and slot memory.
    pub hopper_motion: bool,
    /// Opt-in Buzzy Beetle terrain, movement and state handling.
    pub buzzy_motion: bool,
    /// Opt-in red Koopa movement, including state-zero turns over unsupported feet.
    pub red_koopa_motion: bool,
    /// Observed $12 eggs and walkers; future Lakitu throws still require a new seed.
    pub spiny_motion: bool,
    /// Observed kind-$14 flight and defeated fall. Future births require a new seed.
    pub flying_fish_motion: bool,
    /// Observed $0A/$0B westward swimming and slot-dependent vertical bobbing.
    pub swimming_fish_motion: bool,
    /// Observed kind-$10 horizontal patrol and clock-driven vertical sway.
    pub flying_koopa_motion: bool,
    /// Observed kind-$08 frenzy bullets; cannon bullets use their separate handler.
    pub frenzy_bullets: bool,
    /// Observed kind-$15 flames; Some carries the secondary difficulty bit.
    /// Future flame births still require an observation.
    pub bowser_flames: Option<bool>,
    /// Observed primary and linked rear slots; clocks come from seed_projectiles.
    pub bowser: Option<smb_model::bowser::State>,
    pub firebars: Option<crate::firebars::Firebars>,
    /// Secondary difficulty for observed kind-$07 swimming; None disables it.
    pub blooper_tier: Option<u8>,
    /// $0791, used by the Spiny injury branch to bypass the facing turn.
    pub stomp_chain_timer: u8,
    pub enemy_pairs: Option<crate::enemy_pairs::EnemyPairs>,
    /// Kind-$0C launch cycles; requires seed_projectiles for the shared clock and RNG.
    pub lava_bubbles: bool,
    /// Kind-$0D motion and births; requires the shared clock from seed_projectiles.
    pub piranhas: bool,
    /// Optional compression, launch and background births; requires the object clock.
    pub springboards: Option<smb_model::spring::State>,
    /// Position fractions and contact memory survive slot reuse; $0E keeps force too.
    pub slot_phases: [SlotPhase; 6],
    /// `$CA77` body-frames the law was asked about. The denominator for every rate below.
    pub body_y_frames: u64,
    /// Frames the integrator ran -- the arm said gravity and `$BF63` was entered.
    pub body_y_gravity_frames: u64,
    /// The px those frames spent, down positive. Together with the frame count this says whether
    /// the law moved bodies a pixel or forty.
    pub body_y_pixels: i64,
    /// Frames `$E1A7 ORA #$01` ran: the feet cell answered nothing, so the body now asks gravity.
    pub body_y_armed: u64,
    /// Frames `$E19B AND #$88` ran and CHANGED the byte -- a body that stops asking gravity.
    pub body_y_grounded: u64,
    /// Frames `$E14F` wrote a Y it had to change: the residue-8 rest, appearing in a shadow here
    /// for the first time. A rest already at residue 8 counts as a feet-solid frame and not as a
    /// snap, because the store ran and wrote the byte it was given.
    pub body_y_snapped: u64,
    /// Feet answers, three of them, so "the law did nothing" can be told apart from "the law was
    /// never able to ask": solid, air, and a cell the map cannot answer for at all.
    pub body_y_feet_solid: u64,
    pub body_y_feet_air: u64,
    pub body_y_feet_unanswered: u64,
    /// Feet cells reading `$23`, which the ROM erases rather than stands on (`$E003`-`$E009`) and
    /// which therefore neither clears bit 0 nor snaps. Declined, counted, untouched.
    pub body_y_feet_23: u64,
    /// Frames the law refused because the Y it would write is not a byte: `Body::y` outside
    /// `0..=255`.
    ///
    /// This is the fold's own error, and page 0 is NOT it. `BodyRuler::Fold` is
    /// `slot.y - player_page * 256`, so the folded Y is the body's low byte exactly while his
    /// `$00B5` and the body's `$00B6+n` agree, and is `256 + low` when they do not -- or
    /// `i16::MAX`, the saturated cast that printed `32767` for 6-3's `$25` car (SMB-464, SMB-471).
    /// A body on page 1 with a folded Y of 184 is the ordinary 1-1 walker and is stepped; a body
    /// whose folded Y is 440 sits a page away from every cell the probes address. facts SMB-470
    /// row 2 puts that population at 13.51 % of live slot-frames.
    ///
    /// [`Sketch::object_ahead_turn`] refuses on `y_page != 0` instead, and that guard is
    /// TURN-PAGE-01's territory and not GO; this law does not copy it, for the reason just
    /// measured -- page 1 is the common page, so the byte test refuses the channel, not its
    /// outliers.
    pub body_y_offfield: u64,
    /// Family-1 frames whose `$00B6+n` is not zero. COUNTED, NOT REFUSED: the cartridge's own
    /// feet probe addresses the Y BYTE and asks no page (`$E1B7`; and facts SMB-470's `$DC41` row
    /// says the contact law's page arm has no specimen either), so this is not a refusal. Printed
    /// so a reader can count the frames the `!= 0` predicate WOULD have refused and compare that
    /// with [`Self::body_y_offfield`] and with facts' 13.51 % page disagreement.
    pub body_y_page_nonzero: u64,
    /// Frames the body's state byte declines the mover (`$03 $04 $06 $07` with bits 5-7 clear):
    /// the frozen-corpse arm `$CAC8`, whose timer `$0796+n` is printed but not modelled. A frozen
    /// byte gets no contact write and no gravity, because a frozen byte is the state the ROM says
    /// cannot be rewritten.
    pub body_y_frozen: u64,
    /// Family-1 frames whose id this wiring does not STEP at all, keyed by id.
    ///
    /// The hole the `unimplemented` counter cannot see: [`step_body`] computes
    /// `steps = slot == SLOT_NONE || is_modelled(kind)`, and [`Spawner::MODELLED`] is
    /// `[0x00, 0x06, 0x25, 0x28, 0x29]`. So of the seven `$CA77` ids the sketch places but never
    /// moves -- `$01 $02 $03 $04 $12` -- and `step_body_y` is never called for them. A footer that
    /// said only `0 asked, not implemented: none` would read as "this leg held no family-1 body",
    /// which is what a 6-1 leg printed with 15 live `$12` slot-frames on it. Counted only while
    /// the flag is on: OFF must not touch a map.
    pub body_y_not_stepped: BTreeMap<u8, u64>,
    /// Ids the flag was asked about and does NOT implement, keyed by id so a footer can name them
    /// rather than print a count that hides which family was left out.
    pub body_y_unimplemented: BTreeMap<u8, u64>,
    /// Which way this frame's travel was refused, or `None` if nothing refused it.
    ///
    /// The physics' own verdict, and not the affordance's: `Skill::look` reports a wall
    /// from the picture, which says a face is somewhere ahead.  This says a pixel was spent
    /// against one and taken back.
    pub wall: Option<Side>,
    /// Whole pixels moved vertically on the last frame, positive down.
    pub v_speed: i8,
    /// The same byte as it was on the previous frame.
    pub prev_v_speed: i8,
    /// $009F:$0433, the vertical force the frame spends, in 256ths of a pixel per frame,
    /// down positive.
    ///
    /// One number in two bytes, and kept as one number here on purpose. The mover reads the
    /// two halves apart (`$BFE4 lda $9f,X` for the pixels, `$BFDC adc $0433,X` for the
    /// residue) but adds gravity to the pair as a 16-bit quantity (`$BFF5-$C002`), so the
    /// carry from the fraction into the whole pixel is the 6502's own two's-complement wrap.
    /// An `i16` has that wrap already; a `(i8, u8)` pair has to remember it.
    ///
    /// [`Sketch::v_speed`] records displacement; contact reads this force's signed high
    /// byte after terrain has had a chance to clear it. A landing can move down while
    /// leaving zero force for the enemy pass.
    pub v_force: i16,
    /// $0416, the residue the position add collects, in 256ths of a pixel.
    ///
    /// Zeroed at take-off by `$B4A7`, which is the whole reason the first frame of a jump
    /// moves exactly the table word: 4 px from rows 0-2 and 5 px from rows 3-4, as SMB-148
    /// measured at bytes +1, +24 and +40.
    pub v_residue: u8,
    /// $0709, the gravity in force this frame.
    ///
    /// State, not a lookup: `$B36D` and `$B390` overwrite it with [`Sketch::release_gravity`]
    /// and nothing ever restores the hold byte. So a released A is a one-way swap, pressing
    /// again buys nothing, and a model that re-reads a gravity per frame gets the middle of
    /// every jump wrong rather than its top.
    pub hold_gravity: u8,
    /// $070A, the other half of the row take-off latched.
    pub release_gravity: u8,
    /// The pad's A as the frame before this one saw it -- `$000D`.
    ///
    /// The latch reads A twice and means two different frames by it: `$B37A lda $0a / and
    /// #$80 / and $0d` wants it down NOW and down LAST frame. SMB-144 showed that every
    /// frame-end dump finds the two bytes equal, so no dump could ever have shown the lag,
    /// and a model with one bit for both is exactly one frame late to let go.
    pub last_jump: bool,
    /// $0705, the speed that has not carried into [`Self::h_speed`] yet.
    ///
    /// This is the other accumulator, and the two are not interchangeable. [`Self::sub_v`]
    /// is under the SPEED and is stepped by the acceleration word, so at a ceiling it keeps
    /// walking while the byte sits still; [`Self::sub_x`] is under the POSITION and is
    /// stepped by the byte, so it pays out a pixel and wraps. Both are readable, at $0705
    /// and $0400, and a rollout that seeds one and guesses the other is one carry behind
    /// exactly where a ramp is climbing.
    pub sub_v: u8,
    /// Which branch of the sideways clock owned the last frame.  Diagnosis, not input: an
    /// instrument that says "the model and the cartridge parted at frame 88" is useless
    /// unless it can also say which rule was being asked.
    pub last_move: Move,
    /// The game's own memory beside the speed: the grace, the latched brake, the skid, and
    /// the one frame a clamp owes. None of it is in the profile, and all of it is now
    /// derived from the bytes that are. Distinct from [`Sketch::clock`], which counts frames.
    pub sideways: Clock,
    /// Whether the game would say his feet are on something.
    pub grounded: bool,
    /// What answered the last time he came down, and `Unknown` when nothing did.
    ///
    /// `Solid` means a cell or a floor caught him; `Air` means something was asked and said
    /// there was nothing there; `Unknown` means the picture refused to answer - a cell nobody
    /// has drawn, a floor whose box row is not in the table - and he fell because he was never
    /// told, not because he was told no. [`Sketch::land_or_fall`] is the only writer.
    ///
    /// It exists because collapsing that third case into `Air` is the error this project has
    /// paid most for, and a rollout that falls through an unmodelled cell and a rollout that
    /// falls through real air have to be tellable apart by something other than a reader's
    /// memory.
    pub last_support: Support,
    /// What the ground test asked on the frame it ran, for `--per-frame-support` only.
    ///
    /// A record and never an input: no law, test, rank or route reads it, and it is cleared at
    /// the top of every [`Sketch::step`] so a frame that never reached the ground test cannot
    /// print the previous frame's ask. `None` is that frame, and `cadence` prints it as
    /// `untested` -- that names the sweep that did not run, and is NOT a claim that the
    /// mirror knows nothing of the ground: the standing ask is a different test.
    ///
    /// It lives here and not in the driver because the alternative is a second implementation
    /// of the same sweep outside it, which is how a print ends up naming an ask the fall law
    /// never made.
    pub support_probe: Option<SupportProbe>,
    /// Whether the game would take his input.
    pub in_control: bool,
    /// Frames of the sketch.
    pub clock: u64,
    /// `$0009` for the frame the next [`Sketch::step`] computes, or `None` while the
    /// phase was never seeded.
    ///
    /// One law of the cartridge cannot be expressed without this byte. The
    /// object-contact routine is entered only at `$D853` (nothing in PRG targets
    /// `$D84D`-`$D852`, SMB-181), and its first three instructions are `LDA $09 /
    /// LSR A / BCS $d84c`, where `$d84c` is an `RTS`. On an ODD counter the routine
    /// returns before it reaches `$E325`, so no stomp, no harm and no `sta $001E,x`
    /// with `$04` can land on an odd frame. SMB-183 counted every recorded stomp the
    /// corpus holds: nine of them, and every one sits on an even `$0009`.
    ///
    /// The convention is the one [`Car::seed`] already keeps, offset and all: the
    /// field names the frame being *computed*, not the frame a dump was read at, and
    /// the caller adds the `+1` once. SMB-143 swept the offset 0..7 against 173 306
    /// lift steps and found the handler that produces frame `t+1` tests the `$0009`
    /// printed at `t+1`, which is why the gate reads the byte for the frame in
    /// progress and not the frame before it.
    ///
    /// Only the VERDICT is gated. Bodies and cars keep moving on an odd frame: the
    /// movers are dispatched from the behaviour table and never pass `$D853`, and the
    /// two callers that put a rider on a car (`$DB6E`, `$DB9C`) sit outside it too
    /// (SMB-181). A model that gated the walk as well would drop a rider every other
    /// frame.
    pub frame_counter: Option<u8>,
    /// Optional miscellaneous-object channel. Seed through `seed_projectiles`
    /// so search and replay carry the same cached boxes and timer phase.
    pub projectiles: Option<crate::projectiles::Projectiles>,
    pub cannons: Option<crate::cannons::Cannons>,
    /// Shared gameplay timer clock for head contact and projectile protection.
    pub protection: Option<smb_model::projectile::Protection>,
    pub head_contact: Option<crate::head_contact::HeadContact>,
    /// Frames A has been held during this flight, zero on the ground.
    pub hold_frames: u64,
    /// Frames off the ground.
    pub air_frames: u64,
    /// The jump he is in, if airborne.
    ///
    /// The model's own envelope: it carries the [`Flight`]'s regime, and it is written on the
    /// envelope's own schedule -- armed at a take-off, refreshed every held frame, dropped at a
    /// walk-off and at a landing. RESEED-01 gate 1 mirrors the byte it used to be asked for.
    pub flight: Option<Flight>,
    /// `$001D` (`smb_model::profile::FLOAT_STATE`), the vertical-state byte, mirrored.
    ///
    /// Three values matter and the cartridge has a fourth: [`FLOAT_GROUNDED`] `0` on the floor,
    /// [`FLOAT_JUMPED`] `1` for a body that pressed A, [`FLOAT_WALKED_OFF`] `2` for a body whose
    /// floor went away with no press, and `3` for a body on a pole, which this model has no
    /// representation for. `$B351` dispatches its whole vertical routine on this byte, so it --
    /// not an envelope -- is what decides whether the arm is `$B376`'s latch or `$B36D`'s
    /// unconditional swap.
    ///
    /// It is a field and not a derivation because the two are not the same fact: `flight` is what
    /// the model is carrying, `$001D` is what the game thinks the body is. A hand-over from the
    /// machine can copy the byte and cannot copy the envelope, and gate 1 here only moves the two
    /// physics reads onto the mirror -- the `float_state != FLOAT_JUMPED` test that chooses which
    /// arm spends gravity, and the latch test `float_state == FLOAT_JUMPED && hold_gravity !=
    /// release_gravity` -- while every write still sets both, which is why it is byte-identical by
    /// construction.
    ///
    /// Named and not numbered. This comment carried two absolute line numbers, and they were
    /// already wrong before this edit landed: at SMB-497 they pointed at `in_control: true,` and
    /// at a doc-comment line, neither of which reads the byte. A pointer that moves every time a
    /// struct grows a field cannot be checked by the reader it is for, and this lane has spent two
    /// entries on citations that read as correct while naming the wrong thing.
    pub float_state: u8,
    /// The Y he left the ground from, so a landing can be decided against something.
    pub take_off_y: i16,
    /// The lifts and bodies that are floors.
    pub floors: Vec<Floor>,
    /// Use the two byte-wrapped surfaces and post-player contact for $2B/$2C.
    pub small_platforms: bool,
    /// Underside contacts for observed independent $25-$2A platforms.
    pub platform_undersides: bool,
    /// Full contact and post-movement carrying for independent $25-$2A platforms.
    pub platform_contact: bool,
    /// Recognize small-player horizontal pipe mouths in the ordered terrain pass.
    pub side_pipes: bool,
    /// Optional native checkpoint automaton; seeded only by the maze experiment.
    pub maze: Option<smb_model::maze::State>,
    /// Terminal handoff to the native area-transition runner, not a simulated load.
    pub entered_side_pipe: bool,
    /// Model the downward entry guard at $DEE8 as an end of ordinary movement.
    pub vertical_pipes: bool,
    pub entered_vertical_pipe: bool,
    /// The animals.
    pub bodies: Vec<Body>,
    /// What has gone unexplained so far.
    pub blinds: Vec<Blind>,
    /// The object engine, once [`Sketch::load_area`] has named an area: the loader's cursor,
    /// page and latch, the mode byte one frame behind, the six-slot row and the camera.
    ///
    /// `None` means this sketch was posed from a recording or written by a test rather than
    /// rolled out over a level, and it then arms nothing and releases nothing.
    pub objects: Option<Spawner>,
    /// Whether the body loop records a [`ContactAsk`] for every body it passes. Set only by
    /// [`Sketch::trace_contact`], which only an artefact printer calls.
    contact_trace: bool,
    /// The asks of the frame that just ran, in loop order. Fixed-size on purpose: `step` is the
    /// hottest function in a rollout and a `Vec` here would be paid for by every search node.
    contact_asks: [ContactAsk; Spawner::SLOTS],
    /// How many of `contact_asks` this frame wrote.
    contact_asks_n: usize,
    /// Asks the frame made that did not fit the array. The printer prints this as a defect; it
    /// has never been nonzero, since there are [`Spawner::SLOTS`] slots and no more bodies.
    contact_asks_dropped: usize,
}

impl<G: Ground> Sketch<G> {
    /// A world with him standing on nothing in particular.
    pub fn new(ground: G) -> Self {
        Sketch {
            player_box_row: 1,
            down_input: false,
            screen_edge_clamp: false,
            lakitu: None,
            ground,
            x: 0,
            y: 0,
            prev_y: 0,
            h_speed: 0,
            sub_x: 0,
            side_law: SideLaw::Legacy,
            side_row_wall: 0,
            side_row_free: 0,
            side_push_west: 0,
            side_push_east: 0,
            side_push_paid: 0,
            side_push_idle: 0,
            water_cap: false,
            swimming: None,
            currents: None,
            area_type: None,
            water_air_row: false,
            under_water: None,
            water_cap_windows: 0,
            water_cap_frames: 0,
            water_cap_px: 0,
            water_cap_missing: 0,
            water_row_takeoffs: 0,
            water_row_missing: 0,
            object_turn: false,
            object_turns: 0,
            object_ahead_asks: 0,
            car_ridden: false,
            car_ridden_asks: 0,
            car_ridden_aboard: 0,
            car_ridden_free: 0,
            car_ridden_no_law: 0,
            car_ridden_own_ruler: 0,
            car_ridden_sentinel: 0,
            car_ridden_quiet: 0,
            land_snap: false,
            land_snap_frames: 0,
            land_refused: 0,
            body_y_law: false,
            hopper_motion: false,
            buzzy_motion: false,
            red_koopa_motion: false,
            spiny_motion: false,
            flying_fish_motion: false,
            swimming_fish_motion: false,
            flying_koopa_motion: false,
            frenzy_bullets: false,
            bowser_flames: None,
            bowser: None,
            firebars: None,
            blooper_tier: None,
            stomp_chain_timer: 0,
            enemy_pairs: None,
            lava_bubbles: false,
            piranhas: false,
            springboards: None,
            slot_phases: [SlotPhase::default(); 6],
            body_y_frames: 0,
            body_y_gravity_frames: 0,
            body_y_pixels: 0,
            body_y_armed: 0,
            body_y_grounded: 0,
            body_y_snapped: 0,
            body_y_feet_solid: 0,
            body_y_feet_air: 0,
            body_y_feet_unanswered: 0,
            body_y_feet_23: 0,
            body_y_offfield: 0,
            body_y_page_nonzero: 0,
            body_y_frozen: 0,
            body_y_not_stepped: BTreeMap::new(),
            body_y_unimplemented: BTreeMap::new(),
            blocked: None,
            wall: None,
            v_speed: 0,
            prev_v_speed: 0,
            v_force: 0,
            v_residue: 0,
            // The release byte is `$070A`: `$9136 LDA #$28` / `$9138 STA $070A` at level
            // start, and take-off at `$B4ED`, and nothing else. A body that has never
            // jumped this life has only met the first, so its gravity is `$28` and not
            // zero. Seeding zero made it weightless: the mover answered 0,0,0,0 for as long
            // as he fell, and a walk-off hovered
            // (RESIDUE-01 B.3, specimen a). `latch_force` overwrites both bytes from
            // [`AIR_ROWS`] at every take-off, and the latch in
            // [`Sketch::spend_vertical_force`] is a no-op while the two are equal, so this
            // seed reaches only the bodies that never pressed A.
            hold_gravity: 0x28,
            release_gravity: 0x28,
            last_jump: false,
            sub_v: 0,
            sideways: Clock::new(),
            last_move: Move::Stopped,
            grounded: true,
            last_support: Support::Unknown,
            support_probe: None,
            in_control: true,
            clock: 0,
            frame_counter: None,
            projectiles: None,
            cannons: None,
            protection: None,
            head_contact: None,
            hold_frames: 0,
            air_frames: 0,
            flight: None,
            float_state: FLOAT_GROUNDED,
            take_off_y: 0,
            floors: Vec::new(),
            small_platforms: false,
            platform_undersides: false,
            platform_contact: false,
            side_pipes: false,
            maze: None,
            entered_side_pipe: false,
            vertical_pipes: false,
            entered_vertical_pipe: false,
            bodies: Vec::new(),
            contact_trace: false,
            contact_asks: [ContactAsk::UNWRITTEN; Spawner::SLOTS],
            contact_asks_n: 0,
            contact_asks_dropped: 0,
            blinds: vec![
                Blind::HeadBonk,
                Blind::CorpseSupport,
                Blind::UnnamedKind,
                Blind::SubPixelRemainder,
                Blind::FallArm,
            ],
            objects: None,
        }
    }

    /// What this sketch will not answer.
    pub fn blinds(&self) -> &[Blind] {
        &self.blinds
    }

    /// The pixel his feet are on.
    pub fn feet_y(&self) -> i16 {
        self.y + PLAYER_FEET_OFFSET_PIXELS
    }

    /// The feet row the affordances are read on.
    pub fn row(&self) -> i16 {
        feet_row_at(self.y)
    }

    /// The grid row this body's sideways law asks.
    ///
    /// [`SideLaw::Legacy`] is `row() - 1`. [`SideLaw::RomRow`] is the sampler's own formula read
    /// back into grid rows: `(((y + $18) & $F0) >> 4) - 2` names a ring row, and ring row `r`
    /// is answered by grid rows `2r + 3` and `2r + 4`, so the lower half of every band gives
    /// `row() - 1` and the upper half gives `row()`. Which half is decided by `y & 15` against
    /// 8, and nothing else -- not by `x & 15`, which gates `$DE2E` on a different arm entirely.
    pub fn side_row(&self) -> i16 {
        side_grid_row(self.y, self.side_law)
    }

    /// Whether his feet are on the 16 px band that every landing is forced onto.
    ///
    /// `$DD47` is `lda #$f0 / and $ce / sta $ce`, so a landing masks his Y byte, and
    /// `feet_y mod 16 == 0` held on 40 124 of 40 124 ring-standing frames (SMB-140). That is
    /// why a carrying row in a real level is always ODD. This model rests a body on
    /// [`rest_feet_at_row`] = `8r + 8`, which sits on the band exactly when `r` is odd — so
    /// the answer is false only for a body the model set down on an EVEN row, and SMB-236
    /// showed a search climbing a wall by doing exactly that. A rider is the one legitimate
    /// exception, because `$DC21` sets a rider down unmasked: ask [`Sketch::riding`] with it.
    pub fn on_landing_band(&self) -> bool {
        i32::from(self.y + PLAYER_FEET_OFFSET_PIXELS).rem_euclid(16) == 0
    }

    /// Whether a live surface, and not a painted cell, is what holds him up.
    ///
    /// The landing mask the cartridge applies before it lets a cell carry him is skipped for
    /// a rider, so a body whose feet a [`Floor`] holds may be off the band legitimately
    /// (SMB-140 named this exception from `$DC21`). Answers from the surface's own carry law,
    /// which is the box test SMB-139 read out of the ROM, and not from a height match.
    pub fn riding(&self) -> bool {
        let feet = self.y + PLAYER_FEET_OFFSET_PIXELS;
        self.on_object_platform()
            || self.springboards.is_some()
                && self.grounded
                && (self.spring_active() || byte_of(self.v_force) < 0)
            || self
                .floors
                .iter()
                .any(|floor| floor.holds(self.x, feet) == Some(true))
    }

    /// What the STANDING question answers for the cell under him right now.
    ///
    /// `support_under` at his own X and his own feet, with nothing held back: the caller is
    /// asking what would hold him if he stayed exactly where he is. It exists for one caller —
    /// a search that wants to assert it has ARRIVED, which is the claim in this module that
    /// least deserves to rest on `Unknown`. The asymmetry it is aimed at is real and is kept:
    /// `support_under` lets a standing body rest on a cell nobody drew, because the picture is
    /// known incomplete and an unfinished map should not drop him through its own edge, while
    /// `land_or_fall` will not land a FALLING body there. Both halves are correct for their own
    /// question; only a search's *win* is entitled to ask the strict one, and only when its
    /// driver asks for it (`plan::FallLaw::Map`). Read-only, so asking changes no answer.
    pub fn stands_on(&self) -> Support {
        if self.on_object_platform() {
            Support::Solid
        } else {
            self.support_under(self.x, self.feet_y())
        }
    }

    /// Whether his feet have reached the row this model calls outside the field.
    ///
    /// `BELOW_THE_FIELD_ROW` is row 28 — two rows clear of the line that separates the 831
    /// descents that got their feet back on the ground from the 14 that ended in a death state,
    /// which is how `frame.rs` earns it — and it is the same row `land_or_fall` writes
    /// `in_control = false` on. Asked of the feet and not of `in_control` on purpose: that flag
    /// is also written by a `Contact::Harm`, so a caller that read it as depth would call a
    /// goomba a fall. And it is no more a claim that the game killed him than `land_or_fall`'s
    /// use of it is: FALL-LAW-00 read all sixteen compares against the player's Y byte `$00CE`
    /// in the 32 KiB PRG and not one writes a death state, so this is a boundary past which
    /// this model stops being a picture of the level, and nothing more.
    pub fn feet_below_the_field(&self) -> bool {
        carry_row(self.feet_y()) >= BELOW_THE_FIELD_ROW
    }

    /// The jump that starts on this frame, if he is on the ground to start it.
    pub fn plan(&self, hold_frames: u64) -> Flight {
        Flight::measure(self.jump_regime(), hold_frames)
    }

    fn jump_regime(&self) -> Regime {
        let speed = if self.side_law == SideLaw::RomRow {
            self.sideways
                .magnitude
                .unwrap_or(self.h_speed.unsigned_abs())
        } else {
            self.h_speed.unsigned_abs()
        };
        Regime::from_magnitude(speed)
    }

    /// One frame of the world.
    ///
    /// Returns what touched him, so a caller searching over this does not have to diff two
    /// frames to find out whether it cost a life.
    ///
    /// Every floor leaves here with `dx`/`dy` naming the step it takes on the frame that
    /// starts where it now stands, because that is what "how does this surface move" means to
    /// anything reading the picture between frames - a skill, a planner, a search node
    /// deciding a jump. Refresh the forecast after the player and object passes finish.
    pub fn step(&mut self, press: Press) -> Contact {
        // Invalidate the support record BEFORE the frame runs, so `None` after this call means
        // one thing only: this frame never reached the ground test. A net climb takes the
        // `self.y = next` branch below without asking, and a stale record left from the last
        // falling frame would print as this frame's ask -- which is precisely the reading this
        // column exists to make impossible, since "the ground was asked and said air" and "the
        // ground was never asked" are the two halves of SMB-495's CLIMBING class.
        self.support_probe = None;
        // The same argument as the support record one line above: a stale ask would print as
        // this frame's ask, and "the law was asked and said nothing" and "no body was near" are
        // the two readings a reader must not be able to confuse.
        if self.contact_trace {
            self.contact_asks_n = 0;
        }
        let contact = self.step_inner(press);
        self.refresh_floor_steps();
        contact
    }

    /// Let each small-platform body own both surfaces and its single movement state.
    /// Requires seeded bodies; the cadence driver rejects a missing body channel.
    pub fn enable_small_platforms(&mut self) {
        self.small_platforms = true;
        self.floors
            .retain(|floor| !matches!(floor.source, FloorSource::Lift(0x2b | 0x2c)));
    }

    /// Each observed platform body owns its contact, movement and rider placement.
    pub fn enable_platform_contact(&mut self) {
        self.platform_contact = true;
        self.floors
            .retain(|floor| !matches!(floor.source, FloorSource::Lift(0x25..=0x2a)));
    }

    pub fn seed_bowser_flames(&mut self, peek: &impl Fn(u16) -> u8) {
        self.bowser_flames = Some(peek(0x06cc) != 0);
    }

    fn flame_motion(&self, body: &Body) -> bool {
        self.bowser_flames.is_some()
            && body.kind == Some(0x15)
            && (body.slot == Body::SLOT_NONE
                || self
                    .slot_phases
                    .get(usize::from(body.slot))
                    .is_some_and(|p| p.active & 0x80 == 0))
    }

    fn on_object_platform(&self) -> bool {
        (self.small_platforms || self.platform_contact)
            && self.grounded
            && self.bodies.iter().any(|body| {
                (self.small_platforms && matches!(body.kind, Some(0x2b | 0x2c))
                    || self.platform_contact && matches!(body.kind, Some(0x25..=0x2a)))
                    && body.y_page == 1
                    && body.box_row.is_some_and(|row| {
                        [0u8, 128].into_iter().any(|offset| {
                            if offset != 0 && !matches!(body.kind, Some(0x2b | 0x2c)) {
                                return false;
                            }
                            let surface = (body.y as u8).wrapping_add(offset);
                            object_box_row(row).is_some_and(|bounds| {
                                let feet = self.y + PLAYER_FEET_OFFSET_PIXELS;
                                feet == i16::from(surface)
                                    && bounds
                                        .placed(i32::from(body.x), i32::from(surface))
                                        .overlaps(&player_box(i32::from(self.x), i32::from(feet)))
                            })
                        })
                    })
            })
    }

    /// $C965 builds this platform's box before contact and movement. Paired
    /// $24 platforms require their partner's cached box and remain unchanged.
    fn platform_underside(&mut self, which: usize, box_x: u16, box_y: i16, harmed: bool) {
        use smb_model::projectile::ScreenBox;
        let body = self.bodies[which];
        if harmed
            || self.protection.is_some_and(|p| p.freeze != 0)
            || body.float & 0x80 != 0
            || !(0..208).contains(&self.y)
        {
            return;
        }
        let camera = self
            .objects
            .as_ref()
            .map_or(self.x.saturating_sub(112), |o| o.camera_left);
        // $E273 suppresses the box when the horizontal offscreen mask is
        // $FE/$FF: left by at least 48 pixels, or beyond the right screen edge.
        if !(-47..=255).contains(&(body.x.wrapping_sub(camera) as i16)) {
            return;
        }
        let (Some(player), Some(mut platform)) = (
            ScreenBox::at(
                self.player_box_row,
                box_x.wrapping_sub(camera) as u8,
                box_y as u8,
            ),
            body.box_row.and_then(|row| {
                ScreenBox::at(row, body.x.wrapping_sub(camera) as u8, body.y as u8)
            }),
        ) else {
            return;
        };
        platform.clip(body.x, camera);
        if player.rising_into_underside(platform, byte_of(self.v_force) as u8) {
            // The native store changes $009F only; $0433 and $0416 survive.
            self.v_force = 0x100 | (self.v_force & 0xff);
        }
    }

    /// `$C965`: contact against old boxes, then move and carry this frame's rider.
    fn step_independent_platform(&mut self, which: usize, box_x: u16, box_y: i16, harmed: bool) {
        use smb_model::projectile::{PlatformSide, ScreenBox};
        if harmed || self.protection.is_some_and(|p| p.freeze != 0) {
            return;
        }
        let mut body = self.bodies[which];
        let Some(mut car) = body.car else {
            return;
        };
        let camera = self
            .objects
            .as_ref()
            .map_or(self.x.saturating_sub(112), |o| o.camera_left);
        let mut riding = false;
        if body.float & 0x80 == 0
            && (0..208).contains(&self.y)
            && (-47..=255).contains(&(body.x.wrapping_sub(camera) as i16))
            && let (Some(player), Some(mut platform)) = (
                ScreenBox::at(
                    self.player_box_row,
                    box_x.wrapping_sub(camera) as u8,
                    box_y as u8,
                ),
                body.box_row.and_then(|row| {
                    ScreenBox::at(row, body.x.wrapping_sub(camera) as u8, body.y as u8)
                }),
            )
        {
            platform.clip(body.x, camera);
            if let Some(contact) = player.platform_contact(platform, byte_of(self.v_force) as u8) {
                self.v_force = (i16::from(contact.velocity as i8) << 8) | (self.v_force & 0xff);
                riding = contact.riding;
                if riding {
                    self.grounded = true;
                    self.float_state = FLOAT_GROUNDED;
                }
                if let Some(side) = contact.side {
                    let side = match side {
                        PlatformSide::Left => Side::Left,
                        PlatformSide::Right => Side::Right,
                    };
                    self.x = self.impede(self.x, side);
                }
            }
        }
        // The car's stored page can be folded to field coordinates. Preserve the
        // native page offset while applying any page change made by its mover.
        let old_page = car.y_page;
        let moved = car.step(riding);
        body.x = moved.x;
        body.y = match body.ruler {
            BodyRuler::Fold => i16::try_from(moved.y).unwrap_or(i16::MAX),
            BodyRuler::Own => i16::from(moved.y as u8),
        };
        body.y_page = body.y_page.wrapping_add(car.y_page.wrapping_sub(old_page));
        body.dx = moved.dx;
        body.motion = car.motion;
        body.remainder = car.x_remainder;
        body.velocity_hi = car.velocity_hi;
        body.velocity_lo = car.velocity_lo;
        body.y_remainder = car.y_remainder;
        body.car = Some(car);
        if riding {
            if matches!(body.kind, Some(0x28 | 0x2a)) {
                self.x = self.x.wrapping_add_signed(moved.dx);
            }
            if body.y_page == 1 {
                self.y = i16::from(body.y as u8) - 32;
                self.v_force = 0;
                self.v_speed = (self.y - self.prev_y).clamp(-128, 127) as i8;
                self.last_support = Support::Solid;
                self.in_control = true;
            }
        }
        self.bodies[which] = body;
    }

    /// $DB7B-$DC40: test the cached player box against the old platform boxes,
    /// move the one owning car, then place a rider on the selected new surface.
    fn step_small_platform(&mut self, which: usize, box_x: u16, box_y: i16, harmed: bool) {
        use smb_model::projectile::ScreenBox;
        let mut body = self.bodies[which];
        // The legacy body importer attaches cars only through kind $2A.
        // Seed these two observed kinds from the same retained motion bytes.
        if body.car.is_none() {
            body.car = Car::seed(
                smb_model::motion::MotionBytes {
                    kind: body.kind.unwrap(),
                    x: body.x,
                    y: body.y as u16,
                    motion: body.motion,
                    velocity_hi: body.velocity_hi,
                    velocity_lo: body.velocity_lo,
                    y_remainder: body.y_remainder,
                    x_remainder: body.remainder,
                },
                self.frame_counter
                    .unwrap_or(self.clock as u8)
                    .wrapping_sub(1),
            );
        }
        if harmed || self.protection.is_some_and(|p| p.freeze != 0) {
            return;
        }
        let camera = self
            .objects
            .as_ref()
            .map_or(self.x.saturating_sub(112), |o| o.camera_left);
        let mut selected = None;
        if (0..208).contains(&self.y)
            && let (Some(player), Some(mut platform)) = (
                ScreenBox::at(
                    self.player_box_row,
                    box_x.wrapping_sub(camera) as u8,
                    box_y as u8,
                ),
                body.box_row.and_then(|row| {
                    ScreenBox::at(row, body.x.wrapping_sub(camera) as u8, body.y as u8)
                }),
            )
        {
            platform.clip(body.x, camera);
            let offscreen = crate::projectiles::actor(&body).offscreen(camera);
            let mask = if body.x.wrapping_sub(camera) as i16 <= 0 {
                4
            } else {
                8
            };
            if offscreen & (mask | 2) == 0 {
                for offset in [0u8, 128] {
                    if platform.top >= 32 && player.overlaps(platform) {
                        if player.rising_into_underside(platform, byte_of(self.v_force) as u8) {
                            self.v_force = 0x100 | (self.v_force & 0xff);
                        }
                        if player.bottom.wrapping_sub(platform.top) < 6
                            && byte_of(self.v_force) >= 0
                        {
                            selected = Some(offset);
                            self.grounded = true;
                            self.float_state = FLOAT_GROUNDED;
                        } else {
                            let side = if player.right.wrapping_sub(platform.left) < 8 {
                                Some(Side::Right)
                            } else if platform.right.wrapping_sub(player.left).wrapping_sub(1) < 9 {
                                Some(Side::Left)
                            } else {
                                None
                            };
                            if let Some(side) = side {
                                self.x = self.impede(self.x, side);
                            }
                        }
                        // The native handler returns on its first overlapping box,
                        // including a side or underside contact that did not mount it.
                        break;
                    }
                    platform.top = platform.top.wrapping_add(128);
                    platform.bottom = platform.bottom.wrapping_add(128);
                }
            }
        }
        let page = body.y_page;
        body.step_by_law(None);
        // These lifts change only the low Y byte. The folded car's page is not
        // the native page used by PositionPlayerOnVPlat's visibility guard.
        body.y_page = page;
        if let Some(car) = body.car {
            body.velocity_hi = car.velocity_hi;
            body.velocity_lo = car.velocity_lo;
            body.y_remainder = car.y_remainder;
        }
        if let Some(offset) = selected
            && body.y_page == 1
        {
            self.y = i16::from((body.y as u8).wrapping_add(offset)) - 32;
            self.take_off_y = self.y;
            self.v_force = 0;
            self.v_speed = (self.y - self.prev_y).clamp(-128, 127) as i8;
            self.last_support = Support::Solid;
            // The terrain pass can mark the bottom row as a fall before this
            // later object handler catches Mario above its $D0 cutoff.
            self.in_control = true;
        }
        self.bodies[which] = body;
    }

    /// Arm or disarm the [`ContactAsk`] record. Off is the default and the only state any
    /// rollout, plan or search ever runs in, so `step` pays one predictable bool test per body
    /// and nothing else; `replay --contact-ask` turns it on for one leg.
    pub fn trace_contact(&mut self, on: bool) {
        self.contact_trace = on;
        if !on {
            self.contact_asks_n = 0;
        }
    }

    /// The asks of the frame that last ran [`Sketch::step`], in loop order. Empty unless
    /// [`Sketch::trace_contact`] is on.
    pub fn contact_asks(&self) -> &[ContactAsk] {
        &self.contact_asks[..self.contact_asks_n]
    }

    /// Asks that did not fit the fixed record. Nonzero means the printer is missing rows, so it
    /// prints rather than being assumed away.
    pub fn contact_asks_dropped(&self) -> usize {
        self.contact_asks_dropped
    }

    /// Write one body's ask into the frame's record. Reached only while tracing, and only with
    /// the numbers the caller had in hand at the moment the law was or was not asked -- which is
    /// the whole reason the record exists.
    fn record_contact(&mut self, body: &Body, skip: Option<AskSkip>, gap: i16, verdict: Contact) {
        let ask = ContactAsk {
            slot: body.slot,
            kind: body.kind,
            skip,
            player_x: self.x,
            player_y: self.y,
            player_box_row: self.player_box_row,
            body_box_row: body.box_row.unwrap_or(9),
            gap,
            depth: contact_depth(self.y, body.y),
            prev_v: self.prev_v_speed,
            force: byte_of(self.v_force),
            verdict,
        };
        if self.contact_asks_n < self.contact_asks.len() {
            self.contact_asks[self.contact_asks_n] = ask;
            self.contact_asks_n += 1;
        } else {
            self.contact_asks_dropped += 1;
        }
    }

    /// What every law-backed floor will do on the frame that starts where it now stands.
    ///
    /// Peeked on a clone: the answer is a forecast for the next frame and must not spend the
    /// car's state, which the next frame spends for real. The rider question is the same
    /// overlap the frame itself used, evaluated at where the frame left him standing - the
    /// last word the simulator has before it has to act.
    fn refresh_floor_steps(&mut self) {
        // Read his own three numbers out first: the loop needs `&mut self.floors`, and he is
        // not moving during a forecast.
        let (grounded, x, feet_y) = (self.grounded, self.x, self.feet_y());
        for floor in &mut self.floors {
            let Some(car) = floor.car else {
                continue;
            };
            let rides_next = grounded && floor.holds(x, feet_y) == Some(true);
            let mut probe = car;
            let next = probe.step(rides_next);
            floor.dx = next.dx;
            floor.dy = next.dy;
        }
    }

    /// The frame itself. `dx`/`dy` are the step in progress here, and the caller in
    /// [`Sketch::step`] is what leaves them pointing one frame ahead.
    fn step_inner(&mut self, press: Press) -> Contact {
        if self.entered_side_pipe
            || self.entered_vertical_pipe
            || self.maze.is_some_and(|m| m.rewound)
        {
            return Contact::Nothing;
        }
        let mut press = press;
        if !self.down_input {
            press.down = false;
        }
        if self.currents.is_some_and(|s| s.water) && !(0..0xd0).contains(&self.y) {
            // $B0EF-$B101 clears the entire pad outside the water playfield.
            // A swimmer pulled below it cannot stroke back out of the fall.
            press = Press::default();
        }
        let raw = press;
        let platform_rider = self.on_object_platform();
        if self.down_input {
            // $B119 filters grounded Down+horizontal before movement. The
            // pivot gate still reads the original pad, passed separately below.
            if self.float_state == 0 && press.down && press.direction != 0 {
                press.down = false;
                press.direction = 0;
            }
            if let Some(head) = &mut self.head_contact {
                let form = &mut head.blocks.form;
                if form.small != 0 {
                    form.ducking = false;
                } else if self.float_state == 0 {
                    form.ducking = press.down;
                }
                self.player_box_row = if form.small != 0 {
                    1
                } else if form.ducking {
                    2
                } else {
                    0
                };
            }
        }
        self.clock += 1;
        self.tick_object_clocks();
        // Contact uses the current frame's parity. An unseeded phase decides every frame.
        let decides_contact = self.frame_counter.is_none_or(|c| c & 1 == 0);
        self.frame_counter = self.frame_counter.map(|c| c.wrapping_add(1));
        self.prev_y = self.y;
        self.prev_v_speed = self.v_speed;
        // Retain the preceding pad for the jump edge and gravity latch.
        let a_prev = self.last_jump;
        self.last_jump = press.jump;
        if let Some(swimming) = &mut self.swimming {
            swimming.tick();
        }
        self.prepare_swim_stroke(press, a_prev);
        if self.side_law == SideLaw::RomRow && self.sideways.magnitude.is_none() {
            self.sideways.magnitude = Some(self.h_speed.unsigned_abs());
            if self.h_speed != 0 {
                self.sideways.facing = self.h_speed.signum();
                self.sideways.input_direction = self.h_speed.signum();
            }
        }

        // One frame of the object engine for every surface that has a law - and the step
        // that engine takes IS the step that carries him, which is the promise a difference
        // between two frames could not make.
        for which in 0..self.floors.len() {
            let floor = self.floors[which];
            // The overlap decides who is aboard, asked at where both things *were*: the order
            // SMB-137 measured, for a reason that survived the law changing under it. What
            // holds him now is two boxes sharing a pixel, and a surface advanced before the
            // test is a surface that stopped sharing his on the frame its own step was the
            // one that parted them. Nothing advanced a floor at all before SMB-137, which is
            // how a ride slid him off the end of a platform that had not moved.
            let riding = self.grounded && floor.holds(self.x, self.feet_y()) == Some(true);
            // `$D631` and `$D642` are the only handlers that ask who is aboard, and they ask
            // about the frame being stepped. A recording cannot answer that - SMB-170's
            // rider-byte finding - but a rollout can, because it is the one holding the
            // overlap, and it is holding it right here.
            let stepped = floor.car.map(|mut car| {
                let step = car.step(riding);
                (car, step)
            });
            let (dx, dy) = match &stepped {
                Some((_, step)) => (step.dx, step.dy),
                None => (floor.dx, floor.dy),
            };
            if riding {
                // The signed delta, on both axes. `dx` is documented east-positive and
                // west-running cars are measured, not assumed: 112 of the 1 553 consecutive
                // lift slot-pairs in the corpus move one pixel west, and SMB-102 counted a
                // `$28` take 76 steps left and 53 right in 3-3. The absolute value carried a
                // rider into the wall the lift backed away from, which is the direction a
                // rider most often needs.
                self.x = self.x.wrapping_add_signed(dx);
                self.y += dy;
                self.take_off_y = self.y;
            }
            let moved = &mut self.floors[which];
            match stepped {
                // The new position comes out of the car's own bytes instead of being summed
                // onto the old anchor, which is what lets a `$2B` roll its Y low byte through
                // 256 px and come back down again. `dx`/`dy` are restated to the step just
                // taken so the two can never disagree inside a frame; the end of the frame
                // then looks ahead again, which is what keeps the field's promise.
                Some((car, step)) => {
                    moved.x = step.x;
                    moved.surface_y = i16::try_from(step.y).unwrap_or(i16::MAX);
                    moved.dx = step.dx;
                    moved.dy = step.dy;
                    moved.car = Some(car);
                }
                None => {
                    moved.x = moved.x.wrapping_add_signed(dx);
                    moved.surface_y = moved.surface_y.wrapping_add(dy);
                }
            }
        }

        // A frame that is not standing at either end of it belongs to the air.
        //
        // The Legacy clock is chosen from where the frame ENDS, not where it starts, and that is
        // measured rather than chosen. Cut 313 holds the direction and the run button and
        // does not press A: he stays on the ground and the byte goes 24 to 25. The same
        // cut presses A: he leaves the ground on that frame and the byte stays 24. Same
        // byte, same buttons, one frame apart, and the only thing that changed is the air,
        // so the air owns the frame. Read across all 123 traced take-offs, the byte
        // advances on 40% of the ones below 24, none of the ones at 24, 89% of the ones
        // above it and none at the ceiling of 40. That is the slow clock and the fast
        // clock read through the air, and it is the only reading of this frame that
        // reproduces all four bands: freezing the byte here gets the two lower bands
        // wrong, and reading the clock off his feet gets the byte-24 band wrong by
        // advancing on three cuts that never advanced.
        //
        // So there is no take-off rule and there is no landing rule either, and the same
        // sentence covers both: a landing frame is not standing when it starts, so it too
        // belongs to the air, which is why arrivals hold their byte and why 119 of the 121
        // traced arrivals need nothing done to them. What this frame does give a flight is
        // one unit higher than the byte it left the ground on whenever the fast clock owns
        // it - 25 goes to 26 on the way up - and a model that froze this frame lost that
        // unit off the front of every running jump. The byte 24 cliff does not come from
        // here at all: it is the slow clock's ceiling, and it stands on its own.
        //
        // See docs/smb-sketch-world.md, "Two edge frames, and the air owns both of them".
        //
        // The byte climbs before the frame's pixels are spent, because the byte a frame moves
        // with is the byte that frame arrives at. Over 9 381 traced transitions the arriving
        // byte reproduced the pixel trail on 9 367 of them and the departing byte on 9 183,
        // and cleaned whole trails on 155 programs against 96, so the order is measured and
        // not a convention.
        let in_air = !self.grounded
            || (!self.spring_active()
                && press.jump
                && (self.side_law == SideLaw::Legacy || !a_prev));
        // A push from the frame just finished is still in force on this one, and only on
        // this one: the clock reads the mask before the frame that restores it gets to.
        // Taking it here, before this frame's own side test can set it again, is that order.
        let want = match self.blocked.take() {
            Some(Side::Right) => press.direction.signum().min(0),
            Some(Side::Left) => press.direction.signum().max(0),
            None => press.direction.signum(),
        };
        if self.in_control {
            // The clock works the whole signed register, so the direction it steers in is
            // the pressed direction and not a sign applied afterwards.  There is nothing to
            // derive here at all: the register carries its own sign, and the one frame where
            // the byte cannot answer for a direction -- byte zero -- is answered by the sign
            // the clock held over from the frame that last had travel.
            // `want` is the pad as the mask above left it.
            let (kind, byte, frac) = if self.side_law == SideLaw::RomRow {
                self.sideways.step_rom(
                    self.h_speed,
                    self.sub_v,
                    (
                        !in_air,
                        self.is_swimming(),
                        self.float_state == FLOAT_JUMPED,
                    ),
                    press,
                    want,
                    raw,
                )
            } else {
                self.sideways
                    .step(self.h_speed, self.sub_v, !in_air, want, press.run)
            };
            self.last_move = kind;
            self.h_speed = byte;
            self.sub_v = frac;
            // `$B5EF`'s water ceiling, applied AFTER the clock's own ceiling and not inside it.
            //
            // It goes after on purpose: `$B5EF` clamps against the ceiling its selector chose, and
            // this one is a second question -- "he is standing in the water area" -- that the
            // published pass never asks. Applying it after keeps the clock's `Move` answer intact,
            // so a `--water-cap` trace still says which ROW moved him; overwriting `last_move` with
            // `Move::Clamp` would make a capped frame indistinguishable from a wall in the very
            // column a reader uses to tell them apart. The register is clamped and not the pixel the
            // frame pays, so the printed `h_speed` stays the byte the next frame will be asked about.
            if self.water_cap {
                match self.area_type {
                    Some(0) => {
                        if !in_air {
                            self.water_cap_windows += 1;
                            if self.h_speed.abs() > WATER_MAX_SPEED {
                                let before = register(self.h_speed, self.sub_v);
                                let after = ceiling_write(before, WATER_MAX_SPEED);
                                self.water_cap_frames += 1;
                                self.water_cap_px += i64::from(
                                    i32::from(byte_of(before)) - i32::from(byte_of(after)),
                                )
                                .abs();
                                self.h_speed = byte_of(after);
                                self.sub_v = frac_of(after);
                            }
                        }
                    }
                    Some(_) => {}
                    None => self.water_cap_missing += 1,
                }
            }
        }

        // $B620 writes the magnitude before the terrain pass can zero the speed.
        let moved_magnitude = self.h_speed.unsigned_abs();

        // $0057 and $0400 are ONE fixed-point number, and the frame spends all of it.
        //
        // The remainder under the position is signed the way the byte is, and Euclid is the
        // only reading that keeps it in 0..15 while the byte runs negative.  Taking the
        // magnitude instead is what made a westward leg unaccountable: at byte -2 with
        // residue $e0 the frame holds -2 + 14 = +12 sixteenths, which pays nothing and
        // leaves $c0, and that is what the cartridge does (SMB-119's leg, f243).  Truncating
        // pays -1 px and leaves $20, so the two readings disagree on every frame whose
        // residue would have borrowed -- and `$0400` is readable, so one of them was always
        // going to be caught.  Over the 295 transitions of that leg the law below is the
        // residue and the pixel trail on every one of them, pushes included, where a push
        // spends its pixels and the face takes them back.
        let spend = i32::from(self.h_speed) + i32::from(self.sub_x);
        let paid = if self.spring_active() {
            0
        } else {
            self.sub_x = spend.rem_euclid(16) as u8;
            spend.div_euclid(16)
        };
        let mut x = self
            .x
            .wrapping_add_signed(i16::try_from(paid).unwrap_or(i16::MAX));

        // Optional native `$B000..$B037` (`ChkLeftRightEdge`) screen-edge clamp,
        // running after horizontal position integration (`$B620`) and before
        // `$B157`/`$B15A` player box & terrain probes. Preserves `$0400` (`sub_x`)
        // and retains `$0057` (`h_speed`) when the player steers away from the edge.
        if self.screen_edge_clamp {
            let cam_left = self.objects.as_ref().map_or(0, |o| o.camera_left);
            let cam_right = cam_left.wrapping_add(255);
            let offscreen = player_x_offscreen_bits(x, cam_left, cam_right);
            if (offscreen & 0x80) != 0 {
                x = cam_left;
                if press.direction != 1 {
                    self.h_speed = 0;
                }
            } else if (offscreen & 0x20) != 0 {
                x = cam_right.wrapping_sub(0x10);
                if press.direction != -1 {
                    self.h_speed = 0;
                }
            }
        }

        // Both passes use the position after horizontal movement. RomRow resolves
        // vertical motion and support first, as $DD44 does before $DD5E; Legacy
        // retains its original side-before-support order.
        self.wall = None;
        // $B157 builds the player box before $B15A resolves terrain.
        let player_box_x = x;
        let (refused_landing, mut player_box_y) = if self.side_law == SideLaw::RomRow {
            // $DD44 resolves the feet before $DD5E asks the sides. A shove can leave
            // him beyond a ledge while this frame still reports grounded.
            self.x = x;
            self.step_vertical(press, a_prev)
        } else {
            (None, self.y)
        };
        // $DD4D asks Down after the feet have landed and before the side pass.
        if self.vertical_pipes
            && self.side_law == SideLaw::RomRow
            && press.down
            && crate::transitions::pipe_below(&self.ground, x, self.y, self.grounded)
        {
            self.entered_vertical_pipe = true;
        }
        match self.side_law {
            SideLaw::Legacy => {
                if paid != 0 {
                    let row = self.row() - 1;
                    let back: i16 = if paid > 0 { -1 } else { 1 };
                    let mut taken: i32 = 0;
                    while taken < paid.abs() && self.face_at(x, paid > 0, row) {
                        x = x.wrapping_add_signed(back);
                        taken += 1;
                    }
                    if taken > 0 {
                        let side = if paid > 0 { Side::Right } else { Side::Left };
                        self.wall = Some(side);
                        self.blocked = Some(side);
                        self.h_speed = 0;
                    }
                }
            }
            SideLaw::RomRow => {
                if let Some(side) = refused_landing {
                    // $DD41 jumps to $DF4B with the motion direction in $00.
                    // That return ends the terrain pass; $DD5E is not asked.
                    x = self.impede(x, side);
                } else if !self.head_ends_terrain()
                    && (!self.screen_edge_clamp || (8..0xcf).contains(&self.y))
                {
                    // The two rows, on the same frame, so the disagreement is counted and not
                    // assumed. `side_row_wall` and `side_row_free` ask both edges once each,
                    // because `$DD5E` asks both edges and either one can be the block.
                    let row = self.side_row();
                    let legacy = self.row() - 1;
                    if row != legacy {
                        let rom_wall = self.face_at(x, true, row) || self.face_at(x, false, row);
                        let old_wall =
                            self.face_at(x, true, legacy) || self.face_at(x, false, legacy);
                        if rom_wall && !old_wall {
                            self.side_row_wall += 1;
                        } else if old_wall && !rom_wall {
                            self.side_row_free += 1;
                        }
                    }
                    // `$DD62 LDA #$02` then `$DD97 DEC $00`: the west edge is asked first and the
                    // first block wins, so a body inside two faces is pushed out of the west one.
                    // One pixel, always (`$DF59`/`$DF64` then `ADC $86`), and `$57 := 0` with it
                    // (`$DF6D`), which is what the legacy pass already does.
                    //
                    for (side, offset) in [(Side::Left, SIDE_BACK_X_OFF), (Side::Right, SIDE_X_OFF)]
                    {
                        let pixel = i32::from(x) + i32::from(offset);
                        let column = i16::try_from(pixel / 8).unwrap_or(i16::MAX);
                        if self.spring_active()
                            && matches!(self.ground.probe_byte(column, row), Some(0x67 | 0x68))
                        {
                            break;
                        }
                        if self.head_contact.as_ref().is_some_and(|h| h.side_coins)
                            && (8..0xd0).contains(&self.y)
                            && matches!(self.ground.probe_byte(column, row), Some(0xc2 | 0xc3))
                        {
                            // `$DDA9 -> $DE05 -> $DE1C`: collect floating coin and end the side pass.
                            self.ground.write_probe_byte(column, row, 0);
                            break;
                        }
                        match self.ground.side_probe(column, row) {
                            SideProbe::Clear => {}
                            SideProbe::EndPass => break,
                            SideProbe::Wall => {
                                // $DDBB-$DDFC: grounded, right-facing Mario enters
                                // a mouth instead of taking the ordinary side shove.
                                // Big Mario's upper side probe is outside this model.
                                if self.side_pipes
                                    && self.player_box_row == 1
                                    && self.float_state == FLOAT_GROUNDED
                                    && self.sideways.input_direction == 1
                                    && (8..0xd0).contains(&self.y)
                                    && matches!(
                                        self.ground.probe_byte(column, row),
                                        Some(0x1f | 0x6c)
                                    )
                                {
                                    self.entered_side_pipe = true;
                                    break;
                                }
                                x = self.impede(x, side);
                                break;
                            }
                        }
                    }
                }
                if self.wall.is_some() {
                    if paid == 0 {
                        self.side_push_idle += 1;
                    } else {
                        self.side_push_paid += 1;
                    }
                }
            }
        }
        self.x = x;

        if self.entered_side_pipe
            || self.entered_vertical_pipe
            || self.maze.is_some_and(|m| m.rewound)
        {
            return Contact::Nothing;
        }

        if self.side_law == SideLaw::Legacy {
            (_, player_box_y) = self.step_vertical(press, a_prev);
        } else if !in_air || press.direction != 0 {
            // Air with a neutral direction skips $B5CC, retaining the cached byte.
            // Publish it after take-off has consumed the preceding value.
            self.sideways.magnitude = Some(moved_magnitude);
        }

        // A known moving support must renew contact in the object pass.
        // Unknown tiles below the painted field cannot keep its departing rider
        // grounded when neither a tile nor another live floor supports him.
        if platform_rider
            && self.grounded
            && self.support_under(self.x, self.feet_y()) != Support::Solid
        {
            self.grounded = false;
            self.float_state = FLOAT_WALKED_OFF;
            self.take_off_y = self.y;
            self.flight = None;
            self.hold_frames = 0;
            self.air_frames = 0;
        }

        // $AF93's camera, then $C047's walk. This is SMB-200's tick order -- camera, $B624
        // physics, the six slots, the post-walk chain, then paint -- with the player's travel
        // done and nothing of the object row moved or judged yet. Ordinary births wait
        // until after the walk; a group member in a later slot joins the walk immediately.
        let armed = self.run_object_pass(paid, self.wall.is_some());

        let mut verdict = Contact::Nothing;
        let mut released: Vec<(usize, Death)> = Vec::new();
        let mut frenzy_born = Vec::new();
        for which in 0..self.bodies.len() {
            self.lakitu_before_slot(usize::from(self.bodies[which].slot), &mut frenzy_born);
            if self.platform_contact && matches!(self.bodies[which].kind, Some(0x25..=0x2a)) {
                self.step_independent_platform(
                    which,
                    player_box_x,
                    player_box_y,
                    verdict == Contact::Harm,
                );
                if let Some(death) = self.step_body(which) {
                    released.push((which, death));
                }
                continue;
            }
            if self.platform_undersides && matches!(self.bodies[which].kind, Some(0x25..=0x2a)) {
                self.platform_underside(
                    which,
                    player_box_x,
                    player_box_y,
                    verdict == Contact::Harm,
                );
            }
            if let Some(bowser) = self.bowser {
                let slot = self.bodies[which].slot;
                if slot == bowser.rear {
                    continue;
                }
                if slot == bowser.front {
                    if self.step_bowser(
                        which,
                        player_box_x,
                        player_box_y,
                        decides_contact,
                        verdict == Contact::Harm,
                    ) == Contact::Harm
                    {
                        verdict = Contact::Harm;
                    }
                    continue;
                }
            }
            if self.small_platforms && matches!(self.bodies[which].kind, Some(0x2b | 0x2c)) {
                self.step_small_platform(
                    which,
                    player_box_x,
                    player_box_y,
                    verdict == Contact::Harm,
                );
                if let Some(death) = self.step_body(which) {
                    released.push((which, death));
                }
                continue;
            }
            if self.springboards.is_some() && self.bodies[which].kind == Some(0x32) {
                let mut body = self.bodies[which];
                self.step_spring(&mut body, press.jump, a_prev);
                self.bodies[which] = body;
                if let Some(death) = self.step_body(which) {
                    if death.slot == 5 {
                        self.projectiles
                            .as_mut()
                            .unwrap()
                            .hammer_bros
                            .reserved_active[0] = false;
                    }
                    released.push((which, death));
                }
                continue;
            }
            if self.firebars.is_some() && matches!(self.bodies[which].kind, Some(0x1b..=0x1f)) {
                if self.step_firebar(which, verdict == Contact::Harm) {
                    verdict = Contact::Harm;
                }
                if let Some(death) = self.step_body(which) {
                    released.push((which, death));
                }
                continue;
            }
            if self.cannons.is_some() && self.bodies[which].kind == Some(0x33) {
                continue;
            }
            if (self.hopper_motion && self.bodies[which].kind == Some(0x0e)
                || self.flying_fish_motion && self.bodies[which].kind == Some(0x14)
                || self.frenzy_bullets && self.bodies[which].kind == Some(8))
                && self.bodies[which].y_page == 2
            {
                // $F239 marks page 2 below the sprite band; $EBA6 releases
                // these kinds before their terrain and movement handlers run.
                // The cleared id dispatches as $00 afterwards and still spends
                // the X fraction. Keep that byte for a later slot occupant.
                self.retire_cleared_phase(which);
                released.push((
                    which,
                    Death {
                        slot: self.bodies[which].slot,
                        id: self.bodies[which].kind.unwrap(),
                        cause: death::Cause::FellBelow,
                    },
                ));
                continue;
            }
            // Cannon bullets ($BA73) and flames ($C935) move before contact.
            // Ordinary walkers ask contact before moving.
            let moves_first =
                self.bodies[which].kind == Some(0x33) || self.flame_motion(&self.bodies[which]);
            if moves_first && let Some(death) = self.step_body(which) {
                released.push((which, death));
                continue;
            }
            let boxed = self.bodies[which];
            if let Some(pairs) = &mut self.enemy_pairs {
                for (_, death) in &released {
                    if let Some(offscreen) = pairs.offscreen.get_mut(usize::from(death.slot)) {
                        *offscreen = 0xff;
                    }
                }
            }
            self.cache_enemy_pair_box(which);
            if self.hopper_motion || self.buzzy_motion || self.red_koopa_motion || self.spiny_motion
            {
                if self.hopper_motion && boxed.kind == Some(0x0e) {
                    self.prepare_hopper(which);
                } else if self.walker_motion(boxed.kind) {
                    self.prepare_walker(which);
                }
            }
            self.prepare_hammer_bro(which);
            self.turn_enemy_pairs(which);
            let body = self.bodies[which];
            if body.is_stomped() && !self.walker_motion(body.kind) {
                if self.contact_trace {
                    let gap =
                        i16::try_from(i32::from(body.x) - i32::from(self.x)).unwrap_or(i16::MAX);
                    self.record_contact(&body, Some(AskSkip::Corpse), gap, Contact::Nothing);
                }
                continue;
            }
            let here = self.contact_body(which, boxed, player_box_x, player_box_y, decides_contact);
            verdict = match (verdict, here) {
                (Contact::Harm, _) | (_, Contact::Harm) => Contact::Harm,
                (Contact::Nothing, Contact::Stomp) | (Contact::Stomp, Contact::Nothing) => {
                    Contact::Stomp
                }
                (a, _) => a,
            };
            // The mover, and then the window test on where the mover left it. Deciding the
            // other way round misses 208 of the 1 212 deletions SMB-195 counted near the
            // bound, because what crosses the bound is a body changing its own step and never
            // the camera. A Goomba travels west: the step comes from `$0058+n` = `$F8` as
            // `-1, 0, -1, 0` and not from a remembered `dx`.
            if !moves_first && let Some(death) = self.step_body(which) {
                released.push((which, death));
            }
        }

        self.lakitu_before_slot(6, &mut frenzy_born);

        // Releases become available to the next pass. A later group call in the cartridge
        // can reuse an earlier slot released this frame; this batch loader cannot yet do so.
        // A stomp may change an occupied slot's id without releasing it.
        for (which, death) in released.into_iter().rev() {
            if (self.hopper_motion
                || self.buzzy_motion
                || self.red_koopa_motion
                || self.spiny_motion
                || self.lava_bubbles
                || self.flying_fish_motion
                || self.flying_koopa_motion
                || self.frenzy_bullets
                || self.bowser_flames.is_some()
                || self.blooper_tier.is_some()
                || self.piranhas
                || self.springboards.is_some()
                || self.cannons.is_some())
                && let Some(phase) = self.slot_phases.get_mut(usize::from(death.slot))
            {
                *phase = SlotPhase::from(&self.bodies[which]);
                phase.active = 0;
            }
            if let Some(spawner) = self.objects.as_mut() {
                spawner.release(&death);
            }
            // EraseEnemyObject clears $078A,x: slot 5 aliases the frenzy timer.
            if death.slot == 5
                && let Some(lakitu) = &mut self.lakitu
            {
                lakitu.timer = 0;
            }
            self.bodies.remove(which);
        }
        self.arm(armed);
        self.bodies.extend(frenzy_born);
        if self.lakitu.is_some() {
            self.bodies.sort_by_key(|b| b.slot);
        }

        self.finish_firebars();
        self.step_blocks();
        if self.step_projectiles(verdict == Contact::Harm) {
            self.in_control = false;
            verdict = Contact::Harm;
        }
        let cannon = self.step_cannons(player_box_x, player_box_y, decides_contact);
        self.step_currents(verdict == Contact::Harm || cannon == Contact::Harm);
        self.finish_background();
        match (verdict, cannon) {
            (Contact::Harm, _) | (_, Contact::Harm) => Contact::Harm,
            (Contact::Stomp, _) | (_, Contact::Stomp) => Contact::Stomp,
            _ => Contact::Nothing,
        }
    }

    /// Resolve one ordinary contact using the box cached at that handler's call site.
    pub(crate) fn contact_body(
        &mut self,
        which: usize,
        boxed: Body,
        player_box_x: u16,
        player_box_y: i16,
        decides_contact: bool,
    ) -> Contact {
        let mut body = self.bodies[which];
        let precise = self.hopper_motion
            || (self.buzzy_motion && body.kind == Some(2)
                || self.red_koopa_motion && body.kind == Some(3)
                || self.spiny_motion && body.kind == Some(0x12))
            || self.lava_bubbles && body.kind == Some(0x0c)
            || self.piranhas && body.kind == Some(0x0d)
            || self.flying_fish_motion && body.kind == Some(0x14)
            || self.swimming_fish_motion && matches!(body.kind, Some(0x0a | 0x0b))
            || self.blooper_tier.is_some() && body.kind == Some(7)
            || self.frenzy_bullets && body.kind == Some(8)
            || self.bowser_flames.is_some() && body.kind == Some(0x15)
            || self.bowser.is_some() && body.kind == Some(0x2d)
            || self.flying_koopa_motion && body.kind == Some(0x10)
            || self.cannons.is_some() && body.kind == Some(0x33);
        let contact_x = if precise { player_box_x } else { self.x };
        let contact_y = if precise { player_box_y } else { self.y };
        let gap = i16::try_from(i32::from(boxed.x) - i32::from(contact_x)).unwrap_or(i16::MAX);
        // The gate is on the verdict and not on the walk. An odd frame never
        // reaches `$E325` and still spends the body's `dx` below, because the
        // mover that gives an animal its `dx` is dispatched elsewhere (SMB-181).
        // The class bodies $C965 (ids $24-$2A) and $C94D ($2B, $2C) never reach $D853,
        // so a lift is not a contact event -- no stomp, no harm, no $001E,x := $04 -- and
        // a model that judged one on geometry alone would charge him a life for touching
        // a platform (docs/smb-facts.md:370).
        let skip = if precise && !self.in_control {
            Some(AskSkip::Control)
        } else if !decides_contact {
            Some(AskSkip::Parity)
        } else if body.float & 0x20 != 0 {
            Some(AskSkip::Flipped)
        } else if !reaches_contact(body.kind) {
            Some(AskSkip::Kind)
        } else {
            None
        };
        let mut here = if skip.is_none() {
            contact_boxes(
                contact_y,
                byte_of(self.v_force),
                boxed.y,
                gap,
                self.player_box_row,
                body.box_row.unwrap_or(9),
                body.kind,
            )
        } else {
            Contact::Nothing
        };
        // Water contact jumps directly to injury before the stomp branches.
        if (self.blooper_tier.is_some() && body.kind == Some(7)
            || self.swimming_fish_motion && matches!(body.kind, Some(0x0a | 0x0b)))
            && self.area_type == Some(0)
            && here != Contact::Nothing
        {
            here = Contact::Harm;
        }
        // $D905 reads the current enemy Y after terrain, while the overlap
        // above uses its cached pre-terrain box. Rising can still be a stomp.
        if precise
            && body.kind == Some(0x0e)
            && self.area_type.is_some_and(|area| area != 0)
            && here == Contact::Harm
            && (self.y as u8).wrapping_add(12) < body.y as u8
        {
            here = Contact::Stomp;
        }
        if precise && skip.is_none() && body.kind != Some(0x2e) {
            // $D878 clears only bit 0 on separation; $D895 suppresses
            // repeated events while boxes keep touching, even across a stomp.
            if here == Contact::Nothing {
                body.contact_latched = false;
            } else if body.contact_latched {
                here = Contact::Nothing;
            } else {
                body.contact_latched = true;
            }
        }
        if precise
            && here != Contact::Nothing
            && (matches!(body.kind, Some(0 | 6))
                || (self.buzzy_motion && body.kind == Some(2)
                    || self.red_koopa_motion && body.kind == Some(3)))
            && body.float & 0x80 == 0
            && body.float & 7 >= 2
            && self.area_type.is_some_and(|area| area != 0)
        {
            // $D8CD: a stopped Goomba ignores contact; a shell is kicked.
            if body.kind == Some(0)
                || (self.buzzy_motion && body.kind == Some(2)
                    || self.red_koopa_motion && body.kind == Some(3))
            {
                body.float |= 0x80;
                let west = (body.x.wrapping_sub(self.x) as i16) < 0;
                body.facing = if west { 2 } else { 1 };
                body.motion = if west { 0xd0 } else { 0x30 };
            }
            here = Contact::Nothing;
        }
        if self.contact_trace {
            self.record_contact(&body, skip, gap, here);
        }
        match here {
            Contact::Stomp => {
                if self.spiny_motion && matches!(body.kind, Some(0..=4 | 6)) {
                    self.stomp_chain_timer = self.stomp_chain_timer.wrapping_add(1);
                }
                if precise
                    && (matches!(body.kind, Some(0 | 6))
                        || (self.buzzy_motion && body.kind == Some(2)
                            || self.red_koopa_motion && body.kind == Some(3)))
                {
                    body.wake_timer = if self.objects.as_ref().is_some_and(|o| o.flag != 0) {
                        0x0b
                    } else {
                        0x10
                    };
                }
                let bounce = body.stomp(self.x);
                // A transformed body still owns its slot, now under the new id.
                if let Some(spawner) = self.objects.as_mut()
                    && let Some(slot) = spawner.slots.get_mut(usize::from(body.slot))
                {
                    *slot = body.kind;
                }
                // Every stomp arm writes $009F only: keep $0433, the position residue,
                // gravity latches and take-off height from the flight already in progress.
                self.v_force = (i16::from(bounce) << 8) | (self.v_force & 0xff);
            }
            Contact::Harm => {
                let red_turn = self.red_koopa_motion
                    && body.kind == Some(3)
                    && self.area_type.is_some_and(|area| area != 0);
                // $D969 rejects a Spiny stomp directly to injury. Only the
                // side-contact arm reaches $D918's facing correction.
                let spiny_turn = self.spiny_motion
                    && body.kind == Some(0x12)
                    && byte_of(self.v_force) <= 0
                    && (self.y as u8).wrapping_add(12) >= body.y as u8
                    && self.stomp_chain_timer == 0;
                if red_turn || spiny_turn {
                    // $D918-$D929/$D9F6-$DA02 faces an ordinary enemy toward
                    // Mario before injury freezes its mover, using screen bytes.
                    let camera = self.objects.as_ref().map_or(0, |o| o.camera_left);
                    let player_left = player_box_x.wrapping_sub(camera) as u8;
                    let enemy_left = boxed.x.wrapping_sub(camera) as u8;
                    let toward = if player_left < enemy_left { 2 } else { 1 };
                    if body.facing != toward {
                        (body.motion, body.facing) =
                            smb_model::motion::negate_rate_and_facing(body.motion, body.facing);
                    }
                }
                self.in_control = false;
            }
            Contact::Nothing => {}
        }
        self.bodies[which] = body;
        here
    }

    /// $DF4B: both a refused landing and a side hit reach this guarded nudge.
    fn impede(&mut self, x: u16, side: Side) -> u16 {
        // $DF81 clears the direction bit even when the velocity guard skips
        // the nudge. CPY #1 makes the west arm asymmetric at $80.
        self.blocked = Some(side);
        let push = match side {
            Side::Left => self.h_speed.wrapping_sub(1) < 0,
            Side::Right => self.h_speed >= 0,
        };
        if !push {
            return x;
        }
        self.wall = Some(side);
        self.h_speed = 0;
        match side {
            Side::Left => {
                self.side_push_east += 1;
                x.wrapping_add(1)
            }
            Side::Right => {
                self.side_push_west += 1;
                x.wrapping_sub(1)
            }
        }
    }

    pub fn seed_swimming(&mut self, peek: &impl Fn(u16) -> u8) {
        self.swimming = Some(smb_model::swim::State::read(peek));
    }

    pub fn seed_currents(&mut self, peek: &impl Fn(u16) -> u8) {
        self.currents = Some(smb_model::current::State::read(peek));
    }

    /// $AF2F follows the enemy and projectile passes. The selector written here
    /// is consumed by the next frame's stroke, not this frame's input edge.
    fn step_currents(&mut self, harm: bool) {
        let Some(state) = self.currents.filter(|s| s.water) else {
            return;
        };
        let mut player = smb_model::current::Player {
            x: self.x,
            y: self.y.wrapping_add(256) as u16,
            force: self.v_force,
            residue: self.v_residue,
        };
        let active = state.step(
            &mut player,
            self.frame_counter
                .map_or(self.clock as u8, |c| c.wrapping_sub(1)),
            self.blocked != Some(Side::Right),
            harm || self.protection.is_some_and(|p| p.freeze != 0),
        );
        self.x = player.x;
        self.y = player.y.wrapping_sub(256) as i16;
        self.v_force = player.force;
        self.v_residue = player.residue;
        self.v_speed = self.y.wrapping_sub(self.prev_y).clamp(-128, 127) as i8;
        if let Some(swimming) = &mut self.swimming {
            swimming.boosted = active;
        }
    }

    pub fn is_swimming(&self) -> bool {
        self.swimming.is_some_and(|state| state.underwater)
    }

    /// $B450 resolves the input edge before selecting horizontal movement.
    fn prepare_swim_stroke(&mut self, press: Press, a_prev: bool) {
        if !press.jump
            || a_prev
            || self.spring_active()
            || !self
                .swimming
                .is_some_and(|s| s.allows_stroke(self.grounded, self.v_force))
        {
            return;
        }
        self.swimming.as_mut().unwrap().timer = 0x20;
        if self.grounded {
            self.air_frames = 0;
        }
        self.grounded = false;
        self.hold_frames = 1;
        self.take_off_y = self.y;
        self.flight = Some(self.plan(1));
        self.float_state = FLOAT_JUMPED;
        self.latch_force();
    }

    /// Return the terrain refusal and the Y used by the pre-terrain collision box.
    fn step_vertical(&mut self, press: Press, a_prev: bool) -> (Option<Side>, i16) {
        let before_y = self.y;
        if self.spring_active() {
            // $BF09/$BF4D skip ordinary displacement during compression.
            self.grounded = false;
            self.float_state = FLOAT_WALKED_OFF;
            let refused = self.land_or_fall(self.y);
            self.v_speed = 0;
            return (refused, before_y);
        }
        // Walking off is a thing the game does, and until SMB-140 it was the one way out of
        // the ground this model could not express: `grounded = false` had exactly one writer,
        // the jump press below it. The cartridge reports `$001D` going `0 -> 2` when the floor
        // simply stops being there, and 140 of those starts are on the record. So the ground
        // is re-asked here at the X left by movement. RomRow asks before the side
        // response, so a shove can leave a body beyond its support for one frame.
        //
        // Only a confident `Air` lets him go. Past the end of a painted atlas
        // [`Ground::support`] cannot answer at all, and a model that reads "I was not drawn
        // here" as "there is nothing here" walks off the edge of every map it has not finished
        // reading - which is the camera-limit gym's whole subject. A surface that abstains
        // holds him up for the same reason. Falling because something said *no* is a claim
        // about the world; falling because nothing said anything is a bug in that claim's
        // clothes, and the two have to stay tellable apart. See [`land_or_fall`] for why the
        // falling body is asked the opposite way.
        if self.grounded {
            // A jump is an EDGE on the pad and not a level on it. `$B479-$B486` gates the
            // take-off on `$070E == 0`, then `lda $0a / and #$80` -- A down NOW -- and then
            // `and $0d` with the result required to be ZERO. `$000D` is the pad as the
            // frame before left it, the same byte the gravity latch at `$B37A` reads the
            // other way round to keep a hold alive, and SMB-144's finding that every
            // frame-end dump finds the two bytes equal is exactly what a copy made at the
            // end of the frame looks like from outside. So the machine wants A pressed
            // THIS frame and NOT pressed last one, and a pad that stays down buys one jump
            // however long it stays down.
            //
            // Measured and not inferred. A tape that holds A from f13 to f200 on flat 1-1
            // leaves the ground ONCE -- f13 to f64, 52 airborne frames, 66 px -- and a tape
            // that pulses A five frames down and five up leaves it seven times, every
            // flight starting on an onset and never while he is in the air
            // (~/.local/state/smb/evidence/SMB-151/hold-a/). Until SMB-152 the sketch
            // re-jumped on the frame it arrived, which is a hop the cartridge will never
            // give you, and `plan` expands presses: a route can be built on it, and SMB-149
            // paid 266 px of lift for a family of exactly that kind of fantasy.
            if press.jump && !a_prev {
                self.grounded = false;
                self.hold_frames = 1;
                self.air_frames = 0;
                self.take_off_y = self.y;
                // $B4BB selects the jump from the previous mover's cached magnitude.
                // The envelope and force use that same row throughout this flight.
                self.flight = Some(self.plan(1));
                self.float_state = FLOAT_JUMPED; // $001D := 1, the arm `$B351` picks for a press
                self.latch_force();
            } else if self.support_under(self.x, self.feet_y()) == Support::Air
                || self.springboards.is_some() && byte_of(self.v_force) < 0
            {
                self.grounded = false;
                self.take_off_y = self.y;
                self.flight = None;
                // $DC75-$DC84 leaves a swimmer in arm 1 when support ends;
                // the dry walk-off arm is 2. Currents can pull a standing
                // swimmer past the edge before this next terrain pass.
                self.float_state = if self.currents.is_some() && self.is_swimming() {
                    FLOAT_JUMPED
                } else {
                    FLOAT_WALKED_OFF
                };
                self.hold_frames = 0;
                self.air_frames = 0;
                if self.side_law == SideLaw::RomRow {
                    // The grounded mover already ran. $DC82 marks the loss of
                    // support later; arm 2 first spends gravity on the next frame.
                    self.head_probe(self.y);
                    self.foot_coin(self.y);
                    self.v_speed = 0;
                    return (None, before_y);
                }
            }
            self.v_speed = 0;
            if self.grounded {
                if self.side_law == SideLaw::RomRow {
                    if self.currents.is_some_and(|s| s.water) {
                        // $DD44 clears the force even while standing. A current
                        // adds force later in the frame, after this feet pass.
                        return (self.land_or_fall(self.y), before_y);
                    }
                    if self.springboards.is_some() {
                        let row = carry_row(self.feet_y());
                        let bytes = FEET_X_OFFS
                            .map(|off| self.ground.probe_byte(foot_column(self.x, off), row));
                        let byte = bytes[0].filter(|&b| b != 0).or(bytes[1]);
                        if matches!(byte, Some(0x67 | 0x68)) {
                            return (self.land_or_fall(self.y), before_y);
                        }
                    }
                    self.head_probe(self.y);
                    self.foot_coin(self.y);
                }
                return (None, before_y);
            }
        }

        self.air_frames += 1;
        // RESEED-01 gate 1: the dispatch is on the byte, which is what `$B351` reads. Equivalent
        // here because every write above sets the envelope and the byte together.
        if self.float_state != FLOAT_JUMPED {
            // A body the pad has no authority over: `$001D == 2`, the floor went away and A
            // never did. It has no ascent, and a press buys it nothing -- the arm the dispatch
            // at `$B351` picks for `2` is `$B36D`, which is `LDA $070A / STA $0709` and then
            // the mover: an UNCONDITIONAL swap with none of `$B376`'s tests, and the reason a
            // no-floor fall has a gravity byte at all. So this body is not a special case with
            // a ladder of its own. It is the mover a jump uses, fed with the state the body
            // already carries -- the release byte of whatever jump last ended, or the boot
            // `$28` -- on top of the residue a landing left in `$0416`, which nothing zeroes.
            //
            // One branch of this arm is NOT modelled here, and it is worth naming so nobody
            // finds it as a surprise: `$B3B9 LDA $0E / CMP #$0B` pins `$0709 := $28`
            // (`$B3BF-$B3C1`) for a body in the dying mode, whatever byte it walked off with.
            // The sketch has no `$000E`, so it cannot ask that question; SMB-246 records the
            // read and leaves the law out.

            // That is RESIDUE-01's finding, and it is what replaces `LEDGE_FALL_LADDER`.
            // Integrated from the take-off row over the all-mover prefix of every walk-off in
            // the corpus plus seven levels of fresh legs: 1 095 frames over the 25 falls
            // with a scoreable prefix, 0 wrong, where the fitted ladder was wrong on
            // 914 frames and clean on 0 of the 49 walk-offs (docs/smb-journal.md
            // SMB-246; raw table in ~/.local/state/smb/evidence/SMB-246/
            // B2_census_run2.log). A press still buys nothing here, because `press`
            // reaches only the latch this arm does not use.
            self.hold_gravity = self.release_gravity; // $B36D, and no test
            let pixels = self.spend_vertical_force(press, a_prev);
            let next = self.y.saturating_add(pixels);
            let refused = self.land_or_fall(next);
            self.v_speed = i8::try_from(i32::from(self.y) - i32::from(before_y)).unwrap_or(i8::MAX);
            return (refused, next);
        }
        // A held A still counts itself, and [`Flight`] still carries the published envelope
        // for the hold so a caller can ask what the tables said. Neither of them moves him
        // any more. The regime comes out of the latched flight and NOT out of
        // `self.h_speed`, because the byte keeps working through the air -- a take-off at
        // byte 1 that was steering east reaches byte 24 before it lands -- and the ROM
        // chose its row at $B4BB on the frame he left the ground, once. Reading the byte
        // again mid-flight is what made a standing jump buy the walking arc's height in the
        // middle of itself, and that is the defect SMB-147 measured and SMB-149 paid 266 px
        // for. See docs/smb-facts.md, "A jump's regime is chosen at take-off and kept".
        let regime = self.flight.map_or(Regime::Standing, |f| f.regime);
        if press.jump {
            self.hold_frames += 1;
            self.flight = Some(Flight::measure(regime, self.hold_frames));
        }

        let pixels = self.spend_vertical_force(press, a_prev);
        let next = self.y.saturating_add(pixels);
        // Anything that is not a net climb goes through the ground test. The gate used to
        // be `next >= self.take_off_y`, which asks whether he is back at the height he
        // started from rather than whether this frame carries him down - so a body
        // descending onto a ledge above that height was never asked at all, and a ledge
        // below it was asked at the wrong row.
        let refused = if self.side_law == SideLaw::RomRow || next >= self.y {
            self.land_or_fall(next)
        } else {
            self.y = next;
            None
        };
        self.v_speed = i8::try_from(i32::from(self.y) - i32::from(before_y)).unwrap_or(i8::MAX);
        (refused, next)
    }

    /// The writes take-off makes at `$B4A5-$B4F9`: the row's velocity into the force, zero
    /// into the residue, and BOTH gravity bytes at once.
    ///
    /// Both, and that is worth a line: the jump is never poisoned by whatever gravity the
    /// fall before it left behind. The asymmetry SMB-144 found is the other direction -- a
    /// new life's init writes `$070A` and never `$0709` -- and a simulator that re-inits
    /// gravity at a life boundary disagrees with the cartridge on the first fall of every
    /// life, quietly.
    fn latch_force(&mut self) {
        // `$B4D7 lda $0704` / `beq` / `$B4dc ldy #$05`: the area byte is tested BEFORE the speed
        // rows, and water wins outright -- no speed row is consulted at all. `$047D` would add one
        // for row 6 and is not implemented here (see [`Sketch::water_air_row`] for why, and for the
        // hold/release inversion that makes this row the odd one out).
        //
        // Called only from a press (the walk-off branch above takes no latch), which is what makes
        // "airborne" true here by construction and saves this test from asking it.
        let water = if self.is_swimming() {
            true
        } else if self.water_air_row {
            match self.under_water {
                Some(byte) => byte != 0,
                None => {
                    self.water_row_missing += 1;
                    false
                }
            }
        } else {
            false
        };
        let row = if water {
            self.water_row_takeoffs += 1;
            AIR_ROWS[5 + usize::from(self.swimming.is_some_and(|s| s.underwater && s.boosted))]
        } else {
            AIR_ROWS[self.jump_regime().air_row()]
        };
        self.v_force = row.force;
        self.v_residue = 0;
        self.hold_gravity = row.hold_gravity;
        self.release_gravity = row.release_gravity;
        // $B504..$B50C suppresses the whole-byte impulse near the water surface.
        if self.is_swimming() && (self.y as u8) < 0x14 {
            self.v_force &= 0xff;
        }
    }

    /// One airborne frame of the cartridge's own mover: the gravity latch at `$B376-$B392`
    /// and the adder at `$BFD7-$C015`, in that order, returning the pixels the frame spends.
    ///
    /// This replaced three things at once -- the cumulative rise ladder, the charge of a
    /// hold's whole height on frame 2, and the mid-flight re-pick of the regime -- because
    /// all three were answers to a question the cartridge does not ask. There is no height to
    /// look up: the apex is whatever the sum reaches, and it stops mattering on the frame the
    /// whole-pixel part of the force reaches zero, which is why holds of 34 and 40 top at the
    /// same 66, 71 and 83 px that SMB-148 measured and no constant here says.
    ///
    /// Three things inside it have each already cost this project an entry, so they are said
    /// once, here, and nowhere else:
    ///
    /// * **Position before velocity.** The residue and the position move first
    ///   (`$BFDB-$BFF3`) and gravity is added afterwards (`$BFF5-$C002`), so the take-off
    ///   frame pays the table word and nothing else.
    /// * **One carry, not two.** `LDA`, `STA` and `DEY` leave the carry flag alone, so the
    ///   carry out of the residue add is still live for the position add, and `$BFE8 dey`
    ///   builds the sign extension without disturbing it (SMB-144's whole point). Writing
    ///   the two adds as independent expressions loses one pixel on exactly the frames where
    ///   the residue wraps -- which is also why a clamped frame steps 5 px and not 4.
    /// * **Gravity is state.** `$0709` is written at most twice in a flight and never
    ///   restored, so releasing A is a swap and not a scale.
    fn spend_vertical_force(&mut self, press: Press, a_prev: bool) -> i16 {
        // The latch -- `$B376`, which is the arm `$B351` picks for `$001D == 1`, a body that
        // JUMPED. A body falling because the floor went away is arm 2 and takes `$B36D`'s
        // unconditional swap instead, at the call site above, so asking these tests of it
        // would ask a question the cartridge never asks. Once the latch has fired the two
        // bytes are equal and every arm below is a no-op, which is what "swapped once and
        // never back" means in code.
        if self.float_state == FLOAT_JUMPED && self.hold_gravity != self.release_gravity {
            // $B376 `ldy $9f` / `bpl`: the WHOLE-pixel part reaching zero is what ends the
            // hold, not the sign of the 16-bit force, and the difference is the frame at the
            // top of a jump where the force is -0.4 and pays nothing either way.
            let rising = (self.v_force >> 8) < 0;
            // $B37A: A down this frame AND down last, read as two bytes because they are.
            let held = press.jump && a_prev;
            // $B382-$B38B: `lda $0708 / sec / sbc $ce / cmp $0706`, one byte wide, and
            // $0706 has exactly one writer -- `lda #$01 / sta $0706` at take-off. So the
            // arm asks "has he risen at least ONE PIXEL since this jump started", and it
            // exists only to spare the take-off frame from cutting its own ascent. There is
            // no height cap behind it -- SMB-144 chased that one and found it was never
            // there. Truncating to a byte reproduces the 6502's compare, offset included:
            // our `y` and $00CE differ by a constant, which cannot change whether the two
            // low bytes are equal.
            let barely = self.take_off_y.wrapping_sub(self.y) as u8 == 0;
            if !rising || !(held || barely) {
                self.hold_gravity = self.release_gravity;
            }
        }

        // $B39B..$B3A3, on the wet jumped arm only.
        if self.is_swimming() && self.float_state == FLOAT_JUMPED && (self.y as u8) < 0x14 {
            self.hold_gravity = 0x18;
        }

        // $BFD8-$BFE2: the residue, and the carry it makes. The carry is kept as a value
        // because the 6502 keeps it as a flag and this function is where it is spent.
        let sum = u16::from(self.v_residue) + u16::from(self.v_force as u8);
        let carry = i16::try_from(sum >> 8).unwrap_or(1);
        self.v_residue = sum as u8;
        let pixels = i16::from((self.v_force >> 8) as i8).saturating_add(carry);

        // $BFF5-$C002: then the velocity, as one 16-bit add of an 8-bit gravity.
        self.v_force = self.v_force.wrapping_add(i16::from(self.hold_gravity));

        // $C004-$C015: the clamp, and note what it is not. `cmp $02` / `bmi` skips it for
        // every force whose whole part is under the cap -- the N flag answers for 0..3 as
        // well as for the negative bytes -- so it reads "whole >= 4 AND fraction >= $80",
        // and it zeroes the FRACTION of the force, not the residue under the position. That
        // is why terminal fall is 4.0 exactly and why a frame can still step five pixels.
        let whole = (self.v_force >> 8) as i8;
        if whole >= TERMINAL_PIXELS_PER_FRAME && self.v_force as u8 >= 0x80 {
            self.v_force = i32::from(TERMINAL_PIXELS_PER_FRAME)
                .saturating_mul(256)
                .try_into()
                .unwrap_or(self.v_force);
        }
        pixels
    }

    /// Whether a side probe at this X reads a wall.
    ///
    /// `east` picks which of the two offsets is being read.  The verdict comes from
    /// [`Ground::blocks_side`] and not from "is not air", because the picture this reads is
    /// a nametable and the cartridge's side test is a ring byte; see that method for why
    /// the two alphabets cannot stand in for each other.
    fn face_at(&self, x: u16, east: bool, row: i16) -> bool {
        let offset = if east { SIDE_X_OFF } else { SIDE_BACK_X_OFF };
        let pixel = i32::from(x) + i32::from(offset);
        let column = i16::try_from(pixel / 8).unwrap_or(i16::MAX);
        self.ground.blocks_side(column, row)
    }

    fn tile_feet_support(&self, feet: [Support; 2], bytes: [Option<u8>; 2]) -> Support {
        // $DD06-$DD18 selects the first nonzero byte before $DF9A and $DEBD
        // judge it. A refusing left byte therefore hides a solid right byte.
        // An unconfirmed zero or a ground with no tile encoding retains the
        // existing uncertainty/geometry fold.
        if self.side_law == SideLaw::RomRow {
            match bytes[0] {
                Some(0) if feet[0] == Support::Air => return feet[1],
                Some(byte) if byte != 0 => return feet[0],
                _ => {}
            }
        }
        feet[0].strongest(feet[1])
    }

    /// What holds him at this position when he is not arriving at it from above.
    ///
    /// The standing question, which is not the question [`land_or_fall`] asks. Two boxes
    /// sharing a pixel is all [`Floor::holds`] wants, so a car that has carried him for two
    /// hundred frames still carries him on the frame its own step would have put it one pixel
    /// outside the landing window; a body that asked [`Floor::catches`] here would be on the
    /// floor before its own feet were. Tiles are read at both foot columns exactly as the
    /// landing path reads them, so the two cannot drift apart.
    ///
    /// This is the one place `Unknown` is allowed to hold a body up, and it is load-bearing:
    /// [`TileMap::support`] answers `Unknown` past the last column it was ever drawn, and a
    /// walk-off test that folded that into `Air` would drop him through the edge of every
    /// unfinished map. `replay` and the camera-limit gym are the witnesses.
    fn support_under(&self, x: u16, feet_y: i16) -> Support {
        let row = carry_row(feet_y);
        let columns = FEET_X_OFFS.map(|off| foot_column(x, off));
        let feet = columns.map(|column| self.ground.support(column, row));
        let bytes = if self.side_law == SideLaw::RomRow {
            columns.map(|column| self.ground.probe_byte(column, row))
        } else {
            [None; 2]
        };
        let mut verdict = self.tile_feet_support(feet, bytes);
        for floor in &self.floors {
            verdict = verdict.strongest(support_of_surface(floor.holds(x, feet_y)));
        }
        verdict
    }

    /// Come down: sweep from the row his feet are on to the row they arrive at, and let the
    /// topmost thing that holds decide where he rests.
    ///
    /// Both foot columns are read at the cartridge's offsets. RomRow selects
    /// the first nonzero byte before judging support; a refusing left tile
    /// cannot be overridden by a solid right tile. Ground without tile bytes
    /// retains the union of its geometric support answers.
    ///
    /// Three things were wrong before SMB-140 and all three came from asking a single row. The
    /// row asked was the one he LEFT (`self.feet_y()`), so a ledge one row lower was never
    /// seen at all. On `Air` the frame wrote nothing, which discarded the `arriving_y` the
    /// caller had just computed and left him hanging over a pit for as long as anything
    /// watched - the old `the_sketch_hovers_over_a_pit_and_cannot_kill_him_there_yet` measured
    /// `y` frozen at 175 against a take-off of 176 for 110 frames with `in_control` still
    /// true. And the only landing it could decide was "flush with the row he left", which is a
    /// rule about the take-off and not about the ground.
    ///
    /// The sweep is what a falling body actually asks. Descent tops out at four pixels a frame
    /// ([`FALL_LADDER`]), so the range is one or two rows and never wide, and the topmost
    /// holding row wins because he meets it first. A cell decides a rest at its own top pixel,
    /// and that is not a snapped approximation: [`PLAYER_FEET_OFFSET_PIXELS`] documents
    /// `feet_y` as "$00CE to the top edge of the block the player stands on", so
    /// [`rest_feet_at_row`] is where the game says his feet are the entire time he is
    /// standing there. A surface that
    /// is not on a row boundary - a lift, whose Y byte is its own - decides its own pixel.
    ///
    /// `Unknown` does not stop a falling body, and the asymmetry with [`Sketch::support_under`]
    /// is deliberate and costs something. A body that is merely standing is held by anything
    /// that has not said no, because the picture is known incomplete and a search is not owed
    /// a verdict about ground nobody drew. A body that is FALLING is stopped only by something
    /// that says yes, because "solid here" is a claim about a place he is arriving at, and a
    /// rollout that lands on an unpainted cell has found a route through a map that does not
    /// exist yet. What a search should do instead is decline to search where the picture is
    /// `Unknown`, and that is the simulator's problem to solve, not a licence to guess here.
    fn land_or_fall(&mut self, arriving_y: i16) -> Option<Side> {
        if self.side_law == SideLaw::RomRow {
            self.head_probe(arriving_y);
            if self.head_ends_terrain() || self.foot_coin(arriving_y) {
                self.y = arriving_y;
                return None;
            }
        }
        let leaving_feet = self.feet_y();
        let arriving_feet = arriving_y + PLAYER_FEET_OFFSET_PIXELS;
        let native = self.side_law == SideLaw::RomRow;
        // $DD22 reads the updated force, and the feet probe samples only the
        // arriving row. A swept row can still name a floor he has passed.
        let rising = if native {
            byte_of(self.v_force) < 0
        } else {
            arriving_feet < leaving_feet
        };
        let from = carry_row(if native { arriving_feet } else { leaving_feet });
        let to = carry_row(arriving_feet).min(from + MAX_SWEEP_ROWS);

        // The pixel his feet come to rest at, and whether a painted cell rather than a live
        // surface chose it. `None` while nothing has said yes.
        let mut rests: Option<(i16, bool)> = None;
        let mut readings = Support::Air;
        // `--per-frame-support`: the rows this sweep ACTUALLY visited, each with the two bytes
        // and the two answers before the fold. Visited and not in-range is the distinction --
        // the loop breaks on the first `Solid`, so a ledge one row down is a row never looked
        // at, and a print that showed the whole range would claim an ask that never happened.
        //
        // The fold below is the same fold, in the same order, over the same two calls to
        // `support`; only the result is kept as well as folded. That matters because
        // `RingGround::support` carries land_veto counters, and a print that asked the map a
        // second time to get a byte would move those counters and stop being a print.
        let mut probed_rows: [Option<SupportRow>; MAX_SWEEP_ROWS as usize + 1] =
            [None; MAX_SWEEP_ROWS as usize + 1];
        let mut probed = 0usize;
        if !rising {
            for row in from..=to {
                let mut feet = [Support::Air; 2];
                let mut bytes = [None; 2];
                for (which, off) in FEET_X_OFFS.iter().enumerate() {
                    let column = foot_column(self.x, *off);
                    feet[which] = self.ground.support(column, row);
                    bytes[which] = self.ground.probe_byte(column, row);
                }
                let columns = self.tile_feet_support(feet, bytes);
                if probed < probed_rows.len() {
                    probed_rows[probed] = Some(SupportRow {
                        row,
                        bytes,
                        supports: feet,
                    });
                    probed += 1;
                }
                readings = readings.strongest(columns);
                if columns == Support::Solid {
                    rests = Some((rest_feet_at_row(row), true));
                    break;
                }
            }
        }

        // Every live surface, asked about the feet he is ARRIVING at. This is the question
        // [`Floor::catches`] was written for and could not yet be asked: SMB-139 found the
        // cartridge's three arms (boxes sharing a pixel, feet no more than
        // [`smb_model::frame::CATCH_BELOW_PIXELS`] under the surface's own top, and a body not
        // rising), and the corpus shows the catch happening to bodies that never jumped - 14 of
        // the 20 mounts in the ride tapes were preceded by `$001D == 2`.
        let mut surfaces = Support::Air;
        for floor in &self.floors {
            let answer = floor.catches(self.x, arriving_feet, rising);
            surfaces = surfaces.strongest(support_of_surface(answer));
            if answer == Some(true) && rests.is_none_or(|(best, _)| best > floor.surface_y) {
                // Topmost wins, tile or surface alike: a falling body meets the highest
                // thing first, and a car four pixels up is not beaten by a floor below it.
                rests = Some((floor.surface_y, false));
            }
        }
        let folded = readings.strongest(surfaces);
        self.last_support = folded;

        // The record of this frame's ask, written HERE so that both early returns leave a
        // complete one behind. `take_off_y` is read before the rest below can restate it, so
        // it is the height the frame started from and not the one it finished at.
        self.support_probe = Some(SupportProbe {
            arriving_y,
            take_off_y: self.take_off_y,
            feet_columns: [
                foot_column(self.x, FEET_X_OFFS[0]),
                foot_column(self.x, FEET_X_OFFS[1]),
            ],
            rows: probed_rows,
            rows_asked: probed,
            // The sweep is skipped whole while he is rising, which is a different fact from
            // visiting a range that came out empty; `rows_asked` alone cannot tell them apart.
            sweep_ran: !rising,
            folded,
            source: RestSource::Nothing,
            rest_y: None,
            snap_refused: false,
        });

        let Some((feet, painted)) = rests else {
            // Nothing said yes, so he goes where the fall law said. This is the sentence the
            // method existed to fail to write: `Air` used to leave `self.y` alone, and a body
            // with nothing under it kept its height and its `in_control` forever.
            self.y = arriving_y;
            // Small platforms can still catch a player anywhere below $D0.
            // The tile-map bottom is too high to end a fall or jump from them.
            if carry_row(arriving_feet) >= BELOW_THE_FIELD_ROW
                && !(self.small_platforms && (0..208).contains(&arriving_y))
            {
                self.in_control = false;
            }
            return None;
        };

        // $DD37 accepts a painted landing only at residues 0..4. Otherwise
        // $DD41 goes directly to the guarded shove with motion direction $45,
        // preserving the fall and bypassing the normal side probes.
        // Legacy keeps its optional gate-only experiment. Live floors use their
        // own catch law; the painted-cell chooser cannot stamp their height.
        if native && painted && self.spring_active() {
            self.y = arriving_y;
            self.grounded = true;
            self.float_state = FLOAT_GROUNDED;
            if let Some(probe) = self.support_probe.as_mut() {
                probe.rest_y = Some(arriving_y);
                probe.source = RestSource::Painted;
            }
            return None;
        }
        let snap = if native { painted } else { self.land_snap };
        if snap {
            let residue = arriving_y & 15;
            if residue >= LAND_SNAP_RESIDUE_LIMIT {
                self.y = arriving_y;
                if carry_row(arriving_feet) >= BELOW_THE_FIELD_ROW
                    && !(self.small_platforms && (0..208).contains(&arriving_y))
                {
                    self.in_control = false;
                }
                self.land_refused += 1;
                if let Some(probe) = self.support_probe.as_mut() {
                    probe.snap_refused = true;
                }
                return native.then_some(if self.sideways.facing == 1 {
                    Side::Right
                } else {
                    Side::Left
                });
            }
            self.land_snap_frames += 1;
        }

        // Back onto the row he left, he rests at the exact pixel he left it at. The two rules
        // agree whenever his feet sit on a row boundary, and this project's own reading of
        // `$00CE` says they do whenever he is standing; where that cannot be shown, this keeps
        // every landing the sketch already gets right byte for byte instead of making it earn
        // its place on the board again. A surface is exempt: its own top pixel is the answer
        // whether or not it happens to line up with a row.
        let rest_y = if painted
            && carry_row(feet) == carry_row(self.take_off_y + PLAYER_FEET_OFFSET_PIXELS)
        {
            self.take_off_y
        } else {
            feet - PLAYER_FEET_OFFSET_PIXELS
        };

        // $DD49 stamps the arriving byte, not a swept row or take-off height.
        // Preserve the old --land-snap arm for Legacy comparisons.
        let rest_y = if native && painted {
            arriving_y & !15
        } else if !native && self.land_snap {
            rest_y & !15
        } else {
            rest_y
        };
        if native && painted {
            let byte = probed_rows[..probed]
                .iter()
                .flatten()
                .last()
                .and_then(|r| r.bytes[0].filter(|&b| b != 0).or(r.bytes[1]));
            if let (Some(spring), Some(byte)) = (&mut self.springboards, byte)
                && let Some(gravity) = spring.touch(byte)
            {
                self.hold_gravity = gravity;
            }
        }
        self.y = rest_y;
        // The height the NEXT fall is measured from. Left at the old take-off, a body that
        // lands on a ledge one row down falls again as if it were still up there, because
        // every fall law here is stated from this field.
        self.take_off_y = rest_y;
        // The fall is over, and the force with it -- but NOT the residue.
        //
        // Read, not inferred. `$DD44-$DD5C` is the landing and it is short enough to quote:
        // `jsr $dec4`, then `lda #$f0 / and $ce / sta $ce`, which drops him onto a 16 px row
        // boundary, then ONE `lda #$00` feeding three stores -- `$9f`, `$0433`, `$0484` --
        // and a second one at `$1d`. The force is the pair `$009F:$0433`, so both halves are
        // zeroed here and a landing really does start the next fall from rest. That is the
        // ramp SMB-140 measured -- a body that walks off a ledge without ever having jumped
        // goes `0,0,0,1,2,2,3,3,4,4`, 140 of those starts on the record -- and a force left
        // at the 4.0 he arrived with would be `4,4,4,4` instead.
        //
        // The residue `$0416` is absent from that routine and from the one routine it calls.
        // `tools/smb-survey/rom/refs.py 0416` finds three literal writers in the whole
        // cartridge: `$b3d6` and `$bfdf`, which are the two movers' own position adds, and
        // `$b4a7`, which is take-off clearing it. Nothing zeroes it, so it survives a landing
        // on the cartridge and it survives one here.
        //
        // Which is load-bearing since SMB-246, and load-bearing in a direction that was
        // invisible before: the frames where the phase shows are exactly the falls that start
        // WITHOUT a jump, because a jump begins at `$b4a7` and zeroes the residue anyway. A
        // walk-off spends whatever the last landing left behind, and that phase decides which
        // frame the first whole pixel arrives on -- keeping it and throwing it away are 914
        // apart over the 1 095 frames RESIDUE-01 B.6b scored, on a law that had to be right on
        // every one of them.
        self.v_force = 0;
        self.grounded = true;
        self.hold_frames = 0;
        self.air_frames = 0;
        self.flight = None;
        self.float_state = FLOAT_GROUNDED; // $001D := 0; `$0416` survives, on purpose
        if let Some(probe) = self.support_probe.as_mut() {
            // Where the frame finally left him, AFTER the `--land-snap` stamp, because the
            // question the column exists for is how far the model moved him from where the fall
            // law put him: `arriving_y` and `rest_y` together answer it and neither alone does.
            probe.rest_y = Some(self.y);
            probe.source = if painted {
                RestSource::Painted
            } else {
                RestSource::Floor
            };
        }
        None
    }

    /// The reading a skill would get on this frame.
    ///
    /// This is the point of the module. The type is the one `Skill::look` returns, so a
    /// search that reads it here is reading what it will read on the cartridge, and a route
    /// found here is a claim about the game rather than a poem about a private model.
    pub fn look(&self) -> Situation {
        let row = self.row();
        let mut situation = Situation {
            x: self.x,
            row,
            grounded: self.grounded,
            in_control: self.in_control,
            ..Situation::default()
        };

        let near_column = (u32::from(self.x) + u32::from(BODY_WIDTH_PIXELS)) / 8;
        let mut gap: Option<Gap> = None;
        // The lookahead is the loop's own width, and it is measured in columns:
        // `MAX_GAP_PIXELS` of hole is as much as a jump may be asked to clear, and the
        // scan stops at the first cell without support, so the width only says how far
        // ahead it is willing to go looking. This loop used to break a second time, on
        // `column > REACH_COLUMNS * 8`, which compared a column index to a pixel count:
        // since `column` is `near_column + ahead` that test could never bound the look,
        // and it switched the whole scan off from absolute X 314 onward, so a body past
        // half-way across a long level had no hole in front of it no matter what the
        // ground said. SMB-112 measured the removal across 28 areas.
        for ahead in 0..i16::try_from(MAX_GAP_PIXELS / 8).unwrap_or(8) {
            let column = i16::try_from(near_column).unwrap_or(i16::MAX) + ahead;
            if self.ground.support(column, row) != Support::Solid {
                let far = (column + 1) as u16 * 8;
                gap = Some(Gap {
                    near_x: column as u16 * 8,
                    far_x: far,
                    row,
                    far_edge_seen: false,
                });
                break;
            }
        }
        situation.gap = gap;
        situation.landing_is_solid = self.ground.support(near_column as i16, row) == Support::Solid;

        let mut wall: Option<Wall> = None;
        for ahead in 0..REACH_COLUMNS {
            let column = i16::try_from(near_column).unwrap_or(i16::MAX) + ahead;
            if self.ground.support(column, row - 1) == Support::Solid
                || self.ground.support(column, row - 2) == Support::Solid
            {
                wall = Some(Wall {
                    x: column as u16 * 8,
                    rows: 1,
                });
                break;
            }
        }
        situation.wall = wall;

        situation.enemy_pixels = self
            .bodies
            .iter()
            .filter(|b| !b.is_stomped() && b.float & 0x20 == 0)
            .map(|b| i16::try_from(i32::from(b.x) - i32::from(self.x)).unwrap_or(i16::MAX))
            .filter(|d| *d >= 0)
            .min();
        situation
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ruler B in one assertion: a body seeded with [`BodyRuler::Own`] holds the slot's two Y
    /// bytes, and putting them back together returns the slot's own 16-bit row exactly. That is
    /// the whole claim of `--body-ruler own` -- nothing is gained or lost by the split, it is
    /// just no longer folded against somebody else's page -- and it is the one property of the
    /// flag that is true for every slot in every level, so it is the one worth a test.
    #[test]
    fn own_holds_the_two_bytes_and_their_sum_is_the_slots_own_row() {
        for slot_y in [0u16, 1, 255, 256, 447, 1_408, 3_072, u16::MAX] {
            let body = Body {
                y: i16::from(u8::try_from(slot_y & 0xFF).unwrap_or(u8::MAX)),
                y_page: (slot_y >> 8) as u8,
                ruler: BodyRuler::Own,
                ..Body::default()
            };
            assert_eq!(
                body.y_level(),
                i32::from(slot_y),
                "slot y {slot_y} split into {} + 256*{}",
                body.y,
                body.y_page,
            );
        }
    }

    /// The default arm has to be the published one, and this pins the two halves of that:
    /// a posed body arrives on `Fold`, and the word a caller parses defaults the same way.
    /// SMB-444's landing clause and SMB-434's fall law were both gated on the proposition that
    /// "off" is not a law with a name but the arithmetic that was already there.
    #[test]
    fn fold_is_the_default_and_the_two_words_are_the_only_two() {
        assert_eq!(Body::default().ruler, BodyRuler::Fold);
        assert_eq!(BodyRuler::default(), BodyRuler::Fold);
        assert_eq!(BodyRuler::from_word("fold").unwrap(), BodyRuler::Fold);
        assert_eq!(BodyRuler::from_word("own").unwrap(), BodyRuler::Own);
        // A third word is an error, never a silent default: a leg whose flag was mistyped has
        // to fail loudly rather than run the published ruler and report the other arm's numbers.
        assert!(BodyRuler::from_word("leves").is_err());
        assert_eq!(BodyRuler::Fold.word(), "fold");
        assert_eq!(BodyRuler::Own.word(), "own");
    }

    /// The hard constraint of BODY-RULER-01, in the place it can actually be tested.
    ///
    /// `--body-ruler` may move [`Body::y`]; it may NOT move the ask gate of
    /// [`Sketch::object_ahead_turn`], whose first act is `if body.y_page != 0 { return None }`.
    /// That is TURN-PAGE-01's territory and it is not GO. The gate reads `y_page` and
    /// `ahead_offsets(facing)` and nothing else, so the two rulers cannot move it -- but a leg
    /// cannot show that either: on the two legs tried (`--object-turn --body-slot` on 7-1 and on
    /// 1-1's K40/N0) the footer's ask count was 0 on BOTH arms, and 0 equals 0 without proving
    /// anything. So the invariant is pinned here instead, across every Y the two rulers can
    /// produce for one slot and both facings the ROM knows.
    #[test]
    fn a_ruler_cannot_move_the_turn_laws_ask_gate() {
        let sk = Sketch::new(PipeAt40);
        // One slot on page 1 with its low byte at 191, seen by each ruler: `own` keeps 191 and
        // page 1; `fold` against a player two pages down lands on -65 and STILL keeps page 1.
        // The pair differs only in `y`, which is the whole difference between the arms.
        for (slot_y, player_page) in [(447u16, 2u8), (447, 0), (1_408, 1), (91, 1), (255, 3)] {
            let own = i16::from(u8::try_from(slot_y & 0xFF).unwrap_or(u8::MAX));
            let fold =
                i16::try_from(i32::from(slot_y) - i32::from(player_page) * 256).unwrap_or(i16::MAX);
            for facing in [1u8, 2] {
                for page in [0u8, 1, 2, 3] {
                    let mk = |y: i16| Body {
                        kind: Some(0x06),
                        x: 320,
                        y,
                        y_page: page,
                        facing,
                        ..Body::default()
                    };
                    let a = sk.object_ahead_turn(0x06, &mk(fold));
                    let b = sk.object_ahead_turn(0x06, &mk(own));
                    assert_eq!(
                        a.is_some(),
                        b.is_some(),
                        "slot y {slot_y} vs player page {player_page}: fold y {fold} and own y \
                         {own} at page {page} facing {facing} must AGREE about whether the turn                          law is asked at all",
                    );
                    // The gate's own direction, spelled out: any page but zero is a refusal on
                    // both arms, which is why SMB-456's footer counted 370 seeded frames and 0
                    // asks.
                    assert_eq!(
                        a.is_some(),
                        page == 0,
                        "page {page} answers on neither arm but zero: SMB-456 read 370 seeded frames and 0 asks",
                    );
                }
            }
        }
    }

    /// Every published cell of both tables survives the round trip, at the holds the
    /// document read them at. This test is not proof that the sketch is right about a jump;
    /// it is proof that the sketch has not quietly become something else.
    #[test]
    fn the_two_published_tables_survive_the_round_trip() {
        for regime in [Regime::Standing, Regime::Walking, Regime::Running] {
            for (at, hold) in HOLDS.iter().enumerate() {
                let flight = Flight::measure(regime, *hold);
                assert_eq!(
                    flight.rise_pixels,
                    RISE_PX[regime.row()][at],
                    "{regime:?} hold {hold} rise"
                );
                assert_eq!(
                    flight.air_frames,
                    AIR_F[regime.row()][at],
                    "{regime:?} hold {hold} air"
                );
            }
        }
    }

    /// The library's two jumps are the running row of the table at the holds it chose: 75 px
    /// and 46 frames at hold 20, 39 px and 25 frames at hold 4. Reading between the published
    /// columns linearly is what costs the difference, and the residual is the finding: the
    /// air column is not straight between its neighbours, so a sketch that wants a frame
    /// exact has to carry the columns dense rather than interpolate them.
    #[test]
    fn the_librarys_two_jumps_are_the_running_row() {
        let long = Flight::measure(Regime::Running, 20);
        assert!(
            long.rise_pixels
                .abs_diff(crate::skills::LONG_JUMP.rise_pixels)
                <= 1,
            "rise {} against the library's 75",
            long.rise_pixels
        );
        assert!(
            long.air_frames
                .abs_diff(crate::skills::LONG_JUMP.air_frames)
                <= 2,
            "air {} against the library's 46",
            long.air_frames
        );
        let hop = Flight::measure(Regime::Running, 4);
        assert_eq!(hop.rise_pixels, crate::skills::HOP.rise_pixels);
        assert_eq!(hop.air_frames, crate::skills::HOP.air_frames);
    }

    /// Stomp and harm both write -4. Their input is the force before that verdict, after
    /// terrain has run, rather than the byte a frame-end trace sees after the contact.
    #[test]
    fn contact_uses_the_force_before_the_verdict_writes_it() {
        assert_eq!(contact(166, 4, 184, 10), Contact::Stomp);
        assert_eq!(contact(166, -4, 184, 10), Contact::Harm);
        assert_eq!(
            contact(166, 0, 184, 10),
            Contact::Harm,
            "level is not a stomp"
        );
    }

    /// The pinned gap-10 census uses post-terrain force. Its descending y=176 specimen
    /// landed: $DD52 cleared the written +4 before $D8F9 read it (SMB-463).
    #[test]
    fn the_pinned_census_uses_the_force_after_terrain() {
        let descending: &[(i16, i8, Contact)] = &[
            (165, 4, Contact::Nothing),
            (166, 4, Contact::Stomp),
            (167, 4, Contact::Stomp),
            (168, 4, Contact::Stomp),
            (169, 4, Contact::Stomp),
            (170, 4, Contact::Stomp),
            (171, 4, Contact::Stomp),
            (172, 4, Contact::Stomp),
            (173, 4, Contact::Stomp),
            (176, 0, Contact::Harm),
            (188, 4, Contact::Nothing),
        ];
        let rising: &[(i16, i8, Contact)] = &[
            (166, -4, Contact::Harm),
            (167, -4, Contact::Harm),
            (168, -4, Contact::Harm),
            (169, -4, Contact::Harm),
            (170, -4, Contact::Harm),
            (171, -4, Contact::Harm),
            (172, -4, Contact::Harm),
            (176, -4, Contact::Harm),
        ];
        for (mario_y, force, want) in descending.iter().chain(rising.iter()) {
            assert_eq!(
                contact(*mario_y, *force, 184, 10),
                *want,
                "mario_y {mario_y} with post-terrain force {force}"
            );
        }
    }

    /// The box is symmetric and it is one pixel thin: kill at every gap from -10 to 10 and
    /// nothing at 11 in either direction, measured with both bodies pinned so nothing moves.
    #[test]
    fn the_box_is_symmetric_and_one_pixel_thin() {
        for gap in -KILL_BOX_PIXELS..=KILL_BOX_PIXELS {
            assert_ne!(
                contact(166, 4, 184, gap),
                Contact::Nothing,
                "gap {gap} should decide"
            );
        }
        assert_eq!(contact(166, 4, 184, 11), Contact::Nothing);
        assert_eq!(contact(166, 4, 184, -11), Contact::Nothing);
    }

    /// A lift is a floor the map cannot draw. The picture here is all air, so the reading a
    /// skill gets says nothing is under him, and the world still says something is holding
    /// him. That gap between the two answers is the thing that has cost the most frames, and
    /// a model with only `Solid` and `Air` in it cannot even state it.
    #[test]
    fn a_lift_is_a_floor_the_picture_cannot_draw() {
        let air = TileMap {
            tiles: vec![0x24; 64 * 32],
            columns: 64,
            empty: 0x24,
        };
        let mut world = Sketch::new(air);
        world.x = 435;
        world.y = 176;
        world.take_off_y = 176;
        world.floors.push(Floor {
            x: 435,
            surface_y: 208,
            dx: 0,
            dy: 0,
            car: None,
            box_row: 5,
            source: FloorSource::Lift(0x25),
        });
        let seen = world.look();
        assert!(!seen.landing_is_solid, "the picture must stay air");
        // Row 25 and not 26: the feet row carries the 8 px top crop, so dividing the
        // feet pixel by 8 would be one row too low. Getting that wrong by one row is
        // how a reading starts answering about a row he is not standing on.
        assert_eq!(world.row(), 25, "the lift sits on row 25");
        assert_eq!(world.ground.support(54, 25), Support::Air);
        assert_eq!(
            world.ground.support(64, 25),
            Support::Unknown,
            "off the right edge of the picture is not air"
        );
        assert_eq!(
            world.floors[0].holds(world.x, world.feet_y()),
            Some(true),
            "the lift must still hold him"
        );
    }

    /// A surface that runs west carries him west, and the surface travels too.
    ///
    /// `Floor::dx` is documented east-positive, and `$28`, the horizontal car, is spawned
    /// with a signed velocity (SMB-129), so a west-running lift happens in real levels.
    /// The rider law took `dx.unsigned_abs()`, which carried a rider *into* the wall the
    /// lift was moving away from, and the lift test above runs at `dx: 0`, which is the
    /// only value that cannot tell the two laws apart. Nothing advanced the surface at
    /// all, so even with the sign right, a ride of more than a few frames slid him off
    /// the end of a platform that had not moved. Both are fixed here because both are
    /// needed to state a ride: he moves by the signed delta, and so does the floor.
    #[test]
    fn a_west_running_lift_carries_him_west_and_the_surface_travels() {
        let air = TileMap {
            tiles: vec![0x24; 64 * 32],
            columns: 64,
            empty: 0x24,
        };
        let mut world = Sketch::new(air);
        world.x = 435;
        world.y = 176;
        world.take_off_y = 176;
        world.grounded = true;
        world.floors.push(Floor {
            x: 403,
            surface_y: 208,
            dx: -1,
            dy: 0,
            car: None,
            box_row: 6,
            source: FloorSource::Lift(0x28),
        });
        for _ in 0..4 {
            let _ = world.step(Press::REST);
        }
        assert_eq!(world.x, 431, "four frames at one pixel a frame, westward");
        assert_eq!(world.floors[0].x, 399, "the surface travelled with him");
        assert_eq!(
            world.floors[0].holds(world.x, world.feet_y()),
            Some(true),
            "and he is still standing on it"
        );
        assert!(world.grounded, "a ride is standing, not falling");
    }

    /// A descending surface keeps holding him, because he is carried by its `dy` and not
    /// left to rediscover it. Two things about the old version of this test were wrong at
    /// once. Its anchor, `dx = -32`, was two pixels outside the window a `$25` really
    /// carries over (`[-29, +13]`, from row 5 and his own row 1), so it passed only
    /// because `carries` measured the car as 48 px wide when the byte `$049A+n` says 32;
    /// and its "two pixels of slack" was a Y tolerance that a real box does not have - the
    /// car's top is held by the window `[feet - 25, feet]`, and a step of three px a frame
    /// stays inside it from either end. The order that keeps him stuck - test where the
    /// surface was, then advance it - is unchanged, because SMB-137 measured that order
    /// and it survives the law that replaced the one it was reasoned about.
    #[test]
    fn a_lift_faster_than_the_slack_still_holds_him() {
        let air = TileMap {
            tiles: vec![0x24; 64 * 32],
            columns: 64,
            empty: 0x24,
        };
        let mut world = Sketch::new(air);
        world.x = 435;
        world.y = 176;
        world.take_off_y = 176;
        world.grounded = true;
        world.floors.push(Floor {
            x: 419,
            surface_y: 208,
            dx: 0,
            dy: 3,
            car: None,
            box_row: 5,
            source: FloorSource::Lift(0x25),
        });
        for _ in 0..4 {
            let _ = world.step(Press::REST);
        }
        assert_eq!(world.feet_y(), 220, "he came down with it, 12 px");
        assert_eq!(world.floors[0].surface_y, 220, "and it came down with him");
        assert!(world.grounded, "a descending ride is still standing");
    }

    /// The two arms of the catch law pulled apart on one anchor, because they disagree on a
    /// whole band of frames and the band is where a planner picks a landing spot.
    ///
    /// Row 5 is 32 x 13 and his own row 1 reaches 12 px above his feet, so the boxes overlap
    /// from 12 px above a car's top to 13 px below it - 25 px of overlap in which the
    /// cartridge catches on only 6 of them. `holds` is the arm a *rider* is kept inside,
    /// which is what a recorded ride can witness; `catches` is the arm a *falling* body needs,
    /// and SMB-139 read it (`$DBD6`'s `CMP #$06`) rather than measuring it.
    #[test]
    fn a_surface_catches_on_six_pixels_of_the_twenty_five_it_overlaps() {
        let surface = Floor {
            x: 400,
            surface_y: 208,
            dx: 0,
            dy: 0,
            car: None,
            box_row: 5,
            source: FloorSource::Lift(0x25),
        };
        assert_eq!(
            surface.catches(395, 208, false),
            Some(true),
            "feet on the car's own top: the closed end, and the frame every ride SMB-138 saw"
        );
        assert_eq!(
            surface.catches(395, 213, false),
            Some(true),
            "5 px below is `CMP #$06` with the carry still clear"
        );
        assert_eq!(
            surface.catches(395, 214, false),
            Some(false),
            "6 px below is `$DBF5`: the boxes overlap and he falls past anyway"
        );
        assert_eq!(
            surface.holds(395, 214),
            Some(true),
            "which is the 19 px band where the keep-arm alone would have caught him - SMB-137's\
             symmetric two-pixel slack sat in the middle of it"
        );
        assert_eq!(
            surface.catches(395, 208, true),
            Some(false),
            "and no gap at all is offered to a body whose velocity byte is negative"
        );
    }

    /// A body walks the way its `dx` says. A Goomba travels west, so `dx: -2` is the
    /// ordinary case rather than the odd one, and the mover took the absolute value of
    /// it: every westward animal in the sketch walked east.
    #[test]
    fn a_body_walks_the_way_its_dx_says() {
        let air = TileMap {
            tiles: vec![0x24; 64 * 32],
            columns: 64,
            empty: 0x24,
        };
        let mut world = Sketch::new(air);
        world.x = 435;
        world.y = 176;
        world.take_off_y = 176;
        world.grounded = true;
        world.bodies.push(Body {
            kind: Some(0),
            x: 600,
            y: 176,
            float: 0,
            dx: -2,
            lethal: Some(false),
            // The same two pixels west the `dx` names, in the unit the mover reads: $E0 is
            // -2 px a frame with no sub-pixel left over, so the walk is flat at -2.
            motion: 0xE0,
            ..Body::default()
        });
        let _ = world.step(Press::REST);
        assert_eq!(world.bodies[0].x, 598, "two pixels west, not east");
    }

    /// Four pixels per frame down in open air. After the player's motion, the goomba is
    /// fourteen pixels below him and five pixels east, inside the contact window.
    fn falling_on_a_goomba() -> Sketch<TileMap> {
        let air = TileMap {
            tiles: vec![0x24; 64 * 32],
            columns: 64,
            empty: 0x24,
        };
        let mut world = Sketch::new(air);
        world.x = 600;
        world.y = 162;
        world.grounded = false;
        world.v_speed = 4;
        world.prev_v_speed = 4;
        // A coherent fall rather than a posed one: terminal velocity as the MOVER reaches
        // it. `$009F:$0433 = $0400` is four whole pixels and no fraction, with the residue
        // zero, so the first frame pays exactly four and not the five a wrapped carry buys
        // (`$C004-$C015` clamps the force there and lets the carry stand). `v_speed` reads 4
        // because that is the delta the frame before this one measured. The gravity pair stays
        // at the boot `$28` the constructor seeds: this fall is already at the cap, so what
        // the pair adds afterwards cannot move the one frame these tests ask about.
        world.air_frames = 9;
        world.take_off_y = 147;
        world.v_force = 0x0400;
        world.bodies.push(Body {
            kind: Some(0x06),
            x: 605,
            y: 180,
            float: 0,
            dx: -2,
            lethal: Some(true),
            // $E0 and not the $F8 a recorded walker carries: this fixture is a two-pixel-a-
            // frame Goomba, and the rate byte is what the law now reads.
            motion: 0xE0,
            ..Body::default()
        });
        world
    }

    /// `$D853` is the contact routine's only entry and its first act returns on an odd
    /// `$0009` (SMB-181), so an odd frame asks nothing of the rule: no stomp, no harm.
    /// Everything else about the frame stands, because the movers are dispatched from
    /// their own table and never pass that gate -- the body walks its two pixels west on
    /// the frame that refuses to judge it. SMB-183 counted the recorded stomps: nine, all
    /// on even `$0009`. A sketch with no seeded phase has nothing to gate on and decides
    /// every frame, which is what every test written before this one assumed.
    #[test]
    fn contact_is_verdicted_on_even_frames_only() {
        let mut odd = falling_on_a_goomba();
        odd.frame_counter = Some(3);
        assert_eq!(
            odd.step(Press::REST),
            Contact::Nothing,
            "frame 3 is odd, and $D853 returns before $E325"
        );
        assert_eq!(
            odd.bodies[0].float, 0,
            "so nothing marks the goomba stomped"
        );
        assert_eq!(odd.bodies[0].x, 603, "and it walked its two pixels anyway");
        assert_eq!(
            odd.frame_counter,
            Some(4),
            "and the byte walked with the clock"
        );

        let mut even = falling_on_a_goomba();
        even.frame_counter = Some(4);
        assert_eq!(
            even.step(Press::REST),
            Contact::Stomp,
            "and here it decides"
        );
        assert_eq!(even.bodies[0].float, Body::FLOAT_STOMPED);

        let mut unseeded = falling_on_a_goomba();
        assert_eq!(unseeded.frame_counter, None, "Sketch::new knows no phase");
        assert_eq!(
            unseeded.step(Press::REST),
            Contact::Stomp,
            "so it abstains from abstaining"
        );
        assert_eq!(unseeded.frame_counter, None, "and the byte stays unknown");
    }

    #[test]
    fn landing_contacts_use_the_force_after_terrain() {
        for (floor, expected) in [(true, Contact::Harm), (false, Contact::Stomp)] {
            let ground = move |_: i16, row: i16| {
                if floor && row >= 25 {
                    Support::Solid
                } else {
                    Support::Air
                }
            };
            let mut world = Sketch::new(ground);
            world.x = 804;
            world.y = 173;
            world.h_speed = 40;
            world.sub_x = 8;
            world.v_speed = 4;
            world.v_force = 0x0400;
            world.in_control = true;
            world.frame_counter = Some(10);
            world.trace_contact(true);
            world.bodies.push(Body {
                slot: 2,
                kind: Some(0x06),
                x: 813,
                y: 184,
                motion: 0xf8,
                remainder: 128,
                ..Body::default()
            });

            let actual = world.step(Press::RUN_EAST);
            assert_eq!(
                (world.x, world.y, world.grounded),
                (807, if floor { 176 } else { 177 }, floor)
            );
            assert_eq!(
                actual, expected,
                "floor={floor}: landing clears the force before enemy contact; falling does not"
            );
            assert_eq!(world.contact_asks()[0].force, if floor { 0 } else { 4 });
        }
    }

    /// The record `replay --contact-ask` prints, pinned to the two ways it could be wrong.
    ///
    /// One: it could be recomputed after the frame, which is the defect SMB-581 measured on
    /// `--contact-probe` (a verdict printed for a frame the model did not decide it on). The
    /// fixture moves the goomba two pixels west and moves him down, so a post-frame reading
    /// cannot produce the gap and depth asserted here -- only the values the law was handed can.
    /// Two: it could outlive its frame, which would print last frame's refusal as this frame's
    /// ask -- the same confusion, one frame later.
    #[test]
    fn contact_record_captures_the_ask_the_law_actually_saw() {
        let mut odd = falling_on_a_goomba();
        odd.frame_counter = Some(3);
        odd.trace_contact(true);
        assert_eq!(odd.step(Press::REST), Contact::Nothing);
        let asks = odd.contact_asks();
        assert_eq!(asks.len(), 1, "one body, one row");
        assert_eq!(
            asks[0].skip,
            Some(AskSkip::Parity),
            "an odd frame refuses, and the row says so rather than printing `nothing`"
        );
        assert_eq!(
            (asks[0].gap, asks[0].depth, asks[0].force),
            (5, 14, 4),
            "contact sees the player after descent and the enemy before its movement"
        );
        assert_eq!((asks[0].player_x, asks[0].player_y), (600, 166));
        assert_eq!(
            (odd.bodies[0].x, odd.bodies[0].y, odd.y),
            (603, 180, 166),
            "which is NOT where the frame left them"
        );

        // The next frame clears the record and writes its own answer.  An even frame is the one
        // the ROM's contact routine runs on, and here that answer is the stomp itself -- so the
        // row must carry the verdict the frame returned, not a `nothing` borrowed from the
        // refusal that preceded it.
        assert_eq!(odd.step(Press::REST), Contact::Stomp);
        let asks = odd.contact_asks();
        assert_eq!(asks.len(), 1, "the frame before left no row behind");
        assert_eq!(asks[0].skip, None, "frame 4 is even, so the law ran");
        assert_eq!(
            asks[0].verdict,
            Contact::Stomp,
            "the row says what the frame said; a record that lagged one frame would print Nothing"
        );

        let mut corpse = falling_on_a_goomba();
        corpse.frame_counter = Some(4);
        corpse.trace_contact(true);
        corpse.bodies[0].float = Body::FLOAT_STOMPED;
        corpse.step(Press::REST);
        let asks = corpse.contact_asks();
        assert_eq!(asks.len(), 1, "a corpse is still on the list");
        assert_eq!(
            asks[0].skip,
            Some(AskSkip::Corpse),
            "and the loop passes it by without judging it"
        );

        let mut untraced = falling_on_a_goomba();
        untraced.frame_counter = Some(4);
        assert_eq!(untraced.step(Press::REST), Contact::Stomp);
        assert!(
            untraced.contact_asks().is_empty(),
            "and with the record disarmed -- every rollout, plan and search node in the crate -- \
             nothing was written and nothing was decided differently"
        );
    }

    /// The frame that ended the archived take of record: a wall held him and a body walked
    /// into him, and no quantity in the cartridge's view joined those two facts. Here one
    /// reading carries both, and the same body is simultaneously in the box and on the ruler.
    #[test]
    fn one_reading_holds_the_wall_and_the_body_together() {
        let wall_ahead = |column: i16, row: i16| {
            if column >= 40 && (24..=27).contains(&row) {
                Support::Solid
            } else {
                Support::Air
            }
        };
        let mut world = Sketch::new(wall_ahead);
        world.x = 306;
        world.y = 176;
        world.take_off_y = 176;
        world.bodies.push(Body {
            kind: Some(0),
            x: 307,
            y: 176,
            float: 0,
            dx: -2,
            lethal: None,
            motion: 0xE0,
            ..Body::default()
        });
        let seen = world.look();
        assert!(seen.wall.is_some(), "the wall is in the reading");
        assert_eq!(seen.enemy_pixels, Some(1), "and so is the body");
        assert_eq!(
            world.step(Press::REST),
            Contact::Harm,
            "trapped is one fact, not two channels"
        );
    }

    /// The release law, which is the only horizontal law that is exact: 56 frames at
    /// take-off speed 25 carries 87 px where the law says 87.5, and nothing in the game
    /// carries a small Mario further than 140 px.
    #[test]
    fn the_released_law_predicts_the_measured_arcs() {
        assert_eq!(Flight::released_carry_pixels(25, 56), 87);
        assert_eq!(
            u16::try_from(Flight::released_carry_pixels(
                MAX_SPEED,
                AIR_F[2][HOLDS.len() - 1]
            ))
            .unwrap(),
            MAX_CARRY_PIXELS
        );
    }

    /// The two ladders do not close, and the sketch says so with a number instead of
    /// absorbing it. Across all 33 published cells the leftover at the top of a jump is
    /// between zero and four frames.
    #[test]
    fn the_frames_nobody_explains_are_reported() {
        for regime in [Regime::Standing, Regime::Walking, Regime::Running] {
            for hold in HOLDS {
                let flight = Flight::measure(regime, hold);
                assert!(
                    (-1..=6).contains(&flight.unaccounted_frames),
                    "{regime:?} hold {hold} leaves {} frames unexplained",
                    flight.unaccounted_frames
                );
                if hold >= SATURATING_HOLD {
                    assert!(
                        (3..=4).contains(&flight.unaccounted_frames),
                        "{regime:?} hold {hold} settles at {}, not 3 or 4",
                        flight.unaccounted_frames
                    );
                }
            }
        }
    }

    /// More A never buys less height, and past the saturation point it buys nothing at all.
    #[test]
    fn a_longer_hold_never_buys_less() {
        for regime in [Regime::Standing, Regime::Walking, Regime::Running] {
            let mut previous = 0u16;
            for hold in 1..=SATURATING_HOLD {
                let rise = Flight::rise_at_hold(regime, hold);
                assert!(rise >= previous, "{regime:?} went backwards at hold {hold}");
                previous = rise;
            }
            assert_eq!(
                Flight::rise_at_hold(regime, SATURATING_HOLD),
                RISE_PX[regime.row()][HOLDS.len() - 1]
            );
        }
    }

    /// The release rule, measured twice: released at frame 23 of a standing jump the ascent
    /// is 25 frames, and released at frame 5 it is 12. The two published samples disagree
    /// with a quarter-rung rule by at most one frame, which is the envelope's own tolerance.
    #[test]
    fn the_release_cut_lands_within_one_frame_of_both_samples() {
        assert!(Regime::Standing.ascent_frames_at(23).abs_diff(25) <= 1);
        assert!(Regime::Standing.ascent_frames_at(5).abs_diff(12) <= 1);
        assert_eq!(
            Regime::Standing.ascent_frames_at(40),
            Regime::Standing.apex_frames()
        );
    }

    /// `--per-frame-support` prints a RECORD, so the record has to be the ask the law made and
    /// not a second ask taken for the printer. The three properties the column is sold on, held
    /// here instead of argued in a comment: a falling frame records, the printed fold IS the
    /// fold the law used, and a rest names who chose it.
    #[test]
    fn the_support_record_is_the_ask_the_ground_test_made() {
        let mut world = Sketch::new(FloorEverywhere);
        world.grounded = false;
        world.x = 40;
        world.y = 100;
        world.take_off_y = 100;
        world.v_force = 4 << 8;
        world.land_or_fall(116);

        let probe = world
            .support_probe
            .expect("a falling frame reached the test");
        assert_eq!(probe.arriving_y, 116, "the pixel the fall law put him at");
        assert_eq!(
            probe.take_off_y, 100,
            "the height the FRAME started from, not the one it finished at: `land_or_fall` \
             restates `take_off_y`, so a record filled after the stamp would print the wrong one"
        );
        assert!(probe.sweep_ran, "he was descending, so the sweep ran");
        assert_eq!(
            probe.folded, world.last_support,
            "one fold, printed twice -- not two folds that can drift"
        );
        assert_eq!(
            probe.source,
            RestSource::Painted,
            "a cell decided this rest"
        );
        assert_eq!(probe.rest_y, Some(world.y), "and this is where he was left");
        assert!(
            probe.rows_asked >= 1,
            "a descending frame visits at least the row it left"
        );
        assert!(
            probe.rows[..probe.rows_asked]
                .iter()
                .all(|row| row.is_some()),
            "the recorded rows are a run from the front, never a hole"
        );
    }

    /// A map that answers from no byte at all prints `-` and NOT `00`.
    ///
    /// The one place a print like this goes wrong quietly: an unanswered probe and a probe that
    /// answered "empty ground" are different facts, and if `Ground::probe_byte`'s default ever
    /// grew a `Some(0)` the column would start claiming it had looked at a `$00` cell. Paired
    /// with a real `Solid` so the two halves are seen together -- air everywhere, so the sweep
    /// runs its whole clamped range and nothing restS.
    #[test]
    fn a_map_with_no_byte_answers_nothing_and_not_zero() {
        let mut world = Sketch::new(|_column: i16, _row: i16| Support::Air);
        world.grounded = false;
        world.x = 40;
        world.y = 100;
        world.take_off_y = 100;
        world.v_force = 40 << 8;
        world.land_or_fall(180);

        let probe = world.support_probe.expect("a fall always reaches the test");
        assert!(!probe.sweep_ran || probe.rows_asked >= 1);
        assert_eq!(probe.folded, Support::Air, "nothing anywhere said yes");
        assert_eq!(probe.source, RestSource::Nothing, "so nothing chose a rest");
        assert_eq!(probe.rest_y, None, "and he was not stood up");
        for row in probe.rows[..probe.rows_asked].iter().flatten() {
            assert_eq!(
                row.bytes,
                [None, None],
                "a closure map has no byte; printing `$00` here would be an invented reading"
            );
            assert_eq!(row.supports, [Support::Air, Support::Air]);
        }
    }

    /// `rows` is a fixed array, and the only thing making it big enough is the clamp on `to` in
    /// `land_or_fall`. Held as a test because a print that silently dropped a visited row is
    /// indistinguishable, on the page, from a sweep that never visited it -- which is the exact
    /// distinction the column exists to make. A 10-row drop therefore ASKS five and says five.
    #[test]
    fn the_sweep_cannot_record_more_rows_than_the_array_holds() {
        assert_eq!(MAX_SWEEP_ROWS as usize + 1, 5, "the array's bound");
        let mut world = Sketch::new(|_column: i16, _row: i16| Support::Air);
        world.grounded = false;
        world.x = 40;
        world.y = 20;
        world.take_off_y = 20;
        world.v_force = 160 << 8;
        world.land_or_fall(180);

        let probe = world.support_probe.expect("a fall always reaches the test");
        assert!(
            probe.rows_asked <= probe.rows.len(),
            "a record that overflowed its own array would drop rows in silence"
        );
        assert_eq!(
            probe.rows_asked,
            MAX_SWEEP_ROWS as usize + 1,
            "a ten-row drop asks the clamped five, which is the law's behaviour and now the \
             print's too: the clamp is not a gap in the record"
        );
        assert!(
            probe.rows[probe.rows_asked..]
                .iter()
                .all(|row| row.is_none()),
            "the unused tail stays empty rather than carrying a previous frame's rows"
        );
    }

    /// A stepped frame never prints the frame behind it.
    ///
    /// `Sketch::step` clears the record before it runs, so a rising frame -- the branch that
    /// writes `self.y` and asks the ground nothing -- cannot inherit one. Tested with a sentinel
    /// rather than by naming the branch, because the branch is `land_or_fall`'s business and
    /// `step`'s order is what a reader of `untested` is actually relying on: if a sentinel can
    /// survive a `step`, `untested` is a lie and SMB-495's CLIMBING class is being read as air.
    #[test]
    fn a_stepped_frame_never_prints_the_frame_behind_it() {
        let sentinel = SupportProbe {
            arriving_y: 9_999,
            take_off_y: 9_999,
            feet_columns: [9_999, 9_999],
            rows: [None; MAX_SWEEP_ROWS as usize + 1],
            rows_asked: 0,
            sweep_ran: true,
            folded: Support::Solid,
            source: RestSource::Painted,
            rest_y: Some(9_999),
            snap_refused: true,
        };
        for (press, label) in [
            (Press::REST, "no press"),
            (Press::RUN_EAST, "running east"),
            (Press::JUMP_EAST, "held A, east"),
        ] {
            let mut world = Sketch::new(FloorEverywhere);
            world.grounded = false;
            // `$001D == $01` is what selects the arm with the `next >= self.y` guard, the one
            // arm in the file that writes `self.y` without asking the ground. Without this byte
            // the OTHER arm runs, calls `land_or_fall` even while rising, and overwrites the
            // sentinel on its own -- which is exactly the fixture that made an earlier draft of
            // this test pass for no reason. It was kept only because removing the clear from
            // `step` makes it fail; that is the check, and it is the reason the byte is here.
            world.float_state = FLOAT_JUMPED;
            world.x = 40;
            world.y = 140;
            world.take_off_y = 176;
            world.v_force = -(4 << 8); // still climbing
            world.support_probe = Some(sentinel);
            world.step(press);
            assert!(
                world.support_probe.is_none_or(|p| p.arriving_y != 9_999),
                "{label}: the sentinel survived a step, so `untested` would be printing \
                 another frame's ask"
            );
        }
    }

    /// The header token's vocabulary, tested here rather than in a script, because the token's
    /// whole claim is that two binaries cannot spell it two ways: `cadence` and `replay` each
    /// call this one function, so what the token can say is fixed once, next to the trait that
    /// decides it. SMB-499's gap was an instrument nobody could name; a token that guessed
    /// would reopen it, which is why `unknown` has its own assertion and is not merely a default.
    #[test]
    fn the_ground_channel_names_the_alphabet_and_nothing_else() {
        // The PPU-pattern alphabet, judged by the learned load-bearing set: `replay --atlas`.
        assert_eq!(ground_channel_token::<TileMap>(), "ground=tile");
        // A function-backed map -- a ledger, a fabricated level, `replay --flat`'s synthetic
        // floor -- answers from neither cartridge alphabet and says so.
        assert_eq!(
            ground_channel_token::<fn(i16, i16) -> Support>(),
            "ground=unknown"
        );
        // The shape a reader greps for: one token, lower-case, its own word.
        assert!(ground_channel_token::<TileMap>().starts_with("ground="));
    }

    /// Ground that holds him anywhere, for tests about the byte rather than the picture.
    ///
    /// A half plane and not a solid: row 3 is where the feet of a body at Y 0 come to rest,
    /// `(0 + 32 - 8) / 8`, and everything below it is ground. Answering `Solid` for every
    /// cell asked nothing of a model that only ever looked under him, and is an infinite
    /// wall from the frame the sideways probe is read on.
    struct FloorEverywhere;

    impl Ground for FloorEverywhere {
        fn support(&self, _column: i16, row: i16) -> Support {
            if row >= 3 {
                Support::Solid
            } else {
                Support::Air
            }
        }
    }

    /// A map that answers the **object's** ask with a byte, which `FloorEverywhere` does not: a
    /// `$11` floor from `floor_row` down and `$00` above it. `probe_byte` is the question the body
    /// law asks (`$E1B5` decides the answer, not the load-bearing set), so a fixture that only
    /// answers `support` would leave the law with nothing to ask and score a silent null.
    struct BytesBelow {
        floor_row: i16,
        /// The byte a carrying cell answers with. `$23` is the erasing cell and gets its own test.
        floor_byte: u8,
    }

    impl Ground for BytesBelow {
        fn support(&self, _column: i16, row: i16) -> Support {
            if row >= self.floor_row {
                Support::Solid
            } else {
                Support::Air
            }
        }
        fn probe_byte(&self, _column: i16, row: i16) -> Option<u8> {
            Some(if row >= self.floor_row {
                self.floor_byte
            } else {
                0x00
            })
        }
    }

    /// `--body-y-law`: the two arms, the integrator's shape, and the four refusals.
    ///
    /// The numbers are Planck's replay, not written in as constants of convenience: from rest at
    /// `$3D`/cap 3 the first eleven frames spend `0,0,0,1,1,1,2,1,2,2,3` = **13 px**
    /// (`PF201/bodyylaw00/out/MOVER00.txt`), the same 13 px the 2-1 witness travels, and no frame
    /// may spend 5. The feet probe is `(x+8, y+24) -> row (y+16)/8`, so a body at Y 100 asks row
    /// 14 and a body at Y 190 asks row 25 -- which is why `floor_row: 25` below puts one over air
    /// and the other over ground.
    #[test]
    fn body_y_law_arms_a_walker_over_air_and_falls_it_at_3d() {
        let mut world = Sketch::new(BytesBelow {
            floor_row: 25,
            floor_byte: 0x11,
        });
        world.body_y_law = true;
        let mut body = Body {
            kind: Some(0x06),
            x: 300,
            y: 100,
            float: 0x00,
            slot: 0,
            ..Body::default()
        };

        // Frame one: the feet cell is empty, so `$E1A7 ORA #$01` runs and the byte now asks, but
        // the integrator from rest spends nothing -- the flat frames are the ARM, not a stall.
        world.step_body_y(&mut body);
        assert_eq!(body.float, 0x01, "the empty feet cell sets bit 0");
        assert_eq!(body.y, 100, "a gravity frame from rest moves no pixel");
        assert_eq!(world.body_y_armed, 1);
        assert_eq!(world.body_y_gravity_frames, 1);

        let mut steps = Vec::new();
        for _ in 0..10 {
            let before = body.y;
            world.step_body_y(&mut body);
            steps.push(body.y - before);
        }
        assert_eq!(
            body.y, 113,
            "eleven frames of $3D/256 travel the witness's 13 px: {steps:?}"
        );
        assert!(
            steps.iter().all(|d| (0..=4).contains(d)),
            "a frame may spend cap+1 = 4 px and never more: {steps:?}"
        );
        assert_eq!(world.body_y_pixels, 13);
        assert!(
            body.velocity_hi > 0 && body.velocity_lo > 0,
            "the two bytes the law owns must be moving, not the Y alone"
        );
    }

    /// The landing, all three stores, on one frame -- and the byte it does NOT clear.
    #[test]
    fn body_y_law_lands_on_residue_eight_and_keeps_the_sub_pixel() {
        let mut world = Sketch::new(BytesBelow {
            floor_row: 25,
            floor_byte: 0x11,
        });
        world.body_y_law = true;
        let mut body = Body {
            kind: Some(0x06),
            x: 300,
            y: 190,
            float: 0x01,
            slot: 0,
            velocity_hi: 3,
            velocity_lo: 0x98,
            y_remainder: 0x5a,
            ..Body::default()
        };
        world.step_body_y(&mut body);
        assert_eq!(body.float, 0x00, "`$E19B AND #$88` clears bit 0");
        assert_eq!(body.y % 16, 8, "`$E14F`'s rest pixel is residue 8");
        assert_eq!(body.y, 184, "190 -> 184, the 106 -> 104 witness's shape");
        assert_eq!(body.velocity_hi, 0, "`$C363` clears the velocity");
        assert_eq!(body.velocity_lo, 0, "`$C363` clears the force");
        assert_eq!(
            body.y_remainder, 0x5a,
            "and keeps the Y's 256ths (22 witnesses)"
        );
        assert_eq!(world.body_y_snapped, 1);
        assert_eq!(world.body_y_grounded, 1);
        assert_eq!(
            world.body_y_gravity_frames, 0,
            "the byte no longer asks, so `$BF63` is never entered"
        );

        // And the rest is a rest: the store keeps running and keeps changing nothing, which is
        // exactly why a snap is counted only when the byte moved.
        for _ in 0..30 {
            world.step_body_y(&mut body);
        }
        assert_eq!(
            body.y, 184,
            "a landed body hangs at its rest pixel, on the floor and not in it"
        );
        assert_eq!(
            world.body_y_snapped, 1,
            "a store that changes nothing is not a landing"
        );
        assert_eq!(world.body_y_feet_solid, 31);
    }

    /// The four refusals, each named by its own counter and not by a silence.
    #[test]
    fn body_y_law_refuses_by_name_and_counts_every_refusal() {
        let mut world = Sketch::new(BytesBelow {
            floor_row: 0,
            floor_byte: 0x11,
        });
        world.body_y_law = true;

        // A family the law does not own: id `$0D` writes Y itself on an odd `$0009`, and id `$07`
        // spends `$0434,x` as a Y delta. Neither may be touched, and both must be named.
        for id in [0x0d_u8, 0x07, 0x0c, 0x14] {
            let mut body = Body {
                kind: Some(id),
                x: 300,
                y: 100,
                float: 0x01,
                slot: 0,
                ..Body::default()
            };
            world.step_body_y(&mut body);
            assert_eq!(
                body.y, 100,
                "id {id:02x} was moved by a law that does not own it"
            );
            assert_eq!(
                body.float, 0x01,
                "id {id:02x} had its state byte written by a law that does not own it"
            );
            assert_eq!(world.body_y_unimplemented[&id], 1);
        }
        assert_eq!(
            world.body_y_frames, 0,
            "a foreign id is not a family-1 frame"
        );

        // The frozen corpse arm: `$04` with bits 5-7 clear reaches no call at all.
        let mut corpse = Body {
            kind: Some(0x06),
            x: 300,
            y: 100,
            float: 0x04,
            slot: 0,
            ..Body::default()
        };
        world.step_body_y(&mut corpse);
        assert_eq!(corpse.float, 0x04, "a frozen byte stays frozen");
        assert_eq!(corpse.y, 100);
        assert_eq!(world.body_y_frozen, 1);

        // A folded Y no byte can hold: the page error the `Fold` ruler makes when his `$00B5`
        // and the body's `$00B6+n` disagree, and the shape of the saturated `32767`.
        let mut offfield = Body {
            kind: Some(0x06),
            x: 300,
            y: 440,
            float: 0x01,
            slot: 0,
            y_page: 1,
            ..Body::default()
        };
        world.step_body_y(&mut offfield);
        assert_eq!(
            offfield.y, 440,
            "a Y outside a byte is refused, not rewritten"
        );
        assert_eq!(world.body_y_offfield, 1);
        assert_eq!(world.body_y_page_nonzero, 1);
        assert_eq!(
            world.body_y_feet_solid, 0,
            "and it is refused before any ask"
        );

        // Page 1 is NOT a refusal. A 1-1 goomba on the floor reads `y 184/01` on the machine's
        // own `--per-frame-bodies` line and SMB-470 counts the page DISAGREEMENT at 13.51 %, not
        // the byte being nonzero: a `y_page != 0` guard was measured refusing 152 of 161
        // family-1 frames on a 400-frame leg, which is the channel and not its outliers.
        let mut page_one = Body {
            kind: Some(0x06),
            x: 300,
            y: 100,
            float: 0x01,
            slot: 0,
            y_page: 1,
            ..Body::default()
        };
        world.step_body_y(&mut page_one);
        assert_eq!(
            page_one.y, 104,
            "stepped: the floor carries it to its rest pixel"
        );
        assert_eq!(page_one.float & 0x88, 0, "and the contact pass ran");
        assert_eq!(
            world.body_y_offfield, 1,
            "and the page test added no refusal"
        );
        assert_eq!(world.body_y_page_nonzero, 2);

        // A `$23` cell: the ROM erases it (`$E003`-`$E009`) rather than stands on it, so neither
        // the clear nor the snap runs. `ahead_solid(0x23)` is TRUE, which is the trap.
        let mut eraser = Sketch::new(BytesBelow {
            floor_row: 25,
            floor_byte: 0x23,
        });
        eraser.body_y_law = true;
        let mut over = Body {
            kind: Some(0x06),
            x: 300,
            y: 190,
            float: 0x01,
            slot: 0,
            velocity_hi: 3,
            ..Body::default()
        };
        eraser.step_body_y(&mut over);
        // The snap is refused and the fall is not: bit 0 stays set, so `$CA8A`'s dispatch still
        // reaches `$BF63`. A cell that erases is not a cell that carries.
        assert_eq!(
            over.y, 193,
            "not landed, and still falling at the seeded velocity"
        );
        assert_eq!(
            over.float, 0x01,
            "the erasing cell clears no bit of the state byte"
        );
        assert_eq!(eraser.body_y_feet_23, 1);
        assert_eq!(eraser.body_y_feet_solid, 0);
        assert_eq!(
            eraser.body_y_snapped, 0,
            "and `$E14F` is a solid-cell store only"
        );

        // A cell the map holds no byte for: not air, not ground, nothing written.
        struct NoBytes;
        impl Ground for NoBytes {
            fn support(&self, _column: i16, _row: i16) -> Support {
                Support::Unknown
            }
        }
        let mut blind = Sketch::new(NoBytes);
        blind.body_y_law = true;
        let mut body = Body {
            kind: Some(0x06),
            x: 300,
            y: 100,
            float: 0x00,
            slot: 0,
            ..Body::default()
        };
        blind.step_body_y(&mut body);
        assert_eq!(
            body.float, 0x00,
            "an unanswered cell may not be read as air"
        );
        assert_eq!(blind.body_y_feet_unanswered, 1);
        assert_eq!(blind.body_y_feet_air, 0);
    }

    /// Flag off is the published world, tested at the call site rather than on the law.
    ///
    /// `step_body_y` is the law and reads no flag: the flag is the `if` in [`Sketch::step_body`]
    /// that decides whether to call it. A test that called the law directly would print an inert
    /// OFF arm by construction and certify nothing, which is this project's oldest green gate.
    /// Both arms therefore go through [`Sketch::step`] from one start, and the ON twin is what
    /// makes the OFF assertion a measurement instead of a tautology.
    #[test]
    fn body_y_law_off_writes_nothing_it_has_never_written() {
        let start = || Body {
            kind: Some(0x06),
            x: 300,
            y: 100,
            float: 0x01,
            velocity_hi: 3,
            velocity_lo: 0x98,
            y_remainder: 0x5a,
            ..Body::default()
        };

        let mut off = Sketch::new(BytesBelow {
            floor_row: 25,
            floor_byte: 0x11,
        });
        off.bodies.push(start());
        for _ in 0..40 {
            let _ = off.step(Press::REST);
        }
        let body = &off.bodies[0];
        assert_eq!(
            body.y, 100,
            "off, a body's Y is still written once, at the seed"
        );
        assert_eq!(body.float, 0x01);
        assert_eq!(
            body.velocity_hi, 3,
            "the seeded bytes are carried, never read"
        );
        assert_eq!(body.y_remainder, 0x5a);
        assert_eq!(off.body_y_frames, 0);
        assert_eq!(off.body_y_gravity_frames, 0);
        assert_eq!(off.body_y_feet_solid, 0);
        assert!(off.body_y_unimplemented.is_empty());

        let mut on = Sketch::new(BytesBelow {
            floor_row: 25,
            floor_byte: 0x11,
        });
        on.body_y_law = true;
        on.bodies.push(start());
        for _ in 0..40 {
            let _ = on.step(Press::REST);
        }
        assert!(on.body_y_frames > 0, "on, the ask is counted");
        assert!(
            on.bodies[0].y > 100,
            "on, the same start falls: y {}",
            on.bodies[0].y
        );
        assert_eq!(
            off.bodies[0].x, on.bodies[0].x,
            "the law writes Y and leaves the sideways mover alone"
        );
    }

    /// A family-1 id this wiring PLACES and never steps is counted, not silently absent.
    ///
    /// `Spawner::MODELLED` is `$00 $06 $25 $28 $29`, so `$12` -- a `$CA77` id -- reaches
    /// `steps = false` in [`Sketch::step_body`] and `step_body_y` is never called for it. The
    /// `unimplemented` counter cannot see that, and 6-1's ON leg printed `0 asked` beside
    /// `not implemented: none` over 15 live `$12` slot-frames. Two different holes, two names.
    #[test]
    fn a_family_1_id_the_wiring_never_steps_is_counted_not_missing() {
        let start = || Body {
            kind: Some(0x12),
            x: 300,
            y: 100,
            float: 0x01,
            slot: 0,
            ..Body::default()
        };
        let mut on = Sketch::new(BytesBelow {
            floor_row: 25,
            floor_byte: 0x11,
        });
        on.body_y_law = true;
        on.bodies.push(start());
        let _ = on.step(Press::REST);
        assert_eq!(
            on.body_y_frames, 0,
            "`$12` is not modelled, so the law is never even asked"
        );
        assert_eq!(on.body_y_not_stepped[&0x12], 1);
        assert!(
            on.body_y_unimplemented.is_empty(),
            "and it is not the same hole as an id the law refuses"
        );

        // Flag off touches no map: the counter lives behind the flag.
        let mut off = Sketch::new(BytesBelow {
            floor_row: 25,
            floor_byte: 0x11,
        });
        off.bodies.push(start());
        let _ = off.step(Press::REST);
        assert!(off.body_y_not_stepped.is_empty());
    }

    /// A `$29` copy with its own [`Car`], posed at `(x, y)` and nothing else about it.
    ///
    /// The car is seeded from bytes a real slot would carry: velocity 0 and no sub-pixel, which
    /// is the reading SMB-584's frozen rows show -- the copy sat at one row for the whole run, so
    /// whatever it was seeded with, it was never asked to move.
    fn drop_copy(x: u16, y: i16) -> Body {
        let car = Car::seed(
            MotionBytes {
                kind: 0x29,
                x,
                y: u16::try_from(y).unwrap_or(0),
                motion: 0,
                velocity_hi: 0,
                velocity_lo: 0,
                y_remainder: 0,
                x_remainder: 0,
            },
            0,
        )
        .expect("`$29` has a law");
        Body {
            kind: Some(0x29),
            x,
            y,
            slot: 0,
            car: Some(car),
            ..Body::default()
        }
    }

    /// A world whose only ground is a floor at grid row 22, and a Mario standing on its top pixel.
    fn standing_on_row_22() -> Sketch<TileMap> {
        let mut tiles = vec![0x00_u8; 64 * 32];
        for row in 22..32 {
            for col in 0..64 {
                tiles[row * 64 + col] = 0x11;
            }
        }
        let mut world = Sketch::new(TileMap {
            tiles,
            columns: 64,
            empty: 0x00,
        });
        world.x = 40;
        world.y = rest_feet_at_row(22) - PLAYER_FEET_OFFSET_PIXELS;
        world.take_off_y = world.y;
        world.grounded = true;
        world
    }

    /// `--car-ridden`, both arms from one start, tested at the CALL SITE.
    ///
    /// OFF is the published world and it is the control: `step_by_law` is handed `None`, which is
    /// the literal "nobody aboard" this call has carried since it was written, so a `$29` copy
    /// cannot move and no counter moves either. ON asks the same question the floor path asks and
    /// the same car steps. A test that called `step_by_law` with a hand-written `true` would print
    /// an inert OFF arm by construction and certify nothing (SMB-464's rule).
    ///
    /// The last two assertions are the direction the brief forbids: the clause moves the CAR and
    /// must never move Mario. Carrying him stays `Floor`'s law.
    #[test]
    fn car_ridden_off_freezes_a_drop_lift_copy_and_on_steps_it_with_its_rider() {
        let feet = rest_feet_at_row(22);
        let mut off = standing_on_row_22();
        off.bodies.push(drop_copy(40, feet));
        assert!(
            off.grounded,
            "he stands on row 22, so the ride question can be asked"
        );
        for _ in 0..6 {
            let _ = off.step(Press::REST);
        }
        assert_eq!(
            off.bodies[0].y, feet,
            "off, a copy of a drop lift is frozen where it was seeded"
        );
        assert_eq!(
            off.car_ridden_asks, 0,
            "off, the question is not even asked"
        );
        assert_eq!(off.car_ridden_aboard, 0);
        assert_eq!(off.car_ridden_free, 0);

        let mut on = standing_on_row_22();
        on.car_ridden = true;
        on.bodies.push(drop_copy(40, feet));
        for _ in 0..6 {
            let _ = on.step(Press::REST);
        }
        assert!(
            on.car_ridden_asks > 0,
            "on, the rider question is ASKED of the body car: {} asks",
            on.car_ridden_asks
        );
        assert!(
            on.car_ridden_aboard > 0,
            "...and it was answered ABORD at least once: aboard {}, free {}, quiet {}",
            on.car_ridden_aboard,
            on.car_ridden_free,
            on.car_ridden_quiet
        );
        assert!(
            on.bodies[0].y > feet,
            "on, the same start sinks: y {} against the frozen {}",
            on.bodies[0].y,
            off.bodies[0].y
        );
        assert_eq!(
            off.bodies[0].x, on.bodies[0].x,
            "`$D631` writes Y and never X, so the copy's column is untouched by the flag"
        );
        assert_eq!(
            off.y, on.y,
            "and MARIO is identical in both arms: a Body copy never carries him -- that is              `Floor`'s law and this clause is forbidden to reach it"
        );
        assert_eq!(off.x, on.x);
    }

    /// The window is the boxes, not a tolerance chosen here.
    ///
    /// Row 5 of the object box table is `(0, 0, 32, 13)` with north inset 0, so a car at exactly
    /// his feet pixel shares it with him and a car 26 px below has its TOP south of his box's
    /// north edge and shares nothing. Both arms below run with the flag ON, because an "aboard"
    /// that fired anywhere would make the second assertion easy.
    #[test]
    fn an_unridden_drop_copy_stays_frozen_and_the_window_is_the_boxes_window() {
        let feet = rest_feet_at_row(22);
        let mut west = standing_on_row_22();
        west.car_ridden = true;
        west.bodies.push(drop_copy(400, feet));
        for _ in 0..6 {
            let _ = west.step(Press::REST);
        }
        assert_eq!(
            west.car_ridden_aboard, 0,
            "no overlap east, so nobody is aboard"
        );
        assert_eq!(west.bodies[0].y, feet, "and an unridden `$29` stays frozen");

        let mut below = standing_on_row_22();
        below.car_ridden = true;
        below.bodies.push(drop_copy(40, feet + 26));
        for _ in 0..6 {
            let _ = below.step(Press::REST);
        }
        assert_eq!(
            below.car_ridden_aboard, 0,
            "26 px below his feet pixel is outside row 5's own box, not merely far"
        );
        assert_eq!(below.bodies[0].y, feet + 26);
        assert!(
            below.car_ridden_free > 0,
            "and it is counted as a free answer, not as an abstention"
        );
        assert_eq!(below.car_ridden_no_law, 0);
        assert_eq!(below.car_ridden_own_ruler, 0);
        assert_eq!(below.car_ridden_sentinel, 0);
    }

    /// Q1 of CAR-RIDDEN-00, pinned: a lift that exists only as a `Body` is not a surface.
    ///
    /// `lift_floors` takes the five machine `Slot`s and is called only where a slot row exists, so
    /// in a rollout a spawner-born `$29` reaches this file as a copy and nothing else. The copy is
    /// stepped, judged for a rider, and never offered as support: he falls through his own object
    /// channel. The `--car-ridden` arm is asserted to change NOTHING about that, which is what
    /// keeps a later clause from letting the rider predicate become a floor by accident.
    #[test]
    fn a_body_lift_is_no_floor_and_he_falls_through_it() {
        let air = TileMap {
            tiles: vec![0x24; 64 * 32],
            columns: 64,
            empty: 0x24,
        };
        let pose = |on: bool| {
            let mut world = Sketch::new(air.clone());
            world.car_ridden = on;
            world.x = 40;
            world.y = 100;
            world.take_off_y = 100;
            world.grounded = false;
            world.bodies.push(drop_copy(40, 176));
            world
        };

        for on in [false, true] {
            let mut world = pose(on);
            let floors = world.floors.len();
            let y0 = world.y;
            for _ in 0..20 {
                let _ = world.step(Press::REST);
            }
            assert_eq!(
                floors, 0,
                "a rollout owns no lift floor: no slot row, no `Floor`"
            );
            assert!(
                world.y > y0,
                "flag on {on}: he kept falling past a body copy at Y 176 -- y {} over {y0}",
                world.y
            );
            assert!(!world.grounded, "and nothing stood him up on it");
            assert!(world.in_control, "a `$29` is not a contact event either");
            assert_eq!(
                world.bodies[0].y, 176,
                "and the copy itself stays at its seeded row: he is above it, not aboard it"
            );
        }
    }

    /// `--body-y-law` on the `Own` ruler: the low byte and `$00B6+n`, and the snap stays a
    /// low-byte store -- the page is moved by the mover's carry and never by `$E14F`.
    #[test]
    fn body_y_law_on_the_own_ruler_writes_the_two_bytes_the_cartridge_writes() {
        // A floor no low byte can reach. The feet probe is `row = (y + 16) / 8` and the ruler
        // hands it a low byte, so the deepest row this body can ever ask is `(255 + 16) / 8 = 33`;
        // `floor_row: 34` therefore keeps the fall in the air for the whole test and leaves the
        // page guard as the only thing that can stop it.
        let mut world = Sketch::new(BytesBelow {
            floor_row: 34,
            floor_byte: 0x11,
        });
        world.body_y_law = true;
        let mut body = Body {
            kind: Some(0x06),
            x: 300,
            y: 250,
            float: 0x01,
            slot: 0,
            ruler: BodyRuler::Own,
            ..Body::default()
        };
        // Frame-counted, never "step until it moves": the crossing frame moves the low byte from
        // 255 to 0, so a displacement test on `y` alone cannot see the very event under test.
        for _ in 0..24 {
            world.step_body_y(&mut body);
        }
        assert_eq!(
            body.y_page, 1,
            "crossing pixel 255 carries the page, exactly as `$00B6,n += $07 + carry`"
        );
        assert!(
            world.body_y_pixels > 5,
            "from Y 250 the page needs the sixth pixel: {}",
            world.body_y_pixels
        );
        assert_eq!(
            body.y as u32,
            (250 + world.body_y_pixels as u32) % 256,
            "the low byte is the fall mod 256, the page is the rest: pixels {}",
            world.body_y_pixels
        );
        // The page carried, and the law did NOT refuse it: on this ruler Y is a byte by
        // construction and the page is the mover's own store, so `body_y_offfield` has nothing to
        // refuse. Refusing it would be the `!= 0` mistake over again, one ruler away.
        assert_eq!(
            world.body_y_offfield, 0,
            "the Own arm keeps stepping its own page"
        );
        // Per FRAME, not per body: every frame after the crossing is a frame on page 1.
        assert!(
            world.body_y_page_nonzero > 0,
            "counted once per frame after the crossing"
        );

        // And the snap on this ruler is the byte's own: at Y 3 the store reads 8, which is UP, and
        // the page does not move. That is the cartridge's arithmetic, not a repair.
        let mut low = Body {
            kind: Some(0x06),
            x: 300,
            y: 3,
            float: 0x01,
            slot: 0,
            ruler: BodyRuler::Own,
            ..Body::default()
        };
        assert!(low.snap_to_rest());
        assert_eq!(low.y, 8);
        assert_eq!(low.y_page, 0, "`$E14F` never touches `$00B6+n`");
        assert!(!low.snap_to_rest(), "and it is idempotent from there");
    }

    /// `--land-snap`, the two arms, on the byte the gate reads.
    ///
    /// `FloorEverywhere` is the right fixture because it is deliberately off the cartridge's
    /// grid: row 15 answers Solid, and `rest_feet_at_row(15)` is a feet byte of 128 for a body
    /// whose take-off was Y 100 -- so the published "rest at the pixel he left" arm hands back
    /// 100, which is residue 4. That is the class SMB-433 counted 554 of: a stand the machine
    /// never stamped. The machine's own census was 0 off-band stands in 20 926 grounded frames.
    #[test]
    fn land_snap_refuses_a_rest_the_cartridge_could_not_stamp() {
        // The gate is on the ARRIVING byte: 117 leaves a residue of 5, and `$DD39 CPY #$05`
        // does not carry there, so the landing path is not the arm the cartridge takes.
        let mut world = Sketch::new(FloorEverywhere);
        world.land_snap = true;
        world.grounded = false;
        world.y = 100;
        world.take_off_y = 100;
        world.v_force = 4 << 8;
        world.land_or_fall(117);
        assert_eq!(
            world.y, 117,
            "a refused rest leaves him where the fall put him"
        );
        assert!(!world.grounded, "a refused rest does not stand him up");
        assert_eq!(
            world.v_force,
            4 << 8,
            "$DF4B writes no $009F: the fall is not over"
        );
        assert_eq!(world.land_refused, 1);
        assert_eq!(
            world.land_snap_frames, 0,
            "a refused landing is not a taken one"
        );

        // Residue 4 is under the bound, so the landing runs -- and the rest it chose (the
        // take-off pixel, 100) gets stamped down to the row top.
        let mut world = Sketch::new(FloorEverywhere);
        world.land_snap = true;
        world.grounded = false;
        world.y = 100;
        world.take_off_y = 100;
        world.v_force = 4 << 8;
        world.land_or_fall(116);
        assert!(world.grounded, "residue 4 lands");
        assert_eq!(world.y & 15, 0, "`lda #$f0 / and $ce` stamps the row top");
        assert_eq!(
            world.y, 96,
            "stamped DOWN, onto the surface rather than through it"
        );
        assert_eq!(
            world.take_off_y, 96,
            "the next fall is measured from where he really is"
        );
        assert_eq!(world.v_force, 0, "a taken landing still ends the fall");
        assert_eq!(world.land_snap_frames, 1);
        assert_eq!(world.land_refused, 0);
    }

    /// Flag off is the published method, byte for byte, at a residue the clause would refuse.
    #[test]
    fn land_snap_off_lands_where_the_published_world_has_always_landed() {
        for arriving in [116, 117, 121] {
            let mut world = Sketch::new(FloorEverywhere);
            world.grounded = false;
            world.y = 100;
            world.take_off_y = 100;
            world.v_force = 4 << 8;
            world.land_or_fall(arriving);
            assert!(
                world.grounded,
                "flag off, arriving {arriving} must still land"
            );
            assert_eq!(world.y, 100, "flag off rests at the published pixel");
            assert_eq!(world.land_refused, 0, "the gate is off, so it never speaks");
            assert_eq!(world.land_snap_frames, 0);
        }
    }

    /// Run him up on the ground to a given byte, then jump and ride it to a landing.
    ///
    /// The history is the whole point of this helper.  The air inherits the word and the
    /// ceiling the last grounded frame settled, so the same byte taken off with B held and
    /// taken off without it are two different flights, and a sketch that reaches a byte by
    /// fiat (`world.h_speed = 24`) has no gear to inherit and invents one.  `run` says which
    /// gear the run-up was in; a byte above [`WALK_MAX_SPEED`] cannot be reached without it,
    /// which is the other half of why 25 is a cliff.  Returns the pixels spent from the
    /// frame he pressed A and the frames he was off the ground.
    fn run_up_then_jump(byte: i8, run: bool) -> (i32, u64) {
        let up = Press {
            down: false,
            jump: false,
            direction: 1,
            run,
        };
        let mut world = Sketch::new(FloorEverywhere);
        let mut frames = 0u64;
        while world.h_speed < byte && frames < 400 {
            world.step(up);
            frames += 1;
        }
        assert_eq!(world.h_speed, byte, "the run-up stepped over byte {byte}");
        assert_eq!(
            world.sideways.grace,
            if run { GRACE_LOAD } else { 0 },
            "which gear the run-up was actually in"
        );

        let hold = Press {
            down: false,
            jump: true,
            direction: 1,
            run,
        };
        let go = Press {
            down: false,
            jump: false,
            direction: 1,
            run,
        };
        // The count runs from the frame he pressed A through the frame he arrived, because
        // both of those spend pixels at the byte he took off on: the press is airborne by
        // the two-edge-frames rule and the arrival is airborne by the same rule read from
        // the other side.  `released_carry_pixels` is asked for exactly this count.
        let start = i32::from(world.x);
        let mut air = 0u64;
        for frame in 0..300u64 {
            let was_air = !world.grounded;
            world.step(if frame < 40 { hold } else { go });
            air += 1;
            if was_air && world.grounded {
                break;
            }
        }
        (i32::from(world.x) - start, air)
    }

    /// What a run-up actually costs, now that the clock is the cartridge's own register.
    ///
    /// The run word is $00e4 = 228 sixteenths a frame and a unit of the byte is 256 of them,
    /// so the byte gains one unit every 256/228 frames rather than one a frame, and from
    /// dead rest it reaches byte 40 on frame 45 having spent 57 px. The situations table
    /// publishes "45 frames and about 60 px of runway", which was the same runway read with a
    /// coarse ruler, and it is no longer the referee: `ramp/rw-runway-2026-11-26.txt` reads
    /// the cartridge's own X on the frame its own byte touches 40, B held from a dead
    /// standstill, and the answer is 45 frames and 57 px -- which is what this test asserts.
    /// Before the frame his byte is born on was modelled as walking-and-doubled this said 56,
    /// and the pixel it was short was that frame's missing half-word. The rung model also
    /// said 45 frames, but only after being asked once per phase over a nine-frame cycle and
    /// asserted as a range, because its own wait-frame depended on a tick the profile cannot
    /// read; the register has no phase to inherit, so the claim here is two exact numbers and
    /// one fewer blind in the ledger to explain.
    #[test]
    fn the_run_up_costs_the_published_runway() {
        let mut world = Sketch::new(FloorEverywhere);
        let start = i32::from(world.x);
        let mut frames = 0u64;
        while world.h_speed < MAX_SPEED && frames < 200 {
            world.step(Press::RUN_EAST);
            frames += 1;
        }
        assert_eq!(world.h_speed, MAX_SPEED, "the run gear never topped out");
        assert_eq!(
            frames, 45,
            "$00e4 buys 228 of the 256 sixteenths a unit needs: 45 frames, not a range"
        );
        let runway = u32::try_from(i32::from(world.x) - start).unwrap_or(0);
        assert_eq!(
            runway, 57,
            "and 57 px of it -- the cartridge's own X on the frame its own byte touches 40"
        );
        assert_eq!(
            world.sideways.grace, GRACE_LOAD,
            "B held reloads the grace every frame"
        );
        for _ in 0..20 {
            world.step(Press::RUN_EAST);
        }
        assert_eq!(
            world.h_speed, MAX_SPEED,
            "and 40 is a ceiling, not a finishing line"
        );
        assert!(
            matches!(world.last_move, Move::Run | Move::Clamp),
            "the frame that arrives names its own cause -- and at the ceiling there are two \
             causes to name, because a frame whose add carries into the byte is a Clamp and \
             one whose does not is a Run. Which one frame 65 is is a fact about the \
             fraction's phase, not about the law, so the law is that it is one of these two."
        );
    }

    /// The frame his byte is born on is the walking word twice, whatever B is doing.
    ///
    /// Read out of RAM rather than fitted. `ramp/rw-cold-2026-11-26.txt` shows $0045 sitting
    /// at 0 through six frames of nothing pressed and the register going $0000 -> $0130 on
    /// the frame RIGHT is first held. `ramp/rw-run-2026-11-26.txt` shows the same $0130 with
    /// B held from the very first frame, $0783 still 0 on that frame, $0A on the next, and
    /// $00e4 first appearing one frame after that. Both dumps needed `--all`, because a dump
    /// that lists only what changed cannot show a byte whose value is zero -- which is also
    /// why the recorded corpus, built from those dumps, cannot see this law at all.
    ///
    /// The register is the only instrument that can show it. Byte 1 with fraction $30 is
    /// where "the first frame spent $0130" and "the model's first carry is a frame late"
    /// both arrive; only the fraction per frame says which frame paid.
    #[test]
    fn the_frame_his_byte_is_born_on_walks_twice() {
        let walk = Press {
            down: false,
            direction: 1,
            ..Press::REST
        };
        let mut world = Sketch::new(FloorEverywhere);
        assert_eq!(
            world.sideways.facing, 0,
            "$0045 holds no direction he has never moved in"
        );
        world.step(walk);
        assert_eq!(
            register(world.h_speed, world.sub_v),
            0x0130,
            "the first pressed frame spends $0098 shifted left, not $0098"
        );
        assert_eq!(
            world.last_move,
            Move::Walk,
            "and the frame names itself walking"
        );
        world.step(walk);
        assert_eq!(
            register(world.h_speed, world.sub_v),
            0x0130 + 0x0098,
            "frame 2 is where the single word resumes, and stays"
        );

        // B buys the SECOND frame and never the first: the run gear is gated on the same
        // comparison the doubling is ($B534 and $B581 both ask $0033/$000C against $0045),
        // and 0 is not a direction to agree with.
        let mut run = Sketch::new(FloorEverywhere);
        run.step(Press::RUN_EAST);
        assert_eq!(
            register(run.h_speed, run.sub_v),
            0x0130,
            "B held from the first frame buys $0130, not $01c8"
        );
        assert_eq!(
            run.sideways.grace, 0,
            "the grace gate asks the same question, so it loads nothing on that frame"
        );
        run.step(Press::RUN_EAST);
        assert_eq!(
            register(run.h_speed, run.sub_v),
            0x0130 + 0x00e4,
            "the run word arrives on frame 2, exactly where the cartridge first shows $0A"
        );
        assert_eq!(run.sideways.grace, GRACE_LOAD, "and so does the grace");
    }

    /// The sharpest cliff in his body, and the reason the byte belongs in a search's state
    /// rather than being derived from a press. The cartridge measured it as a pair of cuts:
    /// a flight out of byte 24 kept 24 for all 57 frames of its air and was carried 85 px,
    /// while one out of 25 reached the ceiling before it landed and was carried 134 px.
    ///
    /// What decides the pair is the byte and only the byte. Airborne, at or below the
    /// walking ceiling, a flight adds the walking word against 24; above it, the running
    /// word against 40; and B is not asked at all. So a byte 25 - which cannot be reached
    /// without B, because the walking routine tops out at 24 - has somewhere to climb to and
    /// a byte 24 has nowhere, whichever buttons were held on the way up.
    ///
    /// This is the published table's own explanation, and it was nearly lost. The fourth
    /// draft of the sideways law had the air inherit the last grounded gear instead, and this
    /// test was written to match the law rather than the table; `ramp/probe10.sh` settled it
    /// in the table's favour, at byte 20 and 24 with B held and 24 without. Two lessons in
    /// one entry: a measurement that disagrees with a model is evidence about the model, and a
    /// corpus cannot defend a rule that has no frame in it.
    #[test]
    fn byte_twenty_four_is_a_fixed_point_and_the_cliff_is_real() {
        let (slow, slow_air) = run_up_then_jump(WALK_MAX_SPEED, false);
        let (fast, fast_air) = run_up_then_jump(RUN_MIN_SPEED, true);

        // The byte-24 flight is the published 85 px measured the same way: a byte that never
        // moved, carried at byte/16 px a frame for as long as he was off the ground.
        assert_eq!(
            slow,
            Flight::released_carry_pixels(WALK_MAX_SPEED, slow_air),
            "the held byte and the published carry are the same arithmetic"
        );

        // And B changes nothing about it, which is the half the fourth draft got wrong.  The
        // two run-ups differ - one is on the running gear and reaches 24 in 27 frames, the
        // other on the walking gear and takes 41 - and the flights they lead to are the same
        // flight, because the air asks the byte.
        let (same_with_b, b_air) = run_up_then_jump(WALK_MAX_SPEED, true);
        assert_eq!(
            (same_with_b, b_air),
            (slow, slow_air),
            "a byte 24 with B held flies exactly as far as a byte 24 without it"
        );

        assert!(
            fast - slow > 40,
            "one unit at take-off was worth {} px, not the 49 px the cuts showed",
            fast - slow
        );
        // And the cliff is not a clock. The faster jump is 17 px taller and it is ONE FRAME
        // SHORTER: the running row pays a heavier gravity on both halves -- it leaves at
        // $FB00 rather than $FC00 and comes back on `$90` rather than `$60` -- so at a full
        // hold the two more than cancel in time. What one unit of take-off speed buys is
        // height and carry, and that is the whole of why byte 25 clears a gap byte 24 falls
        // into. SMB-148 measured 57 airborne frames at the walking byte against the
        // published `AIR_F`'s 56; the recurrence says 57 and 56, and 56 is what the table
        // says for the running byte too, which nobody has been able to measure because 1-1's
        // pipe arrives inside the flight (SMB-151). The sketch used to have this backwards:
        // a model that charges a flight the cumulative rise for however long `A` has been
        // down makes the taller jump the longer one as well, and then carries it further
        // still for a reason the machine has never heard of.
        assert_eq!(
            slow_air,
            fast_air + 1,
            "the byte-24 flight got {slow_air} frames and the byte-25 one {fast_air}, and the \
             taller jump is the shorter one"
        );

        // And on the GROUND the same byte is nothing like a fixed point: letting go of the
        // direction is a brake, and this is the frame where `Blind::Braking` used to live.
        // From 24 the release latches the light word ($0098, because 24 is under the 28 that
        // latches heavy) and spends 152 sixteenths a frame until the byte itself gives up.
        let mut world = Sketch::new(FloorEverywhere);
        world.h_speed = WALK_MAX_SPEED;
        let mut frames = 0u64;
        while world.h_speed != 0 && frames < 200 {
            world.step(Press::REST);
            frames += 1;
        }
        assert_eq!(
            frames, 39,
            "24 * 256 / $0098 is 39 frames of brake, not a coast"
        );
        assert_eq!(
            world.sub_v, 0xd8,
            "and the game declines to subtract again at byte zero, leaving the fraction"
        );
        assert_eq!(
            world.sideways.latch, WALK_WORD,
            "the latch survives the byte"
        );
    }

    /// A frame that is not standing at either end of it belongs to the air, which is the
    /// whole of the edge rule and there is not a second one.
    ///
    /// The byte does not climb one unit a frame on the ground either, which is what this
    /// test used to assert and what the rung model needed it to assert to stay self
    /// consistent. The register buys $00e4 = 228 sixteenths a frame and a unit is 256 of
    /// them, so a frame at byte 24 leaves the byte at 24 with a fraction of $e4 under it and
    /// the unit arrives on the second frame. That is not a rule about the frame; it is
    /// arithmetic in a unit smaller than the byte, and it is the reason the fraction has to
    /// be part of a search's state and not a nuisance to be recovered by a 144-frame search.
    #[test]
    fn the_air_owns_both_edge_frames_and_there_is_no_edge_rule() {
        let mut world = Sketch::new(FloorEverywhere);
        world.h_speed = WALK_MAX_SPEED;
        world.step(Press::RUN_EAST);
        assert!(world.grounded, "nothing on A, so he stayed on the ground");
        assert_eq!(
            world.h_speed, WALK_MAX_SPEED,
            "the run word is 228 of the 256 sixteenths a unit needs"
        );
        assert_eq!(
            world.sub_v, 0xe4,
            "and the sixteenths it did not spend are kept"
        );
        world.step(Press::RUN_EAST);
        assert_eq!(world.h_speed, WALK_MAX_SPEED + 1, "two frames, one unit");

        // The take-off frame belongs to the air, and the air's only contribution is the
        // ceiling it inherited: a walking byte 24 is held by it, and the flight that starts
        // there never moves the byte at all.
        let mut walking = Sketch::new(FloorEverywhere);
        let up = Press {
            down: false,
            jump: false,
            direction: 1,
            run: false,
        };
        for _ in 0..400 {
            walking.step(up);
            if walking.h_speed >= WALK_MAX_SPEED {
                break;
            }
        }
        assert_eq!(
            walking.h_speed, WALK_MAX_SPEED,
            "the walking routine tops out at 24"
        );
        assert_eq!(
            walking.sideways.grace, 0,
            "never held B, so the walking routine owns it"
        );
        walking.step(Press {
            down: false,
            jump: true,
            direction: 1,
            run: false,
        });
        assert!(!walking.grounded, "A left the ground on that frame");
        assert_eq!(
            walking.h_speed, WALK_MAX_SPEED,
            "the inherited ceiling is the walking one, so the byte has nowhere to go"
        );

        // A landing frame is not standing when it starts either, so it belongs to the air as
        // well: 119 of the 121 traced arrivals need nothing done to them.
        let mut landing = Sketch::new(FloorEverywhere);
        landing.grounded = false;
        landing.h_speed = WALK_MAX_SPEED;
        landing.step(Press::RUN_EAST);
        assert_eq!(landing.h_speed, WALK_MAX_SPEED, "an arrival holds its byte");
    }

    /// With nothing on the direction pad, a flight adds nothing at all. This is the one
    /// sideways claim in the library that is exact against the published release law, and it
    /// has to be asked in the air to mean anything - a released byte on the ground is a
    /// brake, which is the test above.
    #[test]
    fn a_released_flight_keeps_its_byte() {
        let mut world = Sketch::new(FloorEverywhere);
        let up = Press {
            down: false,
            jump: false,
            direction: 1,
            run: false,
        };
        for _ in 0..400 {
            world.step(up);
            if world.h_speed >= WALK_MAX_SPEED {
                break;
            }
        }
        let byte = world.h_speed;
        assert_eq!(byte, WALK_MAX_SPEED, "walked up to the ceiling first");
        // The published law is `speed * frames / 16`, which is exact only from a
        // pixel-aligned start. The walk that got him to the ceiling banks a remainder in
        // `sub_x` (11 sixteenths on 2026-11-27), and 13 frames of 24 from there carry 20 px
        // where the law says 19 - both numbers are right and neither is the subject here.
        // Align the start so this keeps testing the thing it is named for.
        world.sub_x = 0;
        let start = i32::from(world.x);
        world.step(Press {
            down: false,
            jump: true,
            direction: 0,
            run: false,
        });
        // Every frame of the flight spends pixels, the landing one included, so the count
        // that has to match the published law runs from the A frame through the arrival.
        let mut air = 1u64;
        while !world.grounded && air < 200 {
            world.step(Press::REST);
            air += 1;
            assert_eq!(
                world.h_speed, byte,
                "frame {air} of a released flight moved the byte"
            );
        }
        assert!(air > 5, "a one-frame hop is not a flight to measure");
        assert_eq!(
            i32::from(world.x) - start,
            Flight::released_carry_pixels(byte, air),
            "the accumulator and the published law have to be the same arithmetic"
        );
    }

    /// A jump taken at speed is a different jump. This is the fact the two envelopes in the
    /// library cannot express, because both press the run button for their whole length and
    /// so can only ever ask for the third regime.
    #[test]
    fn the_regime_is_worth_sixteen_pixels() {
        assert_eq!(
            Flight::measure(Regime::from_speed(0), 40).rise_pixels,
            RISE_PX[0][HOLDS.len() - 1]
        );
        assert_eq!(
            Flight::measure(Regime::from_speed(24), 40).rise_pixels,
            RISE_PX[1][HOLDS.len() - 1]
        );
        assert_eq!(
            Flight::measure(Regime::from_speed(MAX_SPEED), 40).rise_pixels,
            RISE_PX[2][HOLDS.len() - 1]
        );
        assert_eq!(Regime::from_speed(24), Regime::Walking);
        assert_eq!(Regime::from_speed(RUN_MIN_SPEED), Regime::Running);
    }

    /// The cartridge's own record of a walk into a pipe, from the leg SMB-118 pinned.
    ///
    /// One row per frame exactly as `ramwatch --all` printed it: frame, `$0057`, `$0705`,
    /// `$0400`, absolute X. Y is 176 on every one of the 253 rows and nothing else in the
    /// world moves. Copied rather than generated, so a model change cannot make the
    /// expectation agree with itself: the source is
    /// `~/.local/state/smb/evidence/SMB-118/after-pinned-all.txt`.
    const LEG: &[&str] = &[
        "0 0 0x00 0x00 40",
        "1 1 0x30 0x10 40",
        "2 1 0xc8 0x20 40",
        "3 2 0x60 0x40 40",
        "4 2 0xf8 0x60 40",
        "5 3 0x90 0x90 40",
        "6 4 0x28 0xd0 40",
        "7 4 0xc0 0x10 41",
        "8 5 0x58 0x60 41",
        "9 5 0xf0 0xb0 41",
        "10 6 0x88 0x10 42",
        "11 7 0x20 0x80 42",
        "12 7 0xb8 0xf0 42",
        "13 8 0x50 0x70 43",
        "14 8 0xe8 0xf0 43",
        "15 9 0x80 0x80 44",
        "16 10 0x18 0x20 45",
        "17 10 0xb0 0xc0 45",
        "18 11 0x48 0x70 46",
        "19 11 0xe0 0x20 47",
        "20 12 0x78 0xe0 47",
        "21 13 0x10 0xb0 48",
        "22 13 0xa8 0x80 49",
        "23 14 0x40 0x60 50",
        "24 14 0xd8 0x40 51",
        "25 15 0x70 0x30 52",
        "26 16 0x08 0x30 53",
        "27 16 0xa0 0x30 54",
        "28 17 0x38 0x40 55",
        "29 17 0xd0 0x50 56",
        "30 18 0x68 0x70 57",
        "31 19 0x00 0xa0 58",
        "32 19 0x98 0xd0 59",
        "33 20 0x30 0x10 61",
        "34 20 0xc8 0x50 62",
        "35 21 0x60 0xa0 63",
        "36 21 0xf8 0xf0 64",
        "37 22 0x90 0x50 66",
        "38 23 0x28 0xc0 67",
        "39 23 0xc0 0x30 69",
        "40 24 0x58 0xb0 70",
        "41 24 0xf0 0x30 72",
        "42 24 0x88 0xb0 73",
        "43 24 0x20 0x30 75",
        "44 24 0xb8 0xb0 76",
        "45 24 0x50 0x30 78",
        "46 24 0xe8 0xb0 79",
        "47 24 0x80 0x30 81",
        "48 24 0x18 0xb0 82",
        "49 24 0xb0 0x30 84",
        "50 24 0x48 0xb0 85",
        "51 24 0xe0 0x30 87",
        "52 24 0x78 0xb0 88",
        "53 24 0x10 0x30 90",
        "54 24 0xa8 0xb0 91",
        "55 24 0x40 0x30 93",
        "56 24 0xd8 0xb0 94",
        "57 24 0x70 0x30 96",
        "58 24 0x08 0xb0 97",
        "59 24 0xa0 0x30 99",
        "60 24 0x38 0xb0 100",
        "61 24 0xd0 0x30 102",
        "62 24 0x68 0xb0 103",
        "63 24 0x00 0x30 105",
        "64 24 0x98 0xb0 106",
        "65 24 0x30 0x30 108",
        "66 24 0xc8 0xb0 109",
        "67 24 0x60 0x30 111",
        "68 24 0xf8 0xb0 112",
        "69 24 0x90 0x30 114",
        "70 24 0x28 0xb0 115",
        "71 24 0xc0 0x30 117",
        "72 24 0x58 0xb0 118",
        "73 24 0xf0 0x30 120",
        "74 24 0x88 0xb0 121",
        "75 24 0x20 0x30 123",
        "76 24 0xb8 0xb0 124",
        "77 24 0x50 0x30 126",
        "78 24 0xe8 0xb0 127",
        "79 24 0x80 0x30 129",
        "80 24 0x18 0xb0 130",
        "81 24 0xb0 0x30 132",
        "82 24 0x48 0xb0 133",
        "83 24 0xe0 0x30 135",
        "84 24 0x78 0xb0 136",
        "85 24 0x10 0x30 138",
        "86 24 0xa8 0xb0 139",
        "87 24 0x40 0x30 141",
        "88 24 0xd8 0xb0 142",
        "89 24 0x70 0x30 144",
        "90 24 0x08 0xb0 145",
        "91 24 0xa0 0x30 147",
        "92 24 0x38 0xb0 148",
        "93 24 0xd0 0x30 150",
        "94 24 0x68 0xb0 151",
        "95 24 0x00 0x30 153",
        "96 24 0x98 0xb0 154",
        "97 24 0x30 0x30 156",
        "98 24 0xc8 0xb0 157",
        "99 24 0x60 0x30 159",
        "100 24 0xf8 0xb0 160",
        "101 24 0x90 0x30 162",
        "102 24 0x28 0xb0 163",
        "103 24 0xc0 0x30 165",
        "104 24 0x58 0xb0 166",
        "105 24 0xf0 0x30 168",
        "106 24 0x88 0xb0 169",
        "107 24 0x20 0x30 171",
        "108 24 0xb8 0xb0 172",
        "109 24 0x50 0x30 174",
        "110 24 0xe8 0xb0 175",
        "111 24 0x80 0x30 177",
        "112 24 0x18 0xb0 178",
        "113 24 0xb0 0x30 180",
        "114 24 0x48 0xb0 181",
        "115 24 0xe0 0x30 183",
        "116 24 0x78 0xb0 184",
        "117 24 0x10 0x30 186",
        "118 24 0xa8 0xb0 187",
        "119 24 0x40 0x30 189",
        "120 24 0xd8 0xb0 190",
        "121 24 0x70 0x30 192",
        "122 24 0x08 0xb0 193",
        "123 24 0xa0 0x30 195",
        "124 24 0x38 0xb0 196",
        "125 24 0xd0 0x30 198",
        "126 24 0x68 0xb0 199",
        "127 24 0x00 0x30 201",
        "128 24 0x98 0xb0 202",
        "129 24 0x30 0x30 204",
        "130 24 0xc8 0xb0 205",
        "131 24 0x60 0x30 207",
        "132 24 0xf8 0xb0 208",
        "133 24 0x90 0x30 210",
        "134 24 0x28 0xb0 211",
        "135 24 0xc0 0x30 213",
        "136 24 0x58 0xb0 214",
        "137 24 0xf0 0x30 216",
        "138 24 0x88 0xb0 217",
        "139 24 0x20 0x30 219",
        "140 24 0xb8 0xb0 220",
        "141 24 0x50 0x30 222",
        "142 24 0xe8 0xb0 223",
        "143 24 0x80 0x30 225",
        "144 24 0x18 0xb0 226",
        "145 24 0xb0 0x30 228",
        "146 24 0x48 0xb0 229",
        "147 24 0xe0 0x30 231",
        "148 24 0x78 0xb0 232",
        "149 24 0x10 0x30 234",
        "150 24 0xa8 0xb0 235",
        "151 24 0x40 0x30 237",
        "152 24 0xd8 0xb0 238",
        "153 24 0x70 0x30 240",
        "154 24 0x08 0xb0 241",
        "155 24 0xa0 0x30 243",
        "156 24 0x38 0xb0 244",
        "157 24 0xd0 0x30 246",
        "158 24 0x68 0xb0 247",
        "159 24 0x00 0x30 249",
        "160 24 0x98 0xb0 250",
        "161 24 0x30 0x30 252",
        "162 24 0xc8 0xb0 253",
        "163 24 0x60 0x30 255",
        "164 24 0xf8 0xb0 256",
        "165 24 0x90 0x30 258",
        "166 24 0x28 0xb0 259",
        "167 24 0xc0 0x30 261",
        "168 24 0x58 0xb0 262",
        "169 24 0xf0 0x30 264",
        "170 24 0x88 0xb0 265",
        "171 24 0x20 0x30 267",
        "172 24 0xb8 0xb0 268",
        "173 24 0x50 0x30 270",
        "174 24 0xe8 0xb0 271",
        "175 24 0x80 0x30 273",
        "176 24 0x18 0xb0 274",
        "177 24 0xb0 0x30 276",
        "178 24 0x48 0xb0 277",
        "179 24 0xe0 0x30 279",
        "180 24 0x78 0xb0 280",
        "181 24 0x10 0x30 282",
        "182 24 0xa8 0xb0 283",
        "183 24 0x40 0x30 285",
        "184 24 0xd8 0xb0 286",
        "185 24 0x70 0x30 288",
        "186 24 0x08 0xb0 289",
        "187 24 0xa0 0x30 291",
        "188 24 0x38 0xb0 292",
        "189 24 0xd0 0x30 294",
        "190 24 0x68 0xb0 295",
        "191 24 0x00 0x30 297",
        "192 24 0x98 0xb0 298",
        "193 24 0x30 0x30 300",
        "194 24 0xc8 0xb0 301",
        "195 24 0x60 0x30 303",
        "196 24 0xf8 0xb0 304",
        "197 24 0x90 0x30 306",
        "198 0 0x28 0xb0 306",
        "199 0 0x28 0xb0 306",
        "200 0 0xc0 0xb0 306",
        "201 1 0x58 0xc0 306",
        "202 1 0xf0 0xd0 306",
        "203 2 0x88 0xf0 306",
        "204 0 0x20 0x20 306",
        "205 0 0x20 0x20 306",
        "206 0 0xb8 0x20 306",
        "207 1 0x50 0x30 306",
        "208 1 0xe8 0x40 306",
        "209 2 0x80 0x60 306",
        "210 3 0x18 0x90 306",
        "211 3 0xb0 0xc0 306",
        "212 0 0x48 0x00 306",
        "213 0 0x48 0x00 306",
        "214 0 0xe0 0x00 306",
        "215 1 0x78 0x10 306",
        "216 2 0x10 0x30 306",
        "217 2 0xa8 0x50 306",
        "218 3 0x40 0x80 306",
        "219 3 0xd8 0xb0 306",
        "220 4 0x70 0xf0 306",
        "221 0 0x08 0x40 306",
        "222 0 0x08 0x40 306",
        "223 0 0xa0 0x40 306",
        "224 1 0x38 0x50 306",
        "225 1 0xd0 0x60 306",
        "226 2 0x68 0x80 306",
        "227 3 0x00 0xb0 306",
        "228 3 0x98 0xe0 306",
        "229 0 0x30 0x20 306",
        "230 0 0x30 0x20 306",
        "231 0 0xc8 0x20 306",
        "232 1 0x60 0x30 306",
        "233 1 0xf8 0x40 306",
        "234 2 0x90 0x60 306",
        "235 3 0x28 0x90 306",
        "236 3 0xc0 0xc0 306",
        "237 0 0x58 0x00 306",
        "238 0 0x58 0x00 306",
        "239 0 0xf0 0x00 306",
        "240 1 0x88 0x10 306",
        "241 -1 0x68 0x00 306",
        "242 -2 0xd0 0xe0 305",
        "243 -2 0x38 0xc0 305",
        "244 -3 0xa0 0x90 305",
        "245 -3 0x08 0x60 305",
        "246 -4 0x70 0x20 305",
        "247 -5 0xd8 0xd0 304",
        "248 -5 0x40 0x80 304",
        "249 -6 0xa8 0x20 304",
        "250 -6 0x10 0xc0 303",
        "251 -7 0x78 0x50 303",
        "252 -8 0xe0 0xd0 302",
    ];

    /// The world that leg was walked in: floor under him from row 25 down, and a pipe four
    /// cells wide whose face begins at absolute pixel 320.
    ///
    /// Row 25 is where the cartridge's feet probe lands at Y 176, because the decoded grid
    /// is cropped by `TOP_CROP_PIXELS`: grid row `r` covers screen pixels `[8r+8, 8r+16)`,
    /// and his feet pixel is 176 + 32 = 208, which is row 25. The side probe is at
    /// 176 + 24 = 200, one grid row higher. That one-row difference is the whole reason he
    /// comes to rest at X 306 and not at 312 or 320: 306 + 13 = 319 is still column 39, and
    /// 307 + 13 is column 40. A clause that asked about `Sketch::row` instead of the row
    /// above it would find the floor and refuse every step of the walk.
    struct PipeAt40;

    impl Ground for PipeAt40 {
        fn support(&self, column: i16, row: i16) -> Support {
            let floor = row >= 25;
            let pipe = (40..=43).contains(&column) && (21..=24).contains(&row);
            if floor || pipe {
                Support::Solid
            } else {
                Support::Air
            }
        }
    }

    /// The leg in the sketch against the cartridge: 252 frames, four numbers each.
    ///
    /// What is under test is not that a model survives a walk. One push zeroes the byte; the
    /// byte climbs by $98 a frame; the next push needs byte and remainder to sum past 16
    /// again. So the six push frames and the gaps between them -- 6, 8, 9, 8, 8 -- fall out
    /// of the residue law, and not one of them is written into this test. That is also what
    /// makes it a check on the sign of the remainder: on the west leg the two readings part
    /// company at f242, where the cartridge pays one pixel west and leaves `$e0` and a
    /// truncated reading leaves `$20`.
    /// What one walk into the face produced.
    struct WallWalk {
        /// Frames where the model parted from the cartridge's four numbers.
        part: Vec<String>,
        pushes: Vec<u64>,
        stopped: Vec<u64>,
        final_x: u16,
        push_paid: u64,
        push_idle: u64,
        row_wall: u64,
        row_free: u64,
    }

    /// The 252-frame leg, walked under a stated sideways law.
    ///
    /// One harness, two arms, so a difference between them is the law's and not the harness's.
    /// The leg is the cartridge's own record -- byte, `$0705`, `$0400`, X -- and it was taken at
    /// Y 176, where `y & 15 == 0`: the two laws ask the same RING cell there (see
    /// `rom_side_row_is_what_the_mover_already_asks` in `ring_ground`), so what this leg can
    /// test is the other two differences, the size of the push and the frames it is asked on.
    fn wall_walk(law: SideLaw) -> WallWalk {
        let east = Press {
            down: false,
            jump: false,
            direction: 1,
            run: false,
        };
        let west = Press {
            down: false,
            jump: false,
            direction: -1,
            run: false,
        };
        let mut world = Sketch::new(PipeAt40);
        world.side_law = law;
        world.x = 40;
        world.y = 176;
        world.take_off_y = 176;

        let mut part = Vec::new();
        let mut pushes = Vec::new();
        let mut stopped = Vec::new();
        for row in LEG {
            let mut cells = row.split_whitespace();
            let nibble = |cell: &str| {
                u8::from_str_radix(cell.trim_start_matches("0x"), 16)
                    .unwrap_or_else(|why| panic!("bad cell {cell}: {why}"))
            };
            let frame: u64 = cells.next().unwrap().parse().unwrap();
            let byte: i8 = cells.next().unwrap().parse().unwrap();
            let frac = nibble(cells.next().unwrap());
            let pos = nibble(cells.next().unwrap());
            let x: u16 = cells.next().unwrap().parse().unwrap();
            if frame == 0 {
                assert_eq!(
                    (world.h_speed, world.sub_v, world.sub_x, world.x),
                    (byte, frac, pos >> 4, x),
                    "the handover row is what the sketch starts from"
                );
                continue;
            }
            let press = if frame <= 240 { east } else { west };
            assert_eq!(
                world.step(press),
                Contact::Nothing,
                "frame {frame} met an animal in a world with none"
            );
            if world.wall.is_some() {
                pushes.push(frame);
            }
            if world.last_move == Move::Stopped {
                stopped.push(frame);
            }
            if (world.h_speed, world.sub_v, world.sub_x, world.x) != (byte, frac, pos >> 4, x) {
                part.push(format!(
                    "  f{frame}: model byte {} $0705 {:02x} $0400 {:02x} X {} / ROM byte {} \
                     $0705 {:02x} $0400 {:02x} X {}",
                    world.h_speed,
                    world.sub_v,
                    world.sub_x,
                    world.x,
                    byte,
                    frac,
                    pos >> 4,
                    x
                ));
            }
        }

        WallWalk {
            part,
            pushes,
            stopped,
            final_x: world.x,
            push_paid: world.side_push_paid,
            push_idle: world.side_push_idle,
            row_wall: world.side_row_wall,
            row_free: world.side_row_free,
        }
    }

    /// The published arm, unchanged: the leg's four numbers, its six push frames and the six
    /// frames of sideways grace after them.
    #[test]
    fn a_wall_takes_the_pixels_back_and_the_pad_with_them() {
        let walk = wall_walk(SideLaw::Legacy);
        let few: Vec<&str> = walk.part.iter().take(6).map(String::as_str).collect();
        assert!(
            walk.part.is_empty(),
            "{} of {} frames parted from the cartridge. First few:{} {}",
            walk.part.len(),
            LEG.len() - 1,
            "\n",
            few.join("\n")
        );
        assert_eq!(
            walk.pushes,
            vec![198u64, 204, 212, 221, 229, 237],
            "which frames a face owned"
        );
        assert_eq!(
            walk.stopped,
            vec![199u64, 205, 213, 222, 230, 238],
            "every push is followed by exactly one frame that asks the sideways clock nothing"
        );
        assert!(
            walk.final_x <= 306,
            "the face let him through as far as {}",
            walk.final_x
        );
        assert_eq!(
            (walk.row_wall, walk.row_free),
            (0, 0),
            "the legacy arm asks one row and so can never disagree with itself"
        );
    }

    /// The clause arm against the same cartridge record.
    ///
    /// MEASURED here, not derived: what the numbers come out as is printed, and the assertions
    /// are the ones this lane is willing to defend -- he must not get through the face, the
    /// push counters must account for every frame a wall was named on, and the two rows are the
    /// same cell at this Y so the row cannot be the reason for anything. Whether the byte trail
    /// still matches is the finding, and the numbers below are what it was measured to be.
    #[test]
    fn the_rom_side_law_walks_the_same_wall() {
        let walk = wall_walk(SideLaw::RomRow);
        let few: Vec<&str> = walk.part.iter().take(6).map(String::as_str).collect();
        assert!(
            walk.part.is_empty(),
            "{} of {} frames parted from the cartridge. First few:{} {}",
            walk.part.len(),
            LEG.len() - 1,
            "\n",
            few.join("\n")
        );
        assert!(
            walk.final_x <= 306,
            "the face let him through as far as {}",
            walk.final_x
        );
        assert_eq!(
            (walk.row_wall, walk.row_free),
            (0, 0),
            "Y 176 is `y & 15 == 0`: the two laws cannot name different cells here"
        );
        assert_eq!(
            walk.push_paid + walk.push_idle,
            walk.pushes.len() as u64,
            "every frame this arm named a wall on is counted once, paid or not"
        );
        assert_eq!(
            walk.pushes,
            vec![198u64, 204, 212, 221, 229, 237],
            "MEASURED: the same six frames own the wall under `$DF4B`'s answer at this Y"
        );
        assert_eq!(
            walk.push_idle, 0,
            "MEASURED: no push on an unpaid frame in this leg"
        );
    }

    /// A body over a pit falls, and the sketch takes his control away at the bottom.
    ///
    /// This was the module's defect record, `the_sketch_hovers_over_a_pit_and_cannot_kill_
    /// him_there_yet`, and it is now its opposite. Measured on 2026-11-27 before the fix: a
    /// held jump east off a ledge in an all-air picture froze `y` at 175 against a take-off
    /// of 176 from frame 10 to frame 119, `in_control` true throughout, no contact ever
    /// reported - a search that ran on that picture was handed an infinite ledge under every
    /// pit in every level. Two things had to change to write this test: the descent had to
    /// stop being capped at the height he came from ([`fallen_past_apex_pixels`]), and the
    /// frame that arrives somewhere had to be asked about the row it **arrived** at
    /// ([`Sketch::land_or_fall`]) instead of the row it left.
    ///
    /// The assertion is deliberately about the two things a search acts on - he keeps
    /// falling, and the sketch stops pretending he can act - and about the row the second
    /// one happens at, not about a pixel count that would just restate the ladder.
    #[test]
    fn a_body_over_a_pit_falls_and_loses_his_control_at_the_bottom() {
        let air = TileMap {
            tiles: vec![0x24; 64 * 32],
            columns: 64,
            empty: 0x24,
        };
        let mut world = Sketch::new(air);
        world.x = 40;
        world.y = 176;
        world.take_off_y = 176;
        world.grounded = true;
        let _ = world.step(Press {
            down: false,
            jump: true,
            direction: 1,
            run: true,
        });
        let mut lost_at: Option<(u64, i16)> = None;
        for frame in 1..=200u64 {
            let _ = world.step(Press {
                down: false,
                jump: false,
                direction: 1,
                run: true,
            });
            if !world.in_control && lost_at.is_none() {
                lost_at = Some((frame, world.y));
            }
        }
        assert!(!world.grounded, "he is not standing on anything");
        assert!(world.y > 400, "he is {} px below where he started", world.y);
        let (frame, at) = lost_at.expect("a body below the field stops being a body");
        assert!(
            carry_row(at + PLAYER_FEET_OFFSET_PIXELS) >= BELOW_THE_FIELD_ROW,
            "control was taken on frame {frame} at y {at}, which is not below the field"
        );
    }

    /// Walking off a ledge is a fall the model could not express at all: `grounded = false`
    /// had one writer, the jump press.
    ///
    /// The cartridge marks the two starts apart in `$001D` - `0 -> 1` is a press, `0 -> 2` is
    /// the floor stopping existing - and SMB-140 counted 140 of the second kind in 547 dumps.
    /// What ships now is not a ramp keyed on a frame count: it is the mover at `$BFD7`, fed the
    /// gravity byte arm 2 latches at `$B36D` and the residue the last landing left in `$0416`.
    /// Two bodies walk off the same ledge with different histories and drop different amounts,
    /// so the two classes get one test each, and the vectors are the ones RESIDUE-01 read off
    /// the specimens in its `B3_sketch_state.log` rather than numbers this file liked.
    ///
    /// The class this one: a body that never pressed A this life. It carries the boot pair --
    /// `$070A = $28` from `$9138`, `$0416 = 0`, force zero -- and the lead-in three frames of
    /// nothing before the first whole pixel is that `$28` climbing a 16-bit force, not a fitted
    /// delay. A model that seeds gravity with nothing at all hovers (0,0,0,0,... forever),
    /// which is the price of the old constructor seed and is what the first assertion is for.
    #[test]
    fn a_walk_off_by_a_body_that_never_jumped_falls_on_the_boot_gravity() {
        let air = TileMap {
            tiles: vec![0x24; 64 * 32],
            columns: 64,
            empty: 0x24,
        };
        let mut world = Sketch::new(air);
        world.x = 40;
        world.y = 176;
        world.take_off_y = 176;
        world.grounded = true;
        assert_eq!(
            (world.release_gravity, world.hold_gravity),
            (0x28, 0x28),
            "$9138 writes $070A with $28 at level start, so a never-jumped body is not weightless"
        );
        let mut drops = Vec::new();
        let mut before = world.y;
        for _ in 0..12 {
            let _ = world.step(Press {
                down: false,
                jump: false,
                direction: 1,
                run: false,
            });
            drops.push(world.y - before);
            before = world.y;
        }
        assert!(!world.grounded, "the floor stopped being there on frame 1");
        assert_eq!(
            drops,
            vec![0, 0, 0, 0, 1, 1, 1, 1, 1, 2, 1, 2],
            "drop per frame off a ledge, for a body whose only gravity byte is the boot $28"
        );
    }

    /// The other class: jumped, landed, then walked. The landing zeroes the force and leaves
    /// the residue (`$DD44` writes `$009F:$0433` and never `$0416`), and the jump's row leaves
    /// its release byte in `$070A`, so this body is heavier than the one above and starts
    /// moving a frame earlier -- from a residue of `$b0`, the first pixel arrives on frame 2.
    ///
    /// The pair is posed at `$20`/`$70`, one hold short of latched, to pin the OTHER half of
    /// arm 2: `$B36D` swaps unconditionally, with none of `$B376`'s tests, so a no-floor frame
    /// spends the release byte whatever the hold byte claims. A real body of this class arrives
    /// with `$70`/`$70` already, because the flight's own latch fired on the way down.
    #[test]
    fn a_walk_off_after_a_jump_spends_the_residue_and_the_release_byte() {
        let air = TileMap {
            tiles: vec![0x24; 64 * 32],
            columns: 64,
            empty: 0x24,
        };
        let mut world = Sketch::new(air);
        world.x = 40;
        world.y = 176;
        world.take_off_y = 176;
        world.grounded = false;
        world.air_frames = 0;
        world.v_residue = 0xb0;
        world.v_force = 0;
        world.hold_gravity = 0x20;
        world.release_gravity = 0x70;
        let mut drops = Vec::new();
        let mut before = world.y;
        for _ in 0..14 {
            let _ = world.step(Press {
                down: false,
                jump: false,
                direction: 1,
                run: false,
            });
            drops.push(world.y - before);
            before = world.y;
        }
        assert_eq!(
            world.hold_gravity, 0x70,
            "$B36D latches the release byte on the no-floor frame, with no test at all"
        );
        assert_eq!(
            drops,
            vec![0, 1, 1, 1, 2, 2, 2, 3, 4, 4, 4, 4, 5, 4],
            "drop per frame off a ledge, from the residue and release byte a jump leaves behind"
        );
    }

    /// A ledge one row below the one he left is the ledge the old code could not see.
    ///
    /// The row it asked was always the row he left, so a lower surface did not exist until
    /// he fell past his own take-off row, and then the landing it chose was flush with the
    /// take-off anyway. The sweep is what makes a step down a landing: he rests on the top
    /// pixel of the row that caught him, which is [`rest_feet_at_row`], and `Situation::row`
    /// reports the same row - the row a search reasons about and the row physics asked about
    /// are one number again.
    #[test]
    fn a_lower_ledge_catches_him_at_its_own_top_pixel() {
        let mut tiles = vec![0x24u8; 64 * 32];
        // The ledge he stands on ends at column 12; a floor four rows lower runs the
        // whole width, so wherever he falls he meets row 27.
        for col in 0..12 {
            tiles[25 * 64 + col] = 0x2c;
        }
        for col in 0..64 {
            tiles[27 * 64 + col] = 0x2c;
        }
        let mut world = Sketch::new(TileMap {
            tiles,
            columns: 64,
            empty: 0x24,
        });
        world.x = 8;
        world.y = 176;
        world.take_off_y = 176;
        world.grounded = true;
        let mut frames = 0;
        while world.grounded && frames < 400 {
            let _ = world.step(Press {
                down: false,
                jump: false,
                direction: 1,
                run: false,
            });
            frames += 1;
        }
        while !world.grounded && frames < 400 {
            let _ = world.step(Press {
                down: false,
                jump: false,
                direction: 1,
                run: false,
            });
            frames += 1;
        }
        assert!(world.grounded, "row 27 runs the whole width, so he lands");
        assert_eq!(
            world.feet_y(),
            rest_feet_at_row(27),
            "he rests on the top pixel of the row that caught him"
        );
        assert_eq!(world.row(), 27, "and the situation reports that same row");
        assert!(
            world.in_control,
            "row 27 is inside the field, so he is alive"
        );
    }

    /// A lift catches a body that never jumped, and puts him exactly on its top pixel.
    ///
    /// SMB-139 read the cartridge's three catch arms and SMB-140 counted the mounts: of 106
    /// real mounts in the ride tapes, the frame before had `$001D` of 1 on 63 and **2 on
    /// 43** - a body that had simply fallen onto the car. And on all 106, the frame he
    /// mounted, the frame after and the frame after that read `carTop - feet == 0` and
    /// `hisY == carY - 32`: no settle, no drift, the surface pixel on frame 1. That is the
    /// pair of numbers this test asserts, and they come out of [`Floor::catches`] and the
    /// rest rule rather than being written in here.
    #[test]
    fn a_lift_catches_a_body_that_never_jumped_and_sets_him_on_its_top() {
        let air = TileMap {
            tiles: vec![0x24; 64 * 32],
            columns: 64,
            empty: 0x24,
        };
        let mut world = Sketch::new(air);
        world.x = 40;
        world.y = 176;
        world.take_off_y = 176;
        world.grounded = false;
        world.floors = vec![Floor {
            x: 40,
            surface_y: 224,
            dx: 0,
            dy: 0,
            car: None,
            box_row: 5,
            source: FloorSource::Lift(0x28),
        }];
        let mut frames = 0;
        while !world.grounded && frames < 60 {
            let _ = world.step(Press::REST);
            frames += 1;
        }
        assert!(world.grounded, "the car caught him within 60 frames");
        assert_eq!(
            world.feet_y(),
            224,
            "his feet are on the car's own Y byte, gap 0, on the mount frame"
        );
        assert_eq!(world.y, world.feet_y() - PLAYER_FEET_OFFSET_PIXELS);
        assert_eq!(
            world.take_off_y, world.y,
            "and the next fall is measured from where he now stands"
        );
    }

    /// A picture that cannot answer is not a picture that says air.
    ///
    /// [`TileMap::support`] abstains past the last column it was ever drawn, and the
    /// camera-limit gym exists because the cartridge really does keep a body standing on
    /// ground nobody has painted yet. A walk-off test that folded `Unknown` into `Air`
    /// would drop him through the edge of every map this project has not finished reading,
    /// which is a bug that reads as a level being harder than it is.
    #[test]
    fn an_unanswered_cell_holds_him_up_and_does_not_drop_him() {
        let mut tiles = vec![0x00u8; 4 * 32];
        for row in 25..32 {
            for col in 0..4 {
                tiles[row * 4 + col] = 0x2c;
            }
        }
        let mut world = Sketch::new(TileMap {
            tiles,
            columns: 4,
            empty: 0x00,
        });
        // x 100 is columns 12 and 14: four columns were ever drawn, so both feet abstain.
        world.x = 100;
        world.y = 176;
        world.take_off_y = 176;
        world.grounded = true;
        for _ in 0..20 {
            let _ = world.step(Press::REST);
        }
        assert_eq!(
            world.support_under(world.x, world.feet_y()),
            Support::Unknown,
            "and the test below is about an abstention, not about air"
        );
        assert!(world.grounded, "nobody said there was nothing under him");
        assert_eq!(world.y, 176, "so he is exactly where he was");
    }

    /// The regression net for the whole change: a jump straight up from flat ground puts
    /// him back on the pixel he left, to the byte.
    ///
    /// The **frame** he lands on is not part of the net and legitimately moved. Before
    /// SMB-140 the descent was capped at the height he came from, so `next` was flattened
    /// onto the take-off row and he was landed a frame early from two pixels up - a
    /// teleport wearing a landing. The honest rule is that a body is caught on the frame its
    /// feet reach the surface, which is one frame later and arrives instead of snapping.
    /// What must not move is where he ends up.
    #[test]
    fn a_jump_straight_up_returns_to_the_pixel_it_left_from() {
        let floor = |_c: i16, row: i16| {
            if row >= 3 {
                Support::Solid
            } else {
                Support::Air
            }
        };
        let mut world = Sketch::new(floor);
        world.x = 400;
        world.y = 0;
        world.take_off_y = 0;
        world.grounded = true;
        let _ = world.step(Press {
            down: false,
            jump: true,
            direction: 0,
            run: false,
        });
        let mut frames = 1;
        let mut highest = world.y;
        while !world.grounded && frames < 200 {
            let _ = world.step(Press::REST);
            frames += 1;
            highest = highest.min(world.y);
        }
        assert!(frames > 5, "a one-frame hop is not a jump to measure");
        assert!(highest < -20, "he went up by {} px", -highest);
        assert!(world.grounded, "and came down");
        assert_eq!(world.y, 0, "on the pixel he left, to the byte");
        assert_eq!(world.take_off_y, 0, "restated from where he stands now");
    }

    /// A `Slot` array is all `lift_floors` needs, which is the point: every number in the
    /// `Floor` it returns is a byte someone read out of RAM.
    fn slot(index: usize, kind: u8, active: bool, x: u16, y: u16, box_row: u8) -> Slot {
        Slot {
            // TRANCHE-01 ruling 2: `lift_floors` reads position and box only, so the port's two new
            // projections take the neutral 0 / false here.
            wake_timer: 0,
            contact_latched: false,
            index,
            kind,
            active,
            state: 0,
            facing: 0,
            x,
            y,
            rider: 0xFF,
            box_row,
            motion: 0,
            velocity_hi: 0,
            velocity_lo: 0,
            y_remainder: 0,
            x_remainder: 0,
        }
    }

    /// 3-3's patrol car, slot 1, frame 121 of `lift-3-3.txt`, byte for byte.
    ///
    /// `$006E/$0087` = 0x01E0, `$00B6/$00CF` = 0x0140, `$049A+1` = 6, `$03A2+1` = 0xFF with
    /// nobody aboard, and the five motion bytes `$0058`/`$00A0`/`$0434`/`$0417`/`$0401` all
    /// zero, under `$0009` = 0x1F. Frame 122 of the same recording reads X 0x01DF with
    /// `$0401` at 0xF0.
    fn patrol_car() -> Slot {
        Slot {
            // TRANCHE-01 ruling 2: 3-3's recording predates $0796+n and $0491&1 and no assertion reads
            // them, so 0 / false leaves the byte-for-byte claim about the bytes it quotes.
            wake_timer: 0,
            contact_latched: false,
            index: 1,
            kind: 0x28,
            active: true,
            state: 0,
            facing: 0,
            x: 0x01E0,
            y: 0x0140,
            rider: 0xFF,
            box_row: 6,
            motion: 0x00,
            velocity_hi: 0x00,
            velocity_lo: 0x00,
            y_remainder: 0x00,
            x_remainder: 0x00,
        }
    }

    /// 7-4's drop lift, slot 0, frame 150 of `lift-7-4-ride.txt`, byte for byte.
    ///
    /// `$03A2+0` = 0xFF because the two frames of that recording before the rider arrived read
    /// 0xFF and touched nothing; the drop is the one lift in the family that only moves once
    /// somebody is on it.
    fn drop_car() -> Slot {
        Slot {
            // TRANCHE-01 ruling 2: same reason as the patrol car -- the 7-4 drop-lift recording has no
            // such byte, so the neutral 0 / false cannot contradict it.
            wake_timer: 0,
            contact_latched: false,
            index: 0,
            kind: 0x29,
            active: true,
            state: 0,
            facing: 0,
            x: 0x0120,
            y: 0x0170,
            rider: 0xFF,
            box_row: 5,
            motion: 0x00,
            velocity_hi: 0x00,
            velocity_lo: 0x00,
            y_remainder: 0x00,
            x_remainder: 0x00,
        }
    }

    /// The empty array: five dead slots, kind 0, which is not a lift id.
    fn dead_slots() -> [Slot; 5] {
        [slot(0, 0, false, 0, 0, 0); 5]
    }

    /// A live lift slot becomes a floor; an animal and a dead car do not.
    ///
    /// The dead-slot rule is the one that matters. A dead slot keeps its type byte for a
    /// frame or two - SMB-113's over-count - and a floor built from the corpse of a car
    /// holds up somebody who is no longer standing there.
    #[test]
    fn only_a_live_lift_slot_becomes_a_floor() {
        let mut now = dead_slots();
        now[0] = slot(0, 0x25, true, 500, 208, 5);
        now[1] = slot(1, 0x01, true, 520, 208, 9);
        now[2] = slot(2, 0x28, false, 540, 208, 6);
        let floors = lift_floors(&now, 0x1F, 0);
        assert_eq!(
            floors.len(),
            1,
            "one car, one floor: not the goomba, not the corpse"
        );
        assert_eq!(
            (floors[0].x, floors[0].surface_y, floors[0].box_row),
            (500, 208, 5),
            "anchor and box row straight out of $006E/$00B6 and $049A+n"
        );
        assert_eq!(floors[0].source, FloorSource::Lift(0x25));
    }

    /// The ruler a ride is measured on: a car the level puts at Y 320 holds a body whose
    /// `$00CE` reads 32, and holds nothing at all if the seed keeps the level's page.
    ///
    /// The witness is frame 215 of the 3-3 program
    /// `RB40,JB20,RB27,JB44,RB1,JB44,RB2,JB16,N40,RB26,N40,LB14,N8,RB30,N150`, played by
    /// `replay --program` and recorded byte for byte in
    /// `~/.local/state/smb/PF130/lead/rerun-rw-3-3-ride2.txt`: slot 1 holds the [`patrol_car`]
    /// while `$00B5` reads 1 and `$00CE` reads 32, which is `$DC21`'s `hisY := carY - $20`
    /// stated in the level's ruler. With the page folded the floor is at 64, one pixel under
    /// feet at 32 + [`PLAYER_FEET_OFFSET_PIXELS`], and the ride runs 40 frames with no Y
    /// difference at all; unfolded it sits 256 px lower, `--lifts` and `--no-lifts` print the
    /// same null, and he falls 48 px by frame 233. That null is why SMB-171's object channel
    /// had never held a rider.
    #[test]
    fn a_seeded_car_is_folded_into_the_ruler_of_the_body_it_carries() {
        let mut now = dead_slots();
        now[1] = patrol_car();
        let floors = lift_floors(&now, 0x1F, 1);
        assert_eq!(floors.len(), 1);
        assert_eq!(
            floors[0].surface_y,
            0x0140 - 256,
            "the car's Y 320 is the shadow's Y 64"
        );
        assert_eq!(
            floors[0].car.map(|car| car.y_page),
            Some(0),
            "the car folds with its anchor: the next frame restates the anchor from the car"
        );
        let air = TileMap {
            tiles: vec![0x24; 64 * 32],
            columns: 64,
            empty: 0x24,
        };
        let mut world = Sketch::new(air);
        world.floors = floors;
        world.x = 0x01E0 + 8;
        world.y = 32;
        world.take_off_y = 32;
        world.grounded = true;
        assert_eq!(
            world.floors[0].holds(world.x, world.feet_y()),
            Some(true),
            "a rider at $00CE 32 stands on a car the level put at 320"
        );
        // The unfolded seed, spelled out so the cost of one byte of ruler is visible: the
        // same car, asked of the same body, says no, and the fall law takes him.
        let unfolded = lift_floors(&now, 0x1F, 0);
        assert_eq!(unfolded[0].holds(world.x, world.feet_y()), Some(false));
    }

    /// Half a fold is worse than none, and this is the frame that proves it.
    ///
    /// The first repair SMB-180 tried folded `Floor::surface_y` and left the `Car` inside it
    /// alone. At the seed the floor held -- `holds` answered `Some(true)` at feet 64 against a
    /// surface at 64 -- and the rollout still dropped him, because `Sketch::step_inner`
    /// restates `surface_y` from `step.y` at the end of the frame that steps the car. One
    /// frame is all it took. Pinned here because the bug is invisible at the seed, which is
    /// where anyone looks.
    #[test]
    fn half_a_fold_puts_the_256_back_on_the_frame_the_car_steps() {
        let mut now = dead_slots();
        now[1] = patrol_car();
        let mut floors = lift_floors(&now, 0x1F, 1);
        floors[0].car.as_mut().expect("a $28 has a law").y_page = 1;
        let air = TileMap {
            tiles: vec![0x24; 64 * 32],
            columns: 64,
            empty: 0x24,
        };
        let mut world = Sketch::new(air);
        world.floors = floors;
        world.x = 0x01E0 + 8;
        world.y = 32;
        world.take_off_y = 32;
        world.grounded = true;
        assert_eq!(
            world.floors[0].holds(world.x, world.feet_y()),
            Some(true),
            "the seed itself looks right: that is what made this hard to see"
        );
        let _ = world.step(Press::REST);
        assert_eq!(
            world.floors[0].surface_y, 0x0140,
            "the car restated its own Y, and the level's ruler came back with it"
        );
        assert!(!world.grounded, "and the rider was dropped on that frame");
    }

    /// One observed frame says how the cartridge will move the car on the frame ahead.
    ///
    /// This is the whole reason `lift_floors` stopped taking a previous frame. The witness is
    /// [`patrol_car`], frame 121 of the 3-3 recording: X 0x01E0 with every motion byte zero,
    /// and frame 122 reads X 0x01DF. There was no earlier frame to difference against, and
    /// nothing about 0x01E0 looks like motion - which is exactly the class of floor the
    /// subtraction got wrong, since SMB-170 scored that predictor at 1.51 % twenty frames
    /// out on the same id.
    #[test]
    fn a_lift_floor_moves_by_the_law_and_not_by_a_subtraction() {
        let mut now = dead_slots();
        now[1] = patrol_car();
        let floors = lift_floors(&now, 0x1F, 0);
        assert_eq!(floors.len(), 1);
        assert_eq!(
            (floors[0].x, floors[0].dx, floors[0].dy),
            (0x01E0, -1, 0),
            "f121 -> f122: one px west, and a `$28` has no vertical law to move it on"
        );
        assert!(
            floors[0].car.is_some(),
            "the car rides along with its floor"
        );

        let mut balance = dead_slots();
        balance[0] = slot(0, 0x24, true, 500, 208, 5);
        let floors = lift_floors(&balance, 0x1F, 0);
        assert_eq!(floors.len(), 1, "a balance lift is a floor like any other");
        assert_eq!(
            (floors[0].car.is_some(), floors[0].dx, floors[0].dy),
            (false, 0, 0),
            "and its law is a named gap, not a reading: $24's handler writes its partner car"
        );
    }

    /// The floor keeps walking after its first pixel, on an accumulator no difference shows.
    ///
    /// Twenty-six frames, every one of them from the recording: the 3-3 patrol car holds at
    /// 0x01DF for nine frames while `$0401` runs F0 E0 D0 C0 A0 80 60 40 10, then steps
    /// again, and again faster - 0x01DE for five frames, 0x01DD for three, 0x01DC for three,
    /// 0x01DB for three, 0x01DA for two, 0x01D9. Seven pixels in twenty-six frames is a
    /// quarter of a pixel a frame, which is what "a moving platform" means for a `$28`. A car
    /// that spent its one pixel and froze fails on frame 10; a car that ignored its
    /// accumulator fails everywhere.
    #[test]
    fn a_ride_walks_twenty_six_recorded_frames_on_its_own_accumulator() {
        let trail: [u16; 26] = [
            0x01DF, 0x01DF, 0x01DF, 0x01DF, 0x01DF, 0x01DF, 0x01DF, 0x01DF, 0x01DF, 0x01DE, 0x01DE,
            0x01DE, 0x01DE, 0x01DE, 0x01DD, 0x01DD, 0x01DD, 0x01DC, 0x01DC, 0x01DC, 0x01DB, 0x01DB,
            0x01DB, 0x01DA, 0x01DA, 0x01D9,
        ];
        let air = TileMap {
            tiles: vec![0x24; 64 * 32],
            columns: 64,
            empty: 0x24,
        };
        let mut world = Sketch::new(air);
        let mut now = dead_slots();
        now[1] = patrol_car();
        world.floors = lift_floors(&now, 0x1F, 0);
        world.x = 0x01E0 + 8;
        world.y = 0x0140 - PLAYER_FEET_OFFSET_PIXELS;
        world.take_off_y = world.y;
        world.grounded = true;
        assert_eq!(
            world.floors[0].holds(world.x, world.feet_y()),
            Some(true),
            "he starts the run standing on the car"
        );
        for (index, expected) in trail.iter().enumerate() {
            let _ = world.step(Press::REST);
            let frame = 122 + index;
            assert_eq!(world.floors[0].x, *expected, "the car on frame f{}", frame);
            assert!(world.grounded, "and he is still on it on frame f{}", frame);
            // The promise written on `Floor::dx`: on the frame that ends here it already
            // names the step the NEXT frame takes, read off the same recording. A `dx` left
            // holding the step just taken - which is what it is inside the frame - is caught
            // here on f122 and f131 rather than by a planner two hundred frames later.
            if index + 1 < trail.len() {
                let ahead = i16::try_from(trail[index + 1].abs_diff(*expected)).unwrap();
                assert_eq!(
                    world.floors[0].dx, -ahead,
                    "the forecast on frame f{}",
                    frame
                );
            }
            assert_eq!(
                world.floors[0].dy, 0,
                "and a `$28` has no vertical law, f{}",
                frame
            );
        }
        assert_eq!(
            world.x,
            0x01E0 + 8 - 7,
            "seven steps west, and the rider went with the car every one of them"
        );
    }

    /// The rollout knows who is aboard, and a recording never can.
    ///
    /// This is SMB-170's rider-byte finding spent on a capability. The witness is
    /// [`drop_car`], frame 150 of the 7-4 recording: frames 151 and 152 of it read
    /// `$03A2+0` = 0xFF and touch nothing; 153 is the frame a rider arrived on, and `$0434+0`
    /// becomes 0x7F; 154 reaches 0xFE with `$0417+0` at 0x7F; 155 is the first pixel, Y
    /// 0x0171. So one observed frame - all a seed gets - has to answer "not moving", and the
    /// first frame of a rollout that can see him standing there has to answer otherwise. The
    /// byte cannot do both, and the overlap can.
    #[test]
    fn a_drop_lift_falls_when_the_sketch_knows_he_is_the_one_aboard() {
        let air = TileMap {
            tiles: vec![0x24; 64 * 32],
            columns: 64,
            empty: 0x24,
        };
        let mut now = dead_slots();
        now[0] = drop_car();

        let mut world = Sketch::new(air.clone());
        world.floors = lift_floors(&now, 0x3C, 0);
        world.x = 0x0120 + 8;
        world.y = 0x0170 - PLAYER_FEET_OFFSET_PIXELS;
        world.take_off_y = world.y;
        world.grounded = true;
        assert_eq!(
            world.floors[0].dy, 0,
            "the seed reads $03A2 = $FF and dares not move it, as f151 and f152 did"
        );
        let _ = world.step(Press::REST);
        let _ = world.step(Press::REST);
        assert_eq!(
            world.floors[0].surface_y, 0x0170,
            "f153 and f154: velocity gathering, no pixel spent yet"
        );
        let _ = world.step(Press::REST);
        assert_eq!(
            world.floors[0].surface_y, 0x0171,
            "f155: the first pixel down"
        );
        assert_eq!(
            world.feet_y(),
            0x0171,
            "and he came down with the car instead of being left standing over a pit"
        );
        assert!(world.grounded, "a falling lift is still a floor");

        let mut nobody = Sketch::new(air);
        nobody.floors = lift_floors(&now, 0x3C, 0);
        nobody.x = 0x0120 + 400;
        nobody.y = 0x0170 - PLAYER_FEET_OFFSET_PIXELS;
        nobody.take_off_y = nobody.y;
        nobody.grounded = false;
        for _ in 0..6 {
            let _ = nobody.step(Press::REST);
        }
        assert_eq!(
            nobody.floors[0].surface_y, 0x0170,
            "$D631 returns the moment bit 7 of $03A2 is set: nobody aboard, no drop"
        );
    }

    /// An anchor whose row byte is off the table is not automatically a shrug: no row that
    /// exists reaches this far, so the frame gets a real `false`.
    #[test]
    fn an_unread_box_row_abstains_on_top_of_him_and_proves_a_no_from_afar() {
        let unread = Floor {
            x: 1000,
            surface_y: 208,
            dx: 0,
            dy: 0,
            car: None,
            box_row: 12,
            source: FloorSource::Lift(0x28),
        };
        assert_eq!(unread.box_at(), None, "row 12 has no box");
        assert_eq!(
            unread.holds(1000, 208),
            None,
            "a car under him whose size was never read cannot say"
        );
        assert_eq!(
            unread.holds(1600, 208),
            Some(false),
            "and 600 px away, no row in the cartridge could hold him"
        );
    }

    /// **Both foot columns, never a centre.** At x 40 the cartridge probes pixels 43 and 52,
    /// which are columns 5 and 6; the centre column this used to read is 5, so a ledge whose
    /// east half is under his east foot only was read as air and he fell through it.
    #[test]
    fn one_foot_on_the_ledge_is_enough_to_be_caught() {
        let mut tiles = vec![0x24u8; 64 * 32];
        // y 176 puts his feet on pixel 208, which is the TOP edge of atlas row 25, so row
        // 25 is the row that carries him. Column 6 is his **east** foot at x 40.
        tiles[25 * 64 + 6] = 0x2c;
        let mut world = Sketch::new(TileMap {
            tiles,
            columns: 64,
            empty: 0x24,
        });
        world.x = 40;
        world.y = 176;
        world.take_off_y = 176;
        world.grounded = false;
        let _ = world.step(Press::REST);
        assert_eq!(
            world.last_support,
            Support::Solid,
            "the east foot alone is a landing, and the centre column cannot see it"
        );
        assert!(world.grounded, "and he was caught by it");
    }

    /// A surface he cannot model leaves him falling, and says why he fell.
    ///
    /// `grounded` follows `Solid` and nothing else, so an abstention still drops him - but
    /// `last_support` keeps "he was never told" apart from "he was told there was nothing
    /// there", which is the difference a search needs before it decides whether to retry a
    /// route or trust it.
    #[test]
    fn a_surface_he_cannot_model_leaves_him_falling_but_says_why() {
        let air = TileMap {
            tiles: vec![0x24; 64 * 32],
            columns: 64,
            empty: 0x24,
        };
        let mut world = Sketch::new(air);
        world.x = 40;
        world.y = 176;
        world.take_off_y = 176;
        world.grounded = false;
        world.floors.push(Floor {
            x: 40,
            surface_y: 208,
            dx: 0,
            dy: 0,
            car: None,
            box_row: 12,
            source: FloorSource::Lift(0x27),
        });
        let _ = world.step(Press::REST);
        assert_eq!(
            world.last_support,
            Support::Unknown,
            "a car that exists, is close, and has an unread row is a maybe"
        );
        assert!(!world.grounded, "a maybe does not hold him up");
        assert!(
            world.in_control,
            "and he is well above the bottom of the field"
        );

        let far = Floor {
            x: 3000,
            surface_y: 208,
            dx: 0,
            dy: 0,
            car: None,
            box_row: 12,
            source: FloorSource::Lift(0x27),
        };
        world.floors.clear();
        world.floors.push(far);
        world.y = 176;
        world.grounded = false;
        let _ = world.step(Press::REST);
        assert_eq!(
            world.last_support,
            Support::Air,
            "the same unread byte 700 px away is a proved no, and the air stays confident"
        );
    }
}

// =======================================================================================
// The object engine, wired in: the record stream in, bodies out.
//
// `Sketch::bodies` was declared and never fed: only tests pushed to it, so a rollout had no
// objects and the search never had anything to dodge. The four pieces below are the whole of
// the wiring -- a [`Spawner`] that owns the loader's per-frame inputs and state, a body that
// carries the bytes its own laws read ([`Body`]'s new fields), the pass and the step in
// `Sketch::step_inner` where the cartridge runs them (SMB-200's tick order: camera, `$B624`
// physics, the six slots through `$C047`, the post-walk chain, then paint), and the release
// that follows the step rather than preceding it (SMB-195).
// =======================================================================================

use smb_model::death::{self, Cause};
use smb_model::loader::{FrameInput, Loader, Outcome, Placement, Reason};
use smb_model::motion::MotionBytes;

/// The cartridge, one byte at a time, at a CPU address in `$8000-$FFFF`.
///
/// Only [`Spawner`] asks for it, and only for the record stream at `($E9)`. It is a reader
/// and not an image because [`Loader::pass`] is a reader too and for the same reason: the
/// module that walks the records does not know which bank the mapper has switched, and a
/// wrong bank reads records out of another room. Shared and `Send + Sync` because a
/// `Sketch` is `Clone` and [`crate::planner`] rolls out several across one rayon pool.
pub type Prg = std::sync::Arc<dyn Fn(u16) -> u8 + Send + Sync>;

/// The level bytes the object engine reads and a rollout cannot derive.
#[derive(Clone, Copy, Debug)]
pub struct Area {
    /// `$00EA:$00E9`, this area's record-stream base -- 1-1 `$9F01`, 2-1 `$9F51`,
    /// 3-3 `$9E59`, 7-4 `$9E0A` (all 32 in SMB-209) -- a cartridge address. Per area and NOT
    /// per recording: SMB-197 lost 56 frames of 258 915 to a caller that read it once at
    /// frame 0 and then played a restart against the stream of the room it happened to
    /// start in. It is a field of [`Spawner`] rather than a private copy for exactly that
    /// reason: a caller whose view of the area changes writes it, and every pass uses the
    /// value the frame has. The sketch keeps no cache of its own to go stale.
    pub base: u16,
    /// `$06CC`, the placement gate: level data with one modifier, `inc $06CC` at `$9047`
    /// (docs/smb-facts.md:375). A record whose byte 1 has bit 6 set is consumed with no
    /// birth while this byte is zero.
    pub gate: u8,
    /// `$076A`, which rewrites a born id `$06` into `$02` inside the pass. The corpus this
    /// crate was measured on holds it at zero, so a caller that hands the module a nonzero
    /// byte should expect its walkers to arrive as id `$02` -- an id this wiring does not
    /// model, and one it therefore logs in [`Spawner::unmodelled`] rather than step.
    pub flag: u8,
}

/// A body the loader armed in a slot that this module will not step.
///
/// Placed, occupying its slot, released by the window like anything else -- and never moved.
/// A birth that is dropped here would look like an empty stretch of level, and the whole
/// error this record exists to prevent is reading an empty stretch as a fact about the level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unmodelled {
    /// Which of the six slots took it.
    pub slot: u8,
    /// The id it was armed with.
    pub id: u8,
    /// Where it was born, absolute X.
    pub x: u16,
    /// Where it was born, on the sketch's own Y ruler, after `$C26C`'s `+8`.
    pub y: u16,
}

/// One slot this sketch released, with the arm of `$D67A` that named it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Death {
    /// The slot that was cleared.
    pub slot: u8,
    /// The id that was in it.
    pub id: u8,
    /// Which arm said so.
    pub cause: Cause,
}

/// The object engine's own inputs and state, owned by a [`Sketch`].
///
/// Every field is a byte the cartridge had at the start of the object pass, kept where the
/// frame that needs it can reach it. A rollout owns all of it except `base`, `gate` and
/// `flag`, which are the area's ([`Area`]) -- and except the mode byte, which it owns too
/// but must spend one frame late: `$0772` is written later in the frame than `$AEF9` reads it
/// (SMB-197), so [`Spawner::run_mode`] is stored behind by one and [`Spawner::pass`] consumes
/// the value it finds.
#[derive(Clone)]
pub struct Spawner {
    /// Optional background task clock, seeded through the observed world.
    pub paint: Option<smb_model::paint::State>,
    pub layout: Option<smb_model::layout::State>,
    pub layout_ruler: BodyRuler,
    pub layout_fold_page: u8,
    /// Other background producers reached without a model for their output.
    pub unmodelled_layout: u64,
    /// Whether this rollout steps the $0e births counted by the loader.
    hopper_motion: bool,
    buzzy_motion: bool,
    red_koopa_motion: bool,
    lava_bubbles: bool,
    piranhas: bool,
    /// The record stream at `($E9)`.
    prg: Prg,
    /// `$00EA:$00E9`. Written by whoever knows the area, read by every pass.
    pub base: u16,
    /// `$06CC`.
    pub gate: u8,
    /// `$076A`.
    pub flag: u8,
    /// `$0739:$073A:$073B` -- the cursor, the running page counter, the one-shot latch.
    pub loader: Loader,
    /// `$0772` **as the row behind left it**: the byte `$AEF9 cmp #$03` actually tested.
    ///
    /// One field, not two, carries the lag: the pass reads it and then walks it, so at the
    /// start of frame `t` it holds the value frame `t-1`'s row printed. The walk starts at 0
    /// on an area load and climbs one a frame to 3, which is the level-start ramp SMB-197
    /// found keyed on the wrong row -- and whose real dwell times (1 on 6 181 corpus frames,
    /// 2 on 1 589) this ramp does NOT model. What it does model is the only consequence a
    /// rollout can see: the pass runs from the fourth frame of an area and not before.
    pub run_mode: u8,
    /// `$071A:$071C`. The sketch's own camera, and the loader's whole input: `Spawner::scroll`
    /// steps it by the cartridge's own `$AF93` law (SMB-211) rather than its being a quantity
    /// to predict, and a planner that chooses his path chooses the births it reveals.
    pub camera_left: u16,
    /// Opt-in `$0723` scroll-lock flag (`$AF9D LDA $0723 / BNE $AFFB`), keeping
    /// `camera_left` stationary on scroll-locked single-screen rooms.
    pub scroll_lock: bool,
    wrapped_camera: bool,
    /// `$0755` **as the frame behind left it**: his screen X against the camera that frame
    /// ended with. `$EFC3` writes it after `$AFD4` stores the camera and `$AFA2` reads it a
    /// frame later, so the band is stale by one on purpose -- reading it fresh scores 68.4 %
    /// where the stale one scores 99.7 % (SMB-211 section 2). `None` is the frame a (re)seed
    /// leaves with no frame behind it; the first pass then uses this frame's own screen X.
    band: Option<u16>,
    /// `$0785` **one frame stale**: a countdown and not a flag -- `$DF66` arms it with `$10`,
    /// the `$8113` sweep takes one a frame, and a push re-arms it. The rule: [`Spawner::scroll`].
    latch: u8,
    /// `$000F+n` for the six slots, held as the id in each occupied slot. A stomp
    /// transformation updates this id while keeping the slot occupied; births go through
    /// [`Spawner::arm`] and deaths through [`Spawner::release`].
    pub slots: [Option<u8>; Spawner::SLOTS],
    /// Every birth this module refused to model, oldest first.
    pub unmodelled: Vec<Unmodelled>,
    /// Every slot this module released, oldest first, cause included: a body that vanishes
    /// without a named cause is the failure mode this project keeps paying for.
    pub deaths: Vec<Death>,
    /// Frames that consumed a group record through `$C71B`, counted once per frame even
    /// if multiple free slots reached group records. The individual members count as births.
    pub second_placer: u64,
    /// Bodies armed since the last reseed.
    pub births: u64,
    pub(crate) frenzy_slots: [bool; 6],
    lakitu_buffer: Option<u8>,
    pub(crate) frenzy_stops: [bool; 6],
    frenzy_queue: u8,
    /// Reseeds performed, one per area load. SMB-198: 56 in 258 915 frames of corpus, one
    /// per `$90CC` wipe, and nothing else needs one.
    pub reseeds: u64,
}

impl Spawner {
    /// The slots `$AF01`-`$AF0E` walks: six, in order, one attempt each per frame
    /// (docs/smb-facts.md:374). Slot 5 takes a record only if its id is `$2E`.
    pub const SLOTS: usize = 6;
    /// The value of `$0772` that means play: the pass gate is `>= 3` at `$AEF9`, and
    /// docs/smb-facts.md:304 makes the same byte the gate on both arms of the window test.
    pub const MODE_PLAY: u8 = 3;
    /// The screen column `$AFA5`'s `cmp #$50` puts under the scroll test: below it, nothing.
    pub const SCROLL_BAND_PX: u16 = 0x50;
    /// The column `$AFBD`'s `cmp #$70` pays the whole ask from; between the two it pays `ask-1`.
    pub const SCROLL_FOLLOW_PX: u16 = 0x70;
    const LATCH_ARM: u8 = 0x10;
    const LATCH_VETO: u8 = 2;
    /// The ids this wiring steps, and the only ids it steps.
    ///
    /// Five of the thirteen ids the corpus hands the loader, and 1 241 of its 1 290
    /// activations: `$25` 440, `$28` 476, `$29` 11 (the lifts, read out of the enemy slots and
    /// not the tiles), `$06` 309 (the walker) and `$00` 5 (the body SMB-360 caught walking).
    /// The first four are counted for this wiring by
    /// `~/.local/state/smb/PF149/birth-bytes.py` over 259 835 frames, which reproduces the
    /// plan's per-id numbers exactly -- and that script filters on THIS list, so id `$00` was
    /// invisible in it by construction. The fifth number is the same 920-dump basis asked with
    /// no id filter at all: `~/.local/state/smb/PF209/birth00/scripts/birth-all-ids.py` reads
    /// 259 835 rows and 1 290 activations, and on 5 of 5 id-$00 birth rows `$0058+n` is `$F8`
    /// with `$0046+n` = `$02` and the body moving west within eight frames.
    /// `~/.local/state/smb/PF146/sketch-bodies-plan.md` calls the old set 1 225, which is 11
    /// short: it left the eleven `$29` births out of its own sum.
    ///
    /// `$00` joined on a measurement and not on a census. Its birth entry is `$C30E`, the same
    /// routine `$06` reaches through `$C2F1`; its behaviour entry is the walker `$CA77`; and on
    /// the published 1-2 leg the cartridge walked one of these slots from 919.0 to 900.0 while
    /// this sketch held it at 919 for 38 frames: the shadow's copy of the body stood 19.0 px
    /// EAST of where the game had it (SMB-363, and [`birth_motion`] for the rate).
    ///
    /// Every id nobody has read stays out, placed, counted in [`Spawner::unmodelled`] and left
    /// where it was born. SMB-199 is why the list is not longer by one more: id `$32` is 10 of
    /// the 13 loader-blind births and [`smb_model::motion::Law::from_kind`] has no law for it.
    pub const MODELLED: [u8; 5] = [0x00, 0x06, 0x25, 0x28, 0x29];

    /// Attach the engine to a sketch for the first time -- which IS the first area load, so
    /// it counts as the one reseed [`Sketch::load_area`] owes it.
    fn new(prg: Prg, area: Area) -> Self {
        Spawner {
            paint: None,
            layout: None,
            layout_ruler: BodyRuler::Fold,
            layout_fold_page: 1,
            unmodelled_layout: 0,
            prg,
            hopper_motion: false,
            buzzy_motion: false,
            red_koopa_motion: false,
            lava_bubbles: false,
            piranhas: false,
            base: area.base,
            gate: area.gate,
            flag: area.flag,
            loader: Loader::fresh(),
            run_mode: 0,
            camera_left: 0,
            scroll_lock: false,
            wrapped_camera: false,
            band: None,
            latch: 0,
            slots: [None; Self::SLOTS],
            unmodelled: Vec::new(),
            deaths: Vec::new(),
            second_placer: 0,
            births: 0,
            frenzy_slots: [false; 6],
            lakitu_buffer: None,
            frenzy_stops: [false; 6],
            frenzy_queue: 0,
            reseeds: 1,
        }
    }

    /// The `$90CC` load wipe, as a sketch can perform it: the cursor, the page and the latch
    /// to their cold values (SMB-198: this is the only reseed the loader ever needs), the
    /// slot row and the camera with them -- `$90CC` clears `$0000-$07FF`, and `$071C` lives
    /// inside that range -- and the mode ramp back to 0 (SMB-196's fingerprint on the 56
    /// wipe frames is `$072C` and `$0772` reading 0 on 56 of 56).
    ///
    /// The new area's `base` comes in here rather than being remembered from the last one.
    fn reseed(&mut self, area: Area) {
        self.base = area.base;
        self.gate = area.gate;
        self.flag = area.flag;
        self.loader = Loader::fresh();
        self.layout = None;
        self.unmodelled_layout = 0;
        self.run_mode = 0;
        self.camera_left = 0;
        self.scroll_lock = false;
        self.band = None;
        self.latch = 0;
        self.slots = [None; Self::SLOTS];
        self.unmodelled.clear();
        self.deaths.clear();
        self.second_placer = 0;
        self.births = 0;
        self.frenzy_slots = [false; 6];
        self.reseeds += 1;
    }

    /// `$000F+n` as the frame behind left it, in the shape [`FrameInput`] wants: bit 7 counts
    /// as busy exactly as `$C04A ASL A / BCS $C05F` counts it.
    fn busy(&self) -> [bool; Self::SLOTS] {
        std::array::from_fn(|slot| self.slots[slot].is_some())
    }

    /// The two edges one frame's object pass measures against. `$B038` is the only writer of
    /// `$071B:$071D` and it stores `left + 255` (docs/smb-facts.md:292), so this is one
    /// quantity and not two.
    pub(crate) fn camera_key(&self) -> (u16, Option<u16>, u8) {
        (self.camera_left, self.band, self.latch)
    }

    pub fn camera(&self) -> death::Camera {
        death::Camera {
            left: self.camera_left,
            right: self.camera_left.wrapping_add(255),
        }
    }

    /// The id in a slot, or `None` when the slot is empty.
    pub fn slot(&self, slot: usize) -> Option<u8> {
        self.slots.get(slot).copied().flatten()
    }

    /// Arm a slot.
    ///
    /// This is the corpus invariant, enforced at the only place an id is written: **a slot's
    /// id never changes while its enable byte stays nonzero** -- 0 violations in 259 835
    /// frames of the 920-dump basis (`~/.local/state/smb/PF146/loader01/birth-kinds.py`
    /// counts the re-arm case directly). Release, then birth; never a swap. A rollout is
    /// allowed to key a body on its slot and trust `kind` for the whole of its life, and
    /// nothing else in this module would notice if that stopped being true, so it is asserted
    /// here rather than relied upon.
    pub(crate) fn arm(&mut self, slot: usize, id: u8) {
        debug_assert!(
            slot < Self::SLOTS,
            "the walk is $AF01-$AF0E: six slots, indices 0 to 5"
        );
        debug_assert!(
            self.slots.get(slot).is_none_or(|held| held.is_none()),
            "slot {slot} already holds {:?} and is being armed with {id:#04X}: \
             the cartridge releases a slot before it arms it again, and never in between",
            self.slots.get(slot).copied().flatten(),
        );
        if slot < Self::SLOTS {
            self.slots[slot] = Some(id);
        }
    }

    /// Release a slot, the `$C998` clear: the enable byte goes and the position bytes stay
    /// where they were, which is why a dump's death frame still names the body's last X.
    pub(crate) fn release(&mut self, death: &Death) {
        let slot = usize::from(death.slot);
        debug_assert!(
            self.slot(slot).is_none_or(|held| held == death.id),
            "releasing slot {} of id {} while it holds {:?}",
            death.slot,
            death.id,
            self.slot(slot),
        );
        if slot < Self::SLOTS {
            self.slots[slot] = None;
        }
        self.deaths.push(*death);
    }

    /// One frame of `$AF93`'s camera and `$C047`'s slot walk.
    ///
    /// Returns each birth and whether it reaches a handler this frame. Ordinary records
    /// replace the current slot's handler call; a group also fills later slots, which the
    /// walk will subsequently reach as busy slots.
    fn pass(
        &mut self,
        mario_x: u16,
        asked: i32,
        refused: bool,
        in_control: bool,
        counter: u8,
        maze: Option<(&mut smb_model::maze::State, u8, u8)>,
    ) -> Vec<(Body, bool)> {
        // `$AF93`-`$AFDF` first, then `$C047`. The right edge comes from the camera alone, in
        // `Spawner::camera`, so the slot walk is measured against the edge this step made.
        self.wrapped_camera = maze.is_some();
        let previous_camera = self.camera_left;
        self.scroll(mario_x, asked, refused, in_control);
        if let Some(paint) = &mut self.paint {
            paint.scroll(self.camera_left.wrapping_sub(previous_camera) as u8);
        }
        if self.run_mode >= Self::MODE_PLAY
            && self.paint.is_none_or(|p| p.allows_birth())
            && self.slots.iter().any(Option::is_none)
            && let Some((maze, y, float)) = maze
            && let Some(layout) = &mut self.layout
            && let Some(decision) =
                maze.check(layout.page, layout.column, y, float, &|a| (self.prg)(a))
            && decision.outcome == smb_model::checkpoint::Outcome::Rewind
        {
            self.camera_left = self
                .camera_left
                .wrapping_sub(smb_model::maze::REWIND_PIXELS);
            layout.page = layout.page.wrapping_sub(4);
            layout.stream_page = layout.stream_page.wrapping_sub(4);
            layout.latch = 0;
            layout.cursor = decision.resume;
            self.loader = Loader::fresh();
            self.slots[..5].fill(None);
        }
        let mut input = FrameInput {
            base: self.base,
            right: self.camera().right,
            busy: self.busy(),
            run: self.run_mode >= Self::MODE_PLAY && self.paint.is_none_or(|p| p.allows_birth()),
            gate: self.gate,
            flag: self.flag,
        };
        // The harness shape `crates/smb-model/examples/loader.rs:468-480` feeds: the pass is
        // asked only on a frame that runs, and a frame that does not run is `default()`, not
        // a pass whose reasons the caller then has to remember to ignore.
        let prg = std::sync::Arc::clone(&self.prg);
        self.frenzy_stops = [false; 6];
        if input.run
            && self.lakitu_buffer.is_some()
            && self.frenzy_queue == 0x18
            && let Some(slot) = input.busy.iter().position(|&busy| !busy)
        {
            // ChkEnemyFrenzy consumes this slot's call before reading the stream.
            input.busy[slot] = true;
            self.frenzy_stops[slot] = true;
            self.frenzy_queue = 0;
        }
        let outcome = if input.run {
            self.loader.pass_with_init(
                &input,
                |addr| prg(addr),
                |p| {
                    if let Some(buffer) = self.lakitu_buffer {
                        if p.id == 0x18 {
                            self.frenzy_stops[p.slot] = true;
                            return false;
                        }
                        if p.id == 0x11 && buffer != 0 {
                            return false;
                        }
                    }
                    true
                },
            )
        } else {
            Outcome::default()
        };
        self.frenzy_slots = outcome
            .reasons
            .map(|reason| matches!(reason, Reason::End | Reason::Waits));
        if outcome.reasons.contains(&Reason::SecondPlacer) {
            self.second_placer += 1;
        }
        // The ramp, one unit a frame, parked at 3. Written at the END of the walk, so the
        // value this frame's row prints is the value the NEXT frame's pass reads.
        self.run_mode = self.run_mode.saturating_add(1).min(Self::MODE_PLAY);

        let mut armed = Vec::new();
        for placement in outcome.placed() {
            let slot = placement.slot;
            self.arm(slot, placement.id);
            self.births += 1;
            if !(Self::MODELLED.contains(&placement.id)
                || self.buzzy_motion && placement.id == 2
                || self.red_koopa_motion && placement.id == 3
                || self.hopper_motion && placement.id == 0x0e
                || self.lava_bubbles && placement.id == 0x0c
                || self.piranhas && placement.id == 0x0d
                || self.lakitu_buffer.is_some() && matches!(placement.id, 0x11 | 0x12))
            {
                self.unmodelled.push(Unmodelled {
                    slot: slot as u8,
                    id: placement.id,
                    x: placement.x,
                    y: born_y(&placement),
                });
            }
            let walks_this_frame = placement.group_from_slot.is_some_and(|from| slot > from);
            armed.push((
                Body::armed(&placement, counter, self.flag),
                walks_this_frame,
            ));
        }
        armed
    }

    /// One frame of `$AF93`-`$AFDF`: the ask, the band and the guards in; the px out.
    ///
    /// The ask is `$06FF`, the whole pixels the mover asked for on this frame, before any face
    /// took one back (docs/smb-facts.md:305), truncated to the byte the mover would have
    /// stored. Its west half is not a backwards camera: `$AFB1 DEY / $AFB2 BMI` tests bit 7 of
    /// `ask - 1`, so `$00` (nothing asked) and `$81..$FF` (walking west) both leave, while
    /// `$80` stays and pays -- the byte's boundary is the ROM's, not a sign convention.
    ///
    /// The two bands ARE the mechanism, not a refinement: `ask - 1` with a floor of 1 between
    /// [`Spawner::SCROLL_BAND_PX`] and [`Spawner::SCROLL_FOLLOW_PX`], and the whole ask from
    /// 112 px up. Delete the split and the rule scores 69.5 % of 258 915 steps instead of
    /// 99.7 % (SMB-211 section 2), and the split is why he gains a pixel on the camera while he
    /// runs inside it and stops gaining the moment he is 112 px out.
    ///
    /// Five of `$AF93`'s guards are here -- `$0772 != 3`, `!in_control` for `$000E != 8`, the
    /// stale band, the wall countdown and the sign of the ask. What is missing, in plain terms,
    /// with nothing faked in its place:
    ///
    /// * `$0723`, the scroll lock, has no counterpart anywhere in the cheap world. Nothing a
    ///   [`Sketch`] keeps says "the level is moving him and the camera must hold", so a rollout
    ///   that enters a pipe or a boat scrolls its own camera where the cartridge holds.
    /// * [`Spawner::latch`] IS `$0785` (docs/smb-facts.md:63), and it is V2 that is delivered:
    ///   the veto runs while `latch >= LATCH_VETO`, not V1's `!= 0`, so it dies one frame
    ///   before the byte does -- which is what the 42 corpus frames that step 1 px on a
    ///   clearing latch say (SMB-214 section 4). `refused` is a tile face, never a screen edge:
    ///   docs/smb-facts.md:117 says the east clamp arms no `$0785`; this world has no clamp.
    /// * The ask's `$03A1` term is missing too: the page carry a lift leaves when it moves him
    ///   across a page (docs/smb-facts.md:119, itself "inferred from the code, not yet watched
    ///   on a car"); no carried pixel joins the ask here, so a page ride scrolls one px less.
    fn scroll(&mut self, mario_x: u16, asked: i32, refused: bool, in_control: bool) {
        let ask = asked as u8;
        let band = self.band.unwrap_or_else(|| self.screen_x(mario_x));
        let veto = self.scroll_lock
            || (ask.wrapping_sub(1) as i8) < 0
            || band < Self::SCROLL_BAND_PX
            || self.run_mode < Self::MODE_PLAY
            || !in_control
            || self.latch >= Self::LATCH_VETO;
        let delta = if veto {
            0
        } else if band >= Self::SCROLL_FOLLOW_PX {
            u16::from(ask)
        } else {
            (u16::from(ask) - 1).max(1)
        };
        // `$AFD1 adc $071c` with `$AFDD adc #$00` above it: a 16-bit addition, so the step can
        // only ever be an increase here. The checkpoint checker applies its page rewind
        // separately, after scrolling and before ordinary births.
        self.camera_left = self.camera_left.wrapping_add(delta);
        // `$EFC3` writes the band after `$AFD4` writes the camera: stale by one on purpose.
        self.band = Some(self.screen_x(mario_x));
        let swept = self.latch.saturating_sub(1);
        self.latch = if refused { Self::LATCH_ARM } else { swept };
    }

    /// `$0755` as `$EFC3` would have written it: his X less the camera, which is the whole of
    /// why the band needs no extra input. Maze rewinds can put the camera west of
    /// unsigned zero; a short modular difference is then the real screen coordinate.
    /// Other out-of-window poses retain the ordinary clamp approximation.
    fn screen_x(&self, mario_x: u16) -> u16 {
        if self.wrapped_camera && mario_x.wrapping_sub(self.camera_left) < 256 {
            mario_x.wrapping_sub(self.camera_left)
        } else {
            mario_x.saturating_sub(self.camera_left)
        }
    }
}

impl core::fmt::Debug for Spawner {
    /// The [`Prg`] is a closure and has no `Debug`, which is why this is written out and not
    /// derived. The numbers are the ones a diverging rollout is diagnosed with.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Spawner")
            .field("base", &format_args!("${:04X}", self.base))
            .field("gate", &self.gate)
            .field("flag", &self.flag)
            .field("cursor", &self.loader.cursor)
            .field("page", &self.loader.page)
            .field("latch", &self.loader.latch)
            .field("run_mode", &self.run_mode)
            .field("camera_left", &self.camera_left)
            .field("paint", &self.paint)
            .field("layout", &self.layout)
            .field("unmodelled_layout", &self.unmodelled_layout)
            .field("slots", &self.slots.as_slice())
            .field("unmodelled", &self.unmodelled.as_slice())
            .field("deaths", &self.deaths.as_slice())
            .field("second_placer", &self.second_placer)
            .field("births", &self.births)
            .field("reseeds", &self.reseeds)
            .finish_non_exhaustive()
    }
}

/// The record's Y, as the slot receives it.
///
/// `$C1D9` stores `(byte0 & $0F) << 4` and `$C26C` then adds 8 to it for any id below `$15`,
/// so an enemy is born eight pixels under its record and a lift exactly on it
/// (docs/smb-facts.md:373). [`Placement::y`] is deliberately the pre-`+8` number, because the
/// `+8` is not the number the window test used; the addition is the caller's, and this is
/// where the caller does it.
fn born_y(placement: &Placement) -> u16 {
    let eight = u16::from(placement.id < 0x15);
    u16::from(placement.y) + eight * 8
}

/// `$0058+n` as a birth row holds it: the byte the entry at `$C282 + 2*id` stores.
///
/// One byte doing three jobs by id, which is why [`Body`] carries it once rather than under
/// the two names the plan listed: sixteenths of a pixel per frame for an animal (it is the
/// `motion` argument of [`smb_model::motion::side_plan`]), a magnitude for a `$28`, and a
/// target row for a `$25`.
///
/// **The animal family is one routine, and the old table matched on the wrong id.**
/// `$C30E` is `LDY #$01 / LDA $076A / BNE +1 / DEY / LDA $C30C,Y / STA $58,x`: the rate is
/// `$C30C[0]` = `$F8` (−0.500 px/frame) where `$076A` reads 0 and `$C30C[1]` = `$F4`
/// (−0.750) where it does not. Five ids arrive at that one store -- `$00`, `$01` and `$02`
/// by the vector itself, `$03` through `$C31E`'s `JSR $C30E` and `$06` through `$C2F1`'s --
/// so a table that asks `id == 0x06` arms the other four with rate 0, and rate 0 is a body
/// that stands still for ever. That is SMB-363's frozen object: the machine walked its live
/// `id $00` slot from 919.0 to 900.0 while this sketch held it at 919, so the shadow had the
/// body that ended the leg 19.0 px east of where the cartridge had it. The recordings say
/// the same (5 of 5 id-$00 birth rows read `$F8`, 309 of 309 for `$06`, 5 of 5 for `$03`:
/// `~/.local/state/smb/PF209/birth00/scripts/birth-all-ids.py`), as does
/// `~/.local/state/smb/PF201/bodymotion00/BODY-MOTION-00.md`, which is where the dispatch
/// was read. The caller carries `$076A` from the area's seed so both rate arms are available.
///
/// The rest is one store each: `$0E`'s `$F8` is its own `LDA #$f8 / STA $58,x` inside
/// `$C7D1` -- the site this file used to credit with the walker's rate, which is the same
/// number from a different id -- and `$0D`'s rate is `$01`, from `$C787`. `$0D` travels in Y
/// (`side_plan` answers `Side::Still`), so that row is faithful and inert together.
///
/// `$90` for the `$25` is a census and not a constant. `$C812` computes the rate in two arms
/// from `$00CF,x` -- `LDY #$40`, and `TYA / CLC / ADC $CF,x` gives `$40 + $00CF,x` when that
/// byte is positive; the negative arm negates it, sets Y to `$C0` and has never been sighted
/// in a recording, so its arithmetic is unread here -- and the 920-dump basis holds exactly one
/// `$25` placement (SMB-206: the 440 files are World 6 level 3, capture row 109), whose
/// `$00CF,x` of `$50` answers `$90`. A `$25` born elsewhere in the cartridge therefore chases
/// another row, and this module would chase the wrong one. `$00` for `$28` is stamped in plain
/// sight (`$C80B`'s `LDA #$00 / STA $58,x`), and `$29`'s entry `$C803` stores `$03A2,x := $FF`
/// and then jumps to `$C828`, whose `JSR $C363` enters the `$C35A` tail BELOW the facing store:
/// no rate, no facing, only the two velocity bytes cleared. The census reads `$00` on all 11 of
/// its births, which is a slot byte nobody had written, not a stamp.
///
/// So the `_` arm is two claims and both are said here. Ids `$04`, `$09`, `$13` and `$32`
/// reach `$C2F0`, which is one `RTS`: nothing at all is stored. Ids `$05`, `$07` and `$28`
/// store `$00` in plain sight (`$C328`, `$C342`, `$C80B`), and `$0c`'s entry `$C2F7` stores a
/// position, a `$0796,x` and a state and no rate. Two entries compute one this module cannot
/// read: `$C378` hands `$0a`/`$0b` the level byte `$07A7,x & $10`, and `$11`'s entry branches on
/// `$06CB` and was not followed. For an id outside [`Spawner::MODELLED`] the byte is read
/// by nobody, so 0 costs nothing -- and where the silence has been checked against a
/// recording it was wrong once: an `id $32` birth row reads `$B0`, not the nothing its entry
/// stores, because some other writer got there first. That is a reason `$32` is not modelled,
/// and a reason the 0 the `_` arm answers for it is read as what its entry stored, never as
/// what the slot happened to hold on the morning it was born.
fn birth_motion(id: u8, flag: u8) -> u8 {
    match id {
        // $C30E, by five different roads. See the test below, which reads $C30C off the
        // cartridge and refuses this row if the byte has moved.
        0x00..=0x03 | 0x06 => {
            if flag == 0 {
                0xF8
            } else {
                0xF4
            }
        }
        // $C7D1's own store, and $C7D1 is the entry for $0E alone.
        0x0e => 0xF8,
        // $C787: `LDA #$01 / STA $58,x`.
        0x0d => 0x01,
        0x25 => 0x90,
        _ => 0,
    }
}

/// `$0046+n` as a birth row holds it: 2 for every id whose entry reaches a store of it, and
/// 0 for the ids whose entry does not.
///
/// There are three of them and no id-specific choice between them. The first is
/// `LDA #$02 / STA $46,x` at `$C35F`, reached two ways because `$C35C` is not a routine but an
/// entry TWO BYTES INTO `$C35A` -- `$C35A`'s own `LDA #$03` is the row, which the mid-instruction
/// entry skips, so `JMP $C35A` (the close of `$C30E`, hence ids `$00`, `$01`, `$02` and `$03`)
/// and `$C346`'s unconditional `BNE $C35C` (ids `$06` via `$C2F1`, `$07` by fall-through from
/// `$C342`, `$0c` via `$C2F7`) or `LDA #$0B / JMP $C35C` (id `$05`) all pay that one store and
/// differ only in the row they leave in A on the way in. `$C36B` writes it for `$08`, `$C375`
/// reaches it through `$C346` for `$0a`/`$0b`, and `$C7D1` writes it for `$0e` beside its own
/// rate. `$04`, `$09`, `$13` and `$32` reach `$C2F0`, one `RTS`, and are left with whatever
/// their slot held. It is the sign selector for id `$07`'s whole-pixel handler
/// ([`smb_model::motion::Side::Whole`]) and the turn record for the animals, so an animal
/// born facing 0 is a body the cartridge never had: 5 of 5 id-$00 birth rows, 309 of 309
/// `$06`, 23 of 23 `$0c`, 5 of 5 `$07` and 2 of 2 `$0e` read `$02`, while the four ids whose
/// entry writes nothing (`$0d`, `$25`, `$28`, `$29`) read `$00` on every one of their rows.
/// The `id == 0x06` test this replaces was [`birth_motion`]'s mistake one byte later.
fn birth_facing(id: u8) -> u8 {
    u8::from(matches!(id, 0x00..=0x03 | 0x05..=0x08 | 0x0a..=0x0c | 0x0e)) * 2
}

/// `$0401+n` as a birth row holds it: `$30` on 440 of 440 `$25` births and `$00` on the rest.
///
/// On a `$25` the mover reads this byte as the row an idle car sinks back toward, so it is
/// not decoration -- with `$00` a chase car takes the wrong branch of `$D5D3` on its very
/// first frame. Census, not law: see [`birth_motion`].
fn birth_home_row(id: u8) -> u8 {
    if id == 0x25 { 0x30 } else { 0 }
}

/// Whether an id can reach the contact routine at `$D853` at all.
///
/// docs/smb-facts.md:370: the class bodies `$C965` (ids `$24`-`$2A`) and `$C94D` (ids `$2B`,
/// `$2C`) never reach it, and the only code that does is `$BA7F`, `$BCE4`, `$C8F7`, `$C941`,
/// `$D1CE`. So a lift is not a contact event: it costs no life, it is not stomped, and the
/// `$001E,x := $04` a stomp writes can never land on one. Every other id -- and an id the
/// sketch has no kind for, which is a separate and honest `None` -- is judged on the geometry
/// `contact` already implements, because that judgement is a law over boxes and not over a
/// kind.
pub fn reaches_contact(kind: Option<u8>) -> bool {
    !matches!(kind, Some(0x24..=0x2C))
}

/// Whether this wiring steps an id, or places it and leaves it alone. See
/// [`Spawner::MODELLED`].
pub fn is_modelled(id: u8) -> bool {
    Spawner::MODELLED.contains(&id)
}

impl Body {
    /// The slotless marker: a body a caller posed rather than a slot armed.
    pub const SLOT_NONE: u8 = u8::MAX;

    /// The initializer bytes this model carries for a record's birth.
    ///
    /// `counter` is `$0009` for the frame the body is born on. [`Car::seed`] adds the `+1`
    /// sampling offset itself, exactly as [`Sketch::frame_counter`] keeps it, so a caller
    /// handed the frame in progress passes that frame and nothing else. `flag` is `$076A`,
    /// which selects the animal family's initial rate.
    pub fn armed(placement: &Placement, counter: u8, flag: u8) -> Body {
        let y = born_y(placement);
        let bytes = MotionBytes {
            kind: placement.id,
            x: placement.x,
            y,
            motion: birth_motion(placement.id, flag),
            velocity_hi: 0,
            velocity_lo: 0,
            y_remainder: 0,
            x_remainder: birth_home_row(placement.id),
        };
        Body {
            wake_timer: 0,
            contact_latched: false,
            kind: Some(placement.id),
            box_row: match placement.id {
                // A fresh id $0F takes collision-box row 3 from its initializer at $C34A,
                // which falls through $C35A; a spawned body must carry the row the seeded one does.
                0x00..=0x03 | 0x0f => Some(3), // $C35A
                0x06 => Some(9),               // $C346
                _ => None,
            },
            x: placement.x,
            y: i16::try_from(y).unwrap_or(i16::MAX),
            float: 0,
            dx: 0,
            lethal: match placement.id {
                // A lift is not a contact event, so it takes no life: `reaches_contact`.
                0x24..=0x2C => Some(false),
                // The walker reaches it and the harm test is geometry: the sketch's own
                // `$06` fixture has always read it as lethal.
                0x06 => Some(true),
                _ => None,
            },
            slot: placement.slot as u8,
            motion: bytes.motion,
            remainder: 0,
            facing: birth_facing(placement.id),
            // $C778 stamps page 1 for every group member. Other birth pages retain the
            // existing folded-ruler convention until their init paths are carried too.
            y_page: u8::from(placement.group_from_slot.is_some()),
            // A birth holds what the loader stamps: `$C7D1` arms a body with a rate and a facing,
            // and no birth site in this wiring carries a vertical velocity into `$00A0+n`, so the
            // three bytes start at rest. A body the cartridge had already been falling when it
            // reached the screen is a seeded body, not a born one, and it arrives with the bytes it
            // had (`objects.rs`).
            velocity_hi: 0,
            velocity_lo: 0,
            y_remainder: 0,
            car: Car::seed(bytes, counter),
            // A birth keeps the published arithmetic even on a leg seeded with `Own`: its car
            // was never folded, so folding its `step.y` into an `i16` is what it has always
            // done. Widening the flag to born bodies would move a second population and the
            // measurement would no longer be about the seed.
            ruler: BodyRuler::Fold,
        }
    }

    /// One frame of the object mover, from the bytes this body carries.
    ///
    /// A lift travels in [`Car`], which owns the eight bytes its handler reads and the clock
    /// its ramp tests -- `side_plan` answers [`smb_model::motion::Side::Unread`] for `$28`
    /// precisely so that a producer cannot ask it for a car and get a silent zero. Everything
    /// else travels by [`smb_model::motion::side_plan`] on the state, facing and rate stored
    /// here, which is the byte the handler will read rather than the byte a dump would name:
    /// a turn or a flip-off rate stamped inside the contact routine is already in place by
    /// the time `$C905` dispatches.
    ///
    /// `Side::Unread` steps nothing. A law nobody has walked is a body that keeps its place,
    /// and not a body that has been proved to stop.
    ///
    /// `rider` is `$D631`/`$D642`'s "who is aboard" answer for the frame being stepped, or `None`
    /// when the caller has no answer to give. `None` is what this call has been handed since it
    /// was written -- the byte value `$03A2+n` holds when nobody is aboard -- and it is the whole
    /// reason a `$29` copy could never move: see [`Sketch::body_car_rider`] and `--car-ridden`.
    pub fn step_by_law(&mut self, rider: Option<bool>) {
        let Some(kind) = self.kind else {
            return;
        };
        if let Some(mut car) = self.car {
            // `$D631` reads `$03A2,x` and returns without touching a byte when bit 7 says nobody
            // is here, so a rider answer of `false` is not "it stopped": it is "the handler never
            // ran". OFF, `rider` is `None` and the mover is asked precisely what it has always
            // been asked. A BODY STILL NEVER MOVES MARIO from here -- carrying him stays
            // `Floor`'s law, which is the one thing this clause is forbidden to change.
            let step = car.step(rider.unwrap_or(false));
            self.x = step.x;
            match self.ruler {
                // The published arm, unchanged in every bit: the car rides the ruler it was
                // seeded on, and the cast is where a saturated `32767` is born when the two
                // rulers disagree.
                BodyRuler::Fold => {
                    self.y = i16::try_from(step.y).unwrap_or(i16::MAX);
                }
                // Ruler B: `car.y_page` was left unfolded at the seed, so `step.y` is the
                // level's own 16-bit row. Split it the way the cartridge holds it -- low byte
                // here, page in `y_page` -- rather than folding it into an `i16` that cannot
                // hold it. No saturating cast is on this path, which is the whole of A1.
                BodyRuler::Own => {
                    // `step.y & 0xFF` is one byte by construction, so the `try_from` cannot
                    // fail; it is written as a checked conversion rather than an `as` cast so
                    // the reader is not asked to prove the mask by hand.
                    self.y = i16::from(u8::try_from(step.y & 0xFF).unwrap_or(u8::MAX));
                }
            }
            self.y_page = car.y_page;
            self.motion = car.motion;
            self.remainder = car.x_remainder;
            self.dx = step.dx;
            self.car = Some(car);
            return;
        }
        if let Some((dx, remainder)) =
            smb_model::motion::side_plan(kind, self.float, self.facing, self.motion)
                .step(self.remainder)
        {
            self.x = self.x.wrapping_add_signed(dx);
            self.remainder = remainder;
            self.dx = dx;
        }
    }
}

impl<G: Ground> Sketch<G> {
    /// Give the sketch the objects of an area, and the frame order that goes with them.
    ///
    /// One call per area load. It performs the one reseed SMB-198 says the loader needs --
    /// the `$90CC` clear of `$0000-$07FF`, which takes the cursor, the page, the latch, the
    /// slot row, the camera and the mode ramp (SMB-196 reads `$072C` and `$0772` as 0 on 56
    /// of 56 wipe frames) -- and it empties [`Sketch::bodies`] with the slot row, because in
    /// a sketch the slot row IS the bodies.
    ///
    /// Without this call the sketch behaves exactly as it did before the wiring existed: no
    /// loader, no births, no releases. That is deliberate. [`crate::replay`] and every test
    /// written before it pose a world from a recording, and a recording has its own objects;
    /// a rollout is the thing that has nothing until the level hands it something.
    ///
    /// `base`, `gate` and `flag` are re-readable afterwards through [`Sketch::objects_mut`],
    /// and a caller that can see the area every frame should re-write `base` every frame for
    /// the reason SMB-197 measured: a restart repoints `($E9)` mid-run.
    pub fn load_area(&mut self, prg: Prg, area: Area) {
        if let Some(spawner) = self.objects.as_mut() {
            spawner.reseed(area);
        } else {
            self.objects = Some(Spawner::new(prg, area));
        }
        self.bodies.clear();
    }

    /// The object engine, once attached: read the mode, the cursor and the slot row off it.
    pub fn objects(&self) -> Option<&Spawner> {
        self.objects.as_ref()
    }

    /// The object engine, for a caller that re-reads the area bytes each frame
    /// ([`Spawner::base`]) or wants to seed a camera it measured ([`Spawner::camera_left`]).
    pub fn seed_paint_clock(&mut self, seen: &smb_model::ir::Snapshot) {
        if let Some(objects) = &mut self.objects {
            objects.paint = Some(seen.world.paint);
            objects.layout = Some(seen.world.layout);
        }
    }

    fn finish_background(&mut self) {
        use smb_model::layout::Event;
        let Some(objects) = &mut self.objects else {
            return;
        };
        let Some(paint) = &mut objects.paint else {
            return;
        };
        // Primary head/block graphics use a separate queue. The channels before
        // this point do not yet model a producer that occupies secondary graphics.
        let task = paint.task(false);
        paint.finish(false);
        if !self.piranhas
            && self.springboards.is_none()
            && self.lakitu.is_none()
            && self.maze.is_none()
        {
            return;
        }
        let Some(layout) = &mut objects.layout else {
            return;
        };
        let events = match task {
            Some(3 | 7) => layout.parse_column(&|a| (objects.prg)(a)),
            Some(0 | 4) => {
                layout.next_column();
                Vec::new()
            }
            _ => Vec::new(),
        };
        let ruler = objects.layout_ruler;
        let fold_page = objects.layout_fold_page;
        for event in events {
            match event {
                Event::MazeArm => {
                    if let Some(maze) = &mut self.maze {
                        maze.armed = maze.armed.wrapping_add(1);
                    }
                }
                Event::Plant { x, y } if self.piranhas => {
                    let objects = self.objects.as_mut().unwrap();
                    let Some(slot) = (0..5).find(|&s| objects.slot(s).is_none()) else {
                        continue;
                    };
                    objects.arm(slot, 13);
                    objects.births += 1;
                    let body = Body {
                        kind: Some(13),
                        slot: slot as u8,
                        x,
                        y: match ruler {
                            BodyRuler::Fold => {
                                (256 + i32::from(y) - 256 * i32::from(fold_page)) as i16
                            }
                            BodyRuler::Own => i16::from(y),
                        },
                        y_page: 1,
                        ruler,
                        wake_timer: self.projectiles.as_ref().unwrap().hammer_bros.slots[slot]
                            .walk_timer,
                        ..Body::default()
                    };
                    self.arm([body]);
                }
                Event::ClearPlants if self.piranhas => {
                    for which in (0..self.bodies.len()).rev() {
                        let body = self.bodies[which];
                        if body.kind == Some(13) && body.slot < 5 {
                            self.slot_phases[usize::from(body.slot)] = SlotPhase::from(&body);
                            self.objects.as_mut().unwrap().release(&Death {
                                slot: body.slot,
                                id: 13,
                                cause: death::Cause::WarpZone,
                            });
                            self.bodies.remove(which);
                        }
                    }
                }
                Event::Spring { x, y } if self.springboards.is_some() => {
                    self.arm_spring(x, y, ruler, fold_page);
                }
                Event::OtherProducer { handler: 44 } if self.lakitu.is_some() => {
                    self.lakitu.as_mut().unwrap().queue = 0x18;
                }
                Event::Plant { .. } | Event::ClearPlants => {}
                Event::Spring { .. } | Event::OtherProducer { .. } => {
                    self.objects.as_mut().unwrap().unmodelled_layout += 1
                }
            }
        }
    }

    pub fn next_maze_height(&self) -> Option<u8> {
        let o = self.objects.as_ref()?;
        self.maze?.next_height(o.layout?, &|a| (o.prg)(a))
    }

    pub fn objects_mut(&mut self) -> Option<&mut Spawner> {
        self.objects.as_mut()
    }

    /// `$AF93`'s camera, then `$C047`'s walk, on this frame's own travel: `asked` is every px
    /// the mover asked for -- the ASK and not the got, because the side test in
    /// [`Sketch::step_inner`] takes its pixels out of `self.x` and never out of what was asked
    /// (docs/smb-facts.md:305) -- and `refused` is that test's verdict, which is this world's
    /// `$0785`. Called from
    /// [`Sketch::step_inner`] between the player's travel and the object walk, which is where
    /// SMB-200's tick order puts both: camera, `$B624` physics, the six slots, the post-walk
    /// chain, then paint.
    fn run_object_pass(&mut self, asked: i32, refused: bool) -> Vec<Body> {
        // `$0009` for the frame being computed. `step_inner` has already walked the field, so
        // the frame in progress is the one behind it, and `Car::seed` adds its own `+1` on
        // top -- which lands the ramp's `$0009 & 3` phase where the cartridge has it. With no
        // seeded phase the sketch's own clock stands in, off by whatever the caller's offset
        // is and no more than that.
        let counter = self
            .frame_counter
            .map_or(self.clock as u8, |c| c.wrapping_sub(1));
        let Some(spawner) = self.objects.as_mut() else {
            return Vec::new();
        };
        spawner.hopper_motion = self.hopper_motion;
        spawner.buzzy_motion = self.buzzy_motion;
        spawner.red_koopa_motion = self.red_koopa_motion;
        spawner.lava_bubbles = self.lava_bubbles;
        spawner.piranhas = self.piranhas;
        spawner.lakitu_buffer = self.lakitu.as_ref().map(|l| l.buffer);
        spawner.frenzy_queue = self.lakitu.as_ref().map_or(0, |l| l.queue);
        let camera = spawner.camera_left;
        if let Some(maze) = &mut self.maze {
            maze.last = None;
        }
        let births = spawner.pass(
            self.x,
            asked,
            refused,
            self.in_control,
            counter,
            self.maze
                .as_mut()
                .map(|m| (m, self.y as u8, self.float_state)),
        );
        if self.maze.is_some_and(|m| {
            m.last
                .is_some_and(|d| d.outcome == smb_model::checkpoint::Outcome::Rewind)
        }) {
            self.x = self.x.wrapping_sub(smb_model::maze::REWIND_PIXELS);
            self.bodies.retain(|b| b.slot >= 5);
            self.floors.clear();
        }
        if let Some(lakitu) = &mut self.lakitu {
            lakitu.cursor = 0;
            lakitu.queue = spawner.frenzy_queue;
            lakitu.scroll = spawner.camera_left.wrapping_sub(camera) as u8;
        }
        let mut deferred = Vec::new();
        for (body, walks_this_frame) in births {
            if walks_this_frame {
                self.arm([body]);
            } else {
                deferred.push(body);
            }
        }
        deferred
    }

    /// `$DFC1` for one body: the cell under its feet, the cell ahead, and the verdict.
    ///
    /// `Some(true)` means the cartridge would already have negated `$0058+n` and flipped
    /// `$0046+n` before `$C905` dispatched the handler. `None` means this world could not ask
    /// -- a facing outside `$01`/`$02`, or a body on a Y page the screen probes cannot reach,
    /// where the ROM would read a wrapped row and `$D67A` is about to release the slot
    /// whatever it reads.
    ///
    /// Each cell is asked at the *probe pixel*, so the answer comes from the 8 px cell that
    /// pixel falls in. A ring cell is 16 px, which is 2x2 of this world's cells, and the probe
    /// pixel is inside the cell the ROM reads by construction: `(x + off) >> 4` and
    /// `((y + off) >> 4) - 2` in the sampler's units, and `ring_ground` maps either half back
    /// to the same ring row.
    /// The box row a ridden car is measured at, for the one handler `--car-ridden` acts on.
    ///
    /// A witness, not a guess: row 5 of [`smb_model::frame::OBJECT_BOX_TABLE`] is `(0, 0, 32, 13)`
    /// and BOTH recorded rides in the corpus were read at that row (SMB-139, restated in that
    /// table's own doc), which is also the row the kill-box map falls back to for `$24`-`$2A`. Row
    /// 5's north inset is 0, so the car's own Y byte IS the top of what holds him -- which is why
    /// [`smb_model::frame::LIFT_CARRY_GAP`]'s 32 px and this box are the same fact twice and can
    /// be tested against each other.
    ///
    /// A [`Body`] carries no `$049A+n`, because no leg prints that byte for a copy. If someone
    /// later seeds the row byte onto the body, THIS CONSTANT IS THE THING TO DELETE: leaving it
    /// behind would make the rider question answer at a row the cartridge never chose for that
    /// slot, and nothing would complain.
    const CAR_RIDDEN_BOX_ROW: u8 = 5;

    /// `--car-ridden`: answer `$D631`'s "who is aboard" for a body's OWN car, from the overlap.
    ///
    /// The question is the one [`Sketch::step_inner`] has always asked of a floor, asked here of a
    /// copy: `self.grounded &&` his box overlapping the car's box. It goes through
    /// [`Floor::holds`] rather than restating the arithmetic, because a predicate and a mover that
    /// can drift apart are this project's recurring defect -- the two places the ride question is
    /// asked have to stay one question. The [`Floor`] is built on the spot from this body's own X
    /// and Y and is handed to nobody: a `Body` is still NOT a `Floor` anywhere else in this file,
    /// and `a_body_lift_is_no_floor_and_he_falls_through_it` is what keeps that sentence true.
    ///
    /// `None` is a counted abstention, per reason:
    ///   * an id whose handler does not ask. Today that is everything except `$29`; `$2A` (`$D642`)
    ///     does ask and is deliberately left out of the first measurement, because its sideways
    ///     step is ungated so all a rider answer changes there is the post-move `#$10` rate write,
    ///     and the brief says report that and not fold it;
    ///   * a body on the [`BodyRuler::Own`] ruler, whose `y` is a low byte with its page kept in
    ///     [`Body::y_page`] -- comparing that against a page-relative [`Sketch::feet_y`] is the
    ///     256 px error SMB-470 exists to measure, not a rider answer;
    ///   * a body whose Y is the `Fold` ruler's saturated sentinel (`i16::MAX`), which is a row no
    ///     level has (SMB-470's 85 rows on 6-3).
    ///
    /// Deliberately NOT asked: `$03A2+n` itself. This is our geometry, which is the point -- a
    /// rollout has no such byte to read -- and it is also why CAR-RIDDEN-00's P6 scores it against
    /// the byte on the witnessed rides before any number here is quoted.
    ///
    /// The instant is the one this call site is at: after this frame's travel, before this body's
    /// step. `step_inner` asks its floor question before the floor advances and before the travel;
    /// SMB-584's rides are all frames with the car 32 px under his Y byte and `grounded` true, so
    /// one frame of travel cannot part them, and the prediction page pre-registers which instant
    /// wins if a measurement ever says otherwise.
    fn body_car_rider(&mut self, body: &Body) -> Option<bool> {
        let asks = body.kind.filter(|kind| {
            matches!(
                smb_model::motion::Law::from_kind(*kind),
                Some(smb_model::motion::Law::Drop)
            )
        });
        let Some(kind) = asks else {
            self.car_ridden_no_law += 1;
            return None;
        };
        if body.ruler != BodyRuler::Fold {
            self.car_ridden_own_ruler += 1;
            return None;
        }
        if body.y == i16::MAX {
            self.car_ridden_sentinel += 1;
            return None;
        }
        let car = Floor {
            x: body.x,
            surface_y: body.y,
            dx: 0,
            dy: 0,
            car: body.car,
            box_row: Self::CAR_RIDDEN_BOX_ROW,
            source: FloorSource::Lift(kind),
        };
        let aboard = self.grounded && car.holds(self.x, self.feet_y()) == Some(true);
        if aboard {
            self.car_ridden_aboard += 1;
        } else {
            self.car_ridden_free += 1;
        }
        Some(aboard)
    }

    fn object_ahead_turn(&self, kind: u8, body: &Body) -> Option<bool> {
        let ((xoff, yoff), (fxoff, fyoff)) = smb_model::motion::ahead_offsets(body.facing)?;
        if body.y_page != 0 {
            return None;
        }
        let ask = |xoff: i16, yoff: i16| {
            let (column, row) = object_probe_cell(body.x, body.y, xoff, yoff);
            self.ground.object_solid(column, row)
        };
        Some(smb_model::motion::object_turns(
            kind,
            body.float,
            body.y as u8,
            ask(fxoff, fyoff),
            ask(xoff, yoff),
        ))
    }

    /// One frame of a `$CA77` body's vertical life: the contact pass first, then the dispatch.
    ///
    /// The order is the object engine's, not a style point. `$C8E0` runs `JSR $DFC1` three calls in
    /// front of `JSR $C905`, so by the time `$CA77` reads `$001E+n` the contact routine has already
    /// set or cleared bit 0 from the feet cell -- and `docs/smb-facts.md` "one physics frame, in
    /// order" puts MOTION before TERRAIN, which is why the 1-3 landing witness shows the move to
    /// `y 106` and the snap to `104` in one printed frame (`$E196`'s mask and `$E14F`'s store
    /// beside each other, bodyylaw00 section 4).
    ///
    /// The two arms, both read rather than inferred (`$E185`-`$E1A7`):
    ///
    /// * **feet cell empty** -> `$E1A7 LDA $1E,X / ORA #$01 / STA $1E,X`. The body now asks for
    ///   gravity. This is the only thing that ever starts a body falling, which is why a law built
    ///   from the state byte alone -- seeded and never rewritten -- stops at the first ledge.
    /// * **feet cell solid** -> `$E19B AND #$88` (bit 0 out, bits 7 and 3 kept) then `$C363`
    ///   (`$00A0+n := 0`, `$0434+n := 0`) then `$E14F`'s snap to residue 8. The two stores are the
    ///   snap's predicate, not decoration: they are what 22 witnessed landings clear and what the
    ///   byte `$0417+n` deliberately keeps. Omit them and a landed body walks away holding velocity
    ///   3, which is a worse fidelity than the frozen body this replaces.
    ///
    /// Then the dispatch: [`smb_model::motion::animal_asks_gravity`] on the byte the contact pass
    /// just left, and one frame of [`smb_model::motion::animal_fall`] -- `$3D`/256, `$20`/256 for
    /// state `$05`, velocity capped at 3, and a step that may spend 4 px because the Y add takes
    /// the carry out of the 256ths add.
    ///
    /// Four refusals, each counted rather than silent, because "the law did nothing" and "the law
    /// could not ask" are different findings:
    ///   * an id outside `$CA77` ([`smb_model::motion::CA77_IDS`]) -- its handler writes Y itself;
    ///   * a state byte that declines the mover (`$03 $04 $06 $07`, bits 5-7 clear) -- the frozen
    ///     corpse arm `$CAC8`, whose timer `$0796+n` is printed and not modelled;
    ///   * a body whose `$00B6+n` the screen probes cannot reach -- the guard
    ///     [`Sketch::object_ahead_turn`] has always run, and 13.51 % of live slot-frames are it;
    ///   * a cell the map answers no byte for, and a `$23` cell, which the ROM erases
    ///     (`$E003`-`$E009`) rather than stands on.
    ///
    /// What it does NOT do: no enemy ceiling response (the optional player head
    /// law does not govern these bodies);
    /// no bounce arm (`$E163`'s `$FD` upward `$03` has no witness); no object-to-object turn; no
    /// `$CAC8` clear of a frozen byte; and no reading of `$078A,x`, the per-id byte that decides
    /// whether the grounded arm runs at all, which nothing on any leg prints.
    fn step_body_y(&mut self, body: &mut Body) {
        let Some(kind) = body.kind else {
            return;
        };
        if !smb_model::motion::is_ca77_id(kind) {
            *self.body_y_unimplemented.entry(kind).or_default() += 1;
            return;
        }
        self.body_y_frames += 1;
        // Counted before any refusal, because it is a fact about the frame and not a verdict.
        if body.y_page != 0 {
            self.body_y_page_nonzero += 1;
        }
        if smb_model::motion::animal_declines(body.float) {
            self.body_y_frozen += 1;
            return;
        }
        // The probe arithmetic addresses a byte. Outside one, the fold has already put this body
        // a page away from the field and the law would write a Y no cell agrees with.
        if !(0..=255).contains(&body.y) {
            self.body_y_offfield += 1;
            return;
        }

        // ---- the contact pass: the feet cell chooses the arm ------------------
        let (column, row) = object_probe_cell(
            body.x,
            body.y,
            smb_model::motion::FEET_PROBE.0,
            smb_model::motion::FEET_PROBE.1,
        );
        match self.ground.probe_byte(column, row) {
            // The map holds no byte here: not air, not ground, and the body keeps its place. The
            // permissive direction the other two object probes already choose.
            None => self.body_y_feet_unanswered += 1,
            Some(0x23) => self.body_y_feet_23 += 1,
            Some(byte) if smb_model::motion::ahead_solid(byte) => {
                self.body_y_feet_solid += 1;
                if body.float & 0x88 != body.float {
                    self.body_y_grounded += 1;
                }
                body.float &= 0x88;
                body.velocity_hi = 0;
                body.velocity_lo = 0;
                if body.snap_to_rest() {
                    self.body_y_snapped += 1;
                }
            }
            Some(_) => {
                self.body_y_feet_air += 1;
                if body.float & 0x01 == 0 {
                    self.body_y_armed += 1;
                }
                body.float |= 0x01;
            }
        }

        // ---- the dispatch: gravity, if the byte it just left asks for any -----
        if !smb_model::motion::animal_asks_gravity(body.float) {
            return;
        }
        self.body_y_gravity_frames += 1;
        let fell = smb_model::motion::animal_fall(
            body.float,
            body.velocity_hi,
            body.y_remainder,
            body.velocity_lo,
            body.y as u8,
        );
        body.velocity_hi = fell.velocity;
        body.velocity_lo = fell.force;
        body.y_remainder = fell.y_remainder;
        match body.ruler {
            // The folded `i16` takes the signed add; its "page" is the fold itself, which is
            // fixed at the seed and is not the body's byte to move.
            BodyRuler::Fold => body.y = body.y.wrapping_add(i16::from(fell.delta)),
            // The low byte and `$00B6+n`, exactly as the mover writes them -- this is the one
            // place in this file where a body's page is written by anything.
            BodyRuler::Own => {
                body.y = i16::from((body.y as u8).wrapping_add_signed(fell.delta));
                body.y_page = body.y_page.wrapping_add(fell.page);
            }
        }
        self.body_y_pixels += i64::from(fell.delta);
    }

    /// The cleared kind-$00 handler can still update the released slot's bytes.
    fn retire_cleared_phase(&mut self, which: usize) {
        let mut body = self.bodies[which];
        let y = body.y as u8;
        if y.wrapping_add(0x3e) >= 0x44 {
            let (column, row) = object_probe_cell(body.x, i16::from(y), 8, 24);
            let byte = self.ground.probe_byte(column, row);
            let falling = if byte == Some(0x23) {
                self.ground.write_probe_byte(column, row, 0);
                body.velocity_hi = if self.area_type == Some(0) {
                    0xff
                } else {
                    0xfd
                };
                body.motion = if (body.x.wrapping_sub(self.x) as i16) < 0 {
                    0xf0
                } else {
                    0x10
                };
                true
            } else {
                !byte.is_some_and(smb_model::motion::ahead_solid) || !(8..13).contains(&(y & 15))
            };
            if falling {
                let moved = smb_model::motion::animal_fall(
                    1,
                    body.velocity_hi,
                    body.y_remainder,
                    body.velocity_lo,
                    y,
                );
                body.velocity_hi = moved.velocity;
                body.velocity_lo = moved.force;
                body.y_remainder = moved.y_remainder;
            }
        }
        body.remainder = smb_model::motion::side_step(body.motion, body.remainder).1;
        self.bodies[which] = body;
    }

    /// `$E163`: bounce and turn before contact, retaining the pre-snap box.
    fn prepare_hopper(&mut self, which: usize) {
        let mut body = self.bodies[which];
        let y = body.y as u8;
        if body.float & 0x20 != 0 || y.wrapping_add(0x3e) < 0x44 {
            return;
        }
        let (column, row) = object_probe_cell(body.x, i16::from(y), 8, 24);
        if body.velocity_hi.wrapping_add(2) >= 3
            && self
                .ground
                .probe_byte(column, row)
                .is_some_and(smb_model::motion::ahead_solid)
        {
            body.snap_to_rest();
            body.velocity_hi = 0xfd;
            body.velocity_lo = 0;
        }
        // $E182 runs the side probe after the floor snap, on the new Y.
        if body.y as u8 >= 0x20
            && let Some((offset, _)) = smb_model::motion::ahead_offsets(body.facing)
        {
            let (column, row) =
                object_probe_cell(body.x, i16::from(body.y as u8), offset.0, offset.1);
            if self
                .ground
                .probe_byte(column, row)
                .is_some_and(smb_model::motion::ahead_solid)
            {
                (body.motion, body.facing) =
                    smb_model::motion::negate_rate_and_facing(body.motion, body.facing);
            }
        }
        self.bodies[which] = body;
    }

    fn walker_motion(&self, kind: Option<u8>) -> bool {
        self.hopper_motion && matches!(kind, Some(0 | 6))
            || self.buzzy_motion && kind == Some(2)
            || self.red_koopa_motion && kind == Some(3)
            || self.spiny_motion && kind == Some(0x12)
    }

    /// $DFF2: ordinary walker terrain, before player contact.
    fn prepare_walker(&mut self, which: usize) {
        let mut body = self.bodies[which];
        let y = body.y as u8;
        if body.float & 0x20 != 0
            || y.wrapping_add(0x3e) < 0x44
            || body.kind == Some(0x12) && y < 0x25
        {
            return;
        }
        let (column, row) = object_probe_cell(body.x, i16::from(y), 8, 24);
        let Some(byte) = self.ground.probe_byte(column, row) else {
            return;
        };
        let mut side = true;
        if byte == 0x23 {
            self.ground.write_probe_byte(column, row, 0);
            // Goombas pass through $E18E -> $D795 -> $E02F once before
            // this shared $E02F arm: two Y decrements twice, with bit 5 set.
            let goomba = body.kind == Some(6);
            body.float = if goomba {
                0x22
            } else {
                (body.float & 0xf0) | 2
            };
            body.y = (body.y & !0xff) | i16::from(y.wrapping_sub(if goomba { 4 } else { 2 }));
            body.velocity_hi = if self.area_type == Some(0) {
                0xff
            } else {
                0xfd
            };
            let west = (body.x.wrapping_sub(self.x) as i16) < 0;
            body.facing = if west { 2 } else { 1 };
            body.motion = if west { 0xf0 } else { 0x10 };
            side = false;
        } else if !smb_model::motion::ahead_solid(byte) || !(8..13).contains(&(y & 15)) {
            // $E0E2-$E0EA sends only a state-zero red Koopa straight to
            // the turn at $E124: no falling-state write or side probe follows.
            if body.kind == Some(3) && body.float == 0 {
                (body.motion, body.facing) =
                    smb_model::motion::negate_rate_and_facing(body.motion, body.facing);
                self.bodies[which] = body;
                return;
            }
            // $DFB9 is indexed by the full state when bit 7 is clear.
            if body.float & 0x80 != 0 {
                body.float |= 0x40;
            } else if let Some(state) = [1, 1, 2, 2, 2, 5, 0x10, 0xf0].get(usize::from(body.float))
            {
                body.float = *state;
            }
        } else if body.float & 0x40 != 0 || matches!(body.float, 1 | 5) {
            let counter = self
                .frame_counter
                .map_or(self.clock as u8, |c| c.wrapping_sub(1));
            let spiny_landing = body.kind == Some(0x12) && body.float & 0x40 == 0;
            if spiny_landing {
                // $E0AF-$E0BB: an egg acquires its walking rate on landing.
                // Every eighth frame bypasses the usual turn toward Mario.
                body.facing = 1;
                body.motion = 8;
            }
            if body.float & 0x40 == 0
                && body.kind != Some(6)
                && !(spiny_landing && counter & 7 == 0)
            {
                let away = if (body.x.wrapping_sub(self.x) as i16) < 0 {
                    2
                } else {
                    1
                };
                if body.facing == away {
                    (body.motion, body.facing) =
                        smb_model::motion::negate_rate_and_facing(body.motion, body.facing);
                }
            }
            body.snap_to_rest();
            body.velocity_hi = 0;
            body.velocity_lo = 0;
            body.float = if body.float & 0x80 != 0 {
                body.float & !0x40
            } else {
                0
            };
            side = false;
        } else if body.float & 0x80 == 0 && body.float != 0 {
            if body.float == 2 {
                body.wake_timer = if body.kind == Some(0x12) { 0 } else { 0x10 };
                body.float = 3;
                body.snap_to_rest();
                body.velocity_hi = 0;
                body.velocity_lo = 0;
            }
            side = false;
        }
        if side
            && body.y as u8 >= 0x20
            && let Some((offset, _)) = smb_model::motion::ahead_offsets(body.facing)
        {
            let (column, row) =
                object_probe_cell(body.x, i16::from(body.y as u8), offset.0, offset.1);
            if self
                .ground
                .probe_byte(column, row)
                .is_some_and(smb_model::motion::ahead_solid)
            {
                (body.motion, body.facing) =
                    smb_model::motion::negate_rate_and_facing(body.motion, body.facing);
            }
        }
        self.bodies[which] = body;
    }

    /// Spend one body's movement, then apply `$D67A`'s window release.
    fn step_body(&mut self, which: usize) -> Option<Death> {
        let mut body = self.bodies[which];
        let frozen = (self.lakitu.is_some() && body.kind == Some(0x11)
            || self.walker_motion(body.kind)
            || self.hopper_motion && body.kind == Some(0x0e)
            || self.lava_bubbles && body.kind == Some(0x0c)
            || self.piranhas && body.kind == Some(0x0d)
            || self.flying_fish_motion && body.kind == Some(0x14)
            || self.swimming_fish_motion && matches!(body.kind, Some(0x0a | 0x0b))
            || self.blooper_tier.is_some() && body.kind == Some(7)
            || self.frenzy_bullets && body.kind == Some(8)
            || self.flying_koopa_motion && body.kind == Some(0x10))
            && (!self.in_control || self.protection.is_some_and(|p| p.freeze != 0));
        if self.springboards.is_some() && body.kind == Some(0x32)
            || self.small_platforms && matches!(body.kind, Some(0x2b | 0x2c))
            || self.platform_contact && matches!(body.kind, Some(0x25..=0x2a))
        {
            // The spring or small-platform handler ran before this window release.
            body.dx = 0;
        } else if self.flame_motion(&body) {
            body.dx = 0;
            // $C935 moves the flame before building its contact rectangle.
            // Only $0747 freezes this handler; the generic body speed is unused.
            if self.protection.is_none_or(|p| p.freeze == 0)
                && body.box_row.is_some()
                && let Some(target) = [0x90, 0x80, 0x70, 0x90].get(usize::from(body.y_remainder))
            {
                let (x, remainder, y) = smb_model::motion::bowser_flame_step(
                    body.x,
                    body.remainder,
                    body.y as u8,
                    *target,
                    body.velocity_lo,
                    self.bowser_flames.unwrap(),
                );
                body.dx = x.wrapping_sub(body.x) as i16;
                body.x = x;
                body.remainder = remainder;
                body.y = (body.y & !0xff) | i16::from(y);
            }
        } else if frozen {
            // $C8FA follows terrain and contact. Damage can freeze the handler
            // on this very frame; $C902 still runs the window test below.
            body.dx = 0;
        } else if self.lakitu.is_some() && body.kind == Some(0x11) {
            self.step_lakitu(&mut body);
        } else if self.piranhas && body.kind == Some(0x0d) {
            self.step_piranha(&mut body);
        } else if self.lava_bubbles && body.kind == Some(0x0c) {
            self.step_lava_bubble(&mut body);
        } else if self.flying_koopa_motion && body.kind == Some(0x10) && body.box_row.is_some() {
            // Record births have no box row until observation supplies the
            // initializer's state. Do not patrol from those placeholder bytes.
            let counter = self
                .frame_counter
                .map_or(self.clock as u8, |c| c.wrapping_sub(1));
            let moved = smb_model::motion::flying_koopa_step(
                body.velocity_hi,
                body.motion,
                body.remainder,
                body.y as u8,
                counter,
            );
            body.dx = moved.dx;
            body.x = body.x.wrapping_add_signed(moved.dx);
            body.remainder = moved.x_remainder;
            body.y = (body.y & !0xff) | i16::from(moved.y_lo);
            body.velocity_hi = moved.phase;
            body.motion = moved.magnitude;
            body.facing = moved.facing;
        } else if self.swimming_fish_motion
            && matches!(body.kind, Some(0x0a | 0x0b))
            && body.box_row.is_some()
        {
            // Unobserved record births lack the initializer's anchor and phase.
            body.dx = 0;
            let mut moved = crate::projectiles::actor(&body);
            smb_model::swimming_fish::step(body.kind.unwrap(), body.slot, &mut moved);
            crate::projectiles::update_actor(&mut body, moved);
        } else if self.blooper_tier.is_some() && body.kind == Some(7) && body.box_row.is_some() {
            self.step_blooper(&mut body);
        } else if self.frenzy_bullets && body.kind == Some(8) {
            // MoveBulletBill fixes live frenzy bullets at -1.5 px/frame. Contact runs
            // first; a stomp takes the shared defeated gravity branch instead.
            if body.float & 0x20 == 0 {
                body.motion = 0xe8;
                let (dx, remainder) = smb_model::motion::side_step(body.motion, body.remainder);
                body.dx = dx;
                body.remainder = remainder;
                body.x = body.x.wrapping_add_signed(dx);
            } else {
                body.dx = 0;
                let moved = smb_model::motion::hopper_fall(
                    body.velocity_hi,
                    body.y_remainder,
                    body.velocity_lo,
                    body.y as u8,
                );
                body.y = match body.ruler {
                    BodyRuler::Fold => body.y.wrapping_add(i16::from(moved.delta)),
                    BodyRuler::Own => i16::from((body.y as u8).wrapping_add_signed(moved.delta)),
                };
                body.y_page = body.y_page.wrapping_add(moved.page);
                body.velocity_hi = moved.velocity;
                body.velocity_lo = moved.force;
                body.y_remainder = moved.y_remainder;
            }
        } else if self.flying_fish_motion && body.kind == Some(0x14) {
            if body.float & 0x20 == 0 {
                let (dx, remainder) = smb_model::motion::side_step(body.motion, body.remainder);
                body.dx = dx;
                body.remainder = remainder;
                body.x = body.x.wrapping_add_signed(dx);
            } else {
                body.dx = 0;
            }
            let moved = smb_model::motion::flying_fish_fall(
                body.float,
                body.velocity_hi,
                body.y_remainder,
                body.velocity_lo,
                body.y as u8,
            );
            body.y = match body.ruler {
                BodyRuler::Fold => body.y.wrapping_add(i16::from(moved.delta)),
                BodyRuler::Own => i16::from((body.y as u8).wrapping_add_signed(moved.delta)),
            };
            body.y_page = body.y_page.wrapping_add(moved.page);
            body.velocity_hi = moved.velocity;
            body.velocity_lo = moved.force;
            body.y_remainder = moved.y_remainder;
        } else if self.hopper_motion && body.kind == Some(0x0e) {
            let moved = smb_model::motion::hopper_fall(
                body.velocity_hi,
                body.y_remainder,
                body.velocity_lo,
                body.y as u8,
            );
            body.y = match body.ruler {
                BodyRuler::Fold => body.y.wrapping_add(i16::from(moved.delta)),
                BodyRuler::Own => i16::from((body.y as u8).wrapping_add_signed(moved.delta)),
            };
            body.y_page = body.y_page.wrapping_add(moved.page);
            body.velocity_hi = moved.velocity;
            body.velocity_lo = moved.force;
            body.y_remainder = moved.y_remainder;
            body.step_by_law(None);
        } else if self.walker_motion(body.kind) {
            if smb_model::motion::animal_declines(body.float) {
                if body.wake_timer == 0 {
                    body.float = 0;
                    let counter = self
                        .frame_counter
                        .map_or(self.clock as u8, |c| c.wrapping_sub(1));
                    body.facing = (counter & 1) + 1;
                    let hard = self.objects.as_ref().is_some_and(|o| o.flag != 0);
                    body.motion = match (body.facing, hard) {
                        (1, false) => 8,
                        (1, true) => 12,
                        (_, false) => 0xf8,
                        (_, true) => 0xf4,
                    };
                } else if body.wake_timer == 14 && body.kind == Some(6) {
                    self.bodies[which] = body;
                    return Some(Death {
                        slot: body.slot,
                        id: 6,
                        cause: death::Cause::StompExpired,
                    });
                }
                // $CAC8 can wake the body without moving it. Its return still
                // reaches $C902's window test, including on the wake frame.
            } else {
                if smb_model::motion::animal_asks_gravity(body.float) {
                    let moved = smb_model::motion::animal_fall(
                        body.float,
                        body.velocity_hi,
                        body.y_remainder,
                        body.velocity_lo,
                        body.y as u8,
                    );
                    body.y = match body.ruler {
                        BodyRuler::Fold => body.y.wrapping_add(i16::from(moved.delta)),
                        BodyRuler::Own => {
                            i16::from((body.y as u8).wrapping_add_signed(moved.delta))
                        }
                    };
                    body.y_page = body.y_page.wrapping_add(moved.page);
                    body.velocity_hi = moved.velocity;
                    body.velocity_lo = moved.force;
                    body.y_remainder = moved.y_remainder;
                }
                body.step_by_law(None);
            }
        } else if body.kind == Some(5) && self.projectiles.is_some() {
            self.step_hammer_bro(&mut body);
        } else if let Some(kind) = body.kind {
            // A body the loader armed steps only if its id is one of the five this wiring
            // models; the rest are [`Spawner::unmodelled`] and keep their place, so that a
            // rollout never mistakes an invented motion for a law. `$00` joined that set on
            // SMB-363's measurement -- it is the walker under another name, and a body which
            // steps at rate 0 because nobody armed it with a rate is an invented motion too,
            // in the other direction. A body a CALLER posed
            // (`SLOT_NONE`) is a different claim -- the caller asserted the kind, and the
            // sketch has always moved what a caller posed -- so it is stepped on whatever its
            // kind's law says, `Side::Still` and all.
            // Seeded in-flight bullets use their own loop, outside the record spawner.
            let steps = body.slot == Body::SLOT_NONE || is_modelled(kind) || kind == 0x33;
            // Under the flag only, and a counter only: an id this wiring places without stepping
            // is a family-1 body the law cannot reach, and that must not be printable as nothing.
            if self.body_y_law && !steps && smb_model::motion::is_ca77_id(kind) {
                *self.body_y_not_stepped.entry(kind).or_default() += 1;
            }
            // `$DFC1` first, because `$C8E0` does: the ahead test runs three calls in front of
            // the handler dispatch, so a body that turns has turned by the time the mover is
            // asked. OFF by default -- see [`Sketch::object_turn`] for what that costs.
            // Collapsed to one `if` because clippy's `collapsible_if` refuses the nested form now
            // that let-chains exist; a `None` answer stays silent -- an unaskable body is neither
            // an ask nor a turn.
            if steps
                && kind != 0x33
                && self.object_turn
                && let Some(turn) = self.object_ahead_turn(kind, &body)
            {
                self.object_ahead_asks += 1;
                if turn {
                    let (motion, facing) =
                        smb_model::motion::negate_rate_and_facing(body.motion, body.facing);
                    body.motion = motion;
                    body.facing = facing;
                    self.object_turns += 1;
                }
            }
            if steps {
                // The body's own Y first, and only under the flag: the contact pass runs before
                // the mover in the engine's order, and OFF must reach `step_by_law` with every
                // byte it has always been handed.
                if self.body_y_law {
                    self.step_body_y(&mut body);
                }
                // The rider question, asked BEFORE the mover spends the frame and only under
                // `--car-ridden`. OFF this is `None` -- the byte the mover has always been given
                // -- and no counter above moves, which is what makes the flag-off legs a control
                // rather than a tautology.
                let rider = if self.car_ridden && body.car.is_some() {
                    self.car_ridden_asks += 1;
                    self.body_car_rider(&body)
                } else {
                    None
                };
                let y_before = body.y;
                body.step_by_law(rider);
                if rider == Some(true) && body.y == y_before {
                    self.car_ridden_quiet += 1;
                }
            }
        }
        self.bodies[which] = body;

        // The ordinary handler reaches $D67A for kind 0 too: slot enable, not
        // kind, distinguishes a live Koopa from an empty slot. Keep the older
        // window policy when ordinary enemy motion is disabled.
        let kind = body.kind.filter(|kind| self.hopper_motion || *kind != 0);

        // Both gates belong to the caller of the death module, and the mode is the one this
        // frame's row prints: outside `$0772 == 3` neither arm of `$D67A` means anything
        // (docs/smb-facts.md:304). `run_mode` has already been ramped by the pass above, so
        // it names this frame and not the one behind.
        let (Some(spawner), Some(kind)) = (self.objects.as_ref(), kind) else {
            return None;
        };
        if spawner.run_mode < Spawner::MODE_PLAY || !death::window_tested(kind) {
            return None;
        }
        let object = death::Object {
            id: kind,
            x: body.x,
            y_page: body.y_page,
            state: body.float,
        };
        death::window_verdict(&object, spawner.camera()).map(|cause| Death {
            slot: body.slot,
            id: kind,
            cause,
        })
    }

    /// Add births to the world. Group members whose slots have not had their turn join
    /// before the walk; other births join afterwards through the deferred list.
    pub(crate) fn arm(&mut self, armed: impl IntoIterator<Item = Body>) {
        let before = self.bodies.len();
        for mut body in armed {
            if body.kind == Some(0x11)
                && let Some(lakitu) = &mut self.lakitu
            {
                let phase = self.slot_phases[usize::from(body.slot)];
                lakitu.reappear = 0;
                body.motion = 0;
                body.velocity_hi = 0;
                body.velocity_lo = 0;
                body.y_page = 1;
                body.facing = 2;
                body.box_row = Some(3);
                body.remainder = phase.x_remainder;
                body.y_remainder = phase.y_remainder;
                body.contact_latched = phase.contact_latched;
            }
            if self.piranhas && body.kind == Some(0x0d) {
                let mut state = smb_model::piranha::State {
                    y: body.y as u8,
                    ..smb_model::piranha::State::default()
                };
                state.initialize();
                body.y_page = 1;
                body.motion = state.speed;
                body.float = state.state;
                body.velocity_hi = state.moving;
                body.velocity_lo = state.lower;
                body.y_remainder = state.upper;
                body.box_row = Some(state.box_row);
                if let Some(phase) = self.slot_phases.get(usize::from(body.slot)) {
                    body.contact_latched = phase.contact_latched;
                    body.remainder = phase.x_remainder;
                    body.facing = phase.facing;
                }
            }
            if self.lava_bubbles && body.kind == Some(0x0c) {
                // $C2F7 resets Y and velocity but preserves both position fractions.
                body.y = 258;
                body.y_page = 2;
                body.wake_timer = 1;
                body.box_row = Some(9);
                body.facing = 2;
                if let Some(phase) = self.slot_phases.get(usize::from(body.slot)) {
                    body.contact_latched = phase.contact_latched;
                    body.motion = phase.motion;
                    body.remainder = phase.x_remainder;
                    body.y_remainder = phase.y_remainder;
                }
            }
            if self.walker_motion(body.kind) || self.hopper_motion && body.kind == Some(0x0e) {
                body.box_row = Some(if body.kind == Some(6) { 9 } else { 3 });
                body.y_page = 1;
                if self.red_koopa_motion && body.kind == Some(3) {
                    // $C31E calls the shared initializer, then $C321 sets state 1.
                    body.float = 1;
                }
                if let Some(phase) = self.slot_phases.get(usize::from(body.slot)) {
                    body.contact_latched = phase.contact_latched;
                    body.remainder = phase.x_remainder;
                    body.y_remainder = phase.y_remainder;
                    // $C7D1 preserves the force; ordinary $C363 initialization clears it.
                    if body.kind == Some(0x0e) {
                        body.velocity_hi = phase.velocity_hi;
                        body.velocity_lo = phase.velocity_lo;
                    }
                }
            }
            if let Some(firebars) = &mut self.firebars
                && let Some(slot) = firebars.slots.get_mut(usize::from(body.slot))
            {
                // Record births need the native initializer's phase and +4 pivot.
                *slot = None;
            }
            if body.slot < 5
                && let Some(projectiles) = &mut self.projectiles
            {
                projectiles.seeded_bros &= !(1 << body.slot);
            }
            debug_assert!(
                body.slot == Body::SLOT_NONE
                    || !self
                        .bodies
                        .iter()
                        .any(|held| held.slot == body.slot && !held.is_stomped()),
                "slot {} armed with {:?} while it still holds {:?}",
                body.slot,
                body.kind,
                self.bodies
                    .iter()
                    .find(|held| held.slot == body.slot)
                    .and_then(|held| held.kind),
            );
            self.bodies.push(body);
        }
        if self.bodies.len() != before {
            // The deferred group's caller may have a lower slot than members that already
            // walked. Restore slot order before the following frame's contacts.
            self.bodies.sort_by_key(|body| body.slot);
        }
    }
}

#[cfg(test)]
mod object_tests {
    use super::*;

    /// A record stream out of a slice, wrapped at `$FFFF` the way the zero-page pointer does.
    fn records(bytes: &'static [u8]) -> Prg {
        std::sync::Arc::new(move |addr: u16| {
            let off = usize::from(addr).wrapping_sub(0x9F51);
            bytes.get(off).copied().unwrap_or(0xFF)
        })
    }

    /// `$0F` page row to page 1, then a record at X `$110` for id `$06`.
    const ONE_WALKER: &[u8] = &[0x0F, 0x01, 0x11, 0x06, 0xFF];
    /// The same, armed with the `$25` chase lift.
    const ONE_LIFT: &[u8] = &[0x0F, 0x01, 0x11, 0x25, 0xFF];
    /// The same, armed with id `$32` -- SMB-199's blind, 10 of the 13 loader-blind births.
    const ONE_BLIND: &[u8] = &[0x0F, 0x01, 0x11, 0x32, 0xFF];
    /// The same, armed with id `$00`: an enabled slot whose id byte reads 0, which SMB-363
    /// showed is a running object and SMB-360 showed walks west at half a pixel a frame.
    const ONE_ID0: &[u8] = &[0x0F, 0x01, 0x11, 0x00, 0xFF];
    /// The same, armed with id `$0F`: the id the level-3 boards place. Byte 0 `$0F` is the page
    /// ROW; the id lives in the fourth byte, so this is one enemy, not two rows.
    const ONE_ID0F: &[u8] = &[0x0F, 0x01, 0x11, 0x0F, 0xFF];
    /// The same window, with a two-Goomba group through `$C71B`.
    const SECOND_PLACER: &[u8] = &[0x0F, 0x01, 0x11, 0x37, 0xFF];

    fn air() -> TileMap {
        TileMap {
            tiles: vec![0x24; 64 * 32],
            columns: 64,
            empty: 0x24,
        }
    }

    fn loaded(bytes: &'static [u8]) -> Sketch<TileMap> {
        let mut world = Sketch::new(air());
        world.load_area(
            records(bytes),
            Area {
                base: 0x9F51,
                gate: 0,
                flag: 0,
            },
        );
        world
    }

    /// The mode ramp, in the only form a rollout can see it: the pass is refused for the
    /// first three frames of an area because `$AEF9` reads the byte the row BEHIND left, and
    /// the ramp starts at 0 with the `$90CC` clear.
    #[test]
    fn a_fresh_area_refuses_the_pass_until_the_ramp_reaches_three() {
        let mut world = loaded(ONE_WALKER);
        for frame in 1..=3 {
            let _ = world.step(Press::REST);
            assert!(
                world.bodies.is_empty(),
                "frame {frame}: run_mode read {:?} and the pass may not run",
                world.objects().map(|s| s.run_mode),
            );
        }
        let _ = world.step(Press::REST);
        assert_eq!(
            world.bodies.len(),
            1,
            "the fourth frame reads 3 from the row behind and the record is born"
        );
        assert_eq!(world.objects().map(|s| s.reseeds), Some(1));
    }

    /// A body carries the bytes its own law reads, so a rollout needs no RAM row to look
    /// back at: the walker is born facing 2 at `$F8` sixteenths -- rate from `$C30C[0]` via
    /// `$C30E`, reached through `$C2F1`'s `JSR`, and facing from `$C35A`/`$C35C` -- and walks
    /// the mover's own -1, 0, -1, 0 and not a remembered `dx`. This doc used to name `$C7D1`
    /// and `$C7D5`, which are id `$0E`'s entry: the same `$F8`, written for a different id.
    #[test]
    fn a_walker_walks_the_movers_law_and_not_a_remembered_dx() {
        let mut world = loaded(ONE_WALKER);
        for _ in 0..4 {
            let _ = world.step(Press::REST);
        }
        let born = world.bodies[0];
        assert_eq!(born.kind, Some(0x06));
        assert_eq!((born.motion, born.facing, born.remainder), (0xF8, 2, 0));
        assert_eq!(
            (born.slot, born.car.is_none()),
            (0, true),
            "an animal is no car"
        );
        assert_eq!(
            born.x, 0x0110,
            "page 1 from the $0F row, X $10 from the record"
        );
        assert_eq!(
            born.y, 0x18,
            "$C26C's +8: an enemy is born eight px under its record"
        );
        assert_eq!(born.lethal, Some(true));

        let _ = world.step(Press::REST);
        assert_eq!(world.bodies[0].x, 0x010F, "-1 px, remainder $80");
        assert_eq!(world.bodies[0].remainder, 0x80);
        let _ = world.step(Press::REST);
        assert_eq!(
            world.bodies[0].x, 0x010F,
            "the carry pays the pixel back: 0 px"
        );
        let _ = world.step(Press::REST);
        assert_eq!(
            world.bodies[0].x, 0x010E,
            "and the next frame takes it again"
        );
    }

    /// SMB-363's frozen body, unfrozen: an `id $00` slot is armed with the walker's own bytes
    /// and walks, where it used to be armed with rate 0 and stand in one column for ever.
    ///
    /// The three things worth pinning are the rate, that it is no longer counted as
    /// unmodelled, and what this change deliberately does NOT say: an `id $00` body is still
    /// `lethal: None`. Moving a body is not sentencing it -- the kill law is KILL-LAW-01's
    /// question, gated on Planck's box-row map, and a test that inferred lethality from a
    /// position would be exactly the over-claim that entry exists to prevent.
    #[test]
    fn an_id_zero_slot_walks_and_says_nothing_about_killing() {
        let mut world = loaded(ONE_ID0);
        for _ in 0..4 {
            let _ = world.step(Press::REST);
        }
        let born = world.bodies[0];
        assert_eq!(
            born.kind,
            Some(0x00),
            "the id byte is read, not mistaken for emptiness"
        );
        assert_eq!(
            (born.motion, born.facing),
            (0xF8, 2),
            "$C30C[0] and $C35A, the same two stores $06 pays"
        );
        assert_eq!(born.x, 0x0110);
        assert_eq!(
            born.y, 0x18,
            "id $00 is below $15, so $C26C's +8 applies to it too"
        );
        assert_eq!(
            born.lethal, None,
            "and no word about its harm is invented here"
        );
        assert!(
            world.objects().unwrap().unmodelled.is_empty(),
            "a body this wiring steps is not an unmodelled one"
        );

        let _ = world.step(Press::REST);
        assert_eq!(world.bodies[0].x, 0x010F, "-1 px, the mover's own carry");
        assert_eq!(world.bodies[0].remainder, 0x80);
        let _ = world.step(Press::REST);
        assert_eq!(
            world.bodies[0].x, 0x010F,
            "the carry pays the pixel back: 0 px"
        );
        let _ = world.step(Press::REST);
        assert_eq!(
            world.bodies[0].x, 0x010E,
            "and the next frame takes it again"
        );
    }

    /// The birth table is the cartridge's, not this file's.
    ///
    /// Every byte this test asserts is read out of the image and the Rust table is required to
    /// answer with that byte, so a table that drifts from the ROM fails here rather than in a
    /// rollout 1 000 frames later. The dispatch is `$C26C`'s post-step `JSR $C27F`, which jumps
    /// through `$C282 + 2*id`; each entry is a handful of instructions that stamp some of
    /// `$0058,x` (the rate), `$0046,x` (the facing) and `$049A,x` (the object-box row).
    /// `~/.local/state/smb/PF201/bodymotion00/BODY-MOTION-00.md` walked the same table by hand
    /// and `~/.local/state/smb/PF209/birth00/logs/birth-all-ids.out` reads the same three bytes
    /// off 1 290 recorded births, so this test, that census and that disassembly are three ways
    /// of asking one question. Every window below was read out of the image before it was
    /// asserted -- `tools/smb-survey/rom/dis6502.py C2E0 C380` prints this region as
    /// instructions, which is how the two `$C35A` entries and id `$28`'s store got their
    /// addresses right. Where the three disagree, this test is the one that has to move.
    #[test]
    fn the_birth_table_is_read_off_the_cartridge_and_not_remembered() {
        let Some(rom) = smb_model::cartridge::read_or_skip() else {
            return;
        };
        // `file = addr - $8000 + 16`, the one address map this profile decodes.
        let file = |addr: u16| usize::from(addr) - 0x8000 + 16;
        let at = |addr: u16| rom[file(addr)];
        let word = |addr: u16| u16::from(at(addr)) | (u16::from(at(addr + 1)) << 8);
        let entry = |id: u8| word(0xC282 + 2 * u16::from(id));
        let bytes = |addr: u16, n: usize| &rom[file(addr)..file(addr) + n];

        // The vectors: which entry each id is sent to.
        for id in [0x00u8, 0x01, 0x02] {
            assert_eq!(entry(id), 0xC30E, "id ${id:02X} goes to the rate routine");
        }
        assert_eq!(entry(0x03), 0xC31E);
        assert_eq!(entry(0x05), 0xC328);
        assert_eq!(entry(0x06), 0xC2F1);
        assert_eq!(entry(0x07), 0xC342);
        assert_eq!(entry(0x08), 0xC36B);
        assert_eq!(entry(0x0c), 0xC2F7);
        assert_eq!(entry(0x0d), 0xC787);
        assert_eq!(entry(0x0e), 0xC7D1);
        assert_eq!(entry(0x0f), 0xC34A, "the vector sends id $0F to $C34A");
        assert_eq!(
            bytes(0xC34A, 18),
            &[
                0xA0, 0x30, 0xB5, 0xCF, 0x9D, 0x01, 0x04, 0x10, 0x02, 0xA0, 0xE0, 0x98, 0x75, 0xCF,
                0x95, 0x58, 0xA9, 0x03
            ],
            "$C34A computes $0401,x and $0058,x and falls into $C35A's `LDA #$03`"
        );
        assert_eq!(entry(0x25), 0xC812);
        assert_eq!(entry(0x28), 0xC80B);
        assert_eq!(entry(0x29), 0xC803);
        for id in [0x04u8, 0x09, 0x13, 0x32] {
            assert_eq!(entry(id), 0xC2F0, "id ${id:02X} is sent to a bare RTS");
        }
        assert_eq!(
            bytes(0xC2F0, 1),
            &[0x60],
            "$C2F0 is `RTS`: it stamps nothing"
        );

        // $C30E, the one store five ids share, and the table it reads from.
        let c30e: &[u8] = &[
            0xA0, 0x01, 0xAD, 0x6A, 0x07, 0xD0, 0x01, 0x88, 0xB9, 0x0C, 0xC3, 0x95, 0x58, 0x4C,
        ];
        assert_eq!(bytes(0xC30E, c30e.len()), c30e, "$C30E");
        assert_eq!(word(0xC31C), 0xC35A, "$C30E ends `JMP $C35A`");
        assert_eq!(at(0xC30C), 0xF8, "$C30C[0]: the rate where $076A reads 0");
        assert_eq!(
            at(0xC30D),
            0xF4,
            "$C30C[1]: the rate where $076A is nonzero"
        );
        assert_eq!(
            bytes(0xC31E, 3),
            &[0x20, 0x0E, 0xC3],
            "$C31E opens `JSR $C30E`, so id $03 pays the same rate"
        );
        assert_eq!(
            bytes(0xC2F1, 6),
            &[0x20, 0x0E, 0xC3, 0x4C, 0x46, 0xC3],
            "$C2F1 is `JSR $C30E` then `JMP $C346`: id $06 shares the rate too"
        );
        for id in [0x00u8, 0x01, 0x02, 0x03, 0x06] {
            assert_eq!(
                birth_motion(id, 0),
                at(0xC30C),
                "id ${id:02X} is armed by $C30E"
            );
            assert_eq!(birth_motion(id, 1), at(0xC30D));
        }

        // The facing store -- one store, entered two ways. $C35C is TWO BYTES INTO $C35A:
        // $C35A opens `LDA #$03`, which is the row, and $C35C's callers bring their own.
        assert_eq!(
            bytes(0xC35A, 9),
            &[0xA9, 0x03, 0x9D, 0x9A, 0x04, 0xA9, 0x02, 0x95, 0x46],
            "$C35A: row $03, then the facing store at $C35F"
        );
        assert_eq!(
            bytes(0xC35C, 7),
            &[0x9D, 0x9A, 0x04, 0xA9, 0x02, 0x95, 0x46],
            "$C35C is $C35A's third byte: a mid-instruction entry, and the same store"
        );
        let face = at(0xC360);
        assert_eq!(face, 2, "$C35F is `LDA #$02 / STA $46,x`");
        assert_eq!(
            (at(0xC36C), at(0xC7D2)),
            (2, 2),
            "$C36B and $C7D1 write the same 2 for $08 and $0e"
        );
        assert_eq!(
            bytes(0xC346, 4),
            &[0xA9, 0x09, 0xD0, 0x12],
            "$C346 loads row $09 and branches unconditionally"
        );
        assert_eq!(
            0xC34A + u16::from(at(0xC349)),
            0xC35C,
            "$C348's `BNE $C35C` -- taken every time, because A is $09"
        );
        assert_eq!(
            bytes(0xC342, 4),
            &[0xA9, 0x00, 0x95, 0x58],
            "$C342 zeroes id $07's rate and falls into $C346"
        );
        assert_eq!(
            birth_motion(0x07, 0),
            at(0xC343),
            "so id $07 is armed with 0"
        );
        assert_eq!(
            bytes(0xC7D1, 13),
            &[
                0xA9, 0x02, 0x95, 0x46, 0xA9, 0xF8, 0x95, 0x58, 0xA9, 0x03, 0x9D, 0x9A, 0x04
            ],
            "$C7D1: facing $02, its OWN `LDA #$f8 / STA $58,x`, row $03"
        );
        assert_eq!(
            birth_motion(0x0e, 0),
            at(0xC7D6),
            "and id $0E's rate is that byte"
        );
        assert_eq!(
            bytes(0xC787, 4),
            &[0xA9, 0x01, 0x95, 0x58],
            "$C787 arms id $0D with rate $01"
        );
        assert_eq!(
            birth_motion(0x0d, 0),
            at(0xC788),
            "faithful, and inert: $0D travels in Y"
        );
        assert_eq!(
            bytes(0xC80B, 4),
            &[0xA9, 0x00, 0x95, 0x58],
            "$C80B arms id $28 with rate $00 in plain sight"
        );
        assert_eq!(birth_motion(0x28, 0), at(0xC80C));
        assert_eq!(
            bytes(0xC803, 8),
            &[0xA9, 0xFF, 0x9D, 0xA2, 0x03, 0x4C, 0x28, 0xC8],
            "$C803 arms id $29's $03A2,x and jumps: no rate store, so the 0 is a census number"
        );
        assert_eq!(
            birth_motion(0x29, 0),
            0,
            "and this module says 0 for a byte nobody stamped"
        );

        // The facing table, against the stores above.
        for id in [
            0x00u8, 0x01, 0x02, 0x03, 0x05, 0x06, 0x07, 0x08, 0x0a, 0x0b, 0x0c, 0x0e,
        ] {
            assert_eq!(
                birth_facing(id),
                face,
                "id ${id:02X} reaches a facing store"
            );
        }
        // The ids whose entry writes no facing byte in the instructions walked. Ids $25/$28/$29
        // and $0D are witnessed by the census instead: all 929 of their recorded birth rows
        // (2 + 440 + 476 + 11) read $00. That is a recording, not a closure this test walked.
        for id in [0x04u8, 0x09, 0x0d, 0x13, 0x25, 0x28, 0x29, 0x32] {
            assert_eq!(birth_facing(id), 0, "id ${id:02X} keeps what its slot held");
        }
    }

    /// A lift is born exactly on its record row, carries the eight bytes `$D5D3` reads, and
    /// costs him nothing to walk into: the class body `$C965` never reaches `$D853`
    /// (docs/smb-facts.md:370), so the contact geometry is not asked.
    #[test]
    fn a_lift_is_born_on_its_record_row_and_is_not_a_contact_event() {
        let mut world = loaded(ONE_LIFT);
        for _ in 0..4 {
            let _ = world.step(Press::REST);
        }
        assert_eq!(world.bodies.len(), 1);
        let lift = world.bodies[0];
        assert_eq!(lift.kind, Some(0x25));
        assert_eq!(lift.y, 0x10, "no +8 for an id at or above $15");
        assert_eq!(
            (lift.motion, lift.remainder),
            (0x90, 0),
            "target row; home row"
        );
        assert_eq!(lift.lethal, Some(false));
        assert!(lift.car.is_some(), "the chase law travels in a Car");

        // The same geometry, judged twice: an animal here costs a life, a lift does not.
        let posed = |kind: u8| {
            let mut world = Sketch::new(air());
            world.x = 300;
            world.y = 176;
            world.take_off_y = 176;
            world.v_speed = 4;
            world.prev_v_speed = 4;
            world.grounded = false;
            world.bodies.push(Body {
                kind: Some(kind),
                x: 301,
                y: 176,
                ..Body::default()
            });
            world.step(Press::REST)
        };
        assert_eq!(
            posed(0x06),
            Contact::Harm,
            "geometry alone decides an animal"
        );
        assert_eq!(
            posed(0x25),
            Contact::Nothing,
            "and a lift never reaches the routine that asks it"
        );
    }

    /// A lift moves in Y, which a remembered `dx` could not express. `$D5D3` at rest above its
    /// home row sinks one pixel every eighth frame, and it is the CAR's clock and not the
    /// sketch's that decides which eighth -- so the assertion is "one pixel within ten
    /// frames", which is true at every phase and false for a body that cannot move vertically.
    #[test]
    fn a_lift_moves_in_y_and_not_only_in_x() {
        let mut world = loaded(ONE_LIFT);
        for _ in 0..4 {
            let _ = world.step(Press::REST);
        }
        let born = world.bodies[0];
        for _ in 0..10 {
            let _ = world.step(Press::REST);
        }
        let after = world.bodies[0];
        assert_eq!(
            after.y,
            born.y + 1,
            "one pixel down, on the car's own clock"
        );
        assert_eq!(
            after.x, born.x,
            "and a `$25`'s X is measured unmoved on 62 035 pairs: `Side::Still`"
        );
    }

    /// A body is released AFTER it steps, with the sketch's own camera and `right = left +
    /// 255`, and the release names its cause and frees the slot it held.
    #[test]
    fn a_body_west_of_the_camera_is_released_after_the_step_with_a_named_cause() {
        let mut world = loaded(ONE_WALKER);
        for _ in 0..4 {
            let _ = world.step(Press::REST);
        }
        let slot = world.bodies[0].slot;
        assert_eq!(world.objects().unwrap().slot(usize::from(slot)), Some(0x06));
        // The camera moves 400 px east in one go -- a caller that measured it, which is what
        // `Spawner::camera_left` is public for. The west bound for an id under `$0D` is
        // `left - 72`, so 272 is 200 px west of it.
        world.objects_mut().unwrap().camera_left = 400;
        let _ = world.step(Press::REST);
        assert!(world.bodies.is_empty(), "the walk took it");
        let deaths = &world.objects().unwrap().deaths;
        assert_eq!(deaths.len(), 1);
        assert_eq!(deaths[0].cause, Cause::WestEdge);
        assert_eq!(deaths[0].id, 0x06);
        assert_eq!(
            world.objects().unwrap().slot(usize::from(slot)),
            None,
            "$C998 clears the enable byte, so the slot is free for the next record"
        );
    }

    /// SMB-199's blind: `$32` has no `Law::from_kind`, and 10 of the 13 loader-blind births
    /// are that id. It is armed, it holds its slot, it is recorded, and it is not modelled.
    #[test]
    fn an_id_outside_the_four_is_a_visible_blind_and_is_never_stepped() {
        let mut world = loaded(ONE_BLIND);
        for _ in 0..4 {
            let _ = world.step(Press::REST);
        }
        assert_eq!(world.bodies.len(), 1, "the body is not silently dropped");
        let blind = world.bodies[0];
        assert_eq!(blind.kind, Some(0x32));
        assert_eq!(blind.lethal, None, "and no word about its kind is invented");
        assert_eq!(
            world.objects().unwrap().unmodelled.as_slice(),
            &[Unmodelled {
                slot: 0,
                id: 0x32,
                x: 0x0110,
                // No `+8`: `$C26C` adds it for an id below `$15`, and `$32` is not.
                y: 0x10,
            }]
        );
        for _ in 0..8 {
            let _ = world.step(Press::REST);
            assert_eq!(world.bodies[0].x, 0x0110, "an unread law moves nothing");
        }
    }

    /// A fresh id `$0F` is born with the collision-box row its own initializer stores: the
    /// vector `$C282` sends id `$0F` to `$C34A`, and `$C34A` falls through into `$C35A`'s
    /// `LDA #$03 / STA $049A,x`. A body carrying `box_row: None` is metadata the spawner
    /// never handed over: the contact path judges such a body at its `unwrap_or(9)` fallback
    /// (`sketch.rs:3366`, `sketch.rs:4068`), a different box from row 3.
    #[test]
    fn an_id_0f_is_born_with_the_box_row_its_initializer_stores() {
        let mut world = loaded(ONE_ID0F);
        // Four frames: the pass is refused until `$0772` ramps to 3.
        for _ in 0..4 {
            let _ = world.step(Press::REST);
        }
        assert_eq!(world.bodies.len(), 1, "the record armed one body");
        let born = world.bodies[0];
        assert_eq!(born.kind, Some(0x0f));
        assert_eq!(born.slot, 0);
        assert_eq!(born.y, 24, "`$C26C` adds 8 for an id below `$15`");
        // The regression, read as METADATA and not as geometry.
        assert_eq!(
            born.box_row,
            Some(3),
            "$C34A falls through $C35A, so a fresh id $0F carries row 3, not `None`"
        );
        // The row is one the table answers, and it is NOT the fallback the contact path
        // invents for a body that carries nothing.
        assert_eq!(born.box_row.and_then(object_box_row), object_box_row(3));
        assert_ne!(
            object_box_row(3),
            object_box_row(9),
            "row 3 and the row-9 fallback are different boxes"
        );
        // Birth stays a VISIBLE blind: id $0F is outside `Spawner::MODELLED` (8545).
        assert_eq!(
            world.objects().unwrap().unmodelled.as_slice(),
            &[Unmodelled {
                slot: 0,
                id: 0x0f,
                x: 0x0110,
                y: 24,
            }]
        );

        // Unchanged-kind controls, same helper, same window, one record each.
        for (bytes, id, want) in [
            (ONE_ID0, 0x00u8, Some(3)),    // $C30E ends `JMP $C35A`
            (ONE_WALKER, 0x06u8, Some(9)), // $C346 loads $09 and branches to $C35C
            (ONE_LIFT, 0x25u8, None),      // $C812: no row in this wiring
            (ONE_BLIND, 0x32u8, None),     // $C2F0 is one RTS
        ] {
            let mut control = loaded(bytes);
            for _ in 0..4 {
                let _ = control.step(Press::REST);
            }
            assert_eq!(control.bodies.len(), 1, "control id {id:02x}");
            assert_eq!(control.bodies[0].kind, Some(id));
            assert_eq!(
                control.bodies[0].box_row, want,
                "control id {id:02x} keeps its row"
            );
        }
    }

    /// A group record advances once and leaves its two members in occupied slots.
    #[test]
    fn the_second_placer_is_counted_once_and_arms_its_members() {
        let mut world = loaded(SECOND_PLACER);
        for _ in 0..8 {
            let _ = world.step(Press::REST);
        }
        assert_eq!(world.bodies.len(), 2);
        let spawner = world.objects().unwrap();
        assert_eq!(spawner.second_placer, 1);
        assert_eq!(spawner.births, 2);
        assert_eq!(spawner.loader.cursor, 4);
        assert!(
            spawner.unmodelled.is_empty(),
            "and it is not a blind either"
        );
    }

    /// The invariant, asserted where the id byte is written: a slot's id never changes while
    /// its enable byte stays nonzero. Release, then birth; never a swap.
    #[test]
    fn a_slot_never_changes_id_while_it_holds_one() {
        /// Two records, both admitted at once by a wide window: `$06` into slot 0 and `$28`
        /// into slot 1, and a third `$06` waiting for whichever slot empties first.
        const THREE: &[u8] = &[
            0x0F, 0x01, 0x11, 0x06, 0x21, 0x28, 0x0F, 0x01, 0x31, 0x06, 0xFF,
        ];
        let mut world = loaded_on_floor(THREE);
        let mut held: [Option<u8>; Spawner::SLOTS] = [None; Spawner::SLOTS];
        for _ in 0..400 {
            // East with B, and the mover's own px: the walk has to be REACHED, and the only
            // thing that moves a camera is the ask, so a leg that presses nothing arms one
            // record and stops (SMB-211: auto-scroll is 0 frames of 258 915).
            let _ = world.step(Press::RUN_EAST);
            let Some(spawner) = world.objects() else {
                continue;
            };
            for (slot, was) in held.iter_mut().enumerate() {
                let now = spawner.slot(slot);
                assert!(
                    !(was.is_some() && now.is_some() && *was != now),
                    "slot {slot} went from {was:?} to {now:?} without an empty frame between",
                );
                *was = now;
            }
        }
        let spawner = world.objects().unwrap();
        assert!(
            spawner.births >= 2,
            "the rollout actually armed bodies to test, and it armed {}",
            spawner.births
        );
        assert!(
            !spawner.deaths.is_empty(),
            "and released them, so the empty-then-live order was reached at all"
        );
    }

    /// One reseed per area load, and a reseed is the `$90CC` clear: cursor, page, latch, slot
    /// row, camera and mode ramp all go back to their cold values, and the loader's own
    /// cursor is never read from a recording.
    #[test]
    fn one_reseed_happens_on_the_sketchs_own_area_load() {
        const TWO_PAGES: &[u8] = &[0x0F, 0x01, 0x11, 0x06, 0x0F, 0x02, 0x11, 0x06, 0xFF];
        let mut world = loaded(TWO_PAGES);
        for _ in 0..6 {
            let _ = world.step(Press::REST);
        }
        assert_eq!(world.bodies.len(), 1);
        assert!(world.objects().unwrap().loader.cursor > 0);

        world.load_area(
            records(TWO_PAGES),
            Area {
                base: 0x9F51,
                gate: 0,
                flag: 0,
            },
        );
        let spawner = world.objects().unwrap();
        assert_eq!(spawner.reseeds, 2, "exactly one more, for this area load");
        assert_eq!(
            (
                spawner.loader.cursor,
                spawner.loader.page,
                spawner.loader.latch
            ),
            (0, 0, false),
            "Loader::fresh, which is what a load wipe leaves $0739-$073B"
        );
        assert_eq!(spawner.run_mode, 0, "and the level-start ramp starts again");
        assert_eq!(
            spawner.camera_left, 0,
            "$071C is inside the $0000-$07FF clear"
        );
        assert_eq!(spawner.slots, [None; Spawner::SLOTS]);
        assert_eq!(spawner.births, 0);
        assert!(
            world.bodies.is_empty(),
            "the slot row IS the bodies, so an area load empties both"
        );
    }

    /// The camera is [`Spawner::scroll`]'s and never goes back; the right edge is not a second
    /// quantity.
    ///
    /// Driven by the mover and not by writing `world.x`: a body moved by hand asks for nothing,
    /// and the cartridge scrolled on 0 frames of 258 915 with nothing asked, so a camera that
    /// trailed a teleported X was the placeholder's belief in auto-scroll, not the law.
    #[test]
    fn the_cameras_right_edge_is_his_plus_255_and_never_loses_ground() {
        let mut world = loaded_on_floor(ONE_WALKER);
        assert_eq!(
            world.objects().unwrap().camera(),
            death::Camera {
                left: 0,
                right: 255
            },
            "a cold start is $B038's left 0, right 255"
        );
        let mut behind = 0_u16;
        for frame in 1..=200 {
            let _ = world.step(Press::RUN_EAST);
            let spawner = world.objects().unwrap();
            assert_eq!(spawner.camera().right, spawner.camera_left + 255);
            assert!(
                spawner.camera_left >= behind,
                "frame {frame}: `$AFD1` is an adc, and the camera went from {behind} to {}",
                spawner.camera_left,
            );
            behind = spawner.camera_left;
        }
        let ahead = world.objects().unwrap().camera_left;
        assert!(ahead > 0, "he ran east and the camera followed");
        // Then west, from behind the camera. The frame he is teleported on still pays the band
        // the run left behind -- `$0755` is one frame stale, and that IS the law -- and after
        // that a band of 0 and a west ask both scroll nothing: 0 moves on 2 463 corpus frames.
        world.x = 0;
        let _ = world.step(Press::REST);
        let held = world.objects().unwrap().camera_left;
        assert!(
            held >= ahead,
            "the camera went backwards on the frame he was teleported west"
        );
        let west = Press {
            down: false,
            direction: -1,
            ..Press::REST
        };
        for frame in 1..=40 {
            let _ = world.step(west);
            assert_eq!(
                world.objects().unwrap().camera_left,
                held,
                "frame {frame} of a west leg moved the camera, and 0 of the corpus's 2 463 \
                 west-ask frames did"
            );
        }
    }

    /// No spawner, no loader, no releases: every sketch posed from a recording or a test
    /// behaves exactly as it did before the wiring existed.
    #[test]
    fn a_sketch_that_never_loaded_an_area_steps_bodies_and_keeps_them() {
        let mut world = Sketch::new(air());
        world.bodies.push(Body {
            kind: Some(0x06),
            x: 500,
            y: 176,
            motion: 0xF8,
            ..Body::default()
        });
        for _ in 0..40 {
            let _ = world.step(Press::REST);
        }
        assert_eq!(world.bodies.len(), 1, "nothing to release a body with");
        assert_eq!(world.bodies[0].x, 500 - 20, "and the law still steps it");
    }

    /// The half-plane ground, for any test that has to let him RUN east.
    ///
    /// [`air()`] lets him fall out of the field, and below the field `in_control` goes false,
    /// which is `$000E != 8` in this world and vetoes the very camera under test. Row 3 is where
    /// the feet of a body at Y 0 come to rest, `(0 + 32 - 8) / 8`, and everything under it
    /// carries; the row itself is Air, so the sideways probe is not an infinite wall.
    fn floor(_column: i16, row: i16) -> Support {
        if row >= 3 {
            Support::Solid
        } else {
            Support::Air
        }
    }

    /// [`loaded`], on that floor: the same stream, the same area, and a ground that holds him.
    fn loaded_on_floor(bytes: &'static [u8]) -> Sketch<fn(i16, i16) -> Support> {
        let ground: fn(i16, i16) -> Support = floor;
        let mut world = Sketch::new(ground);
        world.load_area(
            records(bytes),
            Area {
                base: 0x9F51,
                gate: 0,
                flag: 0,
            },
        );
        world
    }

    /// One frame of [`Spawner::scroll`] from a planted camera and a planted band, and the px it
    /// added. The band is planted because the frame a (re)seed leaves is the only frame that is
    /// allowed to read this frame's own screen X.
    fn scroll_one(sp: &mut Spawner, band: u16, asked: i32, refused: bool, in_control: bool) -> u16 {
        const CAM: u16 = 1_000;
        sp.camera_left = CAM;
        sp.band = Some(band);
        sp.latch = 0;
        sp.scroll(CAM + band, asked, refused, in_control);
        sp.camera_left - CAM
    }

    /// The law's own boundary table, at the numbers SMB-211 measured: `$50` switches it on,
    /// `$70` switches the relaxation off, bit 7 of `ask - 1` and not of `ask` is what "west"
    /// means, and the sum has one direction.
    #[test]
    fn the_camera_steps_by_the_ask_and_the_band_and_never_backwards() {
        let mut sp = Spawner::new(
            records(ONE_WALKER),
            Area {
                base: 0x9F51,
                gate: 0,
                flag: 0,
            },
        );
        sp.run_mode = Spawner::MODE_PLAY;
        assert_eq!(
            scroll_one(&mut sp, 79, 2, false, true),
            0,
            "79 is under `$AFA5`: nothing"
        );
        assert_eq!(
            scroll_one(&mut sp, 80, 2, false, true),
            1,
            "80 pays `ask - 1`"
        );
        assert_eq!(
            scroll_one(&mut sp, 80, 1, false, true),
            1,
            "and ask 1 pays 1, not 0"
        );
        assert_eq!(
            scroll_one(&mut sp, 111, 2, false, true),
            1,
            "111 is still the relaxed band"
        );
        assert_eq!(
            scroll_one(&mut sp, 112, 2, false, true),
            2,
            "112 pays the whole ask"
        );
        assert_eq!(
            scroll_one(&mut sp, 112, 1, false, true),
            1,
            "and 112 at ask 1 pays 1"
        );
        assert_eq!(
            scroll_one(&mut sp, 200, 0, false, true),
            0,
            "nothing asked is `$AFB2 BMI`"
        );
        assert_eq!(
            scroll_one(&mut sp, 200, -1, false, true),
            0,
            "$FF is a west step: nothing"
        );
        assert_eq!(
            scroll_one(&mut sp, 200, -127, false, true),
            0,
            "$81 is the last west byte"
        );
        assert_eq!(
            scroll_one(&mut sp, 200, -128, false, true),
            128,
            "DEY makes $80 into $7F, positive, so it is not west and the follow band pays it"
        );
        // The arm is read the way `$AFA9` reads it. The frame that is refused still scrolls,
        // because `$AF93` runs before `$B624`; the frame after it does not.
        sp.camera_left = 1_000;
        sp.band = Some(100);
        sp.latch = 0;
        sp.scroll(1_100, 2, true, true);
        assert_eq!(
            (sp.camera_left, sp.latch),
            (1_001, Spawner::LATCH_ARM),
            "the push arms the latch on its own frame, and the camera feels it next frame"
        );
        sp.scroll(1_100, 2, false, true);
        assert_eq!(
            sp.camera_left, 1_001,
            "the frame behind refused him: `$0785 != 0`"
        );

        // The rest of that one arm, one frame at a time: the `$8113` sweep takes exactly one a
        // frame, and every frame that reads at least `LATCH_VETO` holds the camera. One push is
        // a veto of a whole countdown, not the single frame the bool used to cover.
        assert_eq!(
            Spawner::LATCH_ARM,
            16,
            "`$DF66` writes `$10` (docs/smb-facts.md:63)"
        );
        let mut left = Spawner::LATCH_ARM - 1;
        while left >= Spawner::LATCH_VETO {
            sp.scroll(1_100, 2, false, true);
            left -= 1;
            assert_eq!(sp.latch, left, "one a frame, and never more");
            assert_eq!(
                sp.camera_left, 1_001,
                "the running countdown holds the camera"
            );
        }
        // The countdown's last unit is the corpus's 42 frames: `$0785` was set at the frame
        // behind's end and is clear at this end, and the camera steps 1 px (SMB-214 section 4).
        assert_eq!(sp.latch, Spawner::LATCH_VETO - 1, "one unit left to spend");
        sp.scroll(1_100, 2, false, true);
        assert_eq!(
            (sp.camera_left, sp.latch),
            (1_002, 0),
            "so the veto expires one frame before the byte does, which is the 42"
        );
        sp.scroll(1_100, 2, false, true);
        assert_eq!(
            (sp.camera_left, sp.latch),
            (1_003, 0),
            "expired: the ask pays again"
        );

        // A wall that keeps pushing re-arms the byte mid-countdown -- the corpus's 16 -> 16 on
        // 1 306 steps -- and the vetoed length runs again from the frame that re-armed it.
        sp.camera_left = 1_000;
        sp.band = Some(100);
        sp.scroll(1_100, 2, true, true);
        assert_eq!(
            (sp.camera_left, sp.latch),
            (1_001, Spawner::LATCH_ARM),
            "the push frame itself still scrolls: `$AF93` runs before `$B624`"
        );
        sp.scroll(1_100, 2, false, true);
        assert_eq!(sp.latch, Spawner::LATCH_ARM - 1, "swept once, still armed");
        sp.scroll(1_100, 2, true, true);
        assert_eq!(
            (sp.camera_left, sp.latch),
            (1_001, Spawner::LATCH_ARM),
            "the sustained push re-arms at `$10` and the camera holds"
        );
        sp.scroll(1_100, 2, false, true);
        assert_eq!(
            (sp.camera_left, sp.latch),
            (1_001, Spawner::LATCH_ARM - 1),
            "and the countdown runs from the re-arm, not from the first push"
        );
        assert_eq!(scroll_one(&mut sp, 100, 2, false, false), 0, "`$000E != 8`");
        sp.run_mode = Spawner::MODE_PLAY - 1;
        assert_eq!(scroll_one(&mut sp, 200, 2, false, true), 0, "`$0772 != 3`");
        sp.run_mode = Spawner::MODE_PLAY;

        // The band is one frame stale, so the follow branch pays once and then finds itself
        // inside its own band: this is the pixel Mario gains on the camera while he runs.
        sp.camera_left = 1_000;
        sp.band = None;
        sp.latch = 0;
        sp.scroll(1_112, 2, false, true);
        assert_eq!(
            (sp.camera_left, sp.band),
            (1_002, Some(110)),
            "the first pass reads its own X, pays the whole ask, and re-reads the band"
        );
        sp.scroll(1_112, 2, false, true);
        assert_eq!(
            (sp.camera_left, sp.band),
            (1_003, Some(109)),
            "110 is between the thresholds, so `ask - 1`: he gains a pixel on the camera"
        );
        for _ in 0..60 {
            sp.scroll(1_050, -2, false, true);
        }
        assert_eq!(
            sp.camera_left, 1_003,
            "a west ask moved it on 0 of the corpus's 2 463 frames, and on 0 of these 60"
        );
    }
}

#[cfg(test)]
#[path = "small_platform_native.rs"]
mod small_platform_native;
