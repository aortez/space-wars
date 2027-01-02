//! L6: a route chosen by looking ahead, and chosen again at every macro.
//!
//! [`crate::search`] answers one question about one gym: what is the cheapest program in
//! the macro set that gets from the tape's frame to the objective. That question has a
//! horizon, and a level is longer than any horizon a forward search can hold — SMB-033
//! worked the arithmetic out on the flagpole, where a level's own ending costs ten macros
//! spent standing still on top of the nineteen the best program had already spent, against
//! a cap of twenty-four. Phase 5's exit is met and the search still cannot play a level,
//! because *one program* is the wrong shape for a level and not because the budget was
//! too small.
//!
//! This module asks the other question, the one a bot actually lives inside: given the
//! frame I am standing on, which macro should I play next? The horizon shrinks to a
//! handful of macros and the question is asked again at every boundary, which is the
//! standard repair for a forward search that is too shallow to reach its goal — and the
//! repair is only affordable here because [`NesMachine::checkpoint`] makes "what if" cost
//! a restore rather than a reboot.
//!
//! **It spends the same macro set, and it is gated on nothing.** The alphabet is
//! [`crate::search::MACROS`] and the envelopes inside it are the measured ones, so a
//! planner's long jump and a script's long jump are one button program and a difference
//! between the two rows is a difference in *choosing*. What the planner does not have is a
//! precondition: it never asks the reader whether a hole is ahead, because it does not
//! have to. It runs the hole forward and sees what the game does. That is the whole reason
//! this exists beside the script rather than instead of it — every stop the inventory
//! attributes to "the model has no name for it" is a stop a precondition had to have a
//! name for, and a rollout needs no name.
//!
//! **What it maximises is distance, and distance is only comparable on one clock.** A
//! leaf's value is the furthest absolute X it reached — or, if the horizon caught it in
//! air of his own, the furthest X its feet had stood on — minus a penalty so large that a
//! leaf the game ended never outranks a leaf still in play. Distance is the right quantity
//! because a mistake stops him: running off the lip at absolute X 256 ends that path's
//! distance at 256, while jumping from 200 ends the horizon at 330, and no death-state
//! test is needed to prefer the second. What it was not, until this paragraph cost a
//! session to find out, was *comparable*. The horizon used to be a count of macros, and
//! the macros are between twelve and fifty-two frames long, so a lead three long jumps
//! deep had been simulated for a hundred and fifty-six frames while a lead three runs deep
//! had been simulated for seventy-two — and the first outran the second by the difference
//! between their clocks, not by anything the game preferred. The horizon is frames now: a
//! path is a leaf when the frames it has spent first reach the lookahead, so every leaf a
//! decision compares was read off the same elapsed run, and what the decision maximises is
//! the speedrun's own quantity, the furthest absolute X two seconds from here.
//!
//! **A horizon has to stop somewhere, and where it stops is not a fact about the game.** A
//! macro is a fixed program — twenty-four frames of `RUN`, the envelope's measured air plus
//! six of `LONG_JUMP` — so the frame a leaf was read off was the frame the *alphabet*
//! stopped on, while the game's own end to a jump is his feet arriving somewhere. Those two
//! differ by however wrong the envelope's one measured row is about the speed the body
//! actually took off at, so one decision compared leaves read at the top of an arc with
//! leaves read past a landing, which is the mistake above one level down: not two clocks,
//! one clock read twice. A macro therefore now plays its own frames and then, if his feet
//! have still not arrived when the program runs out, holds that program's last intent until
//! they do — a *settle* — and a leaf the settle does not land is priced at the pixel its
//! feet last stood on, which is the honest answer to the question the horizon could not
//! finish asking; [`Footing`] carries what no single frame knows — two clocks and a
//! depth — into the decision. **The first version of this cut the macro itself short at
//! its first footfall,
//! and what makes it the wrong cut is a mismatch between what a decision was scored on and
//! what it then did.** `PlannerBot::decide` queues the macro it chose whole — twelve to fifty
//! two frames of buttons — so a leaf read at the end of a macro is the only evidence there
//! is for every frame it recommends. The old cut broke that for one kind of decision. Taken
//! with his feet on the floor it never fires, and the leaves come back at the program's own
//! length; taken with his feet off it, it ends every entry of the alphabet on the frame he
//! landed. At absolute X 882 in 1-2 the five leaves cost 4, 8, 8, 4 and 6 frames, and at
//! absolute X 293 all five cost 2 and printed the same grounded, furthest and air: one to
//! eight frames of evidence bought, twelve to fifty two played. Of the thirty five decisions
//! that run asked, seven printed `5 of 5 tie there` and four printed four of five, so a third
//! were settled by nothing the game had said and the order of the alphabet took the rest. The
//! settle as it is cut now cannot do this, because the footfall it waits for always sits
//! behind the program's own frames: the evidence is never shorter than the commitment, and
//! the same level asks fifty five decisions on the same tape and prints none of them all five
//! tied, and four of five once. **One sentence that
//! stood here is withdrawn.** It said the cheap leaves went to the controller as two hundred
//! and forty frames with no decision in them; `decide` queues one macro and no more, so every
//! boundary is a fresh search, and the two hundred and forty three frames from that run's
//! decision on 748 to its next on the respawn at 1 178 are the game's own death sequence,
//! which is the band measured below. What died on frame 991 has a cause that is in no leaf at
//! all, and that is the deeper hole: see the note on the transposition key. The cut
//! therefore
//! lands on the settle only, where the frame the leaf stops on is the game's, and never inside
//! a program he chose, where it is the alphabet's. It buys one more thing: how much of the
//! population that cut was missing is printed by [`crate::policy::Bot::report`] now instead
//! of argued, because the guess made before the print existed was wrong. A decision whose
//! frame carries
//! `float_state` $00 is one taken with his feet on the floor, and joining `--plan` to
//! `--objects` on their shared frame id counts them: 1-1 has thirty-one of forty-one,
//! 2-1 eighty-one of eighty-nine, even though 1-1 has him off the ground on most of its
//! frames. The leaf population the footfall cut moves is a third quantity again, which is
//! why the run prints two counters rather than one more inference.
//!
//! **A fall is the one loss the horizon cannot see, so it is named.** The game does not
//! say a body has died until well after it leaves the ground: the atlas's frame rows put
//! the gap at two hundred and forty-five to three hundred and thirty-three frames
//! (p50 298, n=15 lives lost) between the last frame with floor under him and the frame
//! the game names the death on, and SMB-029's single measurement of two hundred and
//! seventy-nine sits in the middle of that band. A body falling into a pit keeps his
//! horizontal speed for all of them. So a rollout that reads
//! only the game's death states scores a fatal walk off a lip as several hundred pixels of
//! the finest progress on the screen. That is not a hypothesis about a bot nobody ran: it
//! is what the first version of this planner did at absolute X 2585 in 1-1, where every
//! leaf it compared said *no death* and the run died anyway, and it is still what this
//! planner does with the arm below deleted: `levels drive 1 1 --player planner` comes back
//! stuck at that pixel with a death on frame 1727 instead of out of the level at 3267.
//! `tests/levels.rs` pins that verdict, because it is the only test that reaches this arm.
//! The repair is the library's
//! own envelope rather than a Y byte, because [`SmbState`]'s note says out loud why a Y
//! byte cannot work: a path that has been off the ground for longer than the longest jump
//! in the alphabet is measured not to be jumping at all: it is falling, and it is worth what
//! a death is worth. The atlas census says that bound is set low, and sets it in the
//! direction that costs the bot: of the 831 intervals where he leaves the ground inside
//! normal play and comes down again, one in eleven (77) outlasts [`LONG_AIR_FRAMES`], and
//! every one of those 77 lands. So the search prices roughly a tenth of the alphabet's real
//! flights as a death at the frame the macro stops on. [`SETTLE_FRAMES`] is what makes the
//! bound mean something: an airborne leaf now has to outlast a settle as well as its macro,
//! and the longest interval that ends with feet on the floor, short of 2-2's two water
//! swims, is 86 frames.
//!
//! **Its rollout is a decision procedure and not a measurement.** The per-frame checks are
//! the gym's, in the gym's order, minus the ledger: a planner decides nothing from what it
//! has been refused, so a rollout that learned on every frame would pay a nametable read
//! per frame for a fact no branch reads. The consequence is that this loop's idea of "how
//! the run ended" is not what gets printed: a planner is a [`Bot`], so the run it drives is
//! scored by [`Gym::run_playered`], the same loop that scores the script and the reflex.
//! `tests/planner.rs` runs every committed gym through that harness under this planner and
//! pins the verdict it printed, which is the check that keeps this from being a second
//! verdict machine wearing the first one's name.
//!
//! [`NesMachine::checkpoint`]: engine_nes::NesMachine::checkpoint
//! [`Gym::run_playered`]: crate::gym::Gym::run_playered
//! [`Bot`]: crate::policy::Bot

use std::collections::{BinaryHeap, HashMap, VecDeque};
use std::fmt;

use rayon::prelude::*;

use engine_nes::{ControllerButtons, MachineCheckpoint, NesMachine};
use smb_model::affordances::{gap_ahead, gap_within_reach};
use smb_model::checkpoint::{Bands, Checkpoint, checkpoints_for_start};
use smb_model::frame::{
    Depth, carried_by_slot_on, player_tile, scroll_x, snapshot, tile_grid, wrapped_delta,
};
use smb_model::profile::{MODE_END_GAME, STATE_TRAVEL, SmbState, read_state};
use smb_model::resistance::{Motion, Refusal};

use crate::gym::{GymError, Objective, Outcome};
use crate::policy::{BaseBot, Bot};
use crate::search::{ESCAPE, LONG_JUMP, MACROS, MacroAction, macro_named};

/// How far one decision looks, and what it may spend looking.
///
/// Two of these three are counts of frames and they answer different questions, which is
/// the one thing to get straight about this struct. [`Horizon::lookahead`] is how far
/// *along the run* a decision reads: it is the horizon, and it is what makes two leaves
/// comparable, because each of them was simulated for that long. [`Horizon::frames`] is
/// how much simulation the decision is *allowed to buy* getting there, counting every
/// rollout that was thrown away. A lookahead of two seconds across five actions is a tree
/// of a few thousand rollouts, and the frame cap is what stops that being the answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Horizon {
    /// Frames of the run one decision reads ahead. A path becomes a leaf, and is scored
    /// and not expanded, on the frame its spent frames first reach this many.
    pub lookahead: u64,
    /// Nodes taken off one decision's frontier.
    pub nodes: usize,
    /// Frames simulated by one decision, counting every rollout that was thrown away.
    pub frames: u64,
}

/// Where his feet were on the frame the run handed the controller over.
///
/// A search's root is one frame of a run that has already happened, and two of the
/// quantities a leaf is priced on are not properties of that frame: the furthest pixel
/// this body has *stood* on, and how many frames it has been off the ground for. Read off
/// the frame alone the first is zero for a body in the air and the second is zero for a
/// body that has been falling for fifty frames, and the leaf's value now reads both — a
/// credit it reads has to be the run's, which is why it is carried in rather than
/// inferred. SMB-067 named this as the second hole in a key that could not see a Goomba:
/// the same field that was blind there was a lie here.
///
/// A third thing is carried here and is *not* yet priced on: how deep this body has
/// been since the ground left under him. It is carried because it cannot be read off a
/// frame either — [`Depth`] is a difference between neighbours and needs every frame
/// in order — and because a reading nobody hands down the path is a reading that has
/// to be
/// taken again from a frame that is too late to matter. `Leaf::value` still decides on
/// the air clock alone, so this field changes nothing yet but what gets printed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Footing {
    /// The furthest absolute X this body has stood on since the level handed over.
    pub stood_x: u16,
    /// Frames off the ground, frozen across the frames the game keeps for itself, which
    /// is the rule the rollout loop runs its own clock by.
    pub air_frames: u64,
    /// How deep he has got, carried from the run: [`Depth::observed`] is all a frame
    /// with no history can say, which is one anchor and no fall. A search seeded with a
    /// `Depth::default()` instead would report a body two hundred frames into a pit as
    /// tracking nothing, and read that as safety.
    pub depth: Depth,
}

impl Footing {
    /// All a run with no history can say: the frame it was handed.
    pub fn observed(state: &SmbState) -> Self {
        Self {
            stood_x: if state.is_grounded() {
                state.absolute_x
            } else {
                0
            },
            air_frames: 0,
            depth: Depth::observed(state),
        }
    }
}

impl Horizon {
    /// Two seconds of the run and a few thousand frames of simulation: long enough to see
    /// a jump land and a run stop, which is the cheapest decision worth having. Not long
    /// enough to see a hole kill him — the census puts a hole's death at 245 to 333 frames
    /// away, and 120 is not that — so what this horizon knows about a fall it knows from
    /// [`SETTLE_FRAMES`] and [`LONG_AIR_FRAMES`], which are inferences about the body, not
    /// sightings of the game's own death state.
    pub const NEAR: Horizon = Horizon {
        lookahead: 120,
        nodes: 150,
        frames: 4_000,
    };

    /// Four seconds, for a start where two are not reaching far enough to tell a jump from
    /// a brake.
    pub const FAR: Horizon = Horizon {
        lookahead: 240,
        nodes: 700,
        frames: 25_000,
    };

    /// Six seconds and twice [Self::NEAR]'s simulation budget, for one question and not for
    /// a start: **is a decision wrong because the horizon is too short, or because the
    /// answer at the end of it is wrong?**
    ///
    /// The question arrived with the settle. A leaf that waits for his feet to arrive costs
    /// the flight as well as the macro, so the frames one decision can spend buy fewer
    /// macros than they used to: measured across the 1-1 run, [`SETTLE_FRAMES`] raised the
    /// simulated frames per decision and the 32-start board fell from fourteen levels left to
    /// six. That is a budget moving, and a budget moving looks exactly like a value arm
    /// behaving badly. WIDE is the control that tells the two apart: it is the same search
    /// with room for the same number of macros at the longer price, and a build that loses
    /// levels at NEAR and does not lose them at WIDE was starved rather than wrong.
    pub const WIDE: Horizon = Horizon {
        lookahead: 360,
        nodes: 150,
        frames: 8_000,
    };
}

impl fmt::Display for Horizon {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "lookahead {} frames, {} nodes, {} frames simulated per decision",
            self.lookahead, self.nodes, self.frames,
        )
    }
}

/// Frames of continuous air past which a path is falling rather than jumping.
///
/// [`LONG_JUMP`]'s whole length — the pit's measured air plus the landing recovery the
/// macro adds to it — is the longest stretch of air any program in the alphabet is
/// *measured* to produce, so air that outlasts it is not one of them. This is the only way
/// to price a pit inside a horizon, and it is worth saying why there is a constant here at
/// all: the game's own death state arrives two hundred and seventy-nine frames late, and
/// the Y byte that would catch the fall sooner wraps every 256 pixels of it. A measured
/// envelope is the third instrument available and the only one already pinned by a test.
///
/// It is conservative in one direction, and that direction is chosen. A jump off a high
/// ledge stays airborne past this bound and lands safely, and this prices it like a death.
/// A bot deciding whether to step off something it cannot see the bottom of should decline.
const LONG_AIR_FRAMES: u64 = LONG_JUMP.frames;

/// Columns of picture a leaf is asked about for the `gap` column of `--gapprint`.
///
/// Twenty-four is the width the jump skill itself already asks with -- it is
/// [`crate::skills`]'s `LOOK_COLUMNS` -- and 192 px is well past the widest hole this
/// layer will call a gap at all: [`smb_model::affordances::MAX_GAP_PIXELS`] is sixty-four,
/// documented there as wider than the longest measured jump carries. So nothing the
/// crossing question could act on sits outside the window, and the column cannot be
/// blamed for a far edge it never looked for. It is not a rule, only how far the
/// question is asked; `gap_ahead` stops at the picture's edge whatever the number and
/// says so with [`smb_model::affordances::Gap::far_edge_seen`].
const GAP_PROBE_COLUMNS: i16 = 24;

/// Frames a rollout keeps playing a macro after that macro's own frames are spent, while
/// the game still owns him and his feet have not arrived.
///
/// A macro is a fixed program and his flight is not: [`LONG_JUMP`] runs fifty-two frames
/// because its envelope measured forty-six frames of air from one pinned take-off frame,
/// and printed beside [`Planner::show_candidates`] the same program is off the ground on
/// all fifty-two of its frames in 2-2 (127 of 130 long-jump rows and 134 of 134 hop rows
/// end with `air == frames`). A leaf read there is read at the top of an arc, and a value
/// that refuses credit to everything still in the air refuses it to every jump in the
/// alphabet — measured, and it cost 7-1 a game over. The settle is the fix that makes such
/// a leaf mean something: play the macro, then hold what the macro ended holding until his
/// feet arrive, and the leaf's last frame is a frame the game resolved rather than a frame
/// the alphabet stopped on.
///
/// Ninety-six is the census, with a margin. Across the atlas's 61 188 frame rows the
/// airborne intervals that end with feet on the ground top out at 86 frames (p50 33, p90
/// 49, p99 78) — every interval longer than that is one of 2-2's and 7-2's two water swims
/// (210 and 240 frames) — and the intervals that end in a life lost start at 279. Ninety-six
/// sits in the empty band between 86 and 279: it resolves every landing in the catalog and
/// resolves no fall, which is the whole job. The swims are deliberately left unresolved,
/// because a swim is not a fall and pricing one as a death is the mistake `swim-429` is the
/// gym for; the predicate that settles a swim is geometry under him, not a longer clock.
const SETTLE_FRAMES: u64 = 96;

/// What a leaf the game ended is worth against a leaf still in play.
///
/// Larger than any distance a horizon can gain — five macros at running speed is a few
/// hundred pixels — so "still in play" always beats "further along and dead", and the
/// comparison between two live leaves stays a plain comparison of pixels.
const LOST: i64 = 1 << 20;

/// What one checkpoint band earned inside a decision is worth, in pixels of absolute X.
///
/// The number has to sit between two facts and nothing else decides it. Below, it must
/// outweigh any distance a horizon can buy, or the band is a decoration the frontier
/// walks past: the longest of the three maze levels runs past absolute X 4 000 and the
/// widest horizon searches a few hundred frames, so sixteen thousand pixels of credit is
/// more than a whole level and more than any lead can reach in one decision. Above, it
/// must stay far under [`LOST`], because a path that earns a band and then falls down the
/// shaft before it is still a dead path: three bands is 49 152 against [`LOST`]'s
/// 1 048 576, so death still outscores a room crossed and then lost.
///
/// It is a *credit* and not a goal. Nothing here knows a level's exit — that is the paragraph
/// at `Lead::key` — so a band is the first thing this search has ever been able
/// to want for its own sake. And on the twenty-nine levels that arm no check, and in every
/// run that never asked for a table, the slice is empty and the credit is zero, which is
/// what keeps an unarmed run byte-identical: measured, not asserted, in SMB-296's control.
pub const CHECKPOINT_BAND_CREDIT: i64 = 1 << 14;

/// The credit half of [`Leaf::value`], split out so the arithmetic above has one home.
#[must_use]
pub fn band_credit(bands: Bands) -> i64 {
    i64::from(bands.count()) * CHECKPOINT_BAND_CREDIT
}

/// What a lead that never moved the body is worth less than one that did.
///
/// One pixel, which is the whole point: a lead that gained a pixel of ground still beats a
/// lead that retreated a hundred, so this cannot buy a retreat that nothing else wanted.
/// It decides only among leads that reached *exactly* the same pixel, and there it says
/// that a body pinned against the thing that stopped it has no options left, while a body
/// that moved somewhere else has at least every option at the pixel it moved to.
///
/// Without it LEFT is unchoosable, and not because the search refuses to try it: a retreat
/// leaves the front edge where it was, so it ties with standing still on the only quantity
/// the frontier reads and then loses on cost, because standing is the cheapest macro in the
/// alphabet. `wall-2674` is the gym that measured this, and SMB-040 took the measurement
/// back. Repair the rollout's air clock and the run takes 1-2's mouth at 2 656 and never
/// reaches the pinch the penalty was written for; set `PINNED` to zero and all nine gym rows
/// come back byte-identical. The argument above is why the rule exists — what it no longer
/// has is a row that moves when it is deleted. So the penalty is unfalsified rather than
/// proven, and it owes a gym it fails for the same reason LEFT does.
///
/// It is charged only on a decision taken from a run that has already stopped, which is
/// the same test that hands the decision [`ESCAPE`], and neither half is a knob.
///
/// Charged on every decision it fires at any pixel where nothing advances inside the
/// lookahead, and there a retreat and a stand tie on distance with the retreat handed the
/// penalty: the body backs up, the next decision stands where a run *does* advance, the
/// advance wins, and the two alternate for the rest of the level. Measured ungated: 1-2
/// oscillated between absolute X 963 and 978 from frame 1 000, and 1-1, which this planner
/// cleared before LEFT existed, died at 2 591.
///
/// And charged on a *stalled* run alone is still not enough on its own, because the two
/// leftward entries were in `MACROS` as well: 1-1 lost a hundred and fifty-one pixels over
/// twelve hundred frames to a route that had started stepping backwards by its third
/// decision. SMB-037's sentence is that *a stopped body* has two escapes rather than one.
/// Both halves of that are now in the code — the alphabet that contains a retreat, and the
/// penalty that makes it rankable — and each is switched by the same fact about the run.
const PINNED: i64 = 1;

