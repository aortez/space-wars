//! Standalone chess in the client. It opens on chess's menu, which chooses
//! the game. The keyboard, both controllers and the pointer drive the one
//! cursor, and whoever is to move plays with any of them.
//!
//! Chess keeps its game with people in it in a file beside the settings, so
//! that they can come back to it after leaving chess or restarting the
//! client. The adapter opens the file as chess opens, gives it each newer
//! checkpoint of the kept game after a step, and waits a little for the
//! game to reach the disk as play pauses and as chess closes.

use std::cell::Cell;
use std::path::Path;
use std::time::Duration;

use engine_chess_save::{Found, GameId, Slot};
use engine_common::{Action, RenderFrame, Scenario, Settings, StepResult, TickModel};
use scenario_chess::{Button, ChessAction, ChessConfig, ChessScenario, ChessState, View};

use super::{
    ClientScenario, LauncherCategory, RenderBackend, ScenarioAsset, ScenarioCapabilities,
    ScenarioCreateError, ScenarioRegistration, ScenarioStartMode,
};
use crate::input::ClientInput;
use crate::render::{FrameLayout, Viewport};

pub(super) const REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "chess",
    // Started by name until the launcher lists chess (#400).
    launcher_category: LauncherCategory::Hidden,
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
    controls_help: "Chess: the menu starts a game for one player against the computer at Easy, Normal or Hard, or for two players sharing the screen and one cursor, or a game between two computers to watch. Chess keeps the last game that people played, and the menu offers to continue it while it is unfinished, even after the client restarts. Whoever is to move plays with the keyboard, either controller or a tap. Arrows, d-pad or left stick move the cursor, and Left and Right change a choice on the menu. Enter, Space, Z or the bottom/South face button picks up a piece, then plays it on a square it may reach. X, Esc or the right/East face button puts the piece down, closes a choice or goes back a page of the menu. A tap on a square or a button does what moving there and confirming would. Claim draw, Resign and Menu wait beside or below the board. Esc pauses when there is nothing to put down, close or go back from; P or Start always pauses.",
    create,
};

pub(crate) struct ChessClientScenario {
    state: ChessState,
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
    /// The game and the number of actions of the newest checkpoint in the
    /// slot, as found or as given.
    given: Option<(GameId, u32)>,
}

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
                tracing::info!(game, actions, finished, "chess found its game kept.");
                Some((checkpoint.id(), actions))
            }
            Found::Unreadable(reason) => {
                tracing::warn!(reason, "chess cannot read the game it kept.");
                None
            }
        };
        (Some(Self { slot, given }), found)
    }

    /// Gives the slot `kept` if it is newer than the checkpoint there: the
    /// first checkpoint of another game takes the slot, and a later one of
    /// the same game is saved.
    fn give(&mut self, kept: &Found) {
        let Found::Kept(checkpoint) = kept else {
            return;
        };
        let mark = (checkpoint.id(), checkpoint.actions());
        if self.given == Some(mark) {
            return;
        }
        if self.given.is_some_and(|(id, _)| id == mark.0) {
            if let Err(refused) = self.slot.save(checkpoint.clone()) {
                tracing::warn!(%refused, game = mark.0.0, "chess did not save its game.");
            }
        } else {
            self.slot.begin(checkpoint.clone());
        }
        self.given = Some(mark);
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

fn create(
    seed: u64,
    _settings: &Settings,
    viewport: Viewport,
    _mode: ScenarioStartMode,
    asset: &ScenarioAsset,
) -> Result<Box<dyn ClientScenario>, ScenarioCreateError> {
    let (saving, kept) = match asset {
        ScenarioAsset::Chess(directory) => Saving::open(directory),
        _ => (None, Found::Empty),
    };
    let config = ChessConfig {
        view: view(viewport),
        menu: true,
        kept,
        ..ChessConfig::default()
    };
    // The games that the menu starts draw their numbers and seeds in turn
    // from this one, which differs each time chess opens, so that the
    // computers play other games each time.
    let draws = crate::match_world::fresh_seed(seed);
    tracing::info!(draws, "opened chess on its menu.");
    let state = ChessScenario::init(config, draws);
    let on_board = state.game().revision().session;
    Ok(Box::new(ChessClientScenario {
        state,
        viewport,
        back: false,
        interrupted: Cell::new(false),
        paused: Cell::new(false),
        saving,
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
        let Some(saving) = &mut self.saving else {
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
    /// Waits a little, as chess closes, for the kept game to reach the disk.
    fn drop(&mut self) {
        if let Some(saving) = &self.saving {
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
        let mut taken = Vec::with_capacity(actions.len() + 2);
        if self.interrupted.take() {
            taken.push(ChessAction::Interrupt.encode());
        }
        if std::mem::take(&mut self.back) {
            taken.push(ChessAction::Press(Button::Back).encode());
        }
        taken.extend_from_slice(actions);
        let result = ChessScenario::step(&mut self.state, &taken, dt);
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
        // The kept game reaches the disk as play pauses, before anything
        // the pause leads to. Restart opens chess anew, which reads the
        // file, before this chess closes.
        let was_paused = self.paused.replace(paused);
        if paused
            && !was_paused
            && let Some(saving) = &self.saving
        {
            saving.flush();
        }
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
