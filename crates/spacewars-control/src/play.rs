//! Versioned cue-sheet script schema, capability validation, and shared wait
//! evaluation for deterministic in-engine stage filming (`engine-client --film`)
//! and live rehearsal (`spacewars-cli scene play`).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use engine_common::{
    ClockCrowBrainMode, ClockDuckBrainMode, ClockEventKind, ClockEventProfile, ClockLampMode,
    ClockTankBrainMode, ClockThemeChoice, ClockTimeFormat,
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::scene::actor_id_matches;
use crate::{
    DirectorDirective, DirectorEmote, DirectorExitSide, DirectorGoal, DirectorTarget,
    ProtocolError, SPEECH_DEFAULT_TTL_MS, SPEECH_MAX_CHARS, SPEECH_MAX_TTL_MS, SPEECH_MIN_TTL_MS,
    SceneActorController, SceneState, SpeechBubbleStyle,
};

pub const STAGE_PLAY_SCHEMA_VERSION: u32 = 1;

pub const STAGE_MIN_WIDTH: u32 = 320;
pub const STAGE_MAX_WIDTH: u32 = 3840;
pub const STAGE_MIN_HEIGHT: u32 = 240;
pub const STAGE_MAX_HEIGHT: u32 = 2160;
pub const STAGE_DEFAULT_WIDTH: u32 = 1280;
pub const STAGE_DEFAULT_HEIGHT: u32 = 720;

pub const STAGE_SUPPORTED_FPS: [u32; 4] = [15, 20, 30, 60];
pub const STAGE_DEFAULT_FPS: u32 = 30;

pub const STAGE_MIN_DURATION_SECONDS: f32 = 1.0;
pub const STAGE_MAX_DURATION_SECONDS: f32 = 600.0;
pub const STAGE_DEFAULT_MAX_DURATION_SECONDS: f32 = 180.0;

pub const STAGE_MAX_TITLE_CARD_SECONDS: f32 = 10.0;
pub const STAGE_DEFAULT_TITLE_CARD_SECONDS: f32 = 2.5;

pub const STAGE_MIN_WAIT_TIMEOUT_SECONDS: f32 = 0.25;
pub const STAGE_MAX_WAIT_TIMEOUT_SECONDS: f32 = 300.0;
pub const STAGE_DEFAULT_WAIT_TIMEOUT_SECONDS: f32 = 20.0;

pub const STAGE_MAX_CAPTION_CHARS: usize = 320;
pub const STAGE_MAX_BEATS: usize = 256;

pub const STAGE_CLOCK_MIN_ASPECT: f32 = 0.25;
pub const STAGE_CLOCK_MAX_ASPECT: f32 = 4.0;
pub const STAGE_CALENDAR_MIN_WIDTH: u32 = 360;
pub const STAGE_CALENDAR_MIN_HEIGHT: u32 = 320;

pub const STAGE_NARRATION_DEFAULT_VOICE: &str = "en-gb";
pub const STAGE_NARRATION_MIN_WPM: u16 = 80;
pub const STAGE_NARRATION_MAX_WPM: u16 = 350;
pub const STAGE_NARRATION_DEFAULT_WPM: u16 = 175;
pub const STAGE_NARRATION_MAX_PAD_SECONDS: f32 = 5.0;
pub const STAGE_NARRATION_DEFAULT_PAD_SECONDS: f32 = 0.35;

pub const STAGE_CAMERA_MIN_ZOOM: f32 = 1.0;
pub const STAGE_CAMERA_MAX_ZOOM: f32 = 4.0;
pub const STAGE_CAMERA_DEFAULT_FOCUS_ZOOM: f32 = 1.8;
pub const STAGE_CAMERA_DEFAULT_FIT_MAX_ZOOM: f32 = 2.4;
pub const STAGE_CAMERA_DEFAULT_FIT_PADDING: f32 = 8.0;
pub const STAGE_CAMERA_MAX_FIT_PADDING: f32 = 60.0;
pub const STAGE_CAMERA_MAX_FIT_TARGETS: usize = 16;
pub const STAGE_CAMERA_MAX_EASE_SECONDS: f32 = 10.0;
pub const STAGE_CAMERA_DEFAULT_EASE_SECONDS: f32 = 0.6;
pub const STAGE_CAMERA_MAX_OFFSET: f32 = 500.0;

pub const STAGE_SFX_MIN_VOLUME: f32 = 0.05;
pub const STAGE_SFX_MAX_VOLUME: f32 = 1.5;
pub const STAGE_SFX_DEFAULT_VOLUME: f32 = 0.85;
pub const STAGE_SFX_MIN_PITCH: f32 = 0.5;
pub const STAGE_SFX_MAX_PITCH: f32 = 2.0;
pub const STAGE_SFX_DEFAULT_PITCH: f32 = 1.0;
pub const STAGE_SFX_MAX_IN_PARALLEL: usize = 2;

const STAGE_MAX_TITLE_CHARS: usize = 120;
const STAGE_MAX_SUBTITLE_CHARS: usize = 180;
const STAGE_MAX_ALIAS_CHARS: usize = 64;
const STAGE_MAX_VOICE_CHARS: usize = 64;
const STAGE_MAX_WAIT_DEPTH: usize = 8;
const STAGE_MIN_HOLD_SECONDS: f32 = 0.015;
const STAGE_MAX_HOLD_SECONDS: f32 = 120.0;
const STAGE_MIN_CAPTION_HOLD_SECONDS: f32 = 0.1;
const STAGE_MAX_CAPTION_HOLD_SECONDS: f32 = 60.0;

const VALID_LEASE_STATUSES: [&str; 5] = [
    "active",
    "arrived",
    "blocked",
    "target_lost",
    "human_override",
];

fn default_schema_version() -> u32 {
    STAGE_PLAY_SCHEMA_VERSION
}

fn default_scenario() -> String {
    "clock".into()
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

fn default_true() -> bool {
    true
}

fn default_narration_voice() -> String {
    STAGE_NARRATION_DEFAULT_VOICE.into()
}

fn default_narration_rate_wpm() -> u16 {
    STAGE_NARRATION_DEFAULT_WPM
}

fn default_stage_camera_ease_seconds() -> f32 {
    STAGE_CAMERA_DEFAULT_EASE_SECONDS
}

fn default_stage_sfx_volume() -> f32 {
    STAGE_SFX_DEFAULT_VOLUME
}

fn default_stage_sfx_pitch() -> f32 {
    STAGE_SFX_DEFAULT_PITCH
}

/// Built-in deterministic procedural sound effects and comedic/cinematic stings
/// synthesized in-process at 22,050 Hz PCM16 for `--film` and `--stage-session`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StageSfxKind {
    Rimshot,
    SadTrombone,
    Boing,
    Thunder,
    Chime,
    Fanfare,
    DramaticSting,
    Whoosh,
    Spotlight,
    Quack,
    Caw,
    Applause,
}

impl StageSfxKind {
    pub const ALL: [Self; 12] = [
        Self::Rimshot,
        Self::SadTrombone,
        Self::Boing,
        Self::Thunder,
        Self::Chime,
        Self::Fanfare,
        Self::DramaticSting,
        Self::Whoosh,
        Self::Spotlight,
        Self::Quack,
        Self::Caw,
        Self::Applause,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Rimshot => "rimshot",
            Self::SadTrombone => "sad_trombone",
            Self::Boing => "boing",
            Self::Thunder => "thunder",
            Self::Chime => "chime",
            Self::Fanfare => "fanfare",
            Self::DramaticSting => "dramatic_sting",
            Self::Whoosh => "whoosh",
            Self::Spotlight => "spotlight",
            Self::Quack => "quack",
            Self::Caw => "caw",
            Self::Applause => "applause",
        }
    }

    /// Canonical synthesized clip length in 60 Hz simulation ticks (shared by
    /// procedural DSP synthesis, duration-budget checks, and live IPC rehearsal).
    pub const fn duration_ticks(self) -> u64 {
        match self {
            Self::Rimshot => 48,       // 0.80 s
            Self::SadTrombone => 87,   // 1.45 s
            Self::Boing => 27,         // 0.45 s
            Self::Thunder => 96,       // 1.60 s
            Self::Chime => 57,         // 0.95 s
            Self::Fanfare => 69,       // 1.15 s
            Self::DramaticSting => 66, // 1.10 s
            Self::Whoosh => 24,        // 0.40 s
            Self::Spotlight => 12,     // 0.20 s
            Self::Quack => 18,         // 0.30 s
            Self::Caw => 27,           // 0.45 s
            Self::Applause => 90,      // 1.50 s
        }
    }

    /// Canonical synthesized clip length in seconds, matching
    /// [`Self::duration_ticks`] at 60 Hz.
    pub const fn duration_seconds(self) -> f32 {
        self.duration_ticks() as f32 / 60.0
    }
}

/// Framing mode for a purely visual headless stage-film camera beat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StageCameraMode {
    /// Return smoothly to the scenario's natural wide stage framing (`zoom = 1.0`).
    Wide,
    /// Pan and zoom to a static framing resolved at the tick the beat runs.
    Focus,
    /// Pan and zoom while continuously tracking `target` on every 60 Hz tick.
    Follow,
    /// Continuously pan and zoom every 60 Hz tick to keep all resolved
    /// `targets` cleanly framed inside the viewport with margin.
    Fit,
}

impl StageCameraMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Wide => "wide",
            Self::Focus => "focus",
            Self::Follow => "follow",
            Self::Fit => "fit",
        }
    }

    /// Resolves an optional camera `mode` consistently across schema validation,
    /// timeline history summaries, and runtime execution: omitting `mode`
    /// selects `Fit` when `targets` is non-empty, `Focus` when any single-target
    /// framing parameter (`target`, `zoom`, or `offset`) is provided, and `Wide`
    /// otherwise.
    pub const fn resolve(
        mode: Option<Self>,
        has_target: bool,
        has_targets: bool,
        has_zoom: bool,
        has_offset: bool,
    ) -> Self {
        match mode {
            Some(mode) => mode,
            None if has_targets => Self::Fit,
            None if has_target || has_zoom || has_offset => Self::Focus,
            None => Self::Wide,
        }
    }
}

fn default_narration_pad_seconds() -> f32 {
    STAGE_NARRATION_DEFAULT_PAD_SECONDS
}

fn default_stage_clock_event_profile() -> ClockEventProfile {
    ClockEventProfile::Off
}

fn default_stage_clock_lamps() -> ClockLampMode {
    ClockLampMode::Lively
}

fn default_stage_duck_brains() -> ClockDuckBrainMode {
    ClockDuckBrainMode::Scripted
}

fn default_stage_crow_brains() -> ClockCrowBrainMode {
    ClockCrowBrainMode::Scripted
}

fn default_stage_tank_brains() -> ClockTankBrainMode {
    ClockTankBrainMode::Scripted
}

fn default_stage_speech_ttl_ms() -> u32 {
    SPEECH_DEFAULT_TTL_MS
}

fn default_stage_wait_timeout_seconds() -> f32 {
    STAGE_DEFAULT_WAIT_TIMEOUT_SECONDS
}

/// Feature matrix of each filmable scenario used to reject unsupported setup,
/// beat kinds, or wait predicates before rendering begins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StageScenarioCapabilities {
    pub clock_setup: bool,
    pub clock_triggers: bool,
    pub direct_and_clear: bool,
    pub say: bool,
    pub brain_swap: bool,
    pub actor_waits: bool,
    pub clock_waits: bool,
    pub spacewars_waits: bool,
    pub floor_target: bool,
    pub clock_targets: bool,
    pub planet_targets: bool,
}

impl StageScenarioCapabilities {
    /// Live-scenario capability lookup used by `engine-client` for `scene camera`
    /// and `scene cue`, mapping `"clock-launch"` and `"clock-crewed-launch"` to
    /// Clock capabilities and falling back to a camera-only profile for vector
    /// scenarios without director leases (such as `"pizza"` or
    /// `"scorched-earth"`).
    pub fn for_live_scenario(scenario: &str) -> Self {
        let lookup = match scenario {
            "clock-launch" | "clock-crewed-launch" => "clock",
            other => other,
        };
        Self::for_scenario(lookup).unwrap_or(Self {
            clock_setup: false,
            clock_triggers: false,
            direct_and_clear: false,
            say: false,
            brain_swap: false,
            actor_waits: false,
            clock_waits: false,
            spacewars_waits: false,
            floor_target: false,
            clock_targets: false,
            planet_targets: false,
        })
    }

    pub fn for_scenario(scenario: &str) -> Option<Self> {
        match scenario {
            "clock" => Some(Self {
                clock_setup: true,
                clock_triggers: true,
                direct_and_clear: true,
                say: true,
                brain_swap: true,
                actor_waits: true,
                clock_waits: true,
                spacewars_waits: false,
                floor_target: true,
                clock_targets: true,
                planet_targets: false,
            }),
            "spacewars"
            | "spacewars-planetary"
            | "surface-sortie"
            | "surface-sortie-orbit"
            | "surface-sortie-generated"
            | "surface-sortie-world"
            | "surface-expedition" => Some(Self {
                clock_setup: false,
                clock_triggers: false,
                direct_and_clear: true,
                say: true,
                brain_swap: true,
                actor_waits: true,
                clock_waits: false,
                spacewars_waits: true,
                floor_target: false,
                clock_targets: false,
                planet_targets: true,
            }),
            "spacewars-classic" | "spacewars-terrain" => Some(Self {
                clock_setup: false,
                clock_triggers: false,
                direct_and_clear: false,
                say: true,
                brain_swap: false,
                actor_waits: true,
                clock_waits: false,
                spacewars_waits: true,
                floor_target: false,
                clock_targets: false,
                planet_targets: false,
            }),
            "spaceling-lab" | "spaceling-launch" => Some(Self {
                clock_setup: false,
                clock_triggers: false,
                direct_and_clear: true,
                say: true,
                brain_swap: true,
                actor_waits: true,
                clock_waits: false,
                spacewars_waits: false,
                floor_target: false,
                clock_targets: false,
                planet_targets: false,
            }),
            "pizza" | "scorched-earth" | "spacewars-water" | "garden-lab" | "material-lab"
            | "rover-lab" | "terrain-lab" | "terrain-grains" | "null" => Some(Self {
                clock_setup: false,
                clock_triggers: false,
                direct_and_clear: false,
                say: false,
                brain_swap: false,
                actor_waits: false,
                clock_waits: false,
                spacewars_waits: false,
                floor_target: false,
                clock_targets: false,
                planet_targets: false,
            }),
            _ => None,
        }
    }

    pub const fn supported_scenarios() -> &'static [&'static str] {
        &[
            "clock",
            "spacewars",
            "spacewars-planetary",
            "spacewars-classic",
            "spacewars-terrain",
            "surface-sortie",
            "surface-sortie-orbit",
            "surface-sortie-generated",
            "surface-sortie-world",
            "surface-expedition",
            "spaceling-lab",
            "spaceling-launch",
            "pizza",
            "scorched-earth",
            "spacewars-water",
            "garden-lab",
            "material-lab",
            "rover-lab",
            "terrain-lab",
            "terrain-grains",
            "null",
        ]
    }
}

/// Deterministic wall-clock start time for Clock stage plays (`HH:MM` or `HH:MM:SS`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StageClockTime {
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl StageClockTime {
    pub fn parse(raw: &str) -> Result<Self, ProtocolError> {
        let trimmed = raw.trim();
        let parts: Vec<&str> = trimmed.split(':').collect();
        if parts.len() != 2 && parts.len() != 3 {
            return Err(ProtocolError::InvalidInput(format!(
                "invalid clock time {raw:?}; expected HH:MM or HH:MM:SS"
            )));
        }
        let hour = parse_two_digit(parts[0], "hour", raw)?;
        let minute = parse_two_digit(parts[1], "minute", raw)?;
        let second = if parts.len() == 3 {
            parse_two_digit(parts[2], "second", raw)?
        } else {
            0
        };
        if hour > 23 || minute > 59 || second > 59 {
            return Err(ProtocolError::InvalidInput(format!(
                "clock time {raw:?} out of range (00:00:00..=23:59:59)"
            )));
        }
        Ok(Self {
            hour,
            minute,
            second,
        })
    }

    /// Advance by `delta_seconds`, returning the resulting time and whole days rolled over.
    pub fn advance_seconds(self, delta_seconds: u64) -> (Self, u64) {
        let start_secs =
            u64::from(self.hour) * 3600 + u64::from(self.minute) * 60 + u64::from(self.second);
        let total = start_secs.saturating_add(delta_seconds);
        let days = total / 86_400;
        let rem = total % 86_400;
        let hour = (rem / 3600) as u8;
        let minute = ((rem % 3600) / 60) as u8;
        let second = (rem % 60) as u8;
        (
            Self {
                hour,
                minute,
                second,
            },
            days,
        )
    }
}

