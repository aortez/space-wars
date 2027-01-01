//! Unified live scene snapshot, brain hot-swap, and wait protocol.
//!
//! Gives external directors (CLI scripts, tests, and LLM choreographers) a
//! compact canonical-meter view of the active scenario (`scene state`),
//! live brain swapping (`scene brain`), and predicate polling (`scene wait`)
//! across Clock, Spacewars, Spaceling Lab, and fallback scenarios.

use std::fmt;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::{ControlClient, ControlClientError, ControlFailure, ControlFailureCode, ProtocolError};

pub const SCENE_STATE_COMMAND: &str = "scene state";
pub const SCENE_BRAIN_COMMAND: &str = "scene brain";
pub const SCENE_DIRECT_COMMAND: &str = "scene direct";
pub const SCENE_CLEAR_COMMAND: &str = "scene clear";
pub const SCENE_SAY_COMMAND: &str = "scene say";
pub const SCENE_STATE_SCHEMA_VERSION: u32 = 1;

pub const DIRECTOR_MIN_TTL_MS: u32 = 100;
pub const DIRECTOR_MAX_TTL_MS: u32 = 300_000;
pub const DIRECTOR_DEFAULT_TTL_MS: u32 = 5_000;

pub const SPEECH_MIN_TTL_MS: u32 = 300;
pub const SPEECH_MAX_TTL_MS: u32 = 30_000;
pub const SPEECH_DEFAULT_TTL_MS: u32 = 4_000;
pub const SPEECH_MAX_CHARS: usize = 120;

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

/// Versioned compact scene snapshot returned by `scene state`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneState {
    pub schema_version: u32,
    pub scenario: String,
    pub scenario_revision: u64,
    pub tick: u64,
    pub paused: bool,
    pub game_over: bool,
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
        let trimmed = self.text.trim();
        if trimmed.chars().count() > SPEECH_MAX_CHARS {
            return Err(ProtocolError::InvalidInput(format!(
                "scene say text exceeds {SPEECH_MAX_CHARS} characters"
            )));
        }
        if !trimmed.is_empty() && !(SPEECH_MIN_TTL_MS..=SPEECH_MAX_TTL_MS).contains(&self.ttl_ms) {
            return Err(ProtocolError::InvalidInput(format!(
                "scene say ttl_ms {} out of range ({SPEECH_MIN_TTL_MS}..={SPEECH_MAX_TTL_MS})",
                self.ttl_ms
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

/// Result of setting or clearing an actor's ephemeral speech bubble.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneSayResult {
    pub schema_version: u32,
    pub actor: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    pub style: SpeechBubbleStyle,
    pub ttl_ms: u32,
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
        if wire.timeout_ms.is_none() {
            let remaining_ms = deadline
                .saturating_duration_since(Instant::now())
                .as_millis()
                .min(u128::from(u64::MAX)) as u64;
            wire.timeout_ms = Some(remaining_ms.max(1));
        }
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
        if wire.timeout_ms.is_none() {
            let remaining_ms = deadline
                .saturating_duration_since(Instant::now())
                .as_millis()
                .min(u128::from(u64::MAX)) as u64;
            wire.timeout_ms = Some(remaining_ms.max(1));
        }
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
        if wire.timeout_ms.is_none() {
            let remaining_ms = deadline
                .saturating_duration_since(Instant::now())
                .as_millis()
                .min(u128::from(u64::MAX)) as u64;
            wire.timeout_ms = Some(remaining_ms.max(1));
        }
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
        if wire.timeout_ms.is_none() {
            let remaining_ms = deadline
                .saturating_duration_since(Instant::now())
                .as_millis()
                .min(u128::from(u64::MAX)) as u64;
            wire.timeout_ms = Some(remaining_ms.max(1));
        }
        let payload = wire.to_json()?;
        let response = self
            .request_before(&format!("{SCENE_SAY_COMMAND}\n{payload}\n"), deadline)
            .map_err(|error| map_scene_mutation_timeout_error(error, "say", &wire.actor))?;
        Ok(SceneSayResult::from_json(&response)?)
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
}
