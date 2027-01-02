//! Unified live scene snapshot, brain hot-swap, and wait protocol.
//!
//! Gives external directors (CLI scripts, tests, and LLM choreographers) a
//! compact canonical-meter view of the active scenario (`scene state`),
//! live brain swapping (`scene brain`), and predicate polling (`scene wait`)
//! across Clock, Spacewars, Spaceling Lab, and fallback scenarios.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::play::{
    actors_overlap, validate_alias, validate_camera_params, validate_display_text,
    validate_voice_name,
};
use crate::{
    ClockEventKind, ControlClient, ControlClientError, ControlFailure, ControlFailureCode,
    ProtocolError, STAGE_CAMERA_DEFAULT_EASE_SECONDS, STAGE_MAX_CAPTION_CHARS,
    STAGE_NARRATION_MAX_WPM, STAGE_NARRATION_MIN_WPM, STAGE_SFX_DEFAULT_PITCH,
    STAGE_SFX_DEFAULT_VOLUME, STAGE_SFX_MAX_IN_PARALLEL, STAGE_SFX_MAX_PITCH, STAGE_SFX_MAX_VOLUME,
    STAGE_SFX_MIN_PITCH, STAGE_SFX_MIN_VOLUME, StageBeat, StageCameraMode, StageLeaseBinding,
    StageSessionCameraSummary, StageSfxKind,
};

pub const SCENE_STATE_COMMAND: &str = "scene state";
pub const SCENE_BRAIN_COMMAND: &str = "scene brain";
pub const SCENE_DIRECT_COMMAND: &str = "scene direct";
pub const SCENE_CLEAR_COMMAND: &str = "scene clear";
pub const SCENE_SAY_COMMAND: &str = "scene say";
pub const SCENE_CAMERA_COMMAND: &str = "scene camera";
pub const SCENE_CUE_COMMAND: &str = "scene cue";
pub const SCENE_SFX_COMMAND: &str = "scene sfx";
pub const SCENE_CAPTION_COMMAND: &str = "scene caption";
pub const SCENE_STATE_SCHEMA_VERSION: u32 = 1;

pub const DIRECTOR_MIN_TTL_MS: u32 = 100;
pub const DIRECTOR_MAX_TTL_MS: u32 = 300_000;
pub const DIRECTOR_DEFAULT_TTL_MS: u32 = 5_000;

pub const SPEECH_MIN_TTL_MS: u32 = 300;
pub const SPEECH_MAX_TTL_MS: u32 = 30_000;
pub const SPEECH_DEFAULT_TTL_MS: u32 = 4_000;
pub const SPEECH_MAX_CHARS: usize = 120;

pub const LIVE_CAPTION_MIN_DURATION_MS: u32 = 250;
pub const LIVE_CAPTION_MAX_DURATION_MS: u32 = 30_000;
pub const LIVE_CAPTION_DEFAULT_DURATION_MS: u32 = 3_500;
pub const LIVE_SPEECH_MIN_HOLD_MS: u32 = 100;
pub const LIVE_SPEECH_MAX_HOLD_MS: u32 = 30_000;
pub const LIVE_SPEECH_MAX_PAD_MS: u32 = 5_000;

pub const LIVE_CAMERA_MIN_TTL_MS: u32 = 500;
pub const LIVE_CAMERA_MAX_TTL_MS: u32 = 300_000;
pub const LIVE_CAMERA_DEFAULT_TTL_MS: u32 = 30_000;
pub const LIVE_CAMERA_RETURN_EASE_SECONDS: f32 = 0.8;
pub const LIVE_CUE_MAX_BEATS: usize = 32;
pub const LIVE_CUE_MAX_SFX: usize = 4;

const POLL_INTERVAL: Duration = Duration::from_millis(10);

fn validate_scene_schema_version(schema_version: u32) -> Result<(), ProtocolError> {
    if schema_version != SCENE_STATE_SCHEMA_VERSION {
        return Err(ProtocolError::UnsupportedSchemaVersion {
            found: schema_version,
            supported: SCENE_STATE_SCHEMA_VERSION,
        });
    }
    Ok(())
}

/// High-level body category of a live actor in the scene.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SceneActorKind {
    Duck,
    Crow,
    Spider,
    Tank,
    Ship,
    Spaceling,
    Lamp,
}

impl SceneActorKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Duck => "duck",
            Self::Crow => "crow",
            Self::Spider => "spider",
            Self::Tank => "tank",
            Self::Ship => "ship",
            Self::Spaceling => "spaceling",
            Self::Lamp => "lamp",
        }
    }
}

impl fmt::Display for SceneActorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Who currently drives an actor's 60 Hz controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SceneActorController {
    Human,
    C3,
    Scripted,
}

impl SceneActorController {
    pub const ALL: [Self; 3] = [Self::Human, Self::C3, Self::Scripted];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Human => "human",
            Self::C3 => "c3",
            Self::Scripted => "scripted",
        }
    }
}

impl fmt::Display for SceneActorController {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Compact description of an actor's current high-level target or objective.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneGoalSummary {
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pos: Option<[f32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// Status of an active leased `DirectorGoal` (populated by the director lease
/// channel; omitted when no director lease is active).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneLeaseStatus {
    /// Monotonic lease identifier allocated by the host on each `scene direct`
    /// call so callers and `scene wait --lease-id` can distinguish renewed
    /// leases from prior completions.
    #[serde(default)]
    pub lease_id: u64,
    pub directive: String,
    pub target: String,
    pub status: String,
    pub remaining_ms: u32,
}

/// Bounded terminal lease record preserved on [`SceneState::completed_leases`]
/// after an actor departs or transfers (e.g. `exit`, `exit_ship`, `board_ship`)
/// so `scene wait --lease-id <id> --lease-status arrived` reliably observes
/// completion even after the actor leaves [`SceneState::actors`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneCompletedLease {
    pub lease_id: u64,
    pub actor: String,
    pub directive: String,
    pub target: String,
    pub status: String,
    pub completed_tick: u64,
}

/// High-level tactical or dramatic directive issued over a bounded TTL lease.
///
/// Translated into ordinary 60 Hz controls by either an evolved C3 brain or a
/// scripted testbed brain without modifying game rules or physics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DirectorDirective {
    GoTo,
    Follow,
    Hold,
    Engage,
    LandOn,
    Escort,
    Perch,
    Peck,
    Exit,
    Dwell,
    Grip,
    BoardShip,
    ExitShip,
    Emote,
}

impl DirectorDirective {
    pub const ALL: [Self; 14] = [
        Self::GoTo,
        Self::Follow,
        Self::Hold,
        Self::Engage,
        Self::LandOn,
        Self::Escort,
        Self::Perch,
        Self::Peck,
        Self::Exit,
        Self::Dwell,
        Self::Grip,
        Self::BoardShip,
        Self::ExitShip,
        Self::Emote,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::GoTo => "go_to",
            Self::Follow => "follow",
            Self::Hold => "hold",
            Self::Engage => "engage",
            Self::LandOn => "land_on",
            Self::Escort => "escort",
            Self::Perch => "perch",
            Self::Peck => "peck",
            Self::Exit => "exit",
            Self::Dwell => "dwell",
            Self::Grip => "grip",
            Self::BoardShip => "board_ship",
            Self::ExitShip => "exit_ship",
            Self::Emote => "emote",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        let normalized = raw.trim().to_ascii_lowercase().replace('-', "_");
        Self::ALL
            .into_iter()
            .find(|kind| kind.as_str() == normalized)
            .ok_or_else(|| {
                let names = Self::ALL
                    .into_iter()
                    .map(Self::as_str)
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("unknown directive {raw:?}; choose from {names}")
            })
    }

    /// Default target used when the CLI caller omits `[target]`, if any.
    pub fn default_target(self) -> Option<DirectorTarget> {
        match self {
            Self::Hold | Self::BoardShip | Self::ExitShip | Self::Emote => {
                Some(DirectorTarget::SelfPos)
            }
            Self::LandOn => Some(DirectorTarget::NearestUnownedPlanet),
            Self::Exit => Some(DirectorTarget::Exit {
                side: DirectorExitSide::Auto,
            }),
            _ => None,
        }
    }
}

impl fmt::Display for DirectorDirective {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Physical expressive beat executed through ordinary body controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DirectorEmote {
    Hop,
    Dive,
    Flap,
    Look,
}

impl DirectorEmote {
    pub const ALL: [Self; 4] = [Self::Hop, Self::Dive, Self::Flap, Self::Look];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Hop => "hop",
            Self::Dive => "dive",
            Self::Flap => "flap",
            Self::Look => "look",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        let normalized = raw.trim().to_ascii_lowercase().replace('-', "_");
        Self::ALL
            .into_iter()
            .find(|kind| kind.as_str() == normalized)
            .ok_or_else(|| format!("unknown emote {raw:?}; choose from hop, dive, flap, look"))
    }
}

impl fmt::Display for DirectorEmote {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Visual presentation style for an ephemeral in-world speech bubble.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeechBubbleStyle {
    #[default]
    Speech,
    Thought,
    Shout,
}

impl SpeechBubbleStyle {
    pub const ALL: [Self; 3] = [Self::Speech, Self::Thought, Self::Shout];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Speech => "speech",
            Self::Thought => "thought",
            Self::Shout => "shout",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        let normalized = raw.trim().to_ascii_lowercase();
        Self::ALL
            .into_iter()
            .find(|kind| kind.as_str() == normalized)
            .ok_or_else(|| {
                format!("unknown speech style {raw:?}; choose from speech, thought, shout")
            })
    }
}

impl fmt::Display for SpeechBubbleStyle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Room exit side for Clock visitor `exit` directives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DirectorExitSide {
    Left,
    Right,
    Auto,
}

impl DirectorExitSide {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Auto => "auto",
        }
    }
}

impl fmt::Display for DirectorExitSide {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

const DIRECTOR_TARGET_HINT: &str = "valid DirectorTarget JSON: {\"kind\":\"floor\",\"x\":0}, {\"kind\":\"digit\",\"slot\":0}, {\"kind\":\"actor\",\"id\":\"clock.duck\"}, {\"kind\":\"point\",\"pos\":[0,-10]}, {\"kind\":\"exit\",\"side\":\"left\"}, {\"kind\":\"planet\",\"id\":0}, {\"kind\":\"nearest_unowned_planet\"}, {\"kind\":\"self\"} (or shorthand strings like \"floor(0)\", \"actor(clock.duck)\", \"digit(2)\", \"self\")";

/// Semantic or world-coordinate target resolved every 60 Hz tick by the host.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DirectorTarget {
    Point {
        pos: [f32; 2],
    },
    /// Semantic stage floor coordinate resolved dynamically against the live
    /// stage floor height and actor geometry (aspect-ratio independent).
    Floor {
        x: f32,
    },
    Actor {
        id: String,
    },
    Planet {
        id: usize,
    },
    NearestUnownedPlanet,
    Digit {
        slot: usize,
    },
    Exit {
        side: DirectorExitSide,
    },
    #[serde(rename = "self")]
    SelfPos,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum DirectorTargetTagged {
    Point {
        pos: [f32; 2],
    },
    Floor {
        x: f32,
    },
    Actor {
        id: String,
    },
    Planet {
        id: usize,
    },
    NearestUnownedPlanet,
    Digit {
        slot: usize,
    },
    Exit {
        side: DirectorExitSide,
    },
    #[serde(rename = "self")]
    SelfPos,
}

impl From<DirectorTargetTagged> for DirectorTarget {
    fn from(value: DirectorTargetTagged) -> Self {
        match value {
            DirectorTargetTagged::Point { pos } => Self::Point { pos },
            DirectorTargetTagged::Floor { x } => Self::Floor { x },
            DirectorTargetTagged::Actor { id } => Self::Actor { id },
            DirectorTargetTagged::Planet { id } => Self::Planet { id },
            DirectorTargetTagged::NearestUnownedPlanet => Self::NearestUnownedPlanet,
            DirectorTargetTagged::Digit { slot } => Self::Digit { slot },
            DirectorTargetTagged::Exit { side } => Self::Exit { side },
            DirectorTargetTagged::SelfPos => Self::SelfPos,
        }
    }
}

impl<'de> Deserialize<'de> for DirectorTarget {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct DirectorTargetVisitor;

        impl<'de> serde::de::Visitor<'de> for DirectorTargetVisitor {
            type Value = DirectorTarget;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(
                    formatter,
                    "DirectorTarget object or shorthand string ({DIRECTOR_TARGET_HINT})"
                )
            }

            fn visit_str<E>(self, raw: &str) -> Result<Self::Value, E>
            where
                E: serde::de::Error,
            {
                DirectorTarget::parse(raw)
                    .map_err(|error| E::custom(format!("{error}; {DIRECTOR_TARGET_HINT}")))
            }

            fn visit_map<A>(self, map: A) -> Result<Self::Value, A::Error>
            where
                A: serde::de::MapAccess<'de>,
            {
                DirectorTargetTagged::deserialize(serde::de::value::MapAccessDeserializer::new(map))
                    .map(DirectorTarget::from)
                    .map_err(|error| {
                        serde::de::Error::custom(format!("{error}; {DIRECTOR_TARGET_HINT}"))
                    })
            }
        }

        deserializer.deserialize_any(DirectorTargetVisitor)
    }
}