/// Frames a run may go without a new absolute X before its decisions may consider a
/// retreat.
///
/// Far short of the harness's stall window on purpose: at that window there is no run left
/// to rescue. A body that has stood for ten decisions has already spent every option the
/// alphabet has, and twelve frames is the cheapest macro in it.
const RETREAT_AFTER: u64 = 120;

/// One macro-action chosen, with the path it was chosen out of and what it cost to find.
#[derive(Clone, Debug)]
pub struct Decision {
    /// The macro to play now: the first of [`Decision::path`].
    pub action: &'static MacroAction,
    /// Absolute X on the frame this was decided, which is what makes a transcript of
    /// decisions line up with a `--trace` of frames.
    pub at_x: u16,
    /// The whole best path found, oldest first. Kept because a decision made by looking
    /// four macros ahead is only checkable if the four macros can be printed.
    pub path: Vec<&'static MacroAction>,
    /// The leaf this path ends on, in pixels.
    pub score: i64,
    /// Whether the path met the objective, which is the only leaf value that is not a
    /// guess about the future.
    pub met: bool,
    pub expanded: usize,
    /// Frames this one decision simulated, which is what its [`Horizon`] caps. The
    /// planner's own total is [`Planner::frames_simulated`], and a run that printed that
    /// one instead would grow the number every decision and cap against it the same way.
    pub simulated: u64,
    /// Rollouts thrown away because a cheaper one had already reached the same state.
    pub repeated: usize,
}

impl Decision {
    /// The path as one line, for a transcript that prints one line per decision.
    pub fn path_line(&self) -> String {
        self.path
            .iter()
            .map(|action| action.name)
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// One open lead on a decision's frontier.
struct Lead {
    /// What this lead's path is worth, in the units [`Decision::score`] reports.
    value: i64,
    /// Generation order, so a decision is reproducible from a machine state and a horizon.
    order: usize,
    /// Frames paid along the path to here, which is what [`Horizon::lookahead`] is
    /// measured against to decide whether this lead is still a place to decide from.
    cost: u64,
    checkpoint: MachineCheckpoint,
    x: u16,
    furthest_x: u16,
    /// The least absolute X this path has stood on. The front edge is the value; this is
    /// the edge that says whether the body has moved at all. See [`PINNED`].
    back_x: u16,
    no_progress_for: u64,
    /// Frames this path has been off the ground for under the game's own control, running.
    /// A frame the game keeps for itself does not appear in this count. See
    /// [`LONG_AIR_FRAMES`].
    air_frames: u64,
    /// His depth at the frame this lead stands on, carried so the next rollout resumes
    /// the fall this one was in instead of starting a new reading. `Copy`, so this costs
    /// a machine word per lead and no allocation on a frontier of a few hundred.
    depth: Depth,
    /// The furthest absolute X this path has stood on with its own feet on the ground.
    /// [`Leaf::value`] reads it for a leaf the horizon caught in the air;
    /// [`Planner::show_candidates`] prints it always, because the gap between it and
    /// `furthest_x` is the fall, and a table that shows only one of the two is as blind
    /// as the score it is being read beside.
    grounded_x: u16,
    /// Which of this level's checkpoint bands this path has walked through cleanly.
    /// Carried from the lead like [`Lead::grounded_x`], because a band spans more than one
    /// macro and a decision that earned one must not forget it at the next horizon.
    /// `Copy` and two bytes wide, so it costs no allocation on a frontier of a few hundred.
    bands: Bands,
    lives: u8,
    /// Index into [`Planner::arena`], for the path.
    fork: usize,
    met: bool,
}

impl Lead {
    /// Frontier order: a leaf that met the objective first, then the most valuable, then
    /// the cheapest, then the oldest. Every field is written so that greater is better and
    /// the heap is a max-heap, so the best lead is the one that pops.
    ///
    /// Value first is what makes this a *planner* rather than a second A\*: the estimate is
    /// the distance already reached and there is no remaining-distance term, because
    /// nothing here knows where a level's exit is. Ordering by distance is what keeps the
    /// cost down — the frontier dives along the path that is making progress and only
    /// widens when that path stops making any.
    fn key(&self) -> (bool, i64, u64, usize) {
        (
            self.met,
            self.value,
            u64::MAX - self.cost,
            usize::MAX - self.order,
        )
    }
}

impl PartialEq for Lead {
    fn eq(&self, other: &Self) -> bool {
        self.key() == other.key()
    }
}

impl Eq for Lead {}

impl Ord for Lead {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.key().cmp(&other.key())
    }
}

impl PartialOrd for Lead {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// One macro rolled out from a lead, as the game left it.
///
/// `Clone` exists for one caller: [`Planner::pad_tied_leaves`], which asks what a leaf becomes
/// if you keep running it, and pays one machine snapshot for the asking. Nothing on the
/// frontier clones a leaf -- the search moves the checkpoint out of it instead, which is why
/// [`lead_from_leaf`] takes a leaf by value.
#[derive(Clone)]
struct Leaf {
    /// How the game ended the path, or `None` with the program still running.
    outcome: Option<Outcome>,
    met: bool,
    /// Frames paid along the path to here, which is what a lead's order is compared on.
    cost: u64,
    /// Frames this macro actually simulated, which is what the decision's budget counts.
    frames: u64,
    furthest_x: u16,
    x: u16,
    /// The least absolute X this path has stood on. See [`Lead::back_x`] and [`PINNED`].
    back_x: u16,
    no_progress_for: u64,
    /// Frames this path has been off the ground for at its last frame read.
    air_frames: u64,
    /// How deep this path's own frames put him, from the lead's anchor onward. The
    /// reading is the *path's*, not the last frame's: a body that fell past every row and
    /// was then caught reports the depth it reached, which is the whole reason this can
    /// say something the frame it ends on cannot.
    depth: Depth,
    /// The furthest absolute X a foot stood on anywhere on this path, carried in from the
    /// lead so a macro that never lands reads the pixel it left rather than nothing.
    grounded_x: u16,
    /// The bands this path earned, read off every frame the rollout ran. [`Leaf::value`]
    /// turns this into [`CHECKPOINT_BAND_CREDIT`] pixels each; on a level with no checks it
    /// is [`Bands::NONE`] and the value is the value it always was.
    bands: Bands,
    /// Whether the frame this rollout ended on was one the player held the controller for.
    /// A leaf that ends inside a pipe, a load or a travel walk ends `false`, and which
    /// side of that line a leaf fell on is the difference between being carried and
    /// falling. See [`crate::gym`]'s `is_in_control`.
    owned: bool,
    lives: u8,
    /// What this leaf's own last frame could see ahead of his feet, or `None` on a run that
    /// did not ask for the column. Read at the frame the rollout stopped on and carried by
    /// value, because the branch that rolled it out is on another core and gone by the time
    /// the print wants it -- the same reason [`Leaf::checkpoint`] exists one field below.
    ///
    /// **Nothing in this file reads it.** No value, no counter, no ordering depends on it: it
    /// is a print field for `--gapprint`, and VALUE-01's R2b turns on a fact about a leaf's
    /// last frame that has to be read there or not at all.
    seen: Option<Seen>,
    /// The machine as this rollout left it, carried out of the rollout because the branch
    /// that produced it is on another core and gone by the time the frontier wants it.
    /// This is the lead's rewind point, so a leaf without it is a scored position the
    /// search cannot stand on.
    checkpoint: MachineCheckpoint,
    /// The [`transposition_key`] of the same frame, for the same reason.
    key: u64,
}

impl Leaf {
    /// The leaf's value: how far it got, with anything the game ended — and anything still
    /// falling — pushed below every leaf still in play.
    ///
    /// How far it got is measured on the ground. A leaf that ends in the air while the
    /// player still holds the controller is worth `grounded_x` — the furthest pixel its
    /// feet stood on — and not `furthest_x`. A body that has walked off a lip is in none
    /// of the game's death states yet and keeps his horizontal speed while he drops, so
    /// `furthest_x` is still the largest number on the screen at exactly the frame the
    /// horizon ends, and it is a pixel further down the pit. The envelope below prices
    /// that fall only once the path's air outlasts [`LONG_AIR_FRAMES`], one long jump
    /// long, so a drop the horizon caught inside a single macro never reached it and was
    /// paid for as progress. This is the failure the module comment names at absolute X
    /// 2585 in 1-1, caught one step earlier, and it is a denial of credit rather than a
    /// penalty: a step down caught mid-drop now costs the pixels of the drop and nothing
    /// else, which is what a step down is worth.
    ///
    /// A leaf the game itself owns at its last frame — inside a pipe, a load or a travel
    /// walk — keeps `furthest_x`, because being carried is not falling. `owned` is
    /// [`crate::gym`]'s `is_in_control` read of that frame, the same line the air clock
    /// in [`rollout`] is drawn on.
    ///
    /// **This arm only means what it says because [`rollout`] settles.** Read against a
    /// leaf whose macro was cut off at its own frame count, `air_frames > 0` cannot tell a
    /// jump in progress from a fall, and the arm prices both at the pixel they left the
    /// ground at: 7-1 came back with a game over at absolute X 808 and 126 of 130 printed
    /// 2-2 decisions ranking `long-jump` at or below `run`. Read against a settled leaf it
    /// says what is wanted — 96 frames of the game still holding its own controller have
    /// passed and his feet have not arrived anywhere — and that is a body on his way to
    /// something with no floor in it.
    ///
    /// `grounded_x` is carried in from the lead, so a macro that never leaves the ground
    /// keeps the credit its path had already earned, and it starts from [`Footing`] rather
    /// than from the frame the decision was taken on: a search that opens on a body in
    /// mid-air knows the pixel its feet last stood on, because the run told it. Without
    /// that the credit this function reads would be a zero invented by the instrument, and
    /// every leaf under such a root that did not land inside the horizon would be worth
    /// about nothing — including the jump that was the only way across.
    ///
    /// `Stuck` is deliberately *not* penalised. It means absolute X stopped moving for the
    /// caller's whole stall window, which no rollout inside a horizon of a few seconds
    /// reaches, and a leaf that has stopped advancing is already worth exactly what it
    /// stopped at — subtracting again would be counting the same failure twice.
    ///
    /// `stalled` is the live run's verdict, not the leaf's: see [`PINNED`] for what the
    /// penalty does when it is charged on a body that had not stopped.
    ///
    /// `fall_clock` narrows the fall arm from "off the ground longer than a jump" to "off the
    /// ground longer than a jump **and** a second reading agrees he is going down": below every
    /// row the grid holds, or moving at the game's terminal speed. [`Planner::fall_clock`]
    /// carries what that buys and what it risks; with the arm off this is the clause every run
    /// before it was built ran, byte for byte.
    fn value(&self, stalled: bool, fall_clock: bool) -> i64 {
        if self.met {
            return i64::MAX / 2;
        }
        // The credit for a crossed band is added on the far side of the `if`, in the same
        // number, because in a maze the band *is* the progress: the room re-arms behind him
        // and the corridor ahead is a function of which parts of the terrain program have
        // played. It is zero on every level that arms no check, which is twenty-nine of
        // thirty-two, and on every path that has not reached one.
        let reached = band_credit(self.bands)
            + if self.owned && self.air_frames > 0 {
                i64::from(self.grounded_x)
            } else {
                i64::from(self.furthest_x)
            };
        let over_clock = self.air_frames > LONG_AIR_FRAMES;
        let lost = matches!(self.outcome, Some(Outcome::Died) | Some(Outcome::GameOver))
            || if fall_clock {
                over_clock && (self.depth.is_below_the_field() || self.depth.falls_fast())
            } else {
                over_clock
            };
        let pinned = if stalled && self.furthest_x == self.back_x {
            PINNED
        } else {
            0
        };
        if lost {
            reached - LOST
        } else {
            reached - pinned
        }
    }
}

/// A step of a path, kept only so the chosen one can be printed.
struct Fork {
    parent: usize,
    action: Option<&'static MacroAction>,
}

impl Fork {
    fn root() -> Self {
        Self {
            parent: usize::MAX,
            action: None,
        }
    }
}

/// The replanning search: a horizon, an objective, and one machine to roll out on.
///
/// The simulation machine is a clone of the machine the planner was first handed, which is
/// what keeps the planner from needing a cartridge of its own: a clone cannot be a
/// different game, so the checkpoint the live machine makes always goes back on it.
pub struct Planner {
    pub horizon: Horizon,
    pub objective: Objective,
    /// Frames without a new furthest absolute X before a rollout's path is called dead
    /// weight. The gym's own number, so a planner's rollout and the harness's run agree
    /// about when a body has stopped.
    pub stall_frames: u64,
    sim: Option<NesMachine>,
    seen: HashMap<u64, u64>,
    arena: Vec<Fork>,
    generated: usize,
    expanded: usize,
    /// Frames simulated by the decision in progress, which is what [`Horizon::frames`]
    /// caps. Kept apart from [`Planner::simulated`] because a budget has to be spent from
    /// zero each time it is refilled: one cumulative counter would let the first decision
    /// spend a horizon and every later decision find it already empty.
    simulated_now: u64,
    /// Frames simulated by every decision this planner has made, for a report.
    simulated: u64,
    repeated: usize,
    /// Leaves the horizon caught with his feet on the ground, and leaves it caught in the
    /// air, counted across the run and printed by [`crate::policy::Bot::report`].
    ///
    /// They are counted because the sentence this module opens with depends on which of
    /// these two numbers is the large one, and the guess at it was wrong once already: a
    /// run of 1-1 that spends most of its frames off the ground turned out to open sixteen
    /// of its nineteen decisions with its feet on the ground. What a leaf is worth is read
    /// off the frame the horizon stopped on, so the frame it stops on is not a detail, and
    /// a paragraph about it that nothing prints is a story.
    leaves_at_footfall: usize,
    leaves_in_air: usize,
    /// Every leaf this run has scored, counted on both doom clocks: see [`Doom`].
    ///
    /// Counted rather than estimated because the arm in [`Leaf::value`] is a proxy for a
    /// fact the model has only just learned to read, and a swap between the two is a
    /// change to every route in the game. The disagreement printed with the candidate
    /// table is one decision's share of it; this is the whole run's, so a run that
    /// never asked for the table still says how much it was deciding on a guess.
    doom: Doom,
    /// A second horizon, taken up on the frames [`smb_model::frame::carried_by_slot`] says a
    /// lift slot is holding him, and on no others. `None` — every player this build had
    /// before the lift gate — hands every decision the horizon [`Planner::new`] was given,
    /// which is the whole behaviour of `planner`, `planner-far` and `planner-wide`.
    ///
    /// It is a field and not a flag on a player because a `Driver` is a function pointer and
    /// cannot carry a horizon, and because the question being asked is per-decision: "would
    /// this decision be worth more with six seconds of horizon?" has a different answer on
    /// the frame he is standing on a car than on the frame he is standing on the ground.
    lift_gate: Option<Horizon>,
    /// Decisions this run searched on the gate rather than on the base horizon. Printed.
    widened: usize,
    /// The horizon the decision in progress is searching on, so a caller can ask which of
    /// the two the last answer came out of.
    decision_horizon: Horizon,
    /// Print the root's children at every searching decision: what the alphabet was worth
    /// and what the decision answered. Off by default, because it is a print and a run
    /// that did not ask for it must not gain a line. See [`Planner::show_candidates`].
    candidates: bool,
    /// Print, on top of those rows, what a leaf's own last frame could see ahead of his feet.
    ///
    /// Its own flag rather than a rider on [`Planner::candidates`], because the two cost
    /// different things: the candidate rows print fields the search already computed, and this
    /// column reads the picture once per leaf. Bundled, every candidates leg in the project
    /// would start paying for a read that one question needs, and there would be no way to say
    /// "print the table, do not touch the PPU". Off by default for both reasons. See
    /// [`Planner::show_gap_print`].
    gap_print: bool,
    /// The checkpoint bands this search scores, or `None` for a run that never asked.
    ///
    /// A slice of the static table rather than a level name, so the search reads the same
    /// eleven rows the cartridge's checker indexes and holds no second copy of any of them.
    /// `None` and `Some(&[])` mean different things and both mean no credit: the first is
    /// "this run is the plain planner", the second is "this level arms nothing".
    band_table: Option<&'static [Checkpoint]>,
    /// Re-read [`Planner::band_table`] from the frame each decision opens on, which is what
    /// a bot needs and what [`Planner::band_table_by_level`] asks for: the world byte at
    /// `$075F` and the level slot at `$0760` are what the checker itself matches, and a run
    /// that pipes from one maze into another has to be scored on the maze it is standing in.
    band_table_by_level: bool,
    /// Run a leaf out to the settle even when his feet are on the ground at the macro's last
    /// frame, so every leaf a decision compares was read over the same number of frames.
    ///
    /// `false` is what every player this build had before the arm exists, and what
    /// [`rollout`]'s break rule has always done: a leaf breaks the first frame past its macro
    /// that it is grounded on, so a `stand` leaf is twelve frames of evidence and a `long-jump`
    /// that went wrong is a hundred and forty-eight. [`Leaf::value`] prices a fall only through
    /// the air clock, so the cheap leaves are the ones that cannot see a fall and the dear ones
    /// are the ones that always can: on a 3-3 leg that ended in a hole, the decision that walked
    /// him off the lip at X 364 chose a `stand` leaf of 12 frames over four candidates that had
    /// already run 120 to 148 and come back lost (SMB-311's `cands-3-3.txt`). The deeper
    /// tree did not save it either -- the child of that leaf is a fall, and a maximum over
    /// leaves keeps the shallow safe one.
    ///
    /// With the arm on, only the game taking the controller back ends a grounded path, so the
    /// comparison is at least between leaves of one clock. `Planner`'s own census of that
    /// population is in [`Planner::leaf_moments`] and in `Bot::report`.
    settle_feet: bool,
    /// Charge a leaf still over the air clock as lost only when a second reading agrees he is
    /// going down, instead of on the clock alone.
    ///
    /// `false` is every player this build has ever run, and the arm is a measured complaint
    /// about it. The clock counts frames off the ground, and it means a fall only because
    /// [`LONG_AIR_FRAMES`] is longer than the longest jump in the envelope — which makes it
    /// blind to the one population where it does not mean a fall at all, because in 2-2 and 7-2
    /// **every** macro of **every** decision ends airborne past the cap: 2-2's whole leg is one
    /// airborne interval of 437 frames plus one of 304 with a single three-frame footfall
    /// between them. So every candidate is charged [`LOST`], all equally, and a decision in a
    /// pool ranks nothing but cost. The "running for 24 frames is worth 1 px" row of the
    /// situations page is not a quirk of 2-2's map; it is the price of one clause.
    ///
    /// The narrowing drops neither reading, it keeps both behind the clock. Below the field
    /// catches the sink-and-wrap loop that actually drowns him at X 1 122 and X 1 236, where the
    /// water's wrap is a step of +1 px and the motion reading is deliberately silent;
    /// [`smb_model::frame::Depth::falls_fast`] catches a pit fall at its terminal speed and,
    /// unlike the depth, catches it a median of 27 frames into the fall instead of after he has
    /// passed row 28. A swim is neither, so a swim stops being a death and a decision in a pool
    /// has something to rank besides which macro let go of the controller first.
    ///
    /// What it risks, said out loud because it is why this is an arm and not a default: the
    /// threshold sits on a cliff measured from films, and no film contains a deliberate
    /// down-stroke. If the game lets a dive reach four pixels a frame and hold it seven frames
    /// in eight, an armed run prices dives as drownings on exactly the two levels that need
    /// them. That bounded down-stroke is owed before this stops being a knob.
    fall_clock: bool,
    /// Let go of the controller during the settle, and treat a body at rest as an answered leaf.
    ///
    /// `false` is what every player ran before COAST-01: a settle frame holds the macro's last
    /// intent again, which is exactly what [`Planner::settle_feet`] was written to do and also
    /// why that arm stalls. A `long-jump` leaf is then jump, land, and **hold RUN and RIGHT**
    /// for up to [`SETTLE_FRAMES`] further frames, so every candidate still pressing right
    /// within about two hundred pixels of a pit comes back lost and the only candidate that
    /// releases anything is `stand`. The 3-3 leg that asked for this stopped at absolute X 215
    /// instead of at the lip at X 364 -- 149 px short of the edge it was afraid of -- because
    /// the settle priced the buttons and not the route (SMB-311's tail,
    /// `/home/oldman/.local/state/smb/PF204/fall01/out/settle-3-3.txt`).
    ///
    /// So a leaf read with the settle on answers "where this action leaves him if he never lets
    /// go", which is not the question a macro asks. With this arm on, a settle frame presses
    /// nothing, and a settle that has stopped moving him is over: in control, feet down, and
    /// the same absolute X as the previous settle frame. Two consequences to say out loud. The
    /// release applies to an **airborne** leaf's settle as well as a grounded one, so a jump
    /// leaf lands and coasts instead of sprinting on -- which is why [`planner_coast`] arms
    /// both flags together. And the rest break makes a leaf cheap again: a grounded `stand`
    /// costs its own twelve frames plus one or two, not the full 108 the settle arm paid.
    coast: bool,
    /// Print, beside a tied root candidate, what that same leaf is worth at one common
    /// horizon: the leaf's own checkpoint restored and its frames run out to the longest
    /// leaf of the tie group with **nothing pressed**.
    ///
    /// This is an instrument and not an arm. Nothing reads the padded value: no ordering, no
    /// counter, no `best`, no doom note, and the pad's frames are charged to no budget, so a
    /// run with the pad on and a run without it choose the same macros and print the same
    /// frame lines. That equality is PAD-01's own check, and the reason the flag is a print
    /// flag beside `--gapprint` rather than a player. SMB-330 counted 949 alive tie groups in
    /// which every leaf is equal on the only axis [`Leaf::value`] reads, and asked whether the
    /// world has anything to say about them a few frames later. Either it does, and a horizon
    /// term is worth building, or the value function really is indifferent and 896 tie-breaks
    /// have been choosing how many frames to spend because nothing else is on offer.
    ///
    /// **Released, and not held.** A settle frame that keeps pressing buys distance the macro
    /// never chose: 3-3's leg stopped 149 px short of the lip it was afraid of because every
    /// candidate still pressing right came back lost (SMB-311, and SMB-324's `coast` arm is
    /// the correction to that). Padding a leaf with its macro's last intent held would price
    /// the buttons a second time, and the question on the table is about the world.
    pad: bool,
    /// FORK-01: at a tied root, play every entry of the alphabet from the frame the decision was
    /// taken on and print what came of each.
    ///
    /// A mode rather than a bool, because the thing that follows the macro -- hands off, or the
    /// `RUN` latch held -- is a second question nobody has measured yet and `Off` has to stay
    /// distinguishable from both answers. Every other property is the pad's and for the same
    /// reason: this is an instrument, not an arm. It moves no counter, no `best`, no `seen` entry
    /// and no doom note, it charges its frames to no budget, and a leg with it on has to print the
    /// same frame lines, the same `chose` lines and the same candidate rows as the same leg with it
    /// off. That equality is the stop condition, not a nicety -- see [`Planner::fate_tied_leaves`].
    fate: Fate,
    /// FORK-01's exclusions. See [`FateCensus`] for why an uncounted exclusion is the finding
    /// rather than a footnote, and [`PlannerBot::report`] for where these are printed.
    fate_census: FateCensus,
}

impl Planner {
    /// A planner for one objective. The simulation machine arrives with the first frame.
    pub fn new(horizon: Horizon, objective: Objective, stall_frames: u64) -> Self {
        Self {
            horizon,
            objective,
            stall_frames,
            sim: None,
            seen: HashMap::new(),
            arena: Vec::new(),
            generated: 0,
            expanded: 0,
            simulated_now: 0,
            simulated: 0,
            repeated: 0,
            leaves_at_footfall: 0,
            leaves_in_air: 0,
            doom: Doom::default(),
            candidates: false,
            gap_print: false,
            lift_gate: None,
            band_table: None,
            band_table_by_level: false,
            settle_feet: false,
            coast: false,
            fall_clock: false,
            pad: false,
            fate: Fate::default(),
            fate_census: FateCensus::default(),
            widened: 0,
            decision_horizon: horizon,
        }
    }

