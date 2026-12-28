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
pub const SCENE_STATE_SCHEMA_VERSION: u32 = 1;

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
    Tank,
    Ship,
    Spaceling,
}

impl SceneActorKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Duck => "duck",
            Self::Crow => "crow",
            Self::Tank => "tank",
            Self::Ship => "ship",
            Self::Spaceling => "spaceling",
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
    pub directive: String,
    pub target: String,
    pub status: String,
    pub remaining_ms: u32,
}

/// One live actor in canonical Spacewars meters and meters per second.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneActor {
    /// Stable semantic actor ID (e.g. `clock.duck`, `clock.crow:0`,
    /// `clock.tank:0`, `spacewars.ship:0`, `spacewars.pilot:0`,
    /// `spaceling_lab.spaceling`).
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
            || self.lease_status.is_some();
        if needs_actor {
            let actor_matches = state.actors.iter().any(|actor| {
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
                    && self.lease_status.as_deref().is_none_or(|status| {
                        actor
                            .lease
                            .as_ref()
                            .is_some_and(|lease| lease.status == status)
                    })
            });
            if !actor_matches {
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

fn actor_id_matches(actor_id: &str, pattern: &str) -> bool {
    actor_id == pattern
        || actor_id
            .strip_prefix(pattern)
            .is_some_and(|rest| rest.starts_with(':'))
}

fn map_brain_timeout_error(error: ControlClientError, actor: &str) -> ControlClientError {
    match error {
        ControlClientError::DeadlineElapsed => {
            ControlClientError::Failure(Box::new(ControlFailure::new(
                ControlFailureCode::Timeout,
                format!(
                    "Timed out waiting for scene brain swap on {actor}; inspect `scene state` to confirm whether it applied"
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
                    "Timed out waiting for scene brain swap on {actor}; inspect `scene state` to confirm whether it applied"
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
            .map_err(|error| map_brain_timeout_error(error, &wire.actor))?;
        Ok(SceneBrainResult::from_json(&response)?)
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
                    current_goal: Some(SceneGoalSummary {
                        kind: "navigate".into(),
                        pos: Some([64.0, -36.0]),
                        label: None,
                    }),
                    lease: Some(SceneLeaseStatus {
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
                    current_goal: None,
                    lease: None,
                },
            ],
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
                current_goal: None,
                lease: None,
            }],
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
        let timeout_err = map_brain_timeout_error(
            ControlClientError::Io(std::io::Error::from(std::io::ErrorKind::WouldBlock)),
            "spacewars.ship:0",
        );
        assert_eq!(
            timeout_err.failure().map(|f| f.code),
            Some(ControlFailureCode::Timeout)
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
}
