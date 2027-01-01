//! L5: the smallest policy that acts on the model, and the envelope it acts through.
//!
//! Run right, and jump whatever the model says is in the way: a hole, an enemy, a
//! wall. Nothing here knows the shape of a level, and nothing here reaches past L4
//! for a tile number or an address, which is the test Phase 0 set for this layer.
//!
//! The envelope matters as much as the decisions. SMB's jump is variable-height, so
//! a one-frame A press is a hop that clears nothing, and a hold set after a frame's
//! buttons were built lands A one frame late and changes a run by more than two
//! thousand pixels. Both of this project's failures that looked like model bugs were
//! envelope bugs, so the hold lives here rather than in whatever is driving.

use engine_nes::{ControllerButtons, NesMachine};
use smb_model::affordances::{
    ENEMY_TRIGGER_PIXELS, WALL_LOOK_COLUMNS, gap_within_reach, wall_within_reach,
};
use smb_model::frame::{TILE_CELLS, player_tile, scroll_x, snapshot, tile_grid};
use smb_model::profile::{SmbState, read_state};
use smb_model::resistance::{Motion, Refusal, Resistance};

/// One decision a searching player made: what it chose, and the machine it was standing
/// in when it chose it.
///
/// The hash is what makes a record checkable rather than merely playable, and the two
/// questions it lets a harness ask are different questions. A replay that presses the
/// recorded macros and lands on the recorded hash is in the state the choice was made
/// in, which is the whole precondition for the recorded choice still being the right
/// word for it, and that check costs one integer. Re-searching the decision asks
/// whether the *chooser* still agrees with itself, which is the question a recording
/// cannot answer and which costs a search. A record that only ever asks the first is a
/// film of a bot rather than a bot, so a harness gets to choose its interval.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    /// What the macro is called in the alphabet it was chosen out of.
    pub macro_name: &'static str,
    /// The machine's own `state_hash` on the frame the decision was taken.
    pub at_hash: u64,
    /// The frame the decision was taken on, as the picture numbers it.
    ///
    /// A fault that names only a decision index says "somewhere after the thirty-ninth".
    /// The first version of this record had no frame in it, and a replay that reported
    /// eighty-three faults on a run that had reproduced its record exactly could only be
    /// diagnosed by arithmetic — `122 - 39 = 83` — rather than by looking at where the
    /// two runs first stood apart. A fault has to name a place.
    pub at_frame: u64,
    /// The absolute pixel he stood on when the decision was taken.
    ///
    /// The frame says when and this says where, and the two are not redundant: a run that
    /// has stopped spends hundreds of frames on one pixel, and a run that has died is at a
    /// smaller pixel than the one that killed it.
    pub at_x: u16,
}

/// Frames to keep A down once a jump starts.
pub const JUMP_HOLD_FRAMES: u64 = 20;

/// One frame of the base policy: run right, and jump a hole, an enemy or a wall the
/// reader can see. `hold_a` carries a jump across frames, because releasing A on the
/// frame he leaves the ground gives a hop rather than a jump.
///
/// The caller passes the verdict rather than the ledger, because how far ahead to
/// trust a wall is the caller's business and the answer differs between a bot with a
/// run-up and a test that only wants to know what the model saw.
pub fn run_right_buttons(
    state: &SmbState,
    machine: &NesMachine,
    tiles: &[u8; TILE_CELLS],
    column: i16,
    row: i16,
    wall: bool,
    hold_a: &mut u64,
) -> ControllerButtons {
    let enemy_ahead = state
        .enemies(machine)
        .iter()
        .filter(|enemy| enemy.delta_x > 0)
        .map(|enemy| enemy.delta_x)
        .min()
        .unwrap_or(i16::MAX);
    if state.is_grounded()
        && (wall
            || gap_within_reach(tiles, column, row).is_some()
            || enemy_ahead <= ENEMY_TRIGGER_PIXELS)
    {
        *hold_a = JUMP_HOLD_FRAMES;
    }
    let mut buttons = ControllerButtons::RIGHT | ControllerButtons::B;
    if *hold_a > 0 {
        buttons |= ControllerButtons::A;
        *hold_a -= 1;
    }
    buttons
}

