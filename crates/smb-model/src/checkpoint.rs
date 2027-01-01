//! The maze levels as the cartridge actually runs them: eleven checkpoints, not a labyrinth.
//!
//! Worlds 4, 7 and 8 look like mazes because the level can put him back four pages, and the
//! thing that decides when is a checker at `$C0CC` with an eleven-entry table. This module is
//! that table and its branch law, stated as data a rollout can read. It has **no caller
//! yet**, deliberately, in the SMB-291 pattern: the law is small enough to review as a table
//! and wrong-in-a-way-we-have-not-seen enough to want it swappable without moving a planner.
//! Read [`crate::loader`] for the loader head this keys on, and the facts page section "The
//! page rewind" for the measurements behind every number here.
//!
//! ## The law, in the six instructions that carry it
//!
//! ```text
//! $c0cc  LDA $0745 : BEQ out          ; the level has to arm a check before it can fire
//! $c0d1  LDA $0726 : BNE out          ; and it fires only as the head starts a page
//!        ...match $075F against $C06B,Y and $0725 against $C076,Y, eleven entries...
//! $c0eb  LDA $00CE : CMP $C081,Y : BNE fail   ; the height the entry asks for
//! $c0f2  LDA $001D : CMP #$00  : BNE fail     ; and he has to be STANDING, not merely there
//! $c0f8  LDA $075F : CMP #$06  : BNE cleared  ; world 7 counts, everyone else decides now
//! $c0ff  INC $06D9                  ; world 7, pass path: passes++
//! $c102  INC $06DA                  ; world 7, BOTH paths: visits++
//! $c105  LDA $06DA : CMP #$03 : BNE disarm    ; three visits decide the round
//! $c10c  LDA $06D9 : CMP #$03 : BEQ cleared   ; three passes clear it
//! $c113  BNE rewind                 ; ...and this is reached from a PASS as well as a miss
//! $c115 fail:
//!        LDA $075F : CMP #$06 : BEQ $c102     ; a miss in world 7 is a visit, then the same test
//!        ...fall through                          ; anywhere else: rewind at once
//! ```
//!
//! Two things a reader gets wrong from the table alone. A **pass is not a getaway**: in world
//! 7 the third visit judges the round as a set, so passing the last check of a room and being
//! rewound by it are the same event (SMB-294 watched that happen four times in 7-4). And the
//! trigger is the *loader head* crossing a page, not him: the head runs ahead of the camera,
//! so the firing moment has to be translated into his position by a lead, measured at the six
//! rewind frames we own as **240-253 px** ([`HEAD_LEAD_MIN`] to [`HEAD_LEAD_MAX`]).
//!
//! ## Where the numbers come from
//!
//! The four ROM tables and the eleven arm records are re-printed below as raw bytes so a
//! reader can re-derive the rows without trusting this file;
//! [`rows_match_the_rom_bytes`] is the test that keeps the two honest. The arms are SMB-293's
//! census: eleven `$0D` records with `byte2 & $7F == $4B`, which dispatch to the bare-RTS null
//! handler at `$9645` and so do nothing except `INC $0745` at `$95DA` -- Nintendo spent a null
//! opcode on arming a check. They are in 4-4 (two), 7-4 (six) and 8-4 (three) and nowhere else
//! in the game, which is what makes a check belong to a *level* rather than to a world.

use crate::profile::FLOAT_GROUNDED;

/// Pixels in one of the level's 256 px pages. The head page byte counts these.
pub const PAGE_PIXELS: u16 = 256;

/// What the rewind takes out of his page byte, and out of `$0725`, `$071A`, `$071B` and
/// `$072A`. `$C08C` writes neither `$0086` nor `$00CE`, which is why the logs show a 1 024 px
/// jump in the page byte with his screen position, Y and the camera unchanged.
pub const REWIND_PAGES: u16 = 4;

/// The same distance in pixels: `4 x 256`.
pub const REWIND_PIXELS: u16 = REWIND_PAGES * PAGE_PIXELS;

/// The bytes `$C08C` zeroes on a rewind -- the object spawn cursors. An emptied object list
/// on the frame after a rewind is this and nothing more.
pub const REWIND_CLEARED_CURSORS: [u16; 4] = [0x072B, 0x0739, 0x073A, 0x073B];

