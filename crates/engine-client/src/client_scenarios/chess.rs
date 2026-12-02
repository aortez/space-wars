//! Standalone chess in the client. It opens on chess's menu, which chooses
//! the game. The keyboard, both controllers and the pointer drive the one
//! cursor, and whoever is to move plays with any of them.

use std::cell::Cell;
use std::time::Duration;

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
    controls_help: "Chess: the menu starts a game for one player against the computer at Easy, Normal or Hard, or for two players sharing the screen and one cursor, or a game between two computers to watch. Whoever is to move plays with the keyboard, either controller or a tap. Arrows, d-pad or left stick move the cursor, and Left and Right change a choice on the menu. Enter, Space, Z or the bottom/South face button picks up a piece, then plays it on a square it may reach. X, Esc or the right/East face button puts the piece down, closes a choice or goes back a page of the menu. A tap on a square or a button does what moving there and confirming would. Claim draw, Resign and Menu wait beside or below the board. Esc pauses when there is nothing to put down, close or go back from; P or Start always pauses.",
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
}

fn create(
    seed: u64,
    _settings: &Settings,
    viewport: Viewport,
    _mode: ScenarioStartMode,
    _asset: &ScenarioAsset,
) -> Result<Box<dyn ClientScenario>, ScenarioCreateError> {
    let config = ChessConfig {
        view: view(viewport),
        menu: true,
        ..ChessConfig::default()
    };
    // The games that the menu starts draw their numbers and seeds in turn
    // from this one, which differs each time chess opens, so that the
    // computers play other games each time.
    let draws = crate::match_world::fresh_seed(seed);
    tracing::info!(draws, "opened chess on its menu.");
    Ok(Box::new(ChessClientScenario {
        state: ChessScenario::init(config, draws),
        viewport,
        back: false,
        interrupted: Cell::new(false),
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
        ChessScenario::step(&mut self.state, &taken, dt)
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
