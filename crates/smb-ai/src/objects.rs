//! The object channel's hand-over: the one place a machine's RAM becomes a sketch that has
//! animals in it.
//!
//! `replay --bodies` makes this call on every leg that asks for it. `cadence` could not, because
//! the code lived in the example and its first argument was an `&NesMachine`. That was never a
//! mechanism -- the only thing the seed ever did with the machine was `bus().peek(addr)`, once
//! per byte, all of them reads -- so this module takes exactly that: a `peek` closure. A caller
//! that owns a machine hands over `|a| machine.bus().peek(a)` and nothing else changes, which is
//! also what keeps the two callers' seeds from drifting apart later.
//!
//! What deliberately stays with the caller is the *scoring*. `replay`'s `ObjectWatch` keeps
//! eight `Trace` predicates and prints a table; a driver that is only trying to get east wants
//! the hand-over and not the argument. Seeding is here, judging is there.
//!
//! The order inside [`seed`] is the cartridge's own frame order -- stream, then the area bytes
//! that point at it, then the loader's position inside it, then the row of bodies the stream has
//! already produced -- and it is reproduced rather than tidied, because a body pushed before the
//! spawner exists is a different program.

use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

use smb_model::{
    ir::{Slot, Snapshot},
    loader::Loader,
    motion::{Car, MotionBytes},
};

use crate::sketch::{Area, Body, BodyRuler, Prg, Sketch, SlotPhase, Spawner};

/// The object-record cursor, in the byte the placer owns.
///
/// `$C144`/`$C175`/`$C250` read it (`LDY $0739`) and five sites in the same routine (`$C19F`,
/// `$C1A2`, `$C25B`, `$C25E`, `$C261`) are its only writers besides the `LDA #$00 / STA
/// $0739` at `$C0BF`: it is reset when an area is entered and advanced forward by the placer,
/// never backward and never by anything else. So its value says how far into the level's
/// record stream the game has walked, and a rollout that travels east consumes records it can
/// never get back.
pub const OBJECT_CURSOR: u16 = 0x0739;
/// `$073A`, the loader's running page counter, beside the cursor above. SMB-187: it is a
/// counter (+1 per record whose byte 1 has bit 7, set outright by a `$0F` row at `$C19C`) and
/// not a second latch.
pub const OBJECT_PAGE: u16 = 0x073A;
/// `$073B`, the one-shot page latch, which `Loader::at` takes as a bool.
pub const OBJECT_LATCH: u16 = 0x073B;
/// `$0772`, the mode byte. `>= 3` is play, and it is a gate twice over: on the object pass at
/// `$AEF9` and on both arms of the window test (docs/smb-facts.md:304). Both readings want the
/// byte the row BEHIND left, because the paint job writes it after the pass reads it (SMB-197).
pub const RUN_MODE: u16 = 0x0772;
/// `$00E9`, the low half of `($E9)`, this area's record-stream base. An area's byte pair and
/// not a recording's: read it every frame, because a restart repoints it (SMB-197).
pub const STREAM_BASE_LO: u16 = 0x00E9;
/// `$00EA`, the high half of the same pointer.
pub const STREAM_BASE_HI: u16 = 0x00EA;
/// `$06CC`, the placement gate: a record whose byte 1 has bit 6 set is consumed with no birth
/// while this reads zero (docs/smb-facts.md:375).
pub const PLACEMENT_GATE: u16 = 0x06CC;
/// `$076A`, which rewrites a born id `$06` into `$02` inside the pass.
pub const ID_REWRITE: u16 = 0x076A;
/// The first address a `Prg` can be asked about: the window the mapper has switched, and the
/// only bytes a record stream can live in.
pub const PRG_LO: u16 = 0x8000;
/// The last address of that window, inclusive, so the copy is `PRG_HI - PRG_LO + 1` bytes.
pub const PRG_HI: u16 = 0xFFFF;
/// The byte a read outside the copied window answers. `$FF` is the stream's own end marker, so
/// a walk that ran off the end of the copy stops instead of inventing a record; every such
/// read is counted, because "the copy ran out" is a fact about the instrument.
pub const PRG_MISS: u8 = 0xFF;
/// Pixels per page of the Y ruler: the same carry the player's own Y uses, and the same fold a
/// seeded body gets.
pub const BODY_Y_PAGE_PX: i32 = 256;

