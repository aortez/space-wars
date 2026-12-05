//! What Clock publishes about a visit to its chess board: what the visit is
//! doing with the board, and the birds that came for it. And, between
//! visits as well as during them, the match the run keeps, how the last
//! visit to have gone ended, and why the last one asked for was turned away.

use serde::{Deserialize, Serialize};

use crate::ClockArenaUnavailable;

/// What a visit to the chess board is doing with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockChessPhase {
    /// The duck brings the board, packed in its case, and the crow flies
    /// in.
    Arriving,
    /// The case opens out into the board.
    Opening,
    /// The pieces come out onto their squares.
    Placing,
    /// The birds play.
    Playing,
    /// The pieces go back.
    Clearing,
    /// The board folds back into its case.
    Closing,
    /// The crow flies out, and the duck takes the case away.
    Leaving,
}

impl ClockChessPhase {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Arriving => "arriving",
            Self::Opening => "opening",
            Self::Placing => "placing",
            Self::Playing => "playing",
            Self::Clearing => "clearing",
            Self::Closing => "closing",
            Self::Leaving => "leaving",
        }
    }
}

/// A bird of a visit to the chess board.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockChessBird {
    Crow,
    Duck,
}

impl ClockChessBird {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Crow => "crow",
            Self::Duck => "duck",
        }
    }
}

/// What a bird of a visit to the chess board is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockChessPose {
    /// On its way to the board.
    Arriving,
    /// Setting the board up.
    Setting,
    /// At the board, between its moves.
    Waiting,
    /// Reaching for its piece and moving it.
    Moving,
    /// The game has ended, and the bird won it.
    Won,
    /// The game has ended, and the bird lost it.
    Lost,
    /// The game has ended in a draw.
    Drawn,
    /// Putting the board away.
    Packing,
    /// On its way out.
    Leaving,
}

impl ClockChessPose {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Arriving => "arriving",
            Self::Setting => "setting",
            Self::Waiting => "waiting",
            Self::Moving => "moving",
            Self::Won => "won",
            Self::Lost => "lost",
            Self::Drawn => "drawn",
            Self::Packing => "packing",
            Self::Leaving => "leaving",
        }
    }
}

/// A bird of a visit to the chess board, while it is in the scene. It
/// belongs to that visit: it is no crow or duck of a visit of its own, it is
/// in neither of their states, and nobody takes it over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockChessActor {
    pub bird: ClockChessBird,
    /// Whether the bird plays White.
    pub white: bool,
    pub pose: ClockChessPose,
    /// Where the bird is, in thousandths of a world unit: for the duck, the
    /// middle of its body, and for the crow, its feet.
    pub position_milli: [i32; 2],
    pub facing_right: bool,
    /// Whether the bird has the packed board with it.
    pub carrying: bool,
}

/// A visit to the chess board below the digits, with its board and the
/// birds that came for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockChessState {
    /// Which of the run's visits to the board this is, from one. Its board
    /// and its birds share it.
    pub visit_id: u64,
    /// Which of the run's matches the visit plays, from one.
    pub match_number: u64,
    pub phase: ClockChessPhase,
    /// Ticks into the phase.
    pub phase_tick: u64,
    /// How many actions the match's game has accepted.
    pub actions: u32,
    /// The board's place, in thousandths of a world unit: its left, bottom,
    /// right and top.
    pub board_milli: [i32; 4],
    /// The visit's birds that are in the scene, the crow before the duck.
    pub actors: Vec<ClockChessActor>,
    /// Ticks since the visit was admitted. Only ticks that move time count,
    /// so a pause holds them.
    #[serde(default)]
    pub elapsed_ticks: u64,
    /// Ticks left of the visit's ten minutes.
    #[serde(default)]
    pub remaining_ticks: u64,
    /// Why the visit began to go, once it has: why it is packing up, or
    /// ended where it stands if nothing had it pack up first.
    #[serde(default)]
    pub ending: Option<ClockChessEnding>,
}

/// A side at the chess board.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockChessColor {
    White,
    Black,
}

impl ClockChessColor {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::White => "white",
            Self::Black => "black",
        }
    }
}

/// What decided a game at the chess board.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockChessDecider {
    Checkmate,
    Resignation,
    Stalemate,
    /// Neither side could ever give checkmate with the pieces left.
    DeadPosition,
    FivefoldRepetition,
    SeventyFiveMoves,
    /// The bird to move claimed a draw, the same position having appeared
    /// three times.
    ThreefoldClaim,
    /// The bird to move claimed a draw after fifty moves of each side with
    /// no capture and no pawn move.
    FiftyMoveClaim,
    /// The side to move ran out of time, in a timed game of standalone
    /// chess.
    Timeout,
    /// The side to move ran out of time, but the other side could never
    /// have given checkmate with the pieces left.
    TimeoutVsInsufficientMaterial,
}

impl ClockChessDecider {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Checkmate => "checkmate",
            Self::Resignation => "resignation",
            Self::Stalemate => "stalemate",
            Self::DeadPosition => "dead-position",
            Self::FivefoldRepetition => "fivefold-repetition",
            Self::SeventyFiveMoves => "seventy-five-moves",
            Self::ThreefoldClaim => "threefold-claim",
            Self::FiftyMoveClaim => "fifty-move-claim",
            Self::Timeout => "timeout",
            Self::TimeoutVsInsufficientMaterial => "timeout-vs-insufficient-material",
        }
    }
}

