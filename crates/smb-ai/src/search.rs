//! Phase 5: a search that spends the library's measured envelopes on an exact rewind.
//!
//! The plan allows A* or DFS over skills, and what it asks for is not a better bot but a
//! comparison: the same gym, the same start state, the script against a search, and a
//! written account of where search wins and what it pays in frames. That decides the
//! shape. A search that had to be *good* would want a learned value function; a search
//! that has to be *comparable* wants the smallest thing that can be scored by the same
//! instrument that scores the two players it is compared with. So this is a forward
//! search over fixed button programs, and it hands back a [`Verdict`] — the struct a gym
//! prints — beside the program that produced it and the cost of finding it.
//!
//! **It spends envelopes, not preconditions.** Two of the five macro-actions are
//! [`skills::LONG_JUMP`] and [`skills::HOP`] run exactly as their envelopes define them,
//! A held for the measured frames and right held throughout, so a search that finds a
//! jump is spending the identical behaviour the script spends and the result says
//! something about the *choosing* rather than about a different jump. The other three are
//! what a bot has when it is not jumping: run, walk, stand. Nothing here asks the reader
//! whether a hole is ahead. The script's decisions are gated on affordances and the
//! search's are not gated at all, they are enumerated, and that difference is the thing
//! being measured. Where search wins it wins by looking ahead; where it loses, it loses
//! to a precondition that already knew.
//!
//! **Exact rewind is what makes it affordable.** [`NesMachine::checkpoint`] and
//! [`NesMachine::restore`] let one machine try five continuations of one frame and return
//! to it bit-exactly, which is the property `smb-model`'s rollout check pins. A node is a
//! checkpoint plus the model memory its path had learned, so the frontier costs one
//! machine image per open node and no rollout ever touches the tape again.
//!
//! **Budgets are in nodes and frames, never in wall clock.** A frontier of five actions
//! and fifty frames each costs two hundred and fifty simulated frames per expansion, so
//! the cost of a search is frames and the cost of a *path* is also frames — the same unit
//! the two players are scored in. A path cannot win by outlasting the baseline either:
//! the gym's own frame budget caps a path's cost, which is why a search that runs out of
//! road reports the same [`Outcome::Stuck`] the reflex reports rather than a longer try.
//!
//! **Pruning is DirtSim's, minus the one rule that does not transfer.** A path dies when
//! the game takes a life, when the game takes the controller back, when the player state
//! goes to one of the two death states, when absolute X stops advancing for the gym's own
//! stall length, and on transposition. DirtSim's below-screen test is absent on purpose:
//! the Y byte is the low byte of a position that keeps counting, so it wraps every 256
//! pixels of a fall, and the test that transfers is the game's own — see
//! `docs/nes-world-model-reader.md`, "The pit is 1 280 pixels deep". What transfers is a
//! *distance*, not a byte: the game's own test is its stored high byte of Y reaching 6,
//! a byte this crate does not read yet. The death *states* stay because they are exact,
//! not because they are early: `$06` lands one frame before the life, fifteen of fifteen.
//!
//! **The transposition key is deliberately coarser than the machine.** It covers the
//! body, the camera and the enemy slots the game has marked live, and not the ledger,
//! not the timers and not the enemies the game has not released yet. "Live" is not "on
//! screen", and the difference is not pedantic: [`SmbState::enemies`] filters on one
//! byte, so a slot joins this key on the frame it is initialised rather than the frame
//! it is drawn — in the 2-1 take of record that is forty-nine pixels past the drawn
//! right edge — and a body still held in the level's population is not here at all.
//! Two paths that arrive at the same body, the same scroll and the same koombas are the
//! same node for this search's purposes because nothing this search decides reads
//! anything else — and that is also the honest limit of the claim: a search whose
//! decisions *did* read the ledger would be pruning away continuations that differ in
//! the one thing it then acts on.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::fmt;

use engine_nes::{ControllerButtons, MachineCheckpoint, NesMachine};
use smb_model::frame::scroll_x;
use smb_model::frame::snapshot;
use smb_model::profile::{MODE_END_GAME, STATE_DYING, STATE_PLAYER_DIES, SmbState, read_state};
use smb_model::resistance::{Motion, Refusal, Resistance};

use crate::gym::{Gym, GymError, Objective, Outcome, Start, Verdict};
use crate::policy::{BaseBot, Bot};
use crate::skills;

/// Frames a jump macro runs past the envelope's own air, so a macro ends with the body
/// standing rather than in the air.
///
/// A macro that ended airborne would hand the next macro a body still carrying the last
/// one's velocity, and the same name would mean a different program depending on where it
/// sat in a path. Six frames is the slack between the envelope's measured air and the
/// frame the game calls grounded again.
const LAND_RECOVERY_FRAMES: u64 = 6;

/// The most absolute X one frame can add, for the heuristic's sake.
///
/// An upper bound, not an average, because the estimate has to be admissible: A* is only
/// cheapest-in-frames if it never believes a crossing is faster than the game allows.
/// SMB's top running speed is `$28` of subpixels, two and a half pixels a frame, and a
/// jump does not add to the horizontal speed, so three is the bound with a frame of
/// rounding in it. The search counts the largest per-frame gain it actually saw and the
/// example prints it, so the bound is checked against every frame a search simulates
/// rather than asserted.
///
/// Checked, and it has one measured exception. Every `ReachX` gym here reports three,
/// which is the bound exactly, and `flagpole-3168` reports fourteen, because the level's
/// own ending moves the body faster than any button can and absolute X goes with it. That
/// costs nothing where it lands — [`Objective::ClearLevel`] estimates zero, so it can
/// neither over- nor under-reach — and it is exactly why the count is taken on every gym
/// rather than only the ones where a pixel objective makes the check convenient. A bound
/// about the body that is only checked where it is read is a constant wearing a measurement.
pub const MAX_PX_PER_FRAME: u64 = 3;

/// One macro-action: a fixed button program and the frames it costs.
///
/// Fixed length is the whole design. A program whose length depends on the state would
/// make a node's children depend on when they were generated, and a search that cannot
/// say what an action costs before running it cannot order its frontier by cost.
#[derive(Clone, Copy, Debug)]
pub struct MacroAction {
    pub name: &'static str,
    /// Frames this program runs. A rollout stops earlier if the game ends the path.
    pub frames: u64,
    /// The latch value for frame `frame_in_action` of this program.
    pub buttons: fn(u64) -> ControllerButtons,
}

