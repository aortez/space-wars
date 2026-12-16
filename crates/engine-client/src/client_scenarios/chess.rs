//! Standalone chess in the client. It opens on chess's menu, which chooses
//! the game. The keyboard, both controllers and the pointer drive the one
//! cursor, and whoever is to move plays with any of them.
//!
//! Chess keeps its game with people in it in a file beside the settings, so
//! that they can come back to it after leaving chess or restarting the
//! client. The adapter opens the file as chess opens, gives it each newer
//! checkpoint of the kept game after a step, and waits a little for the
//! game to reach the disk as play pauses and as chess closes. A timed game
//! is given its clocks as they stand then, too.

mod controls;
mod network;

use std::cell::Cell;
use std::path::Path;
use std::time::Duration;

use engine_chess::{Color, DrawReason, Outcome};
use engine_chess_save::{Clocks, Found, GameId, Slot, TimeControl};
use engine_common::{
    Action, ClockChessColor, ClockChessDecider, ClockChessResult, RenderFrame, Scenario, Settings,
    StepResult, TickModel,
};
use scenario_chess::menu::{Mode, Page};
use scenario_chess::{
    Button, ChessAction, ChessConfig, ChessScenario, ChessState, Level, Player, Search, View,
};

use super::{
    ClientScenario, LauncherCategory, RenderBackend, ScenarioAsset, ScenarioCapabilities,
    ScenarioCreateError, ScenarioRegistration, ScenarioStartMode,
};
use crate::input::ClientInput;
use crate::render::{FrameLayout, Viewport};
pub(crate) use controls::ChessControls;

pub(super) const REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "chess",
    launcher_category: LauncherCategory::Main(6),
    capabilities: ScenarioCapabilities {
        benchmark: false,
        headless_benchmark: false,
        pointer_input: true,
        player_zoom: false,
        game_over: false,
        native_video: false,
        captures_gamepad_start: false,
        captures_gamepad_select: false,
    },
    controls_help: "Chess: the menu starts a game for one player against the computer at Easy, Normal or Hard, or for two players sharing the screen and one cursor, or a game between two computers to watch. A game for people may be timed, with 3 to 15 minutes a side and a few seconds more for each move. Chess keeps the last game that people played, and the menu offers to continue it while it is unfinished, even after the client restarts. Open Multiplayer to connect another station, then start Chess or choose New Game → Play a station. Station Game opens the separate network save. Whoever is to move plays with the keyboard, either controller or a tap. Arrows, d-pad or left stick move the cursor, and Left and Right change a choice on the menu. Enter, Space, Z or the bottom/South face button picks up a piece, then plays it on a square it may reach. X, Esc or the right/East face button puts the piece down, closes a choice or goes back a page of the menu. A tap on a square or a button does what moving there and confirming would. Claim draw, Resign and Menu wait beside or below the board. Esc pauses when there is nothing to put down, close or go back from; P or Start always pauses.",
    create,
};

pub(crate) struct ChessClientScenario {
    state: ChessState,
    network: network::Network,
    /// The view the screen is laid out for.
    viewport: Viewport,
    /// Escape, taken while Back meant something to the game, to go with
    /// the next step as one press of Back.
    back: bool,
    /// Set while the host has play paused. The next step tells the controls
    /// that play was interrupted.
    interrupted: Cell<bool>,
    /// Whether play was paused at the last update.
    paused: Cell<bool>,
    /// The file that keeps chess's game, if chess has somewhere to keep it.
    saving: Option<Saving>,
    /// The number of the game on the board when the last step ended.
    on_board: u64,
}

/// How long a pause, or chess closing, waits for the kept game to reach the
/// disk. The writing goes on after that.
const FLUSH_TIME: Duration = Duration::from_secs(1);

/// The file that keeps chess's game, and what the adapter has given it.
struct Saving {
    slot: Slot,
    /// The newest checkpoint in the slot, as found or as given.
    given: Cell<Option<Mark>>,
}

/// A checkpoint's game, its number of actions and its clocks.
type Mark = (GameId, u32, Option<Clocks>);

