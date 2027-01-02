//! Scenario hosting loop for the Slint client.

use std::cell::RefCell;
use std::fmt;
use std::fs::File;
use std::hint::black_box;
use std::io::{self, Write};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use engine_common::{
    Action, NativeVideoFrame, NativeVideoTiming, RenderFrame, Settings, StepResult, TickModel,
};
use engine_core::Color as CoreColor;
use slint::{
    Brush, Color as SlintColor, ComponentHandle, Model, ModelRc, SharedString, Timer, TimerMode,
    VecModel,
};

use crate::MainWindow;
pub use crate::client_scenarios::BenchmarkConfiguration;
use crate::client_scenarios::{
    self, BenchmarkCounts, BenchmarkStepMetrics, CenterPanelState, ClientScenario, ScenarioAsset,
    ScenarioCreateError, ScenarioRegistration, ScenarioStartMode,
};
#[cfg(test)]
use crate::input;
use crate::input::{ClientInput, SharedInput};
use crate::native_video::{self, NativeVideoRenderer};
use crate::nes_realtime::{
    FrameWaker, RealtimeTelemetry, RealtimeVideoConsumer, RealtimeVideoMetadata,
};
use crate::raster;
use crate::render::{self, Viewport};

#[cfg(test)]
mod chess_tests;
mod performance_overlay;
#[cfg(test)]
mod pizza_tests;
mod profiling;
pub(crate) mod remote;

pub use remote::RemoteSeatSpec;

const TIMER_INTERVAL: Duration = Duration::from_millis(16);
pub(crate) const MAX_FIXED_STEPS_PER_TICK: usize = 5;
#[cfg(test)]
const BENCHMARK_VIEWPORT: Viewport = Viewport::new(1280.0, 720.0);
static NEXT_SCENARIO_REVISION: AtomicU64 = AtomicU64::new(1);

#[derive(Clone)]
pub struct ScenarioLoopOptions {
    pub start_benchmark: bool,
    pub benchmark_configuration: BenchmarkConfiguration,
    pub controls: Option<SharedScenarioControls>,
    pub input: Option<SharedInput>,
    pub settings: Settings,
    pub asset: ScenarioAsset,
    pub remote_seats: [Option<RemoteSeatSpec>; scenario_spacewars::MAX_SPACEWARS_SEATS],
    pub remote_auto_join: bool,
}

impl Default for ScenarioLoopOptions {
    fn default() -> Self {
        Self {
            start_benchmark: false,
            benchmark_configuration: BenchmarkConfiguration::default(),
            controls: None,
            input: None,
            settings: Settings::default(),
            asset: ScenarioAsset::None,
            remote_seats: std::array::from_fn(|_| None),
            remote_auto_join: false,
        }
    }
}

pub type SharedScenarioControls = Rc<RefCell<ScenarioControls>>;

struct ChessSettingsSink(Rc<dyn Fn(engine_common::ChessSettings)>);

impl std::fmt::Debug for ChessSettingsSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ChessSettingsSink(..)")
    }
}

struct BedtimeScreenHandle(Rc<RefCell<crate::bedtime_backlight::BedtimeScreenController>>);

impl Default for BedtimeScreenHandle {
    fn default() -> Self {
        Self(Rc::new(RefCell::new(
            crate::bedtime_backlight::BedtimeScreenController::system(),
        )))
    }
}

impl std::fmt::Debug for BedtimeScreenHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("BedtimeScreenHandle(..)")
    }
}

#[derive(Debug, Default)]
pub struct ScenarioControls {
    pub(crate) stations: crate::station_controls::Link,
    pub(crate) clock_art: Option<scenario_clock::creature_art::Pack>,
    bedtime_screen: BedtimeScreenHandle,
    audio: Option<engine_common::AudioSettings>,
    request: Option<ScenarioControlRequest>,
    clock_state: Option<spacewars_control::ClockState>,
    scene_state: Option<spacewars_control::SceneState>,
    scene_mutation_asked: u64,
    scene_mutation_pending: Option<(u64, SceneMutationRequest, Instant)>,
    scene_mutation_answer: Option<(u64, Result<SceneMutationReply, SceneBrainFailure>)>,
    pizza_status: Option<PizzaStatus>,
    chess_status: Option<client_scenarios::ChessStatus>,
    nes_status: Option<crate::stations::nes::Status>,
    chess_controls: Option<client_scenarios::ChessControls>,
    chess_settings_sink: Option<ChessSettingsSink>,
    /// The number of the last activation of chess's controls asked for.
    chess_asked: u64,
    /// The last activation of chess's controls that the host has answered.
    chess_answer: Option<ChessAnswer>,
    /// What each of the Clock's activities would do now, while the Clock
    /// is paused.
    clock_activities: Vec<scenario_clock::ActivityChoice>,
    /// The number of the last Clock activity asked for.
    clock_activity_asked: u64,
}

/// What became of an activation of chess's controls: whether chess took
/// it, or play paused or another request came first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ChessAnswer {
    serial: u64,
    taken: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SceneBrainFailure {
    pub code: spacewars_control::ControlFailureCode,
    pub message: String,
}

#[derive(Debug, Clone)]
pub(crate) enum SceneMutationRequest {
    Brain(spacewars_control::SceneBrainRequest),
    Direct(spacewars_control::SceneDirectRequest),
    Clear(spacewars_control::SceneClearRequest),
    Say(spacewars_control::SceneSayRequest),
    Camera(spacewars_control::SceneCameraRequest),
    Cue(spacewars_control::SceneCueRequest),
    Sfx(spacewars_control::SceneSfxRequest),
    Caption(spacewars_control::SceneCaptionRequest),
}

impl SceneMutationRequest {
    pub(crate) fn label(&self) -> &'static str {
        match self {
            Self::Brain(_) => "scene brain swap",
            Self::Direct(_) => "scene direct",
            Self::Clear(_) => "scene clear",
            Self::Say(_) => "scene say",
            Self::Camera(_) => "scene camera",
            Self::Cue(_) => "scene cue",
            Self::Sfx(_) => "scene sfx",
            Self::Caption(_) => "scene caption",
        }
    }

    pub(crate) fn expected_scenario_revision(&self) -> Option<u64> {
        match self {
            Self::Brain(request) => request.expected_scenario_revision,
            Self::Direct(request) => request.expected_scenario_revision,
            Self::Clear(request) => request.expected_scenario_revision,
            Self::Say(request) => request.expected_scenario_revision,
            Self::Camera(request) => request.expected_scenario_revision,
            Self::Cue(request) => request.expected_scenario_revision,
            Self::Sfx(request) => request.expected_scenario_revision,
            Self::Caption(request) => request.expected_scenario_revision,
        }
    }

    pub(crate) fn timeout_ms(&self) -> Option<u64> {
        match self {
            Self::Brain(request) => request.timeout_ms,
            Self::Direct(request) => request.timeout_ms,
            Self::Clear(request) => request.timeout_ms,
            Self::Say(request) => request.timeout_ms,
            Self::Camera(request) => request.timeout_ms,
            Self::Cue(request) => request.timeout_ms,
            Self::Sfx(request) => request.timeout_ms,
            Self::Caption(request) => request.timeout_ms,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) enum SceneMutationReply {
    Brain(spacewars_control::SceneBrainResult),
    Direct(spacewars_control::SceneDirectResult),
    Clear(spacewars_control::SceneClearResult),
    Say(spacewars_control::SceneSayResult),
    Camera(spacewars_control::SceneCameraResult),
    Cue(spacewars_control::SceneCueResult),
    Sfx(spacewars_control::SceneSfxResult),
    Caption(spacewars_control::SceneCaptionResult),
}

impl SceneMutationReply {
    pub(crate) fn to_json(&self) -> Result<String, spacewars_control::ProtocolError> {
        match self {
            Self::Brain(result) => result.to_json(),
            Self::Direct(result) => result.to_json(),
            Self::Clear(result) => result.to_json(),
            Self::Say(result) => result.to_json(),
            Self::Camera(result) => result.to_json(),
            Self::Cue(result) => result.to_json(),
            Self::Sfx(result) => result.to_json(),
            Self::Caption(result) => result.to_json(),
        }
    }

    #[cfg(test)]
    fn state(&self) -> &spacewars_control::SceneState {
        match self {
            Self::Brain(result) => &result.state,
            Self::Direct(result) => &result.state,
            Self::Clear(result) => &result.state,
            Self::Say(result) => &result.state,
            Self::Camera(result) => &result.state,
            Self::Cue(result) => &result.state,
            Self::Sfx(result) => &result.state,
            Self::Caption(result) => &result.state,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ClockStagedTrigger {
    pub event: engine_common::ClockEventKind,
    pub crow_count: Option<u8>,
    pub flat_stage: bool,
    pub entry_side: Option<spacewars_control::DirectorExitSide>,
}

impl ClockStagedTrigger {
    #[cfg(test)]
    pub(crate) fn plain(event: engine_common::ClockEventKind) -> Self {
        Self {
            event,
            crow_count: None,
            flat_stage: false,
            entry_side: None,
        }
    }

    pub(crate) fn from_request(request: &spacewars_control::ClockTriggerRequest) -> Self {
        Self {
            event: request.event,
            crow_count: request.crow_count,
            flat_stage: request.flat_stage.unwrap_or(false),
            entry_side: request.entry_side,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScenarioControlRequest {
    PizzaGravity {
        revision: u64,
    },
    Pause,
    Resume,
    Restart,
    NewMatch,
    Benchmark,
    ClockBenchmark(client_scenarios::ClockBenchmarkConfig),
    ClockEvent(ClockStagedTrigger),
    ClockPresents(engine_common::ClockPresentsAction),
    ClockSettings(engine_common::ClockSettings),
    /// A Clock activity chosen while the run numbered `revision` was paused.
    ClockActivity {
        revision: u64,
        request: scenario_clock::ActivityRequest,
    },
    ZoomIn {
        player: usize,
    },
    ZoomOut {
        player: usize,
    },
    /// What a tap on `target` would do, from the control API.
    Chess {
        serial: u64,
        target: scenario_chess::Target,
    },
}

pub fn new_scenario_controls() -> SharedScenarioControls {
    Rc::new(RefCell::new(ScenarioControls::default()))
}

/// Bounded normal/benchmark Pizza status exposed by the existing `status` command.
#[derive(Debug, Clone, serde::Serialize)]
pub(crate) struct PizzaStatus {
    pub scenario_revision: u64,
    pub paused: bool,
    #[serde(flatten)]
    pub observation: scenario_pizza::PizzaObservation,
    pub ball_count: usize,
    pub population: scenario_pizza::PizzaPopulation,
    pub held_ball_id: Option<u64>,
}

impl PizzaStatus {
    fn can_trigger(&self) -> bool {
        self.paused
            && matches!(
                self.observation.event,
                scenario_pizza::PizzaEventState::Idle {
                    pending_manual: None,
                    ..
                }
            )
    }
}

impl ScenarioControls {
    pub(crate) fn pizza_status(&self) -> Option<&PizzaStatus> {
        self.pizza_status.as_ref()
    }

    pub(crate) fn nes_status(&self) -> Option<&crate::stations::nes::Status> {
        self.nes_status.as_ref()
    }

    fn publish_nes(&mut self, scenario: &HostedScenario, window: &MainWindow) {
        self.nes_status = scenario
            .inner
            .nes_runtime()
            .and_then(|runtime| runtime.station_status());
        let notice = match &self.nes_status {
            Some(s) if s.message.is_empty() && s.delay != 0 && s.frame < 120 => {
                format!("Player {}  ·  {} frames of input delay", s.player, s.delay)
            }
            Some(s) => s.message.clone(),
            None => String::new(),
        };
        if window.get_nes_notice() != notice {
            window.set_nes_notice(notice.into());
        }
    }

    pub(crate) fn chess_status(&self) -> Option<&client_scenarios::ChessStatus> {
        self.chess_status.as_ref()
    }

    pub(crate) fn chess_controls(&self) -> Option<&client_scenarios::ChessControls> {
        self.chess_controls.as_ref()
    }

    pub(crate) fn set_chess_settings_sink(
        &mut self,
        sink: impl Fn(engine_common::ChessSettings) + 'static,
    ) {
        self.chess_settings_sink = Some(ChessSettingsSink(Rc::new(sink)));
    }

    pub(crate) fn persist_chess_settings(&self, updated: engine_common::ChessSettings) {
        if let Some(sink) = &self.chess_settings_sink {
            (sink.0)(updated);
        }
    }

    fn publish_chess(&mut self, scenario: &HostedScenario, revision: u64, paused: bool) {
        self.chess_status = scenario.inner.chess_status().map(|mut status| {
            status.scenario_revision = revision;
            status.paused = paused;
            status
        });
        self.chess_controls = scenario.inner.chess_controls();
    }

    /// Asks the host to give chess `target` at its next update, as a tap on
    /// the target would, and returns the request's number. While the host
    /// has another request waiting, it asks nothing and returns `None`.
    pub(crate) fn request_chess(&mut self, target: scenario_chess::Target) -> Option<u64> {
        if self.request.is_some() {
            return None;
        }
        self.chess_asked += 1;
        self.request = Some(ScenarioControlRequest::Chess {
            serial: self.chess_asked,
            target,
        });
        Some(self.chess_asked)
    }

    /// Whether chess took the activation numbered `serial`, once the host
    /// has answered it.
    pub(crate) fn chess_answer(&self, serial: u64) -> Option<bool> {
        self.chess_answer
            .filter(|answer| answer.serial == serial)
            .map(|answer| answer.taken)
    }

    /// Withdraws the activation numbered `serial` while it waits for the
    /// host, so that chess never takes it.
    pub(crate) fn withdraw_chess(&mut self, serial: u64) {
        if matches!(
            self.request,
            Some(ScenarioControlRequest::Chess { serial: waiting, .. }) if waiting == serial
        ) {
            self.request = None;
        }
    }

    /// Answers an activation of chess's controls that is still waiting: chess
    /// will not take it.
    fn drop_chess_request(&mut self) {
        if let Some(ScenarioControlRequest::Chess { serial, .. }) = self.request {
            self.chess_answer = Some(ChessAnswer {
                serial,
                taken: false,
            });
        }
    }

    /// Puts `request` in place of any request waiting.
    fn replace_request(&mut self, request: ScenarioControlRequest) {
        self.drop_chess_request();
        self.request = Some(request);
    }

    /// Every activity and what it would do now, as the paused Clock last
    /// said, or none while it runs.
    pub(crate) fn clock_activities(&self) -> &[scenario_clock::ActivityChoice] {
        &self.clock_activities
    }

    /// What `activity` would do now, as the paused Clock last said.
    pub(crate) fn clock_activity_outlook(
        &self,
        activity: scenario_clock::ClockActivity,
    ) -> Option<scenario_clock::ActivityOutlook> {
        self.clock_activities
            .iter()
            .find(|choice| choice.activity == activity)
            .map(|choice| choice.outlook)
    }

    /// Asks the paused Clock to make `activity`'s choice at the host's next
    /// update, as its outlook shows it now. A choice shown refused is asked
    /// too, so that the Clock says why and keeps its record. It asks nothing
    /// while another request waits.
    pub(crate) fn request_clock_activity(
        &mut self,
        activity: scenario_clock::ClockActivity,
    ) -> bool {
        let Some(state) = self.clock_state.as_ref() else {
            return false;
        };
        if self.request.is_some() || !state.paused {
            return false;
        }
        let expected = match self.clock_activity_outlook(activity) {
            Some(scenario_clock::ActivityOutlook::Ready(outcome)) => Some(outcome),
            Some(scenario_clock::ActivityOutlook::Refused(_)) => None,
            None => return false,
        };
        let revision = state.scenario_revision;
        self.request = Some(ScenarioControlRequest::ClockActivity {
            revision,
            request: self.next_clock_activity(activity, expected),
        });
        true
    }

    fn next_clock_activity(
        &mut self,
        activity: scenario_clock::ClockActivity,
        expected: Option<scenario_clock::ActivityOutcome>,
    ) -> scenario_clock::ActivityRequest {
        self.clock_activity_asked += 1;
        scenario_clock::ActivityRequest {
            serial: self.clock_activity_asked,
            activity,
            expected,
        }
    }

    pub(crate) fn request_pizza_gravity(&mut self) -> bool {
        let Some(status) = self.pizza_status.as_ref() else {
            return false;
        };
        if self.request.is_some() || !status.can_trigger() {
            return false;
        }
        self.request = Some(ScenarioControlRequest::PizzaGravity {
            revision: status.scenario_revision,
        });
        true
    }

    fn publish_pizza_status(
        &mut self,
        scenario: &HostedScenario,
        revision: u64,
        paused: bool,
        window: &MainWindow,
    ) {
        self.pizza_status = scenario.inner.pizza_status().map(|mut status| {
            status.scenario_revision = revision;
            status.paused = paused;
            status
        });
        window.set_pizza_event_available(self.pizza_status.as_ref().is_some_and(|s| {
            !matches!(
                s.observation.event,
                scenario_pizza::PizzaEventState::Disabled
            )
        }));
        window.set_pizza_event_can_trigger(
            self.request.is_none()
                && self
                    .pizza_status
                    .as_ref()
                    .is_some_and(PizzaStatus::can_trigger),
        );
        window.set_pizza_event_status(
            if self.pizza_status.as_ref().is_some_and(|s| {
                matches!(
                    s.observation.event,
                    scenario_pizza::PizzaEventState::Active { .. }
                )
            }) {
                "Gravity active · Resume to continue"
            } else {
                "Starts in this world · Grabbing and flinging stay available"
            }
            .into(),
        );
    }

    pub fn request_clock_benchmark(
        &mut self,
        fixture: client_scenarios::ClockBenchmarkConfig,
    ) -> bool {
        if self.request.is_some() || self.clock_state.is_none() {
            return false;
        }
        self.request = Some(ScenarioControlRequest::ClockBenchmark(fixture));
        true
    }

    pub fn set_audio_settings(&mut self, settings: engine_common::AudioSettings) {
        self.audio = Some(settings.normalized());
    }
    pub fn clock_state(&self) -> Option<spacewars_control::ClockState> {
        self.clock_state.clone().map(|mut state| {
            state.trigger_pending = matches!(
                self.request,
                Some(
                    ScenarioControlRequest::ClockEvent(_)
                        | ScenarioControlRequest::ClockActivity { .. }
                )
            );
            state.can_trigger &= self.request.is_none();
            state.presents_pending =
                matches!(self.request, Some(ScenarioControlRequest::ClockPresents(_)));
            state.settings_pending =
                matches!(self.request, Some(ScenarioControlRequest::ClockSettings(_)));
            state
        })
    }

    #[cfg(test)]
    pub fn request_clock_event(&mut self, event: engine_common::ClockEventKind) -> bool {
        self.request_clock_trigger(ClockStagedTrigger::plain(event))
    }

    pub(crate) fn request_clock_trigger(&mut self, trigger: ClockStagedTrigger) -> bool {
        let event = trigger.event;
        if !self.clock_state().is_some_and(|state| {
            let co_staged_ok = match event {
                engine_common::ClockEventKind::Crow | engine_common::ClockEventKind::Spider => {
                    !state.paused && self.request.is_none()
                }
                engine_common::ClockEventKind::Duck => {
                    !state.paused
                        && self.request.is_none()
                        && matches!(state.lifecycle.as_str(), "idle" | "cooldown")
                        && state.event_kind.is_none()
                }
                _ => state.can_trigger,
            };
            co_staged_ok
                && state.events.iter().any(|entry| {
                    entry.kind == event
                        && !entry.blocked_by_duck
                        && entry.blocked_by_arena.is_none()
                        && !entry.blocked_by_tanks
                        && !entry.blocked_by_crow
                        && !entry.blocked_by_spider
                        && !entry.blocked_by_chess
                        && !entry.blocked_by_life
                        && !entry.blocked_by_sheep
                        && !entry.blocked_by_unknown_time
                })
        }) {
            return false;
        }
        self.request = Some(ScenarioControlRequest::ClockEvent(trigger));
        true
    }

    pub fn request_clock_presents(&mut self, action: engine_common::ClockPresentsAction) -> bool {
        if self.request.is_some()
            || !self.clock_state.as_ref().is_some_and(|state| {
                !state.paused
                    && state.life.is_none()
                    && (action == engine_common::ClockPresentsAction::Decay
                        || (action == engine_common::ClockPresentsAction::Unwrap
                            && state.presents.as_ref().is_some_and(|p| p.total > 0))
                        || state.presents_blocked_by_arena.is_none())
            })
        {
            return false;
        }
        self.request = Some(ScenarioControlRequest::ClockPresents(action));
        true
    }

    pub fn clock_controls_pending(&self) -> bool {
        matches!(
            self.request,
            Some(
                ScenarioControlRequest::ClockSettings(_)
                    | ScenarioControlRequest::ClockActivity { .. }
            )
        )
    }

    pub fn request_clock_settings(&mut self, settings: engine_common::ClockSettings) -> bool {
        if self.request.is_some() || !self.clock_state.as_ref().is_some_and(|state| state.paused) {
            return false;
        }
        self.request = Some(ScenarioControlRequest::ClockSettings(settings));
        true
    }

    fn publish_clock_state(&mut self, scenario: &HostedScenario, revision: u64, paused: bool) {
        // The activities are chosen only while the Clock is paused, and a
        // look at them changes nothing.
        self.clock_activities = if paused {
            scenario.inner.clock_activities()
        } else {
            Vec::new()
        };
        self.clock_state = scenario.inner.clock_state().map(|mut state| {
            state.scenario_revision = revision;
            state.paused = paused;
            state.can_trigger &= !paused;
            state
        });
    }

    pub fn scene_state(&self) -> Option<spacewars_control::SceneState> {
        self.scene_state.clone()
    }

    fn publish_scene_state(&mut self, scenario: &HostedScenario, revision: u64, paused: bool) {
        self.scene_state = Some(scenario.scene_state_snapshot(revision, paused));
    }

    pub(crate) fn request_scene_mutation(
        &mut self,
        request: SceneMutationRequest,
        deadline: Instant,
    ) -> Option<u64> {
        if self.scene_mutation_pending.is_some() {
            return None;
        }
        self.scene_mutation_asked += 1;
        let serial = self.scene_mutation_asked;
        self.scene_mutation_pending = Some((serial, request, deadline));
        Some(serial)
    }

    pub(crate) fn take_scene_mutation(&mut self) -> Option<(u64, SceneMutationRequest, Instant)> {
        self.scene_mutation_pending.take()
    }

    pub(crate) fn answer_scene_mutation(
        &mut self,
        serial: u64,
        result: Result<SceneMutationReply, SceneBrainFailure>,
    ) {
        self.scene_mutation_answer = Some((serial, result));
    }

    pub(crate) fn take_scene_mutation_answer(
        &mut self,
        serial: u64,
    ) -> Option<Result<SceneMutationReply, SceneBrainFailure>> {
        if self
            .scene_mutation_answer
            .as_ref()
            .is_some_and(|(answered, _)| *answered == serial)
        {
            self.scene_mutation_answer.take().map(|(_, result)| result)
        } else {
            None
        }
    }

    pub(crate) fn withdraw_scene_mutation(&mut self, serial: u64) {
        if self
            .scene_mutation_pending
            .as_ref()
            .is_some_and(|(waiting, _, _)| *waiting == serial)
        {
            self.scene_mutation_pending = None;
        }
    }

    #[cfg(test)]
    pub(crate) fn set_scene_state_for_test(&mut self, state: spacewars_control::SceneState) {
        self.scene_state = Some(state);
    }

    #[cfg(test)]
    pub(crate) fn answer_pending_scene_mutation_for_test(
        &mut self,
        reply: impl FnOnce(SceneMutationRequest) -> Result<SceneMutationReply, SceneBrainFailure>,
    ) -> bool {
        let Some((serial, request, _)) = self.scene_mutation_pending.take() else {
            return false;
        };
        let result = reply(request);
        if let Ok(ok) = &result {
            self.scene_state = Some(ok.state().clone());
        }
        self.scene_mutation_answer = Some((serial, result));
        true
    }

    pub fn request_pause(&mut self) {
        self.replace_request(ScenarioControlRequest::Pause);
    }

    pub fn request_resume(&mut self) {
        self.replace_request(ScenarioControlRequest::Resume);
    }

    pub fn request_restart(&mut self) {
        self.replace_request(ScenarioControlRequest::Restart);
    }

    pub fn request_new_match(&mut self) {
        self.replace_request(ScenarioControlRequest::NewMatch);
    }

    pub fn request_benchmark(&mut self) {
        self.replace_request(ScenarioControlRequest::Benchmark);
    }

    pub fn request_zoom_in(&mut self, player: usize) {
        self.replace_request(ScenarioControlRequest::ZoomIn { player });
    }

    pub fn request_zoom_out(&mut self, player: usize) {
        self.replace_request(ScenarioControlRequest::ZoomOut { player });
    }

    pub(crate) fn sync_bedtime(
        &self,
        window: &MainWindow,
        state: Option<client_scenarios::ClockBedtimeDisplayState>,
        overlay_or_menu_open: bool,
        keep_awake_dim: bool,
    ) {
        let mut controller = self.bedtime_screen.0.borrow_mut();
        let asleep = match state {
            Some(bedtime) => controller.sync(
                bedtime.mode,
                bedtime.active,
                overlay_or_menu_open,
                keep_awake_dim || bedtime.player_active,
                Instant::now(),
            ),
            None => {
                controller.wake_full();
                false
            }
        };
        if window.get_clock_bedtime_asleep() != asleep {
            window.set_clock_bedtime_asleep(asleep);
        }
    }

    pub(crate) fn wake_bedtime_for_peek(&self, window: &MainWindow) -> bool {
        let woke = self
            .bedtime_screen
            .0
            .borrow_mut()
            .wake_for_peek(Instant::now());
        if woke && window.get_clock_bedtime_asleep() {
            window.set_clock_bedtime_asleep(false);
        }
        woke
    }

    pub(crate) fn wake_bedtime_for_activity(&self, window: &MainWindow) {
        self.bedtime_screen
            .0
            .borrow_mut()
            .wake_for_activity(Instant::now());
        if window.get_clock_bedtime_asleep() {
            window.set_clock_bedtime_asleep(false);
        }
    }

    pub(crate) fn wake_bedtime_full(&self, window: &MainWindow) {
        self.bedtime_screen.0.borrow_mut().wake_full();
        if window.get_clock_bedtime_asleep() {
            window.set_clock_bedtime_asleep(false);
        }
    }

    pub fn clear(&mut self) {
        self.drop_chess_request();
        if let Some((serial, request, _)) = self.scene_mutation_pending.take() {
            self.scene_mutation_answer = Some((
                serial,
                Err(SceneBrainFailure {
                    code: spacewars_control::ControlFailureCode::ControlUnavailable,
                    message: format!("scenario stopped before {} ran", request.label()),
                }),
            ));
        }
        self.request = None;
        self.scene_state = None;
        self.clock_activities.clear();
        self.pizza_status = None;
        self.chess_status = None;
        self.nes_status = None;
        self.chess_controls = None;
    }

    fn take_request(&mut self) -> Option<ScenarioControlRequest> {
        self.request.take()
    }
}

/// Chess's side of the host, for the control API's tests, which have no
/// host loop.
#[cfg(test)]
impl ScenarioControls {
    /// Publishes what `state` offers, as the host does after each update.
    pub(crate) fn offer_chess(&mut self, state: &scenario_chess::ChessState) {
        self.chess_controls = Some(client_scenarios::ChessControls::of(state));
    }

    /// Answers the activation of chess's controls that waits, as the host's
    /// next update would, and returns its target.
    pub(crate) fn answer_chess(&mut self, taken: bool) -> Option<scenario_chess::Target> {
        let Some(ScenarioControlRequest::Chess { serial, target }) = self.request else {
            return None;
        };
        self.request = None;
        self.chess_answer = Some(ChessAnswer { serial, taken });
        Some(target)
    }
}

#[derive(Debug, Clone)]
pub struct BenchmarkOptions {
    pub scenario: String,
    pub seed: u64,
    pub seconds: u64,
    pub warmup_seconds: u64,
    pub viewport: Viewport,
    pub report_path: Option<PathBuf>,
    pub configuration: BenchmarkConfiguration,
    pub settings: Settings,
}

pub enum HostError {
    UnknownScenario {
        name: String,
    },
    BenchmarkUnsupported {
        name: String,
    },
    ScenarioCreation {
        name: String,
        source: ScenarioCreateError,
    },
    Presentation {
        name: String,
        detail: String,
    },
}

impl fmt::Debug for HostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl fmt::Display for HostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HostError::UnknownScenario { name } => {
                write!(
                    f,
                    "unknown scenario {name:?}; available scenarios: {}",
                    scenario_names().join(", ")
                )
            }
            HostError::BenchmarkUnsupported { name } => {
                write!(f, "scenario {name:?} does not support benchmark mode")
            }
            HostError::ScenarioCreation { name, source } => {
                write!(f, "could not start scenario {name:?}: {source}")
            }
            HostError::Presentation { name, detail } => {
                write!(f, "could not present scenario {name:?}: {detail}")
            }
        }
    }
}

impl std::error::Error for HostError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::ScenarioCreation { source, .. } => Some(source),
            _ => None,
        }
    }
}

pub fn validate_scenario(name: &str) -> Result<(), HostError> {
    if is_known_scenario(name) {
        Ok(())
    } else {
        Err(HostError::UnknownScenario { name: name.into() })
    }
}

pub fn scenario_names() -> Vec<&'static str> {
    client_scenarios::registrations()
        .iter()
        .map(|registration| registration.id)
        .collect()
}

pub fn is_known_scenario(name: &str) -> bool {
    client_scenarios::registration(name).is_some()
}

pub fn scenario_registration(name: &str) -> Option<&'static ScenarioRegistration> {
    client_scenarios::registration(name)
}

pub fn start_debug_render_loop(window: &MainWindow, stress_triangles: usize) -> Timer {
    set_center_panel(window, None);
    window.set_scenario_pointer_enabled(false);

    let timer = Timer::default();
    let weak_window = window.as_weak();
    let start = Instant::now();
    let mut frame_count = 0_u64;
    let mut performance = PerformanceStats::new(TickModel::Variable, start);
    window.set_performance_overlay_text(performance.overlay_text(false, false).into());
    window.set_performance_overlay_details("".into());
    let mut raster_renderer = raster::RasterRenderer::new();

    timer.start(TimerMode::Repeated, TIMER_INTERVAL, move || {
        let Some(window) = weak_window.upgrade() else {
            return;
        };

        let convert_start = Instant::now();
        let frame = render::debug_frame(start.elapsed(), stress_triangles);
        let scene_item_count = present_frame(&window, frame, &mut raster_renderer);
        if performance.record_frame(Instant::now(), 1, 0) {
            window.set_performance_overlay_text(performance.overlay_text(false, false).into());
            performance.publish_overlay_details(&window, false, false, false);
        }

        frame_count += 1;
        if frame_count % 120 == 0 {
            tracing::info!(
                stress_triangles,
                scene_item_count,
                convert_ms = convert_start.elapsed().as_secs_f64() * 1000.0,
                "debug render frame presented."
            );
        }
    });

    timer
}

struct RealtimeNativeVideoPresenter {
    consumer: RealtimeVideoConsumer,
    renderer: NativeVideoRenderer,
    pixels: Vec<u8>,
    pending_error: Option<String>,
}

impl RealtimeNativeVideoPresenter {
    fn new(consumer: RealtimeVideoConsumer) -> Self {
        let pixel_count = consumer.descriptor().pixel_count();
        Self {
            consumer,
            renderer: NativeVideoRenderer::new(),
            pixels: vec![0; pixel_count],
            pending_error: None,
        }
    }

    fn present_latest(&mut self, window: &MainWindow) -> Result<Option<u64>, String> {
        let Some(metadata) = self
            .consumer
            .try_copy_latest(&mut self.pixels)
            .map_err(|error| error.to_string())?
        else {
            return Ok(None);
        };
        let descriptor = self.consumer.descriptor();
        let frame = NativeVideoFrame {
            width: descriptor.width,
            height: descriptor.height,
            visible_crop: descriptor.visible_crop,
            pixel_format: descriptor.pixel_format,
            frame_id: metadata.frame_id,
            pixels: &self.pixels,
            palette_rgb565: descriptor.palette_rgb565.as_ref(),
            timing: Some(NativeVideoTiming {
                emulated_ticks: metadata.emulated_ticks,
                input_sequence_id: metadata.input_sequence_id,
            }),
        };
        let frame_id = present_native_video(window, frame, &mut self.renderer)
            .map_err(|error| error.to_string())?;
        self.consumer.mark_submitted(frame_id);
        trace_realtime_frame(metadata);
        Ok(Some(frame_id))
    }

    fn present_or_record_error(&mut self, window: &MainWindow) {
        if let Err(error) = self.present_latest(window) {
            self.pending_error = Some(error);
        }
    }

    fn take_error(&mut self) -> Option<String> {
        self.pending_error.take()
    }
}

fn trace_realtime_frame(metadata: RealtimeVideoMetadata) {
    tracing::trace!(
        generation = metadata.generation,
        frame_id = metadata.frame_id,
        input_sequence_id = metadata.input_sequence_id,
        input_observed_us = metadata.input_observed_at.as_micros(),
        worker_sampled_us = metadata.worker_sampled_at.as_micros(),
        frame_completed_us = metadata.frame_completed_at.as_micros(),
        frame_published_us = metadata.frame_published_at.as_micros(),
        "consumed realtime native video frame."
    );
}

fn trace_realtime_telemetry(telemetry: RealtimeTelemetry) {
    if telemetry.displayed_loop_iterations == 0
        || !telemetry.displayed_loop_iterations.is_multiple_of(120)
    {
        return;
    }
    tracing::debug!(
        emulated_frames = telemetry.emulated_frames,
        produced_video_frames = telemetry.produced_video_frames,
        consumed_video_frames = telemetry.consumed_video_frames,
        submitted_video_frames = telemetry.submitted_video_frames,
        displayed_loop_iterations = telemetry.displayed_loop_iterations,
        coalesced_video_frames = telemetry.coalesced_video_frames,
        duplicate_video_polls = telemetry.duplicate_video_polls,
        wake_requests = telemetry.wake_requests,
        coalesced_wake_requests = telemetry.coalesced_wake_requests,
        catch_up_rebases = telemetry.catch_up_rebases,
        produced_audio_samples = telemetry.produced_audio_samples,
        audio_available = telemetry.audio_available,
        audio_active = telemetry.audio_active,
        audio_primed = telemetry.audio_primed,
        audio_muted = telemetry.audio_muted,
        audio_queue_depth_samples = telemetry.audio_queue_depth_samples,
        audio_target_depth_samples = telemetry.audio_target_depth_samples,
        audio_capacity_samples = telemetry.audio_capacity_samples,
        audio_high_water_samples = telemetry.audio_high_water_samples,
        consumed_audio_samples = telemetry.consumed_audio_samples,
        audio_underrun_samples = telemetry.audio_underrun_samples,
        audio_overflow_samples = telemetry.audio_overflow_samples,
        audio_callback_count = telemetry.audio_callback_count,
        audio_device_errors = telemetry.audio_device_errors,
        last_produced_frame_id = telemetry.last_produced_frame_id,
        last_submitted_frame_id = telemetry.last_submitted_frame_id,
        "NES realtime telemetry."
    );
}

fn native_video_waker(window: &MainWindow) -> FrameWaker {
    let weak_window = window.as_weak();
    std::sync::Arc::new(move || {
        if let Err(error) =
            weak_window.upgrade_in_event_loop(|window| window.invoke_native_video_ready())
        {
            tracing::debug!(%error, "could not queue native-video wakeup.");
        }
    })
}

fn replace_realtime_presenter(
    window: &MainWindow,
    presenter: &Rc<RefCell<Option<RealtimeNativeVideoPresenter>>>,
    consumer: Option<RealtimeVideoConsumer>,
) -> Result<bool, String> {
    *presenter.borrow_mut() = None;
    let Some(consumer) = consumer else {
        return Ok(false);
    };

    let mut next = RealtimeNativeVideoPresenter::new(consumer.clone());
    if next.present_latest(window)?.is_none() {
        return Err("realtime scenario did not publish its initial native frame".into());
    }
    *presenter.borrow_mut() = Some(next);
    consumer.set_waker(native_video_waker(window));
    Ok(true)
}

pub fn start_scenario_loop(
    window: &MainWindow,
    scenario: &str,
    seed: u64,
    options: ScenarioLoopOptions,
) -> Result<Timer, HostError> {
    crate::camera_probe::end_session();
    crate::gpu_scene::end_session();
    let ScenarioLoopOptions {
        start_benchmark,
        benchmark_configuration,
        controls,
        input,
        mut settings,
        asset,
        remote_seats,
        remote_auto_join,
    } = options;
    let scenario_name = scenario.to_string();
    let mut seed = seed;
    let initial_viewport = Viewport::from_window(window.window());
    let art_trial = scenario_name == "clock" && window.get_art_trial();
    let start_mode = if start_benchmark {
        ScenarioStartMode::Benchmark(benchmark_configuration)
    } else if art_trial {
        // The studio chooses the first activity. Like a probe, it needs a
        // fresh scene even on mornings when Clock would restore presents.
        ScenarioStartMode::Normal
    } else {
        ScenarioStartMode::Live
    };
    if matches!(scenario_name.as_str(), "spacewars" | "spacewars-classic") {
        let active_seats = if scenario_name == "spacewars" {
            settings.spacewars.active_seat_count()
        } else {
            2
        };
        for (seat, remote) in remote_seats.iter().enumerate().take(active_seats) {
            if let Some(spec) = remote {
                settings.spacewars.set_controller(
                    seat,
                    spec.bot
                        .unwrap_or(engine_common::SpacewarsController::Human),
                );
            }
        }
    }
    // Linked NES sessions use Stations' lockstep/rollback input protocol and must
    // run a manual, brain-free cartridge core regardless of saved AI settings or
    // ambient `SPACEWARS_NES_BRAIN` overrides.
    let linked_nes = window.get_nes_linked() && scenario_name == "nes";
    let launch_settings = effective_nes_launch_settings(&settings, linked_nes);
    let mut scenario = if linked_nes {
        let _guard = crate::creature_brain_host::AmbientBrainEnvGuard::disable_for_linked_nes();
        HostedScenario::new_with_asset(
            &scenario_name,
            seed,
            &launch_settings,
            initial_viewport,
            start_mode,
            &asset,
        )?
    } else {
        HostedScenario::new_with_asset(
            &scenario_name,
            seed,
            &launch_settings,
            initial_viewport,
            start_mode,
            &asset,
        )?
    };
    scenario.set_viewport(initial_viewport);
    crate::gpu_scene::start_session(window, scenario.registration().capabilities.native_video)
        .map_err(|detail| HostError::Presentation {
            name: scenario_name.clone(),
            detail,
        })?;
    let tick_model = scenario.tick_model();
    let fixed_dt = fixed_step_duration(tick_model);
    let input = input.unwrap_or_else(|| Rc::new(RefCell::new(ClientInput::default())));
    {
        let mut input = input.borrow_mut();
        input.clear();
        input.reset_spacewars_controls();
    }
    let controls = controls.unwrap_or_else(new_scenario_controls);
    // A new art trial starts in an empty Clock. Make the same numbered
    // choice used by a paused studio before publishing the first frame.
    if art_trial {
        let request = controls.borrow_mut().next_clock_activity(
            crate::clock_art::visit(window),
            Some(scenario_clock::ActivityOutcome::Start),
        );
        let result = scenario.inner.clock_activity(request);
        if !matches!(result, Some(scenario_clock::ActivityResult::Accepted(_))) {
            return Err(HostError::Presentation {
                name: scenario_name,
                detail: result
                    .and_then(|result| result.refusal_text())
                    .unwrap_or("Could not start the art trial")
                    .into(),
            });
        }
    }
    scenario
        .inner
        .bind_stations(controls.borrow().stations.clone());
    window.set_remote_guest_active(scenario_name == "remote");
    window.set_remote_notice("".into());
    let mut remote_host = remote::RemoteHostBridge::new(
        &mut scenario,
        &scenario_name,
        &settings,
        remote_seats,
        remote_auto_join,
        controls.borrow().stations.clone(),
        Rc::clone(&input),
    );
    window.set_nes_notice("".into());
    if window.get_nes_linked()
        && let ScenarioAsset::NesRom(rom) = &asset
        && let Some(runtime) = scenario.inner.nes_runtime()
    {
        let connection = window.get_nes_connection().parse().unwrap_or(0);
        let stations = controls.borrow().stations.clone();
        let game = stations
            .0
            .borrow()
            .as_ref()
            .ok_or_else(|| "Station disconnected".to_owned())
            .and_then(|worker| worker.play_nes(connection, rom.image.identity()));
        runtime.connect(game);
    }
    window.set_nes_linked(false);
    let mut scoreboard = crate::scoreboard::Scoreboard::default();
    window.set_scoreboard_visible(false);

    let timer = Timer::default();
    let weak_window = window.as_weak();
    let mut last_tick = Instant::now();
    let mut accumulator = Duration::ZERO;
    let mut paused = false;
    let mut benchmark_active = start_benchmark;
    let mut scenario_revision = next_scenario_revision();
    window.set_scenario_instance(scenario_revision.to_string().into());
    controls
        .borrow_mut()
        .publish_clock_state(&scenario, scenario_revision, paused);
    controls
        .borrow_mut()
        .publish_scene_state(&scenario, scenario_revision, paused);
    controls
        .borrow_mut()
        .publish_pizza_status(&scenario, scenario_revision, paused, window);
    controls
        .borrow_mut()
        .publish_chess(&scenario, scenario_revision, paused);
    if scenario_name == "clock" {
        crate::clock_controls::publish_settings(window, settings.clock);
        crate::clock_menu::publish_activities(window, controls.borrow().clock_activities());
        crate::clock_menu::reset(window, crate::clock_menu::Menu::Pause);
        crate::clock_menu::forget_settings(window);
    }
    window.set_clock_controls_pending(false);
    let mut performance = PerformanceStats::new(tick_model, last_tick);
    let initial_game_over = scenario.is_game_over();
    window.set_performance_overlay_text(performance.overlay_text(false, initial_game_over).into());
    window.set_performance_overlay_details("".into());
    let input_diagnostics = input.borrow().runtime_diagnostics_text();
    window.set_runtime_diagnostics(SharedString::from(runtime_diagnostics_text(
        &scenario_name,
        scenario_revision,
        paused,
        initial_game_over,
        benchmark_active,
        &performance,
        &input_diagnostics,
    )));
    let mut raster_renderer = raster::RasterRenderer::new();
    let mut native_video_renderer = NativeVideoRenderer::new();
    let mut presented_native_frame_id = None;
    let realtime_presenter: Rc<RefCell<Option<RealtimeNativeVideoPresenter>>> =
        Rc::new(RefCell::new(None));
    {
        let weak_window = window.as_weak();
        let callback_presenter = Rc::clone(&realtime_presenter);
        window.on_native_video_ready(move || {
            let Some(window) = weak_window.upgrade() else {
                return;
            };
            if let Some(presenter) = callback_presenter.borrow_mut().as_mut() {
                presenter.present_or_record_error(&window);
            }
        });
    }
    let art_controls = Rc::clone(&controls);
    let render_live = move |scenario: &HostedScenario, viewport| {
        let transform = scenario.live_camera_transform();
        let apply_fn = transform.as_ref().map(|t| {
            move |pane_idx: usize, base: engine_common::Camera2, pane: Viewport| {
                t.apply(pane_idx, base, pane)
            }
        });
        let override_ref: Option<&crate::client_scenarios::CameraOverrideFn<'_>> = apply_fn
            .as_ref()
            .map(|f| f as &crate::client_scenarios::CameraOverrideFn<'_>);
        if scenario.registration().id == "clock"
            && let Some(pack) = &art_controls.borrow().clock_art
        {
            return pack.draw_frame(|| scenario.render_frames_with_camera(viewport, override_ref));
        }
        scenario.render_frames_with_camera(viewport, override_ref)
    };
    let initial_frames = render_live(&scenario, initial_viewport);
    window.set_compact_hud_visible(
        scenario.frame_layout() == render::FrameLayout::PlayerViewsWithMinimaps,
    );
    let mut input_projections =
        render::frame_projections(&initial_frames, initial_viewport, scenario.frame_layout());
    let mut projection_viewport = initial_viewport;
    window.set_scenario_pointer_enabled(scenario.registration().capabilities.pointer_input);
    window.set_scenario_error_text(SharedString::from(""));

    // Synchronize Bedtime backlight state before presenting the first frame so
    // direct startup in Screen off never flashes full brightness (#1283).
    let initial_overlay_open = window.get_launcher_visible()
        || window.get_ingame_menu_visible()
        || window.get_game_over_visible()
        || window.get_install_fenced()
        || window.get_updates_visible()
        || window.get_art_visible()
        || window.get_touch_test_visible();
    let initial_keep_awake_dim = !window.get_updates_notice().is_empty() || window.get_art_trial();
    let initial_bedtime_state = (scenario_name == "clock")
        .then(|| scenario.inner.clock_bedtime_state())
        .flatten();
    controls.borrow().sync_bedtime(
        window,
        initial_bedtime_state,
        initial_overlay_open,
        initial_keep_awake_dim,
    );

    let has_realtime_presentation = replace_realtime_presenter(
        window,
        &realtime_presenter,
        scenario.realtime_video_consumer(),
    )
    .map_err(|detail| HostError::Presentation {
        name: scenario_name.clone(),
        detail,
    })?;
    if has_realtime_presentation {
        input_projections.clear();
        scenario.set_realtime_paused(false);
    } else if let Some(frame) = scenario.native_video_frame() {
        let frame_id =
            present_native_video(window, frame, &mut native_video_renderer).map_err(|error| {
                HostError::Presentation {
                    name: scenario_name.clone(),
                    detail: error.to_string(),
                }
            })?;
        presented_native_frame_id = Some(frame_id);
    } else {
        present_and_recycle_frames(
            window,
            initial_frames,
            scenario.frame_layout(),
            &mut raster_renderer,
            |frames| scenario.recycle_frames(frames),
        );
    }

    if benchmark_active {
        tracing::info!(scenario = scenario_name, seed, "started visual benchmark.");
    }

    let mut last_realtime_emulated_frames = 0;
    let mut last_realtime_submitted_frames = 0;
    let mut last_worker_updates = 0;
    let mut presented_worker_frame = None;
    let mut last_diagnostics_revision = input.borrow().runtime_diagnostics_revision();
    let mut last_diagnostics_scenario_revision = scenario_revision;
    let mut last_diagnostics_paused = paused;
    let mut last_diagnostics_game_over = initial_game_over;
    let mut last_diagnostics_benchmark_active = benchmark_active;
    let mut last_remote_guests = false;
    let mut last_remote_seat_buttons = [0u16; scenario_spacewars::MAX_SPACEWARS_SEATS];
    timer.start(TimerMode::Repeated, TIMER_INTERVAL, move || {
        let Some(window) = weak_window.upgrade() else {
            return;
        };
        if window.get_launcher_visible() {
            scenario.release_stage_audio_device();
            if window.get_film_caption_visible() {
                window.set_film_caption_visible(false);
                window.set_film_caption_text(SharedString::default());
            }
            controls.borrow().wake_bedtime_full(&window);
            return;
        }

        let _host_trace = crate::frame_trace::Scope::new(crate::frame_trace::Stage::HostTick);
        let now = Instant::now();
        let elapsed = now.saturating_duration_since(last_tick);
        last_tick = now;
        if window.get_install_fenced() {
            input.borrow_mut().clear();
            controls.borrow_mut().clear();
            controls.borrow().wake_bedtime_full(&window);
            accumulator = Duration::ZERO;
            return;
        }
        if let Some(audio) = controls.borrow().audio
            && settings.audio != audio
        {
            settings.audio = audio;
            scenario.set_audio_settings(audio);
        }
        if let Some(error) = realtime_presenter
            .borrow_mut()
            .as_mut()
            .and_then(RealtimeNativeVideoPresenter::take_error)
        {
            paused = true;
            accumulator = Duration::ZERO;
            input.borrow_mut().clear();
            scenario.set_realtime_paused(true);
            window.set_scenario_error_text(SharedString::from(format!(
                "Video presentation stopped: {error}. Restart or return to the launcher."
            )));
        }
        let viewport = Viewport::from_window(window.window());
        scenario.set_viewport(viewport);
        if viewport != projection_viewport {
            scenario.refresh_live_camera_viewport(viewport);
            let projection_frames = render_live(&scenario, viewport);
            input_projections =
                render::frame_projections(&projection_frames, viewport, scenario.frame_layout());
            projection_viewport = viewport;
        }

        let mut input = input.borrow_mut();
        if let Some(reason) = scenario.inner.remote_guest_ended() {
            drop(input);
            window.set_remote_notice(reason.into());
            window.invoke_ingame_return_launcher();
            return;
        }
        remote_host.sync_and_poll(
            &mut scenario,
            &mut paused,
            &mut accumulator,
            &mut input,
            &window,
        );
        let step_started = Instant::now();
        let step_trace = crate::frame_trace::Scope::new(crate::frame_trace::Stage::HostStep);
        let step_result = step_scenario(
            &mut scenario,
            &scenario_name,
            seed,
            tick_model,
            fixed_dt,
            elapsed,
            &mut accumulator,
            &mut input,
            &mut controls.borrow_mut(),
            &mut paused,
            &mut benchmark_active,
            window.get_ingame_controls_visible(),
            &settings,
            viewport,
            &input_projections,
        );
        let step_cpu = step_started.elapsed();
        drop(step_trace);
        if step_result.return_to_launcher {
            // The launcher callback clears shared input; release the loop's
            // borrow before re-entering UI code (e.g. the keyboard Q shortcut).
            drop(input);
            window.invoke_ingame_return_launcher();
            return;
        }
        if let Some(visible) = step_result.ingame_controls_visible {
            window.set_ingame_controls_visible(visible);
        }
        if let Some(error_text) = step_result.scenario_error_text {
            window.set_scenario_error_text(SharedString::from(error_text));
        }
        if step_result.scenario_replaced {
            // A trial belongs to one visit. Restart and benchmark replace
            // the scenario without returning through the launcher.
            if window.get_art_trial() {
                window.invoke_art_end_trial();
            }
            if let Some(new_seed) = step_result.new_seed {
                seed = new_seed;
                window.set_launcher_seed_text(SharedString::from(seed.to_string()));
                window.invoke_match_world_changed();
            }
            scenario.inner.bind_stations(controls.borrow().stations.clone());
            remote_host.apply_to_scenario(&mut scenario, &mut input);
            scenario_revision = next_scenario_revision();
            window.set_scenario_instance(scenario_revision.to_string().into());
            performance = PerformanceStats::new(tick_model, now);
            last_realtime_emulated_frames = 0;
            last_realtime_submitted_frames = 0;
            last_worker_updates = 0;
            presented_worker_frame = None;
            let presentation = crate::gpu_scene::start_session(
                &window,
                scenario.registration().capabilities.native_video,
            )
            .and_then(|()| replace_realtime_presenter(
                &window, &realtime_presenter, scenario.realtime_video_consumer(),
            ));
            match presentation {
                Ok(_) => {}
                Err(error) => {
                    paused = true;
                    accumulator = Duration::ZERO;
                    scenario.set_realtime_paused(true);
                    window.set_scenario_error_text(SharedString::from(format!(
                        "Video presentation stopped: {error}. Restart or return to the launcher."
                    )));
                }
            }
        }
        if window.get_launcher_visible() {
            scenario.release_stage_audio_device();
            if window.get_film_caption_visible() {
                window.set_film_caption_visible(false);
                window.set_film_caption_text(SharedString::default());
            }
            controls.borrow().wake_bedtime_full(&window);
            return;
        }

        controls.borrow_mut().publish_nes(&scenario, &window);
        if let Some(error) = scenario.runtime_error() {
            paused = true;
            accumulator = Duration::ZERO;
            scenario.set_realtime_paused(true);
            window.set_scenario_error_text(SharedString::from(format!(
                "Scenario stopped: {}. Restart or return to the launcher.", error.trim_end_matches('.')
            )));
        }

        scenario.sync_live_camera(step_result.updates, viewport, paused);
        scenario.sync_live_audio(elapsed, paused);

        let pending_scene_mutation = controls.borrow_mut().take_scene_mutation();
        if let Some((serial, request, deadline)) = pending_scene_mutation {
            let reply = if Instant::now() >= deadline {
                Err(SceneBrainFailure {
                    code: spacewars_control::ControlFailureCode::Timeout,
                    message: format!("{} expired before the host applied it", request.label()),
                })
            } else if request
                .expected_scenario_revision()
                .is_some_and(|expected| expected != scenario_revision)
            {
                Err(SceneBrainFailure {
                    code: spacewars_control::ControlFailureCode::StaleRevision,
                    message: format!(
                        "Scenario instance changed (expected {}, current {scenario_revision})",
                        request.expected_scenario_revision().unwrap_or_default()
                    ),
                })
            } else {
                match request {
                    SceneMutationRequest::Brain(swap) => scenario
                        .apply_brain_swap(&swap, scenario_revision, paused, Some(deadline))
                        .map(SceneMutationReply::Brain),
                    SceneMutationRequest::Direct(direct) => scenario
                        .apply_direct(&direct, scenario_revision, paused, Some(deadline))
                        .map(SceneMutationReply::Direct),
                    SceneMutationRequest::Clear(clear) => scenario
                        .apply_clear(&clear, scenario_revision, paused, Some(deadline))
                        .map(SceneMutationReply::Clear),
                    SceneMutationRequest::Say(say) => scenario
                        .apply_say(&say, scenario_revision, paused)
                        .map(SceneMutationReply::Say),
                    SceneMutationRequest::Camera(camera) => scenario
                        .apply_camera(&camera, scenario_revision, paused, viewport, Some(deadline))
                        .map(SceneMutationReply::Camera),
                    SceneMutationRequest::Cue(cue) => scenario
                        .apply_cue(&cue, scenario_revision, paused, viewport, Some(deadline))
                        .map(SceneMutationReply::Cue),
                    SceneMutationRequest::Sfx(sfx) => scenario
                        .apply_sfx(&sfx, scenario_revision, paused, Some(deadline))
                        .map(SceneMutationReply::Sfx),
                    SceneMutationRequest::Caption(caption) => scenario
                        .apply_caption(&caption, scenario_revision, paused, Some(deadline))
                        .map(SceneMutationReply::Caption),
                }
            };
            controls.borrow_mut().answer_scene_mutation(serial, reply);
        }

        scenario.sync_live_caption_to_window(&window);

        controls.borrow_mut().publish_clock_state(&scenario, scenario_revision, paused);
        controls.borrow_mut().publish_scene_state(&scenario, scenario_revision, paused);
        // The activity pages say what each choice would do now.
        crate::clock_menu::publish_activities(&window, controls.borrow().clock_activities());
        controls.borrow_mut().publish_pizza_status(&scenario, scenario_revision, paused, &window);
        if let Some(updated) = step_result.chess_settings {
            settings.chess = updated;
        }
        controls.borrow_mut().publish_chess(&scenario, scenario_revision, paused);
        let clock_settings = controls.borrow().clock_state.as_ref().map(|clock| clock.settings);
        publish_runtime_clock_settings(
            &window,
            &mut settings,
            clock_settings,
            benchmark_active,
            step_result.clock_settings_applied,
        );
        if let Some(refusal) = step_result
            .clock_activity
            .and_then(scenario_clock::ActivityResult::refusal_text)
        {
            window.set_clock_activity_refusal(refusal.into());
        }
        // The Clock's pause menu tells the time now, from the face's own
        // source, while the paused face stands still.
        if window.get_ingame_clock_visible()
            && let Some(time) = scenario.inner.clock_menu_time()
            && window.get_clock_menu_time() != time.as_str()
        {
            window.set_clock_menu_time(time.into());
        }
        window.set_clock_controls_pending(controls.borrow().clock_controls_pending());
        scenario.record_realtime_displayed_loop_iteration();
        let (updates, mut submitted_frames) = if let Some(telemetry) = scenario.realtime_telemetry() {
            let updates = telemetry
                .emulated_frames
                .saturating_sub(last_realtime_emulated_frames) as usize;
            let frames = telemetry
                .submitted_video_frames
                .saturating_sub(last_realtime_submitted_frames) as usize;
            last_realtime_emulated_frames = telemetry.emulated_frames;
            last_realtime_submitted_frames = telemetry.submitted_video_frames;
            trace_realtime_telemetry(telemetry);
            (updates, frames)
        } else if let Some(total) = scenario.inner.simulation_worker_updates() {
            let updates = total.saturating_sub(last_worker_updates) as usize;
            last_worker_updates = total;
            (updates, 0)
        } else {
            (step_result.updates, 0)
        };
        if paused != last_diagnostics_paused {
            performance.cpu_profile.clear();
        }
        let game_over = scenario.is_game_over();
        let result_trace = crate::frame_trace::Scope::new(crate::frame_trace::Stage::HostResult);
        let score_revision = scenario
            .inner
            .remote_host_revision()
            .unwrap_or(scenario_revision);
        if game_over && !scoreboard.has_recorded(score_revision)
            && let Some(result) = scenario.inner.round_result()
        {
            scoreboard.record(score_revision, &result);
            scoreboard.publish(&window, &result);
        } else if !game_over && last_diagnostics_game_over {
            window.set_scoreboard_visible(false);
        }
        if matches!(
            step_result.clock_activity,
            Some(scenario_clock::ActivityResult::Accepted(outcome))
                if outcome != scenario_clock::ActivityOutcome::Release
        ) {
            controls.borrow().wake_bedtime_for_activity(&window);
        }
        set_game_over(&window, game_over);
        set_ingame_menu(&window, paused && !game_over);
        let overlay_open = window.get_launcher_visible()
            || window.get_ingame_menu_visible()
            || window.get_game_over_visible()
            || window.get_install_fenced()
            || window.get_updates_visible()
            || window.get_art_visible()
            || window.get_touch_test_visible();
        let keep_awake_dim = !window.get_updates_notice().is_empty() || window.get_art_trial();
        let bedtime_state = (scenario_name == "clock")
            .then(|| scenario.inner.clock_bedtime_state())
            .flatten();
        controls.borrow().sync_bedtime(
            &window,
            bedtime_state,
            overlay_open,
            keep_awake_dim,
        );
        if scenario_name == "remote" {
            window.set_compact_hud_visible(
                scenario.frame_layout() == render::FrameLayout::PlayerViewsWithMinimaps,
            );
            let notice = scenario.inner.remote_guest_notice().unwrap_or_default();
            if window.get_remote_notice().as_str() != notice.as_str() {
                window.set_remote_notice(notice.into());
            }
        }
        window.set_scenario_pointer_enabled(scenario.registration().capabilities.pointer_input);
        drop(result_trace);
        remote_host.publish_state(
            &scenario,
            scenario_revision,
            paused,
            benchmark_active,
            &performance,
            now.elapsed().as_secs_f32() * 1000.0,
            &window,
        );
        let worker_frame = scenario.inner.simulation_worker_frame().map(|frame| {
            (
                frame,
                viewport,
                scenario.speech_revision(),
                scenario.camera_revision(),
            )
        });
        if scenario.has_realtime_runtime() {
            input_projections.clear();
            projection_viewport = viewport;
        } else if let Some(frame) = scenario.native_video_frame() {
            input_projections.clear();
            projection_viewport = viewport;
            if presented_native_frame_id != Some(frame.frame_id) {
                match present_native_video(&window, frame, &mut native_video_renderer) {
                    Ok(frame_id) => {
                        presented_native_frame_id = Some(frame_id);
                        submitted_frames = 1;
                    }
                    Err(error) => {
                        paused = true;
                        accumulator = Duration::ZERO;
                        window.set_scenario_error_text(SharedString::from(format!(
                            "Video presentation stopped: {error}. Restart or return to the launcher."
                        )));
                    }
                }
            }
        } else if !worker_frame_on_screen(worker_frame, presented_worker_frame) {
            let scene_started = Instant::now();
            let scene_trace = crate::frame_trace::Scope::new(crate::frame_trace::Stage::HostScene);
            let frames = render_live(&scenario, viewport);
            let primitives = raster::primitive_count(&frames);
            input_projections =
                render::frame_projections(&frames, viewport, scenario.frame_layout());
            projection_viewport = viewport;
            let scene_cpu = scene_started.elapsed();
            drop(scene_trace);
            remote_host.publish_frames(&mut scenario, &frames);
            let prepare_started = Instant::now();
            let publish_trace = crate::frame_trace::Scope::new(crate::frame_trace::Stage::HostPublish);
            present_and_recycle_frames(
                &window,
                frames,
                scenario.frame_layout(),
                &mut raster_renderer,
                |frames| scenario.recycle_frames(frames),
            );
            drop(publish_trace);
            submitted_frames = 1;
            presented_worker_frame = worker_frame;
            if !paused {
                performance.cpu_profile.record(profiling::FrameSample {
                    interval: elapsed,
                    step: step_cpu,
                    scene: scene_cpu,
                    prepare: prepare_started.elapsed(),
                    raster: if !crate::gpu_scene::requested() {
                        raster_renderer.last_timings()
                    } else {
                        raster::RasterTimings::default()
                    },
                    total: now.elapsed(),
                    updates,
                }, [viewport.width as u32, viewport.height as u32,
                    viewport.width.ceil() as u32, viewport.height.ceil() as u32], primitives);
            }
        } else if remote_host.has_attached_guests() {
            remote_host.poll_worker_guest_views(&mut scenario);
        }
        // Sample submissions, not host polls: NES/Falling can submit several
        // frames between ticks, or none (including duplicate/paused polls).
        let _diagnostics_trace = crate::frame_trace::Scope::new(crate::frame_trace::Stage::HostDiagnostics);
        if paused != last_diagnostics_paused || game_over != last_diagnostics_game_over {
            performance.reset_rates(now);
        }
        let performance_sample_completed = performance.record_frame(now, submitted_frames, updates);
        let diagnostics_revision = input.runtime_diagnostics_revision();
        let remote_guests_now = remote_host.has_attached_guests();
        let remote_seat_buttons_now = remote_host.active_seat_buttons();
        if performance_sample_completed
            || diagnostics_revision != last_diagnostics_revision
            || scenario_revision != last_diagnostics_scenario_revision
            || paused != last_diagnostics_paused
            || game_over != last_diagnostics_game_over
            || benchmark_active != last_diagnostics_benchmark_active
            || remote_guests_now != last_remote_guests
            || remote_seat_buttons_now != last_remote_seat_buttons
        {
            let input_diagnostics = if paused || game_over {
                input.paused_runtime_diagnostics_text()
            } else {
                input.runtime_diagnostics_text()
            };
            window.set_runtime_diagnostics(SharedString::from(runtime_diagnostics_text(
                &scenario_name,
                scenario_revision,
                paused,
                game_over,
                benchmark_active,
                &performance,
                &input_diagnostics,
            )));
            let details = scenario.inner.runtime_diagnostics();
            if !details.is_empty() {
                window.set_runtime_diagnostics(format!("{}\n{details}", window.get_runtime_diagnostics()).into());
            }
            let remote_details = remote_host.diagnostics();
            if !remote_details.is_empty() {
                window.set_runtime_diagnostics(format!("{}\n{remote_details}", window.get_runtime_diagnostics()).into());
            }
            window.set_performance_overlay_text(performance.overlay_text(paused, game_over).into());
            performance.publish_overlay_details(&window, paused, game_over,
                scenario.registration().capabilities.native_video);
            last_diagnostics_revision = diagnostics_revision;
            last_diagnostics_scenario_revision = scenario_revision;
            last_diagnostics_paused = paused;
            last_diagnostics_game_over = game_over;
            last_diagnostics_benchmark_active = benchmark_active;
            last_remote_guests = remote_guests_now;
            last_remote_seat_buttons = remote_seat_buttons_now;
        }
        let performance_text = performance.display_text();
        set_center_panel(
            &window,
            scenario.center_panel_state(paused, benchmark_active, &performance_text),
        );
        if let Some(message) = scenario.inner.game_over_message() {
            window.set_spacewars_message_text(SharedString::from(message));
        }
    });

    Ok(timer)
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct HostStepResult {
    updates: usize,
    return_to_launcher: bool,
    scenario_replaced: bool,
    ingame_controls_visible: Option<bool>,
    scenario_error_text: Option<String>,
    new_seed: Option<u64>,
    clock_settings_applied: bool,
    /// How the Clock answered the activity chosen in its menu.
    clock_activity: Option<scenario_clock::ActivityResult>,
    /// Updated Chess Watch strength-range settings persisted on this step.
    chess_settings: Option<engine_common::ChessSettings>,
}

impl HostStepResult {
    fn updates(updates: usize) -> Self {
        Self {
            updates,
            ..Self::default()
        }
    }

    fn return_to_launcher() -> Self {
        Self {
            return_to_launcher: true,
            ..Self::default()
        }
    }

    fn set_ingame_controls_visible(visible: bool) -> Self {
        Self {
            ingame_controls_visible: Some(visible),
            ..Self::default()
        }
    }

    fn scenario_error(error: impl Into<String>) -> Self {
        Self {
            scenario_error_text: Some(error.into()),
            ..Self::default()
        }
    }

    fn scenario_restarted() -> Self {
        Self {
            scenario_replaced: true,
            scenario_error_text: Some(String::new()),
            ..Self::default()
        }
    }
}

fn step_scenario(
    scenario: &mut HostedScenario,
    scenario_name: &str,
    seed: u64,
    tick_model: TickModel,
    fixed_dt: Option<Duration>,
    elapsed: Duration,
    accumulator: &mut Duration,
    input: &mut ClientInput,
    controls: &mut ScenarioControls,
    paused: &mut bool,
    benchmark_active: &mut bool,
    ingame_controls_visible: bool,
    settings: &Settings,
    viewport: Viewport,
    input_projections: &[render::FrameProjection],
) -> HostStepResult {
    let mut result = step_scenario_inner(
        scenario,
        scenario_name,
        seed,
        tick_model,
        fixed_dt,
        elapsed,
        accumulator,
        input,
        controls,
        paused,
        benchmark_active,
        ingame_controls_visible,
        settings,
        viewport,
        input_projections,
    );
    if let Some(updated) = scenario.inner.take_chess_settings() {
        let normalized = updated.normalized();
        controls.persist_chess_settings(normalized);
        result.chess_settings = Some(normalized);
    }
    scenario.set_realtime_paused(*paused || result.return_to_launcher);
    if result.return_to_launcher {
        scenario.shutdown_realtime();
    }
    result
}

#[allow(clippy::too_many_arguments)]
fn step_scenario_inner(
    scenario: &mut HostedScenario,
    scenario_name: &str,
    seed: u64,
    tick_model: TickModel,
    fixed_dt: Option<Duration>,
    elapsed: Duration,
    accumulator: &mut Duration,
    input: &mut ClientInput,
    controls: &mut ScenarioControls,
    paused: &mut bool,
    benchmark_active: &mut bool,
    ingame_controls_visible: bool,
    settings: &Settings,
    viewport: Viewport,
    input_projections: &[render::FrameProjection],
) -> HostStepResult {
    if input.has_pointer_cancellation() {
        deliver_pointer_cancellation(scenario, input, input_projections);
    }

    if let Some(request) = controls.take_request() {
        match request {
            ScenarioControlRequest::PizzaGravity { revision } => {
                if *paused
                    && !*benchmark_active
                    && controls
                        .pizza_status
                        .as_ref()
                        .is_some_and(|s| s.scenario_revision == revision)
                    && scenario.inner.pizza_status().is_some_and(|s| {
                        matches!(
                            s.observation.event,
                            scenario_pizza::PizzaEventState::Idle {
                                pending_manual: None,
                                ..
                            }
                        )
                    })
                {
                    deliver_pointer_cancellation(scenario, input, input_projections);
                    input.clear();
                    scenario.step(
                        &[scenario_pizza::PizzaAction::TriggerEvent(
                            scenario_pizza::PizzaEventKind::DirectionalGravity,
                        )
                        .encode()],
                        Duration::ZERO,
                    );
                    *paused = false;
                    *accumulator = Duration::ZERO;
                }
                return HostStepResult::default();
            }
            ScenarioControlRequest::ClockSettings(settings) => {
                if *paused {
                    scenario.inner.configure_clock(settings);
                }
                return HostStepResult {
                    clock_settings_applied: *paused,
                    ..HostStepResult::default()
                };
            }
            ScenarioControlRequest::ClockActivity { revision, request } => {
                // A choice made in another run, or once play has resumed, is
                // stale: the scene its menu showed is gone.
                let current = controls
                    .clock_state
                    .as_ref()
                    .is_some_and(|state| state.scenario_revision == revision);
                let result = if *paused && current {
                    scenario
                        .inner
                        .clock_activity(request)
                        .unwrap_or(scenario_clock::ActivityResult::Stale)
                } else {
                    scenario_clock::ActivityResult::Stale
                };
                // Play resumes once the choice is made, as from Resume. A
                // refusal leaves the menu open, to say why.
                if let scenario_clock::ActivityResult::Accepted(outcome) = result {
                    tracing::info!(?request, ?outcome, "made a Clock activity and resuming.");
                    *paused = false;
                    *accumulator = Duration::ZERO;
                    deliver_pointer_cancellation(scenario, input, input_projections);
                    input.clear();
                } else {
                    tracing::info!(?request, ?result, "a Clock activity was not made.");
                }
                return HostStepResult {
                    clock_activity: Some(result),
                    ..HostStepResult::default()
                };
            }
            ScenarioControlRequest::ClockEvent(trigger) => {
                if !*paused {
                    let wire = spacewars_control::ClockTriggerRequest {
                        schema_version: spacewars_control::CLOCK_STATE_SCHEMA_VERSION,
                        event: trigger.event,
                        expected_scenario_revision: 0,
                        expected_event_id: 0,
                        crow_count: trigger.crow_count,
                        flat_stage: trigger.flat_stage.then_some(true),
                        entry_side: trigger.entry_side,
                    };
                    let _ = scenario.apply_clock_trigger(&wire);
                }
                return HostStepResult::default();
            }
            ScenarioControlRequest::ClockPresents(action) => {
                if !*paused {
                    scenario.inner.apply_clock_presents(action);
                }
                return HostStepResult::default();
            }
            ScenarioControlRequest::Pause => {
                if !scenario.is_game_over() {
                    *paused = true;
                    *accumulator = Duration::ZERO;
                    deliver_pointer_cancellation(scenario, input, input_projections);
                    input.clear();
                    tracing::info!(benchmark = *benchmark_active, "paused by host control.");
                }
                return HostStepResult::default();
            }
            ScenarioControlRequest::Resume => {
                *paused = false;
                *accumulator = Duration::ZERO;
                deliver_pointer_cancellation(scenario, input, input_projections);
                input.clear();
                tracing::info!(benchmark = *benchmark_active, "resumed from in-game menu.");
                return HostStepResult::default();
            }
            ScenarioControlRequest::Restart | ScenarioControlRequest::NewMatch => {
                if scenario_name == "remote" {
                    return HostStepResult::default();
                }
                let new_match = request == ScenarioControlRequest::NewMatch;
                if new_match && scenario_name != "spacewars" {
                    return HostStepResult::default();
                }
                let replacement_seed = if new_match {
                    crate::match_world::fresh_seed(seed)
                } else {
                    seed
                };
                return match restart_scenario(
                    scenario,
                    scenario_name,
                    replacement_seed,
                    accumulator,
                    input,
                    paused,
                    benchmark_active,
                    settings,
                    viewport,
                ) {
                    Ok(()) => HostStepResult {
                        new_seed: new_match.then_some(replacement_seed),
                        ..HostStepResult::scenario_restarted()
                    },
                    Err(error) => {
                        *paused = true;
                        *accumulator = Duration::ZERO;
                        HostStepResult::scenario_error(format!(
                            "Restart failed: {error}. The previous game is still available."
                        ))
                    }
                };
            }
            ScenarioControlRequest::Benchmark | ScenarioControlRequest::ClockBenchmark(_) => {
                let clock_fixture = match request {
                    ScenarioControlRequest::ClockBenchmark(fixture) if scenario_name == "clock" => {
                        Some(fixture)
                    }
                    ScenarioControlRequest::ClockBenchmark(_) => return HostStepResult::default(),
                    _ => None,
                };
                if scenario.registration().capabilities.benchmark || clock_fixture.is_some() {
                    return match start_benchmark_scenario(
                        scenario,
                        scenario_name,
                        seed,
                        accumulator,
                        input,
                        paused,
                        benchmark_active,
                        settings,
                        viewport,
                        clock_fixture,
                    ) {
                        Ok(()) => HostStepResult::scenario_restarted(),
                        Err(error) => {
                            *paused = true;
                            *accumulator = Duration::ZERO;
                            HostStepResult::scenario_error(format!(
                                "Benchmark start failed: {error}. The previous game is still available."
                            ))
                        }
                    };
                }
                return HostStepResult::default();
            }
            ScenarioControlRequest::ZoomIn { player } => {
                scenario.zoom_player_in(player);
                return HostStepResult::default();
            }
            ScenarioControlRequest::ZoomOut { player } => {
                scenario.zoom_player_out(player);
                return HostStepResult::default();
            }
            ScenarioControlRequest::Chess { serial, target } => {
                // A pause holds chess where it stands, as it holds taps.
                let taken = !*paused && scenario_name == "chess";
                if taken {
                    scenario.step(
                        &[scenario_chess::ChessAction::Activate(target).encode()],
                        Duration::ZERO,
                    );
                }
                controls.chess_answer = Some(ChessAnswer { serial, taken });
                return HostStepResult::default();
            }
        }
    }

    if input.take_benchmark_requested() {
        if scenario.registration().capabilities.benchmark {
            return match start_benchmark_scenario(
                scenario,
                scenario_name,
                seed,
                accumulator,
                input,
                paused,
                benchmark_active,
                settings,
                viewport,
                None,
            ) {
                Ok(()) => HostStepResult::scenario_restarted(),
                Err(error) => {
                    *paused = true;
                    *accumulator = Duration::ZERO;
                    HostStepResult::scenario_error(format!(
                        "Benchmark start failed: {error}. The previous game is still available."
                    ))
                }
            };
        }
        return HostStepResult::default();
    }

    if input.take_reset_requested() {
        if scenario_name == "remote" {
            return HostStepResult::default();
        }
        return match restart_scenario(
            scenario,
            scenario_name,
            seed,
            accumulator,
            input,
            paused,
            benchmark_active,
            settings,
            viewport,
        ) {
            Ok(()) => HostStepResult::scenario_restarted(),
            Err(error) => {
                *paused = true;
                *accumulator = Duration::ZERO;
                HostStepResult::scenario_error(format!(
                    "Restart failed: {error}. The previous game is still available."
                ))
            }
        };
    }

    if input.take_back_requested() {
        if scenario.is_game_over() {
            *paused = false;
            *accumulator = Duration::ZERO;
            input.clear();
            return HostStepResult::return_to_launcher();
        }
        if *paused {
            *accumulator = Duration::ZERO;
            input.clear();
            if ingame_controls_visible {
                return HostStepResult::set_ingame_controls_visible(false);
            }
            *paused = false;
            return HostStepResult::default();
        }

        // A scenario with something to close, such as a choice, takes Back
        // before it pauses the game. Back then goes with the next update.
        if !scenario.inner.take_back() {
            *paused = true;
            *accumulator = Duration::ZERO;
            deliver_pointer_cancellation(scenario, input, input_projections);
            input.clear();
            tracing::info!(
                paused = *paused,
                benchmark = *benchmark_active,
                "toggled pause."
            );
            return HostStepResult::default();
        }
    }

    if input.take_controls_requested() && !scenario.is_game_over() {
        *accumulator = Duration::ZERO;
        deliver_pointer_cancellation(scenario, input, input_projections);
        input.clear();
        if !*paused {
            *paused = true;
            return HostStepResult::set_ingame_controls_visible(true);
        }
        return HostStepResult::set_ingame_controls_visible(!ingame_controls_visible);
    }

    if input.take_return_launcher_requested() && (*paused || scenario.is_game_over()) {
        *paused = false;
        *accumulator = Duration::ZERO;
        input.clear();
        return HostStepResult::return_to_launcher();
    }

    if input.take_force_pause_requested() && !scenario.is_game_over() {
        *paused = true;
        *accumulator = Duration::ZERO;
        deliver_pointer_cancellation(scenario, input, input_projections);
        input.clear();
        tracing::info!(
            benchmark = *benchmark_active,
            "paused after controller disconnect."
        );
        return HostStepResult::default();
    }

    if input.take_pause_requested() && !scenario.is_game_over() {
        *paused = !*paused;
        *accumulator = Duration::ZERO;
        deliver_pointer_cancellation(scenario, input, input_projections);
        input.clear();
        tracing::info!(
            paused = *paused,
            benchmark = *benchmark_active,
            "toggled pause."
        );
        return HostStepResult::default();
    }

    if *paused || scenario.is_game_over() {
        if *paused && !*benchmark_active {
            scenario.inner.refresh_paused_calendar();
        }
        if scenario_name == "remote" {
            // Release any held buttons and pointer grabs while the guest's local
            // pause or game-over menu is open.
            let mut neutral = ClientInput::default();
            let _ = scenario.actions(&mut neutral, false, input_projections);
            let cancel = [Action::Pointer(engine_common::PointerAction {
                position: engine_common::RenderPoint::new(0.0, 0.0),
                phase: engine_common::PointerPhase::Cancel,
            })];
            let _ = scenario.step(&cancel, Duration::ZERO);
        }
        return HostStepResult::default();
    }

    if scenario.has_realtime_runtime() {
        let actions = scenario.actions(input, *benchmark_active, input_projections);
        scenario.publish_realtime_actions(&actions, Instant::now());
        return HostStepResult::default();
    }

    // The worker advances time itself; the UI thread only forwards input.
    if scenario.inner.has_simulation_worker() {
        let actions = scenario.actions(input, *benchmark_active, input_projections);
        if !actions.is_empty() {
            scenario.publish_realtime_actions(&actions, Instant::now());
        }
        return HostStepResult::default();
    }

    match (tick_model, fixed_dt) {
        (TickModel::FixedTimestep { .. } | TickModel::EmulatorClock, Some(dt)) => {
            *accumulator += elapsed;
            let mut steps = 0;
            while *accumulator >= dt && steps < MAX_FIXED_STEPS_PER_TICK {
                let actions = scenario.actions(input, *benchmark_active, input_projections);
                scenario.step(&actions, dt);
                *accumulator -= dt;
                steps += 1;
            }
            if steps == MAX_FIXED_STEPS_PER_TICK {
                *accumulator = Duration::ZERO;
            }
            HostStepResult::updates(steps)
        }
        (TickModel::Variable, _) => {
            let actions = scenario.actions(input, *benchmark_active, input_projections);
            scenario.step(&actions, elapsed);
            HostStepResult::updates(1)
        }
        (TickModel::FixedTimestep { .. } | TickModel::EmulatorClock, None) => {
            HostStepResult::default()
        }
    }
}

fn deliver_pointer_cancellation(
    scenario: &mut HostedScenario,
    input: &mut ClientInput,
    input_projections: &[render::FrameProjection],
) {
    input.cancel_pointer();
    let actions = scenario.pointer_actions(input, input_projections);
    if !actions.is_empty() {
        scenario.step(&actions, Duration::ZERO);
    }
}

fn restart_scenario(
    scenario: &mut HostedScenario,
    scenario_name: &str,
    seed: u64,
    accumulator: &mut Duration,
    input: &mut ClientInput,
    paused: &mut bool,
    benchmark_active: &mut bool,
    settings: &Settings,
    viewport: Viewport,
) -> Result<(), HostError> {
    if !*benchmark_active && scenario.inner.reset_round() {
        scenario.clear_speech(None);
        scenario.reset_live_camera();
        scenario.reset_live_audio();
    } else {
        let asset = scenario.asset.clone();
        replace_scenario(scenario, || {
            HostedScenario::new_with_asset(
                scenario_name,
                seed,
                settings,
                viewport,
                ScenarioStartMode::Live,
                &asset,
            )
        })?;
    }
    *accumulator = Duration::ZERO;
    *paused = false;
    *benchmark_active = false;
    input.clear();
    input.reset_spacewars_controls();
    tracing::info!(scenario = scenario_name, seed, "started new game.");
    Ok(())
}

fn replace_scenario(
    current: &mut HostedScenario,
    create: impl FnOnce() -> Result<HostedScenario, HostError>,
) -> Result<(), HostError> {
    // The current scenario pauses first, as the pause menu would pause it, so
    // that what it keeps reaches the disk before its replacement reads it.
    // R restarts without the pause menu, and chess would otherwise reopen its
    // timed game with the clocks of its last action. Any exclusive host audio
    // stream (such as ALSA on Raspberry Pi) is released before constructing the
    // replacement and reattached if construction fails, so failure still leaves
    // the current live scenario available for resume, another restart, or
    // launcher return. The host pauses play when construction fails.
    current.set_realtime_paused(true);
    let released_audio = current.release_realtime_audio();
    let replacement = match create() {
        Ok(replacement) => replacement,
        Err(error) => {
            if released_audio {
                current.reattach_realtime_audio();
            }
            return Err(error);
        }
    };
    current.shutdown_realtime();
    *current = replacement;
    Ok(())
}

fn start_benchmark_scenario(
    scenario: &mut HostedScenario,
    scenario_name: &str,
    seed: u64,
    accumulator: &mut Duration,
    input: &mut ClientInput,
    paused: &mut bool,
    benchmark_active: &mut bool,
    settings: &Settings,
    viewport: Viewport,
    clock_fixture: Option<client_scenarios::ClockBenchmarkConfig>,
) -> Result<(), HostError> {
    let asset = scenario.asset.clone();
    let mut configuration = BenchmarkConfiguration::default();
    if let Some(fixture) = clock_fixture {
        configuration.clock = fixture;
    }
    replace_scenario(scenario, || {
        HostedScenario::new_with_asset(
            scenario_name,
            seed,
            settings,
            viewport,
            ScenarioStartMode::Benchmark(configuration),
            &asset,
        )
    })?;
    *accumulator = Duration::ZERO;
    *paused = false;
    *benchmark_active = true;
    input.clear();
    input.reset_spacewars_controls();
    tracing::info!(scenario = scenario_name, seed, "started visual benchmark.");
    Ok(())
}

fn publish_runtime_clock_settings(
    window: &MainWindow,
    settings: &mut Settings,
    clock_settings: Option<engine_common::ClockSettings>,
    benchmark_active: bool,
    explicitly_applied: bool,
) {
    // Diagnostic fixtures use their own settings, not the user's preferences.
    if let Some(clock_settings) = clock_settings
        && !benchmark_active
        && (settings.clock != clock_settings || explicitly_applied)
    {
        settings.clock = clock_settings;
        crate::clock_controls::publish_settings(window, clock_settings);
        window.invoke_clock_settings_applied();
    }
}

fn set_game_over(window: &MainWindow, game_over: bool) {
    if game_over && !window.get_game_over_visible() {
        // Reset focus before exposing the result so external state observers
        // do not see a selection carried over from the previous result.
        window.set_game_over_focus_index(0);
    }
    window.set_game_over_visible(game_over);
}

fn set_ingame_menu(window: &MainWindow, paused: bool) {
    let visible = paused && !window.get_launcher_visible();
    if visible && !window.get_ingame_menu_visible() {
        // Reset focus before exposing the menu so external state observers do
        // not see a transient selection carried over from the previous pause.
        window.set_ingame_menu_focus_index(0);
        // The Clock's pause menu is its own first page, every time it opens.
        if window.get_launcher_scenario() == "clock" {
            crate::clock_menu::reset(window, crate::clock_menu::Menu::Pause);
            window.set_ingame_clock_visible(true);
        }
    }
    window.set_ingame_menu_visible(visible);
    if !visible {
        window.set_ingame_controls_visible(false);
        if window.get_ingame_clock_visible() {
            crate::clock_menu::leave_settings(window);
        }
        window.set_ingame_clock_visible(false);
        window.set_clock_activity_refusal("".into());
        // Sound and Art Studio also open independently from the launcher.
        if !window.get_launcher_visible() {
            window.set_sound_visible(false);
            window.set_art_visible(false);
        }
    }
}

#[derive(Debug, Clone)]
struct PerformanceStats {
    cpu_profile: profiling::CpuProfile,
    process_cpu: performance_overlay::ProcessCpu,
    target_label: String,
    sample_started: Instant,
    frames_in_sample: u64,
    updates_in_sample: u64,
    frames_total: u64,
    updates_total: u64,
    measured_fps: Option<f32>,
    measured_ups: Option<f32>,
}

impl PerformanceStats {
    fn new(tick_model: TickModel, now: Instant) -> Self {
        let mut process_cpu = performance_overlay::ProcessCpu::default();
        process_cpu.sample();
        Self {
            cpu_profile: profiling::CpuProfile::default(),
            process_cpu,
            target_label: performance_target_label(tick_model),
            sample_started: now,
            frames_in_sample: 0,
            updates_in_sample: 0,
            frames_total: 0,
            updates_total: 0,
            measured_fps: None,
            measured_ups: None,
        }
    }

    fn record_frame(&mut self, now: Instant, submitted_frames: usize, updates: usize) -> bool {
        self.frames_in_sample = self
            .frames_in_sample
            .saturating_add(submitted_frames as u64);
        self.updates_in_sample = self.updates_in_sample.saturating_add(updates as u64);
        self.frames_total = self.frames_total.saturating_add(submitted_frames as u64);
        self.updates_total = self.updates_total.saturating_add(updates as u64);

        let elapsed = now.saturating_duration_since(self.sample_started);
        let elapsed_secs = elapsed.as_secs_f32();
        if elapsed_secs < 1.0 {
            return false;
        }

        self.measured_fps = Some(self.frames_in_sample as f32 / elapsed_secs);
        self.measured_ups = Some(self.updates_in_sample as f32 / elapsed_secs);
        self.process_cpu.sample();
        self.sample_started = now;
        self.frames_in_sample = 0;
        self.updates_in_sample = 0;
        true
    }

    fn reset_rates(&mut self, now: Instant) {
        self.process_cpu.reset();
        self.sample_started = now;
        self.frames_in_sample = 0;
        self.updates_in_sample = 0;
        self.measured_fps = None;
        self.measured_ups = None;
    }

    fn overlay_text(&self, paused: bool, game_over: bool) -> String {
        if game_over {
            "Round over".into()
        } else if paused {
            "Paused".into()
        } else {
            format!(
                "FPS {} | UPS {}",
                measured_label(self.measured_fps),
                measured_label(self.measured_ups)
            )
        }
    }

    fn publish_overlay_details(
        &self,
        window: &MainWindow,
        paused: bool,
        game_over: bool,
        native_video: bool,
    ) {
        let details = if !window.get_performance_overlay_enabled() || paused || game_over {
            String::new()
        } else {
            performance_overlay::details(
                self.process_cpu.percent,
                self.cpu_profile.prepare_average_ms(),
                if native_video {
                    "video"
                } else if crate::gpu_scene::applied() {
                    "direct geometry"
                } else {
                    "raster"
                },
                &performance_overlay::Presentation::current(),
            )
        };
        window.set_performance_overlay_details(details.into());
    }

    fn display_text(&self) -> String {
        format!(
            "Target {} | FPS {} | UPS {}",
            self.target_label,
            measured_label(self.measured_fps),
            measured_label(self.measured_ups)
        )
    }

    fn diagnostics_text(&self) -> String {
        format!(
            "performance_target={}\nfps={}\nups={}\nframes_total={}\nupdates_total={}\nfps_source=submitted-frames{}",
            self.target_label,
            measured_diagnostics_label(self.measured_fps),
            measured_diagnostics_label(self.measured_ups),
            self.frames_total,
            self.updates_total,
            self.cpu_profile.diagnostics(),
        )
    }
}

fn runtime_diagnostics_text(
    scenario_name: &str,
    scenario_revision: u64,
    paused: bool,
    game_over: bool,
    benchmark_active: bool,
    performance: &PerformanceStats,
    input_diagnostics: &str,
) -> String {
    format!(
        "scenario={scenario_name}\nscenario_revision={scenario_revision}\npaused={paused}\ngame_over={game_over}\nbenchmark_active={benchmark_active}\n{}\n{input_diagnostics}",
        performance.diagnostics_text(),
    )
}

fn next_scenario_revision() -> u64 {
    NEXT_SCENARIO_REVISION.fetch_add(1, Ordering::Relaxed)
}

fn performance_target_label(tick_model: TickModel) -> String {
    match tick_model {
        TickModel::FixedTimestep { hz } => format!("{hz} Hz"),
        TickModel::Variable => "variable".into(),
        TickModel::EmulatorClock => "emulator 60.10 Hz".into(),
    }
}

fn measured_label(value: Option<f32>) -> String {
    value
        .map(|value| format!("{:.0}", value.max(0.0)))
        .unwrap_or_else(|| "--".into())
}

fn measured_diagnostics_label(value: Option<f32>) -> String {
    value
        .map(|value| format!("{:.1}", value.max(0.0)))
        .unwrap_or_else(|| "--".into())
}

/// A simulation worker publishes frames on its own schedule. One already
/// presented at the current viewport, speech overlay revision, and live camera
/// revision stays on screen without presenting again.
fn worker_frame_on_screen(
    frame: Option<(u64, Viewport, u64, u64)>,
    presented: Option<(u64, Viewport, u64, u64)>,
) -> bool {
    frame.is_some() && frame == presented
}

pub(crate) fn fixed_step_duration(tick_model: TickModel) -> Option<Duration> {
    match tick_model {
        TickModel::FixedTimestep { hz } => Some(Duration::from_secs_f64(1.0 / hz.max(1) as f64)),
        TickModel::Variable | TickModel::EmulatorClock => None,
    }
}

fn present_frame(
    window: &MainWindow,
    frame: RenderFrame,
    raster_renderer: &mut raster::RasterRenderer,
) -> usize {
    present_frames(
        window,
        vec![frame],
        render::FrameLayout::EqualHorizontal,
        raster_renderer,
    )
}

pub(crate) fn present_frames(
    window: &MainWindow,
    frames: Vec<RenderFrame>,
    layout: render::FrameLayout,
    raster_renderer: &mut raster::RasterRenderer,
) -> usize {
    present_and_recycle_frames(
        window,
        frames,
        layout,
        raster_renderer,
        crate::gpu_scene::source_control::recycle,
    )
}

/// Presents `frames`. The GPU scene then hands them to `recycle`; the software
/// rasterizer drops them.
fn present_and_recycle_frames(
    window: &MainWindow,
    frames: Vec<RenderFrame>,
    layout: render::FrameLayout,
    raster_renderer: &mut raster::RasterRenderer,
    recycle: impl FnOnce(Vec<RenderFrame>),
) -> usize {
    window.set_compact_hud_visible(layout == render::FrameLayout::PlayerViewsWithMinimaps);
    let viewport = Viewport::from_window(window.window());
    window.set_native_video_visible(false);
    let primitive_count = raster::primitive_count(&frames);
    if crate::gpu_scene::stage(&frames, viewport, layout) {
        let overlay_trace = crate::frame_trace::Scope::new(crate::frame_trace::Stage::SceneOverlay);
        update_scene_primitives(
            window,
            render::raster_text_overlay(&frames, viewport, layout),
        );
        window.set_raster_visible(true);
        window.window().request_redraw();
        drop(overlay_trace);
        // Make the existing end-of-function cleanup separately measurable.
        let _source_drop = crate::frame_trace::Scope::new(crate::frame_trace::Stage::SourceDrop);
        recycle(frames);
        return primitive_count;
    }
    let image = raster_renderer.image_from_frames_with_layout(
        &frames,
        viewport,
        layout,
        raster::RasterOptions::default(),
    );
    update_scene_primitives(
        window,
        render::raster_text_overlay(&frames, viewport, layout),
    );
    raster::texture_upload::present(window, image);
    window.set_raster_visible(true);
    window.window().request_redraw();
    primitive_count
}

/// Keep text overlay items and their layout caches alive between frames. Only
/// changed rows notify Slint.
pub(crate) fn update_scene_primitives(window: &MainWindow, rows: Vec<crate::ScenePrimitive>) {
    let current = window.get_primitives();
    let Some(model) = current
        .as_any()
        .downcast_ref::<VecModel<crate::ScenePrimitive>>()
    else {
        window.set_primitives(ModelRc::new(VecModel::from(rows)));
        return;
    };
    let common = model.row_count().min(rows.len());
    for (index, row) in rows.iter().take(common).enumerate() {
        if model.row_data(index).as_ref() != Some(row) {
            model.set_row_data(index, row.clone());
        }
    }
    while model.row_count() > rows.len() {
        model.remove(model.row_count() - 1);
    }
    for row in rows.into_iter().skip(common) {
        model.push(row);
    }
}

fn present_native_video(
    window: &MainWindow,
    frame: NativeVideoFrame<'_>,
    renderer: &mut NativeVideoRenderer,
) -> Result<u64, native_video::NativeVideoError> {
    let presentation = renderer.present(frame)?;
    let crop = presentation.source_crop;
    window.set_primitives(ModelRc::new(VecModel::from(Vec::new())));
    window.set_raster_visible(false);
    window.set_native_video_frame(presentation.image);
    window.set_native_video_crop_x(native_video::slint_dimension(crop.x)?);
    window.set_native_video_crop_y(native_video::slint_dimension(crop.y)?);
    window.set_native_video_crop_width(native_video::slint_dimension(crop.width)?);
    window.set_native_video_crop_height(native_video::slint_dimension(crop.height)?);
    window.set_native_video_visible(true);
    window.window().request_redraw();
    if let Some(timing) = presentation.timing {
        tracing::trace!(
            frame_id = presentation.frame_id,
            emulated_ticks = timing.emulated_ticks,
            input_sequence_id = timing.input_sequence_id,
            "submitted native video frame."
        );
    }
    Ok(presentation.frame_id)
}

pub fn run_benchmark(options: BenchmarkOptions) -> Result<(), Box<dyn std::error::Error>> {
    let seconds = options.seconds.max(1);
    let mut scenario = HostedScenario::new(
        &options.scenario,
        options.seed,
        &options.settings,
        options.viewport,
        ScenarioStartMode::Benchmark(options.configuration),
    )?;
    let tick_model = scenario.tick_model();
    let fixed_dt = fixed_step_duration(tick_model).unwrap_or(Duration::from_secs_f64(1.0 / 60.0));
    let mut input = ClientInput::default();
    let mut raster_renderer = raster::RasterRenderer::new();
    for _ in 0..options.warmup_seconds {
        let mut sample = BenchmarkSample::default();
        for _ in 0..60 {
            benchmark_frame(
                &mut scenario,
                &mut input,
                &options,
                fixed_dt,
                &mut raster_renderer,
                &mut sample,
            );
        }
    }
    // Warm allocations/code paths, but always measure the same seeded tick range.
    scenario = HostedScenario::new(
        &options.scenario,
        options.seed,
        &options.settings,
        options.viewport,
        ScenarioStartMode::Benchmark(options.configuration),
    )?;
    input.clear();
    let mut report_file = match &options.report_path {
        Some(path) => Some(File::create(path)?),
        None => None,
    };

    let stdout = io::stdout();
    let mut stdout = stdout.lock();
    write_benchmark_header(&mut stdout)?;
    if let Some(file) = &mut report_file {
        write_benchmark_header(file)?;
    }

    let mut run = RunTails::default();
    for second in 1..=seconds {
        let mut sample = BenchmarkSample::default();
        let sample_started = Instant::now();

        for _ in 0..60 {
            benchmark_frame(
                &mut scenario,
                &mut input,
                &options,
                fixed_dt,
                &mut raster_renderer,
                &mut sample,
            );
        }

        sample.wall_time = sample_started.elapsed();
        run.steps.extend_from_slice(&sample.step_samples);
        run.frames.extend_from_slice(&sample.total_samples);
        let row = BenchmarkRow::from_sample(
            &options.scenario,
            second,
            sample,
            scenario.benchmark_counts(),
        );
        write_benchmark_row(&mut stdout, &row, &options)?;
        if let Some(file) = &mut report_file {
            write_benchmark_row(file, &row, &options)?;
        }
    }
    eprintln!("{}", run.summary());

    Ok(())
}

/// Every measured step and frame, for tails over the whole run, which a
/// row's 60 samples cannot show.
#[derive(Default)]
struct RunTails {
    steps: Vec<Duration>,
    frames: Vec<Duration>,
}

impl RunTails {
    fn summary(&self) -> String {
        let tails = |samples: &[Duration]| {
            format!(
                "p50 {:.3} p95 {:.3} p99 {:.3} p99.9 {:.3} max {:.3}",
                percentile_ms(samples, 0.50),
                percentile_ms(samples, 0.95),
                percentile_ms(samples, 0.99),
                percentile_ms(samples, 0.999),
                samples
                    .iter()
                    .copied()
                    .max()
                    .map(duration_ms)
                    .unwrap_or_default(),
            )
        };
        format!(
            "benchmark run: {} steps, step ms {}; frame ms {}",
            self.steps.len(),
            tails(&self.steps),
            tails(&self.frames)
        )
    }
}

fn benchmark_frame(
    scenario: &mut HostedScenario,
    input: &mut ClientInput,
    options: &BenchmarkOptions,
    fixed_dt: Duration,
    raster_renderer: &mut raster::RasterRenderer,
    sample: &mut BenchmarkSample,
) {
    let frame_started = Instant::now();

    let step_started = Instant::now();
    let actions = scenario.actions(input, true, &[]);
    scenario.step(&actions, fixed_dt);
    let step_time = step_started.elapsed();
    sample.step_time += step_time;
    sample.step_samples.push(step_time);
    let scenario_metrics = scenario.benchmark_step_metrics();
    sample.max_lifecycle_time = sample
        .max_lifecycle_time
        .max(scenario_metrics.lifecycle_time);
    sample.scenario_metrics += scenario_metrics;
    let counts = scenario.benchmark_counts();
    sample.max_candidate_pairs = sample.max_candidate_pairs.max(counts.candidate_pairs);
    sample.max_contact_pairs = sample.max_contact_pairs.max(counts.contact_pairs);
    sample.max_contacts = sample.max_contacts.max(counts.contacts);
    sample.max_bodies = sample.max_bodies.max(counts.bodies);
    sample.max_colliders = sample.max_colliders.max(counts.colliders);
    sample.event_active_frames += u32::from(counts.clock_event_active);

    let render_started = Instant::now();
    let frames = scenario.render_frames(options.viewport);
    sample.render_time += render_started.elapsed();

    let present_started = Instant::now();
    let presentation = present_frames_for_benchmark(
        &frames,
        scenario.frame_layout(),
        raster_renderer,
        options.viewport,
    );
    sample.scene_items = presentation.scene_items;
    sample.max_scene_items = sample.max_scene_items.max(presentation.scene_items);
    sample.raster_timings += presentation.raster_timings;
    sample.present_time += present_started.elapsed();

    sample.frames += 1;
    sample.updates += 1;
    let total_time = frame_started.elapsed();
    sample.max_total_time = sample.max_total_time.max(total_time);
    sample.total_samples.push(total_time);
}

fn present_frames_for_benchmark(
    frames: &[RenderFrame],
    layout: render::FrameLayout,
    raster_renderer: &mut raster::RasterRenderer,
    viewport: Viewport,
) -> PresentationStats {
    let primitive_count = raster::primitive_count(frames);
    let result = raster_renderer.image_from_frames_with_layout_timed(
        frames,
        viewport,
        layout,
        raster::RasterOptions::default(),
    );
    black_box(result.image);
    PresentationStats {
        scene_items: primitive_count,
        raster_timings: result.timings,
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct PresentationStats {
    scene_items: usize,
    raster_timings: raster::RasterTimings,
}

#[derive(Debug, Default)]
struct BenchmarkSample {
    max_bodies: usize,
    max_colliders: usize,
    max_scene_items: usize,
    event_active_frames: u32,
    frames: u32,
    updates: u32,
    scene_items: usize,
    step_time: Duration,
    render_time: Duration,
    present_time: Duration,
    raster_timings: raster::RasterTimings,
    scenario_metrics: BenchmarkStepMetrics,
    step_samples: Vec<Duration>,
    total_samples: Vec<Duration>,
    max_lifecycle_time: Duration,
    max_candidate_pairs: usize,
    max_contact_pairs: usize,
    max_contacts: usize,
    max_total_time: Duration,
    wall_time: Duration,
}

#[derive(Debug)]
struct BenchmarkRow {
    max_bodies: usize,
    max_colliders: usize,
    max_scene_items: usize,
    event_active_frames: u32,
    scenario: String,
    renderer: &'static str,
    raster_scale: f32,
    second: u64,
    frames: u32,
    updates: u32,
    throughput_fps: f64,
    scene_items: usize,
    asteroids: usize,
    fragments: usize,
    shells: usize,
    particles: usize,
    balls: usize,
    gravity_sources: usize,
    gravity_targets: usize,
    gravity_nodes: usize,
    gravity_exact_interactions: u64,
    gravity_approximations: u64,
    gravity_applied_sources: u64,
    active_bodies: usize,
    sleeping_bodies: usize,
    candidate_pairs: usize,
    max_candidate_pairs: usize,
    contact_pairs: usize,
    max_contact_pairs: usize,
    contacts: usize,
    max_contacts: usize,
    added: usize,
    removed: usize,
    avg_step_ms: f64,
    p50_step_ms: f64,
    p95_step_ms: f64,
    p99_step_ms: f64,
    max_step_ms: f64,
    avg_workload_ms: f64,
    avg_lifecycle_ms: f64,
    max_lifecycle_ms: f64,
    avg_gravity_ms: f64,
    avg_gravity_validation_ms: f64,
    avg_gravity_build_ms: f64,
    avg_gravity_aggregation_ms: f64,
    avg_gravity_traversal_ms: f64,
    avg_collision_ms: f64,
    avg_physics_ms: f64,
    avg_snapshot_ms: f64,
    avg_rapier_step_ms: f64,
    avg_rapier_update_ms: f64,
    avg_rapier_user_changes_ms: f64,
    avg_rapier_kinematic_interpolation_ms: f64,
    avg_rapier_collision_detection_ms: f64,
    avg_rapier_broad_phase_ms: f64,
    avg_rapier_final_broad_phase_ms: f64,
    avg_rapier_narrow_phase_ms: f64,
    avg_rapier_island_ms: f64,
    avg_rapier_island_constraints_ms: f64,
    avg_rapier_solver_ms: f64,
    avg_rapier_ccd_ms: Option<f64>,
    avg_capture_ms: f64,
    avg_contact_bind_ms: f64,
    avg_contact_price_ms: f64,
    avg_render_ms: f64,
    avg_present_ms: f64,
    avg_raster_clear_ms: f64,
    avg_raster_player_ms: f64,
    avg_raster_player_starfield_ms: f64,
    avg_raster_player_bodies_ms: f64,
    avg_raster_player_world_ms: f64,
    avg_raster_player_sun_planets_ms: f64,
    avg_raster_player_spaceports_ms: f64,
    avg_raster_player_effects_ms: f64,
    avg_raster_player_ships_ms: f64,
    avg_raster_player_debris_ms: f64,
    avg_raster_player_particles_ms: f64,
    avg_raster_player_other_ms: f64,
    avg_raster_other_frames_ms: f64,
    avg_raster_overview_refresh_ms: f64,
    avg_raster_overview_blit_ms: f64,
    avg_raster_overview_live_ms: f64,
    avg_raster_image_ms: f64,
    avg_total_ms: f64,
    p50_total_ms: f64,
    p95_total_ms: f64,
    p99_total_ms: f64,
    max_total_ms: f64,
}

impl BenchmarkRow {
    fn from_sample(
        scenario: &str,
        second: u64,
        sample: BenchmarkSample,
        counts: BenchmarkCounts,
    ) -> Self {
        let frames = sample.frames.max(1);
        let measured_time = sample.total_samples.iter().copied().sum();
        Self {
            scenario: scenario.into(),
            max_bodies: sample.max_bodies,
            max_colliders: sample.max_colliders,
            max_scene_items: sample.max_scene_items,
            event_active_frames: sample.event_active_frames,
            renderer: "raster",
            raster_scale: 1.0,
            second,
            frames: sample.frames,
            updates: sample.updates,
            throughput_fps: sample.frames as f64 / sample.wall_time.as_secs_f64().max(0.000_001),
            scene_items: sample.scene_items,
            asteroids: counts.asteroids,
            fragments: counts.fragments,
            shells: counts.shells,
            particles: counts.particles,
            balls: counts.balls,
            gravity_sources: counts.gravity_sources,
            gravity_targets: counts.gravity_targets,
            gravity_nodes: counts.gravity_nodes,
            gravity_exact_interactions: counts.gravity_exact_interactions,
            gravity_approximations: counts.gravity_approximations,
            gravity_applied_sources: counts.gravity_applied_sources,
            active_bodies: counts.active_bodies,
            sleeping_bodies: counts.sleeping_bodies,
            candidate_pairs: counts.candidate_pairs,
            max_candidate_pairs: sample.max_candidate_pairs,
            contact_pairs: counts.contact_pairs,
            max_contact_pairs: sample.max_contact_pairs,
            contacts: counts.contacts,
            max_contacts: sample.max_contacts,
            added: sample.scenario_metrics.added,
            removed: sample.scenario_metrics.removed,
            avg_step_ms: avg_ms(sample.step_time, frames),
            p50_step_ms: percentile_ms(&sample.step_samples, 0.50),
            p95_step_ms: percentile_ms(&sample.step_samples, 0.95),
            p99_step_ms: percentile_ms(&sample.step_samples, 0.99),
            max_step_ms: sample
                .step_samples
                .iter()
                .copied()
                .max()
                .map(duration_ms)
                .unwrap_or_default(),
            avg_workload_ms: avg_ms(sample.scenario_metrics.workload_time, frames),
            avg_lifecycle_ms: avg_ms(sample.scenario_metrics.lifecycle_time, frames),
            max_lifecycle_ms: duration_ms(sample.max_lifecycle_time),
            avg_gravity_ms: avg_ms(sample.scenario_metrics.gravity_time, frames),
            avg_gravity_validation_ms: avg_ms(
                sample.scenario_metrics.gravity_validation_time,
                frames,
            ),
            avg_gravity_build_ms: avg_ms(sample.scenario_metrics.gravity_build_time, frames),
            avg_gravity_aggregation_ms: avg_ms(
                sample.scenario_metrics.gravity_aggregation_time,
                frames,
            ),
            avg_gravity_traversal_ms: avg_ms(
                sample.scenario_metrics.gravity_traversal_time,
                frames,
            ),
            avg_collision_ms: avg_ms(sample.scenario_metrics.collision_time, frames),
            avg_physics_ms: avg_ms(sample.scenario_metrics.physics_time, frames),
            avg_snapshot_ms: avg_ms(sample.scenario_metrics.snapshot_time, frames),
            avg_rapier_step_ms: avg_ms(sample.scenario_metrics.rapier_step_time, frames),
            avg_rapier_update_ms: avg_ms(sample.scenario_metrics.rapier_update_time, frames),
            avg_rapier_user_changes_ms: avg_ms(
                sample.scenario_metrics.rapier_user_changes_time,
                frames,
            ),
            avg_rapier_kinematic_interpolation_ms: avg_ms(
                sample.scenario_metrics.rapier_kinematic_interpolation_time,
                frames,
            ),
            avg_rapier_collision_detection_ms: avg_ms(
                sample.scenario_metrics.rapier_collision_detection_time,
                frames,
            ),
            avg_rapier_broad_phase_ms: avg_ms(
                sample.scenario_metrics.rapier_broad_phase_time,
                frames,
            ),
            avg_rapier_final_broad_phase_ms: avg_ms(
                sample.scenario_metrics.rapier_final_broad_phase_time,
                frames,
            ),
            avg_rapier_narrow_phase_ms: avg_ms(
                sample.scenario_metrics.rapier_narrow_phase_time,
                frames,
            ),
            avg_rapier_island_ms: avg_ms(sample.scenario_metrics.rapier_island_time, frames),
            avg_rapier_island_constraints_ms: avg_ms(
                sample.scenario_metrics.rapier_island_constraints_time,
                frames,
            ),
            avg_rapier_solver_ms: avg_ms(sample.scenario_metrics.rapier_solver_time, frames),
            // Rapier 0.34 exposes no complete CCD timer. Preserve the column
            // as unavailable instead of reporting a misleading zero.
            avg_rapier_ccd_ms: None,
            avg_capture_ms: avg_ms(sample.scenario_metrics.capture_time, frames),
            avg_contact_bind_ms: avg_ms(sample.scenario_metrics.contact_bind_time, frames),
            avg_contact_price_ms: avg_ms(sample.scenario_metrics.contact_price_time, frames),
            avg_render_ms: avg_ms(sample.render_time, frames),
            avg_present_ms: avg_ms(sample.present_time, frames),
            avg_raster_clear_ms: avg_ms(sample.raster_timings.clear, frames),
            avg_raster_player_ms: avg_ms(sample.raster_timings.player_views, frames),
            avg_raster_player_starfield_ms: avg_ms(sample.raster_timings.player_starfield, frames),
            avg_raster_player_bodies_ms: avg_ms(sample.raster_timings.player_bodies, frames),
            avg_raster_player_world_ms: avg_ms(sample.raster_timings.player_world, frames),
            avg_raster_player_sun_planets_ms: avg_ms(
                sample.raster_timings.player_sun_planets,
                frames,
            ),
            avg_raster_player_spaceports_ms: avg_ms(
                sample.raster_timings.player_spaceports,
                frames,
            ),
            avg_raster_player_effects_ms: avg_ms(sample.raster_timings.player_effects, frames),
            avg_raster_player_ships_ms: avg_ms(sample.raster_timings.player_ships, frames),
            avg_raster_player_debris_ms: avg_ms(sample.raster_timings.player_debris, frames),
            avg_raster_player_particles_ms: avg_ms(sample.raster_timings.player_particles, frames),
            avg_raster_player_other_ms: avg_ms(sample.raster_timings.player_other, frames),
            avg_raster_other_frames_ms: avg_ms(sample.raster_timings.other_frames, frames),
            avg_raster_overview_refresh_ms: avg_ms(sample.raster_timings.overview_refresh, frames),
            avg_raster_overview_blit_ms: avg_ms(sample.raster_timings.overview_blit, frames),
            avg_raster_overview_live_ms: avg_ms(sample.raster_timings.overview_live, frames),
            avg_raster_image_ms: avg_ms(sample.raster_timings.image, frames),
            avg_total_ms: avg_ms(measured_time, frames),
            p50_total_ms: percentile_ms(&sample.total_samples, 0.50),
            p95_total_ms: percentile_ms(&sample.total_samples, 0.95),
            p99_total_ms: percentile_ms(&sample.total_samples, 0.99),
            max_total_ms: duration_ms(sample.max_total_time),
        }
    }
}

fn write_benchmark_header(mut writer: impl Write) -> io::Result<()> {
    write!(
        writer,
        "benchmark_version,seed,viewport_width,viewport_height,internal_width,internal_height,warmup_seconds,clock_case,clock_recipe,clock_theme,spacewars_case,max_bodies,max_colliders,max_scene_items,event_active_frames,"
    )?;
    writeln!(
        writer,
        "scenario,renderer,raster_scale,second,frames,updates,throughput_fps,scene_items,asteroids,fragments,shells,particles,balls,gravity_sources,gravity_targets,gravity_nodes,gravity_exact_interactions,gravity_approximations,gravity_applied_sources,active_bodies,sleeping_bodies,candidate_pairs,max_candidate_pairs,contact_pairs,max_contact_pairs,solver_contacts,max_solver_contacts,added,removed,avg_step_ms,p50_step_ms,p95_step_ms,p99_step_ms,max_step_ms,avg_workload_ms,avg_lifecycle_ms,max_lifecycle_ms,avg_gravity_ms,avg_gravity_validation_ms,avg_gravity_build_ms,avg_gravity_aggregation_ms,avg_gravity_traversal_ms,avg_collision_ms,avg_physics_ms,avg_snapshot_ms,avg_rapier_step_ms,avg_rapier_update_ms,avg_rapier_user_changes_ms,avg_rapier_kinematic_interpolation_ms,avg_rapier_collision_detection_ms,avg_rapier_broad_phase_ms,avg_rapier_final_broad_phase_ms,avg_rapier_narrow_phase_ms,avg_rapier_island_ms,avg_rapier_island_constraints_ms,avg_rapier_solver_ms,avg_rapier_ccd_ms,avg_capture_ms,avg_contact_bind_ms,avg_contact_price_ms,avg_render_ms,avg_present_ms,avg_raster_clear_ms,avg_raster_player_ms,avg_raster_player_starfield_ms,avg_raster_player_bodies_ms,avg_raster_player_world_ms,avg_raster_player_sun_planets_ms,avg_raster_player_spaceports_ms,avg_raster_player_effects_ms,avg_raster_player_ships_ms,avg_raster_player_debris_ms,avg_raster_player_particles_ms,avg_raster_player_other_ms,avg_raster_other_frames_ms,avg_raster_overview_refresh_ms,avg_raster_overview_blit_ms,avg_raster_overview_live_ms,avg_raster_image_ms,avg_total_ms,p50_total_ms,p95_total_ms,p99_total_ms,max_total_ms"
    )
}

fn write_benchmark_row(
    mut writer: impl Write,
    row: &BenchmarkRow,
    options: &BenchmarkOptions,
) -> io::Result<()> {
    let internal = options.viewport;
    write!(
        writer,
        "4,{},{},{},{},{},{},{},{},{},{},{},{},{},{},",
        options.seed,
        options.viewport.width,
        options.viewport.height,
        internal.width.ceil() as u32,
        internal.height.ceil() as u32,
        options.warmup_seconds,
        if options.scenario == "clock" {
            options.configuration.clock.case.as_str()
        } else {
            ""
        },
        if options.scenario == "clock" {
            options.configuration.clock.marquee_preset.as_str()
        } else {
            ""
        },
        if options.scenario == "clock" {
            options.configuration.clock.theme.as_str()
        } else {
            ""
        },
        if options.scenario == "spacewars-classic" {
            options.configuration.spacewars.as_str()
        } else {
            ""
        },
        row.max_bodies,
        row.max_colliders,
        row.max_scene_items,
        row.event_active_frames
    )?;
    let fields = [
        row.scenario.clone(),
        row.renderer.into(),
        format!("{:.2}", row.raster_scale),
        row.second.to_string(),
        row.frames.to_string(),
        row.updates.to_string(),
        format!("{:.2}", row.throughput_fps),
        row.scene_items.to_string(),
        row.asteroids.to_string(),
        row.fragments.to_string(),
        row.shells.to_string(),
        row.particles.to_string(),
        row.balls.to_string(),
        row.gravity_sources.to_string(),
        row.gravity_targets.to_string(),
        row.gravity_nodes.to_string(),
        row.gravity_exact_interactions.to_string(),
        row.gravity_approximations.to_string(),
        row.gravity_applied_sources.to_string(),
        row.active_bodies.to_string(),
        row.sleeping_bodies.to_string(),
        row.candidate_pairs.to_string(),
        row.max_candidate_pairs.to_string(),
        row.contact_pairs.to_string(),
        row.max_contact_pairs.to_string(),
        row.contacts.to_string(),
        row.max_contacts.to_string(),
        row.added.to_string(),
        row.removed.to_string(),
        format!("{:.3}", row.avg_step_ms),
        format!("{:.3}", row.p50_step_ms),
        format!("{:.3}", row.p95_step_ms),
        format!("{:.3}", row.p99_step_ms),
        format!("{:.3}", row.max_step_ms),
        format!("{:.3}", row.avg_workload_ms),
        format!("{:.3}", row.avg_lifecycle_ms),
        format!("{:.3}", row.max_lifecycle_ms),
        format!("{:.3}", row.avg_gravity_ms),
        format!("{:.3}", row.avg_gravity_validation_ms),
        format!("{:.3}", row.avg_gravity_build_ms),
        format!("{:.3}", row.avg_gravity_aggregation_ms),
        format!("{:.3}", row.avg_gravity_traversal_ms),
        format!("{:.3}", row.avg_collision_ms),
        format!("{:.3}", row.avg_physics_ms),
        format!("{:.3}", row.avg_snapshot_ms),
        format!("{:.3}", row.avg_rapier_step_ms),
        format!("{:.3}", row.avg_rapier_update_ms),
        format!("{:.3}", row.avg_rapier_user_changes_ms),
        format!("{:.3}", row.avg_rapier_kinematic_interpolation_ms),
        format!("{:.3}", row.avg_rapier_collision_detection_ms),
        format!("{:.3}", row.avg_rapier_broad_phase_ms),
        format!("{:.3}", row.avg_rapier_final_broad_phase_ms),
        format!("{:.3}", row.avg_rapier_narrow_phase_ms),
        format!("{:.3}", row.avg_rapier_island_ms),
        format!("{:.3}", row.avg_rapier_island_constraints_ms),
        format!("{:.3}", row.avg_rapier_solver_ms),
        row.avg_rapier_ccd_ms
            .map_or_else(String::new, |ms| format!("{ms:.3}")),
        format!("{:.3}", row.avg_capture_ms),
        format!("{:.3}", row.avg_contact_bind_ms),
        format!("{:.3}", row.avg_contact_price_ms),
        format!("{:.3}", row.avg_render_ms),
        format!("{:.3}", row.avg_present_ms),
        format!("{:.3}", row.avg_raster_clear_ms),
        format!("{:.3}", row.avg_raster_player_ms),
        format!("{:.3}", row.avg_raster_player_starfield_ms),
        format!("{:.3}", row.avg_raster_player_bodies_ms),
        format!("{:.3}", row.avg_raster_player_world_ms),
        format!("{:.3}", row.avg_raster_player_sun_planets_ms),
        format!("{:.3}", row.avg_raster_player_spaceports_ms),
        format!("{:.3}", row.avg_raster_player_effects_ms),
        format!("{:.3}", row.avg_raster_player_ships_ms),
        format!("{:.3}", row.avg_raster_player_debris_ms),
        format!("{:.3}", row.avg_raster_player_particles_ms),
        format!("{:.3}", row.avg_raster_player_other_ms),
        format!("{:.3}", row.avg_raster_other_frames_ms),
        format!("{:.3}", row.avg_raster_overview_refresh_ms),
        format!("{:.3}", row.avg_raster_overview_blit_ms),
        format!("{:.3}", row.avg_raster_overview_live_ms),
        format!("{:.3}", row.avg_raster_image_ms),
        format!("{:.3}", row.avg_total_ms),
        format!("{:.3}", row.p50_total_ms),
        format!("{:.3}", row.p95_total_ms),
        format!("{:.3}", row.p99_total_ms),
        format!("{:.3}", row.max_total_ms),
    ];
    writeln!(writer, "{}", fields.join(","))
}

fn avg_ms(duration: Duration, samples: u32) -> f64 {
    duration_ms(duration) / samples.max(1) as f64
}

fn percentile_ms(samples: &[Duration], percentile: f64) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let mut samples = samples.to_vec();
    samples.sort_unstable();
    let percentile = percentile.clamp(0.0, 1.0);
    let index = ((samples.len() - 1) as f64 * percentile).ceil() as usize;
    duration_ms(samples[index])
}

fn duration_ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

#[allow(clippy::too_many_arguments)]
fn cue_camera_beat_request(
    mode: Option<spacewars_control::StageCameraMode>,
    target: Option<spacewars_control::DirectorTarget>,
    targets: Vec<spacewars_control::DirectorTarget>,
    zoom: Option<f32>,
    padding: Option<f32>,
    offset: Option<[f32; 2]>,
    ease_seconds: f32,
    camera_ttl_ms: Option<u32>,
) -> spacewars_control::SceneCameraRequest {
    let resolved = spacewars_control::StageCameraMode::resolve(
        mode,
        target.is_some(),
        !targets.is_empty(),
        zoom.is_some(),
        offset.is_some(),
    );
    spacewars_control::SceneCameraRequest {
        schema_version: spacewars_control::SCENE_STATE_SCHEMA_VERSION,
        mode,
        target,
        targets,
        zoom,
        padding,
        offset,
        ease_seconds,
        ttl_ms: if resolved == spacewars_control::StageCameraMode::Wide {
            None
        } else {
            camera_ttl_ms
        },
        expected_scenario_revision: None,
        timeout_ms: None,
    }
}

/// Validates a Clock `Trigger` beat in a live `scene cue` using the live
/// Clock gameplay admission rules while preserving director co-staging
/// (`Crow`, `Spider`, `Duck` beside compatible active events/visits, and
/// timed events staged during `Cooldown` when no timed event is active).
pub(crate) fn validate_live_clock_trigger(
    event: engine_common::ClockEventKind,
    clock: &spacewars_control::ClockState,
    paused: bool,
    staged_in_cue: &[engine_common::ClockEventKind],
) -> Result<(), (spacewars_control::ControlFailureCode, &'static str)> {
    use engine_common::ClockEventKind;
    use spacewars_control::ControlFailureCode;
    if paused {
        return Err((
            ControlFailureCode::WrongScreen,
            "Resume Clock gameplay before triggering an event",
        ));
    }
    if staged_in_cue.contains(&event) {
        return Err((
            ControlFailureCode::ActionUnavailable,
            "Duplicate Clock event trigger in the same cue",
        ));
    }
    let is_resident_visitor = |kind: ClockEventKind| {
        matches!(
            kind,
            ClockEventKind::Crow | ClockEventKind::Spider | ClockEventKind::Duck
        )
    };
    let staged_timed = staged_in_cue
        .iter()
        .copied()
        .find(|kind| !is_resident_visitor(*kind));
    if staged_timed.is_some() && !is_resident_visitor(event) {
        return Err((
            ControlFailureCode::ActionUnavailable,
            "Clock cue cannot start two timed events on the same tick",
        ));
    }
    if staged_in_cue.contains(&ClockEventKind::Calendar)
        || (event == ClockEventKind::Calendar && !staged_in_cue.is_empty())
    {
        return Err((
            ControlFailureCode::ActionUnavailable,
            "Calendar needs a quiet room",
        ));
    }
    if staged_in_cue.contains(&ClockEventKind::CountingSheep)
        || (event == ClockEventKind::CountingSheep && !staged_in_cue.is_empty())
    {
        return Err((
            ControlFailureCode::ActionUnavailable,
            "Counting Sheep waits for a quiet room",
        ));
    }
    if staged_in_cue.contains(&ClockEventKind::Life)
        || (event == ClockEventKind::Life && !staged_in_cue.is_empty())
    {
        return Err((
            ControlFailureCode::ActionUnavailable,
            "Game of Life waits for a quiet room",
        ));
    }
    let entry = clock.events.iter().find(|entry| entry.kind == event);
    if entry.is_some_and(|e| e.blocked_by_unknown_time) {
        return Err((
            ControlFailureCode::ActionUnavailable,
            "Digit events wait until the clock knows the time",
        ));
    }
    if clock.event_kind == Some(ClockEventKind::CountingSheep) {
        return Err((
            ControlFailureCode::ActionUnavailable,
            "Counting Sheep is running",
        ));
    }
    if clock.life.is_some() {
        return Err((
            ControlFailureCode::ActionUnavailable,
            "Game of Life is running",
        ));
    }
    if entry.is_some_and(|e| e.blocked_by_chess) {
        return Err((
            ControlFailureCode::ActionUnavailable,
            "The birds are playing chess; wait for them and their board to leave",
        ));
    }
    if entry.is_some_and(|e| e.blocked_by_duck) {
        return Err((
            ControlFailureCode::ActionUnavailable,
            if event == ClockEventKind::Calendar {
                "Calendar needs a quiet room. Wait for departure or dismiss the duck."
            } else {
                "This event needs the duck's arena; wait for departure, or take control and dismiss the duck"
            },
        ));
    }
    if let Some(block) = entry.and_then(|e| e.blocked_by_calendar) {
        return Err((ControlFailureCode::ActionUnavailable, block.notice()));
    }
    if entry.is_some_and(|e| e.blocked_by_tanks) {
        return Err((
            ControlFailureCode::ActionUnavailable,
            "Tanks is using the arena; wait for departure",
        ));
    }
    if entry.is_some_and(|e| e.blocked_by_crow) {
        return Err((
            ControlFailureCode::ActionUnavailable,
            "A crow is already visiting; wait for departure",
        ));
    }
    if entry.is_some_and(|e| e.blocked_by_spider) {
        return Err((
            ControlFailureCode::ActionUnavailable,
            if clock.spider.is_some() {
                "A spider is visiting; wait for departure"
            } else {
                "The spider waits for the visitor or event to finish"
            },
        ));
    }
    if entry.is_some_and(|e| e.blocked_by_life) {
        return Err((
            ControlFailureCode::ActionUnavailable,
            "Game of Life waits for a quiet room",
        ));
    }
    if entry.is_some_and(|e| e.blocked_by_sheep) {
        return Err((
            ControlFailureCode::ActionUnavailable,
            "Counting Sheep waits for a quiet room",
        ));
    }
    if event == ClockEventKind::Chess
        && clock
            .stranded
            .as_ref()
            .is_some_and(|stranded| stranded.spaceling.is_some())
    {
        return Err((
            ControlFailureCode::ActionUnavailable,
            "Chess waits for the spaceling to leave",
        ));
    }
    if let Some(unavailable) = entry.and_then(|e| e.blocked_by_arena) {
        let notice = if event == ClockEventKind::CountingSheep
            && unavailable == engine_common::ClockArenaUnavailable::Placement
        {
            "The sheep need a clear, dry path across the floor"
        } else {
            unavailable.notice()
        };
        return Err((ControlFailureCode::ActionUnavailable, notice));
    }
    let staged_co_admissible = !clock.time_unknown
        && (matches!(event, ClockEventKind::Crow | ClockEventKind::Spider)
            || (event == ClockEventKind::Duck
                && (clock.lifecycle == "cooldown"
                    || clock.event_kind == Some(ClockEventKind::Tanks)
                    || staged_timed == Some(ClockEventKind::Tanks)))
            || (clock.event_kind.is_none() && clock.lifecycle == "cooldown"));
    if !clock.can_trigger && !staged_co_admissible {
        return Err((
            ControlFailureCode::ActionUnavailable,
            "Clock is busy; wait for idle before triggering another event",
        ));
    }
    Ok(())
}

pub(crate) struct HostedScenario {
    inner: Box<dyn ClientScenario>,
    asset: ScenarioAsset,
    speech: std::cell::RefCell<crate::director::SpeechClockState>,
    live_camera: std::cell::RefCell<crate::film::camera::LiveStageCamera>,
    stage_audio: std::cell::RefCell<crate::stage_audio::StageAudioEngine>,
    last_viewport: std::cell::Cell<Viewport>,
    fallback_sim_ticks: u64,
}

impl HostedScenario {
    pub(crate) fn new(
        name: &str,
        seed: u64,
        settings: &Settings,
        viewport: Viewport,
        mode: ScenarioStartMode,
    ) -> Result<Self, HostError> {
        Self::new_with_asset(name, seed, settings, viewport, mode, &ScenarioAsset::None)
    }

    pub(crate) fn new_with_asset(
        name: &str,
        seed: u64,
        settings: &Settings,
        viewport: Viewport,
        mode: ScenarioStartMode,
        asset: &ScenarioAsset,
    ) -> Result<Self, HostError> {
        let registration = client_scenarios::registration(name)
            .ok_or_else(|| HostError::UnknownScenario { name: name.into() })?;
        let inner = registration
            .create_with_asset(seed, settings, viewport, mode, asset)
            .map_err(|error| match error {
                ScenarioCreateError::BenchmarkUnsupported { .. } => {
                    HostError::BenchmarkUnsupported { name: name.into() }
                }
                source => HostError::ScenarioCreation {
                    name: name.into(),
                    source,
                },
            })?;
        Ok(Self {
            inner,
            asset: asset.clone(),
            speech: std::cell::RefCell::new(crate::director::SpeechClockState::default()),
            live_camera: std::cell::RefCell::new(crate::film::camera::LiveStageCamera::default()),
            stage_audio: std::cell::RefCell::new(crate::stage_audio::StageAudioEngine::new(
                settings.audio,
            )),
            last_viewport: std::cell::Cell::new(viewport),
            fallback_sim_ticks: 0,
        })
    }

    pub(crate) fn new_clock_for_film(
        seed: u64,
        settings: &Settings,
        viewport: Viewport,
        time: client_scenarios::ClockTimeSource,
    ) -> Self {
        Self {
            inner: client_scenarios::create_clock_for_film(seed, settings, viewport, time),
            asset: ScenarioAsset::None,
            speech: std::cell::RefCell::new(crate::director::SpeechClockState::default()),
            live_camera: std::cell::RefCell::new(crate::film::camera::LiveStageCamera::default()),
            stage_audio: std::cell::RefCell::new(crate::stage_audio::StageAudioEngine::new(
                settings.audio,
            )),
            last_viewport: std::cell::Cell::new(viewport),
            fallback_sim_ticks: 0,
        }
    }

    pub(crate) fn apply_brain_swap(
        &mut self,
        request: &spacewars_control::SceneBrainRequest,
        revision: u64,
        paused: bool,
        deadline: Option<Instant>,
    ) -> Result<spacewars_control::SceneBrainResult, SceneBrainFailure> {
        match self.inner.swap_scene_brain_before(request, deadline) {
            Ok(mut result) => {
                self.annotate_scene_state(&mut result.state);
                result.state.scenario_revision = revision;
                result.state.paused = paused;
                result.state.game_over |= self.is_game_over();
                Ok(result)
            }
            Err(error) => Err(SceneBrainFailure {
                code: error.code(),
                message: error.into_message(),
            }),
        }
    }

    pub(crate) fn apply_direct(
        &mut self,
        request: &spacewars_control::SceneDirectRequest,
        revision: u64,
        paused: bool,
        deadline: Option<Instant>,
    ) -> Result<spacewars_control::SceneDirectResult, SceneBrainFailure> {
        match self.inner.direct_scene_before(request, deadline) {
            Ok(mut result) => {
                self.annotate_scene_state(&mut result.state);
                result.state.scenario_revision = revision;
                result.state.paused = paused;
                result.state.game_over |= self.is_game_over();
                Ok(result)
            }
            Err(error) => Err(SceneBrainFailure {
                code: error.code(),
                message: error.into_message(),
            }),
        }
    }

    pub(crate) fn apply_clear(
        &mut self,
        request: &spacewars_control::SceneClearRequest,
        revision: u64,
        paused: bool,
        deadline: Option<Instant>,
    ) -> Result<spacewars_control::SceneClearResult, SceneBrainFailure> {
        match self.inner.clear_scene_leases_before(request, deadline) {
            Ok(mut result) => {
                self.clear_speech(request.actor.as_deref());
                self.annotate_scene_state(&mut result.state);
                result.state.scenario_revision = revision;
                result.state.paused = paused;
                result.state.game_over |= self.is_game_over();
                Ok(result)
            }
            Err(error) => Err(SceneBrainFailure {
                code: error.code(),
                message: error.into_message(),
            }),
        }
    }

    pub(crate) fn apply_clock_trigger(
        &mut self,
        request: &spacewars_control::ClockTriggerRequest,
    ) -> bool {
        self.inner.trigger_clock_event_staged(request)
    }

    /// Advances worker-backed speech TTL by the delta in authoritative
    /// simulation ticks since the last observation (zero delta while paused).
    fn sync_worker_speech_for_tick(&self, current_tick: u64) {
        if !self.inner.has_simulation_worker() {
            return;
        }
        let mut speech = self.speech.borrow_mut();
        if speech.table.is_empty() {
            speech.last_worker_tick = Some(current_tick);
            return;
        }
        if let Some(prev) = speech.last_worker_tick {
            let delta = current_tick.saturating_sub(prev);
            if delta > 0 && speech.table.tick_by(delta) {
                speech.revision = speech.revision.wrapping_add(1);
            }
        }
        speech.last_worker_tick = Some(current_tick);
    }

    pub(crate) fn speech_revision(&self) -> u64 {
        if self.inner.has_simulation_worker()
            && !self.speech.borrow().table.is_empty()
            && let Some(state) = self.inner.scene_state()
        {
            self.sync_worker_speech_for_tick(state.tick);
        }
        self.speech.borrow().revision
    }

    pub(crate) fn clear_speech(&self, actor: Option<&str>) {
        let mut speech = self.speech.borrow_mut();
        if !speech.table.is_empty() {
            speech.table.clear(actor);
            speech.revision = speech.revision.wrapping_add(1);
        }
    }

    /// Compact deterministic signature of currently live speech bubble entries
    /// (actor IDs and texts) so rehearsal contact sheets detect dialogue
    /// transitions without cloning the full `SceneState`.
    pub(crate) fn speech_signature(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let speech = self.speech.borrow();
        if speech.table.is_empty() {
            return 0;
        }
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        speech.revision.hash(&mut hasher);
        hasher.finish().max(1)
    }

    /// Authoritative simulation tick for worker-backed scenarios, falling back
    /// to `simulation_worker_updates()` for worker scenarios (like Pizza) that
    /// do not publish a `SceneState`.
    fn authoritative_worker_tick(&self, state_tick: u64) -> u64 {
        self.inner
            .scene_state()
            .map(|s| s.tick)
            .or_else(|| self.inner.simulation_worker_updates())
            .unwrap_or(state_tick)
    }

    pub(crate) fn annotate_scene_state(&self, state: &mut spacewars_control::SceneState) {
        self.sync_worker_speech_for_tick(state.tick);
        self.speech.borrow().table.annotate_scene(state);
        let live_primary = if self.live_camera.borrow().is_active() {
            let viewport = self.last_viewport.get();
            self.inner
                .native_player_panes(viewport)
                .and_then(|panes| panes.into_iter().next())
                .or_else(|| {
                    if !self.inner.has_simulation_worker() {
                        self.live_player_panes(viewport).into_iter().next()
                    } else {
                        None
                    }
                })
        } else {
            None
        };
        state.camera = self.live_camera.borrow().summary(live_primary);
        state.audio = self.stage_audio.borrow().snapshot();
    }

    pub(crate) fn set_audio_settings(&mut self, settings: engine_common::AudioSettings) {
        self.inner.set_audio_settings(settings);
        self.stage_audio.borrow_mut().set_audio_settings(settings);
    }

    pub(crate) fn release_stage_audio_device(&self) {
        self.stage_audio.borrow_mut().release_output_device();
    }

    pub(crate) fn reset_live_audio(&self) {
        self.stage_audio.borrow_mut().reset();
    }

    /// Advances live stage TTS queue, SFX/speech playback timers, and caption
    /// expiry, revealing queued voiced actor bubbles in lockstep with audio.
    pub(crate) fn sync_live_audio(&self, dt: Duration, paused: bool) {
        let present_actors: Option<std::collections::BTreeSet<String>> = self
            .inner
            .scene_state()
            .map(|s| s.actors.into_iter().map(|a| a.id).collect());
        let step = self
            .stage_audio
            .borrow_mut()
            .tick(dt, paused, present_actors.as_ref());
        if !step.started_bubbles.is_empty() {
            let worker_tick = self
                .inner
                .has_simulation_worker()
                .then(|| self.authoritative_worker_tick(0));
            if let Some(tick) = worker_tick {
                // N3: advance existing worker-backed bubbles before stamping
                // `last_worker_tick` for newly started voiced lines.
                self.sync_worker_speech_for_tick(tick);
            }
            let mut speech = self.speech.borrow_mut();
            for bubble in step.started_bubbles {
                speech
                    .table
                    .set(bubble.actor, &bubble.text, bubble.style, bubble.ttl_ms);
            }
            if let Some(tick) = worker_tick {
                speech.last_worker_tick = Some(tick);
            }
            speech.revision = speech.revision.wrapping_add(1);
        }
    }

    /// Mirrors the active live bottom narrator caption into `MainWindow`
    /// without redundant Slint property writes.
    pub(crate) fn sync_live_caption_to_window(&self, window: &MainWindow) {
        let audio = self.stage_audio.borrow();
        match audio.active_caption() {
            Some(text) => {
                if !window.get_film_caption_visible() || window.get_film_caption_text() != text {
                    window.set_film_caption_text(SharedString::from(text));
                    window.set_film_caption_visible(true);
                }
            }
            None => {
                if window.get_film_caption_visible() {
                    window.set_film_caption_visible(false);
                    window.set_film_caption_text(SharedString::default());
                }
            }
        }
    }

    pub(crate) fn live_player_panes(
        &self,
        viewport: Viewport,
    ) -> Vec<(engine_common::Camera2, Viewport)> {
        self.last_viewport.set(viewport);
        if let Some(panes) = self.inner.native_player_panes(viewport) {
            return panes;
        }
        let frames = self.inner.render_frames(viewport);
        let frame_count = frames.len();
        let layout = self.frame_layout();
        let panes = render::frame_viewports(viewport, frame_count, layout);
        let limit = crate::client_scenarios::player_pane_limit(layout, frame_count);
        frames
            .into_iter()
            .zip(panes)
            .enumerate()
            .filter(|(idx, _)| *idx < limit && !layout.is_minimap(frame_count, *idx))
            .map(|(_, (frame, pane))| (frame.camera, pane))
            .collect()
    }

    pub(crate) fn live_camera_transform(
        &self,
    ) -> Option<crate::film::camera::StageCameraTransform> {
        self.live_camera.borrow().active_transform()
    }

    pub(crate) fn camera_revision(&self) -> u64 {
        self.live_camera.borrow().revision()
    }

    pub(crate) fn refresh_live_camera_viewport(&self, viewport: Viewport) {
        self.last_viewport.set(viewport);
        if !self.live_camera.borrow().is_active() {
            return;
        }
        let live_panes = self.live_player_panes(viewport);
        if live_panes.is_empty() {
            return;
        }
        let scene = self.scene_state_snapshot(0, true);
        let (transform, revision) = {
            let mut cam = self.live_camera.borrow_mut();
            cam.refresh_viewport(&scene, &live_panes);
            (cam.active_transform(), cam.revision())
        };
        if self.inner.has_simulation_worker() {
            self.inner
                .set_live_camera_transform(transform, revision, true, None);
        }
    }

    pub(crate) fn reset_live_camera(&self) {
        let (was_active, revision) = {
            let mut cam = self.live_camera.borrow_mut();
            let was_active = cam.reset();
            (was_active, cam.revision())
        };
        if was_active && self.inner.has_simulation_worker() {
            self.inner
                .set_live_camera_transform(None, revision, true, None);
        }
    }

    pub(crate) fn sync_live_camera(&self, fixed_steps: usize, viewport: Viewport, paused: bool) {
        self.last_viewport.set(viewport);
        if !self.live_camera.borrow().is_active() {
            return;
        }
        let scene = self.scene_state_snapshot(0, paused);
        let (rev_before, was_active) = {
            let cam = self.live_camera.borrow();
            (cam.revision(), cam.active_transform().is_some())
        };
        let (rev_after, transform_after) = {
            let mut cam = self.live_camera.borrow_mut();
            if self.inner.has_simulation_worker() {
                let worker_tick = self.authoritative_worker_tick(scene.tick);
                cam.sync_worker_ticks(worker_tick, &scene, paused, || {
                    self.live_player_panes(viewport)
                });
            } else if !paused && fixed_steps > 0 {
                cam.step_ticks(fixed_steps as u64, &scene, || {
                    self.live_player_panes(viewport)
                });
            }
            (cam.revision(), cam.active_transform())
        };
        if self.inner.has_simulation_worker() && rev_after != rev_before {
            let wait = was_active && transform_after.is_none();
            self.inner
                .set_live_camera_transform(transform_after, rev_after, wait, None);
        }
    }

    fn validate_camera_request_capabilities(
        &self,
        request: &spacewars_control::SceneCameraRequest,
        beat_index: usize,
    ) -> Result<(), SceneBrainFailure> {
        let scenario_id = self.registration().id;
        let capabilities =
            spacewars_control::StageScenarioCapabilities::for_live_scenario(scenario_id);
        if let Some(target) = &request.target {
            spacewars_control::validate_target_capabilities(
                target,
                "camera target",
                capabilities,
                scenario_id,
                beat_index,
            )
            .map_err(|error| SceneBrainFailure {
                code: spacewars_control::ControlFailureCode::InvalidRequest,
                message: error.to_string(),
            })?;
        }
        for target in &request.targets {
            spacewars_control::validate_target_capabilities(
                target,
                "camera fit target",
                capabilities,
                scenario_id,
                beat_index,
            )
            .map_err(|error| SceneBrainFailure {
                code: spacewars_control::ControlFailureCode::InvalidRequest,
                message: error.to_string(),
            })?;
        }
        Ok(())
    }

    pub(crate) fn apply_camera(
        &mut self,
        request: &spacewars_control::SceneCameraRequest,
        revision: u64,
        paused: bool,
        viewport: Viewport,
        deadline: Option<Instant>,
    ) -> Result<spacewars_control::SceneCameraResult, SceneBrainFailure> {
        if deadline.is_some_and(|limit| Instant::now() >= limit) {
            return Err(SceneBrainFailure {
                code: spacewars_control::ControlFailureCode::Timeout,
                message: "scene camera expired before the host applied it".into(),
            });
        }
        if self.registration().capabilities.native_video {
            return Err(SceneBrainFailure {
                code: spacewars_control::ControlFailureCode::ActionUnavailable,
                message: format!(
                    "scene camera is not supported by native-video scenario {:?}",
                    self.registration().id
                ),
            });
        }
        if let Err(error) = request.validate() {
            return Err(SceneBrainFailure {
                code: spacewars_control::ControlFailureCode::InvalidRequest,
                message: error.to_string(),
            });
        }
        self.validate_camera_request_capabilities(request, 0)?;
        self.last_viewport.set(viewport);
        let live_panes = self.live_player_panes(viewport);
        if live_panes.is_empty() {
            return Err(SceneBrainFailure {
                code: spacewars_control::ControlFailureCode::ActionUnavailable,
                message: format!(
                    "scenario {:?} exposes no player camera panes",
                    self.registration().id
                ),
            });
        }
        let scene = self.scene_state_snapshot(revision, paused);
        let clamp_to_base_bounds = self.inner.clock_state().is_some();
        let worker_tick = self
            .inner
            .has_simulation_worker()
            .then(|| self.authoritative_worker_tick(scene.tick));
        let mut next_cam = self.live_camera.borrow().clone();
        let summary = next_cam
            .apply_request(
                request,
                clamp_to_base_bounds,
                &scene,
                &live_panes,
                worker_tick,
            )
            .map_err(|message| SceneBrainFailure {
                code: if message.contains("not found") {
                    spacewars_control::ControlFailureCode::ActionUnavailable
                } else {
                    spacewars_control::ControlFailureCode::InvalidRequest
                },
                message,
            })?;
        if deadline.is_some_and(|limit| Instant::now() >= limit) {
            return Err(SceneBrainFailure {
                code: spacewars_control::ControlFailureCode::Timeout,
                message: "scene camera expired before committing".into(),
            });
        }
        if self.inner.has_simulation_worker()
            && !self.inner.set_live_camera_transform(
                next_cam.active_transform(),
                next_cam.revision(),
                true,
                deadline,
            )
        {
            return Err(SceneBrainFailure {
                code: spacewars_control::ControlFailureCode::Timeout,
                message: "match worker did not apply live camera update before deadline".into(),
            });
        }
        *self.live_camera.borrow_mut() = next_cam;
        let state = self.scene_state_snapshot(revision, paused);
        Ok(spacewars_control::SceneCameraResult {
            schema_version: spacewars_control::SCENE_STATE_SCHEMA_VERSION,
            camera: summary,
            state,
        })
    }

    pub(crate) fn apply_cue(
        &mut self,
        request: &spacewars_control::SceneCueRequest,
        revision: u64,
        paused: bool,
        viewport: Viewport,
        deadline: Option<Instant>,
    ) -> Result<spacewars_control::SceneCueResult, SceneBrainFailure> {
        use std::collections::BTreeSet;
        if deadline.is_some_and(|limit| Instant::now() >= limit) {
            return Err(SceneBrainFailure {
                code: spacewars_control::ControlFailureCode::Timeout,
                message: "scene cue expired before the host applied it".into(),
            });
        }
        if let Err(error) = request.validate() {
            return Err(SceneBrainFailure {
                code: spacewars_control::ControlFailureCode::InvalidRequest,
                message: error.to_string(),
            });
        }
        let expanded: Vec<spacewars_control::StageBeat> =
            request.expanded_beats().into_iter().cloned().collect();
        let scenario_id = self.registration().id;
        let capabilities =
            spacewars_control::StageScenarioCapabilities::for_live_scenario(scenario_id);
        self.last_viewport.set(viewport);
        let initial_scene = self.scene_state_snapshot(revision, paused);
        let initial_clock = self.inner.clock_state();
        let has_camera_beat = expanded
            .iter()
            .any(|b| matches!(b, spacewars_control::StageBeat::Camera { .. }));
        let live_panes = if has_camera_beat {
            if self.registration().capabilities.native_video {
                return Err(SceneBrainFailure {
                    code: spacewars_control::ControlFailureCode::ActionUnavailable,
                    message: format!(
                        "scene camera is not supported by native-video scenario {:?}",
                        scenario_id
                    ),
                });
            }
            let panes = self.live_player_panes(viewport);
            if panes.is_empty() {
                return Err(SceneBrainFailure {
                    code: spacewars_control::ControlFailureCode::ActionUnavailable,
                    message: format!("scenario {scenario_id:?} exposes no player camera panes"),
                });
            }
            panes
        } else {
            Vec::new()
        };

        // Pass 1 — strictly preflight every beat against scenario capabilities,
        // live Clock admission rules, actor presence, and camera target validity
        // BEFORE committing any mutation (B3, B5, N4).
        let mut present_actors: BTreeSet<String> =
            initial_scene.actors.iter().map(|a| a.id.clone()).collect();
        let mut spawned_actors: BTreeSet<String> = BTreeSet::new();
        let mut staged_events: Vec<engine_common::ClockEventKind> = Vec::new();
        // N3: Track live/projected Clock crow flock state so indexed
        // `clock.crow:<member>` brain swaps fail in Pass 1 BEFORE committing any
        // preceding `trigger crow` beat.
        let mut active_crow_members: Option<BTreeSet<usize>> = None;
        let mut crow_visit_neural = false;
        let mut crow_human_controlled = false;
        for actor in &initial_scene.actors {
            if let Some(rest) = actor.id.strip_prefix("clock.crow:")
                && let Ok(member) = rest.parse::<usize>()
            {
                active_crow_members
                    .get_or_insert_with(BTreeSet::new)
                    .insert(member);
                if actor.controller == spacewars_control::SceneActorController::C3 {
                    crow_visit_neural = true;
                }
                if actor.controller == spacewars_control::SceneActorController::Human {
                    crow_human_controlled = true;
                }
            }
        }
        let clamp_to_base_bounds = initial_clock.is_some();
        let worker_tick = self
            .inner
            .has_simulation_worker()
            .then(|| self.authoritative_worker_tick(initial_scene.tick));
        let mut preflight_cam = self.live_camera.borrow().clone();
        let mut cue_queued_speech = 0usize;
        let mut cue_sfx_count = 0usize;

        for (idx, beat) in expanded.iter().enumerate() {
            let kind = beat.kind_name();
            match beat {
                spacewars_control::StageBeat::Trigger {
                    event, crow_count, ..
                } => {
                    let Some(clock) = initial_clock.as_ref() else {
                        return Err(SceneBrainFailure {
                            code: spacewars_control::ControlFailureCode::ActionUnavailable,
                            message: format!(
                                "cue beat #{idx} ({kind}): clock trigger requires an active Clock scenario ('clock', 'clock-launch', or 'clock-crewed-launch'), not {scenario_id:?}"
                            ),
                        });
                    };
                    if !capabilities.clock_triggers {
                        return Err(SceneBrainFailure {
                            code: spacewars_control::ControlFailureCode::ActionUnavailable,
                            message: format!(
                                "cue beat #{idx} ({kind}): scenario {scenario_id:?} does not support Clock triggers"
                            ),
                        });
                    }
                    if let Err((code, msg)) =
                        validate_live_clock_trigger(*event, clock, paused, &staged_events)
                    {
                        return Err(SceneBrainFailure {
                            code,
                            message: format!("cue beat #{idx} ({kind}): {msg}"),
                        });
                    }
                    staged_events.push(*event);
                    match event {
                        engine_common::ClockEventKind::Crow => {
                            let count = usize::from(crow_count.unwrap_or(1))
                                .clamp(1, engine_common::CLOCK_MAX_CROWS);
                            let mut members = BTreeSet::new();
                            for member in 0..count {
                                let id = format!("clock.crow:{member}");
                                present_actors.insert(id.clone());
                                spawned_actors.insert(id);
                                members.insert(member);
                            }
                            active_crow_members = Some(members);
                            // Newly triggered crow visits start scripted until the next
                            // simulation tick claims them for neural flock controls.
                            crow_visit_neural = false;
                            crow_human_controlled = false;
                        }
                        engine_common::ClockEventKind::Spider => {
                            present_actors.insert("clock.spider".into());
                            spawned_actors.insert("clock.spider".into());
                        }
                        _ => {}
                    }
                }
                spacewars_control::StageBeat::Brain { actor, brain } => {
                    if !capabilities.brain_swap {
                        return Err(SceneBrainFailure {
                            code: spacewars_control::ControlFailureCode::ActionUnavailable,
                            message: format!(
                                "cue beat #{idx} ({kind}): scenario {scenario_id:?} does not host hot-swappable brains"
                            ),
                        });
                    }
                    let op = crate::client_scenarios::WorkerSceneOp::Brain {
                        beat_index: idx,
                        request: spacewars_control::SceneBrainRequest::new(
                            actor.clone(),
                            brain.clone(),
                        ),
                    };
                    self.inner
                        .preflight_scene_cue_op(&op)
                        .map_err(|err| SceneBrainFailure {
                            code: err.code(),
                            message: format!("cue beat #{idx} ({kind}): {}", err.into_message()),
                        })?;
                    if initial_clock.is_some()
                        && let Some(rest) = actor.trim().strip_prefix("clock.crow:")
                        && let Ok(member) = rest.parse::<usize>()
                        && let Some(members) = &active_crow_members
                        && !crow_human_controlled
                    {
                        if !members.contains(&member) {
                            return Err(SceneBrainFailure {
                                code: spacewars_control::ControlFailureCode::InvalidRequest,
                                message: format!(
                                    "cue beat #{idx} ({kind}): clock.crow:{member} is not currently active in this visit"
                                ),
                            });
                        }
                        let wants_scripted = crate::creature_brain_host::is_scripted_spec(brain);
                        if crow_visit_neural && wants_scripted {
                            return Err(SceneBrainFailure {
                                code: spacewars_control::ControlFailureCode::ActionUnavailable,
                                message: format!(
                                    "cue beat #{idx} ({kind}): cannot switch an individual crow to scripted mid-visit while the neural flock is active; use clock.crow scripted to schedule scripted mode for the next visit"
                                ),
                            });
                        }
                        if !crow_visit_neural && !wants_scripted {
                            return Err(SceneBrainFailure {
                                code: spacewars_control::ControlFailureCode::ActionUnavailable,
                                message: format!(
                                    "cue beat #{idx} ({kind}): cannot switch an individual crow to C3 mid-visit while the flock is in scripted mode without respawning the flock; configure before the visit or target clock.crow"
                                ),
                            });
                        }
                    }
                }
                spacewars_control::StageBeat::Direct {
                    actor,
                    goal,
                    save_lease_as,
                } => {
                    if !capabilities.direct_and_clear {
                        return Err(SceneBrainFailure {
                            code: spacewars_control::ControlFailureCode::ActionUnavailable,
                            message: format!(
                                "cue beat #{idx} ({kind}): scenario {scenario_id:?} does not accept leased director goals"
                            ),
                        });
                    }
                    spacewars_control::validate_target_capabilities(
                        &goal.target,
                        "direct target",
                        capabilities,
                        scenario_id,
                        idx,
                    )
                    .map_err(|error| SceneBrainFailure {
                        code: spacewars_control::ControlFailureCode::InvalidRequest,
                        message: format!("cue beat #{idx} ({kind}): {error}"),
                    })?;
                    if let Some(face) = &goal.face {
                        spacewars_control::validate_target_capabilities(
                            face,
                            "direct face target",
                            capabilities,
                            scenario_id,
                            idx,
                        )
                        .map_err(|error| SceneBrainFailure {
                            code: spacewars_control::ControlFailureCode::InvalidRequest,
                            message: format!("cue beat #{idx} ({kind}): {error}"),
                        })?;
                    }
                    let op = crate::client_scenarios::WorkerSceneOp::Direct {
                        beat_index: idx,
                        request: spacewars_control::SceneDirectRequest::new(
                            actor.clone(),
                            goal.clone(),
                        ),
                        save_lease_as: save_lease_as.clone(),
                    };
                    self.inner
                        .preflight_scene_cue_op(&op)
                        .map_err(|err| SceneBrainFailure {
                            code: err.code(),
                            message: format!("cue beat #{idx} ({kind}): {}", err.into_message()),
                        })?;
                }
                spacewars_control::StageBeat::Clear { actor } => {
                    if !capabilities.direct_and_clear {
                        return Err(SceneBrainFailure {
                            code: spacewars_control::ControlFailureCode::ActionUnavailable,
                            message: format!(
                                "cue beat #{idx} ({kind}): scenario {scenario_id:?} does not hold director leases"
                            ),
                        });
                    }
                    let op = crate::client_scenarios::WorkerSceneOp::Clear {
                        beat_index: idx,
                        request: spacewars_control::SceneClearRequest::new(actor.clone()),
                    };
                    self.inner
                        .preflight_scene_cue_op(&op)
                        .map_err(|err| SceneBrainFailure {
                            code: err.code(),
                            message: format!("cue beat #{idx} ({kind}): {}", err.into_message()),
                        })?;
                }
                spacewars_control::StageBeat::Say {
                    actor, text, voice, ..
                } => {
                    if !capabilities.say {
                        return Err(SceneBrainFailure {
                            code: spacewars_control::ControlFailureCode::ActionUnavailable,
                            message: format!(
                                "cue beat #{idx} ({kind}): scenario {scenario_id:?} does not publish speech actors"
                            ),
                        });
                    }
                    let trimmed_actor = actor.trim();
                    if trimmed_actor.is_empty() {
                        return Err(SceneBrainFailure {
                            code: spacewars_control::ControlFailureCode::InvalidRequest,
                            message: format!(
                                "cue beat #{idx} ({kind}): scene say actor must not be empty"
                            ),
                        });
                    }
                    if !text.trim().is_empty() && !present_actors.contains(trimmed_actor) {
                        return Err(SceneBrainFailure {
                            code: spacewars_control::ControlFailureCode::InvalidRequest,
                            message: format!(
                                "cue beat #{idx} ({kind}): actor {trimmed_actor:?} is not currently present in scene"
                            ),
                        });
                    }
                    if voice.is_some() && !text.trim().is_empty() {
                        cue_queued_speech += 1;
                    }
                }
                spacewars_control::StageBeat::Sfx { .. } => {
                    cue_sfx_count += 1;
                    if cue_sfx_count > spacewars_control::LIVE_CUE_MAX_SFX {
                        return Err(SceneBrainFailure {
                            code: spacewars_control::ControlFailureCode::InvalidRequest,
                            message: format!(
                                "cue beat #{idx} ({kind}): scene cue exceeds maximum of {} sfx beats",
                                spacewars_control::LIVE_CUE_MAX_SFX
                            ),
                        });
                    }
                }
                spacewars_control::StageBeat::Caption { .. } => {
                    cue_queued_speech += 1;
                }
                spacewars_control::StageBeat::Camera {
                    mode,
                    target,
                    targets,
                    zoom,
                    padding,
                    offset,
                    ease_seconds,
                } => {
                    let cam_req = cue_camera_beat_request(
                        *mode,
                        target.clone(),
                        targets.clone(),
                        *zoom,
                        *padding,
                        *offset,
                        *ease_seconds,
                        request.camera_ttl_ms,
                    );
                    if let Err(error) = cam_req.validate() {
                        return Err(SceneBrainFailure {
                            code: spacewars_control::ControlFailureCode::InvalidRequest,
                            message: format!("cue beat #{idx} ({kind}): {error}"),
                        });
                    }
                    self.validate_camera_request_capabilities(&cam_req, idx)
                        .map_err(|err| SceneBrainFailure {
                            code: err.code,
                            message: format!("cue beat #{idx} ({kind}): {}", err.message),
                        })?;
                    let defers_to_spawned = cam_req.resolved_mode()
                        == spacewars_control::StageCameraMode::Focus
                        && matches!(
                            &cam_req.target,
                            Some(spacewars_control::DirectorTarget::Actor { id })
                                if spawned_actors.contains(id.trim())
                        );
                    if !defers_to_spawned {
                        preflight_cam
                            .apply_request(
                                &cam_req,
                                clamp_to_base_bounds,
                                &initial_scene,
                                &live_panes,
                                worker_tick,
                            )
                            .map_err(|message| SceneBrainFailure {
                                code: if message.contains("not found") {
                                    spacewars_control::ControlFailureCode::ActionUnavailable
                                } else {
                                    spacewars_control::ControlFailureCode::InvalidRequest
                                },
                                message: format!("cue beat #{idx} ({kind}): {message}"),
                            })?;
                    }
                }
                other => {
                    return Err(SceneBrainFailure {
                        code: spacewars_control::ControlFailureCode::InvalidRequest,
                        message: format!(
                            "cue beat #{idx} ({}): unsupported live cue beat",
                            other.kind_name()
                        ),
                    });
                }
            }
        }

        if cue_queued_speech > 0
            && !self
                .stage_audio
                .borrow()
                .can_enqueue_speech(cue_queued_speech, request.interrupt_speech)
        {
            return Err(SceneBrainFailure {
                code: spacewars_control::ControlFailureCode::ActionUnavailable,
                message: "live speech queue is full; wait for active speech to drain before queueing more voiced lines".into(),
            });
        }

        if deadline.is_some_and(|limit| Instant::now() >= limit) {
            return Err(SceneBrainFailure {
                code: spacewars_control::ControlFailureCode::Timeout,
                message: "scene cue expired before committing".into(),
            });
        }

        enum DeferredCueAudio {
            Sfx {
                sound: spacewars_control::StageSfxKind,
                volume: f32,
                pitch: f32,
            },
            VoicedSay {
                actor: String,
                text: String,
                style: spacewars_control::SpeechBubbleStyle,
                min_ttl_ms: u32,
                voice: String,
                rate_wpm: Option<u16>,
                pad_ms: Option<u32>,
            },
            VoicedCaption {
                text: String,
                explicit_hold_ms: Option<u32>,
                voice: Option<String>,
                rate_wpm: Option<u16>,
                pad_ms: Option<u32>,
            },
        }

        // Pass 2A — Worker-backed scenarios (Spacewars / Pizza): submit all
        // actor/lease ops and any live camera transform at ONE worker boundary
        // so bundled leases install on the exact same simulation tick (B2).
        if self.inner.has_simulation_worker() {
            let mut worker_ops = Vec::new();
            let mut scratch_speech = self.speech.borrow().clone();
            let mut speech_touched = false;
            let mut scratch_camera = self.live_camera.borrow().clone();
            let mut camera_touched = false;
            let mut deferred_audio: Vec<DeferredCueAudio> = Vec::new();
            let applied_beats = expanded.len();

            for (idx, beat) in expanded.into_iter().enumerate() {
                match beat {
                    spacewars_control::StageBeat::Brain { actor, brain } => {
                        worker_ops.push(crate::client_scenarios::WorkerSceneOp::Brain {
                            beat_index: idx,
                            request: spacewars_control::SceneBrainRequest::new(actor, brain),
                        });
                    }
                    spacewars_control::StageBeat::Direct {
                        actor,
                        goal,
                        save_lease_as,
                    } => {
                        worker_ops.push(crate::client_scenarios::WorkerSceneOp::Direct {
                            beat_index: idx,
                            request: spacewars_control::SceneDirectRequest::new(actor, goal),
                            save_lease_as,
                        });
                    }
                    spacewars_control::StageBeat::Clear { actor } => {
                        worker_ops.push(crate::client_scenarios::WorkerSceneOp::Clear {
                            beat_index: idx,
                            request: spacewars_control::SceneClearRequest::new(actor),
                        });
                    }
                    spacewars_control::StageBeat::Say {
                        actor,
                        text,
                        ttl_ms,
                        style,
                        voice,
                        rate_wpm,
                        ..
                    } => {
                        let trimmed_text = text.trim();
                        if let Some(voice_name) = voice
                            && !trimmed_text.is_empty()
                        {
                            deferred_audio.push(DeferredCueAudio::VoicedSay {
                                actor: actor.trim().to_owned(),
                                text: trimmed_text.to_owned(),
                                style,
                                min_ttl_ms: ttl_ms,
                                voice: voice_name,
                                rate_wpm,
                                pad_ms: request.speech_pad_ms,
                            });
                        } else {
                            scratch_speech.table.set(
                                actor.trim().to_owned(),
                                trimmed_text,
                                style,
                                ttl_ms,
                            );
                            scratch_speech.revision = scratch_speech.revision.wrapping_add(1);
                            speech_touched = true;
                        }
                    }
                    spacewars_control::StageBeat::Sfx {
                        sound,
                        volume,
                        pitch,
                        ..
                    } => {
                        deferred_audio.push(DeferredCueAudio::Sfx {
                            sound,
                            volume,
                            pitch,
                        });
                    }
                    spacewars_control::StageBeat::Caption {
                        text,
                        voice,
                        rate_wpm,
                        hold_seconds,
                        ..
                    } => {
                        let explicit_hold_ms = hold_seconds.map(|s| {
                            ((s * 1000.0).round() as u32).clamp(
                                spacewars_control::LIVE_CAPTION_MIN_DURATION_MS,
                                spacewars_control::LIVE_CAPTION_MAX_DURATION_MS,
                            )
                        });
                        deferred_audio.push(DeferredCueAudio::VoicedCaption {
                            text: text.trim().to_owned(),
                            explicit_hold_ms,
                            voice,
                            rate_wpm,
                            pad_ms: request.speech_pad_ms,
                        });
                    }
                    spacewars_control::StageBeat::Camera {
                        mode,
                        target,
                        targets,
                        zoom,
                        padding,
                        offset,
                        ease_seconds,
                    } => {
                        let cam_req = cue_camera_beat_request(
                            mode,
                            target,
                            targets,
                            zoom,
                            padding,
                            offset,
                            ease_seconds,
                            request.camera_ttl_ms,
                        );
                        scratch_camera
                            .apply_request(
                                &cam_req,
                                clamp_to_base_bounds,
                                &initial_scene,
                                &live_panes,
                                worker_tick,
                            )
                            .map_err(|message| SceneBrainFailure {
                                code: if message.contains("not found") {
                                    spacewars_control::ControlFailureCode::ActionUnavailable
                                } else {
                                    spacewars_control::ControlFailureCode::InvalidRequest
                                },
                                message: format!("cue beat #{idx} (camera): {message}"),
                            })?;
                        camera_touched = true;
                    }
                    _ => {}
                }
            }

            if deadline.is_some_and(|limit| Instant::now() >= limit) {
                return Err(SceneBrainFailure {
                    code: spacewars_control::ControlFailureCode::Timeout,
                    message: "scene cue expired before submitting to simulation worker".into(),
                });
            }

            let mut leases = std::collections::BTreeMap::new();
            let mut worker_state: Option<spacewars_control::SceneState> = None;

            if !worker_ops.is_empty() {
                let cam_payload = camera_touched
                    .then(|| (scratch_camera.active_transform(), scratch_camera.revision()));
                match self
                    .inner
                    .apply_worker_scene_ops_before(&worker_ops, cam_payload, deadline)
                {
                    Some(Ok(ops_res)) => {
                        leases = ops_res.leases;
                        worker_state = Some(ops_res.state);
                    }
                    Some(Err(err)) => {
                        return Err(SceneBrainFailure {
                            code: err.code(),
                            message: err.into_message(),
                        });
                    }
                    None => {
                        return Err(SceneBrainFailure {
                            code: spacewars_control::ControlFailureCode::ActionUnavailable,
                            message: format!(
                                "worker scenario {scenario_id:?} does not support atomic scene ops"
                            ),
                        });
                    }
                }
            } else if camera_touched
                && !self.inner.set_live_camera_transform(
                    scratch_camera.active_transform(),
                    scratch_camera.revision(),
                    true,
                    deadline,
                )
            {
                return Err(SceneBrainFailure {
                    code: spacewars_control::ControlFailureCode::Timeout,
                    message: "simulation worker did not apply cue camera update before deadline"
                        .into(),
                });
            }

            let committed_tick = worker_state
                .as_ref()
                .map(|s| s.tick)
                .unwrap_or_else(|| self.authoritative_worker_tick(initial_scene.tick));
            if speech_touched {
                scratch_speech.last_worker_tick = Some(committed_tick);
                *self.speech.borrow_mut() = scratch_speech;
            }
            if camera_touched {
                scratch_camera.set_last_worker_tick(committed_tick);
                *self.live_camera.borrow_mut() = scratch_camera;
            }
            if request.interrupt_speech || !deferred_audio.is_empty() {
                let mut audio = self.stage_audio.borrow_mut();
                if request.interrupt_speech {
                    audio.interrupt_speech();
                }
                let mut sfx_batch = Vec::new();
                for op in deferred_audio {
                    match op {
                        DeferredCueAudio::Sfx {
                            sound,
                            volume,
                            pitch,
                        } => {
                            sfx_batch.push((sound, volume, pitch));
                        }
                        DeferredCueAudio::VoicedSay {
                            actor,
                            text,
                            style,
                            min_ttl_ms,
                            voice,
                            rate_wpm,
                            pad_ms,
                        } => {
                            let _ = audio.enqueue_voiced_say(
                                actor, text, style, min_ttl_ms, voice, rate_wpm, None, pad_ms,
                                false,
                            );
                        }
                        DeferredCueAudio::VoicedCaption {
                            text,
                            explicit_hold_ms,
                            voice,
                            rate_wpm,
                            pad_ms,
                        } => {
                            let _ = audio.enqueue_voiced_caption(
                                text,
                                explicit_hold_ms,
                                voice,
                                rate_wpm,
                                pad_ms,
                                false,
                                false,
                            );
                        }
                    }
                }
                audio.play_sfx_batch(&sfx_batch);
            }

            let state = if let Some(mut state) = worker_state {
                self.annotate_scene_state(&mut state);
                state.scenario_revision = revision;
                state.paused = paused;
                state.game_over |= self.is_game_over();
                state
            } else {
                self.scene_state_snapshot(revision, paused)
            };
            return Ok(spacewars_control::SceneCueResult {
                schema_version: spacewars_control::SCENE_STATE_SCHEMA_VERSION,
                applied_beats,
                leases,
                camera: state.camera.clone(),
                state,
            });
        }

        // Pass 2B — Synchronous (non-worker) scenarios: snapshot speech, camera,
        // and director leases so any unexpected runtime failure rolls back
        // completely without leaving partial mutations (B3).
        let saved_speech = self.speech.borrow().clone();
        let saved_camera = self.live_camera.borrow().clone();
        let saved_leases = self.inner.snapshot_leases();
        let mut leases = std::collections::BTreeMap::new();
        let mut deferred_audio: Vec<DeferredCueAudio> = Vec::new();
        let mut applied_beats = 0usize;

        let apply_result: Result<(), SceneBrainFailure> = (|| {
            for (idx, beat) in expanded.into_iter().enumerate() {
                if deadline.is_some_and(|limit| Instant::now() >= limit) {
                    return Err(SceneBrainFailure {
                        code: spacewars_control::ControlFailureCode::Timeout,
                        message: format!("scene cue timed out before beat #{idx}"),
                    });
                }
                let kind = beat.kind_name();
                match beat {
                    spacewars_control::StageBeat::Trigger {
                        event,
                        crow_count,
                        flat_stage,
                        entry_side,
                    } => {
                        let expected_event_id =
                            self.inner.clock_state().map_or(0, |clock| clock.event_id);
                        let trigger_req = spacewars_control::ClockTriggerRequest {
                            schema_version: spacewars_control::CLOCK_STATE_SCHEMA_VERSION,
                            event,
                            expected_scenario_revision: revision,
                            expected_event_id,
                            crow_count,
                            flat_stage,
                            entry_side,
                        };
                        if !self.apply_clock_trigger(&trigger_req) {
                            return Err(SceneBrainFailure {
                                code: spacewars_control::ControlFailureCode::ActionUnavailable,
                                message: format!(
                                    "cue beat #{idx} ({kind}): clock trigger {:?} was refused by current clock state",
                                    event.as_str()
                                ),
                            });
                        }
                    }
                    spacewars_control::StageBeat::Brain { actor, brain } => {
                        let req = spacewars_control::SceneBrainRequest::new(actor, brain);
                        self.apply_brain_swap(&req, revision, paused, deadline)
                            .map_err(|err| SceneBrainFailure {
                                code: err.code,
                                message: format!("cue beat #{idx} ({kind}): {}", err.message),
                            })?;
                    }
                    spacewars_control::StageBeat::Direct {
                        actor,
                        goal,
                        save_lease_as,
                    } => {
                        let req = spacewars_control::SceneDirectRequest::new(actor, goal);
                        let res = self
                            .apply_direct(&req, revision, paused, deadline)
                            .map_err(|err| SceneBrainFailure {
                                code: err.code,
                                message: format!("cue beat #{idx} ({kind}): {}", err.message),
                            })?;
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
                    spacewars_control::StageBeat::Clear { actor } => {
                        let req = spacewars_control::SceneClearRequest::new(actor);
                        self.apply_clear(&req, revision, paused, deadline)
                            .map_err(|err| SceneBrainFailure {
                                code: err.code,
                                message: format!("cue beat #{idx} ({kind}): {}", err.message),
                            })?;
                    }
                    spacewars_control::StageBeat::Say {
                        actor,
                        text,
                        ttl_ms,
                        style,
                        voice,
                        rate_wpm,
                        ..
                    } => {
                        let trimmed_text = text.trim();
                        if let Some(voice_name) = voice
                            && !trimmed_text.is_empty()
                        {
                            // Verify actor is present post-trigger before deferring voiced audio.
                            let trimmed_actor = actor.trim();
                            let snap = self.scene_state_snapshot(revision, paused);
                            if !snap.actors.iter().any(|a| a.id == trimmed_actor) {
                                return Err(SceneBrainFailure {
                                    code: spacewars_control::ControlFailureCode::InvalidRequest,
                                    message: format!(
                                        "cue beat #{idx} ({kind}): actor {trimmed_actor:?} is not currently present in scene"
                                    ),
                                });
                            }
                            deferred_audio.push(DeferredCueAudio::VoicedSay {
                                actor: trimmed_actor.to_owned(),
                                text: trimmed_text.to_owned(),
                                style,
                                min_ttl_ms: ttl_ms,
                                voice: voice_name,
                                rate_wpm,
                                pad_ms: request.speech_pad_ms,
                            });
                        } else {
                            let mut req =
                                spacewars_control::SceneSayRequest::new(actor, text, ttl_ms);
                            req.style = style;
                            self.apply_say(&req, revision, paused).map_err(|err| {
                                SceneBrainFailure {
                                    code: err.code,
                                    message: format!("cue beat #{idx} ({kind}): {}", err.message),
                                }
                            })?;
                        }
                    }
                    spacewars_control::StageBeat::Sfx {
                        sound,
                        volume,
                        pitch,
                        ..
                    } => {
                        deferred_audio.push(DeferredCueAudio::Sfx {
                            sound,
                            volume,
                            pitch,
                        });
                    }
                    spacewars_control::StageBeat::Caption {
                        text,
                        voice,
                        rate_wpm,
                        hold_seconds,
                        ..
                    } => {
                        let explicit_hold_ms = hold_seconds.map(|s| {
                            ((s * 1000.0).round() as u32).clamp(
                                spacewars_control::LIVE_CAPTION_MIN_DURATION_MS,
                                spacewars_control::LIVE_CAPTION_MAX_DURATION_MS,
                            )
                        });
                        deferred_audio.push(DeferredCueAudio::VoicedCaption {
                            text: text.trim().to_owned(),
                            explicit_hold_ms,
                            voice,
                            rate_wpm,
                            pad_ms: request.speech_pad_ms,
                        });
                    }
                    spacewars_control::StageBeat::Camera {
                        mode,
                        target,
                        targets,
                        zoom,
                        padding,
                        offset,
                        ease_seconds,
                    } => {
                        let req = cue_camera_beat_request(
                            mode,
                            target,
                            targets,
                            zoom,
                            padding,
                            offset,
                            ease_seconds,
                            request.camera_ttl_ms,
                        );
                        self.apply_camera(&req, revision, paused, viewport, deadline)
                            .map_err(|err| SceneBrainFailure {
                                code: err.code,
                                message: format!("cue beat #{idx} ({kind}): {}", err.message),
                            })?;
                    }
                    other => {
                        return Err(SceneBrainFailure {
                            code: spacewars_control::ControlFailureCode::InvalidRequest,
                            message: format!(
                                "cue beat #{idx} ({}): unsupported live cue beat",
                                other.kind_name()
                            ),
                        });
                    }
                }
                applied_beats += 1;
            }
            Ok(())
        })();

        if let Err(err) = apply_result {
            *self.speech.borrow_mut() = saved_speech;
            *self.live_camera.borrow_mut() = saved_camera;
            if let Some(leases_snapshot) = saved_leases {
                self.inner.restore_leases(leases_snapshot);
            }
            return Err(err);
        }

        if request.interrupt_speech || !deferred_audio.is_empty() {
            let mut audio = self.stage_audio.borrow_mut();
            if request.interrupt_speech {
                audio.interrupt_speech();
            }
            let mut sfx_batch = Vec::new();
            for op in deferred_audio {
                match op {
                    DeferredCueAudio::Sfx {
                        sound,
                        volume,
                        pitch,
                    } => {
                        sfx_batch.push((sound, volume, pitch));
                    }
                    DeferredCueAudio::VoicedSay {
                        actor,
                        text,
                        style,
                        min_ttl_ms,
                        voice,
                        rate_wpm,
                        pad_ms,
                    } => {
                        let _ = audio.enqueue_voiced_say(
                            actor, text, style, min_ttl_ms, voice, rate_wpm, None, pad_ms, false,
                        );
                    }
                    DeferredCueAudio::VoicedCaption {
                        text,
                        explicit_hold_ms,
                        voice,
                        rate_wpm,
                        pad_ms,
                    } => {
                        let _ = audio.enqueue_voiced_caption(
                            text,
                            explicit_hold_ms,
                            voice,
                            rate_wpm,
                            pad_ms,
                            false,
                            false,
                        );
                    }
                }
            }
            audio.play_sfx_batch(&sfx_batch);
        }

        let state = self.scene_state_snapshot(revision, paused);
        Ok(spacewars_control::SceneCueResult {
            schema_version: spacewars_control::SCENE_STATE_SCHEMA_VERSION,
            applied_beats,
            leases,
            camera: state.camera.clone(),
            state,
        })
    }

    pub(crate) fn scene_state_snapshot(
        &self,
        revision: u64,
        paused: bool,
    ) -> spacewars_control::SceneState {
        let mut state = self
            .inner
            .scene_state()
            .unwrap_or_else(|| spacewars_control::SceneState {
                schema_version: spacewars_control::SCENE_STATE_SCHEMA_VERSION,
                scenario: self.registration().id.into(),
                scenario_revision: revision,
                tick: self
                    .inner
                    .simulation_worker_updates()
                    .unwrap_or(self.fallback_sim_ticks),
                paused,
                game_over: self.is_game_over(),
                camera: None,
                audio: None,
                clock: None,
                spacewars: None,
                actors: Vec::new(),
                completed_leases: Vec::new(),
            });
        self.annotate_scene_state(&mut state);
        state.scenario_revision = revision;
        state.paused = paused;
        state.game_over |= self.is_game_over();
        state
    }

    pub(crate) fn apply_say(
        &mut self,
        request: &spacewars_control::SceneSayRequest,
        revision: u64,
        paused: bool,
    ) -> Result<spacewars_control::SceneSayResult, SceneBrainFailure> {
        if let Err(error) = request.validate() {
            return Err(SceneBrainFailure {
                code: spacewars_control::ControlFailureCode::InvalidRequest,
                message: error.to_string(),
            });
        }
        let actor = request.actor.trim().to_owned();
        let mut state = self.scene_state_snapshot(revision, paused);
        let trimmed = request.text.trim();
        if !trimmed.is_empty() && !state.actors.iter().any(|a| a.id == actor) {
            return Err(SceneBrainFailure {
                code: spacewars_control::ControlFailureCode::InvalidRequest,
                message: format!("actor {actor:?} is not currently present in scene"),
            });
        }
        if let Some(voice) = &request.voice
            && !trimmed.is_empty()
        {
            self.stage_audio
                .borrow_mut()
                .enqueue_voiced_say(
                    actor.clone(),
                    trimmed.to_owned(),
                    request.style,
                    request.ttl_ms,
                    voice.clone(),
                    request.rate_wpm,
                    request.hold_ms,
                    request.pad_ms,
                    request.interrupt,
                )
                .map_err(|message| SceneBrainFailure {
                    code: spacewars_control::ControlFailureCode::ActionUnavailable,
                    message,
                })?;
            let state = self.scene_state_snapshot(revision, paused);
            return Ok(spacewars_control::SceneSayResult {
                schema_version: spacewars_control::SCENE_STATE_SCHEMA_VERSION,
                actor,
                text: Some(trimmed.to_owned()),
                style: request.style,
                ttl_ms: request.ttl_ms,
                voiced: true,
                state,
            });
        }
        if request.interrupt {
            self.stage_audio.borrow_mut().interrupt_speech();
        }
        let text = {
            let mut speech = self.speech.borrow_mut();
            let text = speech
                .table
                .set(actor.clone(), trimmed, request.style, request.ttl_ms);
            if self.inner.has_simulation_worker() {
                speech.last_worker_tick = Some(state.tick);
            }
            speech.revision = speech.revision.wrapping_add(1);
            text
        };
        for a in &mut state.actors {
            a.saying = None;
        }
        self.speech.borrow().table.annotate_scene(&mut state);
        state.audio = self.stage_audio.borrow().snapshot();
        Ok(spacewars_control::SceneSayResult {
            schema_version: spacewars_control::SCENE_STATE_SCHEMA_VERSION,
            actor,
            text,
            style: request.style,
            ttl_ms: request.ttl_ms,
            voiced: false,
            state,
        })
    }

    pub(crate) fn apply_sfx(
        &mut self,
        request: &spacewars_control::SceneSfxRequest,
        revision: u64,
        paused: bool,
        deadline: Option<Instant>,
    ) -> Result<spacewars_control::SceneSfxResult, SceneBrainFailure> {
        if deadline.is_some_and(|limit| Instant::now() >= limit) {
            return Err(SceneBrainFailure {
                code: spacewars_control::ControlFailureCode::Timeout,
                message: "scene sfx expired before the host applied it".into(),
            });
        }
        if let Err(error) = request.validate() {
            return Err(SceneBrainFailure {
                code: spacewars_control::ControlFailureCode::InvalidRequest,
                message: error.to_string(),
            });
        }
        let (duration_ms, output_available) =
            self.stage_audio
                .borrow_mut()
                .play_sfx(request.sound, request.volume, request.pitch);
        let state = self.scene_state_snapshot(revision, paused);
        Ok(spacewars_control::SceneSfxResult {
            schema_version: spacewars_control::SCENE_STATE_SCHEMA_VERSION,
            sound: request.sound,
            volume: request.volume,
            pitch: request.pitch,
            duration_ms,
            output_available,
            state,
        })
    }

    pub(crate) fn apply_caption(
        &mut self,
        request: &spacewars_control::SceneCaptionRequest,
        revision: u64,
        paused: bool,
        deadline: Option<Instant>,
    ) -> Result<spacewars_control::SceneCaptionResult, SceneBrainFailure> {
        if deadline.is_some_and(|limit| Instant::now() >= limit) {
            return Err(SceneBrainFailure {
                code: spacewars_control::ControlFailureCode::Timeout,
                message: "scene caption expired before the host applied it".into(),
            });
        }
        if let Err(error) = request.validate() {
            return Err(SceneBrainFailure {
                code: spacewars_control::ControlFailureCode::InvalidRequest,
                message: error.to_string(),
            });
        }
        let trimmed = request.text.trim();
        let (text, duration_ms, spoken, output_available) = if request.should_speak() {
            let mut audio = self.stage_audio.borrow_mut();
            audio
                .enqueue_voiced_caption(
                    trimmed.to_owned(),
                    request.duration_ms,
                    request.voice.clone(),
                    request.rate_wpm,
                    request.pad_ms,
                    request.hide_bar,
                    request.interrupt,
                )
                .map_err(|message| SceneBrainFailure {
                    code: spacewars_control::ControlFailureCode::ActionUnavailable,
                    message,
                })?;
            let reported_ms = request
                .duration_ms
                .unwrap_or_else(|| crate::stage_audio::readable_caption_duration_ms(trimmed));
            (
                Some(trimmed.to_owned()),
                reported_ms,
                true,
                audio.output_available(),
            )
        } else {
            let mut audio = self.stage_audio.borrow_mut();
            let resolved_ms = request
                .duration_ms
                .unwrap_or(spacewars_control::LIVE_CAPTION_DEFAULT_DURATION_MS);
            let shown = audio.set_caption_immediate(&request.text, resolved_ms, request.interrupt);
            let dur = if shown.is_some() { resolved_ms } else { 0 };
            (shown, dur, false, audio.output_available())
        };
        let state = self.scene_state_snapshot(revision, paused);
        Ok(spacewars_control::SceneCaptionResult {
            schema_version: spacewars_control::SCENE_STATE_SCHEMA_VERSION,
            text,
            duration_ms,
            spoken,
            output_available,
            state,
        })
    }

    pub(crate) fn registration(&self) -> &'static ScenarioRegistration {
        self.inner.registration()
    }

    pub(crate) fn tick_model(&self) -> TickModel {
        self.inner.tick_model()
    }

    pub(crate) fn step(&mut self, actions: &[Action], dt: Duration) -> StepResult {
        let result = self.inner.step(actions, dt);
        if !dt.is_zero() && !self.inner.has_simulation_worker() {
            self.fallback_sim_ticks = self.fallback_sim_ticks.saturating_add(1);
            let mut speech = self.speech.borrow_mut();
            if speech.table.tick_all() {
                speech.revision = speech.revision.wrapping_add(1);
            }
        }
        result
    }

    pub(crate) fn zoom_player_in(&mut self, player: usize) {
        self.inner.zoom_player_in(player);
    }

    pub(crate) fn zoom_player_out(&mut self, player: usize) {
        self.inner.zoom_player_out(player);
    }

    fn is_game_over(&self) -> bool {
        self.inner.is_game_over()
    }

    pub(crate) fn actions(
        &self,
        input: &mut ClientInput,
        benchmark_active: bool,
        input_projections: &[render::FrameProjection],
    ) -> Vec<Action> {
        let mut actions = self.inner.map_input(input, benchmark_active);
        actions.extend(self.pointer_actions(input, input_projections));
        actions
    }

    fn pointer_actions(
        &self,
        input: &mut ClientInput,
        input_projections: &[render::FrameProjection],
    ) -> Vec<Action> {
        if self.registration().capabilities.pointer_input {
            input
                .take_pointer_events()
                .into_iter()
                .filter_map(|event| {
                    render::unproject_pointer(input_projections, event.position, event.phase)
                })
                .map(Action::Pointer)
                .collect()
        } else {
            input.discard_pointer_events();
            Vec::new()
        }
    }

    pub(crate) fn benchmark_counts(&self) -> BenchmarkCounts {
        self.inner.benchmark_counts().unwrap_or_default()
    }

    pub(crate) fn benchmark_step_metrics(&self) -> BenchmarkStepMetrics {
        self.inner.benchmark_step_metrics().unwrap_or_default()
    }

    #[cfg(test)]
    pub(crate) fn render_frame(&self) -> RenderFrame {
        self.render_frames(BENCHMARK_VIEWPORT)
            .into_iter()
            .next()
            .unwrap_or_default()
    }

    pub(crate) fn render_frames(&self, viewport: Viewport) -> Vec<RenderFrame> {
        self.render_frames_with_camera(viewport, None)
    }

    /// Renders the scenario's frames, optionally applying a purely visual
    /// per-pane camera override BEFORE scenario culling, starfields, minimap
    /// footprints, and host speech-bubble composition so terrain stays loaded
    /// and bubbles stay upright, crisp, and contained inside zoomed shots.
    pub(crate) fn render_frames_with_camera(
        &self,
        viewport: Viewport,
        camera_override: Option<&crate::client_scenarios::CameraOverrideFn<'_>>,
    ) -> Vec<RenderFrame> {
        self.render_frames_with_camera_and_bubbles(viewport, camera_override)
            .0
    }

    /// Renders frames with an optional per-pane camera override and also
    /// returns the viewport-pixel bounding boxes `[x0, y0, x1, y1]` of every
    /// speech bubble actually rendered on screen.
    pub(crate) fn render_frames_with_camera_and_bubbles(
        &self,
        viewport: Viewport,
        camera_override: Option<&crate::client_scenarios::CameraOverrideFn<'_>>,
    ) -> (Vec<RenderFrame>, Vec<[f32; 4]>) {
        let mut frames = if let Some(transform) = camera_override {
            self.inner
                .render_frames_with_camera(viewport, Some(transform))
        } else if crate::gpu_scene::requested()
            && let Some(frames) = crate::gpu_scene::source_control::render(|points| {
                self.inner.render_frames_pooled(viewport, points)
            })
        {
            frames
        } else {
            self.inner.render_frames(viewport)
        };
        let layout = self.frame_layout();
        let mut bubble_rects = Vec::new();
        if !self.speech.borrow().table.is_empty()
            && let Some(state) = self.inner.scene_state()
        {
            self.sync_worker_speech_for_tick(state.tick);
            let speech = self.speech.borrow();
            if !speech.table.is_empty() {
                bubble_rects = crate::director::overlay_speech_bubbles(
                    &mut frames,
                    viewport,
                    layout,
                    &state,
                    &speech.table,
                );
            }
        }
        (frames, bubble_rects)
    }

    /// Renders per-guest tailored views with the same host-level speech bubble
    /// composition applied to the host's own player views.
    ///
    /// Live camera directing scope: tailored per-seat guest views (such as
    /// remote Spacewars seats) deliberately retain each guest's own native seat
    /// camera so directing the host's screen does not hijack another human
    /// player's flight viewport, whereas shared-frame mirror scenarios (such as
    /// Clock or Pizza) mirror the host's directed frames directly.
    pub(crate) fn render_guest_views(
        &mut self,
        targets: &[crate::stations::remote::GuestViewTarget],
    ) -> Option<Vec<(u64, Vec<RenderFrame>)>> {
        let mut per_guest = self.inner.render_guest_views(targets)?;
        if !self.speech.borrow().table.is_empty()
            && let Some(state) = self.inner.scene_state()
        {
            self.sync_worker_speech_for_tick(state.tick);
            let speech = self.speech.borrow();
            if !speech.table.is_empty() {
                let layout = self.frame_layout();
                for (guest_id, frames) in &mut per_guest {
                    let vp = targets
                        .iter()
                        .find(|t| t.guest_id == *guest_id)
                        .map(|t| {
                            Viewport::new(
                                f32::from(t.viewport.0.max(160)),
                                f32::from(t.viewport.1.max(120)),
                            )
                        })
                        .unwrap_or_else(|| Viewport::new(800.0, 480.0));
                    crate::director::overlay_speech_bubbles(
                        frames,
                        vp,
                        layout,
                        &state,
                        &speech.table,
                    );
                }
            }
        }
        Some(per_guest)
    }

    /// Hands back a picture the GPU scene has drawn: to the scenario, whose
    /// simulation worker may take it, or else to the pooled sources.
    pub(crate) fn recycle_frames(&self, frames: Vec<RenderFrame>) {
        if let Some(frames) = self.inner.recycle_frames(frames) {
            crate::gpu_scene::source_control::recycle(frames);
        }
    }

    pub(crate) fn native_video_frame(&self) -> Option<NativeVideoFrame<'_>> {
        self.inner.native_video_frame()
    }

    pub(crate) fn render_frames_reference(&self, viewport: Viewport) -> Option<Vec<RenderFrame>> {
        self.inner.render_frames_reference(viewport)
    }

    fn realtime_video_consumer(&self) -> Option<RealtimeVideoConsumer> {
        self.inner.realtime_video_consumer()
    }

    fn has_realtime_runtime(&self) -> bool {
        self.realtime_video_consumer().is_some()
    }

    fn publish_realtime_actions(&self, actions: &[Action], observed_at: Instant) {
        self.inner.publish_realtime_actions(actions, observed_at);
    }

    fn set_realtime_paused(&self, paused: bool) {
        self.inner.set_realtime_paused(paused);
    }

    fn release_realtime_audio(&mut self) -> bool {
        let _ = self.stage_audio.borrow_mut().release_output_device();
        self.inner.release_realtime_audio()
    }

    fn reattach_realtime_audio(&mut self) {
        self.inner.reattach_realtime_audio();
    }

    fn shutdown_realtime(&mut self) {
        self.stage_audio.borrow_mut().reset();
        self.inner.shutdown_realtime();
    }

    fn record_realtime_displayed_loop_iteration(&self) {
        self.inner.record_realtime_displayed_loop_iteration();
    }

    fn realtime_telemetry(&self) -> Option<RealtimeTelemetry> {
        self.inner.realtime_telemetry()
    }

    fn runtime_error(&self) -> Option<String> {
        self.inner.runtime_error()
    }

    pub(crate) fn frame_layout(&self) -> render::FrameLayout {
        self.inner.frame_layout()
    }

    fn set_viewport(&mut self, viewport: Viewport) {
        self.last_viewport.set(viewport);
        self.inner.set_viewport(viewport);
    }

    pub(crate) fn center_panel_state(
        &self,
        paused: bool,
        benchmark_active: bool,
        performance_text: &str,
    ) -> Option<CenterPanelState> {
        self.inner
            .center_panel_state(paused, benchmark_active, performance_text)
    }

    #[cfg(test)]
    fn as_any(&self) -> &dyn std::any::Any {
        self.inner.as_any()
    }

    #[cfg(test)]
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self.inner.as_any_mut()
    }
}

pub(crate) fn set_center_panel(window: &MainWindow, state: Option<CenterPanelState>) {
    let Some(state) = state else {
        window.set_spacewars_ui_visible(false);
        return;
    };

    window.set_spacewars_ui_visible(true);
    window.set_p1_name(SharedString::from(state.player_1.name));
    window.set_p1_status(SharedString::from(state.player_1.status));
    window.set_p1_status_fraction(state.player_1.status_fraction);
    window.set_p1_color(brush_from_core_color(state.player_1.color));
    window.set_p2_name(SharedString::from(state.player_2.name));
    window.set_p2_status(SharedString::from(state.player_2.status));
    window.set_p2_status_fraction(state.player_2.status_fraction);
    window.set_p2_color(brush_from_core_color(state.player_2.color));
    window.set_planet_score_label(SharedString::from(state.planet_score_label));
    window.set_p1_planet_fraction(state.player_1_planet_fraction);
    window.set_p2_planet_fraction(state.player_2_planet_fraction);
    window.set_p1_planet_score_text(SharedString::from(state.player_1_planet_score));
    window.set_free_planet_score_text(SharedString::from(state.free_planet_score));
    window.set_p2_planet_score_text(SharedString::from(state.player_2_planet_score));
    window.set_spacewars_message_text(SharedString::from(state.message_text));
    window.set_spacewars_performance_text(SharedString::from(state.performance_text));
}

fn brush_from_core_color(color: CoreColor) -> Brush {
    Brush::SolidColor(SlintColor::from_argb_f32(
        color.a.clamp(0.0, 1.0),
        color.r.clamp(0.0, 1.0),
        color.g.clamp(0.0, 1.0),
        color.b.clamp(0.0, 1.0),
    ))
}

fn effective_nes_launch_settings(settings: &Settings, linked_nes: bool) -> Settings {
    if !linked_nes {
        return settings.clone();
    }
    let mut manual_settings = settings.clone();
    manual_settings.nes.smb_player_mode = engine_common::NesSmbPlayerMode::Human;
    manual_settings.creature_brains.nes_brain = None;
    manual_settings
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_common::RenderPoint;
    use engine_core::SpacewarsConfig;
    use scenario_spacewars::{ShipForm, SpacewarsState};

    use crate::client_scenarios::{PizzaClientScenario, SpacewarsClientScenario};
    use crate::input::ScreenPointerEvent;

    const TEST_VIEWPORT: Viewport = Viewport::new(1280.0, 720.0);

    #[test]
    fn crow_visit_rejects_duplicate_trigger_but_leaves_other_events_available() {
        use engine_common::ClockEventKind;
        use scenario_clock::{ClockAction, ClockReading};
        let mut scenario = hosted_scenario("clock", 42).unwrap();
        scenario.step(
            &[
                ClockAction::set_reading(ClockReading::new(12, 34, 0).unwrap()),
                ClockAction::preview_event(ClockEventKind::Crow),
            ],
            Duration::ZERO,
        );
        for _ in 0..121 {
            scenario.step(&[], Duration::from_millis(16));
        }
        let mut controls = ScenarioControls::default();
        controls.publish_clock_state(&scenario, 7, false);
        assert!(controls.clock_state().unwrap().can_trigger);
        assert!(!controls.request_clock_event(ClockEventKind::Crow));
        assert!(controls.request_clock_event(ClockEventKind::Rain));
    }

    #[test]
    fn player_duck_allows_shared_events_but_not_private_arena_requests() {
        use engine_common::ClockEventKind;
        use scenario_clock::{ClockAction, ClockReading};
        let mut scenario = hosted_scenario("clock", 42).unwrap();
        scenario.step(
            &[
                ClockAction::set_reading(ClockReading::new(12, 34, 56).unwrap()),
                ClockAction::toggle_player_duck(1),
            ],
            Duration::ZERO,
        );
        let mut controls = ScenarioControls::default();
        controls.publish_clock_state(&scenario, 7, false);
        // This course occupies both planting sites. A storm alone can
        // share it, but planting must wait until a bank is free.
        let state = controls.clock_state().unwrap();
        let planting = state
            .events
            .iter()
            .find(|e| e.kind == ClockEventKind::Evergreen)
            .unwrap();
        assert_eq!(
            planting.blocked_by_arena,
            Some(engine_common::ClockArenaUnavailable::Placement)
        );
        // The spider, crow, tanks, and shared events can run beside the
        // player's duck; private arena events and a second duck wait.
        for event in ClockEventKind::ALL {
            let expected = matches!(
                event,
                ClockEventKind::Falling
                    | ClockEventKind::Meltdown
                    | ClockEventKind::ColorCycle
                    | ClockEventKind::Marquee
                    | ClockEventKind::DigitSlide
                    | ClockEventKind::CellSwap
                    | ClockEventKind::Rain
                    | ClockEventKind::Snow
                    | ClockEventKind::Crow
                    | ClockEventKind::Spider
                    | ClockEventKind::Explosion
                    | ClockEventKind::Aquarium
                    | ClockEventKind::Grass
                    | ClockEventKind::SlotMachine
                    | ClockEventKind::Coins
                    | ClockEventKind::NewYear
                    | ClockEventKind::NightSky
                    | ClockEventKind::Tanks
            );
            assert_eq!(controls.request_clock_event(event), expected, "{event:?}");
            if expected {
                assert!(
                    !controls.request_clock_event(event),
                    "only one queued control"
                );
                controls.request = None;
            }
        }
        // Duck-first admission leaves Clock in `cooldown` (`can_trigger == false`);
        // `ScenarioControls::request_clock_event(Spider)` must still accept Spider
        // immediately alongside Duck, matching Crow's co-staging exception.
        let mut cooldown_clock = controls.clock_state().unwrap();
        cooldown_clock.lifecycle = "cooldown".into();
        cooldown_clock.can_trigger = false;
        cooldown_clock.event_kind = None;
        controls.clock_state = Some(cooldown_clock);
        assert!(controls.request_clock_event(ClockEventKind::Spider));
        controls.request = None;
        controls.publish_clock_state(&scenario, 7, true);
        assert!(!controls.request_clock_event(ClockEventKind::Marquee));
        assert!(
            controls.request_clock_activity(scenario_clock::ClockActivity::Event(
                ClockEventKind::Marquee
            ))
        );
    }

    #[test]
    fn while_the_time_is_unknown_only_digit_events_wait() {
        use engine_common::ClockEventKind;
        use scenario_clock::ClockAction;
        let mut scenario = hosted_scenario("clock", 42).unwrap();
        scenario.step(&[ClockAction::set_time_unknown()], Duration::ZERO);
        let mut controls = ScenarioControls::default();
        controls.publish_clock_state(&scenario, 7, false);
        assert!(controls.clock_state().unwrap().can_trigger);
        assert!(!controls.request_clock_event(ClockEventKind::Falling));
        assert!(controls.request_clock_event(ClockEventKind::Rain));
        controls.request = None;
        // The pause menu's Play still reaches the Clock, which says why an
        // event on the digits has to wait.
        use scenario_clock::{ActivityOutlook, ActivityRefusal, ClockActivity};
        controls.publish_clock_state(&scenario, 7, true);
        let falling = ClockActivity::Event(ClockEventKind::Falling);
        assert_eq!(
            controls.clock_activity_outlook(falling),
            Some(ActivityOutlook::Refused(ActivityRefusal::TimeUnknown))
        );
        assert!(controls.request_clock_activity(falling));
    }

    /// Steps `scenario`, the Clock, once, as the host loop does.
    fn step_clock(
        scenario: &mut HostedScenario,
        input: &mut ClientInput,
        controls: &mut ScenarioControls,
        paused: &mut bool,
    ) -> HostStepResult {
        let tick_model = scenario.tick_model();
        let mut accumulator = Duration::ZERO;
        let mut benchmark_active = false;
        step_scenario(
            scenario,
            "clock",
            42,
            tick_model,
            fixed_step_duration(tick_model),
            Duration::from_millis(16),
            &mut accumulator,
            input,
            controls,
            paused,
            &mut benchmark_active,
            false,
            &Settings::default(),
            TEST_VIEWPORT,
            &[],
        )
    }

    #[test]
    fn a_clock_activity_resumes_play_only_once_the_clock_has_made_it() {
        use engine_common::ClockEventKind;
        use scenario_clock::{
            ActivityOutcome, ActivityRefusal, ActivityResult, ClockAction, ClockActivity,
            ClockReading,
        };
        let mut scenario = hosted_scenario("clock", 42).unwrap();
        scenario.step(
            &[ClockAction::set_reading(
                ClockReading::new(12, 34, 0).unwrap(),
            )],
            Duration::ZERO,
        );
        let mut input = ClientInput::default();
        let mut controls = ScenarioControls::default();
        let crow = ClockActivity::Event(ClockEventKind::Crow);
        let rain = ClockActivity::Event(ClockEventKind::Rain);
        let event_kind =
            |scenario: &HostedScenario| scenario.inner.clock_state().unwrap().event_kind;
        let busy = Some(ActivityResult::Busy(ActivityRefusal::Crow));

        // Activities are chosen only while the Clock is paused.
        let mut paused = false;
        controls.publish_clock_state(&scenario, 7, paused);
        assert_eq!(controls.clock_activity_outlook(crow), None);
        assert!(!controls.request_clock_activity(crow));

        // The crow comes in after the menu showed it would. The Clock
        // refuses, and play stays paused for the menu to say why. Asked
        // again from the menu that now shows it refused, it says so again.
        paused = true;
        controls.publish_clock_state(&scenario, 7, paused);
        assert!(controls.request_clock_activity(crow));
        assert!(!controls.request_clock_activity(rain), "one at a time");
        assert!(controls.clock_controls_pending());
        scenario.step(
            &[ClockAction::preview_event(ClockEventKind::Crow)],
            Duration::ZERO,
        );
        let result = step_clock(&mut scenario, &mut input, &mut controls, &mut paused);
        assert_eq!(result.clock_activity, busy);
        assert!(paused);
        assert!(!controls.clock_controls_pending());
        controls.publish_clock_state(&scenario, 7, paused);
        assert!(controls.request_clock_activity(crow));
        let result = step_clock(&mut scenario, &mut input, &mut controls, &mut paused);
        assert_eq!(result.clock_activity, busy);
        assert!(paused);

        // A choice the Clock makes resumes play, without the input held
        // across the menu.
        controls.publish_clock_state(&scenario, 7, paused);
        assert!(controls.request_clock_activity(rain));
        input.press(input::GameKey::ClockRunRight);
        let result = step_clock(&mut scenario, &mut input, &mut controls, &mut paused);
        assert_eq!(
            result.clock_activity,
            Some(ActivityResult::Accepted(ActivityOutcome::Start))
        );
        assert!(!paused);
        assert!(!input.is_pressed(input::GameKey::ClockRunRight));
        assert_eq!(event_kind(&scenario), Some(ClockEventKind::Rain));

        // A choice made in a run that has since been replaced is stale.
        paused = true;
        controls.publish_clock_state(&scenario, 7, paused);
        let falling = ClockActivity::Event(ClockEventKind::Falling);
        assert!(controls.request_clock_activity(falling));
        controls.publish_clock_state(&scenario, 8, paused);
        let result = step_clock(&mut scenario, &mut input, &mut controls, &mut paused);
        assert_eq!(result.clock_activity, Some(ActivityResult::Stale));
        assert!(paused);
        assert_eq!(event_kind(&scenario), Some(ClockEventKind::Rain));

        // One that a pause or a resume from elsewhere overtakes never
        // reaches the Clock.
        controls.publish_clock_state(&scenario, 8, paused);
        assert!(controls.request_clock_activity(falling));
        controls.request_resume();
        let result = step_clock(&mut scenario, &mut input, &mut controls, &mut paused);
        assert_eq!(result.clock_activity, None);
        assert!(!paused);
        assert_eq!(event_kind(&scenario), Some(ClockEventKind::Rain));
    }

    /// The pause menu's activity pages list what the paused Clock says of
    /// each choice, and a row asks the Clock for the choice it shows. Play as
    /// is for Player 1 each time the menu opens, and lists Stop playing only
    /// while its seat plays.
    #[test]
    fn the_activity_pages_ask_the_clock_for_the_choices_their_rows_show() {
        use crate::clock_menu::{self, Menu, Page};
        use engine_common::ClockEventKind;
        use scenario_clock::{
            ActivityGroup, ActivityOutcome, ActivityRefusal, ActivityResult, ClockAction,
            ClockActivity, ClockReading,
        };
        use slint::Model;
        let window = render_test_window();
        window.set_launcher_scenario("clock".into());
        window.set_ingame_menu_visible(true);
        window.set_ingame_clock_visible(true);
        let clock = || {
            let mut scenario = hosted_scenario("clock", 42).unwrap();
            scenario.step(
                &[ClockAction::set_reading(
                    ClockReading::new(12, 34, 0).unwrap(),
                )],
                Duration::ZERO,
            );
            scenario
        };
        let mut input = ClientInput::default();
        let mut controls = ScenarioControls::default();
        let mut paused = true;
        // The menu opens over the paused Clock, as the host shows it.
        let open = |controls: &mut ScenarioControls, scenario: &HostedScenario, revision| {
            controls.publish_clock_state(scenario, revision, true);
            clock_menu::publish_activities(&window, controls.clock_activities());
            clock_menu::reset(&window, Menu::Pause);
        };
        let rows = |page| {
            clock_menu::show(&window, Menu::Pause, page, None);
            clock_menu::page_rows(&window, Menu::Pause)
                .iter()
                .map(|row| format!("{} {}", row.id, row.value))
                .collect::<Vec<_>>()
        };
        let help = |id: &str| {
            clock_menu::page_rows(&window, Menu::Pause)
                .iter()
                .find(|row| row.id == id)
                .map(|row| row.help.to_string())
        };

        // A crow is visiting. Invite lists the visitors and Events every
        // other event, in the Clock's order. Invite says the crow is here,
        // and asked again, the Clock says so, and the menu stays open.
        let mut visited = clock();
        visited.step(
            &[ClockAction::preview_event(ClockEventKind::Crow)],
            Duration::ZERO,
        );
        open(&mut controls, &visited, 7);
        for (page, group) in [
            (Page::Invite, ActivityGroup::Invite),
            (Page::Start, ActivityGroup::Events),
        ] {
            let ids = rows(page)
                .into_iter()
                .map(|row| row.split(' ').next().unwrap().to_owned())
                .collect::<Vec<_>>();
            let kinds = ClockEventKind::ALL
                .into_iter()
                .filter(|kind| ClockActivity::Event(*kind).group() == group)
                .map(|kind| kind.as_str().to_owned())
                .collect::<Vec<_>>();
            assert_eq!(ids, kinds, "{page:?}");
        }
        assert!(rows(Page::Invite).contains(&"crow Busy".to_owned()));
        assert_eq!(help("crow").as_deref(), Some("Crow is already visiting."));
        let crow = clock_menu::activity(&window, "crow").unwrap();
        assert_eq!(crow, ClockActivity::Event(ClockEventKind::Crow));
        assert!(controls.request_clock_activity(crow));
        let result = step_clock(&mut visited, &mut input, &mut controls, &mut paused);
        assert_eq!(
            result.clock_activity,
            Some(ActivityResult::Busy(ActivityRefusal::Crow))
        );
        assert!(paused);

        // With nothing here, Player 1's duck would come in. A on it asks for
        // that, and play resumes once the Clock has made it.
        let mut scenario = clock();
        open(&mut controls, &scenario, 8);
        assert_eq!(rows(Page::Play), ["seat Player 1", "duck Join"]);
        let duck = clock_menu::activity(&window, "duck").unwrap();
        assert_eq!(duck, ClockActivity::PlayDuck(1));
        assert!(controls.request_clock_activity(duck));
        let result = step_clock(&mut scenario, &mut input, &mut controls, &mut paused);
        assert_eq!(
            result.clock_activity,
            Some(ActivityResult::Accepted(ActivityOutcome::Start))
        );
        assert!(!paused);

        // Paused again, Player 1 plays the duck, and can stop. Player 2 can't
        // play it, and has nothing to stop.
        paused = true;
        open(&mut controls, &scenario, 8);
        assert_eq!(
            rows(Page::Play),
            ["seat Player 1", "duck Playing", "stop Duck"]
        );
        clock_menu::choose_seat(&window, 2);
        assert_eq!(rows(Page::Play), ["seat Player 2", "duck Busy"]);
        assert_eq!(
            help("duck").as_deref(),
            Some("Player 1 is playing the duck.")
        );

        // The menu opens for Player 1 again, who stops playing.
        open(&mut controls, &scenario, 8);
        assert_eq!(clock_menu::seat(&window), 1);
        rows(Page::Play);
        let stop = clock_menu::activity(&window, "stop").unwrap();
        assert_eq!(stop, ClockActivity::StopPlaying(1));
        assert!(controls.request_clock_activity(stop));
        let result = step_clock(&mut scenario, &mut input, &mut controls, &mut paused);
        assert_eq!(
            result.clock_activity,
            Some(ActivityResult::Accepted(ActivityOutcome::Release))
        );
        assert!(!paused);
    }

    fn render_test_window() -> MainWindow {
        use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
        use slint::platform::{Platform, PlatformError, WindowAdapter};
        struct TestPlatform;
        impl Platform for TestPlatform {
            fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
                Ok(MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer))
            }
        }
        slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
        MainWindow::new().unwrap()
    }

    #[test]
    fn art_studio_closes_with_pause_but_stays_open_in_the_launcher() {
        let window = render_test_window();
        window.set_launcher_scenario("clock".into());
        window.set_launcher_visible(false);
        set_ingame_menu(&window, true);
        window.set_art_trial(true);
        window.set_art_visible(true);
        set_ingame_menu(&window, false);
        assert!(!window.get_art_visible());
        assert!(window.get_art_trial(), "resuming keeps the current trial");

        window.set_launcher_visible(true);
        window.set_art_visible(true);
        set_ingame_menu(&window, false);
        assert!(window.get_art_visible());
    }

    #[test]
    fn a_new_game_over_starts_on_play_again_before_slint_reacts() {
        let window = render_test_window();
        set_game_over(&window, true);
        // The player chose New Match on the previous result.
        window.set_game_over_focus_index(1);
        set_game_over(&window, false);
        set_game_over(&window, true);
        // No event loop has run, so Slint's change handler has not reset it.
        assert_eq!(window.get_game_over_focus_index(), 0);
        // An unchanged result keeps the player's current selection.
        window.set_game_over_focus_index(2);
        set_game_over(&window, true);
        assert_eq!(window.get_game_over_focus_index(), 2);
    }

    #[test]
    fn scene_overlay_publication_retains_model_across_changes_and_empty_frames() {
        let window = render_test_window();
        let label = crate::ScenePrimitive {
            text: "Clock".into(),
            width: 100.0,
            height: 80.0,
            font_size: 16.0,
            ..Default::default()
        };
        let other = crate::ScenePrimitive {
            text: "12:00".into(),
            ..label.clone()
        };
        let moved = crate::ScenePrimitive {
            x: 20.0,
            text: "Moved".into(),
            ..label.clone()
        };
        let frames = [
            vec![label.clone(), other.clone()],
            vec![label.clone(), other.clone()], // Unchanged frame.
            vec![moved, other.clone(), label.clone()], // Change and grow.
            vec![other, label.clone()],         // Reorder and shrink.
            vec![],
            vec![label],
        ];
        let mut retained_model = None;
        for rows in frames {
            update_scene_primitives(&window, rows.clone());
            let model = window.get_primitives();
            if let Some(previous) = &retained_model {
                assert_eq!(&model, previous, "do not replace the scene's UI model");
            }
            assert_eq!(model.iter().collect::<Vec<_>>(), rows);
            retained_model = Some(model);
        }
    }

    fn hosted_scenario(name: &str, seed: u64) -> Result<HostedScenario, HostError> {
        HostedScenario::new(
            name,
            seed,
            &Settings::default(),
            TEST_VIEWPORT,
            ScenarioStartMode::Normal,
        )
    }

    fn wait_for(timeout: Duration, condition: impl Fn() -> bool) {
        let deadline = Instant::now() + timeout;
        while !condition() {
            assert!(Instant::now() < deadline, "condition timed out");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn settings_from_config(config: &SpacewarsConfig) -> Settings {
        let mut settings = Settings::default();
        settings.spacewars.universe_radius = config.universe_radius;
        settings.spacewars.use_planets = config.use_planets;
        settings.spacewars.asteroids_enabled = config.asteroid_probability_per_sec > 0.0;
        settings.spacewars.asteroid_probability_per_sec = config.asteroid_probability_per_sec;
        settings.spacewars.player_health_percent = config.players[0].health_percent;
        settings.spacewars.player_1_view_height = config.player_view_heights[0];
        settings.spacewars.player_2_view_height = config.player_view_heights[1];
        settings
    }

    fn hosted_spacewars_with_config(
        seed: u64,
        config: &SpacewarsConfig,
    ) -> Result<HostedScenario, HostError> {
        HostedScenario::new(
            "spacewars-classic",
            seed,
            &settings_from_config(config),
            TEST_VIEWPORT,
            ScenarioStartMode::Normal,
        )
    }

    fn spacewars_state(scenario: &HostedScenario) -> &SpacewarsState {
        scenario
            .as_any()
            .downcast_ref::<SpacewarsClientScenario>()
            .expect("scenario should host Spacewars")
            .state
            .as_ref()
    }

    fn spacewars_state_mut(scenario: &mut HostedScenario) -> &mut SpacewarsState {
        scenario
            .as_any_mut()
            .downcast_mut::<SpacewarsClientScenario>()
            .expect("scenario should host Spacewars")
            .state
            .as_mut()
    }

    fn small_duel_config() -> SpacewarsConfig {
        SpacewarsConfig {
            universe_radius: 600,
            asteroid_probability_per_sec: 0.0,
            use_planets: false,
            players: [
                engine_core::PlayerConfig::new("Player 1", 250, CoreColor::RED),
                engine_core::PlayerConfig::new("Player 2", 250, CoreColor::GREEN),
            ],
            ..SpacewarsConfig::default()
        }
    }

    #[test]
    fn unknown_scenario_is_rejected() {
        let err = match hosted_scenario("bogus", 0) {
            Ok(_) => panic!("bogus scenario should fail"),
            Err(err) => err,
        };

        assert!(err.to_string().contains("unknown scenario"));
        assert!(err.to_string().contains("spacewars-classic"));
    }

    #[test]
    fn failed_replacement_retains_the_current_usable_scenario() {
        let mut scenario = hosted_scenario("spacewars-classic", 0).unwrap();
        spacewars_state_mut(&mut scenario).tick = 73;

        let error = replace_scenario(&mut scenario, || {
            Err(HostError::ScenarioCreation {
                name: "spacewars-classic".into(),
                source: ScenarioCreateError::MissingAsset {
                    name: "spacewars-classic",
                    asset: "missing-test-asset".into(),
                },
            })
        })
        .unwrap_err();

        assert!(error.to_string().contains("missing-test-asset"));
        assert_eq!(spacewars_state(&scenario).tick, 73);
    }

    #[test]
    fn replace_scenario_releases_audio_before_create_and_reattaches_on_failure() {
        use std::sync::{Arc, Mutex};

        struct AudioOrderScenario {
            events: Arc<Mutex<Vec<&'static str>>>,
            holds_audio: bool,
        }

        impl ClientScenario for AudioOrderScenario {
            fn registration(&self) -> &'static client_scenarios::ScenarioRegistration {
                client_scenarios::registration("falling").unwrap()
            }

            fn tick_model(&self) -> TickModel {
                TickModel::EmulatorClock
            }

            fn step(&mut self, _actions: &[Action], _dt: Duration) -> StepResult {
                StepResult::default()
            }

            fn map_input(&self, _input: &mut ClientInput, _benchmark_active: bool) -> Vec<Action> {
                Vec::new()
            }

            fn render_frames(&self, _viewport: Viewport) -> Vec<RenderFrame> {
                Vec::new()
            }

            fn frame_layout(&self) -> render::FrameLayout {
                render::FrameLayout::EqualHorizontal
            }

            fn set_realtime_paused(&self, paused: bool) {
                if paused {
                    self.events.lock().unwrap().push("pause");
                }
            }

            fn release_realtime_audio(&mut self) -> bool {
                self.events.lock().unwrap().push("release_audio");
                let had = self.holds_audio;
                self.holds_audio = false;
                had
            }

            fn reattach_realtime_audio(&mut self) {
                self.events.lock().unwrap().push("reattach_audio");
                self.holds_audio = true;
            }

            fn shutdown_realtime(&mut self) {
                self.events.lock().unwrap().push("shutdown");
            }

            fn as_any(&self) -> &dyn std::any::Any {
                self
            }

            fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
                self
            }
        }

        let events = Arc::new(Mutex::new(Vec::new()));
        let mut current = HostedScenario {
            inner: Box::new(AudioOrderScenario {
                events: Arc::clone(&events),
                holds_audio: true,
            }),
            asset: ScenarioAsset::None,
            speech: std::cell::RefCell::new(crate::director::SpeechClockState::default()),
            live_camera: std::cell::RefCell::new(crate::film::camera::LiveStageCamera::default()),
            stage_audio: std::cell::RefCell::new(crate::stage_audio::StageAudioEngine::default()),
            last_viewport: std::cell::Cell::new(BENCHMARK_VIEWPORT),
            fallback_sim_ticks: 0,
        };

        let failed = replace_scenario(&mut current, || {
            events.lock().unwrap().push("create_fail");
            Err(HostError::ScenarioCreation {
                name: "falling".into(),
                source: ScenarioCreateError::MissingAsset {
                    name: "falling".into(),
                    asset: "test".into(),
                },
            })
        });
        assert!(failed.is_err());
        assert_eq!(
            *events.lock().unwrap(),
            vec!["pause", "release_audio", "create_fail", "reattach_audio"]
        );

        events.lock().unwrap().clear();
        let next_events = Arc::new(Mutex::new(Vec::new()));
        replace_scenario(&mut current, || {
            events.lock().unwrap().push("create_ok");
            Ok(HostedScenario {
                inner: Box::new(AudioOrderScenario {
                    events: Arc::clone(&next_events),
                    holds_audio: true,
                }),
                asset: ScenarioAsset::None,
                speech: std::cell::RefCell::new(crate::director::SpeechClockState::default()),
                live_camera: std::cell::RefCell::new(
                    crate::film::camera::LiveStageCamera::default(),
                ),
                stage_audio: std::cell::RefCell::new(
                    crate::stage_audio::StageAudioEngine::default(),
                ),
                last_viewport: std::cell::Cell::new(BENCHMARK_VIEWPORT),
                fallback_sim_ticks: 0,
            })
        })
        .unwrap();
        assert_eq!(
            *events.lock().unwrap(),
            vec!["pause", "release_audio", "create_ok", "shutdown"]
        );
    }

    #[test]
    fn performance_stats_reports_target_and_measured_rates() {
        let start = Instant::now();
        let mut stats = PerformanceStats::new(TickModel::FixedTimestep { hz: 60 }, start);

        assert_eq!(stats.display_text(), "Target 60 Hz | FPS -- | UPS --");
        assert_eq!(
            stats.diagnostics_text(),
            "performance_target=60 Hz\nfps=--\nups=--\nframes_total=0\nupdates_total=0\nfps_source=submitted-frames"
        );

        for frame in 1..=60 {
            let sample_completed =
                stats.record_frame(start + Duration::from_secs_f64(frame as f64 / 60.0), 1, 1);
            assert_eq!(sample_completed, frame == 60);
        }

        assert_eq!(stats.display_text(), "Target 60 Hz | FPS 60 | UPS 60");
        assert_eq!(
            stats.diagnostics_text(),
            "performance_target=60 Hz\nfps=60.0\nups=60.0\nframes_total=60\nupdates_total=60\nfps_source=submitted-frames"
        );
    }

    #[test]
    fn runtime_diagnostics_include_launch_state_and_performance() {
        let start = Instant::now();
        let mut stats = PerformanceStats::new(TickModel::Variable, start);
        stats.record_frame(start + Duration::from_secs(1), 1, 3);

        assert_eq!(
            runtime_diagnostics_text(
                "pizza",
                17,
                false,
                false,
                true,
                &stats,
                "No active rule-bot diagnostics.",
            ),
            "scenario=pizza\nscenario_revision=17\npaused=false\ngame_over=false\nbenchmark_active=true\nperformance_target=variable\nfps=1.0\nups=3.0\nframes_total=1\nupdates_total=3\nfps_source=submitted-frames\nNo active rule-bot diagnostics."
        );
    }

    #[test]
    fn performance_rates_count_submissions_not_polls_or_emulated_frames() {
        let start = Instant::now();
        let mut stats = PerformanceStats::new(TickModel::EmulatorClock, start);
        // A delayed UI can miss/coalesce video frames while the worker keeps
        // emulating. Polls without a new submission must not inflate FPS.
        for poll in 1..=100 {
            stats.record_frame(
                start + Duration::from_millis(poll * 10),
                if poll == 100 { 30 } else { 0 },
                if poll == 100 { 60 } else { 0 },
            );
        }
        assert_eq!(stats.overlay_text(false, false), "FPS 30 | UPS 60");
        assert_eq!(stats.frames_total, 30);
        assert_eq!(stats.updates_total, 60);
        stats.record_frame(start + Duration::from_secs(2), 0, 0);
        assert_eq!(stats.overlay_text(false, false), "FPS 0 | UPS 0");
        assert_eq!(stats.overlay_text(true, false), "Paused");
        assert_eq!(stats.overlay_text(false, true), "Round over");

        stats.reset_rates(start + Duration::from_secs(2));
        assert_eq!(stats.overlay_text(false, false), "FPS -- | UPS --");
        assert_eq!(stats.frames_total, 30, "resume retains session totals");
        stats.record_frame(start + Duration::from_secs(3), 60, 60);
        assert_eq!(stats.overlay_text(false, false), "FPS 60 | UPS 60");
        let restarted = PerformanceStats::new(TickModel::EmulatorClock, start);
        assert_eq!(restarted.frames_total, 0);
        assert_eq!(restarted.overlay_text(false, false), "FPS -- | UPS --");
    }

    #[test]
    fn null_scenario_renders_empty_frame() {
        let scenario = hosted_scenario("null", 0).unwrap();

        assert!(scenario.render_frame().layers.is_empty());
        assert_eq!(scenario.center_panel_state(false, false, ""), None);
        assert_eq!(scenario.registration().id, "null");
    }

    #[test]
    fn falling_hosts_a_complete_native_frame_without_scene_fallback() {
        let scenario = hosted_scenario("falling", 0).unwrap();
        let consumer = scenario.realtime_video_consumer().unwrap();
        let descriptor = consumer.descriptor();

        assert!(scenario.registration().capabilities.native_video);
        assert!(scenario.registration().capabilities.captures_gamepad_start);
        assert!(matches!(scenario.tick_model(), TickModel::EmulatorClock));
        assert!(scenario.native_video_frame().is_none());
        assert_eq!((descriptor.width, descriptor.height), (256, 240));
        assert_eq!(
            (
                descriptor.visible_crop.width,
                descriptor.visible_crop.height
            ),
            (256, 224)
        );
        let mut pixels = vec![0; descriptor.pixel_count()];
        let initial = consumer.try_copy_latest(&mut pixels).unwrap().unwrap();
        assert!(initial.frame_id > 0);
        assert!(scenario.render_frames(TEST_VIEWPORT).is_empty());
    }

    #[test]
    fn user_cartridge_uses_the_native_nes_runtime_and_survives_restart() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("falling-copy.nes");
        std::fs::write(&path, scenario_falling::FALLING_ROM).unwrap();
        let asset = ScenarioAsset::NesRom(crate::nes_roms::load_path(&path).unwrap());
        let settings = Settings::default();
        let mut scenario = HostedScenario::new_with_asset(
            "nes",
            0,
            &settings,
            TEST_VIEWPORT,
            ScenarioStartMode::Normal,
            &asset,
        )
        .unwrap();

        assert!(scenario.registration().capabilities.native_video);
        assert!(scenario.registration().capabilities.captures_gamepad_select);
        scenario.publish_realtime_actions(
            &[scenario_nes::NesAction::set_controllers(
                [engine_nes::ControllerButtons::NONE; 2],
            )],
            Instant::now(),
        );
        scenario.set_realtime_paused(false);
        wait_for(Duration::from_secs(1), || {
            scenario.realtime_telemetry().unwrap().emulated_frames >= 1
        });

        let mut accumulator = Duration::ZERO;
        let mut input = ClientInput::default();
        let mut paused = true;
        let mut benchmark_active = false;
        restart_scenario(
            &mut scenario,
            "nes",
            0,
            &mut accumulator,
            &mut input,
            &mut paused,
            &mut benchmark_active,
            &settings,
            TEST_VIEWPORT,
        )
        .unwrap();
        assert!(!paused);
        scenario.publish_realtime_actions(
            &[scenario_nes::NesAction::set_controllers(
                [engine_nes::ControllerButtons::NONE; 2],
            )],
            Instant::now(),
        );
        scenario.set_realtime_paused(false);
        wait_for(Duration::from_secs(1), || {
            scenario.realtime_telemetry().unwrap().emulated_frames >= 1
        });
        scenario.shutdown_realtime();
    }

    #[test]
    fn realtime_worker_uses_hardware_pacing_instead_of_ui_elapsed() {
        let mut scenario = hosted_scenario("falling", 0).unwrap();
        let mut input = ClientInput::default();
        input.press(input::GameKey::NesStart);
        let mut accumulator = Duration::ZERO;
        let mut controls = ScenarioControls::default();
        let mut paused = false;
        let mut benchmark_active = false;
        assert_eq!(fixed_step_duration(TickModel::EmulatorClock), None);

        // The first host iteration resumes from a neutral boundary. Even an
        // absurd UI elapsed value must not turn into a synchronous catch-up.
        let result = step_scenario(
            &mut scenario,
            "falling",
            0,
            TickModel::EmulatorClock,
            None,
            Duration::from_secs(10),
            &mut accumulator,
            &mut input,
            &mut controls,
            &mut paused,
            &mut benchmark_active,
            false,
            &Settings::default(),
            TEST_VIEWPORT,
            &[],
        );
        assert_eq!(result.updates, 0);
        assert_eq!(accumulator, Duration::ZERO);

        // Re-publish after resume neutralization; the newest complete mask is
        // sampled once by the worker rather than replayed as an event queue.
        step_scenario(
            &mut scenario,
            "falling",
            0,
            TickModel::EmulatorClock,
            None,
            Duration::ZERO,
            &mut accumulator,
            &mut input,
            &mut controls,
            &mut paused,
            &mut benchmark_active,
            false,
            &Settings::default(),
            TEST_VIEWPORT,
            &[],
        );
        wait_for(Duration::from_secs(1), || {
            scenario
                .realtime_telemetry()
                .and_then(|telemetry| telemetry.latest_input)
                .is_some_and(|input| {
                    input.controllers[0].contains(engine_nes::ControllerButtons::START)
                })
        });
        assert!(scenario.realtime_telemetry().unwrap().emulated_frames < 10);
        scenario.set_realtime_paused(true);
    }

    #[test]
    fn falling_worker_handles_pause_restart_launcher_and_relaunch() {
        let mut scenario = hosted_scenario("falling", 7).unwrap();
        let mut input = ClientInput::default();
        let mut accumulator = Duration::ZERO;
        let mut controls = ScenarioControls::default();
        let mut paused = false;
        let mut benchmark_active = false;
        assert_eq!(fixed_step_duration(TickModel::EmulatorClock), None);

        step_scenario(
            &mut scenario,
            "falling",
            7,
            TickModel::EmulatorClock,
            None,
            Duration::ZERO,
            &mut accumulator,
            &mut input,
            &mut controls,
            &mut paused,
            &mut benchmark_active,
            false,
            &Settings::default(),
            TEST_VIEWPORT,
            &[],
        );
        wait_for(Duration::from_secs(1), || {
            scenario.realtime_telemetry().unwrap().emulated_frames >= 2
        });
        input.press(input::GameKey::Pause);
        step_scenario(
            &mut scenario,
            "falling",
            7,
            TickModel::EmulatorClock,
            None,
            Duration::ZERO,
            &mut accumulator,
            &mut input,
            &mut controls,
            &mut paused,
            &mut benchmark_active,
            false,
            &Settings::default(),
            TEST_VIEWPORT,
            &[],
        );
        assert!(paused);

        controls.request_restart();
        let restart = step_scenario(
            &mut scenario,
            "falling",
            7,
            TickModel::EmulatorClock,
            None,
            Duration::ZERO,
            &mut accumulator,
            &mut input,
            &mut controls,
            &mut paused,
            &mut benchmark_active,
            false,
            &Settings::default(),
            TEST_VIEWPORT,
            &[],
        );
        assert_eq!(restart.scenario_error_text.as_deref(), Some(""));
        assert!(restart.scenario_replaced);
        assert!(!paused);
        wait_for(Duration::from_secs(1), || {
            scenario.realtime_telemetry().unwrap().emulated_frames >= 1
        });

        input.press(input::GameKey::Pause);
        step_scenario(
            &mut scenario,
            "falling",
            7,
            TickModel::EmulatorClock,
            None,
            Duration::ZERO,
            &mut accumulator,
            &mut input,
            &mut controls,
            &mut paused,
            &mut benchmark_active,
            false,
            &Settings::default(),
            TEST_VIEWPORT,
            &[],
        );
        input.press(input::GameKey::ReturnLauncher);
        let result = step_scenario(
            &mut scenario,
            "falling",
            7,
            TickModel::EmulatorClock,
            None,
            Duration::ZERO,
            &mut accumulator,
            &mut input,
            &mut controls,
            &mut paused,
            &mut benchmark_active,
            false,
            &Settings::default(),
            TEST_VIEWPORT,
            &[],
        );
        assert!(result.return_to_launcher);

        let relaunched = hosted_scenario("falling", 7).unwrap();
        assert_eq!(relaunched.realtime_telemetry().unwrap().emulated_frames, 0);
    }

    #[test]
    fn pizza_scenario_receives_unprojected_pointer_actions() {
        let mut settings = Settings::default();
        settings.pizza.desired_balls = 0;
        let mut scenario = HostedScenario::new(
            "pizza",
            7,
            &settings,
            TEST_VIEWPORT,
            ScenarioStartMode::Normal,
        )
        .unwrap();
        let frames = scenario.render_frames(TEST_VIEWPORT);
        let projections =
            render::frame_projections(&frames, TEST_VIEWPORT, scenario.frame_layout());
        let mut input = ClientInput::default();
        input.push_pointer_event(ScreenPointerEvent {
            position: RenderPoint::new(TEST_VIEWPORT.width * 0.5, TEST_VIEWPORT.height * 0.5),
            phase: engine_common::PointerPhase::Press,
        });

        let actions = scenario.actions(&mut input, false, &projections);
        assert_eq!(
            actions,
            vec![Action::Pointer(engine_common::PointerAction {
                position: RenderPoint::new(30.0, 16.875),
                phase: engine_common::PointerPhase::Press,
            })]
        );
        scenario.step(&actions, Duration::from_secs_f64(1.0 / 60.0));

        let pizza = scenario
            .as_any()
            .downcast_ref::<PizzaClientScenario>()
            .expect("scenario should host Pizza");
        assert_eq!(pizza.state.balls.len(), 1);
        assert!(pizza.state.held_ball_id.is_some());
    }

    #[test]
    fn pausing_terrain_lab_cancels_held_pointer_mining_before_resume() {
        let settings = Settings::default();
        let mut scenario = HostedScenario::new(
            "terrain-lab",
            42,
            &settings,
            TEST_VIEWPORT,
            ScenarioStartMode::Normal,
        )
        .unwrap();
        let frames = scenario.render_frames(TEST_VIEWPORT);
        let projections =
            render::frame_projections(&frames, TEST_VIEWPORT, scenario.frame_layout());
        let mut input = ClientInput::default();
        input.push_pointer_event(ScreenPointerEvent {
            position: RenderPoint::new(TEST_VIEWPORT.width * 0.5, TEST_VIEWPORT.height * 0.5),
            phase: engine_common::PointerPhase::Press,
        });
        let actions = scenario.actions(&mut input, false, &projections);
        let dt = Duration::from_secs_f64(1.0 / 60.0);
        scenario.step(&actions, dt);
        let drill_label = |scenario: &HostedScenario| {
            scenario
                .render_frames(TEST_VIEWPORT)
                .into_iter()
                .flat_map(|frame| frame.layers)
                .flat_map(|layer| layer.primitives)
                .find_map(|primitive| match primitive {
                    engine_common::RenderPrimitive::Text(text)
                        if text.text.starts_with("DRILLING")
                            || text.text.starts_with("DRILL READY") =>
                    {
                        Some(text.text)
                    }
                    _ => None,
                })
                .unwrap()
        };
        assert!(drill_label(&scenario).starts_with("DRILLING"));
        let mut accumulator = Duration::ZERO;
        let mut controls = ScenarioControls::default();
        let mut paused = false;
        let mut benchmark_active = false;
        for expected_paused in [true, false] {
            input.press(input::GameKey::Pause);
            step_scenario(
                &mut scenario,
                "terrain-lab",
                42,
                TickModel::FixedTimestep { hz: 60 },
                Some(dt),
                Duration::ZERO,
                &mut accumulator,
                &mut input,
                &mut controls,
                &mut paused,
                &mut benchmark_active,
                false,
                &settings,
                TEST_VIEWPORT,
                &projections,
            );
            assert_eq!(paused, expected_paused);
            assert!(drill_label(&scenario).starts_with("DRILL READY"));
        }
        for _ in 0..30 {
            let actions = scenario.actions(&mut input, false, &projections);
            scenario.step(&actions, dt);
        }
        assert!(drill_label(&scenario).starts_with("DRILL READY"));
    }

    #[test]
    fn pausing_cancels_pizza_pointer_interaction() {
        let mut settings = Settings::default();
        settings.pizza.desired_balls = 0;
        let mut scenario = HostedScenario::new(
            "pizza",
            7,
            &settings,
            TEST_VIEWPORT,
            ScenarioStartMode::Normal,
        )
        .unwrap();
        scenario.step(
            &[scenario_pizza::PizzaAction::TriggerEvent(
                scenario_pizza::PizzaEventKind::DirectionalGravity,
            )
            .encode()],
            Duration::ZERO,
        );
        let frames = scenario.render_frames(TEST_VIEWPORT);
        let projections =
            render::frame_projections(&frames, TEST_VIEWPORT, scenario.frame_layout());
        let mut input = ClientInput::default();
        input.push_pointer_event(ScreenPointerEvent {
            position: RenderPoint::new(TEST_VIEWPORT.width * 0.5, TEST_VIEWPORT.height * 0.5),
            phase: engine_common::PointerPhase::Press,
        });
        let actions = scenario.actions(&mut input, false, &projections);
        scenario.step(&actions, Duration::from_secs_f64(1.0 / 60.0));

        input.push_pointer_event(ScreenPointerEvent {
            position: RenderPoint::new(TEST_VIEWPORT.width * 0.6, TEST_VIEWPORT.height * 0.5),
            phase: engine_common::PointerPhase::Drag,
        });
        let actions = scenario.actions(&mut input, false, &projections);
        scenario.step(&actions, Duration::from_secs_f64(1.0 / 60.0));
        input.press(input::GameKey::Pause);
        let event_before_pause = scenario
            .as_any()
            .downcast_ref::<PizzaClientScenario>()
            .unwrap()
            .state
            .event_state();
        assert!(matches!(
            event_before_pause,
            scenario_pizza::PizzaEventState::Active {
                elapsed_ticks: 2,
                ..
            }
        ));

        let mut accumulator = Duration::ZERO;
        let mut controls = ScenarioControls::default();
        let mut paused = false;
        let mut benchmark_active = false;
        step_scenario(
            &mut scenario,
            "pizza",
            7,
            TickModel::FixedTimestep { hz: 60 },
            Some(Duration::from_secs_f64(1.0 / 60.0)),
            Duration::ZERO,
            &mut accumulator,
            &mut input,
            &mut controls,
            &mut paused,
            &mut benchmark_active,
            false,
            &settings,
            TEST_VIEWPORT,
            &projections,
        );

        let pizza = scenario
            .as_any()
            .downcast_ref::<PizzaClientScenario>()
            .expect("scenario should host Pizza");
        assert!(paused);
        assert_eq!(pizza.state.event_state(), event_before_pause);
        assert!(pizza.state.held_ball_id.is_none());
        assert!(!pizza.state.balls[0].invincible);
        assert!(pizza.state.balls[0].moving);
        assert_eq!(pizza.state.balls[0].velocity, engine_core::Vec2::ZERO);
    }

    #[test]
    fn normal_spacewars_host_pause_and_restart_keep_both_selected_controllers() {
        let mut settings = Settings::default();
        settings.spacewars.player_1_controller = engine_common::SpacewarsController::RuleBot;
        settings.spacewars.player_2_controller = engine_common::SpacewarsController::RuleBot;
        let mut scenario = HostedScenario::new(
            "spacewars",
            7,
            &settings,
            TEST_VIEWPORT,
            ScenarioStartMode::Normal,
        )
        .unwrap();
        let initial = scenario.render_frames(TEST_VIEWPORT);
        assert_eq!(initial.len(), 5);
        assert_eq!(
            scenario.frame_layout(),
            render::FrameLayout::PlayerViewsWithMinimaps
        );
        assert!(scenario.registration().capabilities.game_over);
        assert!(!scenario.registration().capabilities.benchmark);
        for _ in 0..60 {
            scenario.step(&[], Duration::from_nanos(16_666_667));
        }
        let advanced = scenario.render_frames(TEST_VIEWPORT);
        assert_ne!(initial, advanced);
        let mut input = ClientInput::default();
        let mut accumulator = Duration::ZERO;
        let mut controls = ScenarioControls::default();
        let mut paused = true;
        let mut benchmark_active = false;
        let step = Duration::from_nanos(16_666_667);
        step_scenario(
            &mut scenario,
            "spacewars",
            7,
            TickModel::FixedTimestep { hz: 60 },
            Some(step),
            Duration::from_secs(1),
            &mut accumulator,
            &mut input,
            &mut controls,
            &mut paused,
            &mut benchmark_active,
            false,
            &settings,
            TEST_VIEWPORT,
            &[],
        );
        assert_eq!(scenario.render_frames(TEST_VIEWPORT), advanced);
        controls.request_restart();
        let result = step_scenario(
            &mut scenario,
            "spacewars",
            7,
            TickModel::FixedTimestep { hz: 60 },
            Some(step),
            Duration::ZERO,
            &mut accumulator,
            &mut input,
            &mut controls,
            &mut paused,
            &mut benchmark_active,
            false,
            &settings,
            TEST_VIEWPORT,
            &[],
        );
        assert!(result.scenario_replaced);
        assert!(!paused);
        assert!(!benchmark_active);
        assert!(!scenario.is_game_over());
        assert_eq!(scenario.render_frames(TEST_VIEWPORT), initial);
    }

    #[test]
    fn new_material_worlds_rematch_the_latest_seed_and_reset_held_controls() {
        let mut settings = Settings::default();
        settings.spacewars.player_1_controller = engine_common::SpacewarsController::RuleBot;
        settings.spacewars.player_2_controller = engine_common::SpacewarsController::Human;
        settings.material_combat.asteroids.interval_seconds = 3;
        let mut seed = u64::MAX;
        let mut scenario = HostedScenario::new(
            "spacewars",
            seed,
            &settings,
            TEST_VIEWPORT,
            ScenarioStartMode::Normal,
        )
        .unwrap();
        let mut input = ClientInput::default();
        let mut controls = ScenarioControls::default();
        let mut benchmark_active = false;
        let dt = Duration::from_nanos(16_666_667);
        for plants in [true, true, false] {
            let active = scenario.inner.runtime_diagnostics();
            settings.spacewars_match.plants = plants;
            assert_eq!(scenario.inner.runtime_diagnostics(), active);
            let old_world = scenario.render_frames(TEST_VIEWPORT);
            for _ in 0..120 {
                scenario.step(&[], dt);
            }
            for new_match in [true, false] {
                input.press(input::GameKey::P2Thrust);
                let mut accumulator = Duration::from_secs(1);
                let mut paused = true;
                if new_match {
                    controls.request_new_match();
                } else {
                    controls.request_restart();
                }
                let result = step_scenario(
                    &mut scenario,
                    "spacewars",
                    seed,
                    TickModel::FixedTimestep { hz: 60 },
                    Some(dt),
                    Duration::ZERO,
                    &mut accumulator,
                    &mut input,
                    &mut controls,
                    &mut paused,
                    &mut benchmark_active,
                    false,
                    &settings,
                    TEST_VIEWPORT,
                    &[],
                );
                assert!(result.scenario_replaced);
                let current = scenario.inner.runtime_diagnostics();
                assert!(current.contains(if plants {
                    "match_plants=on"
                } else {
                    "match_plants=off"
                }));
                assert_eq!(current.contains("plant_hash="), plants);
                assert_eq!(current.contains("plant_moss_patches="), plants);
                assert_eq!(current.contains("plant_moss_cells="), plants);
                assert!(!current.contains("plant_tick=") || current.contains("plant_tick=0\n"));
                assert_eq!(result.new_seed.is_some(), new_match);
                if let Some(next) = result.new_seed {
                    assert_ne!(next, seed);
                    seed = next;
                }
                assert!(!paused);
                assert!(!scenario.is_game_over());
                assert_eq!(accumulator, Duration::ZERO);
                let expected = HostedScenario::new(
                    "spacewars",
                    seed,
                    &settings,
                    TEST_VIEWPORT,
                    ScenarioStartMode::Normal,
                )
                .unwrap();
                let frames = scenario.render_frames(TEST_VIEWPORT);
                assert_eq!(frames, expected.render_frames(TEST_VIEWPORT));
                assert_ne!(frames, old_world);
                // Compare subsequent motion too, so stale human input or bot policy
                // from the preceding world cannot hide behind an initial frame.
                let mut expected = expected;
                let mut neutral = ClientInput::default();
                for _ in 0..30 {
                    let actions = scenario.actions(&mut input, false, &[]);
                    let expected_actions = expected.actions(&mut neutral, false, &[]);
                    scenario.step(&actions, dt);
                    expected.step(&expected_actions, dt);
                }
                assert_eq!(
                    scenario.render_frames(TEST_VIEWPORT),
                    expected.render_frames(TEST_VIEWPORT),
                );
            }
        }
    }

    #[test]
    fn spacewars_scenario_renders_initial_world() {
        let scenario = hosted_scenario("spacewars-classic", 0).unwrap();
        let frame = scenario.render_frame();
        let state = spacewars_state(&scenario);

        assert_eq!(state.config, SpacewarsConfig::default());
        assert!(state.sun.is_some());
        assert!(!state.planets.is_empty());
        assert!(!frame.layers.is_empty());
        assert!(matches!(
            scenario.tick_model(),
            TickModel::FixedTimestep { hz: 60 }
        ));
    }

    #[test]
    fn spacewars_scenario_uses_supplied_config() {
        let config = small_duel_config();
        let scenario = hosted_spacewars_with_config(0, &config).unwrap();
        let state = spacewars_state(&scenario);

        assert_eq!(state.config, config);
        assert!(state.sun.is_none());
        assert!(state.planets.is_empty());
    }

    #[test]
    fn spacewars_scenario_renders_original_style_local_play_frames_for_client() {
        let scenario = hosted_scenario("spacewars-classic", 0).unwrap();
        let viewport = Viewport::new(1000.0, 700.0);
        let frames = scenario.render_frames(viewport);

        let state = spacewars_state(&scenario);

        assert_eq!(frames.len(), 4);
        assert_eq!(frames[0].camera.center.x, state.ships[0].position.x);
        assert_eq!(frames[0].camera.center.y, state.ships[0].position.y);
        assert_eq!(frames[1].camera.center.x, state.ships[1].position.x);
        assert_eq!(frames[1].camera.center.y, state.ships[1].position.y);
        assert_eq!(frames[0].camera.height, frames[1].camera.height);
        assert_eq!(frames[2].camera.center.x, 1200.0);
        assert_eq!(frames[2].camera.center.y, 1200.0);
        assert_eq!(frames[3].camera, frames[2].camera);
        let view_rectangle = frames[2]
            .layers
            .iter()
            .find(|layer| layer.z == 8)
            .and_then(|layer| layer.primitives.first())
            .expect("overview should contain the player view rectangle");
        let engine_common::RenderPrimitive::Polygon(view_rectangle) = view_rectangle else {
            panic!("player view rectangle should be a polygon");
        };
        let visible_width = view_rectangle.points[1].x - view_rectangle.points[0].x;
        let visible_height = view_rectangle.points[2].y - view_rectangle.points[1].y;
        let expected_aspect_ratio = (viewport.width * 0.5) / viewport.height;
        assert!((visible_width / visible_height - expected_aspect_ratio).abs() <= 1.0e-5);
        assert_eq!(
            scenario.frame_layout(),
            render::FrameLayout::SpacewarsLocalPlay
        );
    }

    #[test]
    fn spacewars_panel_state_reports_health_pod_and_planet_score() {
        let mut scenario = hosted_scenario("spacewars-classic", 0).unwrap();
        let (total_planets, free_planets) = {
            let state = spacewars_state_mut(&mut scenario);
            let total_planets = state.planets.len().max(1) as f32;
            state.ships[0].life = state.ships[0].life_max * 0.5;
            state.ships[1].form = ShipForm::EscapePod;
            state.ships[1].life = state.ships[1].life_max * 0.25;
            state.players[0].planet_count = 1;
            state.players[1].planet_count = 2;
            (total_planets, state.planets.len().saturating_sub(3))
        };

        let panel = scenario
            .center_panel_state(false, false, "Target 60 Hz | FPS 60 | UPS 60")
            .unwrap();

        assert_eq!(panel.player_1.name, "Player 1: Player 1");
        assert_eq!(panel.player_1.status, "Ship Health: 50%");
        assert_eq!(panel.player_1.status_fraction, 0.5);
        assert_eq!(panel.player_2.name, "Player 2: Player 2");
        assert_eq!(panel.player_2.status, "Pod Rebuild: 25%");
        assert_eq!(panel.player_2.status_fraction, 0.25);
        assert_eq!(panel.message_text, "P/Esc Pause | R Restart | B Bench");
        assert_eq!(panel.performance_text, "Target 60 Hz | FPS 60 | UPS 60");
        assert_eq!(
            panel.planet_score_label,
            format!("Planets  P1 1 | Free {free_planets} | P2 2")
        );
        assert_eq!(panel.player_1_planet_fraction, 1.0 / total_planets);
        assert_eq!(panel.player_2_planet_fraction, 2.0 / total_planets);
        assert_eq!(panel.player_1_planet_score, "1");
        assert_eq!(panel.free_planet_score, free_planets.to_string());
        assert_eq!(panel.player_2_planet_score, "2");
    }

    #[test]
    fn spacewars_panel_state_reports_winner_and_eliminated_player() {
        let mut scenario = hosted_scenario("spacewars-classic", 0).unwrap();
        let state = spacewars_state_mut(&mut scenario);
        state.players[0].eliminated = true;
        state.winner = Some(1);

        let panel = scenario
            .center_panel_state(false, false, "Target 60 Hz | FPS 60 | UPS 0")
            .unwrap();

        assert_eq!(panel.player_1.status, "Eliminated");
        assert_eq!(panel.player_1.status_fraction, 0.0);
        assert_eq!(
            panel.message_text,
            "P2 Wins | R Restart | B Bench | Esc Launch"
        );
        assert_eq!(panel.performance_text, "Target 60 Hz | FPS 60 | UPS 0");
    }

    #[test]
    fn spacewars_panel_state_reports_pause_message() {
        let scenario = hosted_scenario("spacewars-classic", 0).unwrap();

        let panel = scenario
            .center_panel_state(true, false, "Target 60 Hz | FPS 60 | UPS 0")
            .unwrap();

        assert_eq!(
            panel.message_text,
            "Paused | P/Esc Resume | R Restart | B Bench | Q Launch"
        );
        assert_eq!(panel.performance_text, "Target 60 Hz | FPS 60 | UPS 0");
    }

    #[test]
    fn spacewars_panel_state_reports_benchmark_message() {
        let scenario = HostedScenario::new(
            "spacewars-classic",
            0,
            &Settings::default(),
            TEST_VIEWPORT,
            ScenarioStartMode::Benchmark(BenchmarkConfiguration::default()),
        )
        .unwrap();

        let panel = scenario
            .center_panel_state(false, true, "Target 60 Hz | FPS 42 | UPS 60")
            .unwrap();

        assert_eq!(panel.message_text, "Bench | P/Esc Pause | B Reset | R Game");
        assert_eq!(panel.performance_text, "Target 60 Hz | FPS 42 | UPS 60");
    }

    #[test]
    fn scorched_restarts_keep_the_selected_hills_and_demo_with_fresh_grass() {
        use scenario_scorched_earth::{Command, ScorchedAction};
        let mut scene = hosted_scenario("scorched-earth", 19).unwrap();
        let dt = Duration::from_secs_f64(1. / 60.);
        let configure =
            [Command::Shape, Command::Demo].map(|c| ScorchedAction::Command(c).encode());
        scene.inner.step(&configure, dt);
        let first = scene.inner.runtime_diagnostics();
        let frame = scene.inner.render_frames(TEST_VIEWPORT);
        assert!(first.contains("scorched_grass="));
        for menu in [false, true] {
            for _ in 0..120 {
                scene.inner.step(&[], dt);
            }
            assert_ne!(first, scene.inner.runtime_diagnostics());
            let mut input = ClientInput::default();
            let mut controls = ScenarioControls::default();
            if menu {
                controls.request_restart();
            } else {
                input.press(input::GameKey::Reset);
            }
            let mut paused = menu;
            let mut accumulator = dt;
            let mut benchmark = false;
            let result = step_scenario(
                &mut scene,
                "scorched-earth",
                19,
                TickModel::FixedTimestep { hz: 60 },
                Some(dt),
                Duration::ZERO,
                &mut accumulator,
                &mut input,
                &mut controls,
                &mut paused,
                &mut benchmark,
                false,
                &Settings::default(),
                TEST_VIEWPORT,
                &[],
            );
            assert!(result.scenario_replaced && !paused && accumulator.is_zero());
            scene.inner.step(&[], dt);
            assert_eq!(scene.inner.runtime_diagnostics(), first);
            assert_eq!(scene.inner.render_frames(TEST_VIEWPORT), frame);
        }
    }

    #[test]
    fn reset_key_restarts_spacewars_with_same_seed() {
        let config = small_duel_config();
        let settings = settings_from_config(&config);
        let mut scenario = hosted_spacewars_with_config(42, &config).unwrap();
        let expected = hosted_spacewars_with_config(42, &config).unwrap();
        let state = spacewars_state_mut(&mut scenario);
        state.tick = 120;
        state.ships[0].position.x += 50.0;

        let mut input = ClientInput::default();
        input.press(input::GameKey::Reset);
        let mut accumulator = Duration::from_secs(1);
        let mut controls = ScenarioControls::default();
        let mut paused = true;
        let mut benchmark_active = true;

        step_scenario(
            &mut scenario,
            "spacewars-classic",
            42,
            TickModel::FixedTimestep { hz: 60 },
            Some(Duration::from_secs_f64(1.0 / 60.0)),
            Duration::ZERO,
            &mut accumulator,
            &mut input,
            &mut controls,
            &mut paused,
            &mut benchmark_active,
            false,
            &settings,
            TEST_VIEWPORT,
            &[],
        );

        let state = spacewars_state(&scenario);
        let expected = spacewars_state(&expected);
        assert_eq!(accumulator, Duration::ZERO);
        assert!(!paused);
        assert!(!benchmark_active);
        assert_eq!(state.tick, 0);
        assert_eq!(state.config, config);
        assert_eq!(state.winner, None);
        assert!(!state.players[0].eliminated);
        assert_eq!(state.ships[0].position, expected.ships[0].position);
    }

    #[test]
    fn pause_key_toggles_and_freezes_spacewars_steps() {
        let mut scenario = hosted_scenario("spacewars-classic", 42).unwrap();
        let mut input = ClientInput::default();
        let mut accumulator = Duration::ZERO;
        let mut controls = ScenarioControls::default();
        let mut paused = false;
        let mut benchmark_active = false;

        input.press(input::GameKey::Pause);
        step_scenario(
            &mut scenario,
            "spacewars-classic",
            42,
            TickModel::FixedTimestep { hz: 60 },
            Some(Duration::from_secs_f64(1.0 / 60.0)),
            Duration::from_secs(1),
            &mut accumulator,
            &mut input,
            &mut controls,
            &mut paused,
            &mut benchmark_active,
            false,
            &Settings::default(),
            TEST_VIEWPORT,
            &[],
        );
        assert!(paused);

        step_scenario(
            &mut scenario,
            "spacewars-classic",
            42,
            TickModel::FixedTimestep { hz: 60 },
            Some(Duration::from_secs_f64(1.0 / 60.0)),
            Duration::from_secs(1),
            &mut accumulator,
            &mut input,
            &mut controls,
            &mut paused,
            &mut benchmark_active,
            false,
            &Settings::default(),
            TEST_VIEWPORT,
            &[],
        );
        let state = spacewars_state(&scenario);
        assert_eq!(state.tick, 0);
        assert_eq!(accumulator, Duration::ZERO);

        input.press(input::GameKey::Pause);
        step_scenario(
            &mut scenario,
            "spacewars-classic",
            42,
            TickModel::FixedTimestep { hz: 60 },
            Some(Duration::from_secs_f64(1.0 / 60.0)),
            Duration::ZERO,
            &mut accumulator,
            &mut input,
            &mut controls,
            &mut paused,
            &mut benchmark_active,
            false,
            &Settings::default(),
            TEST_VIEWPORT,
            &[],
        );
        assert!(!paused);
    }

    #[test]
    fn controller_disconnect_pause_is_idempotent() {
        let mut scenario = hosted_scenario("spacewars-classic", 42).unwrap();
        let mut input = ClientInput::default();
        let mut accumulator = Duration::from_secs(1);
        let mut controls = ScenarioControls::default();
        let mut paused = true;
        let mut benchmark_active = false;

        input.press(input::GameKey::ForcePause);
        step_scenario(
            &mut scenario,
            "spacewars-classic",
            42,
            TickModel::FixedTimestep { hz: 60 },
            Some(Duration::from_secs_f64(1.0 / 60.0)),
            Duration::ZERO,
            &mut accumulator,
            &mut input,
            &mut controls,
            &mut paused,
            &mut benchmark_active,
            false,
            &Settings::default(),
            TEST_VIEWPORT,
            &[],
        );

        assert!(paused);
        assert_eq!(accumulator, Duration::ZERO);
    }

    #[test]
    fn escape_toggles_pause_and_backs_out_of_controls() {
        let mut scenario = hosted_scenario("spacewars-classic", 42).unwrap();
        let mut input = ClientInput::default();
        let mut accumulator = Duration::from_secs(1);
        let mut controls = ScenarioControls::default();
        let mut paused = false;
        let mut benchmark_active = false;

        input.press(input::GameKey::Back);
        let result = step_scenario(
            &mut scenario,
            "spacewars-classic",
            42,
            TickModel::FixedTimestep { hz: 60 },
            Some(Duration::from_secs_f64(1.0 / 60.0)),
            Duration::from_secs(1),
            &mut accumulator,
            &mut input,
            &mut controls,
            &mut paused,
            &mut benchmark_active,
            false,
            &Settings::default(),
            TEST_VIEWPORT,
            &[],
        );
        assert!(paused);
        assert_eq!(result.ingame_controls_visible, None);
        assert_eq!(accumulator, Duration::ZERO);

        input.press(input::GameKey::Back);
        let result = step_scenario(
            &mut scenario,
            "spacewars-classic",
            42,
            TickModel::FixedTimestep { hz: 60 },
            Some(Duration::from_secs_f64(1.0 / 60.0)),
            Duration::ZERO,
            &mut accumulator,
            &mut input,
            &mut controls,
            &mut paused,
            &mut benchmark_active,
            true,
            &Settings::default(),
            TEST_VIEWPORT,
            &[],
        );
        assert!(paused);
        assert_eq!(result.ingame_controls_visible, Some(false));

        input.press(input::GameKey::Back);
        step_scenario(
            &mut scenario,
            "spacewars-classic",
            42,
            TickModel::FixedTimestep { hz: 60 },
            Some(Duration::from_secs_f64(1.0 / 60.0)),
            Duration::ZERO,
            &mut accumulator,
            &mut input,
            &mut controls,
            &mut paused,
            &mut benchmark_active,
            false,
            &Settings::default(),
            TEST_VIEWPORT,
            &[],
        );
        assert!(!paused);
    }

    #[test]
    fn menu_controls_key_toggles_controls_screen_while_paused() {
        let mut scenario = hosted_scenario("spacewars-classic", 42).unwrap();
        let mut input = ClientInput::default();
        let mut accumulator = Duration::from_secs(1);
        let mut controls = ScenarioControls::default();
        let mut paused = true;
        let mut benchmark_active = false;

        input.press(input::GameKey::Controls);
        let result = step_scenario(
            &mut scenario,
            "spacewars-classic",
            42,
            TickModel::FixedTimestep { hz: 60 },
            Some(Duration::from_secs_f64(1.0 / 60.0)),
            Duration::ZERO,
            &mut accumulator,
            &mut input,
            &mut controls,
            &mut paused,
            &mut benchmark_active,
            false,
            &Settings::default(),
            TEST_VIEWPORT,
            &[],
        );
        assert_eq!(result.ingame_controls_visible, Some(true));
        assert_eq!(accumulator, Duration::ZERO);

        input.press(input::GameKey::Controls);
        let result = step_scenario(
            &mut scenario,
            "spacewars-classic",
            42,
            TickModel::FixedTimestep { hz: 60 },
            Some(Duration::from_secs_f64(1.0 / 60.0)),
            Duration::ZERO,
            &mut accumulator,
            &mut input,
            &mut controls,
            &mut paused,
            &mut benchmark_active,
            true,
            &Settings::default(),
            TEST_VIEWPORT,
            &[],
        );
        assert_eq!(result.ingame_controls_visible, Some(false));
    }

    #[test]
    fn controls_key_opens_the_controls_screen_and_pauses_gameplay() {
        let mut scenario = hosted_scenario("spacewars-classic", 42).unwrap();
        let mut input = ClientInput::default();
        let mut accumulator = Duration::from_secs(1);
        let mut controls = ScenarioControls::default();
        let mut paused = false;
        let mut benchmark_active = false;

        input.press(input::GameKey::Controls);
        let result = step_scenario(
            &mut scenario,
            "spacewars-classic",
            42,
            TickModel::FixedTimestep { hz: 60 },
            Some(Duration::from_secs_f64(1.0 / 60.0)),
            Duration::ZERO,
            &mut accumulator,
            &mut input,
            &mut controls,
            &mut paused,
            &mut benchmark_active,
            false,
            &Settings::default(),
            TEST_VIEWPORT,
            &[],
        );

        assert!(paused);
        assert_eq!(result.ingame_controls_visible, Some(true));
        assert_eq!(accumulator, Duration::ZERO);
    }

    #[test]
    fn q_returns_to_launcher_from_pause_menu() {
        let mut scenario = hosted_scenario("spacewars-classic", 42).unwrap();
        let mut input = ClientInput::default();
        let mut accumulator = Duration::from_secs(1);
        let mut controls = ScenarioControls::default();
        let mut paused = true;
        let mut benchmark_active = false;

        input.press(input::GameKey::ReturnLauncher);
        let result = step_scenario(
            &mut scenario,
            "spacewars-classic",
            42,
            TickModel::FixedTimestep { hz: 60 },
            Some(Duration::from_secs_f64(1.0 / 60.0)),
            Duration::ZERO,
            &mut accumulator,
            &mut input,
            &mut controls,
            &mut paused,
            &mut benchmark_active,
            false,
            &Settings::default(),
            TEST_VIEWPORT,
            &[],
        );
        assert!(result.return_to_launcher);
        assert_eq!(accumulator, Duration::ZERO);
        assert!(!paused);
    }

    #[test]
    fn clock_benchmark_fixture_settings_do_not_publish_or_save() {
        let window = render_test_window();
        let saves = Rc::new(std::cell::Cell::new(0));
        let callback_saves = saves.clone();
        window.on_clock_settings_applied(move || callback_saves.set(callback_saves.get() + 1));
        let mut settings = Settings::default();
        settings.clock.event_profile = engine_common::ClockEventProfile::Demo;
        let original = settings.clock;
        crate::clock_controls::publish_settings(&window, original);
        let mut fixture = original;
        fixture.event_profile = engine_common::ClockEventProfile::Off;

        for explicitly_applied in [false, true] {
            publish_runtime_clock_settings(
                &window,
                &mut settings,
                Some(fixture),
                true,
                explicitly_applied,
            );
            assert_eq!(settings.clock, original);
            assert_eq!(saves.get(), 0);
        }
        publish_runtime_clock_settings(&window, &mut settings, Some(fixture), false, false);
        assert_eq!(settings.clock, fixture);
        assert_eq!(saves.get(), 1, "normal Clock changes still save");
    }

    #[test]
    fn clock_benchmark_control_matches_headless_fixtures_and_restart_exits() {
        use client_scenarios::{ClockBenchmarkCase, ClockBenchmarkConfig, ClockBenchmarkTheme};
        let dt = Duration::from_nanos(16_666_667);
        let mut settings = Settings::default();
        settings.clock.event_profile = engine_common::ClockEventProfile::Demo;
        for (case, theme) in [
            (ClockBenchmarkCase::Idle, ClockBenchmarkTheme::Normal),
            (ClockBenchmarkCase::Rain, ClockBenchmarkTheme::Normal),
            (ClockBenchmarkCase::Idle, ClockBenchmarkTheme::Christmas),
            (ClockBenchmarkCase::Rain, ClockBenchmarkTheme::Turning),
        ] {
            let fixture = ClockBenchmarkConfig {
                case,
                theme,
                ..Default::default()
            };
            let mut scenario = HostedScenario::new(
                "clock",
                42,
                &settings,
                TEST_VIEWPORT,
                ScenarioStartMode::Normal,
            )
            .unwrap();
            let mut configuration = BenchmarkConfiguration::default();
            configuration.clock = fixture;
            let mut expected = HostedScenario::new(
                "clock",
                42,
                &settings,
                TEST_VIEWPORT,
                ScenarioStartMode::Benchmark(configuration),
            )
            .unwrap();
            let mut controls = ScenarioControls::default();
            assert!(
                !controls.request_clock_benchmark(fixture),
                "needs active Clock"
            );
            controls.publish_clock_state(&scenario, 1, true);
            assert!(controls.request_clock_benchmark(fixture));
            assert!(
                !controls.request_clock_benchmark(fixture),
                "must not overwrite a request"
            );
            let mut input = ClientInput::default();
            let mut accumulator = Duration::from_secs(1);
            let mut paused = true;
            let mut benchmark_active = false;
            let result = step_scenario(
                &mut scenario,
                "clock",
                42,
                TickModel::FixedTimestep { hz: 60 },
                Some(dt),
                Duration::ZERO,
                &mut accumulator,
                &mut input,
                &mut controls,
                &mut paused,
                &mut benchmark_active,
                false,
                &settings,
                TEST_VIEWPORT,
                &[],
            );
            assert!(result.scenario_replaced);
            assert!(benchmark_active);
            assert!(!paused);
            assert_eq!(accumulator, Duration::ZERO);
            assert!(
                !scenario.registration().capabilities.benchmark,
                "no new menu button"
            );
            for _ in 0..120 {
                assert_eq!(
                    scenario.render_frames(TEST_VIEWPORT),
                    expected.render_frames(TEST_VIEWPORT),
                );
                scenario.step(&[], dt);
                expected.step(&[], dt);
            }
            let state = scenario.inner.clock_state().unwrap();
            assert_eq!(
                state.settings.event_profile,
                engine_common::ClockEventProfile::Off
            );
            assert_eq!(state.event_kind.is_some(), case == ClockBenchmarkCase::Rain);
            if theme == ClockBenchmarkTheme::Christmas {
                assert_eq!(
                    state.theme.unwrap().theme,
                    engine_common::ClockTheme::Christmas
                );
            }

            controls.request_restart();
            let result = step_scenario(
                &mut scenario,
                "clock",
                42,
                TickModel::FixedTimestep { hz: 60 },
                Some(dt),
                Duration::ZERO,
                &mut accumulator,
                &mut input,
                &mut controls,
                &mut paused,
                &mut benchmark_active,
                false,
                &settings,
                TEST_VIEWPORT,
                &[],
            );
            assert!(result.scenario_replaced);
            assert!(!benchmark_active);
            assert_eq!(
                scenario.inner.clock_state().unwrap().settings,
                settings.clock
            );
        }
    }

    #[test]
    fn benchmark_key_starts_dense_spacewars_workload() {
        let mut scenario = hosted_scenario("spacewars-classic", 42).unwrap();
        let mut input = ClientInput::default();
        let mut accumulator = Duration::from_secs(1);
        let mut controls = ScenarioControls::default();
        let mut paused = true;
        let mut benchmark_active = false;

        input.press(input::GameKey::Benchmark);
        step_scenario(
            &mut scenario,
            "spacewars-classic",
            42,
            TickModel::FixedTimestep { hz: 60 },
            Some(Duration::from_secs_f64(1.0 / 60.0)),
            Duration::ZERO,
            &mut accumulator,
            &mut input,
            &mut controls,
            &mut paused,
            &mut benchmark_active,
            false,
            &Settings::default(),
            TEST_VIEWPORT,
            &[],
        );

        let counts = scenario.benchmark_counts();
        assert!(benchmark_active);
        assert!(!paused);
        assert_eq!(accumulator, Duration::ZERO);
        assert_eq!(counts.asteroids, 100);
        assert_eq!(counts.particles, 1_200);
    }

    #[test]
    fn benchmark_key_starts_visible_rapier_pizza_workload() {
        let mut scenario = hosted_scenario("pizza", 42).unwrap();
        let mut input = ClientInput::default();
        let mut accumulator = Duration::from_secs(1);
        let mut controls = ScenarioControls::default();
        let mut paused = true;
        let mut benchmark_active = false;

        input.press(input::GameKey::Benchmark);
        step_scenario(
            &mut scenario,
            "pizza",
            42,
            TickModel::FixedTimestep { hz: 60 },
            Some(Duration::from_secs_f64(1.0 / 60.0)),
            Duration::ZERO,
            &mut accumulator,
            &mut input,
            &mut controls,
            &mut paused,
            &mut benchmark_active,
            false,
            &Settings::default(),
            TEST_VIEWPORT,
            &[],
        );

        let counts = scenario.benchmark_counts();
        assert!(benchmark_active);
        assert!(!paused);
        assert_eq!(accumulator, Duration::ZERO);
        assert_eq!(counts.balls, scenario_pizza::DEFAULT_BENCHMARK_BALLS);
        assert_eq!(
            scenario
                .render_frame()
                .layers
                .iter()
                .map(|layer| layer.primitives.len())
                .sum::<usize>(),
            scenario_pizza::DEFAULT_BENCHMARK_BALLS + 1
        );
    }

    #[test]
    fn escape_after_game_over_returns_to_launcher_without_stepping() {
        let mut scenario = hosted_scenario("spacewars-classic", 42).unwrap();
        let state = spacewars_state_mut(&mut scenario);
        state.winner = Some(1);
        let tick_before = state.tick;

        let mut input = ClientInput::default();
        input.press(input::GameKey::Back);
        let mut accumulator = Duration::from_secs(1);
        let mut controls = ScenarioControls::default();
        let mut paused = true;
        let mut benchmark_active = false;

        let result = step_scenario(
            &mut scenario,
            "spacewars-classic",
            42,
            TickModel::FixedTimestep { hz: 60 },
            Some(Duration::from_secs_f64(1.0 / 60.0)),
            Duration::from_secs(1),
            &mut accumulator,
            &mut input,
            &mut controls,
            &mut paused,
            &mut benchmark_active,
            false,
            &Settings::default(),
            TEST_VIEWPORT,
            &[],
        );

        let state = spacewars_state(&scenario);
        assert!(result.return_to_launcher);
        assert_eq!(result.updates, 0);
        assert_eq!(accumulator, Duration::ZERO);
        assert!(!paused);
        assert_eq!(state.tick, tick_before);
    }

    #[test]
    fn scenario_controls_pause_resume_restart_and_start_benchmark() {
        let mut scenario = hosted_scenario("spacewars-classic", 42).unwrap();
        let mut input = ClientInput::default();
        let mut accumulator = Duration::from_secs(1);
        let mut controls = ScenarioControls::default();
        let mut paused = false;
        let mut benchmark_active = false;

        controls.request_pause();
        step_scenario(
            &mut scenario,
            "spacewars-classic",
            42,
            TickModel::FixedTimestep { hz: 60 },
            Some(Duration::from_secs_f64(1.0 / 60.0)),
            Duration::ZERO,
            &mut accumulator,
            &mut input,
            &mut controls,
            &mut paused,
            &mut benchmark_active,
            false,
            &Settings::default(),
            TEST_VIEWPORT,
            &[],
        );
        assert!(paused);
        assert_eq!(accumulator, Duration::ZERO);

        controls.request_resume();
        step_scenario(
            &mut scenario,
            "spacewars-classic",
            42,
            TickModel::FixedTimestep { hz: 60 },
            Some(Duration::from_secs_f64(1.0 / 60.0)),
            Duration::ZERO,
            &mut accumulator,
            &mut input,
            &mut controls,
            &mut paused,
            &mut benchmark_active,
            false,
            &Settings::default(),
            TEST_VIEWPORT,
            &[],
        );
        assert!(!paused);
        assert_eq!(accumulator, Duration::ZERO);

        let state = spacewars_state_mut(&mut scenario);
        state.tick = 120;
        state.ships[0].position.x += 50.0;
        paused = true;
        benchmark_active = true;
        accumulator = Duration::from_secs(1);

        controls.request_restart();
        step_scenario(
            &mut scenario,
            "spacewars-classic",
            42,
            TickModel::FixedTimestep { hz: 60 },
            Some(Duration::from_secs_f64(1.0 / 60.0)),
            Duration::ZERO,
            &mut accumulator,
            &mut input,
            &mut controls,
            &mut paused,
            &mut benchmark_active,
            false,
            &Settings::default(),
            TEST_VIEWPORT,
            &[],
        );
        let state = spacewars_state(&scenario);
        assert_eq!(state.tick, 0);
        assert!(!paused);
        assert!(!benchmark_active);

        controls.request_benchmark();
        step_scenario(
            &mut scenario,
            "spacewars-classic",
            42,
            TickModel::FixedTimestep { hz: 60 },
            Some(Duration::from_secs_f64(1.0 / 60.0)),
            Duration::ZERO,
            &mut accumulator,
            &mut input,
            &mut controls,
            &mut paused,
            &mut benchmark_active,
            false,
            &Settings::default(),
            TEST_VIEWPORT,
            &[],
        );
        assert!(benchmark_active);
        assert_eq!(scenario.benchmark_counts().asteroids, 100);
    }

    #[test]
    fn hosted_speech_validates_actors_expires_on_worker_ticks_and_overlays_guest_views() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicU64, Ordering};

        struct FakeWorkerScenario {
            tick: Arc<AtomicU64>,
            frame_gen: Arc<AtomicU64>,
        }

        impl ClientScenario for FakeWorkerScenario {
            fn registration(&self) -> &'static ScenarioRegistration {
                client_scenarios::registration("spacewars").unwrap()
            }
            fn tick_model(&self) -> TickModel {
                TickModel::FixedTimestep { hz: 60 }
            }
            fn frame_layout(&self) -> render::FrameLayout {
                render::FrameLayout::EqualHorizontal
            }
            fn step(&mut self, _actions: &[Action], _dt: Duration) -> StepResult {
                StepResult::default()
            }
            fn map_input(&self, _input: &mut ClientInput, _benchmark: bool) -> Vec<Action> {
                Vec::new()
            }
            fn is_game_over(&self) -> bool {
                false
            }
            fn render_frames(&self, _viewport: Viewport) -> Vec<RenderFrame> {
                let mut f = RenderFrame::default();
                f.camera = engine_common::Camera2::new(engine_common::RenderPoint::ZERO, 120.0);
                vec![f]
            }
            fn render_guest_views(
                &mut self,
                targets: &[crate::stations::remote::GuestViewTarget],
            ) -> Option<Vec<(u64, Vec<RenderFrame>)>> {
                Some(
                    targets
                        .iter()
                        .map(|t| {
                            let mut f = RenderFrame::default();
                            f.camera = engine_common::Camera2::new(
                                engine_common::RenderPoint::ZERO,
                                120.0,
                            );
                            (t.guest_id, vec![f])
                        })
                        .collect(),
                )
            }
            fn has_simulation_worker(&self) -> bool {
                true
            }
            fn simulation_worker_frame(&self) -> Option<u64> {
                Some(self.frame_gen.load(Ordering::Relaxed))
            }
            fn scene_state(&self) -> Option<spacewars_control::SceneState> {
                Some(spacewars_control::SceneState {
                    schema_version: spacewars_control::SCENE_STATE_SCHEMA_VERSION,
                    scenario: "spacewars".into(),
                    scenario_revision: 1,
                    tick: self.tick.load(Ordering::Relaxed),
                    paused: false,
                    game_over: false,
                    camera: None,
                    audio: None,
                    clock: None,
                    spacewars: None,
                    actors: vec![spacewars_control::SceneActor {
                        id: "spacewars.ship:0".into(),
                        kind: spacewars_control::SceneActorKind::Ship,
                        seat: Some(0),
                        pos: [0.0, 0.0],
                        vel: [0.0, 0.0],
                        posture: "flying".into(),
                        health: Some(1.0),
                        energy: Some(1.0),
                        controller: spacewars_control::SceneActorController::Scripted,
                        brain: None,
                        facing: None,
                        saying: None,
                        detail: None,
                        current_goal: None,
                        lease: None,
                    }],
                    completed_leases: Vec::new(),
                })
            }
            fn as_any(&self) -> &dyn std::any::Any {
                self
            }
            fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
                self
            }
        }

        let tick = Arc::new(AtomicU64::new(10));
        let frame_gen = Arc::new(AtomicU64::new(1));
        let mut hosted = HostedScenario {
            inner: Box::new(FakeWorkerScenario {
                tick: Arc::clone(&tick),
                frame_gen: Arc::clone(&frame_gen),
            }),
            asset: ScenarioAsset::None,
            speech: std::cell::RefCell::new(crate::director::SpeechClockState::default()),
            live_camera: std::cell::RefCell::new(crate::film::camera::LiveStageCamera::default()),
            stage_audio: std::cell::RefCell::new(crate::stage_audio::StageAudioEngine::default()),
            last_viewport: std::cell::Cell::new(Viewport::new(800.0, 480.0)),
            fallback_sim_ticks: 0,
        };

        // N10: Nonempty speech for an absent actor is rejected; empty clear stays idempotent.
        let absent = spacewars_control::SceneSayRequest::new("absent.actor", "unseen", 1_000);
        let err = hosted.apply_say(&absent, 1, false).unwrap_err();
        assert_eq!(
            err.code,
            spacewars_control::ControlFailureCode::InvalidRequest
        );
        let clear_absent = spacewars_control::SceneSayRequest::new("absent.actor", "", 1_000);
        assert!(hosted.apply_say(&clear_absent, 1, false).is_ok());

        // B4: Valid 300ms (18-tick) bubble on worker-backed actor bumps speech_revision
        // so paused worker presentation repaints immediately, freezes while tick is unchanged,
        // overlays onto guest views, and expires cleanly after 18 worker ticks.
        let rev_before = hosted.speech_revision();
        let req = spacewars_control::SceneSayRequest::new("spacewars.ship:0", "Engage!", 300);
        let ok = hosted.apply_say(&req, 1, true).unwrap();
        assert_eq!(ok.text.as_deref(), Some("Engage!"));
        let rev_after_say = hosted.speech_revision();
        assert_ne!(rev_after_say, rev_before);
        let vp = Viewport::new(800.0, 480.0);
        let cam_rev = hosted.camera_revision();
        assert!(!worker_frame_on_screen(
            Some((1, vp, rev_after_say, cam_rev)),
            Some((1, vp, rev_before, cam_rev))
        ));

        // While paused (worker tick unchanged at 10), speech remains active.
        assert_eq!(
            hosted.scene_state_snapshot(1, true).actors[0]
                .saying
                .as_deref(),
            Some("Engage!")
        );
        // Guest view receives the same speech bubble overlay (N7).
        let guest_views = hosted
            .render_guest_views(&[crate::stations::remote::GuestViewTarget {
                guest_id: 99,
                station: "guest-1".into(),
                seats: vec![0],
                viewport: (800, 480),
            }])
            .unwrap();
        assert!(
            guest_views[0].1[0]
                .layers
                .iter()
                .any(|l| l.z == crate::director::SPEECH_BUBBLE_LAYER),
            "guest views must include active speech bubble overlays"
        );

        // Advance worker by 10 ticks -> still alive (8 ticks remaining).
        tick.store(20, Ordering::Relaxed);
        assert_eq!(
            hosted.scene_state_snapshot(1, false).actors[0]
                .saying
                .as_deref(),
            Some("Engage!")
        );

        // Advance worker past 18 ticks (tick 35) -> expired in snapshot, frames, and revision!
        tick.store(35, Ordering::Relaxed);
        let snap = hosted.scene_state_snapshot(1, false);
        assert_eq!(snap.actors[0].saying, None);
        assert_ne!(hosted.speech_revision(), rev_after_say);
        let frames = hosted.render_frames(vp);
        assert!(
            !frames[0]
                .layers
                .iter()
                .any(|l| l.z >= crate::director::SPEECH_BUBBLE_LAYER)
        );
    }

    #[test]
    fn linked_nes_launch_forces_manual_brain_free_settings() {
        let mut settings = Settings::default();
        settings.nes.smb_player_mode = engine_common::NesSmbPlayerMode::RaceCadenceVsNeural;
        settings.creature_brains.nes_brain = Some("smb-v5".into());

        let local = effective_nes_launch_settings(&settings, false);
        assert_eq!(
            local.nes.smb_player_mode,
            engine_common::NesSmbPlayerMode::RaceCadenceVsNeural
        );
        assert_eq!(local.creature_brains.nes_brain.as_deref(), Some("smb-v5"));

        let linked = effective_nes_launch_settings(&settings, true);
        assert_eq!(
            linked.nes.smb_player_mode,
            engine_common::NesSmbPlayerMode::Human
        );
        assert_eq!(linked.creature_brains.nes_brain, None);
    }

    #[test]
    fn live_scene_camera_ttl_auto_returns_to_wide_and_atomic_cue_stages_ensemble() {
        use engine_common::ClockEventKind;
        use spacewars_control::{
            DirectorDirective, DirectorExitSide, DirectorGoal, DirectorTarget,
            LIVE_CAMERA_RETURN_EASE_SECONDS, SCENE_STATE_SCHEMA_VERSION, SceneCameraRequest,
            SceneCueRequest, StageBeat, StageCameraMode,
        };
        let mut settings = Settings::default();
        settings.clock.event_profile = engine_common::ClockEventProfile::Off;
        let vp = TEST_VIEWPORT;
        let mut clock =
            HostedScenario::new("clock", 42, &settings, vp, ScenarioStartMode::Normal).unwrap();
        clock.step(&[], Duration::from_nanos(16_666_667));
        let native_h = clock.render_frames(vp)[0].camera.height;

        // Apply one atomic live cue that spawns duck+crow, directs both,
        // adds a speech bubble, and frames both with camera fit + 600ms TTL.
        let mut cue = SceneCueRequest::from_beats(vec![
            StageBeat::Trigger {
                event: ClockEventKind::Duck,
                crow_count: None,
                flat_stage: Some(true),
                entry_side: Some(DirectorExitSide::Left),
            },
            StageBeat::Trigger {
                event: ClockEventKind::Crow,
                crow_count: Some(1),
                flat_stage: None,
                entry_side: None,
            },
            StageBeat::Parallel {
                beats: vec![
                    StageBeat::Direct {
                        actor: "clock.duck".into(),
                        goal: DirectorGoal::new(
                            DirectorDirective::GoTo,
                            DirectorTarget::Floor { x: -10.0 },
                            20_000,
                        ),
                        save_lease_as: Some("duck_mark".into()),
                    },
                    StageBeat::Direct {
                        actor: "clock.crow:0".into(),
                        goal: DirectorGoal::new(
                            DirectorDirective::Perch,
                            DirectorTarget::Digit { slot: 2 },
                            20_000,
                        ),
                        save_lease_as: Some("crow_mark".into()),
                    },
                    StageBeat::Say {
                        actor: "clock.crow:0".into(),
                        text: "Live stage!".into(),
                        ttl_ms: 4_000,
                        style: spacewars_control::SpeechBubbleStyle::Speech,
                        voice: None,
                        rate_wpm: None,
                        wait: false,
                        hold_seconds: None,
                    },
                    StageBeat::Camera {
                        mode: Some(StageCameraMode::Focus),
                        target: Some(DirectorTarget::Actor {
                            id: "clock.crow:0".into(),
                        }),
                        targets: Vec::new(),
                        zoom: Some(2.0),
                        padding: None,
                        offset: None,
                        ease_seconds: 0.0,
                    },
                ],
            },
        ]);
        cue.camera_ttl_ms = Some(600);
        let res = clock.apply_cue(&cue, 1, false, vp, None).unwrap();
        assert_eq!(res.applied_beats, 6);
        assert!(res.leases.contains_key("duck_mark"));
        assert!(res.leases.contains_key("crow_mark"));
        let cam = res.camera.as_ref().expect("active live camera summary");
        assert_eq!(cam.mode, StageCameraMode::Focus);
        assert!((cam.zoom - 2.0).abs() < 0.05);
        assert_eq!(cam.remaining_ms, Some(600));
        assert_eq!(res.state.camera, res.camera);
        let crow = res
            .state
            .actors
            .iter()
            .find(|a| a.id == "clock.crow:0")
            .expect("crow spawned atomically");
        assert_eq!(crow.saying.as_deref(), Some("Live stage!"));

        // Live render applies the active 2.0x camera transform.
        let transform = clock.live_camera_transform().expect("camera transform");
        let apply = |idx: usize, base: engine_common::Camera2, pane: Viewport| {
            transform.apply(idx, base, pane)
        };
        let framed_h = clock.render_frames_with_camera(vp, Some(&apply))[0]
            .camera
            .height;
        assert!(
            (framed_h - native_h * 0.5).abs() < 0.5,
            "expected ~2.0x zoomed height ({}), got {framed_h}",
            native_h * 0.5
        );

        // Pausing must freeze the live camera TTL without expiring.
        clock.sync_live_camera(10, vp, true);
        assert_eq!(
            clock
                .scene_state_snapshot(1, true)
                .camera
                .unwrap()
                .remaining_ms,
            Some(600)
        );

        // Unpaused 36 ticks (600 ms) expires the TTL and auto-starts Wide return ease.
        let dt = Duration::from_nanos(16_666_667);
        for _ in 0..36 {
            clock.step(&[], dt);
            clock.sync_live_camera(1, vp, false);
        }
        let returning = clock
            .scene_state_snapshot(1, false)
            .camera
            .expect("auto-returning camera should ease back to wide");
        assert_eq!(returning.mode, StageCameraMode::Wide);
        assert!(returning.easing);
        assert_eq!(returning.remaining_ms, None);

        // Completing the 0.8s return ease restores resting native Wide framing.
        let return_ticks = (LIVE_CAMERA_RETURN_EASE_SECONDS * 60.0).ceil() as usize + 2;
        for _ in 0..return_ticks {
            clock.step(&[], dt);
            clock.sync_live_camera(1, vp, false);
        }
        assert!(clock.live_camera_transform().is_none());
        assert!(clock.scene_state_snapshot(1, false).camera.is_none());

        // Live `scene camera` also supports multi-target Fit on Spacewars (< 1.0x zoom).
        let mut sw =
            HostedScenario::new("spacewars", 42, &settings, vp, ScenarioStartMode::Normal).unwrap();
        let rev_before = sw.camera_revision();
        let sw_fit = SceneCameraRequest {
            schema_version: SCENE_STATE_SCHEMA_VERSION,
            mode: Some(StageCameraMode::Fit),
            target: None,
            targets: vec![
                DirectorTarget::Actor {
                    id: "spacewars.ship:0".into(),
                },
                DirectorTarget::Actor {
                    id: "spacewars.ship:1".into(),
                },
            ],
            zoom: None,
            padding: Some(8.0),
            offset: None,
            ease_seconds: 0.0,
            ttl_ms: Some(10_000),
            expected_scenario_revision: None,
            timeout_ms: None,
        };
        let sw_res = sw.apply_camera(&sw_fit, 1, true, vp, None).unwrap();
        assert_ne!(sw.camera_revision(), rev_before);
        let sw_cam = sw_res.camera.expect("spacewars live fit summary");
        assert_eq!(sw_cam.mode, StageCameraMode::Fit);
        assert_eq!(sw_cam.target_found, Some(true));
        assert!(
            sw_cam.zoom < 1.0,
            "expected <1.0x unbounded fit, got {}",
            sw_cam.zoom
        );
        assert_eq!(sw_cam.remaining_ms, Some(10_000));
    }

    #[test]
    fn codex_pr1_live_camera_and_cue_regressions() {
        use engine_common::ClockEventKind;
        use spacewars_control::{
            ControlFailureCode, DirectorDirective, DirectorGoal, DirectorTarget,
            LIVE_CAMERA_RETURN_EASE_SECONDS, SCENE_STATE_SCHEMA_VERSION, SceneCameraRequest,
            SceneCueRequest, StageBeat, StageCameraMode,
        };

        let vp = Viewport::new(1280.0, 720.0);
        let mut settings = Settings::default();
        settings.clock.event_profile = engine_common::ClockEventProfile::Off;
        let dt = Duration::from_nanos(16_666_667);

        // --- B3 + B5 + N1 + N3 + N4 on Clock ---
        let mut clock = HostedScenario::new_clock_for_film(
            42,
            &settings,
            vp,
            client_scenarios::ClockTimeSource::from_override(Some("12:34:56")),
        );
        clock.step(&[], dt);

        // B5: Paused Clock cue trigger returns WrongScreen and does not start Rain.
        let paused_trigger = SceneCueRequest {
            schema_version: SCENE_STATE_SCHEMA_VERSION,
            beat: Some(StageBeat::Trigger {
                event: ClockEventKind::Rain,
                crow_count: None,
                flat_stage: None,
                entry_side: None,
            }),
            beats: Vec::new(),
            camera_ttl_ms: None,
            speech_pad_ms: None,
            interrupt_speech: false,
            expected_scenario_revision: None,
            timeout_ms: None,
        };
        let err = clock
            .apply_cue(&paused_trigger, 1, true, vp, None)
            .unwrap_err();
        assert_eq!(err.code, ControlFailureCode::WrongScreen);
        assert_eq!(clock.inner.clock_state().unwrap().event_kind, None);

        // B3: Failed cue on paused Clock (`[camera focus 3x, say missing]`) leaves NO camera mutation.
        let failing_clock_cue = SceneCueRequest {
            schema_version: SCENE_STATE_SCHEMA_VERSION,
            beat: None,
            beats: vec![
                StageBeat::Camera {
                    mode: Some(StageCameraMode::Focus),
                    target: None,
                    targets: Vec::new(),
                    zoom: Some(3.0),
                    padding: None,
                    offset: None,
                    ease_seconds: 0.0,
                },
                StageBeat::Say {
                    actor: "missing".into(),
                    text: "hello".into(),
                    ttl_ms: 1_500,
                    style: spacewars_control::SpeechBubbleStyle::Speech,
                    wait: false,
                    hold_seconds: None,
                    voice: None,
                    rate_wpm: None,
                },
            ],
            camera_ttl_ms: Some(8_000),
            speech_pad_ms: None,
            interrupt_speech: false,
            expected_scenario_revision: None,
            timeout_ms: None,
        };
        let err = clock
            .apply_cue(&failing_clock_cue, 1, true, vp, None)
            .unwrap_err();
        assert_eq!(err.code, ControlFailureCode::InvalidRequest);
        assert!(
            clock.live_camera_transform().is_none(),
            "failed cue must not leak camera mutation (B3)"
        );
        assert!(clock.scene_state_snapshot(1, true).camera.is_none());

        // B3: `[trigger crow, direct invalid_directive]` fails preflight BEFORE spawning Crow.
        let failing_trigger_cue = SceneCueRequest {
            schema_version: SCENE_STATE_SCHEMA_VERSION,
            beat: None,
            beats: vec![
                StageBeat::Trigger {
                    event: ClockEventKind::Crow,
                    crow_count: Some(1),
                    flat_stage: None,
                    entry_side: None,
                },
                StageBeat::Direct {
                    actor: "clock.crow:0".into(),
                    goal: DirectorGoal::new(
                        DirectorDirective::LandOn,
                        DirectorTarget::SelfPos,
                        4_000,
                    ),
                    save_lease_as: None,
                },
            ],
            camera_ttl_ms: None,
            speech_pad_ms: None,
            interrupt_speech: false,
            expected_scenario_revision: None,
            timeout_ms: None,
        };
        let err = clock
            .apply_cue(&failing_trigger_cue, 1, false, vp, None)
            .unwrap_err();
        assert_eq!(err.code, ControlFailureCode::InvalidRequest);
        assert!(
            clock.inner.clock_state().unwrap().crow.is_none(),
            "preflight failure must prevent Clock Trigger side effects (B3)"
        );

        // N4: Clock rejects unsupported `planet(1)` camera target.
        let bad_planet_cam = SceneCameraRequest {
            schema_version: SCENE_STATE_SCHEMA_VERSION,
            mode: Some(StageCameraMode::Follow),
            target: Some(DirectorTarget::Planet { id: 1 }),
            targets: Vec::new(),
            zoom: None,
            padding: None,
            offset: None,
            ease_seconds: 0.0,
            ttl_ms: Some(10_000),
            expected_scenario_revision: None,
            timeout_ms: None,
        };
        let err = clock
            .apply_camera(&bad_planet_cam, 1, true, vp, None)
            .unwrap_err();
        assert_eq!(err.code, ControlFailureCode::InvalidRequest);
        assert!(clock.live_camera_transform().is_none());

        // N3: Expired deadline rejects `apply_camera` cleanly without mutating state.
        let expired_focus = SceneCameraRequest {
            schema_version: SCENE_STATE_SCHEMA_VERSION,
            mode: Some(StageCameraMode::Focus),
            target: None,
            targets: Vec::new(),
            zoom: Some(2.0),
            padding: None,
            offset: None,
            ease_seconds: 0.0,
            ttl_ms: Some(8_000),
            expected_scenario_revision: None,
            timeout_ms: None,
        };
        let err = clock
            .apply_camera(
                &expired_focus,
                1,
                true,
                vp,
                Some(Instant::now() - Duration::from_millis(5)),
            )
            .unwrap_err();
        assert_eq!(err.code, ControlFailureCode::Timeout);
        assert!(clock.live_camera_transform().is_none());

        // N1: Paused viewport resize immediately recomputes Fit framing without
        // advancing simulation tick or TTL.
        let fit_req = SceneCameraRequest {
            schema_version: SCENE_STATE_SCHEMA_VERSION,
            mode: Some(StageCameraMode::Fit),
            target: None,
            targets: vec![
                DirectorTarget::Point { pos: [-42.0, 0.0] },
                DirectorTarget::Point { pos: [42.0, 0.0] },
            ],
            zoom: None,
            padding: Some(1.0),
            offset: None,
            ease_seconds: 0.0,
            ttl_ms: Some(8_000),
            expected_scenario_revision: None,
            timeout_ms: None,
        };
        let fit_landscape = clock.apply_camera(&fit_req, 1, true, vp, None).unwrap();
        let tick_before = fit_landscape.state.tick;
        let portrait = Viewport::new(560.0, 940.0);
        clock.set_viewport(portrait);
        clock.refresh_live_camera_viewport(portrait);
        let resized_snap = clock.scene_state_snapshot(1, true);
        let resized_cam = resized_snap.camera.expect("fit stays active after resize");
        assert_eq!(resized_snap.tick, tick_before);
        assert_eq!(resized_cam.remaining_ms, Some(8_000));
        // Compare against an identical fresh Fit request at the portrait viewport.
        let fresh_portrait = clock
            .apply_camera(&fit_req, 1, true, portrait, None)
            .unwrap()
            .camera
            .unwrap();
        assert!(
            (resized_cam.zoom - fresh_portrait.zoom).abs() < 0.02,
            "paused resize Fit zoom ({:.3}) must match fresh portrait Fit ({:.3}) (N1)",
            resized_cam.zoom,
            fresh_portrait.zoom
        );
        assert!(resized_cam.zoom < 2.5, "portrait Fit must not clip at 4.0x");

        // B5: `clock-launch` accepts unpaused Clock Trigger in `scene cue`.
        let mut clock_launch =
            HostedScenario::new("clock-launch", 42, &settings, vp, ScenarioStartMode::Normal)
                .unwrap();
        clock_launch.step(&[], dt);
        let launch_rain = clock_launch
            .apply_cue(&paused_trigger, 1, false, vp, None)
            .expect("clock-launch should admit unpaused Rain trigger in scene cue (B5)");
        assert_eq!(launch_rain.applied_beats, 1);
        assert_eq!(
            clock_launch.inner.clock_state().unwrap().event_kind,
            Some(ClockEventKind::Rain)
        );

        // --- B3 + N2 on Spacewars ---
        let mut sw =
            HostedScenario::new("spacewars", 42, &settings, vp, ScenarioStartMode::Normal).unwrap();
        let bad_sw_cue = SceneCueRequest {
            schema_version: SCENE_STATE_SCHEMA_VERSION,
            beat: None,
            beats: vec![
                StageBeat::Direct {
                    actor: "spacewars.ship:0".into(),
                    goal: DirectorGoal::new(
                        DirectorDirective::Hold,
                        DirectorTarget::SelfPos,
                        20_000,
                    ),
                    save_lease_as: Some("early".into()),
                },
                StageBeat::Say {
                    actor: "missing".into(),
                    text: "nope".into(),
                    ttl_ms: 1_500,
                    style: spacewars_control::SpeechBubbleStyle::Speech,
                    wait: false,
                    hold_seconds: None,
                    voice: None,
                    rate_wpm: None,
                },
            ],
            camera_ttl_ms: None,
            speech_pad_ms: None,
            interrupt_speech: false,
            expected_scenario_revision: None,
            timeout_ms: None,
        };
        let err = sw.apply_cue(&bad_sw_cue, 1, false, vp, None).unwrap_err();
        assert_eq!(err.code, ControlFailureCode::InvalidRequest);
        assert!(
            sw.scene_state_snapshot(1, false)
                .actors
                .iter()
                .find(|a| a.id == "spacewars.ship:0")
                .unwrap()
                .lease
                .is_none(),
            "failed Spacewars cue must not leave orphan direct lease (B3)"
        );

        // N2: Moving Wide ease summary in Spacewars matches live displayed transform.
        let sw_focus = SceneCameraRequest {
            schema_version: SCENE_STATE_SCHEMA_VERSION,
            mode: Some(StageCameraMode::Focus),
            target: Some(DirectorTarget::Actor {
                id: "spacewars.ship:0".into(),
            }),
            targets: Vec::new(),
            zoom: Some(2.0),
            padding: None,
            offset: None,
            ease_seconds: 0.0,
            ttl_ms: Some(15_000),
            expected_scenario_revision: None,
            timeout_ms: None,
        };
        sw.apply_camera(&sw_focus, 1, false, vp, None).unwrap();
        let sw_wide = SceneCameraRequest {
            schema_version: SCENE_STATE_SCHEMA_VERSION,
            mode: Some(StageCameraMode::Wide),
            target: None,
            targets: Vec::new(),
            zoom: None,
            padding: None,
            offset: None,
            ease_seconds: 3.0,
            ttl_ms: None,
            expected_scenario_revision: None,
            timeout_ms: None,
        };
        sw.apply_camera(&sw_wide, 1, false, vp, None).unwrap();
        for _ in 0..45 {
            sw.step(&[], dt);
            sw.sync_live_camera(1, vp, false);
        }
        let reported = sw
            .scene_state_snapshot(1, false)
            .camera
            .expect("mid-ease Wide summary");
        let live_primary = sw.live_player_panes(vp)[0];
        let displayed =
            sw.live_camera_transform()
                .unwrap()
                .apply(0, live_primary.0, live_primary.1);
        let displayed_zoom = live_primary.0.height / displayed.height;
        assert!(
            (reported.center[0] - displayed.center.x).abs() < 0.1
                && (reported.center[1] - displayed.center.y).abs() < 0.1,
            "SceneState.camera center {:?} must match displayed center ({:.2},{:.2}) (N2)",
            reported.center,
            displayed.center.x,
            displayed.center.y
        );
        assert!(
            (reported.zoom - displayed_zoom).abs() < 0.02,
            "SceneState.camera zoom {:.3} must match displayed zoom {:.3} (N2)",
            reported.zoom,
            displayed_zoom
        );

        // --- B4: Pizza worker (scene_state == None, simulation_worker_updates == Some(n))
        // advances TTL, eases back to Wide, and honors long stall jumps without dropping TTL. ---
        let mut pizza =
            HostedScenario::new("pizza", 42, &settings, vp, ScenarioStartMode::Normal).unwrap();
        let pizza_state = {
            let direct = pizza
                .inner
                .as_any_mut()
                .downcast_mut::<client_scenarios::PizzaClientScenario>()
                .unwrap();
            std::mem::replace(
                &mut direct.state,
                <scenario_pizza::PizzaScenario as engine_common::Scenario>::init(
                    Default::default(),
                    0,
                ),
            )
        };
        let pizza_worker = client_scenarios::PizzaWorkerClientScenario::spawn(
            pizza_state,
            None,
            vp.aspect_ratio(),
        )
        .unwrap();
        pizza_worker.worker().use_manual_pacing();
        pizza.inner = Box::new(pizza_worker);
        assert!(pizza.inner.has_simulation_worker());
        assert!(pizza.inner.scene_state().is_none());

        let pizza_focus = SceneCameraRequest {
            schema_version: SCENE_STATE_SCHEMA_VERSION,
            mode: Some(StageCameraMode::Focus),
            target: None,
            targets: Vec::new(),
            zoom: Some(2.0),
            padding: None,
            offset: None,
            ease_seconds: 0.0,
            ttl_ms: Some(500),
            expected_scenario_revision: None,
            timeout_ms: None,
        };
        let res = pizza
            .apply_camera(&pizza_focus, 1, false, vp, None)
            .unwrap();
        assert_eq!(res.camera.as_ref().unwrap().remaining_ms, Some(500));

        // Paused: advancing zero ticks freezes TTL.
        pizza.sync_live_camera(0, vp, true);
        assert_eq!(
            pizza
                .scene_state_snapshot(1, true)
                .camera
                .unwrap()
                .remaining_ms,
            Some(500)
        );

        // Unpause worker and advance by 35 updates (> 500ms) -> auto-starts Wide return ease!
        pizza.set_realtime_paused(false);
        pizza
            .inner
            .as_any()
            .downcast_ref::<client_scenarios::PizzaWorkerClientScenario>()
            .unwrap()
            .worker()
            .advance(35);
        assert_eq!(pizza.inner.simulation_worker_updates(), Some(35));
        assert_eq!(
            pizza.scene_state_snapshot(1, false).tick,
            35,
            "N2: worker-backed Pizza fallback scene snapshot must report simulation_worker_updates"
        );
        pizza.sync_live_camera(0, vp, false);
        let pizza_returning = pizza
            .scene_state_snapshot(1, false)
            .camera
            .expect("Pizza camera should be easing back to Wide");
        assert_eq!(pizza_returning.mode, StageCameraMode::Wide);
        assert!(pizza_returning.easing);
        assert_eq!(pizza_returning.remaining_ms, None);

        // Simulate a long 120-tick host stall (> 60 ticks) -> finishes return ease cleanly!
        let stall_ticks = ((LIVE_CAMERA_RETURN_EASE_SECONDS * 60.0).ceil() as u64).max(80) + 40;
        pizza
            .inner
            .as_any()
            .downcast_ref::<client_scenarios::PizzaWorkerClientScenario>()
            .unwrap()
            .worker()
            .advance(stall_ticks);
        pizza.sync_live_camera(0, vp, false);
        assert!(
            pizza.live_camera_transform().is_none(),
            "Pizza worker camera must finish return ease even across a >60-tick stall (B4)"
        );
        pizza.inner.shutdown_realtime();

        // --- N6: In-place `reset_round()` (`scorched-earth`) clears live camera ---
        let mut scorched = HostedScenario::new(
            "scorched-earth",
            42,
            &settings,
            vp,
            ScenarioStartMode::Normal,
        )
        .unwrap();
        let sc_cam = scorched
            .apply_camera(&pizza_focus, 1, false, vp, None)
            .unwrap();
        assert!(sc_cam.camera.is_some());
        assert!(scorched.live_camera_transform().is_some());
        let mut acc = Duration::ZERO;
        let mut input = ClientInput::default();
        let mut paused = true;
        let mut bench = false;
        restart_scenario(
            &mut scorched,
            "scorched-earth",
            42,
            &mut acc,
            &mut input,
            &mut paused,
            &mut bench,
            &settings,
            vp,
        )
        .unwrap();
        assert!(
            scorched.live_camera_transform().is_none(),
            "in-place reset_round() must clear active live camera (N6)"
        );
        assert!(scorched.scene_state_snapshot(2, false).camera.is_none());
    }

    #[test]
    fn live_stage_audio_sfx_captions_voiced_say_and_cue_transactionality() {
        use engine_common::ClockEventKind;
        use spacewars_control::{
            ControlFailureCode, SCENE_STATE_SCHEMA_VERSION, SceneCaptionRequest, SceneCueRequest,
            SceneSayRequest, SceneSfxRequest, SpeechBubbleStyle, StageBeat, StageSfxKind,
        };

        struct StubNarrator;
        impl engine_client::film_media::audio::Narrator for StubNarrator {
            fn synthesize(
                &mut self,
                _text: &str,
                _voice: &str,
                _rate_wpm: u16,
                _clip_index: usize,
            ) -> Result<Vec<i16>, String> {
                Ok(vec![3_000; 4_410]) // 200ms at 22,050 Hz
            }
            fn backend_label(&self) -> Option<String> {
                Some("stub-tts".into())
            }
        }

        let vp = Viewport::new(1280.0, 720.0);
        let mut settings = Settings::default();
        settings.clock.event_profile = engine_common::ClockEventProfile::Off;
        let dt = Duration::from_nanos(16_666_667);

        let mut clock = HostedScenario::new_clock_for_film(
            42,
            &settings,
            vp,
            client_scenarios::ClockTimeSource::from_override(Some("12:34:56")),
        );
        *clock.stage_audio.borrow_mut() =
            crate::stage_audio::StageAudioEngine::with_test_narrator(StubNarrator);
        clock.step(&[], dt);

        // 1. Live SFX plays immediately and drains cleanly on virtual clock.
        let sfx = clock
            .apply_sfx(&SceneSfxRequest::new(StageSfxKind::Rimshot), 1, false, None)
            .unwrap();
        assert_eq!(sfx.sound, StageSfxKind::Rimshot);
        assert!(sfx.duration_ms >= 750);
        assert_eq!(sfx.state.audio.as_ref().unwrap().active_sfx, 1);
        clock.sync_live_audio(Duration::from_secs(2), false);
        assert!(clock.scene_state_snapshot(1, false).audio.is_none());

        // 2. Unvoiced live caption shows immediately, freezes while paused, and clears.
        let cap = clock
            .apply_caption(
                &SceneCaptionRequest::new("Intermission", 1_000),
                1,
                true,
                None,
            )
            .unwrap();
        assert!(!cap.spoken);
        assert_eq!(
            cap.state.audio.as_ref().unwrap().caption.as_deref(),
            Some("Intermission")
        );
        clock.sync_live_audio(Duration::from_secs(5), true);
        assert_eq!(
            clock
                .scene_state_snapshot(1, true)
                .audio
                .unwrap()
                .caption
                .as_deref(),
            Some("Intermission"),
            "paused caption countdown must freeze"
        );
        clock
            .apply_caption(&SceneCaptionRequest::new("", 1_000), 1, false, None)
            .unwrap();
        assert!(clock.scene_state_snapshot(1, false).audio.is_none());

        // 3. Transactional cue failure leaves ZERO leaked SFX, captions, or speech!
        let bad_cue = SceneCueRequest {
            schema_version: SCENE_STATE_SCHEMA_VERSION,
            beat: None,
            beats: vec![
                StageBeat::Sfx {
                    sound: StageSfxKind::Fanfare,
                    volume: 1.0,
                    pitch: 1.0,
                    wait: false,
                },
                StageBeat::Caption {
                    text: "Should never appear".into(),
                    voice: None,
                    rate_wpm: None,
                    wait: false,
                    hold_seconds: Some(2.0),
                },
                StageBeat::Say {
                    actor: "clock.missing".into(),
                    text: "Boom".into(),
                    ttl_ms: 2_000,
                    style: SpeechBubbleStyle::Speech,
                    voice: Some("espeak:en-us".into()),
                    rate_wpm: None,
                    wait: false,
                    hold_seconds: None,
                },
            ],
            camera_ttl_ms: None,
            speech_pad_ms: None,
            interrupt_speech: false,
            expected_scenario_revision: None,
            timeout_ms: None,
        };
        let err = clock.apply_cue(&bad_cue, 1, false, vp, None).unwrap_err();
        assert_eq!(err.code, ControlFailureCode::InvalidRequest);
        assert!(
            clock.scene_state_snapshot(1, false).audio.is_none(),
            "failed cue must not leak SFX, captions, or queued TTS"
        );

        // 4. Atomic cue with Trigger + SFX + Caption + voiced Say queues speech
        // sequentially and reveals the actor's bubble only once audio starts.
        let show_cue = SceneCueRequest {
            schema_version: SCENE_STATE_SCHEMA_VERSION,
            beat: None,
            beats: vec![
                StageBeat::Trigger {
                    event: ClockEventKind::Crow,
                    crow_count: Some(1),
                    flat_stage: None,
                    entry_side: None,
                },
                StageBeat::Sfx {
                    sound: StageSfxKind::Fanfare,
                    volume: 0.9,
                    pitch: 1.0,
                    wait: false,
                },
                StageBeat::Caption {
                    text: "Act One: The Crow Arrives".into(),
                    voice: Some("espeak:en-us".into()),
                    rate_wpm: Some(170),
                    wait: false,
                    hold_seconds: Some(0.5),
                },
                StageBeat::Say {
                    actor: "clock.crow:0".into(),
                    text: "Caw! Live audio!".into(),
                    ttl_ms: 2_000,
                    style: SpeechBubbleStyle::Shout,
                    voice: Some("espeak:en-us+m3".into()),
                    rate_wpm: None,
                    wait: false,
                    hold_seconds: None,
                },
            ],
            camera_ttl_ms: None,
            speech_pad_ms: None,
            interrupt_speech: false,
            expected_scenario_revision: None,
            timeout_ms: None,
        };
        let res = clock.apply_cue(&show_cue, 1, false, vp, None).unwrap();
        assert_eq!(res.applied_beats, 4);
        let audio = res.state.audio.expect("audio active after cue");
        assert_eq!(audio.active_sfx, 1);
        assert_eq!(audio.queued_speech, 2);
        // Crow bubble is deferred until narrator finishes its line!
        assert!(
            res.state
                .actors
                .iter()
                .find(|a| a.id == "clock.crow:0")
                .unwrap()
                .saying
                .is_none()
        );

        // Wait for narrator caption to start first, then crow's voiced bubble second!
        let mut saw_narrator = false;
        let mut saw_crow_bubble = false;
        for _ in 0..120 {
            clock.sync_live_audio(Duration::from_millis(20), false);
            let snap = clock.scene_state_snapshot(1, false);
            if let Some(a) = &snap.audio
                && a.active_speaker.as_deref() == Some("narrator")
                && a.caption.as_deref() == Some("Act One: The Crow Arrives")
            {
                saw_narrator = true;
            }
            if snap
                .actors
                .iter()
                .find(|a| a.id == "clock.crow:0")
                .and_then(|a| a.saying.as_deref())
                == Some("Caw! Live audio!")
            {
                saw_crow_bubble = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(saw_narrator, "narrator caption should play first");
        assert!(
            saw_crow_bubble,
            "crow voiced bubble should appear once narrator finishes"
        );

        // 5. Direct voiced `scene say` with interrupt replaces queue cleanly.
        let mut interrupt_say = SceneSayRequest::new("clock.crow:0", "Interrupt!", 1_500);
        interrupt_say.voice = Some("espeak:en-us".into());
        interrupt_say.interrupt = true;
        let say_res = clock.apply_say(&interrupt_say, 1, false).unwrap();
        assert!(say_res.voiced);
        assert_eq!(say_res.state.audio.unwrap().queued_speech, 1);

        // 5b. Reactive `scene cue` with `interrupt_speech: true` atomically flushes
        // prior queued speech ONLY when preflight succeeds.
        let mut bad_interrupt_cue = SceneCueRequest::from_beat(StageBeat::Say {
            actor: "clock.missing".into(),
            text: "Never".into(),
            ttl_ms: 1_000,
            style: SpeechBubbleStyle::Speech,
            voice: Some("espeak:en-us".into()),
            rate_wpm: None,
            wait: false,
            hold_seconds: None,
        });
        bad_interrupt_cue.interrupt_speech = true;
        assert!(
            clock
                .apply_cue(&bad_interrupt_cue, 1, false, vp, None)
                .is_err()
        );
        assert_eq!(
            clock
                .scene_state_snapshot(1, false)
                .audio
                .unwrap()
                .queued_speech,
            1,
            "failed cue with interrupt_speech=true must not flush running speech"
        );
        let mut reactive_cue = SceneCueRequest::from_beats(vec![
            StageBeat::Sfx {
                sound: StageSfxKind::Rimshot,
                volume: 0.9,
                pitch: 1.0,
                wait: false,
            },
            StageBeat::Caption {
                text: "Breaking in live!".into(),
                voice: Some("espeak:en-us".into()),
                rate_wpm: None,
                wait: false,
                hold_seconds: None,
            },
        ]);
        reactive_cue.interrupt_speech = true;
        let reactive_res = clock.apply_cue(&reactive_cue, 1, false, vp, None).unwrap();
        assert_eq!(reactive_res.state.audio.unwrap().queued_speech, 1);

        // 5c. N3: An interrupting cue with [trigger crow(2), caption, brain clock.crow:0 <c3-brain>]
        // on an idle scripted Clock must fail in Pass 1 BEFORE spawning crows or flushing speech.
        let crow_brain_dir = tempfile::tempdir().unwrap();
        let crow_brain_entry = engine_agent::creature_brains::CreatureBrainEntry::new(
            "test-crow-c3",
            engine_agent::creature_brains::CreatureBrainOrigin {
                name: "test-crow-c3".into(),
                task: engine_common::CreatureTask::ClockCrow,
                source_run_id: None,
                generation: Some(1),
                recipe: None,
                notes: None,
            },
            spacewars_ai::c3::C3Genome::random_for_binding(
                41,
                0,
                engine_common::brain_controls::BrainBinding::crow(),
            ),
        )
        .unwrap();
        let crow_brain_path = engine_agent::creature_brains::save_compressed(
            crow_brain_dir.path(),
            &crow_brain_entry,
            false,
        )
        .unwrap();
        let mut clock_fresh =
            HostedScenario::new("clock", 9, &settings, vp, ScenarioStartMode::Normal).unwrap();
        *clock_fresh.stage_audio.borrow_mut() =
            crate::stage_audio::StageAudioEngine::with_test_narrator(StubNarrator);
        let mut prior_cap = SceneCaptionRequest::spoken("Existing narration");
        prior_cap.duration_ms = Some(3_000);
        clock_fresh
            .apply_caption(&prior_cap, 1, false, None)
            .unwrap();
        let mut atomic_fail_cue = SceneCueRequest::from_beats(vec![
            StageBeat::Trigger {
                event: engine_common::ClockEventKind::Crow,
                crow_count: Some(2),
                flat_stage: None,
                entry_side: None,
            },
            StageBeat::Caption {
                text: "Should never play".into(),
                voice: Some("espeak:en-us".into()),
                rate_wpm: None,
                wait: false,
                hold_seconds: None,
            },
            StageBeat::Brain {
                actor: "clock.crow:0".into(),
                brain: crow_brain_path.display().to_string(),
            },
        ]);
        atomic_fail_cue.interrupt_speech = true;
        let atomic_err = clock_fresh
            .apply_cue(&atomic_fail_cue, 1, false, vp, None)
            .unwrap_err();
        assert_eq!(atomic_err.code, ControlFailureCode::ActionUnavailable);
        let after_fail = clock_fresh.scene_state_snapshot(1, false);
        assert!(
            !after_fail
                .actors
                .iter()
                .any(|a| a.id.starts_with("clock.crow:")),
            "N3: failed cue must not leave spawned crows behind"
        );
        assert_eq!(
            after_fail.audio.unwrap().queued_speech,
            1,
            "N3: failed cue must preserve prior active/queued narration"
        );

        // 5d. B2 live Clock host check: individual lease obscuring flock lease does NOT
        // mark flock lease terminal; clearing individual lease completes only individual lease.
        let trigger_one = SceneCueRequest::from_beat(StageBeat::Trigger {
            event: engine_common::ClockEventKind::Crow,
            crow_count: Some(1),
            flat_stage: None,
            entry_side: None,
        });
        clock_fresh
            .apply_cue(&trigger_one, 1, false, vp, None)
            .unwrap();
        let flock_direct = spacewars_control::SceneDirectRequest::new(
            "clock.crow",
            spacewars_control::DirectorGoal::new(
                spacewars_control::DirectorDirective::GoTo,
                spacewars_control::DirectorTarget::Digit { slot: 1 },
                5_000,
            ),
        );
        let flock_res = clock_fresh
            .apply_direct(&flock_direct, 1, false, None)
            .unwrap();
        let flock_id = flock_res.lease.lease_id;
        let indiv_direct = spacewars_control::SceneDirectRequest::new(
            "clock.crow:0",
            spacewars_control::DirectorGoal::new(
                spacewars_control::DirectorDirective::GoTo,
                spacewars_control::DirectorTarget::Digit { slot: 2 },
                5_000,
            ),
        );
        let indiv_res = clock_fresh
            .apply_direct(&indiv_direct, 1, false, None)
            .unwrap();
        let indiv_id = indiv_res.lease.lease_id;
        let snap_obscured = clock_fresh.scene_state_snapshot(1, false);
        let flock_term_pred = spacewars_control::SceneStatePredicate {
            lease_id: Some(flock_id),
            lease_terminal: true,
            ..spacewars_control::SceneStatePredicate::default()
        };
        assert!(
            !flock_term_pred.matches(&snap_obscured),
            "B2: obscured active flock lease must NOT match lease_terminal"
        );
        clock_fresh
            .apply_clear(
                &spacewars_control::SceneClearRequest::new(Some("clock.crow:0".into())),
                1,
                false,
                None,
            )
            .unwrap();
        let snap_after_indiv_clear = clock_fresh.scene_state_snapshot(1, false);
        let indiv_term_pred = spacewars_control::SceneStatePredicate {
            actor: Some("clock.crow:0".into()),
            lease_id: Some(indiv_id),
            lease_terminal: true,
            ..spacewars_control::SceneStatePredicate::default()
        };
        assert!(indiv_term_pred.matches(&snap_after_indiv_clear));
        assert!(
            !flock_term_pred.matches(&snap_after_indiv_clear),
            "B2: flock lease resumes active after clearing individual lease"
        );

        // 5e. N2: Fallback scene snapshot on worker-backed Pizza reports advancing worker ticks.
        let mut pizza =
            HostedScenario::new("pizza", 7, &settings, vp, ScenarioStartMode::Normal).unwrap();
        let pizza_start = pizza.scene_state_snapshot(1, false).tick;
        let pizza_deadline = Instant::now() + Duration::from_secs(5);
        let mut pizza_after = pizza_start;
        while Instant::now() < pizza_deadline {
            pizza.step(&[], dt);
            pizza_after = pizza.scene_state_snapshot(1, false).tick;
            if pizza_after > pizza_start {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            pizza_after > pizza_start,
            "N2: Pizza fallback scene snapshot must report advancing simulation ticks ({pizza_start} -> {pizza_after})"
        );

        // 6. N7: Cue with > LIVE_CUE_MAX_SFX is rejected cleanly without leaking SFX.
        clock.reset_live_audio();
        let mut too_many_sfx = SceneCueRequest::from_beats(vec![
            StageBeat::Sfx {
                sound: StageSfxKind::Fanfare,
                volume: 1.0,
                pitch: 1.0,
                wait: false,
            };
            spacewars_control::LIVE_CUE_MAX_SFX
                + 1
        ]);
        too_many_sfx.speech_pad_ms = None;
        let sfx_err = clock
            .apply_cue(&too_many_sfx, 1, false, vp, None)
            .unwrap_err();
        assert_eq!(sfx_err.code, ControlFailureCode::InvalidRequest);
        assert!(clock.scene_state_snapshot(1, false).audio.is_none());

        // 7. N3: Starting a voiced bubble on worker-backed Spacewars must advance
        // elapsed worker ticks for existing bubbles instead of freezing them.
        let mut sw =
            HostedScenario::new("spacewars", 42, &settings, vp, ScenarioStartMode::Normal).unwrap();
        *sw.stage_audio.borrow_mut() =
            crate::stage_audio::StageAudioEngine::with_test_narrator(StubNarrator);
        let short_bubble = SceneSayRequest::new("spacewars.ship:0", "Brief!", 300);
        sw.apply_say(&short_bubble, 1, false).unwrap();
        let start_tick = sw.scene_state_snapshot(1, false).tick;
        // Let the Spacewars worker advance > 30 ticks (> 500 ms > 300 ms TTL)
        // WITHOUT calling scene_state_snapshot in between.
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            sw.step(&[], dt);
            if sw.authoritative_worker_tick(start_tick) >= start_tick + 30 {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            sw.authoritative_worker_tick(start_tick) >= start_tick + 30,
            "spacewars worker should advance at least 30 ticks"
        );
        // Enqueue a voiced line on ship:1 and sync_live_audio until ship:1 speaks.
        let mut ship1_say = SceneSayRequest::new("spacewars.ship:1", "Second speaker!", 2_000);
        ship1_say.voice = Some("espeak:en-us".into());
        sw.apply_say(&ship1_say, 1, false).unwrap();
        for _ in 0..100 {
            sw.sync_live_audio(Duration::from_millis(16), false);
            let snap = sw.scene_state_snapshot(1, false);
            let ship1_speaking = snap
                .actors
                .iter()
                .find(|a| a.id == "spacewars.ship:1")
                .and_then(|a| a.saying.as_deref())
                == Some("Second speaker!");
            if ship1_speaking {
                let ship0_saying = snap
                    .actors
                    .iter()
                    .find(|a| a.id == "spacewars.ship:0")
                    .and_then(|a| a.saying.as_deref());
                assert!(
                    ship0_saying.is_none(),
                    "N3: expired 300ms bubble on ship:0 must be expired when ship:1 starts speaking (got {ship0_saying:?})"
                );
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}