/// Everything [`seed`] derived, so a caller can print what it handed over without re-reading a
/// byte and a scorer can keep its own history from the same numbers.
///
/// These are the seed's facts, not a measurement: `prev_cartridge` and `prev_sketch` are the two
/// slot rows the first scored frame is graded against, and `pass_counter` is the `$0009` phase
/// the next object pass will test.
// `Clone` because a caller may want the hand-over's facts after the sketch has moved
// on; no `Debug` because a `Prg` is a closure and cannot be shown.
#[derive(Clone)]
pub struct Seeded {
    /// The record stream, over the bus copy. Kept because a reseed re-attaches the same reader:
    /// the copy is the seed frame's bank, and SMB-197 is about `($E9)` being repointed *inside*
    /// a run, where the bank has not changed.
    pub prg: Prg,
    /// Reads the `Prg` was asked for outside the copied window. A copy cannot answer those and
    /// answers [`PRG_MISS`] -- the stream's own end marker -- so the count is the only way to see
    /// that a walk left the copy behind rather than met the end of the level's records.
    pub outside: Arc<AtomicU64>,
    /// Bytes in the copy: `PRG_HI - PRG_LO + 1`.
    pub copied: usize,
    // --- what the seed frame handed over.
    /// `($E9)` as the seed frame named it.
    pub base: u16,
    /// `$06CC`, the placement gate (375).
    pub gate: u8,
    /// `$076A`, the id-`$06` rewrite flag.
    pub flag: u8,
    /// `$0739` at the seed.
    pub seed_cursor: u8,
    /// `$073A` at the seed.
    pub seed_page: u8,
    /// `$073B` at the seed, as the bool `Loader::at` takes.
    pub seed_latch: bool,
    /// `$071A:$071C` at the seed, which became `Spawner::camera_left`.
    pub seed_camera: u16,
    /// `$00B5`: how far below the level's ruler the seeded bodies sit. The one argument
    /// `lift_floors` made a parameter rather than a guess (SMB-180), and the same fold every
    /// seeded body and seeded car gets here.
    pub body_y_page: u8,
    /// `$0009` on the seed row.
    pub seed_counter: u8,
    /// `Sketch::frame_counter` after the seed: that row `+1`, because it names the frame being
    /// computed.
    pub sketch_counter: u8,
    /// What the object pass gets handed: `frame_counter - 1`, which is the seed row's own byte.
    /// Printed so the `$0009 & 3` phase of a `$28` ramp is visible instead of assumed (334).
    pub pass_counter: u8,
    /// `Spawner::run_mode` as seeded.
    pub run_mode: u8,
    /// The sentence that says why that value and not the other, abstention included.
    pub run_mode_note: String,
    /// The bodies pushed, one description each, lowest slot first.
    pub seed_bodies: Vec<String>,
    /// `$000F+n` as the seed row left them.
    pub prev_cartridge: [Option<u8>; Spawner::SLOTS],
    /// `Spawner::slots` as the sketch stood after the seed.
    pub prev_sketch: [Option<u8>; Spawner::SLOTS],
}

