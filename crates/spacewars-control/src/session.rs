//! Versioned JSON-lines interactive stage-directing session protocol
//! (`engine-client --stage-session`).
//!
//! Enables freeze-think-step directing with exact tick-level time travel
//! (`rewind` / `undo` / `bookmark`), optional on-demand PNG frame snapshots for
//! multimodal vision models, and deterministic final MP4 printing.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::play::{
    FilmResolvedBrain, FilmResult, STAGE_DEFAULT_FPS, STAGE_DEFAULT_HEIGHT,
    STAGE_DEFAULT_MAX_DURATION_SECONDS, STAGE_DEFAULT_TITLE_CARD_SECONDS, STAGE_DEFAULT_WIDTH,
    STAGE_PLAY_SCHEMA_VERSION, StageBeat, StageBrainBinding, StageCameraMode, StageClockConfig,
    StageNarrationConfig, StagePlayScript, StageScenarioCapabilities, StageWaitCondition,
};
use crate::{ProtocolError, SceneState};

pub const STAGE_SESSION_SCHEMA_VERSION: u32 = 1;
pub const STAGE_SESSION_MAX_REQUEST_BYTES: usize = 256 * 1024;
pub const STAGE_SESSION_MAX_ENTRIES: usize = 1024;
pub const STAGE_SESSION_MAX_BOOKMARKS: usize = 64;
pub const STAGE_SESSION_MAX_BOOKMARK_CHARS: usize = 64;
pub const STAGE_SESSION_MAX_CUES_PER_CALL: usize = 32;
pub const STAGE_SESSION_MAX_STEP_TICKS: u64 = 10_800; // 180 s at 60 Hz
pub const STAGE_SESSION_DEFAULT_STEP_TIMEOUT_SECONDS: f32 = 15.0;
pub const STAGE_SESSION_MIN_SNAPSHOT_STRIP: u8 = 2;
pub const STAGE_SESSION_MAX_SNAPSHOT_STRIP: u8 = 4;
pub const STAGE_SESSION_LOW_LEASE_TTL_MS: u32 = 5_000;

fn default_scenario() -> String {
    "clock".into()
}

fn default_seed() -> u64 {
    42
}

fn default_width() -> u32 {
    STAGE_DEFAULT_WIDTH
}

fn default_height() -> u32 {
    STAGE_DEFAULT_HEIGHT
}

fn default_fps() -> u32 {
    STAGE_DEFAULT_FPS
}

fn default_max_duration_seconds() -> f32 {
    STAGE_DEFAULT_MAX_DURATION_SECONDS
}

fn default_title_card_seconds() -> f32 {
    STAGE_DEFAULT_TITLE_CARD_SECONDS
}

/// Configuration payload for starting a deterministic interactive stage session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StageSessionStartConfig {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    #[serde(default = "default_scenario")]
    pub scenario: String,
    #[serde(default = "default_seed")]
    pub seed: u64,
    #[serde(default = "default_width")]
    pub width: u32,
    #[serde(default = "default_height")]
    pub height: u32,
    #[serde(default = "default_fps")]
    pub fps: u32,
    #[serde(default = "default_max_duration_seconds")]
    pub max_duration_seconds: f32,
    #[serde(default = "default_title_card_seconds")]
    pub title_card_seconds: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clock: Option<StageClockConfig>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub initial_brains: Vec<StageBrainBinding>,
    #[serde(default)]
    pub narration: StageNarrationConfig,
    /// Optional directory (must be outside any Git repository) where requested
    /// PNG frame snapshots are saved. Defaults to a private session temp dir.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot_dir: Option<String>,
    /// Render and return a PNG snapshot of tick 0 immediately after startup.
    #[serde(default)]
    pub snapshot: bool,
    /// Optional caller-supplied correlation ID echoed back verbatim on the matching response.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<u64>,
}

