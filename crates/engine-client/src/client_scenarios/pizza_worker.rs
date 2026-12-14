//! Pizza normal play on a simulation worker.
//!
//! The worker owns the Pizza state and runs its fixed updates. The UI thread
//! queues input, reads the latest frame and status, and presents each newly
//! published frame, so long updates no longer delay presentation.

#[cfg(test)]
use std::any::Any;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use engine_common::{Action, RenderFrame, Scenario, StepResult, TickModel};
use scenario_pizza::{PizzaScenario, PizzaState};

use super::pizza::{REGISTRATION, status_of, step_with_lab};
use super::simulation_worker::{Boundary, Simulation, SimulationWorker, lock};
use super::{ClientScenario, RenderBackend, ScenarioRegistration};
use crate::host::{PizzaStatus, fixed_step_duration};
use crate::input::ClientInput;
use crate::pizza_lab::Recorder;
use crate::render::{FrameLayout, Viewport};

pub(crate) type PizzaWorker = SimulationWorker<PizzaSimulation>;

/// Pizza normal play whose updates run on a `PizzaWorker`.
pub(crate) struct PizzaWorkerClientScenario {
    worker: PizzaWorker,
    aspect_ratio: f32,
}

impl PizzaWorkerClientScenario {
    pub(crate) fn spawn(
        state: PizzaState,
        lab: Option<Recorder>,
        aspect_ratio: f32,
    ) -> io::Result<Self> {
        let dt =
            fixed_step_duration(PizzaScenario::tick_model()).expect("Pizza runs fixed updates");
        Ok(Self {
            worker: PizzaWorker::spawn(PizzaSimulation { state, lab }, dt)?,
            aspect_ratio,
        })
    }

    #[cfg(test)]
    pub(crate) fn worker(&self) -> &PizzaWorker {
        &self.worker
    }
}

impl ClientScenario for PizzaWorkerClientScenario {
    fn registration(&self) -> &'static ScenarioRegistration {
        &REGISTRATION
    }

    fn pizza_status(&self) -> Option<PizzaStatus> {
        Some(self.worker.status())
    }

    fn tick_model(&self) -> TickModel {
        PizzaScenario::tick_model()
    }

    /// The host only steps worker adapters without time, to cancel pointer
    /// input or trigger an event; these apply before it continues.
    fn step(&mut self, actions: &[Action], _dt: Duration) -> StepResult {
        if !actions.is_empty() {
            self.worker.submit(Command::Actions(actions.to_vec()), true);
        }
        StepResult::default()
    }

    fn map_input(&self, input: &mut ClientInput, benchmark_active: bool) -> Vec<Action> {
        if benchmark_active {
            return Vec::new();
        }
        input.pizza_hand_actions()
    }

    fn render_frames(&self, _renderer: RenderBackend, _viewport: Viewport) -> Vec<RenderFrame> {
        vec![RenderFrame::clone(&self.worker.frame())]
    }

    fn frame_layout(&self) -> FrameLayout {
        FrameLayout::EqualHorizontal
    }

    fn publish_realtime_actions(&self, actions: &[Action], _observed_at: Instant) {
        self.worker
            .submit(Command::Actions(actions.to_vec()), false);
    }

    fn has_simulation_worker(&self) -> bool {
        true
    }

    fn simulation_worker_updates(&self) -> Option<u64> {
        Some(self.worker.updates())
    }

    fn simulation_worker_frame(&self) -> Option<u64> {
        Some(self.worker.generation())
    }

    fn set_realtime_paused(&self, paused: bool) {
        self.worker.set_paused(paused);
    }

    fn shutdown_realtime(&mut self) {
        self.worker.stop();
    }

    fn set_viewport(&mut self, viewport: Viewport) {
        let aspect_ratio = viewport.aspect_ratio();
        if aspect_ratio != self.aspect_ratio {
            self.aspect_ratio = aspect_ratio;
            // Waiting keeps the next presented frame inside the new walls.
            self.worker.submit(Command::AspectRatio(aspect_ratio), true);
        }
    }

    fn set_shared_sandbox(&mut self, shared: bool) {
        self.worker.submit(Command::LockBounds(shared), false);
    }

    fn runtime_error(&self) -> Option<String> {
        self.worker.error()
    }

    fn runtime_diagnostics(&self) -> String {
        let (hands, held, locked) = self.worker.hand_metrics();
        format!(
            "pizza_simulation_worker=1\npizza_worker_updates={}\npizza_worker_dropped_backlogs={}\npizza_hands={hands}\npizza_held_balls={held}\npizza_bounds_locked={locked}",
            self.worker.updates(),
            self.worker.dropped_backlogs()
        )
    }

    #[cfg(test)]
    fn as_any(&self) -> &dyn Any {
        self
    }

    #[cfg(test)]
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// The state a worker owns.
pub(crate) struct PizzaSimulation {
    pub state: PizzaState,
    pub lab: Option<Recorder>,
}