impl DirectorTarget {
    pub fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err("director target must not be empty".into());
        }
        let lower = trimmed.to_ascii_lowercase();
        if lower == "self" {
            return Ok(Self::SelfPos);
        }
        if lower == "nearest_unowned"
            || lower == "nearest-unowned"
            || lower == "nearest_unowned_planet"
            || lower == "planet(nearest_unowned)"
            || lower == "planet:nearest_unowned"
        {
            return Ok(Self::NearestUnownedPlanet);
        }
        if let Some(inner) = strip_func_or_colon(trimmed, "point") {
            let pos = parse_xy(inner)?;
            return Ok(Self::Point { pos });
        }
        if let Some(inner) = strip_func_or_colon(trimmed, "floor") {
            let x: f32 = inner
                .trim()
                .parse()
                .map_err(|_| format!("invalid floor x coordinate {inner:?} in target {raw:?}"))?;
            if !x.is_finite() {
                return Err(format!("floor x coordinate must be finite in {raw:?}"));
            }
            return Ok(Self::Floor { x });
        }
        if let Some(inner) = strip_func_or_colon(trimmed, "actor") {
            let id = inner.trim();
            if id.is_empty() {
                return Err(format!("empty actor id in target {raw:?}"));
            }
            return Ok(Self::Actor { id: id.to_owned() });
        }
        if let Some(inner) = strip_func_or_colon(trimmed, "planet") {
            let inner = inner.trim();
            if inner.eq_ignore_ascii_case("nearest_unowned")
                || inner.eq_ignore_ascii_case("nearest-unowned")
            {
                return Ok(Self::NearestUnownedPlanet);
            }
            let id: usize = inner
                .parse()
                .map_err(|_| format!("invalid planet id {inner:?} in target {raw:?}"))?;
            return Ok(Self::Planet { id });
        }
        if let Some(inner) = strip_func_or_colon(trimmed, "digit") {
            let slot: usize = inner
                .trim()
                .parse()
                .map_err(|_| format!("invalid digit slot {inner:?} in target {raw:?}"))?;
            if slot >= 4 {
                return Err(format!("digit slot {slot} out of range (expected 0..=3)"));
            }
            return Ok(Self::Digit { slot });
        }
        if let Some(inner) = strip_func_or_colon(trimmed, "exit") {
            let side = match inner.trim().to_ascii_lowercase().as_str() {
                "left" => DirectorExitSide::Left,
                "right" => DirectorExitSide::Right,
                "auto" => DirectorExitSide::Auto,
                other => {
                    return Err(format!(
                        "invalid exit side {other:?} in target {raw:?}; expected left, right, or auto"
                    ));
                }
            };
            return Ok(Self::Exit { side });
        }
        // Convenience shorthand: bare `x,y` coordinates in canonical meters.
        if trimmed.contains(',') && !trimmed.contains('(') {
            let pos = parse_xy(trimmed)?;
            return Ok(Self::Point { pos });
        }
        Err(format!(
            "unknown director target {raw:?}; expected point(x,y), floor(x), actor(<id>), planet(<id>|nearest_unowned), digit(<0..3>), exit(left|right|auto), or self"
        ))
    }

    pub fn format_compact(&self) -> String {
        match self {
            Self::Point { pos } => format!("point({:.1},{:.1})", pos[0], pos[1]),
            Self::Floor { x } => format!("floor({x:.1})"),
            Self::Actor { id } => format!("actor({id})"),
            Self::Planet { id } => format!("planet({id})"),
            Self::NearestUnownedPlanet => "planet(nearest_unowned)".into(),
            Self::Digit { slot } => format!("digit({slot})"),
            Self::Exit { side } => format!("exit({side})"),
            Self::SelfPos => "self".into(),
        }
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        match self {
            Self::Point { pos } => {
                if !pos[0].is_finite() || !pos[1].is_finite() {
                    return Err(ProtocolError::InvalidInput(
                        "director target point coordinates must be finite".into(),
                    ));
                }
            }
            Self::Floor { x } => {
                if !x.is_finite() {
                    return Err(ProtocolError::InvalidInput(
                        "director target floor x coordinate must be finite".into(),
                    ));
                }
            }
            Self::Actor { id } => {
                if id.trim().is_empty() {
                    return Err(ProtocolError::InvalidInput(
                        "director target actor id must not be empty".into(),
                    ));
                }
            }
            Self::Digit { slot } => {
                if *slot >= 4 {
                    return Err(ProtocolError::InvalidInput(format!(
                        "director target digit slot {slot} out of range (expected 0..=3)"
                    )));
                }
            }
            Self::Planet { .. }
            | Self::NearestUnownedPlanet
            | Self::Exit { .. }
            | Self::SelfPos => {}
        }
        Ok(())
    }
}

impl fmt::Display for DirectorTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.format_compact())
    }
}

fn strip_func_or_colon<'a>(raw: &'a str, prefix: &str) -> Option<&'a str> {
    let head = raw.get(..prefix.len())?;
    if !head.eq_ignore_ascii_case(prefix) {
        return None;
    }
    let rest = raw.get(prefix.len()..)?;
    if let Some(inner) = rest.strip_prefix('(').and_then(|s| s.strip_suffix(')')) {
        return Some(inner);
    }
    if let Some(inner) = rest.strip_prefix(':') {
        return Some(inner);
    }
    None
}

fn parse_xy(raw: &str) -> Result<[f32; 2], String> {
    let Some((xs, ys)) = raw.split_once(',') else {
        return Err(format!("expected x,y coordinates in {raw:?}"));
    };
    let x: f32 = xs
        .trim()
        .parse()
        .map_err(|_| format!("invalid x coordinate {xs:?}"))?;
    let y: f32 = ys
        .trim()
        .parse()
        .map_err(|_| format!("invalid y coordinate {ys:?}"))?;
    if !x.is_finite() || !y.is_finite() {
        return Err(format!("coordinates must be finite in {raw:?}"));
    }
    Ok([x, y])
}

/// Leased high-level executive goal sent to an actor's 60 Hz controller.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DirectorGoal {
    pub directive: DirectorDirective,
    pub target: DirectorTarget,
    #[serde(default = "default_director_ttl_ms")]
    pub ttl_ms: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weapons_free: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arrival_radius: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stand_off: Option<f32>,
    /// Optional target to turn/face toward while holding, dwelling, perching,
    /// pecking, or emoting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub face: Option<DirectorTarget>,
    /// Optional expressive physical beat (used with `emote` directive).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emote: Option<DirectorEmote>,
    /// Optional spotlight narrow factor (`0.0..=1.0`, for `clock.lamp:*`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub narrow: Option<f32>,
    /// Optional spotlight brightness (`0.0..=1.2`, for `clock.lamp:*`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brightness: Option<f32>,
}

#[derive(Default)]
enum OptionalGoalTarget {
    #[default]
    Missing,
    Present(DirectorTarget),
}

fn deserialize_present_goal_target<'de, D>(deserializer: D) -> Result<OptionalGoalTarget, D::Error>
where
    D: serde::Deserializer<'de>,
{
    DirectorTarget::deserialize(deserializer).map(OptionalGoalTarget::Present)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DirectorGoalWire {
    directive: DirectorDirective,
    #[serde(default, deserialize_with = "deserialize_present_goal_target")]
    target: OptionalGoalTarget,
    #[serde(default = "default_director_ttl_ms")]
    ttl_ms: u32,
    #[serde(default)]
    weapons_free: Option<bool>,
    #[serde(default)]
    arrival_radius: Option<f32>,
    #[serde(default)]
    stand_off: Option<f32>,
    #[serde(default)]
    face: Option<DirectorTarget>,
    #[serde(default)]
    emote: Option<DirectorEmote>,
    #[serde(default)]
    narrow: Option<f32>,
    #[serde(default)]
    brightness: Option<f32>,
}

impl<'de> Deserialize<'de> for DirectorGoal {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let wire = DirectorGoalWire::deserialize(deserializer)?;
        let target = match wire.target {
            OptionalGoalTarget::Present(target) => target,
            OptionalGoalTarget::Missing => wire.directive.default_target().ok_or_else(|| {
                serde::de::Error::custom(format!(
                    "directive {:?} requires `target`; {DIRECTOR_TARGET_HINT}",
                    wire.directive.as_str()
                ))
            })?,
        };
        Ok(Self {
            directive: wire.directive,
            target,
            ttl_ms: wire.ttl_ms,
            weapons_free: wire.weapons_free,
            arrival_radius: wire.arrival_radius,
            stand_off: wire.stand_off,
            face: wire.face,
            emote: wire.emote,
            narrow: wire.narrow,
            brightness: wire.brightness,
        })
    }
}

fn default_director_ttl_ms() -> u32 {
    DIRECTOR_DEFAULT_TTL_MS
}

impl DirectorGoal {
    pub fn new(directive: DirectorDirective, target: DirectorTarget, ttl_ms: u32) -> Self {
        Self {
            directive,
            target,
            ttl_ms,
            weapons_free: None,
            arrival_radius: None,
            stand_off: None,
            face: None,
            emote: None,
            narrow: None,
            brightness: None,
        }
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        self.target.validate()?;
        if let Some(face) = &self.face {
            face.validate()?;
        }
        if !(DIRECTOR_MIN_TTL_MS..=DIRECTOR_MAX_TTL_MS).contains(&self.ttl_ms) {
            return Err(ProtocolError::InvalidInput(format!(
                "director lease ttl_ms {} out of range ({DIRECTOR_MIN_TTL_MS}..={DIRECTOR_MAX_TTL_MS})",
                self.ttl_ms
            )));
        }
        if let Some(radius) = self.arrival_radius
            && (!radius.is_finite() || radius <= 0.0)
        {
            return Err(ProtocolError::InvalidInput(
                "director arrival_radius must be finite and > 0".into(),
            ));
        }
        if let Some(stand_off) = self.stand_off
            && (!stand_off.is_finite() || stand_off < 0.0)
        {
            return Err(ProtocolError::InvalidInput(
                "director stand_off must be finite and >= 0".into(),
            ));
        }
        if let Some(narrow) = self.narrow
            && (!narrow.is_finite() || !(0.0..=1.0).contains(&narrow))
        {
            return Err(ProtocolError::InvalidInput(
                "director narrow must be finite and within 0.0..=1.0".into(),
            ));
        }
        if let Some(brightness) = self.brightness
            && (!brightness.is_finite() || !(0.0..=1.2).contains(&brightness))
        {
            return Err(ProtocolError::InvalidInput(
                "director brightness must be finite and within 0.0..=1.2".into(),
            ));
        }
        Ok(())
    }
}

/// One live actor in canonical Spacewars meters and meters per second.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneActor {
    /// Stable semantic actor ID (e.g. `clock.duck`, `clock.crow:0`,
    /// `clock.spider`, `clock.tank:0`, `spacewars.ship:0`,
    /// `spacewars.pilot:0`, `spaceling_lab.spaceling`).
    pub id: String,
    pub kind: SceneActorKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seat: Option<usize>,
    /// World position `[x, y]` in canonical meters.
    pub pos: [f32; 2],
    /// World linear velocity `[vx, vy]` in meters per second.
    pub vel: [f32; 2],
    pub posture: String,
    /// Normalized remaining health in `[0.0, 1.0]` when the actor has health.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub health: Option<f32>,
    /// Normalized remaining energy in `[0.0, 1.0]` when the actor tracks energy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub energy: Option<f32>,
    pub controller: SceneActorController,
    /// Active brain slug or scripted policy label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brain: Option<String>,
    /// Horizontal facing (`"left"` or `"right"`) when applicable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub facing: Option<String>,
    /// Active ephemeral speech bubble text anchored to this actor, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saying: Option<String>,
    /// Optional compact per-actor physics/action telemetry (e.g., Spider silk
    /// attachment and support, Crow digit/peck count, Tank barrel aim/reload/shots).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_goal: Option<SceneGoalSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lease: Option<SceneLeaseStatus>,
}

/// Bounding box of one Clock digit slot in canonical meters (`[min_x, min_y, max_x, max_y]`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneClockDigit {
    pub slot: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<u8>,
    pub bounds: [f32; 4],
}

/// Configured brain specs/labels for Clock's visitor hosts (visible even while
/// no visitor of that kind is currently on-screen).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneClockBrainConfig {
    pub duck: String,
    pub crow: String,
    pub tank: String,
}

/// Compact Clock-specific scene context in canonical meters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneClockSummary {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_label: Option<String>,
    pub theme: String,
    pub lifecycle: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    /// Walkable room bounds `[min_x, floor_y, max_x, canopy_y]` in canonical meters.
    pub arena_bounds: [f32; 4],
    /// Canonical stage floor surface height in meters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub floor_y: Option<f32>,
    /// Which side the active duck visit's exit door opens on (`"left"` or `"right"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duck_exit_side: Option<String>,
    /// Representative top lit perch `[x, y]` indexed by digit slot (`0..=3`),
    /// with `None` for blank or unlit slots so slot indices never shift.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digit_perches: Option<Vec<Option<[f32; 2]>>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub digits: Vec<SceneClockDigit>,
    /// Independent live resident visits currently active (e.g. `"duck"`,
    /// `"crow"`, `"spider"`, `"tanks"`), tracked separately from the timed
    /// event slot so overlapping visits match `--event <kind>`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub active_visitors: Vec<String>,
    pub configured_brains: SceneClockBrainConfig,
}

/// Compact Spacewars planet state in canonical meters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScenePlanetSummary {
    pub id: usize,
    pub pos: [f32; 2],
    pub vel: [f32; 2],
    pub radius: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flag_pos: Option<[f32; 2]>,
}

/// Per-seat Spacewars match standing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneSeatScore {
    pub seat: usize,
    pub side: usize,
    pub owned_planets: usize,
    pub alive: bool,
}

/// Compact Spacewars-specific scene context in canonical meters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneSpacewarsSummary {
    #[serde(default)]
    pub planets: Vec<ScenePlanetSummary>,
    #[serde(default)]
    pub scores: Vec<SceneSeatScore>,
    pub match_over: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub winner: Option<String>,
}

/// Live stage audio & narrator caption bar snapshot attached to [`SceneState`]
/// while audio playback, queued speech, or a live caption is active.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneAudioState {
    /// True when a host audio output device opened successfully (`false` in
    /// headless/fail-soft virtual-clock mode).
    pub output_available: bool,
    /// Discovered default TTS backend (`"piper"`, `"espeak-ng"`, or `"none"`).
    pub tts_backend: String,
    /// Number of voiced dialogue/narration lines currently playing or queued.
    pub queued_speech: u32,
    /// Actor ID (e.g. `"clock.crow:0"`) or `"narrator"` currently speaking.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_speaker: Option<String>,
    /// Remaining playback milliseconds for the current active speaker.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_speech_remaining_ms: Option<u32>,
    /// Number of currently playing overlapping SFX clips.
    pub active_sfx: u32,
    /// Current bottom narrator caption bar text, if visible.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
    /// Remaining milliseconds on the active bottom caption bar.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption_remaining_ms: Option<u32>,
}

/// Versioned compact scene snapshot returned by `scene state`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneState {
    pub schema_version: u32,
    pub scenario: String,
    pub scenario_revision: u64,
    pub tick: u64,
    pub paused: bool,
    pub game_over: bool,
    /// Active visual stage camera framing on pane 0 (omitted while resting in
    /// native `wide` framing).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<StageSessionCameraSummary>,
    /// Live stage audio queue and narrator caption bar state (omitted when idle).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<SceneAudioState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clock: Option<SceneClockSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spacewars: Option<SceneSpacewarsSummary>,
    #[serde(default)]
    pub actors: Vec<SceneActor>,
    /// Bounded recent terminal leases preserved after departing/transferring
    /// actors leave `actors` so `scene wait --lease-id` observes completion.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub completed_leases: Vec<SceneCompletedLease>,
}

impl SceneState {
    pub fn from_json(json: &str) -> Result<Self, ProtocolError> {
        let state: Self = serde_json::from_str(json)?;
        validate_scene_schema_version(state.schema_version)?;
        Ok(state)
    }

    pub fn to_json(&self) -> Result<String, ProtocolError> {
        validate_scene_schema_version(self.schema_version)?;
        Ok(serde_json::to_string(self)?)
    }

    pub fn to_pretty_json(&self) -> Result<String, ProtocolError> {
        validate_scene_schema_version(self.schema_version)?;
        Ok(serde_json::to_string_pretty(self)?)
    }
}

/// Request to hot-swap an actor's live brain without restarting the scenario.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneBrainRequest {
    pub schema_version: u32,
    pub actor: String,
    pub brain: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_scenario_revision: Option<u64>,
    /// Optional client deadline budget in milliseconds; if it elapses before
    /// the host applies the swap, the server cancels the stale request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

impl SceneBrainRequest {
    pub fn new(actor: impl Into<String>, brain: impl Into<String>) -> Self {
        Self {
            schema_version: SCENE_STATE_SCHEMA_VERSION,
            actor: actor.into(),
            brain: brain.into(),
            expected_scenario_revision: None,
            timeout_ms: None,
        }
    }