impl fmt::Display for StageClockTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:02}:{:02}:{:02}", self.hour, self.minute, self.second)
    }
}

impl Serialize for StageClockTime {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for StageClockTime {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw).map_err(serde::de::Error::custom)
    }
}

/// Deterministic civil date for Clock stage plays (`YYYY-MM-DD`, Gregorian-validated).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StageClockDate {
    pub year: u16,
    pub month: u8,
    pub day: u8,
}

impl StageClockDate {
    pub fn parse(raw: &str) -> Result<Self, ProtocolError> {
        let trimmed = raw.trim();
        let parts: Vec<&str> = trimmed.split('-').collect();
        if parts.len() != 3
            || parts[0].len() != 4
            || parts[1].len() != 2
            || parts[2].len() != 2
            || !parts
                .iter()
                .all(|part| part.bytes().all(|b| b.is_ascii_digit()))
        {
            return Err(ProtocolError::InvalidInput(format!(
                "invalid clock date {raw:?}; expected YYYY-MM-DD"
            )));
        }
        let year: u16 = parts[0]
            .parse()
            .map_err(|_| ProtocolError::InvalidInput(format!("invalid year in date {raw:?}")))?;
        let month: u8 = parts[1]
            .parse()
            .map_err(|_| ProtocolError::InvalidInput(format!("invalid month in date {raw:?}")))?;
        let day: u8 = parts[2]
            .parse()
            .map_err(|_| ProtocolError::InvalidInput(format!("invalid day in date {raw:?}")))?;
        if !(1970..=2999).contains(&year) {
            return Err(ProtocolError::InvalidInput(format!(
                "clock date year {year} out of range (1970..=2999)"
            )));
        }
        if !(1..=12).contains(&month) {
            return Err(ProtocolError::InvalidInput(format!(
                "clock date month {month} out of range (1..=12)"
            )));
        }
        let max_day = days_in_month(year, month);
        if day == 0 || day > max_day {
            return Err(ProtocolError::InvalidInput(format!(
                "clock date {raw:?} is not a valid Gregorian calendar date"
            )));
        }
        Ok(Self { year, month, day })
    }

    /// Advance this civil date forward by `days`, clamping cleanly at 2999-12-31.
    pub fn advance_days(mut self, mut days: u64) -> Self {
        while days > 0 {
            let max_day = days_in_month(self.year, self.month);
            if self.day < max_day {
                let step = u64::from(max_day - self.day).min(days);
                self.day += step as u8;
                days -= step;
            } else if self.month < 12 {
                self.month += 1;
                self.day = 1;
                days -= 1;
            } else if self.year < 2999 {
                self.year += 1;
                self.month = 1;
                self.day = 1;
                days -= 1;
            } else {
                break;
            }
        }
        self
    }

    /// ISO weekday (`0 = Monday` ..= `6 = Sunday`), matching `time::Weekday` / Clock.
    pub fn weekday_monday_zero(self) -> u8 {
        // Sakamoto's algorithm yields 0 = Sunday ..= 6 = Saturday.
        const OFFSETS: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
        let mut y = i32::from(self.year);
        let m = usize::from(self.month);
        let d = i32::from(self.day);
        if m < 3 {
            y -= 1;
        }
        let sunday_zero = (y + y / 4 - y / 100 + y / 400 + OFFSETS[m - 1] + d).rem_euclid(7) as u8;
        (sunday_zero + 6) % 7
    }
}

impl fmt::Display for StageClockDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

impl Serialize for StageClockDate {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for StageClockDate {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw).map_err(serde::de::Error::custom)
    }
}

fn parse_two_digit(raw: &str, label: &str, full: &str) -> Result<u8, ProtocolError> {
    if raw.len() != 2 || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ProtocolError::InvalidInput(format!(
            "invalid {label} {raw:?} in clock time {full:?}"
        )));
    }
    raw.parse()
        .map_err(|_| ProtocolError::InvalidInput(format!("invalid {label} in clock time {full:?}")))
}

const fn is_leap_year(year: u16) -> bool {
    (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400)
}

const fn days_in_month(year: u16, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// Clock-specific initial stage configuration (valid only when `scenario == "clock"`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StageClockConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<StageClockTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<StageClockDate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_format: Option<ClockTimeFormat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_date: Option<bool>,
    #[serde(default = "default_stage_clock_event_profile")]
    pub event_profile: ClockEventProfile,
    #[serde(default = "default_stage_clock_lamps")]
    pub lamps: ClockLampMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<ClockThemeChoice>,
    #[serde(default = "default_stage_duck_brains")]
    pub duck_brains: ClockDuckBrainMode,
    #[serde(default = "default_stage_crow_brains")]
    pub crow_brains: ClockCrowBrainMode,
    #[serde(default = "default_stage_tank_brains")]
    pub tank_brains: ClockTankBrainMode,
}

impl Default for StageClockConfig {
    fn default() -> Self {
        Self {
            time: None,
            date: None,
            time_format: None,
            show_date: None,
            event_profile: default_stage_clock_event_profile(),
            lamps: default_stage_clock_lamps(),
            theme: None,
            duck_brains: default_stage_duck_brains(),
            crow_brains: default_stage_crow_brains(),
            tank_brains: default_stage_tank_brains(),
        }
    }
}

/// Brain assignment applied synchronously at simulation tick 0 before beats run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StageBrainBinding {
    pub actor: String,
    pub brain: String,
}

impl StageBrainBinding {
    pub fn validate(&self) -> Result<(), ProtocolError> {
        if self.actor.trim().is_empty() {
            return Err(ProtocolError::InvalidInput(
                "initial_brains actor must not be empty".into(),
            ));
        }
        if self.brain.trim().is_empty() {
            return Err(ProtocolError::InvalidInput(
                "initial_brains brain specifier must not be empty".into(),
            ));
        }
        Ok(())
    }
}

/// Offline narration & subtitle-bar configuration (enabled by default).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StageNarrationConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_narration_voice")]
    pub voice: String,
    #[serde(default = "default_narration_rate_wpm")]
    pub rate_wpm: u16,
    #[serde(default = "default_true")]
    pub subtitle_bar: bool,
    #[serde(default = "default_narration_pad_seconds")]
    pub pad_seconds: f32,
}

impl Default for StageNarrationConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            voice: default_narration_voice(),
            rate_wpm: default_narration_rate_wpm(),
            subtitle_bar: true,
            pad_seconds: default_narration_pad_seconds(),
        }
    }
}

impl StageNarrationConfig {
    pub fn validate(&self) -> Result<(), ProtocolError> {
        validate_voice_name(&self.voice, "narration.voice")?;
        if !(STAGE_NARRATION_MIN_WPM..=STAGE_NARRATION_MAX_WPM).contains(&self.rate_wpm) {
            return Err(ProtocolError::InvalidInput(format!(
                "narration.rate_wpm {} out of range ({STAGE_NARRATION_MIN_WPM}..={STAGE_NARRATION_MAX_WPM})",
                self.rate_wpm
            )));
        }
        if !self.pad_seconds.is_finite()
            || !(0.0..=STAGE_NARRATION_MAX_PAD_SECONDS).contains(&self.pad_seconds)
        {
            return Err(ProtocolError::InvalidInput(format!(
                "narration.pad_seconds {} out of range (0.0..={STAGE_NARRATION_MAX_PAD_SECONDS})",
                self.pad_seconds
            )));
        }
        Ok(())
    }
}

fn validate_voice_name(raw: &str, field: &str) -> Result<(), ProtocolError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > STAGE_MAX_VOICE_CHARS {
        return Err(ProtocolError::InvalidInput(format!(
            "{field} must be 1..={STAGE_MAX_VOICE_CHARS} characters"
        )));
    }
    let name = if let Some((prefix, rest)) = trimmed.split_once(':') {
        if !matches!(prefix, "piper" | "espeak") {
            return Err(ProtocolError::InvalidInput(format!(
                "{field} {raw:?} has unsupported voice prefix {prefix:?} (expected 'piper:' or 'espeak:')"
            )));
        }
        if rest.is_empty() {
            return Err(ProtocolError::InvalidInput(format!(
                "{field} {raw:?} must include a voice name after '{prefix}:'"
            )));
        }
        rest
    } else {
        trimmed
    };
    if name.starts_with('-')
        || name.contains("..")
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'+' | b'.'))
    {
        return Err(ProtocolError::InvalidInput(format!(
            "{field} {raw:?} contains invalid characters (expected ASCII voice name not starting with '-')"
        )));
    }
    Ok(())
}

/// Planet ownership filter used in `StageWaitCondition`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum StagePlanetOwnerFilter {
    Unowned,
    Seat { seat: usize },
}

/// Runtime lease alias binding produced by a `Direct` beat with `save_lease_as`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageLeaseBinding {
    pub actor: String,
    pub lease_id: u64,
}

/// Typed scene-state predicate evaluated by both `engine-client --film` and
/// `spacewars-cli scene play`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StageWaitCondition {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub all: Option<Vec<StageWaitCondition>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub any: Option<Vec<StageWaitCondition>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor_present: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor_absent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lease_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lease_status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub posture: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub controller: Option<SceneActorController>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brain: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_kind: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub event_idle: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clock_lifecycle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clock_phase: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub planet_id: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub planet_owner: Option<StagePlanetOwnerFilter>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub match_over: Option<bool>,
}

impl StageWaitCondition {
    pub fn is_empty(&self) -> bool {
        self.all.is_none()
            && self.any.is_none()
            && self.actor.is_none()
            && self.actor_present.is_none()
            && self.actor_absent.is_none()
            && self.lease_ref.is_none()
            && self.lease_status.is_none()
            && self.posture.is_none()
            && self.controller.is_none()
            && self.brain.is_none()
            && self.event_kind.is_none()
            && !self.event_idle
            && self.clock_lifecycle.is_none()
            && self.clock_phase.is_none()
            && self.planet_id.is_none()
            && self.planet_owner.is_none()
            && self.match_over.is_none()
    }

    pub fn validate(
        &self,
        capabilities: StageScenarioCapabilities,
        scenario: &str,
        declared_leases: &BTreeSet<String>,
        depth: usize,
    ) -> Result<(), ProtocolError> {
        if depth > STAGE_MAX_WAIT_DEPTH {
            return Err(ProtocolError::InvalidInput(format!(
                "wait condition exceeds maximum nesting depth ({STAGE_MAX_WAIT_DEPTH})"
            )));
        }
        if self.is_empty() {
            return Err(ProtocolError::InvalidInput(
                "wait condition must specify at least one predicate".into(),
            ));
        }

        if let Some(children) = &self.all {
            if children.is_empty() {
                return Err(ProtocolError::InvalidInput(
                    "wait condition `all` must not be empty".into(),
                ));
            }
            for child in children {
                child.validate(capabilities, scenario, declared_leases, depth + 1)?;
            }
        }
        if let Some(children) = &self.any {
            if children.is_empty() {
                return Err(ProtocolError::InvalidInput(
                    "wait condition `any` must not be empty".into(),
                ));
            }
            for child in children {
                child.validate(capabilities, scenario, declared_leases, depth + 1)?;
            }
        }

        for (field, value) in [
            ("actor", &self.actor),
            ("actor_present", &self.actor_present),
            ("actor_absent", &self.actor_absent),
            ("lease_ref", &self.lease_ref),
            ("lease_status", &self.lease_status),
            ("posture", &self.posture),
            ("brain", &self.brain),
            ("event_kind", &self.event_kind),
            ("clock_lifecycle", &self.clock_lifecycle),
            ("clock_phase", &self.clock_phase),
        ] {
            if let Some(raw) = value
                && raw.trim().is_empty()
            {
                return Err(ProtocolError::InvalidInput(format!(
                    "wait condition `{field}` must not be empty"
                )));
            }
        }

        if let Some(status) = &self.lease_status
            && !VALID_LEASE_STATUSES.contains(&status.as_str())
        {
            return Err(ProtocolError::InvalidInput(format!(
                "unknown wait lease_status {status:?}; expected one of {}",
                VALID_LEASE_STATUSES.join(", ")
            )));
        }

        if let Some(lease_ref) = &self.lease_ref
            && !declared_leases.contains(lease_ref)
        {
            return Err(ProtocolError::InvalidInput(format!(
                "wait condition references unknown lease_ref {lease_ref:?}; declare it first via a direct beat's save_lease_as"
            )));
        }

        if self.planet_owner.is_some() && self.planet_id.is_none() {
            return Err(ProtocolError::InvalidInput(
                "wait condition `planet_owner` requires `planet_id`".into(),
            ));
        }

        let uses_actor = self.actor.is_some()
            || self.actor_present.is_some()
            || self.actor_absent.is_some()
            || self.posture.is_some()
            || self.controller.is_some()
            || self.brain.is_some();
        if uses_actor && !capabilities.actor_waits {
            return Err(ProtocolError::InvalidInput(format!(
                "scenario {scenario:?} does not publish live actors for actor wait predicates"
            )));
        }

        let uses_lease = self.lease_ref.is_some() || self.lease_status.is_some();
        if uses_lease && !capabilities.direct_and_clear {
            return Err(ProtocolError::InvalidInput(format!(
                "scenario {scenario:?} does not support director leases for lease wait predicates"
            )));
        }

        let uses_clock = self.event_kind.is_some()
            || self.event_idle
            || self.clock_lifecycle.is_some()
            || self.clock_phase.is_some();
        if uses_clock && !capabilities.clock_waits {
            return Err(ProtocolError::InvalidInput(format!(
                "scenario {scenario:?} does not support Clock wait predicates"
            )));
        }

        let uses_spacewars =
            self.planet_id.is_some() || self.planet_owner.is_some() || self.match_over.is_some();
        if uses_spacewars && !capabilities.spacewars_waits {
            return Err(ProtocolError::InvalidInput(format!(
                "scenario {scenario:?} does not support Spacewars planet/match wait predicates"
            )));
        }

        Ok(())
    }