/// Run right at running speed: the thing a bot does when it is not committing.
pub const RUN: MacroAction = MacroAction {
    name: "run",
    frames: 24,
    buttons: |_| ControllerButtons::RIGHT | ControllerButtons::B,
};

/// Run right without the run button, which is how a path buys time without stopping.
///
/// The plant column in 6-2 is a bobbing hazard on a fixed cycle, and a bot that arrives
/// two frames late is refused where a bot that arrives two frames early is not. Walk is
/// the only macro here that changes *when* he arrives without changing where he is.
pub const WALK: MacroAction = MacroAction {
    name: "walk",
    frames: 24,
    buttons: |_| ControllerButtons::RIGHT,
};

/// Let go of everything.
///
/// He keeps his speed and loses it to friction, so this is a brake and not a pause: the
/// one macro that can turn a full-speed arrival at a wall into a standing one.
pub const STAND: MacroAction = MacroAction {
    name: "stand",
    frames: 12,
    buttons: |_| ControllerButtons::NONE,
};

/// [`skills::LONG_JUMP`] as a program: twenty frames of A, then run until he is standing
/// again. The envelope's own air plus [`LAND_RECOVERY_FRAMES`].
pub const LONG_JUMP: MacroAction = MacroAction {
    name: "long-jump",
    frames: skills::LONG_JUMP.air_frames + LAND_RECOVERY_FRAMES,
    buttons: |frame| skills::LONG_JUMP.buttons(frame),
};

/// [`skills::HOP`] as a program: four frames of A, then run until he is standing again.
pub const HOP: MacroAction = MacroAction {
    name: "hop",
    frames: skills::HOP.air_frames + LAND_RECOVERY_FRAMES,
    buttons: |frame| skills::HOP.buttons(frame),
};

/// Walk left.
///
/// The alphabet had no leftward entry until SMB-038, and the symptom was not a bot that
/// chose badly — it was a bot that stood still for forty decisions in a row inside 1-2,
/// because every macro it had pressed RIGHT, A or nothing and the frame it stood on
/// refused all three. The probe asked that frame what the cartridge would have allowed
/// and two of ten combinations backed out a hundred and twenty-eight pixels.
///
/// **What it has not done yet is earn its place, and SMB-040 is why the number that claim
/// carried is worthless.** The sentence here was that `wall-2674` comes out `Met` with
/// [`RETREATS`] emptied, which is true and measures nothing: the planner decides over
/// [`ESCAPE`], and `ESCAPE` names `BACK` and `RUN_LEFT` directly rather than through
/// [`RETREATS`], so emptying it could not have moved a row. The ablation that can answer the
/// question was run in its place — both leftward entries deleted from [`ESCAPE`] — and all
/// nine gym rows come back byte-identical, `clear-1-2` included. Nothing the set is asked
/// today is a LEFT problem. It is in the alphabet because a stopped body has two escapes and
/// because LEFT is a primitive this bot has to own, and it stays there unfalsified rather
/// than proven until a gym is cut that it fails.
///
/// It lives in [`RETREATS`] and not in [`MACROS`], which is measured and not a preference:
/// with LEFT in the progress alphabet the same 1 200 frames of 1-1 lost a hundred and
/// fifty-one pixels and the flagpole gym lost twenty-one frames, because a retreat is only
/// ever paid for by an advance deeper than the lookahead and the lookahead is five macros
/// wide. A move that can only be worth what the horizon cannot see does not belong in the
/// set the horizon ranks.
pub const BACK: MacroAction = MacroAction {
    name: "back",
    frames: 96,
    buttons: |_| ControllerButtons::LEFT,
};

/// Run left, which is how a retreat buys back ground at the speed it was lost at.
pub const RUN_LEFT: MacroAction = MacroAction {
    name: "run left",
    frames: 96,
    buttons: |_| ControllerButtons::LEFT | ControllerButtons::B,
};

/// The macro set a search spends, in the order a tie is broken in.
///
/// Progress first and brakes last, because a tie in the estimate is a choice about which
/// lead to chase and the cheaper lead is the one that is further along.
///
/// Every entry moves the body right or leaves it alone. That is the whole promise of this
/// set, and it is what lets a decision taken from it be compared on one clock: a lead's
/// worth is the furthest pixel its path reached, and a set that only ever moves right makes
/// that a monotone quantity. [`RETREATS`] is the other half of the alphabet and the planner
/// hands it over only on a decision taken from a run that has stopped.
pub const MACROS: &[&MacroAction] = &[&RUN, &LONG_JUMP, &HOP, &WALK, &STAND];

/// The entries a stalled run gets on top of [`MACROS`], in the order a tie is broken in.
///
/// Ahead of the progress set rather than behind it, because on a stalled decision the
/// cheaper lead is no longer the one that is further along: the body is pinned, and the
/// question is which of its options still has somewhere to go.
///
/// This is a second alphabet and not extra entries in the first, and the difference is a
/// measurement. LEFT inside `MACROS` changed 1-1's route from the third decision onward and
/// cost it ground; LEFT offered only once the run had stopped for [`crate::planner`] leaves
/// every unstalled decision on the cartridge playing the game the five-entry set was proven
/// on, byte for byte.
///
/// **Nothing reads this constant, which is a finding and not a tidy-up.** The planner decides
/// over [`ESCAPE`], and `ESCAPE` names the two entries directly instead of concatenating
/// them from here, so what this holds is the order they take in `ESCAPE`, written down a
/// second time. SMB-040 found it by falling into it: an ablation this file cited as evidence
/// emptied *this* constant, which no player reads, and so could not have failed. It stays as
/// the name for the pair. The alphabet a decision is actually taken over is [`ESCAPE`], and
/// that is where a leftward entry is added or deleted.
pub const RETREATS: &[&MacroAction] = &[&BACK, &RUN_LEFT];

/// [`MACROS`] with [`RETREATS`] offered as well: the alphabet of a decision taken from a
/// body that has stopped moving forward.
pub const ESCAPE: &[&MacroAction] = &[&BACK, &RUN_LEFT, &RUN, &LONG_JUMP, &HOP, &WALK, &STAND];