/// The bytes `$C08C` subtracts [`REWIND_PAGES`] from: the loader head's own page plus the
/// three other frontier cursors that walk the layout stream with it.
pub const REWIND_SHIFTED_CURSORS: [u16; 4] = [0x071A, 0x071B, 0x0725, 0x072A];

/// Visits a world-7 round takes before it is judged (`CMP #$03` at `$C108`).
pub const ROUND_VISITS: u8 = 3;

/// Passes a world-7 round needs to clear (`CMP #$03` at `$C10F`).
pub const ROUND_PASSES: u8 = 3;

/// The tightest loader-head lead our six trigger frames allow, in pixels.
pub const HEAD_LEAD_MIN: u16 = 240;

/// The loosest, and the middle of the six: 4-4's trigger gives 253, 7-4's five give
/// 249, 246, 245, 241, 240.
pub const HEAD_LEAD_MAX: u16 = 253;

/// The number to plan against when a rollout has nothing better: the median of the six.
pub const HEAD_LEAD_TYPICAL: u16 = 246;

/// `feet Y = $00CE + 32`. The table's Y column is his position byte; the surface he is
/// standing on is 32 px below it, and Y grows downward, so `$40` (feet 96) is the high ledge
/// and `$b0` (feet 208) is near the floor.
pub const POSITION_BYTE_TO_FEET: u16 = 32;

/// What one check asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Checkpoint {
    /// Index into the eleven-entry tables, the value the checker leaves in `Y`. It is what
    /// selects the resume offset, so a rewind's target is named by this and nothing else.
    pub entry: u8,
    /// The level the arm record for this check lives in, as the status bar labels it.
    pub level: &'static str,
    /// The world byte this entry matches against `$075F`, zero-based as the byte is.
    pub world: u8,
    /// The loader-head page (`$0725`) the check fires on.
    pub head_page: u8,
    /// The `$00CE` value that passes. `feet_y` is the same fact in pixels.
    pub pass_ce: u8,
    /// What `$072C` becomes on this entry's rewind: the offset the layout stream resumes at.
    pub resume: u8,
    /// The X of the `$0D $4B` record that arms this check, in level pixels.
    pub arm_x: u16,
}

impl Checkpoint {
    /// The feet height that passes, in level pixels.
    pub fn feet_y(&self) -> u16 {
        u16::from(self.pass_ce) + POSITION_BYTE_TO_FEET
    }

    /// The level pixel at which the head starts this check's page.
    pub fn check_x(&self) -> u16 {
        PAGE_PIXELS * u16::from(self.head_page)
    }

    /// The X band in which this check fires if the head runs `lead` px ahead of him. A band is
    /// as wide as the lead is uncertain: twelve pixels at the measured six, against the 203 px
    /// SMB-293 had to allow.
    pub fn band_at_lead(&self, lead: u16, uncertainty: u16) -> (u16, u16) {
        let centre = self.check_x().saturating_sub(lead);
        (
            centre.saturating_sub(uncertainty),
            centre
                .saturating_sub(uncertainty)
                .saturating_add(2 * uncertainty),
        )
    }

    /// The band the six trigger frames put him in: `check_x - HEAD_LEAD_MAX` through
    /// `check_x - HEAD_LEAD_MIN`.
    pub fn observed_band(&self) -> (u16, u16) {
        (
            self.check_x().saturating_sub(HEAD_LEAD_MAX),
            self.check_x().saturating_sub(HEAD_LEAD_MIN),
        )
    }

    /// Whether a body at this `$00CE` and this `$001D` passes. Standing is not decoration:
    /// `$C0F2` asks for `$001D == 0`, so arriving at the right height in the air is a miss.
    pub fn verdict(&self, position_y: u8, float_state: u8) -> Verdict {
        if position_y == self.pass_ce && float_state == FLOAT_GROUNDED {
            Verdict::Pass
        } else {
            Verdict::Miss
        }
    }
}

/// Whether he met one check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// `$00CE` matches and he is standing.
    Pass,
    /// Everything else, including the right height while airborne.
    Miss,
}