impl StageSessionStartConfig {
    /// Converts this session setup into a valid zero-beat [`StagePlayScript`]
    /// for shared validation and scenario construction.
    pub fn to_script_template(&self) -> StagePlayScript {
        StagePlayScript {
            schema_version: STAGE_PLAY_SCHEMA_VERSION,
            title: self.title.clone(),
            subtitle: self.subtitle.clone(),
            scenario: self.scenario.clone(),
            seed: self.seed,
            width: self.width,
            height: self.height,
            fps: self.fps,
            max_duration_seconds: self.max_duration_seconds,
            title_card_seconds: self.title_card_seconds,
            clock: self.clock.clone(),
            initial_brains: self.initial_brains.clone(),
            narration: self.narration.clone(),
            beats: Vec::new(),
        }
    }

    pub fn validate(&self) -> Result<StageScenarioCapabilities, ProtocolError> {
        let mut template = self.to_script_template();
        // StagePlayScript::validate requires at least one beat; use a minimal
        // synthetic hold to validate all top-level config, clock, brain, and
        // narration constraints consistently with `--film`.
        template.beats.push(StageBeat::Hold { seconds: 0.1 });
        template.validate()?;
        let caps = StageScenarioCapabilities::for_scenario(&self.scenario).ok_or_else(|| {
            ProtocolError::InvalidInput(format!("unsupported stage scenario {:?}", self.scenario))
        })?;
        if let Some(dir) = &self.snapshot_dir
            && (dir.trim().is_empty() || dir.contains('\0'))
        {
            return Err(ProtocolError::InvalidInput(
                "snapshot_dir must be a non-empty path without NUL bytes".into(),
            ));
        }
        Ok(caps)
    }
}

/// Request sent over stdin (one JSON object per line) to `engine-client --stage-session`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum StageSessionRequest {
    /// Initialize a fresh deterministic 60 Hz stage session at tick 0.
    Start(Box<StageSessionStartConfig>),
    /// Apply one or more stage cues (`trigger`, `direct`, `say`, `caption`,
    /// `clear`, `brain`, `camera`, `sfx`, `parallel`, `hold`, `wait`) at the current tick.
    Cue {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        beat: Option<StageBeat>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        beats: Vec<StageBeat>,
        #[serde(default)]
        snapshot: bool,
        /// Optional multi-frame PNG contact sheet (up to `2..=4` panels)
        /// sampled across this cue (capturing mid-speech bubbles, emotes, and
        /// camera motion alongside the end frame; falls back to 1 full-res
        /// frame on 0–1 tick instant cues). Mutually exclusive with `snapshot`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        snapshot_strip: Option<u8>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request_id: Option<u64>,
    },
    /// Advance the frozen simulation forward by an exact tick count, seconds,
    /// or until a [`StageWaitCondition`] matches (with timeout).
    Step {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ticks: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seconds: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        until: Option<Box<StageWaitCondition>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timeout_seconds: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        #[serde(default)]
        snapshot: bool,
        /// Optional multi-frame PNG contact sheet (up to `2..=4` panels)
        /// sampled across this step window (falls back to 1 full-res frame on
        /// 1-tick steps). Mutually exclusive with `snapshot`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        snapshot_strip: Option<u8>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request_id: Option<u64>,
    },
    /// Render the current frozen stage frame to a PNG without advancing time.
    Snapshot {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request_id: Option<u64>,
    },
    /// Inspect current tick, `SceneState`, active lease aliases, bookmarks, and
    /// recorded history without advancing time.
    State {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request_id: Option<u64>,
    },
    /// Save (or update) a named bookmark at the exact current tick and history position.
    Bookmark {
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request_id: Option<u64>,
    },
    /// Rewind time deterministically via replay from tick 0 (using cached TTS).
    /// Exactly one rewind target must be set.
    Rewind {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        back_ticks: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        back_seconds: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to_tick: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to_seconds: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to_bookmark: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        undo_entries: Option<usize>,
        #[serde(default)]
        snapshot: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request_id: Option<u64>,
    },
    /// Render the surviving edited timeline in one clean pass into an atomic
    /// H.264/AAC MP4 (outside Git repos), reusing cached TTS audio. Keeps the
    /// session open so further rewinds/retakes remain possible until `close`.
    Finish {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        output: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        film_dir: Option<String>,
        #[serde(default)]
        overwrite: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        save_script: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request_id: Option<u64>,
    },
    /// Shut down the session cleanly and remove temporary files.
    Close {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request_id: Option<u64>,
    },
}