impl Saving {
    /// Opens the file in `directory`, and says what it holds. Chess plays on
    /// without keeping its game if the file cannot be opened.
    fn open(directory: &Path) -> (Option<Self>, Found) {
        let (slot, found) = match Slot::open(directory) {
            Ok(opened) => opened,
            Err(error) => {
                let directory = directory.display();
                tracing::warn!(%error, %directory, "chess cannot keep its game.");
                return (None, Found::Empty);
            }
        };
        let given = match &found {
            Found::Empty => {
                tracing::info!("chess has no game kept.");
                None
            }
            Found::Kept(checkpoint) => {
                let game = checkpoint.id().0;
                let actions = checkpoint.actions();
                let finished = checkpoint.outcome().is_some();
                let timed = checkpoint.clocks().is_some();
                tracing::info!(game, actions, finished, timed, "chess found its game kept.");
                Some((checkpoint.id(), actions, checkpoint.clocks()))
            }
            Found::Unreadable(reason) => {
                tracing::warn!(reason, "chess cannot read the game it kept.");
                None
            }
        };
        let given = Cell::new(given);
        (Some(Self { slot, given }), found)
    }

    /// Gives the slot `kept` if it differs from the checkpoint there: the
    /// first checkpoint of another game takes the slot, and a later one of
    /// the same game, or the same with its clocks as they stand, is saved.
    fn give(&self, kept: &Found) {
        let Found::Kept(checkpoint) = kept else {
            return;
        };
        let mark = (checkpoint.id(), checkpoint.actions(), checkpoint.clocks());
        let given = self.given.get();
        if given == Some(mark) {
            return;
        }
        if given.is_some_and(|(id, ..)| id == mark.0) {
            if let Err(refused) = self.slot.save(checkpoint.clone()) {
                tracing::warn!(%refused, game = mark.0.0, "chess did not save its game.");
            }
        } else {
            self.slot.begin(checkpoint.clone());
        }
        self.given.set(Some(mark));
    }

    /// Waits up to [`FLUSH_TIME`] for the kept game to reach the disk.
    fn flush(&self) {
        let status = self.slot.flush(FLUSH_TIME);
        if status.pending || status.error.is_some() {
            let error = status.error.unwrap_or_default();
            let pending = status.pending;
            tracing::warn!(pending, error, "chess's game did not reach the disk.");
        }
    }
}

/// Chess as the control API's `status` shows it, on its `chess=` line.
/// `version` changes whenever a field changes what it means.
#[derive(Debug, Clone, serde::Serialize)]
pub(crate) struct ChessStatus {
    pub version: u32,
    /// The host's number for this chess, and whether play is paused.
    pub scenario_revision: u64,
    pub paused: bool,
    /// The number of the game on the board, how many actions it has
    /// accepted, and the seed that plays it the same way again.
    pub game: u64,
    pub actions: u32,
    pub seed: u64,
    pub white: SideStatus,
    pub black: SideStatus,
    /// The position as FEN.
    pub position: String,
    pub side_to_move: ClockChessColor,
    /// The number of the move to come, as chess counts moves.
    pub move_number: u32,
    pub check: bool,
    /// The last move played, as `e2e4` or `e7e8q`.
    pub last_move: Option<String>,
    /// Where the computer's turn stands, while the computer is to move:
    /// `thinking`, or `chosen` once its action waits only for the interval.
    pub search: Option<&'static str>,
    /// A timed game's clocks.
    pub clock: Option<ClockStatus>,
    /// How the game ended, once it has.
    pub result: Option<ClockChessResult>,
    /// How long before two computers play again, while their result shows.
    pub next_game_in_ms: Option<u64>,
    /// The menu's page while it is open: `entry`, `new-game`, `watch` or
    /// `replace`.
    pub menu: Option<&'static str>,
    /// What the menu's pages have chosen for the games they start.
    pub setup: SetupStatus,
    /// The game kept for people to continue: `none`, `unfinished`,
    /// `finished` or `unreadable`.
    pub kept: &'static str,
    /// Whether the game on the board is the kept game.
    pub kept_on_board: bool,
    /// The kept game's file: `off` when chess has none, or else `saved`,
    /// `saving` while a write is under way, or `failed` until a write
    /// succeeds.
    pub save: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    station: Option<network::Status>,
}

/// Who plays a side.
#[derive(Debug, Clone, Copy, serde::Serialize)]
pub(crate) struct SideStatus {
    /// `human` or `computer`.
    pub player: &'static str,
    /// The computer's level: `easy`, `normal` or `hard`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<&'static str>,
    /// Avatar bird for computer sides (`duck` or `crow`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bird: Option<&'static str>,
    /// Drawn watch search-budget stop (e.g. `10k`, `100k`), when watching a range.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strength: Option<&'static str>,
}