    pub fn from_json(json: &str) -> Result<Self, ProtocolError> {
        let request: Self = serde_json::from_str(json)?;
        validate_scene_schema_version(request.schema_version)?;
        if request.actor.trim().is_empty() {
            return Err(ProtocolError::InvalidInput(
                "scene brain actor must not be empty".into(),
            ));
        }
        if request.brain.trim().is_empty() {
            return Err(ProtocolError::InvalidInput(
                "scene brain specifier must not be empty".into(),
            ));
        }
        Ok(request)
    }

    pub fn to_json(&self) -> Result<String, ProtocolError> {
        validate_scene_schema_version(self.schema_version)?;
        Ok(serde_json::to_string(self)?)
    }
}

/// Result of a live `scene brain` hot-swap.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneBrainResult {
    pub schema_version: u32,
    pub actor: String,
    pub controller: SceneActorController,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brain: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub state: SceneState,
}

impl SceneBrainResult {
    pub fn from_json(json: &str) -> Result<Self, ProtocolError> {
        let result: Self = serde_json::from_str(json)?;
        validate_scene_schema_version(result.schema_version)?;
        validate_scene_schema_version(result.state.schema_version)?;
        Ok(result)
    }

    pub fn to_json(&self) -> Result<String, ProtocolError> {
        validate_scene_schema_version(self.schema_version)?;
        validate_scene_schema_version(self.state.schema_version)?;
        Ok(serde_json::to_string(self)?)
    }

    pub fn to_pretty_json(&self) -> Result<String, ProtocolError> {
        validate_scene_schema_version(self.schema_version)?;
        validate_scene_schema_version(self.state.schema_version)?;
        Ok(serde_json::to_string_pretty(self)?)
    }
}

/// Request to install or renew a bounded TTL [`DirectorGoal`] lease on an actor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneDirectRequest {
    pub schema_version: u32,
    pub actor: String,
    pub goal: DirectorGoal,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_scenario_revision: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

impl SceneDirectRequest {
    pub fn new(actor: impl Into<String>, goal: DirectorGoal) -> Self {
        Self {
            schema_version: SCENE_STATE_SCHEMA_VERSION,
            actor: actor.into(),
            goal,
            expected_scenario_revision: None,
            timeout_ms: None,
        }
    }

    pub fn from_json(json: &str) -> Result<Self, ProtocolError> {
        let request: Self = serde_json::from_str(json)?;
        validate_scene_schema_version(request.schema_version)?;
        if request.actor.trim().is_empty() {
            return Err(ProtocolError::InvalidInput(
                "scene direct actor must not be empty".into(),
            ));
        }
        request.goal.validate()?;
        Ok(request)
    }

    pub fn to_json(&self) -> Result<String, ProtocolError> {
        validate_scene_schema_version(self.schema_version)?;
        self.goal.validate()?;
        Ok(serde_json::to_string(self)?)
    }
}

/// Result of installing or renewing a [`DirectorGoal`] lease.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneDirectResult {
    pub schema_version: u32,
    pub actor: String,
    pub lease: SceneLeaseStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub state: SceneState,
}

impl SceneDirectResult {
    pub fn from_json(json: &str) -> Result<Self, ProtocolError> {
        let result: Self = serde_json::from_str(json)?;
        validate_scene_schema_version(result.schema_version)?;
        validate_scene_schema_version(result.state.schema_version)?;
        Ok(result)
    }

    pub fn to_json(&self) -> Result<String, ProtocolError> {
        validate_scene_schema_version(self.schema_version)?;
        validate_scene_schema_version(self.state.schema_version)?;
        Ok(serde_json::to_string(self)?)
    }
}

/// Request to cancel one actor's lease or all active leases (`actor = None`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneClearRequest {
    pub schema_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_scenario_revision: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

impl SceneClearRequest {
    pub fn new(actor: Option<String>) -> Self {
        Self {
            schema_version: SCENE_STATE_SCHEMA_VERSION,
            actor,
            expected_scenario_revision: None,
            timeout_ms: None,
        }
    }

    pub fn from_json(json: &str) -> Result<Self, ProtocolError> {
        let request: Self = serde_json::from_str(json)?;
        validate_scene_schema_version(request.schema_version)?;
        if let Some(actor) = &request.actor
            && actor.trim().is_empty()
        {
            return Err(ProtocolError::InvalidInput(
                "scene clear actor must not be empty when supplied".into(),
            ));
        }
        Ok(request)
    }

    pub fn to_json(&self) -> Result<String, ProtocolError> {
        validate_scene_schema_version(self.schema_version)?;
        Ok(serde_json::to_string(self)?)
    }
}

/// Result of clearing one or all active director leases.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneClearResult {
    pub schema_version: u32,
    #[serde(default)]
    pub cleared: Vec<String>,
    pub state: SceneState,
}

impl SceneClearResult {
    pub fn from_json(json: &str) -> Result<Self, ProtocolError> {
        let result: Self = serde_json::from_str(json)?;
        validate_scene_schema_version(result.schema_version)?;
        validate_scene_schema_version(result.state.schema_version)?;
        Ok(result)
    }

    pub fn to_json(&self) -> Result<String, ProtocolError> {
        validate_scene_schema_version(self.schema_version)?;
        validate_scene_schema_version(self.state.schema_version)?;
        Ok(serde_json::to_string(self)?)
    }
}

fn default_speech_ttl_ms() -> u32 {
    SPEECH_DEFAULT_TTL_MS
}

/// Request to attach (or clear, when `text` is empty) an ephemeral speech or
/// thought bubble above a live actor.
fn is_false(v: &bool) -> bool {
    !*v
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneSayRequest {
    pub schema_version: u32,
    pub actor: String,
    /// Speech text (`<= SPEECH_MAX_CHARS` chars). Empty string clears the actor's bubble.
    pub text: String,
    #[serde(default = "default_speech_ttl_ms")]
    pub ttl_ms: u32,
    #[serde(default)]
    pub style: SpeechBubbleStyle,
    /// Optional Piper or `espeak:` voice specifier. When set, synthesizes
    /// spoken audio on the sequential live speech queue and shows the actor's
    /// bubble when playback starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<String>,
    /// Optional speaking rate in words per minute (requires `voice`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate_wpm: Option<u16>,
    /// Optional explicit minimum turn hold (ms) measured from playback start
    /// (requires `voice`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold_ms: Option<u32>,
    /// Optional trailing silence gap (ms, `0..=5_000`) after voiced audio
    /// finishes before the next queued line starts (requires `voice`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pad_ms: Option<u32>,
    /// Flush any currently playing or queued voiced speech before speaking
    /// (or when clearing with empty text, also flush queued speech).
    #[serde(default, skip_serializing_if = "is_false")]
    pub interrupt: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_scenario_revision: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

impl SceneSayRequest {
    pub fn new(actor: impl Into<String>, text: impl Into<String>, ttl_ms: u32) -> Self {
        Self {
            schema_version: SCENE_STATE_SCHEMA_VERSION,
            actor: actor.into(),
            text: text.into(),
            ttl_ms,
            style: SpeechBubbleStyle::Speech,
            voice: None,
            rate_wpm: None,
            hold_ms: None,
            pad_ms: None,
            interrupt: false,
            expected_scenario_revision: None,
            timeout_ms: None,
        }
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        validate_scene_schema_version(self.schema_version)?;
        if self.actor.trim().is_empty() {
            return Err(ProtocolError::InvalidInput(
                "scene say actor must not be empty".into(),
            ));
        }
        if self.text.contains('\0') {
            return Err(ProtocolError::InvalidInput(
                "scene say text must not contain NUL characters".into(),
            ));
        }
        let trimmed = self.text.trim();
        if trimmed.chars().count() > SPEECH_MAX_CHARS {
            return Err(ProtocolError::InvalidInput(format!(
                "scene say text exceeds {SPEECH_MAX_CHARS} characters"
            )));
        }
        if trimmed.is_empty() {
            if self.voice.is_some()
                || self.rate_wpm.is_some()
                || self.hold_ms.is_some()
                || self.pad_ms.is_some()
            {
                return Err(ProtocolError::InvalidInput(
                    "empty scene say (bubble clear) cannot set voice, rate_wpm, hold_ms, or pad_ms"
                        .into(),
                ));
            }
        } else if !(SPEECH_MIN_TTL_MS..=SPEECH_MAX_TTL_MS).contains(&self.ttl_ms) {
            return Err(ProtocolError::InvalidInput(format!(
                "scene say ttl_ms {} out of range ({SPEECH_MIN_TTL_MS}..={SPEECH_MAX_TTL_MS})",
                self.ttl_ms
            )));
        }
        if let Some(voice) = &self.voice {
            validate_voice_name(voice, "scene say voice")?;
        }
        if let Some(rate) = self.rate_wpm {
            if self.voice.is_none() {
                return Err(ProtocolError::InvalidInput(
                    "scene say rate_wpm requires voice".into(),
                ));
            }
            if !(STAGE_NARRATION_MIN_WPM..=STAGE_NARRATION_MAX_WPM).contains(&rate) {
                return Err(ProtocolError::InvalidInput(format!(
                    "scene say rate_wpm {rate} out of range ({STAGE_NARRATION_MIN_WPM}..={STAGE_NARRATION_MAX_WPM})"
                )));
            }
        }
        if let Some(hold) = self.hold_ms {
            if self.voice.is_none() {
                return Err(ProtocolError::InvalidInput(
                    "scene say hold_ms requires voice".into(),
                ));
            }
            if !(LIVE_SPEECH_MIN_HOLD_MS..=LIVE_SPEECH_MAX_HOLD_MS).contains(&hold) {
                return Err(ProtocolError::InvalidInput(format!(
                    "scene say hold_ms {hold} out of range ({LIVE_SPEECH_MIN_HOLD_MS}..={LIVE_SPEECH_MAX_HOLD_MS})"
                )));
            }
        }
        if let Some(pad) = self.pad_ms {
            if self.voice.is_none() {
                return Err(ProtocolError::InvalidInput(
                    "scene say pad_ms requires voice".into(),
                ));
            }
            if pad > LIVE_SPEECH_MAX_PAD_MS {
                return Err(ProtocolError::InvalidInput(format!(
                    "scene say pad_ms {pad} out of range (0..={LIVE_SPEECH_MAX_PAD_MS})"
                )));
            }
        }
        Ok(())
    }

    pub fn from_json(json: &str) -> Result<Self, ProtocolError> {
        let request: Self = serde_json::from_str(json)?;
        request.validate()?;
        Ok(request)
    }

    pub fn to_json(&self) -> Result<String, ProtocolError> {
        self.validate()?;
        Ok(serde_json::to_string(self)?)
    }
}

/// Result of setting or clearing an actor's ephemeral speech bubble.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneSayResult {
    pub schema_version: u32,
    pub actor: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    pub style: SpeechBubbleStyle,
    pub ttl_ms: u32,
    /// True when the line was queued for spoken TTS playback synchronized with
    /// the live speech bubble.
    #[serde(default, skip_serializing_if = "is_false")]
    pub voiced: bool,
    pub state: SceneState,
}

impl SceneSayResult {
    pub fn from_json(json: &str) -> Result<Self, ProtocolError> {
        let result: Self = serde_json::from_str(json)?;
        validate_scene_schema_version(result.schema_version)?;
        validate_scene_schema_version(result.state.schema_version)?;
        Ok(result)
    }

    pub fn to_json(&self) -> Result<String, ProtocolError> {
        validate_scene_schema_version(self.schema_version)?;
        validate_scene_schema_version(self.state.schema_version)?;
        Ok(serde_json::to_string(self)?)
    }
}

fn default_live_sfx_volume() -> f32 {
    STAGE_SFX_DEFAULT_VOLUME
}

fn default_live_sfx_pitch() -> f32 {
    STAGE_SFX_DEFAULT_PITCH
}

/// Request to play a built-in deterministic procedural sound effect or sting
/// on the live client audio mixer (fails soft on headless hosts without speakers).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneSfxRequest {
    pub schema_version: u32,
    pub sound: StageSfxKind,
    #[serde(default = "default_live_sfx_volume")]
    pub volume: f32,
    #[serde(default = "default_live_sfx_pitch")]
    pub pitch: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_scenario_revision: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

impl SceneSfxRequest {
    pub fn new(sound: StageSfxKind) -> Self {
        Self {
            schema_version: SCENE_STATE_SCHEMA_VERSION,
            sound,
            volume: STAGE_SFX_DEFAULT_VOLUME,
            pitch: STAGE_SFX_DEFAULT_PITCH,
            expected_scenario_revision: None,
            timeout_ms: None,
        }
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        validate_scene_schema_version(self.schema_version)?;
        if !self.volume.is_finite()
            || !(STAGE_SFX_MIN_VOLUME..=STAGE_SFX_MAX_VOLUME).contains(&self.volume)
        {
            return Err(ProtocolError::InvalidInput(format!(
                "scene sfx volume {} out of range ({STAGE_SFX_MIN_VOLUME}..={STAGE_SFX_MAX_VOLUME})",
                self.volume
            )));
        }
        if !self.pitch.is_finite()
            || !(STAGE_SFX_MIN_PITCH..=STAGE_SFX_MAX_PITCH).contains(&self.pitch)
        {
            return Err(ProtocolError::InvalidInput(format!(
                "scene sfx pitch {} out of range ({STAGE_SFX_MIN_PITCH}..={STAGE_SFX_MAX_PITCH})",
                self.pitch
            )));
        }
        Ok(())
    }

    pub fn from_json(json: &str) -> Result<Self, ProtocolError> {
        let request: Self = serde_json::from_str(json)?;
        request.validate()?;
        Ok(request)
    }

    pub fn to_json(&self) -> Result<String, ProtocolError> {
        self.validate()?;
        Ok(serde_json::to_string(self)?)
    }
}

/// Result of queueing a live procedural SFX clip.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneSfxResult {
    pub schema_version: u32,
    pub sound: StageSfxKind,
    pub volume: f32,
    pub pitch: f32,
    pub duration_ms: u32,
    pub output_available: bool,
    pub state: SceneState,
}

impl SceneSfxResult {
    pub fn from_json(json: &str) -> Result<Self, ProtocolError> {
        let result: Self = serde_json::from_str(json)?;
        validate_scene_schema_version(result.schema_version)?;
        validate_scene_schema_version(result.state.schema_version)?;
        Ok(result)
    }

    pub fn to_json(&self) -> Result<String, ProtocolError> {
        validate_scene_schema_version(self.schema_version)?;
        validate_scene_schema_version(self.state.schema_version)?;
        Ok(serde_json::to_string(self)?)
    }
}

/// Request to show or narrate a live bottom caption bar line (or clear it with
/// an empty `text`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneCaptionRequest {
    pub schema_version: u32,
    /// Caption text (`<= STAGE_MAX_CAPTION_CHARS`). Empty string clears the bar.
    pub text: String,
    /// Optional explicit display / minimum turn hold duration in milliseconds
    /// (`250..=30_000`). For unvoiced captions defaults to `3_500`; for voiced
    /// captions omitting it lets the next queued line begin immediately after
    /// spoken audio + breath gap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u32>,
    /// Synthesize spoken narration on the live sequential speech queue and show
    /// the caption bar synchronized with playback.
    #[serde(default, skip_serializing_if = "is_false")]
    pub speak: bool,
    /// Optional Piper or `espeak:` voice specifier (implies `speak = true`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<String>,
    /// Optional speaking rate in words per minute (requires `speak` or `voice`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate_wpm: Option<u16>,
    /// Optional trailing silence gap (ms, `0..=5_000`) after spoken narration
    /// finishes before the next queued line starts (requires `speak` or `voice`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pad_ms: Option<u32>,
    /// Speak narration without displaying the bottom subtitle bar (requires
    /// `speak` or `voice`, used when `narration.subtitle_bar = false`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub hide_bar: bool,
    /// Flush any currently playing or queued speech before showing/speaking
    /// (or when clearing with empty text, also flush queued speech).
    #[serde(default, skip_serializing_if = "is_false")]
    pub interrupt: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_scenario_revision: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