impl StageSessionRequest {
    pub fn request_id(&self) -> Option<u64> {
        match self {
            Self::Start(cfg) => cfg.request_id,
            Self::Cue { request_id, .. }
            | Self::Step { request_id, .. }
            | Self::Snapshot { request_id }
            | Self::State { request_id }
            | Self::Bookmark { request_id, .. }
            | Self::Rewind { request_id, .. }
            | Self::Finish { request_id, .. }
            | Self::Close { request_id } => *request_id,
        }
    }
    pub fn from_json_line(raw: &str) -> Result<Self, ProtocolError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(ProtocolError::InvalidInput("empty request line".into()));
        }
        let req: Self = serde_json::from_str(trimmed)
            .map_err(|error| ProtocolError::InvalidInput(error.to_string()))?;
        req.validate_shape()?;
        Ok(req)
    }

    pub fn validate_shape(&self) -> Result<(), ProtocolError> {
        match self {
            Self::Start(cfg) => {
                cfg.validate()?;
            }
            Self::Cue {
                beat,
                beats,
                snapshot,
                snapshot_strip,
                ..
            } => {
                let count = usize::from(beat.is_some()) + beats.len();
                if count == 0 {
                    return Err(ProtocolError::InvalidInput(
                        "cue requires either `beat` or non-empty `beats`".into(),
                    ));
                }
                if beat.is_some() && !beats.is_empty() {
                    return Err(ProtocolError::InvalidInput(
                        "cue cannot set both `beat` and `beats`".into(),
                    ));
                }
                if count > STAGE_SESSION_MAX_CUES_PER_CALL {
                    return Err(ProtocolError::InvalidInput(format!(
                        "cue exceeds maximum {STAGE_SESSION_MAX_CUES_PER_CALL} beats per call"
                    )));
                }
                validate_snapshot_strip(*snapshot, *snapshot_strip)?;
            }
            Self::Step {
                ticks,
                seconds,
                until,
                timeout_seconds,
                snapshot,
                snapshot_strip,
                ..
            } => {
                let modes = usize::from(ticks.is_some())
                    + usize::from(seconds.is_some())
                    + usize::from(until.is_some());
                if modes != 1 {
                    return Err(ProtocolError::InvalidInput(
                        "step requires exactly one of `ticks`, `seconds`, or `until`".into(),
                    ));
                }
                if let Some(t) = ticks
                    && (*t == 0 || *t > STAGE_SESSION_MAX_STEP_TICKS)
                {
                    return Err(ProtocolError::InvalidInput(format!(
                        "step ticks {t} out of range (1..={STAGE_SESSION_MAX_STEP_TICKS})"
                    )));
                }
                if let Some(s) = seconds
                    && (!s.is_finite() || *s <= 0.0 || *s > 180.0)
                {
                    return Err(ProtocolError::InvalidInput(format!(
                        "step seconds {s} out of range (0.0 < seconds <= 180.0)"
                    )));
                }
                if timeout_seconds.is_some() && until.is_none() {
                    return Err(ProtocolError::InvalidInput(
                        "step `timeout_seconds` is only valid with `until`".into(),
                    ));
                }
                if let Some(timeout) = timeout_seconds
                    && (!timeout.is_finite() || !(0.05..=180.0).contains(timeout))
                {
                    return Err(ProtocolError::InvalidInput(format!(
                        "step timeout_seconds {timeout} out of range (0.05..=180.0)"
                    )));
                }
                validate_snapshot_strip(*snapshot, *snapshot_strip)?;
            }
            Self::Bookmark { name, .. } => validate_bookmark_name(name)?,
            Self::Rewind {
                back_ticks,
                back_seconds,
                to_tick,
                to_seconds,
                to_bookmark,
                undo_entries,
                ..
            } => {
                let modes = usize::from(back_ticks.is_some())
                    + usize::from(back_seconds.is_some())
                    + usize::from(to_tick.is_some())
                    + usize::from(to_seconds.is_some())
                    + usize::from(to_bookmark.is_some())
                    + usize::from(undo_entries.is_some());
                if modes != 1 {
                    return Err(ProtocolError::InvalidInput(
                        "rewind requires exactly one of `back_ticks`, `back_seconds`, `to_tick`, `to_seconds`, `to_bookmark`, or `undo_entries`".into(),
                    ));
                }
                if let Some(t) = back_ticks
                    && *t == 0
                {
                    return Err(ProtocolError::InvalidInput(
                        "rewind back_ticks must be >= 1".into(),
                    ));
                }
                if let Some(s) = back_seconds
                    && (!s.is_finite() || *s <= 0.0)
                {
                    return Err(ProtocolError::InvalidInput(format!(
                        "rewind back_seconds {s} must be finite and > 0"
                    )));
                }
                if let Some(s) = to_seconds
                    && (!s.is_finite() || *s < 0.0)
                {
                    return Err(ProtocolError::InvalidInput(format!(
                        "rewind to_seconds {s} must be finite and >= 0"
                    )));
                }
                if let Some(name) = to_bookmark {
                    validate_bookmark_name(name)?;
                }
                if let Some(k) = undo_entries
                    && *k == 0
                {
                    return Err(ProtocolError::InvalidInput(
                        "rewind undo_entries must be >= 1".into(),
                    ));
                }
            }
            Self::Finish {
                output,
                film_dir,
                save_script,
                ..
            } => {
                if output.is_some() && film_dir.is_some() {
                    return Err(ProtocolError::InvalidInput(
                        "finish cannot set both `output` and `film_dir`".into(),
                    ));
                }
                for (label, opt) in [
                    ("output", output),
                    ("film_dir", film_dir),
                    ("save_script", save_script),
                ] {
                    if let Some(path) = opt
                        && (path.trim().is_empty() || path.contains('\0'))
                    {
                        return Err(ProtocolError::InvalidInput(format!(
                            "finish `{label}` must be a non-empty path without NUL bytes"
                        )));
                    }
                }
            }
            Self::Snapshot { .. } | Self::State { .. } | Self::Close { .. } => {}
        }
        Ok(())
    }

    pub fn schema_guide() -> serde_json::Value {
        serde_json::json!({
            "schema_version": STAGE_SESSION_SCHEMA_VERSION,
            "ops": [
                "start: { op:'start', title, subtitle?, scenario?='clock', seed?=42, width?=1280, height?=720, fps?=30, max_duration_seconds?=180, title_card_seconds?=2.5, clock?, initial_brains?, narration?, snapshot_dir?, snapshot?=false }",
                "cue: { op:'cue', beat?|beats?, snapshot?=false, snapshot_strip?(2..=4) } — atomic beats; snapshot_strip=up to 4-panel sheet (1 frame if instant)",
                "step: { op:'step', ticks?|seconds?|until?(wait.condition,+timeout_seconds?=15,label?), snapshot?=false, snapshot_strip?(2..=4) } — timeout: ok=true, condition_matched=false",
                "snapshot: { op:'snapshot' } — render frozen PNG",
                "state: { op:'state' } — inspect tick, scene (actors/coords/bounds/leases), bookmarks, history",
                "bookmark: { op:'bookmark', name } — save checkpoint",
                "rewind: { op:'rewind', back_ticks?|back_seconds?|to_tick?|to_seconds?|to_bookmark?|undo_entries?, snapshot?=false } — deterministic replay from tick 0",
                "finish: { op:'finish', output?, film_dir?, overwrite?=false, save_script? } — render MP4 (keeps session open until close)",
                "close: { op:'close' } — exit & clean temp files"
            ],
            "clock_config": "start.clock?: { time?:'HH:MM:SS' (default '20:00:00'; '00:00:00'=midnight), date?:'YYYY-MM-DD', time_format?:'12-hour'|'24-hour', show_date?:bool, theme?:'auto'|'normal'|'christmas', lamps?:'steady'|'lively' }",
            "workflow_tips": [
                "Time freezes between calls. Watch lease_alerts (expired/disturbed/low-TTL) & active_audio. Use snapshot_strip=3..4 on multi-tick say/hold/step cues.",
                "camera(wide/focus/follow/fit, zoom 1..4, offset +y=up, ease 0=cut) & sfx(starts now over speech; wait=true steps clip). Bookmark before retakes."
            ],
            "example_cues": [
                {"op": "start", "title": "Midnight Stage", "scenario": "clock", "clock": {"time": "00:00:00"}, "snapshot": true},
                {"op": "cue", "beats": [
                    {"type": "trigger", "event": "duck", "flat_stage": true, "entry_side": "left"},
                    {"type": "trigger", "event": "crow", "crow_count": 1},
                    {"type": "direct", "actor": "clock.duck", "goal": {"directive": "go_to", "target": "floor(-10)", "arrival_radius": 1.5, "ttl_ms": 20000}, "save_lease_as": "duck_mark"},
                    {"type": "direct", "actor": "clock.crow:0", "goal": {"directive": "perch", "target": "digit(2)", "face": "actor(clock.duck)", "ttl_ms": 25000}},
                    {"type": "direct", "actor": "clock.lamp:left", "goal": {"directive": "follow", "target": "actor(clock.duck)", "narrow": 0.85, "brightness": 1.15, "ttl_ms": 25000}}
                ]},
                {"op": "step", "until": {"lease_ref": "duck_mark", "lease_status": "arrived"}, "timeout_seconds": 10.0, "snapshot": true}
            ]
        })
    }
}