    /// Put a second horizon behind this planner: the one a decision gets on a frame a slot
    /// says it is carrying him.
    ///
    /// See [`PLANNER_LIFT_GATE`], which is where the number comes from. The builder returns
    /// `Self` so a player can name both horizons in the one expression that makes it.
    pub fn lift_gate(mut self, horizon: Horizon) -> Self {
        self.lift_gate = Some(horizon);
        self
    }

    /// Score this table's bands as the search runs. See [`CHECKPOINT_BAND_CREDIT`] for what
    /// earning one is worth and `rollout` for the frame each band is read on.
    ///
    /// Hand it [`checkpoints_for`](smb_model::checkpoint::checkpoints_for) for one level, or
    /// use [`Planner::band_table_by_level`] and let the frame say which level it is.
    pub fn band_table(mut self, table: &'static [Checkpoint]) -> Self {
        self.band_table = Some(table);
        self
    }

    /// [`Planner::band_table`], resolved from the frame instead of named by the caller: the
    /// world byte and the level slot of every decision pick the slice, so a run that leaves
    /// one maze and enters another starts scoring the maze it is in.
    ///
    /// This is what [`planner_band`] uses, because a named player cannot be handed a level:
    /// a `Driver`'s player is a function pointer with one argument, the [`BaseBot`].
    pub fn band_table_by_level(mut self) -> Self {
        self.band_table = Some(&[]);
        self.band_table_by_level = true;
        self
    }

    /// Run grounded leaves out to the settle as well as airborne ones. See
    /// [`Planner::settle_feet`] for what it costs and for the leg that asked for it; see
    /// [`planner_settle`] for the player that turns it on.
    pub fn settle_feet(mut self) -> Self {
        self.settle_feet = true;
        self
    }

    /// Let go during the settle and stop a leaf once he is at rest. The `coast` field above
    /// carries what it costs and which leg asked for it, and [`planner_coast`] is the player
    /// that turns it on. It is a separate flag from [`Planner::settle_feet`] on purpose: the two
    /// answer different questions about a settle, and only their combination is the arm COAST-01
    /// measured.
    pub fn coast(mut self) -> Self {
        self.coast = true;
        self
    }

    /// Price an over-clock leaf as lost only when depth or terminal speed agrees with the
    /// clock. The `fall_clock` field above carries the argument and the risk, and
    /// [`planner_fall`] is the player that turns it on. Deliberately independent of
    /// [`Planner::settle_feet`] and [`Planner::coast`]: this one edits what a doomed leaf is
    /// worth, not when a leaf stops being played, and on a level with no water in it the two
    /// readings agree with the clock on every frame — which is the regression, not an
    /// accident, and is why the arm has to be able to ride on the plain planner as its control.
    pub fn fall_clock(mut self) -> Self {
        self.fall_clock = true;
        self
    }

    /// How many of this planner's decisions searched on the gate. Printed at zero by
    /// [`PlannerBot::report`], because a clause that goes quiet on zero cannot tell "never
    /// fired" from "never counted".
    pub fn widened_decisions(&self) -> usize {
        self.widened
    }

    /// The horizon the last [`Planner::choose`] put its search on — the base one, or the
    /// gate's. Whether or not that search came back with a decision: a declined frame still
    /// chose a horizon first.
    pub fn last_horizon(&self) -> Horizon {
        self.decision_horizon
    }

    /// Turn the candidate table on or off. The caller is the harness that was asked for
    /// it; the planner decides nothing differently either way, which is what the control
    /// in the dispatch that added this pins.
    pub fn show_candidates(&mut self, on: bool) {
        self.candidates = on;
    }

    /// Turn the leaf's `gap` column on or off, on top of the candidate table.
    ///
    /// Separate from [`Planner::show_candidates`] on purpose. The table is free; this column
    /// is one [`snapshot`] of the picture and four bus peeks per leaf, which over the few
    /// hundred leaves a decision rolls is a cost someone should have to ask for. Turning it on
    /// reads nothing but the row: no value, no counter and no ordering depends on it, which is
    /// what the same-binary control in the PRINT-01 legs pins -- `--candidates` and
    /// `--candidates --gapprint` differ by that column and by nothing else.
    ///
    /// Asking for it without the table is a contradiction, not a quiet no-op: the numbers only
    /// have a row to print on, so `levels` refuses the pair rather than paying for a read that
    /// prints nothing.
    /// Arm [`Planner::pad`]: print the padded value beside a tied root row, change nothing.
    pub fn show_pad(&mut self, on: bool) {
        self.pad = on;
    }

    /// Arm [`Planner::fate`]: at a tie, run each answer from the decision frame and print its fate.
    ///
    /// Like [`Planner::show_pad`] a print flag and nothing else, which is the claim the identity
    /// legs of FORK-01 exist to falsify.
    pub fn show_fate(&mut self, mode: Fate) {
        self.fate = mode;
    }

    pub fn show_gap_print(&mut self, on: bool) {
        self.gap_print = on;
    }

    /// Frames simulated across every decision this planner has made.
    pub fn frames_simulated(&self) -> u64 {
        self.simulated
    }

    /// Leaves read at a footfall and leaves read in the air, over the whole run.
    pub fn leaf_moments(&self) -> (usize, usize) {
        (self.leaves_at_footfall, self.leaves_in_air)
    }

    /// Leaves priced as a fall by the air clock, leaves his own depth was below the
    /// field by, and leaves the two agreed on, over the whole run. The three numbers are
    /// the whole disagreement: clock minus both is descents the clock damns and his body
    /// cleared, and depth minus both is falls caught before the clock had counted long
    /// enough to notice.
    pub fn leaf_doom_census(&self) -> (usize, usize, usize) {
        (self.doom.clock, self.doom.depth, self.doom.both)
    }

    /// Which macro to play on the frame the machine is standing on.
    ///
    /// `started_at` is the `(world, level)` the run began in, which only
    /// [`Objective::ClearLevel`] reads. `None` means the machine has nothing to decide,
    /// which cannot happen on a frame the game has handed over and is reported rather
    /// than assumed anyway: a planner that silently pressed right on a frame it could not
    /// plan for would look like a bot that gave up.
    ///
    /// `stalled` says whether the run this decision is taken from has stopped moving
    /// forward, and it is the caller's fact rather than one the search could read: inside
    /// a horizon of a few seconds no rollout ever runs long enough to notice. It decides
    /// whether [`PINNED`] is charged, which is the only thing that makes a retreat
    /// choosable at all.
    ///
    /// `footing` is the run's own standing, for the same reason: the root of a search is
    /// the middle of a run, and a body caught mid-air has stood somewhere and has been
    /// falling for a countable number of frames. [`Footing::observed`] is what a caller
    /// with no history can honestly hand.
    pub fn choose(
        &mut self,
        live: &NesMachine,
        started_at: (u8, u8),
        stalled: bool,
        footing: Footing,
    ) -> Result<Option<Decision>, GymError> {
        // The gate is read off the live frame before anything is borrowed for the search,
        // and it is read again on every decision: nothing here remembers a ride. SMB-123 is
        // why — the same six bytes predict their own next frame 48 % of the time and a
        // 20-frame constant-velocity extrapolation misses by up to 23 px — so a support that
        // latched would be a support the model invented rather than read.
        let gate = self
            .lift_gate
            .filter(|_| carried_by_slot_on(live).is_some());
        let base = self.horizon;
        self.horizon = gate.unwrap_or(base);
        self.decision_horizon = self.horizon;
        let out = self.search(live, started_at, stalled, footing);
        if out.as_ref().is_ok_and(|decision| decision.is_some()) && gate.is_some() {
            self.widened += 1;
        }
        self.horizon = base;
        out
    }

    /// The search itself, on whichever horizon [`Planner::choose` settled on.
    fn search(
        &mut self,
        live: &NesMachine,
        started_at: (u8, u8),
        stalled: bool,
        footing: Footing,
    ) -> Result<Option<Decision>, GymError> {
        if self.sim.is_none() {
            self.sim = Some(live.clone());
        }
        let opened = read_state(live);
        if !opened.is_in_control() {
            return Ok(None);
        }
        // The level answers for itself. `world` is `$075F`, the byte the checker matches its
        // table against, and `level_number()` is the status-bar digit rather than the `$0760`
        // slot -- the pair [`checkpoints_for_start`] asks for. A frame in a level with
        // no arm record resolves to the empty slice and searches exactly as before.
        if self.band_table_by_level {
            self.band_table = Some(checkpoints_for_start(
                opened.world,
                opened.level_number().unwrap_or(0),
            ));
        }
        let band_table = self.band_table.unwrap_or(&[]);
        let root_value = i64::from(opened.absolute_x);
        let root_fork = {
            self.arena.clear();
            self.arena.push(Fork::root());
            0
        };
        // The picture's own count, which is the number every other line this harness
        // prints already uses, so a candidate row and the `--plan` line above it name the
        // same frame.
        let frame = live.ppu().frame_id();
        self.seen.clear();
        self.generated = 1;
        self.expanded = 0;
        self.simulated_now = 0;
        self.repeated = 0;

        let mut heap = BinaryHeap::from(vec![Lead {
            value: root_value,
            order: 0,
            cost: 0,
            checkpoint: live.checkpoint(),
            x: opened.absolute_x,
            furthest_x: opened.absolute_x,
            back_x: opened.absolute_x,
            no_progress_for: 0,
            air_frames: footing.air_frames,
            depth: footing.depth,
            grounded_x: footing.stood_x.max(if opened.is_grounded() {
                opened.absolute_x
            } else {
                0
            }),
            // Per-decision and not per-run, on purpose for the first arm: a band earned
            // three decisions ago is beyond every candidate's horizon anyway, so it cannot
            // separate them, while a band inside the horizon separates them by a level.
            // Carrying the run's own [`Bands`] in beside [`Footing`] is the next step if the
            // arm proves out -- see the journal entry that first ran it.
            bands: Bands::NONE,
            lives: opened.lives,
            fork: root_fork,
            met: false,
        }]);

        // The whole search runs with the simulation machine borrowed out of `self`, so it
        // hands back a fork and a value rather than a `Decision`: building one reads
        // `arena`, and `arena` cannot be read while the machine is on loan.
        let (value, fork, met) = {
            let sim = self
                .sim
                .as_ref()
                .expect("the first frame made the simulation machine");
            // `best` starts empty and the root is not in it, because the root's fork
            // carries no macro and a path walked back to it is empty. That is safe rather
            // than lucky: `simulated_now` starts at zero on every decision, so the budget
            // test below cannot fire before the root has been expanded and the first leaf
            // has been scored. The bug that used to live here was exactly that test reading
            // a counter that no decision ever reset.
            let mut best: Option<(i64, u64, usize)> = None;
            let mut won: Option<(i64, usize)> = None;
            // The root's children, which is the alphabet rolled out once from the frame
            // the decision was taken on. Only the root's, because the frontier holds
            // hundreds of leaves and a table of them is a wall nobody reads.
            let mut cands: Vec<Cand> = Vec::new();
            // The frontier's children: one level below the table above, on the same row
            // shape, each naming the root child it descends from. SMB-312's arithmetic --
            // five doomed children under the `stand` leaf -- has so far been an inference
            // from a doom count, and a printed row is the observation of it. Collected
            // rather than printed where they are made, because the decision's own block has
            // to stay readable top to bottom and these belong under it.
            let mut deep: Vec<(&'static str, Cand)> = Vec::new();
            // FORK-01's rows for this decision, kept outside the expansion loop because they are
            // printed after the `chose` line and the loop ends before that is printed. Only the
            // root ever fills it, and the root is expanded once, so this is written at most once
            // per decision.
            let mut fates: Option<FateTie> = None;
            // This decision's share of the run's doom census, kept separate so the line
            // printed with its candidates says what *it* was deciding on rather than a
            // number that has grown since the run started.
            let mut decision_doom = Doom::default();
            while let Some(lead) = heap.pop() {
                if self.expanded >= self.horizon.nodes || self.simulated_now >= self.horizon.frames
                {
                    break;
                }
                self.expanded += 1;
                // The alphabet is the decision, not a parameter of it. A body still moving
                // forward ranks its options on one clock — the furthest pixel a path
                // reached — and a retreat is worth nothing on that clock until the advance
                // it buys, which is always past the lookahead. So the leftward entries
                // arrive only once the run has stopped, and every decision taken before
                // that is the five-entry search the planner was proven on, byte for byte.
                let alphabet = if stalled { ESCAPE } else { MACROS };
                // Every child of this lead starts from the same checkpoint and reads
                // nothing the others write, so the rollouts are the parallel half of the
                // decision and the frontier is the serial half. `collect` keeps the order
                // of `MACROS`, so the leaf that wins a tie is the leaf a single core
                // would have reached first: how many cores a decision spent is a fact
                // about the wall clock and not about the route the planner chose.
                let leaves = alphabet
                    .par_iter()
                    .copied()
                    .map(|action| -> Result<Leaf, GymError> {
                        let mut branch = sim.clone();
                        branch.restore(&lead.checkpoint)?;
                        rollout(
                            &mut branch,
                            &lead,
                            action,
                            self.objective,
                            self.stall_frames,
                            band_table,
                            started_at,
                            self.settle_feet,
                            self.coast,
                            self.gap_print,
                            None,
                        )
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                // The five values, taken once and up front, because PAD-01 needs to know
                // whether this decision is a tie before the loop that routes the leaves, and a
                // value is a pure read of a leaf: the `worth` below is this row's number and
                // nothing else recomputes it.
                let worths: Vec<i64> = leaves
                    .iter()
                    .map(|leaf| leaf.value(stalled, self.fall_clock))
                    .collect();
                // Only the root, only on a tie, and only when asked. The pad spends frames and
                // charges them to nothing, so a frontier of hundreds would be a bill nobody
                // agreed to, and a decision with one best leaf has nothing to compare.
                let pads = if self.pad && lead.cost == 0 {
                    self.pad_tied_leaves(sim, &leaves, &worths, stalled, band_table, started_at)
                } else {
                    Vec::new()
                };
                // FORK-01, on the same three conditions as the pad: only the root, only when asked,
                // and the tie test inside. Collected here and printed after the `chose` line, and
                // its census folded into the run's while the frame is still known. The order
                // matters for one thing only: this is after `worths` exists, because the fork is
                // asked about a tie and nothing else.
                if self.fate != Fate::Off && lead.cost == 0 {
                    let (arms, census) = self.fate_tied_leaves(sim, &lead, alphabet, &worths);
                    self.fate_census.add(&census);
                    fates = Some(FateTie {
                        at: FateFrame {
                            hash: lead.checkpoint.state_hash().value,
                            x: opened.absolute_x,
                            world: opened.world,
                            level: opened.level,
                            arms: alphabet.len(),
                        },
                        arms,
                    });
                }
                for (index, (action, leaf)) in alphabet.iter().copied().zip(leaves).enumerate() {
                    self.simulated += leaf.frames;
                    self.simulated_now += leaf.frames;
                    self.arena.push(Fork {
                        parent: lead.fork,
                        action: Some(action),
                    });
                    let at = self.arena.len() - 1;
                    let worth = worths[index];
                    // Counted on every leaf this decision scores, which is the same
                    // population the value above is taken over. Neither reading moves
                    // `worth`: until the arm in [`Leaf::value`] is swapped this is the
                    // disagreement measured on live search rather than on films somebody
                    // had to stop and read.
                    decision_doom.note(&leaf);
                    self.doom.note(&leaf);
                    // Counted on the comparable population, which is the one [`Leaf::value`]
                    // is being read across: a leaf stops a path because its spent frames
                    // reached the lookahead, and where those frames ended is the question.
                    // `air_frames` is the path's own clock, so zero here is the game's
                    // answer that the last frame it ran had him standing.
                    if leaf.cost >= self.horizon.lookahead {
                        if leaf.air_frames == 0 {
                            self.leaves_at_footfall += 1;
                        } else {
                            self.leaves_in_air += 1;
                        }
                    }
                    // Built once and then routed by depth, so the two tables cannot drift
                    // apart field by field the way two copies of this literal would. Behind
                    // `--candidates` and nothing else: a child row costs no read, so it rides
                    // with the table it belongs to instead of needing a flag of its own.
                    if let Some(cand) = self.candidates.then(|| Cand {
                        name: action.name,
                        cost: leaf.cost,
                        frames: leaf.frames,
                        grounded_x: leaf.grounded_x,
                        furthest_x: leaf.furthest_x,
                        air_frames: leaf.air_frames,
                        deepest_row: leaf.depth.deepest_feet_row(),
                        owned: leaf.owned,
                        outcome: leaf.outcome,
                        value: worth,
                        bands: leaf.bands.met(),
                        seen: leaf.seen,
                        pad: pads.get(index).copied().flatten(),
                    }) {
                        if lead.cost == 0 {
                            cands.push(cand);
                        } else {
                            // `lead.fork` is this lead's own fork, and walking it to the
                            // root names the first macro on the path -- which at this depth
                            // is the root child that generated it, at any depth below.
                            deep.push((first_action_in(&self.arena, lead.fork), cand));
                        }
                    }
                    if leaf.met {
                        won = Some((worth, at));
                        break;
                    }
                    // Distance first, and the cheaper clock on a tie: two paths that reach
                    // the same pixel are ranked by the one that got there in fewer frames,
                    // because the quantity being maximised is a speed and not a position.
                    if best.is_none_or(|(best_value, best_cost, _)| {
                        worth > best_value || (worth == best_value && leaf.cost < best_cost)
                    }) {
                        best = Some((worth, leaf.cost, at));
                    }
                    if leaf.outcome.is_some() {
                        continue;
                    }
                    // The horizon is reached. This leaf has been scored above; it is not a
                    // place to decide from, and every leaf below it would be scored at a
                    // later clock than the ones it is being compared against.
                    if leaf.cost >= self.horizon.lookahead {
                        continue;
                    }
                    // Still airborne past the longest jump's measured length: this is a
                    // fall, it is already worth what a death is worth, and looking further
                    // down the same fall is not a decision anyone can act on.
                    if leaf.air_frames > LONG_AIR_FRAMES {
                        continue;
                    }
                    let key = leaf.key;
                    if let Some(seen) = self.seen.get(&key)
                        && *seen <= leaf.cost
                    {
                        self.repeated += 1;
                        continue;
                    }
                    self.seen.insert(key, leaf.cost);
                    self.generated += 1;
                    let order = self.generated;
                    heap.push(lead_from_leaf(leaf, worth, order, at));
                }
                if won.is_some() {
                    break;
                }
            }
            let answer = match (won, best) {
                (Some(won), _) => (won.0, won.1, true),
                (None, Some((best_value, _, fork))) => (best_value, fork, false),
                (None, None) => return Ok(None),
            };
            if self.candidates {
                self.print_candidates(
                    frame,
                    opened.absolute_x,
                    &cands,
                    answer,
                    decision_doom,
                    fates.as_ref(),
                );
                self.print_children(frame, opened.absolute_x, &deep);
            }
            answer
        };
        Ok(Some(self.decision(fork, value, met, opened.absolute_x)))
    }

    /// The chosen macro, the path it is the first step of, and what this decision cost.
    fn decision(&self, fork: usize, value: i64, met: bool, at_x: u16) -> Decision {
        let mut path = Vec::new();
        let mut at = fork;
        while at != usize::MAX {
            if let Some(action) = self.arena[at].action {
                path.push(action);
            }
            at = self.arena[at].parent;
        }
        path.reverse();
        Decision {
            action: path
                .first()
                .copied()
                .expect("a fork always carries at least one macro"),
            at_x,
            path,
            score: value,
            met,
            expanded: self.expanded,
            simulated: self.simulated_now,
            repeated: self.repeated,
        }
    }

    /// The macro a decision queues: the first action on the path that ends at `fork`.
    ///
    /// Not the action recorded at `fork` itself, which is the *last* step of the path
    /// whenever the winning path is more than one macro deep. [`Planner::decision`] walks
    /// back to the root for exactly this reason, and a candidate table that printed the
    /// leaf's own macro would name the last step of a three-step plan and read as the
    /// opposite choice to the one the run made.
    fn first_action(&self, fork: usize) -> &str {
        first_action_in(&self.arena, fork)
    }
}

/// One child of the root, kept only so a decision can be read with its losers on the
/// page.
///
/// `--plan` prints the macro a decision chose, and every interesting verdict this project
/// has chased was a fact about a macro that lost: a fall that out-numbered the grounded
/// option, a jump whose leaf ended mid-flight worth exactly what standing still was
/// worth. Each of those cost a full run to establish because the winner was the only
/// number printed.
struct Cand {
    name: &'static str,
    cost: u64,
    frames: u64,
    grounded_x: u16,
    furthest_x: u16,
    air_frames: u64,
    /// The deepest feet row this candidate's path reached, by his own reading. `None` is
    /// a body the reading is not tracking, and prints as a dash for the reason a zero
    /// `grounded` does: no row was ever reached, and a `0` is a row.
    deepest_row: Option<i16>,
    owned: bool,
    outcome: Option<Outcome>,
    value: i64,
    /// The band mask this candidate earned, for the `cp` column. Whether the column prints
    /// at all is the planner's answer and not this row's, so an unarmed run's candidate
    /// table keeps its exact old bytes.
    bands: u8,
    /// The leaf's own `gap_ahead` reading and the ride byte, for the `gap` column. `None`
    /// keeps the row's bytes exactly what they were before that column existed, which is what
    /// `--gapprint` off has to mean.
    seen: Option<Seen>,
    /// PAD-01's two numbers: the horizon this leaf was run out to with nothing pressed, and
    /// what it is worth there. `None` on every row of every run that did not ask for `--pad`,
    /// on the rows of a decision that was not a tie, and on a frontier child.
    pad: Option<(u64, i64)>,
}

/// What one leaf's last frame could see, read at that frame and carried by value.
///
/// Both numbers are deltas from the *leaf's* absolute X rather than absolute pixels: the
/// row they print on is already anchored at the pixel the decision was taken on, and what
/// a reader wants is the reach, not a subtraction. So `n` is the pixels from where he was
/// standing to the near edge of the hole and `f` the pixels to wherever the ground came
/// back -- and `f` is only a fact when `v` is 1. A `v0` row is two different sentences and
/// the row says which: `f - n` at sixty-five is [`smb_model::affordances::MAX_GAP_PIXELS`]
/// plus one, a hole wider than the model will call a gap, while an `f` far out that way is
/// the camera's edge, where the reading stopped and the ground may well have carried on.
///
/// `carried` is [`carried_by_slot_on`] on the same frame, because a body a car is holding
/// has a hole under him that is not a pit. A `gap` column that cannot say which of the two
/// it is looking at is a column that gets misread on 2-4.
#[derive(Clone, Copy, Debug)]
struct Seen {
    /// `gap_ahead(..)` as (`near_x - x`, `far_x - x`, `far_edge_seen`), or `None` when no
    /// cell in [`GAP_PROBE_COLUMNS`] ahead of him was missing -- which is not a claim that
    /// the ground is unbroken further out.
    gap: Option<(i32, i32, bool)>,
    /// Whether a lift slot said it was carrying him on that frame.
    carried: bool,
}

/// The first macro on the path that ends at `fork`, reading `arena` as a slice.
///
/// The free function reads the arena as a slice. Chosen, not forced: the expansion loop
/// already holds `self.sim` on loan and writes `self.arena`, `self.simulated` and `self.doom`
/// one field at a time, and a helper that borrows *all* of `self` is the shape to keep out of
/// a loop like that whatever rustc would have allowed. [`Planner::first_action`] now delegates
/// here, so the two walkers of the parent chain cannot drift apart.
fn first_action_in(arena: &[Fork], fork: usize) -> &'static str {
    let mut here = fork;
    let mut first = "-";
    while here != usize::MAX {
        if let Some(action) = arena[here].action {
            first = action.name;
        }
        here = arena[here].parent;
    }
    first
}

/// How a leaf's path ended, in the one word a table row can hold.
fn outcome_word(outcome: Option<Outcome>) -> &'static str {
    match outcome {
        None => "-",
        Some(Outcome::Met) => "met",
        Some(Outcome::TimedOut) => "timed-out",
        Some(Outcome::Died) => "died",
        Some(Outcome::GameOver) => "gameover",
        Some(Outcome::Stuck) => "stuck",
    }
}

/// What one decision's leaves said about falling, on both of the clocks that can mean
/// one.
///
/// The clock the search prices on today counts frames off the ground, and that count
/// only means a fall because [`LONG_AIR_FRAMES`] is longer than the longest jump the
/// envelope ever measured. [`Depth`] asks a different question — how far down has
/// this body actually got — and the two disagree in both directions, which is why
/// both are
/// counted instead of one being trusted. A leaf the clock damns and the depth clears is
/// a safe descent priced as a death; a leaf the depth damns while the clock is still
/// patient is a fall the clock has not got round to noticing. The first is the failure
/// that costs him a route and the second is the one that costs him nothing, and a page
/// that says so needs the two numbers, not an adjective.
/// How long one fate window runs, in frames from the decision frame.
///
/// FORK-01's design note has the three measurements behind the number, and all three are about
/// censoring rather than about patience. MATCH-01's C14 watched a 59 %-to-0 % gap appear purely
/// because a 240-frame outcome window slid across a single death, so the window has to be long
/// against the distance between a tie and the death it is being blamed for -- 305 frames
/// measured, and 600 is about twice that. C15 on the fixed binary put a `stand`-chosen tie a
/// median 93 frames from its leg's next death and every other macro's 563, so a window shorter
/// than 563 calls an arm `survived` merely because the window ended before the life did. And 600
/// is ten seconds of the game: long enough that "he reached the next platform" is inside the
/// answer, short enough that the arm is still the same life.
///
/// It is deliberately **three times** the 192-frame ceiling a leaf can reach, and that is
/// legitimate only because a fate row is not a leaf: it carries no value, no `Outcome` and no
/// `Objective`, and no code path may read it back into the chooser. A build that later wants the
/// number inside the search is a new instrument, with its own brief, its own horizon argument
/// and its own doom-census charge.
const FATE_WINDOW: u64 = 600;

/// The second fate horizon, in frames: the window MATCH-01's censoring artifact was made of.
///
/// Reported beside [`FATE_WINDOW`] from the same printed frames and at no extra cost, because
/// SMB-333's lesson is that a headline rate can be an artefact of the predicate chosen. If F1
/// and F2 disagree, the disagreement is the window, not the macro, and that is the news.
const FATE_SPLIT: u64 = 240;

/// How many of a chosen arm's own frames the `trace` column carries.
///
/// The self-test needs the macro and nothing else -- the drive loop replays exactly the macro's
/// latch values after a decision -- and 60 clears the longest entry in the alphabet (52) while
/// keeping one row to one line. This is the only place the fork prints a per-frame number, which
/// is also the only reason it keeps [`FateArm::xs`] at all.
const FATE_TRACE: u64 = 60;

/// What `--fate` asks of a tied decision.
///
/// The word is `fate` and not `fork` because `fork` is already a term of art in this crate:
/// [`Lead::fork`] is a path's back-pointer and [`Planner::search`] hands back a
/// `(value, fork, met)`. A flag called `--fork` would be unreadable in a sentence about the
/// search, and these are lines a person reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fate {
    /// Print nothing, simulate nothing. What every run on disk has been.
    #[default]
    Off,
    /// After each macro, release the controller for the rest of the window -- [`Planner::coast`]'s
    /// settle semantics, and the only continuation that is the same function of the frame for
    /// every arm. It is the *neutral* counterfactual, not the best one: nobody has shown that
    /// taking a hand off is what a good player would have done at this frame.
    Rel,
    /// After each macro, hold `RIGHT | B` (the `RUN` latch) for the rest of the window. The
    /// go-east counterfactual a sceptic asks for -- "he was running anyway" -- and the one that
    /// contributes distance the macro never chose, which is why a `go` survival must never be
    /// read as "this macro escapes". SMB-311's invented sail-off is the failure mode.
    Go,
    /// Both of the above, each row tagged with its own continuation. FORK-01's pilot only: the
    /// two continuations are two different questions rather than two measurements of one, and
    /// the pilot is what measures how far apart they are before a whole board pays double.
    Both,
}

/// What a fate arm presses once its macro's own frames are spent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Continuation {
    /// Hands off.
    Release,
    /// `RIGHT | B`, the `RUN` latch.
    Run,
}

impl Continuation {
    /// The word the row prints, and the word a reader joins fate rows on.
    fn word(self) -> &'static str {
        match self {
            Self::Release => "rel",
            Self::Run => "go",
        }
    }