/// Build the `Body` one live slot describes, and the line that describes it.
///
/// RIG-C-01 lifted this out of [`seed`] whole -- the arithmetic below is moved, not rewritten
/// -- because a rollout that adopts a slot in the middle of a frame has to build the body the
/// SAME way or the two callers are two laws, which is the defect class this session keeps
/// paying for.  `seed` is now a loop over this function; a per-frame arm is the same loop with
/// a different reason for asking.
///
/// `frame_counter` is `$0009` of the row the slot was read from, because `Car::seed` owns the
/// one sampling offset (docs/smb-facts.md:334, SMB-205) and needs to know which frame it is
/// stepping into.  The seed passes the seed row's byte; a per-frame arm passes that frame's.
pub fn body_from_slot(
    slot: &Slot,
    body_y_page: u8,
    body_ruler: BodyRuler,
    frame_counter: u8,
) -> (Body, String) {
    // Two rulers, one slot byte, and the difference is the measurement.
    //
    // `Fold` is the published arithmetic and must stay bit-identical: the fold the seeded
    // lift floors already apply, for the reason on the "Two Y rulers" row -- a slot's Y is
    // 16-bit and a body's Y is on the player's ruler, and the two differ by exactly this
    // page. Miss it and every body sits 256 px under the slot it was seeded to stand on.
    // Two things are wrong with it and both are named on [`BodyRuler`]: the page subtracted
    // is the PLAYER's `$00B5` as of the last hand-over, not the body's `$00B6+n` and not the
    // current byte, and the `i16` cast saturates, which is what printed `32767` for 6-3's
    // live `$25` car in SMB-464 and again in SMB-471's 85-row specimen.
    //
    // `Own` is SMB-470's ruler B: the low byte here, the page already in `y_page` below, and
    // no cast that can saturate. `own - fold` is `256 * (body_y_page - body page)`, so the
    // two arms are equal on every frame where the two pages agree, which is most of them.
    let y = match body_ruler {
        BodyRuler::Fold => {
            i16::try_from(i32::from(slot.y) - i32::from(body_y_page) * BODY_Y_PAGE_PX)
                .unwrap_or(i16::MAX)
        }
        // `slot.y & 0xFF` is one byte by construction, so the conversion cannot fail;
        // it is written checked rather than as an `as` cast so the mask is stated.
        BodyRuler::Own => i16::from(u8::try_from(slot.y & 0xFF).unwrap_or(u8::MAX)),
    };
    let mut body = Body {
        wake_timer: slot.wake_timer,
        contact_latched: slot.contact_latched,
        kind: Some(slot.kind),
        box_row: Some(slot.box_row),
        x: slot.x,
        y,
        // `$001E+n`, the body's own float byte, which is what `$CA77` branches on.
        float: slot.state,
        dx: 0,
        slot: slot.index as u8,
        motion: slot.motion,
        remainder: slot.x_remainder,
        facing: slot.facing,
        y_page: (slot.y >> 8) as u8,
        // The body's own vertical state, carried in whole rather than restarted at rest: a
        // slot read mid-fall arrives with the velocity in `$00A0+n` and the two 256ths in
        // `$0417+n`/`$0434+n` that the cartridge's integrator was holding, so a law that runs
        // on them continues a fall instead of beginning one. Carried on EVERY arm -- with
        // `--body-y-law` off nothing reads them, and the seed stays what it always was.
        velocity_hi: slot.velocity_hi,
        velocity_lo: slot.velocity_lo,
        y_remainder: slot.y_remainder,
        ruler: body_ruler,
        ..Body::default()
    };
    let car = if matches!(slot.kind, 0x24..=0x2A) {
        // `Car::seed` owns the single sampling offset (docs/smb-facts.md:334, SMB-205)
        // and this file adds no `+1` anywhere, so the bytes go in exactly as the row
        // printed them.
        let mut car = Car::seed(
            MotionBytes {
                kind: slot.kind,
                x: slot.x,
                y: slot.y,
                motion: slot.motion,
                velocity_hi: slot.velocity_hi,
                velocity_lo: slot.velocity_lo,
                y_remainder: slot.y_remainder,
                x_remainder: slot.x_remainder,
            },
            frame_counter,
        );
        if let Some(car) = &mut car {
            // Fold the car with its anchor exactly as `lift_floors` does, for the same
            // reason: `Body::step_by_law` restates `y` from `car.step()` on the very
            // first frame, so a car left on the level's ruler puts the 256 straight back
            // the moment the rollout steps.
            //
            // "Puts the 256 straight back" is exactly why this line is `Fold`-only. On the
            // `Own` arm the body's Y is supposed to be the level's row, so a folded car
            // would re-stamp the folded page every frame and the flag would change nothing
            // for a lift -- which is a population this job cares about, since 6-3's `$25`
            // car is where the `32767` rows are. `lift_floors` still folds in BOTH arms: a
            // `Floor` is stood on by the shadow's Mario, whose `Sketch::y` really is the
            // seed-relative ruler (facts row 384), so a lift floor is a player-side number
            // and not a body-side one.
            if body_ruler == BodyRuler::Fold {
                car.y_page = car.y_page.wrapping_sub(body_y_page);
            }
        }
        car
    } else {
        None
    };
    body.car = car;
    let note = format!(
        "#{} id ${:02X} x {} y {} (slot y {}, ruler {} px down) float {:#04x} motion \
         ${:02X} x-rem {:#04x} facing {:#04x} car {}{}",
        slot.index,
        slot.kind,
        slot.x,
        body.y,
        slot.y,
        // The figure the reader has always been given: how much was taken off the slot's
        // Y to land this body on the player's ruler. Under `Own` nothing was taken off, so
        // the honest number is 0 -- and leaving the old expression there would print
        // "ruler 256 px down" beside a line whose marker says no fold was applied.
        match body_ruler {
            BodyRuler::Fold => i32::from(body_y_page) * BODY_Y_PAGE_PX,
            BodyRuler::Own => 0,
        },
        slot.state,
        slot.motion,
        slot.x_remainder,
        slot.facing,
        if body.car.is_some() {
            "seeded"
        } else if matches!(slot.kind, 0x24..=0x2A) {
            "unread law ($24)"
        } else {
            "none (not a lift)"
        },
        // Appended, never edited: the published line has to come out byte-identical on the
        // default arm, and a ruler that changed the number has to say so in the log it
        // changed rather than leaving a reader to infer it from the flag.
        match body_ruler {
            BodyRuler::Fold => "",
            BodyRuler::Own => " [ruler own: no fold; y is the slot's low byte, page in y_page]",
        },
    );
    (body, note)
}