/// The first refusal a run recorded whose artwork the level offers again later, and
/// that later refusal.
///
/// Phase 1's A/B is a claim about recognizing an artwork, so it needs one the level
/// draws twice: a model is handed the memory of the first meeting and dropped in
/// front of the second, where nothing it can see yet tells it anything. The first
/// refusal of a run will not do, and in 1-1 it is not even a pipe — the cold reflex
/// is stopped by two airborne block bumps at absolute X 306 and 338 before it
/// reaches one, and neither of those patterns comes again. The pipe body at 594 and
/// the one at 899 are drawn from the same CHR pattern, which is what the pair is for.
///
/// `gap` is the least distance allowed between the two meetings. A caller takes its
/// checkpoint a fixed run-up before the second one, so the gap has to exceed that
/// run-up or the lesson lands under the checkpoint instead of behind it: the tails
/// need the refusal in their past and the obstacle in their future at the same time.
pub fn recurring_refusal(log: &[Refusal], gap: u64) -> Option<(&Refusal, &Refusal)> {
    log.iter().enumerate().find_map(|(seen, first)| {
        log[seen + 1..]
            .iter()
            .find(|later| later.pattern == first.pattern && later.frame >= first.frame + gap)
            .map(|later| (first, later))
    })
}

/// What any player of this game does on a frame, whether it is the reflex below, a
/// script of measured skills, or Phase 5's search.
///
/// Three calls and nothing else, because the harness has to be able to swap a player
/// without knowing what it knows: `buttons` reads the machine and returns one latch
/// value, `observe` is the game's answer to that value, and `learn` is the same answer
/// for a frame whose buttons came from somewhere else — a gym replays a recorded
/// latch value rather than asking a policy, and still has to tell its model what the
/// game did with it.
///
/// The gym harness drives this trait, so a skill library and a search are measured by
/// the same instrument that measures the reflex, on the same tapes.
pub trait Bot {
    /// Buttons for this frame, read from the machine as it stands.
    fn buttons(&mut self, machine: &NesMachine) -> ControllerButtons;

    /// What the game did with the last frame's buttons.
    fn observe(
        &mut self,
        produced: &SmbState,
        machine: &NesMachine,
        at_frame: u64,
    ) -> Option<Refusal>;

    /// The same, for a frame decided by something other than [`Bot::buttons`].
    fn learn(
        &mut self,
        asked: Motion,
        produced: &SmbState,
        machine: &NesMachine,
        at_frame: u64,
    ) -> Option<Refusal>;

    /// The model's memory of solidity behind this player's decisions.
    ///
    /// Every player keeps one, whatever it decides with, and an instrument that
    /// paints or prints what the model believes has to reach it without knowing
    /// which player it is driving.
    fn ledger(&self) -> &Resistance;

    /// Behaviours this player has started, oldest first, each with the frame and the
    /// position it started on and the pixel it was started to get past.
    ///
    /// Empty for a reflex, which has no names for what it does: `run_right_buttons`
    /// presses A and never says what for. A script does say, and a transcript of a run
    /// is the only evidence a skill library has of itself, so an instrument that prints
    /// one asks this rather than downcasting — the same reason [`Bot::ledger`] exists.
    fn started(&self) -> &[crate::skills::Running] {
        &[]
    }

    /// Tell the player that the run it is inside has moved to a different level.
    ///
    /// Only a player that decides by looking forward needs this, and only the harness can
    /// give it. [`crate::gym::Objective::ClearLevel`] means *a level other than the one the
    /// run started on*, so an objective anchored to a level already left is `met` on every
    /// frame of the level that follows it. A planner that is never told spends the rest of
    /// the game ranking every macro equal, and the run it then drives is not evidence about
    /// anything. Whether a level byte changing ends a run or moves it on is the harness's
    /// decision and not the player's, which is why this is a hook rather than a byte the
    /// player is allowed to read for itself.
    ///
    /// A no-op for a player that decides from what it can see. The reflex and the script
    /// carry their model across a level boundary unchanged, and that is the behaviour worth
    /// keeping: a ledger learned in 1-1 is a claim about the cartridge and not about 1-1.
    fn relocate(&mut self, _world: u8, _level: u8) {}

    /// Every decision this player has made, oldest first.
    ///
    /// Empty for a player that decides a frame at a time, which is the honest answer
    /// rather than a missing one: the reflex and the script have no moments where they
    /// chose between programs, so a record of them would be a recording of every frame and
    /// would replay nothing faster than playing it. Only a player that searches has a
    /// decision to write down, and the reason this is on the trait instead of on the one
    /// implementor is the same reason [`Bot::ledger`] is: a harness that wants to ask a
    /// run what it decided should not have to know which run it is driving.
    fn choices(&self) -> &[Choice] {
        &[]
    }

