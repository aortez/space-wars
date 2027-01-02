//! Shared protocol types for controlling a running Space-Wars client.

use std::fmt;

use serde::{Deserialize, Serialize};

mod client;
mod clock;
pub mod device_time;
mod health;
mod input;
pub mod install;
#[cfg(target_os = "linux")]
pub mod network;
mod play;
mod scene;
mod session;
#[cfg(target_os = "linux")]
pub mod update_check;
pub use health::{
    HEALTH_COMMAND, HEALTH_SCHEMA_VERSION, HealthRequest, HealthState, KIOSK_CONTROL_SOCKET,
};
#[cfg(unix)]
pub mod workflows;
pub use clock::{
    CLOCK_MESSAGE_COMMAND, CLOCK_PRESENTS_COMMAND, CLOCK_STATE_COMMAND, CLOCK_STATE_SCHEMA_VERSION,
    CLOCK_TRIGGER_COMMAND, ClockEventInfo, ClockEventKind, ClockMarqueeMessage,
    ClockMessageRequest, ClockPresentsAction, ClockPresentsRequest, ClockPresentsState, ClockState,
    ClockStatePredicate, ClockTriggerRequest,
};
pub use input::{
    INPUT_PRESS_COMMAND, INPUT_SCHEMA_VERSION, InputButton, InputPressRequest, InputPressResult,
    InputProfile, InputReleaseReason,
};
pub use play::{
    FilmBeatFailure, FilmResolvedBrain, FilmResult, STAGE_CALENDAR_MIN_HEIGHT,
    STAGE_CALENDAR_MIN_WIDTH, STAGE_CAMERA_DEFAULT_EASE_SECONDS, STAGE_CAMERA_DEFAULT_FIT_MAX_ZOOM,
    STAGE_CAMERA_DEFAULT_FIT_PADDING, STAGE_CAMERA_DEFAULT_FOCUS_ZOOM,
    STAGE_CAMERA_MAX_EASE_SECONDS, STAGE_CAMERA_MAX_FIT_PADDING, STAGE_CAMERA_MAX_FIT_TARGETS,
    STAGE_CAMERA_MAX_OFFSET, STAGE_CAMERA_MAX_ZOOM, STAGE_CAMERA_MIN_ZOOM, STAGE_CLOCK_MAX_ASPECT,
    STAGE_CLOCK_MIN_ASPECT, STAGE_DEFAULT_FPS, STAGE_DEFAULT_HEIGHT,
    STAGE_DEFAULT_MAX_DURATION_SECONDS, STAGE_DEFAULT_TITLE_CARD_SECONDS,
    STAGE_DEFAULT_WAIT_TIMEOUT_SECONDS, STAGE_DEFAULT_WIDTH, STAGE_MAX_BEATS,
    STAGE_MAX_CAPTION_CHARS, STAGE_MAX_DURATION_SECONDS, STAGE_MAX_HEIGHT,
    STAGE_MAX_TITLE_CARD_SECONDS, STAGE_MAX_WAIT_TIMEOUT_SECONDS, STAGE_MAX_WIDTH,
    STAGE_MIN_DURATION_SECONDS, STAGE_MIN_HEIGHT, STAGE_MIN_WAIT_TIMEOUT_SECONDS, STAGE_MIN_WIDTH,
    STAGE_NARRATION_DEFAULT_PAD_SECONDS, STAGE_NARRATION_DEFAULT_VOICE,
    STAGE_NARRATION_DEFAULT_WPM, STAGE_NARRATION_MAX_PAD_SECONDS, STAGE_NARRATION_MAX_WPM,
    STAGE_NARRATION_MIN_WPM, STAGE_PLAY_SCHEMA_VERSION, STAGE_SFX_DEFAULT_PITCH,
    STAGE_SFX_DEFAULT_VOLUME, STAGE_SFX_MAX_IN_PARALLEL, STAGE_SFX_MAX_PITCH, STAGE_SFX_MAX_VOLUME,
    STAGE_SFX_MIN_PITCH, STAGE_SFX_MIN_VOLUME, STAGE_SUPPORTED_FPS, StageBeat, StageBrainBinding,
    StageCameraMode, StageClockConfig, StageClockDate, StageClockTime, StageLeaseBinding,
    StageNarrationConfig, StagePlanetOwnerFilter, StagePlayScript, StageScenarioCapabilities,
    StageSfxKind, StageWaitCondition, validate_target_capabilities,
};
pub use scene::{
    DIRECTOR_DEFAULT_TTL_MS, DIRECTOR_MAX_TTL_MS, DIRECTOR_MIN_TTL_MS, DirectorDirective,
    DirectorEmote, DirectorExitSide, DirectorGoal, DirectorTarget, LIVE_CAMERA_DEFAULT_TTL_MS,
    LIVE_CAMERA_MAX_TTL_MS, LIVE_CAMERA_MIN_TTL_MS, LIVE_CAMERA_RETURN_EASE_SECONDS,
    LIVE_CAPTION_DEFAULT_DURATION_MS, LIVE_CAPTION_MAX_DURATION_MS, LIVE_CAPTION_MIN_DURATION_MS,
    LIVE_CUE_MAX_BEATS, LIVE_CUE_MAX_SFX, LIVE_SPEECH_MAX_HOLD_MS, LIVE_SPEECH_MAX_PAD_MS,
    LIVE_SPEECH_MIN_HOLD_MS, SCENE_BRAIN_COMMAND, SCENE_CAMERA_COMMAND, SCENE_CAPTION_COMMAND,
    SCENE_CLEAR_COMMAND, SCENE_CUE_COMMAND, SCENE_DIRECT_COMMAND, SCENE_SAY_COMMAND,
    SCENE_SFX_COMMAND, SCENE_STATE_COMMAND, SCENE_STATE_SCHEMA_VERSION, SCENE_WAIT_MAX_CONDITIONS,
    SCENE_WAIT_MAX_NAME_CHARS, SCENE_WAIT_MAX_TICK_DELTA, SCENE_WAIT_MAX_TIMEOUT_MS,
    SCENE_WAIT_MIN_TIMEOUT_MS, SPEECH_DEFAULT_TTL_MS, SPEECH_MAX_CHARS, SPEECH_MAX_TTL_MS,
    SPEECH_MIN_TTL_MS, SceneActor, SceneActorController, SceneActorKind, SceneAudioState,
    SceneBrainRequest, SceneBrainResult, SceneCameraRequest, SceneCameraResult,
    SceneCaptionRequest, SceneCaptionResult, SceneClearRequest, SceneClearResult,
    SceneClockBrainConfig, SceneClockDigit, SceneClockSummary, SceneCompletedLease,
    SceneCueRequest, SceneCueResult, SceneDirectRequest, SceneDirectResult, SceneGoalSummary,
    SceneLeaseStatus, ScenePlanetSummary, SceneSayRequest, SceneSayResult, SceneSeatScore,
    SceneSfxRequest, SceneSfxResult, SceneSpacewarsSummary, SceneState, SceneStatePredicate,
    SceneWaitAnyRequest, SceneWaitResult, SpeechBubbleStyle, actor_id_matches,
};
pub use session::{
    STAGE_SESSION_DEFAULT_STEP_TIMEOUT_SECONDS, STAGE_SESSION_LOW_LEASE_TTL_MS,
    STAGE_SESSION_MAX_BOOKMARK_CHARS, STAGE_SESSION_MAX_BOOKMARKS, STAGE_SESSION_MAX_CUES_PER_CALL,
    STAGE_SESSION_MAX_ENTRIES, STAGE_SESSION_MAX_REQUEST_BYTES, STAGE_SESSION_MAX_SNAPSHOT_STRIP,
    STAGE_SESSION_MAX_STEP_TICKS, STAGE_SESSION_MIN_SNAPSHOT_STRIP, STAGE_SESSION_SCHEMA_VERSION,
    StageSessionActiveAudio, StageSessionBookmark, StageSessionCameraSummary,
    StageSessionHistoryEntry, StageSessionLeaseSummary, StageSessionRequest, StageSessionResponse,
    StageSessionStartConfig, validate_bookmark_name,
};