/// What one frame's object row says to do about one slot.  Four answers, so the fourth is a
/// counted fact and not a silence: a slot the machine has emptied while the model still walks
/// a body in it is a disagreement, and deleting that body would delete a verdict the model
/// authored, which is the thing RIG-C-01 is trying to let the model author.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArmAction {
    /// Empty slot, no body: nothing to do, nothing to say.
    Ignore,
    /// The machine has a live slot the model has no body for.  Adopt it, with [`body_from_slot`].
    Arm,
    /// Both sides have it.  **Touch nothing** -- re-stamping x or y here would be the hand-over
    /// re-seed this job exists to avoid, and it is what wipes a verdict.
    Keep,
    /// The machine's `$000F+n` is zero while the model holds a body in that slot.  Counted, not
    /// acted on: the model's own window test stays the only thing that releases a body.
    MachineEmptyWhileHeld,
}

/// The rule, as a function of two bools, so it can be read and tested apart from a machine.
pub const fn arm_action(active: bool, held: bool) -> ArmAction {
    match (active, held) {
        (true, false) => ArmAction::Arm,
        (true, true) => ArmAction::Keep,
        (false, true) => ArmAction::MachineEmptyWhileHeld,
        (false, false) => ArmAction::Ignore,
    }
}

/// One frame's worth of adopting, and the counters that make the claim checkable.
#[derive(Clone, Debug, Default)]
pub struct Arming {
    /// Slots adopted this frame.
    pub armed: u64,
    /// Live slots already held, left exactly as they were.
    pub kept: u64,
    /// Rows where the machine says empty and the model holds a body.  Not acted on.
    pub empty_while_held: u64,
    /// Adopted into a spawner slot that already held a DIFFERENT id -- the corpus invariant
    /// `Spawner::arm` asserts says zero, so a nonzero here is news about the row or the model.
    pub id_disagree: u64,
    /// A live slot the frame could not adopt because the sketch has no spawner to own it.  A
    /// body with no slot byte behind it would be armed twice by the next pass, so it is refused
    /// and counted here instead.
    pub no_spawner: u64,
    /// One line per adoption, in the seed's own body wording, so a reader can see which id and
    /// which bytes arrived mid-run rather than being told a count.
    pub armed_notes: Vec<String>,
}

