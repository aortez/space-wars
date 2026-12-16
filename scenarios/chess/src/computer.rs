//! The computer's turns. While the computer is to move, a search for its
//! action runs on a thread of its own, and the computer plays what the
//! search chose once the turn has lasted [`MOVE_INTERVAL`].
//!
//! The search takes [`SEARCH_QUOTA`] positions for each tick of play, so a
//! pause holds it, and it runs to the end that its level sets before the
//! computer plays. What the computer plays therefore depends on the game,
//! the level and the seed alone, never on how fast the machine is: a slow
//! machine only plays later. The seed goes with the game, and each search
//! is seeded by it and by the number of actions the game has accepted. So
//! the same game is played the same way again, even when it is put back on
//! the board under another number.
//!
//! The search works on a copy of the game, so the game may change while it
//! runs. A turn is for one revision of the game, and the scenario drops it,
//! which ends its search, as soon as the game moves on, as when a person
//! resigns or a new game takes the board. The game would refuse an action
//! chosen for a revision it has left behind.

#[cfg(test)]
mod tests;

use std::fmt;
use std::time::Duration;

use engine_chess::search::{Decision, Level, SearchJob, Settings};
use engine_chess::{Game, Revision};
use engine_common::ChessStrengthStop;
use engine_common::background::{Background, Steps};

/// The least time from the move before, or from the start of the game, to
/// the computer's move, so that the people at the board can follow the
/// game. A search that takes longer makes the move later still. The
/// interval never cuts a search short.
pub const MOVE_INTERVAL: Duration = Duration::from_secs(1);

/// The positions the computer's search looks at for each tick of play.
/// By the search's own measurements, that is about a tick's work on a
/// Raspberry Pi 4, the slowest machine the game runs on. Easy's and
/// Normal's searches end within the first quota. Hard's million positions
/// take 63 quotas, a little over a second, on any machine that keeps up.
pub const SEARCH_QUOTA: u64 = 16_000;

/// Maps a discrete watch strength stop onto calibrated search settings matching
/// Clock's 1k–100k curve and Chess's 1M Hard level.
pub fn search_settings(stop: ChessStrengthStop) -> Settings {
    match stop {
        ChessStrengthStop::Nodes1k => Settings {
            nodes: 1_000,
            margin: 40,
            ..Level::Normal.settings()
        },
        ChessStrengthStop::Nodes3k => Settings {
            nodes: 3_000,
            margin: 35,
            ..Level::Normal.settings()
        },
        ChessStrengthStop::Nodes10k => Level::Normal.settings(),
        ChessStrengthStop::Nodes30k => Settings {
            nodes: 30_000,
            margin: 25,
            ..Level::Normal.settings()
        },
        ChessStrengthStop::Nodes100k => Settings {
            nodes: 100_000,
            margin: 20,
            ..Level::Normal.settings()
        },
        ChessStrengthStop::Nodes300k => Settings {
            nodes: 300_000,
            margin: 14,
            table_bits: 18,
            ..Level::Normal.settings()
        },
        ChessStrengthStop::Nodes1m => Level::Hard.settings(),
    }
}

/// Coarse `Level` corresponding to a discrete search-budget stop.
pub const fn level_for_stop(stop: ChessStrengthStop) -> Level {
    match stop {
        ChessStrengthStop::Nodes1k | ChessStrengthStop::Nodes3k => Level::Easy,
        ChessStrengthStop::Nodes10k
        | ChessStrengthStop::Nodes30k
        | ChessStrengthStop::Nodes100k => Level::Normal,
        ChessStrengthStop::Nodes300k | ChessStrengthStop::Nodes1m => Level::Hard,
    }
}

/// A turn of a side the computer plays: the search for its action, and how
/// long the turn has lasted.
pub(crate) struct Turn {
    /// The state of the game the turn is for.
    revision: Revision,
    search: Background<Search>,
    /// The time in play since the turn began.
    time: Duration,
}

impl Turn {
    /// Begins the turn of the player to move in `game`, who searches as
    /// hard as `level` allows, with the game's `seed`. Returns `None` if
    /// the game is over.
    pub(crate) fn begin(game: &Game, level: Level, seed: u64) -> Option<Self> {
        Self::begin_with_settings(game, level.settings(), seed)
    }

    /// Begins the turn of the player to move in `game` using explicit search
    /// `settings`. Returns `None` if the game is over.
    pub(crate) fn begin_with_settings(game: &Game, settings: Settings, seed: u64) -> Option<Self> {
        let revision = game.revision();
        let job = SearchJob::new(game, settings, search_seed(seed, revision.actions))?;
        Some(Self {
            revision,
            search: Background::start(Search(job), SEARCH_QUOTA),
            time: Duration::ZERO,
        })
    }

    pub(crate) fn revision(&self) -> Revision {
        self.revision
    }

    /// Whether the search had chosen the computer's action by the turn's
    /// last tick, so that the action waits only for the interval.
    pub(crate) fn has_chosen(&self) -> bool {
        self.search.last().finished
    }

    /// Lets `elapsed` of play pass and sets the search's next quota going.
    /// Returns what the computer plays once the search has finished and the
    /// turn has lasted [`MOVE_INTERVAL`].
    pub(crate) fn tick(&mut self, elapsed: Duration) -> Option<Decision> {
        self.time += elapsed;
        let report = self.search.advance();
        (report.finished && self.time >= MOVE_INTERVAL).then_some(report.output)
    }

    /// Waits for the search to take every quota set going, so that what
    /// follows is the same on any machine, and returns how many steps the
    /// search has taken.
    #[cfg(test)]
    pub(crate) fn settle(&mut self) -> u64 {
        self.search.wait().steps
    }
}

impl fmt::Debug for Turn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Turn")
            .field("revision", &self.revision)
            .field("time", &self.time)
            .finish_non_exhaustive()
    }
}

/// The seed of the search for a game's next action, once it has accepted
/// `actions` actions, in a game with `seed`. The search mixes its seed with
/// the position it starts from, so this need only differ from one action to
/// the next and from one game's seed to another's.
pub(crate) fn search_seed(seed: u64, actions: u32) -> u64 {
    seed ^ u64::from(actions).wrapping_mul(0x9e37_79b9_7f4a_7c15)
}

/// A search for an action, as work for a thread.
struct Search(SearchJob);

impl Steps for Search {
    type Output = Decision;

    fn step(&mut self) {
        self.0.step();
    }

    fn is_finished(&self) -> bool {
        self.0.is_finished()
    }

    fn output(&self) -> Decision {
        self.0
            .decision()
            .copied()
            .unwrap_or_else(|| self.0.best_so_far())
    }
}