pub use client::{ControlClient, ControlClientError, UiStatePredicate};

pub const UI_STATE_COMMAND: &str = "ui state";
pub const UI_PRESS_COMMAND: &str = "ui press";
pub const UI_ACTIVATE_COMMAND: &str = "ui activate";
pub const HOST_PAUSE_COMMAND: &str = "host pause";
pub const HOST_SCENARIOS_COMMAND: &str = "host scenarios";
pub const HOST_LAUNCH_COMMAND: &str = "host launch";
pub const HOST_TRAINING_COMMAND: &str = "host training";
pub const UI_STATE_SCHEMA_VERSION: u32 = 1;
pub const HOST_SCENARIOS_SCHEMA_VERSION: u32 = 1;
pub const NO_ACTIVE_SCENARIO_DIAGNOSTICS: &str = "No active scenario diagnostics.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UiScreen {
    #[serde(rename = "launcher.updates")]
    LauncherUpdates,
    #[serde(rename = "pause.updates")]
    PauseUpdates,
    #[serde(rename = "launcher.busy")]
    LauncherBusy,
    #[serde(rename = "launcher.main")]
    LauncherMain,
    #[serde(rename = "launcher.art-studio")]
    LauncherArtStudio,
    #[serde(rename = "launcher.training")]
    LauncherTraining,
    #[serde(rename = "launcher.sound")]
    LauncherSound,
    #[serde(rename = "launcher.info")]
    LauncherInfo,
    #[serde(rename = "launcher.autostart")]
    LauncherAutostart,
    #[serde(rename = "launcher.timezone")]
    LauncherTimezone,
    #[serde(rename = "launcher.power")]
    LauncherPower,
    #[serde(rename = "launcher.controllers")]
    LauncherControllers,
    #[serde(rename = "launcher.network")]
    LauncherNetwork,
    #[serde(rename = "launcher.stations")]
    LauncherStations,
    #[serde(rename = "launcher.settings")]
    LauncherSettings,
    #[serde(rename = "launcher.clock-look")]
    LauncherClockLook,
    #[serde(rename = "launcher.clock-bedtime")]
    LauncherClockBedtime,
    #[serde(rename = "launcher.clock-artwork")]
    LauncherClockArtwork,
    #[serde(rename = "launcher.clock-events")]
    LauncherClockEvents,
    #[serde(rename = "launcher.clock-fonts")]
    LauncherClockFonts,
    #[serde(rename = "launcher.controls")]
    LauncherControls,
    #[serde(rename = "launcher.touch-test")]
    LauncherTouchTest,
    #[serde(rename = "gameplay")]
    Gameplay,
    #[serde(rename = "pause.main")]
    PauseMain,
    #[serde(rename = "pause.sound")]
    PauseSound,
    #[serde(rename = "pause.info")]
    PauseInfo,
    #[serde(rename = "pause.autostart")]
    PauseAutostart,
    #[serde(rename = "pause.timezone")]
    PauseTimezone,
    #[serde(rename = "pause.power")]
    PausePower,
    #[serde(rename = "pause.controllers")]
    PauseControllers,
    #[serde(rename = "pause.network")]
    PauseNetwork,
    #[serde(rename = "pause.stations")]
    PauseStations,
    #[serde(rename = "pause.controls")]
    PauseControls,
    /// The Clock's More page: Controls, Restart, Return to Launcher and App
    /// Settings.
    #[serde(rename = "pause.more")]
    PauseMore,
    /// The Clock's Play as page: the seat, and the characters it can play.
    #[serde(rename = "pause.play")]
    PausePlay,
    /// The Clock's Invite page: the visitors that come in by themselves.
    #[serde(rename = "pause.invite")]
    PauseInvite,
    /// The Clock's Events page: every other event, to start now.
    #[serde(rename = "pause.events")]
    PauseEvents,
    #[serde(rename = "pause.clock")]
    PauseClock,
    #[serde(rename = "pause.clock-look")]
    PauseClockLook,
    #[serde(rename = "pause.clock-bedtime")]
    PauseClockBedtime,
    #[serde(rename = "pause.clock-artwork")]
    PauseClockArtwork,
    #[serde(rename = "pause.clock-events")]
    PauseClockEvents,
    #[serde(rename = "pause.clock-fonts")]
    PauseClockFonts,
    #[serde(rename = "pause.art-studio")]
    PauseArtStudio,
    #[serde(rename = "game-over")]
    GameOver,
}