/// Adopt every slot the row has that the model does not, and touch nothing else.
///
/// This is [`seed`]'s slot loop with the stream, the loader, the latch and the camera left out
/// on purpose: those four are what a hand-over resets, and SMB-592's complaint is precisely that
/// a hand-over also wipes the bodies.  So this reads the five IR slots and nothing else -- no
/// `load_area`, no cursor, no page, no latch, no Mario -- and a slot it adopts is handed to the
/// model's own law from that frame on.
///
/// The spawner's slot byte is written together with the body, exactly as [`seed`] writes the
/// pair, because [`Spawner::busy`] is what tells the walk a slot is taken: a body pushed without
/// its slot byte would be armed a second time by the next pass that reached the slot.
pub fn arm_slots_from_row<G: crate::sketch::Ground>(
    now: &Snapshot,
    body_y_page: u8,
    body_ruler: BodyRuler,
    sk: &mut Sketch<G>,
) -> Arming {
    let mut out = Arming::default();
    for slot in now.world.slots.iter() {
        let held = sk.bodies.iter().any(|body| body.slot == slot.index as u8);
        match arm_action(slot.active, held) {
            ArmAction::Ignore => continue,
            // Touch nothing.  Not the position, not the velocity, not the id: the model's own law
            // has owned this body since the frame it was adopted, and that is the whole reason a
            // verdict can outlive the frame it was decided on.
            ArmAction::Keep => {
                out.kept += 1;
                continue;
            }
            ArmAction::MachineEmptyWhileHeld => {
                out.empty_while_held += 1;
                continue;
            }
            ArmAction::Arm => {}
        }
        let (body, note) = body_from_slot(slot, body_y_page, body_ruler, now.world.frame_counter);
        if sk.objects_mut().is_none() {
            // No spawner means no slot row to write, and a body in the world with no slot behind
            // it is a body the pass does not know about.  Refuse it, count it, say it in the log.
            out.no_spawner += 1;
            continue;
        }
        if let Some(spawner) = sk.objects_mut()
            && slot.index < Spawner::SLOTS
        {
            if let Some(before) = spawner.slots[slot.index]
                && before != slot.kind
            {
                out.id_disagree += 1;
            }
            spawner.slots[slot.index] = Some(slot.kind);
        }
        sk.bodies.push(body);
        out.armed += 1;
        out.armed_notes.push(note);
    }
    out
}

