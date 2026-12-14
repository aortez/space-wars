use std::time::Duration;

use engine_common::{Action, RenderFrame, Scenario, Settings, StepResult, TickModel};
use scenario_pizza::{PizzaBounds, PizzaConfig, PizzaScenario, PizzaState};

use super::{
    BenchmarkCounts, BenchmarkStepMetrics, ClientScenario, RenderBackend, ScenarioAsset,
    ScenarioCapabilities, ScenarioCreateError, ScenarioRegistration, ScenarioStartMode,
};
use crate::input::ClientInput;
use crate::render::{FrameLayout, Viewport};

pub(super) const REGISTRATION: ScenarioRegistration = ScenarioRegistration {
    id: "pizza",
    launcher_category: crate::client_scenarios::LauncherCategory::Main(3),
    capabilities: ScenarioCapabilities {
        benchmark: true,
        headless_benchmark: true,
        pointer_input: true,
        player_zoom: false,
        game_over: false,
        native_video: false,
        captures_gamepad_start: false,
        captures_gamepad_select: false,
    },
    controls_help: "Pizza: click or touch empty space to create a ball, or grab an existing ball to pull and fling it. On a cabinet or gamepad, move your hand with the joystick/D-pad and hold South/East to create, grab, and fling balls. Pause and choose Run gravity & resume to start a gravity event. Higher live ball limits increase CPU use; 5,000 is experimental.",
    create,
};

pub(crate) struct PizzaClientScenario {
    pub(crate) state: PizzaState,
    lab: Option<crate::pizza_lab::Recorder>,
}

fn create(
    seed: u64,
    settings: &Settings,
    viewport: Viewport,
    mode: ScenarioStartMode,
    asset: &ScenarioAsset,
) -> Result<Box<dyn ClientScenario>, ScenarioCreateError> {
    let setup = settings.pizza.normalized();
    let bounds = PizzaBounds::from_aspect_ratio(viewport.aspect_ratio());
    let config = match mode {
        ScenarioStartMode::Normal | ScenarioStartMode::Live => PizzaConfig {
            live_ball_limit: setup.live_ball_limit as usize,
            desired_ball_count: setup.desired_balls as usize,
            ball_spawn_rate: setup.ball_spawn_rate,
            bounds,
            gravity: Default::default(),
            automatic_events: setup.automatic_events,
            benchmark: None,
        },
        ScenarioStartMode::Benchmark(configuration) => {
            PizzaConfig::benchmark(configuration.pizza, bounds)
        }
    };
    let mut state = PizzaScenario::init(config, seed);
    let lab = if let ScenarioAsset::PizzaLab(config) = asset {
        if !mode.is_benchmark() {
            state = if config.ordinary {
                PizzaScenario::init(
                    PizzaConfig {
                        live_ball_limit: config.limit,
                        automatic_events: false,
                        bounds,
                        ..Default::default()
                    },
                    seed,
                )
            } else {
                scenario_pizza::capacity_lab::mixed_size_fixture(
                    config.balls,
                    config.limit,
                    bounds,
                    seed,
                )
                .map_err(|detail| ScenarioCreateError::RuntimeInitialization {
                    name: "pizza",
                    detail: detail.into(),
                })?
            };
            Some(crate::pizza_lab::Recorder::new(config.clone()))
        } else {
            None
        }
    } else {
        None
    };
    if mode == ScenarioStartMode::Live && simulation_worker_requested() {
        let worker = super::pizza_worker::PizzaWorkerClientScenario::spawn(
            state,
            lab,
            viewport.aspect_ratio(),
        )
        .map_err(|error| ScenarioCreateError::RuntimeInitialization {
            name: "pizza",
            detail: format!("could not start the simulation worker: {error}"),
        })?;
        return Ok(Box::new(worker));
    }
    Ok(Box::new(PizzaClientScenario { state, lab }))
}

/// Live play advances on a dedicated simulation thread unless
/// SPACEWARS_PIZZA_SIMULATION_WORKER=0. Unit tests step directly unless it is
/// 1, so they can drive updates synchronously; the worker has its own tests.
fn simulation_worker_requested() -> bool {
    match std::env::var("SPACEWARS_PIZZA_SIMULATION_WORKER").as_deref() {
        Ok("0") => false,
        Ok("1") => true,
        _ => !cfg!(test),
    }
}