/// A timed game's clocks, in milliseconds.
#[derive(Debug, Clone, Copy, serde::Serialize)]
pub(crate) struct ClockStatus {
    /// The time control: the time each side began with, and what each of
    /// their moves adds.
    pub base_ms: u64,
    pub increment_ms: u64,
    /// The time each side has left.
    pub white_ms: u64,
    pub black_ms: u64,
    /// The side whose clock runs while the game is played, unless the game
    /// is over or chess's menu is open.
    pub running: Option<ClockChessColor>,
}

/// What the menu's pages have chosen.
#[derive(Debug, Clone, serde::Serialize)]
pub(crate) struct SetupStatus {
    /// `one-player` or `two-players`.
    pub mode: &'static str,
    /// The side that the person plays against the computer.
    pub side: ClockChessColor,
    /// The computer's level against a person.
    pub level: &'static str,
    /// How a new game for people is timed: `off`, or its minutes and the
    /// seconds each move adds, as `5+3`.
    pub time: String,
    /// Duck and Crow strength range bounds in Watch / Auto-start mode.
    pub duck_min: &'static str,
    pub duck_max: &'static str,
    pub crow_min: &'static str,
    pub crow_max: &'static str,
}

/// The version of [`ChessStatus`].
const STATUS_VERSION: u32 = 1;

impl ChessStatus {
    fn of(state: &ChessState, saving: Option<&Saving>) -> Self {
        let game = state.game();
        let position = game.position();
        let revision = game.revision();
        let players = state.players();
        let setup = state.menu().setup();
        let kept = match state.kept() {
            Found::Empty => "none",
            Found::Kept(checkpoint) if checkpoint.outcome().is_some() => "finished",
            Found::Kept(_) => "unfinished",
            Found::Unreadable(_) => "unreadable",
        };
        let save = saving.map_or("off", |saving| {
            let status = saving.slot.status();
            if status.error.is_some() {
                "failed"
            } else if status.pending {
                "saving"
            } else {
                "saved"
            }
        });
        Self {
            version: STATUS_VERSION,
            scenario_revision: 0,
            paused: false,
            game: revision.session,
            actions: revision.actions,
            seed: state.seed(),
            white: SideStatus::of(players.white, state.birds().of(Color::White)),
            black: SideStatus::of(players.black, state.birds().of(Color::Black)),
            position: position.to_string(),
            side_to_move: color(position.side_to_move()),
            move_number: position.fullmove_number(),
            check: position.is_check(),
            last_move: game.moves().last().map(ToString::to_string),
            search: state.search().map(|search| match search {
                Search::Thinking => "thinking",
                Search::Chosen => "chosen",
            }),
            clock: state.clocks().map(|clocks| ClockStatus {
                base_ms: millis(clocks.control.base),
                increment_ms: millis(clocks.control.increment),
                white_ms: millis(clocks.white),
                black_ms: millis(clocks.black),
                running: state.running().map(color),
            }),
            result: game.outcome().map(result),
            next_game_in_ms: state.next_game_in().map(millis),
            menu: state.menu().page().map(|page| match page {
                Page::Entry => "entry",
                Page::NewGame => "new-game",
                Page::Watch => "watch",
                Page::Replace => "replace",
                Page::Station => "station",
                Page::Invitation => "invitation",
                Page::SavedStation => "saved-station",
                Page::ReplaceStation => "replace-station",
            }),
            setup: SetupStatus {
                mode: match setup.mode {
                    Mode::OnePlayer => "one-player",
                    Mode::TwoPlayers => "two-players",
                },
                side: color(setup.side),
                level: level(setup.level),
                time: time(setup.time),
                duck_min: setup.duck.min.slug(),
                duck_max: setup.duck.max.slug(),
                crow_min: setup.crow.min.slug(),
                crow_max: setup.crow.max.slug(),
            },
            kept,
            kept_on_board: state.is_kept(),
            save,
            station: None,
        }
    }
}

impl SideStatus {
    fn of(player: Player, bird: Option<&scenario_chess::birds::BirdSlot>) -> Self {
        let bird_slug = bird.map(|slot| match slot.bird {
            scenario_chess::birds::Bird::Duck => "duck",
            scenario_chess::birds::Bird::Crow => "crow",
        });
        let strength = bird.and_then(|slot| slot.stop).map(|stop| stop.slug());
        match player {
            Player::Human => Self {
                player: "human",
                level: None,
                bird: None,
                strength: None,
            },
            Player::Computer(chosen) => Self {
                player: "computer",
                level: Some(level(chosen)),
                bird: bird_slug,
                strength,
            },
        }
    }
}