/// Hand the sketch the objects the level has already placed.
///
/// Four things, in the order the cartridge's own frame does them: the stream, the area bytes
/// that point at it, the loader's position inside it, and the row of bodies that stream has
/// already produced. The last is the one a rollout can never re-derive: a slot loads when
/// the camera reaches it (SMB-175), so the seed frame's five slots are the whole of the
/// object evidence a rollout that joins mid-level will ever have.
///
/// `peek` reads the machine's bus -- one byte at a time, and only ever a read. The `Prg` closes
/// over a copy of `$8000..=$FFFF` taken through it, and NOT over the ROM file. The record stream
/// lives in whichever bank the mapper has switched right now -- `($E9)` is `$9F51` in 1-1 and
/// `$9E59` in 3-3, both inside one bank the caller would have to work out -- and `Loader::pass`
/// is a reader rather than a slice for exactly that reason: the module that walks the records
/// does not know the mapper's business, and a wrong bank reads records out of another room. The
/// bus is what the machine actually has paged, so the bus is the honest source.
///
/// `run_mode_behind` is `$0772` as the frame BEFORE the seed left it, or `None` when the caller
/// has no such frame; the reason it cannot be defaulted to a read of the seed frame is on the
/// `run_mode_note` this function writes.
///
/// `body_ruler` decides which Y the seeded bodies carry, and it is the only thing in this
/// function that is not a byte-for-byte copy of something the machine holds:
/// [`BodyRuler::Fold`] is the published fold below and every caller that has never heard of the
/// argument passes it, [`BodyRuler::Own`] hands each body its own low byte and leaves
/// [`Body::y_page`] holding the page the slot already had. `cadence --body-ruler` is the only
/// caller that can ask for `Own`; `replay` passes `Fold` explicitly so the two drivers cannot
/// drift without a line in a diff.
pub fn seed<G: crate::sketch::Ground>(
    peek: &dyn Fn(u16) -> u8,
    seen: &Snapshot,
    body_y_page: u8,
    body_ruler: BodyRuler,
    run_mode_behind: Option<u8>,
    sk: &mut Sketch<G>,
) -> Seeded {
    let window: Vec<u8> = (PRG_LO..=PRG_HI).map(peek).collect();
    let copied = window.len();
    let outside = Arc::new(AtomicU64::new(0));
    let counted = Arc::clone(&outside);
    let prg: Prg = Arc::new(move |addr: u16| {
        usize::from(addr)
            .checked_sub(usize::from(PRG_LO))
            .and_then(|offset| window.get(offset))
            .copied()
            .unwrap_or_else(|| {
                counted.fetch_add(1, Ordering::Relaxed);
                PRG_MISS
            })
    });
    let base = u16::from(peek(STREAM_BASE_HI)) << 8 | u16::from(peek(STREAM_BASE_LO));
    let gate = peek(PLACEMENT_GATE);
    let flag = peek(ID_REWRITE);
    // The call the mission exists to make. `Sketch::load_area` had been called from
    // `sketch.rs`'s own tests and nowhere else, and its doc says a rollout "is the thing
    // that has nothing until the level hands it something".
    sk.load_area(Arc::clone(&prg), Area { base, gate, flag });
    if sk.hopper_motion {
        sk.protection = Some(seen.world.protection);
    }
    // `$0772`, with the one row of history that has to come along with it. The pass that
    // computes frame `t` reads the byte frame `t-1`'s paint job stored (SMB-197), so play
    // mode for the frame after the seed is only established when the seed row AND the row
    // behind it both read 3. Otherwise this instrument abstains and lets the sketch's own
    // ramp (`0` -> `3`, one a frame) decide when its pass starts. Abstaining is the
    // conservative direction: a birth the model refuses shows up as a missing birth, while a
    // birth it invents reads as a fact about the level.
    let mode = peek(RUN_MODE);
    let behind = run_mode_behind;
    let play = Spawner::MODE_PLAY;
    let (run_mode, run_mode_note) = if mode == play && behind == Some(play) {
        (
            play,
            format!(
                "$0772 read {play} on the seed row and {play} on the row behind, so the \
                 pass that computes the next frame is gated to run: run_mode seeded {play}."
            ),
        )
    } else {
        let behind_text = behind.map_or_else(
            || {
                "the row behind it is unreadable (a run with no --lead has no prefix frame \
                 that could read it)"
                    .to_string()
            },
            |byte| format!("the row behind it reads {byte}"),
        );
        (
            0,
            format!(
                "ABSTAINED: $0772 reads {mode} on the seed row, {behind_text}, and the pass \
                 reads the byte the row BEHIND left, so play is not established for the \
                 frame after the seed. run_mode seeded 0 and the sketch's own ramp \
                 (0 -> 3, one per frame) decides when its pass and its window test start.",
            ),
        )
    };
    let (seed_cursor, seed_page, seed_latch) = (
        peek(OBJECT_CURSOR),
        peek(OBJECT_PAGE),
        peek(OBJECT_LATCH) != 0,
    );
    let seed_camera = seen.world.camera;
    if let Some(spawner) = sk.objects_mut() {
        // Cursor, page, latch, in that order: the same call
        // `crates/smb-model/examples/loader.rs:382` makes on a recorded frame.
        spawner.loader = Loader::at(seed_cursor, seed_page, seed_latch);
        // The camera is the simulator's own variable and nothing to predict
        // (docs/smb-facts.md:231), so it is seeded where the machine has it and the loader
        // follows from there.
        spawner.camera_left = seed_camera;
        spawner.run_mode = run_mode;
        spawner.layout_ruler = body_ruler;
        spawner.layout_fold_page = body_y_page;
        // Five slots, because that is all the IR reads; `Spawner::slots` is six wide and
        // slot 5 is left cold rather than guessed at (374).
        for slot in seen.world.slots.iter().filter(|slot| slot.active) {
            spawner.slots[slot.index] = Some(slot.kind);
        }
    }
    let mut seed_bodies: Vec<String> = Vec::new();
    sk.slot_phases = std::array::from_fn(|slot| {
        let slot = slot as u16;
        SlotPhase {
            active: peek(0xf + slot),
            float: peek(0x1e + slot),
            box_row: Some(peek(0x49a + slot)),
            motion: peek(0x58 + slot),
            facing: peek(0x46 + slot),
            contact_latched: peek(0x491 + slot) & 1 != 0,
            x_remainder: peek(0x401 + slot),
            velocity_hi: peek(0xa0 + slot),
            velocity_lo: peek(0x434 + slot),
            y_remainder: peek(0x417 + slot),
        }
    });
    for slot in seen.world.slots.iter().filter(|slot| slot.active) {
        // RIG-C-01: the per-slot law is [`body_from_slot`] now, because a rollout that adopts a
        // slot mid-frame must build the same body from the same bytes.  The seed keeps the loop,
        // the order it walks in, and the wording of the line it prints.
        let (body, note) = body_from_slot(slot, body_y_page, body_ruler, seen.world.frame_counter);
        seed_bodies.push(note);
        sk.bodies.push(body);
    }
    let prev_cartridge: [Option<u8>; Spawner::SLOTS] = std::array::from_fn(|slot| {
        seen.world
            .slots
            .get(slot)
            .filter(|s| s.active)
            .map(|s| s.kind)
    });
    let prev_sketch: [Option<u8>; Spawner::SLOTS] =
        sk.objects().map_or([None; Spawner::SLOTS], |s| s.slots);
    // `rollout` sets `frame_counter` a few lines above; the fallback is arithmetic and keeps
    // this type from depending on that order.
    let sketch_counter = sk
        .frame_counter
        .unwrap_or_else(|| seen.world.frame_counter.wrapping_add(1));
    Seeded {
        prg,
        outside,
        copied,
        base,
        gate,
        flag,
        seed_cursor,
        seed_page,
        seed_latch,
        seed_camera,
        body_y_page,
        seed_counter: seen.world.frame_counter,
        sketch_counter,
        pass_counter: sketch_counter.wrapping_sub(1),
        run_mode,
        run_mode_note,
        seed_bodies,
        prev_cartridge,
        prev_sketch,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The four cells of [`arm_action`], spelled out because the job's whole claim is in cell
    /// three: an arrival is adopted, a body already held is NOT rewritten, and a slot the machine
    /// emptied is counted rather than deleted.  A law this small is worth a table because the
    /// alternative is reading it out of a rollout's footer.
    #[test]
    fn the_arm_rule_adopts_arrivals_and_never_touches_a_held_body() {
        assert_eq!(arm_action(false, false), ArmAction::Ignore);
        assert_eq!(arm_action(true, false), ArmAction::Arm);
        assert_eq!(arm_action(true, true), ArmAction::Keep);
        assert_eq!(
            arm_action(false, true),
            ArmAction::MachineEmptyWhileHeld,
            "a machine-empty slot with a model body is a counted disagreement: releasing it here              would delete a verdict the model authored"
        );
    }

    /// A slot built by hand, so the fold can be asked without a machine.  `$00B5` 1 and a slot Y
    /// of 400 is the ordinary shape of a lift car on a level that scrolls past Y 255.
    fn slot(index: usize, kind: u8, y: u16) -> Slot {
        Slot {
            // TRANCHE-01 ruling 2: `wake_timer` ($0796+n) and `contact_latched` ($0491&1) are pure RAM
            // projections and this car is built by hand rather than read off a machine, so both
            // take the type's neutral 0 / false.
            wake_timer: 0,
            contact_latched: false,
            index,
            kind,
            active: true,
            state: 0x02,
            x: 640,
            x_remainder: 0x40,
            y,
            velocity_hi: 0xF0,
            velocity_lo: 0x80,
            y_remainder: 0x20,
            motion: 0xF8,
            facing: 0x01,
            rider: 0xFF,
            box_row: 3,
        }
    }

    /// The two rulers, on the same slot byte: the published fold takes the player's page off,
    /// `Own` takes nothing off and says so in its own line.  This is the seed's arithmetic, moved
    /// rather than rewritten, and it is now the law for BOTH callers -- so if someone changes it
    /// here, both the hand-over and the per-frame adoption move together, which is the point of
    /// extracting it.
    #[test]
    fn one_slot_byte_two_rulers_and_no_second_law() {
        let (fold, line) = body_from_slot(&slot(2, 0x06, 400), 1, BodyRuler::Fold, 7);
        assert_eq!(
            fold.y,
            400 - 256,
            "the fold is exactly one page of the player's ruler"
        );
        assert_eq!(fold.y_page, 1, "the slot's own page rides along untouched");
        assert_eq!(fold.x, 640);
        assert_eq!(
            fold.slot, 2,
            "a body keyed on its slot is what lets an arm be idempotent"
        );
        assert_eq!(
            fold.float, 0x02,
            "`$001E+n` is carried, not restarted at rest"
        );
        assert_eq!(
            fold.motion, 0xF8,
            "`$0058+n`, which is the walker's step and not a remembered dx"
        );
        assert_eq!(
            fold.velocity_hi, 0xF0,
            "a slot read mid-fall arrives with the fall in it"
        );
        assert!(fold.car.is_none(), "a `$06` walker has no car to seed");
        assert!(line.contains("ruler 256 px down"), "{line}");

        let (own, line) = body_from_slot(&slot(2, 0x06, 400), 1, BodyRuler::Own, 7);
        assert_eq!(
            own.y,
            400 - 256,
            "the low byte of 400 is 144, which is 400 - 256"
        );
        assert!(line.contains("ruler 0 px down"), "{line}");
    }

    /// A `$29` drop lift is the body the machine moves ONLY while ridden (SMB-584/SMB-587), so a
    /// per-frame adoption that failed to seed its `Car` would hand the model a car frozen by
    /// construction.  The fold is applied to the car too, and `Own` deliberately does not fold it.
    #[test]
    fn an_adopted_lift_car_is_seeded_the_way_a_born_one_is() {
        let (fold, line) = body_from_slot(&slot(0, 0x29, 400), 1, BodyRuler::Fold, 7);
        let car = fold.car.as_ref().expect("a $29 gets a Car::seed");
        assert_eq!(
            car.y_page,
            1 - 1,
            "the car folds with its anchor, as lift_floors folds"
        );
        assert!(line.contains("car seeded"), "{line}");
        let (own, _) = body_from_slot(&slot(0, 0x29, 400), 1, BodyRuler::Own, 7);
        assert_eq!(
            own.car.as_ref().expect("Own seeds the car too").y_page,
            1,
            "Own must NOT fold, or the flag would change nothing for a lift"
        );
    }
}