    fn buttons(self) -> ControllerButtons {
        match self {
            Self::Release => ControllerButtons::NONE,
            Self::Run => ControllerButtons::RIGHT | ControllerButtons::B,
        }
    }
}

impl Fate {
    /// The continuations this mode runs, in print order.
    fn continuations(self) -> &'static [Continuation] {
        match self {
            Self::Off => &[],
            Self::Rel => &[Continuation::Release],
            Self::Go => &[Continuation::Run],
            Self::Both => &[Continuation::Release, Continuation::Run],
        }
    }
}

/// FORK-01's exclusion census, and the reason it exists at all: an exclusion nobody counted is
/// the silent censoring that built SMB-333's 41 %.
///
/// Every field is a way a fate frame can stop being evidence. They go to the footer of a leg that
/// asked for `--fate`, so a table of pairs can always be read next to the frames that never
/// reached it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct FateCensus {
    /// Tied root decisions that ran arms.
    frames: u64,
    /// Arms run, counted only after a successful `restore`.
    arms: u64,
    /// Frames the fork simulated. Charged to no budget, counted here so the bill is at least
    /// printed: a decision already spends a few thousand of its own, and P5 is asked to say what
    /// this adds.
    frames_sim: u64,
    /// Root decisions where the fork was armed and the decision simply was not a tie.
    no_tie: u64,
    /// Arms refused because `restore` failed, which it should never do on the same machine.
    restore_failed: u64,
    /// Arms that stopped because the emulator refused a frame.
    sim_error: u64,
    /// Arms that closed on `travel`, `new level` or `end game`. Excluded from their pair rather
    /// than scored as death or survival, because a fork that reaches a level byte is measuring
    /// the cartridge's script -- and SMB-332 has the planner never consulted across 511-712
    /// frames of it.
    exited: u64,
    /// Tied frames where every arm exited, so the frame contributes no pair at all.
    all_exited: u64,
}

impl FateCensus {
    /// Fold one frame's census into the run's. Field by field rather than by `Add`, because a
    /// new field then fails to compile in exactly one obvious place.
    fn add(&mut self, other: &Self) {
        self.frames += other.frames;
        self.arms += other.arms;
        self.frames_sim += other.frames_sim;
        self.no_tie += other.no_tie;
        self.restore_failed += other.restore_failed;
        self.sim_error += other.sim_error;
        self.exited += other.exited;
        self.all_exited += other.all_exited;
    }
}

/// The frame a set of fate rows was taken from, so each row can name its own provenance.
///
/// `hash` is the machine's own state hash on the decision frame, printed in the same sixteen
/// hex digits a `--decisions` record prints, which is what makes a fate row a claim about *this*
/// run rather than about some print of it. `world` and `level` are the two level bytes, the pair
/// a close watches.
struct FateFrame {
    hash: u64,
    x: u16,
    world: u8,
    level: u8,
    /// How many entries the alphabet had here -- 5, or 7 once `stalled` brings in [`ESCAPE`].
    arms: usize,
}

/// What one fate arm did, held rather than printed where it was made.
///
/// Collected for the reason [`Planner::print_children`] gives -- the decision block has to read
/// top to bottom -- and because a fate row names the macro the decision *took*, which is not
/// known until the answer exists.
struct FateArm {
    /// The macro this arm played, taken from the decision's own alphabet.
    name: &'static str,
    /// That macro's length, kept so the `trace` column covers the macro and nothing beyond it.
    frames: u64,
    cont: Continuation,
    /// The machine frame the arm restored. Equal to the decision frame by construction, and
    /// printed anyway: that equality *is* half of P0, and an instrument which assumed it could
    /// not report the frame where it turned out to be false.
    t0: u64,
    /// Frames actually simulated -- [`FATE_WINDOW`] unless a close fired first.
    ran: u64,
    /// `died` / `travel` / `new level` / `end game` / `survived` / `sim error`.
    end: &'static str,
    /// The absolute frame the death began on, or `None`. This is a death's identity: FORK-01
    /// counts identities, not rows, because a spiral re-decides one death every twelve frames.
    die: Option<u64>,
    /// Lives at the close.
    life: u8,
    /// Absolute X at frame +240 and at the close. [`FATE_SPLIT`] is the horizon a sceptic has
    /// already seen censor a table; the close is what an arm that died early has to report.
    x240: u16,
    x600: u16,
    /// His absolute X on every frame the arm ran, from `f + 1`. `dx1` and `trace` are both read
    /// out of this, and it is what makes P0 possible at all.
    xs: Vec<u16>,
}

impl FateArm {
    /// Whether this arm's window was ended by the level rather than by a life: neither dead nor
    /// safe, and out of its pair.
    fn exited(&self) -> bool {
        matches!(self.end, "travel" | "new level" | "end game")
    }

    /// The first window frame where this arm's X has come apart from `mate`'s by more than one
    /// pixel, as an absolute frame.
    ///
    /// More than one pixel rather than more than zero, because a body on a lift or mid-air reads
    /// a pixel apart often enough that a strict test would report a split every few frames; what
    /// P0 wants is the frame where two runs are about *different things*, not the frame where two
    /// integers first differ. `None` means the common prefix agreed, which is also what the
    /// chosen arm itself reports.
    fn split_from(&self, frame: u64, mate: &Self) -> Option<u64> {
        (0..self.xs.len().min(mate.xs.len()))
            .find(|&at| (i32::from(self.xs[at]) - i32::from(mate.xs[at])).abs() > 1)
            .map(|at| frame + at as u64 + 1)
    }

    /// One `fate` row.
    ///
    /// Printed after the `chose` line and never inside the expansion loop, for the same reason
    /// [`Planner::print_children`] prints after the decision: these belong under it, as an
    /// appendix a reader can strip. `mate` is the arm that played the macro the leg committed to
    /// *with this arm's own continuation*, because under `--fate both` the committed macro has
    /// two arms and each reproduces the leg's frames for as long as the macro lasts -- which is
    /// exactly the span P0 compares.
    fn line(&self, frame: u64, at: &FateFrame, chosen: &str, mate: Option<&Self>) -> String {
        let hash = format!("{:016x}", at.hash);
        let die = self.die.map_or("-".to_owned(), |on| format!("f{on}"));
        let dx1 = mate
            .and_then(|mate| self.split_from(frame, mate))
            .map_or("-".to_owned(), |on| on.to_string());
        let mut row = format!(
            "  fate f{frame} h{hash} x{x} lvl {world}-{level} arms {arms} chosen {chosen} \
             cont {cont} t0 {} ran {} end {end} die {die} life {life} x240 {x240} x600 {x600} \
             dx1 {dx1}",
            self.t0,
            self.ran,
            x = at.x,
            world = at.world,
            level = at.level,
            arms = at.arms,
            cont = self.cont.word(),
            end = self.end,
            life = self.life,
            x240 = self.x240,
            x600 = self.x600,
        );
        if self.name == chosen {
            let reach = self.frames.min(FATE_TRACE) as usize;
            let trace: Vec<String> = self
                .xs
                .iter()
                .take(reach)
                .map(ToString::to_string)
                .collect();
            row.push_str(&format!(" trace {}:{}", reach, trace.join(",")));
        }
        row
    }
}

/// A tied decision's fate rows together with the frame they were taken from.
struct FateTie {
    at: FateFrame,
    arms: Vec<FateArm>,
}

#[derive(Clone, Copy, Default, Debug)]
struct Doom {
    /// Leaves with more frames off the ground than [`LONG_AIR_FRAMES`].
    clock: usize,
    /// Leaves whose own reading had put his feet below every row the field holds.
    depth: usize,
    /// Leaves the two clocks above agreed are a body on his way to nothing.
    both: usize,
    /// Leaves over the air clock whose own motion says terminal speed, and that the game has
    /// not already ended. Counted with the clock on purpose, because that is where the arm
    /// reads it, and the pairing is worth saying out loud before anybody hopes something from
    /// it: inside `clock && (deep || fast)` the `fast` term can never **add** a doom, only
    /// decline to be the one that releases. The early warning this reading is physically able
    /// to give — it arms about eight frames into a fall, where the clock waits for 52 and the
    /// depth waits for row 28 — belongs to a different shape, `lost = died || deep || fast`
    /// with the clock dropped, which is strictly earlier on a fall and silent on a swim and
    /// has never been measured. This column is the census that would price that shape.
    fast: usize,
    /// Leaves the [`Planner::fall_clock`] arm would **stop** charging: over the clock, neither
    /// below the field nor moving fast. Counted on the unarmed run as well as the armed one,
    /// because that is the population the arm exists to release — every macro of every decision
    /// in 2-2 and 7-2 — and a number that is only computed when it is already in force cannot
    /// tell a fix from a guess.
    released: usize,
}

impl Doom {
    /// Count one leaf. Takes it whole and reads nothing it has already been moved out
    /// of, so this has to be called before the leaf is taken apart to build a lead.
    fn note(&mut self, leaf: &Leaf) {
        let clock = leaf.air_frames > LONG_AIR_FRAMES;
        let deep = leaf.depth.is_below_the_field();
        let fast = leaf.depth.falls_fast();
        // A leaf the game already ended is not a leaf a clause could release, and it is not a
        // fall either clause could be early about: his feet arriving, or the game taking him
        // back, drops the depth reading, so a dead leaf reads `deep -` and would count as
        // "released" on the strength of a reading that stopped. It showed up on the first leg
        // this column ever ran: 2-2 at f1457, where all five macros printed `outcome died` and
        // the plain reading said the arm would free all five.
        let playable = leaf.outcome.is_none();
        self.clock += usize::from(clock);
        self.depth += usize::from(deep);
        self.both += usize::from(clock && deep);
        self.fast += usize::from(clock && fast && playable);
        self.released += usize::from(clock && !deep && !fast && playable);
    }
}

