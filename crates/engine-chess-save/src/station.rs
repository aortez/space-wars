//! A station's single LAN chess game. Only terms and ordered actions are
//! shared. The seat, unsent resignation, delivery state and partial turn
//! belong to this copy. All disk I/O runs on the Stations worker.
mod file;
#[cfg(test)]
mod tests;

pub use crate::document::{ClaimName as Claim, ColorName as Side, PlayerName as Seat};
use crate::{Clocks, Players, TimeControl};
use engine_chess::{Action, Color, Game, Move, Position};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::time::Duration;

pub use file::FILE_NAME;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Preset {
    Off,
    ThreePlusTwo,
    FivePlusThree,
    TenPlusFive,
    FifteenPlusTen,
}

impl Preset {
    pub const fn control(self) -> Option<TimeControl> {
        let (minutes, increment) = match self {
            Self::Off => return None,
            Self::ThreePlusTwo => (3, 2),
            Self::FivePlusThree => (5, 3),
            Self::TenPlusFive => (10, 5),
            Self::FifteenPlusTen => (15, 10),
        };
        Some(TimeControl {
            base: Duration::from_secs(minutes * 60),
            increment: Duration::from_secs(increment),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Terms {
    pub game: u64,
    pub seed: u64,
    pub white: Seat,
    pub black: Seat,
    pub time: Preset,
}

impl Terms {
    pub fn players(self) -> Players {
        Players {
            white: self.white.into(),
            black: self.black.into(),
        }
    }
}

/// The digest includes the terms and every elapsed time. Equal action
/// counts and even equal positions do not establish a shared history.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tip {
    pub game: u64,
    pub actions: u32,
    pub digest: [u8; 32],
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Play {
    Move {
        text: String,
    },
    Claim {
        claim: Claim,
        intended: Option<String>,
    },
    Resign {},
    Timeout {},
}

impl From<Action> for Play {
    fn from(action: Action) -> Self {
        match action {
            Action::Move(mv) => Self::Move {
                text: mv.to_string(),
            },
            Action::ClaimDraw { claim, intended } => Self::Claim {
                claim: claim.into(),
                intended: intended.map(|mv| mv.to_string()),
            },
            Action::Resign => Self::Resign {},
        }
    }
}

fn parse(text: &str) -> Result<Move, &'static str> {
    Move::parse(text)
        .filter(|m| m.to_string() == text)
        .ok_or("Malformed chess move")
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub actor: Side,
    pub play: Play,
    pub elapsed_ms: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Turn {
    pub before: Tip,
    pub entry: Entry,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    terms: Terms,
    local: Side,
    opponent: String,
    game: Game,
    clocks: Option<Clocks>,
    history: Vec<Entry>,
    tip: Tip,
    previous: Option<Tip>,
    partial_ms: u64,
    pending: bool,
    resigning: bool,
}

fn digest(previous: &[u8], item: impl Serialize) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(previous);
    hash.update(serde_json::to_vec(&item).expect("station chess records serialize"));
    hash.finalize().into()
}

impl Match {
    pub fn new(terms: Terms, local: Side, opponent: String) -> Result<Self, &'static str> {
        if !(1..=32).contains(&opponent.len())
            || !opponent.starts_with(|c: char| c.is_ascii_alphanumeric())
            || !opponent
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        {
            return Err("Invalid chess opponent");
        }
        Ok(Self {
            terms,
            local,
            opponent,
            game: Game::new(terms.game, Position::initial()),
            clocks: terms.time.control().map(Clocks::new),
            history: Vec::new(),
            tip: Tip {
                game: terms.game,
                actions: 0,
                digest: digest(b"station-chess-v1", terms),
            },
            previous: None,
            partial_ms: 0,
            pending: false,
            resigning: false,
        })
    }

    pub fn terms(&self) -> Terms {
        self.terms
    }
    pub fn local(&self) -> Side {
        self.local
    }
    pub fn opponent(&self) -> &str {
        &self.opponent
    }
    pub fn game(&self) -> &Game {
        &self.game
    }
    pub fn tip(&self) -> Tip {
        self.tip
    }
    pub fn pending(&self) -> bool {
        self.pending
    }
    pub fn resigning(&self) -> bool {
        self.resigning
    }
    pub fn partial_ms(&self) -> u64 {
        self.partial_ms
    }
    pub fn on_move(&self) -> Side {
        self.game.position().side_to_move().into()
    }
    pub fn clocks(&self) -> Option<Clocks> {
        let mut clocks = self.clocks?;
        *clocks.left_mut(self.on_move().into()) -= Duration::from_millis(self.partial_ms);
        Some(clocks)
    }

    pub fn last_turn(&self) -> Option<Turn> {
        Some(Turn {
            before: self.previous?,
            entry: self.history.last()?.clone(),
        })
    }

    pub fn request_resignation(&mut self) -> Result<(), &'static str> {
        if self.pending || self.on_move() == self.local || self.game.outcome().is_some() {
            return Err("Cannot request resignation");
        }
        self.resigning = true;
        Ok(())
    }

    /// Time already used on this turn, not a delta from a previous pause.
    pub fn hold(&mut self, elapsed_ms: u64) -> Result<(), &'static str> {
        if elapsed_ms < self.partial_ms
            || (elapsed_ms != 0
                && (self.game.outcome().is_some()
                    || self.clocks.is_none_or(|c| {
                        Duration::from_millis(elapsed_ms) >= c.left(self.on_move().into())
                    })))
        {
            return Err("Invalid partial turn time");
        }
        self.partial_ms = elapsed_ms;
        Ok(())
    }

