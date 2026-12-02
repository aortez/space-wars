//! Standalone chess: one game on one board, with a person or the computer
//! playing each side, played with a cursor and taps.
//!
//! [`ChessState`] holds the game, who plays each side and the [`Controls`]:
//! where the cursor is, the piece picked up and any choice open on the
//! screen. The game alone decides what is legal. The controls only choose
//! actions for it, from presses of [`Button`]s, which keyboards and
//! controllers map onto, and from taps. A tap on a square does what moving
//! the cursor there and pressing Confirm would.
//!
//! The controls act for a person only on that person's turn, in a game that
//! is still on, and only in the position they were used in: once the game
//! moves on, a piece picked up before is put down. Two people at one screen
//! share the cursor, and whoever is to move uses it.
//!
//! While the computer is to move, it searches for its action on a thread of
//! its own, as hard as its [`Level`] allows, and plays it once the turn has
//! lasted [`MOVE_INTERVAL`] ([`computer`]).
//!
//! [`screen`] draws the board, the cursor, the panel of status and actions,
//! and any choice open. A move slides across the board for [`MOVE_TIME`],
//! though the game has played it already, so the slide never holds up the
//! next move.

#![forbid(unsafe_code)]

pub mod computer;
pub mod controls;
pub mod layout;
pub mod screen;
#[cfg(test)]
mod tests;

use std::time::Duration;

use engine_chess::{
    Action as GameAction, ActionError, Color, Game, PieceKind, Position, Revision, Transition,
};
use engine_chess_board::Presentation;
use engine_common::{
    Action, Observation, PointerPhase, RenderFrame, Scenario, StepResult, TickModel,
};

use computer::Turn;
pub use computer::{MOVE_INTERVAL, SEARCH_QUOTA};
pub use controls::{Button, Buttons};
use controls::{Context, Controls};
pub use engine_chess::search::Level;
pub use layout::{Layout, View};

/// The pieces a pawn may become, in the order they are offered.
pub const PROMOTIONS: [PieceKind; 4] = [
    PieceKind::Queen,
    PieceKind::Rook,
    PieceKind::Bishop,
    PieceKind::Knight,
];

/// How long a move takes to cross the board.
pub const MOVE_TIME: Duration = Duration::from_millis(250);

/// Who plays a side.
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
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChessConfig {
    pub players: Players,
    /// The position the game starts from.
    pub start: Position,
    pub view: View,
}

impl Default for ChessConfig {
    fn default() -> Self {
        Self {
            players: Players::HOT_SEAT,
            start: Position::initial(),
            view: View::default(),
        }
    }
}

/// What the client tells the scenario.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChessAction {
    /// The buttons held now, on every keyboard and controller together. The
    /// client sends these every tick. A button acts as it goes down.
    Hold(Buttons),
    /// One press of a button, as from a key that the host passes on.
    Press(Button),
    /// Play was interrupted, by a pause, a menu or the window losing focus.
    /// Whatever is held now must be let go before it acts.
    Interrupt,
}

/// The version of the actions' payloads, their first byte.
const ACTION_VERSION: u8 = 1;
const ACTION_HOLD: u32 = 1;
const ACTION_PRESS: u32 = 2;
const ACTION_INTERRUPT: u32 = 3;

impl ChessAction {
    pub fn encode(self) -> Action {
        match self {
            Self::Hold(held) => Action::scenario(ACTION_HOLD, vec![ACTION_VERSION, held.bits()]),
            Self::Press(button) => {
                Action::scenario(ACTION_PRESS, vec![ACTION_VERSION, button.index()])
            }
            Self::Interrupt => Action::scenario(ACTION_INTERRUPT, vec![ACTION_VERSION]),
        }
    }