impl Verdict {
    fn counts_as_pass(self) -> bool {
        self == Self::Pass
    }
}

/// How a world judges a verdict, which is the one place `$075F` changes the law.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Law {
    /// Worlds 4 and 8: a miss rewinds on the spot, a pass clears the counters and disarms.
    SingleCheck,
    /// World 7: three visits decide the room as a set, and a miss is a visit too.
    RoundOfThree,
}

/// The world byte whose entries count visits (`$C0F8` and `$C115` both compare for `$06`).
pub const WORLD_SEVEN: u8 = 0x06;

/// The law for a world byte as `$075F` holds it, zero-based.
pub const fn law_for_world(world: u8) -> Law {
    if world == WORLD_SEVEN {
        Law::RoundOfThree
    } else {
        Law::SingleCheck
    }
}

/// What the checker decided at the end of the frame. In every case `$C12A` then zeroes
/// `$0745`, so the level has to arm the next check; nothing here keeps state across a verdict
/// except the counters, and both are cleared on every resolved path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// World 7 with fewer than [`ROUND_VISITS`] visits: disarm and carry on. The round is
    /// still winnable, and this is the state a leg that has already missed one check is in.
    Pending,
    /// Enough checks passed: the room is cleared and the counters go to zero.
    RoundCleared,
    /// `$C08C` runs: four pages off his X and the head, the cursors above cleared, and
    /// `$072C` set to the entry's [`Checkpoint::resume`].
    Rewind,
}

/// The two counters a world-7 round runs on. Both are bytes in RAM (`$06D9` passes, `$06DA`
/// visits) and both are readable per frame, which makes `(room, visits, passes)` the progress
/// state a bot should key on in a maze -- furthest X cannot tell a round from a stall.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Round {
    /// `$06DA`, incremented on every check that matched world and page, pass or miss.
    pub visits: u8,
    /// `$06D9`, incremented only on a pass.
    pub passes: u8,
}

impl Round {
    /// Run one verdict through the branch at `$C0FF`-`$C115` and return the counters the
    /// checker is left holding beside the verdict.
    pub fn record(self, law: Law, verdict: Verdict) -> (Round, Outcome) {
        let fresh = Round::default();
        match law {
            // $C0F8 -> $C122 on a pass; $C115 -> $C11C on a miss. Both then disarm.
            Law::SingleCheck => (
                fresh,
                if verdict.counts_as_pass() {
                    Outcome::RoundCleared
                } else {
                    Outcome::Rewind
                },
            ),
            Law::RoundOfThree => {
                let next = Round {
                    visits: self.visits + 1,
                    passes: self.passes + u8::from(verdict.counts_as_pass()),
                };
                if next.visits < ROUND_VISITS {
                    (next, Outcome::Pending)
                } else if next.passes >= ROUND_PASSES {
                    (fresh, Outcome::RoundCleared)
                } else {
                    (fresh, Outcome::Rewind)
                }
            }
        }
    }
}

/// One hex digit of a table below.
const fn hex_nibble(byte: u8) -> u8 {
    match byte {
        b'0'..=b'9' => byte - b'0',
        b'a'..=b'f' => byte - b'a' + 10,
        b'A'..=b'F' => byte - b'A' + 10,
        _ => panic!("not a hex digit"),
    }
}

/// The `nth` byte of a space-separated hex table, at compile time, so the printed ROM bytes
/// below are the only place any of these numbers is written down.
const fn hex_at(text: &str, nth: usize) -> u8 {
    let bytes = text.as_bytes();
    let mut i = 0;
    let mut seen = 0;
    while i < bytes.len() {
        if bytes[i] == b' ' {
            i += 1;
            continue;
        }
        if seen == nth {
            return hex_nibble(bytes[i]) << 4 | hex_nibble(bytes[i + 1]);
        }
        seen += 1;
        i += 2;
    }
    panic!("index past the end of the hex table")
}