/// Print the alphabet as one decision saw it, then the answer.
///
/// `grounded` and `furthest` are both on every line because the gap between them is the
/// fall, and a row that prints one of them cannot tell a jump from a drop. There is no
/// settle column: the frames still owed before the feet resolve are not on the row, and
/// `air` is the number already spent off the ground, not that one. A zero `grounded`
/// prints as a dash, because no pixel was ever stood on and `0` is a coordinate.
///
/// The two are read off frames one apart, and that is worth knowing before a gap is read as
/// a fall: `furthest` is the score's own number and `rollout` folds in the frame it was
/// *handed* at the top of each iteration, while `grounded` folds in the frame the game
/// *produced*. A body still walking forward therefore prints a `grounded` one pixel ahead
/// of its `furthest` with nothing airborne anywhere in the path. The gap that means
/// something is the one measured in tens of pixels, which is what a jump leaves.
///
/// `deep` is the deepest feet row that candidate's own reading reached, and it is the
/// one number on the row that a frame cannot answer: `air` counts how long he has been
/// off the ground and `deep` says where he has got to in that time. Rows past 27 are
/// rows the decoded grid does not hold, so a number from 28 up is the field telling
/// nothing back, and [`smb_model::frame::BELOW_THE_FIELD_ROW`] is where that starts.
/// A dash means his body is the game's or his feet are down, and the reading is
/// tracking neither.
impl Planner {
    /// The root's children, one line each, and the decision's answer beneath them.
    ///
    /// A method and not a free function because the `cp` column has to know whether *this*
    /// run armed a band table, and that is a fact about the planner. It arrived as an extra
    /// argument first, and `clippy::too_many_arguments` was right to object: the argument
    /// the print wanted was the decision, so the answer arrives as one tuple now and the
    /// name of the chosen macro and the word `met` are read from it here rather than spelled
    /// out at the call.
    fn print_candidates(
        &self,
        frame: u64,
        at_x: u16,
        cands: &[Cand],
        answer: (i64, usize, bool),
        doom: Doom,
        fate: Option<&FateTie>,
    ) {
        let (value, fork, met) = answer;
        let chosen = self.first_action(fork);
        let source = if met { "met" } else { "best" };
        for cand in cands {
            println!("{}", self.cand_line(frame, at_x, cand, None));
        }
        // Both doom clocks for this decision, on their own line rather than on every cand
        // row: the number worth reading is the gap between them, and it belongs to the
        // decision rather than to one candidate. Printed at zero, because a clause that goes
        // quiet on zero cannot tell "neither fired" from "not counted".
        // `fast` and `released` are what the `fall_clock` arm would have done to this
        // decision, printed whether or not the arm is on: `fast` is the doom it would add and
        // `released` the doom it would take away. The run's footer keeps its three counts and
        // no more, because those footers are the rows every board on disk is compared row for
        // row against, and a footer is a comparable object only while nobody adds a column to
        // it.
        println!(
            "  doom f{frame}  clock {}  depth {}  both {}  fast {}  released {}",
            doom.clock, doom.depth, doom.both, doom.fast, doom.released,
        );

        // The answer's number and the best root number are the same only when the winning path
        // is one macro deep, and it usually is not: a decision is answered with the best *path*
        // it found, whose value belongs to that path's last frame. Counting root candidates
        // against the deeper number would print a plateau as zero ties, so both are on the row.
        match cands.iter().map(|cand| cand.value).max() {
            Some(best_root) => {
                let ties = cands.iter().filter(|cand| cand.value == best_root).count();
                println!(
                    "  chose f{frame} {chosen}  from {source}, tie broken on cost  \
                     answer {value}  best root {best_root}  {ties} of {} tie there",
                    cands.len(),
                );
            }
            None => {
                println!(
                    "  chose f{frame} {chosen}  from {source}  answer {value}  \
                     no root candidate"
                )
            }
        }
        // FORK-01, last, under the decision it belongs to: one row per arm. Each row is matched
        // with the arm that played the committed macro under *its own* continuation, because that
        // pair is what `dx1` measures and the two continuations are not comparable with each other.
        if let Some(tie) = fate {
            for arm in &tie.arms {
                let mate = tie
                    .arms
                    .iter()
                    .find(|other| other.name == chosen && other.cont == arm.cont);
                println!("{}", arm.line(frame, &tie.at, chosen, mate));
            }
        }
    }

    /// One candidate row.
    ///
    /// `parent` is `Some` for a frontier child, and that is the only difference between the
    /// two tables this prints: the same columns in the same order, so a `stand` leaf and the
    /// `stand` leaf's own five children read against each other without learning a second
    /// column set -- which is the point of CHILDREN-01, and it is why `deep` and `own` are on
    /// the child rows for free rather than being asked for twice.
    ///
    /// The two trailing columns are each appended only when their own probe ran: `gap` under
    /// `--gapprint`, `parent` under `--candidates`. That is what keeps a run which asked for
    /// neither byte-identical to the run that predates them, the invariant the PRINT-01 legs
    /// exist to check.
    fn cand_line(&self, frame: u64, at_x: u16, cand: &Cand, parent: Option<&str>) -> String {
        format!(
            "  cand f{frame} x{at_x} {:9} cost {:3} frames {:3} grounded {:>4} furthest \
             {:>4} air {:>2} own {:3} outcome {:9} value {} deep {}{}{}{}{}",
            cand.name,
            cand.cost,
            cand.frames,
            if cand.grounded_x == 0 {
                "-".to_owned()
            } else {
                cand.grounded_x.to_string()
            },
            cand.furthest_x,
            cand.air_frames,
            if cand.owned { "yes" } else { "no" },
            outcome_word(cand.outcome),
            cand.value,
            match cand.deepest_row {
                Some(row) => row.to_string(),
                None => "-".to_owned(),
            },
            // `cp` is the band mask this candidate earned -- bit 0 is this level's first
            // check, so `cp 11` is the first two bands of 7-4's first room. An armed run
            // gets the column even in a level that arms nothing, and there it reads
            // `cp 0`, because "no bands here" and "never asked" are two different
            // sentences and a column that goes quiet cannot tell them apart.
            if self.band_table.is_some() {
                format!(" cp {:b}", cand.bands)
            } else {
                String::new()
            },
            // The `gap` column, and why four fields and not one verdict: a small `n` with
            // `v0` (a hole, no far edge in the picture) and a small `n` with `v1` whose `f`
            // sits inside a jump are opposite situations, and only the second is something a
            // crossing rule can act on. `gap none` still prints `h`, because "no missing cell
            // in the twenty-four columns" and "carrying nothing" are two sentences.
            match cand.seen {
                None => String::new(),
                Some(seen) => match seen.gap {
                    Some((near, far, visible)) => format!(
                        " gap n{near} f{far} v{} h{}",
                        u8::from(visible),
                        u8::from(seen.carried)
                    ),
                    None => format!(" gap none h{}", u8::from(seen.carried)),
                },
            },
            match parent {
                Some(name) => format!(" parent {name}"),
                None => String::new(),
            },
            // Last, so every column a leg on disk already printed keeps its place. The two
            // numbers read as "this same leaf, from its own checkpoint, run out to N frames
            // with nothing pressed, and this is what it came to". Where the horizon was reached
            // early -- the game took the controller back -- N is the frame it took it back,
            // which is the difference between a tie the world resolved and a tie the game ended.
            match cand.pad {
                None => String::new(),
                Some((frames, value)) => format!(" pad {frames} {value}"),
            },
        )
    }

    /// PAD-01: run each leaf of a tied root out to the group's longest leaf with nothing
    /// pressed, and say what it is worth there.
    ///
    /// One entry per leaf in alphabet order: `Some((frames, value))` for a leaf that shared the
    /// decision's top value, `None` for every other leaf, and all `None` when the decision is
    /// not a tie. The group's own longest leaf is *not* rolled out -- it is already at the
    /// horizon -- and it prints its own value, which makes the column its own control: a leaf
    /// that needed no padding reads exactly like the row above it.
    ///
    /// Three things this deliberately does not do. It does not touch `self` beyond reading the
    /// flags, so no counter, no `best`, no `seen` entry and no doom note moves, and the frames
    /// it spends are charged to no budget: the pick is the pick it would have been, and `--pad`
    /// off against on is a byte-for-byte test on the frame lines. It does not hold the macro's
    /// last intent, for the reason in [`Planner::pad`]. And it does not widen anything's horizon:
    /// a pad ends early whenever the game takes the controller back, because a leaf the game is
    /// carrying has no further frames of its own to read.
    fn pad_tied_leaves(
        &self,
        sim: &NesMachine,
        leaves: &[Leaf],
        worths: &[i64],
        stalled: bool,
        band_table: &'static [Checkpoint],
        started_at: (u8, u8),
    ) -> Vec<Option<(u64, i64)>> {
        let Some(top) = worths.iter().max().copied() else {
            return Vec::new();
        };
        let tied: Vec<bool> = worths.iter().map(|worth| *worth == top).collect();
        if tied.iter().filter(|one| **one).count() < 2 {
            return vec![None; leaves.len()];
        }
        let horizon = leaves.iter().map(|leaf| leaf.frames).max().unwrap_or(0);
        leaves
            .iter()
            .enumerate()
            .map(|(index, leaf)| {
                if !tied[index] {
                    return None;
                }
                if leaf.frames >= horizon {
                    return Some((leaf.cost, worths[index]));
                }
                let parent = lead_from_leaf(leaf.clone(), worths[index], 0, 0);
                let mut branch = sim.clone();
                if branch.restore(&leaf.checkpoint).is_err() {
                    return None;
                }
                rollout(
                    &mut branch,
                    &parent,
                    &PAD,
                    self.objective,
                    self.stall_frames,
                    band_table,
                    started_at,
                    self.settle_feet,
                    self.coast,
                    false,
                    Some(horizon - leaf.frames),
                )
                // A pad that could not run prints nothing rather than a zero: a zero is a
                // value, and this row would be read as one.
                .ok()
                .map(|pad| (pad.cost, pad.value(stalled, self.fall_clock)))
            })
            .collect()
    }