// Sides and results take the words of the Clock's chess, so that the
// control API names them one way.
fn color(color: Color) -> ClockChessColor {
    match color {
        Color::White => ClockChessColor::White,
        Color::Black => ClockChessColor::Black,
    }
}

fn result(outcome: Outcome) -> ClockChessResult {
    let (winner, by) = match outcome {
        Outcome::Checkmate { winner } => (Some(winner), ClockChessDecider::Checkmate),
        Outcome::Resignation { winner } => (Some(winner), ClockChessDecider::Resignation),
        Outcome::Timeout { winner } => (Some(winner), ClockChessDecider::Timeout),
        Outcome::Draw(reason) => (
            None,
            match reason {
                DrawReason::Stalemate => ClockChessDecider::Stalemate,
                DrawReason::DeadPosition => ClockChessDecider::DeadPosition,
                DrawReason::FivefoldRepetition => ClockChessDecider::FivefoldRepetition,
                DrawReason::SeventyFiveMoves => ClockChessDecider::SeventyFiveMoves,
                DrawReason::ThreefoldClaim => ClockChessDecider::ThreefoldClaim,
                DrawReason::FiftyMoveClaim => ClockChessDecider::FiftyMoveClaim,
                DrawReason::TimeoutVsInsufficientMaterial => {
                    ClockChessDecider::TimeoutVsInsufficientMaterial
                }
            },
        ),
    };
    ClockChessResult {
        winner: winner.map(color),
        by,
    }
}

fn level(level: Level) -> &'static str {
    match level {
        Level::Easy => "easy",
        Level::Normal => "normal",
        Level::Hard => "hard",
    }
}

fn time(time: Option<TimeControl>) -> String {
    match time {
        None => "off".to_owned(),
        Some(control) => format!(
            "{}+{}",
            control.base.as_secs() / 60,
            control.increment.as_secs()
        ),
    }
}

/// `time` in whole milliseconds.
fn millis(time: Duration) -> u64 {
    u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
}

fn create(
    seed: u64,
    settings: &Settings,
    viewport: Viewport,
    _mode: ScenarioStartMode,
    asset: &ScenarioAsset,
) -> Result<Box<dyn ClientScenario>, ScenarioCreateError> {
    let (saving, kept) = match asset {
        ScenarioAsset::Chess(directory) => Saving::open(directory),
        _ => (None, Found::Empty),
    };
    let watch_settings = settings.chess.normalized();
    let start_watch = watch_settings.autostart_watch;
    let config = ChessConfig {
        view: view(viewport),
        menu: !start_watch,
        kept,
        watch_settings: engine_common::ChessSettings {
            autostart_watch: false,
            ..watch_settings
        },
        start_watch,
        ..ChessConfig::default()
    };
    // The games that the menu starts draw their numbers and seeds in turn
    // from this one, which differs each time chess opens, so that the
    // computers play other games each time.
    let draws = crate::match_world::fresh_seed(seed);
    if start_watch {
        tracing::info!(draws, "auto-started chess (Duck vs Crow).");
    } else {
        tracing::info!(draws, "opened chess on its menu.");
    }
    let state = ChessScenario::init(config, draws);
    let on_board = state.game().revision().session;
    Ok(Box::new(ChessClientScenario {
        state,
        viewport,
        back: false,
        interrupted: Cell::new(false),
        paused: Cell::new(false),
        saving,
        network: network::Network::new(match asset {
            ScenarioAsset::Chess(directory) => Some(directory.as_path()),
            _ => None,
        }),
        on_board,
    }))
}

/// The screen's world is the viewport's pixels.
fn view(viewport: Viewport) -> View {
    View::new(viewport.width, viewport.height)
}

#[cfg(test)]
impl ChessClientScenario {
    pub(crate) fn state(&self) -> &ChessState {
        &self.state
    }

    pub(crate) fn state_mut(&mut self) -> &mut ChessState {
        &mut self.state
    }
}

impl ChessClientScenario {
    /// Logs each game put on the board, with what plays it the same way
    /// again: its seed and its players.
    fn log_new_game(&mut self) {
        let revision = self.state.game().revision();
        if revision.session == self.on_board {
            return;
        }
        self.on_board = revision.session;
        let players = self.state.players();
        tracing::info!(
            game = revision.session,
            seed = self.state.seed(),
            white = ?players.white,
            black = ?players.black,
            actions = revision.actions,
            "chess put a game on the board."
        );
    }