    /// The chess action that `action` carries, if it carries one.
    pub fn decode(action: &Action) -> Option<Self> {
        let Action::Scenario { kind, payload } = action else {
            return None;
        };
        match (*kind, payload.as_slice()) {
            (ACTION_HOLD, &[ACTION_VERSION, bits]) => Buttons::from_bits(bits).map(Self::Hold),
            (ACTION_PRESS, &[ACTION_VERSION, index]) => Button::from_index(index).map(Self::Press),
            (ACTION_INTERRUPT, &[ACTION_VERSION]) => Some(Self::Interrupt),
            _ => None,
        }
    }
}

pub struct ChessScenario;

/// A game of chess on the screen: the game, who plays each side, the layout,
/// the controls, the last move on its way across the board and the
/// computer's turn.
#[derive(Debug)]
pub struct ChessState {
    game: Game,
    players: Players,
    layout: Layout,
    controls: Controls,
    /// How long the last move has been crossing the board, while it is. The
    /// move is only shown crossing: the game has played it, and the controls
    /// act on the position it reached.
    moving: Option<Duration>,
    /// Varies the computer's play from one game to another. It goes with
    /// the game: each search is seeded by it and by the number of actions
    /// the game has accepted.
    seed: u64,
    /// The turn of the side to move, while the computer plays it.
    turn: Option<Turn>,
}

impl ChessState {
    /// A game from `config.start`, numbered `session`, which also seeds the
    /// computer's play.
    pub fn new(config: ChessConfig, session: u64) -> Self {
        let game = Game::new(session, config.start);
        let layout = Layout::new(config.view);
        let controls = Controls::new(&Context {
            game: &game,
            players: config.players,
            layout: &layout,
        });
        Self {
            game,
            players: config.players,
            layout,
            controls,
            moving: None,
            seed: session,
            turn: None,
        }
    }

    pub fn game(&self) -> &Game {
        &self.game
    }

    pub fn players(&self) -> Players {
        self.players
    }

    /// The seed of the computer's play in this game.
    pub fn seed(&self) -> u64 {
        self.seed
    }

    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    pub fn controls(&self) -> &Controls {
        &self.controls
    }

    /// Lays the screen out again for `view`.
    pub fn set_view(&mut self, view: View) {
        self.layout = Layout::new(view);
    }

    /// Puts `game` on the board in place of the one there, played by
    /// `players`, with `seed` varying the computer's play. A game put back
    /// with the seed it had is played as it would have been. The controls
    /// start afresh, and buttons held now must be let go before they act.
    /// The computer's turn in the game replaced ends with it, and its turn
    /// in the new game begins with the next tick.
    pub fn start(&mut self, game: Game, players: Players, seed: u64) {
        self.game = game;
        self.players = players;
        self.seed = seed;
        self.controls = Controls::new(&Context {
            game: &self.game,
            players,
            layout: &self.layout,
        });
        self.moving = None;
        // The new game may share the old one's revision, so the old turn
        // must not stand for it.
        self.turn = None;
    }

    /// Carries out an action chosen other than with the controls, such as
    /// the computer's, by the game's rules. Whatever the controls had chosen
    /// in the position before is dropped.
    pub fn play(
        &mut self,
        revision: Revision,
        player: Color,
        action: GameAction,
    ) -> Result<Transition, ActionError> {
        let transition = self.game.apply(revision, player, action)?;
        self.sync();
        Ok(transition)
    }

    /// Whether Back would close a choice, stop a claim or put a piece down.
    pub fn can_go_back(&self) -> bool {
        self.controls.can_go_back()
    }

    /// What the board shows: the game as it stands, the piece picked up and
    /// the last move on its way.
    pub fn presentation(&self) -> Presentation {
        let Self {
            game,
            players,
            layout,
            controls,
            moving,
            ..
        } = self;
        Presentation {
            selection: controls.shown_selection(&Context {
                game,
                players: *players,
                layout,
            }),
            transition: moving.and_then(|time| {
                let progress = time.as_secs_f32() / MOVE_TIME.as_secs_f32();
                engine_chess_board::Transition::of_last_move(game, progress)
            }),
            ..Presentation::of(game)
        }
    }

