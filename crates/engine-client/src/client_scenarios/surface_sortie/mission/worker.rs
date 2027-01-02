//! The Spacewars match on a simulation worker.
//!
//! The worker owns the whole match: its state, cameras, bots and timing
//! profile. The UI thread sends the controls held now and the screen's size,
//! and presents each picture the worker builds. After an update the worker
//! builds a picture only when the screen has taken the one before, so it
//! builds none that is never shown. When updates stop, at a pause or the
//! round's end, it pictures the state they stopped at.
//!
//! The GPU scene hands each picture back once it has drawn it. The worker
//! frees it there and keeps its polygons' point vectors for the next picture,
//! as the pooled sources do for a scenario that the UI thread steps.

#[cfg(test)]
use std::any::Any;
use std::cell::Cell;
use std::io;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use engine_common::{Action, RenderFrame, RenderPointPool, StepResult, TickModel};

use super::super::{SortieControls, human_seat_actions};
use super::MaterialMissionClientScenario;
use crate::client_scenarios::simulation_worker::{Boundary, Simulation, SimulationWorker, lock};
use crate::client_scenarios::{ClientScenario, ScenarioRegistration};
use crate::gpu_scene::source_control::LIMIT_BYTES;
use crate::host::fixed_step_duration;
use crate::input::{ClientInput, SurfaceKeys};
use crate::render::{FrameLayout, Viewport};
use crate::scoreboard::RoundResult;
use crate::stations::remote::GuestViewTarget;

/// The live match advances on a simulation worker unless
/// SPACEWARS_MATCH_SIMULATION_WORKER=0. Unit tests step directly unless it is
/// 1, so they can drive updates synchronously; the worker has its own tests.
pub(super) fn requested() -> bool {
    match std::env::var("SPACEWARS_MATCH_SIMULATION_WORKER").as_deref() {
        Ok("0") => false,
        Ok("1") => true,
        _ => !cfg!(test),
    }
}

type MatchWorker = SimulationWorker<MatchSimulation>;

/// Spent pictures waiting for the worker's next build. The screen hands back
/// at most one a build, so more wait only while the worker builds none.
const SPENT_LIMIT: usize = 2;

/// The match whose updates and pictures run on a `MatchWorker`.
pub(super) struct MatchWorkerClientScenario {
    worker: MatchWorker,
    registration: &'static ScenarioRegistration,
    tick_model: TickModel,
    controls: SortieControls,
    bots: Cell<[bool; scenario_spacewars::MAX_SPACEWARS_SEATS]>,
    spectate_prev_next: Cell<(bool, bool)>,
    viewport: Viewport,
    /// Whether the host last paused the worker.
    paused: Cell<bool>,
    guest_targets: Vec<GuestViewTarget>,
}

impl MatchWorkerClientScenario {
    pub(super) fn spawn(
        scenario: MaterialMissionClientScenario,
        viewport: Viewport,
    ) -> io::Result<Self> {
        let tick_model = scenario.tick_model();
        let dt = fixed_step_duration(tick_model).expect("the match runs fixed updates");
        let controls = scenario.sortie.controls();
        let bots = scenario.bots;
        Ok(Self {
            registration: scenario.registration,
            tick_model,
            controls,
            bots: Cell::new(bots),
            spectate_prev_next: Cell::new((false, false)),
            viewport,
            paused: Cell::new(true),
            guest_targets: Vec::new(),
            worker: MatchWorker::spawn(MatchSimulation::new(scenario, viewport), dt)?,
        })
    }

    /// Recomputes neutral human controls using the current bot mask and
    /// active body keys so seats handed over since spawn are cleanly released
    /// on pause.
    fn released_controls(&self) -> Vec<Action> {
        let published = self.worker.published();
        let surface_keys = published.surface_keys;
        let bots = published.bots;
        drop(published);
        self.bots.set(bots);
        human_seat_actions(
            &self
                .controls
                .actions(&ClientInput::default(), &surface_keys),
            &bots,
        )
    }

    /// The picture last built, which the screen now takes. Also records whether
    /// the GPU scene is active so subsequent worker builds can emit deferred
    /// retained groups even though `gpu_scene::start_session` runs after spawn.
    fn take_frames(&self) -> Option<Vec<RenderFrame>> {
        let mut published = self.worker.published();
        published.defer_retained = crate::gpu_scene::requested();
        published.frames.take()
    }

    #[cfg(test)]
    fn worker(&self) -> &MatchWorker {
        &self.worker
    }
}