    /// FORK-01: at a tied root, play every entry of the alphabet from the **decision frame** and
    /// say what came of each.
    ///
    /// The pad asks what a leaf becomes if you keep running *it*. The fork asks what each answer
    /// was, from one state, over a window three times longer than a leaf can reach. Two differences
    /// follow from that question, and both of them are the design.
    ///
    /// **Every arm restarts from the root lead's checkpoint**, not from its own leaf's. Leaf
    /// checkpoints sit at a different frame per arm -- `stand` 12, `run` and `walk` 24, `hop` 31,
    /// `long-jump` 52, then a settle of up to [`SETTLE_FRAMES`] -- so a window measured from each
    /// leaf's end measures a different interval per arm, and the frames in between are precisely
    /// the treatment under test: a pit that arrives inside those 40 frames convicts the wrong
    /// macro. A leaf can also end on a frame where the game has taken the controller back, which is
    /// the class `67d42d52` fixed, and anchoring an experiment there makes its starting condition
    /// depend on which macro happened to be running. The root checkpoint is the one state every
    /// root child started from, taken by `live.checkpoint()` on the frame the decision was taken on,
    /// and each row prints its frame id and its hash so the claim is checkable rather than assumed.
    /// It buys the free self-test as well: the drive loop replays the committed macro's own latch
    /// values after a decision, so the chosen arm's first frames must equal the leg's own frame
    /// lines -- up to the frame the lip takes the controller back, which is a separate count in the
    /// footer and not a broken instrument.
    ///
    /// **The macro's own frames are inside the window**, played one latch value at a time. None of
    /// [`rollout`]'s break rules apply: a rollout ends a leaf at a footfall inside a macro under
    /// some arms and not others, and a program that starts differently per arm is not the same
    /// program. The window likewise does not stop when the game takes the controller back, because
    /// a pipe travel closing as `travel` and a level load closing as `new level` is the news, while
    /// a settle break would end the arm wherever whichever macro happened to be running left it.
    ///
    /// Nothing here is an input. No value, no `Leaf`, no `Outcome` and no `Objective` arrives, no
    /// counter, `best`, `seen` entry or doom note moves, and the frames are charged to no budget --
    /// [`FateCensus::frames_sim`] prints the bill instead. That is what makes `--fate` a print flag,
    /// and what makes the identity legs a stop condition rather than a nicety.
    fn fate_tied_leaves(
        &self,
        sim: &NesMachine,
        root: &Lead,
        alphabet: &[&'static MacroAction],
        worths: &[i64],
    ) -> (Vec<FateArm>, FateCensus) {
        let mut census = FateCensus::default();
        let conts = self.fate.continuations();
        let Some(top) = worths.iter().max().copied() else {
            census.no_tie += 1;
            return (Vec::new(), census);
        };
        if worths.iter().filter(|worth| **worth == top).count() < 2 {
            census.no_tie += 1;
            return (Vec::new(), census);
        }
        // A frame the game owns is not a decision, and [`Planner::search`] refuses one before it
        // ever gets here -- `opened.is_in_control` is the second thing it tests -- so every arm
        // starts on a frame with a controller to press. `probe_stop` refuses on the same condition
        // and for the same reason: on a load frame every combination "enters travel", and a survey
        // that believed that would find a pipe mouth in every level it never reached.
        let mut rows: Vec<FateArm> = Vec::with_capacity(alphabet.len() * conts.len());
        for &action in alphabet {
            for &cont in conts {
                let mut branch = sim.clone();
                if branch.restore(&root.checkpoint).is_err() {
                    census.restore_failed += 1;
                    continue;
                }
                // Read off the restored machine rather than off the checkpoint, so a restore that
                // failed to move the picture would show up as `t0` disagreeing with `f` instead of
                // being asserted away.
                let t0 = branch.ppu().frame_id();
                let start = read_state(&branch);
                let mut ran = 0u64;
                let mut end = "survived";
                let mut die: Option<u64> = None;
                let mut x240: Option<u16> = None;
                let mut last = start;
                let mut was_dying = start.is_dying();
                let mut xs: Vec<u16> = Vec::with_capacity(FATE_WINDOW as usize);
                for step in 0..FATE_WINDOW {
                    let buttons = if step < action.frames {
                        (action.buttons)(step)
                    } else {
                        cont.buttons()
                    };
                    if branch
                        .run_frame([buttons, ControllerButtons::NONE])
                        .is_err()
                    {
                        end = "sim error";
                        census.sim_error += 1;
                        break;
                    }
                    ran += 1;
                    let now = read_state(&branch);
                    xs.push(now.absolute_x);
                    if ran == FATE_SPLIT {
                        x240 = Some(now.absolute_x);
                    }
                    // The close is decided before anything else is taken from the frame, in
                    // `probe_stop`'s order: the frame a window ends on already reports a pixel and
                    // a life the window does not own, and a window that sampled first charges the
                    // arm with ground it never stood on. A lost life closes as a death even where
                    // the dying state itself was never sampled -- `rollout` has treated the two as
                    // one since the leaf census needed a death to be a death -- and the frame is
                    // recorded either way, because the onset, not the row, is a death's identity.
                    let dying = now.is_dying() && !was_dying;
                    was_dying = now.is_dying();
                    let close = if dying || now.lives < start.lives {
                        die = Some(branch.ppu().frame_id());
                        "died"
                    } else if now.player_state == STATE_TRAVEL {
                        "travel"
                    } else if now.game_mode == MODE_END_GAME {
                        "end game"
                    } else if (now.world, now.level) != (start.world, start.level) {
                        "new level"
                    } else {
                        last = now;
                        continue;
                    };
                    end = close;
                    last = now;
                    break;
                }
                let close_x = last.absolute_x;
                census.arms += 1;
                census.frames_sim += ran;
                let arm = FateArm {
                    name: action.name,
                    frames: action.frames,
                    cont,
                    t0,
                    ran,
                    end,
                    die,
                    life: last.lives,
                    x240: x240.unwrap_or(close_x),
                    x600: close_x,
                    xs,
                };
                if arm.exited() {
                    census.exited += 1;
                }
                rows.push(arm);
            }
        }
        census.frames = 1;
        census.all_exited = u64::from(!rows.is_empty() && rows.iter().all(FateArm::exited));
        (rows, census)
    }

    /// The frontier's children, after the decision that generated them.
    ///
    /// Printed after the `chose` line and not inside the expansion loop, which is the only
    /// reason they read as an appendix to a decision rather than interleaved with it. A
    /// decision that expanded one node prints none of these, and that is an answer and not a
    /// missing print.
    fn print_children(&self, frame: u64, at_x: u16, deep: &[(&'static str, Cand)]) {
        for (parent, cand) in deep {
            println!("{}", self.cand_line(frame, at_x, cand, Some(parent)));
        }
    }
}

/// The pad's program: no frames and nothing pressed.
///
/// [`rollout`] needs a `MacroAction`, and the honest description of a pad is a program that
/// asks for nothing, so this is that: zero frames, and a button function that has never
/// pressed anything at any frame index. With [`rollout`]'s `pad_to` set it is the *horizon*
/// that ends the run, and every frame it runs releases the controller.
static PAD: MacroAction = MacroAction {
    name: "pad",
    frames: 0,
    buttons: |_| ControllerButtons::NONE,
};

/// The lead a finished leaf stands on: every reading the search carries forward, copied out
/// of the leaf that just ended.
///
/// The frontier needs this to descend, and [`Planner::pad_tied_leaves`] needs it to ask what
/// a leaf is worth *further along itself*. Two copies of that field list is how one of them
/// quietly stops matching the other, so there is one function and both callers use it.
fn lead_from_leaf(leaf: Leaf, value: i64, order: usize, fork: usize) -> Lead {
    Lead {
        value,
        order,
        cost: leaf.cost,
        checkpoint: leaf.checkpoint,
        x: leaf.x,
        furthest_x: leaf.furthest_x,
        back_x: leaf.back_x,
        no_progress_for: leaf.no_progress_for,
        air_frames: leaf.air_frames,
        depth: leaf.depth,
        grounded_x: leaf.grounded_x,
        bands: leaf.bands,
        lives: leaf.lives,
        fork,
        met: false,
    }
}

/// Run one macro from the simulation machine's current state.
///
/// A free function rather than a method because the machine it rolls out on is a field of
/// [`Planner`] and the counters that decide the next macro are others; the borrow checker
/// is the one that made this a function, and the honest description of what it does is
/// unchanged by that.
///
/// The checks are the gym's loop in the gym's order, minus the ledger and minus the
/// picture: see the module comment for why that is a decision procedure and not a second
/// verdict.
//
// Ten arguments, and `clippy::too_many_arguments` has been tripped since the eighth one
// (`settle_feet`) arrived and the ninth (`coast`) kept it tripped: every one of the first
// nine is a rule the leaf is read under, and they all arrive from the same [`Planner`].
// The tenth, `probe`, is the exception and says so -- it is not a rule but a read that only
// a print wants, and it arrives from `--gapprint` rather than from `--candidates`, so a run
// that prints the candidate table alone pays no picture snapshot.
// The alternative -- a struct of leaf rules -- would move
// every arm's flag at once, which is the opposite of what an arm that must be inert when off
// is for. Other crates in this workspace take the same line (see
// `crates/engine-client/src/host.rs:1150`).
#[allow(clippy::too_many_arguments)]
fn rollout(
    sim: &mut NesMachine,
    parent: &Lead,
    action: &'static MacroAction,
    objective: Objective,
    stall_frames: u64,
    band_table: &[Checkpoint],
    started_at: (u8, u8),
    settle_feet: bool,
    coast: bool,
    probe: bool,
    pad_to: Option<u64>,
) -> Result<Leaf, GymError> {
    let mut cost = 0u64;
    let mut furthest = parent.furthest_x;
    let mut back = parent.back_x;
    let mut no_progress_for = parent.no_progress_for;
    let mut air = parent.air_frames;
    // His depth, inherited for the same reason the clock is: this rollout starts on
    // the frame the lead stands on, and if that frame is mid-fall then the fall is
    // this path's fall. A `Depth::default()` here would report the deepest point of a
    // body already two hundred frames down as wherever this frame's byte happens to
    // read, which is the mistake [`Footing`] exists to prevent one level up.
    let mut depth = parent.depth;
    let mut grounded = parent.grounded_x;
    let mut scored = parent.bands;
    let mut x = parent.x;
    let mut lives = parent.lives;
    // The frame the rollout last saw the game produce. A rollout that breaks on its first
    // iteration never ran a frame, so this starts as the frame it was handed, which is
    // exactly where the machine still stands.
    let mut end = read_state(sim);
    let mut outcome = None;
    let mut met = false;
    // The macro's frames, then [`SETTLE_FRAMES`] more for as long as the game still owns him
    // with his feet off the floor. `frame_in_action` stops advancing at the macro's last
    // frame, so by default a settle frame is the macro's final intent continued -- RIGHT and B
    // for a jump, everything released for a brake -- rather than a sixth button nobody chose.
    // With [`Planner::coast`] the continuation is *nothing*: a settle frame releases the
    // controller, so a leaf reads as where the action leaves him rather than where it leaves
    // him if he never lets go. A macro that ended early, on a footfall or an outcome or the
    // objective, never reaches the settle: `step` stops short of `action.frames`, and its leaf
    // was already read at a resolved frame.
    // Saturating rather than `- 1`: no macro in the alphabet is zero frames long, and a
    // zero-length one should read as "nothing to hold", not panic inside a rollout.
    let macro_last = action.frames.saturating_sub(1);
    // A pad runs to a frame count and not to a settle. Every other caller asks this loop to
    // play the macro and then hold as long as the game still owns him with his feet off the
    // floor; a pad asks for a horizon, so the loop stops there and nowhere else, and the two
    // break rules below that end a *settled* leaf are switched off -- an airborne pad that
    // lands part way along is exactly the news the tie was too short to carry.
    let run_to = pad_to.map_or(action.frames + SETTLE_FRAMES, |to| to.max(action.frames));
    // His X at the previous settle frame, for the rest break below. `None` until the first
    // settle frame has been read, so a leaf cannot break on its first settle frame for want of
    // anything to compare against.
    let mut settle_x: Option<u16> = None;
    for step in 0..run_to {
        let settle_frame = step > macro_last;
        // The rest break, and the reason a coasting leaf stays cheap. A body that is in
        // control, standing, and at the pixel it held on the previous settle frame has
        // answered the question: the controller is released, so every further settle frame
        // would cost a simulation to print the same number again. Tested only past the
        // macro's own frames, so a macro whose own program holds him still -- a brake, a wait
        // -- runs its full length before anything is concluded about rest.
        let at_rest = pad_to.is_none()
            && coast
            && settle_frame
            && end.is_in_control()
            && end.is_grounded()
            && settle_x == Some(end.absolute_x);
        // What ends a leaf early. By default: his feet are down, so this macro has answered
        // the question it was asked. With [`Planner::settle_feet`] the only thing that ends a
        // grounded leaf is the game taking the controller back -- the same courtesy the
        // airborne leaf is already shown, read at the other end of the body. `coast` adds a
        // second way for a settle to be finished, and nothing else in this loop moves when
        // `coast` is false.
        let settled =
            !end.is_in_control() || (end.is_grounded() && !(settle_feet || pad_to.is_some()));
        if (settled || at_rest) && settle_frame {
            // A settle frame ends the leaf, and until now it ended it silently. What it
            // must not do is end it *peacefully*: `is_in_control` is false for every
            // player state but `$08`, the two deaths included, so "the game has taken the
            // controller back" is equally true on the frame he died -- and this break was
            // the first thing the loop tested, ahead of the death test below. A death
            // landing on a settle frame left `outcome` empty, which prints as `outcome -`,
            // and the leaf was scored alive.
            //
            // The witness is 8-3 at absolute frame 1 485. `run` (24 frames) and
            // `long-jump` (46 plus recovery) both stopped having simulated 25 frames, so
            // both ended on the same machine frame -- the one where the game took him back
            // -- and the two leaves disagreed about whether he was alive: the jump called
            // it `died`, because its own program still owned that frame, and the run
            // called it nothing, because it had let go. The run won the decision with the
            // highest value in the table, and the leg died at that pixel two decisions
            // later. Whether a rollout sees a death should not depend on which macro
            // happened to be running when it arrived, so the settle frame now answers the
            // same question the loop asks its own frames. `owned` keeps reporting the
            // state byte it always reported, which is a statement about control, not about
            // survival.
            //
            // Deliberately narrow. `objective.held` and `MODE_END_GAME` are still tested
            // after this break, so a macro that reaches its goal or the end of the game on
            // its last frame still loses the credit for it -- the same shape of bug, and
            // unmeasured: no transcript in the corpus shows one yet. It stays out of a
            // change that has a witness.
            if end.is_dying() {
                outcome = Some(Outcome::Died);
            }
            break;
        }
        if settle_frame {
            settle_x = Some(end.absolute_x);
        }
        let frame_in_action = step.min(macro_last);
        let state = read_state(sim);
        if objective.held(&state, started_at) {
            met = true;
            break;
        }
        if state.game_mode == MODE_END_GAME {
            outcome = Some(Outcome::GameOver);
            break;
        }
        if state.lives < lives || state.is_dying() {
            outcome = Some(Outcome::Died);
            break;
        }
        if state.absolute_x > furthest {
            furthest = state.absolute_x;
            no_progress_for = 0;
        } else {
            no_progress_for += 1;
            if no_progress_for >= stall_frames {
                outcome = Some(Outcome::Stuck);
                break;
            }
        }
        // A settle frame under `coast` lets go; every other frame plays the program. The
        // release is also what a settle *looks like* to the leaf's own value function: the
        // buttons a leaf ends on are no longer the buttons a macro ended on.
        let buttons = if (coast || pad_to.is_some()) && settle_frame {
            ControllerButtons::NONE
        } else {
            (action.buttons)(frame_in_action)
        };
        sim.run_frame([buttons, ControllerButtons::NONE])?;
        cost += 1;
        let produced = read_state(sim);

        // Read on the frame the game produced, one for one, in order. This is the only
        // place in the search where a fall is *seen* rather than inferred: every
        // simulation frame a rollout runs passes through here, including the frames a
        // settle adds after the program runs out, which are exactly the frames a pit
        // is decided on.
        depth.observe(&produced);
        // The checkpoint read, on the same frame the depth reading uses. Two bytes decide
        // it -- `$00CE` and `$001D`, both in `produced` -- plus the X window the check fires
        // in, which is where the head-lead measurement of SMB-294 stands in for the loader
        // head we do not model: [`Checkpoint::observed_band`] spans the thirteen pixels
        // between the two measured leads (253 - 240) against the two hundred and three
        // SMB-293 had to allow. The window errs in *both* directions, not one: a body that
        // dawdles widens the true window and cannot widen this one, which loses a pass the
        // cartridge granted, and a window widened to the west lead can sit west of the frame
        // the checker acts on and bank a pass it refused. SMB-296 has both with X numbers, and
        // the disagreement in it is the reason the next entry reads the checker's own gate
        // (`$0745 != 0 && $0726 == 0`) off the rollout frame instead of guessing this window.
        //
        // [`Bands::fold`] is per frame and sticky, which is the whole law of `$C0F2`: the
        // checker samples one frame in that window and no rollout can say which, so a band
        // with an airborne frame in it is a band this path did not cross. No-op per frame
        // when the table is empty, which is every level but 4-4, 7-4 and 8-4.
        scored = scored.fold(
            band_table,
            produced.absolute_x,
            produced.screen_y,
            produced.float_state,
        );
        // The envelope's clock, and the only fall this rollout can see. Read off the frame
        // the game produced rather than the one it was handed, because the leaf's ending is
        // the last frame it ran and not the one before it.
        //
        // A frame the game keeps for itself neither ages this clock nor resets it, and that
        // is the whole of a fix that used to be missing. `is_grounded()` reads the game's
        // own normal-play state, so every frame of a pipe travel, a flagpole slide and a
        // level load used to count as airborne, and `LONG_AIR_FRAMES` is fifty-two: the
        // search priced the way out of a level as a fall into a pit, on every level, before
        // it could ever reach the end. SMB-040 measured it on the mouth at absolute X 2 656
        // in 1-2, where the probe's two surviving rows enter travel on frame 170 and 187 and
        // no leaf that gets that far could be worth anything but `LOST`.
        //
        // Freezing rather than resetting is deliberate. A body that fell for forty frames
        // and was then taken by the game has still fallen for forty frames, and the clock is
        // a statement about the physics the game was running, not about the last thing the
        // reader happened to see. A pit fall still ages, because a pit fall happens entirely
        // inside normal play — which is the only reason `LONG_AIR_FRAMES` can price one.
        // The frame the game produced ended this macro or it did not, and only a footfall
        // in the settle ends it. `air` is the *path's* clock, inherited from the lead above,
        // so `air > 0` here means this body was in the air on the frame before this one and
        // is not in it now: his feet have just arrived somewhere, which is the moment the
        // game has resolved what the last macro did to him.
        //
        // `step >= action.frames` is the whole of the difference between a cut that works
        // and one that cost ten of thirty-two starts. Inside the macro's own frames the
        // program is what he chose, and a leaf that stopped at the first footfall was no
        // longer that program: it was however long it took him to land from wherever the
        // decision found him in the air, measured at four to eight frames for all five
        // entries at absolute X 882 in 1-2 and two frames for all five at absolute X 293.
        // A footfall still zeroes the clock inside a macro, because the landing happened; it
        // simply does not end a program that has frames left to run.
        let mut footfall = false;
        if produced.is_in_control() {
            if produced.is_grounded() {
                footfall = air > 0 && step >= action.frames;
                air = 0;
                // The credit a leaf that never gets back down is paid. `max`, not
                // assign: a path that stood further along before this macro started
                // keeps the pixel it earned, which is what makes a macro that never
                // lands read the lead's footing rather than nothing.
                grounded = grounded.max(produced.absolute_x);
            } else {
                air += 1;
            }
        }
        x = produced.absolute_x;
        back = back.min(produced.absolute_x);
        lives = produced.lives;
        end = produced;
        if footfall {
            break;
        }
    }
    // What the frame this leaf ends on could see. `end` is that frame's state and the
    // machine has not moved since it was produced, so this is a reading of the leaf and not
    // of wherever the branch got to afterwards. One snapshot and four peeks, on the last
    // frame only, and only when a print is waiting for the answer.
    let seen = probe.then(|| {
        let frame = snapshot(&*sim);
        let origin_x = scroll_x(&frame);
        let (_column, row) = player_tile(&end, origin_x);
        Seen {
            gap: gap_ahead(&frame, origin_x, end.absolute_x, row, GAP_PROBE_COLUMNS).map(|gap| {
                (
                    i32::from(gap.near_x) - i32::from(end.absolute_x),
                    i32::from(gap.far_x) - i32::from(end.absolute_x),
                    gap.far_edge_seen,
                )
            }),
            carried: carried_by_slot_on(&*sim).is_some(),
        }
    });
    Ok(Leaf {
        seen,
        checkpoint: sim.checkpoint(),
        key: transposition_key(&end),
        outcome,
        met,
        cost: parent.cost + cost,
        frames: cost,
        furthest_x: furthest,
        x,
        back_x: back,
        no_progress_for,
        air_frames: air,
        depth,
        grounded_x: grounded,
        bands: scored,
        owned: end.is_in_control(),
        lives,
    })
}

/// The planner's cheap transposition key: the body and the level it is in.
///
/// Deliberately narrower than [`crate::search`]'s, which also feeds in the enemies on
/// screen, for a reason of cost rather than indifference: it is computed once per node on
/// a frontier of a few hundred. **The sentence that used to defend that here is false, and
/// one frame of the 1-2 tape disproves it.** It claimed two paths ending on the same body
/// at the same pixel cannot differ in where the animals are, because an animal that reached
/// him would already have ended the path. On frame 748 of 1-2 the five candidates came back
/// four, eight, eight, four and six frames long, three of them `outcome died`, and nothing
/// about the animal that decided that is in the state a leaf is priced on, in this key, or
/// anywhere in [`SmbState`], which carries no enemy field. Enemies are not missing from the
/// search: the rollout is the real console, so an animal kills him inside it like any other
/// cause. What is missing is that a koopa twenty pixels ahead and a koopa ninety ahead share
/// this key and share a value, so a corridor he has been allowed to walk and one he has not
/// are the same node to prune against. [`crate::policy::run_right_buttons`], the reflex this
/// planner replaced, does read [`SmbState::enemies`]: on this point the search is blinder
/// than the thing it superseded. Whether the pruning in fact fires on pairs of nodes that
/// differ only in where the animals stand is not measured, and that counter is the
/// instrument owed here.
fn transposition_key(state: &SmbState) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut feed = |byte: u8| {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    };
    for byte in [
        state.absolute_x.to_le_bytes()[0],
        state.absolute_x.to_le_bytes()[1],
        state.screen_y,
        state.h_speed.to_le_bytes()[0],
        state.v_speed.to_le_bytes()[0],
        state.player_state,
        state.float_state,
        state.powerup,
        state.world,
        state.level,
        state.lives,
    ] {
        feed(byte);
    }
    hash
}

/// A bot that asks [`Planner`] what to press, one macro at a time.
///
/// It is a [`Bot`] and not a driver with its own loop so that the run it drives is scored
/// by the harness that scores the other two players. It keeps a [`BaseBot`] underneath for
/// the same reason [`crate::search::ProgramBot`] does: the refusals a verdict prints and
/// the ledger a film paints belong to the run, whether or not the player used them to
/// decide anything.
///
/// A macro is committed for its whole length. Re-deciding every frame would be a better
/// bot and cost a search per frame; re-deciding at a macro boundary is the point where the
/// committed thing is still the measured envelope the library names.
pub struct PlannerBot {
    base: BaseBot,
    planner: Planner,
    started_at: Option<(u8, u8)>,
    /// The buttons of the macro being played, in order. Empty means the next frame is a
    /// decision.
    queue: VecDeque<ControllerButtons>,
    asked: Option<Motion>,
    /// The macro being played, for a transcript that wants a name beside a frame.
    playing: Option<&'static MacroAction>,
    decisions: usize,
    /// The last decision made, for `--trace`.
    last: Option<Decision>,
    /// Why planning stopped working, if it ever did. A bot that silently fell back to
    /// holding right would be indistinguishable from a bot that chose to.
    failure: Option<String>,
    /// The absolute X of the previous frame the game had handed over, or `None` when the
    /// run has no comparable frame behind it — the first frame, a level change, or any of
    /// the frames the game keeps for itself.
    last_x: Option<u16>,
    /// The furthest pixel the run has stood on since the level it is in handed over.
    furthest_x: u16,
    /// The furthest pixel its feet have stood on, and the frames it has been off the
    /// ground for. Both are handed to every search as its [`Footing`]: a leaf is priced on
    /// them, and the frame a decision is taken on does not know either of them.
    stood_x: u16,
    live_air: u64,
    /// The third thing a frame does not know, kept for the same reason: his Y byte with
    /// the wraps carried over the frames the run has been off the ground for. Fed one
    /// frame at a time here so that a search opening mid-fall inherits the fall, and
    /// handed over with the two clocks because a reading that skips a frame cannot make
    /// the difference it is built out of.
    live_depth: Depth,
    /// Decisions taken on a frame with no ground under him. Printed, because a planner
    /// that decides in the air is deciding about a body the next frame will move somewhere
    /// its alphabet cannot follow, and the count is the size of that problem.
    decided_mid_air: u64,
    /// Frames the run has gone without a new absolute X, for [`RETREAT_AFTER`].
    no_progress_for: u64,
    /// The pixel a run in escape mode has to get back to before it stops being in escape
    /// mode. `None` when it is not in escape mode.
    escape_until_x: Option<u16>,
    /// Every macro this run has chosen, oldest first, each with the machine it was chosen
    /// from. Written whether the run was searching or obeying a record, because a record made
    /// from a replay has to describe the replay and not the record it was following.
    choices: Vec<crate::policy::Choice>,
    /// The record this run was told to follow. Empty means search, which is the default and
    /// the only mode a run that never asked has ever been in.
    record: Vec<crate::policy::Choice>,
    /// Decisions of the record this run has answered so far.
    record_at: usize,
    /// How often a replay re-searches a decision instead of trusting it. One is every.
    record_recheck: usize,
    /// Where a replay disagreed with its record, in the order it noticed.
    record_faults: Vec<String>,
    /// Frames on which this bot took the controller back from a macro it had already
    /// committed to, because the ground ran out inside it. Zero means every decision
    /// this run made was taken at a macro boundary, which is what it was before this
    /// existed.
    preemptions: u64,
}

impl PlannerBot {
    /// A planner bot over the objective and horizon named.
    pub fn new(base: BaseBot, planner: Planner) -> Self {
        Self {
            base,
            planner,
            started_at: None,
            queue: VecDeque::new(),
            asked: None,
            playing: None,
            decisions: 0,
            last: None,
            failure: None,
            last_x: None,
            furthest_x: 0,
            stood_x: 0,
            live_air: 0,
            live_depth: Depth::default(),
            decided_mid_air: 0,
            no_progress_for: 0,
            escape_until_x: None,
            choices: Vec::new(),
            record: Vec::new(),
            record_at: 0,
            record_recheck: 1,
            record_faults: Vec::new(),
            preemptions: 0,
        }
    }

    /// Decisions made so far, which is the number of searches this run paid for.
    pub fn decisions(&self) -> usize {
        self.decisions
    }

    /// How many of those decisions were taken mid-macro, before the macro already in
    /// the queue had spent its frames. See [`PlannerBot`]'s `preemptions` field.
    pub fn preemptions(&self) -> u64 {
        self.preemptions
    }

    /// Frames simulated in total, which is what the decisions cost.
    pub fn frames_simulated(&self) -> u64 {
        self.planner.frames_simulated()
    }

    /// The decision made for the macro being played, for a transcript.
    pub fn last_decision(&self) -> Option<&Decision> {
        self.last.as_ref()
    }

    /// The macro being played right now.
    pub fn playing(&self) -> Option<&'static MacroAction> {
        self.playing
    }

    /// Why planning stopped, if it did.
    pub fn failure(&self) -> Option<&str> {
        self.failure.as_deref()
    }

    /// The level the run's objective is anchored to, as the two bytes the game compares.
    ///
    /// `None` until the first frame has been read. A test asks for this because the failure
    /// it exists against is invisible from outside a run: an objective left pointing at a
    /// level the run has already finished keeps working perfectly, it is simply satisfied by
    /// every frame of every level after it, and no verdict a harness prints says so.
    pub fn objective_anchor(&self) -> Option<(u8, u8)> {
        self.started_at
    }

    /// Choose the next macro, or take it off the record this run was told to follow.
    ///
    /// Three modes share this function on purpose, so that the fast one cannot drift away
    /// from the slow one the way a second harness always drifts away from the first. With
    /// no record this searches, which is what a planner is. With a record and an interval of
    /// one it searches *every* decision and only compares, so the run it drives is exactly
    /// the run an ordinary planner would have driven and the record is a claim being tested
    /// rather than obeyed. With a wider interval it obeys the record and pays for the
    /// obedience with the one check that is affordable on every decision: the machine's
    /// own hash. Landing on the hash the record lists is what makes a listed choice
    /// still mean the thing it meant when it was made, and it is not the same guarantee as
    /// re-searching, which is why both are reported and neither is silent.
    fn decide(&mut self, machine: &NesMachine, started_at: (u8, u8)) {
        let stalled = self.escape_until_x.is_some();
        let here = machine.state_hash().value;
        // Where the decision is being taken, kept beside the machine's fingerprint so a
        // disagreement can be read rather than reconstructed. The frame is the picture's
        // own count, which is the number every line this harness prints already uses.
        //
        // `in_the_air` asks for the game's own normal play as well as for his feet, because
        // the first version asked only for the feet and printed an impossibility: 7-1 came
        // back with "900 taken in the air" beside "27 decisions". `is_grounded()` is false
        // for every frame of a travel walk, a pipe and a death, and this function is called
        // on every one of those frames — the queue runs empty, [`Planner::choose`] declines
        // the frame, and no decision was ever taken to count. A counter that runs while the
        // game holds the controller counts frames the run spent in its own ending, which is
        // a different quantity with a similar name.
        let (here_frame, here_x, in_the_air) = {
            let state = read_state(machine);
            (
                machine.ppu().frame_id(),
                state.absolute_x,
                state.is_in_control() && !state.is_grounded(),
            )
        };
        let wanted = self.record.get(self.record_at).cloned();
        let recheck = self.record_recheck.max(1);
        let search = wanted.is_none() || self.record_at.is_multiple_of(recheck);
        let mut chosen: Option<&'static MacroAction> = None;
        if search {
            let footing = Footing {
                stood_x: self.stood_x,
                air_frames: self.live_air,
                depth: self.live_depth,
            };
            match self.planner.choose(machine, started_at, stalled, footing) {
                Ok(Some(decision)) => {
                    let action = decision.action;
                    self.playing = Some(action);
                    for frame in 0..action.frames {
                        self.queue.push_back((action.buttons)(frame));
                    }
                    self.decisions += 1;
                    self.last = Some(decision);
                    chosen = Some(action);
                }
                Ok(None) => {}
                Err(error) => {
                    if self.failure.is_none() {
                        self.failure = Some(error.to_string());
                    }
                }
            }
        } else if let Some(want) = wanted.as_ref() {
            match macro_named(want.macro_name) {
                Some(action) => {
                    self.playing = Some(action);
                    for frame in 0..action.frames {
                        self.queue.push_back((action.buttons)(frame));
                    }
                    self.decisions += 1;
                    // No decision is shown for a macro taken off the record. The
                    // transcript a searching run prints is the path the search chose it
                    // out of, and there is no such path here; leaving the previous
                    // decision in place would print a real search's reasoning beside a
                    // decision that never had one.
                    self.last = None;
                    chosen = Some(action);
                }
                None => {
                    // Unreachable from a file that loaded, because `read_decisions` refuses
                    // a name this build's alphabets do not contain. If it ever fires the
                    // record cannot be followed at all, so the run goes back to searching
                    // and says so once. The first version pushed this every frame the queue
                    // emptied, which buried the one sentence it had to say.
                    self.record_faults.push(format!(
                        "decision {} at frame {} x {} names {}, which this build's \
                         alphabets do not contain: the rest of the record is not followed",
                        self.record_at, want.at_frame, want.at_x, want.macro_name,
                    ));
                    self.record.clear();
                    self.record_at = 0;
                }
            }
        }
        // Counted here rather than above, where it first sat, because both arms below take
        // a macro and only this line can see that one of them did.
        if in_the_air && chosen.is_some() {
            self.decided_mid_air += 1;
        }
        match (wanted, chosen) {
            (Some(want), Some(action)) => {
                let got = crate::policy::Choice {
                    macro_name: action.name,
                    at_hash: here,
                    at_frame: here_frame,
                    at_x: here_x,
                };
                if got != want {
                    self.record_faults.push(if got.at_hash != want.at_hash {
                        let (listed, ran) = (want.at_hash, got.at_hash);
                        format!(
                            "decision {at} is not the machine the record chose in: \
                             record {listed:016x} at frame {want_frame} x {want_x}, \
                             run {ran:016x} at frame {got_frame} x {got_x}",
                            at = self.record_at,
                            want_frame = want.at_frame,
                            want_x = want.at_x,
                            got_frame = got.at_frame,
                            got_x = got.at_x,
                        )
                    } else {
                        let (listed, ran) = (want.macro_name, got.macro_name);
                        format!(
                            "decision {at} at frame {frame} x {x} is {listed} on the \
                             record and {ran} in this build",
                            at = self.record_at,
                            frame = got.at_frame,
                            x = got.at_x,
                        )
                    });
                }
                self.choices.push(got);
                self.record_at += 1;
            }
            // The planner was asked and declined, which is a frame the game keeps for
            // itself: the flagpole slide, a pipe, the travel between areas, a death. The
            // record has no entry for those frames, because the run it came from made no
            // decision in them either, so the entry it is waiting for stays waiting.
            //
            // **This arm is the reason the instrument was wrong for a whole session.** It
            // used to call that a fault and step past the entry, which shifted every later
            // comparison by one for the rest of the run. Measured on the chain: a replay at
            // `recheck` 1 reproduced the recorded run exactly — same pixel for each of the
            // three levels, same life spent, same refusals, same 122 decisions — and still
            // reported eighty-three faults, and 122 minus the first fault's index is 83.
            // The faults were the instrument. A record holds decisions and nothing else, so
            // an entry is only spent on a decision.
            (Some(_), None) => {}
            (None, Some(action)) => self.choices.push(crate::policy::Choice {
                macro_name: action.name,
                at_hash: here,
                at_frame: here_frame,
                at_x: here_x,
            }),
            (None, None) => {}
        }
    }
}

/// Whether the ground ends inside the pixels the frames still in the queue carry him.
///
/// `gap_within_reach(..) == Some(1)` is the narrowest defensible reading of "the ground
/// ends ahead": the column immediately past his feet has nothing to land on within two
/// rows below them. Every wider reading — any column in reach, a gap measured in pixels,
/// a count of frames since the last decision — is a reflex bolted onto a planner, because
/// 2-1 has two earlier decision-free grounded bands where walking off was survivable and
/// 2-3 has sixteen bands of three frames or more. The fire rate is what decides whether
/// the narrow reading is too narrow, and the runs that measure it are the ones the ladder
/// plays anyway, so the count costs nothing.
///
/// The reach is `frames_left * max(1, dx)`, with `dx` measured off the two `absolute_x`
/// reads [`Bot::buttons`] already makes rather than taken from a speed table. On 2-1's lip
/// that is four frames at 2.7 px/frame against a hole whose near edge was six pixels
/// ahead: about eleven against six, so it fires there. That is the only thing the
/// arithmetic here claims.
///
/// Grounded is [`SmbState::is_grounded`] and not a `float_state == 0` read. 2-1's tape has
/// 437 `fl $00` rows and 278 grounded ones, and the 158 that differ are the game's own
/// travel, on which this bot is not asked at all.
fn ground_ends_ahead(machine: &NesMachine, state: &SmbState, frames: usize, moved: i32) -> bool {
    let frame = snapshot(machine);
    let origin_x = scroll_x(&frame);
    let tiles = tile_grid(&frame, origin_x, 0);
    let (column, row) = player_tile(state, origin_x);
    if gap_within_reach(&tiles, column, row) != Some(1) {
        return false;
    }
    let frames = i32::try_from(frames).unwrap_or(i32::MAX);
    let reach = frames.max(1).saturating_mul(moved.max(1));
    // The near edge of that first empty column, measured from the pixel his own tile was
    // cut from, so it is one to eight pixels and never zero: a body flush against the lip
    // has already gone, and this is asked on the frame before.
    let near_edge = (column + 1) * 8 - wrapped_delta(state.absolute_x, origin_x);
    reach >= i32::from(near_edge)
}

impl Bot for PlannerBot {
    fn choices(&self) -> &[crate::policy::Choice] {
        &self.choices
    }