    pub fn acknowledge(&mut self, tip: Tip) -> Result<(), &'static str> {
        if tip != self.tip {
            return Err("Chess histories differ");
        }
        self.pending = false;
        Ok(())
    }

    /// Only the station on move orders an action. The one exception to
    /// playing for oneself is returning a requested off-turn resignation.
    pub fn commit(&mut self, turn: &Turn) -> Result<(), &'static str> {
        if self.pending || self.local != self.on_move() || turn.before != self.tip {
            return Err("Not this station's turn");
        }
        self.apply(&turn.entry)?;
        self.pending = true;
        Ok(())
    }

    /// Returns false for a lost acknowledgement. The caller should send
    /// the same acknowledgement again, without charging either clock.
    pub fn receive(&mut self, turn: &Turn) -> Result<bool, &'static str> {
        if self.last_turn().as_ref() == Some(turn) && self.last_writer() != Some(self.local) {
            return Ok(false);
        }
        if self.local == self.on_move() || self.pending || turn.before != self.tip {
            return Err("Unexpected chess revision or sender");
        }
        if turn.entry.actor == self.local && !self.resigning {
            return Err("Peer cannot act for the local seat");
        }
        self.apply(&turn.entry)?;
        Ok(true)
    }

    fn last_writer(&self) -> Option<Side> {
        let entry = self.history.last()?;
        let next = self.game.position().side_to_move();
        Some(
            match entry.play {
                Play::Move { .. } => next.opposite(),
                _ => next,
            }
            .into(),
        )
    }

    fn apply(&mut self, entry: &Entry) -> Result<(), &'static str> {
        let actor: Color = entry.actor.into();
        let mover = self.game.position().side_to_move();
        if actor != mover && !matches!(entry.play, Play::Resign {}) {
            return Err("Wrong chess player");
        }
        let mut clocks = self.clocks;
        match (&mut clocks, entry.elapsed_ms, &entry.play) {
            (None, None, Play::Timeout {}) => return Err("Untimed game cannot time out"),
            (None, None, _) => {}
            (Some(c), Some(ms), play) => {
                let spent = Duration::from_millis(ms);
                let left = c.left(mover);
                if ms < self.partial_ms
                    || spent > left
                    || (left == spent) != matches!(play, Play::Timeout {})
                {
                    return Err("Invalid chess clock charge");
                }
                *c.left_mut(mover) -= spent;
                if matches!(play, Play::Move { .. }) {
                    let increment = c.control.increment;
                    *c.left_mut(mover) += increment;
                }
            }
            _ => return Err("Unexpected or missing chess clock charge"),
        }
        let revision = self.game.revision();
        match &entry.play {
            Play::Move { text } => self.game.apply(revision, actor, Action::Move(parse(text)?)),
            Play::Claim { claim, intended } => self.game.apply(
                revision,
                actor,
                Action::ClaimDraw {
                    claim: (*claim).into(),
                    intended: intended.as_deref().map(parse).transpose()?,
                },
            ),
            Play::Resign {} => self.game.apply(revision, actor, Action::Resign),
            Play::Timeout {} => self.game.run_out_of_time(revision, actor),
        }
        .map_err(|_| "Illegal chess action")?;
        self.previous = Some(self.tip);
        self.tip.actions += 1;
        self.tip.digest = digest(&self.tip.digest, entry);
        self.history.push(entry.clone());
        self.clocks = clocks;
        self.partial_ms = 0;
        self.resigning = false;
        Ok(())
    }
}