    pub fn matches(
        &self,
        state: &SceneState,
        leases: &BTreeMap<String, StageLeaseBinding>,
    ) -> bool {
        if let Some(children) = &self.all
            && !children.iter().all(|child| child.matches(state, leases))
        {
            return false;
        }
        if let Some(children) = &self.any
            && !children.iter().any(|child| child.matches(state, leases))
        {
            return false;
        }
        if let Some(pattern) = &self.actor_present
            && !state
                .actors
                .iter()
                .any(|actor| actor_id_matches(&actor.id, pattern))
        {
            return false;
        }
        if let Some(pattern) = &self.actor_absent
            && state
                .actors
                .iter()
                .any(|actor| actor_id_matches(&actor.id, pattern))
        {
            return false;
        }
        if let Some(event_kind) = &self.event_kind {
            let matched = state.clock.as_ref().is_some_and(|clock| {
                clock.event_kind.as_deref() == Some(event_kind.as_str())
                    || clock
                        .active_visitors
                        .iter()
                        .any(|visitor| visitor == event_kind)
            });
            if !matched {
                return false;
            }
        }
        if self.event_idle {
            let is_idle = state
                .clock
                .as_ref()
                .is_some_and(|clock| clock.lifecycle == "idle" && clock.event_kind.is_none());
            if !is_idle {
                return false;
            }
        }
        if let Some(lifecycle) = &self.clock_lifecycle {
            let matched = state
                .clock
                .as_ref()
                .is_some_and(|clock| clock.lifecycle == *lifecycle);
            if !matched {
                return false;
            }
        }
        if let Some(phase) = &self.clock_phase {
            let matched = state
                .clock
                .as_ref()
                .is_some_and(|clock| clock.phase.as_deref() == Some(phase.as_str()));
            if !matched {
                return false;
            }
        }
        if let Some(planet_id) = self.planet_id {
            let matched = state.spacewars.as_ref().is_some_and(|sw| {
                sw.planets.iter().any(|planet| {
                    planet.id == planet_id
                        && match self.planet_owner {
                            None => true,
                            Some(StagePlanetOwnerFilter::Unowned) => planet.owner.is_none(),
                            Some(StagePlanetOwnerFilter::Seat { seat }) => {
                                planet.owner == Some(seat)
                            }
                        }
                })
            });
            if !matched {
                return false;
            }
        }
        if let Some(expected_match_over) = self.match_over {
            let matched = state
                .spacewars
                .as_ref()
                .is_some_and(|sw| sw.match_over == expected_match_over);
            if !matched {
                return false;
            }
        }

        let needs_actor_clause = self.actor.is_some()
            || self.lease_ref.is_some()
            || self.lease_status.is_some()
            || self.posture.is_some()
            || self.controller.is_some()
            || self.brain.is_some();
        if needs_actor_clause {
            let binding = match &self.lease_ref {
                Some(alias) => match leases.get(alias) {
                    Some(found) => Some(found),
                    None => return false,
                },
                None => None,
            };

            let live_matches = state.actors.iter().any(|actor| {
                self.actor
                    .as_deref()
                    .is_none_or(|pattern| actor_id_matches(&actor.id, pattern))
                    && binding.is_none_or(|bound| {
                        actor_id_matches(&actor.id, &bound.actor)
                            && actor
                                .lease
                                .as_ref()
                                .is_some_and(|lease| lease.lease_id == bound.lease_id)
                    })
                    && self
                        .posture
                        .as_deref()
                        .is_none_or(|posture| actor.posture == posture)
                    && self
                        .controller
                        .is_none_or(|controller| actor.controller == controller)
                    && self
                        .brain
                        .as_deref()
                        .is_none_or(|brain| actor.brain.as_deref() == Some(brain))
                    && self.lease_status.as_deref().is_none_or(|status| {
                        actor
                            .lease
                            .as_ref()
                            .is_some_and(|lease| lease.status == status)
                    })
            });

            let completed_matches = !live_matches
                && self.lease_ref.is_some()
                && self.posture.is_none()
                && self.controller.is_none()
                && self.brain.is_none()
                && state.completed_leases.iter().any(|lease| {
                    self.actor
                        .as_deref()
                        .is_none_or(|pattern| actor_id_matches(&lease.actor, pattern))
                        && binding.is_none_or(|bound| {
                            actor_id_matches(&lease.actor, &bound.actor)
                                && lease.lease_id == bound.lease_id
                        })
                        && self
                            .lease_status
                            .as_deref()
                            .is_none_or(|status| lease.status == status)
                });

            if !live_matches && !completed_matches {
                return false;
            }
        }

        true
    }

    pub fn description(&self) -> String {
        let mut parts = Vec::new();
        if let Some(children) = &self.all {
            let inner = children
                .iter()
                .map(Self::description)
                .collect::<Vec<_>>()
                .join(" AND ");
            parts.push(format!("all({inner})"));
        }
        if let Some(children) = &self.any {
            let inner = children
                .iter()
                .map(Self::description)
                .collect::<Vec<_>>()
                .join(" OR ");
            parts.push(format!("any({inner})"));
        }
        if let Some(actor) = &self.actor {
            parts.push(format!("actor={actor}"));
        }
        if let Some(actor) = &self.actor_present {
            parts.push(format!("present={actor}"));
        }
        if let Some(actor) = &self.actor_absent {
            parts.push(format!("absent={actor}"));
        }
        if let Some(lease_ref) = &self.lease_ref {
            parts.push(format!("lease_ref={lease_ref}"));
        }
        if let Some(lease_status) = &self.lease_status {
            parts.push(format!("lease_status={lease_status}"));
        }
        if let Some(posture) = &self.posture {
            parts.push(format!("posture={posture}"));
        }
        if let Some(controller) = self.controller {
            parts.push(format!("controller={controller}"));
        }
        if let Some(brain) = &self.brain {
            parts.push(format!("brain={brain}"));
        }
        if let Some(event) = &self.event_kind {
            parts.push(format!("event={event}"));
        }
        if self.event_idle {
            parts.push("event_idle".into());
        }
        if let Some(lifecycle) = &self.clock_lifecycle {
            parts.push(format!("clock_lifecycle={lifecycle}"));
        }
        if let Some(phase) = &self.clock_phase {
            parts.push(format!("clock_phase={phase}"));
        }
        if let Some(planet_id) = self.planet_id {
            match self.planet_owner {
                None => parts.push(format!("planet={planet_id}")),
                Some(StagePlanetOwnerFilter::Unowned) => {
                    parts.push(format!("planet={planet_id}:unowned"));
                }
                Some(StagePlanetOwnerFilter::Seat { seat }) => {
                    parts.push(format!("planet={planet_id}:seat-{seat}"));
                }
            }
        }
        if let Some(match_over) = self.match_over {
            parts.push(format!("match_over={match_over}"));
        }
        if parts.is_empty() {
            "empty".into()
        } else {
            parts.join(", ")
        }
    }

    fn collect_lease_refs(&self, out: &mut Vec<String>) {
        if let Some(lease_ref) = &self.lease_ref
            && !out.contains(lease_ref)
        {
            out.push(lease_ref.clone());
        }
        if let Some(all) = &self.all {
            for child in all {
                child.collect_lease_refs(out);
            }
        }
        if let Some(any) = &self.any {
            for child in any {
                child.collect_lease_refs(out);
            }
        }
    }

    /// Formats compact timeout diagnostics summarizing awaited `lease_ref`
    /// statuses (active, completed, expired, or unbound) alongside each live
    /// actor's posture, canonical-meter position, and active lease.
    pub fn timeout_diagnostics(
        &self,
        state: &SceneState,
        leases: &BTreeMap<String, StageLeaseBinding>,
    ) -> String {
        let mut lease_refs = Vec::new();
        self.collect_lease_refs(&mut lease_refs);
        let mut sections = Vec::new();
        if !lease_refs.is_empty() {
            let lease_parts: Vec<String> = lease_refs
                .iter()
                .map(|alias| match leases.get(alias) {
                    Some(binding) => {
                        let status = if let Some(active) = state
                            .actors
                            .iter()
                            .filter(|actor| actor_id_matches(&actor.id, &binding.actor))
                            .find_map(|actor| {
                                actor
                                    .lease
                                    .as_ref()
                                    .filter(|lease| lease.lease_id == binding.lease_id)
                            }) {
                            active.status.clone()
                        } else if let Some(completed) =
                            state.completed_leases.iter().find(|entry| {
                                actor_id_matches(&entry.actor, &binding.actor)
                                    && entry.lease_id == binding.lease_id
                            })
                        {
                            format!("completed:{}", completed.status)
                        } else {
                            "not_in_snapshot".to_owned()
                        };
                        format!("{alias}({}#{}:{status})", binding.actor, binding.lease_id)
                    }
                    None => format!("{alias}(unbound)"),
                })
                .collect();
            sections.push(format!("leases=[{}]", lease_parts.join(", ")));
        }
        let actors: Vec<String> = state
            .actors
            .iter()
            .map(|actor| {
                let pos = format!("@{:.0},{:.0}", actor.pos[0], actor.pos[1]);
                match &actor.lease {
                    Some(lease) => format!(
                        "{}({}{pos};{}#{})",
                        actor.id, actor.posture, lease.status, lease.lease_id
                    ),
                    None => format!("{}({}{pos})", actor.id, actor.posture),
                }
            })
            .collect();
        sections.push(format!("actors=[{}]", actors.join(", ")));
        sections.join("; ")
    }
}

/// One dramatic or tactical beat in a [`StagePlayScript`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum StageBeat {
    /// Spoken narrator line and/or bottom subtitle bar caption.
    Caption {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        voice: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rate_wpm: Option<u16>,
        /// When `true` (default), advance the simulation until narration finishes
        /// (or readable hold duration when narration is disabled).
        #[serde(default = "default_true")]
        wait: bool,
        /// Optional explicit hold duration (overrides automatic reading hold when
        /// narration is disabled, or serves as a minimum hold when narrated).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hold_seconds: Option<f32>,
    },
    /// Clock event trigger (e.g. `duck`, `crow`, `rain`, `snow`, `tanks`, `marquee`).
    Trigger {
        event: ClockEventKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        crow_count: Option<u8>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        flat_stage: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        entry_side: Option<DirectorExitSide>,
    },
    /// Install or renew a bounded-TTL [`DirectorGoal`] lease on an actor.
    Direct {
        actor: String,
        goal: DirectorGoal,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        save_lease_as: Option<String>,
    },
    /// Attach (or clear when `text` is empty) an in-world speech bubble above an
    /// actor, with optional spoken character voice and blocking turn pacing.
    Say {
        actor: String,
        text: String,
        #[serde(default = "default_stage_speech_ttl_ms")]
        ttl_ms: u32,
        #[serde(default)]
        style: SpeechBubbleStyle,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        voice: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rate_wpm: Option<u16>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        wait: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hold_seconds: Option<f32>,
    },
    /// Clear one actor's lease or all active leases (`actor = None`).
    Clear {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        actor: Option<String>,
    },
    /// Hot-swap a live actor's brain (`scripted`, `mix`, `neural`, or trained slug).
    Brain { actor: String, brain: String },
    /// Purely visual headless stage camera cut, pan, zoom, follow, or multi-target
    /// ensemble `fit` beat (never alters gameplay physics or world scale). Allowed
    /// standalone or once inside `parallel`.
    Camera {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mode: Option<StageCameraMode>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<DirectorTarget>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        targets: Vec<DirectorTarget>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        zoom: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        padding: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        offset: Option<[f32; 2]>,
        #[serde(default = "default_stage_camera_ease_seconds")]
        ease_seconds: f32,
    },
    /// Deterministic built-in procedural sound effect or sting mixed directly
    /// onto the film audio track at the current tick (overlays cleanly over
    /// speech and parallel action; when `wait = true`, advances simulation
    /// through the clip duration).
    Sfx {
        sound: StageSfxKind,
        #[serde(default = "default_stage_sfx_volume")]
        volume: f32,
        #[serde(default = "default_stage_sfx_pitch")]
        pitch: f32,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        wait: bool,
    },
    /// Step the simulation until `condition` matches or `timeout_seconds` elapses.
    Wait {
        condition: Box<StageWaitCondition>,
        #[serde(default = "default_stage_wait_timeout_seconds")]
        timeout_seconds: f32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
    /// Step the simulation unconditionally for `seconds`.
    Hold { seconds: f32 },
    /// Execute a flat non-conflicting list of instant cues (`Trigger`, `Direct`,
    /// `Say`, `Clear`, `Brain`, `Camera`, `Sfx`) in order on the same simulation tick.
    Parallel { beats: Vec<StageBeat> },
}

impl StageBeat {
    pub const fn kind_name(&self) -> &'static str {
        match self {
            Self::Caption { .. } => "caption",
            Self::Trigger { .. } => "trigger",
            Self::Direct { .. } => "direct",
            Self::Say { .. } => "say",
            Self::Clear { .. } => "clear",
            Self::Brain { .. } => "brain",
            Self::Camera { .. } => "camera",
            Self::Sfx { .. } => "sfx",
            Self::Wait { .. } => "wait",
            Self::Hold { .. } => "hold",
            Self::Parallel { .. } => "parallel",
        }
    }
}

/// Complete versioned stage-play cue sheet rendered by `engine-client --film`
/// or rehearsed live by `spacewars-cli scene play`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StagePlayScript {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    #[serde(default = "default_scenario")]
    pub scenario: String,
    #[serde(default)]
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
    pub beats: Vec<StageBeat>,
}

impl StagePlayScript {
    pub fn from_json(json: &str) -> Result<Self, ProtocolError> {
        let script: Self = serde_json::from_str(json)?;
        script.validate()?;
        Ok(script)
    }

    pub fn to_json(&self) -> Result<String, ProtocolError> {
        self.validate()?;
        Ok(serde_json::to_string(self)?)
    }

    pub fn to_pretty_json(&self) -> Result<String, ProtocolError> {
        self.validate()?;
        Ok(serde_json::to_string_pretty(self)?)
    }

    pub fn capabilities(&self) -> Option<StageScenarioCapabilities> {
        StageScenarioCapabilities::for_scenario(&self.scenario)
    }

    /// Returns whether the script relies on offline-only setup fields (`clock.*`,
    /// `seed`, render dimensions, title card, or narration) that live IPC
    /// rehearsal (`spacewars-cli scene play`) cannot enforce on an already-running host.
    pub fn offline_only_features(&self) -> Vec<&'static str> {
        let mut features = Vec::new();
        if self.clock.is_some() {
            features.push("clock setup (time/date/theme/profile/brains)");
        }
        if self.seed != 0 {
            features.push("deterministic seed");
        }
        if self.title_card_seconds > 0.0 {
            features.push("opening title card");
        }
        if self.narration.enabled {
            features.push("spoken narration audio");
            if self.beats.iter().any(beat_has_character_voice) {
                features.push("spoken character dialogue audio");
            }
        }
        if self.beats.iter().any(beat_has_sfx) {
            features.push("procedural sound effects (sfx)");
        }
        features
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        if self.schema_version != STAGE_PLAY_SCHEMA_VERSION {
            return Err(ProtocolError::UnsupportedSchemaVersion {
                found: self.schema_version,
                supported: STAGE_PLAY_SCHEMA_VERSION,
            });
        }

        validate_display_text(&self.title, "title", STAGE_MAX_TITLE_CHARS, false)?;
        if let Some(subtitle) = &self.subtitle {
            validate_display_text(subtitle, "subtitle", STAGE_MAX_SUBTITLE_CHARS, false)?;
        }

        let Some(capabilities) = StageScenarioCapabilities::for_scenario(&self.scenario) else {
            return Err(ProtocolError::InvalidInput(format!(
                "unsupported film scenario {:?}; supported scenarios: {}",
                self.scenario,
                StageScenarioCapabilities::supported_scenarios().join(", ")
            )));
        };

        if !(STAGE_MIN_WIDTH..=STAGE_MAX_WIDTH).contains(&self.width)
            || !self.width.is_multiple_of(2)
        {
            return Err(ProtocolError::InvalidInput(format!(
                "width {} must be an even integer in {STAGE_MIN_WIDTH}..={STAGE_MAX_WIDTH}",
                self.width
            )));
        }
        if !(STAGE_MIN_HEIGHT..=STAGE_MAX_HEIGHT).contains(&self.height)
            || !self.height.is_multiple_of(2)
        {
            return Err(ProtocolError::InvalidInput(format!(
                "height {} must be an even integer in {STAGE_MIN_HEIGHT}..={STAGE_MAX_HEIGHT}",
                self.height
            )));
        }
        if !STAGE_SUPPORTED_FPS.contains(&self.fps) {
            return Err(ProtocolError::InvalidInput(format!(
                "fps {} unsupported; choose from 15, 20, 30, or 60",
                self.fps
            )));
        }

        if capabilities.clock_setup {
            let aspect = self.width as f32 / self.height as f32;
            if !(STAGE_CLOCK_MIN_ASPECT..=STAGE_CLOCK_MAX_ASPECT).contains(&aspect) {
                return Err(ProtocolError::InvalidInput(format!(
                    "Clock aspect ratio {aspect:.2} out of supported range ({STAGE_CLOCK_MIN_ASPECT}..={STAGE_CLOCK_MAX_ASPECT})"
                )));
            }
        } else if self.clock.is_some() {
            return Err(ProtocolError::InvalidInput(format!(
                "`clock` setup block is only valid when scenario is \"clock\", not {:?}",
                self.scenario
            )));
        }

        if !self.max_duration_seconds.is_finite()
            || !(STAGE_MIN_DURATION_SECONDS..=STAGE_MAX_DURATION_SECONDS)
                .contains(&self.max_duration_seconds)
        {
            return Err(ProtocolError::InvalidInput(format!(
                "max_duration_seconds {} out of range ({STAGE_MIN_DURATION_SECONDS}..={STAGE_MAX_DURATION_SECONDS})",
                self.max_duration_seconds
            )));
        }

        if !self.title_card_seconds.is_finite()
            || !(0.0..=STAGE_MAX_TITLE_CARD_SECONDS).contains(&self.title_card_seconds)
        {
            return Err(ProtocolError::InvalidInput(format!(
                "title_card_seconds {} out of range (0.0..={STAGE_MAX_TITLE_CARD_SECONDS})",
                self.title_card_seconds
            )));
        }
        if self.title_card_seconds >= self.max_duration_seconds {
            return Err(ProtocolError::InvalidInput(format!(
                "title_card_seconds ({}) must be strictly less than max_duration_seconds ({})",
                self.title_card_seconds, self.max_duration_seconds
            )));
        }