    fn replay(&mut self, record: &[crate::policy::Choice], recheck: usize) {
        self.record = record.to_vec();
        self.record_at = 0;
        self.record_recheck = recheck.max(1);
        self.record_faults.clear();
    }

    fn replay_report(&self) -> Vec<String> {
        self.record_faults.clone()
    }

    fn buttons(&mut self, machine: &NesMachine) -> ControllerButtons {
        let state = read_state(machine);
        let started_at = *self.started_at.get_or_insert((state.world, state.level));
        // The run's own pin detector, and what it compares against is worth naming
        // because it is not what the harness compares against. The harness's stall clock
        // reads the run's furthest pixel; this reads the previous frame the game handed
        // over. Reading the furthest pixel here instead would make the clock monotone — a
        // body that has once stopped can never un-stop — and that permanence is already
        // [`escape_until_x`]'s job, earned by a run that retreated and not yet paid for.
        // What this asks is the narrower question [`PINNED`] is charged on: is the body
        // standing somewhere the game will not let it leave, right now.
        //
        // A frame the game keeps for itself resets the clock rather than ageing it,
        // because the flagpole slide and the travel between areas are several hundred
        // frames in which no new X can appear, and a detector that counts them reports the
        // clear as a stop. A death resets it for the same reason: the respawn is at a
        // smaller X than the pixel that killed him, and a run would otherwise spend its
        // first two seconds back at the pinch being read as a body that had given up.
        match self.last_x {
            Some(x) if state.is_in_control() && state.absolute_x <= x => {
                self.no_progress_for += 1;
            }
            _ => {
                self.no_progress_for = 0;
            }
        }
        // Pixels the body moved on the previous frame the game had handed over, read off
        // the two `absolute_x` values this function already holds. Read here rather than
        // where it is used because the next line is the one that overwrites `last_x`, and
        // `None` — the first frame, a level change, a frame the game kept — is not a speed
        // of zero, so it becomes one pixel per frame and the reach stays honest.
        let moved = self
            .last_x
            .map_or(1, |x| i32::from(state.absolute_x) - i32::from(x));
        self.furthest_x = self.furthest_x.max(state.absolute_x);
        self.last_x = state.is_in_control().then_some(state.absolute_x);
        // The two clocks a leaf is priced on that only the run owns. Frozen, not reset, on
        // a frame the game keeps for itself, which is the rule [`rollout`] runs its own air
        // clock by for the same reason: a flagpole slide is not a fall and a level load is
        // not a fall.
        if state.is_in_control() {
            if state.is_grounded() {
                self.stood_x = self.stood_x.max(state.absolute_x);
                self.live_air = 0;
            } else {
                self.live_air += 1;
            }
        }
        // Fed on every frame, including the ones the game keeps for itself. This is the
        // one clock here that *drops* rather than freezes on such a frame, and on
        // purpose: the air clock is a count, so freezing it across a pipe travel keeps a
        // true total, but a carry resumed across a travel would difference a body two
        // hundred pixels from the one it last knew. [`Depth`] closes its own interval on
        // exactly those frames, which is why this is called outside the window above.
        self.live_depth.observe(&state);
        // Escape mode latches. Dropping it the moment the body moves right again is what
        // made a retreat useless: one 24-frame walk left gives back twelve pixels, the next
        // decision sees a pixel of progress, the alphabet narrows back to the progress set,
        // and the run walks into the same wall — measured as a 2 662-to-2 674 loop in 1-2
        // that never got off the platform it was standing on. The mode is therefore held
        // until the run has earned back the pixel it had when it stopped, which is the only
        // point at which retreating has demonstrably paid for itself.
        if self.no_progress_for >= RETREAT_AFTER {
            let regained = self.escape_until_x.unwrap_or(0).max(self.furthest_x);
            self.escape_until_x = Some(regained);
        } else if self.escape_until_x.is_some_and(|x| self.furthest_x >= x) {
            self.escape_until_x = None;
        }
        // The first condition is the macro boundary, which is how this bot has always
        // asked. The second is the lip: a macro is a program the planner committed to, and
        // until now it held the controller for every one of its frames whatever the game
        // did underneath it. 2-1's `hop` was committed on frame 1049 and spent all
        // thirty-one of its frames across the two frames at the lip that the game called
        // standing, so the run died holding a button program chosen on ground that had
        // already run out, and the next decision the run was offered came with him
        // airborne, where A does nothing. Taking the controller back hands the *plan* over
        // instead of the buttons, which is the thing SMB-051's forced jump could not test:
        // its own instrument froze the clocks and gave the bot back the macro it had
        // already written for a different body.
        let preempt = !self.queue.is_empty()
            && state.is_in_control()
            && state.is_grounded()
            && ground_ends_ahead(machine, &state, self.queue.len(), moved);
        if self.queue.is_empty() || preempt {
            if preempt {
                self.preemptions += 1;
                // `decide` pushes the new macro's frames behind whatever is queued, so
                // taking the controller back has to empty the queue first or the run plays
                // out the rest of the macro that was already chosen. A decision taken here
                // cannot be declined: [`Planner::choose`] returns `None` only on a frame
                // the game has not handed over, and `is_in_control` was just true.
                self.queue.clear();
            }
            self.decide(machine, started_at);
        }
        // The fallback is the script's fallback, so a planner that cannot plan is at least
        // the same bot the library already agrees to be when it has nothing to say.
        let buttons = self
            .queue
            .pop_front()
            .unwrap_or(ControllerButtons::RIGHT | ControllerButtons::B);
        self.asked = Some(Motion::asked(&state, buttons));
        buttons
    }

    fn observe(
        &mut self,
        produced: &SmbState,
        machine: &NesMachine,
        at_frame: u64,
    ) -> Option<Refusal> {
        let asked = self.asked.take()?;
        self.base.learn(asked, produced, machine, at_frame)
    }

    fn learn(
        &mut self,
        asked: Motion,
        produced: &SmbState,
        machine: &NesMachine,
        at_frame: u64,
    ) -> Option<Refusal> {
        self.base.learn(asked, produced, machine, at_frame)
    }

    fn ledger(&self) -> &smb_model::resistance::Resistance {
        &self.base.ledger
    }

    fn relocate(&mut self, world: u8, level: u8) {
        // The objective moves with the run. Left alone, `started_at` would keep naming the
        // level the run has already finished and every leaf from here on would read `met`.
        self.started_at = Some((world, level));
        // The macro being played was chosen for the level that just ended, so the buttons
        // still queued for it are not this level's to press. Dropping them costs one
        // decision and keeps the first frames of the new level decided inside it.
        self.queue.clear();
        self.playing = None;
        // The new level's absolute X starts below the old level's last pixel, so a clock
        // carried over would read the whole of the new level as one long stop.
        self.last_x = None;
        self.furthest_x = 0;
        self.stood_x = 0;
        self.live_air = 0;
        self.live_depth = Depth::default();
        self.no_progress_for = 0;
        self.escape_until_x = None;
    }

    fn report(&self) -> Option<String> {
        let failure = self
            .failure
            .as_deref()
            .map_or(String::new(), |why| format!(", planning stopped: {why}"));
        // A run told to follow a record says what it obeyed and what it refused to obey.
        // A replay that diverged and stayed quiet is a fast run that proves nothing, which
        // is the failure mode this whole instrument is exposed to.
        let note = if self.record.is_empty() {
            String::new()
        } else {
            let (kept, faults) = (
                self.record_at.min(self.record.len()),
                self.record_faults.len(),
            );
            format!(
                "; record {kept} of {} decisions taken, {faults} fault(s)",
                self.record.len(),
            )
        };
        // How often the lip took the controller back is one field, and SMB-057 had to
        // infer it from a `--decisions` cadence because nothing printed it. It goes on the
        // end of the sentence that already counts decisions, and it prints at zero too: a
        // clause that goes quiet on zero cannot tell "never preempted" from "not measured".
        let mid_macro = format!(", {} taken mid-macro", self.preemptions);
        // Printed after the mid-macro count rather than folded into it: a decision taken
        // mid-macro is one the lip took back, and a decision taken in the air is one the
        // queue simply ran out while he was off the ground. A run can have any mix of the
        // two, and they are fixed by different things.
        let mid_air = format!(", {} taken in the air", self.decided_mid_air);
        // How many decisions the lift gate widened, beside how many it did not. This is the
        // whole cost side of [`PLANNER_LIFT_GATE`] and it prints at zero for the reason the
        // clause above does.
        let widened = format!(
            ", {} of {} decisions widened on a lift slot",
            self.planner.widened_decisions(),
            self.decisions,
        );
        let (at_footfall, in_air) = self.planner.leaf_moments();
        // The two numbers rather than a percentage, because a percentage of a run nobody
        // else can re-run is a claim with no way to check it.
        let cut = format!(
            ", {} of {} leaves read at a footfall",
            at_footfall,
            at_footfall + in_air
        );
        // The distance a body actually reached, printed beside the distance the harness
        // scores. They differ by exactly the pixels he was carrying himself through the air
        // or the water for: 2-2 ends at absolute X 1 280 on the front edge and 1 122 on his
        // feet, and 1 122 is where the level took him to kill him. `drive` scores the front
        // edge because a speedrun's score is the front edge, and every one of those extra
        // pixels is a pixel the run did not choose — so the number that says how far this
        // bot got is the one below, and it is printed on the line rather than reconstructed
        // from frame rows, because reconstructing it is how a session ended up reading a
        // level's own ending as the bot's progress.
        let stood = format!(", furthest X his feet stood {}", self.stood_x);
        let (clock, deeper, both) = self.planner.leaf_doom_census();
        // Both doom clocks over the run, as three counts and no verdict. The gap between
        // the first two is the whole claim this run can make about the arm in
        // [`Leaf::value`] without a board: `clock - both` is descents it priced as deaths
        // that never got below the field, and `deeper - both` is falls it priced as live
        // positions before the clock had counted long enough to call one. Printed at zero
        // for the reason the clause above is: a quiet clause cannot tell "never fired"
        // from "never counted".
        let doom = format!(
            ", {} leaves doomed on the air clock, {} on his depth, {} on both",
            clock, deeper, both
        );
        // FORK-01's bill and its exclusions. Gated on the flag rather than printed at zero, unlike
        // every clause above: a footer is the one object every board on disk is compared against
        // row for row, so a leg that never asked for `--fate` keeps the footer it already printed.
        // On a leg that did ask, the census is the whole defence against a silent exclusion -- the
        // pairs a reader joins are only worth what the frames that never reached them cost.
        let fate = if self.planner.fate == Fate::Off {
            String::new()
        } else {
            let c = self.planner.fate_census;
            format!(
                "; fork {} tie frames, {} arms, {} frames simulated, {} decisions not a tie, {} \
                 arms refused restore, {} arms refused by the emulator, {} arms exited on a level \
                 byte, {} frames where every arm exited",
                c.frames,
                c.arms,
                c.frames_sim,
                c.no_tie,
                c.restore_failed,
                c.sim_error,
                c.exited,
                c.all_exited,
            )
        };
        Some(format!(
            "{} decisions, {} frames simulated, {} simulated per \
             decision{}{}{}{}{}{}{}{}{}",
            self.decisions,
            self.planner.frames_simulated(),
            self.planner
                .frames_simulated()
                .checked_div(self.decisions as u64)?,
            mid_macro,
            mid_air,
            widened,
            cut,
            doom,
            stood,
            fate,
            failure,
            note,
        ))
    }

    fn show_candidates(&mut self, on: bool) {
        self.planner.show_candidates(on);
    }

    fn show_gap_print(&mut self, on: bool) {
        self.planner.show_gap_print(on);
    }

    fn show_fate(&mut self, mode: Fate) {
        self.planner.show_fate(mode);
    }

    fn show_pad(&mut self, on: bool) {
        self.planner.show_pad(on);
    }