impl PizzaSimulation {
    fn step(&mut self, actions: &[Action], dt: Duration) {
        step_with_lab(&mut self.state, &mut self.lab, actions, dt);
    }
}

impl Simulation for PizzaSimulation {
    type Command = Command;
    type Published = Published;

    const NAME: &'static str = "Pizza";

    fn first_publication(&mut self) -> Published {
        Published {
            frame: Arc::new(PizzaScenario::render_frame(&self.state)),
            status: status_of(&self.state),
            hands: self.state.active_hand_count(),
            held_balls: self
                .state
                .hands
                .values()
                .filter(|h| h.held_ball_id.is_some())
                .count(),
            bounds_locked: self.state.bounds_locked(),
            generation: 1,
        }
    }

    fn update(&mut self, dt: Duration) {
        self.step(&[], dt);
    }

    fn apply(&mut self, command: Command) {
        match command {
            // Pizza applies actions before advancing, so applying them without
            // time now equals applying them in the next update.
            Command::Actions(actions) => self.step(&actions, Duration::ZERO),
            Command::AspectRatio(aspect_ratio) => self.state.set_aspect_ratio(aspect_ratio),
            Command::LockBounds(locked) => self.state.set_bounds_locked(locked),
            #[cfg(test)]
            Command::Panic => panic!("requested by test"),
        }
    }

    /// Every update and command publishes a new frame.
    fn publish(&mut self, published: &Mutex<Published>, _after: Boundary) {
        let frame = Arc::new(PizzaScenario::render_frame(&self.state));
        let status = status_of(&self.state);
        let hands = self.state.active_hand_count();
        let held_balls = self
            .state
            .hands
            .values()
            .filter(|h| h.held_ball_id.is_some())
            .count();
        let bounds_locked = self.state.bounds_locked();
        let mut published = lock(published);
        published.frame = frame;
        published.status = status;
        published.hands = hands;
        published.held_balls = held_balls;
        published.bounds_locked = bounds_locked;
        published.generation += 1;
    }
}

/// UI requests, applied in order at update boundaries without advancing time.
pub(crate) enum Command {
    Actions(Vec<Action>),
    AspectRatio(f32),
    LockBounds(bool),
    #[cfg(test)]
    Panic,
}

pub(crate) struct Published {
    frame: Arc<RenderFrame>,
    status: PizzaStatus,
    hands: usize,
    held_balls: usize,
    bounds_locked: bool,
    /// Counts publications, so the host presents each frame once.
    generation: u64,
}

impl PizzaWorker {
    fn frame(&self) -> Arc<RenderFrame> {
        Arc::clone(&self.published().frame)
    }

    fn status(&self) -> PizzaStatus {
        self.published().status.clone()
    }

    fn generation(&self) -> u64 {
        self.published().generation
    }