impl UiScreen {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LauncherUpdates => "launcher.updates",
            Self::PauseUpdates => "pause.updates",
            Self::LauncherBusy => "launcher.busy",
            Self::LauncherMain => "launcher.main",
            Self::LauncherArtStudio => "launcher.art-studio",
            Self::LauncherTraining => "launcher.training",
            Self::LauncherSound => "launcher.sound",
            Self::LauncherInfo => "launcher.info",
            Self::LauncherAutostart => "launcher.autostart",
            Self::LauncherTimezone => "launcher.timezone",
            Self::LauncherPower => "launcher.power",
            Self::LauncherControllers => "launcher.controllers",
            Self::LauncherNetwork => "launcher.network",
            Self::LauncherStations => "launcher.stations",
            Self::LauncherSettings => "launcher.settings",
            Self::LauncherClockLook => "launcher.clock-look",
            Self::LauncherClockBedtime => "launcher.clock-bedtime",
            Self::LauncherClockArtwork => "launcher.clock-artwork",
            Self::LauncherClockEvents => "launcher.clock-events",
            Self::LauncherClockFonts => "launcher.clock-fonts",
            Self::LauncherControls => "launcher.controls",
            Self::LauncherTouchTest => "launcher.touch-test",
            Self::Gameplay => "gameplay",
            Self::PauseMain => "pause.main",
            Self::PauseSound => "pause.sound",
            Self::PauseInfo => "pause.info",
            Self::PauseAutostart => "pause.autostart",
            Self::PauseTimezone => "pause.timezone",
            Self::PausePower => "pause.power",
            Self::PauseControllers => "pause.controllers",
            Self::PauseNetwork => "pause.network",
            Self::PauseStations => "pause.stations",
            Self::PauseControls => "pause.controls",
            Self::PauseMore => "pause.more",
            Self::PausePlay => "pause.play",
            Self::PauseInvite => "pause.invite",
            Self::PauseEvents => "pause.events",
            Self::PauseClock => "pause.clock",
            Self::PauseClockLook => "pause.clock-look",
            Self::PauseClockBedtime => "pause.clock-bedtime",
            Self::PauseClockArtwork => "pause.clock-artwork",
            Self::PauseClockEvents => "pause.clock-events",
            Self::PauseClockFonts => "pause.clock-fonts",
            Self::PauseArtStudio => "pause.art-studio",
            Self::GameOver => "game-over",
        }
    }

    pub const fn is_launcher(self) -> bool {
        matches!(
            self,
            Self::LauncherUpdates
                | Self::LauncherBusy
                | Self::LauncherMain
                | Self::LauncherArtStudio
                | Self::LauncherTraining
                | Self::LauncherSound
                | Self::LauncherInfo
                | Self::LauncherAutostart
                | Self::LauncherTimezone
                | Self::LauncherPower
                | Self::LauncherControllers
                | Self::LauncherClockEvents
                | Self::LauncherClockFonts
                | Self::LauncherClockLook
                | Self::LauncherClockBedtime
                | Self::LauncherClockArtwork
                | Self::LauncherNetwork
                | Self::LauncherStations
                | Self::LauncherSettings
                | Self::LauncherControls
                | Self::LauncherTouchTest
        )
    }
}