    /// Follow this record of decisions instead of searching, re-searching every
    /// `recheck`th one.
    ///
    /// A no-op for a player with no decisions to follow. `recheck` of one re-searches
    /// every decision and only compares, which is the slow mode and the one that proves
    /// the record means something; a wide interval is the fast mode, guarded by the hash
    /// alone. Zero means every decision, because a record followed with no control at
    /// all is a button recording, and the difference between those two things is the
    /// difference this whole project keeps having to be told again.
    fn replay(&mut self, _record: &[Choice], _recheck: usize) {}

    /// Where a run following a record disagreed with it, in the order it noticed.
    ///
    /// Empty is the only good answer, and it is not the same empty as a player that was
    /// never given a record, which is why the harness prints the count beside the verdict
    /// rather than trusting a silence.
    fn replay_report(&self) -> Vec<String> {
        Vec::new()
    }

    /// What this player would like said beside the verdict its run produced.
    ///
    /// `None` for a player whose whole account is already in the row: the reflex and the
    /// script decide from what the model can see, so refusals, the cell under his feet and
    /// the ledger say everything there is. A player that decides by *searching* has a cost
    /// to report, and a run that silently fell back to holding right is otherwise
    /// indistinguishable from one that searched and chose right — which is exactly how a
    /// spent-budget-every-decision bug in the planner hid for a whole session.
    fn report(&self) -> Option<String> {
        None
    }

    /// Print the options each searching decision rejected, beside the one it took.
    ///
    /// Only a player that searches has options to report, so the default is to ignore
    /// this: a script that was never offered a choice printing an empty table would read
    /// as a search that found nothing.
    fn show_candidates(&mut self, _on: bool) {}

    /// Print, on those rows, what each leaf's own last frame could see ahead of it.
    ///
    /// A second flag beside [`Bot::show_candidates`] because the two cost different things:
    /// the table prints fields the search already computed, while this column reads the
    /// picture once per leaf. A player that does not search has no leaves to read, so the
    /// default ignores it -- and ignoring it is also right for a searcher whose harness never
    /// asked, which is every run of every player until someone types the flag.
    fn show_gap_print(&mut self, _on: bool) {}

    /// Print, on a tied candidate row, what the same leaf is worth at the tie group's common
    /// horizon. [`crate::planner::Planner::pad`] is the instrument; a player that does not
    /// search has no leaves to pad, so the default ignores it.
    fn show_pad(&mut self, _on: bool) {}

    /// Print, beside a tied decision, what each entry of the alphabet did from the frame the
    /// decision was taken on.
    ///
    /// [`crate::planner::Planner::fate_tied_leaves`] is the instrument. A player that does not
    /// search owns no decision to fork, so the default ignores it: a reflex bot or a tape player
    /// has no leaves to ask about, and an empty table there would read as a tie group where every
    /// arm died.
    fn show_fate(&mut self, _mode: crate::planner::Fate) {}

    /// The player's decisions, as `(how many so far, the newest one as one line)`.
    ///
    /// The count only moves when a new decision was made, so a caller prints on a change
    /// and never needs to know what a decision is made of. `--trace` prints the frame a
    /// player changed its mind; this prints *why*, which for a search is the path it chose
    /// the macro out of and what that path was worth. `None` for a player that decides per
    /// frame and has no such thing.
    fn plan(&self) -> Option<(usize, String)> {
        None
    }
}

impl Bot for BaseBot {
    fn buttons(&mut self, machine: &NesMachine) -> ControllerButtons {
        Self::buttons(self, machine)
    }

    fn ledger(&self) -> &Resistance {
        &self.ledger
    }

    fn observe(
        &mut self,
        produced: &SmbState,
        machine: &NesMachine,
        at_frame: u64,
    ) -> Option<Refusal> {
        Self::observe(self, produced, machine, at_frame)
    }

    fn learn(
        &mut self,
        asked: Motion,
        produced: &SmbState,
        machine: &NesMachine,
        at_frame: u64,
    ) -> Option<Refusal> {
        Self::learn(self, asked, produced, machine, at_frame)
    }
}