/// The macro with this name, looked up across every alphabet a decision is taken from.
///
/// Names and not indexes, deliberately: an index into [`MACROS`] quietly means a different
/// program the day an entry is inserted, and a name means nothing at all, which is the
/// difference between a replay that is subtly wrong and one that says so. Both alphabets
/// are searched because a stalled decision is taken over [`ESCAPE`] and an unstalled one
/// over [`MACROS`], and a record of a decision does not say which mode it was in.
pub fn macro_named(name: &str) -> Option<&'static MacroAction> {
    MACROS
        .iter()
        .chain(ESCAPE.iter())
        .copied()
        .find(|action| action.name == name)
}

/// What a search is allowed to spend. All three are the search's own cost; the cost of a
/// *path* is capped by the gym's frame budget instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    /// Nodes taken off the frontier and rolled out.
    pub nodes: usize,
    /// Frames simulated, counting every rollout that was thrown away.
    pub frames: u64,
    /// Macro-actions in one path.
    pub depth: usize,
}

impl Budget {
    /// The budget the tests and the example use: enough to clear a pipe or a plant column
    /// and small enough to run inside a suite.
    pub const QUICK: Budget = Budget {
        nodes: 400,
        frames: 60_000,
        depth: 8,
    };

    /// Enough to spend on a start where the answer is not known, which is roughly DirtSim's
    /// node budget and enough frames to fill it.
    pub const WIDE: Budget = Budget {
        nodes: 5_000,
        frames: 1_200_000,
        depth: 24,
    };
}

impl fmt::Display for Budget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} nodes, {} frames simulated, depth {}",
            self.nodes, self.frames, self.depth,
        )
    }
}

/// Why a search stopped without handing back a program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exhausted {
    /// The frontier emptied. Every path the macro set could extend inside the frame
    /// budget was rolled out and none of them met the objective. The frame budget is the
    /// gym's own, so that half is a statement about the level; the depth cap is the
    /// search's, and [`Prunings::depth`] counts what it cut short, so read the two
    /// together before calling this a proof.
    Proved,
    /// The node cap was reached with work left on the frontier.
    Nodes,
    /// The frame cap was reached with work left on the frontier.
    Frames,
    /// The objective already held on the frame the tape ended, so there was nothing to
    /// search for.
    AlreadyMet,
}

impl fmt::Display for Exhausted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Proved => write!(
                f,
                "frontier empty: no program in the set gets there inside the depth cap",
            ),
            Self::Nodes => write!(f, "node budget spent with the frontier still open"),
            Self::Frames => write!(f, "frame budget spent with the frontier still open"),
            Self::AlreadyMet => write!(f, "the objective held on the start frame"),
        }
    }
}

/// How many paths were thrown away, and for what reason.
///
/// The counts are the part of the result that says what the budget went on. A search that
/// spent four hundred nodes and found nothing is only interesting if it says whether they
/// died in a pit, against a wall or in a transposition table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Prunings {
    /// Paths the game ended: a life taken, the controller taken back, a death state.
    pub dead: usize,
    /// Paths whose absolute X stopped advancing for the gym's stall length.
    pub stalled: usize,
    /// Paths that arrived at a body, a camera and an enemy set some cheaper path had
    /// already arrived at.
    pub repeated: usize,
    /// Paths that reached the depth cap with the objective unmet.
    pub depth: usize,
    /// Paths that hit the gym's own frame budget with the objective unmet.
    pub budget: usize,
}

impl Prunings {
    fn total(&self) -> usize {
        self.dead + self.stalled + self.repeated + self.depth + self.budget
    }
}

impl fmt::Display for Prunings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} pruned: {} dead, {} stalled, {} repeated, {} depth, {} frame budget",
            self.total(),
            self.dead,
            self.stalled,
            self.repeated,
            self.depth,
            self.budget,
        )
    }
}

/// What a search did.
#[derive(Clone, Debug)]
pub struct Solution {
    /// Measured the way a gym measures: frames after the tape, furthest absolute X,
    /// refusals during the run. Directly comparable with the two players' verdicts.
    pub verdict: Verdict,
    /// The program, in order. Empty only when no path reached anything worth printing:
    /// a search that ran out of road still names the program that reached the leaf it
    /// reports, and a search whose objective held on the tape's own frame has no program
    /// because it needed none.
    pub program: Vec<&'static MacroAction>,
    pub nodes_expanded: usize,
    pub nodes_generated: usize,
    /// Frames simulated across the whole search, including the rollouts that were thrown
    /// away. This is what search costs; [`Verdict::frames`] is what the answer costs.
    pub frames_simulated: u64,
    pub pruned: Prunings,
    /// `None` when a program met the objective.
    pub exhausted: Option<Exhausted>,
    /// The largest one-frame gain in absolute X the search saw, which is the check that
    /// [`MAX_PX_PER_FRAME`] is really an upper bound on the frames it simulated.
    pub fastest_frame: u64,
    /// The model memory the winning path had learned by its last frame, which is what a
    /// film of a search paints. Zero for a search that ran out of road.
    pub ledger_cells: usize,
}

impl Solution {
    /// Whether this result beat a verdict: further along, or as far and in fewer frames.
    ///
    /// Distance first and frames second, because a gym's objective is a position and a
    /// verdict that got further is the better answer whatever it spent. The comparison is
    /// the one the mission asks for, so it lives beside the numbers rather than in
    /// whatever prints them.
    pub fn beats(&self, other: &Verdict) -> bool {
        match (
            self.verdict.outcome == Outcome::Met,
            other.outcome == Outcome::Met,
        ) {
            (true, true) => self.verdict.frames < other.frames,
            (true, false) => true,
            (false, true) => false,
            (false, false) => self.verdict.furthest_x > other.furthest_x,
        }
    }

