//! Playable Spacewars planetary water sandbox (`spacewars-water`, Milestone 2 of #1044).

use std::time::Duration;

use engine_common::{Action, RenderFrame, Scenario, Settings, StepResult, TickModel};
use scenario_spacewars::{SpacewarsScenario, SpacewarsState};

use super::{
    ClientScenario, ScenarioAsset, ScenarioCapabilities, ScenarioCreateError, ScenarioRegistration,
    ScenarioStartMode,
};
use crate::input::{ClientInput, GameKey};
use crate::render::{FrameLayout, Viewport};

pub(super) const REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "spacewars-water",
    launcher_category: crate::client_scenarios::LauncherCategory::Extra,
    capabilities: ScenarioCapabilities {
        benchmark: false,
        headless_benchmark: false,
        pointer_input: false,
        player_zoom: true,
        game_over: false,
        native_video: false,
        captures_gamepad_start: false,
        captures_gamepad_select: false,
    },
    controls_help: "Space-Wars Water: fly above a destructible 60 m ocean planet and 22 m water moon. Player 1: W thrust, S brake, X reverse, A/D turn, J wings, Space laser, K cannon (carves craters that oceans flood), U/I zoom. Gamepad: left stick or d-pad turns, RT thrusts, LT brakes, East face reverses, RB closes wings, South face fires laser, West face fires cannon. T or North face triggers a multi-gravity moon-to-planet water splash; V or LB toggles orbital and follow-ship views. Esc/Start pauses.",
    create,
};

pub(crate) struct SpacewarsWaterClientScenario {
    pub(crate) state: Box<SpacewarsState>,
}

fn create(
    seed: u64,
    _settings: &Settings,
    _viewport: Viewport,
    _mode: ScenarioStartMode,
    _asset: &ScenarioAsset,
) -> Result<Box<dyn ClientScenario>, ScenarioCreateError> {
    Ok(Box::new(SpacewarsWaterClientScenario {
        state: Box::new(SpacewarsScenario::init_water_fixture(seed)),
    }))
}

impl ClientScenario for SpacewarsWaterClientScenario {
    fn registration(&self) -> &'static ScenarioRegistration {
        &REGISTRATION
    }

    fn tick_model(&self) -> TickModel {
        SpacewarsScenario::tick_model()
    }

    fn step(&mut self, actions: &[Action], dt: Duration) -> StepResult {
        SpacewarsScenario::step(&mut self.state, actions, dt)
    }

    fn map_input(&self, input: &mut ClientInput, benchmark_active: bool) -> Vec<Action> {
        let mut actions =
            input.actions_for_spacewars(&self.state, benchmark_active, [false, false]);
        let (splash, view) = input.spacewars_terrain_gamepad_tools();
        actions.push(scenario_spacewars::water_fixture_controls(
            splash || input.is_pressed(GameKey::TerrainTool),
            view || input.is_pressed(GameKey::TerrainView),
        ));
        actions
    }

    fn render_frames(&self, viewport: Viewport) -> Vec<RenderFrame> {
        vec![SpacewarsScenario::render_water_fixture_for_viewport(
            &self.state,
            viewport.width,
            viewport.height,
        )]
    }

    fn frame_layout(&self) -> FrameLayout {
        FrameLayout::EqualHorizontal
    }

    fn zoom_player_in(&mut self, player: usize) {
        if player == 0 {
            self.state.zoom_player_in(0);
        }
    }

    fn zoom_player_out(&mut self, player: usize) {
        if player == 0 {
            self.state.zoom_player_out(0);
        }
    }

    fn runtime_diagnostics(&self) -> String {
        let diag = self.state.planetary_water_diagnostics().unwrap_or_default();
        format!(
            "spacewars_water_planets={}\nspacewars_water_droplets={}\nspacewars_water_transfers={}\nspacewars_water_splashes={}\nspacewars_water_craters={}\nspacewars_water_immersed={}\nspacewars_water_volume={:.3}",
            diag.planets,
            diag.droplets,
            diag.inter_body_transfers,
            diag.entry_splashes,
            diag.crater_syncs,
            diag.immersed_bodies,
            diag.total_volume
        )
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spacewars_water_client_scenario_steps_zooms_and_renders() {
        let mut client = create(
            42,
            &Settings::default(),
            Viewport::new(1024.0, 768.0),
            ScenarioStartMode::Normal,
            &ScenarioAsset::None,
        )
        .unwrap();
        assert_eq!(client.registration().id, "spacewars-water");
        assert_eq!(client.registration().display_name(), "Space-Wars Water");

        let dt = Duration::from_nanos(16_666_667);
        client.step(
            &[scenario_spacewars::water_fixture_controls(true, false)],
            dt,
        );
        client.step(
            &[scenario_spacewars::water_fixture_controls(false, false)],
            dt,
        );
        for _ in 0..30 {
            client.step(&[], dt);
        }
        client.zoom_player_in(0);
        client.zoom_player_out(0);

        let frames = client.render_frames(Viewport::new(1024.0, 768.0));
        assert_eq!(frames.len(), 1);
        let portrait = client.render_frames(Viewport::new(480.0, 800.0));
        assert_eq!(portrait.len(), 1);
        assert!(portrait[0].camera.height > frames[0].camera.height);
        let diag = client.runtime_diagnostics();
        assert!(diag.contains("spacewars_water_planets=2"), "{diag}");
        assert!(diag.contains("spacewars_water_splashes="), "{diag}");
    }
}
