//! The JSON document that holds a checkpoint.

use std::fmt;

use engine_chess::search::Level;
use engine_chess::{
    Color, DrawClaim, DrawReason, Ending, Game, Move, Outcome, SNAPSHOT_VERSION, Snapshot,
};
use serde::{Deserialize, Serialize};

use crate::{Checkpoint, GameId, MAX_BYTES, Player, Players, Unreadable, VERSION};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    version: u32,
    game: String,
    white: PlayerName,
    black: PlayerName,
    seed: String,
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

#[derive(Clone, Copy, Serialize, Deserialize)]
enum PlayerName {
    #[serde(rename = "human")]
    Human,
    #[serde(rename = "easy computer")]
    EasyComputer,
    #[serde(rename = "normal computer")]
    NormalComputer,
    #[serde(rename = "hard computer")]
    HardComputer,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum ColorName {
    White,
    Black,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
enum ClaimName {
    #[serde(rename = "threefold")]
    Threefold,
    #[serde(rename = "fifty moves")]
    FiftyMoves,
}

/// Either `resigned`, or `claimed` with `intended` if the claim named a move.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct EndingFields {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    resigned: Option<ColorName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    claimed: Option<ClaimName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    intended: Option<String>,
}

pub(crate) fn encode(checkpoint: &Checkpoint) -> String {
    let snapshot = &checkpoint.snapshot;
    let moves: Vec<String> = snapshot.moves.iter().map(Move::to_string).collect();
    let document = Document {
        version: VERSION,
        game: hex(checkpoint.id.0),
        white: checkpoint.players.white.into(),
        black: checkpoint.players.black.into(),
        seed: hex(checkpoint.seed),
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
    if header.version != VERSION {
        return Err(Unreadable::Version(header.version));
    }
    let document: Document = serde_json::from_slice(bytes).map_err(malformed)?;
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
    let snapshot = Snapshot {
        version: SNAPSHOT_VERSION,
        start: document.start,
        moves,
        ending: document.ending.map(ending).transpose()?,
    };
    let game = Game::restore(0, &snapshot).map_err(Unreadable::Replay)?;
    let checkpoint =
        Checkpoint::new(GameId(id), players, seed, &game).expect("a human plays a side");
    if checkpoint.position != document.position || result(checkpoint.outcome) != document.result {
        return Err(Unreadable::Inconsistent);
    }
    Ok(checkpoint)
}

fn malformed(reason: impl fmt::Display) -> Unreadable {
    Unreadable::Malformed(reason.to_string())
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
        },
        Ending::DrawClaimed { claim, intended } => EndingFields {
            resigned: None,
            claimed: Some(claim.into()),
            intended: intended.map(|mv| mv.to_string()),
        },
    }
}

fn ending(fields: EndingFields) -> Result<Ending, Unreadable> {
    match fields {
        EndingFields {
            resigned: Some(player),
            claimed: None,
            intended: None,
        } => Ok(Ending::Resigned(player.into())),
        EndingFields {
            resigned: None,
            claimed: Some(claim),
            intended,
        } => {
            let intended = intended
                .map(|text| Move::parse(&text).ok_or_else(|| malformed("intended is not a move")))
                .transpose()?;
            Ok(Ending::DrawClaimed {
                claim: claim.into(),
                intended,
            })
        }
        _ => Err(malformed("an ending is either resigned or claimed")),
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
        Outcome::Draw(reason) => match reason {
            DrawReason::Stalemate => "drawn by stalemate",
            DrawReason::DeadPosition => "drawn, as neither side can checkmate",
            DrawReason::FivefoldRepetition => "drawn by fivefold repetition",
            DrawReason::SeventyFiveMoves => "drawn under the seventy-five-move rule",
            DrawReason::ThreefoldClaim => "drawn by a claim of threefold repetition",
            DrawReason::FiftyMoveClaim => "drawn by a claim under the fifty-move rule",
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