fn validate_snapshot_strip(
    snapshot: bool,
    snapshot_strip: Option<u8>,
) -> Result<(), ProtocolError> {
    if let Some(panels) = snapshot_strip {
        if snapshot {
            return Err(ProtocolError::InvalidInput(
                "cannot set both `snapshot` and `snapshot_strip`; use `snapshot: true` for 1 frame or `snapshot_strip: 2..=4` for a multi-frame contact sheet".into(),
            ));
        }
        if !(STAGE_SESSION_MIN_SNAPSHOT_STRIP..=STAGE_SESSION_MAX_SNAPSHOT_STRIP).contains(&panels)
        {
            return Err(ProtocolError::InvalidInput(format!(
                "snapshot_strip {panels} out of range ({STAGE_SESSION_MIN_SNAPSHOT_STRIP}..={STAGE_SESSION_MAX_SNAPSHOT_STRIP})"
            )));
        }
    }
    Ok(())
}

pub fn validate_bookmark_name(name: &str) -> Result<(), ProtocolError> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.len() > STAGE_SESSION_MAX_BOOKMARK_CHARS {
        return Err(ProtocolError::InvalidInput(format!(
            "bookmark name must be 1..={STAGE_SESSION_MAX_BOOKMARK_CHARS} ASCII characters"
        )));
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
    {
        return Err(ProtocolError::InvalidInput(format!(
            "bookmark name {name:?} may only contain ASCII letters, digits, '_', '-', and '.'"
        )));
    }
    Ok(())
}