impl ClientScenario for MatchWorkerClientScenario {
    fn registration(&self) -> &'static ScenarioRegistration {
        self.registration
    }

    fn tick_model(&self) -> TickModel {
        self.tick_model
    }

    /// The host steps a worker's scenario only to deliver pointer input or
    /// Pizza's events, and the match takes neither.
    fn step(&mut self, _actions: &[Action], _dt: Duration) -> StepResult {
        StepResult::default()
    }

    fn map_input(&self, input: &mut ClientInput, _benchmark_active: bool) -> Vec<Action> {
        let published = self.worker.published();
        let surface_keys = published.surface_keys;
        let bots = published.bots;
        let spectate_single_view = published.spectate_single_view;
        drop(published);
        self.bots.set(bots);
        if spectate_single_view {
            let (prev, next) = input.spectate_switch_held();
            let (was_prev, was_next) = self.spectate_prev_next.replace((prev, next));
            if next && !was_next {
                self.worker.submit(Command::SpectateStep(1), false);
            } else if prev && !was_prev {
                self.worker.submit(Command::SpectateStep(-1), false);
            }
        } else {
            self.spectate_prev_next.set((false, false));
        }
        human_seat_actions(&self.controls.actions(input, &surface_keys), &bots)
    }

    /// Takes the worker's latest picture, and tells the worker when, so that
    /// its updates keep in step with the screen. When the screen has already
    /// taken it, such as when it is first shown or after a resize, the worker
    /// builds another between updates, and this waits for it.
    fn render_frames(&self, _viewport: Viewport) -> Vec<RenderFrame> {
        if let Some(frames) = self.take_frames() {
            self.worker.picture_taken();
            return frames;
        }
        self.worker.submit(Command::Picture, true);
        self.take_frames().unwrap_or_default()
    }

    fn render_frames_with_camera(
        &self,
        viewport: Viewport,
        camera_override: Option<&crate::client_scenarios::CameraOverrideFn<'_>>,
    ) -> Vec<RenderFrame> {
        let worker_applied = self.worker.published().camera_override_active;
        let mut frames = self.render_frames(viewport);
        if !worker_applied && let Some(transform) = camera_override {
            crate::client_scenarios::apply_camera_override_to_frames(
                &mut frames,
                viewport,
                self.frame_layout(),
                transform,
            );
        }
        frames
    }

    fn native_player_panes(
        &self,
        _viewport: Viewport,
    ) -> Option<Vec<(engine_common::Camera2, Viewport)>> {
        Some(self.worker.published().native_panes.clone())
    }

    fn set_live_camera_transform(
        &self,
        transform: Option<crate::film::camera::StageCameraTransform>,
        revision: u64,
        wait: bool,
        deadline: Option<Instant>,
    ) -> bool {
        let cmd = Command::SetLiveCamera {
            transform,
            revision,
            deadline,
        };
        if wait {
            if let Some(limit) = deadline {
                self.worker.submit_before(cmd, limit)
            } else {
                self.worker.submit(cmd, true);
                true
            }
        } else {
            self.worker.submit(cmd, false);
            true
        }
    }

    fn frame_layout(&self) -> FrameLayout {
        FrameLayout::PlayerViewsWithMinimaps
    }

    /// Leaves the picture for the worker, which frees it and reuses its
    /// storage when it next builds one.
    fn recycle_frames(&self, frames: Vec<RenderFrame>) -> Option<Vec<RenderFrame>> {
        let mut published = self.worker.published();
        if published.spent.len() >= SPENT_LIMIT {
            return Some(frames);
        }
        published.spent.push(frames);
        None
    }

    /// Controls are held state: every update gets the latest.
    fn publish_realtime_actions(&self, actions: &[Action], _observed_at: Instant) {
        self.worker
            .submit(Command::Controls(actions.to_vec()), false);
    }

    fn has_simulation_worker(&self) -> bool {
        true
    }

    fn simulation_worker_updates(&self) -> Option<u64> {
        Some(self.worker.updates())
    }

    fn simulation_worker_frame(&self) -> Option<u64> {
        Some(self.worker.published().generation)
    }

    fn set_realtime_paused(&self, paused: bool) {
        self.worker.set_paused(paused);
        if paused && !self.paused.get() {
            // Waiting lets the host show and describe the paused match.
            self.worker
                .submit(Command::Paused(self.released_controls()), true);
        }
        self.paused.set(paused);
    }

    fn shutdown_realtime(&mut self) {
        self.worker.stop();
    }

    fn set_viewport(&mut self, viewport: Viewport) {
        if viewport != self.viewport {
            self.viewport = viewport;
            // Waiting lets the next picture fit the new screen.
            self.worker.submit(Command::Viewport(viewport), true);
        }
    }

    fn is_game_over(&self) -> bool {
        self.worker.published().game_over
    }

    fn game_over_message(&self) -> Option<String> {
        self.worker.published().message.clone()
    }

    fn round_result(&self) -> Option<RoundResult> {
        self.worker.published().result.clone()
    }

    fn runtime_error(&self) -> Option<String> {
        self.worker.error()
    }

    fn configure_remote_seats(
        &mut self,
        local_views: Vec<usize>,
        seat_labels: [Option<String>; scenario_spacewars::MAX_SPACEWARS_SEATS],
    ) {
        self.worker.submit(
            Command::ConfigureRemoteSeats {
                local_views,
                seat_labels,
            },
            true,
        );
    }

    fn hand_seat_to_bot(&mut self, seat: usize) -> bool {
        if seat >= scenario_spacewars::MAX_SPACEWARS_SEATS {
            return false;
        }
        self.worker.submit(Command::HandSeatToBot(seat), true);
        let bots = self.worker.published().bots;
        self.bots.set(bots);
        bots[seat]
    }

    fn scene_state(&self) -> Option<spacewars_control::SceneState> {
        self.worker.published().scene_state.clone()
    }

    fn apply_worker_scene_ops_before(
        &mut self,
        ops: &[crate::client_scenarios::WorkerSceneOp],
        camera: Option<(Option<crate::film::camera::StageCameraTransform>, u64)>,
        deadline: Option<Instant>,
    ) -> Option<
        Result<
            crate::client_scenarios::WorkerSceneOpsResult,
            crate::client_scenarios::SceneBrainError,
        >,
    > {
        let cmd = Command::ApplySceneOps {
            ops: ops.to_vec(),
            camera,
            deadline,
        };
        if let Some(limit) = deadline {
            if !self.worker.submit_before(cmd, limit) {
                return Some(Err(crate::client_scenarios::SceneBrainError::Timeout(
                    "match worker did not apply scene cue before deadline".into(),
                )));
            }
        } else {
            self.worker.submit(cmd, true);
        }
        let mut published = self.worker.published();
        let bots = published.bots;
        let reply = published.scene_ops_reply.take().unwrap_or_else(|| {
            Err(
                crate::client_scenarios::SceneBrainError::ControlUnavailable(
                    "match worker did not answer scene cue request".into(),
                ),
            )
        });
        drop(published);
        self.bots.set(bots);
        Some(reply)
    }

    fn swap_scene_brain(
        &mut self,
        request: &spacewars_control::SceneBrainRequest,
    ) -> Result<spacewars_control::SceneBrainResult, crate::client_scenarios::SceneBrainError> {
        self.swap_scene_brain_before(request, None)
    }

    fn swap_scene_brain_before(
        &mut self,
        request: &spacewars_control::SceneBrainRequest,
        deadline: Option<Instant>,
    ) -> Result<spacewars_control::SceneBrainResult, crate::client_scenarios::SceneBrainError> {
        let cmd = Command::SwapSceneBrain {
            request: request.clone(),
            deadline,
        };
        if let Some(deadline) = deadline {
            if !self.worker.submit_before(cmd, deadline) {
                return Err(crate::client_scenarios::SceneBrainError::Timeout(
                    "match worker did not apply scene brain swap before deadline".into(),
                ));
            }
        } else {
            self.worker.submit(cmd, true);
        }
        let mut published = self.worker.published();
        let bots = published.bots;
        let reply = published.scene_brain_reply.take().unwrap_or_else(|| {
            Err(
                crate::client_scenarios::SceneBrainError::ControlUnavailable(
                    "match worker did not answer scene brain request".into(),
                ),
            )
        });
        drop(published);
        self.bots.set(bots);
        reply
    }

    fn direct_scene(
        &mut self,
        request: &spacewars_control::SceneDirectRequest,
    ) -> Result<spacewars_control::SceneDirectResult, crate::client_scenarios::SceneBrainError>
    {
        self.direct_scene_before(request, None)
    }

    fn direct_scene_before(
        &mut self,
        request: &spacewars_control::SceneDirectRequest,
        deadline: Option<Instant>,
    ) -> Result<spacewars_control::SceneDirectResult, crate::client_scenarios::SceneBrainError>
    {
        let cmd = Command::DirectScene {
            request: request.clone(),
            deadline,
        };
        if let Some(deadline) = deadline {
            if !self.worker.submit_before(cmd, deadline) {
                return Err(crate::client_scenarios::SceneBrainError::Timeout(
                    "match worker did not apply scene direct before deadline".into(),
                ));
            }
        } else {
            self.worker.submit(cmd, true);
        }
        let mut published = self.worker.published();
        published.scene_direct_reply.take().unwrap_or_else(|| {
            Err(
                crate::client_scenarios::SceneBrainError::ControlUnavailable(
                    "match worker did not answer scene direct request".into(),
                ),
            )
        })
    }

    fn clear_scene_leases(
        &mut self,
        request: &spacewars_control::SceneClearRequest,
    ) -> Result<spacewars_control::SceneClearResult, crate::client_scenarios::SceneBrainError> {
        self.clear_scene_leases_before(request, None)
    }

    fn clear_scene_leases_before(
        &mut self,
        request: &spacewars_control::SceneClearRequest,
        deadline: Option<Instant>,
    ) -> Result<spacewars_control::SceneClearResult, crate::client_scenarios::SceneBrainError> {
        let cmd = Command::ClearSceneLeases {
            request: request.clone(),
            deadline,
        };
        if let Some(deadline) = deadline {
            if !self.worker.submit_before(cmd, deadline) {
                return Err(crate::client_scenarios::SceneBrainError::Timeout(
                    "match worker did not apply scene clear before deadline".into(),
                ));
            }
        } else {
            self.worker.submit(cmd, true);
        }
        let mut published = self.worker.published();
        published.scene_clear_reply.take().unwrap_or_else(|| {
            Err(
                crate::client_scenarios::SceneBrainError::ControlUnavailable(
                    "match worker did not answer scene clear request".into(),
                ),
            )
        })
    }

    fn render_guest_views(
        &mut self,
        targets: &[GuestViewTarget],
    ) -> Option<Vec<(u64, Vec<RenderFrame>)>> {
        if self.guest_targets != targets {
            self.guest_targets = targets.to_vec();
            self.worker
                .submit(Command::GuestViews(self.guest_targets.clone()), false);
        }
        let frames = self
            .worker
            .published()
            .guest_frames
            .take()
            .unwrap_or_default();
        Some(frames)
    }

    /// The match's description from the last request, and the worker's own
    /// counts. The worker describes the match again between updates, without
    /// this waiting for it; it also does so as the round ends and as the host
    /// pauses.
    fn runtime_diagnostics(&self) -> String {
        let description = self.worker.published().description.clone();
        self.worker.submit(Command::Describe, false);
        let mut worker = format!(
            "match_simulation_worker=1\nmatch_worker_updates={}\nmatch_worker_dropped_backlogs={}",
            self.worker.updates(),
            self.worker.dropped_backlogs()
        );
        if let Some(phase) = self.worker.display_phase() {
            worker.push_str(&format!(
                "\nmatch_worker_display_locked={}\nmatch_worker_display_error_us={:.1}\nmatch_worker_stray_takes_percent={:.1}",
                u8::from(phase.locked),
                phase.error_us,
                phase.stray_percent
            ));
            if let Some(period) = phase.take_period_us {
                worker.push_str(&format!("\nmatch_worker_take_period_us={period:.3}"));
            }
        }
        if description.is_empty() {
            worker
        } else {
            format!("{description}\n{worker}")
        }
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

/// The match a worker owns, and what the screen last asked of it.
struct MatchSimulation {
    scenario: MaterialMissionClientScenario,
    /// The controls held now.
    controls: Vec<Action>,
    viewport: Viewport,
    /// The tick the latest picture shows.
    pictured: u64,
    /// The screen changed size, so the picture waiting for it is stale.
    resized: bool,
    /// Remote seat bindings or bot control changed without changing viewport,
    /// so the screen needs a new generation to take the rebuilt picture.
    reconfigured: bool,
    /// The screen asked for a picture, if it has taken the last one.
    picture_requested: bool,
    /// The host paused, so the screen should show the latest tick.
    paused: bool,
    describe: bool,
    /// The round had ended at the last publication.
    ended: bool,
    /// Point vectors from spent pictures, for the next.
    points: RenderPointPool,
    /// Active remote guests wanting tailored per-station views.
    guest_targets: Vec<GuestViewTarget>,
    /// Guest targets changed; render guest views even while paused.
    guest_views_dirty: bool,
    /// Pending reply for the most recent `Command::SwapSceneBrain`.
    scene_brain_reply: Option<
        Result<spacewars_control::SceneBrainResult, crate::client_scenarios::SceneBrainError>,
    >,
    scene_direct_reply: Option<
        Result<spacewars_control::SceneDirectResult, crate::client_scenarios::SceneBrainError>,
    >,
    scene_clear_reply: Option<
        Result<spacewars_control::SceneClearResult, crate::client_scenarios::SceneBrainError>,
    >,
    scene_ops_reply: Option<
        Result<
            crate::client_scenarios::WorkerSceneOpsResult,
            crate::client_scenarios::SceneBrainError,
        >,
    >,
    /// Active purely visual live stage camera transform applied inside
    /// `picture()` before terrain culling, starfields, and minimap footprints.
    camera_override: Option<crate::film::camera::StageCameraTransform>,
    camera_revision: u64,
}

impl MatchSimulation {
    fn new(scenario: MaterialMissionClientScenario, viewport: Viewport) -> Self {
        Self {
            ended: scenario.is_game_over(),
            pictured: scenario.sortie.state.tick(),
            scenario,
            controls: Vec::new(),
            viewport,
            resized: false,
            reconfigured: false,
            picture_requested: false,
            paused: false,
            describe: false,
            points: RenderPointPool::new(LIMIT_BYTES),
            guest_targets: Vec::new(),
            guest_views_dirty: false,
            scene_brain_reply: None,
            scene_direct_reply: None,
            scene_clear_reply: None,
            scene_ops_reply: None,
            camera_override: None,
            camera_revision: 0,
        }
    }

    fn build_guest_frames(&self) -> Vec<(u64, Vec<RenderFrame>)> {
        let mut out = Vec::with_capacity(self.guest_targets.len());
        for target in &self.guest_targets {
            let vp = Viewport::new(
                f32::from(target.viewport.0.max(160)),
                f32::from(target.viewport.1.max(120)),
            );
            out.push((
                target.guest_id,
                self.scenario
                    .frames_for_seats(vp, &target.seats, None, false),
            ));
        }
        out
    }

    /// Builds a picture after taking back the spent ones. The pool keeps the
    /// vectors of one picture: as many as a build used, which is what the next
    /// needs. Any other spent picture is freed here.
    fn picture(&mut self, published: &Mutex<Published>) -> Vec<RenderFrame> {
        let (spent, defer_retained) = {
            let mut published = lock(published);
            (
                std::mem::take(&mut published.spent),
                published.defer_retained,
            )
        };
        if let Some(frames) = spent.into_iter().next() {
            self.points.recycle(frames);
        }
        if let Some(transform) = &self.camera_override {
            let override_fn = |pane_idx: usize, base: engine_common::Camera2, pane: Viewport| {
                transform.apply(pane_idx, base, pane)
            };
            self.scenario.frames_pooled_with_camera(
                self.viewport,
                &mut self.points,
                defer_retained,
                Some(&override_fn),
            )
        } else {
            self.scenario
                .frames_pooled(self.viewport, &mut self.points, defer_retained)
        }
    }
}

impl Simulation for MatchSimulation {
    type Command = Command;
    type Published = Published;

    const NAME: &'static str = "Match";

    fn first_publication(&mut self) -> Published {
        let defer_retained = crate::gpu_scene::requested();
        Published {
            frames: Some(self.scenario.frames_pooled(
                self.viewport,
                &mut self.points,
                defer_retained,
            )),
            spent: Vec::new(),
            defer_retained,
            generation: 1,
            game_over: self.ended,
            message: self.scenario.game_over_message(),
            result: self.scenario.round_result(),
            description: self.scenario.runtime_diagnostics(),
            surface_keys: self.scenario.sortie.surface_keys(),
            bots: self.scenario.bots,
            spectate_single_view: self.scenario.spectate_single_view(),
            guest_frames: None,
            native_panes: self.scenario.native_player_panes_inner(self.viewport),
            camera_override_active: false,
            scene_state: self.scenario.scene_state(),
            scene_brain_reply: None,
            scene_direct_reply: None,
            scene_clear_reply: None,
            scene_ops_reply: None,
        }
    }

    fn update(&mut self, dt: Duration) {
        self.scenario.step(&self.controls, dt);
    }

    /// The bots sense the next update while the screen shows this one, so
    /// that a survey tick's sensing doesn't hold back its picture.
    fn prepare(&mut self) {
        self.scenario.sense_ahead();
    }

    fn apply(&mut self, command: Command) {
        match command {
            Command::Controls(controls) => self.controls = controls,
            Command::Viewport(viewport) => {
                self.viewport = viewport;
                self.resized = true;
            }
            Command::Picture => self.picture_requested = true,
            Command::Describe => self.describe = true,
            Command::Paused(released) => {
                // The host clears the controls as it pauses, so the first
                // update after it resumes finds them released, as stepping
                // would.
                self.controls = released;
                self.paused = true;
                self.describe = true;
            }
            Command::ConfigureRemoteSeats {
                local_views,
                seat_labels,
            } => {
                self.scenario
                    .configure_remote_seats_inner(local_views, seat_labels);
                self.reconfigured = true;
            }
            Command::HandSeatToBot(seat) => {
                if self.scenario.hand_seat_to_bot_inner(seat) {
                    super::strip_seat_actions(&mut self.controls, seat);
                    self.scenario.sortie.state.release_seat_controls(seat);
                    self.reconfigured = true;
                    self.describe = true;
                }
            }
            Command::SpectateStep(delta) => {
                self.scenario.cycle_spectate_seat(delta);
                self.reconfigured = true;
                self.describe = true;
            }
            Command::GuestViews(targets) => {
                self.guest_targets = targets;
                self.guest_views_dirty = !self.guest_targets.is_empty();
            }
            Command::SwapSceneBrain { request, deadline } => {
                if deadline.is_some_and(|d| Instant::now() >= d) {
                    self.scene_brain_reply =
                        Some(Err(crate::client_scenarios::SceneBrainError::Timeout(
                            "scene brain swap expired before worker applied it".into(),
                        )));
                    return;
                }
                let target_seat = self
                    .scenario
                    .sortie
                    .parse_surface_actor_id(&request.actor)
                    .ok()
                    .map(|(_, seat)| seat);
                let reply = self.scenario.swap_scene_brain(&request);
                if reply.is_ok() {
                    if let Some(seat) = target_seat {
                        super::strip_seat_actions(&mut self.controls, seat);
                    }
                    self.reconfigured = true;
                    self.describe = true;
                }
                self.scene_brain_reply = Some(reply);
            }
            Command::DirectScene { request, deadline } => {
                if deadline.is_some_and(|d| Instant::now() >= d) {
                    self.scene_direct_reply =
                        Some(Err(crate::client_scenarios::SceneBrainError::Timeout(
                            "scene direct expired before worker applied it".into(),
                        )));
                    return;
                }
                // B1: Preserve held human controls in `self.controls` across
                // lease mutations; `mission.rs` strips only precomputed bot actions.
                let reply = self.scenario.direct_scene(&request);
                if reply.is_ok() {
                    self.reconfigured = true;
                }
                self.scene_direct_reply = Some(reply);
            }
            Command::ClearSceneLeases { request, deadline } => {
                if deadline.is_some_and(|d| Instant::now() >= d) {
                    self.scene_clear_reply =
                        Some(Err(crate::client_scenarios::SceneBrainError::Timeout(
                            "scene clear expired before worker applied it".into(),
                        )));
                    return;
                }
                let reply = self.scenario.clear_scene_leases(&request);
                if reply.is_ok() {
                    self.reconfigured = true;
                }
                self.scene_clear_reply = Some(reply);
            }
            Command::SetLiveCamera {
                transform,
                revision,
                deadline,
            } => {
                if deadline.is_some_and(|d| Instant::now() >= d) {
                    return;
                }
                if revision >= self.camera_revision {
                    let changed = revision != self.camera_revision
                        || self.camera_override.is_some() != transform.is_some();
                    self.camera_override = transform;
                    self.camera_revision = revision;
                    if changed {
                        self.reconfigured = true;
                    }
                }
            }
            Command::ApplySceneOps {
                ops,
                camera,
                deadline,
            } => {
                if deadline.is_some_and(|d| Instant::now() >= d) {
                    self.scene_ops_reply =
                        Some(Err(crate::client_scenarios::SceneBrainError::Timeout(
                            "scene cue expired before worker applied it".into(),
                        )));
                    return;
                }
                for op in &ops {
                    if let Err(err) = self.scenario.preflight_worker_scene_op(op) {
                        let beat_index = match op {
                            crate::client_scenarios::WorkerSceneOp::Brain {
                                beat_index, ..
                            }
                            | crate::client_scenarios::WorkerSceneOp::Direct {
                                beat_index, ..
                            }
                            | crate::client_scenarios::WorkerSceneOp::Clear {
                                beat_index, ..
                            } => *beat_index,
                        };
                        self.scene_ops_reply = Some(Err(prefix_worker_beat_error(beat_index, err)));
                        return;
                    }
                }
                let saved_leases = self.scenario.snapshot_leases();
                let saved_controls = self.controls.clone();
                let mut leases = std::collections::BTreeMap::new();
                for op in ops {
                    match op {
                        crate::client_scenarios::WorkerSceneOp::Brain {
                            beat_index,
                            request,
                        } => {
                            let target_seat = self
                                .scenario
                                .sortie
                                .parse_surface_actor_id(&request.actor)
                                .ok()
                                .map(|(_, seat)| seat);
                            match self.scenario.swap_scene_brain(&request) {
                                Ok(_) => {
                                    if let Some(seat) = target_seat {
                                        super::strip_seat_actions(&mut self.controls, seat);
                                    }
                                }
                                Err(err) => {
                                    if let Some(saved) = saved_leases {
                                        self.scenario.restore_leases(saved);
                                    }
                                    self.controls = saved_controls;
                                    self.scene_ops_reply =
                                        Some(Err(prefix_worker_beat_error(beat_index, err)));
                                    return;
                                }
                            }
                        }
                        crate::client_scenarios::WorkerSceneOp::Direct {
                            beat_index,
                            request,
                            save_lease_as,
                        } => match self.scenario.direct_scene(&request) {
                            Ok(res) => {
                                if let Some(alias) = save_lease_as {
                                    leases.insert(
                                        alias,
                                        spacewars_control::StageLeaseBinding {
                                            actor: res.actor,
                                            lease_id: res.lease.lease_id,
                                        },
                                    );
                                }
                            }
                            Err(err) => {
                                if let Some(saved) = saved_leases {
                                    self.scenario.restore_leases(saved);
                                }
                                self.controls = saved_controls;
                                self.scene_ops_reply =
                                    Some(Err(prefix_worker_beat_error(beat_index, err)));
                                return;
                            }
                        },
                        crate::client_scenarios::WorkerSceneOp::Clear {
                            beat_index,
                            request,
                        } => {
                            if let Err(err) = self.scenario.clear_scene_leases(&request) {
                                if let Some(saved) = saved_leases {
                                    self.scenario.restore_leases(saved);
                                }
                                self.controls = saved_controls;
                                self.scene_ops_reply =
                                    Some(Err(prefix_worker_beat_error(beat_index, err)));
                                return;
                            }
                        }
                    }
                }
                if let Some((transform, revision)) = camera
                    && revision >= self.camera_revision
                {
                    self.camera_override = transform;
                    self.camera_revision = revision;
                }
                self.reconfigured = true;
                self.describe = true;
                self.scene_ops_reply = Some(Ok(crate::client_scenarios::WorkerSceneOpsResult {
                    leases,
                    state: self.scenario.scene_state().expect("mission scene state"),
                }));
            }
            #[cfg(test)]
            Command::Panic => panic!("requested by test"),
        }
    }

    fn publish(&mut self, published: &Mutex<Published>, after: Boundary) {
        let taken = lock(published).frames.is_none();
        let tick = self.scenario.sortie.state.tick();
        let ended = self.scenario.is_game_over() && !self.ended;
        self.ended |= ended;
        // A picture of a tick the screen has not seen, or of reconfigured
        // seats/controllers, which the host notices by its generation.
        let reconfigured = std::mem::take(&mut self.reconfigured);
        let new_tick = match after {
            Boundary::Update => taken || ended,
            Boundary::Commands => self.paused && self.pictured != tick,
        };
        let new_picture = new_tick || reconfigured;
        self.paused = false;
        // A picture of the same tick, which the screen takes as it asks.
        let resized = std::mem::take(&mut self.resized);
        let requested = std::mem::take(&mut self.picture_requested);
        let guest_dirty = std::mem::take(&mut self.guest_views_dirty);
        let again = resized || (requested && taken);
        let frames = (new_picture || again).then(|| self.picture(published));
        let guest_frames = (!self.guest_targets.is_empty()
            && (new_picture || again || guest_dirty))
            .then(|| self.build_guest_frames());
        // A round ends once, so its result is read once.
        let result = ended.then(|| {
            (
                self.scenario.game_over_message(),
                self.scenario.round_result(),
            )
        });
        let description = (std::mem::take(&mut self.describe) || ended)
            .then(|| self.scenario.runtime_diagnostics());
        let surface_keys = self.scenario.sortie.surface_keys();
        let native_panes = self.scenario.native_player_panes_inner(self.viewport);
        let scene_state = self.scenario.scene_state();

        let mut published = lock(published);
        if let Some(frames) = frames {
            published.frames = Some(frames);
            self.pictured = tick;
            if new_picture {
                published.generation += 1;
            }
        }
        if let Some(guest_frames) = guest_frames {
            published.guest_frames = Some(guest_frames);
        }
        published.bots = self.scenario.bots;
        published.spectate_single_view = self.scenario.spectate_single_view();
        if let Some((message, result)) = result {
            published.game_over = true;
            published.message = message;
            published.result = result;
        }
        if let Some(description) = description {
            published.description = description;
        }
        published.surface_keys = surface_keys;
        published.native_panes = native_panes;
        published.camera_override_active = self.camera_override.is_some();
        published.scene_state = scene_state;
        if let Some(reply) = self.scene_brain_reply.take() {
            published.scene_brain_reply = Some(reply);
        }
        if let Some(reply) = self.scene_direct_reply.take() {
            published.scene_direct_reply = Some(reply);
        }
        if let Some(reply) = self.scene_clear_reply.take() {
            published.scene_clear_reply = Some(reply);
        }
        if let Some(reply) = self.scene_ops_reply.take() {
            published.scene_ops_reply = Some(reply);
        }
    }

    /// Like the host, the worker stops updating once the round ends.
    fn finished(&self) -> bool {
        self.ended
    }
}

/// UI requests, applied in order between updates.
enum Command {
    Controls(Vec<Action>),
    Viewport(Viewport),
    Picture,
    Describe,
    /// The host paused; this holds every human seat's controls released.
    Paused(Vec<Action>),
    ConfigureRemoteSeats {
        local_views: Vec<usize>,
        seat_labels: [Option<String>; scenario_spacewars::MAX_SPACEWARS_SEATS],
    },
    HandSeatToBot(usize),
    SpectateStep(i8),
    GuestViews(Vec<GuestViewTarget>),
    SwapSceneBrain {
        request: spacewars_control::SceneBrainRequest,
        deadline: Option<Instant>,
    },
    DirectScene {
        request: spacewars_control::SceneDirectRequest,
        deadline: Option<Instant>,
    },
    ClearSceneLeases {
        request: spacewars_control::SceneClearRequest,
        deadline: Option<Instant>,
    },
    SetLiveCamera {
        transform: Option<crate::film::camera::StageCameraTransform>,
        revision: u64,
        deadline: Option<Instant>,
    },
    ApplySceneOps {
        ops: Vec<crate::client_scenarios::WorkerSceneOp>,
        camera: Option<(Option<crate::film::camera::StageCameraTransform>, u64)>,
        deadline: Option<Instant>,
    },
    #[cfg(test)]
    Panic,
}

fn prefix_worker_beat_error(
    beat_index: usize,
    err: crate::client_scenarios::SceneBrainError,
) -> crate::client_scenarios::SceneBrainError {
    use crate::client_scenarios::SceneBrainError;
    let prefix = |msg: String| format!("cue beat #{beat_index}: {msg}");
    match err {
        SceneBrainError::InvalidRequest(m) => SceneBrainError::InvalidRequest(prefix(m)),
        SceneBrainError::ActionUnavailable(m) => SceneBrainError::ActionUnavailable(prefix(m)),
        SceneBrainError::ControlUnavailable(m) => SceneBrainError::ControlUnavailable(prefix(m)),
        SceneBrainError::Timeout(m) => SceneBrainError::Timeout(prefix(m)),
    }
}

struct Published {
    /// The latest picture, until the screen takes it.
    frames: Option<Vec<RenderFrame>>,
    /// Tailored pictures for attached remote guests.
    guest_frames: Option<Vec<(u64, Vec<RenderFrame>)>>,
    /// Side-channel native player pane `(Camera2, Viewport)` geometry published
    /// without requiring callers to consume `frames`.
    native_panes: Vec<(engine_common::Camera2, Viewport)>,
    /// True while the worker is applying a purely visual live stage camera
    /// transform inside `picture()` prior to culling.
    camera_override_active: bool,
    /// Pictures the screen has drawn, until the worker takes them back.
    spent: Vec<Vec<RenderFrame>>,
    /// Whether the UI wants cached terrain chunks emitted as unmaterialized
    /// `retained_groups` on subsequent pictures.
    defer_retained: bool,
    /// Counts the pictures of ticks the screen has not seen, so the host
    /// presents each once.
    generation: u64,
    game_over: bool,
    message: Option<String>,
    result: Option<RoundResult>,
    /// The match's own lines of the runtime diagnostics.
    description: String,
    /// Which keyboard controls belong to each seat in its current body.
    surface_keys: [SurfaceKeys; scenario_spacewars::MAX_SPACEWARS_SEATS],
    /// Current bot flags (updated if a lost remote seat hands over to a bot).
    bots: [bool; scenario_spacewars::MAX_SPACEWARS_SEATS],
    /// Whether the local station is in all-bot single-view spectator mode.
    spectate_single_view: bool,
    /// Compact canonical-meter scene snapshot kept in sync by the worker.
    scene_state: Option<spacewars_control::SceneState>,
    /// Reply from the most recent synchronous `SwapSceneBrain` command.
    scene_brain_reply: Option<
        Result<spacewars_control::SceneBrainResult, crate::client_scenarios::SceneBrainError>,
    >,
    scene_direct_reply: Option<
        Result<spacewars_control::SceneDirectResult, crate::client_scenarios::SceneBrainError>,
    >,
    scene_clear_reply: Option<
        Result<spacewars_control::SceneClearResult, crate::client_scenarios::SceneBrainError>,
    >,
    scene_ops_reply: Option<
        Result<
            crate::client_scenarios::WorkerSceneOpsResult,
            crate::client_scenarios::SceneBrainError,
        >,
    >,
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_common::{Scenario, Settings, SpacewarsController};
    use scenario_spacewars::PlayerId;
    use scenario_spacewars::surface_sortie::{SurfaceSortieAction, SurfaceSortieScenario};

    use super::super::{MATCH_REGISTRATION, with_seats};

    const DT: Duration = Duration::from_nanos(16_666_667);
    const VIEWPORT: Viewport = Viewport::new(1280.0, 720.0);

    fn new_match(settings: &Settings) -> MaterialMissionClientScenario {
        with_seats(
            SurfaceSortieScenario::init_material_match(7),
            7,
            settings,
            super::super::bot_seats(settings),
            true,
            &MATCH_REGISTRATION,
        )
    }

    fn bot_settings() -> Settings {
        let mut settings = Settings::default();
        settings.spacewars.player_1_controller = SpacewarsController::RuleBot;
        settings.spacewars.player_2_controller = SpacewarsController::ValueBot;
        settings
    }

    fn manual_worker(scenario: MaterialMissionClientScenario) -> MatchWorker {
        let worker = MatchWorker::spawn(MatchSimulation::new(scenario, VIEWPORT), DT).unwrap();
        worker.use_manual_pacing();
        worker.set_paused(false);
        worker
    }

    /// The state an observer can tell apart, and the picture of it.
    fn snapshot(scenario: &MaterialMissionClientScenario) -> (String, String, String) {
        (
            format!(
                "{:?}",
                SurfaceSortieScenario::observe(&scenario.sortie.state).payload
            ),
            format!(
                "{:?}",
                scenario
                    .pilots
                    .iter()
                    .map(|p| p.telemetry())
                    .collect::<Vec<_>>()
            ),
            format!("{:?}", scenario.frames(VIEWPORT)),
        )
    }

    fn held(horizontal: f32, primary_held: bool) -> Vec<Action> {
        [PlayerId::PLAYER_1, PlayerId::PLAYER_2]
            .map(|player| {
                SurfaceSortieAction {
                    horizontal,
                    primary_held,
                    interact_held: false,
                    brake_held: false,
                    claim_held: false,
                }
                .encode(player)
            })
            .into()
    }

    #[test]
    fn the_host_and_worker_share_one_update_length() {
        let scenario = new_match(&Settings::default());
        assert_eq!(fixed_step_duration(scenario.tick_model()), Some(DT));
    }

    #[test]
    fn worker_updates_match_direct_stepping_with_bots() {
        let mut direct = new_match(&bot_settings());
        for _ in 0..240 {
            direct.step(&[], DT);
        }
        // The worker's bots have already sensed the update after its last.
        direct.sense_ahead();
        let mut worker = manual_worker(new_match(&bot_settings()));
        worker.advance(240);
        assert_eq!(worker.updates(), 240);
        // The worker's own picture of the state is the one the UI thread
        // would have built.
        worker.published().frames.take();
        worker.submit(Command::Picture, true);
        let built = worker.published().frames.take().unwrap();
        assert_eq!(
            format!("{built:?}"),
            format!("{:?}", direct.frames(VIEWPORT))
        );
        let simulation = worker.stop().unwrap();
        assert_eq!(simulation.scenario.sortie.state.tick(), 240);
        assert_eq!(snapshot(&simulation.scenario), snapshot(&direct));
    }

    #[test]
    fn sensing_ahead_keeps_the_picture_and_the_next_update() {
        // The cabinet's bots, which survey ground on foot from tick 2,220 of
        // this seed and a landing objective from tick 3,030.
        let mut settings = Settings::default();
        settings.spacewars.player_1_controller = SpacewarsController::ValueBot;
        settings.spacewars.player_2_controller = SpacewarsController::RecoveryBot;
        let mut inline = new_match(&settings);
        let mut ahead = new_match(&settings);
        let (mut ground, mut objective) = (0, 0);
        for tick in 0..3_300 {
            ahead.sense_ahead();
            // A picture built between updates, such as after a resize, on
            // ticks that meet every phase of the bots' 30-tick survey rhythm.
            if tick % 11 == 0 {
                assert_eq!(
                    format!("{:?}", ahead.frames(VIEWPORT)),
                    format!("{:?}", inline.frames(VIEWPORT)),
                    "tick {tick}"
                );
            }
            inline.step(&[], DT);
            ahead.step(&[], DT);
            for seat in ahead
                .profile
                .latest_sample()
                .unwrap()
                .seats
                .iter()
                .flatten()
            {
                ground += usize::from(seat.ground_nodes() > 0);
                objective += usize::from(seat.objective());
            }
            if tick % 300 == 0 {
                assert_eq!(snapshot(&ahead), snapshot(&inline), "tick {tick}");
            }
        }
        assert_eq!(snapshot(&ahead), snapshot(&inline));
        assert!(ground > 0 && objective > 0, "{ground} {objective}");
    }

    #[test]
    fn held_controls_reach_every_update_as_the_host_gives_them() {
        let script = [
            (held(0.0, true), 60),
            (held(0.0, false), 30),
            (held(-1.0, true), 45),
        ];
        let mut direct = new_match(&Settings::default());
        for (controls, updates) in &script {
            for _ in 0..*updates {
                direct.step(controls, DT);
            }
        }
        let mut worker = manual_worker(new_match(&Settings::default()));
        for (controls, updates) in script {
            worker.submit(Command::Controls(controls), false);
            worker.advance(updates);
        }
        let simulation = worker.stop().unwrap();
        assert_eq!(snapshot(&simulation.scenario), snapshot(&direct));
        let mut idle = new_match(&Settings::default());
        for _ in 0..135 {
            idle.step(&[], DT);
        }
        assert_ne!(
            snapshot(&idle).0,
            snapshot(&direct).0,
            "the controls moved nothing"
        );
    }

    #[test]
    fn pictures_follow_the_screen_and_count_only_new_updates() {
        let worker = manual_worker(new_match(&Settings::default()));
        let take = || worker.published().frames.take();
        let generation = || worker.published().generation;
        assert_eq!(generation(), 1);
        // The first picture is not yet taken, so updates build no other.
        worker.advance(2);
        assert_eq!(generation(), 1);
        assert!(take().is_some());
        worker.advance(1);
        assert_eq!(generation(), 2);
        worker.advance(3);
        assert_eq!(generation(), 2);
        // A resize replaces the waiting picture without counting an update.
        worker.submit(Command::Viewport(Viewport::new(640.0, 480.0)), true);
        assert_eq!(generation(), 2);
        let resized = take().unwrap();
        assert_ne!(format!("{resized:?}"), "[]");
        // A request after the screen took the picture builds another.
        assert!(take().is_none());
        worker.submit(Command::Picture, true);
        assert!(take().is_some());
        worker.submit(Command::Picture, true);
        worker.submit(Command::Picture, true);
        assert_eq!(generation(), 2);
        assert_eq!(worker.updates(), 6);
    }

    #[test]
    fn a_resize_and_a_request_together_build_one_picture() {
        let mut simulation = MatchSimulation::new(new_match(&Settings::default()), VIEWPORT);
        let published = Mutex::new(simulation.first_publication());
        lock(&published).frames = None;
        simulation.apply(Command::Viewport(Viewport::new(640.0, 480.0)));
        simulation.apply(Command::Picture);
        simulation.publish(&published, Boundary::Commands);
        assert!(lock(&published).frames.take().is_some());
        // No request is left over for a later batch.
        simulation.apply(Command::Describe);
        simulation.publish(&published, Boundary::Commands);
        assert!(lock(&published).frames.is_none());
        assert_eq!(lock(&published).generation, 1);
    }

    #[test]
    fn the_round_ends_once_and_stops_the_worker() {
        let mut settings = Settings::default();
        settings.spacewars_match.time_limit_seconds = 3;
        let mut direct = new_match(&settings);
        let mut updates = 0;
        while !direct.is_game_over() {
            direct.step(&[], DT);
            updates += 1;
        }
        let mut worker = manual_worker(new_match(&settings));
        worker.advance(updates + 60);
        assert_eq!(worker.updates(), updates);
        {
            let mut published = worker.published();
            assert!(published.game_over);
            assert_eq!(published.message, direct.game_over_message());
            assert_eq!(published.result, direct.round_result());
            assert!(
                published
                    .description
                    .contains("match_finish_reason=Some(TimeLimit)"),
                "{}",
                published.description
            );
            // The first picture was never taken, and the last update still
            // replaced it with the state the round ended at.
            assert_eq!(published.generation, 2);
            let last = published.frames.take().unwrap();
            assert_eq!(
                format!("{last:?}"),
                format!("{:?}", direct.frames(VIEWPORT))
            );
        }
        // Controls and pictures still reach a finished match; time does not.
        worker.submit(Command::Controls(held(1.0, true)), true);
        worker.submit(Command::Viewport(Viewport::new(640.0, 480.0)), true);
        worker.advance(10);
        let simulation = worker.stop().unwrap();
        assert_eq!(snapshot(&simulation.scenario).0, snapshot(&direct).0);
    }

    fn manual_adapter(settings: &Settings) -> MatchWorkerClientScenario {
        let scenario = MatchWorkerClientScenario::spawn(new_match(settings), VIEWPORT).unwrap();
        scenario.worker().use_manual_pacing();
        scenario.set_realtime_paused(false);
        scenario
    }

    fn line<'a>(text: &'a str, key: &str) -> Option<&'a str> {
        text.lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix('='))
    }

    #[test]
    fn pausing_shows_and_describes_the_match_as_it_stands() {
        let scenario = manual_adapter(&Settings::default());
        let started = scenario.runtime_diagnostics();
        assert_eq!(line(&started, "match_tick"), Some("0"));
        assert_eq!(line(&started, "match_simulation_worker"), Some("1"));
        // The screen has not taken the first picture, so these updates build
        // none.
        scenario.worker().advance(30);
        assert_eq!(scenario.simulation_worker_frame(), Some(1));
        scenario.set_realtime_paused(true);
        let paused = scenario.runtime_diagnostics();
        assert_eq!(line(&paused, "match_tick"), Some("30"));
        assert_eq!(line(&paused, "match_worker_updates"), Some("30"));
        assert!(
            paused.contains("\nmission_recovery_profile_p1="),
            "{paused}"
        );
        assert_eq!(scenario.simulation_worker_frame(), Some(2));
        let mut direct = new_match(&Settings::default());
        for _ in 0..30 {
            direct.step(&[], DT);
        }
        let shown = scenario.render_frames(VIEWPORT);
        assert_eq!(
            format!("{shown:?}"),
            format!("{:?}", direct.frames(VIEWPORT))
        );
        // Pausing again shows nothing new.
        scenario.set_realtime_paused(false);
        scenario.set_realtime_paused(true);
        assert_eq!(scenario.simulation_worker_frame(), Some(2));
    }

    #[test]
    fn pausing_releases_the_held_controls_as_the_host_clears_them() {
        let settings = Settings::default();
        let mut scenario = manual_adapter(&settings);
        scenario.publish_realtime_actions(&held(0.0, true), Instant::now());
        scenario.worker().advance(20);
        scenario.set_realtime_paused(true);
        scenario.set_realtime_paused(false);
        scenario.worker().advance(20);
        let simulation = scenario.worker.stop().unwrap();

        let released = scenario.map_input(&mut ClientInput::default(), false);
        let run = |second_half: &[Action]| {
            let mut direct = new_match(&settings);
            let first_half = held(0.0, true);
            for tick in 0..40 {
                direct.step(if tick < 20 { &first_half } else { second_half }, DT);
            }
            snapshot(&direct)
        };
        assert_eq!(snapshot(&simulation.scenario), run(&released));
        assert_ne!(snapshot(&simulation.scenario).0, run(&held(0.0, true)).0);
    }

    #[test]
    fn the_live_match_maps_the_keyboard_and_pad_as_each_pilot_boards() {
        use crate::input::{GameKey, GamepadSeatInput as Pad, SharedGamepadInput};
        use SurfaceKeys::{InTank, OnFoot, Standard};
        use scenario_spacewars::surface_sortie::PilotLocation;

        let mut scenario = manual_adapter(&Settings::default());
        let pads = SharedGamepadInput::default();
        let mut input = ClientInput::new(pads.clone());
        let mut hold = |ticks, keys: &[GameKey], pad: Pad| {
            pads.borrow_mut().set_seat(
                1,
                Pad {
                    connected: true,
                    ..pad
                },
            );
            for &key in keys {
                input.press(key);
            }
            let actions = scenario.map_input(&mut input, false);
            scenario.publish_realtime_actions(&actions, Instant::now());
            scenario.worker().advance(ticks);
            for &key in keys {
                input.release(key);
            }
        };
        let board = || Pad {
            east: true,
            ..Pad::default()
        };
        // The ordinary seed 7 landings, with loose dirt off. Let the
        // worker run through claim, construction and purchase while the
        // screen still holds its first picture.
        hold(31, &[], Pad::default());
        assert_eq!(
            &scenario.worker().published().surface_keys[..2],
            &[Standard; 2]
        );
        hold(1, &[GameKey::P1Reverse], board());
        hold(1, &[], Pad::default());
        hold(
            240,
            &[GameKey::SurfaceClaim],
            Pad {
                dpad_up: true,
                ..Pad::default()
            },
        );
        hold(6327, &[], Pad::default());
        assert_eq!(
            &scenario.worker().published().surface_keys[..2],
            &[OnFoot; 2]
        );
        hold(8, &[GameKey::P1TurnRight], board());
        assert_eq!(
            &scenario.worker().published().surface_keys[..2],
            &[OnFoot, InTank]
        );
        hold(40, &[], Pad::default());
        hold(1, &[GameKey::P1Reverse], Pad::default());
        assert_eq!(
            &scenario.worker().published().surface_keys[..2],
            &[InTank; 2]
        );
        hold(20, &[], Pad::default());
        let pan = || Pad {
            right_stick_x: -1.,
            ..Pad::default()
        };
        hold(12, &[GameKey::P1TurnRight], pan());
        scenario.set_realtime_paused(true);
        assert_eq!(
            line(&scenario.runtime_diagnostics(), "match_tick"),
            Some("6681")
        );
        scenario.set_realtime_paused(false);
        hold(10, &[GameKey::P1TurnRight], pan());
        let simulation = scenario.worker.stop().unwrap();
        let s = &simulation.scenario.sortie.state;
        let [driving, aiming] = [0, 1].map(|seat| {
            let PilotLocation::InTank(id) = s.location(seat) else {
                panic!("seat {seat}")
            };
            s.tank_snapshot(id).unwrap().command
        });
        assert_eq!(driving.drive, 1.);
        assert_eq!(aiming.drive, 0.);
        assert!((driving.elevation.to_degrees() - 45.).abs() < 0.01);
        assert!((aiming.elevation.to_degrees() - 60.).abs() < 0.5);
    }

    #[test]
    fn the_adapter_reads_controls_for_human_seats_and_shows_each_picture() {
        let mut settings = Settings::default();
        settings.spacewars.player_2_controller = SpacewarsController::ValueBot;
        let mut scenario = manual_adapter(&settings);
        let actions = scenario.map_input(&mut ClientInput::default(), false);
        assert!(!actions.is_empty());
        assert!(actions.iter().all(|action| {
            SurfaceSortieAction::decode(action).is_none_or(|(owner, _)| owner == PlayerId::PLAYER_1)
        }));
        let first = scenario.simulation_worker_frame().unwrap();
        assert!(!scenario.render_frames(VIEWPORT).is_empty());
        // A second request between updates waits for a fresh build.
        assert!(!scenario.render_frames(VIEWPORT).is_empty());
        scenario.worker().advance(1);
        assert_eq!(scenario.simulation_worker_frame(), Some(first + 1));
        scenario.set_viewport(Viewport::new(640.0, 480.0));
        assert_eq!(scenario.simulation_worker_frame(), Some(first + 1));
        assert!(!scenario.render_frames(VIEWPORT).is_empty());
        assert!(!scenario.is_game_over());
        assert_eq!(scenario.game_over_message(), None);
        scenario.shutdown_realtime();
    }

    #[test]
    fn spent_pictures_return_to_the_worker_which_reuses_their_storage() {
        let mut scenario = manual_adapter(&Settings::default());
        let first = scenario.render_frames(VIEWPORT);
        assert!(scenario.recycle_frames(first).is_none());
        scenario.worker().advance(1);
        let second = scenario.render_frames(VIEWPORT);
        let mut direct = new_match(&Settings::default());
        direct.step(&[], DT);
        assert_eq!(
            format!("{second:?}"),
            format!("{:?}", direct.frames(VIEWPORT))
        );
        // While the worker builds nothing, it holds two spent pictures, and
        // the screen keeps any more.
        assert!(scenario.recycle_frames(second.clone()).is_none());
        assert!(scenario.recycle_frames(second.clone()).is_none());
        assert!(scenario.recycle_frames(second).is_some());
        let simulation = scenario.worker.stop().unwrap();
        assert!(simulation.points.reuses > 0);
    }

    #[test]
    fn a_failure_stops_the_worker_and_is_reported() {
        let scenario = manual_adapter(&Settings::default());
        scenario.worker().submit(Command::Panic, true);
        assert_eq!(
            scenario.runtime_error().as_deref(),
            Some("Match simulation stopped: requested by test")
        );
        // A stopped worker still answers the host without waiting: first
        // with the picture it built, then with none.
        assert!(!scenario.render_frames(VIEWPORT).is_empty());
        assert!(scenario.render_frames(VIEWPORT).is_empty());
        scenario.set_realtime_paused(true);
        assert!(scenario.runtime_diagnostics().contains("match_tick=0\n"));
    }

    #[test]
    fn paused_bot_takeover_advances_generation_so_host_and_guests_resume_rendering() {
        let mut settings = Settings::default();
        settings
            .spacewars
            .apply_match_mode(engine_common::SpacewarsMatchMode::TwoVsTwo);
        settings.spacewars.player_1_controller = SpacewarsController::Human;
        settings.spacewars.player_2_controller = SpacewarsController::Human;
        settings.spacewars.player_3_controller = SpacewarsController::Human;
        settings.spacewars.player_4_controller = SpacewarsController::ValueBot;
        let roster = super::super::roster_from_settings(&settings.spacewars);
        let state = SurfaceSortieScenario::init_material_match_roster(7, roster);
        let base = with_seats(
            state,
            7,
            &settings,
            super::super::bot_seats(&settings),
            true,
            &MATCH_REGISTRATION,
        );
        let mut scenario = MatchWorkerClientScenario::spawn(base, VIEWPORT).unwrap();
        scenario.worker().use_manual_pacing();
        scenario.set_realtime_paused(false);

        scenario.configure_remote_seats(
            vec![0],
            [
                None,
                Some("Guest1 · P1".into()),
                Some("Guest2 · P1".into()),
                None,
            ],
        );
        let guest1 = GuestViewTarget {
            guest_id: 1,
            station: "Guest1".into(),
            seats: vec![1],
            viewport: (1024, 768),
        };
        let spectator = GuestViewTarget {
            guest_id: 3,
            station: "Guest2".into(),
            seats: Vec::new(),
            viewport: (1024, 768),
        };

        // Simulate host.rs's exact (generation, viewport) frame gating.
        let mut presented_gen = None;
        let present_if_new = |scenario: &mut MatchWorkerClientScenario,
                              presented_gen: &mut Option<u64>,
                              targets: &[GuestViewTarget]| {
            let generation = scenario.simulation_worker_frame();
            if generation != *presented_gen {
                assert!(!scenario.render_frames(VIEWPORT).is_empty());
                *presented_gen = generation;
                scenario.render_guest_views(targets).unwrap_or_default()
            } else {
                Vec::new()
            }
        };

        present_if_new(&mut scenario, &mut presented_gen, &[guest1.clone()]);
        scenario.worker().advance(10);
        present_if_new(&mut scenario, &mut presented_gen, &[guest1.clone()]);

        // Guest 2 drops: host pauses, takes the paused picture, hands seat 2 to
        // a bot while still paused, then unpauses and Guest 2 rejoins as spectator.
        scenario.set_realtime_paused(true);
        present_if_new(&mut scenario, &mut presented_gen, &[guest1.clone()]);
        let paused_gen = presented_gen.unwrap();

        assert!(scenario.hand_seat_to_bot(2));
        let takeover_gen = scenario.simulation_worker_frame().unwrap();
        assert!(
            takeover_gen > paused_gen,
            "bot takeover must advance frame generation so host takes the rebuilt picture"
        );
        present_if_new(&mut scenario, &mut presented_gen, &[guest1.clone()]);

        scenario.set_realtime_paused(false);
        let targets = [guest1, spectator];
        let mut spectator_frames = 0usize;
        for _ in 0..10 {
            scenario.worker().advance(1);
            let before = presented_gen;
            let views = present_if_new(&mut scenario, &mut presented_gen, &targets);
            assert!(
                presented_gen > before,
                "host frame generation stalled after bot takeover"
            );
            if views
                .iter()
                .any(|(id, frames)| *id == 3 && frames.len() == 5)
            {
                spectator_frames += 1;
            }
        }
        assert!(
            spectator_frames >= 8,
            "expected continuous spectator frames after rejoin, got {spectator_frames}"
        );
        scenario.shutdown_realtime();
    }

    #[test]
    fn scene_state_and_brain_swap_cross_match_worker_boundary() {
        use engine_agent::creature_brains::{self, CreatureBrainEntry, CreatureBrainOrigin};
        use engine_common::CreatureTask;
        use engine_common::brain_controls::BrainBinding;
        use spacewars_control::{SceneActorController, SceneBrainRequest};

        let dir = tempfile::tempdir().unwrap();
        let entry = CreatureBrainEntry::new(
            "ship-worker-test",
            CreatureBrainOrigin {
                name: "Ship Worker Test".into(),
                task: CreatureTask::SpacewarsShip,
                source_run_id: None,
                generation: Some(4),
                recipe: None,
                notes: None,
            },
            spacewars_ai::c3::C3Genome::random_for_binding(29, 0, BrainBinding::ship()),
        )
        .unwrap();
        let ship_path = creature_brains::save_compressed(dir.path(), &entry, false).unwrap();

        let settings = bot_settings();
        let mut scenario =
            MatchWorkerClientScenario::spawn(new_match(&settings), VIEWPORT).unwrap();
        scenario.worker().use_manual_pacing();
        scenario.set_realtime_paused(false);
        scenario.worker().advance(2);

        let state = scenario.scene_state().expect("worker scene state");
        assert_eq!(state.scenario, "spacewars");
        let sw = state.spacewars.as_ref().expect("spacewars summary");
        assert!(!sw.planets.is_empty());
        assert_eq!(sw.scores.len(), 2);
        let ship1 = state
            .actors
            .iter()
            .find(|a| a.id == "spacewars.ship:1")
            .expect("spacewars.ship:1");
        assert_eq!(ship1.controller, SceneActorController::Scripted);

        // Hot-swap ship 1 to the temporary C3 ship brain over the worker channel.
        let swapped = scenario
            .swap_scene_brain(&SceneBrainRequest::new(
                "spacewars.ship:1",
                ship_path.to_str().unwrap(),
            ))
            .unwrap();
        assert_eq!(swapped.controller, SceneActorController::C3);
        assert_eq!(swapped.brain.as_deref(), Some("ship-worker-test"));
        scenario.worker().advance(5);
        // Trigger diagnostics refresh and advance once so worker publishes it.
        let _ = scenario.runtime_diagnostics();
        scenario.worker().advance(2);
        let diag = scenario.runtime_diagnostics();
        assert!(
            diag.contains("ship_p2_brain=ship-worker-test"),
            "expected C3 ship brain diagnostics after swap: {diag}"
        );
        let decisions: u64 = diag
            .lines()
            .find_map(|line| line.strip_prefix("ship_p2_brain_decisions="))
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        assert!(
            decisions >= 5,
            "expected C3 ship brain to drive ship 1 on worker, got {decisions} decisions: {diag}"
        );
        let after = scenario.scene_state().unwrap();
        let ship1_c3 = after
            .actors
            .iter()
            .find(|a| a.id == "spacewars.ship:1")
            .unwrap();
        assert_eq!(ship1_c3.controller, SceneActorController::C3);
        assert_eq!(ship1_c3.brain.as_deref(), Some("ship-worker-test"));

        // Hand ship 1 back to scripted MissionBot, then to human.
        let back_scripted = scenario
            .swap_scene_brain(&SceneBrainRequest::new("spacewars.ship:1", "scripted"))
            .unwrap();
        assert_eq!(back_scripted.controller, SceneActorController::Scripted);

        let to_human = scenario
            .swap_scene_brain(&SceneBrainRequest::new("spacewars.ship:1", "human"))
            .unwrap();
        assert_eq!(to_human.controller, SceneActorController::Human);

        // Out-of-range seat, missing brain, and crafted error-substring actor names
        // return typed InvalidRequest (never misclassified as ActionUnavailable; N6).
        assert_eq!(
            scenario
                .swap_scene_brain(&SceneBrainRequest::new("spacewars.ship:9", "human"))
                .unwrap_err()
                .code(),
            spacewars_control::ControlFailureCode::InvalidRequest
        );
        assert_eq!(
            scenario
                .swap_scene_brain(&SceneBrainRequest::new(
                    "spacewars.ship:0",
                    "nonexistent-brain-slug-xyz"
                ))
                .unwrap_err()
                .code(),
            spacewars_control::ControlFailureCode::InvalidRequest
        );
        assert_eq!(
            scenario
                .swap_scene_brain(&SceneBrainRequest::new(
                    "does not host hot-swappable brains",
                    "human"
                ))
                .unwrap_err()
                .code(),
            spacewars_control::ControlFailureCode::InvalidRequest
        );

        // B4: Bot -> human handoff releases latched controls and pause/resume
        // recomputes neutral release actions for the newly human seat.
        scenario.worker().advance(5);
        scenario.publish_realtime_actions(
            &[SurfaceSortieAction {
                primary_held: true,
                ..SurfaceSortieAction::default()
            }
            .encode(PlayerId::PLAYER_2)],
            Instant::now(),
        );
        scenario.worker().advance(2);
        scenario.set_realtime_paused(true);
        scenario.set_realtime_paused(false);
        scenario.worker().advance(3);
        let after_resume = scenario.scene_state().unwrap();
        assert_eq!(
            after_resume
                .actors
                .iter()
                .find(|a| a.id == "spacewars.ship:1")
                .unwrap()
                .controller,
            SceneActorController::Human
        );

        scenario.shutdown_realtime();
    }

    #[test]
    fn scene_handoff_restores_planetary_launcher_and_handles_escape_pod() {
        use engine_agent::creature_brains::{self, CreatureBrainEntry, CreatureBrainOrigin};
        use engine_common::CreatureTask;
        use engine_common::brain_controls::BrainBinding;
        use spacewars_control::{SceneActorController, SceneBrainRequest};

        // B7: Planetary Start human -> scripted handoff via scene brain restores FoundryLauncher.
        let mut settings = Settings::default();
        settings.spacewars.player_1_controller = SpacewarsController::Human;
        settings.spacewars.player_2_controller = SpacewarsController::ValueBot;
        settings.spacewars_match.start = engine_common::MatchStart::Planetary;
        let mut planetary = with_seats(
            SurfaceSortieScenario::init_material_match(42),
            42,
            &settings,
            super::super::bot_seats(&settings),
            true,
            &super::super::PLANETARY_REGISTRATION,
        );
        assert!(planetary.planetary_launchers[0].is_none());
        let handed = planetary
            .swap_scene_brain(&SceneBrainRequest::new("spacewars.pilot:0", "scripted"))
            .unwrap();
        assert_eq!(handed.controller, SceneActorController::Scripted);
        assert!(
            planetary.planetary_launchers[0].is_some(),
            "Planetary Start scripted handoff must restore FoundryLauncher (B7)"
        );

        // B6: Scuttling a C3-controlled ship produces an active escape pod
        // (`pod_flying` / `pod_landed`, health > 0) and lets MissionBot take over.
        let dir = tempfile::tempdir().unwrap();
        let entry = CreatureBrainEntry::new(
            "ship-pod-test",
            CreatureBrainOrigin {
                name: "Ship Pod Test".into(),
                task: CreatureTask::SpacewarsShip,
                source_run_id: None,
                generation: Some(4),
                recipe: None,
                notes: None,
            },
            spacewars_ai::c3::C3Genome::random_for_binding(33, 0, BrainBinding::ship()),
        )
        .unwrap();
        let ship_path = creature_brains::save_compressed(dir.path(), &entry, false).unwrap();

        let mut match_scenario = new_match(&bot_settings());
        match_scenario
            .swap_scene_brain(&SceneBrainRequest::new(
                "spacewars.ship:1",
                ship_path.to_str().unwrap(),
            ))
            .unwrap();
        assert!(match_scenario.sortie.has_active_c3_brain(1));
        // Trigger scuttle on seat 1 by holding A+B+Down for 3.2s directly on state.
        let scuttle = SurfaceSortieAction {
            primary_held: true,
            interact_held: true,
            brake_held: true,
            ..SurfaceSortieAction::default()
        }
        .encode(PlayerId::PLAYER_2);
        // Step once neutral to ensure controls_armed, then scuttle.
        SurfaceSortieScenario::step(&mut match_scenario.sortie.state, &[], DT);
        for _ in 0..200 {
            SurfaceSortieScenario::step(&mut match_scenario.sortie.state, &[scuttle.clone()], DT);
            if match_scenario
                .sortie
                .state
                .free_flight_observation(1)
                .is_some_and(|f| f.form == scenario_spacewars::ShipForm::EscapePod)
            {
                break;
            }
        }
        assert!(
            !match_scenario.sortie.has_active_c3_brain(1),
            "C3 ship brain must yield to MissionBot once ship becomes an escape pod (B6)"
        );
        let pod_scene = match_scenario.scene_state().unwrap();
        let pod_actor = pod_scene
            .actors
            .iter()
            .find(|a| a.id == "spacewars.ship:1")
            .unwrap();
        assert!(
            pod_actor.posture == "pod_flying" || pod_actor.posture == "pod_landed",
            "expected escape pod posture, got {}",
            pod_actor.posture
        );
        assert!(pod_actor.health.unwrap_or(0.0) > 0.0);
        assert_eq!(pod_actor.controller, SceneActorController::Scripted);
    }

    #[test]
    fn director_leases_cross_match_worker_and_override_mission_bot() {
        use spacewars_control::{
            DirectorDirective, DirectorGoal, DirectorTarget, SceneClearRequest, SceneDirectRequest,
        };

        let mut scenario = manual_adapter(&bot_settings());
        scenario.worker().advance(10);

        // Direct bot-controlled seat 1 to fly to an explicit point; MissionBot must yield
        // without double-advancing surveys or crashing the worker.
        let directed = scenario
            .direct_scene(&SceneDirectRequest::new(
                "spacewars.ship:1",
                DirectorGoal::new(
                    DirectorDirective::GoTo,
                    DirectorTarget::Point { pos: [0.0, 220.0] },
                    2_000,
                ),
            ))
            .unwrap();
        assert_eq!(directed.actor, "spacewars.ship:1");
        assert_eq!(directed.lease.status, "active");

        scenario.worker().advance(20);
        let mid = scenario.scene_state().unwrap();
        let ship1 = mid
            .actors
            .iter()
            .find(|a| a.id == "spacewars.ship:1")
            .expect("seat 1 ship");
        let lease = ship1.lease.as_ref().expect("active lease on seat 1");
        assert_eq!(lease.directive, "go_to");
        assert!(lease.remaining_ms < 2_000, "TTL must count down in worker");

        // Clearing lease restores MissionBot cleanly without stalling or panicking.
        let cleared = scenario
            .clear_scene_leases(&SceneClearRequest::new(Some("spacewars.ship:1".into())))
            .unwrap();
        assert_eq!(cleared.cleared, vec!["spacewars.ship:1".to_owned()]);
        assert!(
            cleared
                .state
                .actors
                .iter()
                .find(|a| a.id == "spacewars.ship:1")
                .unwrap()
                .lease
                .is_none()
        );
        scenario.worker().advance(15);
        assert!(scenario.scene_state().is_some());

        scenario.shutdown_realtime();
    }

    #[test]
    fn director_worker_preserves_held_human_input_bot_provenance_and_deadlines() {
        use spacewars_control::{
            ControlFailureCode, DirectorDirective, DirectorGoal, DirectorTarget,
            SceneActorController, SceneClearRequest, SceneDirectRequest,
        };

        // B1: MatchWorker preserves held human controls across direct & clear without republishing.
        let mut human_p1 = Settings::default();
        human_p1.spacewars.player_1_controller = SpacewarsController::Human;
        human_p1.spacewars.player_2_controller = SpacewarsController::RuleBot;
        let mut scenario = manual_adapter(&human_p1);
        scenario.worker().advance(5);
        scenario.publish_realtime_actions(
            &[SurfaceSortieAction {
                horizontal: 1.0,
                ..SurfaceSortieAction::default()
            }
            .encode(PlayerId::PLAYER_1)],
            Instant::now(),
        );
        scenario.worker().advance(2);

        // Install `hold self` on human seat 0 WITHOUT republishing human controls.
        scenario
            .direct_scene(&SceneDirectRequest::new(
                "spacewars.ship:0",
                DirectorGoal::new(DirectorDirective::Hold, DirectorTarget::SelfPos, 4_000),
            ))
            .unwrap();
        scenario.worker().advance(3);
        let state = scenario.scene_state().unwrap();
        let ship0 = state
            .actors
            .iter()
            .find(|a| a.id == "spacewars.ship:0")
            .unwrap();
        assert_eq!(
            ship0.lease.as_ref().unwrap().status,
            "human_override",
            "held human controls in MatchWorker must survive direct_scene (B1)"
        );
        assert_eq!(ship0.controller, SceneActorController::Human);

        // N1: RuleBot seat 1 must remain Scripted (never misclassified as Human).
        let ship1 = state
            .actors
            .iter()
            .find(|a| a.id == "spacewars.ship:1")
            .unwrap();
        assert_eq!(
            ship1.controller,
            SceneActorController::Scripted,
            "MissionBot seat must not be mislabeled Human (N1)"
        );

        // Clear lease without republishing human controls; held human controls stay active.
        scenario
            .clear_scene_leases(&SceneClearRequest::new(Some("spacewars.ship:0".into())))
            .unwrap();
        scenario.worker().advance(2);
        let after_clear = scenario.scene_state().unwrap();
        assert_eq!(
            after_clear
                .actors
                .iter()
                .find(|a| a.id == "spacewars.ship:0")
                .unwrap()
                .controller,
            SceneActorController::Human
        );

        // N4: Expired deadline returns Timeout immediately without mutating leases.
        let expired = Instant::now() - Duration::from_millis(5);
        let err = scenario
            .direct_scene_before(
                &SceneDirectRequest::new(
                    "spacewars.ship:1",
                    DirectorGoal::new(DirectorDirective::Hold, DirectorTarget::SelfPos, 3_000),
                ),
                Some(expired),
            )
            .unwrap_err();
        assert_eq!(err.code(), ControlFailureCode::Timeout);
        assert!(
            scenario
                .scene_state()
                .unwrap()
                .actors
                .iter()
                .find(|a| a.id == "spacewars.ship:1")
                .unwrap()
                .lease
                .is_none(),
            "expired worker request must not install a lease late (N4)"
        );

        scenario.shutdown_realtime();
    }

    #[test]
    fn live_camera_override_applies_before_culling_running_and_paused_and_native_panes_preserves_frames()
     {
        use crate::film::camera::StageCameraController;
        use spacewars_control::{DirectorTarget, StageCameraMode};

        let settings = bot_settings();
        let mut sync_scenario = with_seats(
            SurfaceSortieScenario::init_material_match(42),
            42,
            &settings,
            super::super::bot_seats(&settings),
            true,
            &MATCH_REGISTRATION,
        );
        let worker_inner = with_seats(
            SurfaceSortieScenario::init_material_match(42),
            42,
            &settings,
            super::super::bot_seats(&settings),
            true,
            &MATCH_REGISTRATION,
        );
        let mut worker_scenario = MatchWorkerClientScenario::spawn(worker_inner, VIEWPORT).unwrap();
        worker_scenario.worker().use_manual_pacing();
        worker_scenario.set_realtime_paused(true);

        // B1 side-channel: native_player_panes matches synchronous native cameras
        // AND does not consume `published.frames`.
        assert!(worker_scenario.worker().published().frames.is_some());
        let worker_panes = worker_scenario.native_player_panes(VIEWPORT).unwrap();
        let sync_panes = sync_scenario.native_player_panes(VIEWPORT).unwrap();
        assert_eq!(worker_panes.len(), 2);
        assert_eq!(worker_panes, sync_panes);
        assert!(
            worker_scenario.worker().published().frames.is_some(),
            "native_player_panes must not consume the worker's published picture (B1)"
        );

        // Build an unbounded <1.0x Fit transform framing both ships (like Codex B1 repro).
        let scene = worker_scenario.scene_state().unwrap();
        let mut ctrl = StageCameraController::new(worker_panes[0].0, worker_panes[0].1, false);
        ctrl.apply_beat(
            Some(StageCameraMode::Fit),
            None,
            &[
                DirectorTarget::Actor {
                    id: "spacewars.ship:0".into(),
                },
                DirectorTarget::Actor {
                    id: "spacewars.ship:1".into(),
                },
            ],
            None,
            Some(50.0),
            None,
            0.0,
            scene.tick,
            &scene,
            &worker_panes,
        )
        .unwrap();
        let transform = ctrl.active_transform().expect("fit transform");
        let override_fn = |pane_idx: usize, base: engine_common::Camera2, pane: Viewport| {
            transform.apply(pane_idx, base, pane)
        };

        // Paused worker renders pre-culled Fit scene matching synchronous render_frames_with_camera.
        assert!(worker_scenario.set_live_camera_transform(Some(transform.clone()), 1, true, None));
        assert!(worker_scenario.worker().published().camera_override_active);
        let paused_worker_frames =
            worker_scenario.render_frames_with_camera(VIEWPORT, Some(&override_fn));
        let paused_sync_frames =
            sync_scenario.render_frames_with_camera(VIEWPORT, Some(&override_fn));
        assert_eq!(paused_worker_frames.len(), paused_sync_frames.len());
        let worker_polys: usize = paused_worker_frames
            .iter()
            .flat_map(|f| &f.layers)
            .map(|l| l.primitives.len())
            .sum();
        let sync_polys: usize = paused_sync_frames
            .iter()
            .flat_map(|f| &f.layers)
            .map(|l| l.primitives.len())
            .sum();
        assert_eq!(
            paused_worker_frames[0].camera, paused_sync_frames[0].camera,
            "paused worker camera must match synchronous Fit camera"
        );
        assert_eq!(
            worker_polys, sync_polys,
            "paused worker Fit frame must include identical pre-culled world geometry (B1)"
        );

        // Running worker also renders pre-culled Fit scene matching synchronous stepping.
        // Take the worker's published picture on each tick (as the live display loop does)
        // so tick 5 is built fresh at the same simulation tick as `sync_scenario`.
        worker_scenario.set_realtime_paused(false);
        let mut running_worker_frames = Vec::new();
        for _ in 0..5 {
            worker_scenario.worker().advance(1);
            running_worker_frames =
                worker_scenario.render_frames_with_camera(VIEWPORT, Some(&override_fn));
            sync_scenario.step(&[], DT);
        }
        let running_sync_frames =
            sync_scenario.render_frames_with_camera(VIEWPORT, Some(&override_fn));
        assert_eq!(
            running_worker_frames[0].camera,
            running_sync_frames[0].camera
        );
        let running_worker_polys: usize = running_worker_frames
            .iter()
            .flat_map(|f| &f.layers)
            .map(|l| l.primitives.len())
            .sum();
        let running_sync_polys: usize = running_sync_frames
            .iter()
            .flat_map(|f| &f.layers)
            .map(|l| l.primitives.len())
            .sum();
        assert_eq!(
            running_worker_polys, running_sync_polys,
            "running worker Fit frame must include identical pre-culled world geometry (B1)"
        );

        // Clearing the live camera restores native framing cleanly.
        assert!(worker_scenario.set_live_camera_transform(None, 2, true, None));
        assert!(!worker_scenario.worker().published().camera_override_active);
        worker_scenario.shutdown_realtime();
    }

    #[test]
    fn atomic_scene_ops_installs_multiple_leases_on_same_tick_and_rolls_back_on_error() {
        use crate::client_scenarios::WorkerSceneOp;
        use spacewars_control::{
            DirectorDirective, DirectorGoal, DirectorTarget, SceneDirectRequest,
        };

        let settings = bot_settings();
        let mut scenario =
            MatchWorkerClientScenario::spawn(new_match(&settings), VIEWPORT).unwrap();
        // Run live paced worker (real updates running concurrently) to prove
        // bundled ops execute at ONE single simulation boundary (B2).
        scenario.set_realtime_paused(false);
        std::thread::sleep(Duration::from_millis(25));

        let ops = vec![
            WorkerSceneOp::Direct {
                beat_index: 0,
                request: SceneDirectRequest::new(
                    "spacewars.ship:0",
                    DirectorGoal::new(DirectorDirective::Hold, DirectorTarget::SelfPos, 20_000),
                ),
                save_lease_as: Some("a".into()),
            },
            WorkerSceneOp::Direct {
                beat_index: 2,
                request: SceneDirectRequest::new(
                    "spacewars.ship:1",
                    DirectorGoal::new(DirectorDirective::Hold, DirectorTarget::SelfPos, 20_000),
                ),
                save_lease_as: Some("b".into()),
            },
        ];
        let res = scenario
            .apply_worker_scene_ops_before(
                &ops,
                None,
                Some(Instant::now() + Duration::from_secs(2)),
            )
            .expect("worker supports atomic scene ops")
            .expect("atomic scene ops succeed");
        assert_eq!(res.leases.len(), 2);
        assert_eq!(res.leases["a"].actor, "spacewars.ship:0");
        assert_eq!(res.leases["b"].actor, "spacewars.ship:1");
        let rem_0 = res
            .state
            .actors
            .iter()
            .find(|a| a.id == "spacewars.ship:0")
            .unwrap()
            .lease
            .as_ref()
            .unwrap()
            .remaining_ms;
        let rem_1 = res
            .state
            .actors
            .iter()
            .find(|a| a.id == "spacewars.ship:1")
            .unwrap()
            .lease
            .as_ref()
            .unwrap()
            .remaining_ms;
        assert_eq!(
            rem_0, rem_1,
            "bundled worker leases must install on the exact same simulation tick (B2)"
        );
        assert_eq!(rem_0, 20_000);

        // B3: A failing op bundle rolls back / rejects before mutating existing leases.
        let bad_ops = vec![
            WorkerSceneOp::Direct {
                beat_index: 0,
                request: SceneDirectRequest::new(
                    "spacewars.ship:0",
                    DirectorGoal::new(DirectorDirective::Hold, DirectorTarget::SelfPos, 1_000),
                ),
                save_lease_as: Some("replaced".into()),
            },
            WorkerSceneOp::Direct {
                beat_index: 1,
                request: SceneDirectRequest::new(
                    "spacewars.pilot:0",
                    DirectorGoal::new(DirectorDirective::LandOn, DirectorTarget::SelfPos, 1_000),
                ),
                save_lease_as: None,
            },
        ];
        let err = scenario
            .apply_worker_scene_ops_before(
                &bad_ops,
                None,
                Some(Instant::now() + Duration::from_secs(2)),
            )
            .unwrap()
            .unwrap_err();
        assert!(err.into_message().contains("cue beat #1"));
        // Pause and verify ship:0 still holds its original ~20s lease (NOT replaced with 1s).
        scenario.set_realtime_paused(true);
        let after = scenario.scene_state().unwrap();
        let ship0_lease = after
            .actors
            .iter()
            .find(|a| a.id == "spacewars.ship:0")
            .unwrap()
            .lease
            .as_ref()
            .unwrap();
        assert_eq!(ship0_lease.lease_id, res.leases["a"].lease_id);
        assert!(
            ship0_lease.remaining_ms > 5_000,
            "failed bundle must preserve prior lease intact (B3), got {}ms",
            ship0_lease.remaining_ms
        );

        scenario.shutdown_realtime();
    }
}