        if !self.initial_brains.is_empty() && !capabilities.brain_swap {
            return Err(ProtocolError::InvalidInput(format!(
                "scenario {:?} does not support `initial_brains`",
                self.scenario
            )));
        }
        let mut seen_initial_actors: Vec<&str> = Vec::new();
        for binding in &self.initial_brains {
            binding.validate()?;
            if seen_initial_actors
                .iter()
                .any(|existing| actors_overlap(existing, &binding.actor))
            {
                return Err(ProtocolError::InvalidInput(format!(
                    "duplicate or overlapping actor {:?} in initial_brains",
                    binding.actor
                )));
            }
            seen_initial_actors.push(&binding.actor);
        }

        self.narration.validate()?;

        if self.beats.is_empty() {
            return Err(ProtocolError::InvalidInput(
                "script must contain at least one beat".into(),
            ));
        }

        let mut total_beats = 0usize;
        let mut declared_leases = BTreeSet::new();
        for (index, beat) in self.beats.iter().enumerate() {
            self.validate_beat(
                beat,
                index,
                capabilities,
                false,
                &mut total_beats,
                &mut declared_leases,
            )?;
        }

        Ok(())
    }

    /// Validates a single beat for an interactive stage session against the
    /// scenario's capabilities and currently known lease aliases, updating
    /// `declared_leases` with any newly saved aliases.
    pub fn validate_interactive_beat(
        &self,
        beat: &StageBeat,
        capabilities: StageScenarioCapabilities,
        declared_leases: &mut BTreeSet<String>,
    ) -> Result<(), ProtocolError> {
        let mut total_beats = 0usize;
        self.validate_beat(
            beat,
            0,
            capabilities,
            false,
            &mut total_beats,
            declared_leases,
        )
    }

    /// Validates a standalone wait condition for an interactive `step(until=...)`
    /// call against the scenario's capabilities and currently known lease aliases.
    pub fn validate_interactive_wait(
        &self,
        condition: &StageWaitCondition,
        capabilities: StageScenarioCapabilities,
        declared_leases: &BTreeSet<String>,
    ) -> Result<(), ProtocolError> {
        condition.validate(capabilities, &self.scenario, declared_leases, 0)
    }

    fn validate_beat(
        &self,
        beat: &StageBeat,
        index: usize,
        capabilities: StageScenarioCapabilities,
        in_parallel: bool,
        total_beats: &mut usize,
        declared_leases: &mut BTreeSet<String>,
    ) -> Result<(), ProtocolError> {
        *total_beats += 1;
        if *total_beats > STAGE_MAX_BEATS {
            return Err(ProtocolError::InvalidInput(format!(
                "script exceeds maximum beat count ({STAGE_MAX_BEATS})"
            )));
        }

        match beat {
            StageBeat::Caption {
                text,
                voice,
                rate_wpm,
                wait: _,
                hold_seconds,
            } => {
                if in_parallel {
                    return Err(ProtocolError::InvalidInput(format!(
                        "beat {index}: caption beat is not allowed inside parallel"
                    )));
                }
                validate_display_text(text, "caption.text", STAGE_MAX_CAPTION_CHARS, false)?;
                if let Some(voice) = voice {
                    validate_voice_name(voice, "caption.voice")?;
                }
                if let Some(rate) = rate_wpm
                    && !(STAGE_NARRATION_MIN_WPM..=STAGE_NARRATION_MAX_WPM).contains(rate)
                {
                    return Err(ProtocolError::InvalidInput(format!(
                        "beat {index}: caption.rate_wpm {rate} out of range ({STAGE_NARRATION_MIN_WPM}..={STAGE_NARRATION_MAX_WPM})"
                    )));
                }
                if let Some(hold) = hold_seconds
                    && (!hold.is_finite()
                        || !(STAGE_MIN_CAPTION_HOLD_SECONDS..=STAGE_MAX_CAPTION_HOLD_SECONDS)
                            .contains(hold))
                {
                    return Err(ProtocolError::InvalidInput(format!(
                        "beat {index}: caption.hold_seconds {hold} out of range ({STAGE_MIN_CAPTION_HOLD_SECONDS}..={STAGE_MAX_CAPTION_HOLD_SECONDS})"
                    )));
                }
            }
            StageBeat::Trigger {
                event,
                crow_count,
                flat_stage,
                entry_side,
            } => {
                if !capabilities.clock_triggers {
                    return Err(ProtocolError::InvalidInput(format!(
                        "beat {index}: trigger beat is only valid for scenario \"clock\", not {:?}",
                        self.scenario
                    )));
                }
                if let Some(count) = crow_count {
                    if *event != ClockEventKind::Crow {
                        return Err(ProtocolError::InvalidInput(format!(
                            "beat {index}: crow_count is only valid for crow triggers, not {}",
                            event.as_str()
                        )));
                    }
                    if !(1..=4).contains(count) {
                        return Err(ProtocolError::InvalidInput(format!(
                            "beat {index}: crow_count {count} out of range (expected 1..=4)"
                        )));
                    }
                }
                if (flat_stage.is_some() || entry_side.is_some()) && *event != ClockEventKind::Duck
                {
                    return Err(ProtocolError::InvalidInput(format!(
                        "beat {index}: flat_stage and entry_side are only valid for duck triggers, not {}",
                        event.as_str()
                    )));
                }
                if matches!(entry_side, Some(DirectorExitSide::Auto)) {
                    return Err(ProtocolError::InvalidInput(format!(
                        "beat {index}: trigger entry_side must be left or right"
                    )));
                }
                if *event == ClockEventKind::Calendar
                    && (self.width < STAGE_CALENDAR_MIN_WIDTH
                        || self.height < STAGE_CALENDAR_MIN_HEIGHT)
                {
                    return Err(ProtocolError::InvalidInput(format!(
                        "beat {index}: Calendar trigger requires viewport at least {STAGE_CALENDAR_MIN_WIDTH}x{STAGE_CALENDAR_MIN_HEIGHT}, got {}x{}",
                        self.width, self.height
                    )));
                }
            }
            StageBeat::Direct {
                actor,
                goal,
                save_lease_as,
            } => {
                if !capabilities.direct_and_clear {
                    return Err(ProtocolError::InvalidInput(format!(
                        "beat {index}: direct beat is not supported by scenario {:?}",
                        self.scenario
                    )));
                }
                if actor.trim().is_empty() {
                    return Err(ProtocolError::InvalidInput(format!(
                        "beat {index}: direct actor must not be empty"
                    )));
                }
                goal.validate()?;
                validate_target_capabilities(
                    &goal.target,
                    "goal.target",
                    capabilities,
                    &self.scenario,
                    index,
                )?;
                if let Some(face) = &goal.face {
                    validate_target_capabilities(
                        face,
                        "goal.face",
                        capabilities,
                        &self.scenario,
                        index,
                    )?;
                }
                if let Some(alias) = save_lease_as {
                    validate_alias(alias, index)?;
                    if !declared_leases.insert(alias.clone()) {
                        return Err(ProtocolError::InvalidInput(format!(
                            "beat {index}: duplicate save_lease_as alias {alias:?}"
                        )));
                    }
                }
            }
            StageBeat::Say {
                actor,
                text,
                ttl_ms,
                style: _,
                voice,
                rate_wpm,
                wait,
                hold_seconds,
            } => {
                if !capabilities.say {
                    return Err(ProtocolError::InvalidInput(format!(
                        "beat {index}: say beat is not supported by scenario {:?}",
                        self.scenario
                    )));
                }
                if actor.trim().is_empty() {
                    return Err(ProtocolError::InvalidInput(format!(
                        "beat {index}: say actor must not be empty"
                    )));
                }
                if in_parallel && (*wait || hold_seconds.is_some()) {
                    return Err(ProtocolError::InvalidInput(format!(
                        "beat {index}: say beat inside parallel cannot set wait or hold_seconds; place a hold beat after parallel instead"
                    )));
                }
                let trimmed = text.trim();
                if text.contains('\0') {
                    return Err(ProtocolError::InvalidInput(format!(
                        "beat {index}: say text must not contain NUL characters"
                    )));
                }
                if trimmed.chars().count() > SPEECH_MAX_CHARS {
                    return Err(ProtocolError::InvalidInput(format!(
                        "beat {index}: say text exceeds {SPEECH_MAX_CHARS} characters"
                    )));
                }
                if trimmed.is_empty() {
                    if voice.is_some() || rate_wpm.is_some() || *wait || hold_seconds.is_some() {
                        return Err(ProtocolError::InvalidInput(format!(
                            "beat {index}: empty say beat (bubble clear) cannot set voice, rate_wpm, wait, or hold_seconds"
                        )));
                    }
                } else if !(SPEECH_MIN_TTL_MS..=SPEECH_MAX_TTL_MS).contains(ttl_ms) {
                    return Err(ProtocolError::InvalidInput(format!(
                        "beat {index}: say ttl_ms {ttl_ms} out of range ({SPEECH_MIN_TTL_MS}..={SPEECH_MAX_TTL_MS})"
                    )));
                }
                if let Some(voice_name) = voice {
                    validate_voice_name(voice_name, &format!("beat {index}: say voice"))?;
                }
                if let Some(rate) = rate_wpm {
                    if voice.is_none() {
                        return Err(ProtocolError::InvalidInput(format!(
                            "beat {index}: say rate_wpm requires say voice"
                        )));
                    }
                    if !(STAGE_NARRATION_MIN_WPM..=STAGE_NARRATION_MAX_WPM).contains(rate) {
                        return Err(ProtocolError::InvalidInput(format!(
                            "beat {index}: say rate_wpm {rate} out of range ({STAGE_NARRATION_MIN_WPM}..={STAGE_NARRATION_MAX_WPM})"
                        )));
                    }
                }
                if let Some(hold) = hold_seconds {
                    if !*wait {
                        return Err(ProtocolError::InvalidInput(format!(
                            "beat {index}: say hold_seconds requires wait=true"
                        )));
                    }
                    if !hold.is_finite()
                        || !(STAGE_MIN_CAPTION_HOLD_SECONDS..=STAGE_MAX_CAPTION_HOLD_SECONDS)
                            .contains(hold)
                    {
                        return Err(ProtocolError::InvalidInput(format!(
                            "beat {index}: say hold_seconds {hold} out of range ({STAGE_MIN_CAPTION_HOLD_SECONDS}..={STAGE_MAX_CAPTION_HOLD_SECONDS})"
                        )));
                    }
                }
            }
            StageBeat::Clear { actor } => {
                if !capabilities.direct_and_clear {
                    return Err(ProtocolError::InvalidInput(format!(
                        "beat {index}: clear beat is not supported by scenario {:?}",
                        self.scenario
                    )));
                }
                if let Some(actor) = actor
                    && actor.trim().is_empty()
                {
                    return Err(ProtocolError::InvalidInput(format!(
                        "beat {index}: clear actor must not be empty when supplied"
                    )));
                }
            }
            StageBeat::Brain { actor, brain } => {
                if !capabilities.brain_swap {
                    return Err(ProtocolError::InvalidInput(format!(
                        "beat {index}: brain beat is not supported by scenario {:?}",
                        self.scenario
                    )));
                }
                if actor.trim().is_empty() {
                    return Err(ProtocolError::InvalidInput(format!(
                        "beat {index}: brain actor must not be empty"
                    )));
                }
                if brain.trim().is_empty() {
                    return Err(ProtocolError::InvalidInput(format!(
                        "beat {index}: brain specifier must not be empty"
                    )));
                }
            }
            StageBeat::Camera {
                mode,
                target,
                targets,
                zoom,
                padding,
                offset,
                ease_seconds,
            } => {
                let prefix = format!("beat {index}: ");
                validate_camera_params(
                    *mode,
                    target.as_ref(),
                    targets,
                    *zoom,
                    *padding,
                    *offset,
                    *ease_seconds,
                    &prefix,
                )?;
                if let Some(t) = target {
                    validate_target_capabilities(
                        t,
                        "camera.target",
                        capabilities,
                        &self.scenario,
                        index,
                    )?;
                }
                for t in targets {
                    validate_target_capabilities(
                        t,
                        "camera.targets",
                        capabilities,
                        &self.scenario,
                        index,
                    )?;
                }
            }
            StageBeat::Sfx {
                sound: _,
                volume,
                pitch,
                wait,
            } => {
                if in_parallel && *wait {
                    return Err(ProtocolError::InvalidInput(format!(
                        "beat {index}: sfx beat inside parallel cannot set wait=true; place a hold beat after parallel instead"
                    )));
                }
                if !volume.is_finite()
                    || !(STAGE_SFX_MIN_VOLUME..=STAGE_SFX_MAX_VOLUME).contains(volume)
                {
                    return Err(ProtocolError::InvalidInput(format!(
                        "beat {index}: sfx volume {volume} out of range ({STAGE_SFX_MIN_VOLUME}..={STAGE_SFX_MAX_VOLUME})"
                    )));
                }
                if !pitch.is_finite()
                    || !(STAGE_SFX_MIN_PITCH..=STAGE_SFX_MAX_PITCH).contains(pitch)
                {
                    return Err(ProtocolError::InvalidInput(format!(
                        "beat {index}: sfx pitch {pitch} out of range ({STAGE_SFX_MIN_PITCH}..={STAGE_SFX_MAX_PITCH})"
                    )));
                }
            }
            StageBeat::Wait {
                condition,
                timeout_seconds,
                label: _,
            } => {
                if in_parallel {
                    return Err(ProtocolError::InvalidInput(format!(
                        "beat {index}: wait beat is not allowed inside parallel"
                    )));
                }
                if !timeout_seconds.is_finite()
                    || !(STAGE_MIN_WAIT_TIMEOUT_SECONDS..=STAGE_MAX_WAIT_TIMEOUT_SECONDS)
                        .contains(timeout_seconds)
                {
                    return Err(ProtocolError::InvalidInput(format!(
                        "beat {index}: wait timeout_seconds {timeout_seconds} out of range ({STAGE_MIN_WAIT_TIMEOUT_SECONDS}..={STAGE_MAX_WAIT_TIMEOUT_SECONDS})"
                    )));
                }
                condition.validate(capabilities, &self.scenario, declared_leases, 0)?;
            }
            StageBeat::Hold { seconds } => {
                if in_parallel {
                    return Err(ProtocolError::InvalidInput(format!(
                        "beat {index}: hold beat is not allowed inside parallel"
                    )));
                }
                if !seconds.is_finite()
                    || !(STAGE_MIN_HOLD_SECONDS..=STAGE_MAX_HOLD_SECONDS).contains(seconds)
                {
                    return Err(ProtocolError::InvalidInput(format!(
                        "beat {index}: hold seconds {seconds} out of range ({STAGE_MIN_HOLD_SECONDS}..={STAGE_MAX_HOLD_SECONDS})"
                    )));
                }
            }
            StageBeat::Parallel { beats } => {
                if in_parallel {
                    return Err(ProtocolError::InvalidInput(format!(
                        "beat {index}: nested parallel beats are not allowed"
                    )));
                }
                if beats.is_empty() {
                    return Err(ProtocolError::InvalidInput(format!(
                        "beat {index}: parallel beat must contain at least one sub-beat"
                    )));
                }
                let mut lease_actors: Vec<Option<&str>> = Vec::new();
                let mut clear_actors: Vec<Option<&str>> = Vec::new();
                let mut say_actors: Vec<&str> = Vec::new();
                let mut voiced_say_count = 0usize;
                let mut brain_actors: Vec<&str> = Vec::new();
                let mut trigger_events: BTreeSet<&'static str> = BTreeSet::new();
                let mut camera_count = 0usize;
                let mut sfx_sounds: BTreeSet<StageSfxKind> = BTreeSet::new();

                for sub in beats {
                    self.validate_beat(
                        sub,
                        index,
                        capabilities,
                        true,
                        total_beats,
                        declared_leases,
                    )?;
                    match sub {
                        StageBeat::Direct { actor, .. } => {
                            if lease_actors.iter().any(|existing| match existing {
                                None => true,
                                Some(other) => actors_overlap(other, actor),
                            }) {
                                return Err(ProtocolError::InvalidInput(format!(
                                    "beat {index}: conflicting lease mutations for actor {actor:?} inside parallel"
                                )));
                            }
                            lease_actors.push(Some(actor));
                        }
                        StageBeat::Clear { actor } => {
                            let lease_conflict = match actor.as_deref() {
                                None => !lease_actors.is_empty(),
                                Some(target) => {
                                    lease_actors.iter().any(|existing| match existing {
                                        None => true,
                                        Some(other) => actors_overlap(other, target),
                                    })
                                }
                            };
                            let say_conflict = match actor.as_deref() {
                                None => !say_actors.is_empty(),
                                Some(target) => {
                                    say_actors.iter().any(|other| actors_overlap(other, target))
                                }
                            };
                            if lease_conflict || say_conflict {
                                return Err(ProtocolError::InvalidInput(format!(
                                    "beat {index}: conflicting clear/direct/say mutation inside parallel"
                                )));
                            }
                            lease_actors.push(actor.as_deref());
                            clear_actors.push(actor.as_deref());
                        }
                        StageBeat::Say { actor, voice, .. } => {
                            let clear_conflict =
                                clear_actors.iter().any(|existing| match existing {
                                    None => true,
                                    Some(other) => actors_overlap(other, actor),
                                });
                            if clear_conflict
                                || say_actors.iter().any(|other| actors_overlap(other, actor))
                            {
                                return Err(ProtocolError::InvalidInput(format!(
                                    "beat {index}: conflicting say/clear beat for actor {actor:?} inside parallel"
                                )));
                            }
                            if voice.is_some() {
                                voiced_say_count += 1;
                                if voiced_say_count > 1 {
                                    return Err(ProtocolError::InvalidInput(format!(
                                        "beat {index}: at most one voiced say beat is allowed inside parallel; serialize turns with say.wait=true or hold beats"
                                    )));
                                }
                            }
                            say_actors.push(actor);
                        }
                        StageBeat::Brain { actor, .. } => {
                            if brain_actors
                                .iter()
                                .any(|other| actors_overlap(other, actor))
                            {
                                return Err(ProtocolError::InvalidInput(format!(
                                    "beat {index}: duplicate brain swap for actor {actor:?} inside parallel"
                                )));
                            }
                            brain_actors.push(actor);
                        }
                        StageBeat::Trigger { event, .. } => {
                            if !trigger_events.insert(event.as_str()) {
                                return Err(ProtocolError::InvalidInput(format!(
                                    "beat {index}: duplicate trigger for {} inside parallel",
                                    event.as_str()
                                )));
                            }
                        }
                        StageBeat::Camera { .. } => {
                            camera_count += 1;
                            if camera_count > 1 {
                                return Err(ProtocolError::InvalidInput(format!(
                                    "beat {index}: at most one camera beat is allowed inside parallel"
                                )));
                            }
                        }
                        StageBeat::Sfx { sound, .. } => {
                            if !sfx_sounds.insert(*sound) {
                                return Err(ProtocolError::InvalidInput(format!(
                                    "beat {index}: duplicate sfx sound {:?} inside parallel",
                                    sound.as_str()
                                )));
                            }
                            if sfx_sounds.len() > STAGE_SFX_MAX_IN_PARALLEL {
                                return Err(ProtocolError::InvalidInput(format!(
                                    "beat {index}: at most {STAGE_SFX_MAX_IN_PARALLEL} sfx beats are allowed inside parallel"
                                )));
                            }
                        }
                        StageBeat::Caption { .. }
                        | StageBeat::Wait { .. }
                        | StageBeat::Hold { .. }
                        | StageBeat::Parallel { .. } => {}
                    }
                }
            }
        }
        Ok(())
    }

    /// Reference narrated Clock stage play demonstrating aspect-independent
    /// `floor(x)` targeting, co-staged Duck + Crow + Spotlights, speech bubbles,
    /// emotes, and terminal `exit` lease completion.
    pub fn example_clock_play() -> Self {
        let mut duck_center = DirectorGoal::new(
            DirectorDirective::GoTo,
            DirectorTarget::Floor { x: -12.0 },
            14_000,
        );
        duck_center.arrival_radius = Some(2.5);

        let mut crow_perch = DirectorGoal::new(
            DirectorDirective::Perch,
            DirectorTarget::Digit { slot: 2 },
            12_000,
        );
        crow_perch.face = Some(DirectorTarget::Actor {
            id: "clock.duck".into(),
        });

        let mut lamp_duck = DirectorGoal::new(
            DirectorDirective::Follow,
            DirectorTarget::Actor {
                id: "clock.duck".into(),
            },
            14_000,
        );
        lamp_duck.narrow = Some(0.65);
        lamp_duck.brightness = Some(1.1);

        let mut lamp_crow = DirectorGoal::new(
            DirectorDirective::Follow,
            DirectorTarget::Actor {
                id: "clock.crow:0".into(),
            },
            14_000,
        );
        lamp_crow.narrow = Some(0.6);
        lamp_crow.brightness = Some(1.0);

        let mut duck_hop =
            DirectorGoal::new(DirectorDirective::Emote, DirectorTarget::SelfPos, 2_500);
        duck_hop.emote = Some(DirectorEmote::Hop);
        duck_hop.face = Some(DirectorTarget::Actor {
            id: "clock.crow:0".into(),
        });

        let mut crow_flap =
            DirectorGoal::new(DirectorDirective::Emote, DirectorTarget::SelfPos, 2_500);
        crow_flap.emote = Some(DirectorEmote::Flap);
        crow_flap.face = Some(DirectorTarget::Actor {
            id: "clock.duck".into(),
        });

        let duck_exit = DirectorGoal::new(
            DirectorDirective::Exit,
            DirectorTarget::Exit {
                side: DirectorExitSide::Right,
            },
            15_000,
        );
        let crow_exit = DirectorGoal::new(
            DirectorDirective::Exit,
            DirectorTarget::Exit {
                side: DirectorExitSide::Left,
            },
            15_000,
        );

        Self {
            schema_version: STAGE_PLAY_SCHEMA_VERSION,
            title: "Midnight on the Clock".into(),
            subtitle: Some("A Short Stage Play for Duck and Crow".into()),
            scenario: "clock".into(),
            seed: 42,
            width: STAGE_DEFAULT_WIDTH,
            height: STAGE_DEFAULT_HEIGHT,
            fps: STAGE_DEFAULT_FPS,
            max_duration_seconds: 90.0,
            title_card_seconds: STAGE_DEFAULT_TITLE_CARD_SECONDS,
            clock: Some(StageClockConfig {
                time: Some(StageClockTime {
                    hour: 20,
                    minute: 15,
                    second: 0,
                }),
                date: Some(StageClockDate {
                    year: 2026,
                    month: 12,
                    day: 28,
                }),
                time_format: Some(ClockTimeFormat::TwentyFourHour),
                show_date: Some(true),
                event_profile: ClockEventProfile::Off,
                lamps: ClockLampMode::Lively,
                theme: Some(ClockThemeChoice::Normal),
                duck_brains: ClockDuckBrainMode::Scripted,
                crow_brains: ClockCrowBrainMode::Scripted,
                tank_brains: ClockTankBrainMode::Scripted,
            }),
            initial_brains: Vec::new(),
            narration: StageNarrationConfig::default(),
            beats: vec![
                StageBeat::Caption {
                    text: "Evening settles over the clock face. A flat stage awaits our players."
                        .into(),
                    voice: None,
                    rate_wpm: None,
                    wait: true,
                    hold_seconds: None,
                },
                StageBeat::Parallel {
                    beats: vec![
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
                    ],
                },
                StageBeat::Wait {
                    condition: Box::new(StageWaitCondition {
                        all: Some(vec![
                            StageWaitCondition {
                                actor_present: Some("clock.duck".into()),
                                ..Default::default()
                            },
                            StageWaitCondition {
                                actor_present: Some("clock.crow:0".into()),
                                ..Default::default()
                            },
                        ]),
                        ..Default::default()
                    }),
                    timeout_seconds: 12.0,
                    label: Some("both visitors enter".into()),
                },
                StageBeat::Parallel {
                    beats: vec![
                        StageBeat::Direct {
                            actor: "clock.duck".into(),
                            goal: duck_center,
                            save_lease_as: Some("duck_mark".into()),
                        },
                        StageBeat::Direct {
                            actor: "clock.crow:0".into(),
                            goal: crow_perch,
                            save_lease_as: Some("crow_perch".into()),
                        },
                        StageBeat::Direct {
                            actor: "clock.lamp:left".into(),
                            goal: lamp_duck,
                            save_lease_as: None,
                        },
                        StageBeat::Direct {
                            actor: "clock.lamp:right".into(),
                            goal: lamp_crow,
                            save_lease_as: None,
                        },
                    ],
                },
                StageBeat::Wait {
                    condition: Box::new(StageWaitCondition {
                        lease_ref: Some("duck_mark".into()),
                        lease_status: Some("arrived".into()),
                        ..Default::default()
                    }),
                    timeout_seconds: 12.0,
                    label: Some("duck reaches stage mark".into()),
                },
                StageBeat::Parallel {
                    beats: vec![
                        StageBeat::Direct {
                            actor: "clock.duck".into(),
                            goal: duck_hop,
                            save_lease_as: None,
                        },
                        StageBeat::Say {
                            actor: "clock.duck".into(),
                            text: "Good evening, Crow! Ready for the show?".into(),
                            ttl_ms: 3_500,
                            style: SpeechBubbleStyle::Speech,
                            voice: None,
                            rate_wpm: None,
                            wait: false,
                            hold_seconds: None,
                        },
                    ],
                },
                StageBeat::Caption {
                    text: "Under twin spotlights, the duck greets the crow perched high on the digits."
                        .into(),
                    voice: None,
                    rate_wpm: None,
                    wait: true,
                    hold_seconds: None,
                },
                StageBeat::Parallel {
                    beats: vec![
                        StageBeat::Direct {
                            actor: "clock.crow:0".into(),
                            goal: crow_flap,
                            save_lease_as: None,
                        },
                        StageBeat::Say {
                            actor: "clock.crow:0".into(),
                            text: "Always! Best seat in the house!".into(),
                            ttl_ms: 3_200,
                            style: SpeechBubbleStyle::Shout,
                            voice: None,
                            rate_wpm: None,
                            wait: false,
                            hold_seconds: None,
                        },
                    ],
                },
                StageBeat::Hold { seconds: 2.2 },
                StageBeat::Caption {
                    text: "With a final bow, both players take their leave.".into(),
                    voice: None,
                    rate_wpm: None,
                    wait: false,
                    hold_seconds: None,
                },
                StageBeat::Parallel {
                    beats: vec![
                        StageBeat::Direct {
                            actor: "clock.duck".into(),
                            goal: duck_exit,
                            save_lease_as: Some("duck_exit".into()),
                        },
                        StageBeat::Direct {
                            actor: "clock.crow:0".into(),
                            goal: crow_exit,
                            save_lease_as: Some("crow_exit".into()),
                        },
                    ],
                },
                StageBeat::Wait {
                    condition: Box::new(StageWaitCondition {
                        all: Some(vec![
                            StageWaitCondition {
                                lease_ref: Some("duck_exit".into()),
                                lease_status: Some("arrived".into()),
                                ..Default::default()
                            },
                            StageWaitCondition {
                                lease_ref: Some("crow_exit".into()),
                                lease_status: Some("arrived".into()),
                                ..Default::default()
                            },
                        ]),
                        ..Default::default()
                    }),
                    timeout_seconds: 15.0,
                    label: Some("both visitors exit".into()),
                },
                StageBeat::Hold { seconds: 1.0 },
            ],
        }
    }

    /// Compact machine- and human-readable JSON schema guide printed by
    /// `engine-client --film-schema`.
    pub fn schema_guide() -> serde_json::Value {
        serde_json::json!({
            "schema_version": STAGE_PLAY_SCHEMA_VERSION,
            "supported_scenarios": StageScenarioCapabilities::supported_scenarios(),
            "defaults": {
                "scenario": "clock",
                "width": STAGE_DEFAULT_WIDTH,
                "height": STAGE_DEFAULT_HEIGHT,
                "fps": STAGE_DEFAULT_FPS,
                "supported_fps": STAGE_SUPPORTED_FPS,
                "max_duration_seconds": STAGE_DEFAULT_MAX_DURATION_SECONDS,
                "title_card_seconds": STAGE_DEFAULT_TITLE_CARD_SECONDS,
                "narration": StageNarrationConfig::default(),
                "clock": StageClockConfig::default(),
            },
            "beats": [
                "caption: { type, text, voice?, rate_wpm?, wait?=true, hold_seconds? }",
                "trigger: { type, event, crow_count?(1..=4), flat_stage?(duck), entry_side?(left|right, duck) }",
                "direct: { type, actor, goal: { directive, target?, ttl_ms?(100..=300000), weapons_free?, arrival_radius?, stand_off?, face?, emote?, narrow?, brightness? }, save_lease_as? }",
                "say: { type, actor, text, ttl_ms?=4000, style?=\"speech\"|\"thought\"|\"shout\", voice?, rate_wpm?, wait?=false, hold_seconds? }",
                "clear: { type, actor? }",
                "brain: { type, actor, brain }",
                "camera: { type, mode?:'wide'|'focus'|'follow'|'fit', target?, targets?:[...](fit), zoom?(1..=4,cap on fit), padding?(0..=60,fit), offset?:[dx,dy], ease_seconds?(0..=10) }",
                "sfx: { type, sound:'rimshot'|'sad_trombone'|'boing'|'thunder'|'chime'|'fanfare'|'dramatic_sting'|'whoosh'|'spotlight'|'quack'|'caw'|'applause', volume?(0.05..=1.5), pitch?(0.5..=2), wait?=false }",
                "wait: { type, condition: { all?, any?, actor?, actor_present?:'<id>', actor_absent?:'<id>', lease_ref?, lease_status?, posture?, controller?, brain?, event_kind?, event_idle?:bool, clock_lifecycle?, clock_phase?, planet_id?, planet_owner?, match_over?:bool }, timeout_seconds?=20.0, label? }",
                "hold: { type, seconds }",
                "parallel: { type, beats: [trigger|direct|say|clear|brain|camera|sfx] }"
            ],
            "pacing_rules": [
                "Pace dialogue: wait=true on standalone say (holds & clears bubble), or hold(2-3.5s) after parallel {direct+say}.",
                "Use parallel silent say beats only for crosstalk.",
                "Keep leases alive across dialogue (ttl_ms 90000-180000 or renew) so autonomy does not drift actors.",
                "say.voice: omit for silent bubble; Piper name or 'espeak:<voice>' (e.g. 'espeak:en-us+f3') for voiced synced bubble."
            ],
            "directives": DirectorDirective::ALL.iter().map(|d| d.as_str()).collect::<Vec<_>>(),
            "emotes": DirectorEmote::ALL.iter().map(|e| e.as_str()).collect::<Vec<_>>(),
            "director_targets": [
                "Shorthand strings: \"point(x,y)\", \"floor(x)\", \"actor(id)\", \"planet(id)\", \"nearest_unowned_planet\", \"digit(0..3)\", \"exit(left|right|auto)\", \"self\".",
                "Object forms ({kind,...}) also accepted; target optional on hold/emote/exit/land_on/board_ship/exit_ship."
            ],
            "clock_time_formats": ["12-hour", "24-hour"],
            "valid_lease_statuses": VALID_LEASE_STATUSES,
            "scenario_guides": {
                "clock": {
                    "actors": ["clock.duck", "clock.crow:0..3", "clock.spider", "clock.tank:0..1", "clock.lamp:left", "clock.lamp:right"],
                    "scale": "x~-68..68m (16:9), floor_y~-32.2m, digit perches y~17.6m (slots 0..3); see state.scene.",
                    "tips": [
                        "Co-stage duck+crow+spider+tanks (tanks first + wait clock_phase='fighting' for hills; duck flat_stage:true first for flat floor; crow_count:1..4). direct nests goal:{...}.",
                        "Targets: floor(x), digit(0..3), actor(id) follow/peck/face/engage, exit(left|right|auto), hold. actor.detail shows silk/pecks/tank aim.",
                        "Tanks: direct hold w/ weapons_free:false & ttl_ms:60000 right after trigger tanks to prevent opening fire; engage aims+fires (weapons_free:false aims only); go_to drives (face aims; +weapons_free:true fires).",
                        "Spider: hold pauses; go_to/perch digit(0..3)|floor(x); follow actor(id) hovers on silk; emote dive|hop; clear lets Crows startle & Spider evade; ttl_ms>=15000; exit climbs hatch.",
                        "Lamps (clock.lamp:left|right): follow actor(id)|floor(x)|digit(slot); narrow=0..1, brightness=0..1.2."
                    ]
                },
                "spacewars": {
                    "actors": ["spacewars.ship:0", "spacewars.ship:1", "spacewars.pilot:0", "spacewars.pilot:1"],
                    "scale": "Centered at (universe_radius, universe_radius); ships settle to posture='landed' in ~20 ticks.",
                    "tips": [
                        "Use semantic targets: actor(spacewars.ship:1) follow/escort (+stand_off), planet(id), or nearest_unowned_planet (target another ship/planet to launch).",
                        "Directives: land_on, follow, escort, engage, hold, exit_ship, board_ship, go_to; ttl_ms 15000..30000, arrival_radius 15..40m."
                    ]
                },
                "spaceling-lab": {
                    "actors": ["spaceling_lab.spaceling"],
                    "scale": "Single-actor canonical-meter lab.",
                    "tips": ["Supports go_to, follow, hold, say, and brain swaps."]
                }
            },
            "example": Self::example_clock_play(),
        })
    }
}