/// Compact summary of one recorded timeline entry inside an active stage session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageSessionHistoryEntry {
    pub index: usize,
    pub start_tick: u64,
    pub end_tick: u64,
    pub kind: String,
    pub summary: String,
}

/// Saved time-travel checkpoint inside an active stage session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageSessionBookmark {
    pub name: String,
    pub sim_tick: u64,
    pub entry_count: usize,
}

/// Live summary of a saved `save_lease_as` alias inside an active stage session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageSessionLeaseSummary {
    pub actor: String,
    pub lease_id: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// Remaining simulation milliseconds on this live lease (minimum across
    /// flock members), omitted once completed or expired.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remaining_ms: Option<u32>,
}

/// One currently sounding or queued audio clip extending past the current
/// `video_tick`, helping the director time overlays without guesswork.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StageSessionActiveAudio {
    /// `"caption"`, `"say"`, or `"sfx"`.
    pub kind: String,
    /// Compact identifier (SFX sound name, actor ID, or caption preview).
    pub label: String,
    /// Seconds remaining until this clip finishes past `video_tick`.
    pub remaining_seconds: f64,
}

/// Live summary of the stage camera on the primary stage pane (pane 0) when
/// zoomed, focused, following, fitting, or easing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StageSessionCameraSummary {
    pub mode: StageCameraMode,
    pub zoom: f32,
    pub center: [f32; 2],
    pub easing: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_found: Option<bool>,
    /// Remaining live camera lease time in milliseconds (populated on live
    /// `engine-client` sessions for non-`wide` camera leases; omitted in
    /// offline `--stage-session` replays).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remaining_ms: Option<u32>,
}