    fn plan(&self) -> Option<(usize, String)> {
        let decision = self.last.as_ref()?;
        Some((
            self.decisions,
            format!(
                "decision {} at x {}: {} over {} macros worth {}, {} expanded, {} simulated, {} repeated",
                self.decisions,
                decision.at_x,
                decision.path_line(),
                decision.path.len(),
                decision.score,
                decision.expanded,
                decision.simulated,
                decision.repeated,
            ),
        ))
    }
}

/// The horizon a decision gets while an enemy slot says it is carrying him.
///
/// **One place, on purpose.** The experiment this knob exists to run is whether a widening can
/// be bought only where it is paid for, and a widening named in two places is two answers.
///
/// [`Horizon::WIDE`] is the choice because SMB-070 measured it clearing the two lift levels,
/// 1-3 and 5-3 — a 360-frame horizon is the first one long enough to see where a ride ends —
/// and measured it losing seven levels that [`Horizon::NEAR`] clears. That second number is
/// why this is a gate rather than a default, and why the arm is a third player rather than a
/// change to the second.
///
/// The gate's own condition is [`smb_model::frame::carried_by_slot`]: six bytes over a slot,
/// 40 of 40 ridden frames in the two traces SMB-123 read, and no claim about the next frame at
/// all. So the widening is bought one decision at a time, on the frames the game itself says
/// he is standing on a car, and given back the moment the slot stops saying it.
pub const PLANNER_LIFT_GATE: Horizon = Horizon::WIDE;

/// The stall window a planner's rollouts are told about: the harness's own number, so a
/// rollout and the run it is driving agree about when a body has stopped.
pub const PLANNER_STALL_FRAMES: u64 = 600;

/// The planner as a named player, at the [`Horizon::NEAR`] horizon.
///
/// A `Driver`'s player is a function pointer and cannot carry a horizon, which is the
/// limit `tests/skills.rs` already records for the ablations. The answer there was to
/// write more functions rather than widen the type, and it is the answer here too: one
/// named player per horizon, and a run that wants a horizon beside those two builds its
/// own [`PlannerBot`].
pub fn planner(bot: BaseBot) -> Box<dyn Bot> {
    Box::new(PlannerBot::new(
        bot,
        Planner::new(Horizon::NEAR, Objective::ClearLevel, PLANNER_STALL_FRAMES),
    ))
}

/// [`planner`] at [`Horizon::FAR`], for a start where three macros do not reach far
/// enough to tell an earlier jump from a later one.
pub fn planner_far(bot: BaseBot) -> Box<dyn Bot> {
    Box::new(PlannerBot::new(
        bot,
        Planner::new(Horizon::FAR, Objective::ClearLevel, PLANNER_STALL_FRAMES),
    ))
}

/// [`planner`] at [`Horizon::WIDE`], which is the same experiment in a player's clothing:
/// see [`Horizon::WIDE`] for the question it answers.
pub fn planner_wide(bot: BaseBot) -> Box<dyn Bot> {
    Box::new(PlannerBot::new(
        bot,
        Planner::new(Horizon::WIDE, Objective::ClearLevel, PLANNER_STALL_FRAMES),
    ))
}

/// [`planner`] at [`Horizon::NEAR`], except that a decision taken while a lift slot says it
/// is carrying him searches at [`PLANNER_LIFT_GATE`] instead.
///
/// Everything else about it is [`planner`]: the same objective, the same alphabet, the same
/// NEAR horizon on every frame the gate does not fire on. A run that never rides a car is
/// this player and [`planner`] agreeing frame for frame, and that is the control the sweep
/// reads first — a `planner-lift` board that differs from `planner` on a level with no lift in
/// it is the gate firing somewhere it should not, not a win.
pub fn planner_lift(bot: BaseBot) -> Box<dyn Bot> {
    Box::new(PlannerBot::new(
        bot,
        Planner::new(Horizon::NEAR, Objective::ClearLevel, PLANNER_STALL_FRAMES)
            .lift_gate(PLANNER_LIFT_GATE),
    ))
}

/// [`planner`] with a name attached, which is what a table of players holds.
pub const PLANNED: crate::gym::Driver = crate::gym::Driver {
    name: "planner",
    player: planner,
};

/// [`planner_far`] with a name attached.
pub const PLANNED_FAR: crate::gym::Driver = crate::gym::Driver {
    name: "planner-far",
    player: planner_far,
};

/// [`planner_wide`] with a name attached.
pub const PLANNED_WIDE: crate::gym::Driver = crate::gym::Driver {
    name: "planner-wide",
    player: planner_wide,
};

/// [`planner_lift`] with a name attached.
pub const PLANNED_LIFT: crate::gym::Driver = crate::gym::Driver {
    name: "planner-lift",
    player: planner_lift,
};

/// [`planner`] that scores the checkpoint bands of whatever level it is standing in.
///
/// Nothing else about it is different: same horizon, same alphabet, same objective. On the
/// twenty-nine levels that arm no check the table resolves to empty and this player is
/// [`planner`] frame for frame -- which is the control a board reads first, and the same
/// control [`planner_lift`] is held to.
///
/// What it is testing is the claim in [`crate::checkpoint`]: that a maze is a set of bands
/// and not a labyrinth, so a bot that wants the band stops needing to see the exit. The
/// levels worth reading are 4-4, 7-4 and 8-4, and the number worth reading there is whether
/// a rewind happens fewer times, which is a byte (`$06DA`) and not a pixel.
pub fn planner_band(bot: BaseBot) -> Box<dyn Bot> {
    Box::new(PlannerBot::new(
        bot,
        Planner::new(Horizon::NEAR, Objective::ClearLevel, PLANNER_STALL_FRAMES)
            .band_table_by_level(),
    ))
}

/// [`planner_band`] with a name attached.
pub const PLANNED_BAND: crate::gym::Driver = crate::gym::Driver {
    name: "planner-band",
    player: planner_band,
};

/// [`planner`] with **both** arms: the checkpoint bands of the level it is standing in are
/// scored, and a decision taken on a frame a lift slot says is carrying him searches at
/// [`PLANNER_LIFT_GATE`].
///
/// This exists because the two arms looked like they buy **disjoint** levels -- a claim SMB-309
/// corrected. On the 32-start board at 3 000 frames the band arm cleared 3-1 and lost 6-4 to
/// [`planner`], but SMB-302's third row, credited with 1-3, 5-3, 8-2 and 8-3, is SMB-270's
/// westward `BACK` build (`evidence/SMB-270/boards/run.sh`), so no lift arm had been over those
/// starts when this was written. What survives is structural: the arms touch different parts of a
/// leaf -- credit for pages walked clean against frames of horizon on a ride -- and were never
/// played together, so this player measures the combination rather than claiming it wins.
///
/// The control is the one every arm is held to: on a level with no armed check and no car under
/// him this is [`planner`] frame for frame, so a board that differs from `planner` on such a
/// start is a bug and not a win. What is *not* tested here is the combination's judgement --
/// [`both_arms_survive_the_other_builder`] proves only that arming one builder leaves the other
/// armed, and the two arms' own tests stay where they are. The board is the argument.
pub fn planner_band_lift(bot: BaseBot) -> Box<dyn Bot> {
    Box::new(PlannerBot::new(
        bot,
        Planner::new(Horizon::NEAR, Objective::ClearLevel, PLANNER_STALL_FRAMES)
            .band_table_by_level()
            .lift_gate(PLANNER_LIFT_GATE),
    ))
}

/// [`planner_band_lift`] with a name attached.
pub const PLANNED_BAND_LIFT: crate::gym::Driver = crate::gym::Driver {
    name: "planner-band-lift",
    player: planner_band_lift,
};

/// [`planner`] with **every leaf run out to the settle**, feet down or not.
///
/// The hypothesis it exists to test came off a 3-3 leg that ended in a hole at X 558. On the
/// frame that walked him off the last floor (f470, X 334), four of the five candidates came back
/// lost, having run 120 to 148 simulated frames and spent more than [`LONG_AIR_FRAMES`] of them
/// in the air; the fifth, `stand`, came back *safe* on twelve frames of evidence, and a leaf that
/// is safe outscores a leaf that is falling, so the planner took it and the cartridge carried him
/// the remaining thirty pixels into the pit. The search had already rolled out the frame past the
/// lip and priced it as a death -- and a maximum over leaves has no way to say "the only leaf
/// that is not a death is the leaf whose own next frame is".
///
/// That is a claim about the value function, not about the budget, and this player is how the two
/// are told apart: it changes what a leaf is, and nothing else. Same horizon, same alphabet, same
/// objective, same band table (none) and no lift gate. What it costs a board is measured by a
/// board, on the same binary as its control; the module comment on [`SETTLE_FRAMES`]'s arrival at
/// the settle says what a change of this shape did the last time it was made.
///
/// The control is every other player: on a level whose leaves all resolve inside their macros this
/// is [`planner`] frame for frame, so a difference on a start with no fall in it is a bug.
pub fn planner_settle(bot: BaseBot) -> Box<dyn Bot> {
    Box::new(PlannerBot::new(
        bot,
        Planner::new(Horizon::NEAR, Objective::ClearLevel, PLANNER_STALL_FRAMES).settle_feet(),
    ))
}

/// [`planner_settle`] with a name attached.
pub const PLANNED_SETTLE: crate::gym::Driver = crate::gym::Driver {
    name: "planner-settle",
    player: planner_settle,
};

/// [`planner`] with the settle **released**: a leaf means "where this action leaves him", not
/// "where this action leaves him if he never lets go".
///
/// The hypothesis is the corollary of [`planner_settle`]'s own result, and it was written down
/// before any run. Turning the settle on did stop him walking into the 3-3 pit, and it also
/// moved where he gives up from the lip at X 364 back to absolute X 215 -- 149 px of level he
/// used to reach and now does not. The reason is in the settle's definition rather than in the
/// price: a settle frame repeats the macro's last intent, so a `long-jump` leaf is jump, land,
/// and hold RUN and RIGHT for up to [`SETTLE_FRAMES`] further frames. Every candidate that is
/// still pressing right within roughly two hundred pixels of a hole therefore comes back lost,
/// the only candidate that ever releases is `stand`, and the arm is choosing buttons rather than
/// routes. Releasing the controller during the settle is what makes the settle mean "the macro
/// is over, now what does the world do to a body at rest".
///
/// Two predictions, quoted and scored in
/// `/home/oldman/.local/state/smb/PF202/coast01/out/COAST-01.md` before the runs existed. On 3-3
/// he stops within about forty pixels of the lip at X 364 -- some X at or past 320 -- rather
/// than at 215, and never dies. And the leaves get cheap again: a `stand` leaf costs tens of
/// frames rather than the settle arm's 108, and a forward leaf costs less than the 148 that arm
/// printed. If he stops near 215 anyway, the release is not reaching the grounded settle and
/// this player is a bug rather than a result.
///
/// The verdict COAST-01 reached on single legs, before any board: the arm is a flag (P1 met), a
/// `stand` leaf costs 17 frames rather than 108 (P3 met), 3-3 never died and ran to X 1496
/// instead of stopping near the lip (P2 overshot), and **4-3 died at absolute X 384 where
/// `planner` dies at X 397 -- 13 px west, one flipped tie-break at f339, a regression** (P4
/// failed). One leg per level is not an argument, which is what the 32-start board is for.
///
/// Both flags are armed together on purpose: the release is defined on settle frames, and
/// [`Planner::settle_feet`] is what makes a grounded leaf have any settle frames to release on.
/// The control is every other player. Same horizon, same alphabet, same objective, no band table
/// and no lift gate, and with `coast` off nothing in `rollout` moves: on a level whose leaves
/// all resolve inside their macros this is [`planner`] frame for frame, so a difference on such a
/// start is a bug and not a win. What is *not* claimed here is that any of this clears 3-3 --
/// the note this came from is explicit that the frame which walked him off the lip may have had
/// no escape in the alphabet at all, and a board, not a leg, is the argument.
pub fn planner_coast(bot: BaseBot) -> Box<dyn Bot> {
    Box::new(PlannerBot::new(
        bot,
        Planner::new(Horizon::NEAR, Objective::ClearLevel, PLANNER_STALL_FRAMES)
            .settle_feet()
            .coast(),
    ))
}

/// [`planner_coast`] with a name attached.
pub const PLANNED_COAST: crate::gym::Driver = crate::gym::Driver {
    name: "planner-coast",
    player: planner_coast,
};

/// [`planner`] with the fall arm narrowed: a leaf still off the ground past the clock is lost
/// only when his own depth or his own speed says he is going down.
///
/// The `fall_clock` field carries the argument, and the one sentence worth repeating is that
/// this player's control is [`planner`] itself, not [`planner_coast`]. The arm changes what a
/// leaf is worth and nothing about when a leaf stops being played, so on the thirty levels
/// without water in them it is expected to be **frame for frame identical** to the plain
/// planner — and a start where it is not is the finding, not the win. The two levels it was
/// written for are 2-2 and 7-2, where every macro of every decision ends over the clock and the
/// search therefore ranks nothing but cost, and the falsifiable target is 2-2 past X 1 122.
///
/// Three predictions, written before the leg existed. (1) 2-2's decisions stop being all-lost:
/// the `released` column of its `doom` rows is large and its candidate table starts separating
/// `run` from `stand` on value instead of on cost. (2) `planner-{1-3,3-3,6-3,8-4}` keep every
/// one of their 399 / 333 / 378 / 366 over-clock dooms, because those are already below the
/// field — an armed leg there that loses a doom is the arm charging a descent as something it is
/// not. (3) 2-2 gets east of X 1 122 or the arm has not bought its build, only its census.
pub fn planner_fall(bot: BaseBot) -> Box<dyn Bot> {
    Box::new(PlannerBot::new(
        bot,
        Planner::new(Horizon::NEAR, Objective::ClearLevel, PLANNER_STALL_FRAMES).fall_clock(),
    ))
}

/// [`planner_fall`] with a name attached.
pub const PLANNED_FALL: crate::gym::Driver = crate::gym::Driver {
    name: "planner-fall",
    player: planner_fall,
};

#[cfg(test)]
mod tests {
    use super::*;

    /// The settle arm is one flag on a planner, and every other arm is a different flag on the
    /// same planner. A builder that reset a neighbour would turn a named board arm into an
    /// unnamed one -- a `planner-settle` row that had quietly lost its band table is a plain run
    /// wearing a label -- so the default and the arming are both read here, without a cartridge.
    #[test]
    fn the_settle_arm_defaults_off_and_arms_alone() {
        let plain = Planner::new(Horizon::NEAR, Objective::ClearLevel, PLANNER_STALL_FRAMES);
        assert!(
            !plain.settle_feet,
            "a planner built without the arm must keep the break rule every run before it ran"
        );
        let armed = Planner::new(Horizon::NEAR, Objective::ClearLevel, PLANNER_STALL_FRAMES)
            .band_table_by_level()
            .lift_gate(PLANNER_LIFT_GATE)
            .settle_feet();
        assert!(
            armed.settle_feet,
            "settle_feet() did not arm the leaf change"
        );
        assert_eq!(
            armed.lift_gate,
            Some(PLANNER_LIFT_GATE),
            "arming the settle disarmed the lift gate"
        );
        assert!(
            armed.band_table_by_level && armed.band_table.is_some(),
            "arming the settle disarmed the band table"
        );
        assert_eq!(
            armed.horizon,
            Horizon::NEAR,
            "the settle arm is a leaf change, not a horizon change in disguise"
        );
    }

    /// The fall arm is one flag on the plain planner, and the plain planner is its own control.
    /// That relationship is the whole experiment — on a level with no water the two must be
    /// identical, and they are identical only while arming this touches nothing else — so the
    /// default and the neighbours are both read here, without a cartridge.
    #[test]
    fn the_fall_arm_defaults_off_and_arms_alone() {
        let plain = Planner::new(Horizon::NEAR, Objective::ClearLevel, PLANNER_STALL_FRAMES);
        assert!(
            !plain.fall_clock,
            "a planner built without the arm must keep the doom clause every run before it ran"
        );
        let armed = Planner::new(Horizon::NEAR, Objective::ClearLevel, PLANNER_STALL_FRAMES)
            .settle_feet()
            .coast()
            .fall_clock();
        assert!(
            armed.fall_clock,
            "fall_clock() did not arm the value clause"
        );
        assert!(
            armed.settle_feet && armed.coast,
            "arming the fall clock disarmed the settle or the coast"
        );
        assert_eq!(
            armed.horizon,
            Horizon::NEAR,
            "the fall arm is a value change, not a horizon change in disguise"
        );
    }

    /// The two arms are separate fields, and a builder that quietly reset the other one would
    /// cost a board its whole meaning: a `planner-band-lift` run whose band table had been
    /// dropped is a `planner-lift` run wearing a different name in the footer, and nothing else
    /// about it would look wrong. Both builder orders are checked because the combination is
    /// written one way today and could be re-written the other tomorrow.
    #[test]
    fn both_arms_survive_the_other_builder() {
        let band_then_lift =
            Planner::new(Horizon::NEAR, Objective::ClearLevel, PLANNER_STALL_FRAMES)
                .band_table_by_level()
                .lift_gate(PLANNER_LIFT_GATE);
        assert_eq!(
            band_then_lift.lift_gate,
            Some(PLANNER_LIFT_GATE),
            "arming the bands disarmed the lift gate"
        );
        assert!(
            band_then_lift.band_table_by_level,
            "arming the lift gate disarmed the band table"
        );
        assert!(
            band_then_lift.band_table.is_some(),
            "the band table must be Some even before a level resolves it: None means never asked"
        );

        let lift_then_band =
            Planner::new(Horizon::NEAR, Objective::ClearLevel, PLANNER_STALL_FRAMES)
                .lift_gate(PLANNER_LIFT_GATE)
                .band_table_by_level();
        assert_eq!(
            lift_then_band.lift_gate,
            Some(PLANNER_LIFT_GATE),
            "the other order must arm the gate too"
        );
        assert!(
            lift_then_band.band_table_by_level,
            "the other order must arm the bands too"
        );
    }

    /// The pad is a print flag, and the claim it rests on is that seeing is not choosing. So
    /// the test is that arming it moves the print field and nothing a decision reads, and that
    /// a planner nobody asked for a pad on has none -- the byte-for-byte half of that claim is
    /// a leg pair, not a unit test, and PAD-01 runs it.
    #[test]
    fn the_pad_arms_a_print_and_rewrites_nothing_a_decision_reads() {
        let plain = Planner::new(Horizon::NEAR, Objective::ClearLevel, PLANNER_STALL_FRAMES);
        let mut armed = Planner::new(Horizon::NEAR, Objective::ClearLevel, PLANNER_STALL_FRAMES);
        assert!(!plain.pad, "a planner nobody asked has no pad column");
        armed.show_pad(true);
        assert!(armed.pad, "show_pad did not arm the pad");
        assert_eq!(plain.coast, armed.coast, "the pad moved the release");
        assert_eq!(
            plain.settle_feet, armed.settle_feet,
            "the pad moved the settle"
        );
        assert_eq!(
            plain.fall_clock, armed.fall_clock,
            "the pad moved the fall clock"
        );
        assert_eq!(plain.horizon, armed.horizon, "the pad moved the horizon");
        assert_eq!(
            plain.stall_frames, armed.stall_frames,
            "the pad moved the stall clock"
        );
    }

    /// The fork is a print flag like the pad, and its claim is the pad's claim in a stronger
    /// form: it simulates a few thousand frames on a tied decision and may use none of them. So
    /// what is checkable without a cartridge is that arming it moves the print field and the mode
    /// and nothing a decision reads, and that the three modes really are three -- a `--fate` that
    /// could not tell `rel` from `go` would run one counterfactual and print the other's label.
    /// The byte-for-byte half of the claim is a leg pair, and FORK-01 runs it.
    #[test]
    fn the_fate_arms_a_print_and_keeps_the_continuation_it_was_given() {
        let plain = Planner::new(Horizon::NEAR, Objective::ClearLevel, PLANNER_STALL_FRAMES);
        let mut armed = Planner::new(Horizon::NEAR, Objective::ClearLevel, PLANNER_STALL_FRAMES);
        assert_eq!(plain.fate, Fate::Off, "a planner nobody asked runs no arms");
        assert!(
            plain.fate.continuations().is_empty(),
            "Off runs no continuation, so a tie pays nothing it did not pay before"
        );

        armed.show_fate(Fate::Both);
        assert_eq!(armed.fate, Fate::Both, "show_fate did not arm the fork");
        assert_eq!(
            armed.fate.continuations(),
            &[Continuation::Release, Continuation::Run],
            "`both` must run the release first, because that is the print order the report reads"
        );
        assert_eq!(
            Fate::Rel.continuations(),
            &[Continuation::Release],
            "`rel` is the neutral continuation on its own"
        );
        assert_eq!(
            Fate::Go.continuations(),
            &[Continuation::Run],
            "`go` is the RUN latch on its own"
        );
        assert_eq!(
            Continuation::Run.buttons(),
            ControllerButtons::RIGHT | ControllerButtons::B,
            "`go` holds the same latch the drive loop falls back to, and not a new button"
        );
        assert_eq!(
            Continuation::Release.buttons(),
            ControllerButtons::NONE,
            "`rel` presses nothing, which is the whole of what makes it neutral"
        );

        // The neighbours a fork could quietly move, read the same way as the pad's.
        assert_eq!(plain.coast, armed.coast, "the fork moved the release");
        assert_eq!(
            plain.settle_feet, armed.settle_feet,
            "the fork moved the settle"
        );
        assert_eq!(plain.pad, armed.pad, "the fork armed the pad");
        assert_eq!(
            plain.fall_clock, armed.fall_clock,
            "the fork moved the fall clock"
        );
        assert_eq!(plain.horizon, armed.horizon, "the fork moved the horizon");
        assert_eq!(
            plain.stall_frames, armed.stall_frames,
            "the fork moved the stall clock"
        );
        assert_eq!(
            armed.fate_census.frames_sim, 0,
            "arming the fork is not the same as running it"
        );
    }

    /// One fate arm with a chosen X trace and nothing else true about it.
    ///
    /// Every field but `xs` is a number the split test does not read, and spelling them out keeps
    /// the test honest about which fields the split depends on: were `ran` one of them, a shorter
    /// arm would report a split for having died early rather than for going somewhere else.
    fn arm_tracing(xs: Vec<u16>) -> FateArm {
        FateArm {
            name: "run",
            frames: 24,
            cont: Continuation::Release,
            t0: 500,
            ran: xs.len() as u64,
            end: "survived",
            die: None,
            life: 3,
            x240: 100,
            x600: 100,
            xs,
        }
    }

    /// A frame's `FateCensus` folded into a run's, which is the only arithmetic between a fate
    /// frame and the footer a reader checks the table against. One field that forgets to add
    /// itself is a silent exclusion wearing a counted one.
    #[test]
    fn two_fate_frames_add_up_to_everything_they_excluded() {
        let one = FateCensus {
            frames: 1,
            arms: 5,
            frames_sim: 3_000,
            no_tie: 2,
            restore_failed: 1,
            sim_error: 0,
            exited: 3,
            all_exited: 0,
        };
        let two = FateCensus {
            frames: 1,
            arms: 10,
            frames_sim: 6_000,
            no_tie: 0,
            restore_failed: 0,
            sim_error: 4,
            exited: 0,
            all_exited: 1,
        };
        let mut run = FateCensus::default();
        run.add(&one);
        run.add(&two);
        assert_eq!(
            run,
            FateCensus {
                frames: 2,
                arms: 15,
                frames_sim: 9_000,
                no_tie: 2,
                restore_failed: 1,
                sim_error: 4,
                exited: 3,
                all_exited: 1,
            },
            "a fate census field that does not add is an exclusion nobody counted"
        );
    }

    /// `dx1` is the fork's self-test column, and it is a pure function of two X traces, so it is
    /// worth pinning with no cartridge at all. Three things matter: a one-pixel difference is not
    /// a split, because a body on a lift reads that often; the number it names is a machine frame
    /// and not an index into the window, because a reader joins it to the leg's frame lines; and
    /// an arm that closed early compares only the frames it ran, so dying is not a disagreement
    /// about where the body was going.
    #[test]
    fn a_fate_split_is_one_pixel_too_far_on_a_real_frame() {
        let chosen = arm_tracing(vec![100, 100, 101, 104, 104]);

        assert_eq!(
            chosen.split_from(500, &chosen),
            None,
            "the chosen arm cannot disagree with itself"
        );
        assert_eq!(
            chosen.split_from(500, &arm_tracing(vec![101, 101, 102, 105, 105])),
            None,
            "one pixel apart is the world rounding, not two runs about different things"
        );
        assert_eq!(
            chosen.split_from(500, &arm_tracing(vec![100, 100, 101, 108, 140])),
            Some(504),
            "the fourth frame of the window is the fifth frame of the run, and the row prints              the run's number"
        );
        assert_eq!(
            chosen.split_from(500, &arm_tracing(vec![100, 100])),
            None,
            "an arm that closed after two frames has no opinion about the third"
        );
        assert_eq!(
            chosen.split_from(500, &arm_tracing(vec![100, 100, 109])),
            Some(503),
            "and where the two do disagree inside the prefix it says so"
        );
    }

    /// The coast arm is a third flag on the same planner, and it is the one that could most
    /// quietly rewrite a neighbour: it changes the buttons a settle presses, so a builder that
    /// also turned `settle_feet` on would silently turn every `planner-settle` board row into a
    /// coast row. The default, the combination, and -- the other direction -- the fact that
    /// `coast` alone does not arm the settle are all read here, with no cartridge.
    #[test]
    fn the_coast_arm_defaults_off_and_arms_without_rewriting_its_neighbours() {
        let plain = Planner::new(Horizon::NEAR, Objective::ClearLevel, PLANNER_STALL_FRAMES);
        assert!(
            !plain.coast,
            "a planner built without the arm must press what every run before it pressed"
        );

        let armed = Planner::new(Horizon::NEAR, Objective::ClearLevel, PLANNER_STALL_FRAMES)
            .band_table_by_level()
            .lift_gate(PLANNER_LIFT_GATE)
            .settle_feet()
            .coast();
        assert!(armed.coast, "coast() did not arm the release");
        assert!(
            armed.settle_feet,
            "arming the coast disarmed the settle, which is the flag that gives it frames to act on"
        );
        assert_eq!(
            armed.lift_gate,
            Some(PLANNER_LIFT_GATE),
            "arming the coast disarmed the lift gate"
        );
        assert!(
            armed.band_table_by_level && armed.band_table.is_some(),
            "arming the coast disarmed the band table"
        );
        assert_eq!(
            armed.horizon,
            Horizon::NEAR,
            "the coast arm is a leaf change, not a horizon change in disguise"
        );

        // The other direction, which no leg would notice: `coast` on its own leaves the break
        // rule alone, so a grounded leaf still ends at his first footfall and only an airborne
        // leaf's settle lets go.
        let coast_alone =
            Planner::new(Horizon::NEAR, Objective::ClearLevel, PLANNER_STALL_FRAMES).coast();
        assert!(coast_alone.coast, "coast() did not arm on its own");
        assert!(
            !coast_alone.settle_feet,
            "coast() must not arm the settle behind a player's back"
        );
    }
}
