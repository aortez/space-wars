//! The one unfinished game that people play at the standalone Chess board,
//! kept so that they can come back to it after changing scenarios or
//! restarting the application.
//!
//! A [`Checkpoint`] is a game as it stood after an action: the position it
//! began from, every move since, how it ended if it has, who plays each side
//! and the seed that varies the computers' play, and in a timed game the
//! players' [`Clocks`]. [`Checkpoint::encode`] writes it as a small JSON
//! document, and [`Checkpoint::decode`] reads one back. Decoding replays
//! every move through the rules and checks where they lead against what the
//! document says, so a document whose game could not have been played, or
//! that another version wrote, is refused rather than trusted.
//!
//! Only a game with a person on at least one side has a checkpoint. A game
//! between two computers is never kept.
//!
//! A [`Slot`] keeps one game's checkpoint in a file, [`FILE_NAME`] in the
//! directory that it is opened in, and writes each newer checkpoint on a
//! thread of its own.
//!
//! An untimed game's document is of version 1, which older builds read too,
//! and looks like this:
//!
//! ```json
//! {
//!   "version": 1,
//!   "game": "00000000000001a4",
//!   "white": "human",
//!   "black": "normal computer",
//!   "seed": "0123456789abcdef",
//!   "start": "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
//!   "moves": "e2e4 e7e5",
//!   "ending": null,
//!   "position": "rnbqkbnr/pppp1ppp/8/4p3/4P3/8/PPPP1PPP/RNBQKBNR w KQkq - 0 2",
//!   "result": "unfinished"
//! }
//! ```
//!
//! `moves` lists the moves in coordinate notation, `e7e8q` for a promotion,
//! with a space between each. A game that a player ended has an `ending`:
//! `{"resigned": "white"}`, or `{"claimed": "threefold"}` or
//! `{"claimed": "fifty moves"}` for a draw claim, with `"intended"` naming
//! the move that the claim was made with, if any. `position` and `result`
//! say where the moves lead, as FEN, and how the game stands. They are there
//! for people to read, and for the moves to be checked against.
//!
//! A timed game's document is of version 2. It has a `clock` after the
//! seed, which gives in milliseconds the time each side began with, the
//! time each of their moves adds and the time each has left:
//!
//! ```json
//!   "clock": {
//!     "base": 300000,
//!     "increment": 3000,
//!     "white": 296514,
//!     "black": 301250
//!   },
//! ```
//!
//! A timed game may end with `{"timed out": "black"}`, for the player to
//! move running out of time, who then has no time left.

#![forbid(unsafe_code)]

mod document;
mod slot;
pub mod station;
#[cfg(test)]
mod tests;

use std::fmt;
use std::time::Duration;

use engine_chess::search::Level;
use engine_chess::{Color, Game, Outcome, SNAPSHOT_VERSION, Snapshot, SnapshotError};

pub use slot::{FILE_NAME, Found, Refused, Slot, Status};

/// The newest version of the documents. [`Checkpoint::encode`] writes an
/// untimed game as version 1, so that older builds still read it, and a
/// timed game as version 2. A document of any other version is refused.
pub const VERSION: u32 = 2;

/// The most bytes that a document may have. The longest game that the rules
/// allow, 17,697 half-moves, takes under 90 KiB.
pub const MAX_BYTES: usize = 128 * 1024;

// A version 1 document holds its game as a version 1 snapshot of the rules
// does, and a version 2 document as a version 2 snapshot, which added
// running out of time. A new snapshot version needs a new document version,
// and a way to read the old one.
const _: () = assert!(SNAPSHOT_VERSION == 2);

/// Tells one kept game apart from every other. The host draws one for each
/// new game.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GameId(pub u64);

/// Who plays one side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Player {
    Human,
    /// The computer, which searches as hard as its level allows.
    Computer(Level),
}

/// Who plays each side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Players {
    pub white: Player,
    pub black: Player,
}

impl Players {
    /// Two people sharing the board.
    pub const HOT_SEAT: Self = Self {
        white: Player::Human,
        black: Player::Human,
    };

    pub fn of(self, color: Color) -> Player {
        match color {
            Color::White => self.white,
            Color::Black => self.black,
        }
    }

    /// Whether a person plays either side.
    pub fn include_a_human(self) -> bool {
        self.white == Player::Human || self.black == Player::Human
    }
}

/// How a timed game gives its players time: what each begins with, and
/// what each of their moves adds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TimeControl {
    pub base: Duration,
    pub increment: Duration,
}

/// The clocks of a timed game: how it is timed, and the time each side has
/// left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clocks {
    pub control: TimeControl,
    pub white: Duration,
    pub black: Duration,
}

impl Clocks {
    /// The clocks of a game timed by `control`, as it begins.
    pub fn new(control: TimeControl) -> Self {
        Self {
            control,
            white: control.base,
            black: control.base,
        }
    }