/// Structured JSON response emitted on stdout (one JSON line per request).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StageSessionResponse {
    pub schema_version: u32,
    pub ok: bool,
    pub op: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sim_tick: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sim_seconds: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_seconds: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_drain_seconds: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steps_taken: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition_matched: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnostic: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rewound_from_tick: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapped_from_tick: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entries_removed: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history_len: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot_path: Option<String>,
    /// Exact `sim_seconds` timestamps of each panel in a `snapshot_strip`
    /// contact sheet (ordered left-to-right, top-to-bottom).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub snapshot_strip_seconds: Vec<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot_error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene: Option<SceneState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<StageSessionCameraSummary>,
    /// Actionable alerts when a director lease expired, was disturbed
    /// (`arrived -> active`/`blocked`/`target_lost`), or has low remaining TTL.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lease_alerts: Vec<String>,
    /// Currently ringing or queued speech/SFX clips extending past `video_tick`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub active_audio: Vec<StageSessionActiveAudio>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub resolved_brains: Vec<FilmResolvedBrain>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub leases: BTreeMap<String, StageSessionLeaseSummary>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bookmarks: Vec<StageSessionBookmark>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<StageSessionHistoryEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub available_tts: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub film_result: Option<FilmResult>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_script_path: Option<String>,
}