    /// The program as one line, for a table that compares three players, or the reason
    /// there is no program.
    pub fn program(&self) -> String {
        if self.program.is_empty() {
            return match self.exhausted {
                Some(why) => why.to_string(),
                None => String::new(),
            };
        }
        self.program
            .iter()
            .map(|action| action.name)
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Whether the frame cost of a found program is proven minimal.
    ///
    /// A* proves it by *popping* the node that met the objective: every lead still on the
    /// frontier was then estimated to cost at least as much, so nothing cheaper was left.
    /// A program that met the objective while being generated is a program, and the search
    /// may still have spent its budget before it could prove that. The distinction is the
    /// difference between an answer and a measurement, so it is part of the result.
    pub fn proven(&self) -> bool {
        self.exhausted.is_none() && !self.program.is_empty()
    }

    /// What the bracket beside a program claims, which is a different sentence depending
    /// on whether that program ever met the objective.
    ///
    /// A program on the report is either an answer whose cheapness is unproven or the best
    /// leaf a search ran out of road on, and the two read nothing alike: `found` beside a
    /// `TimedOut` looks like a near-win at the objective, which is the one thing a row that
    /// never reached the objective may not say. `flagpole-3168` on the wide budget is that
    /// row — nineteen macros, absolute X 3267, the level unmet, and the old text called it
    /// found. The distinction is the same one [`Solution::proven`] draws; only this string
    /// had never been told which side of it it was on.
    fn leaf_note(&self) -> String {
        match (self.verdict.outcome == Outcome::Met, self.exhausted) {
            (true, None) => "cheapest in frames this macro set can play".to_owned(),
            (true, Some(why)) => format!("found, not proven cheapest: {why}"),
            (false, Some(why)) => format!("best leaf, objective unmet \u{2014} {why}"),
            (false, None) => "best leaf, objective unmet".to_owned(),
        }
    }
}

impl fmt::Display for Solution {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:?} after {} frames, x {}, {} refusals",
            self.verdict.outcome,
            self.verdict.frames,
            self.verdict.furthest_x,
            self.verdict.refusals,
        )?;
        if self.program.is_empty() {
            write!(f, "  (no program: {})", self.program())?;
        } else {
            write!(f, "  program: {}", self.program())?;
            write!(f, "  [{}]", self.leaf_note())?;
        }
        write!(
            f,
            "\n{:>4} nodes expanded, {} frames simulated, {}",
            self.nodes_expanded, self.frames_simulated, self.pruned,
        )
    }
}

/// The search: a macro set, a budget, and the gym's own objective and stall length.
#[derive(Clone, Debug)]
pub struct Search {
    pub budget: Budget,
    pub actions: &'static [&'static MacroAction],
}

impl Search {
    /// The search over [`MACROS`].
    pub const fn new(budget: Budget) -> Self {
        Self {
            budget,
            actions: MACROS,
        }
    }

    /// Search one gym from the gym's own start state.
    ///
    /// The tape is replayed once, exactly as [`Gym::run`] replays it, so the three players
    /// are asked the same question about the same bits. The objective, the stall length and
    /// the frame budget all come off the gym: a search allowed more frames than the
    /// baseline is not being compared with it.
    pub fn solve(&self, gym: &Gym, rom: &[u8]) -> Result<Solution, GymError> {
        let Start {
            machine,
            bot,
            frame: _,
        } = gym.tape.replay(rom, gym.seed)?;
        let opened = read_state(&machine);
        let started_at = (opened.world, opened.level);
        let root = Frontier {
            priority: Priority::of(0, opened.absolute_x, gym, 0),
            checkpoint: Some(machine.checkpoint()),
            ledger: bot.ledger,
            cost: 0,
            depth: 0,
            x: opened.absolute_x,
            furthest_x: opened.absolute_x,
            no_progress_for: 0,
            refusals: 0,
            fork: 0,
            met_at: None,
        };
        let mut run = Run {
            gym,
            started_at,
            lives: opened.lives,
            actions: self.actions,
            budget: self.budget,
            seen: HashMap::new(),
            pruned: Prunings::default(),
            frames_simulated: 0,
            fastest_frame: 0,
            arena: vec![Fork::root()],
            generated: 1,
            expanded: 0,
            best: None,
        };
        run.search(machine, root, opened.absolute_x)
    }
}