impl SceneCaptionRequest {
    pub fn new(text: impl Into<String>, duration_ms: u32) -> Self {
        Self {
            schema_version: SCENE_STATE_SCHEMA_VERSION,
            text: text.into(),
            duration_ms: Some(duration_ms),
            speak: false,
            voice: None,
            rate_wpm: None,
            pad_ms: None,
            hide_bar: false,
            interrupt: false,
            expected_scenario_revision: None,
            timeout_ms: None,
        }
    }

    pub fn spoken(text: impl Into<String>) -> Self {
        Self {
            schema_version: SCENE_STATE_SCHEMA_VERSION,
            text: text.into(),
            duration_ms: None,
            speak: true,
            voice: None,
            rate_wpm: None,
            pad_ms: None,
            hide_bar: false,
            interrupt: false,
            expected_scenario_revision: None,
            timeout_ms: None,
        }
    }

    pub fn should_speak(&self) -> bool {
        !self.text.trim().is_empty() && (self.speak || self.voice.is_some())
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        validate_scene_schema_version(self.schema_version)?;
        let trimmed = self.text.trim();
        if trimmed.is_empty() {
            if self.speak
                || self.voice.is_some()
                || self.rate_wpm.is_some()
                || self.pad_ms.is_some()
                || self.hide_bar
            {
                return Err(ProtocolError::InvalidInput(
                    "empty scene caption (clear) cannot set speak, voice, rate_wpm, pad_ms, or hide_bar"
                        .into(),
                ));
            }
            return Ok(());
        }
        validate_display_text(
            &self.text,
            "scene caption text",
            STAGE_MAX_CAPTION_CHARS,
            false,
        )?;
        if let Some(duration_ms) = self.duration_ms
            && !(LIVE_CAPTION_MIN_DURATION_MS..=LIVE_CAPTION_MAX_DURATION_MS).contains(&duration_ms)
        {
            return Err(ProtocolError::InvalidInput(format!(
                "scene caption duration_ms {duration_ms} out of range ({LIVE_CAPTION_MIN_DURATION_MS}..={LIVE_CAPTION_MAX_DURATION_MS})"
            )));
        }
        if let Some(voice) = &self.voice {
            validate_voice_name(voice, "scene caption voice")?;
        }
        if let Some(rate) = self.rate_wpm {
            if !self.should_speak() {
                return Err(ProtocolError::InvalidInput(
                    "scene caption rate_wpm requires speak=true or voice".into(),
                ));
            }
            if !(STAGE_NARRATION_MIN_WPM..=STAGE_NARRATION_MAX_WPM).contains(&rate) {
                return Err(ProtocolError::InvalidInput(format!(
                    "scene caption rate_wpm {rate} out of range ({STAGE_NARRATION_MIN_WPM}..={STAGE_NARRATION_MAX_WPM})"
                )));
            }
        }
        if let Some(pad) = self.pad_ms {
            if !self.should_speak() {
                return Err(ProtocolError::InvalidInput(
                    "scene caption pad_ms requires speak=true or voice".into(),
                ));
            }
            if pad > LIVE_SPEECH_MAX_PAD_MS {
                return Err(ProtocolError::InvalidInput(format!(
                    "scene caption pad_ms {pad} out of range (0..={LIVE_SPEECH_MAX_PAD_MS})"
                )));
            }
        }
        if self.hide_bar && !self.should_speak() {
            return Err(ProtocolError::InvalidInput(
                "scene caption hide_bar requires speak=true or voice".into(),
            ));
        }
        Ok(())
    }

    pub fn from_json(json: &str) -> Result<Self, ProtocolError> {
        let request: Self = serde_json::from_str(json)?;
        request.validate()?;
        Ok(request)
    }

    pub fn to_json(&self) -> Result<String, ProtocolError> {
        self.validate()?;
        Ok(serde_json::to_string(self)?)
    }
}

/// Result of showing, narrating, or clearing the live bottom caption bar.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneCaptionResult {
    pub schema_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    pub duration_ms: u32,
    pub spoken: bool,
    pub output_available: bool,
    pub state: SceneState,
}

impl SceneCaptionResult {
    pub fn from_json(json: &str) -> Result<Self, ProtocolError> {
        let result: Self = serde_json::from_str(json)?;
        validate_scene_schema_version(result.schema_version)?;
        validate_scene_schema_version(result.state.schema_version)?;
        Ok(result)
    }

    pub fn to_json(&self) -> Result<String, ProtocolError> {
        validate_scene_schema_version(self.schema_version)?;
        validate_scene_schema_version(self.state.schema_version)?;
        Ok(serde_json::to_string(self)?)
    }
}

fn default_live_camera_ease_seconds() -> f32 {
    STAGE_CAMERA_DEFAULT_EASE_SECONDS
}

/// Request to cut, pan, zoom, follow, or multi-target `fit` the live visual
/// stage camera on a running `engine-client` window.
///
/// Purely visual: never alters scenario physics, actor controls, or world scale.
/// Non-`wide` modes carry a bounded `ttl_ms` lease (default `30_000` ms) so a
/// disconnected director automatically eases back to native `wide` framing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneCameraRequest {
    pub schema_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<StageCameraMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<DirectorTarget>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub targets: Vec<DirectorTarget>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zoom: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub padding: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<[f32; 2]>,
    #[serde(default = "default_live_camera_ease_seconds")]
    pub ease_seconds: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttl_ms: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_scenario_revision: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

impl SceneCameraRequest {
    pub fn wide(ease_seconds: f32) -> Self {
        Self {
            schema_version: SCENE_STATE_SCHEMA_VERSION,
            mode: Some(StageCameraMode::Wide),
            target: None,
            targets: Vec::new(),
            zoom: None,
            padding: None,
            offset: None,
            ease_seconds,
            ttl_ms: None,
            expected_scenario_revision: None,
            timeout_ms: None,
        }
    }

    pub fn resolved_mode(&self) -> StageCameraMode {
        StageCameraMode::resolve(
            self.mode,
            self.target.is_some(),
            !self.targets.is_empty(),
            self.zoom.is_some(),
            self.offset.is_some(),
        )
    }

    pub fn validate(&self) -> Result<StageCameraMode, ProtocolError> {
        validate_scene_schema_version(self.schema_version)?;
        let resolved_mode = validate_camera_params(
            self.mode,
            self.target.as_ref(),
            &self.targets,
            self.zoom,
            self.padding,
            self.offset,
            self.ease_seconds,
            "scene camera: ",
        )?;
        if let Some(ttl) = self.ttl_ms {
            if resolved_mode == StageCameraMode::Wide {
                return Err(ProtocolError::InvalidInput(
                    "scene camera: mode \"wide\" does not accept `ttl_ms`".into(),
                ));
            }
            if !(LIVE_CAMERA_MIN_TTL_MS..=LIVE_CAMERA_MAX_TTL_MS).contains(&ttl) {
                return Err(ProtocolError::InvalidInput(format!(
                    "scene camera: ttl_ms {ttl} out of range ({LIVE_CAMERA_MIN_TTL_MS}..={LIVE_CAMERA_MAX_TTL_MS})"
                )));
            }
        }
        Ok(resolved_mode)
    }

    pub fn from_json(json: &str) -> Result<Self, ProtocolError> {
        let request: Self = serde_json::from_str(json)?;
        request.validate()?;
        Ok(request)
    }

    pub fn to_json(&self) -> Result<String, ProtocolError> {
        self.validate()?;
        Ok(serde_json::to_string(self)?)
    }
}

/// Result of a live `scene camera` request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneCameraResult {
    pub schema_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<StageSessionCameraSummary>,
    pub state: SceneState,
}

impl SceneCameraResult {
    pub fn from_json(json: &str) -> Result<Self, ProtocolError> {
        let result: Self = serde_json::from_str(json)?;
        validate_scene_schema_version(result.schema_version)?;
        validate_scene_schema_version(result.state.schema_version)?;
        Ok(result)
    }

    pub fn to_json(&self) -> Result<String, ProtocolError> {
        validate_scene_schema_version(self.schema_version)?;
        validate_scene_schema_version(self.state.schema_version)?;
        Ok(serde_json::to_string(self)?)
    }
}

/// Request to apply one or more instant [`StageBeat`] cues (`trigger`, `direct`,
/// `say`, `clear`, `brain`, `camera`, `parallel`) atomically on a single 60 Hz
/// host tick of a live running `engine-client`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneCueRequest {
    #[serde(default = "default_scene_schema_version")]
    pub schema_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beat: Option<StageBeat>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub beats: Vec<StageBeat>,
    /// Optional live camera TTL (ms, `500..=300_000`, default `30_000`) applied
    /// to non-`wide` `camera` beats in this cue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_ttl_ms: Option<u32>,
    /// Optional trailing silence gap (ms, `0..=5_000`) applied to voiced `say`
    /// and `caption` beats in this cue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speech_pad_ms: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_scenario_revision: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

fn default_scene_schema_version() -> u32 {
    SCENE_STATE_SCHEMA_VERSION
}

impl SceneCueRequest {
    pub fn from_beats(beats: Vec<StageBeat>) -> Self {
        Self {
            schema_version: SCENE_STATE_SCHEMA_VERSION,
            beat: None,
            beats,
            camera_ttl_ms: None,
            speech_pad_ms: None,
            expected_scenario_revision: None,
            timeout_ms: None,
        }
    }

    pub fn from_beat(beat: StageBeat) -> Self {
        Self {
            schema_version: SCENE_STATE_SCHEMA_VERSION,
            beat: Some(beat),
            beats: Vec::new(),
            camera_ttl_ms: None,
            speech_pad_ms: None,
            expected_scenario_revision: None,
            timeout_ms: None,
        }
    }

    /// Returns the flattened list of instant beats (expanding top-level
    /// `StageBeat::Parallel` groups in order).
    pub fn expanded_beats(&self) -> Vec<&StageBeat> {
        let mut out = Vec::new();
        for top in self.beat.iter().chain(self.beats.iter()) {
            if let StageBeat::Parallel { beats } = top {
                out.extend(beats.iter());
            } else {
                out.push(top);
            }
        }
        out
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        validate_scene_schema_version(self.schema_version)?;
        if let Some(ttl) = self.camera_ttl_ms
            && !(LIVE_CAMERA_MIN_TTL_MS..=LIVE_CAMERA_MAX_TTL_MS).contains(&ttl)
        {
            return Err(ProtocolError::InvalidInput(format!(
                "scene cue camera_ttl_ms {ttl} out of range ({LIVE_CAMERA_MIN_TTL_MS}..={LIVE_CAMERA_MAX_TTL_MS})"
            )));
        }
        if let Some(pad) = self.speech_pad_ms
            && pad > LIVE_SPEECH_MAX_PAD_MS
        {
            return Err(ProtocolError::InvalidInput(format!(
                "scene cue speech_pad_ms {pad} out of range (0..={LIVE_SPEECH_MAX_PAD_MS})"
            )));
        }
        if self.beat.is_some() && !self.beats.is_empty() {
            return Err(ProtocolError::InvalidInput(
                "scene cue accepts either `beat` or `beats`, not both".into(),
            ));
        }
        if self.beat.is_none() && self.beats.is_empty() {
            return Err(ProtocolError::InvalidInput(
                "scene cue requires `beat` or a non-empty `beats` array".into(),
            ));
        }
        let mut total_beats = 0usize;
        let mut total_sfx = 0usize;
        let mut declared_leases: BTreeSet<String> = BTreeSet::new();
        for (idx, beat) in self.beat.iter().chain(self.beats.iter()).enumerate() {
            validate_live_cue_beat(
                beat,
                idx,
                false,
                &mut total_beats,
                &mut total_sfx,
                &mut declared_leases,
            )?;
        }
        Ok(())
    }

    pub fn from_json(json: &str) -> Result<Self, ProtocolError> {
        let request: Self = serde_json::from_str(json)?;
        request.validate()?;
        Ok(request)
    }

    pub fn to_json(&self) -> Result<String, ProtocolError> {
        self.validate()?;
        Ok(serde_json::to_string(self)?)
    }
}