/// `$C06B`, the world byte each entry matches against `$075F`.
const WORLD_BYTES_HEX: &str = "03 03 06 06 06 06 06 06 07 07 07";
/// `$C076`, the loader-head page each entry matches against `$0725`.
const HEAD_PAGES_HEX: &str = "05 09 04 05 06 08 09 0a 06 0b 10";
/// `$C081`, the `$00CE` each entry passes on.
const PASS_CE_HEX: &str = "40 b0 b0 80 40 40 80 40 f0 f0 f0";
/// The first eleven bytes of `$9BF8`, which `$C0C5` loads into `$072C` on a rewind.
const RESUME_OFFSETS_HEX: &str = "12 36 0e 0e 0e 32 32 32 0a 26 40";
/// The eleven arm records' X, from SMB-293's walk of all thirty-two layout streams. Not a ROM
/// table: the position of a `$0D $4B` record inside each level's own terrain program.
const ARM_XS: [u16; 11] = [
    1216, 2240, 880, 1136, 1456, 2000, 2256, 2512, 832, 2016, 3632,
];
/// Which level each arm record was found in. The world byte alone will not say: 4-1 has no arm
/// and so never fires the checks its world byte is listed under.
const LEVELS: [&str; 11] = [
    "4-4", "4-4", "7-4", "7-4", "7-4", "7-4", "7-4", "7-4", "8-4", "8-4", "8-4",
];

/// One row of the checker's table, read straight out of the byte strings above.
const fn row(entry: usize) -> Checkpoint {
    Checkpoint {
        entry: entry as u8,
        level: LEVELS[entry],
        world: hex_at(WORLD_BYTES_HEX, entry),
        head_page: hex_at(HEAD_PAGES_HEX, entry),
        pass_ce: hex_at(PASS_CE_HEX, entry),
        resume: hex_at(RESUME_OFFSETS_HEX, entry),
        arm_x: ARM_XS[entry],
    }
}

/// The eleven checks, in table order. Entries 0-1 are 4-4's, 2-7 are 7-4's two rooms of three,
/// and 8-10 are 8-4's three asks for a floor below the visible screen.
pub static CHECKPOINTS: [Checkpoint; 11] = [
    row(0),
    row(1),
    row(2),
    row(3),
    row(4),
    row(5),
    row(6),
    row(7),
    row(8),
    row(9),
    row(10),
];

/// The checks belonging to a level, in entry order. Levels with no arm record have none: the
/// table lists three worlds, but only these three levels arm anything, which is the difference
/// between "this world can rewind you" and "this level does".
pub fn checkpoints_for(level: &str) -> &'static [Checkpoint] {
    let range = match level {
        "4-4" => 0..2,
        "7-4" => 2..8,
        "8-4" => 8..11,
        _ => 11..11,
    };
    &CHECKPOINTS[range]
}

/// The checks belonging to a world byte, across every level in it. Useful for scoring a frame
/// whose level the reader is not sure of, which is exactly the mistake SMB-106 and SMB-112 made.
pub fn checkpoints_for_world(world: u8) -> impl Iterator<Item = &'static Checkpoint> {
    CHECKPOINTS.iter().filter(move |c| c.world == world)
}

/// What one path has done about the bands of one level.
///
/// A search needs a summary it can carry per lead in a machine word, and this is that
/// summary: two bitmasks over the level's own checkpoints, indexed by position in the slice
/// handed to [`Bands::fold`] (at most six today, so `u8` is not a guess).
///
/// The rule it enforces is SMB-295's, not the one SMB-292 first wrote down: a band is earned
/// only if **every** frame inside it passes, because the check fires on one unknown frame in
/// there and a body that is on the right floor for four of its five frames has not answered
/// the question. Walking a floor earns the band; a hop taken twenty-five pixels early loses
/// it, which is exactly how 7-4's first round was lost.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bands {
    met: u8,
    missed: u8,
}

impl Bands {
    /// Nothing crossed yet. This is what a root lead and a rollout start from, and it is
    /// also what a level with no checkpoints stays at, which is how "no checkpoints" and
    /// "no progress" stay different words.
    pub const NONE: Bands = Bands { met: 0, missed: 0 };

