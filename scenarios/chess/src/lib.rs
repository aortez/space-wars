//! Standalone chess: one game on one board, with a person or the computer
//! playing each side, played with a cursor and taps.
//!
//! [`ChessState`] holds the game, who plays each side and the [`Controls`]:
//! where the cursor is, the piece picked up and any choice open on the
//! screen. The game alone decides what is legal. The controls only choose
//! actions for it, from presses of [`Button`]s, which keyboards and
//! controllers map onto, and from taps. A tap on a square does what moving
//! the cursor there and pressing Confirm would. A tap reaches the
//! [`Target`] under it, and the control API reaches targets by the same
//! path ([`targets`]).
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
//! Chess's [`menu`] chooses the games: a new game for people to play, or a
//! game between two computers to watch. The game under the menu waits while
//! it is open. Each game the menu starts takes a new number and a new seed,
//! drawn in turn from the number that the scenario starts with.
//!
//! A game with people in it may be timed. Each side then has a clock, which
//! runs while that side is to move, and gains the time control's increment
//! as the game accepts each of that side's moves. The clocks count only time
//! in play, as the sum of the scenario's steps, so they stop while the game
//! waits under the menu, while the host pauses play and once the game is
//! over. A side whose time runs out has run out of time, which the rules
//! judge. A game between two computers is never timed.
//!
//! The scenario keeps one game with people in it for them to come back to
//! ([`kept`]), and the menu offers to continue it while it is unfinished.
//! The host saves the kept game: the scenario itself reads and writes
//! nothing.
//!
//! [`screen`] draws the board, the cursor, the panel of status and actions,
//! and any choice open. A move slides across the board for [`MOVE_TIME`],
//! though the game has played it already, so the slide never holds up the
//! next move.

#![forbid(unsafe_code)]

pub mod birds;
pub mod computer;
pub mod controls;
pub mod kept;
pub mod keys;
pub mod layout;
pub mod menu;
pub mod screen;
pub mod station;
pub mod targets;
#[cfg(test)]
mod tests;

use std::time::Duration;

use engine_chess::{
    Action as GameAction, ActionError, Color, Game, PieceKind, Position, Revision, Square,
    Transition,
};
use engine_chess_board::Presentation;
use engine_chess_save::{Checkpoint, Found, GameId};
pub use engine_chess_save::{Clocks, TimeControl};
use engine_common::{
    Action, ChessSettings, Observation, PointerPhase, RenderFrame, Scenario, StepResult, TickModel,
};

use birds::{Bird, MatchBirds};
use computer::Turn;
pub use computer::{MOVE_INTERVAL, SEARCH_QUOTA};
use controls::{Chosen, Context, Controls, Focus, Modal};
pub use engine_chess::search::Level;
pub use engine_chess_save::{Player, Players};
use kept::Kept;
pub use keys::{Button, Buttons};
use layout::DialogButton;
pub use layout::{Layout, View};
use menu::{Menu, Pick};
pub use targets::Target;

/// The pieces a pawn may become, in the order they are offered.
pub const PROMOTIONS: [PieceKind; 4] = [
    PieceKind::Queen,
    PieceKind::Rook,
    PieceKind::Bishop,
    PieceKind::Knight,
];

/// How long a move takes to cross the board.
pub const MOVE_TIME: Duration = Duration::from_millis(250);

/// How long a game between two computers shows its result before they play
/// again. Only time in play counts: neither a pause nor the menu does.
pub const RESULT_HOLD: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, PartialEq)]
pub struct ChessConfig {
    pub players: Players,
    /// The position the game starts from.
    pub start: Position,
    pub view: View,
    /// Whether the scenario opens on its menu, to choose a game, rather than
    /// on the game of `players` from `start`. That game then waits under the
    /// menu, which cannot go back to it.
    pub menu: bool,
    /// What the host found saved as the scenario began.
    pub kept: Found,
    /// Configured Duck and Crow strength ranges for Watch / Auto-start matches.
    pub watch_settings: ChessSettings,
    /// When true (used by Auto-start), bypasses the menu and immediately opens
    /// a continuous Duck vs Crow match using `watch_settings`.
    pub start_watch: bool,
}