    /// Gives the file the kept game if it has moved on, passes on a
    /// person's request to try a failed write again, and tells the scenario
    /// whether the kept game is saved.
    fn save(&mut self) {
        let Some(saving) = &self.saving else {
            return;
        };
        saving.give(self.state.kept());
        if self.state.take_retry() {
            saving.slot.retry();
        }
        let unsaved = saving.slot.status().error.is_some();
        self.state.set_unsaved(unsaved);
    }
}

impl Drop for ChessClientScenario {
    /// Waits a little, as chess closes, for the kept game to reach the disk,
    /// with its clocks as they stand.
    fn drop(&mut self) {
        self.network.leave(&self.state);
        self.state.keep_clocks();
        if let Some(saving) = &self.saving {
            saving.give(self.state.kept());
            saving.flush();
        }
    }
}

impl ClientScenario for ChessClientScenario {
    fn registration(&self) -> &'static ScenarioRegistration {
        &REGISTRATION
    }

    fn tick_model(&self) -> TickModel {
        ChessScenario::tick_model()
    }

    fn step(&mut self, actions: &[Action], dt: Duration) -> StepResult {
        self.network.poll(&mut self.state);
        let was_menu = self.state.menu().is_open();
        let mut taken = Vec::with_capacity(actions.len() + 2);
        if self.interrupted.take() {
            // The pause gave the file the kept game's clocks as they stood,
            // which they still do, and chess keeps them too.
            self.state.keep_clocks();
            taken.push(ChessAction::Interrupt.encode());
        }
        if std::mem::take(&mut self.back) {
            taken.push(ChessAction::Press(Button::Back).encode());
        }
        taken.extend_from_slice(actions);
        let result = ChessScenario::step(&mut self.state, &taken, dt);
        self.network.handle(&mut self.state, was_menu);
        self.log_new_game();
        self.save();
        result
    }

    fn map_input(&self, input: &mut ClientInput, _benchmark_active: bool) -> Vec<Action> {
        vec![ChessAction::Hold(input.chess_buttons()).encode()]
    }

    fn render_frames(&self, _renderer: RenderBackend, _viewport: Viewport) -> Vec<RenderFrame> {
        vec![ChessScenario::render_frame(&self.state)]
    }

    fn frame_layout(&self) -> FrameLayout {
        FrameLayout::EqualHorizontal
    }

    fn set_realtime_paused(&self, paused: bool) {
        // The host says after every update whether play is paused. A pause
        // or a menu interrupts play, so a button held as play resumes, such
        // as the one that closed the menu, acts only once it is let go.
        // Losing focus needs nothing more: the client lets go of the
        // keyboard then, and the controllers keep reporting what they hold.
        if paused {
            self.interrupted.set(true);
        }
        // The kept game reaches the disk as play pauses, with its clocks as
        // they stand, before anything the pause leads to. Restart opens
        // chess anew, which reads the file, before this chess closes, and
        // the host pauses this chess first, even for R in play.
        let was_paused = self.paused.replace(paused);
        if was_paused != paused {
            self.network
                .pause(&self.state, paused || self.state.menu().is_open());
        }
        if paused
            && !was_paused
            && let Some(saving) = &self.saving
        {
            if let Some(checkpoint) = self.state.kept_with_clocks() {
                saving.give(&Found::Kept(checkpoint));
            }
            saving.flush();
        }
    }

    fn bind_stations(&mut self, link: crate::station_controls::Link) {
        self.network.set_opening(link.take_pending_chess_game());
        self.network.link = link;
        self.network.poll(&mut self.state);
    }

    fn chess_status(&self) -> Option<ChessStatus> {
        let mut status = ChessStatus::of(&self.state, self.saving.as_ref());
        status.station = self.network.status(&self.state, self.paused.get());
        if status.station.is_some()
            && self.paused.get()
            && let Some(clock) = &mut status.clock
        {
            clock.running = None;
        }
        Some(status)
    }

    fn chess_controls(&self) -> Option<ChessControls> {
        Some(ChessControls::of(&self.state))
    }

    fn take_chess_settings(&mut self) -> Option<engine_common::ChessSettings> {
        self.state.take_watch_settings_changed()
    }

    fn set_viewport(&mut self, viewport: Viewport) {
        if viewport != self.viewport {
            self.viewport = viewport;
            self.state.set_view(view(viewport));
        }
    }

    fn take_back(&mut self) -> bool {
        if !self.state.can_go_back() {
            return false;
        }
        self.back = true;
        true
    }

    #[cfg(test)]
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    #[cfg(test)]
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}