    /// One more frame of one path. Call it once per frame the search runs, on the state the
    /// game produced.
    pub fn fold(
        self,
        checkpoints: &[Checkpoint],
        absolute_x: u16,
        position_y: u8,
        float_state: u8,
    ) -> Bands {
        let mut out = self;
        for (i, cp) in checkpoints.iter().enumerate() {
            if i >= u8::BITS as usize {
                break;
            }
            let (lo, hi) = cp.observed_band();
            if absolute_x < lo || absolute_x > hi {
                continue;
            }
            let bit = 1u8 << i;
            if cp.verdict(position_y, float_state) == Verdict::Pass {
                // `missed` is sticky, so a pass after a failure does not reclaim the band.
                if out.missed & bit == 0 {
                    out.met |= bit;
                }
            } else {
                // Once lost, the band stays lost for this path: the one frame the checker
                // wanted is gone, whichever frame it was.
                out.missed |= bit;
                out.met &= !bit;
            }
        }
        out
    }

    /// The bands this path earned outright.
    pub fn met(self) -> u8 {
        self.met
    }

    /// The bands this path walked through and failed. Useful beside [`Bands::met`] in a
    /// table: "never got there" and "got there wrong" want different sentences.
    pub fn missed(self) -> u8 {
        self.missed
    }

    /// How many bands were earned.
    pub fn count(self) -> u8 {
        self.met.count_ones() as u8
    }
}

/// The checks a run should score, from the two bytes a driver already carries: the world byte
/// at `$075F` -- the same byte the checker itself matches, which is why this takes it raw --
/// and the level as the status bar numbers it, which is what [`crate::profile::SmbState::level_number`]
/// answers and *not* `level + 1`.
///
/// A level in worlds 4, 7 or 8 that is not one of the three mazes gets an empty slice: the
/// table lists worlds, the arms live in levels, and 4-1 has never armed a check in its life.
pub fn checkpoints_for_start(world_byte: u8, level_number: u8) -> &'static [Checkpoint] {
    match (world_byte, level_number) {
        (0x03, 4) => &CHECKPOINTS[0..2],
        (0x06, 4) => &CHECKPOINTS[2..8],
        (0x07, 4) => &CHECKPOINTS[8..11],
        _ => &[],
    }
}

