//! Object-safe scenario adapters and the client's compile-time registry.

use std::fmt;
use std::time::{Duration, Instant};

use engine_common::{Action, NativeVideoFrame, RenderFrame, Settings, StepResult, TickModel};
use engine_core::Color;
use scenario_pizza::PizzaBenchmarkConfig;

use crate::input::ClientInput;
use crate::nes_realtime::{RealtimeTelemetry, RealtimeVideoConsumer};
use crate::render::{FrameLayout, Viewport};

mod chess;
mod clock;
mod falling;
mod garden_lab;
mod material_lab;
mod nes;
mod null;
mod pizza;
mod pizza_worker;
mod planetary_tanks;
mod remote_guest;
mod rover_lab;
mod scorched_earth;
mod simulation_worker;
mod spaceling_lab;
mod spacewars;
mod spacewars_water;
mod surface_sortie;
mod terrain_grains;
mod terrain_lab;

pub(crate) use chess::{ChessControls, ChessStatus};
pub use clock::benchmark::{ClockBenchmarkCase, ClockBenchmarkConfig, ClockBenchmarkTheme};
pub(crate) use clock::{
    DeviceTime as ClockDeviceTime, TimeSource as ClockTimeSource,
    create_for_film as create_clock_for_film,
};
pub use spacewars::SpacewarsBenchmarkCase;