    fn hand_metrics(&self) -> (usize, usize, bool) {
        let p = self.published();
        (p.hands, p.held_balls, p.bounds_locked)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_common::{PointerAction, PointerPhase, RenderPoint};
    use scenario_pizza::profile::Sample;
    use scenario_pizza::{PizzaAction, PizzaBounds, PizzaEventKind, capacity_lab};
    use std::thread;

    const DT: Duration = Duration::from_nanos(16_666_667);

    fn fixture() -> PizzaState {
        capacity_lab::mixed_size_fixture(500, 500, PizzaBounds::default(), 7).unwrap()
    }

    fn manual_worker(state: PizzaState) -> PizzaWorker {
        let worker = PizzaWorker::spawn(PizzaSimulation { state, lab: None }, DT).unwrap();
        worker.use_manual_pacing();
        worker.set_paused(false);
        worker
    }

    fn pointer(phase: PointerPhase) -> Action {
        Action::Pointer(PointerAction {
            position: RenderPoint::new(30.0, 16.875),
            phase,
        })
    }

    #[test]
    fn the_host_and_worker_share_one_update_length() {
        assert_eq!(fixed_step_duration(PizzaScenario::tick_model()), Some(DT));
    }

    #[test]
    fn worker_updates_and_queued_input_match_direct_stepping() {
        let trigger = PizzaAction::TriggerEvent(PizzaEventKind::DirectionalGravity).encode();
        let mut direct = fixture();
        for tick in 0..240 {
            let actions = match tick {
                30 => vec![pointer(PointerPhase::Press)],
                45 => vec![pointer(PointerPhase::Release)],
                120 => vec![trigger.clone()],
                _ => Vec::new(),
            };
            PizzaScenario::step(&mut direct, &actions, DT);
        }

        let mut worker = manual_worker(fixture());
        worker.advance(30);
        worker.submit(Command::Actions(vec![pointer(PointerPhase::Press)]), false);
        worker.advance(15);
        worker.submit(
            Command::Actions(vec![pointer(PointerPhase::Release)]),
            false,
        );
        worker.advance(75);
        worker.submit(Command::Actions(vec![trigger]), true);
        worker.advance(120);
        assert_eq!(worker.updates(), 240);
        assert_eq!(worker.status().observation.tick, 240);
        let simulation = worker.stop().unwrap();
        assert_eq!(
            Sample::capture(&simulation.state).fingerprint,
            Sample::capture(&direct).fingerprint
        );
        assert_eq!(simulation.state.population(), direct.population());
    }

    #[test]
    fn waiting_commands_apply_while_paused_without_advancing_time() {
        let worker = manual_worker(fixture());
        worker.advance(3);
        worker.set_paused(true);
        let trigger = PizzaAction::TriggerEvent(PizzaEventKind::DirectionalGravity).encode();
        worker.submit(Command::Actions(vec![trigger]), true);
        let status = worker.status();
        assert_eq!(status.observation.tick, 3);
        assert!(matches!(
            status.observation.event,
            scenario_pizza::PizzaEventState::Idle {
                pending_manual: Some(PizzaEventKind::DirectionalGravity),
                ..
            }
        ));
        worker.submit(Command::AspectRatio(0.6), true);
        assert_eq!(worker.status().observation.tick, 3);
        assert_eq!(worker.updates(), 3);
    }

    #[test]
    fn every_update_and_command_publishes_a_new_frame() {
        let worker = manual_worker(fixture());
        let first = worker.generation();
        worker.advance(3);
        assert_eq!(worker.generation(), first + 3);
        worker.set_paused(true);
        assert_eq!(worker.generation(), first + 3);
        worker.submit(Command::AspectRatio(0.6), true);
        assert_eq!(worker.generation(), first + 4);
    }

    #[test]
    fn paused_real_time_worker_stops_at_an_update_boundary() {
        let worker = PizzaWorker::spawn(
            PizzaSimulation {
                state: fixture(),
                lab: None,
            },
            DT,
        )
        .unwrap();
        worker.set_paused(false);
        let started = Instant::now();
        while worker.updates() < 3 {
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "worker did not run"
            );
            thread::sleep(Duration::from_millis(5));
        }
        worker.set_paused(true);
        let paused = worker.updates();
        assert_eq!(worker.status().observation.tick, paused);
        thread::sleep(Duration::from_millis(50));
        assert_eq!(worker.updates(), paused);
        worker.set_paused(false);
        while worker.updates() == paused {
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "worker did not resume"
            );
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_failed_update_is_reported_and_releases_waiting_callers() {
        let mut worker = manual_worker(fixture());
        worker.submit(Command::Panic, true);
        let error = worker.error().unwrap();
        assert!(error.contains("requested by test"), "{error}");
        assert!(error.starts_with("Pizza simulation stopped: "), "{error}");
        worker.set_paused(false);
        worker.submit(Command::AspectRatio(0.6), true);
        assert!(worker.stop().is_none());
    }
}