impl fmt::Display for UiScreen {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UiAction {
    Up,
    Down,
    Left,
    Right,
    Confirm,
    Back,
    Start,
    Controls,
}

impl UiAction {
    pub const ALL: [Self; 8] = [
        Self::Up,
        Self::Down,
        Self::Left,
        Self::Right,
        Self::Confirm,
        Self::Back,
        Self::Start,
        Self::Controls,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Up => "up",
            Self::Down => "down",
            Self::Left => "left",
            Self::Right => "right",
            Self::Confirm => "confirm",
            Self::Back => "back",
            Self::Start => "start",
            Self::Controls => "controls",
        }
    }

    pub const fn code(self) -> i32 {
        match self {
            Self::Up => 0,
            Self::Down => 1,
            Self::Left => 2,
            Self::Right => 3,
            Self::Confirm => 4,
            Self::Back => 5,
            Self::Start => 6,
            Self::Controls => 7,
        }
    }

    pub const fn from_code(code: i32) -> Option<Self> {
        match code {
            0 => Some(Self::Up),
            1 => Some(Self::Down),
            2 => Some(Self::Left),
            3 => Some(Self::Right),
            4 => Some(Self::Confirm),
            5 => Some(Self::Back),
            6 => Some(Self::Start),
            7 => Some(Self::Controls),
            _ => None,
        }
    }
}

impl fmt::Display for UiAction {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiControl {
    pub id: String,
    pub label: String,
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

impl UiControl {
    pub fn new(id: impl Into<String>, label: impl Into<String>, enabled: bool) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            enabled,
            value: None,
        }
    }

