//! `$C144`-`$C26B` and `$C71B`, the object loader: the camera in, the births out.
//!
//! The cartridge keeps one cursor into a per-area table of two-byte records, and the
//! camera's right edge decides which records it is allowed to consume. SMB-187 proved that
//! law backwards — for every object that appeared, some record explains it, 1 160 of 1 160 —
//! and SMB-189 ran it forwards over 258 915 frames of 920 dumps at 99.96 %. This module is
//! that forward law in the language a bot runs, so a rollout knows what objects the level
//! is about to hand it *before* it plays the frames that bring them on.
//!
//! Why that matters more than it looks: the camera is the simulator's own variable, not
//! something a rollout observes. A planner that chooses Mario's path chooses the camera's
//! path, and the loader turns the camera's path into a list of bodies with their frame and
//! their X. The births stop being an accident of the emulator and become part of the model.
//!
//! ```text
//! $c144  LDA $0739           the cursor, an offset into ($E9)
//! $c156  CPX #$05            slot 5 takes a record only if its id is $2E
//! $c17C  the page latch       a one-shot, cleared at $C264 by every consuming attempt
//! $c1A8  a $0F row jumps back to $C0CC, which re-enters $C144 for the SAME slot
//! $c1D9  Y = (byte0 and $0F) << 4    then $C26C adds 8 for an id below $15
//! $c1E8  AND #$40 / $c1EC LDA $06CC  a record with bit 6 set waits while $06CC is zero
//! $c214  the window: right <= X <= ((right + $30) and $FFF0)
//! ```
//!
//! Four things a reader is meant to get wrong, so they are here rather than in a comment
//! in the body. **The latch is cleared per consuming attempt, not per pass**: a free slot
//! later in the same frame re-arms it, and a page byte that re-arms mid-frame is the whole
//! difference between 99.96 % and 81.56 % (SMB-189's variant `v-passlatch`). **The pass runs
//! every frame**, not on a `$10` crossing of the camera (99.96 % against 99.72 %). **Six
//! slots are walked, not five** — slot 5 is real and reserves itself for id `$2E`. And **a
//! `$0F` page row is not an outcome**: `$C1A8` jumps to `$C0CC`, `$C132` falls into `$C144`
//! again with X unchanged, so the row's slot goes on to read the next record and `reasons`
//! holds only whatever ended that. It is why [`Outcome::page_rows`] is a counter.
//!
//! Three obligations sit with the caller, because all three are decided above the loader.
//!
//! `$C047` sends a busy slot to the handler and an **empty** slot to `$C053`, which reads
//! `$071F`, masks `$07`, and jumps to `$C06A` — an `rts` — when the mask is `$07`. `$071F` is
//! SMB-188's paint-chunk counter: `$92B0` sets it to `$08` and paints eight chunks down to
//! zero, so a frame that follows the start of a paint job loads nothing at all. The paint job
//! runs later in the frame than the object pass, so the byte the pass reads is the one the
//! previous frame's job left: SMB-192 measures the gate keyed on the current frame's byte
//! losing 236 of 258 915 frames and keyed on the previous frame's winning 17.
//!
//! A third is the frame's own bookkeeping, and SMB-197 found the two ways a caller gets it
//! wrong. `run` is `$0772 >= 3`, but the byte is written **later in the frame than the pass
//! reads it**, so the value that decides frame `t` is the one frame `t-1` left on the row:
//! keyed on the current row the level-start ramp runs the pass one frame early and costs 21
//! of 258 915 frames. And `base` is constant per *area*, not per recording — a death that
//! restarts a level, or a pipe into a new room, repoints `($E9)`, so a caller that reads it
//! once at frame 0 scores the wrong stream for the rest of the run and loses 56 frames to
//! records it never had. Neither is a fault in this law: with both inputs taken per frame the
//! pass is exact on all 258 915 frames of the basis and every body it names is born (SMB-197).
//!
//! The reseeding this module does *not* do: a load wipe re-initialises `$0739`-`$073B`, and
//! a rollout must reseed when it performs one. SMB-198 measured how little else needs it.
//! Over 258 915 frames the pass is exact with **56** reseeds — one per `$90CC` wipe — and
//! 12 518 frames wrong with none at all, all of them ahead, in the 48 dumps that contain a
//! wipe. The (`$075F`, `$0725`) pair SMB-189's harness keyed on is not the area: `$0725` is
//! the paint head's column-in-page (facts row 190) and it steps 880 times with the cursor
//! nowhere near it, so that key asked for 936 reseeds to buy the same exactness.