fn validate_live_cue_beat(
    beat: &StageBeat,
    index: usize,
    in_parallel: bool,
    total_beats: &mut usize,
    total_sfx: &mut usize,
    declared_leases: &mut BTreeSet<String>,
) -> Result<(), ProtocolError> {
    if !matches!(beat, StageBeat::Parallel { .. }) {
        *total_beats += 1;
        if *total_beats > LIVE_CUE_MAX_BEATS {
            return Err(ProtocolError::InvalidInput(format!(
                "scene cue exceeds maximum of {LIVE_CUE_MAX_BEATS} beats"
            )));
        }
    }
    if matches!(beat, StageBeat::Sfx { .. }) {
        *total_sfx += 1;
        if *total_sfx > LIVE_CUE_MAX_SFX {
            return Err(ProtocolError::InvalidInput(format!(
                "scene cue exceeds maximum of {LIVE_CUE_MAX_SFX} sfx beats"
            )));
        }
    }
    match beat {
        StageBeat::Trigger {
            event,
            crow_count,
            flat_stage,
            entry_side,
        } => {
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
            if (flat_stage.is_some() || entry_side.is_some()) && *event != ClockEventKind::Duck {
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
            Ok(())
        }
        StageBeat::Direct {
            actor,
            goal,
            save_lease_as,
        } => {
            if actor.trim().is_empty() {
                return Err(ProtocolError::InvalidInput(format!(
                    "beat {index}: direct actor must not be empty"
                )));
            }
            goal.validate()?;
            if let Some(alias) = save_lease_as {
                validate_alias(alias, index)?;
                if !declared_leases.insert(alias.clone()) {
                    return Err(ProtocolError::InvalidInput(format!(
                        "beat {index}: duplicate save_lease_as alias {alias:?}"
                    )));
                }
            }
            Ok(())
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
            if actor.trim().is_empty() {
                return Err(ProtocolError::InvalidInput(format!(
                    "beat {index}: say actor must not be empty"
                )));
            }
            if *wait || hold_seconds.is_some() {
                return Err(ProtocolError::InvalidInput(format!(
                    "beat {index}: live scene cue does not block on say; omit `wait`/`hold_seconds` and synchronize via `scene wait`"
                )));
            }
            if text.contains('\0') {
                return Err(ProtocolError::InvalidInput(format!(
                    "beat {index}: say text must not contain NUL characters"
                )));
            }
            let trimmed = text.trim();
            if trimmed.chars().count() > SPEECH_MAX_CHARS {
                return Err(ProtocolError::InvalidInput(format!(
                    "beat {index}: say text exceeds {SPEECH_MAX_CHARS} characters"
                )));
            }
            if trimmed.is_empty() {
                if voice.is_some() || rate_wpm.is_some() {
                    return Err(ProtocolError::InvalidInput(format!(
                        "beat {index}: empty say beat (bubble clear) cannot set voice or rate_wpm"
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
                        "beat {index}: say rate_wpm requires voice"
                    )));
                }
                if !(STAGE_NARRATION_MIN_WPM..=STAGE_NARRATION_MAX_WPM).contains(rate) {
                    return Err(ProtocolError::InvalidInput(format!(
                        "beat {index}: say rate_wpm {rate} out of range ({STAGE_NARRATION_MIN_WPM}..={STAGE_NARRATION_MAX_WPM})"
                    )));
                }
            }
            Ok(())
        }
        StageBeat::Sfx {
            sound: _,
            volume,
            pitch,
            wait,
        } => {
            if *wait {
                return Err(ProtocolError::InvalidInput(format!(
                    "beat {index}: live scene cue does not block on sfx; omit `wait`"
                )));
            }
            if !volume.is_finite()
                || !(STAGE_SFX_MIN_VOLUME..=STAGE_SFX_MAX_VOLUME).contains(volume)
            {
                return Err(ProtocolError::InvalidInput(format!(
                    "beat {index}: sfx volume {volume} out of range ({STAGE_SFX_MIN_VOLUME}..={STAGE_SFX_MAX_VOLUME})"
                )));
            }
            if !pitch.is_finite() || !(STAGE_SFX_MIN_PITCH..=STAGE_SFX_MAX_PITCH).contains(pitch) {
                return Err(ProtocolError::InvalidInput(format!(
                    "beat {index}: sfx pitch {pitch} out of range ({STAGE_SFX_MIN_PITCH}..={STAGE_SFX_MAX_PITCH})"
                )));
            }
            Ok(())
        }
        StageBeat::Caption {
            text,
            voice,
            rate_wpm,
            wait,
            hold_seconds,
        } => {
            if in_parallel {
                return Err(ProtocolError::InvalidInput(format!(
                    "beat {index}: caption beat is not allowed inside parallel"
                )));
            }
            if *wait {
                return Err(ProtocolError::InvalidInput(format!(
                    "beat {index}: live scene cue does not block on caption; set wait=false (or use `scene caption`) and synchronize via `scene wait --speech-idle`"
                )));
            }
            validate_display_text(
                text,
                &format!("beat {index}: caption.text"),
                STAGE_MAX_CAPTION_CHARS,
                false,
            )?;
            if let Some(voice_name) = voice {
                validate_voice_name(voice_name, &format!("beat {index}: caption.voice"))?;
            }
            if let Some(rate) = rate_wpm
                && !(STAGE_NARRATION_MIN_WPM..=STAGE_NARRATION_MAX_WPM).contains(rate)
            {
                return Err(ProtocolError::InvalidInput(format!(
                    "beat {index}: caption.rate_wpm {rate} out of range ({STAGE_NARRATION_MIN_WPM}..={STAGE_NARRATION_MAX_WPM})"
                )));
            }
            if let Some(hold) = hold_seconds {
                let min_s = LIVE_CAPTION_MIN_DURATION_MS as f32 / 1000.0;
                let max_s = LIVE_CAPTION_MAX_DURATION_MS as f32 / 1000.0;
                if !hold.is_finite() || !(min_s..=max_s).contains(hold) {
                    return Err(ProtocolError::InvalidInput(format!(
                        "beat {index}: caption.hold_seconds {hold} out of range ({min_s}..={max_s})"
                    )));
                }
            }
            Ok(())
        }
        StageBeat::Clear { actor } => {
            if let Some(actor) = actor
                && actor.trim().is_empty()
            {
                return Err(ProtocolError::InvalidInput(format!(
                    "beat {index}: clear actor must not be empty when supplied"
                )));
            }
            Ok(())
        }
        StageBeat::Brain { actor, brain } => {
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
            Ok(())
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
            Ok(())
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
            let mut sfx_sounds: BTreeSet<StageSfxKind> = BTreeSet::new();
            let mut camera_count = 0usize;
            for sub in beats {
                validate_live_cue_beat(sub, index, true, total_beats, total_sfx, declared_leases)?;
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
                            Some(target) => lease_actors.iter().any(|existing| match existing {
                                None => true,
                                Some(other) => actors_overlap(other, target),
                            }),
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
                        let clear_conflict = clear_actors.iter().any(|existing| match existing {
                            None => true,
                            Some(other) => actors_overlap(other, actor),
                        });
                        if clear_conflict
                            || say_actors.iter().any(|other| actors_overlap(other, actor))
                        {
                            return Err(ProtocolError::InvalidInput(format!(
                                "beat {index}: conflicting say mutations for actor {actor:?} inside parallel"
                            )));
                        }
                        if voice.is_some() {
                            voiced_say_count += 1;
                            if voiced_say_count > 1 {
                                return Err(ProtocolError::InvalidInput(format!(
                                    "beat {index}: at most one voiced say beat is allowed inside parallel; serialize turns with sequential beats"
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
                                "beat {index}: conflicting brain swaps for actor {actor:?} inside parallel"
                            )));
                        }
                        brain_actors.push(actor);
                    }
                    StageBeat::Trigger { event, .. } => {
                        if !trigger_events.insert(event.as_str()) {
                            return Err(ProtocolError::InvalidInput(format!(
                                "beat {index}: duplicate trigger {:?} inside parallel",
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
                                "beat {index}: duplicate sfx {:?} inside parallel",
                                sound.as_str()
                            )));
                        }
                        if sfx_sounds.len() > STAGE_SFX_MAX_IN_PARALLEL {
                            return Err(ProtocolError::InvalidInput(format!(
                                "beat {index}: at most {STAGE_SFX_MAX_IN_PARALLEL} sfx beats are allowed inside parallel"
                            )));
                        }
                    }
                    _ => {}
                }
            }
            Ok(())
        }
        StageBeat::Wait { .. } | StageBeat::Hold { .. } => {
            Err(ProtocolError::InvalidInput(format!(
                "beat {index}: live scene cue does not support blocking `{}` beats; synchronize externally with `scene wait`",
                beat.kind_name()
            )))
        }
    }
}

/// Result of an atomic live `scene cue` bundle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneCueResult {
    pub schema_version: u32,
    pub applied_beats: usize,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub leases: BTreeMap<String, StageLeaseBinding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<StageSessionCameraSummary>,
    pub state: SceneState,
}

impl SceneCueResult {
    pub fn from_json(json: &str) -> Result<Self, ProtocolError> {
        let result: Self = serde_json::from_str(json)?;
        validate_scene_schema_version(result.schema_version)?;
        validate_scene_schema_version(result.state.schema_version)?;
        Ok(result)
    }

    pub fn to_json(&self) -> Result<String, ProtocolError> {
        validate_scene_schema_version(self.schema_version)?;
        validate_scene_schema_version(self.state.schema_version)?;
        Ok(serde_json::to_string(self)?)
    }
}

/// Wait condition evaluated client-side against polled [`SceneState`] snapshots.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SceneStatePredicate {
    pub scenario_revision: Option<u64>,
    pub scenario: Option<String>,
    pub actor: Option<String>,
    pub posture: Option<String>,
    pub controller: Option<SceneActorController>,
    pub brain: Option<String>,
    pub event_kind: Option<String>,
    pub event_idle: bool,
    pub speech_idle: bool,
    pub planet_owner: Option<(usize, Option<usize>)>,
    pub match_over: Option<bool>,
    pub lease_id: Option<u64>,
    pub lease_status: Option<String>,
    pub tick_after: Option<u64>,
}

impl SceneStatePredicate {
    pub fn is_empty(&self) -> bool {
        self.scenario.is_none()
            && self.actor.is_none()
            && self.posture.is_none()
            && self.controller.is_none()
            && self.brain.is_none()
            && self.event_kind.is_none()
            && !self.event_idle
            && !self.speech_idle
            && self.planet_owner.is_none()
            && self.match_over.is_none()
            && self.lease_id.is_none()
            && self.lease_status.is_none()
            && self.tick_after.is_none()
    }