impl Default for ChessConfig {
    fn default() -> Self {
        Self {
            players: Players::HOT_SEAT,
            start: Position::initial(),
            view: View::default(),
            menu: false,
            kept: Found::Empty,
            watch_settings: ChessSettings::default(),
            start_watch: false,
        }
    }
}

/// Where the computer's turn stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Search {
    /// The search is choosing the computer's action.
    Thinking,
    /// The search has chosen, and the action waits for the turn to have
    /// lasted [`MOVE_INTERVAL`].
    Chosen,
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
    /// What a tap on the target would do, as from the control API.
    Activate(Target),
}

/// The version of the actions' payloads, their first byte.
const ACTION_VERSION: u8 = 1;
const ACTION_HOLD: u32 = 1;
const ACTION_PRESS: u32 = 2;
const ACTION_INTERRUPT: u32 = 3;
const ACTION_ACTIVATE: u32 = 4;

impl ChessAction {
    pub fn encode(self) -> Action {
        match self {
            Self::Hold(held) => Action::scenario(ACTION_HOLD, vec![ACTION_VERSION, held.bits()]),
            Self::Press(button) => {
                Action::scenario(ACTION_PRESS, vec![ACTION_VERSION, button.index()])
            }
            Self::Interrupt => Action::scenario(ACTION_INTERRUPT, vec![ACTION_VERSION]),
            Self::Activate(target) => {
                let [kind, index] = target.to_bytes();
                Action::scenario(ACTION_ACTIVATE, vec![ACTION_VERSION, kind, index])
            }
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
            (ACTION_ACTIVATE, &[ACTION_VERSION, kind, index]) => {
                Target::from_bytes(kind, index).map(Self::Activate)
            }
            _ => None,
        }
    }
}

pub struct ChessScenario;

/// A game of chess on the screen: the game, who plays each side, the layout,
/// the controls, the last move on its way across the board, the computer's
/// turn, the menu and the game kept.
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
    /// The time each side has left, in a timed game.
    clocks: Option<Clocks>,
    /// How long a game between two computers has shown its result.
    result_shown: Duration,
    menu: Menu,
    station: Option<station::Board>,
    request: Option<station::Request>,
    /// Where the numbers and seeds of new games are drawn from: those the
    /// menu starts, and those two computers play again.
    draws: u64,
    kept: Kept,
    /// Duck and Crow avatars + per-game drawn strengths and animations.
    birds: MatchBirds,
    /// Active strength-range settings for Watch / Auto-start games, if the
    /// current game was started from Duck/Crow strength ranges.
    watch_settings: Option<ChessSettings>,
    /// Alternates which bird plays White on consecutive Watch / Auto-start
    /// games.
    next_watch_white: Option<Bird>,
}

impl ChessState {
    /// A game from `config.start`, numbered `session`, which also seeds the
    /// computer's play and the games the menu starts.
    pub fn new(config: ChessConfig, session: u64) -> Self {
        let game = Game::new(session, config.start);
        let layout = Layout::new(config.view);
        let kept = Kept::new(config.kept);
        let controls = Controls::new(&Context {
            game: &game,
            players: config.players,
            layout: &layout,
        });
        let watch = config.watch_settings.normalized();
        let mut state = Self {
            game,
            players: config.players,
            layout,
            controls,
            moving: None,
            seed: session,
            turn: None,
            clocks: None,
            result_shown: Duration::ZERO,
            station: None,
            request: None,
            menu: Menu::new(config.menu && !config.start_watch, kept.saved(), watch),
            draws: session,
            kept,
            birds: MatchBirds::for_players(config.players),
            watch_settings: None,
            next_watch_white: None,
        };
        if config.start_watch {
            state.start_watch_game(watch);
        }
        state
    }