/// One update with the lab hooks, shared by the direct and worker adapters.
pub(super) fn step_with_lab(
    state: &mut PizzaState,
    lab: &mut Option<crate::pizza_lab::Recorder>,
    actions: &[Action],
    dt: Duration,
) -> StepResult {
    if let Some(lab) = lab {
        lab.before_step(state, dt);
    }
    let result = PizzaScenario::step(state, actions, dt);
    if let Some(lab) = lab {
        lab.after_step(state, dt);
    }
    result
}

pub(super) fn status_of(state: &PizzaState) -> crate::host::PizzaStatus {
    crate::host::PizzaStatus {
        scenario_revision: 0,
        paused: false,
        observation: scenario_pizza::PizzaObservation {
            version: scenario_pizza::PIZZA_OBSERVATION_VERSION,
            tick: state.tick,
            event: state.event_state(),
        },
        ball_count: state.balls.len(),
        population: state.population(),
        held_ball_id: state.held_ball_id,
    }
}

impl ClientScenario for PizzaClientScenario {
    fn registration(&self) -> &'static ScenarioRegistration {
        &REGISTRATION
    }

    fn pizza_status(&self) -> Option<crate::host::PizzaStatus> {
        Some(status_of(&self.state))
    }

    fn tick_model(&self) -> TickModel {
        PizzaScenario::tick_model()
    }

    fn step(&mut self, actions: &[Action], dt: Duration) -> StepResult {
        step_with_lab(&mut self.state, &mut self.lab, actions, dt)
    }

    fn map_input(&self, input: &mut ClientInput, benchmark_active: bool) -> Vec<Action> {
        if benchmark_active {
            return Vec::new();
        }
        input.pizza_hand_actions()
    }

    fn render_frames(&self, _renderer: RenderBackend, _viewport: Viewport) -> Vec<RenderFrame> {
        vec![PizzaScenario::render_frame(&self.state)]
    }

    fn frame_layout(&self) -> FrameLayout {
        FrameLayout::EqualHorizontal
    }

    fn set_viewport(&mut self, viewport: Viewport) {
        self.state.set_aspect_ratio(viewport.aspect_ratio());
    }

    fn set_shared_sandbox(&mut self, shared: bool) {
        self.state.set_bounds_locked(shared);
    }

    fn runtime_diagnostics(&self) -> String {
        let held = self
            .state
            .hands
            .values()
            .filter(|h| h.held_ball_id.is_some())
            .count();
        format!(
            "pizza_hands={}\npizza_held_balls={}\npizza_bounds_locked={}",
            self.state.active_hand_count(),
            held,
            self.state.bounds_locked()
        )
    }

    fn benchmark_counts(&self) -> Option<BenchmarkCounts> {
        self.state.benchmark_config()?;
        let counts = self.state.benchmark_counts();
        let gravity = self.state.last_step_metrics.gravity;
        Some(BenchmarkCounts {
            balls: counts.balls,
            gravity_sources: gravity.source_count,
            gravity_targets: gravity.target_count,
            gravity_nodes: gravity.node_count,
            gravity_exact_interactions: gravity.exact_interactions,
            gravity_approximations: gravity.approximations,
            gravity_applied_sources: gravity.applied_sources,
            active_bodies: counts.active_bodies,
            sleeping_bodies: counts.sleeping_bodies,
            candidate_pairs: counts.candidate_pairs,
            contact_pairs: counts.contact_pairs,
            contacts: counts.contacts,
            added: counts.added,
            removed: counts.removed,
            ..BenchmarkCounts::default()
        })
    }

    fn benchmark_step_metrics(&self) -> Option<BenchmarkStepMetrics> {
        self.state.benchmark_config()?;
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
            snapshot_time: metrics.snapshot_time,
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
            // Pizza prices no contacts.
            contact_bind_time: Duration::ZERO,
            contact_price_time: Duration::ZERO,
            added: metrics.added,
            removed: metrics.removed,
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