    pub fn matches(&self, state: &SceneState) -> bool {
        if let Some(revision) = self.scenario_revision
            && state.scenario_revision != revision
        {
            return false;
        }
        if let Some(scenario) = &self.scenario
            && state.scenario != *scenario
        {
            return false;
        }
        if let Some(tick_after) = self.tick_after
            && state.tick <= tick_after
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
        if self.speech_idle {
            let is_idle = state
                .audio
                .as_ref()
                .is_none_or(|audio| audio.queued_speech == 0 && audio.active_speaker.is_none());
            if !is_idle {
                return false;
            }
        }
        if let Some((planet_id, expected_owner)) = self.planet_owner {
            let matched = state.spacewars.as_ref().is_some_and(|sw| {
                sw.planets
                    .iter()
                    .any(|planet| planet.id == planet_id && planet.owner == expected_owner)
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

        let needs_actor = self.actor.is_some()
            || self.posture.is_some()
            || self.controller.is_some()
            || self.brain.is_some()
            || self.lease_id.is_some()
            || self.lease_status.is_some();
        if needs_actor {
            let live_matches = state.actors.iter().any(|actor| {
                self.actor
                    .as_deref()
                    .is_none_or(|pattern| actor_id_matches(&actor.id, pattern))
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
                    && self.lease_id.is_none_or(|id| {
                        actor
                            .lease
                            .as_ref()
                            .is_some_and(|lease| lease.lease_id == id)
                    })
                    && self.lease_status.as_deref().is_none_or(|status| {
                        actor
                            .lease
                            .as_ref()
                            .is_some_and(|lease| lease.status == status)
                    })
            });
            let completed_matches = !live_matches
                && self.lease_id.is_some()
                && self.posture.is_none()
                && self.controller.is_none()
                && self.brain.is_none()
                && state.completed_leases.iter().any(|lease| {
                    self.actor
                        .as_deref()
                        .is_none_or(|pattern| actor_id_matches(&lease.actor, pattern))
                        && self.lease_id.is_none_or(|id| lease.lease_id == id)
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
        if let Some(scenario) = &self.scenario {
            parts.push(format!("scenario={scenario}"));
        }
        if let Some(actor) = &self.actor {
            parts.push(format!("actor={actor}"));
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
        if let Some(event_kind) = &self.event_kind {
            parts.push(format!("event={event_kind}"));
        }
        if self.event_idle {
            parts.push("event-idle".into());
        }
        if self.speech_idle {
            parts.push("speech-idle".into());
        }
        if let Some((planet_id, owner)) = self.planet_owner {
            match owner {
                Some(seat) => parts.push(format!("planet={planet_id}:seat-{seat}")),
                None => parts.push(format!("planet={planet_id}:neutral")),
            }
        }
        if let Some(match_over) = self.match_over {
            parts.push(format!("match-over={match_over}"));
        }
        if let Some(lease_id) = self.lease_id {
            parts.push(format!("lease-id={lease_id}"));
        }
        if let Some(lease_status) = &self.lease_status {
            parts.push(format!("lease-status={lease_status}"));
        }
        if let Some(tick_after) = self.tick_after {
            parts.push(format!("tick>{tick_after}"));
        }
        if parts.is_empty() {
            "any scene state".into()
        } else {
            parts.join(", ")
        }
    }
}

pub fn actor_id_matches(actor_id: &str, pattern: &str) -> bool {
    let pattern = pattern.trim();
    if pattern.is_empty() {
        return false;
    }
    actor_id == pattern
        || actor_id
            .strip_prefix(pattern)
            .is_some_and(|rest| rest.starts_with(':'))
}

fn map_scene_mutation_timeout_error(
    error: ControlClientError,
    action: &str,
    target: &str,
) -> ControlClientError {
    match error {
        ControlClientError::DeadlineElapsed => {
            ControlClientError::Failure(Box::new(ControlFailure::new(
                ControlFailureCode::Timeout,
                format!(
                    "Timed out waiting for scene {action} on {target}; inspect `scene state` to confirm whether it applied"
                ),
                None,
            )))
        }
        ControlClientError::Io(ref io_err)
            if matches!(
                io_err.kind(),
                std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
            ) =>
        {
            ControlClientError::Failure(Box::new(ControlFailure::new(
                ControlFailureCode::Timeout,
                format!(
                    "Timed out waiting for scene {action} on {target}; inspect `scene state` to confirm whether it applied"
                ),
                None,
            )))
        }
        other => other,
    }
}

fn cap_wire_timeout_ms(explicit: Option<u64>, deadline: Instant) -> u64 {
    let remaining_ms = deadline
        .saturating_duration_since(Instant::now())
        .as_millis()
        .min(u128::from(u64::MAX)) as u64;
    let remaining_ms = remaining_ms.max(1);
    explicit.map_or(remaining_ms, |ms| ms.max(1).min(remaining_ms))
}

impl ControlClient {
    pub fn scene_state(&self) -> Result<SceneState, ControlClientError> {
        Ok(SceneState::from_json(
            &self.request(&format!("{SCENE_STATE_COMMAND}\n"))?,
        )?)
    }

    pub fn scene_state_before(&self, deadline: Instant) -> Result<SceneState, ControlClientError> {
        Ok(SceneState::from_json(&self.request_before(
            &format!("{SCENE_STATE_COMMAND}\n"),
            deadline,
        )?)?)
    }

    pub fn scene_brain(
        &self,
        request: &SceneBrainRequest,
    ) -> Result<SceneBrainResult, ControlClientError> {
        let payload = request.to_json()?;
        Ok(SceneBrainResult::from_json(&self.request(&format!(
            "{SCENE_BRAIN_COMMAND}\n{payload}\n"
        ))?)?)
    }

    pub fn scene_brain_before(
        &self,
        request: &SceneBrainRequest,
        deadline: Instant,
    ) -> Result<SceneBrainResult, ControlClientError> {
        let mut wire = request.clone();
        wire.timeout_ms = Some(cap_wire_timeout_ms(wire.timeout_ms, deadline));
        let payload = wire.to_json()?;
        let response = self
            .request_before(&format!("{SCENE_BRAIN_COMMAND}\n{payload}\n"), deadline)
            .map_err(|error| map_scene_mutation_timeout_error(error, "brain swap", &wire.actor))?;
        Ok(SceneBrainResult::from_json(&response)?)
    }

    pub fn scene_direct(
        &self,
        request: &SceneDirectRequest,
    ) -> Result<SceneDirectResult, ControlClientError> {
        let payload = request.to_json()?;
        Ok(SceneDirectResult::from_json(&self.request(&format!(
            "{SCENE_DIRECT_COMMAND}\n{payload}\n"
        ))?)?)
    }

    pub fn scene_direct_before(
        &self,
        request: &SceneDirectRequest,
        deadline: Instant,
    ) -> Result<SceneDirectResult, ControlClientError> {
        let mut wire = request.clone();
        wire.timeout_ms = Some(cap_wire_timeout_ms(wire.timeout_ms, deadline));
        let payload = wire.to_json()?;
        let response = self
            .request_before(&format!("{SCENE_DIRECT_COMMAND}\n{payload}\n"), deadline)
            .map_err(|error| map_scene_mutation_timeout_error(error, "direct", &wire.actor))?;
        Ok(SceneDirectResult::from_json(&response)?)
    }

    pub fn scene_clear(
        &self,
        request: &SceneClearRequest,
    ) -> Result<SceneClearResult, ControlClientError> {
        let payload = request.to_json()?;
        Ok(SceneClearResult::from_json(&self.request(&format!(
            "{SCENE_CLEAR_COMMAND}\n{payload}\n"
        ))?)?)
    }

    pub fn scene_clear_before(
        &self,
        request: &SceneClearRequest,
        deadline: Instant,
    ) -> Result<SceneClearResult, ControlClientError> {
        let mut wire = request.clone();
        wire.timeout_ms = Some(cap_wire_timeout_ms(wire.timeout_ms, deadline));
        let payload = wire.to_json()?;
        let label = wire.actor.as_deref().unwrap_or("all");
        let response = self
            .request_before(&format!("{SCENE_CLEAR_COMMAND}\n{payload}\n"), deadline)
            .map_err(|error| map_scene_mutation_timeout_error(error, "clear", label))?;
        Ok(SceneClearResult::from_json(&response)?)
    }

    pub fn scene_say(
        &self,
        request: &SceneSayRequest,
    ) -> Result<SceneSayResult, ControlClientError> {
        let payload = request.to_json()?;
        Ok(SceneSayResult::from_json(
            &self.request(&format!("{SCENE_SAY_COMMAND}\n{payload}\n"))?,
        )?)
    }

    pub fn scene_say_before(
        &self,
        request: &SceneSayRequest,
        deadline: Instant,
    ) -> Result<SceneSayResult, ControlClientError> {
        let mut wire = request.clone();
        wire.timeout_ms = Some(cap_wire_timeout_ms(wire.timeout_ms, deadline));
        let payload = wire.to_json()?;
        let response = self
            .request_before(&format!("{SCENE_SAY_COMMAND}\n{payload}\n"), deadline)
            .map_err(|error| map_scene_mutation_timeout_error(error, "say", &wire.actor))?;
        Ok(SceneSayResult::from_json(&response)?)
    }

    pub fn scene_camera(
        &self,
        request: &SceneCameraRequest,
    ) -> Result<SceneCameraResult, ControlClientError> {
        let payload = request.to_json()?;
        Ok(SceneCameraResult::from_json(&self.request(&format!(
            "{SCENE_CAMERA_COMMAND}\n{payload}\n"
        ))?)?)
    }

    pub fn scene_camera_before(
        &self,
        request: &SceneCameraRequest,
        deadline: Instant,
    ) -> Result<SceneCameraResult, ControlClientError> {
        let mut wire = request.clone();
        wire.timeout_ms = Some(cap_wire_timeout_ms(wire.timeout_ms, deadline));
        let payload = wire.to_json()?;
        let mode_label = wire.resolved_mode().as_str();
        let response = self
            .request_before(&format!("{SCENE_CAMERA_COMMAND}\n{payload}\n"), deadline)
            .map_err(|error| map_scene_mutation_timeout_error(error, "camera", mode_label))?;
        Ok(SceneCameraResult::from_json(&response)?)
    }

    pub fn scene_cue(
        &self,
        request: &SceneCueRequest,
    ) -> Result<SceneCueResult, ControlClientError> {
        let payload = request.to_json()?;
        Ok(SceneCueResult::from_json(
            &self.request(&format!("{SCENE_CUE_COMMAND}\n{payload}\n"))?,
        )?)
    }

    pub fn scene_cue_before(
        &self,
        request: &SceneCueRequest,
        deadline: Instant,
    ) -> Result<SceneCueResult, ControlClientError> {
        let mut wire = request.clone();
        wire.timeout_ms = Some(cap_wire_timeout_ms(wire.timeout_ms, deadline));
        let payload = wire.to_json()?;
        let response = self
            .request_before(&format!("{SCENE_CUE_COMMAND}\n{payload}\n"), deadline)
            .map_err(|error| map_scene_mutation_timeout_error(error, "cue", "bundle"))?;
        Ok(SceneCueResult::from_json(&response)?)
    }

    pub fn scene_sfx(
        &self,
        request: &SceneSfxRequest,
    ) -> Result<SceneSfxResult, ControlClientError> {
        let payload = request.to_json()?;
        Ok(SceneSfxResult::from_json(
            &self.request(&format!("{SCENE_SFX_COMMAND}\n{payload}\n"))?,
        )?)
    }

    pub fn scene_sfx_before(
        &self,
        request: &SceneSfxRequest,
        deadline: Instant,
    ) -> Result<SceneSfxResult, ControlClientError> {
        let mut wire = request.clone();
        wire.timeout_ms = Some(cap_wire_timeout_ms(wire.timeout_ms, deadline));
        let payload = wire.to_json()?;
        let sound_label = wire.sound.as_str();
        let response = self
            .request_before(&format!("{SCENE_SFX_COMMAND}\n{payload}\n"), deadline)
            .map_err(|error| map_scene_mutation_timeout_error(error, "sfx", sound_label))?;
        Ok(SceneSfxResult::from_json(&response)?)
    }

    pub fn scene_caption(
        &self,
        request: &SceneCaptionRequest,
    ) -> Result<SceneCaptionResult, ControlClientError> {
        let payload = request.to_json()?;
        Ok(SceneCaptionResult::from_json(&self.request(&format!(
            "{SCENE_CAPTION_COMMAND}\n{payload}\n"
        ))?)?)
    }

    pub fn scene_caption_before(
        &self,
        request: &SceneCaptionRequest,
        deadline: Instant,
    ) -> Result<SceneCaptionResult, ControlClientError> {
        let mut wire = request.clone();
        wire.timeout_ms = Some(cap_wire_timeout_ms(wire.timeout_ms, deadline));
        let payload = wire.to_json()?;
        let response = self
            .request_before(&format!("{SCENE_CAPTION_COMMAND}\n{payload}\n"), deadline)
            .map_err(|error| map_scene_mutation_timeout_error(error, "caption", "narrator"))?;
        Ok(SceneCaptionResult::from_json(&response)?)
    }

    pub fn wait_for_scene_state(
        &self,
        predicate: &SceneStatePredicate,
        timeout: Duration,
    ) -> Result<SceneState, ControlClientError> {
        wait_for_scene_state_with(
            predicate,
            timeout,
            Instant::now,
            |deadline| self.scene_state_before(deadline),
            std::thread::sleep,
        )
    }
}

fn wait_for_scene_state_with(
    predicate: &SceneStatePredicate,
    timeout: Duration,
    mut now: impl FnMut() -> Instant,
    mut request: impl FnMut(Instant) -> Result<SceneState, ControlClientError>,
    mut sleep: impl FnMut(Duration),
) -> Result<SceneState, ControlClientError> {
    let Some(deadline) = now().checked_add(timeout) else {
        return Err(ControlClientError::Failure(Box::new(ControlFailure::new(
            ControlFailureCode::Timeout,
            "Scene wait timeout is too large",
            None,
        ))));
    };
    let mut last: Option<SceneState> = None;
    loop {
        match request(deadline) {
            Ok(state)
                if predicate
                    .scenario_revision
                    .is_some_and(|expected| state.scenario_revision != expected) =>
            {
                return Err(ControlClientError::Failure(Box::new(ControlFailure::new(
                    ControlFailureCode::StaleRevision,
                    format!(
                        "Scenario instance changed from {} to {} while waiting",
                        predicate.scenario_revision.unwrap_or_default(),
                        state.scenario_revision
                    ),
                    None,
                ))));
            }
            Ok(state) if predicate.matches(&state) => return Ok(state),
            Ok(state) => last = Some(state),
            Err(ControlClientError::DeadlineElapsed) => break,
            Err(ControlClientError::Io(error))
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                ) =>
            {
                break;
            }
            Err(error) => return Err(error),
        }
        let remaining = deadline.saturating_duration_since(now());
        if remaining.is_zero() {
            break;
        }
        sleep(POLL_INTERVAL.min(remaining));
    }

    let detail = match last {
        Some(state) => format!(
            "Timed out waiting for scene ({}); last scenario={} rev={} tick={} actors={}",
            predicate.description(),
            state.scenario,
            state.scenario_revision,
            state.tick,
            state.actors.len()
        ),
        None => format!("Timed out waiting for scene ({})", predicate.description()),
    };
    Err(ControlClientError::Failure(Box::new(ControlFailure::new(
        ControlFailureCode::Timeout,
        detail,
        None,
    ))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn sample_clock_scene() -> SceneState {
        SceneState {
            schema_version: SCENE_STATE_SCHEMA_VERSION,
            scenario: "clock".into(),
            scenario_revision: 4,
            tick: 120,
            paused: false,
            game_over: false,
            camera: None,
            audio: None,
            clock: Some(SceneClockSummary {
                time_label: Some("12:34:56".into()),
                theme: "normal".into(),
                lifecycle: "active".into(),
                event_kind: Some("duck".into()),
                phase: Some("running".into()),
                arena_bounds: [-70.0, -40.0, 70.0, 40.0],
                floor_y: Some(-40.0),
                duck_exit_side: Some("right".into()),
                digit_perches: Some(vec![Some([-48.0, 17.6]), None, None, None]),
                digits: vec![SceneClockDigit {
                    slot: 0,
                    value: Some(1),
                    bounds: [-60.0, -18.0, -36.0, 18.0],
                }],
                active_visitors: vec!["duck".into(), "crow".into()],
                configured_brains: SceneClockBrainConfig {
                    duck: "duck-champion".into(),
                    crow: "mix".into(),
                    tank: "scripted".into(),
                },
            }),
            spacewars: None,
            actors: vec![
                SceneActor {
                    id: "clock.duck".into(),
                    kind: SceneActorKind::Duck,
                    seat: None,
                    pos: [12.5, -36.0],
                    vel: [4.0, 0.0],
                    posture: "grounded".into(),
                    health: None,
                    energy: Some(0.95),
                    controller: SceneActorController::C3,
                    brain: Some("duck-champion".into()),
                    facing: Some("right".into()),
                    saying: None,
                    detail: None,
                    current_goal: Some(SceneGoalSummary {
                        kind: "navigate".into(),
                        pos: Some([64.0, -36.0]),
                        label: None,
                    }),
                    lease: Some(SceneLeaseStatus {
                        lease_id: 7,
                        directive: "go_to".into(),
                        target: "point(64.0,-36.0)".into(),
                        status: "active".into(),
                        remaining_ms: 4500,
                    }),
                },
                SceneActor {
                    id: "clock.crow:0".into(),
                    kind: SceneActorKind::Crow,
                    seat: None,
                    pos: [-10.0, 22.0],
                    vel: [0.0, 0.0],
                    posture: "perched".into(),
                    health: None,
                    energy: Some(1.0),
                    controller: SceneActorController::Scripted,
                    brain: Some("scripted".into()),
                    facing: Some("left".into()),
                    saying: None,
                    detail: None,
                    current_goal: None,
                    lease: None,
                },
            ],
            completed_leases: Vec::new(),
        }
    }

    fn sample_spacewars_scene() -> SceneState {
        SceneState {
            schema_version: SCENE_STATE_SCHEMA_VERSION,
            scenario: "spacewars".into(),
            scenario_revision: 9,
            tick: 600,
            paused: false,
            game_over: false,
            camera: None,
            audio: None,
            clock: None,
            spacewars: Some(SceneSpacewarsSummary {
                planets: vec![
                    ScenePlanetSummary {
                        id: 0,
                        pos: [200.0, 100.0],
                        vel: [0.0, 2.5],
                        radius: 60.0,
                        owner: Some(0),
                        flag_pos: Some([200.0, 160.0]),
                    },
                    ScenePlanetSummary {
                        id: 1,
                        pos: [-200.0, -50.0],
                        vel: [0.0, -2.5],
                        radius: 55.0,
                        owner: None,
                        flag_pos: None,
                    },
                ],
                scores: vec![
                    SceneSeatScore {
                        seat: 0,
                        side: 0,
                        owned_planets: 1,
                        alive: true,
                    },
                    SceneSeatScore {
                        seat: 1,
                        side: 1,
                        owned_planets: 0,
                        alive: true,
                    },
                ],
                match_over: false,
                winner: None,
            }),
            actors: vec![SceneActor {
                id: "spacewars.ship:0".into(),
                kind: SceneActorKind::Ship,
                seat: Some(0),
                pos: [200.0, 168.0],
                vel: [0.0, 2.5],
                posture: "landed".into(),
                health: Some(1.0),
                energy: None,
                controller: SceneActorController::Human,
                brain: None,
                facing: None,
                saying: None,
                detail: None,
                current_goal: None,
                lease: None,
            }],
            completed_leases: Vec::new(),
        }
    }

    #[test]
    fn scene_state_and_brain_messages_round_trip_and_validate_schema() {
        let state = sample_clock_scene();
        let json = state.to_json().unwrap();
        assert!(
            json.len() < 2048,
            "compact scene JSON should stay LLM-sized, got {} bytes",
            json.len()
        );
        assert_eq!(SceneState::from_json(&json).unwrap(), state);

        let bad_schema = json.replacen("\"schema_version\":1", "\"schema_version\":99", 1);
        assert!(matches!(
            SceneState::from_json(&bad_schema),
            Err(ProtocolError::UnsupportedSchemaVersion {
                found: 99,
                supported: 1
            })
        ));

        let mut req = SceneBrainRequest::new("clock.duck", "duck-champion");
        req.expected_scenario_revision = Some(4);
        let req_json = req.to_json().unwrap();
        assert_eq!(SceneBrainRequest::from_json(&req_json).unwrap(), req);

        let empty_actor = SceneBrainRequest::new("   ", "scripted").to_json().unwrap();
        assert!(SceneBrainRequest::from_json(&empty_actor).is_err());

        let result = SceneBrainResult {
            schema_version: SCENE_STATE_SCHEMA_VERSION,
            actor: "clock.duck".into(),
            controller: SceneActorController::C3,
            brain: Some("duck-champion".into()),
            note: Some("swapped live".into()),
            state,
        };
        let res_json = result.to_json().unwrap();
        assert_eq!(SceneBrainResult::from_json(&res_json).unwrap(), result);
    }

    #[test]
    fn predicate_matches_clock_spacewars_prefix_and_lease_fields() {
        let clock = sample_clock_scene();
        assert!(
            SceneStatePredicate {
                actor: Some("clock.duck".into()),
                posture: Some("grounded".into()),
                controller: Some(SceneActorController::C3),
                brain: Some("duck-champion".into()),
                lease_status: Some("active".into()),
                event_kind: Some("duck".into()),
                tick_after: Some(100),
                ..Default::default()
            }
            .matches(&clock)
        );
        // Prefix actor match (`clock.crow` matches `clock.crow:0`).
        assert!(
            SceneStatePredicate {
                actor: Some("clock.crow".into()),
                posture: Some("perched".into()),
                ..Default::default()
            }
            .matches(&clock)
        );
        assert!(
            !SceneStatePredicate {
                event_idle: true,
                ..Default::default()
            }
            .matches(&clock)
        );
        // Overlapping independent visitor (`crow`) matches `--event crow` even
        // while timed `event_kind` is something else, and `--match-over` does
        // not match outside Spacewars.
        let mut overlapping = clock.clone();
        overlapping.clock.as_mut().unwrap().event_kind = Some("rain".into());
        assert!(
            SceneStatePredicate {
                event_kind: Some("duck".into()),
                ..Default::default()
            }
            .matches(&overlapping)
        );
        assert!(
            SceneStatePredicate {
                event_kind: Some("crow".into()),
                ..Default::default()
            }
            .matches(&overlapping)
        );
        assert!(
            !SceneStatePredicate {
                match_over: Some(false),
                ..Default::default()
            }
            .matches(&clock)
        );
        // Deadline/WouldBlock errors from `scene_brain_before` become structured timeouts.
        let timeout_err = map_scene_mutation_timeout_error(
            ControlClientError::Io(std::io::Error::from(std::io::ErrorKind::WouldBlock)),
            "brain swap",
            "spacewars.ship:0",
        );
        assert_eq!(
            timeout_err.failure().map(|f| f.code),
            Some(ControlFailureCode::Timeout)
        );

        // DirectorGoal / DirectorTarget parsing, formatting, validation, and wire round-trip.
        assert_eq!(
            DirectorTarget::parse("point(12.5,-30.25)").unwrap(),
            DirectorTarget::Point {
                pos: [12.5, -30.25]
            }
        );
        assert_eq!(
            DirectorTarget::parse("12.5,-30.25").unwrap(),
            DirectorTarget::Point {
                pos: [12.5, -30.25]
            }
        );
        assert_eq!(
            DirectorTarget::parse("actor(spacewars.ship:1)").unwrap(),
            DirectorTarget::Actor {
                id: "spacewars.ship:1".into()
            }
        );
        assert_eq!(
            DirectorTarget::parse("planet(nearest_unowned)").unwrap(),
            DirectorTarget::NearestUnownedPlanet
        );
        assert_eq!(
            DirectorTarget::parse("digit(2)").unwrap(),
            DirectorTarget::Digit { slot: 2 }
        );
        assert!(DirectorTarget::parse("digit(4)").is_err());
        assert_eq!(
            DirectorTarget::parse("exit(left)").unwrap(),
            DirectorTarget::Exit {
                side: DirectorExitSide::Left
            }
        );
        assert_eq!(
            DirectorTarget::parse("self").unwrap(),
            DirectorTarget::SelfPos
        );
        assert_eq!(
            DirectorDirective::parse("land-on").unwrap(),
            DirectorDirective::LandOn
        );
        assert_eq!(
            DirectorDirective::parse("board_ship").unwrap(),
            DirectorDirective::BoardShip
        );

        let mut goal = DirectorGoal::new(
            DirectorDirective::LandOn,
            DirectorTarget::Planet { id: 1 },
            8_000,
        );
        goal.weapons_free = Some(false);
        goal.arrival_radius = Some(6.0);
        let direct_req = SceneDirectRequest::new("spacewars.ship:0", goal);
        let direct_json = direct_req.to_json().unwrap();
        assert_eq!(
            SceneDirectRequest::from_json(&direct_json).unwrap(),
            direct_req
        );

        let bad_ttl = SceneDirectRequest::new(
            "spacewars.ship:0",
            DirectorGoal::new(DirectorDirective::Hold, DirectorTarget::SelfPos, 10),
        );
        assert!(bad_ttl.to_json().is_err());

        let clear_req = SceneClearRequest::new(None);
        assert_eq!(
            SceneClearRequest::from_json(&clear_req.to_json().unwrap()).unwrap(),
            clear_req
        );

        // N5: Malformed multi-byte UTF-8 targets never panic; unknown fields on
        // mutation requests are rejected instead of silently defaulting.
        assert!(DirectorTarget::parse("abcdéghi").is_err());
        assert!(DirectorTarget::parse("é(1,2)").is_err());
        assert!(
            SceneClearRequest::from_json(r#"{"schema_version":1,"actro":"clock.duck"}"#).is_err()
        );
        assert!(
            SceneClearRequest::from_json(r#"{"schema_version":1,"expected_scenario_revison":3}"#)
                .is_err()
        );
        assert!(
            SceneBrainRequest::from_json(
                r#"{"schema_version":1,"actor":"clock.duck","brain":"scripted","extra":1}"#
            )
            .is_err()
        );
        assert!(
            SceneDirectRequest::from_json(
                r#"{"schema_version":1,"actor":"clock.duck","goal":{"directive":"hold","target":{"kind":"self_pos"},"ttl_ms":1000,"typo":true}}"#
            )
            .is_err()
        );

        let spacewars = sample_spacewars_scene();
        assert!(
            SceneStatePredicate {
                scenario: Some("spacewars".into()),
                planet_owner: Some((0, Some(0))),
                match_over: Some(false),
                actor: Some("spacewars.ship:0".into()),
                posture: Some("landed".into()),
                ..Default::default()
            }
            .matches(&spacewars)
        );
        assert!(
            SceneStatePredicate {
                planet_owner: Some((1, None)),
                ..Default::default()
            }
            .matches(&spacewars)
        );
        assert!(
            !SceneStatePredicate {
                planet_owner: Some((1, Some(1))),
                ..Default::default()
            }
            .matches(&spacewars)
        );
    }

    #[test]
    fn wait_loop_matches_detects_stale_revision_and_times_out() {
        let start = Instant::now();
        let clock = Cell::new(start);
        let calls = Cell::new(0usize);
        let predicate = SceneStatePredicate {
            scenario_revision: Some(4),
            tick_after: Some(121),
            ..Default::default()
        };
        let matched = wait_for_scene_state_with(
            &predicate,
            Duration::from_secs(1),
            || clock.get(),
            |_| {
                let n = calls.get();
                calls.set(n + 1);
                let mut state = sample_clock_scene();
                state.tick = 120 + n as u64;
                Ok(state)
            },
            |dt| clock.set(clock.get() + dt),
        )
        .unwrap();
        assert_eq!(matched.tick, 122);

        // Revision change fails fast with StaleRevision.
        let err = wait_for_scene_state_with(
            &predicate,
            Duration::from_secs(1),
            || start,
            |_| {
                let mut state = sample_clock_scene();
                state.scenario_revision = 5;
                Ok(state)
            },
            |_| {},
        )
        .unwrap_err();
        assert_eq!(
            err.failure().map(|f| f.code),
            Some(ControlFailureCode::StaleRevision)
        );

        // Timeout reports Timeout with last scene details.
        let clock = Cell::new(start);
        let err = wait_for_scene_state_with(
            &SceneStatePredicate {
                match_over: Some(true),
                ..Default::default()
            },
            Duration::from_millis(50),
            || clock.get(),
            |_| Ok(sample_spacewars_scene()),
            |dt| clock.set(clock.get() + dt),
        )
        .unwrap_err();
        assert_eq!(
            err.failure().map(|f| f.code),
            Some(ControlFailureCode::Timeout)
        );
        assert!(err.to_string().contains("spacewars"));
    }

    #[test]
    fn client_scene_direct_and_clear_round_trip_and_map_timeouts() {
        use std::io::{Read, Write};
        use std::os::unix::net::UnixListener;

        let dir = tempfile::tempdir().unwrap();
        let socket_path = dir.path().join("control.sock");
        let listener = UnixListener::bind(&socket_path).unwrap();

        let server = std::thread::spawn(move || {
            // 1. Answer `scene direct`.
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap();
            let text = std::str::from_utf8(&buf[..n]).unwrap();
            let mut lines = text.lines();
            assert_eq!(lines.next(), Some(SCENE_DIRECT_COMMAND));
            let req = SceneDirectRequest::from_json(lines.next().unwrap()).unwrap();
            assert_eq!(req.actor, "clock.duck");
            assert!(req.timeout_ms.is_some());
            let lease = SceneLeaseStatus {
                lease_id: 3,
                directive: "go_to".into(),
                target: "point(8.0,-30.0)".into(),
                status: "active".into(),
                remaining_ms: 4_000,
            };
            let result = SceneDirectResult {
                schema_version: SCENE_STATE_SCHEMA_VERSION,
                actor: "clock.duck".into(),
                lease,
                note: None,
                state: sample_clock_scene(),
            };
            let line = format!("ok {}\n", result.to_json().unwrap());
            stream.write_all(line.as_bytes()).unwrap();
            drop(stream);

            // 2. Answer `scene clear`.
            let (mut stream, _) = listener.accept().unwrap();
            let n = stream.read(&mut buf).unwrap();
            let text = std::str::from_utf8(&buf[..n]).unwrap();
            let mut lines = text.lines();
            assert_eq!(lines.next(), Some(SCENE_CLEAR_COMMAND));
            let clear = SceneClearRequest::from_json(lines.next().unwrap()).unwrap();
            assert_eq!(clear.actor.as_deref(), Some("clock.duck"));
            let clear_result = SceneClearResult {
                schema_version: SCENE_STATE_SCHEMA_VERSION,
                cleared: vec!["clock.duck".into()],
                state: sample_clock_scene(),
            };
            let line = format!("ok {}\n", clear_result.to_json().unwrap());
            stream.write_all(line.as_bytes()).unwrap();
            drop(stream);

            // 3. Stall on a third connection so client timeout mapping triggers.
            let (_stalled, _) = listener.accept().unwrap();
            std::thread::sleep(Duration::from_millis(120));
        });

        let client = ControlClient::new(&socket_path);
        let direct = client
            .scene_direct_before(
                &SceneDirectRequest::new(
                    "clock.duck",
                    DirectorGoal::new(
                        DirectorDirective::GoTo,
                        DirectorTarget::Point { pos: [8.0, -30.0] },
                        4_000,
                    ),
                ),
                Instant::now() + Duration::from_secs(2),
            )
            .unwrap();
        assert_eq!(direct.actor, "clock.duck");
        assert_eq!(direct.lease.lease_id, 3);
        assert_eq!(direct.lease.status, "active");

        // Verify SceneStatePredicate matches lease_id unambiguously.
        let clock = sample_clock_scene();
        assert!(
            SceneStatePredicate {
                actor: Some("clock.duck".into()),
                lease_id: Some(7),
                lease_status: Some("active".into()),
                ..Default::default()
            }
            .matches(&clock)
        );
        assert!(
            !SceneStatePredicate {
                actor: Some("clock.duck".into()),
                lease_id: Some(8),
                lease_status: Some("active".into()),
                ..Default::default()
            }
            .matches(&clock)
        );

        let cleared = client
            .scene_clear_before(
                &SceneClearRequest::new(Some("clock.duck".into())),
                Instant::now() + Duration::from_secs(2),
            )
            .unwrap();
        assert_eq!(cleared.cleared, vec!["clock.duck".to_owned()]);

        let timeout_err = client
            .scene_clear_before(
                &SceneClearRequest::new(None),
                Instant::now() + Duration::from_millis(25),
            )
            .unwrap_err();
        assert_eq!(
            timeout_err.failure().map(|f| f.code),
            Some(ControlFailureCode::Timeout)
        );
        server.join().unwrap();
    }

    #[test]
    fn scene_say_and_stage_goal_fields_round_trip_and_validate() {
        let mut goal = DirectorGoal::new(DirectorDirective::Emote, DirectorTarget::SelfPos, 2_500);
        goal.emote = Some(DirectorEmote::Hop);
        goal.face = Some(DirectorTarget::Actor {
            id: "clock.crow:0".into(),
        });
        goal.narrow = Some(0.9);
        goal.brightness = Some(1.1);
        assert!(goal.validate().is_ok());

        let mut bad_narrow = goal.clone();
        bad_narrow.narrow = Some(1.5);
        assert!(bad_narrow.validate().is_err());

        let mut bad_brightness = goal.clone();
        bad_brightness.brightness = Some(-0.1);
        assert!(bad_brightness.validate().is_err());

        let mut say = SceneSayRequest::new("clock.duck", "Is that my snow?", 3_500);
        say.style = SpeechBubbleStyle::Shout;
        let json = say.to_json().unwrap();
        assert_eq!(SceneSayRequest::from_json(&json).unwrap(), say);

        let clear = SceneSayRequest::new("clock.duck", "", 0);
        assert!(clear.validate().is_ok());

        let too_long = SceneSayRequest::new("clock.duck", "x".repeat(SPEECH_MAX_CHARS + 1), 3_000);
        assert!(too_long.validate().is_err());

        assert_eq!(
            DirectorDirective::Exit.default_target(),
            Some(DirectorTarget::Exit {
                side: DirectorExitSide::Auto
            })
        );
        assert_eq!(
            DirectorTarget::parse("exit(auto)").unwrap(),
            DirectorTarget::Exit {
                side: DirectorExitSide::Auto
            }
        );
        assert_eq!(
            DirectorTarget::parse("floor(-14.5)").unwrap(),
            DirectorTarget::Floor { x: -14.5 }
        );
        assert_eq!(
            DirectorTarget::parse("floor:12").unwrap(),
            DirectorTarget::Floor { x: 12.0 }
        );
        assert!(DirectorTarget::parse("floor(nan)").is_err());

        // B2: SceneStatePredicate matches completed_leases after departing actor leaves `actors`.
        let mut departed = sample_clock_scene();
        departed.actors.clear();
        departed.completed_leases.push(SceneCompletedLease {
            lease_id: 7,
            actor: "clock.duck".into(),
            directive: "exit".into(),
            target: "exit(auto)".into(),
            status: "arrived".into(),
            completed_tick: 500,
        });
        let exit_pred = SceneStatePredicate {
            actor: Some("clock.duck".into()),
            lease_id: Some(7),
            lease_status: Some("arrived".into()),
            ..Default::default()
        };
        assert!(exit_pred.matches(&departed));
        let wrong_id = SceneStatePredicate {
            actor: Some("clock.duck".into()),
            lease_id: Some(8),
            lease_status: Some("arrived".into()),
            ..Default::default()
        };
        assert!(!wrong_id.matches(&departed));

        // B4: Status-only waits without an explicit lease_id must NOT match historical completed leases.
        let mut renewed = sample_clock_scene();
        renewed.completed_leases.push(SceneCompletedLease {
            lease_id: 7,
            actor: "clock.duck".into(),
            directive: "exit".into(),
            target: "exit(auto)".into(),
            status: "arrived".into(),
            completed_tick: 500,
        });
        renewed.actors[0].lease = Some(SceneLeaseStatus {
            lease_id: 8,
            directive: "go_to".into(),
            target: "floor(10.0)".into(),
            status: "active".into(),
            remaining_ms: 4000,
        });
        assert!(
            !SceneStatePredicate {
                actor: Some("clock.duck".into()),
                lease_status: Some("arrived".into()),
                ..Default::default()
            }
            .matches(&renewed),
            "historical completed lease #7 must not satisfy status-only wait when lease #8 is active"
        );
    }

    #[test]
    fn director_target_and_goal_json_accept_shorthand_defaults_and_give_hints() {
        // Canonical tagged JSON objects and shorthand strings deserialize identically.
        assert_eq!(
            serde_json::from_str::<DirectorTarget>(r#"{"kind":"floor","x":-12}"#).unwrap(),
            DirectorTarget::Floor { x: -12.0 }
        );
        assert_eq!(
            serde_json::from_str::<DirectorTarget>(r#""floor(-12)""#).unwrap(),
            DirectorTarget::Floor { x: -12.0 }
        );
        assert_eq!(
            serde_json::from_str::<DirectorTarget>(r#""actor(clock.duck)""#).unwrap(),
            DirectorTarget::Actor {
                id: "clock.duck".into()
            }
        );
        assert_eq!(
            serde_json::from_str::<DirectorTarget>(r#""digit(2)""#).unwrap(),
            DirectorTarget::Digit { slot: 2 }
        );
        assert_eq!(
            serde_json::from_str::<DirectorTarget>(r#""point(1.5, -2.5)""#).unwrap(),
            DirectorTarget::Point { pos: [1.5, -2.5] }
        );
        assert_eq!(
            serde_json::from_str::<DirectorTarget>(r#""exit(left)""#).unwrap(),
            DirectorTarget::Exit {
                side: DirectorExitSide::Left
            }
        );
        assert_eq!(
            serde_json::from_str::<DirectorTarget>(r#""self""#).unwrap(),
            DirectorTarget::SelfPos
        );

        // Directives with natural defaults accept omitted `target`.
        let hold: DirectorGoal =
            serde_json::from_str(r#"{"directive":"hold","ttl_ms":6000}"#).unwrap();
        assert_eq!(hold.target, DirectorTarget::SelfPos);
        let emote: DirectorGoal = serde_json::from_str(
            r#"{"directive":"emote","emote":"hop","face":"actor(clock.crow:0)"}"#,
        )
        .unwrap();
        assert_eq!(emote.target, DirectorTarget::SelfPos);
        assert_eq!(
            emote.face,
            Some(DirectorTarget::Actor {
                id: "clock.crow:0".into()
            })
        );
        let exit: DirectorGoal = serde_json::from_str(r#"{"directive":"exit"}"#).unwrap();
        assert_eq!(
            exit.target,
            DirectorTarget::Exit {
                side: DirectorExitSide::Auto
            }
        );

        // Directives without a default target reject omission with a helpful target hint.
        let missing = serde_json::from_str::<DirectorGoal>(r#"{"directive":"go_to"}"#)
            .unwrap_err()
            .to_string();
        assert!(missing.contains("go_to"), "unexpected error: {missing}");
        assert!(
            missing.contains(r#"{"kind":"floor","x":0}"#),
            "expected valid DirectorTarget hint in: {missing}"
        );

        // Malformed object targets include concrete copy-pasteable examples in the error.
        let bad_point = serde_json::from_str::<DirectorTarget>(r#"{"kind":"point","x":0,"y":0}"#)
            .unwrap_err()
            .to_string();
        assert!(
            bad_point.contains(r#"{"kind":"point","pos":[0,-10]}"#),
            "expected point target hint in: {bad_point}"
        );

        // B1: Duplicate object keys MUST be rejected (not silently collapsed via serde_json::Value).
        assert!(
            serde_json::from_str::<DirectorTarget>(r#"{"kind":"floor","x":1,"x":2}"#).is_err(),
            "duplicate x field must be rejected"
        );
        assert!(
            serde_json::from_str::<DirectorTarget>(r#"{"kind":"floor","kind":"self"}"#).is_err(),
            "duplicate kind field must be rejected"
        );
        assert!(
            serde_json::from_str::<DirectorTarget>(r#"{"kind":"actor","id":"a","id":"b"}"#)
                .is_err(),
            "duplicate id field must be rejected"
        );
        assert!(
            serde_json::from_str::<DirectorGoal>(
                r#"{"directive":"hold","face":{"kind":"floor","x":1,"x":2}}"#
            )
            .is_err(),
            "duplicate key inside nested face target must be rejected"
        );

        // Explicit `"target": null` must NOT silently substitute directive defaults.
        assert!(
            serde_json::from_str::<DirectorGoal>(r#"{"directive":"hold","target":null}"#).is_err(),
            "explicit null target on hold must be rejected"
        );
        assert!(
            serde_json::from_str::<DirectorGoal>(r#"{"directive":"land_on","target":null}"#)
                .is_err(),
            "explicit null target on land_on must be rejected"
        );

        // Legacy undocumented positional tuple inputs remain rejected.
        assert!(serde_json::from_str::<DirectorTarget>(r#"["floor",5]"#).is_err());
        assert!(serde_json::from_str::<DirectorTarget>(r#"["self"]"#).is_err());
    }

    #[test]
    fn scene_camera_and_cue_requests_validate_and_round_trip_json() {
        let fit_req = SceneCameraRequest {
            schema_version: SCENE_STATE_SCHEMA_VERSION,
            mode: None,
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
            offset: Some([0.0, 4.0]),
            ease_seconds: 0.5,
            ttl_ms: Some(15_000),
            expected_scenario_revision: Some(3),
            timeout_ms: None,
        };
        assert_eq!(fit_req.validate().unwrap(), StageCameraMode::Fit);
        let parsed = SceneCameraRequest::from_json(&fit_req.to_json().unwrap()).unwrap();
        assert_eq!(parsed, fit_req);

        // `wide` rejects ttl_ms and non-wide framing params.
        let mut wide_with_ttl = SceneCameraRequest::wide(0.6);
        wide_with_ttl.ttl_ms = Some(5_000);
        assert!(wide_with_ttl.validate().is_err());

        // Out-of-range ttl_ms rejected.
        let mut tiny_ttl = fit_req.clone();
        tiny_ttl.ttl_ms = Some(100);
        assert!(tiny_ttl.validate().is_err());

        // SelfPos / Exit rejected as framing targets.
        let mut bad_target = SceneCameraRequest::wide(0.0);
        bad_target.mode = Some(StageCameraMode::Focus);
        bad_target.target = Some(DirectorTarget::SelfPos);
        assert!(bad_target.validate().is_err());

        // Valid atomic live cue bundle with parallel + save_lease_as + camera.
        let cue_json = r#"{
            "beats": [
                {"type":"trigger","event":"duck","flat_stage":true,"entry_side":"left"},
                {"type":"parallel","beats":[
                    {"type":"direct","actor":"clock.duck","goal":{"directive":"go_to","target":"floor(-10)","ttl_ms":20000},"save_lease_as":"duck_mark"},
                    {"type":"say","actor":"clock.duck","text":"Showtime!","ttl_ms":3000},
                    {"type":"camera","mode":"follow","target":"actor(clock.duck)","zoom":2.0,"ease_seconds":0.4}
                ]}
            ],
            "camera_ttl_ms": 20000
        }"#;
        let cue = SceneCueRequest::from_json(cue_json).unwrap();
        assert_eq!(cue.expanded_beats().len(), 4);
        assert_eq!(
            SceneCueRequest::from_json(&cue.to_json().unwrap()).unwrap(),
            cue
        );

        // Blocking beats, invalid audio/voice options, and whitespace-padded conflicts are rejected.
        for bad in [
            r#"{"beat":{"type":"hold","seconds":1.0}}"#,
            r#"{"beat":{"type":"wait","condition":{"actor":"clock.duck"}}}"#,
            r#"{"beat":{"type":"say","actor":"clock.duck","text":"Wait","wait":true}}"#,
            r#"{"beat":{"type":"say","actor":"clock.duck","text":"Bad voice","voice":"-flag"}}"#,
            r#"{"beat":{"type":"caption","text":"Narrator"}}"#,
            r#"{"beat":{"type":"sfx","sound":"rimshot","wait":true}}"#,
            r#"{"beats":[]}"#,
            r#"{"beat":{"type":"clear"},"beats":[{"type":"clear"}]}"#,
            r#"{"beats":[{"type":"parallel","beats":[{"type":"camera","mode":"wide"},{"type":"camera","mode":"wide"}]}]}"#,
            r#"{"beats":[{"type":"parallel","beats":[{"type":"say","actor":" clock.lamp:left","text":"a"},{"type":"say","actor":"clock.lamp:left ","text":"b"}]}]}"#,
            r#"{"beats":[{"type":"parallel","beats":[{"type":"sfx","sound":"rimshot"},{"type":"sfx","sound":"rimshot"}]}]}"#,
        ] {
            assert!(
                SceneCueRequest::from_json(bad).is_err(),
                "expected invalid live cue to fail: {bad}"
            );
        }

        // N3: cap_wire_timeout_ms never exceeds remaining deadline even when JSON specifies a larger timeout.
        let near = Instant::now() + Duration::from_millis(25);
        assert!(cap_wire_timeout_ms(Some(3_000), near) <= 25);
        assert_eq!(
            cap_wire_timeout_ms(Some(5), Instant::now() + Duration::from_secs(10)),
            5
        );

        // N5: camera beats are live-supported and no longer listed in offline_only_features().
        let mut cam_play = crate::StagePlayScript::example_clock_play();
        cam_play.clock = None;
        cam_play.seed = 0;
        cam_play.title_card_seconds = 0.0;
        cam_play.narration.enabled = false;
        cam_play.beats = vec![StageBeat::Camera {
            mode: Some(StageCameraMode::Focus),
            target: Some(DirectorTarget::Floor { x: 0.0 }),
            targets: Vec::new(),
            zoom: Some(2.0),
            padding: None,
            offset: None,
            ease_seconds: 0.0,
        }];
        assert!(
            cam_play.offline_only_features().is_empty(),
            "camera beats are live-supported: {:?}",
            cam_play.offline_only_features()
        );
    }

    #[test]
    fn live_audio_sfx_caption_voiced_say_and_cue_validation_round_trip() {
        let mut sfx = SceneSfxRequest::new(StageSfxKind::Rimshot);
        sfx.volume = 1.1;
        sfx.pitch = 0.9;
        let round = SceneSfxRequest::from_json(&sfx.to_json().unwrap()).unwrap();
        assert_eq!(round, sfx);
        assert_eq!(
            StageSfxKind::parse("sad-trombone"),
            Some(StageSfxKind::SadTrombone)
        );
        assert_eq!(StageSfxKind::parse("rimshot"), Some(StageSfxKind::Rimshot));

        let mut bad_sfx = sfx.clone();
        bad_sfx.volume = 0.0;
        assert!(bad_sfx.validate().is_err());

        let mut cap = SceneCaptionRequest::new("Act One: The Duck Enters", 4_000);
        cap.speak = true;
        cap.voice = Some("en_US-lessac-medium".into());
        cap.rate_wpm = Some(170);
        let cap_round = SceneCaptionRequest::from_json(&cap.to_json().unwrap()).unwrap();
        assert_eq!(cap_round, cap);
        assert!(cap_round.should_speak());

        let clear_cap = SceneCaptionRequest::new("", 4_000);
        assert!(clear_cap.validate().is_ok());
        assert!(!clear_cap.should_speak());

        let mut bad_clear_cap = clear_cap.clone();
        bad_clear_cap.speak = true;
        assert!(bad_clear_cap.validate().is_err());

        let mut voiced_say = SceneSayRequest::new("clock.duck", "Quack!", 3_000);
        voiced_say.voice = Some("espeak:en-us+m3".into());
        voiced_say.rate_wpm = Some(180);
        assert_eq!(
            SceneSayRequest::from_json(&voiced_say.to_json().unwrap()).unwrap(),
            voiced_say
        );

        let mut rate_without_voice = SceneSayRequest::new("clock.duck", "Quack!", 3_000);
        rate_without_voice.rate_wpm = Some(180);
        assert!(rate_without_voice.validate().is_err());

        // Live cue accepts voiced Say, non-blocking Sfx (up to 2 distinct in parallel),
        // and non-blocking Caption.
        let cue = SceneCueRequest::from_json(
            r#"{
                "schema_version": 1,
                "beats": [
                    {"type": "caption", "text": "Scene One", "voice": "en_US-lessac-medium", "wait": false},
                    {"type": "parallel", "beats": [
                        {"type": "sfx", "sound": "fanfare", "volume": 0.9},
                        {"type": "sfx", "sound": "rimshot", "pitch": 1.1},
                        {"type": "say", "actor": "clock.crow:0", "text": "Showtime!", "voice": "en_US-ryan-medium"}
                    ]}
                ]
            }"#,
        )
        .unwrap();
        assert_eq!(cue.expanded_beats().len(), 4);

        // Blocking caption (`wait` defaults to true) is rejected inside instant `scene cue`.
        assert!(
            SceneCueRequest::from_json(
                r#"{"schema_version":1,"beat":{"type":"caption","text":"Blocking"}}"#
            )
            .is_err()
        );

        // Two voiced Say beats in one parallel group are rejected (matching StagePlayScript),
        // while sequential top-level voiced Say beats are accepted.
        assert!(
            SceneCueRequest::from_json(
                r#"{"schema_version":1,"beat":{"type":"parallel","beats":[
                    {"type":"say","actor":"clock.lamp:left","text":"One","voice":"espeak:en-us"},
                    {"type":"say","actor":"clock.lamp:right","text":"Two","voice":"espeak:en-gb"}
                ]}}"#
            )
            .is_err()
        );
        assert!(
            SceneCueRequest::from_json(
                r#"{"schema_version":1,"beats":[
                    {"type":"say","actor":"clock.lamp:left","text":"One","voice":"espeak:en-us"},
                    {"type":"say","actor":"clock.lamp:right","text":"Two","voice":"espeak:en-gb"}
                ]}"#
            )
            .is_ok()
        );

        // N7: Flattened SFX cap per live cue (`LIVE_CUE_MAX_SFX = 4`).
        let four_sfx = SceneCueRequest::from_beats(vec![
            StageBeat::Sfx {
                sound: StageSfxKind::Fanfare,
                volume: 1.0,
                pitch: 1.0,
                wait: false,
            };
            LIVE_CUE_MAX_SFX
        ]);
        assert!(four_sfx.validate().is_ok());
        let five_sfx = SceneCueRequest::from_beats(vec![
            StageBeat::Sfx {
                sound: StageSfxKind::Fanfare,
                volume: 1.0,
                pitch: 1.0,
                wait: false,
            };
            LIVE_CUE_MAX_SFX + 1
        ]);
        assert!(five_sfx.validate().is_err());

        // N6: hide_bar and pad_ms require spoken caption / voiced say.
        let mut hidden_unvoiced = SceneCaptionRequest::new("Silent", 1_000);
        hidden_unvoiced.hide_bar = true;
        assert!(hidden_unvoiced.validate().is_err());
        let mut hidden_voiced = SceneCaptionRequest::spoken("Spoken without bar");
        hidden_voiced.hide_bar = true;
        hidden_voiced.pad_ms = Some(500);
        assert_eq!(
            SceneCaptionRequest::from_json(&hidden_voiced.to_json().unwrap()).unwrap(),
            hidden_voiced
        );

        let mut say_hold_unvoiced = SceneSayRequest::new("clock.duck", "Silent", 2_000);
        say_hold_unvoiced.hold_ms = Some(2_000);
        assert!(say_hold_unvoiced.validate().is_err());
        say_hold_unvoiced.voice = Some("espeak:en-us".into());
        say_hold_unvoiced.pad_ms = Some(300);
        assert!(say_hold_unvoiced.validate().is_ok());

        // `speech_idle` predicate matches when audio is None or queued_speech==0 && active_speaker==None.
        let mut pred = SceneStatePredicate::default();
        pred.speech_idle = true;
        assert!(!pred.is_empty());
        let mut state = sample_clock_scene();
        assert!(pred.matches(&state));
        state.audio = Some(SceneAudioState {
            output_available: true,
            tts_backend: "piper".into(),
            queued_speech: 1,
            active_speaker: Some("clock.crow:0".into()),
            active_speech_remaining_ms: Some(900),
            active_sfx: 0,
            caption: None,
            caption_remaining_ms: None,
        });
        assert!(!pred.matches(&state));
    }
}