/// Parse a hex table the ordinary way, so the test compares `hex_at` against something that is
/// not `hex_at`.
#[cfg(test)]
fn parse_hex(text: &str) -> Vec<u8> {
    text.split_whitespace()
        .map(|byte| u8::from_str_radix(byte, 16).expect("hex byte"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_match_the_rom_bytes() {
        let worlds = parse_hex(WORLD_BYTES_HEX);
        let pages = parse_hex(HEAD_PAGES_HEX);
        let ces = parse_hex(PASS_CE_HEX);
        let resumes = parse_hex(RESUME_OFFSETS_HEX);
        assert_eq!(worlds.len(), 11);
        for (i, c) in CHECKPOINTS.iter().enumerate() {
            assert_eq!(c.world, worlds[i], "entry {i} world");
            assert_eq!(c.head_page, pages[i], "entry {i} page");
            assert_eq!(c.pass_ce, ces[i], "entry {i} height");
            assert_eq!(c.resume, resumes[i], "entry {i} resume");
            assert_eq!(c.entry as usize, i);
        }
    }

    #[test]
    fn the_height_column_is_three_heights_and_a_fourth_below_the_screen() {
        // Y grows downward, so the maze's alphabet is floor, mid, high -- and world 8's is off
        // the bottom of the screen, which is the one entry no frame of ours has ever tested.
        for (ce, feet) in [(0x40u8, 96u16), (0x80, 160), (0xb0, 208), (0xf0, 272)] {
            let cp = Checkpoint {
                pass_ce: ce,
                ..CHECKPOINTS[0]
            };
            assert_eq!(cp.feet_y(), feet, "$00CE = {ce:#04x}");
        }
        assert!(
            checkpoints_for("8-4")
                .iter()
                .all(|c| c.pass_ce == 0xf0 && c.feet_y() == 272)
        );
    }

    #[test]
    fn standing_at_the_height_is_the_whole_check() {
        let page_six = CHECKPOINTS[4]; // 7-4, entry 4: feet 96, standing
        assert_eq!(page_six.verdict(0x40, FLOAT_GROUNDED), Verdict::Pass);
        // The right height in the air is a miss, and so is the wrong height on the floor.
        assert_eq!(page_six.verdict(0x40, FLOAT_GROUNDED + 1), Verdict::Miss);
        assert_eq!(page_six.verdict(0xb0, FLOAT_GROUNDED), Verdict::Miss);
    }

    #[test]
    fn world_seven_passes_the_last_check_of_a_room_and_still_loses_it() {
        // SMB-294, scored off PF40/atlas/stitch-7-4.txt: rounds 1-4 each miss page 4, pass
        // page 5 and pass page 6, and the third visit rewinds. The first two visits are inert.
        let law = law_for_world(WORLD_SEVEN);
        let round = Round::default();
        let (round, first) = round.record(law, Verdict::Miss);
        assert_eq!(first, Outcome::Pending, "a world-7 miss is only a visit");
        assert_eq!((round.visits, round.passes), (1, 0));
        let (round, second) = round.record(law, Verdict::Pass);
        assert_eq!(second, Outcome::Pending);
        assert_eq!((round.visits, round.passes), (2, 1));
        let (round, third) = round.record(law, Verdict::Pass);
        assert_eq!(third, Outcome::Rewind, "passes 2 of 3 on the third visit");
        assert_eq!((round.visits, round.passes), (0, 0), "$C122 clears both");
    }

    #[test]
    fn world_seven_clears_a_room_only_on_three_passes() {
        let law = law_for_world(WORLD_SEVEN);
        let mut round = Round::default();
        for i in 0..2 {
            let (next, outcome) = round.record(law, Verdict::Pass);
            round = next;
            assert_eq!(outcome, Outcome::Pending, "visit {i}");
        }
        let (_, outcome) = round.record(law, Verdict::Pass);
        assert_eq!(outcome, Outcome::RoundCleared);
    }

    #[test]
    fn worlds_four_and_eight_decide_on_the_first_verdict() {
        // 4-4, entry 0: the archive's leg passed the page-5 check and nothing happened, then
        // missed the page-9 check and the rewind followed in the next frame.
        assert_eq!(law_for_world(0x03), Law::SingleCheck);
        assert_eq!(law_for_world(0x07), Law::SingleCheck);
        let round = Round::default();
        assert_eq!(
            round.record(Law::SingleCheck, Verdict::Pass).1,
            Outcome::RoundCleared
        );
        assert_eq!(
            round.record(Law::SingleCheck, Verdict::Miss).1,
            Outcome::Rewind
        );
    }

    #[test]
    fn every_trigger_we_observed_lands_in_its_band() {
        // The rewind frame *is* the frame the head starts the page, so his X that frame fixes
        // the lead. 4-4: 2304 - 2051 = 253. 7-4: 1536 - {1287,1290,1291,1295,1296}.
        let four_four = CHECKPOINTS[1];
        assert!(four_four.observed_band().0 <= 2051 && 2051 <= four_four.observed_band().1);
        let seven_four_room_one = CHECKPOINTS[4];
        for x in [1287, 1290, 1291, 1295, 1296] {
            let (lo, hi) = seven_four_room_one.observed_band();
            assert!(lo <= x && x <= hi, "his X {x} outside {lo}-{hi}");
        }
        // ...and the tight band is what makes a checkpoint a place at all: 12 px, not 203.
        assert_eq!(seven_four_room_one.observed_band(), (1283, 1296));
    }

    #[test]
    fn every_arm_sits_west_of_the_check_it_arms() {
        // SMB-293's cross-check, restated as a test: a record east of its own check could arm
        // nothing, because the head would have crossed the page before it ever reached it.
        for c in CHECKPOINTS {
            assert!(
                c.arm_x < c.check_x(),
                "entry {} arms at {}",
                c.entry,
                c.arm_x
            );
        }
    }

    #[test]
    fn only_three_levels_arm_anything_and_the_counts_are_two_six_three() {
        assert_eq!(checkpoints_for("4-4").len(), 2);
        assert_eq!(checkpoints_for("7-4").len(), 6);
        assert_eq!(checkpoints_for("8-4").len(), 3);
        for level in ["1-1", "4-1", "7-1", "8-1", "8-3"] {
            assert!(
                checkpoints_for(level).is_empty(),
                "{level} has no arm record"
            );
        }
        // A world lists entries for levels that never arm them: 8-1, 8-2 and 8-3 share world 8.
        assert_eq!(checkpoints_for_world(0x07).count(), 3);
        assert_eq!(checkpoints_for_world(0x06).count(), 6);
        assert_eq!(checkpoints_for_world(0x03).count(), 2);
        assert_eq!(checkpoints_for_world(0x00).count(), 0);
    }

    #[test]
    fn a_rooms_pages_are_256_px_apart_at_the_measured_lead() {
        // 7-4 room one is a staircase: floor, mid, high, one page apart. This is the shape the
        // planner has to hit inside a single round of about 454 frames.
        let room: Vec<(u16, u16)> = checkpoints_for("7-4")
            .iter()
            .take(3)
            .map(|c| (c.check_x() - HEAD_LEAD_TYPICAL, c.feet_y()))
            .collect();
        assert_eq!(room, vec![(778, 208), (1034, 160), (1290, 96)]);
    }

    #[test]
    fn a_band_is_earned_by_every_frame_in_it_and_lost_by_one() {
        let room = checkpoints_for("7-4");
        // `checkpoints_for` hands back the *level* slice, so entry 2 of the eleven is
        // index 0 here: head page 4, feet 208, the first check of 7-4's first room.
        let page_four = 0;
        let band_lo = room[page_four].observed_band().0;
        let band_hi = room[page_four].observed_band().1;

        // Walking the floor across the whole band earns it.
        let mut walking = Bands::NONE;
        for x in (band_lo - 10)..=(band_hi + 10) {
            walking = walking.fold(room, x, 0xb0, FLOAT_GROUNDED);
        }
        assert_eq!(walking.count(), 1, "only page 4's band lies in that walk");
        assert_eq!(walking.met(), 1 << page_four);
        assert_eq!(walking.missed(), 0);

        // SMB-295, round 0 of 7-4: on the floor, then a hop that is in the air for every
        // frame inside the band, then back on the floor. The band is not earned.
        let mut hopped = Bands::NONE;
        for x in (band_lo - 10)..=(band_hi + 10) {
            let in_band = (band_lo..=band_hi).contains(&x);
            let (ce, float) = if in_band {
                (0x8f, FLOAT_GROUNDED + 1)
            } else {
                (0xb0, FLOAT_GROUNDED)
            };
            hopped = hopped.fold(room, x, ce, float);
        }
        assert_eq!(
            hopped.met(),
            0,
            "one airborne frame inside the band loses it"
        );
        assert_eq!(hopped.missed(), 1 << page_four);

        // And a path that never reaches the band has neither earned nor missed it.
        let short = Bands::NONE.fold(room, band_lo - 40, 0xb0, FLOAT_GROUNDED);
        assert_eq!(short, Bands::NONE);
    }

    #[test]
    fn only_the_three_mazes_have_bands_and_the_bytes_say_so() {
        // `$075F` is world - 1, and the level here is the status-bar number, not the slot.
        assert_eq!(checkpoints_for_start(0x03, 4).len(), 2);
        assert_eq!(checkpoints_for_start(0x06, 4).len(), 6);
        assert_eq!(checkpoints_for_start(0x07, 4).len(), 3);
        for world in [0x03u8, 0x06, 0x07] {
            for level in 1..=3 {
                assert!(
                    checkpoints_for_start(world, level).is_empty(),
                    "{world}.{level}"
                );
            }
        }
        assert!(checkpoints_for_start(0x00, 1).is_empty());
    }

    #[test]
    fn the_rewind_is_four_pages_and_four_cursors_plus_one_resume() {
        assert_eq!(REWIND_PIXELS, 1024);
        assert_eq!(REWIND_CLEARED_CURSORS, [0x072B, 0x0739, 0x073A, 0x073B]);
        assert_eq!(REWIND_SHIFTED_CURSORS, [0x071A, 0x071B, 0x0725, 0x072A]);
        // The resume offsets group by room: 7-4's pages 4-6 all resume at $0e, its 8-10 at $32.
        let resumes: Vec<u8> = checkpoints_for("7-4").iter().map(|c| c.resume).collect();
        assert_eq!(resumes, vec![0x0e, 0x0e, 0x0e, 0x32, 0x32, 0x32]);
    }
}
