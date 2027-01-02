use std::time::Duration;

use engine_common::{
    Action, RenderFrame, Scenario, Settings, SpacewarsController, StepResult, TickModel,
};
use engine_core::SpacewarsConfig;
use scenario_spacewars::{ShipForm, SpacewarsBenchmarkCounts, SpacewarsScenario, SpacewarsState};

use super::{
    BenchmarkCounts, BenchmarkStepMetrics, CenterPanelState, ClientScenario, PlayerPanelState,
    ScenarioAsset, ScenarioCapabilities, ScenarioCreateError, ScenarioRegistration,
    ScenarioStartMode,
};
use crate::input::{ClientInput, GameKey};
use crate::render::{self, FrameLayout, Viewport};

pub(super) const REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "spacewars-classic",
    launcher_category: crate::client_scenarios::LauncherCategory::Extra,
    capabilities: ScenarioCapabilities {
        benchmark: true,
        headless_benchmark: true,
        pointer_input: false,
        player_zoom: true,
        game_over: true,
        native_video: false,
        captures_gamepad_start: false,
        captures_gamepad_select: false,
    },
    controls_help: "Player 1: W thrust, S brake, X reverse, A/D turn, J wings, Space laser, K cannon, U/I zoom.\nPlayer 2: Numpad 8 thrust, Numpad 5 brake, Numpad 2 reverse, Numpad 4/6 turn, PageDown wings, Delete laser, End cannon, Insert/Home zoom.\nPad: left stick or d-pad left/right turns, RT or d-pad up thrusts, LT or d-pad down brakes, B reverses, RB closes wings, A fires laser, X fires cannon, Start pauses, Select shows controls. Zoom is available in the pause menu.",
    create,
};

pub(super) const TERRAIN_REGISTRATION: ScenarioRegistration =
    super::surface_sortie::TERRAIN_REGISTRATION;

/// A deterministic Spacewars workload for the benchmarks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum SpacewarsBenchmarkCase {
    /// The default universe at 500% health, its ships turning, thrusting and
    /// firing both weapons throughout, with debris and particles seeded.
    #[default]
    Standard,
    /// Deathmatch's small universe, without planets and full of asteroids.
    /// Both ships, at 500%, sit idle and are healed after each step, so no
    /// game ends and each run steps the same debris.
    Deathmatch,
}

impl SpacewarsBenchmarkCase {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Deathmatch => "deathmatch",
        }
    }
}

pub(crate) struct SpacewarsClientScenario {
    pub(crate) state: Box<SpacewarsState>,
    player_2_rule_bot: bool,
    benchmark: Option<SpacewarsBenchmarkCase>,
}

fn create(
    seed: u64,
    settings: &Settings,
    _viewport: Viewport,
    mode: ScenarioStartMode,
    _asset: &ScenarioAsset,
) -> Result<Box<dyn ClientScenario>, ScenarioCreateError> {
    if !mode.is_benchmark()
        && matches!(
            settings.spacewars.player_2_controller,
            SpacewarsController::PlannerBot
                | SpacewarsController::DestinationBot
                | SpacewarsController::ValueBot
                | SpacewarsController::RecoveryBot
                | SpacewarsController::LearnedFlightBot
                | SpacewarsController::C3ShipBot
        )
    {
        return Err(ScenarioCreateError::RuntimeInitialization { name: "spacewars-classic", detail: "Planner bot requires the material Spacewars match. Choose legacy bot or human for Classic.".into() });
    }
    let player_2_rule_bot = !mode.is_benchmark()
        && settings.spacewars.player_2_controller == SpacewarsController::RuleBot;
    let state = match mode {
        ScenarioStartMode::Normal | ScenarioStartMode::Live => {
            SpacewarsScenario::init(spacewars_config_from_settings(settings), seed)
        }
        ScenarioStartMode::Benchmark(configuration) => match configuration.spacewars {
            SpacewarsBenchmarkCase::Standard => SpacewarsScenario::init_benchmark(seed),
            SpacewarsBenchmarkCase::Deathmatch => {
                let mut config = SpacewarsConfig::deathmatch();
                for player in &mut config.players {
                    player.health_percent = 500;
                }
                SpacewarsScenario::init(config, seed)
            }
        },
    };
    let benchmark = match mode {
        ScenarioStartMode::Normal | ScenarioStartMode::Live => None,
        ScenarioStartMode::Benchmark(configuration) => Some(configuration.spacewars),
    };
    Ok(Box::new(SpacewarsClientScenario {
        state: Box::new(state),
        player_2_rule_bot,
        benchmark,
    }))
}