/// How a game at the chess board ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockChessResult {
    /// The side that won, or none for a draw.
    pub winner: Option<ClockChessColor>,
    pub by: ClockChessDecider,
}

/// The match the run keeps at the chess board: the one being played, or
/// the last to have ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockChessMatchState {
    /// Which of the run's matches this is, from one.
    pub number: u64,
    /// The bird playing White.
    pub white: ClockChessBird,
    /// The side to move in the position as it stands.
    pub side_to_move: ClockChessColor,
    /// The number of the move to come, as chess counts moves: one for
    /// White's first and Black's reply, and one more after each of Black's
    /// moves.
    pub move_number: u32,
    /// How many actions the game has accepted: its moves, and a draw
    /// claimed or a resignation. Each makes a new revision of the position,
    /// so with the match's number this says which one the board shows.
    pub actions: u32,
    /// The last move played, from its square to its square and with the
    /// piece a pawn became, as `e2e4` or `e7e8q`.
    pub last_move: Option<String>,
    /// How the game ended, once it has.
    pub result: Option<ClockChessResult>,
    /// How many positions each bird's search looks at a move, drawn for each
    /// bird when the match began. The more positions, the stronger the play.
    #[serde(default)]
    pub positions: ClockChessPositions,
}

/// How many positions each bird at the chess board searches a move.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockChessPositions {
    pub crow: u64,
    pub duck: u64,
}

/// Why a visit to the chess board packed up, or ended where it stood.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockChessEnding {
    /// The game ended, and the birds took the result in.
    GameOver,
    /// Play stopped before the game ended, or the visit's match was no
    /// longer the one in hand.
    PlayStopped,
    /// Its time for play was up, 9 minutes 50 seconds in.
    TimeUp,
    /// The board was not set up, with both birds at their seats, within ten
    /// seconds of the visit's admission.
    SetupLate,
    /// Something stood in the board's place, a bird's room or the duck's way
    /// out.
    Taken,
    /// The floor no longer held up the crow's room.
    CrowFloor,
    /// The crow was late to its seat, or its body left the scene some other
    /// way than the crow flies out.
    Crow,
    /// The duck was late, or stuck with the case, or its body left the
    /// scene.
    Duck,
    /// The floor no longer held up what the duck stands on and walks along.
    Floor,
    /// The visit was still in the scene at the end of its ten minutes.
    OutOfTime,
    /// Next asked the birds to pack up.
    Next,
    /// A player pressed to join, and the birds made room.
    Player,
    /// Chess was switched off.
    SwitchedOff,
    /// A resize ended the visit at once.
    Resized,
}

impl ClockChessEnding {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::GameOver => "game-over",
            Self::PlayStopped => "play-stopped",
            Self::TimeUp => "time-up",
            Self::SetupLate => "setup-late",
            Self::Taken => "taken",
            Self::CrowFloor => "crow-floor",
            Self::Crow => "crow",
            Self::Duck => "duck",
            Self::Floor => "floor",
            Self::OutOfTime => "out-of-time",
            Self::Next => "next",
            Self::Player => "player",
            Self::SwitchedOff => "switched-off",
            Self::Resized => "resized",
        }
    }
}

/// How a visit to the chess board that has gone ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockChessDeparture {
    /// Which of the run's visits it was.
    pub visit_id: u64,
    /// The simulation tick in which it left.
    pub tick: u64,
    /// How long it stayed, in ticks that move time.
    pub elapsed_ticks: u64,
    /// Why it began to go: why it packed up, or ended where it stood if
    /// nothing had it pack up first.
    pub ending: ClockChessEnding,
    /// Why it ended where it stood, its birds and board taken out of the
    /// arena at once, if it did.
    pub cut_short: Option<ClockChessEnding>,
}

/// Why a visit to the chess board was turned away. The birds wait for
/// every other visitor and event to go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockChessRefusal {
    /// A visit was at the board already.
    Busy,
    /// A player's duck was in the scene.
    Player,
    /// A duck was visiting.
    Duck,
    /// A crow was visiting.
    Crow,
    /// A spider was visiting.
    Spider,
    /// A spaceling a Tanks fight left behind was in the scene.
    Stranded,
    /// An event was under way.
    Event,
    /// The view had no room below the face for a board whose pieces can be
    /// read.
    TooSmall,
    /// Every place for the board was taken, unsupported or wet, or left a
    /// bird without its room or its way in.
    NoRoom,
    /// The arena could not take the board.
    Arena(ClockArenaUnavailable),
}

impl ClockChessRefusal {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Busy => "busy",
            Self::Player => "player",
            Self::Duck => "duck",
            Self::Crow => "crow",
            Self::Spider => "spider",
            Self::Stranded => "stranded",
            Self::Event => "event",
            Self::TooSmall => "too-small",
            Self::NoRoom => "no-room",
            Self::Arena(_) => "arena",
        }
    }
}

/// A visit to the chess board that was asked for and turned away.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockChessRefused {
    /// The simulation tick in which it was turned away.
    pub tick: u64,
    pub refusal: ClockChessRefusal,
}

/// The run's chess, between visits as well as during them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockChessRunState {
    /// How many visits to the board the run has admitted.
    pub visits: u64,
    /// The match in hand, once the run has one.
    pub current_match: Option<ClockChessMatchState>,
    /// The last visit to have gone, and how it ended.
    pub last_departure: Option<ClockChessDeparture>,
    /// The last visit asked for that was turned away, and why.
    pub last_refusal: Option<ClockChessRefused>,
}
