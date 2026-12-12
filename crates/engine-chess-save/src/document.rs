//! The JSON document that holds a checkpoint.

use std::fmt;
use std::time::Duration;

use engine_chess::search::Level;
use engine_chess::{Color, DrawClaim, DrawReason, Ending, Game, Move, Outcome, Snapshot};
use serde::{Deserialize, Serialize};

use crate::{
    Checkpoint, Clocks, GameId, MAX_BYTES, Player, Players, TimeControl, Unreadable, VERSION,
};

/// The version of an untimed game's document, which has no clock.
const UNTIMED: u32 = 1;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    version: u32,
    game: String,
    white: PlayerName,
    black: PlayerName,
    seed: String,
    /// The clocks of a timed game, in a document of version 2.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    clock: Option<ClockFields>,
    start: String,
    moves: String,
    ending: Option<EndingFields>,
    position: String,
    result: String,
}

/// The one field read before the rest, so that a document of another version
/// is refused for its version rather than for fields that version changed.
#[derive(Deserialize)]
struct Header {
    version: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlayerName {
    #[serde(rename = "human")]
    Human,
    #[serde(rename = "easy computer")]
    EasyComputer,
    #[serde(rename = "normal computer")]
    NormalComputer,
    #[serde(rename = "hard computer")]
    HardComputer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorName {
    White,
    Black,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClaimName {
    #[serde(rename = "threefold")]
    Threefold,
    #[serde(rename = "fifty moves")]
    FiftyMoves,
}

/// Milliseconds: the time each side began with, the time each of their
/// moves adds, and the time each has left.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ClockFields {
    base: u64,
    increment: u64,
    white: u64,
    black: u64,
}

/// One of `resigned`; `claimed`, with `intended` if the claim named a move;
/// or `timed out`.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct EndingFields {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    resigned: Option<ColorName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    claimed: Option<ClaimName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    intended: Option<String>,
    #[serde(rename = "timed out", default, skip_serializing_if = "Option::is_none")]
    timed_out: Option<ColorName>,
}

pub(crate) fn encode(checkpoint: &Checkpoint) -> String {
    let snapshot = &checkpoint.snapshot;
    let moves: Vec<String> = snapshot.moves.iter().map(Move::to_string).collect();
    let document = Document {
        version: if checkpoint.clocks.is_some() {
            VERSION
        } else {
            UNTIMED
        },
        game: hex(checkpoint.id.0),
        white: checkpoint.players.white.into(),
        black: checkpoint.players.black.into(),
        seed: hex(checkpoint.seed),
        clock: checkpoint.clocks.map(|clocks| ClockFields {
            base: millis(clocks.control.base),
            increment: millis(clocks.control.increment),
            white: millis(clocks.white),
            black: millis(clocks.black),
        }),
        start: snapshot.start.clone(),
        moves: moves.join(" "),
        ending: snapshot.ending.map(ending_fields),
        position: checkpoint.position.clone(),
        result: result(checkpoint.outcome),
    };
    let mut text = serde_json::to_string_pretty(&document).expect("JSON can hold every document");
    text.push('\n');
    text
}

pub(crate) fn decode(bytes: &[u8]) -> Result<Checkpoint, Unreadable> {
    if bytes.len() > MAX_BYTES {
        return Err(Unreadable::TooLarge(bytes.len()));
    }
    let header: Header = serde_json::from_slice(bytes).map_err(malformed)?;
    if !(UNTIMED..=VERSION).contains(&header.version) {
        return Err(Unreadable::Version(header.version));
    }
    let document: Document = serde_json::from_slice(bytes).map_err(malformed)?;
    let clocks = match (document.version, document.clock) {
        (UNTIMED, None) => None,
        (UNTIMED, Some(_)) => return Err(malformed("an untimed game has no clock")),
        (_, None) => return Err(malformed("a timed game has a clock")),
        (_, Some(clock)) => Some(Clocks {
            control: TimeControl {
                base: Duration::from_millis(clock.base),
                increment: Duration::from_millis(clock.increment),
            },
            white: Duration::from_millis(clock.white),
            black: Duration::from_millis(clock.black),
        }),
    };
    let id = unhex(&document.game).ok_or_else(|| malformed("game is not 16 hexadecimal digits"))?;
    let seed =
        unhex(&document.seed).ok_or_else(|| malformed("seed is not 16 hexadecimal digits"))?;
    let players = Players {
        white: document.white.into(),
        black: document.black.into(),
    };
    if !players.include_a_human() {
        return Err(Unreadable::NoHuman);
    }
    let moves = if document.moves.is_empty() {
        Vec::new()
    } else {
        document
            .moves
            .split(' ')
            .enumerate()
            .map(|(index, text)| Move::parse(text).ok_or(Unreadable::MoveText(index)))
            .collect::<Result<_, _>>()?
    };
    // A document's version is the version of the snapshot it holds.
    let snapshot = Snapshot {
        version: document.version,
        start: document.start,
        moves,
        ending: document.ending.map(ending).transpose()?,
    };
    let game = Game::restore(0, &snapshot).map_err(Unreadable::Replay)?;
    let mut checkpoint =
        Checkpoint::new(GameId(id), players, seed, &game).expect("a human plays a side");
    checkpoint.clocks = clocks;
    let timed_out_with_time = match (snapshot.ending, clocks) {
        (Some(Ending::TimedOut(player)), Some(clocks)) => !clocks.left(player).is_zero(),
        _ => false,
    };
    if checkpoint.position != document.position
        || result(checkpoint.outcome) != document.result
        || timed_out_with_time
    {
        return Err(Unreadable::Inconsistent);
    }
    Ok(checkpoint)
}

fn malformed(reason: impl fmt::Display) -> Unreadable {
    Unreadable::Malformed(reason.to_string())
}

fn millis(time: Duration) -> u64 {
    u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
}

fn hex(value: u64) -> String {
    format!("{value:016x}")
}

fn unhex(text: &str) -> Option<u64> {
    let digits = text.len() == 16
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    digits.then(|| u64::from_str_radix(text, 16).ok()).flatten()
}

fn ending_fields(ending: Ending) -> EndingFields {
    match ending {
        Ending::Resigned(player) => EndingFields {
            resigned: Some(player.into()),
            claimed: None,
            intended: None,
            timed_out: None,
        },
        Ending::DrawClaimed { claim, intended } => EndingFields {
            resigned: None,
            claimed: Some(claim.into()),
            intended: intended.map(|mv| mv.to_string()),
            timed_out: None,
        },
        Ending::TimedOut(player) => EndingFields {
            resigned: None,
            claimed: None,
            intended: None,
            timed_out: Some(player.into()),
        },
    }
}

fn ending(fields: EndingFields) -> Result<Ending, Unreadable> {
    match fields {
        EndingFields {
            resigned: Some(player),
            claimed: None,
            intended: None,
            timed_out: None,
        } => Ok(Ending::Resigned(player.into())),
        EndingFields {
            resigned: None,
            claimed: Some(claim),
            intended,
            timed_out: None,
        } => {
            let intended = intended
                .map(|text| Move::parse(&text).ok_or_else(|| malformed("intended is not a move")))
                .transpose()?;
            Ok(Ending::DrawClaimed {
                claim: claim.into(),
                intended,
            })
        }
        EndingFields {
            resigned: None,
            claimed: None,
            intended: None,
            timed_out: Some(player),
        } => Ok(Ending::TimedOut(player.into())),
        _ => Err(malformed(
            "an ending is one of resigned, claimed or timed out",
        )),
    }
}

/// How the game stands, as people say it.
fn result(outcome: Option<Outcome>) -> String {
    let color = |color| match color {
        Color::White => "white",
        Color::Black => "black",
    };
    let Some(outcome) = outcome else {
        return "unfinished".into();
    };
    match outcome {
        Outcome::Checkmate { winner } => format!("{} won by checkmate", color(winner)),
        Outcome::Resignation { winner } => format!("{} won by resignation", color(winner)),
        Outcome::Timeout { winner } => format!("{} won on time", color(winner)),
        Outcome::Draw(reason) => match reason {
            DrawReason::Stalemate => "drawn by stalemate",
            DrawReason::DeadPosition => "drawn, as neither side can checkmate",
            DrawReason::FivefoldRepetition => "drawn by fivefold repetition",
            DrawReason::SeventyFiveMoves => "drawn under the seventy-five-move rule",
            DrawReason::ThreefoldClaim => "drawn by a claim of threefold repetition",
            DrawReason::FiftyMoveClaim => "drawn by a claim under the fifty-move rule",
            DrawReason::TimeoutVsInsufficientMaterial => {
                "drawn on time, as the side with time left cannot checkmate"
            }
        }
        .into(),
    }
}

impl From<Player> for PlayerName {
    fn from(player: Player) -> Self {
        match player {
            Player::Human => Self::Human,
            Player::Computer(Level::Easy) => Self::EasyComputer,
            Player::Computer(Level::Normal) => Self::NormalComputer,
            Player::Computer(Level::Hard) => Self::HardComputer,
        }
    }
}

impl From<PlayerName> for Player {
    fn from(name: PlayerName) -> Self {
        match name {
            PlayerName::Human => Self::Human,
            PlayerName::EasyComputer => Self::Computer(Level::Easy),
            PlayerName::NormalComputer => Self::Computer(Level::Normal),
            PlayerName::HardComputer => Self::Computer(Level::Hard),
        }
    }
}

impl From<Color> for ColorName {
    fn from(color: Color) -> Self {
        match color {
            Color::White => Self::White,
            Color::Black => Self::Black,
        }
    }
}

impl From<ColorName> for Color {
    fn from(name: ColorName) -> Self {
        match name {
            ColorName::White => Self::White,
            ColorName::Black => Self::Black,
        }
    }
}

impl From<DrawClaim> for ClaimName {
    fn from(claim: DrawClaim) -> Self {
        match claim {
            DrawClaim::Threefold => Self::Threefold,
            DrawClaim::FiftyMoves => Self::FiftyMoves,
        }
    }
}

impl From<ClaimName> for DrawClaim {
    fn from(name: ClaimName) -> Self {
        match name {
            ClaimName::Threefold => Self::Threefold,
            ClaimName::FiftyMoves => Self::FiftyMoves,
        }
    }
}