#[cfg(test)]
pub(crate) use chess::ChessClientScenario;
#[cfg(test)]
pub(crate) use pizza::PizzaClientScenario;
#[cfg(test)]
pub(crate) use pizza_worker::PizzaWorkerClientScenario;
#[cfg(test)]
pub(crate) use spacewars::SpacewarsClientScenario;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BenchmarkConfiguration {
    pub pizza: PizzaBenchmarkConfig,
    pub clock: ClockBenchmarkConfig,
    pub spacewars: SpacewarsBenchmarkCase,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScenarioStartMode {
    /// Normal play stepped by its caller, such as a test or a probe.
    Normal,
    /// Normal play in the host's live loop. A scenario may run its updates on
    /// a simulation worker, which the host then does not step.
    Live,
    Benchmark(BenchmarkConfiguration),
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum ScenarioAsset {
    #[default]
    None,
    NesRom(crate::nes_roms::NesRomAsset),
    PizzaLab(crate::pizza_lab::Config),
    MaterialLab(std::path::PathBuf),
    /// The directory where chess keeps its game.
    Chess(std::path::PathBuf),
    /// A watch/play attachment to a scenario hosted on another station.
    Remote {
        offer: crate::stations::remote::RemoteOffer,
        local_station: String,
    },
}

impl ScenarioStartMode {
    pub const fn is_benchmark(self) -> bool {
        matches!(self, Self::Benchmark(_))
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BenchmarkCounts {
    pub bodies: usize,
    pub colliders: usize,
    /// Includes independently timed duck visits as well as timed animations.
    pub clock_event_active: bool,
    pub asteroids: usize,
    pub fragments: usize,
    pub shells: usize,
    pub particles: usize,
    pub balls: usize,
    pub gravity_sources: usize,
    pub gravity_targets: usize,
    pub gravity_nodes: usize,
    pub gravity_exact_interactions: u64,
    pub gravity_approximations: u64,
    pub gravity_applied_sources: u64,
    pub active_bodies: usize,
    pub sleeping_bodies: usize,
    pub candidate_pairs: usize,
    pub contact_pairs: usize,
    pub contacts: usize,
    pub added: usize,
    pub removed: usize,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BenchmarkStepMetrics {
    pub workload_time: Duration,
    pub lifecycle_time: Duration,
    pub gravity_time: Duration,
    pub gravity_validation_time: Duration,
    pub gravity_build_time: Duration,
    pub gravity_aggregation_time: Duration,
    pub gravity_traversal_time: Duration,
    pub collision_time: Duration,
    pub physics_time: Duration,
    pub snapshot_time: Duration,
    pub rapier_step_time: Duration,
    pub rapier_update_time: Duration,
    pub rapier_user_changes_time: Duration,
    pub rapier_kinematic_interpolation_time: Duration,
    pub rapier_collision_detection_time: Duration,
    pub rapier_broad_phase_time: Duration,
    pub rapier_final_broad_phase_time: Duration,
    pub rapier_narrow_phase_time: Duration,
    pub rapier_island_time: Duration,
    pub rapier_island_constraints_time: Duration,
    pub rapier_solver_time: Duration,
    /// Contact capture, within the physics step.
    pub capture_time: Duration,
    /// Binding new colliders to contact regions.
    pub contact_bind_time: Duration,
    /// Pricing impacts with contact charges and applying what they cost.
    pub contact_price_time: Duration,
    pub added: usize,
    pub removed: usize,
}

impl std::ops::AddAssign for BenchmarkStepMetrics {
    fn add_assign(&mut self, rhs: Self) {
        self.workload_time += rhs.workload_time;
        self.lifecycle_time += rhs.lifecycle_time;
        self.gravity_time += rhs.gravity_time;
        self.gravity_validation_time += rhs.gravity_validation_time;
        self.gravity_build_time += rhs.gravity_build_time;
        self.gravity_aggregation_time += rhs.gravity_aggregation_time;
        self.gravity_traversal_time += rhs.gravity_traversal_time;
        self.collision_time += rhs.collision_time;
        self.physics_time += rhs.physics_time;
        self.snapshot_time += rhs.snapshot_time;
        self.rapier_step_time += rhs.rapier_step_time;
        self.rapier_update_time += rhs.rapier_update_time;
        self.rapier_user_changes_time += rhs.rapier_user_changes_time;
        self.rapier_kinematic_interpolation_time += rhs.rapier_kinematic_interpolation_time;
        self.rapier_collision_detection_time += rhs.rapier_collision_detection_time;
        self.rapier_broad_phase_time += rhs.rapier_broad_phase_time;
        self.rapier_final_broad_phase_time += rhs.rapier_final_broad_phase_time;
        self.rapier_narrow_phase_time += rhs.rapier_narrow_phase_time;
        self.rapier_island_time += rhs.rapier_island_time;
        self.rapier_island_constraints_time += rhs.rapier_island_constraints_time;
        self.rapier_solver_time += rhs.rapier_solver_time;
        self.capture_time += rhs.capture_time;
        self.contact_bind_time += rhs.contact_bind_time;
        self.contact_price_time += rhs.contact_price_time;
        self.added += rhs.added;
        self.removed += rhs.removed;
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScenarioCapabilities {
    pub benchmark: bool,
    /// Headless fixtures may be available without exposing a visual bench menu.
    pub headless_benchmark: bool,
    pub pointer_input: bool,
    pub player_zoom: bool,
    pub game_over: bool,
    pub native_video: bool,
    pub captures_gamepad_start: bool,
    pub captures_gamepad_select: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CenterPanelState {
    pub player_1: PlayerPanelState,
    pub player_2: PlayerPanelState,
    pub planet_score_label: String,
    pub player_1_planet_fraction: f32,
    pub player_2_planet_fraction: f32,
    pub player_1_planet_score: String,
    pub free_planet_score: String,
    pub player_2_planet_score: String,
    pub message_text: String,
    pub performance_text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlayerPanelState {
    pub name: String,
    pub status: String,
    pub status_fraction: f32,
    pub color: Color,
}

/// Launcher presentation only; every registration remains directly launchable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LauncherCategory {
    Hidden,
    /// Position in the main picker. Extras retain their registry order.
    Main(u8),
    Extra,
}

pub struct ScenarioRegistration {
    pub id: &'static str,
    pub launcher_category: LauncherCategory,
    pub capabilities: ScenarioCapabilities,
    pub controls_help: &'static str,
    create: ScenarioFactory,
}

type ScenarioFactory = fn(
    u64,
    &Settings,
    Viewport,
    ScenarioStartMode,
    &ScenarioAsset,
) -> Result<Box<dyn ClientScenario>, ScenarioCreateError>;

impl ScenarioRegistration {
    /// Presentation only: saved scenario IDs and control API values stay stable.
    pub fn display_name(&self) -> String {
        if self.id == "nes" {
            return "NES Library".into();
        }
        self.id
            .split('-')
            .map(|word| match word {
                "spacewars" => "Space-Wars".into(),
                "ai" => "AI".into(),
                _ => {
                    let mut chars = word.chars();
                    chars.next().map_or_else(String::new, |first| {
                        first.to_uppercase().to_string() + chars.as_str()
                    })
                }
            })
            .collect::<Vec<String>>()
            .join(" ")
    }

    #[cfg(test)]
    pub fn create(
        &'static self,
        seed: u64,
        settings: &Settings,
        viewport: Viewport,
        mode: ScenarioStartMode,
    ) -> Result<Box<dyn ClientScenario>, ScenarioCreateError> {
        self.create_with_asset(seed, settings, viewport, mode, &ScenarioAsset::None)
    }

    pub fn create_with_asset(
        &'static self,
        seed: u64,
        settings: &Settings,
        viewport: Viewport,
        mode: ScenarioStartMode,
        asset: &ScenarioAsset,
    ) -> Result<Box<dyn ClientScenario>, ScenarioCreateError> {
        if mode.is_benchmark()
            && !(self.capabilities.benchmark || self.capabilities.headless_benchmark)
        {
            return Err(ScenarioCreateError::BenchmarkUnsupported { name: self.id });
        }
        (self.create)(seed, settings, viewport, mode, asset)
    }
}

/// Purely visual per-pane camera transform applied before scenario culling,
/// starfield projection, minimap viewport rectangles, and host speech bubbles.
pub type CameraOverrideFn<'a> =
    dyn Fn(usize, engine_common::Camera2, Viewport) -> engine_common::Camera2 + 'a;

/// Returns the number of leading non-minimap player panes in `frames` for
/// `layout`.
pub(crate) fn player_pane_limit(layout: FrameLayout, frame_count: usize) -> usize {
    match layout {
        FrameLayout::PlayerViewsWithMinimaps => {
            layout.player_count(frame_count).unwrap_or(frame_count)
        }
        FrameLayout::SpacewarsLocalPlay if frame_count >= 4 => 2,
        _ => frame_count,
    }
}

/// Applies a camera override to each non-minimap player pane in `frames`.
/// Used as the default fallback for scenarios that do not cull geometry or
/// project minimap footprints from the camera before emitting `RenderFrame`s.
pub(crate) fn apply_camera_override_to_frames(
    frames: &mut [RenderFrame],
    viewport: Viewport,
    layout: FrameLayout,
    transform: &CameraOverrideFn<'_>,
) {
    let frame_count = frames.len();
    let panes = crate::render::frame_viewports(viewport, frame_count, layout);
    let limit = player_pane_limit(layout, frame_count);
    for (index, (frame, pane)) in frames.iter_mut().zip(panes).enumerate() {
        if index >= limit || layout.is_minimap(frame_count, index) {
            continue;
        }
        frame.camera = transform(index, frame.camera, pane);
    }
}

/// One actor/lease mutation bundled inside an atomic worker-boundary `scene cue`.
#[derive(Debug, Clone)]
pub(crate) enum WorkerSceneOp {
    Brain {
        beat_index: usize,
        request: spacewars_control::SceneBrainRequest,
    },
    Direct {
        beat_index: usize,
        request: spacewars_control::SceneDirectRequest,
        save_lease_as: Option<String>,
    },
    Clear {
        beat_index: usize,
        request: spacewars_control::SceneClearRequest,
    },
}

/// Result of executing a bundled sequence of [`WorkerSceneOp`]s at a single
/// worker simulation boundary.
#[derive(Debug, Clone)]
pub(crate) struct WorkerSceneOpsResult {
    pub leases: std::collections::BTreeMap<String, spacewars_control::StageLeaseBinding>,
    pub state: spacewars_control::SceneState,
}

/// Bedtime display state published by the Clock scenario for backlight control (#1283).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClockBedtimeDisplayState {
    pub mode: engine_common::ClockBedtimeMode,
    pub active: bool,
    pub player_active: bool,
}

pub trait ClientScenario {
    fn registration(&self) -> &'static ScenarioRegistration;
    fn tick_model(&self) -> TickModel;
    fn step(&mut self, actions: &[Action], dt: Duration) -> StepResult;
    fn map_input(&self, input: &mut ClientInput, benchmark_active: bool) -> Vec<Action>;
    fn render_frames(&self, viewport: Viewport) -> Vec<RenderFrame>;
    /// Renders frames with an optional purely visual per-pane camera override
    /// applied before scenario culling, starfield projection, and minimap
    /// footprints.
    fn render_frames_with_camera(
        &self,
        viewport: Viewport,
        camera_override: Option<&CameraOverrideFn<'_>>,
    ) -> Vec<RenderFrame> {
        let mut frames = self.render_frames(viewport);
        if let Some(transform) = camera_override {
            apply_camera_override_to_frames(&mut frames, viewport, self.frame_layout(), transform);
        }
        frames
    }
    /// Side-channel native player pane `(Camera2, Viewport)` geometry for
    /// worker-backed scenarios so live camera framing and summaries can read
    /// live base cameras without consuming or rebuilding a published picture.
    fn native_player_panes(
        &self,
        _viewport: Viewport,
    ) -> Option<Vec<(engine_common::Camera2, Viewport)>> {
        None
    }
    /// Delivers the active live visual stage camera transform to a worker-backed
    /// scenario so the worker applies it BEFORE terrain culling, starfield
    /// projection, and minimap footprints. Returns `false` if waiting timed out.
    fn set_live_camera_transform(
        &self,
        _transform: Option<crate::film::camera::StageCameraTransform>,
        _revision: u64,
        _wait: bool,
        _deadline: Option<Instant>,
    ) -> bool {
        true
    }
    /// Opt-in allocation reuse, with exactly the ordinary owned frame contents.
    /// None leaves this adapter on its existing producer and avoids recycling.
    fn render_frames_pooled(
        &self,
        _viewport: Viewport,
        _points: &mut engine_common::RenderPointPool,
    ) -> Option<Vec<RenderFrame>> {
        None
    }
    /// Optional uncropped reference for paired scene-construction/pixel checks.
    fn render_frames_reference(&self, _viewport: Viewport) -> Option<Vec<RenderFrame>> {
        None
    }
    /// Takes back a picture the screen has drawn, as a simulation worker does
    /// to reuse its storage. Returns the picture when the scenario keeps none.
    fn recycle_frames(&self, frames: Vec<RenderFrame>) -> Option<Vec<RenderFrame>> {
        Some(frames)
    }
    fn frame_layout(&self) -> FrameLayout;

    /// Restart the current live round when the scenario owns options that
    /// its factory cannot recover. Return false to use the normal factory.
    fn reset_round(&mut self) -> bool {
        false
    }

    fn pizza_status(&self) -> Option<crate::host::PizzaStatus> {
        None
    }

    fn bind_stations(&mut self, _link: crate::station_controls::Link) {}

    fn nes_runtime(&self) -> Option<&crate::nes_realtime::NesRealtimeRuntime> {
        None
    }

    /// Chess's state for the control API's `status`.
    fn chess_status(&self) -> Option<ChessStatus> {
        None
    }

    /// What chess's screen offers the control API's `ui state`.
    fn chess_controls(&self) -> Option<ChessControls> {
        None
    }

    /// Returns updated Chess Watch strength-range settings whenever the user
    /// adjusts Duck/Crow bounds in Chess's Watch menu.
    fn take_chess_settings(&mut self) -> Option<engine_common::ChessSettings> {
        None
    }

    fn clock_state(&self) -> Option<spacewars_control::ClockState> {
        None
    }
    /// Keep the current month authoritative without advancing a paused scene.
    fn refresh_paused_calendar(&mut self) {}

    fn trigger_clock_event(&mut self, _event: engine_common::ClockEventKind) {}

    fn trigger_clock_event_staged(
        &mut self,
        request: &spacewars_control::ClockTriggerRequest,
    ) -> bool {
        self.trigger_clock_event(request.event);
        false
    }

    fn apply_clock_presents(&mut self, _action: engine_common::ClockPresentsAction) {}

    fn configure_clock(&mut self, _settings: engine_common::ClockSettings) {}

    /// What each of the Clock's activities would do now, for its menu.
    fn clock_activities(&self) -> Vec<scenario_clock::ActivityChoice> {
        Vec::new()
    }

    /// The time now, for the header of the Clock's pause menu: from the
    /// source the Clock's face takes it from, in the face's format, or dashes
    /// while the source can't vouch for the time.
    fn clock_menu_time(&self) -> Option<String> {
        None
    }

    /// The Clock's configured Bedtime mode, whether Bedtime hours are currently
    /// active (always `false` when time is unknown), and whether a local player
    /// is currently controlling a Clock creature.
    fn clock_bedtime_state(&self) -> Option<ClockBedtimeDisplayState> {
        None
    }

    /// Makes the Clock activity `request` names, at the time the host has
    /// now, if it would still do what its menu showed, and says how the
    /// Clock answered.
    fn clock_activity(
        &mut self,
        _request: scenario_clock::ActivityRequest,
    ) -> Option<scenario_clock::ActivityResult> {
        None
    }

    fn native_video_frame(&self) -> Option<NativeVideoFrame<'_>> {
        None
    }

    /// Returns the bounded presentation endpoint when this client adapter is
    /// paced by a dedicated realtime worker instead of the Slint timer.
    fn realtime_video_consumer(&self) -> Option<RealtimeVideoConsumer> {
        None
    }

    /// Publishes one complete latest-state action snapshot. Realtime adapters
    /// sample it at their next authoritative frame boundary. Adapters with a
    /// simulation worker instead queue every action for their next update.
    fn publish_realtime_actions(&self, _actions: &[Action], _observed_at: Instant) {}

    /// True when a dedicated worker advances this adapter's fixed updates. The
    /// host then forwards input instead of stepping and keeps presenting
    /// `render_frames`.
    fn has_simulation_worker(&self) -> bool {
        false
    }

    /// Updates that worker has completed since it started.
    fn simulation_worker_updates(&self) -> Option<u64> {
        None
    }

    /// Changes whenever that worker publishes a new frame.
    fn simulation_worker_frame(&self) -> Option<u64> {
        None
    }

    fn set_realtime_paused(&self, _paused: bool) {}

    /// Host-wide output preferences, independent of deterministic simulation.
    /// Sound-producing adapters must apply these to their playback endpoints.
    fn set_audio_settings(&self, _settings: engine_common::AudioSettings) {}

    /// Releases an exclusive host audio stream before constructing a
    /// replacement scenario; returns true when a stream was released.
    fn release_realtime_audio(&mut self) -> bool {
        false
    }

    /// Reopens a host audio stream released by `release_realtime_audio` if
    /// replacement construction fails.
    fn reattach_realtime_audio(&mut self) {}

    fn shutdown_realtime(&mut self) {}

    fn record_realtime_displayed_loop_iteration(&self) {}

    fn realtime_telemetry(&self) -> Option<RealtimeTelemetry> {
        None
    }

    fn set_viewport(&mut self, _viewport: Viewport) {}

    /// Takes Back, from Escape, while the scenario has a use for it, such as
    /// a choice to close or a piece to put down, and returns true. Back
    /// otherwise pauses the game.
    fn take_back(&mut self) -> bool {
        false
    }

    fn center_panel_state(
        &self,
        _paused: bool,
        _benchmark_active: bool,
        _performance_text: &str,
    ) -> Option<CenterPanelState> {
        None
    }

    fn is_game_over(&self) -> bool {
        false
    }

    /// Result text for scenarios that do not use the legacy center panel.
    fn game_over_message(&self) -> Option<String> {
        None
    }

    fn round_result(&self) -> Option<crate::scoreboard::RoundResult> {
        None
    }

    fn runtime_error(&self) -> Option<String> {
        None
    }

    fn runtime_diagnostics(&self) -> String {
        String::new()
    }

    /// Reason a remote guest session ended (e.g. host exited cleanly).
    fn remote_guest_ended(&self) -> Option<String> {
        None
    }

    /// Host scenario revision replicated to a remote guest (for multi-round scoreboards).
    fn remote_host_revision(&self) -> Option<u64> {
        None
    }

    /// Notice banner shown on a remote guest (e.g. paused on host).
    fn remote_guest_notice(&self) -> Option<String> {
        None
    }

    /// Configures which player views belong on the host's own screen and
    /// optional per-seat controller display labels for remote stations.
    fn configure_remote_seats(
        &mut self,
        _local_views: Vec<usize>,
        _seat_labels: [Option<String>; 4],
    ) {
    }

    /// Hands a lost remote player's seat over to a local bot after the brief
    /// disconnect pause. Returns true if the scenario supports bot takeover.
    fn hand_seat_to_bot(&mut self, _seat: usize) -> bool {
        false
    }

    /// Locks or unlocks world bounds for shared-sandbox scenarios (e.g. Pizza)
    /// while other stations are watching or playing in the same world.
    fn set_shared_sandbox(&mut self, _shared: bool) {}

    /// Renders tailored per-station views for attached remote guests when the
    /// scenario has per-player views. Returns `None` for shared-view scenarios.
    fn render_guest_views(
        &mut self,
        _targets: &[crate::stations::remote::GuestViewTarget],
    ) -> Option<Vec<(u64, Vec<RenderFrame>)>> {
        None
    }

    fn zoom_player_in(&mut self, _player: usize) {}
    fn zoom_player_out(&mut self, _player: usize) {}

    fn benchmark_counts(&self) -> Option<BenchmarkCounts> {
        None
    }

    fn benchmark_step_metrics(&self) -> Option<BenchmarkStepMetrics> {
        None
    }

    /// Compact canonical-meter snapshot of active actors and scenario context.
    fn scene_state(&self) -> Option<spacewars_control::SceneState> {
        None
    }

    /// Snapshots active director leases so a transactional `scene cue` can roll
    /// back partial lease changes if a later beat fails.
    fn snapshot_leases(&self) -> Option<crate::director::LeaseTable> {
        None
    }

    /// Restores a lease snapshot captured by [`Self::snapshot_leases`].
    fn restore_leases(&mut self, _leases: crate::director::LeaseTable) {}

    /// Read-only preflight check for a `Brain`, `Direct`, or `Clear` beat in a
    /// live `scene cue` before any earlier beat (such as a Clock `Trigger`)
    /// mutates scenario state.
    fn preflight_scene_cue_op(&self, _op: &WorkerSceneOp) -> Result<(), SceneBrainError> {
        Ok(())
    }

    /// Executes a batch of actor/lease mutations (and optional live camera
    /// transform update) atomically at one worker simulation boundary so no
    /// simulation ticks advance between bundled beats. Returns `None` for
    /// synchronous non-worker scenarios.
    fn apply_worker_scene_ops_before(
        &mut self,
        _ops: &[WorkerSceneOp],
        _camera: Option<(Option<crate::film::camera::StageCameraTransform>, u64)>,
        _deadline: Option<Instant>,
    ) -> Option<Result<WorkerSceneOpsResult, SceneBrainError>> {
        None
    }

    /// Hot-swaps an actor's live brain without restarting the scenario.
    fn swap_scene_brain(
        &mut self,
        _request: &spacewars_control::SceneBrainRequest,
    ) -> Result<spacewars_control::SceneBrainResult, SceneBrainError> {
        Err(SceneBrainError::ActionUnavailable(format!(
            "scenario {:?} does not host hot-swappable brains",
            self.registration().id
        )))
    }

    /// Hot-swaps an actor's live brain without restarting the scenario, honoring
    /// an optional end-to-end deadline (N4).
    fn swap_scene_brain_before(
        &mut self,
        request: &spacewars_control::SceneBrainRequest,
        deadline: Option<std::time::Instant>,
    ) -> Result<spacewars_control::SceneBrainResult, SceneBrainError> {
        if deadline.is_some_and(|d| std::time::Instant::now() >= d) {
            return Err(SceneBrainError::Timeout(
                "scene brain swap expired before it was applied".into(),
            ));
        }
        self.swap_scene_brain(request)
    }

    /// Installs or renews a bounded-TTL [`DirectorGoal`] lease on an actor.
    fn direct_scene(
        &mut self,
        _request: &spacewars_control::SceneDirectRequest,
    ) -> Result<spacewars_control::SceneDirectResult, SceneBrainError> {
        Err(SceneBrainError::ActionUnavailable(format!(
            "scenario {:?} does not accept leased director goals",
            self.registration().id
        )))
    }

    /// Installs or renews a bounded-TTL [`DirectorGoal`] lease, honoring an
    /// optional end-to-end deadline (N4).
    fn direct_scene_before(
        &mut self,
        request: &spacewars_control::SceneDirectRequest,
        deadline: Option<std::time::Instant>,
    ) -> Result<spacewars_control::SceneDirectResult, SceneBrainError> {
        if deadline.is_some_and(|d| std::time::Instant::now() >= d) {
            return Err(SceneBrainError::Timeout(
                "scene direct expired before it was applied".into(),
            ));
        }
        self.direct_scene(request)
    }

    /// Cancels one actor's lease (`actor = Some(...)`) or all active leases
    /// (`actor = None`), returning actors to autonomous fallback.
    fn clear_scene_leases(
        &mut self,
        _request: &spacewars_control::SceneClearRequest,
    ) -> Result<spacewars_control::SceneClearResult, SceneBrainError> {
        Err(SceneBrainError::ActionUnavailable(format!(
            "scenario {:?} does not accept leased director goals",
            self.registration().id
        )))
    }

    /// Cancels leases while honoring an optional end-to-end deadline (N4).
    fn clear_scene_leases_before(
        &mut self,
        request: &spacewars_control::SceneClearRequest,
        deadline: Option<std::time::Instant>,
    ) -> Result<spacewars_control::SceneClearResult, SceneBrainError> {
        if deadline.is_some_and(|d| std::time::Instant::now() >= d) {
            return Err(SceneBrainError::Timeout(
                "scene clear expired before it was applied".into(),
            ));
        }
        self.clear_scene_leases(request)
    }

    #[cfg(test)]
    fn as_any(&self) -> &dyn std::any::Any;
    #[cfg(test)]
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any;
}

/// Typed error returned by [`ClientScenario::swap_scene_brain`] so the host
/// maps protocol failure codes without parsing user-controlled error strings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SceneBrainError {
    InvalidRequest(String),
    ActionUnavailable(String),
    ControlUnavailable(String),
    Timeout(String),
}

impl SceneBrainError {
    pub(crate) fn code(&self) -> spacewars_control::ControlFailureCode {
        match self {
            Self::InvalidRequest(_) => spacewars_control::ControlFailureCode::InvalidRequest,
            Self::ActionUnavailable(_) => spacewars_control::ControlFailureCode::ActionUnavailable,
            Self::ControlUnavailable(_) => {
                spacewars_control::ControlFailureCode::ControlUnavailable
            }
            Self::Timeout(_) => spacewars_control::ControlFailureCode::Timeout,
        }
    }

    pub(crate) fn into_message(self) -> String {
        match self {
            Self::InvalidRequest(msg)
            | Self::ActionUnavailable(msg)
            | Self::ControlUnavailable(msg)
            | Self::Timeout(msg) => msg,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScenarioCreateError {
    BenchmarkUnsupported {
        name: &'static str,
    },
    // Reserved for scenarios whose assets cannot be embedded, such as a
    // future user-supplied cartridge loader.
    #[allow(dead_code)]
    MissingAsset {
        name: &'static str,
        asset: String,
    },
    InvalidAsset {
        name: &'static str,
        asset: String,
        detail: String,
    },
    UnsupportedCartridge {
        name: &'static str,
        detail: String,
    },
    RuntimeInitialization {
        name: &'static str,
        detail: String,
    },
    // Reserved for a scenario that requires audio to start. Falling degrades
    // to silent emulation when no default device is available.
    #[allow(dead_code)]
    AudioInitialization {
        name: &'static str,
        detail: String,
    },
}

impl fmt::Display for ScenarioCreateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BenchmarkUnsupported { name } => {
                write!(f, "scenario {name:?} does not support benchmark mode")
            }
            Self::MissingAsset { name, asset } => {
                write!(f, "scenario {name:?} is missing required asset {asset:?}")
            }
            Self::InvalidAsset {
                name,
                asset,
                detail,
            } => write!(
                f,
                "scenario {name:?} has an invalid asset {asset:?}: {detail}"
            ),
            Self::UnsupportedCartridge { name, detail } => {
                write!(f, "scenario {name:?} cannot load its cartridge: {detail}")
            }
            Self::RuntimeInitialization { name, detail } => {
                write!(f, "scenario {name:?} failed to initialize: {detail}")
            }
            Self::AudioInitialization { name, detail } => {
                write!(f, "scenario {name:?} could not initialize audio: {detail}")
            }
        }
    }
}

impl std::error::Error for ScenarioCreateError {}

static SCENARIOS: &[ScenarioRegistration] = &[
    null::REGISTRATION,
    remote_guest::REGISTRATION,
    chess::REGISTRATION,
    clock::REGISTRATION,
    clock::LAUNCH_REGISTRATION,
    clock::CREWED_LAUNCH_REGISTRATION,
    falling::REGISTRATION,
    garden_lab::REGISTRATION,
    material_lab::REGISTRATION,
    nes::REGISTRATION,
    pizza::REGISTRATION,
    rover_lab::REGISTRATION,
    scorched_earth::REGISTRATION,
    spaceling_lab::REGISTRATION,
    spaceling_lab::LAUNCH_REGISTRATION,
    terrain_lab::REGISTRATION,
    terrain_grains::REGISTRATION,
    planetary_tanks::REGISTRATION,
    planetary_tanks::ANGULAR_REGISTRATION,
    planetary_tanks::COMPARISON_REGISTRATION,
    planetary_tanks::ANGULAR_COMPARISON_REGISTRATION,
    planetary_tanks::FIRE_REGISTRATION,
    planetary_tanks::ANGULAR_FIRE_REGISTRATION,
    surface_sortie::MATCH_REGISTRATION,
    surface_sortie::PLANETARY_REGISTRATION,
    spacewars::REGISTRATION,
    surface_sortie::REGISTRATION,
    surface_sortie::ORBIT_REGISTRATION,
    surface_sortie::GENERATED_REGISTRATION,
    surface_sortie::WORLD_REGISTRATION,
    surface_sortie::EXPEDITION_REGISTRATION,
    spacewars::TERRAIN_REGISTRATION,
    spacewars_water::REGISTRATION,
    surface_sortie::GRIP_REGISTRATION,
    surface_sortie::FIELD_BUILD_REGISTRATION,
    surface_sortie::WORKSHOP_REGISTRATION,
    surface_sortie::LAUNCH_REGISTRATION,
    surface_sortie::ESCAPE_REGISTRATION,
    surface_sortie::ESCAPE_AUTO_REGISTRATION,
    surface_sortie::CREWED_ESCAPE_REGISTRATION,
    surface_sortie::CREWED_ESCAPE_AUTO_REGISTRATION,
    surface_sortie::RENDEZVOUS_REGISTRATION,
    surface_sortie::RENDEZVOUS_AUTO_REGISTRATION,
    surface_sortie::FIELD_RESCUE_REGISTRATION,
    surface_sortie::FIELD_RESCUE_AUTO_REGISTRATION,
    surface_sortie::ISRU_RESCUE_REGISTRATION,
    surface_sortie::ISRU_RESCUE_AUTO_REGISTRATION,
    surface_sortie::SCRATCH_PAD_REGISTRATION,
    surface_sortie::SCRATCH_PAD_AUTO_REGISTRATION,
    surface_sortie::FOUNDRY_REGISTRATION,
    surface_sortie::FOUNDRY_AUTO_REGISTRATION,
    surface_sortie::RETURN_REGISTRATION,
    surface_sortie::TANK_CONTROL_REGISTRATION,
    surface_sortie::SURFACE_BLOCKS_REGISTRATION,
    surface_sortie::SURFACE_CONTOUR_REGISTRATION,
    surface_sortie::SURFACE_ROUND_REGISTRATION,
    surface_sortie::PILOT_REGISTRATION,
    surface_sortie::RECOVERY_REGISTRATION,
    surface_sortie::LEARNED_FLIGHT_REGISTRATION,
    surface_sortie::JETPACK_REGISTRATION,
    surface_sortie::COMBAT_REGISTRATION,
    surface_sortie::DUEL_REGISTRATION,
    surface_sortie::TRAVEL_REGISTRATION,
    surface_sortie::TRAVEL_DUEL_REGISTRATION,
    surface_sortie::ARENA_REGISTRATION,
    surface_sortie::ARENA_DUEL_REGISTRATION,
];

pub fn registrations() -> &'static [ScenarioRegistration] {
    SCENARIOS
}

pub fn registration(name: &str) -> Option<&'static ScenarioRegistration> {
    SCENARIOS
        .iter()
        .find(|registration| registration.id == name)
}

pub fn launcher_registrations() -> impl Iterator<Item = &'static ScenarioRegistration> {
    SCENARIOS
        .iter()
        .filter(|registration| registration.launcher_category != LauncherCategory::Hidden)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launcher_labels_are_friendly_without_changing_scenario_ids() {
        for (id, title) in [
            ("spacewars", "Space-Wars"),
            ("spacewars-classic", "Space-Wars Classic"),
            ("nes", "NES Library"),
            ("rover-lab", "Rover Lab"),
            ("spacewars-terrain-ai", "Space-Wars Terrain AI"),
            ("chess", "Chess"),
        ] {
            let registration = registration(id).unwrap();
            assert_eq!(registration.id, id);
            assert_eq!(registration.display_name(), title);
        }
    }

    fn missing_asset_factory(
        _seed: u64,
        _settings: &Settings,
        _viewport: Viewport,
        _mode: ScenarioStartMode,
        _asset: &ScenarioAsset,
    ) -> Result<Box<dyn ClientScenario>, ScenarioCreateError> {
        Err(ScenarioCreateError::MissingAsset {
            name: "missing-test",
            asset: "test.nes".into(),
        })
    }

    static MISSING_ASSET_REGISTRATION: ScenarioRegistration = ScenarioRegistration {
        id: "missing-test",
        launcher_category: LauncherCategory::Hidden,
        capabilities: ScenarioCapabilities {
            benchmark: false,
            headless_benchmark: false,
            pointer_input: false,
            player_zoom: false,
            game_over: false,
            native_video: true,
            captures_gamepad_start: true,
            captures_gamepad_select: true,
        },
        controls_help: "",
        create: missing_asset_factory,
    };

    #[test]
    fn registry_keeps_null_hostable_but_hidden() {
        assert!(registration("null").is_some());
        assert_eq!(
            launcher_registrations()
                .map(|registration| registration.id)
                .collect::<Vec<_>>(),
            vec![
                "chess",
                "clock",
                "clock-launch",
                "clock-crewed-launch",
                "falling",
                "garden-lab",
                "material-lab",
                "nes",
                "pizza",
                "rover-lab",
                "scorched-earth",
                "spaceling-lab",
                "spaceling-launch",
                "terrain-lab",
                "terrain-grains",
                "planetary-tank-fixture",
                "planetary-tank-fixture-angular",
                "planetary-tank-comparison",
                "planetary-tank-comparison-angular",
                "planetary-tank-fire",
                "planetary-tank-fire-angular",
                "spacewars",
                "spacewars-planetary",
                "spacewars-classic",
                "surface-sortie",
                "surface-sortie-orbit",
                "surface-sortie-generated",
                "surface-sortie-world",
                "surface-expedition",
                "spacewars-terrain",
                "spacewars-water",
                "spacewars-grip",
                "spacewars-field-build",
                "spacewars-workshop",
                "spacewars-launch",
                "spacewars-escape",
                "spacewars-escape-auto",
                "spacewars-crewed-escape",
                "spacewars-crewed-escape-auto",
                "spacewars-rendezvous",
                "spacewars-rendezvous-auto",
                "spacewars-field-rescue",
                "spacewars-field-rescue-auto",
                "spacewars-isru-rescue",
                "spacewars-isru-rescue-auto",
                "spacewars-scratch-pad",
                "spacewars-scratch-pad-auto",
                "spacewars-foundry",
                "spacewars-foundry-auto",
                "spacewars-return",
                "spacewars-tank-control",
                "spacewars-surface-blocks",
                "spacewars-surface-contour",
                "spacewars-surface-round",
                "spacewars-terrain-ai",
                "spacewars-terrain-recovery",
                "spacewars-terrain-learned-flight",
                "spacewars-terrain-jetpack",
                "spacewars-terrain-combat",
                "spacewars-terrain-duel",
                "spacewars-terrain-travel",
                "spacewars-terrain-travel-duel",
                "spacewars-terrain-arena",
                "spacewars-terrain-arena-duel"
            ]
        );
    }

    #[test]
    fn registry_rejects_unsupported_benchmarks() {
        let registration = registration("rover-lab").unwrap();
        let error = match registration.create(
            0,
            &Settings::default(),
            Viewport::new(1280.0, 720.0),
            ScenarioStartMode::Benchmark(BenchmarkConfiguration::default()),
        ) {
            Ok(_) => panic!("rover-lab should not support benchmark mode"),
            Err(error) => error,
        };
        assert_eq!(
            error,
            ScenarioCreateError::BenchmarkUnsupported { name: "rover-lab" }
        );
    }

    #[test]
    fn scenario_factories_propagate_recoverable_asset_errors() {
        let error = match MISSING_ASSET_REGISTRATION.create(
            0,
            &Settings::default(),
            Viewport::new(1280.0, 720.0),
            ScenarioStartMode::Normal,
        ) {
            Ok(_) => panic!("missing scenario asset should fail"),
            Err(error) => error,
        };
        assert_eq!(
            error,
            ScenarioCreateError::MissingAsset {
                name: "missing-test",
                asset: "test.nes".into(),
            }
        );
        assert!(error.to_string().contains("test.nes"));
    }
}