impl StageSessionResponse {
    pub fn err(op: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            schema_version: STAGE_SESSION_SCHEMA_VERSION,
            ok: false,
            op: op.into(),
            request_id: None,
            error: Some(message.into()),
            note: None,
            sim_tick: None,
            sim_seconds: None,
            video_seconds: None,
            audio_drain_seconds: None,
            steps_taken: None,
            condition_matched: None,
            diagnostic: None,
            rewound_from_tick: None,
            snapped_from_tick: None,
            entries_removed: None,
            history_len: None,
            snapshot_path: None,
            snapshot_strip_seconds: Vec::new(),
            snapshot_error: None,
            scene: None,
            camera: None,
            lease_alerts: Vec::new(),
            active_audio: Vec::new(),
            resolved_brains: Vec::new(),
            leases: BTreeMap::new(),
            bookmarks: Vec::new(),
            history: Vec::new(),
            available_tts: None,
            film_result: None,
            saved_script_path: None,
        }
    }

    pub fn ok(op: impl Into<String>) -> Self {
        Self {
            schema_version: STAGE_SESSION_SCHEMA_VERSION,
            ok: true,
            op: op.into(),
            request_id: None,
            error: None,
            note: None,
            sim_tick: None,
            sim_seconds: None,
            video_seconds: None,
            audio_drain_seconds: None,
            steps_taken: None,
            condition_matched: None,
            diagnostic: None,
            rewound_from_tick: None,
            snapped_from_tick: None,
            entries_removed: None,
            history_len: None,
            snapshot_path: None,
            snapshot_strip_seconds: Vec::new(),
            snapshot_error: None,
            scene: None,
            camera: None,
            lease_alerts: Vec::new(),
            active_audio: Vec::new(),
            resolved_brains: Vec::new(),
            leases: BTreeMap::new(),
            bookmarks: Vec::new(),
            history: Vec::new(),
            available_tts: None,
            film_result: None,
            saved_script_path: None,
        }
    }

    pub fn to_json_line(&self) -> Result<String, ProtocolError> {
        serde_json::to_string(self).map_err(|error| ProtocolError::InvalidInput(error.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_step_rewind_and_bookmark_validation_enforce_exclusive_modes() {
        let start = StageSessionRequest::from_json_line(
            r#"{"op":"start","title":"Time Travel Demo","scenario":"clock","seed":7}"#,
        )
        .unwrap();
        assert!(matches!(start, StageSessionRequest::Start(_)));

        // Step requires exactly one mode.
        assert!(StageSessionRequest::from_json_line(r#"{"op":"step"}"#).is_err());
        assert!(
            StageSessionRequest::from_json_line(r#"{"op":"step","ticks":60,"seconds":1.0}"#)
                .is_err()
        );
        assert!(StageSessionRequest::from_json_line(r#"{"op":"step","ticks":0}"#).is_err());
        assert!(
            StageSessionRequest::from_json_line(
                r#"{"op":"step","ticks":60,"timeout_seconds":5.0}"#
            )
            .is_err()
        );
        assert!(StageSessionRequest::from_json_line(r#"{"op":"step","seconds":1.5}"#).is_ok());
        assert!(
            StageSessionRequest::from_json_line(
                r#"{"op":"step","until":{"actor_present":"clock.duck"},"timeout_seconds":6.0,"snapshot":true}"#
            )
            .is_ok()
        );

        // Rewind requires exactly one target.
        assert!(StageSessionRequest::from_json_line(r#"{"op":"rewind"}"#).is_err());
        assert!(
            StageSessionRequest::from_json_line(r#"{"op":"rewind","back_ticks":30,"to_tick":60}"#)
                .is_err()
        );
        assert!(StageSessionRequest::from_json_line(r#"{"op":"rewind","back_ticks":0}"#).is_err());
        assert!(
            StageSessionRequest::from_json_line(r#"{"op":"rewind","to_bookmark":"bad name!"}"#)
                .is_err()
        );
        assert!(
            StageSessionRequest::from_json_line(
                r#"{"op":"rewind","to_bookmark":"before_dance","snapshot":true}"#
            )
            .is_ok()
        );
        assert!(StageSessionRequest::from_json_line(r#"{"op":"rewind","to_tick":0}"#).is_ok());

        // Cue validation.
        assert!(StageSessionRequest::from_json_line(r#"{"op":"cue"}"#).is_err());
        assert!(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beat":{"type":"hold","seconds":0.5}}"#
            )
            .is_ok()
        );
        assert!(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beat":{"type":"hold","seconds":0.5},"snapshot_strip":4}"#
            )
            .is_ok()
        );
        assert!(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beat":{"type":"hold","seconds":0.5},"snapshot":true,"snapshot_strip":3}"#
            )
            .is_err()
        );
        assert!(
            StageSessionRequest::from_json_line(
                r#"{"op":"cue","beat":{"type":"hold","seconds":0.5},"snapshot_strip":1}"#
            )
            .is_err()
        );
        assert!(
            StageSessionRequest::from_json_line(
                r#"{"op":"step","seconds":1.0,"snapshot_strip":5}"#
            )
            .is_err()
        );
        assert!(
            StageSessionRequest::from_json_line(
                r#"{"op":"step","seconds":1.0,"snapshot_strip":2}"#
            )
            .is_ok()
        );

        // Unknown fields rejected; optional request_id correlation accepted.
        assert!(StageSessionRequest::from_json_line(r#"{"op":"state","extra":123}"#).is_err());
        let correlated =
            StageSessionRequest::from_json_line(r#"{"op":"state","request_id":42}"#).unwrap();
        assert_eq!(correlated.request_id(), Some(42));

        // Bookmark names validated.
        assert!(
            StageSessionRequest::from_json_line(r#"{"op":"bookmark","name":"act2-start_1.0"}"#)
                .is_ok()
        );
        assert!(StageSessionRequest::from_json_line(r#"{"op":"bookmark","name":""}"#).is_err());
        assert!(
            StageSessionRequest::from_json_line(r#"{"op":"bookmark","name":"../escape"}"#).is_err()
        );
    }

    #[test]
    fn schema_guide_lists_all_session_ops() {
        let guide = StageSessionRequest::schema_guide();
        assert_eq!(guide["schema_version"], STAGE_SESSION_SCHEMA_VERSION);
        let ops = guide["ops"].as_array().unwrap();
        assert!(ops.len() >= 9);
    }
}