/// The three bytes the loader owns: `$0739`, `$073A`, `$073B`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Loader {
    /// `$0739`: a byte offset into the record stream at `($E9)`.
    pub cursor: u8,
    /// `$073A`: a **running page counter**, +1 for every record whose byte 1 has bit 7 set
    /// and set outright by a `$0F` row at `$C19C`. Not a latch, not a one-shot (SMB-187).
    pub page: u8,
    /// `$073B`: the page latch. Set when a page advance or a `$0F` row is taken, cleared by
    /// any attempt that consumes the cursor, and re-armable in the same frame by a later
    /// free slot.
    pub latch: bool,
}

/// What one slot did during a pass. Diagnostics only: the cursor and [`Placement`] are the
/// output, and a rollout that cannot explain a missing body should read this rather than
/// guess.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Reason {
    /// The slot held an object: `$000F+n` was nonzero, so `$C047` sent it to the handler.
    Busy,
    /// The pass did not run this frame.
    #[default]
    NotRun,
    /// `$FF` in the stream: the area's records are exhausted.
    End,
    /// Slot 5 and the record's id is not `$2E`: `$C163` returns without advancing.
    Slot5,
    /// The record lies west of the camera and was consumed without a birth.
    Dropped,
    /// An `$0E` row: three bytes, a terrain command, consumed.
    Row,
    /// The record's X is past the window's east end, so the loader waits.
    Waits,
    /// Bit 6 set and `$06CC` zero: `$C1E8`-`$C1EF` consume the record and place nothing.
    Gated,
    /// Ids `$37`-`$3E` call `$C71B`: consume a group record and fill up to three free slots.
    SecondPlacer,
    /// A body.
    Placed,
    /// An object's initializer erased it; the record remains for the next slot.
    InitDeclined,
}

/// A body the loader put in a slot this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    /// 0 to 4. Slot 5 only ever holds id `$2E`, and this module never places anything else
    /// there.
    pub slot: usize,
    /// The id as it will be stored in `$0016+n`, after `$C1E6`'s id-`$06` rewrite.
    pub id: u8,
    /// Absolute X: the record's position for an ordinary birth; the camera's right edge
    /// plus 24 px per preceding member for a group.
    pub x: u16,
    /// Y before `$C26C` adds 8 for ids below `$15`: `(byte0 & $0F) << 4` for an ordinary
    /// record, `$B0` or `$70` selected by the group id for a group member.
    pub y: u8,
    /// The slot whose loader call created a group, or `None` for an ordinary record.
    /// Group members in later slots reach their handlers on this same frame.
    pub group_from_slot: Option<usize>,
}

/// The births of one pass, in slot order.
#[derive(Clone, Copy, Debug, Default)]
pub struct Outcome {
    /// One entry per slot walked, so a residue can be read without re-running the pass. A
    /// `$0F` row is deliberately not one of these: see [`Outcome::page_rows`].
    pub reasons: [Reason; 6],
    /// How many `$0F` rows the pass took. `$C1A8` sends a page row back into the loader with
    /// X still naming the same slot, so the row reads the record after itself in the same
    /// pass and leaves no trace in [`Outcome::reasons`]. This is the only sign it happened.
    pub page_rows: usize,
    placed: [Option<Placement>; 6],
    count: usize,
}

impl Outcome {
    /// The bodies, in slot order.
    pub fn placed(&self) -> impl Iterator<Item = Placement> + '_ {
        self.placed.iter().flatten().copied()
    }

    /// How many bodies this pass produced.
    pub fn len(&self) -> usize {
        self.count
    }

    /// Whether the pass produced nothing, which for a whole screen is a claim worth
    /// checking rather than assuming.
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }
}