/// The base policy with the model's memory of solidity under it.
///
/// A bot is `buttons` then `observe` and nothing else: it reads the machine, returns
/// one frame's latch value, and is then told what the game did with it. That envelope
/// is why a gym, an example and a test can all say "the bot" and mean the same
/// thing, and it is the seam Phase 3's skills will be added to.
///
/// The ledger is a field rather than an argument because it is what the bot *is*:
/// handing a bot someone else's refusals is the difference between a model that has
/// been taught and one that has not, and Phase 1 measured that difference as the
/// whole content of the claim.
#[derive(Debug)]
pub struct BaseBot {
    pub ledger: Resistance,
    look_columns: i16,
    hold_a: u64,
    asked: Option<Motion>,
    wall: bool,
    ledger_named_wall: bool,
}

impl Default for BaseBot {
    fn default() -> Self {
        Self::new(Resistance::default())
    }
}

impl BaseBot {
    /// A bot that starts out having been refused nothing.
    pub fn new(ledger: Resistance) -> Self {
        Self::with_look_columns(ledger, WALL_LOOK_COLUMNS)
    }

    /// The same bot, told how far ahead of its own body to believe a wall.
    ///
    /// Zero is the strictest reading: only the cell a refusal actually named is a
    /// report, and everything past it is an induction. A caller that wants to watch
    /// a model with no memory meet an obstacle for the first time asks for that, and
    /// gets a bot that is otherwise identical to this one.
    pub fn with_look_columns(ledger: Resistance, look_columns: i16) -> Self {
        Self {
            ledger,
            look_columns,
            hold_a: 0,
            asked: None,
            wall: false,
            ledger_named_wall: false,
        }
    }

    /// What the model sees, and what this frame's buttons will do about it.
    ///
    /// Call this immediately before `run_frame`: the buttons it returns are only
    /// valid for the frame whose state it just read.
    pub fn buttons(&mut self, machine: &NesMachine) -> ControllerButtons {
        let state = read_state(machine);
        let frame = snapshot(machine);
        let origin_x = scroll_x(&frame);
        let tiles = tile_grid(&frame, origin_x, 0);
        let (column, row) = player_tile(&state, origin_x);
        let columns = self.look_columns;
        self.wall = wall_within_reach(&frame, origin_x, &state, &self.ledger, columns);
        // The same question with the ledger wiped, so a yes here is something this
        // model was taught and not something the tile ids already carry.
        self.ledger_named_wall = self.wall
            && !wall_within_reach(&frame, origin_x, &state, &Resistance::default(), columns);
        let buttons = run_right_buttons(
            &state,
            machine,
            &tiles,
            column,
            row,
            self.wall,
            &mut self.hold_a,
        );
        self.asked = Some(Motion::asked(&state, buttons));
        buttons
    }

    /// Tell the bot what the game did with the last frame's buttons.
    ///
    /// `at_frame` is the frame id those buttons were issued on, which is what a
    /// refusal is recorded against, so that a claim about one can be replayed.
    ///
    /// This does not go through [`BaseBot::learn`], and the one line it adds is why:
    /// what the game is standing him on is a report the frame carries whether or not
    /// a policy decided anything about it, so a model that only learned on the frames
    /// it was asked about would go blind during every hand the game keeps for itself.
    pub fn observe(
        &mut self,
        produced: &SmbState,
        machine: &NesMachine,
        at_frame: u64,
    ) -> Option<Refusal> {
        let frame = snapshot(machine);
        let origin_x = scroll_x(&frame);
        self.ledger
            .observe_support(produced, &frame, origin_x, at_frame);
        let asked = self.asked.take()?;
        self.ledger
            .observe(asked, produced, &frame, origin_x, at_frame)
    }

    /// The same, for a frame whose buttons were decided by something other than
    /// [`BaseBot::buttons`]: a gym replays a recorded latch value rather than asking
    /// a policy, and still has to tell its model what the game did with it.
    pub fn learn(
        &mut self,
        asked: Motion,
        produced: &SmbState,
        machine: &NesMachine,
        at_frame: u64,
    ) -> Option<Refusal> {
        let frame = snapshot(machine);
        let origin_x = scroll_x(&frame);
        self.ledger
            .observe_support(produced, &frame, origin_x, at_frame);
        self.ledger
            .observe(asked, produced, &frame, origin_x, at_frame)
    }

    /// Whether the model saw something to stand against on the frame just acted.
    pub fn saw_wall(&self) -> bool {
        self.wall
    }

    /// Whether the model saw a wall *because of what it remembers*, on the frame
    /// just acted: the ledger said yes and the tile ids said no.
    ///
    /// This is the only observation that measures the ledger rather than the level,
    /// which is why Phase 1's test and example both watch for its first frame.
    pub fn ledger_named_wall(&self) -> bool {
        self.ledger_named_wall
    }
}