/// Resolved brain assignment recorded in [`FilmResult`] for reproducibility.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilmResolvedBrain {
    pub actor: String,
    pub controller: SceneActorController,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brain: Option<String>,
}

/// Structured beat-level failure recorded in [`FilmResult`] when filming aborts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilmBeatFailure {
    pub beat_index: usize,
    pub beat_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub message: String,
    pub tick: u64,
    pub elapsed_ms: u64,
}

/// Structured machine-readable summary printed by `engine-client --film --film-json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FilmResult {
    pub schema_version: u32,
    pub ok: bool,
    pub title: String,
    pub scenario: String,
    pub seed: u64,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub narrated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub narration_backend: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub narration_voice: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial_clock_time: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial_clock_date: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub resolved_brains: Vec<FilmResolvedBrain>,
    pub title_card_frames: u64,
    pub sim_ticks: u64,
    pub total_frames: u64,
    pub duration_seconds: f64,
    pub beats_completed: usize,
    pub total_beats: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub partial_output_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<FilmBeatFailure>,
}

impl FilmResult {
    pub fn to_json(&self) -> Result<String, ProtocolError> {
        Ok(serde_json::to_string(self)?)
    }

    pub fn to_pretty_json(&self) -> Result<String, ProtocolError> {
        Ok(serde_json::to_string_pretty(self)?)
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn validate_camera_params(
    mode: Option<StageCameraMode>,
    target: Option<&DirectorTarget>,
    targets: &[DirectorTarget],
    zoom: Option<f32>,
    padding: Option<f32>,
    offset: Option<[f32; 2]>,
    ease_seconds: f32,
    prefix: &str,
) -> Result<StageCameraMode, ProtocolError> {
    let resolved_mode = StageCameraMode::resolve(
        mode,
        target.is_some(),
        !targets.is_empty(),
        zoom.is_some(),
        offset.is_some(),
    );
    if !ease_seconds.is_finite() || !(0.0..=STAGE_CAMERA_MAX_EASE_SECONDS).contains(&ease_seconds) {
        return Err(ProtocolError::InvalidInput(format!(
            "{prefix}camera ease_seconds {ease_seconds} out of range (0.0..={STAGE_CAMERA_MAX_EASE_SECONDS})"
        )));
    }
    if let Some(z) = zoom
        && (!z.is_finite() || !(STAGE_CAMERA_MIN_ZOOM..=STAGE_CAMERA_MAX_ZOOM).contains(&z))
    {
        return Err(ProtocolError::InvalidInput(format!(
            "{prefix}camera zoom {z} out of range ({STAGE_CAMERA_MIN_ZOOM}..={STAGE_CAMERA_MAX_ZOOM})"
        )));
    }
    if let Some(p) = padding
        && (!p.is_finite() || !(0.0..=STAGE_CAMERA_MAX_FIT_PADDING).contains(&p))
    {
        return Err(ProtocolError::InvalidInput(format!(
            "{prefix}camera padding {p} out of range (0.0..={STAGE_CAMERA_MAX_FIT_PADDING})"
        )));
    }
    if let Some([dx, dy]) = offset
        && (!dx.is_finite()
            || !dy.is_finite()
            || dx.abs() > STAGE_CAMERA_MAX_OFFSET
            || dy.abs() > STAGE_CAMERA_MAX_OFFSET)
    {
        return Err(ProtocolError::InvalidInput(format!(
            "{prefix}camera offset [{dx}, {dy}] must be finite within -{STAGE_CAMERA_MAX_OFFSET}..={STAGE_CAMERA_MAX_OFFSET}"
        )));
    }
    if targets.len() > STAGE_CAMERA_MAX_FIT_TARGETS {
        return Err(ProtocolError::InvalidInput(format!(
            "{prefix}camera targets count {} exceeds maximum {STAGE_CAMERA_MAX_FIT_TARGETS}",
            targets.len()
        )));
    }
    if let Some(t) = target {
        t.validate()?;
        if matches!(t, DirectorTarget::SelfPos | DirectorTarget::Exit { .. }) {
            return Err(ProtocolError::InvalidInput(format!(
                "{prefix}camera target {} is not a valid framing target (use actor, floor, digit, point, or planet)",
                t.format_compact()
            )));
        }
    }
    for (t_idx, t) in targets.iter().enumerate() {
        t.validate()?;
        if matches!(t, DirectorTarget::SelfPos | DirectorTarget::Exit { .. }) {
            return Err(ProtocolError::InvalidInput(format!(
                "{prefix}camera targets[{t_idx}] {} is not a valid framing target (use actor, floor, digit, point, or planet)",
                t.format_compact()
            )));
        }
    }
    match resolved_mode {
        StageCameraMode::Wide => {
            if target.is_some() || !targets.is_empty() {
                return Err(ProtocolError::InvalidInput(format!(
                    "{prefix}camera mode \"wide\" does not accept `target` or `targets`"
                )));
            }
            if padding.is_some() {
                return Err(ProtocolError::InvalidInput(format!(
                    "{prefix}camera mode \"wide\" does not accept `padding`"
                )));
            }
            if offset.is_some() {
                return Err(ProtocolError::InvalidInput(format!(
                    "{prefix}camera mode \"wide\" does not accept `offset`"
                )));
            }
            if let Some(z) = zoom
                && (z - STAGE_CAMERA_MIN_ZOOM).abs() > 1e-4
            {
                return Err(ProtocolError::InvalidInput(format!(
                    "{prefix}camera mode \"wide\" requires zoom=1.0 or omitted (got {z})"
                )));
            }
        }
        StageCameraMode::Follow => {
            if !targets.is_empty() {
                return Err(ProtocolError::InvalidInput(format!(
                    "{prefix}camera mode \"follow\" does not accept `targets` (use mode \"fit\")"
                )));
            }
            if padding.is_some() {
                return Err(ProtocolError::InvalidInput(format!(
                    "{prefix}camera mode \"follow\" does not accept `padding` (use mode \"fit\")"
                )));
            }
            if target.is_none() {
                return Err(ProtocolError::InvalidInput(format!(
                    "{prefix}camera mode \"follow\" requires `target`"
                )));
            }
        }
        StageCameraMode::Focus => {
            if !targets.is_empty() {
                return Err(ProtocolError::InvalidInput(format!(
                    "{prefix}camera mode \"focus\" does not accept `targets` (use mode \"fit\")"
                )));
            }
            if padding.is_some() {
                return Err(ProtocolError::InvalidInput(format!(
                    "{prefix}camera mode \"focus\" does not accept `padding` (use mode \"fit\")"
                )));
            }
        }
        StageCameraMode::Fit => {
            if target.is_some() {
                return Err(ProtocolError::InvalidInput(format!(
                    "{prefix}camera mode \"fit\" accepts `targets` array, not singular `target`"
                )));
            }
            if targets.is_empty() {
                return Err(ProtocolError::InvalidInput(format!(
                    "{prefix}camera mode \"fit\" requires non-empty `targets`"
                )));
            }
        }
    }
    Ok(resolved_mode)
}

pub(crate) fn actors_overlap(a: &str, b: &str) -> bool {
    let a = a.trim();
    let b = b.trim();
    if a.is_empty() || b.is_empty() {
        return false;
    }
    actor_id_matches(a, b) || actor_id_matches(b, a)
}

pub fn validate_target_capabilities(
    target: &DirectorTarget,
    field: &str,
    capabilities: StageScenarioCapabilities,
    scenario: &str,
    beat_index: usize,
) -> Result<(), ProtocolError> {
    match target {
        DirectorTarget::Floor { .. } if !capabilities.floor_target => {
            Err(ProtocolError::InvalidInput(format!(
                "beat {beat_index}: {field} floor target is not supported by scenario {scenario:?}"
            )))
        }
        DirectorTarget::Digit { .. } | DirectorTarget::Exit { .. }
            if !capabilities.clock_targets =>
        {
            Err(ProtocolError::InvalidInput(format!(
                "beat {beat_index}: {field} Clock target ({}) is not supported by scenario {scenario:?}",
                target.format_compact()
            )))
        }
        DirectorTarget::Planet { .. } | DirectorTarget::NearestUnownedPlanet
            if !capabilities.planet_targets =>
        {
            Err(ProtocolError::InvalidInput(format!(
                "beat {beat_index}: {field} planet target ({}) is not supported by scenario {scenario:?}",
                target.format_compact()
            )))
        }
        _ => Ok(()),
    }
}

pub(crate) fn validate_alias(alias: &str, beat_index: usize) -> Result<(), ProtocolError> {
    if alias.is_empty()
        || alias.len() > STAGE_MAX_ALIAS_CHARS
        || !alias
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return Err(ProtocolError::InvalidInput(format!(
            "beat {beat_index}: invalid save_lease_as alias {alias:?} (expected 1..={STAGE_MAX_ALIAS_CHARS} ASCII letters, digits, '_' or '-')"
        )));
    }
    Ok(())
}

fn beat_has_character_voice(beat: &StageBeat) -> bool {
    match beat {
        StageBeat::Say { voice, .. } => voice.is_some(),
        StageBeat::Parallel { beats } => beats.iter().any(beat_has_character_voice),
        _ => false,
    }
}

fn beat_has_sfx(beat: &StageBeat) -> bool {
    match beat {
        StageBeat::Sfx { .. } => true,
        StageBeat::Parallel { beats } => beats.iter().any(beat_has_sfx),
        _ => false,
    }
}

fn validate_display_text(
    raw: &str,
    field: &str,
    max_chars: usize,
    allow_empty: bool,
) -> Result<(), ProtocolError> {
    let trimmed = raw.trim();
    if !allow_empty && trimmed.is_empty() {
        return Err(ProtocolError::InvalidInput(format!(
            "{field} must not be empty"
        )));
    }
    if trimmed.chars().count() > max_chars {
        return Err(ProtocolError::InvalidInput(format!(
            "{field} exceeds {max_chars} characters"
        )));
    }
    if raw
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
    {
        return Err(ProtocolError::InvalidInput(format!(
            "{field} contains unsupported control characters"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        SCENE_STATE_SCHEMA_VERSION, SceneActor, SceneActorKind, SceneClockBrainConfig,
        SceneClockSummary, SceneCompletedLease, SceneLeaseStatus, ScenePlanetSummary,
        SceneSpacewarsSummary,
    };

    #[test]
    fn example_clock_play_validates_and_round_trips() {
        let play = StagePlayScript::example_clock_play();
        play.validate().expect("example clock play must validate");
        let json = play.to_pretty_json().expect("serialize example play");
        let parsed = StagePlayScript::from_json(&json).expect("deserialize example play");
        assert_eq!(parsed, play);
        assert!(json.contains("\"24-hour\""));
        assert!(json.contains("\"kind\": \"floor\""));
    }

    #[test]
    fn schema_guide_serializes_with_example() {
        let guide = StagePlayScript::schema_guide();
        assert_eq!(guide["schema_version"], STAGE_PLAY_SCHEMA_VERSION);
        assert!(guide["example"]["beats"].as_array().unwrap().len() >= 5);
        assert!(guide["scenario_guides"]["clock"]["actors"].is_array());
        assert!(guide["scenario_guides"]["spacewars"]["tips"].is_array());
        assert!(guide["scenario_guides"]["spaceling-lab"]["actors"].is_array());
        assert!(
            guide["pacing_rules"]
                .as_array()
                .is_some_and(|rules| rules.len() >= 3)
        );
        let example_json = serde_json::to_string(&guide["example"]).unwrap();
        assert!(
            !example_json.contains("\"event_idle\":false"),
            "default false event_idle should not clutter schema example: {example_json}"
        );
    }

    #[test]
    fn wait_timeout_diagnostics_reports_positions_and_lease_states() {
        let state = SceneState {
            schema_version: SCENE_STATE_SCHEMA_VERSION,
            scenario: "spacewars".into(),
            scenario_revision: 1,
            tick: 600,
            paused: false,
            game_over: false,
            camera: None,
            clock: None,
            spacewars: None,
            actors: vec![
                SceneActor {
                    id: "spacewars.ship:0".into(),
                    kind: SceneActorKind::Ship,
                    seat: Some(0),
                    pos: [620.4, 409.6],
                    vel: [0.0, 0.0],
                    posture: "flying".into(),
                    health: Some(1.0),
                    energy: Some(1.0),
                    controller: SceneActorController::Human,
                    brain: None,
                    facing: None,
                    saying: None,
                    detail: None,
                    current_goal: None,
                    lease: None,
                },
                SceneActor {
                    id: "spacewars.ship:1".into(),
                    kind: SceneActorKind::Ship,
                    seat: Some(1),
                    pos: [1240.0, 810.0],
                    vel: [0.0, 0.0],
                    posture: "flying".into(),
                    health: Some(1.0),
                    energy: Some(1.0),
                    controller: SceneActorController::Human,
                    brain: None,
                    facing: None,
                    saying: None,
                    detail: None,
                    current_goal: None,
                    lease: Some(SceneLeaseStatus {
                        lease_id: 2,
                        directive: "follow".into(),
                        target: "actor(spacewars.ship:0)".into(),
                        status: "active".into(),
                        remaining_ms: 4000,
                    }),
                },
                SceneActor {
                    id: "clock.crow:0".into(),
                    kind: SceneActorKind::Crow,
                    seat: None,
                    pos: [-10.0, 14.0],
                    vel: [0.0, 0.0],
                    posture: "perched".into(),
                    health: None,
                    energy: None,
                    controller: SceneActorController::Scripted,
                    brain: Some("scripted".into()),
                    facing: Some("right".into()),
                    saying: None,
                    detail: None,
                    current_goal: None,
                    lease: Some(SceneLeaseStatus {
                        lease_id: 9,
                        directive: "hold".into(),
                        target: "self".into(),
                        status: "arrived".into(),
                        remaining_ms: 3000,
                    }),
                },
                SceneActor {
                    id: "clock.crow:1".into(),
                    kind: SceneActorKind::Crow,
                    seat: None,
                    pos: [18.0, 16.0],
                    vel: [0.0, 0.0],
                    posture: "flying".into(),
                    health: None,
                    energy: None,
                    controller: SceneActorController::Scripted,
                    brain: Some("scripted".into()),
                    facing: Some("left".into()),
                    saying: None,
                    detail: None,
                    current_goal: None,
                    lease: Some(SceneLeaseStatus {
                        lease_id: 4,
                        directive: "perch".into(),
                        target: "digit(2)".into(),
                        status: "active".into(),
                        remaining_ms: 5000,
                    }),
                },
            ],
            completed_leases: vec![
                SceneCompletedLease {
                    lease_id: 3,
                    actor: "clock.duck".into(),
                    directive: "exit".into(),
                    target: "exit(right)".into(),
                    status: "arrived".into(),
                    completed_tick: 500,
                },
                SceneCompletedLease {
                    lease_id: 5,
                    actor: "clock.crow:1".into(),
                    directive: "exit".into(),
                    target: "exit(left)".into(),
                    status: "arrived".into(),
                    completed_tick: 520,
                },
            ],
        };
        let mut leases = BTreeMap::new();
        leases.insert(
            "ship0_move".into(),
            StageLeaseBinding {
                actor: "spacewars.ship:0".into(),
                lease_id: 1,
            },
        );
        leases.insert(
            "ship1_follow".into(),
            StageLeaseBinding {
                actor: "spacewars.ship:1".into(),
                lease_id: 2,
            },
        );
        leases.insert(
            "duck_exit".into(),
            StageLeaseBinding {
                actor: "clock.duck".into(),
                lease_id: 3,
            },
        );
        leases.insert(
            "flock_perch".into(),
            StageLeaseBinding {
                actor: "clock.crow".into(),
                lease_id: 4,
            },
        );
        leases.insert(
            "flock_exit".into(),
            StageLeaseBinding {
                actor: "clock.crow".into(),
                lease_id: 5,
            },
        );

        let condition = StageWaitCondition {
            all: Some(vec![
                StageWaitCondition {
                    lease_ref: Some("ship0_move".into()),
                    lease_status: Some("arrived".into()),
                    ..Default::default()
                },
                StageWaitCondition {
                    lease_ref: Some("ship1_follow".into()),
                    lease_status: Some("arrived".into()),
                    ..Default::default()
                },
                StageWaitCondition {
                    lease_ref: Some("duck_exit".into()),
                    lease_status: Some("arrived".into()),
                    ..Default::default()
                },
                StageWaitCondition {
                    lease_ref: Some("flock_perch".into()),
                    lease_status: Some("arrived".into()),
                    ..Default::default()
                },
                StageWaitCondition {
                    lease_ref: Some("flock_exit".into()),
                    lease_status: Some("arrived".into()),
                    ..Default::default()
                },
            ]),
            ..Default::default()
        };
        let diag = condition.timeout_diagnostics(&state, &leases);
        assert!(
            diag.contains("ship0_move(spacewars.ship:0#1:not_in_snapshot)"),
            "{diag}"
        );
        assert!(
            diag.contains("ship1_follow(spacewars.ship:1#2:active)"),
            "{diag}"
        );
        assert!(
            diag.contains("duck_exit(clock.duck#3:completed:arrived)"),
            "{diag}"
        );
        assert!(diag.contains("flock_perch(clock.crow#4:active)"), "{diag}");
        assert!(
            diag.contains("flock_exit(clock.crow#5:completed:arrived)"),
            "{diag}"
        );
        assert!(diag.contains("spacewars.ship:0(flying@620,410)"), "{diag}");
        assert!(
            diag.contains("spacewars.ship:1(flying@1240,810;active#2)"),
            "{diag}"
        );
    }

    #[test]
    fn clock_time_and_date_validation_and_advancement() {
        let t = StageClockTime::parse("23:59:58").unwrap();
        let (next, days) = t.advance_seconds(5);
        assert_eq!(next.to_string(), "00:00:03");
        assert_eq!(days, 1);

        let short = StageClockTime::parse("09:30").unwrap();
        assert_eq!(short.to_string(), "09:30:00");
        assert!(StageClockTime::parse("24:00").is_err());
        assert!(StageClockTime::parse("9:30").is_err());

        let leap = StageClockDate::parse("2024-02-29").unwrap();
        assert_eq!(leap.advance_days(1).to_string(), "2024-03-01");
        assert!(StageClockDate::parse("2026-02-29").is_err());
        assert!(StageClockDate::parse("2026-04-31").is_err());
        assert_eq!(
            StageClockDate::parse("2026-12-28")
                .unwrap()
                .weekday_monday_zero(),
            0
        ); // 2026-12-28 is a Monday.
    }

    #[test]
    fn rejects_invalid_dimensions_fps_and_aspect_ratio() {
        let mut play = StagePlayScript::example_clock_play();
        play.width = 1281;
        assert!(play.validate().is_err());

        play.width = 1280;
        play.fps = 24;
        assert!(play.validate().is_err());

        play.fps = 30;
        play.width = 1600;
        play.height = 300; // aspect 5.33 > 4.0
        assert!(play.validate().is_err());
    }

    #[test]
    fn calendar_trigger_requires_minimum_viewport() {
        let mut play = StagePlayScript::example_clock_play();
        play.width = 320;
        play.height = 240;
        play.beats = vec![StageBeat::Trigger {
            event: ClockEventKind::Calendar,
            crow_count: None,
            flat_stage: None,
            entry_side: None,
        }];
        let err = play.validate().unwrap_err().to_string();
        assert!(err.contains("Calendar"), "unexpected error: {err}");
    }

    #[test]
    fn scenario_capability_checks_reject_mismatched_beats_and_waits() {
        // Passive scenario allows Caption + Hold, rejects Direct/Say/Trigger/Clock config.
        let mut pizza = StagePlayScript {
            schema_version: STAGE_PLAY_SCHEMA_VERSION,
            title: "Pizza Show".into(),
            subtitle: None,
            scenario: "pizza".into(),
            seed: 1,
            width: 640,
            height: 360,
            fps: 30,
            max_duration_seconds: 30.0,
            title_card_seconds: 1.0,
            clock: None,
            initial_brains: Vec::new(),
            narration: StageNarrationConfig::default(),
            beats: vec![StageBeat::Hold { seconds: 2.0 }],
        };
        pizza.validate().expect("passive Hold should validate");

        pizza.beats.push(StageBeat::Say {
            actor: "pizza.slice".into(),
            text: "Hi".into(),
            ttl_ms: 1000,
            style: SpeechBubbleStyle::Speech,
            voice: None,
            rate_wpm: None,
            wait: false,
            hold_seconds: None,
        });
        assert!(pizza.validate().is_err());

        // spacewars-classic allows Say + spacewars waits, rejects Direct.
        let mut classic = StagePlayScript {
            schema_version: STAGE_PLAY_SCHEMA_VERSION,
            title: "Classic".into(),
            subtitle: None,
            scenario: "spacewars-classic".into(),
            seed: 2,
            width: 640,
            height: 360,
            fps: 30,
            max_duration_seconds: 30.0,
            title_card_seconds: 1.0,
            clock: None,
            initial_brains: Vec::new(),
            narration: StageNarrationConfig::default(),
            beats: vec![
                StageBeat::Say {
                    actor: "spacewars.ship:0".into(),
                    text: "Engaging!".into(),
                    ttl_ms: 2000,
                    style: SpeechBubbleStyle::Shout,
                    voice: None,
                    rate_wpm: None,
                    wait: false,
                    hold_seconds: None,
                },
                StageBeat::Wait {
                    condition: Box::new(StageWaitCondition {
                        planet_id: Some(0),
                        planet_owner: Some(StagePlanetOwnerFilter::Unowned),
                        ..Default::default()
                    }),
                    timeout_seconds: 5.0,
                    label: None,
                },
            ],
        };
        classic.validate().expect("classic Say + planet wait valid");

        classic.beats.push(StageBeat::Direct {
            actor: "spacewars.ship:0".into(),
            goal: DirectorGoal::new(DirectorDirective::Hold, DirectorTarget::SelfPos, 1000),
            save_lease_as: None,
        });
        assert!(classic.validate().is_err());
    }

    #[test]
    fn parallel_validation_allows_direct_plus_say_and_rejects_conflicts() {
        let mut play = StagePlayScript::example_clock_play();
        // Direct + Say on same actor is allowed (already in example_clock_play).
        assert!(play.validate().is_ok());

        // Two Direct beats on overlapping crow actors in Parallel must fail.
        play.beats = vec![StageBeat::Parallel {
            beats: vec![
                StageBeat::Direct {
                    actor: "clock.crow".into(),
                    goal: DirectorGoal::new(
                        DirectorDirective::Perch,
                        DirectorTarget::Digit { slot: 0 },
                        5000,
                    ),
                    save_lease_as: None,
                },
                StageBeat::Direct {
                    actor: "clock.crow:0".into(),
                    goal: DirectorGoal::new(
                        DirectorDirective::Perch,
                        DirectorTarget::Digit { slot: 1 },
                        5000,
                    ),
                    save_lease_as: None,
                },
            ],
        }];
        assert!(play.validate().is_err());

        // Nested Parallel must fail.
        play.beats = vec![StageBeat::Parallel {
            beats: vec![StageBeat::Parallel {
                beats: vec![StageBeat::Clear { actor: None }],
            }],
        }];
        assert!(play.validate().is_err());
    }

    #[test]
    fn rejects_undefined_and_duplicate_lease_aliases() {
        let mut play = StagePlayScript::example_clock_play();
        play.beats = vec![StageBeat::Wait {
            condition: Box::new(StageWaitCondition {
                lease_ref: Some("never_declared".into()),
                lease_status: Some("arrived".into()),
                ..Default::default()
            }),
            timeout_seconds: 5.0,
            label: None,
        }];
        assert!(play.validate().is_err());

        play.beats = vec![
            StageBeat::Direct {
                actor: "clock.duck".into(),
                goal: DirectorGoal::new(DirectorDirective::Hold, DirectorTarget::SelfPos, 2000),
                save_lease_as: Some("dup".into()),
            },
            StageBeat::Direct {
                actor: "clock.duck".into(),
                goal: DirectorGoal::new(DirectorDirective::Hold, DirectorTarget::SelfPos, 2000),
                save_lease_as: Some("dup".into()),
            },
        ];
        assert!(play.validate().is_err());
    }

    #[test]
    fn wait_condition_matches_live_actors_completed_leases_and_planets() {
        let clock_state = SceneState {
            schema_version: SCENE_STATE_SCHEMA_VERSION,
            scenario: "clock".into(),
            scenario_revision: 1,
            tick: 240,
            paused: false,
            game_over: false,
            camera: None,
            clock: Some(SceneClockSummary {
                time_label: Some("20:15:04".into()),
                theme: "normal".into(),
                lifecycle: "idle".into(),
                event_kind: None,
                phase: None,
                arena_bounds: [-60.0, -32.2, 60.0, 32.2],
                floor_y: Some(-32.2),
                duck_exit_side: None,
                digit_perches: None,
                digits: Vec::new(),
                active_visitors: vec!["crow".into()],
                configured_brains: SceneClockBrainConfig {
                    duck: "scripted".into(),
                    crow: "scripted".into(),
                    tank: "scripted".into(),
                },
            }),
            spacewars: None,
            actors: vec![SceneActor {
                id: "clock.crow:0".into(),
                kind: SceneActorKind::Crow,
                seat: None,
                pos: [10.0, 12.0],
                vel: [0.0, 0.0],
                posture: "perched".into(),
                health: None,
                energy: None,
                controller: SceneActorController::Scripted,
                brain: Some("scripted".into()),
                facing: Some("left".into()),
                saying: None,
                detail: None,
                current_goal: None,
                lease: Some(SceneLeaseStatus {
                    lease_id: 2,
                    directive: "perch".into(),
                    target: "digit(2)".into(),
                    status: "arrived".into(),
                    remaining_ms: 4000,
                }),
            }],
            completed_leases: vec![SceneCompletedLease {
                lease_id: 5,
                actor: "clock.duck".into(),
                directive: "exit".into(),
                target: "exit(right)".into(),
                status: "arrived".into(),
                completed_tick: 238,
            }],
        };

        let mut bindings = BTreeMap::new();
        bindings.insert(
            "duck_exit".into(),
            StageLeaseBinding {
                actor: "clock.duck".into(),
                lease_id: 5,
            },
        );
        bindings.insert(
            "crow_perch".into(),
            StageLeaseBinding {
                actor: "clock.crow:0".into(),
                lease_id: 2,
            },
        );

        let cond = StageWaitCondition {
            all: Some(vec![
                StageWaitCondition {
                    actor_absent: Some("clock.duck".into()),
                    ..Default::default()
                },
                StageWaitCondition {
                    lease_ref: Some("duck_exit".into()),
                    lease_status: Some("arrived".into()),
                    ..Default::default()
                },
                StageWaitCondition {
                    lease_ref: Some("crow_perch".into()),
                    lease_status: Some("arrived".into()),
                    posture: Some("perched".into()),
                    ..Default::default()
                },
            ]),
            ..Default::default()
        };
        assert!(cond.matches(&clock_state, &bindings));

        // Spacewars planet unowned vs seat filter.
        let sw_state = SceneState {
            schema_version: SCENE_STATE_SCHEMA_VERSION,
            scenario: "spacewars".into(),
            scenario_revision: 1,
            tick: 100,
            paused: false,
            game_over: false,
            camera: None,
            clock: None,
            spacewars: Some(SceneSpacewarsSummary {
                planets: vec![
                    ScenePlanetSummary {
                        id: 0,
                        pos: [0.0, 0.0],
                        vel: [0.0, 0.0],
                        radius: 60.0,
                        owner: None,
                        flag_pos: None,
                    },
                    ScenePlanetSummary {
                        id: 1,
                        pos: [200.0, 0.0],
                        vel: [0.0, 0.0],
                        radius: 60.0,
                        owner: Some(1),
                        flag_pos: None,
                    },
                ],
                scores: Vec::new(),
                match_over: false,
                winner: None,
            }),
            actors: Vec::new(),
            completed_leases: Vec::new(),
        };
        assert!(
            StageWaitCondition {
                planet_id: Some(0),
                planet_owner: Some(StagePlanetOwnerFilter::Unowned),
                ..Default::default()
            }
            .matches(&sw_state, &bindings)
        );
        assert!(
            !StageWaitCondition {
                planet_id: Some(1),
                planet_owner: Some(StagePlanetOwnerFilter::Unowned),
                ..Default::default()
            }
            .matches(&sw_state, &bindings)
        );
        assert!(
            StageWaitCondition {
                planet_id: Some(1),
                planet_owner: Some(StagePlanetOwnerFilter::Seat { seat: 1 }),
                ..Default::default()
            }
            .matches(&sw_state, &bindings)
        );
    }

    #[test]
    fn narration_voice_rejects_flag_injection() {
        let mut cfg = StageNarrationConfig {
            voice: "-w".into(),
            ..Default::default()
        };
        assert!(cfg.validate().is_err());
        cfg.voice = "en-gb+f3".into();
        assert!(cfg.validate().is_ok());
    }

    #[test]
    fn rejects_scenario_incompatible_targets_and_parallel_clear_say_conflicts() {
        // N5: Spacewars rejects Floor/Digit/Exit targets (including in goal.face).
        let mut sw = StagePlayScript {
            schema_version: STAGE_PLAY_SCHEMA_VERSION,
            title: "SW".into(),
            subtitle: None,
            scenario: "spacewars".into(),
            seed: 1,
            width: 640,
            height: 360,
            fps: 30,
            max_duration_seconds: 20.0,
            title_card_seconds: 0.0,
            clock: None,
            initial_brains: Vec::new(),
            narration: StageNarrationConfig::default(),
            beats: vec![StageBeat::Direct {
                actor: "spacewars.ship:0".into(),
                goal: DirectorGoal::new(
                    DirectorDirective::GoTo,
                    DirectorTarget::Floor { x: 2.0 },
                    3000,
                ),
                save_lease_as: None,
            }],
        };
        assert!(sw.validate().is_err());

        // Goal target OK, but goal.face uses Floor -> rejected.
        let mut bad_face =
            DirectorGoal::new(DirectorDirective::Hold, DirectorTarget::SelfPos, 3000);
        bad_face.face = Some(DirectorTarget::Floor { x: 0.0 });
        sw.beats = vec![StageBeat::Direct {
            actor: "spacewars.ship:0".into(),
            goal: bad_face,
            save_lease_as: None,
        }];
        assert!(sw.validate().is_err());

        // Clock rejects Planet targets.
        let mut clock = StagePlayScript::example_clock_play();
        clock.beats = vec![StageBeat::Direct {
            actor: "clock.duck".into(),
            goal: DirectorGoal::new(
                DirectorDirective::GoTo,
                DirectorTarget::NearestUnownedPlanet,
                3000,
            ),
            save_lease_as: None,
        }];
        assert!(clock.validate().is_err());

        // N6: Parallel Say + global Clear or overlapping Clear fails in either ordering.
        clock.beats = vec![StageBeat::Parallel {
            beats: vec![
                StageBeat::Say {
                    actor: "clock.lamp:left".into(),
                    text: "Hello!".into(),
                    ttl_ms: 2000,
                    style: SpeechBubbleStyle::Speech,
                    voice: None,
                    rate_wpm: None,
                    wait: false,
                    hold_seconds: None,
                },
                StageBeat::Clear { actor: None },
            ],
        }];
        assert!(clock.validate().is_err());

        clock.beats = vec![StageBeat::Parallel {
            beats: vec![
                StageBeat::Clear {
                    actor: Some("clock.crow".into()),
                },
                StageBeat::Say {
                    actor: "clock.crow:0".into(),
                    text: "Caw!".into(),
                    ttl_ms: 2000,
                    style: SpeechBubbleStyle::Shout,
                    voice: None,
                    rate_wpm: None,
                    wait: false,
                    hold_seconds: None,
                },
            ],
        }];
        assert!(clock.validate().is_err());
    }

    #[test]
    fn status_only_wait_never_matches_historical_completed_leases() {
        let mut bindings = BTreeMap::new();
        bindings.insert(
            "old_exit".into(),
            StageLeaseBinding {
                actor: "clock.duck".into(),
                lease_id: 7,
            },
        );
        let state = SceneState {
            schema_version: SCENE_STATE_SCHEMA_VERSION,
            scenario: "clock".into(),
            scenario_revision: 1,
            tick: 400,
            paused: false,
            game_over: false,
            camera: None,
            clock: None,
            spacewars: None,
            actors: vec![SceneActor {
                id: "clock.duck".into(),
                kind: SceneActorKind::Duck,
                seat: None,
                pos: [0.0, -32.0],
                vel: [0.0, 0.0],
                posture: "grounded".into(),
                health: None,
                energy: None,
                controller: SceneActorController::Scripted,
                brain: Some("scripted".into()),
                facing: Some("right".into()),
                saying: None,
                detail: None,
                current_goal: None,
                lease: Some(SceneLeaseStatus {
                    lease_id: 8,
                    directive: "go_to".into(),
                    target: "floor(10.0)".into(),
                    status: "active".into(),
                    remaining_ms: 4000,
                }),
            }],
            completed_leases: vec![SceneCompletedLease {
                lease_id: 7,
                actor: "clock.duck".into(),
                directive: "exit".into(),
                target: "exit(right)".into(),
                status: "arrived".into(),
                completed_tick: 300,
            }],
        };

        // Status-only wait without lease_ref must NOT match historical #7 while #8 is active.
        assert!(
            !StageWaitCondition {
                actor: Some("clock.duck".into()),
                lease_status: Some("arrived".into()),
                ..Default::default()
            }
            .matches(&state, &bindings)
        );
        // Explicit lease_ref for #7 still matches historical #7.
        assert!(
            StageWaitCondition {
                lease_ref: Some("old_exit".into()),
                lease_status: Some("arrived".into()),
                ..Default::default()
            }
            .matches(&state, &bindings)
        );
    }

    #[test]
    fn say_voice_wait_and_prefix_validation_rules() {
        let mut play = StagePlayScript::example_clock_play();
        play.beats = vec![
            StageBeat::Say {
                actor: "clock.duck".into(),
                text: "Quack!".into(),
                ttl_ms: 2500,
                style: SpeechBubbleStyle::Speech,
                voice: Some("espeak:en-us+f3".into()),
                rate_wpm: Some(150),
                wait: true,
                hold_seconds: Some(2.0),
            },
            StageBeat::Say {
                actor: "clock.crow:0".into(),
                text: "Caw!".into(),
                ttl_ms: 2500,
                style: SpeechBubbleStyle::Shout,
                voice: Some("piper:en_GB-northern_english_male-medium".into()),
                rate_wpm: None,
                wait: true,
                hold_seconds: None,
            },
        ];
        play.validate().expect("valid voiced blocking say turns");

        // Invalid voice prefix and path traversal rejected.
        for bad_voice in ["unknown:en-us", "piper:", "piper:-w", "en_US..evil", "-x"] {
            let mut bad = play.clone();
            bad.beats = vec![StageBeat::Say {
                actor: "clock.duck".into(),
                text: "Hi".into(),
                ttl_ms: 2000,
                style: SpeechBubbleStyle::Speech,
                voice: Some(bad_voice.into()),
                rate_wpm: None,
                wait: false,
                hold_seconds: None,
            }];
            assert!(bad.validate().is_err(), "should reject voice {bad_voice:?}");
        }

        // wait=true inside Parallel rejected.
        let mut par_wait = play.clone();
        par_wait.beats = vec![StageBeat::Parallel {
            beats: vec![StageBeat::Say {
                actor: "clock.duck".into(),
                text: "Hi".into(),
                ttl_ms: 2000,
                style: SpeechBubbleStyle::Speech,
                voice: None,
                rate_wpm: None,
                wait: true,
                hold_seconds: None,
            }],
        }];
        assert!(par_wait.validate().is_err());

        // Two voiced say beats inside one Parallel rejected.
        let mut par_two_voiced = play.clone();
        par_two_voiced.beats = vec![StageBeat::Parallel {
            beats: vec![
                StageBeat::Say {
                    actor: "clock.duck".into(),
                    text: "One".into(),
                    ttl_ms: 2000,
                    style: SpeechBubbleStyle::Speech,
                    voice: Some("espeak:en-us".into()),
                    rate_wpm: None,
                    wait: false,
                    hold_seconds: None,
                },
                StageBeat::Say {
                    actor: "clock.crow:0".into(),
                    text: "Two".into(),
                    ttl_ms: 2000,
                    style: SpeechBubbleStyle::Speech,
                    voice: Some("espeak:en-gb".into()),
                    rate_wpm: None,
                    wait: false,
                    hold_seconds: None,
                },
            ],
        }];
        assert!(par_two_voiced.validate().is_err());

        // rate_wpm without voice, hold_seconds without wait, or wait on bubble-clear rejected.
        for invalid_say in [
            StageBeat::Say {
                actor: "clock.duck".into(),
                text: "Hi".into(),
                ttl_ms: 2000,
                style: SpeechBubbleStyle::Speech,
                voice: None,
                rate_wpm: Some(150),
                wait: false,
                hold_seconds: None,
            },
            StageBeat::Say {
                actor: "clock.duck".into(),
                text: "Hi".into(),
                ttl_ms: 2000,
                style: SpeechBubbleStyle::Speech,
                voice: None,
                rate_wpm: None,
                wait: false,
                hold_seconds: Some(1.5),
            },
            StageBeat::Say {
                actor: "clock.duck".into(),
                text: "bad\0text".into(),
                ttl_ms: 2000,
                style: SpeechBubbleStyle::Speech,
                voice: Some("espeak:en-us".into()),
                rate_wpm: None,
                wait: false,
                hold_seconds: None,
            },
            StageBeat::Say {
                actor: "clock.duck".into(),
                text: String::new(),
                ttl_ms: 2000,
                style: SpeechBubbleStyle::Speech,
                voice: None,
                rate_wpm: None,
                wait: true,
                hold_seconds: None,
            },
        ] {
            let mut bad = play.clone();
            bad.beats = vec![invalid_say];
            assert!(bad.validate().is_err());
        }
    }

    #[test]
    fn camera_beat_validation_covers_modes_targets_bounds_and_parallel_conflicts() {
        let mut play = StagePlayScript::example_clock_play();

        play.beats = vec![
            StageBeat::Camera {
                mode: Some(StageCameraMode::Wide),
                target: None,
                targets: Vec::new(),
                zoom: None,
                padding: None,
                offset: None,
                ease_seconds: 0.0,
            },
            StageBeat::Camera {
                mode: Some(StageCameraMode::Focus),
                target: Some(DirectorTarget::Floor { x: -10.0 }),
                targets: Vec::new(),
                zoom: Some(2.0),
                padding: None,
                offset: Some([0.0, 2.0]),
                ease_seconds: 0.8,
            },
            StageBeat::Camera {
                mode: Some(StageCameraMode::Fit),
                target: None,
                targets: vec![
                    DirectorTarget::Actor {
                        id: "clock.duck".into(),
                    },
                    DirectorTarget::Actor {
                        id: "clock.crow:0".into(),
                    },
                ],
                zoom: Some(2.2),
                padding: Some(10.0),
                offset: None,
                ease_seconds: 0.6,
            },
            StageBeat::Parallel {
                beats: vec![
                    StageBeat::Direct {
                        actor: "clock.duck".into(),
                        goal: DirectorGoal::new(
                            DirectorDirective::Emote,
                            DirectorTarget::SelfPos,
                            3000,
                        ),
                        save_lease_as: None,
                    },
                    StageBeat::Camera {
                        mode: Some(StageCameraMode::Follow),
                        target: Some(DirectorTarget::Actor {
                            id: "clock.duck".into(),
                        }),
                        targets: Vec::new(),
                        zoom: Some(2.2),
                        padding: None,
                        offset: None,
                        ease_seconds: 0.5,
                    },
                ],
            },
        ];
        play.validate().unwrap();

        let parsed: StageBeat = serde_json::from_str(
            r#"{"type":"camera","mode":"follow","target":"actor(clock.duck)","zoom":2.4,"ease_seconds":0.75}"#,
        )
        .unwrap();
        assert_eq!(parsed.kind_name(), "camera");

        let parsed_fit: StageBeat = serde_json::from_str(
            r#"{"type":"camera","targets":["actor(clock.duck)","actor(clock.spider)"],"padding":12.0}"#,
        )
        .unwrap();
        let mut fit_play = play.clone();
        fit_play.beats = vec![parsed_fit];
        fit_play.validate().unwrap();

        for bad_beat in [
            StageBeat::Camera {
                mode: Some(StageCameraMode::Wide),
                target: Some(DirectorTarget::Floor { x: 0.0 }),
                targets: Vec::new(),
                zoom: None,
                padding: None,
                offset: None,
                ease_seconds: 0.5,
            },
            StageBeat::Camera {
                mode: Some(StageCameraMode::Wide),
                target: None,
                targets: Vec::new(),
                zoom: Some(1.5),
                padding: None,
                offset: None,
                ease_seconds: 0.5,
            },
            StageBeat::Camera {
                mode: Some(StageCameraMode::Wide),
                target: None,
                targets: Vec::new(),
                zoom: None,
                padding: None,
                offset: Some([1.0, 0.0]),
                ease_seconds: 0.5,
            },
            StageBeat::Camera {
                mode: Some(StageCameraMode::Follow),
                target: None,
                targets: Vec::new(),
                zoom: Some(2.0),
                padding: None,
                offset: None,
                ease_seconds: 0.5,
            },
            StageBeat::Camera {
                mode: Some(StageCameraMode::Focus),
                target: None,
                targets: Vec::new(),
                zoom: Some(5.0),
                padding: None,
                offset: None,
                ease_seconds: 0.5,
            },
            StageBeat::Camera {
                mode: Some(StageCameraMode::Focus),
                target: None,
                targets: Vec::new(),
                zoom: Some(1.5),
                padding: None,
                offset: None,
                ease_seconds: -0.1,
            },
            StageBeat::Camera {
                mode: Some(StageCameraMode::Focus),
                target: Some(DirectorTarget::SelfPos),
                targets: Vec::new(),
                zoom: Some(1.5),
                padding: None,
                offset: None,
                ease_seconds: 0.5,
            },
            StageBeat::Camera {
                mode: Some(StageCameraMode::Focus),
                target: Some(DirectorTarget::Exit {
                    side: DirectorExitSide::Left,
                }),
                targets: Vec::new(),
                zoom: Some(1.5),
                padding: None,
                offset: None,
                ease_seconds: 0.5,
            },
            StageBeat::Camera {
                mode: Some(StageCameraMode::Focus),
                target: Some(DirectorTarget::Planet { id: 0 }),
                targets: Vec::new(),
                zoom: Some(1.5),
                padding: None,
                offset: None,
                ease_seconds: 0.5,
            },
            StageBeat::Camera {
                mode: Some(StageCameraMode::Fit),
                target: None,
                targets: Vec::new(),
                zoom: None,
                padding: None,
                offset: None,
                ease_seconds: 0.5,
            },
            StageBeat::Camera {
                mode: Some(StageCameraMode::Fit),
                target: Some(DirectorTarget::Floor { x: 0.0 }),
                targets: vec![DirectorTarget::Actor {
                    id: "clock.duck".into(),
                }],
                zoom: None,
                padding: None,
                offset: None,
                ease_seconds: 0.5,
            },
            StageBeat::Camera {
                mode: Some(StageCameraMode::Fit),
                target: None,
                targets: vec![DirectorTarget::Actor {
                    id: "clock.duck".into(),
                }],
                zoom: None,
                padding: Some(-1.0),
                offset: None,
                ease_seconds: 0.5,
            },
            StageBeat::Camera {
                mode: Some(StageCameraMode::Focus),
                target: Some(DirectorTarget::Floor { x: 0.0 }),
                targets: Vec::new(),
                zoom: Some(1.5),
                padding: Some(8.0),
                offset: None,
                ease_seconds: 0.5,
            },
            StageBeat::Parallel {
                beats: vec![
                    StageBeat::Camera {
                        mode: Some(StageCameraMode::Wide),
                        target: None,
                        targets: Vec::new(),
                        zoom: None,
                        padding: None,
                        offset: None,
                        ease_seconds: 0.5,
                    },
                    StageBeat::Camera {
                        mode: Some(StageCameraMode::Focus),
                        target: Some(DirectorTarget::Floor { x: 0.0 }),
                        targets: Vec::new(),
                        zoom: Some(2.0),
                        padding: None,
                        offset: None,
                        ease_seconds: 0.5,
                    },
                ],
            },
        ] {
            let mut bad = play.clone();
            bad.beats = vec![bad_beat];
            assert!(bad.validate().is_err());
        }
    }

    #[test]
    fn sfx_beat_validates_defaults_ranges_and_parallel_limits() {
        let mut play = StagePlayScript::example_clock_play();

        // Serde defaults populate volume=0.85, pitch=1.0, wait=false.
        let beat: StageBeat = serde_json::from_str(r#"{"type":"sfx","sound":"rimshot"}"#).unwrap();
        assert_eq!(
            beat,
            StageBeat::Sfx {
                sound: StageSfxKind::Rimshot,
                volume: STAGE_SFX_DEFAULT_VOLUME,
                pitch: STAGE_SFX_DEFAULT_PITCH,
                wait: false,
            }
        );

        // Every sound kind round-trips via its canonical snake_case name and validates.
        for sound in StageSfxKind::ALL {
            let raw = format!(r#"{{"type":"sfx","sound":"{}"}}"#, sound.as_str());
            let parsed: StageBeat = serde_json::from_str(&raw).unwrap();
            assert!(sound.duration_seconds() > 0.1 && sound.duration_seconds() <= 2.0);
            let mut ok = play.clone();
            ok.beats = vec![parsed];
            ok.validate().unwrap();
            assert!(
                ok.offline_only_features()
                    .contains(&"procedural sound effects (sfx)")
            );
        }

        // Up to 2 distinct non-blocking SFX inside parallel are valid.
        play.beats = vec![StageBeat::Parallel {
            beats: vec![
                StageBeat::Sfx {
                    sound: StageSfxKind::Thunder,
                    volume: 1.0,
                    pitch: 0.85,
                    wait: false,
                },
                StageBeat::Sfx {
                    sound: StageSfxKind::Quack,
                    volume: 0.7,
                    pitch: 1.2,
                    wait: false,
                },
            ],
        }];
        play.validate().unwrap();

        // Invalid: volume/pitch out of range, wait=true in parallel, duplicate sound in parallel,
        // >2 sfx in parallel.
        for bad_beat in [
            StageBeat::Sfx {
                sound: StageSfxKind::Boing,
                volume: 0.0,
                pitch: 1.0,
                wait: false,
            },
            StageBeat::Sfx {
                sound: StageSfxKind::Boing,
                volume: 2.0,
                pitch: 1.0,
                wait: false,
            },
            StageBeat::Sfx {
                sound: StageSfxKind::Boing,
                volume: 0.8,
                pitch: 0.4,
                wait: false,
            },
            StageBeat::Sfx {
                sound: StageSfxKind::Boing,
                volume: 0.8,
                pitch: 2.5,
                wait: false,
            },
            StageBeat::Parallel {
                beats: vec![StageBeat::Sfx {
                    sound: StageSfxKind::Rimshot,
                    volume: 0.85,
                    pitch: 1.0,
                    wait: true,
                }],
            },
            StageBeat::Parallel {
                beats: vec![
                    StageBeat::Sfx {
                        sound: StageSfxKind::Caw,
                        volume: 0.85,
                        pitch: 1.0,
                        wait: false,
                    },
                    StageBeat::Sfx {
                        sound: StageSfxKind::Caw,
                        volume: 0.85,
                        pitch: 1.2,
                        wait: false,
                    },
                ],
            },
            StageBeat::Parallel {
                beats: vec![
                    StageBeat::Sfx {
                        sound: StageSfxKind::Thunder,
                        volume: 0.85,
                        pitch: 1.0,
                        wait: false,
                    },
                    StageBeat::Sfx {
                        sound: StageSfxKind::Chime,
                        volume: 0.85,
                        pitch: 1.0,
                        wait: false,
                    },
                    StageBeat::Sfx {
                        sound: StageSfxKind::Whoosh,
                        volume: 0.85,
                        pitch: 1.0,
                        wait: false,
                    },
                ],
            },
        ] {
            let mut bad = play.clone();
            bad.beats = vec![bad_beat];
            assert!(bad.validate().is_err());
        }
    }
}