impl ClientScenario for SpacewarsClientScenario {
    fn registration(&self) -> &'static ScenarioRegistration {
        if self.state.is_terrain_fixture() {
            &TERRAIN_REGISTRATION
        } else {
            &REGISTRATION
        }
    }

    fn tick_model(&self) -> TickModel {
        SpacewarsScenario::tick_model()
    }

    fn step(&mut self, actions: &[Action], dt: Duration) -> StepResult {
        let result = SpacewarsScenario::step(&mut self.state, actions, dt);
        if self.benchmark == Some(SpacewarsBenchmarkCase::Deathmatch) {
            for ship in &mut self.state.ships {
                ship.life = ship.life_max;
            }
        }
        result
    }

    fn map_input(&self, input: &mut ClientInput, benchmark_active: bool) -> Vec<Action> {
        if benchmark_active && self.benchmark == Some(SpacewarsBenchmarkCase::Deathmatch) {
            return Vec::new();
        }
        let mut actions = input.actions_for_spacewars(
            &self.state,
            benchmark_active,
            [false, self.player_2_rule_bot],
        );
        if self.state.is_terrain_fixture() {
            let (tunnel, view) = input.spacewars_terrain_gamepad_tools();
            actions.push(scenario_spacewars::terrain_fixture_controls(
                tunnel || input.is_pressed(GameKey::TerrainTool),
                view || input.is_pressed(GameKey::TerrainView),
            ));
        }
        actions
    }

    fn render_frames(&self, viewport: Viewport) -> Vec<RenderFrame> {
        if self.state.is_terrain_fixture() {
            return vec![SpacewarsScenario::render_terrain_fixture(&self.state)];
        }
        let player_view_aspect_ratio =
            render::frame_viewports(viewport, 4, FrameLayout::SpacewarsLocalPlay)[0].aspect_ratio();
        SpacewarsScenario::render_raster_local_play_frames(&self.state, player_view_aspect_ratio)
    }

    fn render_frames_with_camera(
        &self,
        viewport: Viewport,
        camera_override: Option<&super::CameraOverrideFn<'_>>,
    ) -> Vec<RenderFrame> {
        let Some(transform) = camera_override else {
            return self.render_frames(viewport);
        };
        if self.state.is_terrain_fixture() {
            let mut frame = SpacewarsScenario::render_terrain_fixture(&self.state);
            frame.camera = transform(0, frame.camera, viewport);
            return vec![frame];
        }
        let panes = render::frame_viewports(viewport, 4, FrameLayout::SpacewarsLocalPlay);
        let player_view_aspect_ratio = panes[0].aspect_ratio();
        SpacewarsScenario::render_raster_local_play_frames_with_cameras(
            &self.state,
            player_view_aspect_ratio,
            |pane_idx, base| {
                let pane = panes.get(pane_idx).copied().unwrap_or(panes[0]);
                transform(pane_idx, base, pane)
            },
        )
    }

    fn frame_layout(&self) -> FrameLayout {
        if self.state.is_terrain_fixture() {
            FrameLayout::EqualHorizontal
        } else {
            FrameLayout::SpacewarsLocalPlay
        }
    }

    fn center_panel_state(
        &self,
        paused: bool,
        benchmark_active: bool,
        performance_text: &str,
    ) -> Option<CenterPanelState> {
        if self.state.is_terrain_fixture() {
            return None;
        }
        Some(center_panel_state(
            &self.state,
            paused,
            benchmark_active,
            performance_text,
        ))
    }

    fn is_game_over(&self) -> bool {
        self.state.winner.is_some()
    }

    fn zoom_player_in(&mut self, player: usize) {
        self.state.zoom_player_in(player);
    }

    fn zoom_player_out(&mut self, player: usize) {
        self.state.zoom_player_out(player);
    }

    fn hand_seat_to_bot(&mut self, seat: usize) -> bool {
        if seat == 1 && !self.player_2_rule_bot {
            self.player_2_rule_bot = true;
            return true;
        }
        false
    }

    fn scene_state(&self) -> Option<spacewars_control::SceneState> {
        let planets = self
            .state
            .planets
            .iter()
            .enumerate()
            .map(|(id, planet)| {
                let orbit_vel = engine_core::Vec2::from_radians(planet.orbit_angle)
                    .rotate_radians(std::f32::consts::FRAC_PI_2)
                    * (planet.orbit_radius * planet.orbit_omega);
                spacewars_control::ScenePlanetSummary {
                    id,
                    pos: [planet.position.x, planet.position.y],
                    vel: [orbit_vel.x, orbit_vel.y],
                    radius: planet.radius,
                    owner: planet.owner_id,
                    flag_pos: None,
                }
            })
            .collect();
        let scores = self
            .state
            .players
            .iter()
            .enumerate()
            .map(|(seat, player)| spacewars_control::SceneSeatScore {
                seat,
                side: self.state.sides.get(seat).map_or(seat, |side| side.index()),
                owned_planets: player.planet_count,
                alive: !player.eliminated,
            })
            .collect();
        let actors = self
            .state
            .ships
            .iter()
            .enumerate()
            .map(|(seat, ship)| {
                let posture = if ship.dead {
                    "destroyed"
                } else if ship.form == ShipForm::EscapePod {
                    "pod_flying"
                } else {
                    "flying"
                };
                let (controller, brain) = if seat == 1 && self.player_2_rule_bot {
                    (
                        spacewars_control::SceneActorController::Scripted,
                        Some("rule-bot".into()),
                    )
                } else {
                    (spacewars_control::SceneActorController::Human, None)
                };
                let health = if ship.life_max > 0.0 {
                    (ship.life / ship.life_max).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                spacewars_control::SceneActor {
                    id: format!("spacewars.ship:{seat}"),
                    kind: spacewars_control::SceneActorKind::Ship,
                    seat: Some(seat),
                    pos: [ship.position.x, ship.position.y],
                    vel: [ship.velocity.x, ship.velocity.y],
                    posture: posture.into(),
                    health: Some(health),
                    energy: None,
                    controller,
                    brain,
                    facing: None,
                    saying: None,
                    detail: None,
                    current_goal: None,
                    lease: None,
                }
            })
            .collect();
        Some(spacewars_control::SceneState {
            schema_version: spacewars_control::SCENE_STATE_SCHEMA_VERSION,
            scenario: self.registration().id.into(),
            scenario_revision: 0,
            tick: self.state.tick,
            paused: false,
            game_over: self.state.winner.is_some(),
            camera: None,
            audio: None,
            clock: None,
            spacewars: Some(spacewars_control::SceneSpacewarsSummary {
                planets,
                scores,
                match_over: self.state.winner.is_some(),
                winner: self
                    .state
                    .winner
                    .map(|idx| format!("Player {} wins", idx + 1)),
            }),
            actors,
            completed_leases: Vec::new(),
        })
    }

    fn benchmark_counts(&self) -> Option<BenchmarkCounts> {
        let SpacewarsBenchmarkCounts {
            asteroids,
            fragments,
            shells,
            particles,
            active_bodies,
            sleeping_bodies,
            candidate_pairs,
            contact_pairs,
            contacts,
        } = SpacewarsScenario::benchmark_counts(&self.state);
        let gravity = self.state.last_step_metrics.gravity;
        Some(BenchmarkCounts {
            asteroids,
            fragments,
            shells,
            particles,
            gravity_sources: gravity.source_count,
            gravity_targets: gravity.target_count,
            gravity_nodes: gravity.node_count,
            gravity_exact_interactions: gravity.exact_interactions,
            gravity_approximations: gravity.approximations,
            gravity_applied_sources: gravity.applied_sources,
            active_bodies,
            sleeping_bodies,
            candidate_pairs,
            contact_pairs,
            contacts,
            added: self.state.last_step_metrics.added,
            removed: self.state.last_step_metrics.removed,
            ..BenchmarkCounts::default()
        })
    }

    fn benchmark_step_metrics(&self) -> Option<BenchmarkStepMetrics> {
        let metrics = self.state.last_step_metrics;
        Some(BenchmarkStepMetrics {
            workload_time: metrics.workload_time,
            lifecycle_time: metrics.lifecycle_time,
            gravity_time: metrics.gravity_time,
            gravity_validation_time: metrics.gravity.validation_time,
            gravity_build_time: metrics.gravity.build_time,
            gravity_aggregation_time: metrics.gravity.aggregation_time,
            gravity_traversal_time: metrics.gravity.traversal_time,
            collision_time: metrics.collision_time,
            physics_time: metrics.physics_time,
            rapier_step_time: metrics.rapier.rapier_step_time,
            rapier_update_time: metrics.rapier.update_time,
            rapier_user_changes_time: metrics.rapier.user_changes_time,
            rapier_kinematic_interpolation_time: metrics.rapier.kinematic_interpolation_time,
            rapier_collision_detection_time: metrics.rapier.collision_detection_time,
            rapier_broad_phase_time: metrics.rapier.broad_phase_time,
            rapier_final_broad_phase_time: metrics.rapier.final_broad_phase_time,
            rapier_narrow_phase_time: metrics.rapier.narrow_phase_time,
            rapier_island_time: metrics.rapier.island_time,
            rapier_island_constraints_time: metrics.rapier.island_constraints_time,
            rapier_solver_time: metrics.rapier.solver_time,
            capture_time: metrics.rapier.capture_time,
            contact_bind_time: metrics.contact_bind_time,
            contact_price_time: metrics.contact_price_time,
            added: metrics.added,
            removed: metrics.removed,
            ..BenchmarkStepMetrics::default()
        })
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

fn spacewars_config_from_settings(settings: &Settings) -> SpacewarsConfig {
    let setup = settings.spacewars.normalized();
    let mut config = SpacewarsConfig {
        universe_radius: setup.universe_radius,
        use_planets: setup.use_planets,
        asteroid_probability_per_sec: if setup.asteroids_enabled {
            setup.asteroid_probability_per_sec
        } else {
            0.0
        },
        player_view_heights: [setup.player_1_view_height, setup.player_2_view_height],
        ..SpacewarsConfig::default()
    };
    for player in &mut config.players {
        player.health_percent = setup.player_health_percent;
    }
    if setup.player_2_controller == SpacewarsController::RuleBot {
        config.players[1].name = "Rule Bot".into();
    }
    config
}

fn center_panel_state(
    state: &SpacewarsState,
    paused: bool,
    benchmark_active: bool,
    performance_text: &str,
) -> CenterPanelState {
    let player_1_planets = state.players[0].planet_count;
    let player_2_planets = state.players[1].planet_count;
    let free_planets = state
        .planets
        .len()
        .saturating_sub(player_1_planets + player_2_planets);
    let total_planets = state.planets.len().max(1) as f32;

    CenterPanelState {
        player_1: player_panel_state(state, 0),
        player_2: player_panel_state(state, 1),
        planet_score_label: format!(
            "Planets  P1 {player_1_planets} | Free {free_planets} | P2 {player_2_planets}"
        ),
        player_1_planet_fraction: player_1_planets as f32 / total_planets,
        player_2_planet_fraction: player_2_planets as f32 / total_planets,
        player_1_planet_score: planet_score_text(player_1_planets),
        free_planet_score: planet_score_text(free_planets),
        player_2_planet_score: planet_score_text(player_2_planets),
        message_text: panel_message(state, paused, benchmark_active),
        performance_text: performance_text.into(),
    }
}

fn planet_score_text(count: usize) -> String {
    if count == 0 {
        String::new()
    } else {
        count.to_string()
    }
}

fn panel_message(state: &SpacewarsState, paused: bool, benchmark_active: bool) -> String {
    if let Some(winner) = state.winner.and_then(|winner| state.players.get(winner)) {
        return format!("P{} Wins | R Restart | B Bench | Esc Launch", winner.id + 1);
    }
    if benchmark_active && paused {
        "Bench Paused | P/Esc Resume | B Reset | Q Launch".into()
    } else if benchmark_active {
        "Bench | P/Esc Pause | B Reset | R Game".into()
    } else if paused {
        "Paused | P/Esc Resume | R Restart | B Bench | Q Launch".into()
    } else {
        "P/Esc Pause | R Restart | B Bench".into()
    }
}

fn player_panel_state(state: &SpacewarsState, player_index: usize) -> PlayerPanelState {
    let player = &state.players[player_index];
    let ship = &state.ships[player_index];
    if player.eliminated {
        return PlayerPanelState {
            name: format!("Player {}: {}", player.id + 1, player.name),
            status: "Eliminated".into(),
            status_fraction: 0.0,
            color: player.color,
        };
    }

    let status_fraction = if ship.life_max <= 0.0 {
        0.0
    } else {
        (ship.life / ship.life_max).clamp(0.0, 1.0)
    };
    let percent = (status_fraction * 100.0).round() as u32;
    let label = match ship.form {
        ShipForm::Ship => "Ship Health",
        ShipForm::EscapePod => "Pod Rebuild",
    };
    PlayerPanelState {
        name: format!("Player {}: {}", player.id + 1, player.name),
        status: format!("{label}: {percent}%"),
        status_fraction,
        color: player.color,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client_scenarios::BenchmarkConfiguration;

    #[test]
    fn normal_launch_installs_and_labels_the_opt_in_rule_bot() {
        let mut settings = Settings::default();
        settings.spacewars.player_2_controller = SpacewarsController::RuleBot;

        let scenario = create(
            29,
            &settings,
            Viewport::new(1280.0, 720.0),
            ScenarioStartMode::Normal,
            &ScenarioAsset::None,
        )
        .unwrap();
        let scenario = scenario
            .as_any()
            .downcast_ref::<SpacewarsClientScenario>()
            .unwrap();

        assert!(scenario.player_2_rule_bot);
        assert_eq!(scenario.state.players[1].name, "Rule Bot");
        assert_eq!(
            player_panel_state(&scenario.state, 1).name,
            "Player 2: Rule Bot"
        );
    }

    #[test]
    fn benchmark_launch_keeps_its_deterministic_benchmark_controller() {
        let mut settings = Settings::default();
        settings.spacewars.player_2_controller = SpacewarsController::RuleBot;

        let scenario = create(
            29,
            &settings,
            Viewport::new(1280.0, 720.0),
            ScenarioStartMode::Benchmark(BenchmarkConfiguration::default()),
            &ScenarioAsset::None,
        )
        .unwrap();
        let scenario = scenario
            .as_any()
            .downcast_ref::<SpacewarsClientScenario>()
            .unwrap();

        assert!(!scenario.player_2_rule_bot);
        assert_eq!(scenario.state.players[1].name, "Player 2");
    }

    #[test]
    fn the_deathmatch_benchmark_keeps_its_idle_ships_alive() {
        let configuration = BenchmarkConfiguration {
            spacewars: SpacewarsBenchmarkCase::Deathmatch,
            ..BenchmarkConfiguration::default()
        };
        let mut scenario = create(
            7,
            &Settings::default(),
            Viewport::new(1280.0, 720.0),
            ScenarioStartMode::Benchmark(configuration),
            &ScenarioAsset::None,
        )
        .unwrap();
        let mut input = ClientInput::default();
        let mut struck = 0;
        for _ in 0..600 {
            let actions = scenario.map_input(&mut input, true);
            assert!(actions.is_empty());
            scenario.step(&actions, Duration::from_nanos(16_666_667));
            let state = &scenario
                .as_any()
                .downcast_ref::<SpacewarsClientScenario>()
                .unwrap()
                .state;
            struck += state.ship_debris_collisions.len();
            assert!(state.planets.is_empty());
            assert!(state.winner.is_none());
            for ship in &state.ships {
                assert_eq!(ship.form, ShipForm::Ship);
                assert_eq!(ship.life, ship.life_max);
            }
        }
        // Asteroids strike the ships, so the healing is needed.
        assert!(struck > 0);
    }

    #[test]
    fn classic_spacewars_scene_state_reports_planet_orbital_velocity() {
        let mut scenario = create(
            7,
            &Settings::default(),
            Viewport::new(1280.0, 720.0),
            ScenarioStartMode::Normal,
            &ScenarioAsset::None,
        )
        .unwrap();
        let dt = Duration::from_nanos(16_666_667);
        let before = scenario.scene_state().expect("classic scene state");
        let p0_before = &before.spacewars.as_ref().unwrap().planets[0];
        let speed = p0_before.vel[0].hypot(p0_before.vel[1]);
        assert!(
            speed > 0.1,
            "expected non-zero orbital velocity on classic planet 0, got {:?}",
            p0_before.vel
        );
        for _ in 0..30 {
            scenario.step(&[], dt);
        }
        let after = scenario.scene_state().unwrap();
        let p0_after = &after.spacewars.as_ref().unwrap().planets[0];
        let moved = (p0_after.pos[0] - p0_before.pos[0]).hypot(p0_after.pos[1] - p0_before.pos[1]);
        assert!(moved > 0.05);
    }
}