    /// The time `color` has left.
    pub fn left(&self, color: Color) -> Duration {
        match color {
            Color::White => self.white,
            Color::Black => self.black,
        }
    }

    /// The time `color` has left, to change.
    pub fn left_mut(&mut self, color: Color) -> &mut Duration {
        match color {
            Color::White => &mut self.white,
            Color::Black => &mut self.black,
        }
    }

    /// The clocks to the whole millisecond below, as a document holds them.
    fn in_millis(self) -> Self {
        let millis = |time: Duration| Duration::from_millis(time.as_millis() as u64);
        Self {
            control: TimeControl {
                base: millis(self.control.base),
                increment: millis(self.control.increment),
            },
            white: millis(self.white),
            black: millis(self.black),
        }
    }
}

/// A game with a person in it, as it stood after an action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checkpoint {
    id: GameId,
    players: Players,
    seed: u64,
    snapshot: Snapshot,
    /// Where the moves led, as FEN.
    position: String,
    outcome: Option<Outcome>,
    /// The players' clocks, in a timed game.
    clocks: Option<Clocks>,
}

impl Checkpoint {
    /// `game` as it stands, played by `players`, with `seed` to vary the
    /// computers' play. A game between two computers has no checkpoint.
    pub fn new(id: GameId, players: Players, seed: u64, game: &Game) -> Result<Self, NoHuman> {
        if !players.include_a_human() {
            return Err(NoHuman);
        }
        Ok(Self {
            id,
            players,
            seed,
            snapshot: game.snapshot(),
            position: game.position().to_string(),
            outcome: game.outcome(),
            clocks: None,
        })
    }

    /// The checkpoint of a timed game, with the players' `clocks` as they
    /// stood, to the whole millisecond below. A game that a player ran out
    /// of time in needs its clocks, or its document cannot be read back.
    pub fn with_clocks(self, clocks: Clocks) -> Self {
        Self {
            clocks: Some(clocks.in_millis()),
            ..self
        }
    }

    pub fn id(&self) -> GameId {
        self.id
    }

    pub fn players(&self) -> Players {
        self.players
    }

    pub fn seed(&self) -> u64 {
        self.seed
    }

    /// How many actions the game had accepted: its moves, and the
    /// resignation or claim that ended it, if one did.
    pub fn actions(&self) -> u32 {
        let ended = u32::from(self.snapshot.ending.is_some());
        self.snapshot.moves.len() as u32 + ended
    }

    /// How the game ended, if it has.
    pub fn outcome(&self) -> Option<Outcome> {
        self.outcome
    }

    /// The players' clocks, if the game is timed.
    pub fn clocks(&self) -> Option<Clocks> {
        self.clocks
    }

    /// Rebuilds the game, which numbers its revisions with `session`.
    pub fn restore(&self, session: u64) -> Game {
        Game::restore(session, &self.snapshot)
            .expect("a checkpoint is only made from a game that the rules accepted")
    }

    /// The document that [`Checkpoint::decode`] reads back.
    pub fn encode(&self) -> String {
        document::encode(self)
    }

    /// Reads a document that [`Checkpoint::encode`] wrote, refusing one whose
    /// game could not have been played or whose version is not this one's.
    pub fn decode(bytes: &[u8]) -> Result<Self, Unreadable> {
        document::decode(bytes)
    }
}

/// A game between two computers, which is never kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoHuman;

impl fmt::Display for NoHuman {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a game between two computers is not kept")
    }
}

impl std::error::Error for NoHuman {}

/// Why a document was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unreadable {
    /// The document has this many bytes, more than [`MAX_BYTES`].
    TooLarge(usize),
    /// The document is not JSON, or a field is missing, unknown or not of
    /// its form.
    Malformed(String),
    /// The document was written by a version that this one does not read.
    Version(u32),
    /// Neither side is played by a person.
    NoHuman,
    /// The move at this place in the list is not in coordinate notation.
    MoveText(usize),
    /// The moves or the ending could not have been played.
    Replay(SnapshotError),
    /// The moves do not lead to the document's position or result, or the
    /// player who ran out of time has time left.
    Inconsistent,
}

impl fmt::Display for Unreadable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge(bytes) => {
                write!(f, "the saved game has {bytes} bytes, more than {MAX_BYTES}")
            }
            Self::Malformed(reason) => write!(f, "the saved game is damaged: {reason}"),
            Self::Version(version) => write!(
                f,
                "the saved game is of version {version}, which this version cannot read"
            ),
            Self::NoHuman => f.write_str("the saved game has no human player"),
            Self::MoveText(index) => {
                write!(f, "move {} of the saved game is not a move", index + 1)
            }
            Self::Replay(error) => write!(f, "the saved game could not have been played: {error}"),
            Self::Inconsistent => f.write_str(
                "the saved game's moves do not lead to its position or result, \
                 or its player who ran out of time has time left",
            ),
        }
    }
}

impl std::error::Error for Unreadable {}