/// Which macro-action a program is on at frame `played` of it, and how far into that
/// macro the frame is — `None` once the program has run out.
///
/// A program is a pure function of the frame index, which is why this is a free function
/// rather than something a bot has to be asked: the search's rollout, the harness's player
/// and the film all want the same latch value on the same frame number, and only a
/// function both a `Bot` and a PNG writer can call keeps them from drifting apart.
pub fn action_at(
    program: &[&'static MacroAction],
    played: u64,
) -> Option<(&'static MacroAction, u64)> {
    let mut started = 0u64;
    for action in program {
        if played < started + action.frames {
            return Some((action, played - started));
        }
        started += action.frames;
    }
    None
}

/// The latch value frame `played` of a program asks for, none once it has run out.
pub fn buttons_at(program: &[&'static MacroAction], played: u64) -> ControllerButtons {
    action_at(program, played).map_or(ControllerButtons::NONE, |(action, frame)| {
        (action.buttons)(frame)
    })
}

/// A player that plays a program, which is what a [`Solution`]'s macro list becomes when
/// something has to drive a machine with it.
///
/// The buttons come from [`buttons_at`] and nowhere else, so the run a film shows, the run
/// the search rolled out and the run the harness scores are one list of latch values rather
/// than three readings of it. Past the end of the program the controller is let go: a
/// program that ran out is a program that did not reach the objective, and standing is what
/// a bot with no instructions left is doing — running right forever would keep buying
/// distance the search never paid for.
///
/// It keeps a [`BaseBot`] underneath and learns into it, because a program is a decision
/// procedure and not an exemption from the model. The refusals a program collects are a
/// field of the verdict printed for it, and the ledger it builds is what a film of it would
/// paint. Like [`crate::skills::ScriptedBot`], it records what it asked for itself, since
/// the base bot's own `buttons` is the only thing that normally records it and a program
/// must not call that: the base would press A on its own reading and the program would stop
/// being the program.
pub struct ProgramBot {
    base: BaseBot,
    /// Owned rather than borrowed, because the harness holds its player in a `Box<dyn Bot>`
    /// and a box that borrows the program could not outlive the call that made it. A program
    /// is a handful of `&'static` references, so owning one costs a copy of the list and
    /// buys back the lifetime parameter.
    program: Vec<&'static MacroAction>,
    /// Frames of the program handed out so far, which is the index into it.
    played: u64,
    asked: Option<Motion>,
}

impl ProgramBot {
    /// A bot that will play `program`, over the model memory the tape brought.
    pub fn new(base: BaseBot, program: Vec<&'static MacroAction>) -> Self {
        Self {
            base,
            program,
            played: 0,
            asked: None,
        }
    }

    /// The macro being played on the frame just handed out, for a film that wants a still
    /// at every boundary and a name to print beside it.
    pub fn playing(&self) -> Option<(&'static MacroAction, u64)> {
        self.played
            .checked_sub(1)
            .and_then(|at| action_at(&self.program, at))
    }
}

impl Bot for ProgramBot {
    fn buttons(&mut self, machine: &NesMachine) -> ControllerButtons {
        let buttons = buttons_at(&self.program, self.played);
        self.asked = Some(Motion::asked(&read_state(machine), buttons));
        self.played += 1;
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

    fn ledger(&self) -> &Resistance {
        &self.base.ledger
    }
}

/// Play a program through the gym's own harness.
///
/// This is the check that a search's answer is a run and not an artifact of its frontier:
/// the verdict [`Search::solve`] reports came out of the search's rollout loop, and this
/// puts the same program under the loop that scores the script and the reflex. The two
/// agreeing is what lets the comparison in `examples/search.rs` say three rows answered one
/// question. It is also how a program gets filmed, so the film and the verdict come from one
/// loop rather than two.
pub fn replay(
    gym: &Gym,
    rom: &[u8],
    program: &[&'static MacroAction],
) -> Result<Verdict, GymError> {
    gym.run_playered(&gym.tape, rom, |bot| {
        Box::new(ProgramBot::new(bot, program.to_vec()))
    })
}

/// One open node: everything needed to roll it out again, and nothing else.
///
/// The checkpoint is `None` on a node that already met the objective, because such a node
/// is only ever popped to be turned into an answer. Keeping the machine image in the
/// frontier and the path in [`Run::arena`] is what bounds memory: an expanded node gives
/// its image back to the one machine the search owns.
struct Frontier {
    priority: Priority,
    checkpoint: Option<MachineCheckpoint>,
    ledger: Resistance,
    /// Frames paid along the path to here, which is A*'s cost.
    cost: u64,
    depth: usize,
    x: u16,
    furthest_x: u16,
    no_progress_for: u64,
    refusals: usize,
    /// Index into [`Run::arena`], for the path.
    fork: usize,
    /// Frames the objective first held on, for a node that is an answer and not a lead.
    met_at: Option<u64>,
}

impl PartialEq for Frontier {
    fn eq(&self, other: &Self) -> bool {
        self.priority == other.priority
    }
}

impl Eq for Frontier {}

impl Ord for Frontier {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.priority.cmp(&other.priority)
    }
}

impl PartialOrd for Frontier {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// Frontier order: cheapest total first, then cheapest paid, then furthest along, then
/// oldest. Every field is smaller-is-better and the heap is a [`Reverse`], so the best
/// lead is the one that pops.
///
/// The estimate is frames, not pixels, because the cost is frames and an estimate in a
/// different unit is a comparison of apples with a budget. It divides the pixels still to
/// go by [`MAX_PX_PER_FRAME`], which makes it admissible and therefore makes the first
/// answer popped the cheapest-in-frames answer the macro set can produce. [`Objective::ClearLevel`]
/// gets zero, which is honest — nothing here knows where a level's exit is, so a search
/// after one is Dijkstra's and pays for it in expansions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Priority {
    estimate: u64,
    cost: u64,
    /// Pixels still to go, for a tie-break: two leads of equal estimated total are not
    /// equal, and the further one is the one to chase.
    remaining: u64,
    /// Generation order, so a search is reproducible from a tape and a budget alone.
    order: usize,
}

impl Priority {
    fn of(cost: u64, x: u16, gym: &Gym, order: usize) -> Self {
        let remaining = match gym.objective {
            Objective::ReachX { at_least } => u64::from(at_least.saturating_sub(x)),
            // The pixels still to go are the same quantity whichever predicate names the
            // place, so this arm is the one above it. `step-636` asks for ground at 636
            // and this arm still only says how far the number is, which is all a priority
            // knows; whether the feet are on anything is settled at the leaf.
            Objective::StandOn { at_least } => u64::from(at_least.saturating_sub(x)),
            Objective::ClearLevel => 0,
        };
        Priority {
            estimate: cost + remaining / MAX_PX_PER_FRAME,
            cost,
            remaining,
            order,
        }
    }
}

/// A step of a path, kept only so the winning one can be printed.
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

/// The A* itself, over one gym.
struct Run<'a> {
    gym: &'a Gym,
    started_at: (u8, u8),
    lives: u8,
    actions: &'static [&'static MacroAction],
    budget: Budget,
    seen: HashMap<u64, u64>,
    pruned: Prunings,
    frames_simulated: u64,
    fastest_frame: u64,
    arena: Vec<Fork>,
    generated: usize,
    expanded: usize,
    /// The best leaf touched so far, which is the answer a search that ran out of road
    /// still reports: absolute X, frames paid, refusals, how it ended, and the fork its
    /// program hangs off.
    ///
    /// A met leaf always outranks an unmet one, because a search that found a way and then
    /// spent its budget looking for a cheaper one did find a way, and reporting the
    /// furthest *unmet* leaf instead would hide the answer it had already reached.
    best: Option<(u64, u64, usize, Outcome, usize)>,
}

/// One macro-action rolled out from a node, as the game left it.
struct Leaf {
    /// How the game ended the path, or `None` with the program still running and the body
    /// still in play.
    outcome: Option<Outcome>,
    /// The frame the objective first held on, mid-program if it held mid-program.
    ///
    /// Checked every frame and not every macro, because the gym checks it every frame: a
    /// search that only looked at macro boundaries would report a crossing up to one macro
    /// later than the baseline did and then call the difference a loss.
    met_at: Option<u64>,
    /// The frame count [`Gym::run`] would print for this run, which is not always
    /// [`Leaf::cost`]. The gym's loop assigns `frames = elapsed` before it runs its
    /// checks, so a run the game ends reports the frame it broke on — one past the
    /// frames it actually ran. A run that used up its macro or the gym's frame budget
    /// reports the frames it ran, and so does the search.
    frames: u64,
    /// Frames actually simulated along the path to here, which is A*'s cost.
    cost: u64,
    furthest_x: u16,
    x: u16,
    no_progress_for: u64,
    refusals: usize,
    ledger: Resistance,
}

impl<'a> Run<'a> {
    /// A* over the macro set, one machine, one restore per child.
    fn search(
        &mut self,
        mut machine: NesMachine,
        root: Frontier,
        start_x: u16,
    ) -> Result<Solution, GymError> {
        let mut heap = BinaryHeap::from(vec![Reverse(root)]);
        let mut exhausted = Exhausted::Proved;
        loop {
            let Some(Reverse(current)) = heap.pop() else {
                break;
            };
            if let Some(frames) = current.met_at {
                return Ok(Solution {
                    verdict: Verdict {
                        outcome: Outcome::Met,
                        frames,
                        furthest_x: current.furthest_x.max(current.x),
                        refusals: current.refusals,
                    },
                    program: self.path(current.fork),
                    nodes_expanded: self.expanded,
                    nodes_generated: self.generated,
                    frames_simulated: self.frames_simulated,
                    pruned: self.pruned,
                    exhausted: None,
                    fastest_frame: self.fastest_frame,
                    ledger_cells: current.ledger.len(),
                });
            }
            if self.expanded >= self.budget.nodes {
                exhausted = Exhausted::Nodes;
                break;
            }
            self.expanded += 1;
            let Some(checkpoint) = current.checkpoint.as_ref() else {
                continue;
            };
            let mut spent = false;
            for action in self.actions {
                if self.frames_simulated >= self.budget.frames {
                    spent = true;
                    break;
                }
                machine.restore(checkpoint)?;
                let leaf = self.rollout(&mut machine, &current, action)?;
                // Every leaf gets a path node, not only the ones that stay open: a search
                // that runs out of road reports the best leaf it touched, and the report is
                // worth nothing unless the program that reached it can be printed too.
                self.arena.push(Fork {
                    parent: current.fork,
                    action: Some(action),
                });
                let fork = self.arena.len() - 1;
                self.note_best(&leaf, fork);
                if let Some(frames) = leaf.met_at {
                    self.push(&mut heap, &current, leaf, fork, None, Some(frames));
                    continue;
                }
                if let Some(why) = leaf.outcome {
                    match why {
                        Outcome::Met => {}
                        Outcome::Died | Outcome::GameOver => self.pruned.dead += 1,
                        Outcome::Stuck => self.pruned.stalled += 1,
                        Outcome::TimedOut => self.pruned.budget += 1,
                    }
                    continue;
                }
                if current.depth + 1 >= self.budget.depth {
                    self.pruned.depth += 1;
                    continue;
                }
                let key = transposition_key(&machine, &read_state(&machine));
                if let Some(seen) = self.seen.get(&key)
                    && *seen <= leaf.cost
                {
                    self.pruned.repeated += 1;
                    continue;
                }
                self.seen.insert(key, leaf.cost);
                self.push(
                    &mut heap,
                    &current,
                    leaf,
                    fork,
                    Some(machine.checkpoint()),
                    None,
                );
            }
            if spent {
                exhausted = Exhausted::Frames;
                break;
            }
        }
        let (furthest, cost, refusals, outcome, fork) =
            self.best
                .unwrap_or((u64::from(start_x), 0, 0, Outcome::TimedOut, 0));
        let program = self.path(fork);
        Ok(Solution {
            verdict: Verdict {
                outcome,
                frames: cost,
                furthest_x: u16::try_from(furthest).unwrap_or(u16::MAX),
                refusals,
            },
            program,
            nodes_expanded: self.expanded,
            nodes_generated: self.generated,
            frames_simulated: self.frames_simulated,
            pruned: self.pruned,
            exhausted: Some(exhausted),
            fastest_frame: self.fastest_frame,
            ledger_cells: 0,
        })
    }

    /// Run one program from the machine's current state, learning into a ledger of its own.
    ///
    /// The per-frame checks are the gym's loop copied frame for frame, in the gym's order,
    /// so that a search and a baseline disagreeing about a verdict is a disagreement about
    /// the buttons and not about when each of them thought the run ended. The one addition
    /// is the death-state test, which the gym does not need because it has no budget of
    /// rollouts to protect.
    fn rollout(
        &mut self,
        machine: &mut NesMachine,
        parent: &Frontier,
        action: &'static MacroAction,
    ) -> Result<Leaf, GymError> {
        let mut bot = BaseBot::new(parent.ledger.clone());
        let mut cost = parent.cost;
        let mut furthest = parent.furthest_x;
        let mut no_progress_for = parent.no_progress_for;
        let mut refusals = parent.refusals;
        let mut x = parent.x;
        let mut outcome = None;
        let mut met_at = None;
        for frame_in_action in 0..action.frames {
            if cost >= self.gym.frame_budget {
                outcome = Some(Outcome::TimedOut);
                break;
            }
            let at_frame = machine.ppu().frame_id();
            let state = read_state(machine);
            if self.gym.objective.held(&state, self.started_at) {
                met_at = Some(cost + 1);
                break;
            }
            if state.game_mode == MODE_END_GAME {
                outcome = Some(Outcome::GameOver);
                break;
            }
            if state.lives < self.lives
                || state.player_state == STATE_PLAYER_DIES
                || state.player_state == STATE_DYING
            {
                outcome = Some(Outcome::Died);
                break;
            }
            if state.absolute_x > furthest {
                furthest = state.absolute_x;
                no_progress_for = 0;
            } else {
                no_progress_for += 1;
                if no_progress_for >= self.gym.stall_frames {
                    outcome = Some(Outcome::Stuck);
                    break;
                }
            }
            let buttons = (action.buttons)(frame_in_action);
            machine.run_frame([buttons, ControllerButtons::NONE])?;
            self.frames_simulated += 1;
            cost += 1;
            let produced = read_state(machine);
            // Every frame, whatever the gym asks for. The bound this counts against is a
            // claim about the body, not about the objective, and a gym whose objective is
            // not a pixel is exactly where a violated bound would otherwise go uncounted.
            self.fastest_frame = self.fastest_frame.max(u64::from(
                produced.absolute_x.saturating_sub(state.absolute_x),
            ));
            if bot
                .learn(Motion::asked(&state, buttons), &produced, machine, at_frame)
                .is_some()
            {
                refusals += 1;
            }
            x = produced.absolute_x;
        }
        // The three verdicts the game hands out are counted the gym's way, so the two
        // players and the search agree about when a run ended and disagree only about the
        // buttons. `TimedOut` is the gym's own budget running out after the last frame it
        // allows, which both loops count as `cost`.
        let frames = match outcome {
            Some(Outcome::Stuck | Outcome::Died | Outcome::GameOver) => cost + 1,
            _ => cost,
        };
        Ok(Leaf {
            outcome,
            met_at,
            frames,
            cost,
            furthest_x: furthest,
            x,
            no_progress_for,
            refusals,
            ledger: bot.ledger,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn push(
        &mut self,
        heap: &mut BinaryHeap<Reverse<Frontier>>,
        parent: &Frontier,
        leaf: Leaf,
        fork: usize,
        checkpoint: Option<MachineCheckpoint>,
        met_at: Option<u64>,
    ) {
        self.generated += 1;
        let order = self.generated;
        heap.push(Reverse(Frontier {
            priority: Priority::of(leaf.cost, leaf.x, self.gym, order),
            checkpoint,
            ledger: leaf.ledger,
            cost: leaf.cost,
            depth: parent.depth + 1,
            x: leaf.x,
            furthest_x: leaf.furthest_x,
            no_progress_for: leaf.no_progress_for,
            refusals: leaf.refusals,
            fork,
            met_at,
        }));
    }

    /// Keep the leaf to report if the search runs out of road, so the row it prints can be
    /// scored against the two players.
    ///
    /// Distance first, because a gym's objective is a position. Ties in distance go to the
    /// leaf the game itself ended, and within that to the later frame: a `TimedOut` leaf is
    /// a macro boundary with a body still in play, which is not a verdict anything else in
    /// this project would print, while `Stuck` is what `Gym::run` reports for the same
    /// pixels. The first version of this compared only within one outcome, so the leaf
    /// that happened to be generated first at a locked camera — a `TimedOut` at a macro
    /// boundary — could not be replaced by the `Stuck` leaf the baselines report, and the
    /// search printed a verdict no harness had measured.
    fn note_best(&mut self, leaf: &Leaf, fork: usize) {
        let reached = u64::from(leaf.furthest_x);
        let outcome = match leaf.met_at {
            Some(_) => Outcome::Met,
            None => leaf.outcome.unwrap_or(Outcome::TimedOut),
        };
        let frames = leaf.met_at.unwrap_or(leaf.frames);
        let better = match self.best {
            None => true,
            // Two crossings of one objective are compared by what they cost, which is the
            // one comparison in this function that is not about distance: both leaves
            // reached the thing the gym asked for, so the cheaper is the better report.
            Some((_, cost, _, Outcome::Met, _)) => outcome == Outcome::Met && frames < cost,
            Some((furthest, cost, _, best_outcome, _)) => {
                if reached > furthest {
                    true
                } else if reached < furthest {
                    false
                } else {
                    let mine = decided_by_game(outcome);
                    let theirs = decided_by_game(best_outcome);
                    (mine && !theirs) || (mine == theirs && frames > cost)
                }
            }
        };
        if better {
            self.best = Some((reached, frames, leaf.refusals, outcome, fork));
        }
    }

    /// The winning program, oldest action first.
    fn path(&self, mut fork: usize) -> Vec<&'static MacroAction> {
        let mut program = Vec::new();
        while fork != usize::MAX {
            if let Some(action) = self.arena[fork].action {
                program.push(action);
            }
            fork = self.arena[fork].parent;
        }
        program.reverse();
        program
    }
}

/// Whether the game ended a leaf's run, rather than the macro simply finishing under a
/// body still in play.
///
/// This is the whole difference between a verdict and a leaf: `Stuck`, `Died` and
/// `GameOver` are the game's answers and are what [`Gym::run`] prints, while `TimedOut`
/// means the search stopped asking. A reported best leaf has to be one a baseline could
/// have produced, or the three rows of the comparison are not three answers to one
/// question.
fn decided_by_game(outcome: Outcome) -> bool {
    matches!(
        outcome,
        Outcome::Met | Outcome::Stuck | Outcome::Died | Outcome::GameOver
    )
}

/// The transposition key: body, camera and the live enemy slots.
///
/// Coarse on purpose, and coarse in a way that is worth stating rather than hiding. Two
/// paths that arrive here with the same position, speed, state, scroll and enemy set are
/// the same node *for this search*, because a search that spends fixed programs decides
/// nothing else — but they are not the same node to a bot that reads the ledger, and a
/// search that started gating on preconditions would have to widen this key or start
/// pruning leads it would have taken. "The enemy set" means the slots whose active byte
/// is set, which is not the set drawn on screen: a slot is in here from the frame it is
/// initialised, and the level's unreleased population is not in here at all. Enemy
/// timers, that unreleased population and the frame counter are all outside it for the
/// same reason they are outside DirtSim's sixty-three bytes: including them prunes
/// almost nothing and costs a comparison per node.
fn transposition_key(machine: &NesMachine, state: &SmbState) -> u64 {
    let frame = snapshot(machine);
    let origin_x = scroll_x(&frame);
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    {
        let mut feed = |byte: u8| {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        };
        for byte in [
            state.absolute_x.to_le_bytes()[0],
            state.absolute_x.to_le_bytes()[1],
            origin_x.to_le_bytes()[0],
            origin_x.to_le_bytes()[1],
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
        for enemy in state.enemies(machine) {
            for byte in [
                enemy.kind,
                u8::try_from(enemy.slot).unwrap_or(u8::MAX),
                enemy.absolute_x.to_le_bytes()[0],
                enemy.absolute_x.to_le_bytes()[1],
                enemy.screen_y,
                enemy.delta_x.to_le_bytes()[0],
                enemy.delta_x.to_le_bytes()[1],
            ] {
                feed(byte);
            }
        }
    }
    hash
}

#[cfg(test)]
mod tests {
    //! The leaf-ranking rule, which is the only part of the search that decides what a
    //! result *says* rather than what the game did.
    //!
    //! These need no cartridge and no machine: a `Leaf` is a record, and which record the
    //! search keeps when it runs out of road is arithmetic on the records. The end to end
    //! version of the same claim is
    //! `tests/search.rs::the_search_and_the_harness_agree_about_when_a_run_ended`, which
    //! costs a tape replay to make the point against real bits.

    use super::*;
    use crate::gyms;

    /// A leaf as the search would have written it. `frames` is what a verdict would print
    /// and `cost` is what A* would charge, which differ by one on every leaf the game
    /// stopped: see [`Leaf::frames`].
    fn leaf(outcome: Option<Outcome>, frames: u64, cost: u64, furthest_x: u16) -> Leaf {
        Leaf {
            outcome,
            met_at: None,
            frames,
            cost,
            furthest_x,
            x: furthest_x,
            no_progress_for: 0,
            refusals: 0,
            ledger: Resistance::default(),
        }
    }

    /// A search with no machine and no frontier, holding only the leaf it has decided to
    /// report. The gym is a record too, so this costs nothing to build.
    fn search() -> Run<'static> {
        Run {
            gym: &gyms::CAMERA_LIMIT,
            started_at: (0, 0),
            lives: 3,
            actions: MACROS,
            budget: Budget::QUICK,
            seen: HashMap::new(),
            pruned: Prunings::default(),
            frames_simulated: 0,
            fastest_frame: 0,
            arena: vec![Fork::root()],
            generated: 1,
            expanded: 0,
            best: None,
        }
    }

    /// The bug these tests exist for. At a locked camera a macro ends with the body still
    /// in play long before the game's stall rule fires, so a `TimedOut` leaf is generated
    /// first and a `Stuck` leaf arrives later at the same pixel. The first version of
    /// `note_best` compared only within one outcome, so the row printed `TimedOut` where
    /// `Gym::run` prints `Stuck`, and the frame count came out one short as well.
    #[test]
    fn the_games_own_verdict_outranks_a_macro_boundary_at_the_same_pixel() {
        let mut run = search();
        run.note_best(&leaf(None, 24, 24, 1544), 0);
        run.note_best(&leaf(Some(Outcome::Stuck), 120, 119, 1544), 1);

        let (furthest, frames, _, outcome, _) = run.best.expect("a leaf should be kept");
        assert_eq!(outcome, Outcome::Stuck, "a macro boundary is not a verdict");
        assert_eq!(
            frames, 120,
            "the frame count a verdict prints is the gym's, not A*'s"
        );
        assert_eq!(furthest, 1544);
    }

    /// The same pair offered the other way round, which is the part the old comparison got
    /// right by accident. A rule that only holds in one arrival order is not a rule.
    #[test]
    fn the_reported_leaf_does_not_depend_on_the_order_leaves_arrive_in() {
        let mut run = search();
        run.note_best(&leaf(Some(Outcome::Stuck), 120, 119, 1544), 0);
        run.note_best(&leaf(None, 24, 24, 1544), 1);

        let (_, frames, _, outcome, _) = run.best.expect("a leaf should be kept");
        assert_eq!(outcome, Outcome::Stuck);
        assert_eq!(frames, 120);
    }

    /// Distance still comes first: the objective is a position, and a leaf that got a
    /// pixel further is the better answer whatever stopped it.
    #[test]
    fn a_further_leaf_outranks_a_closer_one_whatever_stopped_it() {
        let mut run = search();
        run.note_best(&leaf(Some(Outcome::Stuck), 120, 119, 1544), 0);
        run.note_best(&leaf(None, 52, 52, 1545), 1);

        let (furthest, frames, _, outcome, _) = run.best.expect("a leaf should be kept");
        assert_eq!(furthest, 1545);
        assert_eq!(outcome, Outcome::TimedOut);
        assert_eq!(frames, 52);
    }

    /// A leaf that met the objective is an answer, and no leaf that merely got further
    /// without meeting it should turn the report back into a distance.
    #[test]
    fn a_leaf_that_met_the_objective_outranks_one_that_only_got_further() {
        let mut crossed = leaf(None, 158, 158, 1599);
        crossed.met_at = Some(151);
        let mut run = search();
        run.note_best(&crossed, 0);
        run.note_best(&leaf(Some(Outcome::Stuck), 600, 599, 1600), 1);

        let (furthest, frames, _, outcome, _) = run.best.expect("a leaf should be kept");
        assert_eq!(outcome, Outcome::Met);
        assert_eq!(
            frames, 151,
            "a met leaf reports the frame the objective first held on"
        );
        assert_eq!(furthest, 1599);
    }

    /// Two crossings of one objective are compared by cost, and the old rule had this
    /// backwards: it kept the leaf with the larger frame count, so a search that found the
    /// cheapest crossing early reported a dearer one it had found later.
    #[test]
    fn the_cheaper_of_two_crossings_is_the_one_reported() {
        let mut dear = leaf(None, 158, 158, 1599);
        dear.met_at = Some(158);
        let mut cheap = leaf(None, 151, 151, 1599);
        cheap.met_at = Some(151);

        let mut run = search();
        run.note_best(&dear, 0);
        run.note_best(&cheap, 1);
        let (_, frames, _, outcome, _) = run.best.expect("a leaf should be kept");
        assert_eq!(outcome, Outcome::Met);
        assert_eq!(frames, 151, "the cheaper crossing is the better report");

        let mut either_way = search();
        either_way.note_best(&cheap, 0);
        either_way.note_best(&dear, 1);
        let (_, frames, _, _, _) = either_way.best.expect("a leaf should be kept");
        assert_eq!(
            frames, 151,
            "and not a function of the order they arrived in"
        );
    }

    /// A result with no machine and no frontier behind it, so the sentence a search prints
    /// can be read without booting a game. The numbers are the flagpole's wide run.
    fn report(outcome: Outcome, exhausted: Option<Exhausted>) -> Solution {
        Solution {
            verdict: Verdict {
                outcome,
                frames: 470,
                furthest_x: 3267,
                refusals: 8,
            },
            program: vec![MACROS[0]],
            nodes_expanded: 1306,
            nodes_generated: 1306,
            frames_simulated: 186_758,
            pruned: Prunings::default(),
            exhausted,
            fastest_frame: 0,
            ledger_cells: 0,
        }
    }

    /// The row that made this a defect worth a test. `flagpole-3168` on the wide budget
    /// emptied its frontier without ever meeting the level, and the bracket beside its
    /// nineteen macros read `found, not proven cheapest`. A search that runs out of states
    /// at the pole's own pixel measured where it got to; it did not find a way through, and
    /// a reader who cannot tell those apart from the line alone reads a proof of near-success
    /// out of a row that is a measurement of a limit.
    #[test]
    fn a_program_that_never_met_the_objective_is_not_reported_as_found() {
        let unmet = report(Outcome::TimedOut, Some(Exhausted::Proved)).to_string();
        assert!(
            unmet.contains("best leaf, objective unmet"),
            "an unmet program is reported as the leaf it is: {unmet}"
        );
        assert!(
            !unmet.contains("found"),
            "a row that never met the objective may not call itself found: {unmet}"
        );

        let proven = report(Outcome::Met, None).to_string();
        assert!(
            proven.contains("cheapest in frames this macro set can play"),
            "a popped answer keeps the claim it has always made: {proven}"
        );

        // The one case where `found` is the honest word: the objective held on a leaf the
        // search had noted, and the budget went before that leaf could be popped.
        let met_but_unproven = report(Outcome::Met, Some(Exhausted::Frames)).to_string();
        assert!(
            met_but_unproven.contains("found, not proven cheapest"),
            "a crossing met while the frontier was still open is found, and unproven: \
             {met_but_unproven}"
        );
    }
}