/// One frame's worth of what the loader is allowed to look at.
///
/// Every field is a byte the cartridge read at the **start of the object pass**, which for
/// the enable row means the previous frame's bytes: the loop walks the slots and the loader
/// is reached from `$C047`, before anything in the frame has run. A rollout owns all of this
/// except `$0772` and `$06CC`, which are level bookkeeping it should carry or read.
#[derive(Clone, Copy, Debug)]
pub struct FrameInput {
    /// `($E9)`: the record stream's base for this area — 1-1 `$9F01`, 2-1 `$9F51`,
    /// 3-3 `$9E59`, 7-4 `$9E0A` (all 32 in SMB-209) — a cartridge address. Constant per area
    /// and NOT per recording: read it every frame, because a restart or a room change
    /// repoints `($E9)` mid-run (SMB-197).
    pub base: u16,
    /// `$071B:$071D`, the camera's right edge, which `$B038` stores as left + 255. The low
    /// byte is `$071D`; SMB-182's prose had the pair the wrong way round.
    pub right: u16,
    /// `$000F+n` for the six-byte row, `true` where a slot **holds** an object. Bit 7 set
    /// counts as busy: `$C04A ASL A / BCS $C05F` sends such a slot to neither the handler
    /// nor the loader.
    pub busy: [bool; 6],
    /// Whether the pass runs at all: the game's is `$0772 >= 3` (`$AEF9 cmp #$03`), which
    /// over the corpus is 3 on 251 944 frames, 1 on 6 181, 2 on 1 589 and 0 on 121.
    /// Supply the value from the **previous** frame's row: `$0772` is written after the pass
    /// has run, so the row that first reads 3 is a row whose pass the game refused (SMB-197).
    pub run: bool,
    /// `$06CC`, the placement gate. Level data with one modifier, `inc $06CC` at `$9047`.
    pub gate: u8,
    /// `$076A`, which rewrites a born id `$06` into `$02`. Its producer is unread; pass
    /// what the frame says.
    pub flag: u8,
}

impl Loader {
    /// Where a recorded frame found the three bytes.
    pub fn at(cursor: u8, page: u8, latch: bool) -> Self {
        Loader {
            cursor,
            page,
            latch,
        }
    }

    /// The cold start: a fresh area zeroes all three.
    pub fn fresh() -> Self {
        Loader {
            cursor: 0,
            page: 0,
            latch: false,
        }
    }

    /// One frame of `$C144`-`$C26B`, six slots in the order `$AF01`-`$AF0E` walks them.
    ///
    /// `prg` reads a byte of the cartridge at a CPU address in `$8000-$FFFF`. The caller
    /// decides which bank that means, which keeps this module out of the mapper's business
    /// and keeps a wrong bank a visible score failure instead of a silent one.
    pub fn pass<F: Fn(u16) -> u8>(&mut self, input: &FrameInput, prg: F) -> Outcome {
        self.pass_with_init(input, prg, |_| true)
    }