    /// Active Duck/Crow avatars and animations for the current game.
    pub fn birds(&self) -> &MatchBirds {
        &self.birds
    }

    /// Returns updated Watch strength-range settings whenever the player edits
    /// Duck/Crow min or max in the Watch menu, so the client can persist them.
    pub fn take_watch_settings_changed(&mut self) -> Option<ChessSettings> {
        self.menu.take_watch_changed()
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

    /// Where the computer's turn stands, while the computer is to move. A
    /// pause or the menu holds the turn where it stands.
    pub fn search(&self) -> Option<Search> {
        self.turn.as_ref().map(|turn| {
            if turn.has_chosen() {
                Search::Chosen
            } else {
                Search::Thinking
            }
        })
    }

    /// The clocks as they stand, in a timed game.
    pub fn clocks(&self) -> Option<Clocks> {
        self.clocks
    }

    /// The side whose clock runs while the game is played: the side to move
    /// in a timed game that is not over, unless the menu is open. A pause
    /// of the host's also stops it, though the scenario never sees one.
    pub fn running(&self) -> Option<Color> {
        let runs = self.station.as_ref().is_none_or(|s| s.running)
            && self.clocks.is_some()
            && self.game.outcome().is_none()
            && !self.menu.is_open();
        runs.then(|| self.game.position().side_to_move())
    }

    /// How long the result of a game between two computers will still be
    /// shown before they play again, while it is shown.
    pub fn next_game_in(&self) -> Option<Duration> {
        let shown = self.station.is_none()
            && self.game.outcome().is_some()
            && !self.players.include_a_human();
        shown.then(|| RESULT_HOLD.saturating_sub(self.result_shown))
    }

    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// What a tap may reach on the screen now, in the order the screen
    /// shows them: the menu's rows, with the choice before ahead of each row
    /// that holds a choice; the options of a choice open; or the squares,
    /// from a1 to h8, and then the panel's actions. A view too small for
    /// the board shows none.
    pub fn targets(&self) -> Vec<Target> {
        if self.layout.board().is_none() {
            return Vec::new();
        }
        if self.menu.is_open() {
            return self
                .menu
                .rows()
                .into_iter()
                .flat_map(|row| {
                    let previous = row.is_choice().then_some(Target::Previous(row));
                    previous.into_iter().chain([Target::Row(row)])
                })
                .collect();
        }
        match self.controls.modal() {
            Some(Modal::Promotion { .. }) => (0..PROMOTIONS.len()).map(Target::Promotion).collect(),
            Some(Modal::Resign { .. }) => DialogButton::ALL.map(Target::Dialog).to_vec(),
            None => (0..8)
                .flat_map(|rank| (0..8).filter_map(move |file| Square::new(file, rank)))
                .map(Target::Square)
                .chain(self.controls.offers().kinds().map(Target::Action))
                .collect(),
        }
    }

    /// The target that the cursor is on, which Confirm reaches.
    pub fn focused(&self) -> Target {
        if self.menu.is_open() {
            return Target::Row(self.menu.focus());
        }
        match self.controls.modal() {
            Some(Modal::Promotion { choice, .. }) => Target::Promotion(choice),
            Some(Modal::Resign { choice, .. }) => Target::Dialog(choice),
            None => match self.controls.focus() {
                Focus::Board => Target::Square(self.controls.cursor()),
                Focus::Action(kind) => Target::Action(kind),
            },
        }
    }

    pub fn controls(&self) -> &Controls {
        &self.controls
    }

    pub fn menu(&self) -> &Menu {
        &self.menu
    }

    /// The game that the host should save: the kept game as of its last
    /// action, or what the host found saved while the menu has started no
    /// game with people in it.
    pub fn kept(&self) -> &Found {
        self.kept.found()
    }

    /// Whether the game on the board is the kept game.
    pub fn is_kept(&self) -> bool {
        self.kept.is_on_board()
    }

    /// Whether the last write of the kept game failed.
    pub fn unsaved(&self) -> bool {
        self.kept.unsaved()
    }

    /// Tells the scenario whether the last write of the kept game failed.
    pub fn set_unsaved(&mut self, unsaved: bool) {
        self.kept.set_unsaved(unsaved);
    }

    /// Whether a person has asked, since the last call, to try the failed
    /// write of the kept game again.
    pub fn take_retry(&mut self) -> bool {
        self.kept.take_retry()
    }

    /// The kept game with its clocks as they stand, rather than as they
    /// stood at its last action, while it is the timed game on the board.
    /// The host saves it as play pauses, so that the game goes on with the
    /// time its players had left.
    pub fn kept_with_clocks(&self) -> Option<Checkpoint> {
        self.kept
            .with_clocks(&self.game, self.players, self.seed, self.clocks)
    }

    /// Has the kept game hold its clocks as they stand, as
    /// [`kept_with_clocks`](Self::kept_with_clocks) gives it. The host
    /// calls this as play resumes after a pause, and as chess closes before
    /// it saves the kept game.
    pub fn keep_clocks(&mut self) {
        self.kept
            .take_clocks(&self.game, self.players, self.seed, self.clocks);
    }

    /// Lays the screen out again for `view`.
    pub fn set_view(&mut self, view: View) {
        self.layout = Layout::for_seat(view, self.seat());
    }

    /// Puts `game` on the board in place of the one there, played by
    /// `players`, with `seed` varying the computer's play. A game put back
    /// with the seed it had is played as it would have been. The menu
    /// closes, the controls start afresh, and buttons held now must be let
    /// go before they act. The computer's turn in the game replaced ends
    /// with it, and its turn in the new game begins with the next tick. The
    /// game is not kept: only the games that the menu starts or continues
    /// are. It is not timed.
    pub fn start(&mut self, game: Game, players: Players, seed: u64) {
        self.put(game, players, seed, None);
    }

    /// Puts `game` on the board as [`start`](Self::start) does, timed with
    /// `clocks`, which stand as the game has left them.
    pub fn start_timed(&mut self, game: Game, players: Players, seed: u64, clocks: Clocks) {
        self.put(game, players, seed, Some(clocks));
    }

    fn put(&mut self, game: Game, players: Players, seed: u64, clocks: Option<Clocks>) {
        self.station = None;
        self.layout = Layout::new(self.layout.view());
        self.game = game;
        self.players = players;
        self.seed = seed;
        self.clocks = clocks;
        self.controls = Controls::new(&Context {
            game: &self.game,
            players,
            layout: &self.layout,
        });
        self.moving = None;
        // The new game may share the old one's revision, so the old turn
        // must not stand for it.
        self.turn = None;
        self.result_shown = Duration::ZERO;
        self.menu.close();
        self.kept.leave();
        self.birds = MatchBirds::for_players(players);
        self.watch_settings = None;
    }

    /// Starts a new Watch / Auto-start Duck vs Crow game, drawing each bird's
    /// strength randomly within its configured `[min, max]` range and
    /// alternating who plays White across consecutive matches.
    pub fn start_watch_game(&mut self, settings: ChessSettings) {
        let settings = settings.normalized();
        let session = self.draw();
        let seed = self.draw();
        let white_bird = self.next_watch_white.unwrap_or_else(|| {
            if self.draw() & 1 == 0 {
                Bird::Duck
            } else {
                Bird::Crow
            }
        });
        self.next_watch_white = Some(white_bird.other());
        let duck_stop = settings.duck.pick(self.draw());
        let crow_stop = settings.crow.pick(self.draw());
        let (white_stop, black_stop) = match white_bird {
            Bird::Duck => (duck_stop, crow_stop),
            Bird::Crow => (crow_stop, duck_stop),
        };
        let players = Players {
            white: Player::Computer(computer::level_for_stop(white_stop)),
            black: Player::Computer(computer::level_for_stop(black_stop)),
        };
        self.put(Game::new(session, Position::initial()), players, seed, None);
        self.birds = MatchBirds::watch(white_bird, duck_stop, crow_stop);
        self.watch_settings = Some(settings);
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
        self.accept(revision, player, action)
    }

    /// Carries out an action by the game's rules, and catches up with the
    /// game. The mover's clock gains the increment as the game accepts a
    /// move.
    fn accept(
        &mut self,
        revision: Revision,
        player: Color,
        action: GameAction,
    ) -> Result<Transition, ActionError> {
        let accepted = self.game.apply(revision, player, action);
        if accepted.is_ok() {
            if let (Some(clocks), GameAction::Move(_)) = (&mut self.clocks, action) {
                let increment = clocks.control.increment;
                *clocks.left_mut(player) += increment;
            }
            if matches!(action, GameAction::Move(_)) {
                self.birds.on_move(player);
            }
        }
        self.sync();
        accepted
    }

    /// Whether Back would close a choice, stop a claim or put a piece down,
    /// or go back a page of the menu or back to the game under it.
    pub fn can_go_back(&self) -> bool {
        if self.menu.is_open() {
            self.menu.can_go_back()
        } else {
            self.controls.can_go_back()
        }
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
        self.kept
            .take(&self.game, self.players, self.seed, self.clocks);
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
            Player::Computer(level)
                if self.game.outcome().is_none()
                    && self.station.as_ref().is_none_or(|s| s.running)
                    && self.seat().is_none_or(|c| c == mover) =>
            {
                if let Some(settings) = self.birds.search_settings(mover) {
                    Turn::begin_with_settings(&self.game, settings, self.seed)
                } else {
                    Turn::begin(&self.game, level, self.seed)
                }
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

    /// Takes one action from the client and carries out what the menu or
    /// the controls choose with it.
    fn take(&mut self, action: &Action) {
        let chess = ChessAction::decode(action);
        if chess == Some(ChessAction::Interrupt) {
            self.menu.interrupt();
            self.controls.interrupt();
            return;
        }
        let tapped = match action {
            Action::Pointer(pointer) if pointer.phase == PointerPhase::Press => {
                Some(pointer.position)
            }
            _ => None,
        };
        if self.menu.is_open() {
            let pick = match (chess, tapped) {
                (Some(ChessAction::Hold(held)), _) => self.menu.hold(held),
                (Some(ChessAction::Press(button)), _) => self.menu.press(button),
                (Some(ChessAction::Activate(target)), _) => self.menu.reach(target),
                (_, Some(point)) => self.menu.tap(&self.layout, point),
                _ => None,
            };
            if let Some(pick) = pick {
                self.pick(pick);
            }
            return;
        }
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
        let chosen = match (chess, tapped) {
            (Some(ChessAction::Hold(held)), _) => controls.hold(&context, held),
            (Some(ChessAction::Press(button)), _) => controls.press(&context, button),
            (Some(ChessAction::Activate(target)), _) => controls.reach(&context, target),
            (_, Some(point)) => controls.tap(&context, point),
            _ => None,
        };
        match chosen {
            Some(Chosen::Action((player, action))) => {
                self.submit(player, action);
            }
            Some(Chosen::Menu) => self.menu.open(self.controls.keys(), self.kept.saved()),
            None => {}
        }
    }

    /// Carries out what the menu chose. A new game takes the next number
    /// and seed drawn, and a game for people is kept in place of the game
    /// kept before, under that number. The kept game continues under the
    /// next number drawn, with the seed and the clocks it had. The controls
    /// take the buttons over from the menu, so a button held as the menu
    /// closes acts only once let go.
    fn pick(&mut self, pick: Pick) {
        match pick {
            Pick::Station(choice) => {
                self.request = Some(station::Request::Menu(choice));
            }
            Pick::Close => self.menu.close(),
            Pick::Play(players, time) => self.new_game(players, time),
            Pick::Watch(settings) => self.start_watch_game(settings),
            Pick::Continue => {
                if let Found::Kept(kept) = self.kept.found().clone() {
                    let session = self.draw();
                    let (players, seed) = (kept.players(), kept.seed());
                    self.put(kept.restore(session), players, seed, kept.clocks());
                    self.kept
                        .keep(kept.id(), &self.game, players, seed, self.clocks);
                }
            }
            Pick::Retry => {
                self.kept.ask_retry();
                self.menu.close();
            }
        }
        self.controls.take_over(self.menu.keys());
    }

    /// Starts a new game from the standard position between `players`, with
    /// a number and a seed of its own. A game with a person in it is kept,
    /// and timed by `time` if it is given. Two computers play untimed.
    fn new_game(&mut self, players: Players, time: Option<TimeControl>) {
        let session = self.draw();
        let seed = self.draw();
        let people = players.include_a_human();
        let clocks = time.filter(|_| people).map(Clocks::new);
        self.put(
            Game::new(session, Position::initial()),
            players,
            seed,
            clocks,
        );
        if people {
            self.kept
                .keep(GameId(session), &self.game, players, seed, clocks);
        }
    }

    /// The next number of the sequence that new games take their numbers
    /// and seeds from, as SplitMix64 draws it.
    fn draw(&mut self) -> u64 {
        self.draws = self.draws.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut draw = self.draws;
        draw = (draw ^ (draw >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        draw = (draw ^ (draw >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        draw ^ (draw >> 31)
    }

    fn tick(&mut self, elapsed: Duration) {
        if let Some(time) = self.moving.as_mut() {
            *time += elapsed;
            if *time >= MOVE_TIME {
                self.moving = None;
            }
        }
        if self.menu.is_open() {
            // The game waits while the menu is open: the clocks stop, the
            // computer's turn takes no more time, and its search no more
            // quotas.
            self.menu.tick(elapsed);
            return;
        }
        if self.station.is_some() {
            if self.station.as_ref().is_some_and(|s| s.running) {
                self.tick_station_clock(elapsed);
            }
        } else {
            self.run_clock(elapsed);
        }
        let Self {
            game,
            players,
            layout,
            controls,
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
        self.birds.tick(
            elapsed,
            self.game.position().side_to_move(),
            self.game.outcome(),
            self.turn.is_some(),
        );
        // Two computers show the result of their game for a while, then play
        // again (redrawing random Duck/Crow strengths when watching a range).
        if self.next_game_in().is_some() {
            self.result_shown += elapsed;
            if self.result_shown >= RESULT_HOLD {
                if let Some(settings) = self.watch_settings {
                    self.start_watch_game(settings);
                } else {
                    self.new_game(self.players, None);
                }
            }
        }
        if self.station.as_ref().is_some_and(|s| !s.running) {
            return;
        }
        let Some(decision) = self.turn.as_mut().and_then(|turn| turn.tick(elapsed)) else {
            return;
        };
        self.turn = None;
        // Whatever moves the game on drops its turn, so this turn is for the
        // game as it stands, and the game accepts what its search chose.
        let mover = self.game.position().side_to_move();
        debug_assert_eq!(decision.revision, self.game.revision());
        self.submit(mover, decision.action);
    }

    /// Runs the clock of the side to move for `elapsed`, in a timed game
    /// that is not over. A side whose time runs out has run out of time,
    /// and the rules judge the result. The computer's turn ends with it.
    fn run_clock(&mut self, elapsed: Duration) {
        let Some(clocks) = &mut self.clocks else {
            return;
        };
        if self.game.outcome().is_some() {
            return;
        }
        let side = self.game.position().side_to_move();
        let left = clocks.left_mut(side);
        *left = left.saturating_sub(elapsed);
        if left.is_zero() {
            let ran_out = self
                .game
                .run_out_of_time(self.game.revision(), side)
                .is_ok();
            debug_assert!(ran_out, "the game refused {side:?}'s time running out");
            self.sync();
        }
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
            if state.request.is_some() {
                break;
            }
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
