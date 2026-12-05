//! The game kept for people to come back to: the last game with people in it
//! that the menu started or continued, as of its last action, or else what
//! the host found saved.
//!
//! The scenario keeps the game, and the host saves it: the scenario itself
//! reads and writes nothing. The host gives [`ChessConfig::kept`] what it
//! found, and after each step saves [`ChessState::kept`] if it has changed.
//! A game for people that the menu starts takes the place of the game kept
//! before, so the menu asks first while that game is unfinished, or while
//! what the host found could not be read. A game to watch is never kept, and
//! leaves the kept game as it was.
//!
//! A timed game is kept with its clocks as they stood at its last action,
//! or as they stood when the host last asked for them
//! ([`ChessState::keep_clocks`]).
//!
//! [`ChessConfig::kept`]: crate::ChessConfig::kept
//! [`ChessState::kept`]: crate::ChessState::kept
//! [`ChessState::keep_clocks`]: crate::ChessState::keep_clocks

#[cfg(test)]
mod tests;

use engine_chess::{Game, Revision};
use engine_chess_save::{Checkpoint, Clocks, Found, GameId};

use crate::Players;
use crate::menu::{Replaced, Saved};

#[derive(Debug)]
pub(crate) struct Kept {
    /// The kept game, as the host should save it, or what the host found.
    found: Found,
    /// The kept game, while it is the game on the board.
    on_board: Option<OnBoard>,
    /// Whether the last write of the kept game failed, as the host says.
    unsaved: bool,
    /// Whether a person has asked to try that write again, until the host
    /// takes the request.
    retry: bool,
}

/// The kept game on the board.
#[derive(Debug)]
struct OnBoard {
    id: GameId,
    /// The revision of the game that `found` was last taken at.
    taken_at: Option<Revision>,
}

impl Kept {
    /// What the host found saved, with the game on the board not kept.
    pub(crate) fn new(found: Found) -> Self {
        Self {
            found,
            on_board: None,
            unsaved: false,
            retry: false,
        }
    }

    pub(crate) fn found(&self) -> &Found {
        &self.found
    }

    pub(crate) fn is_on_board(&self) -> bool {
        self.on_board.is_some()
    }

    pub(crate) fn unsaved(&self) -> bool {
        self.unsaved
    }

    pub(crate) fn set_unsaved(&mut self, unsaved: bool) {
        self.unsaved = unsaved;
    }

    pub(crate) fn ask_retry(&mut self) {
        self.retry = true;
    }

    pub(crate) fn take_retry(&mut self) -> bool {
        std::mem::take(&mut self.retry)
    }

    /// The game on the board is no longer the kept game, which stays as it
    /// was.
    pub(crate) fn leave(&mut self) {
        self.on_board = None;
    }

    /// Keeps `game`, the game on the board, as game `id`: a new game in
    /// place of the game kept before, or the kept game put back.
    pub(crate) fn keep(
        &mut self,
        id: GameId,
        game: &Game,
        players: Players,
        seed: u64,
        clocks: Option<Clocks>,
    ) {
        self.on_board = Some(OnBoard { id, taken_at: None });
        self.take(game, players, seed, clocks);
    }

    /// Takes a checkpoint of `game`, the game on the board, with its
    /// `clocks`, if it is the kept game and has moved on since the last.
    pub(crate) fn take(
        &mut self,
        game: &Game,
        players: Players,
        seed: u64,
        clocks: Option<Clocks>,
    ) {
        let Some(on_board) = &mut self.on_board else {
            return;
        };
        // The game is taken once for each revision, rather than each step.
        if on_board.taken_at == Some(game.revision()) {
            return;
        }
        on_board.taken_at = Some(game.revision());
        let id = on_board.id;
        self.checkpoint(id, game, players, seed, clocks);
    }

    /// A checkpoint of `game` with its `clocks` as they stand, if it is
    /// the kept game and timed.
    pub(crate) fn with_clocks(
        &self,
        game: &Game,
        players: Players,
        seed: u64,
        clocks: Option<Clocks>,
    ) -> Option<Checkpoint> {
        let (Some(on_board), Some(clocks)) = (&self.on_board, clocks) else {
            return None;
        };
        let checkpoint = Checkpoint::new(on_board.id, players, seed, game).ok()?;
        Some(checkpoint.with_clocks(clocks))
    }

    /// Takes a checkpoint of `game` again with its `clocks` as they stand,
    /// if it is the kept game and timed.
    pub(crate) fn take_clocks(
        &mut self,
        game: &Game,
        players: Players,
        seed: u64,
        clocks: Option<Clocks>,
    ) {
        if let Some(checkpoint) = self.with_clocks(game, players, seed, clocks) {
            self.found = Found::Kept(checkpoint);
        }
    }

    fn checkpoint(
        &mut self,
        id: GameId,
        game: &Game,
        players: Players,
        seed: u64,
        clocks: Option<Clocks>,
    ) {
        // Only a game with a person in it is kept.
        if let Ok(checkpoint) = Checkpoint::new(id, players, seed, game) {
            self.found = Found::Kept(match clocks {
                Some(clocks) => checkpoint.with_clocks(clocks),
                None => checkpoint,
            });
        }
    }

    /// What the menu should know of the kept game.
    pub(crate) fn saved(&self) -> Saved {
        let unfinished = matches!(&self.found, Found::Kept(kept) if kept.outcome().is_none());
        Saved {
            can_continue: unfinished && !self.is_on_board(),
            replaces: match &self.found {
                Found::Kept(_) if unfinished => Some(Replaced::Unfinished),
                Found::Unreadable(_) => Some(Replaced::Unreadable),
                _ => None,
            },
            failed: self.unsaved,
        }
    }
}