    pub fn pass_with_init<F: Fn(u16) -> u8, I: FnMut(&Placement) -> bool>(
        &mut self,
        input: &FrameInput,
        prg: F,
        mut initialize: I,
    ) -> Outcome {
        let mut out = Outcome::default();
        let mut busy = input.busy;
        for slot in 0..busy.len() {
            if !input.run {
                out.reasons[slot] = Reason::NotRun;
                continue;
            }
            if busy[slot] {
                out.reasons[slot] = Reason::Busy;
                continue;
            }
            // The record loop. Only a $0F row repeats, and only without a latch set.
            out.reasons[slot] = loop {
                let here = input.base.wrapping_add(u16::from(self.cursor));
                let b0 = prg(here);
                let b1 = prg(here.wrapping_add(1));
                if b0 == 0xFF {
                    break Reason::End;
                }
                let kind = b0 & 0x0F;
                let id = b1 & 0x3F;
                if slot >= 5 && kind != 0x0E && id != 0x2E {
                    break Reason::Slot5;
                }
                if b1 & 0x80 != 0 && !self.latch {
                    self.page = self.page.wrapping_add(1);
                    self.latch = true;
                }
                if kind == 0x0F && !self.latch {
                    self.page = id;
                    self.cursor = self.cursor.wrapping_add(2);
                    self.latch = true;
                    out.page_rows += 1;
                    // $C1A8 jumps to $C0CC, which falls through to $C144 with X unchanged:
                    // the same slot reads the record after the row, in the same pass.
                    continue;
                }
                let x = u16::from(self.page) << 8 | u16::from(b0 & 0xF0);
                let ahead = input.right.wrapping_add(0x30);
                let upper = (ahead & 0xFF00) | (ahead & 0x00F0);
                if x < input.right {
                    self.cursor = self.cursor.wrapping_add(if kind == 0x0E { 3 } else { 2 });
                    self.latch = false;
                    break Reason::Dropped;
                }
                if x > upper {
                    break Reason::Waits;
                }
                let y = (b0 & 0x0F) << 4;
                if y == 0xE0 {
                    self.cursor = self.cursor.wrapping_add(3);
                    self.latch = false;
                    break Reason::Row;
                }
                if b1 & 0x40 != 0 && input.gate == 0 {
                    self.cursor = self.cursor.wrapping_add(2);
                    self.latch = false;
                    break Reason::Gated;
                }
                if (0x37..0x3F).contains(&id) {
                    let group = id - 0x37;
                    let member_id = if group >= 4 {
                        0x00
                    } else if input.flag == 0 {
                        0x06
                    } else {
                        0x02
                    };
                    let y = if group & 2 == 0 { 0xB0 } else { 0x70 };
                    let mut remaining = 2 + (group & 1);
                    let mut x = input.right;
                    // $C750 scans from slot 0 every time; slot 5 never takes a member.
                    for (member, held) in busy[..5].iter_mut().enumerate() {
                        if *held {
                            continue;
                        }
                        *held = true;
                        out.placed[member] = Some(Placement {
                            slot: member,
                            id: member_id,
                            x,
                            y,
                            group_from_slot: Some(slot),
                        });
                        out.count += 1;
                        x = x.wrapping_add(24);
                        remaining -= 1;
                        if remaining == 0 {
                            break;
                        }
                    }
                    // $C784 jumps to $C25E even when the group ran out of free slots.
                    self.cursor = self.cursor.wrapping_add(2);
                    self.latch = false;
                    break Reason::SecondPlacer;
                }
                let id = if id == 0x06 && input.flag != 0 {
                    0x02
                } else {
                    id
                };
                let placement = Placement {
                    slot,
                    id,
                    x,
                    y,
                    group_from_slot: None,
                };
                if !initialize(&placement) {
                    break Reason::InitDeclined;
                }
                busy[slot] = true;
                self.cursor = self.cursor.wrapping_add(2);
                self.latch = false;
                out.placed[slot] = Some(Placement {
                    slot,
                    id,
                    x,
                    y,
                    group_from_slot: None,
                });
                out.count += 1;
                break Reason::Placed;
            };
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stream out of a slice, wrapped at `$FFFF` the way the 6502's zero-page pointer does.
    fn stream(bytes: &[u8], base: u16) -> impl Fn(u16) -> u8 + '_ {
        move |addr: u16| {
            let off = addr.wrapping_sub(base) as usize;
            bytes.get(off).copied().unwrap_or(0xFF)
        }
    }

    fn input(base: u16, right: u16, busy: [bool; 6]) -> FrameInput {
        FrameInput {
            base,
            right,
            busy,
            run: true,
            gate: 0,
            flag: 0,
        }
    }

    const FREE: [bool; 6] = [false; 6];

    /// `$C214`'s window on one record, the shape SMB-187 measured on 1 160 of 1 160
    /// placements: `right <= X <= (right + $30) & $FFF0`, and the record waits above it.
    #[test]
    fn a_record_is_born_only_inside_the_window() {
        // Record: X page 1, screen $10; id $06; no page bit, no bit 6.
        let bytes = [0x11, 0x06, 0xFF];
        let mut ldr = Loader::at(0, 1, false);
        // Camera right edge 0x0100: X 0x0110 is 16 px east of it, inside the 48 px window.
        let out = ldr.pass(&input(0x9F51, 0x0100, FREE), stream(&bytes, 0x9F51));
        assert_eq!(out.reasons[0], Reason::Placed);
        assert_eq!(
            out.placed().next(),
            Some(Placement {
                slot: 0,
                id: 0x06,
                x: 0x0110,
                y: 0x10,
                group_from_slot: None,
            })
        );
        assert_eq!(ldr.cursor, 2, "a two-byte record");
        // 0x0130 puts X 0x0110 behind the camera: consumed, no birth.
        let mut ldr = Loader::at(0, 1, false);
        let out = ldr.pass(&input(0x9F51, 0x0130, FREE), stream(&bytes, 0x9F51));
        assert_eq!(out.reasons[0], Reason::Dropped);
        assert_eq!(out.len(), 0);
        assert_eq!(ldr.cursor, 2, "behind the edge means consumed anyway");
        // 0x00C0 puts X 0x0110 past (0x00C0 + $30) & $FFF0 = 0x00F0: it waits, cursor still.
        let mut ldr = Loader::at(0, 1, false);
        let out = ldr.pass(&input(0x9F51, 0x00C0, FREE), stream(&bytes, 0x9F51));
        assert_eq!(out.reasons[0], Reason::Waits);
        assert_eq!(ldr.cursor, 0, "a waiting record is re-read next frame");
    }

    /// SMB-189's most expensive rule: `$073B` is cleared by every attempt that consumes the
    /// cursor, so the **next free slot in the same frame** can advance the page again. Clear
    /// it once per pass and the harness that scores 99.96 % scores 81.56 %.
    ///
    /// The window has to straddle a page boundary for the two readings to differ, which is
    /// what makes this worth a fixture: `$C214`'s bound is `(right + $30) and $FFF0`, so a
    /// camera edge at X 464 admits a record at 496 and a record at 512 in the same frame.
    #[test]
    fn the_latch_clears_per_consuming_attempt_not_per_pass() {
        // Two records, byte 1 bit 7 set on both, so each one wants a page advance.
        let bytes = [0xF0, 0x86, 0x00, 0x86, 0xFF];
        let mut ldr = Loader::at(0, 0, false);
        let out = ldr.pass(&input(0x9F51, 0x01D0, FREE), stream(&bytes, 0x9F51));
        let born: Vec<Placement> = out.placed().collect();
        assert_eq!(born.len(), 2, "slot 0 and slot 1 both load in one pass");
        assert_eq!((born[0].slot, born[0].x), (0, 0x01F0));
        assert_eq!(
            (born[1].slot, born[1].x),
            (1, 0x0200),
            "page 2, from the second record: the first slot's placement cleared the latch"
        );
        assert_eq!((ldr.cursor, ldr.page, ldr.latch), (4, 2, false));

        // Read the latch as a per-pass one and the same two bytes lose an enemy. A slot that
        // still holds the latch is exactly what every later slot in the frame would have,
        // and it hands record 2 to the page-below-the-camera branch: consumed, no birth.
        let mut ldr = Loader::at(2, 1, true);
        let out = ldr.pass(&input(0x9F51, 0x01D0, FREE), stream(&bytes, 0x9F51));
        assert_eq!(out.reasons[0], Reason::Dropped);
        assert_eq!(out.len(), 0, "one enemy short, and the cursor moved anyway");
        assert_eq!(
            (ldr.cursor, ldr.page),
            (4, 1),
            "no page advance was allowed"
        );
    }

    /// A `$0F` row sets the page outright rather than advancing it, advances the cursor by 2,
    /// latches the frame, and then **re-reads the next record in the same slot**. So the row
    /// is not a reason, and the record after it is born on the page the row named.
    #[test]
    fn a_page_row_sets_the_page_outright_and_rereads_in_the_same_slot() {
        // A $0F row naming page $23, then a record with bit 7 set and X's low byte $00.
        let bytes = [0x0F, 0x23, 0x00, 0x86, 0xFF];
        let mut ldr = Loader::at(0, 9, false);
        let out = ldr.pass(&input(0x9F51, 0x2300, FREE), stream(&bytes, 0x9F51));
        assert_eq!(
            ldr.page, 0x23,
            "$C19C stores byte1 and $3F outright, not plus one"
        );
        assert_eq!(out.page_rows, 1);
        assert_eq!(
            out.reasons[0],
            Reason::Placed,
            "the row's own slot went on and placed the next record"
        );
        assert_eq!(
            out.placed().next().map(|p| p.x),
            Some(0x2300),
            "on the page the row set, because the latch held and bit 7 could not advance it"
        );
        assert_eq!(
            (ldr.cursor, ldr.latch),
            (4, false),
            "and the placement consumed it"
        );

        // The same three bytes with the camera far west: the row is still taken and still
        // invisible, and the record after it merely waits.
        let mut ldr = Loader::at(0, 9, false);
        let out = ldr.pass(&input(0x9F51, 0x0000, FREE), stream(&bytes, 0x9F51));
        assert_eq!(out.page_rows, 1);
        assert_eq!(
            out.reasons,
            [
                Reason::Waits,
                Reason::Waits,
                Reason::Waits,
                Reason::Waits,
                Reason::Waits,
                Reason::Slot5
            ],
            "no slot reports the row; every later free slot re-reads the waiting record, and
             slot 5 refuses the id before it even looks at the window"
        );
        assert_eq!((ldr.cursor, ldr.page, ldr.latch), (2, 0x23, true));
        assert!(out.is_empty());
    }

    /// Slot 5 is real and reserved: `$C156`-`$C163` let indices 0-4 through and take only
    /// id `$2E` there, returning **without** moving the cursor.
    #[test]
    fn slot_five_takes_only_the_forty_sixth_id_and_waits() {
        let bytes = [0x10, 0x06, 0xFF];
        let mut ldr = Loader::at(0, 1, false);
        let busy = [true, true, true, true, true, false];
        let out = ldr.pass(&input(0x9F51, 0x0100, busy), stream(&bytes, 0x9F51));
        assert_eq!(out.reasons[5], Reason::Slot5);
        assert_eq!(ldr.cursor, 0, "$C163 rts leaves the record for later");
        // The same slot takes it when the id is $2E.
        let bytes = [0x10, 0x2E, 0xFF];
        let mut ldr = Loader::at(0, 1, false);
        let out = ldr.pass(&input(0x9F51, 0x0100, busy), stream(&bytes, 0x9F51));
        assert_eq!(out.reasons[5], Reason::Placed);
        assert_eq!(out.placed().next().map(|p| p.id), Some(0x2E));
    }

    /// `$C1E8`-`$C1EF`: a record with bit 6 set is consumed and placed nothing while `$06CC`
    /// is zero. Consumed is the point — a tool that left it in place would load it late.
    #[test]
    fn a_bit_6_record_is_eaten_while_the_gate_is_zero() {
        let bytes = [0x10, 0x46, 0xFF];
        let mut ldr = Loader::at(0, 1, false);
        let out = ldr.pass(&input(0x9F51, 0x0100, FREE), stream(&bytes, 0x9F51));
        assert_eq!(out.reasons[0], Reason::Gated);
        assert_eq!(ldr.cursor, 2);
        assert_eq!(out.len(), 0);
        let mut ldr = Loader::at(0, 1, false);
        let mut frame = input(0x9F51, 0x0100, FREE);
        frame.gate = 1;
        let out = ldr.pass(&frame, stream(&bytes, 0x9F51));
        assert_eq!(
            out.reasons[0],
            Reason::Placed,
            "with $06CC nonzero it is born"
        );
    }

    /// Terrain commands, the stream terminator and a two-member group take distinct paths.
    #[test]
    fn rows_the_end_and_the_second_placer_do_what_the_rom_does() {
        // An $0E row is three bytes and a terrain command.
        let bytes = [0x1E, 0x06, 0x00, 0xFF];
        let mut ldr = Loader::at(0, 1, false);
        let out = ldr.pass(&input(0x9F51, 0x0100, FREE), stream(&bytes, 0x9F51));
        assert_eq!(out.reasons[0], Reason::Row);
        assert_eq!(ldr.cursor, 3, "the only three-byte record");
        // $FF is the end of the stream.
        let bytes = [0xFF];
        let mut ldr = Loader::at(0, 1, false);
        let out = ldr.pass(&input(0x9F51, 0x0100, FREE), stream(&bytes, 0x9F51));
        assert_eq!(out.reasons[0], Reason::End);
        assert_eq!(ldr.cursor, 0);
        // $37 makes two Goombas from the camera edge, then consumes the record.
        let bytes = [0x10, 0x37, 0xFF];
        let mut ldr = Loader::at(0, 1, false);
        let out = ldr.pass(&input(0x9F51, 0x0100, FREE), stream(&bytes, 0x9F51));
        assert_eq!(out.reasons[0], Reason::SecondPlacer);
        assert_eq!(ldr.cursor, 2);
        assert_eq!(out.len(), 2);
        assert_eq!(
            out.placed()
                .map(|p| (p.slot, p.id, p.x, p.y))
                .collect::<Vec<_>>(),
            [(0, 6, 256, 176), (1, 6, 280, 176)]
        );
    }

    #[test]
    fn a_group_can_fill_an_earlier_slot_and_leave_the_stream_readable() {
        // Slot 0 consumes a gated record; slot 1's group can then fill that empty slot.
        let bytes = [0x10, 0x46, 0x10, 0x38, 0x10, 0x06, 0xFF];
        let mut ldr = Loader::at(0, 1, false);
        let out = ldr.pass(&input(0x9F51, 0x0100, FREE), stream(&bytes, 0x9F51));
        assert_eq!(out.reasons[0], Reason::Gated);
        assert_eq!(out.reasons[1], Reason::SecondPlacer);
        assert_eq!(
            out.placed()
                .map(|p| (p.slot, p.x, p.group_from_slot))
                .collect::<Vec<_>>(),
            [
                (0, 256, Some(1)),
                (1, 280, Some(1)),
                (2, 304, Some(1)),
                (3, 272, None)
            ]
        );
        assert_eq!((ldr.cursor, ldr.latch), (6, false));
    }

    /// `$C1E6`: with `$076A` nonzero an id `$06` is stored as `$02`. SMB-187 found it in
    /// every placement of a pipe world; `$076A`'s producer is still unnamed.
    #[test]
    fn the_flag_rewrites_a_goomba_and_nothing_else() {
        let bytes = [0x10, 0x06, 0x10, 0x16, 0xFF];
        let mut frame = input(0x9F51, 0x0100, [false, true, true, true, true, true]);
        frame.flag = 1;
        let mut ldr = Loader::at(0, 1, false);
        let out = ldr.pass(&frame, stream(&bytes, 0x9F51));
        assert_eq!(out.placed().next().map(|p| p.id), Some(0x02));
        frame.flag = 0;
        let mut ldr = Loader::at(0, 1, false);
        let out = ldr.pass(&frame, stream(&bytes, 0x9F51));
        assert_eq!(out.placed().next().map(|p| p.id), Some(0x06));
    }

    /// The `$0772 >= 3` gate: a pass that does not run touches nothing, and every slot says
    /// so. Dropping this gate cost SMB-189 0.57 % of 258 915 frames.
    #[test]
    fn a_pass_that_does_not_run_leaves_the_stream_alone() {
        let bytes = [0x10, 0x06, 0xFF];
        let mut frame = input(0x9F51, 0x0100, FREE);
        frame.run = false;
        let mut ldr = Loader::at(4, 1, false);
        let out = ldr.pass(&frame, stream(&bytes, 0x9F51));
        assert_eq!(out.reasons, [Reason::NotRun; 6]);
        assert_eq!((ldr.cursor, ldr.page, ldr.latch), (4, 1, false));
    }
}
