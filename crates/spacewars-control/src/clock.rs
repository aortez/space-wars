//! Public Clock controls. Animation ticks deliberately do not change UI revision.
use crate::{ControlClient, ControlClientError, ControlFailure, ControlFailureCode, ProtocolError};
pub use engine_common::{
    ClockEventKind, ClockMarqueeMessage, ClockPresentsAction, ClockPresentsState,
};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

pub const CLOCK_STATE_COMMAND: &str = "clock state";
pub const CLOCK_TRIGGER_COMMAND: &str = "clock trigger";
pub const CLOCK_MESSAGE_COMMAND: &str = "clock message";
pub const CLOCK_PRESENTS_COMMAND: &str = "clock presents";
pub const CLOCK_STATE_SCHEMA_VERSION: u32 = 43;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockEventInfo {
    pub kind: ClockEventKind,
    pub label: String,
    pub effect: String,
    pub trigger: engine_common::ClockEventTrigger,
    /// How long the event lasts on the client's display, at its pace.
    pub duration_ticks: u64,
    pub cooldown_ticks: u64,
    pub enabled: bool,
    /// Physical-arena event temporarily incompatible with the player's course.
    /// Independent of saved enablement, cooldown, pause, and event lifecycle.
    pub blocked_by_player: bool,
    /// An existing automatic or player visit temporarily owns the arena.
    pub blocked_by_duck: bool,
    #[serde(default)]
    pub blocked_by_crow: bool,
    #[serde(default)]
    pub blocked_by_tanks: bool,
    /// A spider is visiting, and this event waits for it to leave, or is
    /// another spider.
    #[serde(default)]
    pub blocked_by_spider: bool,
    /// The birds are at the chess board, and every event, Chess among them,
    /// waits for them and their board to go.
    #[serde(default)]
    pub blocked_by_chess: bool,
    pub blocked_by_life: bool,
    pub blocked_by_sheep: bool,
    pub blocked_by_calendar: Option<engine_common::ClockCalendarBlock>,
    /// Why the run's arena would refuse the event now, if it would.
    #[serde(default)]
    pub blocked_by_arena: Option<engine_common::ClockArenaUnavailable>,
    /// The time is unknown, and this event works on the digits, so it waits
    /// for the time to come back.
    #[serde(default)]
    pub blocked_by_unknown_time: bool,
    pub automatic_ready_at_tick: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockState {
    pub schema_version: u32,
    pub scenario_revision: u64,
    pub paused: bool,
    pub settings: engine_common::ClockSettings,
    pub active_font: engine_common::ClockFont,
    pub profile: String,
    pub lifecycle: String,
    pub event_kind: Option<ClockEventKind>,
    pub phase: Option<String>,
    pub event_id: u64,
    /// Ticks in the event's current phase, or idle/cooldown when no event is active.
    pub phase_tick: u64,
    pub simulation_tick: u64,
    pub next_event_tick: Option<u64>,
    pub events: Vec<ClockEventInfo>,
    pub palette_rgb: [u8; 3],
    pub body_count: usize,
    pub collider_count: usize,
    pub floor: engine_common::ClockFloorMode,
    /// The run's shared rigid arena: who holds it, what each holder has in its
    /// world, its last step and the bounds it takes claims within.
    #[serde(default)]
    pub arena: Option<engine_common::ClockArenaState>,
    /// The lit digit cells a resident can attach to: a bounded sample of the
    /// surfaces alive now, the latest changes to them and their accounting.
    #[serde(default)]
    pub digit_surfaces: Option<engine_common::ClockDigitSurfaceState>,
    pub meltdown: Option<engine_common::ClockMeltdownState>,
    pub duck: Option<engine_common::ClockDuckState>,
    /// The first crow of a crow visit, of those that have not left, for
    /// readers that know of one crow.
    #[serde(default)]
    pub crow: Option<engine_common::ClockCrowState>,
    /// Each crow of a crow visit that has not left, by member: up to
    /// [`engine_common::CLOCK_MAX_CROWS`], all of one visit. Older payloads
    /// have only `crow`.
    #[serde(default)]
    pub crows: Vec<engine_common::ClockCrowState>,
    /// The spaceling a Tanks fight's hills left behind, the flag one planted
    /// and what became of those the run has had, once it has had one.
    #[serde(default)]
    pub stranded: Option<engine_common::ClockStrandedState>,
    #[serde(default)]
    pub spider: Option<engine_common::ClockSpiderState>,
    /// The visit to the chess board, with its board and its birds, while
    /// there is one. Its duck and its crow are the visit's own: they are not
    /// in `duck`, `crow` or `crows`, and nobody takes them over.
    #[serde(default)]
    pub chess: Option<engine_common::ClockChessState>,
    /// The run's chess between visits as well as during them: the match in
    /// hand, the last visit to have gone and how it ended, and the last
    /// visit asked for that was turned away.
    #[serde(default)]
    pub chess_run: Option<engine_common::ClockChessRunState>,
    #[serde(default)]
    pub explosion: Option<engine_common::ClockExplosionState>,
    #[serde(default)]
    pub coins: Option<engine_common::ClockCoinsState>,
    /// The corner lamps: what each is doing, to what and why, how many times
    /// the run's lamps have done each thing, and what they perceive.
    #[serde(default)]
    pub lamps: Option<engine_common::ClockLampsState>,
    /// The theme on the face: the theme the settings' choice wears now, the
    /// one Auto would, and how far the fade to it has come.
    #[serde(default)]
    pub theme: Option<engine_common::ClockThemeState>,
    #[serde(default)]
    pub tanks: Option<engine_common::ClockTanksState>,
    pub player_duck: Option<engine_common::ClockPlayerDuckState>,
    /// Visitor compatibility leaves no enabled automatic event kinds. Profile
    /// Off is distinct; per-event restrictions also apply to manual requests.
    pub automatic_events_suspended: bool,
    pub marquee: Option<engine_common::ClockMarqueeState>,
    pub digit_slide: Option<engine_common::ClockDigitSlideState>,
    #[serde(default)]
    pub cell_swap: Option<engine_common::ClockCellSwapState>,
    pub life: Option<engine_common::ClockLifeState>,
    pub counting_sheep: Option<engine_common::ClockSheepState>,
    pub calendar: Option<engine_common::ClockCalendarState>,
    #[serde(default)]
    pub night_sky: Option<engine_common::ClockNightSkyState>,
    #[serde(default)]
    pub grass: Option<engine_common::ClockGrassState>,
    #[serde(default)]
    pub snow: Option<engine_common::ClockSnowState>,
    pub rain: Option<engine_common::ClockRainState>,
    #[serde(default)]
    pub aquarium: Option<engine_common::ClockAquariumState>,
    #[serde(default)]
    pub slot_machine: Option<engine_common::ClockSlotMachineState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub presents: Option<engine_common::ClockPresentsState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub presents_blocked_by_arena: Option<engine_common::ClockArenaUnavailable>,
    #[serde(default)]
    pub presents_action_sequence: u64,
    pub reading: Option<[u8; 3]>,
    /// Host-supplied local civil date, [year, month, day].
    pub date: Option<[u16; 3]>,
    pub date_label: Option<String>,
    /// Latest target digits, including during a fall. Blank 12-hour slots are
    /// null, and so is every slot while the time is unknown.
    pub display_digits: [Option<u8>; 4],
    /// The face shows `--:--` because the time's source can't vouch for the
    /// host's time. There is no reading, date or AM/PM meanwhile.
    #[serde(default)]
    pub time_unknown: bool,
    pub can_trigger: bool,
    pub trigger_pending: bool,
    #[serde(default)]
    pub presents_pending: bool,
    pub settings_pending: bool,
    /// The settings are effective for this session, but persistence failed.
    pub settings_error: Option<String>,
}

impl ClockState {
    pub fn from_json(json: &str) -> Result<Self, ProtocolError> {
        validate_json_version(json)?;
        let state: Self = serde_json::from_str(json)?;
        validate_version(state.schema_version)?;
        Ok(state)
    }
    pub fn to_json(&self) -> Result<String, ProtocolError> {
        validate_version(self.schema_version)?;
        Ok(serde_json::to_string(self)?)
    }

    /// Each crow of a crow visit that has not left, by member: `crows`, or in
    /// an older payload without them, its one `crow`.
    pub fn visiting_crows(&self) -> impl Iterator<Item = &engine_common::ClockCrowState> {
        let older = self.crow.as_ref().filter(|_| self.crows.is_empty());
        self.crows.iter().chain(older)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockTriggerRequest {
    pub schema_version: u32,
    pub event: ClockEventKind,
    pub expected_scenario_revision: u64,
    pub expected_event_id: u64,
    /// Optional explicit flock size (`1..=4`) when triggering `ClockEventKind::Crow`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crow_count: Option<u8>,
    /// Optional flat stage floor (no pits or raised obstacles) when triggering `ClockEventKind::Duck`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flat_stage: Option<bool>,
    /// Optional entry side (`left` or `right`) when triggering `ClockEventKind::Duck`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry_side: Option<crate::DirectorExitSide>,
}

impl ClockTriggerRequest {
    /// Queue acknowledgement is not admission. Ducks, crows and spiders become
    /// resident visits; unlike timed animations, they do not remain in the
    /// Active lifecycle.
    pub fn started_predicate(&self) -> ClockStatePredicate {
        ClockStatePredicate {
            scenario_revision: self.expected_scenario_revision,
            lifecycle: (!matches!(
                self.event,
                ClockEventKind::Duck | ClockEventKind::Crow | ClockEventKind::Spider
            ))
            .then(|| "active".into()),
            event_kind: Some(self.event),
            phase: None,
            event_id: Some(self.expected_event_id.saturating_add(1)),
            min_phase_tick: 0,
        }
    }

    pub fn new(state: &ClockState, event: ClockEventKind) -> Self {
        Self {
            schema_version: CLOCK_STATE_SCHEMA_VERSION,
            event,
            expected_scenario_revision: state.scenario_revision,
            expected_event_id: state.event_id,
            crow_count: None,
            flat_stage: None,
            entry_side: None,
        }
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        validate_version(self.schema_version)?;
        if let Some(count) = self.crow_count {
            if self.event != ClockEventKind::Crow {
                return Err(ProtocolError::InvalidInput(format!(
                    "crow_count is only valid for crow triggers, not {}",
                    self.event.as_str()
                )));
            }
            if !(1..=4).contains(&count) {
                return Err(ProtocolError::InvalidInput(format!(
                    "crow_count {count} out of range (expected 1..=4)"
                )));
            }
        }
        if (self.flat_stage.is_some() || self.entry_side.is_some())
            && self.event != ClockEventKind::Duck
        {
            return Err(ProtocolError::InvalidInput(format!(
                "flat_stage and entry_side are only valid for duck triggers, not {}",
                self.event.as_str()
            )));
        }
        if matches!(self.entry_side, Some(crate::DirectorExitSide::Auto)) {
            return Err(ProtocolError::InvalidInput(
                "entry_side must be left or right".into(),
            ));
        }
        Ok(())
    }

    pub fn from_json(json: &str) -> Result<Self, ProtocolError> {
        validate_json_version(json)?;
        let request: Self = serde_json::from_str(json)?;
        request.validate()?;
        Ok(request)
    }
    pub fn to_json(&self) -> Result<String, ProtocolError> {
        self.validate()?;
        Ok(serde_json::to_string(self)?)
    }
}

/// Change only the saved marquee message, leaving all other Clock settings and
/// the active animation untouched. Requires a paused Clock and a fresh message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockMessageRequest {
    pub schema_version: u32,
    pub message: ClockMarqueeMessage,
    pub expected_scenario_revision: u64,
    pub expected_message: ClockMarqueeMessage,
}

impl ClockMessageRequest {
    pub fn new(state: &ClockState, message: ClockMarqueeMessage) -> Self {
        Self {
            schema_version: CLOCK_STATE_SCHEMA_VERSION,
            message,
            expected_scenario_revision: state.scenario_revision,
            expected_message: state.settings.marquee_message,
        }
    }
    pub fn from_json(json: &str) -> Result<Self, ProtocolError> {
        validate_json_version(json)?;
        let request: Self = serde_json::from_str(json)?;
        validate_version(request.schema_version)?;
        Ok(request)
    }
    pub fn to_json(&self) -> Result<String, ProtocolError> {
        validate_version(self.schema_version)?;
        Ok(serde_json::to_string(self)?)
    }
}

/// On-demand lifecycle preview control for Christmas presents (`seed`, `unwrap`, `decay`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockPresentsRequest {
    pub schema_version: u32,
    pub action: ClockPresentsAction,
    pub expected_scenario_revision: u64,
}

impl ClockPresentsRequest {
    pub fn new(state: &ClockState, action: ClockPresentsAction) -> Self {
        Self {
            schema_version: CLOCK_STATE_SCHEMA_VERSION,
            action,
            expected_scenario_revision: state.scenario_revision,
        }
    }

    pub fn from_json(json: &str) -> Result<Self, ProtocolError> {
        validate_json_version(json)?;
        let request: Self = serde_json::from_str(json)?;
        validate_version(request.schema_version)?;
        Ok(request)
    }

    pub fn to_json(&self) -> Result<String, ProtocolError> {
        validate_version(self.schema_version)?;
        Ok(serde_json::to_string(self)?)
    }
}

#[derive(Deserialize)]
struct SchemaVersionEnvelope {
    schema_version: u32,
}

fn validate_json_version(json: &str) -> Result<(), ProtocolError> {
    if let Ok(envelope) = serde_json::from_str::<SchemaVersionEnvelope>(json) {
        validate_version(envelope.schema_version)?;
    }
    Ok(())
}

fn validate_version(version: u32) -> Result<(), ProtocolError> {
    if version != CLOCK_STATE_SCHEMA_VERSION {
        return Err(ProtocolError::UnsupportedSchemaVersion {
            found: version,
            supported: CLOCK_STATE_SCHEMA_VERSION,
        });
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClockStatePredicate {
    pub scenario_revision: u64,
    pub lifecycle: Option<String>,
    pub event_kind: Option<ClockEventKind>,
    pub phase: Option<String>,
    pub event_id: Option<u64>,
    pub min_phase_tick: u64,
}

impl ClockStatePredicate {
    pub fn matches(&self, state: &ClockState) -> bool {
        // Duck is a catalog admission with its own lifetime, not the timed
        // event slot. Keep `wait --event duck --phase ...` useful during Rain.
        let duck = (self.event_kind == Some(ClockEventKind::Duck))
            .then(|| state.duck.and_then(|duck| duck.visit))
            .flatten();
        let kind_matches = self.event_kind.is_none_or(|kind| {
            if kind == ClockEventKind::Duck {
                duck.is_some()
            } else if kind == ClockEventKind::Crow {
                state.visiting_crows().next().is_some()
            } else if kind == ClockEventKind::Spider {
                state.spider.is_some()
            } else {
                Some(kind) == state.event_kind
            }
        });
        // A visitor's own phase, tick and identity, as each crow's and the
        // spider's are, so a later animation never invalidates a wait for it.
        // A wait for the crows matches when one crow matches all of it.
        let visitors: Vec<_> = match self.event_kind {
            Some(ClockEventKind::Crow) => state
                .visiting_crows()
                .map(|crow| (Some(crow.phase.as_str()), crow.phase_tick, crow.visit_id))
                .collect(),
            Some(ClockEventKind::Spider) => state
                .spider
                .iter()
                .map(|spider| {
                    (
                        Some(spider.phase.as_str()),
                        spider.phase_tick,
                        spider.visit_id,
                    )
                })
                .collect(),
            Some(ClockEventKind::Duck) => duck
                .into_iter()
                .map(|duck| {
                    let id = if duck.visit_id != 0 {
                        duck.visit_id
                    } else {
                        state.event_id
                    };
                    (Some(duck.phase.as_str()), duck.phase_tick, id)
                })
                .collect(),
            _ => Vec::new(),
        };
        let event = (
            duck.map(|duck| duck.phase.as_str())
                .or(state.phase.as_deref()),
            duck.map_or(state.phase_tick, |duck| duck.phase_tick),
            state.event_id,
        );
        let candidates = if visitors.is_empty() {
            std::slice::from_ref(&event)
        } else {
            &visitors[..]
        };
        state.scenario_revision == self.scenario_revision
            && self
                .lifecycle
                .as_ref()
                .is_none_or(|lifecycle| *lifecycle == state.lifecycle)
            && kind_matches
            && candidates.iter().any(|&(phase, phase_tick, event_id)| {
                self.phase
                    .as_ref()
                    .is_none_or(|expected| Some(expected.as_str()) == phase)
                    && self.event_id.is_none_or(|id| id == event_id)
                    && phase_tick >= self.min_phase_tick
            })
    }
}

impl ControlClient {
    pub fn clock_state_before(&self, deadline: Instant) -> Result<ClockState, ControlClientError> {
        Ok(ClockState::from_json(&self.request_before(
            &format!("{CLOCK_STATE_COMMAND}\n"),
            deadline,
        )?)?)
    }

    /// A successful response acknowledges the queued request. Wait for the next
    /// event ID to confirm it executed; a later host restart/pause can supersede it.
    pub fn clock_trigger_before(
        &self,
        request: &ClockTriggerRequest,
        deadline: Instant,
    ) -> Result<ClockState, ControlClientError> {
        Ok(ClockState::from_json(&self.request_before(
            &format!("{CLOCK_TRIGGER_COMMAND}\n{}\n", request.to_json()?),
            deadline,
        )?)?)
    }

    /// Acknowledges a queued settings change. Use wait_for_clock_message to
    /// confirm application and persistence at the next host boundary.
    pub fn clock_message_before(
        &self,
        request: &ClockMessageRequest,
        deadline: Instant,
    ) -> Result<ClockState, ControlClientError> {
        Ok(ClockState::from_json(&self.request_before(
            &format!("{CLOCK_MESSAGE_COMMAND}\n{}\n", request.to_json()?),
            deadline,
        )?)?)
    }

    /// Queues an on-demand Christmas presents lifecycle action (`seed`, `unwrap`, `decay`).
    pub fn clock_presents_before(
        &self,
        request: &ClockPresentsRequest,
        deadline: Instant,
    ) -> Result<ClockState, ControlClientError> {
        Ok(ClockState::from_json(&self.request_before(
            &format!("{CLOCK_PRESENTS_COMMAND}\n{}\n", request.to_json()?),
            deadline,
        )?)?)
    }

    /// Waits until a queued Christmas presents action has been applied on the
    /// simulation thread and returns the resulting `ClockState`.
    pub fn wait_for_clock_presents(
        &self,
        request: &ClockPresentsRequest,
        previous_sequence: u64,
        timeout: Duration,
    ) -> Result<ClockState, ControlClientError> {
        wait_for_clock_with(
            request.expected_scenario_revision,
            "Christmas presents action to be applied",
            |state| !state.presents_pending && state.presents_action_sequence > previous_sequence,
            timeout,
            Instant::now,
            |deadline| self.clock_state_before(deadline),
            std::thread::sleep,
        )
    }

    pub fn wait_for_clock_message(
        &self,
        request: &ClockMessageRequest,
        timeout: Duration,
    ) -> Result<ClockState, ControlClientError> {
        let state = wait_for_clock_with(
            request.expected_scenario_revision,
            "marquee message to be applied",
            |state| message_applied(request, state),
            timeout,
            Instant::now,
            |deadline| self.clock_state_before(deadline),
            std::thread::sleep,
        )?;
        if let Some(error) = &state.settings_error {
            return Err(clock_failure(
                ControlFailureCode::ActionUnavailable,
                error.clone(),
                Some(state),
            ));
        }
        Ok(state)
    }

    /// Wait for a matching state. A timeout includes the last successful reply,
    /// or no state if the deadline elapsed before any reply was received.
    pub fn wait_for_clock_state(
        &self,
        predicate: &ClockStatePredicate,
        timeout: Duration,
    ) -> Result<ClockState, ControlClientError> {
        wait_for_clock_state_with(
            predicate,
            timeout,
            Instant::now,
            |deadline| self.clock_state_before(deadline),
            std::thread::sleep,
        )
    }
}

// Keep the actual polling loop testable with scripted replies and a virtual
// monotonic clock; timeout coverage must not depend on socket/thread scheduling.
fn wait_for_clock_state_with(
    predicate: &ClockStatePredicate,
    timeout: Duration,
    now: impl FnMut() -> Instant,
    request: impl FnMut(Instant) -> Result<ClockState, ControlClientError>,
    sleep: impl FnMut(Duration),
) -> Result<ClockState, ControlClientError> {
    wait_for_clock_with(
        predicate.scenario_revision,
        &format!("{predicate:?}"),
        |state| predicate.matches(state),
        timeout,
        now,
        request,
        sleep,
    )
}

fn message_applied(request: &ClockMessageRequest, state: &ClockState) -> bool {
    !state.settings_pending && state.settings.marquee_message == request.message
}

fn wait_for_clock_with(
    scenario_revision: u64,
    description: &str,
    matches: impl Fn(&ClockState) -> bool,
    timeout: Duration,
    mut now: impl FnMut() -> Instant,
    mut request: impl FnMut(Instant) -> Result<ClockState, ControlClientError>,
    mut sleep: impl FnMut(Duration),
) -> Result<ClockState, ControlClientError> {
    let Some(deadline) = now().checked_add(timeout) else {
        return Err(clock_failure(
            ControlFailureCode::Timeout,
            "Clock wait timeout is too large".into(),
            None,
        ));
    };
    let mut last = None;
    loop {
        match request(deadline) {
            Ok(state) if state.scenario_revision != scenario_revision => {
                return Err(clock_failure(
                    ControlFailureCode::StaleRevision,
                    "Clock instance changed while waiting".into(),
                    Some(state),
                ));
            }
            Ok(state) if matches(&state) => return Ok(state),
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
        sleep(Duration::from_millis(10).min(remaining));
    }
    Err(clock_failure(
        ControlFailureCode::Timeout,
        format!("Timed out waiting for Clock {description}"),
        last,
    ))
}

fn clock_failure(
    code: ControlFailureCode,
    message: String,
    state: Option<ClockState>,
) -> ControlClientError {
    let mut failure = ControlFailure::new(code, message, None);
    failure.current_clock_state = state;
    ControlClientError::Failure(Box::new(failure))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn clock_state() -> ClockState {
        ClockState {
            schema_version: CLOCK_STATE_SCHEMA_VERSION,
            scenario_revision: 7,
            paused: false,
            settings: engine_common::ClockSettings::default(),
            active_font: engine_common::ClockFont::Classic,
            profile: "demo".into(),
            lifecycle: "active".into(),
            event_kind: Some(ClockEventKind::ColorCycle),
            phase: Some("cycling".into()),
            event_id: 3,
            phase_tick: 60,
            simulation_tick: 420,
            next_event_tick: None,
            events: vec![],
            palette_rgb: [170, 140, 255],
            body_count: 0,
            collider_count: 0,
            floor: engine_common::ClockFloorMode::Closed,
            arena: None,
            digit_surfaces: None,
            meltdown: None,
            duck: None,
            crow: None,
            crows: Vec::new(),
            stranded: None,
            spider: None,
            chess: None,
            chess_run: None,
            explosion: None,
            coins: None,
            lamps: None,
            theme: None,
            tanks: None,
            player_duck: None,
            automatic_events_suspended: false,
            marquee: None,
            digit_slide: None,
            cell_swap: None,
            life: None,
            counting_sheep: None,
            calendar: None,
            night_sky: None,
            grass: None,
            snow: None,
            rain: None,
            aquarium: None,
            slot_machine: None,
            presents: None,
            presents_blocked_by_arena: None,
            presents_action_sequence: 0,
            reading: Some([12, 34, 56]),
            date: Some([2026, 9, 25]),
            date_label: Some("FRIDAY · SEPTEMBER 25".into()),
            display_digits: [Some(1), Some(2), Some(3), Some(4)],
            time_unknown: false,
            can_trigger: false,
            trigger_pending: false,
            presents_pending: false,
            settings_pending: false,
            settings_error: None,
        }
    }

    #[test]
    fn a_wood_trip_names_both_pieces_only_after_the_cut() {
        use engine_common::{ClockStrandedAccounting, ClockWoodStage, ClockWoodTrip};
        for (stage, name, phase, entity, cut_from, offcut) in [
            (
                ClockWoodStage::Cutting,
                "cutting",
                "standing",
                10_144,
                None,
                None,
            ),
            (
                ClockWoodStage::Carrying,
                "carrying",
                "flying",
                10_434,
                Some(10_144),
                None,
            ),
            (
                ClockWoodStage::Climbing,
                "climbing",
                "standing",
                10_434,
                Some(10_144),
                None,
            ),
            (
                ClockWoodStage::Pulling,
                "pulling",
                "walking",
                10_144,
                None,
                Some(10_434),
            ),
        ] {
            let trip = ClockWoodTrip {
                stage,
                entity,
                cut_from,
                offcut,
                step_on: (stage == ClockWoodStage::Climbing).then_some([2, 3, 0]),
                from_milli: 8000,
                goal_milli: 4000,
                at_milli: 8000,
            };
            let mut value = serde_json::to_value(clock_state()).unwrap();
            value["stranded"] = serde_json::json!({
                "accounting": ClockStrandedAccounting::default(),
                "spaceling": {
                    "fight_id": 1, "slot": 0, "age_ticks": 600, "phase_tick": 0,
                    "phase": phase,
                    "position_milli": [7200, 0], "facing_right": true,
                    "flags": 0, "flights": 1, "knockdowns": 0, "wood_trip": trip
                }
            });
            let encoded = &value["stranded"]["spaceling"]["wood_trip"];
            assert_eq!(encoded["stage"], name);
            assert_eq!(
                encoded.get("step_on").is_some(),
                stage == ClockWoodStage::Climbing
            );
            assert_eq!(
                encoded.get("cut_from").map(|v| v.as_u64().unwrap()),
                cut_from
            );
            assert_eq!(encoded.get("offcut").map(|v| v.as_u64().unwrap()), offcut);
            let state = ClockState::from_json(&value.to_string()).unwrap();
            assert_eq!(
                state.stranded.unwrap().spaceling.unwrap().wood_trip,
                Some(trip)
            );
        }
    }

    #[test]
    fn workshop_diagnostics_round_trip_both_plank_routes() {
        use engine_common::{ClockPlankRoute, ClockStrandedAccounting, ClockWorkshopStage};
        for (route, name, travel) in [
            (ClockPlankRoute::Direct, "direct", None),
            (ClockPlankRoute::Sled, "sled", Some(913)),
        ] {
            let mut value = serde_json::to_value(clock_state()).unwrap();
            value["stranded"] = serde_json::json!({
                "accounting": ClockStrandedAccounting::default(),
                "spaceling": {
                    "fight_id": 1, "slot": 0, "age_ticks": 600, "phase_tick": 0,
                    "phase": "standing", "position_milli": [7200, 0], "facing_right": true,
                    "flags": 0, "flights": 1, "knockdowns": 0,
                    "workshop": {
                        "stage": "awaiting-pickup", "engine": 10001, "timber": 10434,
                        "remaining_ms": if travel.is_some() { 217 } else { 500 }, "firing": false,
                        "delivery": {
                            "route": name, "site": [3, 2, 0], "plank": 10144,
                            "target_mm": -4050, "pickup_mm": -3400, "error_mm": -7
                        }
                    }
                }
            });
            let workshop = &mut value["stranded"]["spaceling"]["workshop"];
            if let Some(distance) = travel {
                workshop["travel_mm"] = distance.into();
            }
            let state = ClockState::from_json(&value.to_string()).unwrap();
            let shop = state.stranded.unwrap().spaceling.unwrap().workshop.unwrap();
            assert_eq!(shop.stage, ClockWorkshopStage::AwaitingPickup);
            assert_eq!(shop.travel_mm, travel);
            assert_eq!(shop.delivery.unwrap().route, route);
            let encoded: serde_json::Value =
                serde_json::from_str(&state.to_json().unwrap()).unwrap();
            assert_eq!(
                encoded["stranded"]["spaceling"]["workshop"],
                value["stranded"]["spaceling"]["workshop"]
            );
        }
    }

    #[test]
    fn floor_modes_round_trip_as_explicit_diagnostics() {
        for mode in [
            engine_common::ClockFloorMode::Closed,
            engine_common::ClockFloorMode::DrainOpen,
            engine_common::ClockFloorMode::EventOwned,
        ] {
            let mut state = clock_state();
            state.floor = mode;
            let json = state.to_json().unwrap();
            assert!(json.contains(&format!("\"floor\":\"{}\"", mode.as_str())));
            assert_eq!(ClockState::from_json(&json).unwrap(), state);
        }
    }

    #[test]
    fn arena_diagnostics_round_trip_with_named_owners_and_refusals() {
        use engine_common::{
            ClockArenaAccounting, ClockArenaClaim, ClockArenaLimits, ClockArenaOwner,
            ClockArenaPopulation, ClockArenaRemap, ClockArenaState, ClockArenaStep,
            ClockArenaUnavailable,
        };
        let mut state = clock_state();
        let claim = |owner, resident, bodies| ClockArenaClaim {
            owner,
            resident,
            population: ClockArenaPopulation::new(bodies, bodies),
            budget: ClockArenaPopulation::new(4, 4),
        };
        state.arena = Some(ClockArenaState {
            evergreen: None,
            additional_evergreens: Vec::new(),
            accounting: ClockArenaAccounting {
                claims: 3,
                residents: 2,
                bodies: 7,
                colliders: 7,
                refused: 2,
                steps: 600,
                worlds: 1,
                layout_incompatible: true,
                last_remap: Some(ClockArenaRemap::Declined),
                ..ClockArenaAccounting::default()
            },
            claims: vec![
                claim(ClockArenaOwner::Soil, true, 1),
                claim(ClockArenaOwner::Fixture { index: 0 }, true, 3),
                claim(
                    ClockArenaOwner::Event {
                        event: ClockEventKind::Falling,
                    },
                    false,
                    0,
                ),
            ],
            floor: ClockArenaPopulation::new(3, 3),
            last_step: Some(ClockArenaStep {
                wall_us: 41,
                sleeping_bodies: 3,
                ..ClockArenaStep::default()
            }),
            limits: ClockArenaLimits {
                claims: 6,
                residents: 4,
                capacity: ClockArenaPopulation::new(255, 288),
            },
        });
        state.events.push(ClockEventInfo {
            kind: ClockEventKind::Falling,
            label: "Falling".into(),
            effect: "physics".into(),
            trigger: engine_common::ClockEventTrigger::Periodic,
            duration_ticks: 600,
            cooldown_ticks: 120,
            enabled: true,
            blocked_by_player: false,
            blocked_by_duck: false,
            blocked_by_crow: false,
            blocked_by_tanks: false,
            blocked_by_spider: false,
            blocked_by_chess: false,
            blocked_by_life: false,
            blocked_by_sheep: false,
            blocked_by_calendar: None,
            blocked_by_arena: Some(ClockArenaUnavailable::LayoutIncompatible),
            blocked_by_unknown_time: true,
            automatic_ready_at_tick: 0,
        });
        let json = state.to_json().unwrap();
        for named in [
            r#"{"kind":"soil"}"#,
            r#"{"kind":"fixture","index":0}"#,
            r#"{"kind":"event","event":"falling"}"#,
            r#""last_remap":{"kind":"declined"}"#,
            r#""blocked_by_arena":"layout-incompatible""#,
            r#""blocked_by_unknown_time":true"#,
        ] {
            assert!(json.contains(named), "{named} in {json}");
        }
        assert_eq!(ClockState::from_json(&json).unwrap(), state);
    }

    #[test]
    fn a_chess_visit_round_trips_with_its_birds_and_an_older_payload_has_none() {
        use engine_common::{
            ClockChessActor, ClockChessBird, ClockChessPhase, ClockChessPose, ClockChessState,
        };
        let mut state = clock_state();
        state.chess = Some(ClockChessState {
            visit_id: 3,
            match_number: 2,
            phase: ClockChessPhase::Playing,
            phase_tick: 245,
            actions: 17,
            board_milli: [-45_067, -201_600, 45_067, -111_467],
            actors: vec![
                ClockChessActor {
                    bird: ClockChessBird::Crow,
                    white: false,
                    pose: ClockChessPose::Waiting,
                    position_milli: [61_312, -201_600],
                    facing_right: false,
                    carrying: false,
                },
                ClockChessActor {
                    bird: ClockChessBird::Duck,
                    white: true,
                    pose: ClockChessPose::Moving,
                    position_milli: [-63_100, -194_660],
                    facing_right: true,
                    carrying: false,
                },
            ],
            elapsed_ticks: 2_400,
            remaining_ticks: 4_800,
            ending: Some(engine_common::ClockChessEnding::Next),
        });
        let json = state.to_json().unwrap();
        for named in [
            r#""phase":"playing""#,
            r#""bird":"crow""#,
            r#""bird":"duck""#,
            r#""pose":"moving""#,
            r#""pose":"waiting""#,
            r#""visit_id":3"#,
            r#""match_number":2"#,
            r#""elapsed_ticks":2400"#,
            r#""remaining_ticks":4800"#,
            r#""ending":"next""#,
        ] {
            assert!(json.contains(named), "{named} in {json}");
        }
        assert_eq!(ClockState::from_json(&json).unwrap(), state);
        // The visit's birds are its own: the duck's and the crows' states
        // say nothing of them.
        assert!(state.duck.is_none() && state.player_duck.is_none());
        assert_eq!(state.visiting_crows().count(), 0);

        // Each phase, bird and pose goes by its own name.
        for phase in [
            ClockChessPhase::Arriving,
            ClockChessPhase::Opening,
            ClockChessPhase::Placing,
            ClockChessPhase::Playing,
            ClockChessPhase::Clearing,
            ClockChessPhase::Closing,
            ClockChessPhase::Leaving,
        ] {
            let name = serde_json::to_value(phase).unwrap();
            assert_eq!(name.as_str(), Some(phase.as_str()));
        }
        for pose in [
            ClockChessPose::Arriving,
            ClockChessPose::Setting,
            ClockChessPose::Waiting,
            ClockChessPose::Moving,
            ClockChessPose::Won,
            ClockChessPose::Lost,
            ClockChessPose::Drawn,
            ClockChessPose::Packing,
            ClockChessPose::Leaving,
        ] {
            let name = serde_json::to_value(pose).unwrap();
            assert_eq!(name.as_str(), Some(pose.as_str()));
        }
        for bird in [ClockChessBird::Crow, ClockChessBird::Duck] {
            let name = serde_json::to_value(bird).unwrap();
            assert_eq!(name.as_str(), Some(bird.as_str()));
        }

        // A payload from before the visit's time was published has none of
        // it, and one from before the visit was published has no visit.
        let mut older: serde_json::Value = serde_json::from_str(&json).unwrap();
        let visit = older["chess"].as_object_mut().unwrap();
        for field in ["elapsed_ticks", "remaining_ticks", "ending"] {
            visit.remove(field);
        }
        let timeless = ClockState::from_json(&older.to_string()).unwrap();
        let timeless = timeless.chess.unwrap();
        assert_eq!(timeless.elapsed_ticks, 0);
        assert_eq!(timeless.remaining_ticks, 0);
        assert_eq!(timeless.ending, None);
        older.as_object_mut().unwrap().remove("chess");
        let older = ClockState::from_json(&older.to_string()).unwrap();
        assert_eq!(older.chess, None);
    }

    #[test]
    fn the_runs_chess_round_trips_and_each_ending_refusal_and_result_goes_by_its_name() {
        use engine_common::{
            ClockArenaUnavailable, ClockChessBird, ClockChessColor, ClockChessDecider,
            ClockChessDeparture, ClockChessEnding, ClockChessMatchState, ClockChessPositions,
            ClockChessRefusal, ClockChessRefused, ClockChessResult, ClockChessRunState,
        };
        let mut state = clock_state();
        state.chess_run = Some(ClockChessRunState {
            visits: 4,
            current_match: Some(ClockChessMatchState {
                number: 2,
                white: ClockChessBird::Duck,
                side_to_move: ClockChessColor::Black,
                move_number: 12,
                actions: 23,
                last_move: Some("e7e8q".into()),
                result: Some(ClockChessResult {
                    winner: Some(ClockChessColor::White),
                    by: ClockChessDecider::Checkmate,
                }),
                positions: ClockChessPositions {
                    crow: 7_943,
                    duck: 25_119,
                },
            }),
            last_departure: Some(ClockChessDeparture {
                visit_id: 3,
                tick: 52_000,
                elapsed_ticks: 36_000,
                ending: ClockChessEnding::TimeUp,
                cut_short: Some(ClockChessEnding::OutOfTime),
            }),
            last_refusal: Some(ClockChessRefused {
                tick: 53_000,
                refusal: ClockChessRefusal::Arena(ClockArenaUnavailable::Capacity),
            }),
        });
        let json = state.to_json().unwrap();
        for named in [
            r#""white":"duck""#,
            r#""side_to_move":"black""#,
            r#""move_number":12"#,
            r#""last_move":"e7e8q""#,
            r#""result":{"winner":"white","by":"checkmate"}"#,
            r#""positions":{"crow":7943,"duck":25119}"#,
            r#""ending":"time-up""#,
            r#""cut_short":"out-of-time""#,
            r#""refusal":{"arena":"capacity"}"#,
        ] {
            assert!(json.contains(named), "{named} in {json}");
        }
        assert_eq!(ClockState::from_json(&json).unwrap(), state);

        // Each ending, decider, refusal and side goes by its own name. A
        // refusal by the arena names the arena's reason within it.
        for ending in [
            ClockChessEnding::GameOver,
            ClockChessEnding::PlayStopped,
            ClockChessEnding::TimeUp,
            ClockChessEnding::SetupLate,
            ClockChessEnding::Taken,
            ClockChessEnding::CrowFloor,
            ClockChessEnding::Crow,
            ClockChessEnding::Duck,
            ClockChessEnding::Floor,
            ClockChessEnding::OutOfTime,
            ClockChessEnding::Next,
            ClockChessEnding::Player,
            ClockChessEnding::SwitchedOff,
            ClockChessEnding::Resized,
        ] {
            let name = serde_json::to_value(ending).unwrap();
            assert_eq!(name.as_str(), Some(ending.as_str()));
        }
        for decider in [
            ClockChessDecider::Checkmate,
            ClockChessDecider::Resignation,
            ClockChessDecider::Stalemate,
            ClockChessDecider::DeadPosition,
            ClockChessDecider::FivefoldRepetition,
            ClockChessDecider::SeventyFiveMoves,
            ClockChessDecider::ThreefoldClaim,
            ClockChessDecider::FiftyMoveClaim,
            ClockChessDecider::Timeout,
            ClockChessDecider::TimeoutVsInsufficientMaterial,
        ] {
            let name = serde_json::to_value(decider).unwrap();
            assert_eq!(name.as_str(), Some(decider.as_str()));
        }
        for refusal in [
            ClockChessRefusal::Busy,
            ClockChessRefusal::Player,
            ClockChessRefusal::Duck,
            ClockChessRefusal::Crow,
            ClockChessRefusal::Spider,
            ClockChessRefusal::Stranded,
            ClockChessRefusal::Event,
            ClockChessRefusal::TooSmall,
            ClockChessRefusal::NoRoom,
        ] {
            let name = serde_json::to_value(refusal).unwrap();
            assert_eq!(name.as_str(), Some(refusal.as_str()));
        }
        let arena = ClockChessRefusal::Arena(ClockArenaUnavailable::Residents);
        let name = serde_json::to_value(arena).unwrap();
        assert_eq!(name[arena.as_str()].as_str(), Some("residents"));
        for side in [ClockChessColor::White, ClockChessColor::Black] {
            let name = serde_json::to_value(side).unwrap();
            assert_eq!(name.as_str(), Some(side.as_str()));
        }

        // A payload from before the run's chess was published has none.
        let mut older: serde_json::Value = serde_json::from_str(&json).unwrap();
        older.as_object_mut().unwrap().remove("chess_run");
        let older = ClockState::from_json(&older.to_string()).unwrap();
        assert_eq!(older.chess_run, None);
    }

    #[test]
    fn digit_surface_diagnostics_round_trip_with_named_sources_and_reasons() {
        use engine_common::{
            ClockDigitSurface, ClockDigitSurfaceState, ClockSurfaceAccounting, ClockSurfaceChange,
            ClockSurfaceChangeKind, ClockSurfaceLimits, ClockSurfaceRetirement,
            ClockSurfaceRetirements, ClockSurfaceSource, ClockSurfaceSourceCount,
        };
        let mut state = clock_state();
        let change = |sequence, id, change| ClockSurfaceChange {
            sequence,
            tick: 420,
            id,
            change,
        };
        state.digit_surfaces = Some(ClockDigitSurfaceState {
            accounting: ClockSurfaceAccounting {
                live: 2,
                departing: 1,
                peak_live: 40,
                admitted: 41,
                handed_off: 3,
                departed: 2,
                retired: ClockSurfaceRetirements {
                    replaced: 38,
                    merged_away: 1,
                    ..ClockSurfaceRetirements::default()
                },
                sequence: 85,
            },
            sources: vec![ClockSurfaceSourceCount {
                source: ClockSurfaceSource::Slide,
                live: 2,
            }],
            sample: vec![ClockDigitSurface {
                id: 41,
                slot: 3,
                cell: [2, -1],
                source: ClockSurfaceSource::Slide,
                body: None,
                origin_milli: [1250, -380],
                angle_millidegrees: 0,
                scale_milli: 600,
                footprint_milli: [-400, -400, 400, 400],
                departing: true,
                opacity_milli: 1000,
                clip_milli: Some([-2000, 3400]),
            }],
            recent: vec![
                change(
                    83,
                    41,
                    ClockSurfaceChangeKind::Admitted {
                        slot: 3,
                        cell: [2, -1],
                        source: ClockSurfaceSource::Anchored,
                    },
                ),
                change(
                    84,
                    41,
                    ClockSurfaceChangeKind::HandedOff {
                        from: ClockSurfaceSource::Anchored,
                        to: ClockSurfaceSource::Slide,
                    },
                ),
                change(
                    85,
                    40,
                    ClockSurfaceChangeKind::Retired {
                        reason: ClockSurfaceRetirement::MergedAway,
                    },
                ),
            ],
            limits: ClockSurfaceLimits {
                live: 648,
                retained_changes: 1296,
                sample: 16,
                recent: 16,
            },
        });
        let json = state.to_json().unwrap();
        for named in [
            r#""source":"slide""#,
            r#"{"kind":"admitted","slot":3,"cell":[2,-1],"source":"anchored"}"#,
            r#"{"kind":"handed-off","from":"anchored","to":"slide"}"#,
            r#"{"kind":"retired","reason":"merged-away"}"#,
            r#""merged_away":1"#,
        ] {
            assert!(json.contains(named), "{named} in {json}");
        }
        assert_eq!(ClockState::from_json(&json).unwrap(), state);
        let mut older: serde_json::Value = serde_json::from_str(&json).unwrap();
        older.as_object_mut().unwrap().remove("digit_surfaces");
        let older = ClockState::from_json(&older.to_string()).unwrap();
        assert_eq!(older.digit_surfaces, None);
    }

    #[test]
    fn player_visit_has_separate_identity_and_does_not_impersonate_a_timed_event() {
        let mut state = clock_state();
        state.event_kind = None;
        state.phase = None;
        state.lifecycle = "idle".into();
        state.automatic_events_suspended = true;
        state.player_duck = Some(engine_common::ClockPlayerDuckState {
            session_id: 3,
            player: 2,
            phase: "running".into(),
            phase_tick: 120,
            move_milli: -750,
            jump_held: true,
            run_held: true,
            dive_held: false,
            swim_strokes: 3,
            swim_cooldown_ticks: 12,
            dive_ticks_left: 120,
            dive_recharging: false,
            facing_right: false,
            floor_open_milli: Some(650),
            submerged_milli: 450,
            velocity_milli: Some([-12000, 200]),
            duck: engine_common::ClockDuckState {
                visit: None,
                left_to_right: true,
                position_milli: Some([-200000, -100000]),
                grounded: false,
                jumps: 1,
                cleared_obstacles: 0,
                obstacle_count: 3,
                entrance_open_milli: 0,
                exit_open_milli: 1000,
                flaps: [
                    engine_common::ClockDuckFlapState {
                        generation: 2,
                        body_id: Some(2100),
                        requested_open_milli: 0,
                        open_milli: 1000,
                        hinge_milli: [-400000, -167600],
                        angle_milliradians: 1571,
                        hold: Some(engine_common::ClockDuckFlapHold::Attachment),
                        ..Default::default()
                    },
                    Default::default(),
                ],
                ledge: Default::default(),
                outcome: None,
                navigation: None,
            },
        });
        let round_trip = ClockState::from_json(&state.to_json().unwrap()).unwrap();
        assert_eq!(round_trip, state);
        assert!(round_trip.duck.is_none());
        assert_eq!(round_trip.player_duck.unwrap().player, 2);
    }

    #[test]
    fn rain_diagnostics_settings_and_named_trigger_round_trip() {
        use engine_common::{
            ClockRainAmount, ClockRainDuckPhase, ClockRainState, ClockRainStrike,
            ClockStrikeTarget, ClockWaterProfile,
        };
        let mut state = clock_state();
        state.event_kind = Some(ClockEventKind::Rain);
        state.floor = engine_common::ClockFloorMode::EventOwned;
        state.phase = Some("raining".into());
        state.settings.rain_amount = ClockRainAmount::Varied;
        state.rain = Some(ClockRainState {
            water_profile: ClockWaterProfile::CandidateV1,
            stream_breakups: 14,
            duck_course: false,
            duck_joined: false,
            seed: 42,
            amount: ClockRainAmount::Heavy,
            requested_microunits: 10_000_000,
            scheduled_microunits: 5_000_000,
            injected_microunits: 5_000_000,
            pooled_microunits: 3_000_000,
            in_flight_microunits: 1_000_000,
            drained_microunits: 1_000_000,
            reclaimed_microunits: 0,
            parcels: 126,
            source_limited_ticks: 2,
            water_limited_ticks: 0,
            drain_splash_bursts: 4,
            drain_splash_microunits: 50_000,
            drain_splash_suppressed: 1,
            surface_digits: [Some(1), Some(2), Some(3), Some(4)],
            surface_water_microunits: 100_000,
            drip_parcels_emitted: 123,
            surface_impacts: 45,
            surface_change_pending: false,
            surface_change_deferrals: 0,
            floor_open_milli: 650,
            floor_load_milli: 13_000,
            floor_motion_deferrals: 0,
            floor_clearance_holds: 30,
            entry_depth_milli: 21_000,
            required_depth_milli: 12_000,
            duck_phase: ClockRainDuckPhase::Floating,
            duck_spawns: 1,
            duck_position_milli: Some([100_000, -110_000]),
            duck_velocity_milli: Some([-20_000, 1000]),
            duck_angle_milli: Some(32),
            submerged_milli: 450,
            door_open_milli: 0,
            strikes_planned: 4,
            strikes: 2,
            flash_milli: 720,
            last_strike: Some(ClockRainStrike {
                tick: 640,
                strokes: 3,
                top_milli: [-120_000, 201_600],
                ground_milli: [-95_500, 105_600],
                target: ClockStrikeTarget::Digit,
            }),
        });
        assert_eq!(
            ClockState::from_json(&state.to_json().unwrap()).unwrap(),
            state
        );
        let request = ClockTriggerRequest::new(&state, ClockEventKind::Rain);
        assert_eq!(
            ClockTriggerRequest::from_json(&request.to_json().unwrap()).unwrap(),
            request
        );
        assert_eq!(ClockEventKind::DigitSlide as u8, 5);
        assert_eq!(ClockEventKind::Rain as u8, 6);
        let mut value = serde_json::to_value(&state).unwrap();
        for field in [
            "water_profile",
            "stream_breakups",
            "drain_splash_bursts",
            "drain_splash_microunits",
            "drain_splash_suppressed",
            "surface_digits",
            "surface_water_microunits",
            "drip_parcels_emitted",
            "surface_impacts",
            "surface_change_pending",
            "surface_change_deferrals",
            "floor_open_milli",
            "floor_load_milli",
            "floor_motion_deferrals",
            "floor_clearance_holds",
            "strikes_planned",
            "strikes",
            "flash_milli",
            "last_strike",
        ] {
            value["rain"].as_object_mut().unwrap().remove(field);
        }
        let older = ClockState::from_json(&value.to_string())
            .unwrap()
            .rain
            .unwrap();
        assert_eq!(older.water_profile, ClockWaterProfile::BaselineV1);
        assert_eq!(older.stream_breakups, 0);
        assert_eq!(older.surface_digits, [None; 4]);
        assert_eq!(older.surface_water_microunits, 0);
        assert_eq!(older.drip_parcels_emitted, 0);
        assert_eq!(older.surface_impacts, 0);
        assert_eq!(older.drain_splash_bursts, 0);
        assert_eq!(older.drain_splash_microunits, 0);
        assert_eq!(older.drain_splash_suppressed, 0);
        assert!(!older.surface_change_pending);
        assert_eq!(older.surface_change_deferrals, 0);
        assert_eq!(older.floor_open_milli, 0);
        assert_eq!(older.floor_load_milli, 0);
        assert_eq!(older.floor_motion_deferrals, 0);
        assert_eq!(older.floor_clearance_holds, 0);
        assert_eq!(
            (older.strikes_planned, older.strikes, older.flash_milli),
            (0, 0, 0)
        );
        assert!(older.last_strike.is_none());
        assert_eq!(older.injected_microunits, 5_000_000);
        value.as_object_mut().unwrap().remove("rain");
        assert!(
            ClockState::from_json(&value.to_string())
                .unwrap()
                .rain
                .is_none()
        );
        value["schema_version"] = 8.into();
        assert!(ClockState::from_json(&value.to_string()).is_err());
    }

    #[test]
    fn message_protocol_validates_text_versions_and_required_guards() {
        let state = clock_state();
        let request = ClockMessageRequest::new(&state, "hello, pi!".parse().unwrap());
        let json = request.to_json().unwrap();
        assert!(json.contains("HELLO, PI!"));
        assert_eq!(ClockMessageRequest::from_json(&json).unwrap(), request);
        for invalid in ["", "   ", "a\nb", "é", &"A".repeat(33)] {
            let mut value = serde_json::to_value(&request).unwrap();
            value["message"] = invalid.into();
            assert!(ClockMessageRequest::from_json(&value.to_string()).is_err());
        }
        for field in [
            "schema_version",
            "expected_scenario_revision",
            "expected_message",
            "message",
        ] {
            let mut value = serde_json::to_value(&request).unwrap();
            value.as_object_mut().unwrap().remove(field);
            assert!(ClockMessageRequest::from_json(&value.to_string()).is_err());
        }
        let mut stale = request;
        stale.schema_version -= 1;
        assert!(stale.to_json().is_err());
        assert!(ClockMessageRequest::from_json(&serde_json::to_string(&stale).unwrap()).is_err());
    }

    #[test]
    fn message_wait_checks_the_applied_value_not_just_queue_acknowledgement() {
        let mut state = clock_state();
        let request = ClockMessageRequest::new(&state, "HELLO!".parse().unwrap());
        assert!(!message_applied(&request, &state));
        state.settings.marquee_message = request.message;
        state.settings_pending = true;
        assert!(!message_applied(&request, &state));
        state.settings_pending = false;
        assert!(message_applied(&request, &state));
    }

    #[test]
    fn event_state_round_trips_and_waits_match_kind_phase_and_lifecycle_separately() {
        let mut state = clock_state();
        assert_eq!(
            ClockState::from_json(&state.to_json().unwrap()).unwrap(),
            state
        );
        let predicate = ClockStatePredicate {
            scenario_revision: 7,
            lifecycle: Some("active".into()),
            event_kind: Some(ClockEventKind::ColorCycle),
            phase: Some("cycling".into()),
            event_id: Some(3),
            min_phase_tick: 60,
        };
        assert!(predicate.matches(&state));
        for mismatch in [
            ClockStatePredicate {
                scenario_revision: 8,
                ..predicate.clone()
            },
            ClockStatePredicate {
                lifecycle: Some("idle".into()),
                ..predicate.clone()
            },
            ClockStatePredicate {
                event_kind: Some(ClockEventKind::Falling),
                ..predicate.clone()
            },
            ClockStatePredicate {
                phase: Some("reforming".into()),
                ..predicate.clone()
            },
            ClockStatePredicate {
                event_id: Some(4),
                ..predicate.clone()
            },
            ClockStatePredicate {
                min_phase_tick: 61,
                ..predicate.clone()
            },
        ] {
            assert!(!mismatch.matches(&state));
        }
        state.lifecycle = "idle".into();
        state.event_kind = None;
        state.phase = None;
        assert_eq!(
            ClockState::from_json(&state.to_json().unwrap()).unwrap(),
            state
        );
        assert!(!predicate.matches(&state));
        assert!(
            ClockStatePredicate {
                lifecycle: Some("idle".into()),
                event_kind: None,
                phase: None,
                ..predicate
            }
            .matches(&state)
        );
    }

    #[test]
    fn triggers_require_both_guards_and_a_supported_schema() {
        let request = ClockTriggerRequest {
            schema_version: CLOCK_STATE_SCHEMA_VERSION,
            event: ClockEventKind::Falling,
            expected_scenario_revision: 7,
            expected_event_id: 3,
            crow_count: None,
            flat_stage: None,
            entry_side: None,
        };
        assert_eq!(
            ClockTriggerRequest::from_json(&request.to_json().unwrap()).unwrap(),
            request
        );
        let staged_crow = ClockTriggerRequest {
            crow_count: Some(3),
            event: ClockEventKind::Crow,
            ..request.clone()
        };
        assert_eq!(
            ClockTriggerRequest::from_json(&staged_crow.to_json().unwrap()).unwrap(),
            staged_crow
        );
        let bad_crow = ClockTriggerRequest {
            crow_count: Some(5),
            ..staged_crow
        };
        assert!(bad_crow.validate().is_err());
        let staged_duck = ClockTriggerRequest {
            event: ClockEventKind::Duck,
            flat_stage: Some(true),
            entry_side: Some(crate::DirectorExitSide::Left),
            ..request.clone()
        };
        assert_eq!(
            ClockTriggerRequest::from_json(&staged_duck.to_json().unwrap()).unwrap(),
            staged_duck
        );
        let bad_entry = ClockTriggerRequest {
            entry_side: Some(crate::DirectorExitSide::Auto),
            ..staged_duck
        };
        assert!(bad_entry.validate().is_err());
        for json in [
            r#"{"schema_version":1}"#,
            r#"{"schema_version":2,"expected_scenario_revision":7,"expected_event_id":3}"#,
            r#"{"schema_version":1,"event":"falling","expected_scenario_revision":7,"expected_event_id":3}"#,
            r#"{"schema_version":2,"event":"unknown","expected_scenario_revision":7,"expected_event_id":3}"#,
            r#"{"schema_version":3,"event":"falling","expected_scenario_revision":7,"expected_event_id":3}"#,
            r#"{"schema_version":4,"event":"falling","expected_scenario_revision":7,"expected_event_id":3}"#,
            r#"{"schema_version":5,"event":"falling","expected_scenario_revision":7,"expected_event_id":3}"#,
        ] {
            assert!(ClockTriggerRequest::from_json(json).is_err());
        }
    }

    #[test]
    fn meltdown_diagnostics_and_named_trigger_round_trip() {
        let mut state = clock_state();
        state.event_kind = Some(ClockEventKind::Meltdown);
        state.phase = Some("draining".into());
        state.meltdown = Some(engine_common::ClockMeltdownState {
            water_profile: engine_common::ClockWaterProfile::CandidateV1,
            stream_breakups: 9,
            initial_cells: 70,
            initial_microunits: 70_000_000,
            solid_microunits: 0,
            water_columns: 60,
            pooled_microunits: 30_000_000,
            spilling_microunits: 5_000_000,
            displaced_microunits: 2_000_000,
            spill_parcels: 12,
            capacity_limited_ticks: 3,
            drain_splash_bursts: 5,
            drain_splash_microunits: 75_000,
            drain_splash_suppressed: 2,
            drained_microunits: 35_000_000,
            exited_solid_microunits: 1_000_000,
            floor_open_milli: 420,
            floor_load_milli: 2_800,
            floor_motion_deferrals: 2,
            ..Default::default()
        });
        assert_eq!(
            ClockState::from_json(&state.to_json().unwrap()).unwrap(),
            state
        );
        let request = ClockTriggerRequest::new(&state, ClockEventKind::Meltdown);
        assert_eq!(
            ClockTriggerRequest::from_json(&request.to_json().unwrap()).unwrap(),
            request
        );
        let mut legacy = serde_json::to_value(&state).unwrap();
        let material = legacy["meltdown"].as_object_mut().unwrap();
        for field in [
            "water_profile",
            "stream_breakups",
            "initial_microunits",
            "solid_microunits",
            "spilling_microunits",
            "displaced_microunits",
            "spill_parcels",
            "capacity_limited_ticks",
            "drain_splash_bursts",
            "drain_splash_microunits",
            "drain_splash_suppressed",
            "exited_solid_microunits",
            "floor_open_milli",
            "floor_load_milli",
            "floor_motion_deferrals",
        ] {
            material.remove(field);
        }
        let restored: ClockState = serde_json::from_value(legacy).unwrap();
        let material = restored.meltdown.unwrap();
        assert_eq!(
            material.water_profile,
            engine_common::ClockWaterProfile::BaselineV1
        );
        assert_eq!(material.stream_breakups, 0);
        assert_eq!(material.initial_microunits, 0);
        assert_eq!(material.solid_microunits, 0);
        assert_eq!(material.spilling_microunits, 0);
        assert_eq!(material.displaced_microunits, 0);
        assert_eq!(material.spill_parcels, 0);
        assert_eq!(material.capacity_limited_ticks, 0);
        assert_eq!(material.drain_splash_bursts, 0);
        assert_eq!(material.drain_splash_microunits, 0);
        assert_eq!(material.drain_splash_suppressed, 0);
        assert_eq!(material.exited_solid_microunits, 0);
        assert_eq!(material.floor_open_milli, 0);
        assert_eq!(material.floor_load_milli, 0);
        assert_eq!(material.floor_motion_deferrals, 0);
    }

    #[test]
    fn coins_diagnostics_and_phase_waits_round_trip() {
        let mut state = clock_state();
        let request = ClockTriggerRequest::new(&state, ClockEventKind::Coins);
        assert_eq!(
            ClockTriggerRequest::from_json(&request.to_json().unwrap()).unwrap(),
            request
        );
        assert!(!request.started_predicate().matches(&state));
        state.event_id += 1;
        state.lifecycle = "active".into();
        state.event_kind = Some(ClockEventKind::Coins);
        state.coins = Some(engine_common::ClockCoinsState {
            cells: 88,
            live_cells: 85,
            max_cells: 239,
            shared_arena: false,
            taken: 3,
            magpie: Some(engine_common::ClockMagpieState {
                phase: engine_common::ClockMagpiePhase::Leaving,
                phase_tick: 40,
                position_milli: [120_000, -150_000],
                facing_right: true,
                home_right: true,
                target: None,
                carrying: true,
                trips: 2,
                abandoned: 0,
            }),
        });
        for phase in ["minting", "cascading", "gathering", "reforming"] {
            state.phase = Some(phase.into());
            state.phase_tick = 12;
            let predicate = ClockStatePredicate {
                phase: Some(phase.into()),
                min_phase_tick: 12,
                ..request.started_predicate()
            };
            assert!(predicate.matches(&state));
            assert_eq!(
                ClockState::from_json(&state.to_json().unwrap()).unwrap(),
                state
            );
        }
        assert_eq!(ClockEventKind::Coins as u8, 14);
        let mut value = serde_json::to_value(&state).unwrap();
        value.as_object_mut().unwrap().remove("coins");
        assert!(
            ClockState::from_json(&value.to_string())
                .unwrap()
                .coins
                .is_none()
        );
    }

    #[test]
    fn a_wait_for_the_chess_visit_matches_its_phases_and_no_other_events_of_the_same_name() {
        use engine_common::ClockChessPhase;
        let mut state = clock_state();
        let request = ClockTriggerRequest::new(&state, ClockEventKind::Chess);
        assert!(!request.started_predicate().matches(&state));
        // The visit holds the event slot, which reports its phases.
        state.event_id += 1;
        state.lifecycle = "active".into();
        state.event_kind = Some(ClockEventKind::Chess);
        assert!(request.started_predicate().matches(&state));
        for phase in [
            ClockChessPhase::Arriving,
            ClockChessPhase::Opening,
            ClockChessPhase::Placing,
            ClockChessPhase::Playing,
            ClockChessPhase::Clearing,
            ClockChessPhase::Closing,
            ClockChessPhase::Leaving,
        ] {
            let name = phase.as_str();
            state.phase = Some(name.into());
            state.phase_tick = 30;
            let chess = ClockStatePredicate {
                phase: Some(name.into()),
                min_phase_tick: 30,
                ..request.started_predicate()
            };
            assert!(chess.matches(&state), "{name}");
            // The duck's event opens, Rain clears, and the crows and the
            // spider leave, by the same names, but a wait for any of them
            // does not match the birds'.
            for kind in [
                ClockEventKind::Duck,
                ClockEventKind::Rain,
                ClockEventKind::Crow,
                ClockEventKind::Spider,
            ] {
                let other = ClockStatePredicate {
                    event_kind: Some(kind),
                    lifecycle: None,
                    ..chess.clone()
                };
                assert!(!other.matches(&state), "{kind:?} {name}");
            }
        }
    }

    #[test]
    fn explosion_diagnostics_and_phase_waits_round_trip() {
        let mut state = clock_state();
        let request = ClockTriggerRequest::new(&state, ClockEventKind::Explosion);
        assert_eq!(
            ClockTriggerRequest::from_json(&request.to_json().unwrap()).unwrap(),
            request
        );
        assert!(!request.started_predicate().matches(&state));
        state.event_id += 1;
        state.lifecycle = "active".into();
        state.event_kind = Some(ClockEventKind::Explosion);
        state.explosion = Some(engine_common::ClockExplosionState {
            cells: 80,
            live_cells: 80,
            max_cells: 119,
            shared_arena: true,
        });
        for phase in ["warning", "exploding", "reforming"] {
            state.phase = Some(phase.into());
            state.phase_tick = 12;
            let predicate = ClockStatePredicate {
                phase: Some(phase.into()),
                min_phase_tick: 12,
                ..request.started_predicate()
            };
            assert!(predicate.matches(&state));
            assert!(
                !ClockStatePredicate {
                    min_phase_tick: 13,
                    ..predicate
                }
                .matches(&state)
            );
            assert_eq!(
                ClockState::from_json(&state.to_json().unwrap()).unwrap(),
                state
            );
        }
        assert_eq!(ClockEventKind::Explosion as u8, 8);
        let mut old_request = request.clone();
        old_request.schema_version = 18;
        assert!(old_request.to_json().is_err());
        let mut value = serde_json::to_value(&state).unwrap();
        value.as_object_mut().unwrap().remove("explosion");
        assert!(
            ClockState::from_json(&value.to_string())
                .unwrap()
                .explosion
                .is_none()
        );
    }

    #[test]
    fn crow_admission_waits_track_its_own_phase_and_identity_during_other_events() {
        let mut state = clock_state();
        let request = ClockTriggerRequest::new(&state, ClockEventKind::Crow);
        assert_eq!(
            ClockTriggerRequest::from_json(&request.to_json().unwrap()).unwrap(),
            request
        );
        let started = request.started_predicate();
        assert!(!started.matches(&state));
        state.event_id += 1;
        state.crow = Some(engine_common::ClockCrowState {
            visit_id: state.event_id,
            member: 0,
            phase: engine_common::ClockCrowPhase::Entering,
            water_tolerance: engine_common::ClockCrowWaterTolerance::Shy,
            phase_tick: 0,
            age_ticks: 0,
            position_milli: [10_000, 120_000],
            facing_right: true,
            target: Some([2, 1, 0]),
            treetop_body: None,
            ground_target_milli: None,
            ground_visits: 0,
            pecks: 0,
            wetness_milli: 0,
            wet_departures: 0,
            hops: 0,
            escapes: 0,
        });
        for lifecycle in ["cooldown", "idle", "active"] {
            state.lifecycle = lifecycle.into();
            assert!(started.matches(&state));
        }
        state.event_id += 1;
        let crow = state.crow.as_mut().unwrap();
        crow.phase = engine_common::ClockCrowPhase::Perched;
        crow.phase_tick = 12;
        crow.age_ticks = 112;
        let predicate = ClockStatePredicate {
            phase: Some("perched".into()),
            min_phase_tick: 12,
            ..started
        };
        assert!(predicate.matches(&state));
        assert!(
            !ClockStatePredicate {
                min_phase_tick: 13,
                ..predicate.clone()
            }
            .matches(&state)
        );
        assert!(
            !ClockStatePredicate {
                event_id: Some(state.event_id),
                ..predicate.clone()
            }
            .matches(&state)
        );
        assert!(
            !ClockStatePredicate {
                scenario_revision: 9,
                ..predicate.clone()
            }
            .matches(&state)
        );
        assert_eq!(
            ClockState::from_json(&state.to_json().unwrap()).unwrap(),
            state
        );
        assert_eq!(ClockEventKind::Crow as u8, 7);
        let mut older = serde_json::to_value(&state).unwrap();
        older["crow"]
            .as_object_mut()
            .unwrap()
            .remove("water_tolerance");
        assert_eq!(
            ClockState::from_json(&older.to_string())
                .unwrap()
                .crow
                .unwrap()
                .water_tolerance,
            engine_common::ClockCrowWaterTolerance::Shy
        );
        state.crow = None;
        assert!(!predicate.matches(&state));
        let mut value = serde_json::to_value(&state).unwrap();
        value.as_object_mut().unwrap().remove("crow");
        assert!(
            ClockState::from_json(&value.to_string())
                .unwrap()
                .crow
                .is_none()
        );
    }

    #[test]
    fn crow_waits_match_one_crow_of_the_visit_and_older_payloads_hold_one() {
        use engine_common::ClockCrowPhase::{Hopping, Perched};
        let mut state = clock_state();
        let started = ClockTriggerRequest::new(&state, ClockEventKind::Crow).started_predicate();
        state.event_id += 1;
        let crow = |member, phase, phase_tick| engine_common::ClockCrowState {
            visit_id: state.event_id,
            member,
            water_tolerance: engine_common::ClockCrowWaterTolerance::Shy,
            phase,
            phase_tick,
            age_ticks: 300,
            position_milli: [10_000 * i32::from(member), 120_000],
            facing_right: true,
            target: None,
            treetop_body: None,
            ground_target_milli: None,
            ground_visits: 0,
            pecks: 0,
            wetness_milli: 0,
            wet_departures: 0,
            hops: 0,
            escapes: 0,
        };
        // Crow 1 has left: the others keep their members.
        state.crows = vec![
            crow(0, Perched, 5),
            crow(2, Hopping, 40),
            crow(3, Perched, 30),
        ];
        state.crow = Some(state.crows[0]);
        assert!(started.matches(&state));
        let perched = ClockStatePredicate {
            phase: Some("perched".into()),
            min_phase_tick: 20,
            ..started.clone()
        };
        assert!(perched.matches(&state), "crow 3 is perched long enough");
        // No crow has been perched for 40 ticks, though one has been hopping
        // that long.
        let longer = ClockStatePredicate {
            min_phase_tick: 40,
            ..perched.clone()
        };
        assert!(!longer.matches(&state));
        assert!(
            !ClockStatePredicate {
                event_id: Some(state.event_id + 1),
                ..perched.clone()
            }
            .matches(&state)
        );
        state.crows.pop();
        assert!(!perched.matches(&state), "crow 3 has left");
        assert_eq!(
            ClockState::from_json(&state.to_json().unwrap()).unwrap(),
            state
        );
        // An older payload has neither the crows nor their members: its one
        // crow is the visit's first.
        let mut older = serde_json::to_value(&state).unwrap();
        older.as_object_mut().unwrap().remove("crows");
        older["crow"].as_object_mut().unwrap().remove("member");
        let older = ClockState::from_json(&older.to_string()).unwrap();
        assert!(older.crows.is_empty());
        assert_eq!(
            older.visiting_crows().copied().collect::<Vec<_>>(),
            [state.crows[0]]
        );
        assert!(started.matches(&older));
        assert!(!perched.matches(&older));
        state.crows.clear();
        state.crow = None;
        assert!(!started.matches(&state));
        assert_eq!(state.visiting_crows().count(), 0);
    }

    #[test]
    fn duck_diagnostics_and_named_trigger_round_trip() {
        let mut state = clock_state();
        state.event_kind = Some(ClockEventKind::Rain);
        state.phase = Some("raining".into());
        state.duck = Some(engine_common::ClockDuckState {
            visit: Some(engine_common::ClockDuckVisitState {
                visit_id: 0,
                phase: engine_common::ClockDuckPhase::Resetting,
                phase_tick: 20,
                tick: 1700,
                submerged_milli: 0,
                velocity_milli: None,
            }),
            left_to_right: false,
            position_milli: None,
            grounded: false,
            jumps: 3,
            cleared_obstacles: 3,
            obstacle_count: 3,
            entrance_open_milli: 0,
            exit_open_milli: 700,
            flaps: Default::default(),
            ledge: Default::default(),
            outcome: Some(engine_common::ClockDuckOutcome::Exited),
            navigation: Some(engine_common::ClockDuckNavigationState {
                flap_detour: engine_common::ClockDuckFlapDetourState {
                    phase: engine_common::ClockDuckFlapDetourPhase::Perching,
                    attempts: 1,
                    ticks: 110,
                    perch_ticks: 12,
                    ..Default::default()
                },
                ledge: engine_common::ClockDuckAutoLedgeState {
                    attempts: 2,
                    completed: 1,
                    failed: 1,
                    outcome: Some(engine_common::ClockDuckAutoLedgeOutcome::Climbed),
                    ..Default::default()
                },
                recovery: engine_common::ClockDuckRecoveryState {
                    active: true,
                    interrupted_jumps: 2,
                    recoveries: 1,
                    ticks: 60,
                    no_target_ticks: 3,
                    target_surface: Some(2),
                    ..Default::default()
                },
                water: engine_common::ClockDuckWaterState {
                    interruptions: 1,
                    recoveries: 1,
                    paddling_ticks: 150,
                    recovering_ticks: 25,
                    target_surface: None,
                },
                jump_profile: engine_common::ClockDuckJumpProfile::Flowing,
                course_seed: 42,
                behavior: engine_common::ClockDuckBehavior::SeekingSupport,
                facing_right: false,
                wall_tags: [2, 2],
                calibrated_jumps: 2,
                speed_samples: 9,
                jump_height_milli: Some(35_000),
                flight_ticks: Some(51),
                run_speed_milli: Some(160_000),
                target_obstacle: None,
                spawned_ticks: 1650,
                exit_visible: true,
                body_radius_milli: 8000,
                planning: Some(engine_common::ClockDuckPlanningState {
                    pattern: engine_common::ClockDuckCoursePattern::Shortcut,
                    surface_count: 5,
                    support: Some(1),
                    plan: Some(engine_common::ClockDuckPlanState {
                        source: 1,
                        target: 2,
                        takeoff_milli: [-100_000, -150_000],
                        landing_milli: [0, -140_000],
                        flight_ticks: 45,
                        cruise_speed_milli: 120_000,
                        running_takeoff: true,
                        next_target: Some(3),
                    }),
                    confirmed_landings: 10,
                    undershoots: 1,
                    overshoots: 0,
                    wrong_surface_landings: 0,
                    rejected_plans: 1,
                    rejection: Some(engine_common::ClockDuckRejection::OutOfRange),
                    acceleration_milli: Some(960_000),
                    generation_attempts: 2,
                    fallback_course: false,
                    running_jumps: 10,
                    flowing_fallbacks: 1,
                    moving_landings: 10,
                    skipped_platforms: 2,
                }),
            }),
        });
        assert_eq!(
            ClockState::from_json(&state.to_json().unwrap()).unwrap(),
            state
        );
        let predicate = ClockStatePredicate {
            scenario_revision: state.scenario_revision,
            lifecycle: None,
            event_kind: Some(ClockEventKind::Duck),
            phase: Some("resetting".into()),
            event_id: Some(state.event_id),
            min_phase_tick: 20,
        };
        assert!(predicate.matches(&state));
        assert!(
            !ClockStatePredicate {
                min_phase_tick: 21,
                ..predicate.clone()
            }
            .matches(&state)
        );
        assert!(
            !ClockStatePredicate {
                event_kind: Some(ClockEventKind::Rain),
                ..predicate.clone()
            }
            .matches(&state)
        );
        assert!(
            !ClockStatePredicate {
                phase: Some("raining".into()),
                ..predicate.clone()
            }
            .matches(&state)
        );
        let mut departed = state.clone();
        departed.duck = None;
        assert!(!predicate.matches(&departed));
        let request = ClockTriggerRequest::new(&state, ClockEventKind::Duck);
        let started = request.started_predicate();
        assert!(
            !started.matches(&state),
            "no admission before the next event ID"
        );
        state.event_id += 1;
        state.event_kind = None;
        state.phase = None;
        for lifecycle in ["cooldown", "idle"] {
            state.lifecycle = lifecycle.into();
            assert!(
                started.matches(&state),
                "visit exists without an active animation"
            );
        }
        assert_eq!(
            ClockTriggerRequest::new(&state, ClockEventKind::Rain)
                .started_predicate()
                .lifecycle
                .as_deref(),
            Some("active")
        );
        assert_eq!(
            ClockTriggerRequest::from_json(&request.to_json().unwrap()).unwrap(),
            request
        );
        // The two-profile diagnostics remain additive to the careful planner.
        let mut careful_payload = serde_json::to_value(&state).unwrap();
        let navigation = careful_payload["duck"]["navigation"]
            .as_object_mut()
            .unwrap();
        navigation.remove("jump_profile");
        navigation.remove("recovery");
        navigation.remove("ledge");
        navigation.remove("flap_detour");
        let planning = navigation["planning"].as_object_mut().unwrap();
        for field in [
            "running_jumps",
            "flowing_fallbacks",
            "moving_landings",
            "skipped_platforms",
            "pattern",
        ] {
            planning.remove(field);
        }
        let plan = planning["plan"].as_object_mut().unwrap();
        plan.remove("running_takeoff");
        plan.remove("next_target");
        let older = ClockState::from_json(&careful_payload.to_string()).unwrap();
        let navigation = older.duck.unwrap().navigation.unwrap();
        assert_eq!(
            navigation.flap_detour,
            engine_common::ClockDuckFlapDetourState::default()
        );
        assert_eq!(
            navigation.ledge,
            engine_common::ClockDuckAutoLedgeState::default()
        );
        assert_eq!(
            navigation.recovery,
            engine_common::ClockDuckRecoveryState::default()
        );
        assert_eq!(
            navigation.jump_profile,
            engine_common::ClockDuckJumpProfile::Careful
        );
        let planning = navigation.planning.unwrap();
        assert_eq!(
            planning.pattern,
            engine_common::ClockDuckCoursePattern::Platforms
        );
        assert_eq!(planning.skipped_platforms, 0);
        assert_eq!(
            (
                planning.running_jumps,
                planning.flowing_fallbacks,
                planning.moving_landings
            ),
            (0, 0, 0)
        );
        assert!(!planning.plan.unwrap().running_takeoff);
        assert_eq!(planning.plan.unwrap().next_target, None);
        // Navigation is an additive schema-8 field; older clients/recordings
        // can still exchange the original Duck diagnostics.
        let mut old_payload = serde_json::to_value(&state).unwrap();
        old_payload["duck"]
            .as_object_mut()
            .unwrap()
            .remove("navigation");
        old_payload["duck"].as_object_mut().unwrap().remove("flaps");
        old_payload["duck"].as_object_mut().unwrap().remove("ledge");
        state.duck.as_mut().unwrap().navigation = None;
        assert_eq!(
            ClockState::from_json(&old_payload.to_string()).unwrap(),
            state
        );
    }

    #[test]
    fn digit_slide_diagnostics_trigger_metadata_and_guards_round_trip() {
        let mut state = clock_state();
        state.event_kind = Some(ClockEventKind::DigitSlide);
        state.phase = Some("sliding".into());
        state.digit_slide = Some(engine_common::ClockDigitSlideState {
            from_digits: [Some(2), Some(3), Some(5), Some(9)],
            to_digits: [Some(0); 4],
            changed_slots: [true; 4],
            progress_milli: 500,
            preview: false,
        });
        state.events.push(ClockEventInfo {
            kind: ClockEventKind::DigitSlide,
            label: "Digit Slide".into(),
            effect: "digit-geometry".into(),
            trigger: engine_common::ClockEventTrigger::TimeChange,
            duration_ticks: 48,
            cooldown_ticks: 120,
            enabled: true,
            blocked_by_player: false,
            blocked_by_duck: false,
            blocked_by_crow: false,
            blocked_by_tanks: false,
            blocked_by_spider: false,
            blocked_by_chess: false,
            blocked_by_life: false,
            blocked_by_sheep: false,
            blocked_by_calendar: None,
            blocked_by_arena: None,
            blocked_by_unknown_time: false,
            automatic_ready_at_tick: 0,
        });
        assert_eq!(
            ClockState::from_json(&state.to_json().unwrap()).unwrap(),
            state
        );
        let request = ClockTriggerRequest::new(&state, ClockEventKind::DigitSlide);
        assert_eq!(
            ClockTriggerRequest::from_json(&request.to_json().unwrap()).unwrap(),
            request
        );
        for version in 1..CLOCK_STATE_SCHEMA_VERSION {
            let mut stale = request.clone();
            stale.schema_version = version;
            assert!(
                ClockTriggerRequest::from_json(&serde_json::to_string(&stale).unwrap()).is_err()
            );
        }
    }

    #[test]
    fn marquee_diagnostics_settings_and_named_trigger_round_trip() {
        for preset in engine_common::ClockMarqueePreset::ALL {
            let mut state = clock_state();
            state.settings.marquee_preset = preset;
            state.event_kind = Some(ClockEventKind::Marquee);
            state.phase = Some("presenting".into());
            state.marquee = Some(engine_common::ClockMarqueeState {
                preset,
                content: "SPACE WARS".into(),
                cell_count: 150,
                group_count: 10,
                progress_milli: 400,
                scrolling: true,
                waving: true,
                rotation_target: None,
                lighting: "sweep".into(),
            });
            assert_eq!(
                ClockState::from_json(&state.to_json().unwrap()).unwrap(),
                state
            );
            let request = ClockTriggerRequest::new(&state, ClockEventKind::Marquee);
            assert_eq!(
                ClockTriggerRequest::from_json(&request.to_json().unwrap()).unwrap(),
                request
            );
        }
    }

    #[test]
    fn calendar_trigger_and_wait_guard_identity_and_each_fade() {
        let mut state = clock_state();
        let request = ClockTriggerRequest::new(&state, ClockEventKind::Calendar);
        assert_eq!(
            ClockTriggerRequest::from_json(&request.to_json().unwrap()).unwrap(),
            request
        );
        assert!(!request.started_predicate().matches(&state));
        state.event_id += 1;
        state.lifecycle = "active".into();
        state.event_kind = Some(ClockEventKind::Calendar);
        for (phase, ticks, opacity_milli) in [
            ("opening", 30, 500),
            ("presenting", 90, 1000),
            ("closing", 870, 500),
        ] {
            state.phase = Some(phase.into());
            state.phase_tick = 30;
            state.date = Some([2024, 9, 30]);
            state.calendar = Some(engine_common::ClockCalendarState {
                ticks,
                phase: phase.into(),
                opacity_milli,
                date: [2024, 9, 30],
                time: "11:59 PM".into(),
                week_start: engine_common::ClockWeekStart::Monday,
                today_index: 35,
            });
            let wait = ClockStatePredicate {
                phase: Some(phase.into()),
                min_phase_tick: 30,
                ..request.started_predicate()
            };
            assert!(wait.matches(&state));
            assert!(
                !ClockStatePredicate {
                    min_phase_tick: 31,
                    ..wait.clone()
                }
                .matches(&state)
            );
            assert!(
                !ClockStatePredicate {
                    event_id: Some(state.event_id - 1),
                    ..wait.clone()
                }
                .matches(&state)
            );
            assert!(
                !ClockStatePredicate {
                    event_kind: Some(ClockEventKind::Chess),
                    ..wait
                }
                .matches(&state)
            );
            assert_eq!(
                ClockState::from_json(&state.to_json().unwrap()).unwrap(),
                state
            );
        }
    }

    fn after(state: &ClockState) -> ClockStatePredicate {
        ClockStatePredicate {
            scenario_revision: state.scenario_revision,
            lifecycle: Some(state.lifecycle.clone()),
            event_kind: state.event_kind,
            phase: state.phase.clone(),
            event_id: Some(state.event_id),
            min_phase_tick: state.phase_tick + 1,
        }
    }

    struct WaitRun {
        result: Result<ClockState, ControlClientError>,
        requests: usize,
        sleeps: Vec<Duration>,
    }

    fn scripted_wait(
        predicate: &ClockStatePredicate,
        timeout: Duration,
        replies: impl IntoIterator<Item = (Duration, Result<ClockState, ControlClientError>)>,
    ) -> WaitRun {
        let start = Instant::now();
        let elapsed = Cell::new(Duration::ZERO);
        let mut replies = replies.into_iter();
        let mut requests = 0;
        let mut sleeps = Vec::new();
        let result = wait_for_clock_state_with(
            predicate,
            timeout,
            || start + elapsed.get(),
            |deadline| {
                assert_eq!(deadline, start + timeout, "polls share one deadline");
                // Like request_before(), an elapsed deadline does no transport I/O.
                if elapsed.get() >= timeout {
                    return Err(ControlClientError::DeadlineElapsed);
                }
                requests += 1;
                let (delay, reply) = replies.next().expect("unexpected extra request");
                elapsed.set(elapsed.get() + delay);
                reply
            },
            |duration| {
                sleeps.push(duration);
                elapsed.set(elapsed.get() + duration);
            },
        );
        assert!(
            replies.next().is_none(),
            "not all expected requests were made"
        );
        WaitRun {
            result,
            requests,
            sleeps,
        }
    }

    fn timeout_errors() -> [ControlClientError; 3] {
        [
            ControlClientError::DeadlineElapsed,
            std::io::Error::from(std::io::ErrorKind::TimedOut).into(),
            std::io::Error::from(std::io::ErrorKind::WouldBlock).into(),
        ]
    }

    #[test]
    fn wait_timeout_before_any_reply_has_no_snapshot() {
        let budget = Duration::from_millis(250);
        for error in timeout_errors() {
            let run = scripted_wait(&after(&clock_state()), budget, [(budget, Err(error))]);
            let failure = run.result.unwrap_err().into_failure().unwrap();
            assert_eq!(failure.code, ControlFailureCode::Timeout);
            assert_eq!(failure.current_clock_state, None);
            assert_eq!(run.requests, 1);
            assert!(run.sleeps.is_empty());
        }
    }

    #[test]
    fn wait_timeout_retains_the_latest_reply_for_all_timeout_paths() {
        let first = clock_state();
        let mut latest = first.clone();
        latest.phase_tick += 1;
        latest.simulation_tick += 1;
        for error in timeout_errors() {
            let run = scripted_wait(
                &after(&latest),
                Duration::from_millis(25),
                [
                    (Duration::ZERO, Ok(first.clone())),
                    (Duration::ZERO, Ok(latest.clone())),
                    (Duration::from_millis(5), Err(error)),
                ],
            );
            let failure = run.result.unwrap_err().into_failure().unwrap();
            assert_eq!(failure.code, ControlFailureCode::Timeout);
            assert_eq!(failure.current_clock_state.as_ref(), Some(&latest));
            assert_eq!(run.requests, 3);
            assert_eq!(run.sleeps, [Duration::from_millis(10); 2]);
        }
    }

    #[test]
    fn wait_keeps_a_reply_that_consumes_the_remaining_budget() {
        let state = clock_state();
        let budget = Duration::from_millis(25);
        let run = scripted_wait(&after(&state), budget, [(budget, Ok(state.clone()))]);
        let failure = run.result.unwrap_err().into_failure().unwrap();
        assert_eq!(failure.code, ControlFailureCode::Timeout);
        assert_eq!(failure.current_clock_state, Some(state));
        assert_eq!(run.requests, 1);
        assert!(run.sleeps.is_empty());
    }

    #[test]
    fn wait_caps_retry_sleeps_to_the_shared_deadline() {
        let state = clock_state();
        let run = scripted_wait(
            &after(&state),
            Duration::from_millis(25),
            (0..3).map(|_| (Duration::ZERO, Ok(state.clone()))),
        );
        let failure = run.result.unwrap_err().into_failure().unwrap();
        assert_eq!(failure.code, ControlFailureCode::Timeout);
        assert_eq!(failure.current_clock_state, Some(state));
        assert_eq!(run.requests, 3);
        assert_eq!(run.sleeps, [10, 10, 5].map(Duration::from_millis));
    }

    #[test]
    fn wait_returns_a_matching_reply_without_an_extra_request() {
        let first = clock_state();
        let mut matching = first.clone();
        matching.phase_tick += 1;
        let run = scripted_wait(
            &after(&first),
            Duration::from_millis(25),
            [
                (Duration::from_millis(2), Ok(first)),
                (Duration::from_millis(2), Ok(matching.clone())),
            ],
        );
        assert_eq!(run.result.unwrap(), matching);
        assert_eq!(run.requests, 2);
        assert_eq!(run.sleeps, [Duration::from_millis(10)]);
    }

    #[test]
    fn wait_rejects_a_new_instance_with_its_snapshot() {
        let first = clock_state();
        let mut restarted = first.clone();
        restarted.scenario_revision += 1;
        let run = scripted_wait(
            &after(&first),
            Duration::from_millis(25),
            [
                (Duration::ZERO, Ok(first)),
                (Duration::ZERO, Ok(restarted.clone())),
            ],
        );
        let failure = run.result.unwrap_err().into_failure().unwrap();
        assert_eq!(failure.code, ControlFailureCode::StaleRevision);
        assert_eq!(failure.current_clock_state, Some(restarted));
        assert_eq!(run.requests, 2);
        assert_eq!(run.sleeps, [Duration::from_millis(10)]);
    }

    #[test]
    fn wait_does_not_relabel_other_errors_as_timeouts() {
        for error in [
            ControlClientError::from(std::io::Error::from(std::io::ErrorKind::ConnectionReset)),
            ControlClientError::ServerMessage("Clock unavailable".into()),
            clock_failure(ControlFailureCode::WrongScreen, "paused".into(), None),
        ] {
            let expected = error.to_string();
            let run = scripted_wait(
                &after(&clock_state()),
                Duration::from_millis(25),
                [(Duration::ZERO, Err(error))],
            );
            assert_eq!(run.result.unwrap_err().to_string(), expected);
            assert_eq!(run.requests, 1);
            assert!(run.sleeps.is_empty());
        }
    }

    #[test]
    fn wait_with_zero_or_overflowing_budget_does_not_request_a_state() {
        for budget in [Duration::ZERO, Duration::MAX] {
            let run = scripted_wait(&after(&clock_state()), budget, []);
            let failure = run.result.unwrap_err().into_failure().unwrap();
            assert_eq!(failure.code, ControlFailureCode::Timeout);
            assert_eq!(failure.current_clock_state, None);
            assert_eq!(run.requests, 0);
            assert!(run.sleeps.is_empty());
        }
    }

    #[test]
    fn old_schema_version_fails_with_version_mismatch_before_enum_decode() {
        for old in [38, 39, 41, 42] {
            let payload = format!(
                r#"{{"schema_version":{old},"event":"future-unknown-event","expected_scenario_revision":1,"expected_event_id":0}}"#
            );
            let err = ClockTriggerRequest::from_json(&payload).unwrap_err();
            assert_eq!(
                err.to_string(),
                ProtocolError::UnsupportedSchemaVersion {
                    found: old,
                    supported: CLOCK_STATE_SCHEMA_VERSION,
                }
                .to_string()
            );
        }
    }

    #[test]
    fn staged_trigger_validation_rejects_mismatched_options_and_duck_predicate_survives_co_staging()
    {
        let mut base = clock_state();
        base.event_id = 0;

        // Q1: Reject crow_count on duck and flat_stage/entry_side on crow.
        let mut bad_duck = ClockTriggerRequest::new(&base, ClockEventKind::Duck);
        bad_duck.crow_count = Some(2);
        assert!(bad_duck.validate().is_err());

        let mut bad_crow = ClockTriggerRequest::new(&base, ClockEventKind::Crow);
        bad_crow.flat_stage = Some(true);
        assert!(bad_crow.validate().is_err());

        let mut bad_crow_side = ClockTriggerRequest::new(&base, ClockEventKind::Crow);
        bad_crow_side.entry_side = Some(crate::DirectorExitSide::Left);
        assert!(bad_crow_side.validate().is_err());

        let mut auto_side = ClockTriggerRequest::new(&base, ClockEventKind::Duck);
        auto_side.entry_side = Some(crate::DirectorExitSide::Auto);
        assert!(auto_side.validate().is_err());

        // Valid staged duck and crow triggers pass validation.
        let mut duck_req = ClockTriggerRequest::new(&base, ClockEventKind::Duck);
        duck_req.flat_stage = Some(true);
        duck_req.entry_side = Some(crate::DirectorExitSide::Left);
        assert!(duck_req.validate().is_ok());

        let mut crow_req = ClockTriggerRequest::new(&base, ClockEventKind::Crow);
        crow_req.crow_count = Some(2);
        assert!(crow_req.validate().is_ok());

        // N2: Duck started_predicate matches via duck.visit.visit_id even after a
        // concurrent Crow admission increments the global state.event_id.
        let pred = duck_req.started_predicate();
        let mut after_co_stage = base.clone();
        after_co_stage.event_id = 2; // Incremented by co-staged Crow admission.
        after_co_stage.duck = Some(engine_common::ClockDuckState {
            visit: Some(engine_common::ClockDuckVisitState {
                visit_id: 1,
                phase: engine_common::ClockDuckPhase::Running,
                phase_tick: 5,
                tick: 5,
                submerged_milli: 0,
                velocity_milli: None,
            }),
            left_to_right: true,
            position_milli: Some([0, -40_000]),
            grounded: true,
            jumps: 0,
            cleared_obstacles: 0,
            obstacle_count: 0,
            entrance_open_milli: 0,
            exit_open_milli: 0,
            flaps: Default::default(),
            ledge: Default::default(),
            outcome: None,
            navigation: None,
        });
        assert!(
            pred.matches(&after_co_stage),
            "duck admission predicate must keep matching via duck.visit.visit_id after crow co-staging"
        );
    }
}