    /// Catches up with the game. A move played since sets off across the
    /// board, and the computer's turn begins if it is to move.
    fn sync(&mut self) {
        let Self {
            game,
            players,
            layout,
            controls,
            moving,
            ..
        } = self;
        if game.revision() != controls.revision() {
            *moving =
                engine_chess_board::Transition::of_last_move(game, 0.0).map(|_| Duration::ZERO);
        }
        controls.sync(&Context {
            game,
            players: *players,
            layout,
        });
        self.think();
    }

    /// Begins the computer's turn once it is to move, and drops a turn that
    /// the game has left behind, which ends its search.
    fn think(&mut self) {
        let revision = self.game.revision();
        if self
            .turn
            .as_ref()
            .is_some_and(|turn| turn.revision() == revision)
        {
            return;
        }
        let mover = self.game.position().side_to_move();
        self.turn = match self.players.of(mover) {
            Player::Computer(level) if self.game.outcome().is_none() => {
                Turn::begin(&self.game, level, self.seed)
            }
            _ => None,
        };
    }

    /// Waits for the computer's search to take every quota set going, and
    /// returns how many steps it has taken, or `None` if the computer is
    /// not to move.
    #[cfg(test)]
    pub(crate) fn settle(&mut self) -> Option<u64> {
        self.turn.as_mut().map(Turn::settle)
    }

    /// Takes one action from the client and carries out what the controls
    /// choose with it.
    fn take(&mut self, action: &Action) {
        let Self {
            game,
            players,
            layout,
            controls,
            ..
        } = self;
        let context = Context {
            game,
            players: *players,
            layout,
        };
        let submit = match (ChessAction::decode(action), action) {
            (Some(ChessAction::Hold(held)), _) => controls.hold(&context, held),
            (Some(ChessAction::Press(button)), _) => controls.press(&context, button),
            (Some(ChessAction::Interrupt), _) => {
                controls.interrupt();
                None
            }
            (None, Action::Pointer(pointer)) if pointer.phase == PointerPhase::Press => {
                controls.tap(&context, pointer.position)
            }
            (None, _) => None,
        };
        let Some((player, action)) = submit else {
            return;
        };
        // The controls offer only what the rules allow in this revision, so
        // the game accepts it.
        let accepted = self
            .game
            .apply(self.controls.revision(), player, action)
            .is_ok();
        debug_assert!(accepted, "the game refused {action:?} by {player:?}");
        self.sync();
    }

    fn tick(&mut self, elapsed: Duration) {
        let Self {
            game,
            players,
            layout,
            controls,
            moving,
            ..
        } = self;
        controls.tick(
            &Context {
                game,
                players: *players,
                layout,
            },
            elapsed,
        );
        if let Some(time) = moving.as_mut() {
            *time += elapsed;
            if *time >= MOVE_TIME {
                *moving = None;
            }
        }
        let Some(decision) = self.turn.as_mut().and_then(|turn| turn.tick(elapsed)) else {
            return;
        };
        self.turn = None;
        // Whatever moves the game on drops its turn, so this turn is for the
        // game as it stands, and the game accepts what its search chose.
        let mover = self.game.position().side_to_move();
        let accepted = self.play(decision.revision, mover, decision.action).is_ok();
        debug_assert!(accepted, "the game refused the computer's {decision:?}");
    }
}

impl Scenario for ChessScenario {
    type State = ChessState;
    type Config = ChessConfig;

    fn init(config: Self::Config, seed: u64) -> Self::State {
        ChessState::new(config, seed)
    }

    fn step(state: &mut Self::State, actions: &[Action], dt: Duration) -> StepResult {
        state.sync();
        for action in actions {
            state.take(action);
        }
        state.tick(dt);
        StepResult::default()
    }

    fn observe(_state: &Self::State) -> Observation {
        Observation {
            payload: Vec::new(),
        }
    }

    fn render_frame(state: &Self::State) -> RenderFrame {
        screen::frame(state)
    }

    fn tick_model() -> TickModel {
        TickModel::FixedTimestep { hz: 60 }
    }
}