    pub fn with_value(mut self, value: impl Into<String>) -> Self {
        self.value = Some(value.into());
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiState {
    pub schema_version: u32,
    pub revision: u64,
    pub screen: UiScreen,
    pub active_scenario: Option<String>,
    pub selected_scenario: String,
    #[serde(default)]
    pub selected_control: Option<String>,
    #[serde(default)]
    pub controls: Vec<UiControl>,
    #[serde(default)]
    pub actions: Vec<UiAction>,
    pub scenario_revision: Option<u64>,
    pub paused: bool,
    pub benchmark_active: bool,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiPressRequest {
    pub schema_version: u32,
    pub action: UiAction,
    #[serde(default)]
    pub expected_screen: Option<UiScreen>,
    #[serde(default)]
    pub expected_revision: Option<u64>,
}

impl UiPressRequest {
    pub fn new(action: UiAction) -> Self {
        Self {
            schema_version: UI_STATE_SCHEMA_VERSION,
            action,
            expected_screen: None,
            expected_revision: None,
        }
    }

    pub fn from_json(json: &str) -> Result<Self, ProtocolError> {
        let request: Self = serde_json::from_str(json)?;
        validate_schema_version(request.schema_version)?;
        Ok(request)
    }

    pub fn to_json(&self) -> Result<String, ProtocolError> {
        validate_schema_version(self.schema_version)?;
        Ok(serde_json::to_string(self)?)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiActivateRequest {
    pub schema_version: u32,
    pub control_id: String,
    #[serde(default)]
    pub expected_screen: Option<UiScreen>,
    #[serde(default)]
    pub expected_revision: Option<u64>,
}

impl UiActivateRequest {
    pub fn new(control_id: impl Into<String>) -> Self {
        Self {
            schema_version: UI_STATE_SCHEMA_VERSION,
            control_id: control_id.into(),
            expected_screen: None,
            expected_revision: None,
        }
    }

    pub fn from_json(json: &str) -> Result<Self, ProtocolError> {
        let request: Self = serde_json::from_str(json)?;
        validate_schema_version(request.schema_version)?;
        Ok(request)
    }

    pub fn to_json(&self) -> Result<String, ProtocolError> {
        validate_schema_version(self.schema_version)?;
        Ok(serde_json::to_string(self)?)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostPauseRequest {
    pub schema_version: u32,
    #[serde(default)]
    pub expected_screen: Option<UiScreen>,
    #[serde(default)]
    pub expected_revision: Option<u64>,
}

impl HostPauseRequest {
    pub fn new() -> Self {
        Self {
            schema_version: UI_STATE_SCHEMA_VERSION,
            expected_screen: None,
            expected_revision: None,
        }
    }

    pub fn from_json(json: &str) -> Result<Self, ProtocolError> {
        let request: Self = serde_json::from_str(json)?;
        validate_schema_version(request.schema_version)?;
        Ok(request)
    }

    pub fn to_json(&self) -> Result<String, ProtocolError> {
        validate_schema_version(self.schema_version)?;
        Ok(serde_json::to_string(self)?)
    }
}

impl Default for HostPauseRequest {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ScenarioCategory {
    Main,
    Extra,
}

impl fmt::Display for ScenarioCategory {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Main => formatter.write_str("main"),
            Self::Extra => formatter.write_str("extra"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostScenarioInfo {
    pub id: String,
    pub display_name: String,
    pub category: ScenarioCategory,
    pub supports_clock_controls: bool,
    pub supports_benchmark: bool,
    pub active: bool,
    pub selected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostScenariosState {
    pub schema_version: u32,
    pub active_scenario: Option<String>,
    pub selected_scenario: String,
    pub scenarios: Vec<HostScenarioInfo>,
}

impl HostScenariosState {
    pub fn from_json(json: &str) -> Result<Self, ProtocolError> {
        let state: Self = serde_json::from_str(json)?;
        if state.schema_version != HOST_SCENARIOS_SCHEMA_VERSION {
            return Err(ProtocolError::UnsupportedSchemaVersion {
                found: state.schema_version,
                supported: HOST_SCENARIOS_SCHEMA_VERSION,
            });
        }
        Ok(state)
    }

    pub fn to_json(&self) -> Result<String, ProtocolError> {
        if self.schema_version != HOST_SCENARIOS_SCHEMA_VERSION {
            return Err(ProtocolError::UnsupportedSchemaVersion {
                found: self.schema_version,
                supported: HOST_SCENARIOS_SCHEMA_VERSION,
            });
        }
        Ok(serde_json::to_string(self)?)
    }

    pub fn to_pretty_json(&self) -> Result<String, ProtocolError> {
        if self.schema_version != HOST_SCENARIOS_SCHEMA_VERSION {
            return Err(ProtocolError::UnsupportedSchemaVersion {
                found: self.schema_version,
                supported: HOST_SCENARIOS_SCHEMA_VERSION,
            });
        }
        Ok(serde_json::to_string_pretty(self)?)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostLaunchRequest {
    pub schema_version: u32,
    pub scenario: String,
}

impl HostLaunchRequest {
    pub fn new(scenario: impl Into<String>) -> Self {
        Self {
            schema_version: UI_STATE_SCHEMA_VERSION,
            scenario: scenario.into(),
        }
    }

    pub fn from_json(json: &str) -> Result<Self, ProtocolError> {
        let request: Self = serde_json::from_str(json)?;
        validate_schema_version(request.schema_version)?;
        if request.scenario.trim().is_empty() {
            return Err(ProtocolError::InvalidRuntimeField {
                field: "scenario",
                value: request.scenario,
            });
        }
        Ok(request)
    }

    pub fn to_json(&self) -> Result<String, ProtocolError> {
        validate_schema_version(self.schema_version)?;
        if self.scenario.trim().is_empty() {
            return Err(ProtocolError::InvalidRuntimeField {
                field: "scenario",
                value: self.scenario.clone(),
            });
        }
        Ok(serde_json::to_string(self)?)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TrainingViewMode {
    Current,
    Best,
    Split,
}

impl TrainingViewMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Current => "current",
            Self::Best => "best",
            Self::Split => "split",
        }
    }
}

impl fmt::Display for TrainingViewMode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TrainingPanel {
    Replay,
    BrainCurrent,
    BrainBest,
    Insights,
    Runs,
    Steer,
}

impl TrainingPanel {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Replay => "replay",
            Self::BrainCurrent => "brain-current",
            Self::BrainBest => "brain-best",
            Self::Insights => "insights",
            Self::Runs => "runs",
            Self::Steer => "steer",
        }
    }
}

impl fmt::Display for TrainingPanel {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostTrainingRequest {
    pub schema_version: u32,
    #[serde(default)]
    pub view: Option<TrainingViewMode>,
    #[serde(default)]
    pub panel: Option<TrainingPanel>,
    #[serde(default)]
    pub run: Option<String>,
}

impl HostTrainingRequest {
    pub fn new() -> Self {
        Self {
            schema_version: UI_STATE_SCHEMA_VERSION,
            view: None,
            panel: None,
            run: None,
        }
    }

    pub fn from_json(json: &str) -> Result<Self, ProtocolError> {
        let request: Self = serde_json::from_str(json)?;
        validate_schema_version(request.schema_version)?;
        if let Some(run) = &request.run
            && run.trim().is_empty()
        {
            return Err(ProtocolError::InvalidRuntimeField {
                field: "run",
                value: run.clone(),
            });
        }
        Ok(request)
    }

    pub fn to_json(&self) -> Result<String, ProtocolError> {
        validate_schema_version(self.schema_version)?;
        if let Some(run) = &self.run
            && run.trim().is_empty()
        {
            return Err(ProtocolError::InvalidRuntimeField {
                field: "run",
                value: run.clone(),
            });
        }
        Ok(serde_json::to_string(self)?)
    }
}

impl Default for HostTrainingRequest {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ControlFailureCode {
    InvalidRequest,
    WrongScreen,
    StaleRevision,
    ActionUnavailable,
    ControlUnavailable,
    ControlDisabled,
    Timeout,
}

impl fmt::Display for ControlFailureCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            Self::InvalidRequest => "invalid-request",
            Self::WrongScreen => "wrong-screen",
            Self::StaleRevision => "stale-revision",
            Self::ActionUnavailable => "action-unavailable",
            Self::ControlUnavailable => "control-unavailable",
            Self::ControlDisabled => "control-disabled",
            Self::Timeout => "timeout",
        };
        formatter.write_str(label)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ControlFailure {
    pub schema_version: u32,
    pub code: ControlFailureCode,
    pub message: String,
    #[serde(default)]
    pub current_state: Option<UiState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_clock_state: Option<ClockState>,
}

impl ControlFailure {
    pub fn new(
        code: ControlFailureCode,
        message: impl Into<String>,
        current_state: Option<UiState>,
    ) -> Self {
        Self {
            schema_version: UI_STATE_SCHEMA_VERSION,
            code,
            message: message.into(),
            current_state,
            current_clock_state: None,
        }
    }

    pub fn from_json(json: &str) -> Result<Self, ProtocolError> {
        let failure: Self = serde_json::from_str(json)?;
        validate_schema_version(failure.schema_version)?;
        Ok(failure)
    }

    pub fn to_json(&self) -> Result<String, ProtocolError> {
        validate_schema_version(self.schema_version)?;
        Ok(serde_json::to_string(self)?)
    }

    pub fn to_pretty_json(&self) -> Result<String, ProtocolError> {
        validate_schema_version(self.schema_version)?;
        Ok(serde_json::to_string_pretty(self)?)
    }
}

impl UiState {
    pub fn from_json(json: &str) -> Result<Self, ProtocolError> {
        let state: Self = serde_json::from_str(json)?;
        state.validate()?;
        Ok(state)
    }

    pub fn to_json(&self) -> Result<String, ProtocolError> {
        self.validate()?;
        Ok(serde_json::to_string(self)?)
    }

    pub fn to_pretty_json(&self) -> Result<String, ProtocolError> {
        self.validate()?;
        Ok(serde_json::to_string_pretty(self)?)
    }

    fn validate(&self) -> Result<(), ProtocolError> {
        validate_schema_version(self.schema_version)
    }
}

fn validate_schema_version(schema_version: u32) -> Result<(), ProtocolError> {
    if schema_version != UI_STATE_SCHEMA_VERSION {
        return Err(ProtocolError::UnsupportedSchemaVersion {
            found: schema_version,
            supported: UI_STATE_SCHEMA_VERSION,
        });
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeStatus {
    pub active_scenario: Option<String>,
    pub scenario_revision: Option<u64>,
    pub paused: bool,
    pub benchmark_active: bool,
}

impl RuntimeStatus {
    pub fn inactive() -> Self {
        Self {
            active_scenario: None,
            scenario_revision: None,
            paused: false,
            benchmark_active: false,
        }
    }
}

pub fn parse_runtime_status(status: &str) -> Result<RuntimeStatus, ProtocolError> {
    // Launcher diagnostics may follow the inactive header (including while
    // an asynchronous benchmark launch is being polled).
    if status.trim().lines().next() == Some(NO_ACTIVE_SCENARIO_DIAGNOSTICS) {
        return Ok(RuntimeStatus::inactive());
    }

    let scenario = required_status_value(status, "scenario")?;
    if scenario.is_empty() {
        return Err(ProtocolError::InvalidRuntimeField {
            field: "scenario",
            value: scenario.into(),
        });
    }

    Ok(RuntimeStatus {
        active_scenario: Some(scenario.into()),
        scenario_revision: Some(parse_status_value(status, "scenario_revision")?),
        paused: parse_status_value(status, "paused")?,
        benchmark_active: parse_status_value(status, "benchmark_active")?,
    })
}

fn parse_status_value<T>(status: &str, field: &'static str) -> Result<T, ProtocolError>
where
    T: std::str::FromStr,
{
    let value = required_status_value(status, field)?;
    value
        .parse()
        .map_err(|_| ProtocolError::InvalidRuntimeField {
            field,
            value: value.into(),
        })
}

fn required_status_value<'a>(
    status: &'a str,
    field: &'static str,
) -> Result<&'a str, ProtocolError> {
    status
        .lines()
        .find_map(|line| line.strip_prefix(field)?.strip_prefix('='))
        .ok_or(ProtocolError::MissingRuntimeField(field))
}

#[derive(Debug)]
pub enum ProtocolError {
    Json(serde_json::Error),
    InvalidInput(String),
    UnsupportedSchemaVersion { found: u32, supported: u32 },
    MissingRuntimeField(&'static str),
    InvalidRuntimeField { field: &'static str, value: String },
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Json(error) => write!(formatter, "invalid control protocol JSON: {error}"),
            Self::InvalidInput(message) => write!(formatter, "invalid input request: {message}"),
            Self::UnsupportedSchemaVersion { found, supported } => write!(
                formatter,
                "unsupported control schema version {found}; this client supports version {supported}"
            ),
            Self::MissingRuntimeField(field) => {
                write!(formatter, "runtime diagnostics are missing {field}")
            }
            Self::InvalidRuntimeField { field, value } => {
                write!(
                    formatter,
                    "runtime diagnostics have invalid {field} {value:?}"
                )
            }
        }
    }
}

impl std::error::Error for ProtocolError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Json(error) => Some(error),
            Self::UnsupportedSchemaVersion { .. }
            | Self::InvalidInput(_)
            | Self::MissingRuntimeField(_)
            | Self::InvalidRuntimeField { .. } => None,
        }
    }
}

impl From<serde_json::Error> for ProtocolError {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_state() -> UiState {
        UiState {
            schema_version: UI_STATE_SCHEMA_VERSION,
            revision: 42,
            screen: UiScreen::LauncherMain,
            active_scenario: None,
            selected_scenario: "spacewars".into(),
            selected_control: Some("launcher.scenario".into()),
            controls: vec![
                UiControl::new("launcher.scenario.previous", "‹", true).with_value("spacewars"),
                UiControl::new("launcher.scenario.next", "›", true).with_value("spacewars"),
                UiControl::new("launcher.start", "Start Game", true),
            ],
            actions: vec![
                UiAction::Up,
                UiAction::Down,
                UiAction::Left,
                UiAction::Right,
                UiAction::Confirm,
                UiAction::Start,
                UiAction::Controls,
            ],
            scenario_revision: None,
            paused: false,
            benchmark_active: false,
            error: None,
        }
    }

    #[test]
    fn screen_names_are_stable_and_round_trip() {
        let cases = [
            (UiScreen::LauncherBusy, "launcher.busy"),
            (UiScreen::LauncherMain, "launcher.main"),
            (UiScreen::LauncherArtStudio, "launcher.art-studio"),
            (UiScreen::LauncherTraining, "launcher.training"),
            (UiScreen::LauncherSound, "launcher.sound"),
            (UiScreen::LauncherInfo, "launcher.info"),
            (UiScreen::LauncherTimezone, "launcher.timezone"),
            (UiScreen::LauncherPower, "launcher.power"),
            (UiScreen::LauncherSettings, "launcher.settings"),
            (UiScreen::LauncherClockLook, "launcher.clock-look"),
            (UiScreen::LauncherClockBedtime, "launcher.clock-bedtime"),
            (UiScreen::LauncherClockArtwork, "launcher.clock-artwork"),
            (UiScreen::LauncherClockEvents, "launcher.clock-events"),
            (UiScreen::LauncherControls, "launcher.controls"),
            (UiScreen::LauncherTouchTest, "launcher.touch-test"),
            (UiScreen::Gameplay, "gameplay"),
            (UiScreen::PauseMain, "pause.main"),
            (UiScreen::PauseSound, "pause.sound"),
            (UiScreen::PauseInfo, "pause.info"),
            (UiScreen::PauseTimezone, "pause.timezone"),
            (UiScreen::PausePower, "pause.power"),
            (UiScreen::PauseControls, "pause.controls"),
            (UiScreen::PauseMore, "pause.more"),
            (UiScreen::PausePlay, "pause.play"),
            (UiScreen::PauseInvite, "pause.invite"),
            (UiScreen::PauseEvents, "pause.events"),
            (UiScreen::PauseArtStudio, "pause.art-studio"),
            (UiScreen::PauseClock, "pause.clock"),
            (UiScreen::PauseClockLook, "pause.clock-look"),
            (UiScreen::PauseClockBedtime, "pause.clock-bedtime"),
            (UiScreen::PauseClockArtwork, "pause.clock-artwork"),
            (UiScreen::PauseClockEvents, "pause.clock-events"),
            (UiScreen::GameOver, "game-over"),
        ];

        for (screen, name) in cases {
            assert_eq!(screen.as_str(), name);
            assert_eq!(screen.to_string(), name);
            assert_eq!(
                serde_json::to_string(&screen).unwrap(),
                format!("\"{name}\"")
            );
            assert_eq!(
                serde_json::from_str::<UiScreen>(&format!("\"{name}\"")).unwrap(),
                screen
            );
        }
    }

    #[test]
    fn ui_state_json_round_trips_and_rejects_other_versions() {
        let state = sample_state();
        let json = state.to_json().unwrap();
        assert_eq!(UiState::from_json(&json).unwrap(), state);

        let mut unsupported = sample_state();
        unsupported.schema_version += 1;
        assert!(matches!(
            unsupported.to_json(),
            Err(ProtocolError::UnsupportedSchemaVersion { .. })
        ));
        assert!(matches!(
            UiState::from_json(&serde_json::to_string(&unsupported).unwrap()),
            Err(ProtocolError::UnsupportedSchemaVersion { .. })
        ));
    }

    #[test]
    fn ui_state_additions_accept_the_original_v1_payload() {
        let original = r#"{
            "schema_version": 1,
            "revision": 2,
            "screen": "gameplay",
            "active_scenario": "pizza",
            "selected_scenario": "pizza",
            "scenario_revision": 7,
            "paused": false,
            "benchmark_active": false
        }"#;

        let state = UiState::from_json(original).unwrap();

        assert_eq!(state.selected_control, None);
        assert!(state.controls.is_empty());
        assert!(state.actions.is_empty());
        assert_eq!(state.error, None);
    }

    #[test]
    fn action_names_codes_and_json_are_stable() {
        for (code, action) in UiAction::ALL.into_iter().enumerate() {
            assert_eq!(UiAction::from_code(code as i32), Some(action));
            assert_eq!(action.code(), code as i32);
            assert_eq!(action.to_string(), action.as_str());
            assert_eq!(
                serde_json::to_string(&action).unwrap(),
                format!("\"{}\"", action.as_str())
            );
        }
        assert_eq!(UiAction::from_code(99), None);
    }

    #[test]
    fn failure_code_names_are_stable() {
        for (code, name) in [
            (ControlFailureCode::InvalidRequest, "invalid-request"),
            (ControlFailureCode::WrongScreen, "wrong-screen"),
            (ControlFailureCode::StaleRevision, "stale-revision"),
            (ControlFailureCode::ActionUnavailable, "action-unavailable"),
            (
                ControlFailureCode::ControlUnavailable,
                "control-unavailable",
            ),
            (ControlFailureCode::ControlDisabled, "control-disabled"),
            (ControlFailureCode::Timeout, "timeout"),
        ] {
            assert_eq!(code.to_string(), name);
            assert_eq!(serde_json::to_string(&code).unwrap(), format!("\"{name}\""));
        }
    }

    #[test]
    fn mutation_requests_and_structured_failures_round_trip() {
        let mut request = UiPressRequest::new(UiAction::Confirm);
        request.expected_screen = Some(UiScreen::LauncherMain);
        request.expected_revision = Some(4);
        assert_eq!(
            UiPressRequest::from_json(&request.to_json().unwrap()).unwrap(),
            request
        );

        let mut request = UiActivateRequest::new("launcher.settings");
        request.expected_screen = Some(UiScreen::LauncherMain);
        request.expected_revision = Some(5);
        assert_eq!(
            UiActivateRequest::from_json(&request.to_json().unwrap()).unwrap(),
            request
        );

        let mut request = HostPauseRequest::new();
        request.expected_screen = Some(UiScreen::Gameplay);
        request.expected_revision = Some(6);
        assert_eq!(
            HostPauseRequest::from_json(&request.to_json().unwrap()).unwrap(),
            request
        );

        let launch_req = HostLaunchRequest::new("clock");
        assert_eq!(
            HostLaunchRequest::from_json(&launch_req.to_json().unwrap()).unwrap(),
            launch_req
        );
        assert!(HostLaunchRequest::from_json(r#"{"schema_version":1,"scenario":"  "}"#).is_err());

        let mut train_req = HostTrainingRequest::new();
        train_req.view = Some(TrainingViewMode::Split);
        train_req.panel = Some(TrainingPanel::Replay);
        train_req.run = Some("live".into());
        assert_eq!(
            HostTrainingRequest::from_json(&train_req.to_json().unwrap()).unwrap(),
            train_req
        );
        assert!(HostTrainingRequest::from_json(r#"{"schema_version":1,"run":"  "}"#).is_err());

        let scenarios_state = HostScenariosState {
            schema_version: HOST_SCENARIOS_SCHEMA_VERSION,
            active_scenario: Some("clock".into()),
            selected_scenario: "clock".into(),
            scenarios: vec![HostScenarioInfo {
                id: "clock".into(),
                display_name: "Clock".into(),
                category: ScenarioCategory::Main,
                supports_clock_controls: true,
                supports_benchmark: false,
                active: true,
                selected: true,
            }],
        };
        assert_eq!(
            HostScenariosState::from_json(&scenarios_state.to_json().unwrap()).unwrap(),
            scenarios_state
        );

        let failure = ControlFailure::new(
            ControlFailureCode::StaleRevision,
            "expected revision 3 but current revision is 4",
            Some(sample_state()),
        );
        assert_eq!(
            ControlFailure::from_json(&failure.to_json().unwrap()).unwrap(),
            failure
        );
    }

    #[test]
    fn control_values_are_optional_in_json() {
        let json = sample_state().to_json().unwrap();
        let controls = serde_json::from_str::<serde_json::Value>(&json).unwrap()["controls"]
            .as_array()
            .unwrap()
            .clone();

        assert_eq!(controls[0]["value"], "spacewars");
        assert!(controls[2].get("value").is_none());
    }

    #[test]
    fn parses_active_runtime_diagnostics_and_ignores_extra_fields() {
        assert_eq!(
            parse_runtime_status(
                "scenario=pizza\nscenario_revision=9\npaused=true\nbenchmark_active=false\nfps=59.8\n"
            )
            .unwrap(),
            RuntimeStatus {
                active_scenario: Some("pizza".into()),
                scenario_revision: Some(9),
                paused: true,
                benchmark_active: false,
            }
        );
    }

    #[test]
    fn parses_inactive_runtime_diagnostics() {
        assert_eq!(
            parse_runtime_status(NO_ACTIVE_SCENARIO_DIAGNOSTICS).unwrap(),
            RuntimeStatus::inactive()
        );
        for outcome in ["busy", "complete", "failed"] {
            let status = format!(
                "{NO_ACTIVE_SCENARIO_DIAGNOSTICS}\nlaunch_state={outcome}\nlaunch_scenario=pizza\nlaunch_save_ms=13512"
            );
            assert_eq!(
                parse_runtime_status(&status).unwrap(),
                RuntimeStatus::inactive()
            );
        }
    }

    #[test]
    fn rejects_incomplete_or_invalid_runtime_diagnostics() {
        assert!(matches!(
            parse_runtime_status("scenario=spacewars\npaused=false\nbenchmark_active=false\n"),
            Err(ProtocolError::MissingRuntimeField("scenario_revision"))
        ));
        assert!(matches!(
            parse_runtime_status(
                "scenario=spacewars\nscenario_revision=abc\npaused=false\nbenchmark_active=false\n"
            ),
            Err(ProtocolError::InvalidRuntimeField {
                field: "scenario_revision",
                ..
            })
        ));
    }
}
