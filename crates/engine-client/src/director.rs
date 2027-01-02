//! Leased high-level `DirectorGoal` management and scripted testbed controllers.
//!
//! Enforces strict control precedence (**Human input > active TTL lease >
//! autonomous fallback**), counts down leases deterministically in 60 Hz
//! simulation ticks (pausing cleanly when the host pauses), and translates
//! executive directives into ordinary game controls for both 60 Hz C3 neural
//! brains and scripted testbed controllers without changing game rules.

use std::collections::{BTreeMap, VecDeque};

use engine_common::{
    RenderColor, RenderFrame, RenderPoint, RenderPolygon, RenderPrimitive, RenderText, TextAnchor,
    brain_controls::{CreatureControls, ShipControls, TankControls},
};
use engine_core::Vec2;
use engine_rapier::spaceling::SpacelingSnapshot;
use scenario_spacewars::surface_sortie::{
    LandingPhase, free_flight::FreeFlightObservation, ship_episode::ShipOrders,
};
use spacewars_control::{
    DirectorDirective, DirectorEmote, DirectorGoal, SceneCompletedLease, SceneLeaseStatus,
    SceneState, SpeechBubbleStyle,
};

use crate::render::Viewport;

pub(crate) const SIM_HZ: u64 = 60;
/// Continuous settled ticks inside `arrival_radius` required for `dwell` on
/// Clock Duck and Spaceling Lab (1.0 s at 60 Hz).
pub(crate) const CREATURE_DWELL_TICKS: u32 = 60;
/// Continuous settled ticks inside `arrival_radius` required for `dwell` on
/// Spacewars on-foot pilots (3.0 s at 60 Hz, matching Spacewars flag-claim dwell).
pub(crate) const PILOT_DWELL_TICKS: u32 = 180;
/// Maximum linear speed (m/s) counted as settled while accumulating `dwell`.
pub(crate) const DWELL_MAX_SPEED: f32 = 1.0;

/// Metadata for a lease removed by expiration or explicit `scene clear`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ExpiredLease {
    pub actor: String,
    pub human_overridden: bool,
}

/// Live execution status reported in `SceneActor.lease.status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LeaseEvalStatus {
    Active,
    Arrived,
    Blocked,
    TargetLost,
    HumanOverride,
}

impl LeaseEvalStatus {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Arrived => "arrived",
            Self::Blocked => "blocked",
            Self::TargetLost => "target_lost",
            Self::HumanOverride => "human_override",
        }
    }
}

/// One active bounded-TTL director lease on a live actor.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ActiveLease {
    pub lease_id: u64,
    pub goal: DirectorGoal,
    pub remaining_ticks: u64,
    pub latched_self_pos: Option<[f32; 2]>,
    /// Per-member latched `self` origins for flock-wide directives (e.g. `clock.crow`).
    pub per_member_self_pos: BTreeMap<usize, [f32; 2]>,
    pub status: LeaseEvalStatus,
    /// True once the directed actor has been observed alive/present during this
    /// lease so `exit` transitions to terminal `arrived` upon departure rather
    /// than `blocked`.
    pub saw_actor_active: bool,
    /// Latched when a human provides manual control input so the lease stays
    /// yielded in `human_override` until replaced by a new `scene direct`,
    /// cleared, or expired.
    pub human_overridden: bool,
    /// Consecutive 60 Hz ticks settled inside `arrival_radius` for `dwell`.
    pub dwell_ticks: u32,
    /// True after emitting one `interact_held` pulse for `board_ship`/`exit_ship`
    /// so the next tick releases cleanly and honors the transfer edge detector.
    pub transfer_edge_sent: bool,
    /// Previous tick's jump output for scripted edge-triggered jumpers (Clock Duck).
    pub prev_jump_held: bool,
    /// Ticks elapsed while executing an `emote` beat.
    pub emote_tick: u32,
    /// Bitmask of actor members (`1 << member`, or bit `0` for single actors)
    /// for which a one-shot emote has been successfully dispatched.
    pub emote_dispatched_mask: u8,
    /// Resident visitor identity observed when this lease took control (e.g.
    /// Clock Crow `visit_id`) so physical departure can be distinguished from
    /// visit timeout or a subsequent visit.
    pub visit_id: Option<u64>,
    /// Bitmask of flock members observed active under this lease.
    pub seen_members_mask: u8,
    /// Latched when a definitive terminal failure (e.g. a departing visitor
    /// ending without reaching the exit) has been recorded so the lease stops
    /// executing and cannot accidentally direct a subsequent visit.
    pub terminal_failed: bool,
}

impl ActiveLease {
    pub(crate) fn new(lease_id: u64, goal: DirectorGoal, self_pos: Option<[f32; 2]>) -> Self {
        let ticks = (u64::from(goal.ttl_ms) * SIM_HZ).div_ceil(1000).max(1);
        Self {
            lease_id,
            goal,
            remaining_ticks: ticks,
            latched_self_pos: self_pos,
            per_member_self_pos: BTreeMap::new(),
            status: LeaseEvalStatus::Active,
            saw_actor_active: self_pos.is_some(),
            human_overridden: false,
            dwell_ticks: 0,
            transfer_edge_sent: false,
            prev_jump_held: false,
            emote_tick: 0,
            emote_dispatched_mask: 0,
            visit_id: None,
            seen_members_mask: 0,
            terminal_failed: false,
        }
    }

    pub(crate) fn remaining_ms(&self) -> u32 {
        ((self.remaining_ticks.saturating_mul(1000)) / SIM_HZ).min(u64::from(u32::MAX)) as u32
    }

    pub(crate) fn to_status(&self) -> SceneLeaseStatus {
        SceneLeaseStatus {
            lease_id: self.lease_id,
            directive: self.goal.directive.as_str().into(),
            target: self.goal.target.format_compact(),
            status: self.status.as_str().into(),
            remaining_ms: self.remaining_ms(),
        }
    }

    /// True for one-shot transition directives (`exit_ship`, `board_ship`,
    /// `exit`) once completed or definitively failed so they never re-trigger
    /// or drive a later visit.
    pub(crate) fn is_terminal_complete(&self) -> bool {
        self.terminal_failed
            || (matches!(
                self.goal.directive,
                DirectorDirective::ExitShip
                    | DirectorDirective::BoardShip
                    | DirectorDirective::Exit
            ) && self.status == LeaseEvalStatus::Arrived)
    }

    /// True while this lease is actively allowed to issue 60 Hz controls.
    pub(crate) fn is_executing(&self) -> bool {
        !self.human_overridden && !self.is_terminal_complete()
    }

    /// Latches human takeover on this lease until replaced, cleared, or expired.
    pub(crate) fn latch_human_override(&mut self) {
        self.human_overridden = true;
        self.status = LeaseEvalStatus::HumanOverride;
        self.transfer_edge_sent = false;
        self.dwell_ticks = 0;
    }

    /// Advances or resets consecutive dwell progress and returns whether the
    /// required dwell duration has been satisfied.
    pub(crate) fn update_dwell(
        &mut self,
        in_radius: bool,
        settled: bool,
        required_ticks: u32,
    ) -> bool {
        if in_radius && settled {
            self.dwell_ticks = self.dwell_ticks.saturating_add(1);
        } else {
            self.dwell_ticks = 0;
        }
        self.dwell_ticks >= required_ticks.max(1)
    }

    pub(crate) fn arrival_radius(&self, default_meters: f32) -> f32 {
        self.goal.arrival_radius.unwrap_or(default_meters)
    }

    pub(crate) fn stand_off(&self, default_meters: f32) -> f32 {
        self.goal.stand_off.unwrap_or(default_meters)
    }

    pub(crate) fn weapons_free(&self) -> bool {
        self.goal.weapons_free.unwrap_or(matches!(
            self.goal.directive,
            DirectorDirective::Engage | DirectorDirective::Escort
        ))
    }
}

const MAX_COMPLETED_LEASES: usize = 32;

/// Per-scenario registry of active TTL leases keyed by canonical actor ID.
#[derive(Debug, Default, Clone)]
pub(crate) struct LeaseTable {
    next_lease_id: u64,
    last_tick: u64,
    leases: BTreeMap<String, ActiveLease>,
    completed: VecDeque<SceneCompletedLease>,
}

impl LeaseTable {
    pub(crate) fn set(
        &mut self,
        actor: impl Into<String>,
        goal: DirectorGoal,
        self_pos: Option<[f32; 2]>,
    ) -> SceneLeaseStatus {
        let actor = actor.into();
        self.next_lease_id = self.next_lease_id.wrapping_add(1).max(1);
        let lease = ActiveLease::new(self.next_lease_id, goal, self_pos);
        let status = lease.to_status();
        if let Some(replaced) = self.leases.insert(actor.clone(), lease) {
            self.record_removal_outcome(actor, &replaced, "replaced");
        }
        status
    }

    fn record_removal_outcome(&mut self, actor: String, lease: &ActiveLease, default_status: &str) {
        if self
            .completed
            .iter()
            .any(|prev| prev.lease_id == lease.lease_id)
        {
            return;
        }
        let status = match lease.status {
            LeaseEvalStatus::Arrived => LeaseEvalStatus::Arrived.as_str(),
            LeaseEvalStatus::Blocked => LeaseEvalStatus::Blocked.as_str(),
            LeaseEvalStatus::HumanOverride => LeaseEvalStatus::HumanOverride.as_str(),
            LeaseEvalStatus::TargetLost => LeaseEvalStatus::TargetLost.as_str(),
            LeaseEvalStatus::Active => default_status,
        };
        self.upsert_completed_lease(SceneCompletedLease {
            lease_id: lease.lease_id,
            actor,
            directive: lease.goal.directive.as_str().into(),
            target: lease.goal.target.format_compact(),
            status: status.into(),
            completed_tick: self.last_tick,
        });
    }

    /// Snapshots any newly arrived terminal leases (`exit`, `exit_ship`,
    /// `board_ship` reaching `arrived`) into a bounded FIFO so
    /// `scene wait --lease-id` still observes completion after a departing or
    /// transferring actor leaves `SceneState::actors`.
    ///
    /// Transient `blocked` states while a visitor is still active or entering
    /// are NOT frozen here; scenarios call [`Self::record_completed_lease`]
    /// only when a definitive terminal failure occurs.
    pub(crate) fn sync_completed_leases(&mut self, current_tick: u64) {
        self.last_tick = current_tick;
        let arrived: Vec<(String, u64, String, String)> = self
            .leases
            .iter()
            .filter(|(_, lease)| {
                matches!(
                    lease.goal.directive,
                    DirectorDirective::Exit
                        | DirectorDirective::ExitShip
                        | DirectorDirective::BoardShip
                ) && lease.status == LeaseEvalStatus::Arrived
            })
            .map(|(actor, lease)| {
                (
                    actor.clone(),
                    lease.lease_id,
                    lease.goal.directive.as_str().into(),
                    lease.goal.target.format_compact(),
                )
            })
            .collect();
        for (actor, lease_id, directive, target) in arrived {
            self.upsert_completed_lease(SceneCompletedLease {
                lease_id,
                actor,
                directive,
                target,
                status: LeaseEvalStatus::Arrived.as_str().into(),
                completed_tick: current_tick,
            });
        }
    }

    /// Explicitly records a definitive terminal lease outcome (e.g. a departing
    /// visitor whose visit ended without reaching the exit). A later `Arrived`
    /// outcome for the same `lease_id` supersedes an earlier provisional entry.
    pub(crate) fn record_completed_lease(
        &mut self,
        actor: &str,
        status: LeaseEvalStatus,
        current_tick: u64,
    ) {
        self.last_tick = current_tick;
        let Some(lease) = self.leases.get_mut(actor) else {
            return;
        };
        if status == LeaseEvalStatus::Blocked {
            lease.terminal_failed = true;
        }
        let entry = SceneCompletedLease {
            lease_id: lease.lease_id,
            actor: actor.to_owned(),
            directive: lease.goal.directive.as_str().into(),
            target: lease.goal.target.format_compact(),
            status: status.as_str().into(),
            completed_tick: current_tick,
        };
        self.upsert_completed_lease(entry);
    }

    fn upsert_completed_lease(&mut self, entry: SceneCompletedLease) {
        if let Some(existing) = self
            .completed
            .iter_mut()
            .find(|prev| prev.lease_id == entry.lease_id)
        {
            // Preserve the original completion tick when the same terminal
            // status is reported again, while still allowing a later `Arrived`
            // outcome to supersede an earlier non-arrived entry.
            if existing.status != entry.status
                && (existing.status != LeaseEvalStatus::Arrived.as_str()
                    || entry.status == LeaseEvalStatus::Arrived.as_str())
            {
                existing.status = entry.status;
                existing.completed_tick = entry.completed_tick;
            }
            return;
        }
        self.completed.push_back(entry);
        while self.completed.len() > MAX_COMPLETED_LEASES {
            self.completed.pop_front();
        }
    }

    pub(crate) fn completed_leases(&self) -> Vec<SceneCompletedLease> {
        self.completed.iter().cloned().collect()
    }

    pub(crate) fn clear(&mut self, actor: Option<&str>) -> Vec<ExpiredLease> {
        match actor {
            Some(id) => {
                let mut removed = Vec::new();
                if let Some(lease) = self.leases.remove(id) {
                    self.record_removal_outcome(id.to_owned(), &lease, "cleared");
                    removed.push(ExpiredLease {
                        actor: id.to_owned(),
                        human_overridden: lease.human_overridden,
                    });
                }
                // Also clear prefixed children (e.g. `clock.crow` clears `clock.crow:0`, ...).
                let prefix = format!("{id}:");
                let keys: Vec<String> = self
                    .leases
                    .keys()
                    .filter(|k| k.starts_with(&prefix))
                    .cloned()
                    .collect();
                for key in keys {
                    if let Some(lease) = self.leases.remove(&key) {
                        self.record_removal_outcome(key.clone(), &lease, "cleared");
                        removed.push(ExpiredLease {
                            actor: key,
                            human_overridden: lease.human_overridden,
                        });
                    }
                }
                removed
            }
            None => {
                let all: Vec<(String, ActiveLease)> =
                    std::mem::take(&mut self.leases).into_iter().collect();
                let mut removed = Vec::with_capacity(all.len());
                for (actor, lease) in all {
                    self.record_removal_outcome(actor.clone(), &lease, "cleared");
                    removed.push(ExpiredLease {
                        actor,
                        human_overridden: lease.human_overridden,
                    });
                }
                removed
            }
        }
    }

    pub(crate) fn get(&self, actor: &str) -> Option<&ActiveLease> {
        self.leases.get(actor)
    }

    pub(crate) fn get_mut(&mut self, actor: &str) -> Option<&mut ActiveLease> {
        self.leases.get_mut(actor)
    }

    pub(crate) fn status(&self, actor: &str) -> Option<SceneLeaseStatus> {
        self.leases.get(actor).map(ActiveLease::to_status)
    }

    pub(crate) fn set_status(&mut self, actor: &str, status: LeaseEvalStatus) {
        if let Some(lease) = self.leases.get_mut(actor) {
            lease.status = status;
        }
    }

    /// Latches `human_override` on an active non-terminal lease for `actor`.
    pub(crate) fn latch_human_override(&mut self, actor: &str) -> bool {
        if let Some(lease) = self.leases.get_mut(actor)
            && !lease.is_terminal_complete()
        {
            lease.latch_human_override();
            return true;
        }
        false
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.leases.is_empty()
    }

    /// True if at least one lease is actively executing (not latched in
    /// `human_override` and not terminally completed).
    pub(crate) fn has_executing(&self) -> bool {
        self.leases.values().any(ActiveLease::is_executing)
    }

    /// Returns canonical actor keys whose actively executing non-Exit lease
    /// targets `DirectorTarget::Actor { id }` matching `target_actor_id` (using
    /// trimmed ID comparison consistent with target resolution).
    pub(crate) fn actors_targeting(&self, target_actor_id: &str) -> Vec<String> {
        self.leases
            .iter()
            .filter(|(actor, lease)| {
                actor.as_str() != target_actor_id
                    && lease.is_executing()
                    && lease.goal.directive != spacewars_control::DirectorDirective::Exit
                    && matches!(
                        &lease.goal.target,
                        spacewars_control::DirectorTarget::Actor { id }
                            if id.trim() == target_actor_id
                    )
            })
            .map(|(actor, _)| actor.clone())
            .collect()
    }

    /// Advances all leases by one 60 Hz simulation tick and removes expired
    /// entries, returning metadata for the leases that expired and recording
    /// authoritative removal outcomes in `completed_leases`.
    pub(crate) fn tick_all(&mut self) -> Vec<ExpiredLease> {
        let mut expired = Vec::new();
        let mut removed_leases = Vec::new();
        self.leases.retain(|actor, lease| {
            lease.remaining_ticks = lease.remaining_ticks.saturating_sub(1);
            if lease.remaining_ticks == 0 {
                expired.push(ExpiredLease {
                    actor: actor.clone(),
                    human_overridden: lease.human_overridden,
                });
                removed_leases.push((actor.clone(), lease.clone()));
                false
            } else {
                true
            }
        });
        for (actor, lease) in removed_leases {
            self.record_removal_outcome(actor, &lease, "expired");
        }
        expired
    }
}

/// Computes a standoff waypoint along the actor-to-target vector so `follow`
/// and `escort` directives hold a clean separation without colliding.
pub(crate) fn standoff_point(actor_pos: Vec2, target_pos: Vec2, stand_off: f32) -> Vec2 {
    if stand_off <= 1e-3 {
        return target_pos;
    }
    let delta = actor_pos - target_pos;
    let dist = delta.length();
    if dist > 1e-3 {
        target_pos + (delta / dist) * stand_off
    } else {
        target_pos + Vec2::new(0.0, stand_off)
    }
}

/// Scripted testbed duck controller translating a world-space goal (plus
/// optional facing target and expressive beat) into ordinary [`CreatureControls`].
#[allow(clippy::too_many_arguments)]
pub(crate) fn scripted_duck_controls(
    pos: Vec2,
    vel: Vec2,
    energy: f32,
    grounded: bool,
    current_facing: f32,
    prev_jump_held: bool,
    goal_pos: Vec2,
    arrival_radius: f32,
    face_dir: Option<f32>,
    emote: Option<DirectorEmote>,
    emote_tick: u32,
) -> CreatureControls {
    let dx = goal_pos.x - pos.x;
    let dy = goal_pos.y - pos.y;
    let dist = dx.hypot(dy);
    if dist <= arrival_radius {
        if let Some(beat) = emote {
            match beat {
                DirectorEmote::Hop => {
                    let want_jump = !prev_jump_held && grounded && emote_tick.is_multiple_of(40);
                    let turn = face_dir
                        .filter(|dir| *dir * current_facing < 0.0)
                        .map_or(0, |dir| (dir.signum() * 140.0) as i16);
                    return CreatureControls {
                        move_milli: turn,
                        jump: want_jump,
                        run: false,
                        dive: false,
                    };
                }
                DirectorEmote::Dive => {
                    let dir = face_dir.unwrap_or(current_facing).signum();
                    let active_beat = emote_tick % 90 < 28;
                    return CreatureControls {
                        move_milli: if active_beat {
                            (dir * 650.0) as i16
                        } else {
                            (-vel.x * 200.0).clamp(-350.0, 350.0) as i16
                        },
                        jump: false,
                        run: false,
                        dive: active_beat,
                    };
                }
                DirectorEmote::Look => {
                    let want_face = face_dir.unwrap_or_else(|| {
                        if (emote_tick / 45).is_multiple_of(2) {
                            -1.0
                        } else {
                            1.0
                        }
                    });
                    if want_face.abs() > 1e-3
                        && want_face * current_facing < 0.0
                        && vel.x.abs() < 2.0
                    {
                        return CreatureControls {
                            move_milli: (want_face.signum() * 160.0) as i16,
                            jump: false,
                            run: false,
                            dive: false,
                        };
                    }
                }
                DirectorEmote::Flap => {}
            }
        }
        // Turn cleanly toward an optional facing target via a gentle movement nudge.
        if let Some(want_face) = face_dir
            && want_face.abs() > 1e-3
            && want_face * current_facing < 0.0
            && vel.x.abs() < 2.0
        {
            return CreatureControls {
                move_milli: (want_face.signum() * 160.0) as i16,
                jump: false,
                run: false,
                dive: false,
            };
        }
        // Gentle counter-braking to settle inside the arrival envelope.
        let brake = (-vel.x * 0.25).clamp(-0.5, 0.5);
        return CreatureControls {
            move_milli: (brake * 1000.0).round() as i16,
            jump: false,
            run: false,
            dive: false,
        };
    }
    let desired_dir = (dx / arrival_radius.max(1.0)).clamp(-1.0, 1.0);
    // Conserve stamina on long stage walks: only sprint when far and energy > 25%.
    let want_run = dx.abs() > arrival_radius * 4.0 && energy > 0.25;
    // Duck jump is strictly rising-edge triggered: release for one tick before
    // tapping again when climbing steps or clearing obstacles.
    let want_jump =
        !prev_jump_held && grounded && (dy > 1.8 || (dx.abs() > 2.5 && vel.x.abs() < 0.35));
    let want_dive = !grounded && dy < -3.0 && vel.y > -2.0;
    CreatureControls {
        move_milli: (desired_dir * 1000.0).round() as i16,
        jump: want_jump,
        run: want_run,
        dive: want_dive,
    }
}

/// Active ephemeral in-world speech bubble anchored to a live actor ID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ActiveSpeechBubble {
    pub text: String,
    pub style: SpeechBubbleStyle,
    pub remaining_ticks: u64,
}

/// Per-hosted-scenario table of bounded-TTL in-world speech/thought bubbles.
#[derive(Debug, Default, Clone)]
pub(crate) struct SpeechBubbleTable {
    bubbles: BTreeMap<String, ActiveSpeechBubble>,
}

impl SpeechBubbleTable {
    pub(crate) fn set(
        &mut self,
        actor: impl Into<String>,
        text: &str,
        style: SpeechBubbleStyle,
        ttl_ms: u32,
    ) -> Option<String> {
        let key = actor.into();
        let trimmed = text.trim();
        if trimmed.is_empty() {
            self.bubbles.remove(&key);
            return None;
        }
        let ticks = (u64::from(ttl_ms) * SIM_HZ).div_ceil(1000).max(1);
        let owned = trimmed.to_owned();
        self.bubbles.insert(
            key,
            ActiveSpeechBubble {
                text: owned.clone(),
                style,
                remaining_ticks: ticks,
            },
        );
        Some(owned)
    }

    pub(crate) fn clear(&mut self, actor: Option<&str>) {
        match actor {
            Some(id) => {
                self.bubbles.remove(id);
                let prefix = format!("{id}:");
                self.bubbles.retain(|k, _| !k.starts_with(&prefix));
            }
            None => self.bubbles.clear(),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.bubbles.is_empty()
    }

    pub(crate) fn tick_by(&mut self, ticks: u64) -> bool {
        if ticks == 0 || self.bubbles.is_empty() {
            return false;
        }
        let before = self.bubbles.len();
        self.bubbles.retain(|_, bubble| {
            bubble.remaining_ticks = bubble.remaining_ticks.saturating_sub(ticks);
            bubble.remaining_ticks > 0
        });
        self.bubbles.len() != before
    }

    pub(crate) fn tick_all(&mut self) -> bool {
        self.tick_by(1)
    }

    pub(crate) fn annotate_scene(&self, state: &mut SceneState) {
        if self.bubbles.is_empty() {
            return;
        }
        for actor in &mut state.actors {
            if let Some(bubble) = self.bubbles.get(&actor.id) {
                actor.saying = Some(bubble.text.clone());
            }
        }
    }
}

/// Host-side speech bubble table coupled with a presentation revision and last
/// observed simulation tick (used to expire speech deterministically on both
/// in-process and worker-backed scenarios while preserving pause behavior).
#[derive(Debug, Default, Clone)]
pub(crate) struct SpeechClockState {
    pub table: SpeechBubbleTable,
    pub revision: u64,
    pub last_worker_tick: Option<u64>,
}

/// High z-layer placing ephemeral comic bubbles cleanly above stage art.
pub(crate) const SPEECH_BUBBLE_LAYER: i32 = 220;
const SPEECH_FONT_PX: f32 = 16.0;
const SPEECH_MIN_FONT_PX: f32 = 7.0;
const SPEECH_WRAP_COLS: usize = 26;

fn split_overlong_word(
    word: &str,
    max_width_px: f32,
    font_px: f32,
    max_cols: usize,
    lines: &mut Vec<String>,
) -> String {
    let mut chunk = String::new();
    for ch in word.chars() {
        let mut candidate = chunk.clone();
        candidate.push(ch);
        let exceeds = !chunk.is_empty()
            && (candidate.chars().count() > max_cols
                || estimate_speech_line_width(&candidate, font_px) > max_width_px);
        if exceeds {
            lines.push(std::mem::take(&mut chunk));
            if lines.len() >= 4 {
                return String::new();
            }
        }
        chunk.push(ch);
    }
    chunk
}

fn wrap_speech_lines(text: &str, max_width_px: f32, font_px: f32, max_cols: usize) -> Vec<String> {
    let max_cols = max_cols.max(1);
    let max_width_px = max_width_px.max(font_px);
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        if lines.len() >= 4 {
            break;
        }
        let word_fits = word.chars().count() <= max_cols
            && estimate_speech_line_width(word, font_px) <= max_width_px;
        if current.is_empty() {
            if word_fits {
                current.push_str(word);
            } else {
                current = split_overlong_word(word, max_width_px, font_px, max_cols, &mut lines);
            }
        } else {
            let mut candidate = current.clone();
            candidate.push(' ');
            candidate.push_str(word);
            if candidate.chars().count() <= max_cols
                && estimate_speech_line_width(&candidate, font_px) <= max_width_px
            {
                current = candidate;
            } else {
                lines.push(std::mem::take(&mut current));
                if lines.len() >= 4 {
                    break;
                }
                if word_fits {
                    current.push_str(word);
                } else {
                    current =
                        split_overlong_word(word, max_width_px, font_px, max_cols, &mut lines);
                }
            }
        }
    }
    if !current.is_empty() && lines.len() < 4 {
        lines.push(current);
    }
    if lines.is_empty() {
        lines.push(text.trim().to_owned());
    }
    lines
}

fn rounded_rect_points(cx: f32, cy: f32, hw: f32, hh: f32, r: f32) -> Vec<RenderPoint> {
    let r = r.min(hw * 0.45).min(hh * 0.45).max(0.0);
    let mut pts = Vec::with_capacity(16);
    let corners = [
        (cx + hw - r, cy + hh - r, 0.0_f32),
        (cx - hw + r, cy + hh - r, std::f32::consts::FRAC_PI_2),
        (cx - hw + r, cy - hh + r, std::f32::consts::PI),
        (
            cx + hw - r,
            cy - hh + r,
            std::f32::consts::PI + std::f32::consts::FRAC_PI_2,
        ),
    ];
    for (ox, oy, start) in corners {
        for step in 0..=3 {
            let a = start + (step as f32 / 3.0) * std::f32::consts::FRAC_PI_2;
            pts.push(RenderPoint::new(ox + r * a.cos(), oy + r * a.sin()));
        }
    }
    pts
}

fn circle_points(cx: f32, cy: f32, r: f32) -> Vec<RenderPoint> {
    (0..10)
        .map(|i| {
            let a = (i as f32 / 10.0) * std::f32::consts::TAU;
            RenderPoint::new(cx + r * a.cos(), cy + r * a.sin())
        })
        .collect()
}

/// Draws active comic speech/thought/shout bubbles above speaking actors in
/// upright pane-pixel space (mapped back into world coordinates through
/// `Camera2::viewport_to_world`) so bubbles stay horizontal and legible even
/// when a Spacewars or Spaceling Lab camera rotates.
///
/// Uses each player pane's actual viewport from [`crate::render::frame_viewports`],
/// skips minimaps and full-window HUD overlay frames, and scales/clamps bubble
/// geometry safely even on very small landscape or portrait viewports.
/// Returns viewport-pixel bounding boxes `[x0, y0, x1, y1]` for every speech
/// bubble actually rendered on screen (omitting culled offscreen actors).
pub(crate) fn overlay_speech_bubbles(
    frames: &mut [RenderFrame],
    viewport: Viewport,
    layout: crate::render::FrameLayout,
    state: &SceneState,
    bubbles: &SpeechBubbleTable,
) -> Vec<[f32; 4]> {
    let mut rendered_rects = Vec::new();
    if bubbles.is_empty() || frames.is_empty() {
        return rendered_rects;
    }
    let panes = crate::render::frame_viewports(viewport, frames.len(), layout);
    let player_pane_limit = match layout {
        crate::render::FrameLayout::PlayerViewsWithMinimaps => {
            layout.player_count(frames.len()).unwrap_or(frames.len())
        }
        crate::render::FrameLayout::SpacewarsLocalPlay if frames.len() >= 4 => 2,
        _ => frames.len(),
    };
    let frame_count = frames.len();
    for (index, (frame, pane)) in frames.iter_mut().zip(panes).enumerate() {
        if index >= player_pane_limit || layout.is_minimap(frame_count, index) {
            continue;
        }
        if !pane.width.is_finite()
            || !pane.height.is_finite()
            || pane.width < 24.0
            || pane.height < 24.0
        {
            continue;
        }
        let aspect = (pane.width / pane.height).max(0.1);
        let camera = frame.camera;
        if !camera.height.is_finite() || camera.height <= 1e-3 {
            continue;
        }
        let world_per_px = camera.height / pane.height;
        let base_font_px = SPEECH_FONT_PX
            .min((pane.height * 0.16).max(SPEECH_MIN_FONT_PX))
            .min((pane.width * 0.08).max(SPEECH_MIN_FONT_PX));
        let margin_x = (base_font_px * 0.75).min(pane.width * 0.06);
        let margin_y = (base_font_px * 0.75).min(pane.height * 0.06);
        let max_hw = (pane.width * 0.5 - margin_x).max(0.0);
        let max_hh = (pane.height * 0.5 - margin_y).max(0.0);
        if max_hw <= 1.0 || max_hh <= 1.0 {
            continue;
        }
        let head_lift = pane.height * 0.11;
        let to_world = |x_px: f32, y_px: f32| {
            camera.viewport_to_world(
                RenderPoint::new(x_px / pane.width, y_px / pane.height),
                aspect,
            )
        };

        for actor in &state.actors {
            let Some(bubble) = bubbles.bubbles.get(&actor.id) else {
                continue;
            };
            let anchor_world_x = actor.pos[0];
            let anchor_world_y = actor.pos[1];
            if !anchor_world_x.is_finite() || !anchor_world_y.is_finite() {
                continue;
            }
            let norm =
                camera.world_to_viewport(RenderPoint::new(anchor_world_x, anchor_world_y), aspect);
            if !norm.x.is_finite()
                || !norm.y.is_finite()
                || norm.x < -0.12
                || norm.x > 1.12
                || norm.y < -0.12
                || norm.y > 1.12
            {
                continue;
            }
            // Pane pixels: x right [0..width], y down [0..height].
            let anchor_x = norm.x * pane.width;
            let anchor_y = norm.y * pane.height;

            let mut font_px = base_font_px;
            let mut line_h = font_px * 1.28;
            let mut pad_y = font_px * 0.55;
            let max_fit_lines = (((2.0 * max_hh - 2.0 * pad_y) / line_h.max(1e-4)).floor() as isize)
                .clamp(0, 4) as usize;
            if max_fit_lines == 0 {
                let needed_px = (2.0 * max_hh) / 2.38;
                if needed_px < SPEECH_MIN_FONT_PX {
                    continue;
                }
                font_px = needed_px.min(base_font_px);
                line_h = font_px * 1.28;
                pad_y = font_px * 0.55;
            }
            let pad_x = font_px * 0.72;
            let max_bubble_hw = (pane.width * 0.44).min(max_hw);
            let max_text_w_px = (2.0 * max_bubble_hw - 2.0 * pad_x).max(font_px * 2.0);
            let wrap_cols = ((pane.width * 0.72) / (font_px * 0.56).max(1.0))
                .floor()
                .clamp(6.0, SPEECH_WRAP_COLS as f32) as usize;
            let mut lines = wrap_speech_lines(&bubble.text, max_text_w_px, font_px, wrap_cols);
            let limit_lines = max_fit_lines.max(1);
            if lines.len() > limit_lines {
                lines.truncate(limit_lines);
                if let Some(last) = lines.last_mut()
                    && !last.ends_with('…')
                {
                    while !last.is_empty() {
                        let mut with_ellipsis = last.clone();
                        with_ellipsis.push('…');
                        if estimate_speech_line_width(&with_ellipsis, font_px) <= max_text_w_px {
                            break;
                        }
                        last.pop();
                    }
                    last.push('…');
                }
            }
            let max_line_w = lines
                .iter()
                .map(|l| estimate_speech_line_width(l, font_px))
                .fold(font_px * 1.8, f32::max);
            let hw = (max_line_w * 0.5 + pad_x).min(max_bubble_hw);
            let hh = (lines.len() as f32 * line_h * 0.5 + pad_y)
                .max(line_h * 0.65)
                .min(max_hh);

            // Above the actor in screen pixels means smaller y.
            let desired_cx = anchor_x;
            let desired_cy = anchor_y - head_lift - hh;
            let min_cx = margin_x + hw;
            let max_cx = pane.width - margin_x - hw;
            let cx = if min_cx <= max_cx {
                desired_cx.clamp(min_cx, max_cx)
            } else {
                pane.width * 0.5
            };
            let min_cy = margin_y + hh;
            let max_cy = pane.height - margin_y - hh;
            let cy = if min_cy <= max_cy {
                desired_cy.clamp(min_cy, max_cy)
            } else {
                pane.height * 0.5
            };

            let (fill, border, text_color) = match bubble.style {
                SpeechBubbleStyle::Speech => (
                    RenderColor::rgba(252.0 / 255.0, 249.0 / 255.0, 238.0 / 255.0, 0.94),
                    RenderColor::rgba(30.0 / 255.0, 32.0 / 255.0, 42.0 / 255.0, 0.96),
                    RenderColor::rgba(22.0 / 255.0, 24.0 / 255.0, 34.0 / 255.0, 1.0),
                ),
                SpeechBubbleStyle::Thought => (
                    RenderColor::rgba(232.0 / 255.0, 244.0 / 255.0, 1.0, 0.92),
                    RenderColor::rgba(66.0 / 255.0, 98.0 / 255.0, 146.0 / 255.0, 0.92),
                    RenderColor::rgba(28.0 / 255.0, 44.0 / 255.0, 72.0 / 255.0, 1.0),
                ),
                SpeechBubbleStyle::Shout => (
                    RenderColor::rgba(1.0, 242.0 / 255.0, 186.0 / 255.0, 0.96),
                    RenderColor::rgba(196.0 / 255.0, 48.0 / 255.0, 32.0 / 255.0, 1.0),
                    RenderColor::rgba(42.0 / 255.0, 18.0 / 255.0, 12.0 / 255.0, 1.0),
                ),
            };

            let corner_r = match bubble.style {
                SpeechBubbleStyle::Shout => 0.25 * line_h,
                SpeechBubbleStyle::Thought => 0.7 * line_h,
                SpeechBubbleStyle::Speech => 0.45 * line_h,
            };
            let stroke_px = match bubble.style {
                SpeechBubbleStyle::Shout => 2.5,
                _ => 1.6,
            };
            let stroke_w = stroke_px * world_per_px;

            // Pointer tail pointing downward from the bubble bottom (`cy + hh`) toward `anchor_y`.
            let tip_x = anchor_x.clamp(cx - hw * 0.85, cx + hw * 0.85);
            let tip_y = (anchor_y - head_lift * 0.35).max(cy + hh + 0.1 * line_h);
            match bubble.style {
                SpeechBubbleStyle::Thought => {
                    let mid_x = (cx + tip_x) * 0.5;
                    let mid_y = (cy + hh + tip_y) * 0.5;
                    for (px, py, r) in [
                        (mid_x, mid_y - 0.18 * line_h, 0.24 * line_h),
                        (tip_x, tip_y - 0.12 * line_h, 0.15 * line_h),
                    ] {
                        let pts = circle_points(px, py, r)
                            .into_iter()
                            .map(|p| to_world(p.x, p.y))
                            .collect();
                        let mut dot = RenderPolygon::filled(pts, fill);
                        dot.stroke = Some(engine_common::Stroke::new(border, stroke_w));
                        frame.push_primitive(SPEECH_BUBBLE_LAYER, RenderPrimitive::Polygon(dot));
                    }
                }
                SpeechBubbleStyle::Speech | SpeechBubbleStyle::Shout => {
                    let base_x = anchor_x.clamp(cx - hw * 0.55, cx + hw * 0.55);
                    let tail_hw = (0.35 * line_h).min(hw * 0.3);
                    let mut tail = RenderPolygon::filled(
                        vec![
                            to_world(base_x - tail_hw, cy + hh - stroke_px),
                            to_world(base_x + tail_hw, cy + hh - stroke_px),
                            to_world(tip_x, tip_y),
                        ],
                        fill,
                    );
                    tail.stroke = Some(engine_common::Stroke::new(border, stroke_w));
                    frame.push_primitive(SPEECH_BUBBLE_LAYER, RenderPrimitive::Polygon(tail));
                }
            }

            // Main comic bubble body (laid out upright in pane pixels, projected to world).
            rendered_rects.push([
                pane.x + cx - hw,
                pane.y + cy - hh,
                pane.x + cx + hw,
                pane.y + cy + hh,
            ]);
            let body_pts = rounded_rect_points(cx, cy, hw, hh, corner_r)
                .into_iter()
                .map(|p| to_world(p.x, p.y))
                .collect();
            let mut body = RenderPolygon::filled(body_pts, fill);
            body.stroke = Some(engine_common::Stroke::new(border, stroke_w));
            frame.push_primitive(SPEECH_BUBBLE_LAYER, RenderPrimitive::Polygon(body));

            // Centered lines of text stacked top-to-bottom in upright pane pixels.
            let total_text_h = lines.len() as f32 * line_h;
            let top_y = cy - total_text_h * 0.5 + line_h * 0.5;
            for (idx, line) in lines.iter().enumerate() {
                let ly = top_y + idx as f32 * line_h;
                frame.push_primitive(
                    SPEECH_BUBBLE_LAYER + 1,
                    RenderPrimitive::Text(RenderText {
                        position: to_world(cx, ly),
                        text: line.clone(),
                        color: text_color,
                        size: font_px,
                        anchor: TextAnchor::Center,
                    }),
                );
            }
        }
    }
    rendered_rects
}

/// Conservative glyph-width approximation in logical pixels so comic speech
/// bubbles contain tabular digits and proportional glyphs safely around
/// Slint-centered lines.
fn estimate_speech_line_width(line: &str, font_px: f32) -> f32 {
    let units: f32 = line
        .chars()
        .map(|ch| match ch {
            '0'..='9' => 0.60,
            ' ' | '\'' | '`' | '.' | ',' | ':' | ';' | '!' | '|' | 'i' | 'l' | 'I' | 'j' => 0.34,
            'f' | 'r' | 't' | '(' | ')' | '[' | ']' | '-' | '/' => 0.44,
            'W' | 'M' | 'm' | 'w' | '@' | '%' | 'Q' | 'O' | 'G' | 'D' | 'H' | 'N' | 'U' => 0.80,
            c if c.is_ascii_uppercase() => 0.68,
            _ => 0.58,
        })
        .sum();
    units * font_px * 1.10
}

/// Reachability classification for a ballistic cannon solution relative to the
/// cannon's `[min_power, max_power]` launch-speed limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BallisticReach {
    /// Solved launch speed lies within `min_power..=max_power`.
    InRange,
    /// Target is too close (or too low at close range) — every valid candidate
    /// arc needs speed below `min_power`; backing away opens a valid arc.
    TooClose,
    /// Target is beyond maximum ballistic reach — every valid candidate arc
    /// needs speed above `max_power`; advancing brings it into range.
    TooFar,
}

/// Solves a physically achievable ballistic `(elevation_rad, launch_speed, reach)`
/// for a Scorched Earth tank muzzle firing under discrete symplectic-Euler
/// integration (inheriting `carried_velocity`) toward `target`.
///
/// Returns `None` when `target` is behind the barrel (`dx_forward <= 0.5`) or
/// steeper than the turret's maximum elevation (`84°`) so no candidate arc can
/// climb to it.
pub(crate) fn solve_tank_ballistic_aim(
    muzzle: Vec2,
    facing: f32,
    carried_velocity: Vec2,
    target: Vec2,
    min_power: f32,
    max_power: f32,
) -> Option<(f32, f32, BallisticReach)> {
    let delta = target - muzzle;
    let dx_forward = delta.x * facing;
    if dx_forward <= 0.5 {
        return None;
    }
    let los = delta.y.atan2(dx_forward);
    let min_elev = 6.0_f32.to_radians();
    let max_elev = 84.0_f32.to_radians();
    let opt_elev = (std::f32::consts::FRAC_PI_4 + 0.5 * los).clamp(min_elev, max_elev);
    let (primary_arc, secondary_arc) = if los < 10.0_f32.to_radians() {
        (24.0_f32.to_radians(), 14.0_f32.to_radians())
    } else {
        (14.0_f32.to_radians(), 24.0_f32.to_radians())
    };
    let candidates = [
        (los + primary_arc).clamp(min_elev, max_elev),
        (los + secondary_arc).clamp(min_elev, max_elev),
        opt_elev,
        (los + 36.0_f32.to_radians()).clamp(min_elev, max_elev),
        68.0_f32.to_radians(),
        78.0_f32.to_radians(),
    ];

    let mut fallback: Option<(f32, f32, BallisticReach, f32)> = None;
    for elev in candidates {
        let dir = Vec2::new(facing * elev.cos(), elev.sin());
        let Some(speed) = scenario_scorched_earth::host::solve_firing_power(
            muzzle,
            dir,
            carried_velocity,
            target,
            max_power,
        ) else {
            continue;
        };
        if !speed.is_finite() {
            continue;
        }
        if (min_power..=max_power).contains(&speed) {
            return Some((elev, speed, BallisticReach::InRange));
        }
        let reach = if speed < min_power {
            BallisticReach::TooClose
        } else {
            BallisticReach::TooFar
        };
        let clamped = speed.clamp(min_power, max_power);
        let err = (speed - clamped).abs();
        let prefer = match fallback {
            None => true,
            Some((_, _, best_reach, best_err)) => {
                (reach == BallisticReach::TooClose && best_reach == BallisticReach::TooFar)
                    || (reach == best_reach && err < best_err)
            }
        };
        if prefer {
            fallback = Some((elev, clamped, reach, err));
        }
    }
    fallback.map(|(elev, speed, reach, _)| (elev, speed, reach))
}

/// Scripted testbed Clock Tank controller translating a world-space move goal
/// and optional aim/fire target into ordinary [`TankControls`].
///
/// Uses the Scorched Earth turret convention (`barrel_dir = (facing * cos(elev), sin(elev))`
/// where positive `aim_milli` increases `elevation` regardless of `facing`) and
/// closed-loop elevation (`±40°/s`) + launch-speed (`±12 m/s²`) slewing,
/// accounting for the hull's `carried_velocity` at the barrel pivot.
#[allow(clippy::too_many_arguments)]
pub(crate) fn scripted_tank_controls(
    pos: Vec2,
    muzzle: Vec2,
    carried_velocity: Vec2,
    elevation: f32,
    facing: f32,
    speed: f32,
    min_power: f32,
    max_power: f32,
    reload_ready: bool,
    goal_pos: Option<Vec2>,
    aim_target: Option<Vec2>,
    weapons_free: bool,
    arrival_radius: f32,
    arena_x_bounds: Option<[f32; 2]>,
) -> TankControls {
    let mut drive_milli = if let Some(goal) = goal_pos {
        let dx = goal.x - pos.x;
        if dx.abs() <= arrival_radius {
            0
        } else {
            ((dx / (arrival_radius * 1.5).max(1.0)).clamp(-1.0, 1.0) * 1000.0).round() as i16
        }
    } else {
        0
    };

    let (aim_milli, power_milli, fire) = if let Some(target) = aim_target {
        let dx_forward = (target.x - muzzle.x) * facing;
        let can_step_dir = |dir: f32| {
            arena_x_bounds.is_none_or(|[min_x, max_x]| {
                if dir < 0.0 {
                    pos.x > min_x + 6.0
                } else {
                    pos.x < max_x - 6.0
                }
            })
        };
        if let Some((desired_elev, desired_speed, reach)) = solve_tank_ballistic_aim(
            muzzle,
            facing,
            carried_velocity,
            target,
            min_power,
            max_power,
        ) {
            let backing_clear = match reach {
                BallisticReach::InRange => {
                    dx_forward < 4.5 && goal_pos.is_none() && can_step_dir(-facing)
                }
                BallisticReach::TooClose => goal_pos.is_none() && can_step_dir(-facing),
                BallisticReach::TooFar => false,
            };
            if backing_clear {
                // Back away from close targets until a safe in-range arc opens
                // outside self-blast distance.
                drive_milli = (-facing * 750.0).round() as i16;
            } else if reach == BallisticReach::TooFar
                && dx_forward >= 4.5
                && goal_pos.is_none()
                && can_step_dir(facing)
            {
                // Target is past maximum ballistic reach: advance into range.
                drive_milli = (facing * 750.0).round() as i16;
            }
            let elev_err = desired_elev - elevation;
            let speed_err = desired_speed - speed;
            let aim_cmd = (elev_err * 24.0).clamp(-1.0, 1.0);
            let power_cmd = (speed_err * 2.5).clamp(-1.0, 1.0);
            let aligned = elev_err.abs() < 0.012
                && speed_err.abs() < 0.40
                && reach == BallisticReach::InRange
                && !backing_clear;
            (
                (aim_cmd * 1000.0).round() as i16,
                (power_cmd * 1000.0).round() as i16,
                weapons_free && reload_ready && aligned,
            )
        } else {
            // Target is behind the barrel or steeper than max elevation: back up
            // (preserving any explicit move goal) to bring it into the firing cone.
            if goal_pos.is_none() && can_step_dir(-facing) {
                drive_milli = (-facing * 750.0).round() as i16;
            }
            let target_elev = if dx_forward > 0.5 {
                84.0_f32.to_radians()
            } else {
                75.0_f32.to_radians()
            };
            let elev_err = target_elev - elevation;
            let aim_cmd = (elev_err * 3.0).clamp(-1.0, 1.0);
            ((aim_cmd * 1000.0).round() as i16, 0, false)
        }
    } else {
        (0, 0, false)
    };

    TankControls {
        drive_milli,
        aim_milli,
        power_milli,
        fire,
    }
}

/// Spacewars ship steering law matching `ship_training::steer_toward_direction`:
/// positive `horizontal` (`turn_milli > 0`) steers clockwise (decreasing `angle`).
fn steer_ship_toward(angle: f32, spin: f32, desired_angle: f32, kp: f32, kd: f32) -> (f32, f32) {
    let err = wrap_angle(desired_angle - angle);
    let turn = (-err * kp + spin * kd).clamp(-1.0, 1.0);
    (turn, err)
}

/// Scripted testbed Spacewars ship controller translating [`ShipOrders`] into
/// ordinary [`ShipControls`] (no physics shortcuts).
pub(crate) fn scripted_ship_controls(
    flight: &FreeFlightObservation,
    orders: &ShipOrders,
    arrival_radius: f32,
) -> ShipControls {
    let pos = flight.ship.position;
    let vel = flight.ship.velocity;
    let angle = flight.ship.angle;
    let spin = flight.ship.spin;
    let nose = Vec2::new(-angle.sin(), angle.cos());

    // Priority 1: when engaging with no explicit nav goal, point at fire target and fire.
    if orders.weapons_free
        && let Some(target) = orders.fire_target
        && !orders.has_nav_goal
    {
        let rel_pos = target.position - pos;
        let dist = rel_pos.length().max(1.0);
        let lead = target.position + (target.velocity - vel) * (dist / 160.0).clamp(0.0, 1.2);
        let to_lead = lead - pos;
        let desired_angle = (-to_lead.x).atan2(to_lead.y);
        let (turn, err) = steer_ship_toward(angle, spin, desired_angle, 2.2, 0.45);
        let aligned = err.abs() < 0.14;
        let thrust: f32 = if dist > 90.0 && err.abs() < 0.5 {
            0.75
        } else if dist < 45.0 {
            0.0
        } else {
            0.3
        };
        let brake: f32 = if dist < 45.0 && vel.length() > 4.0 {
            0.7
        } else {
            0.0
        };
        return ShipControls {
            turn_milli: (turn * 1000.0).round() as i16,
            thrust_milli: (thrust * 1000.0).round() as u16,
            brake_milli: (brake * 1000.0).round() as u16,
            wings: dist > 160.0 && err.abs() < 0.25,
            laser: aligned && dist < 230.0,
            cannon: aligned && dist < 180.0,
        };
    }

    if !orders.has_nav_goal {
        let brake: f32 = if vel.length() > 0.5 { 0.8 } else { 0.0 };
        let turn = (spin * 0.6).clamp(-1.0, 1.0);
        return ShipControls {
            turn_milli: (turn * 1000.0).round() as i16,
            thrust_milli: 0,
            brake_milli: (brake * 1000.0).round() as u16,
            wings: false,
            laser: false,
            cannon: false,
        };
    }

    let rel_pos = orders.nav_goal - pos;
    let rel_vel = vel - orders.nav_goal_velocity;
    let dist = rel_pos.length();

    // Landing mode: hold landed brake ONLY when already parked at the requested
    // destination (not when taking off from another planet to fly elsewhere).
    if orders.want_land
        && flight.landing.phase == LandingPhase::Landed
        && dist <= arrival_radius.max(24.0)
    {
        return ShipControls {
            turn_milli: 0,
            thrust_milli: 0,
            brake_milli: 1000,
            wings: false,
            laser: false,
            cannon: false,
        };
    }

    if orders.want_land && dist < 24.0 {
        let outward = if (pos - flight.planet_motion.position).length_squared() > 1e-4 {
            (pos - flight.planet_motion.position).normalized()
        } else {
            Vec2::Y
        };
        let desired_angle = (-outward.x).atan2(outward.y);
        let (turn, err) = steer_ship_toward(angle, spin, desired_angle, 2.4, 0.55);
        let radial_speed = rel_vel.dot(outward);
        let thrust: f32 = if err.abs() < 0.35 && radial_speed < -2.2 {
            ((-radial_speed - 1.5) * 0.35).clamp(0.15, 0.85)
        } else {
            0.0
        };
        let brake: f32 = if err.abs() < 0.35 && rel_vel.length() > 1.0 {
            0.8
        } else {
            0.2
        };
        return ShipControls {
            turn_milli: (turn * 1000.0).round() as i16,
            thrust_milli: (thrust * 1000.0).round() as u16,
            brake_milli: (brake * 1000.0).round() as u16,
            wings: false,
            laser: false,
            cannon: false,
        };
    }

    // PD velocity-shaping toward `nav_goal` while compensating for gravity.
    let desired_speed = (dist * 0.45).min(if orders.want_land { 28.0 } else { 42.0 });
    let desired_vel = if dist > 1e-3 {
        (rel_pos / dist) * desired_speed
    } else {
        Vec2::ZERO
    };
    let accel_cmd = (desired_vel - rel_vel) * 1.6 - flight.gravity;
    let accel_mag = accel_cmd.length();
    let (turn, thrust, brake): (f32, f32, f32) =
        if dist <= arrival_radius && rel_vel.length() <= 2.0 {
            ((spin * 0.6).clamp(-1.0, 1.0), 0.0, 0.9)
        } else if accel_mag > 0.5 {
            let desired_angle = (-accel_cmd.x).atan2(accel_cmd.y);
            let (turn, _) = steer_ship_toward(angle, spin, desired_angle, 2.4, 0.55);
            let alignment = nose.dot(accel_cmd / accel_mag);
            let thrust = if alignment > 0.45 {
                (accel_mag / 26.0).clamp(0.15, 1.0) * alignment
            } else {
                0.0
            };
            let brake = if alignment < -0.25 && rel_vel.length() > 4.0 {
                0.75
            } else {
                0.0
            };
            (turn, thrust, brake)
        } else {
            ((spin * 0.6).clamp(-1.0, 1.0), 0.0, 0.6)
        };

    let (laser, cannon) = if orders.weapons_free
        && let Some(target) = orders.fire_target
    {
        let to_target = target.position - pos;
        let tdist = to_target.length().max(1.0);
        let aligned = nose.dot(to_target / tdist) > 0.96;
        (aligned && tdist < 230.0, aligned && tdist < 180.0)
    } else {
        (false, false)
    };

    ShipControls {
        turn_milli: (turn * 1000.0).round() as i16,
        thrust_milli: (thrust * 1000.0).round() as u16,
        brake_milli: (brake * 1000.0).round() as u16,
        wings: !orders.want_land && dist > 180.0 && thrust > 0.6,
        laser,
        cannon,
    }
}

/// Scripted testbed on-foot spaceling controller translating a world-space
/// goal on a curved/flat gravity surface into ordinary `(walk, jump, grip)`.
pub(crate) fn scripted_spaceling_controls(
    snap: &SpacelingSnapshot,
    gravity: Vec2,
    goal_pos: Vec2,
    want_grip: bool,
    arrival_radius: f32,
) -> (f32, bool, bool) {
    let up = if gravity.length_squared() > 1e-4 {
        (-gravity).normalized()
    } else {
        Vec2::Y
    };
    let right = Vec2::new(up.y, -up.x);
    let delta = goal_pos - snap.motion.position;
    let tangential = delta.dot(right);
    let vertical = delta.dot(up);
    let dist = delta.length();
    if dist <= arrival_radius {
        return (0.0, snap.needs_get_up(), want_grip);
    }
    let walk = (tangential / arrival_radius.max(0.8)).clamp(-1.0, 1.0);
    let tangent_speed = snap.motion.linear_velocity.dot(right);
    let jump = snap.needs_get_up()
        || (snap.grounded()
            && (vertical > 1.2 || (tangential.abs() > 1.5 && tangent_speed.abs() < 0.15)));
    (walk, jump, want_grip)
}

fn wrap_angle(mut radians: f32) -> f32 {
    while radians > std::f32::consts::PI {
        radians -= std::f32::consts::TAU;
    }
    while radians < -std::f32::consts::PI {
        radians += std::f32::consts::TAU;
    }
    radians
}

#[cfg(test)]
mod tests {
    use super::*;
    use spacewars_control::DirectorTarget;

    #[test]
    fn lease_table_counts_down_deterministically_and_expires() {
        let mut table = LeaseTable::default();
        let status = table.set(
            "clock.duck",
            DirectorGoal::new(
                DirectorDirective::GoTo,
                DirectorTarget::Point { pos: [10.0, -30.0] },
                100,
            ),
            Some([0.0, -30.0]),
        );
        assert_eq!(status.lease_id, 1);
        assert_eq!(status.directive, "go_to");
        assert_eq!(status.status, "active");
        // 100 ms at 60 Hz => ceil(6.0) = 6 ticks.
        assert_eq!(table.get("clock.duck").unwrap().remaining_ticks, 6);
        for _ in 0..5 {
            assert!(table.tick_all().is_empty());
        }
        assert_eq!(
            table.tick_all(),
            vec![ExpiredLease {
                actor: "clock.duck".to_owned(),
                human_overridden: false,
            }]
        );
        assert!(table.get("clock.duck").is_none());
    }

    #[test]
    fn lease_table_clears_exact_prefix_and_all() {
        let mut table = LeaseTable::default();
        let goal = DirectorGoal::new(DirectorDirective::Hold, DirectorTarget::SelfPos, 5_000);
        let s0 = table.set("clock.crow:0", goal.clone(), None);
        let s1 = table.set("clock.crow:1", goal.clone(), None);
        let s2 = table.set("clock.duck", goal, None);
        assert_eq!([s0.lease_id, s1.lease_id, s2.lease_id], [1, 2, 3]);

        let cleared_crows = table.clear(Some("clock.crow"));
        assert_eq!(cleared_crows.len(), 2);
        assert!(table.get("clock.duck").is_some());

        assert!(table.latch_human_override("clock.duck"));
        assert!(!table.get("clock.duck").unwrap().is_executing());
        let cleared_all = table.clear(None);
        assert_eq!(
            cleared_all,
            vec![ExpiredLease {
                actor: "clock.duck".to_owned(),
                human_overridden: true,
            }]
        );
        assert!(table.is_empty());
    }

    #[test]
    fn lease_dwell_counter_requires_continuous_settled_ticks() {
        let mut lease = ActiveLease::new(
            1,
            DirectorGoal::new(DirectorDirective::Dwell, DirectorTarget::SelfPos, 5_000),
            Some([0.0, 0.0]),
        );
        assert!(!lease.update_dwell(true, true, 3));
        assert!(!lease.update_dwell(true, true, 3));
        // Stepping outside resets the counter.
        assert!(!lease.update_dwell(false, true, 3));
        assert_eq!(lease.dwell_ticks, 0);
        assert!(!lease.update_dwell(true, true, 3));
        assert!(!lease.update_dwell(true, true, 3));
        assert!(lease.update_dwell(true, true, 3));
    }

    #[test]
    fn scripted_ship_steering_turns_toward_left_and_right_targets_and_damps_spin() {
        use engine_common::Scenario;
        use scenario_spacewars::surface_sortie::SurfaceSortieScenario;
        use std::time::Duration;

        let mut state = SurfaceSortieScenario::init_open_space_flight(1, 1, &[]);
        SurfaceSortieScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
        let base_flight = state.free_flight_observation(0).expect("open space flight");

        let make_flight = |angle: f32, spin: f32, landed: bool| {
            let mut f = base_flight.clone();
            f.ship.position = Vec2::ZERO;
            f.ship.velocity = Vec2::ZERO;
            f.ship.angle = angle;
            f.ship.spin = spin;
            f.gravity = Vec2::ZERO;
            if landed {
                f.landing.phase = LandingPhase::Landed;
            }
            f
        };

        // B5: Positive horizontal steers clockwise (decreasing angle).
        // Target to the right (+X) from upright (angle = 0) needs clockwise turn (> 0).
        let right_orders = ShipOrders {
            has_nav_goal: true,
            nav_goal: Vec2::new(60.0, 0.0),
            nav_goal_velocity: Vec2::ZERO,
            want_land: false,
            weapons_free: false,
            fire_target: None,
        };
        let right_ctrl = scripted_ship_controls(&make_flight(0.0, 0.0, false), &right_orders, 8.0);
        assert!(
            right_ctrl.turn_milli > 500,
            "target to the right must command positive (clockwise) turn, got {}",
            right_ctrl.turn_milli
        );

        // Target to the left (-X) from upright needs counter-clockwise turn (< 0).
        let left_orders = ShipOrders {
            nav_goal: Vec2::new(-60.0, 0.0),
            ..right_orders
        };
        let left_ctrl = scripted_ship_controls(&make_flight(0.0, 0.0, false), &left_orders, 8.0);
        assert!(
            left_ctrl.turn_milli < -500,
            "target to the left must command negative (CCW) turn, got {}",
            left_ctrl.turn_milli
        );

        // Idle spin damping: positive CCW spin needs positive clockwise counter-torque (> 0).
        let idle = ShipOrders::default();
        let damp_ccw = scripted_ship_controls(&make_flight(0.0, 1.5, false), &idle, 8.0);
        assert!(damp_ccw.turn_milli > 0);
        let damp_cw = scripted_ship_controls(&make_flight(0.0, -1.5, false), &idle, 8.0);
        assert!(damp_cw.turn_milli < 0);

        // B4: When landed on Planet A and ordered to land on distant Planet B, do NOT park with brake=1000.
        let far_land = ShipOrders {
            has_nav_goal: true,
            nav_goal: Vec2::new(0.0, 200.0),
            nav_goal_velocity: Vec2::ZERO,
            want_land: true,
            weapons_free: false,
            fire_target: None,
        };
        let takeoff = scripted_ship_controls(&make_flight(0.0, 0.0, true), &far_land, 8.0);
        assert!(
            takeoff.thrust_milli > 0 && takeoff.brake_milli < 1000,
            "land_on distant planet from landed ship must thrust for takeoff, got {takeoff:?}"
        );
    }

    #[test]
    fn scripted_tank_controls_aims_and_fires_for_both_left_and_right_facing_tanks() {
        let min_p = engine_rapier::cannon::MIN_POWER;
        let max_p = engine_rapier::cannon::MAX_POWER;
        let (desired_elev, desired_speed, reach) = solve_tank_ballistic_aim(
            Vec2::new(-20.0, -30.0),
            1.0,
            Vec2::ZERO,
            Vec2::new(20.0, -30.0),
            min_p,
            max_p,
        )
        .expect("solvable flat shot");
        assert_eq!(reach, BallisticReach::InRange);

        // Right-facing tank (slot 0, facing +1) engaging target to its right.
        let right_low = scripted_tank_controls(
            Vec2::new(-20.0, -30.0),
            Vec2::new(-20.0, -30.0),
            Vec2::ZERO,
            0.1,
            1.0,
            min_p,
            min_p,
            max_p,
            true,
            None,
            Some(Vec2::new(20.0, -30.0)),
            true,
            2.5,
            None,
        );
        assert!(right_low.aim_milli > 0, "must elevate toward ballistic arc");
        assert!(
            right_low.power_milli > 0,
            "must slew power up toward solution"
        );
        assert!(!right_low.fire, "must wait until aligned before firing");

        // Left-facing tank (slot 1, facing -1) engaging target to its left (B9).
        let left_low = scripted_tank_controls(
            Vec2::new(20.0, -30.0),
            Vec2::new(20.0, -30.0),
            Vec2::ZERO,
            0.1,
            -1.0,
            min_p,
            min_p,
            max_p,
            true,
            None,
            Some(Vec2::new(-20.0, -30.0)),
            true,
            2.5,
            None,
        );
        assert!(
            left_low.aim_milli > 0,
            "left-facing tank must elevate positively in local elevation convention, got {}",
            left_low.aim_milli
        );
        assert_eq!(left_low.aim_milli, right_low.aim_milli);
        assert_eq!(left_low.power_milli, right_low.power_milli);

        // Aim-only (weapons_free: false) still slews turret and power but never fires.
        let aim_only = scripted_tank_controls(
            Vec2::new(-20.0, -30.0),
            Vec2::new(-20.0, -30.0),
            Vec2::ZERO,
            desired_elev,
            1.0,
            desired_speed,
            min_p,
            max_p,
            true,
            None,
            Some(Vec2::new(20.0, -30.0)),
            false,
            2.5,
            None,
        );
        assert!(!aim_only.fire, "weapons_free=false must hold fire");

        // When aligned in elevation and speed, both facing directions fire.
        let right_aligned = scripted_tank_controls(
            Vec2::new(-20.0, -30.0),
            Vec2::new(-20.0, -30.0),
            Vec2::ZERO,
            desired_elev,
            1.0,
            desired_speed,
            min_p,
            max_p,
            true,
            None,
            Some(Vec2::new(20.0, -30.0)),
            true,
            2.5,
            None,
        );
        let left_aligned = scripted_tank_controls(
            Vec2::new(20.0, -30.0),
            Vec2::new(20.0, -30.0),
            Vec2::ZERO,
            desired_elev,
            -1.0,
            desired_speed,
            min_p,
            max_p,
            true,
            None,
            Some(Vec2::new(-20.0, -30.0)),
            true,
            2.5,
            None,
        );
        assert!(right_aligned.fire && left_aligned.fire);

        // B1: Close floor target below min_power (12 m/s) classifies as TooClose
        // and backs away instead of driving forward for BOTH facings.
        for facing in [1.0_f32, -1.0_f32] {
            let pos = Vec2::new(-40.0 * facing, -30.5);
            let muzzle = pos + Vec2::new(1.8 * facing, 1.5);
            let close_target = Vec2::new(-36.0 * facing, -32.2);
            let (_, _, close_reach) =
                solve_tank_ballistic_aim(muzzle, facing, Vec2::ZERO, close_target, min_p, max_p)
                    .expect("close floor target yields TooClose fallback");
            assert_eq!(
                close_reach,
                BallisticReach::TooClose,
                "facing={facing} close floor target must classify as TooClose"
            );
            let ctrl = scripted_tank_controls(
                pos,
                muzzle,
                Vec2::ZERO,
                0.4,
                facing,
                min_p,
                min_p,
                max_p,
                true,
                None,
                Some(close_target),
                true,
                2.5,
                Some([-65.0, 65.0]),
            );
            assert!(
                f32::from(ctrl.drive_milli) * facing < 0.0 && !ctrl.fire,
                "B1: facing={facing} close Engage must back up without firing, got {ctrl:?}"
            );

            // Explicit move goal must NOT be overwritten by TooClose backoff.
            let hold_close = scripted_tank_controls(
                pos,
                muzzle,
                Vec2::ZERO,
                0.4,
                facing,
                min_p,
                min_p,
                max_p,
                true,
                Some(pos),
                Some(close_target),
                true,
                2.5,
                Some([-65.0, 65.0]),
            );
            assert_eq!(
                hold_close.drive_milli, 0,
                "explicit Hold goal must never be overwritten by ballistic backoff"
            );
        }

        // B1: Steep overhead target beyond 84 deg (even with dx_forward >= 4.5 m)
        // returns None and backs up cleanly to widen the horizontal stand-off.
        let steep = scripted_tank_controls(
            Vec2::new(-40.0, -30.0),
            Vec2::new(-38.2, -28.5),
            Vec2::ZERO,
            0.5,
            1.0,
            25.0,
            min_p,
            max_p,
            true,
            None,
            Some(Vec2::new(-33.0, 31.0)),
            true,
            2.5,
            Some([-65.0, 65.0]),
        );
        assert!(
            steep.drive_milli < 0 && !steep.fire,
            "B1: steep overhead target beyond max elevation must back up, got {steep:?}"
        );

        // Far out-of-range target classifies as TooFar and advances forward.
        let far = scripted_tank_controls(
            Vec2::new(-50.0, -30.0),
            Vec2::new(-48.2, -28.5),
            Vec2::ZERO,
            0.5,
            1.0,
            max_p,
            min_p,
            max_p,
            true,
            None,
            Some(Vec2::new(120.0, -30.0)),
            true,
            2.5,
            Some([-65.0, 65.0]),
        );
        assert!(
            far.drive_milli > 0 && !far.fire,
            "out-of-range TooFar target must advance into range, got {far:?}"
        );

        // Target behind a right-facing tank rolls it backward to open firing arc.
        let behind = scripted_tank_controls(
            Vec2::new(-20.0, -30.0),
            Vec2::new(-20.0, -30.0),
            Vec2::ZERO,
            0.4,
            1.0,
            25.0,
            min_p,
            max_p,
            true,
            None,
            Some(Vec2::new(-30.0, -10.0)),
            true,
            2.5,
            Some([-65.0, 65.0]),
        );
        assert!(behind.drive_milli < 0 && !behind.fire);

        // N3: Carried pivot velocity compensation hits the target accurately
        // under Scorched Earth's discrete symplectic-Euler shell integration.
        let muzzle = Vec2::new(-38.0, -30.0);
        let target = Vec2::new(0.0, -32.2);
        let dt = 1.0_f32 / 60.0;
        let g = engine_rapier::SURFACE_GRAVITY;
        let mut solved_speeds = Vec::new();
        for vx in [-2.5_f32, 0.0, 2.5] {
            let carried = Vec2::new(vx, 0.0);
            let (elev, speed, r) =
                solve_tank_ballistic_aim(muzzle, 1.0, carried, target, min_p, max_p)
                    .expect("moving shot solvable");
            assert_eq!(r, BallisticReach::InRange);
            solved_speeds.push(speed);
            let dir = Vec2::new(elev.cos(), elev.sin());
            let mut p = muzzle;
            let mut v = dir * speed + carried;
            let mut min_dist = f32::INFINITY;
            for _ in 0..300 {
                let prev = p;
                v.y -= g * dt;
                p += v * dt;
                // Closest point on discrete segment prev -> p to target.
                let seg = p - prev;
                let t = ((target - prev).dot(seg) / seg.length_squared().max(1e-9)).clamp(0.0, 1.0);
                let closest = prev + seg * t;
                min_dist = min_dist.min((closest - target).length());
                if p.y < target.y - 5.0 {
                    break;
                }
            }
            assert!(
                min_dist < 0.12,
                "N3: symplectic-Euler trajectory with vx={vx} must pass through target (min_dist={min_dist:.3}m)"
            );
        }
        assert!(
            solved_speeds[0] > solved_speeds[1] && solved_speeds[1] > solved_speeds[2],
            "N3: backward hull motion must raise launch speed and forward motion must lower it: {solved_speeds:?}"
        );
    }

    #[test]
    fn scripted_duck_conserves_stamina_faces_target_and_performs_emotes() {
        // Low stamina suppresses sprint on long runs.
        let low_energy = scripted_duck_controls(
            Vec2::new(0.0, -50.0),
            Vec2::ZERO,
            0.15,
            true,
            1.0,
            false,
            Vec2::new(40.0, -50.0),
            2.0,
            None,
            None,
            0,
        );
        assert!(low_energy.move_milli > 500 && !low_energy.run);

        let full_energy = scripted_duck_controls(
            Vec2::new(0.0, -50.0),
            Vec2::ZERO,
            0.9,
            true,
            1.0,
            false,
            Vec2::new(40.0, -50.0),
            2.0,
            None,
            None,
            0,
        );
        assert!(full_energy.run);

        // Settled duck turns gently toward a face target on the opposite side.
        let turn_left = scripted_duck_controls(
            Vec2::new(0.0, -50.0),
            Vec2::ZERO,
            1.0,
            true,
            1.0,
            false,
            Vec2::new(0.0, -50.0),
            2.0,
            Some(-10.0),
            None,
            0,
        );
        assert!(turn_left.move_milli < 0 && !turn_left.jump);

        // Emote::Hop pulses rising-edge jump; Emote::Dive pulses dive.
        let hop = scripted_duck_controls(
            Vec2::new(0.0, -50.0),
            Vec2::ZERO,
            1.0,
            true,
            1.0,
            false,
            Vec2::new(0.0, -50.0),
            2.0,
            None,
            Some(DirectorEmote::Hop),
            0,
        );
        assert!(hop.jump);
        let dive = scripted_duck_controls(
            Vec2::new(0.0, -50.0),
            Vec2::ZERO,
            1.0,
            true,
            1.0,
            false,
            Vec2::new(0.0, -50.0),
            2.0,
            None,
            Some(DirectorEmote::Dive),
            5,
        );
        assert!(dive.dive);
    }

    #[test]
    fn speech_bubble_table_ttl_and_world_overlay_render_and_clamp() {
        use spacewars_control::{
            SCENE_STATE_SCHEMA_VERSION, SceneActor, SceneActorController, SceneActorKind,
        };
        let mut bubbles = SpeechBubbleTable::default();
        assert_eq!(
            bubbles.set(
                "clock.duck",
                "Wait, did you just steal my spotlight?",
                SpeechBubbleStyle::Shout,
                500,
            ),
            Some("Wait, did you just steal my spotlight?".into())
        );
        assert_eq!(
            bubbles.set("clock.crow:0", "Caw.", SpeechBubbleStyle::Thought, 500),
            Some("Caw.".into())
        );
        let mut state = SceneState {
            schema_version: SCENE_STATE_SCHEMA_VERSION,
            scenario: "clock".into(),
            scenario_revision: 1,
            tick: 10,
            paused: false,
            game_over: false,
            camera: None,
            audio: None,
            clock: None,
            spacewars: None,
            actors: vec![
                SceneActor {
                    id: "clock.duck".into(),
                    kind: SceneActorKind::Duck,
                    seat: None,
                    pos: [-65.0, -50.0],
                    vel: [0.0, 0.0],
                    posture: "grounded".into(),
                    health: None,
                    energy: Some(1.0),
                    controller: SceneActorController::Scripted,
                    brain: Some("scripted".into()),
                    facing: Some("right".into()),
                    saying: None,
                    detail: None,
                    current_goal: None,
                    lease: None,
                },
                SceneActor {
                    id: "clock.crow:0".into(),
                    kind: SceneActorKind::Crow,
                    seat: None,
                    pos: [10.0, 18.0],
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
                    lease: None,
                },
            ],
            completed_leases: Vec::new(),
        };
        bubbles.annotate_scene(&mut state);
        assert_eq!(
            state.actors[0].saying.as_deref(),
            Some("Wait, did you just steal my spotlight?")
        );
        assert_eq!(state.actors[1].saying.as_deref(), Some("Caw."));

        let mut frame = RenderFrame::default();
        frame.camera = engine_common::Camera2::new(RenderPoint::ZERO, 120.0);
        let mut frames = vec![frame];
        overlay_speech_bubbles(
            &mut frames,
            Viewport::new(800.0, 480.0),
            crate::render::FrameLayout::EqualHorizontal,
            &state,
            &bubbles,
        );

        let text_lines: Vec<String> = frames[0]
            .layers
            .iter()
            .flat_map(|l| &l.primitives)
            .filter_map(|p| match p {
                RenderPrimitive::Text(t) => Some(t.text.clone()),
                _ => None,
            })
            .collect();
        assert!(
            text_lines.len() >= 3,
            "expected wrapped duck + crow lines, got {text_lines:?}"
        );
        assert!(text_lines.iter().any(|l| l == "Caw."));

        // Bubble polygons near the left wall stay clamped inside camera bounds.
        let bounds = frames[0].camera.world_bounds(800.0 / 480.0);
        let bubble_layer = frames[0]
            .layers
            .iter()
            .find(|l| l.z == SPEECH_BUBBLE_LAYER)
            .expect("speech bubble polygon layer");
        assert!(!bubble_layer.primitives.is_empty());
        for prim in &bubble_layer.primitives {
            if let RenderPrimitive::Polygon(poly) = prim {
                for pt in &poly.points {
                    assert!(pt.x >= bounds.min.x - 1.0 && pt.x <= bounds.max.x + 1.0);
                }
            }
        }

        // TTL expires after 30 ticks (500ms at 60 Hz).
        for _ in 0..30 {
            bubbles.tick_all();
        }
        assert!(bubbles.is_empty());
    }

    #[test]
    fn speech_overlay_fits_small_viewports_and_skips_spacewars_minimaps_while_rendering_text() {
        use spacewars_control::{
            SCENE_STATE_SCHEMA_VERSION, SceneActor, SceneActorController, SceneActorKind,
        };
        let mut bubbles = SpeechBubbleTable::default();
        bubbles.set(
            "spacewars.ship:0",
            "This is a deliberately long four-line dialogue line to stress tiny viewport clamping!",
            SpeechBubbleStyle::Speech,
            2_000,
        );
        let state = SceneState {
            schema_version: SCENE_STATE_SCHEMA_VERSION,
            scenario: "spacewars-classic".into(),
            scenario_revision: 1,
            tick: 1,
            paused: false,
            game_over: false,
            camera: None,
            audio: None,
            clock: None,
            spacewars: None,
            actors: vec![SceneActor {
                id: "spacewars.ship:0".into(),
                kind: SceneActorKind::Ship,
                seat: Some(0),
                pos: [0.0, 0.0],
                vel: [0.0, 0.0],
                posture: "flying".into(),
                health: Some(1.0),
                energy: Some(1.0),
                controller: SceneActorController::Scripted,
                brain: None,
                facing: None,
                saying: None,
                detail: None,
                current_goal: None,
                lease: None,
            }],
            completed_leases: Vec::new(),
        };

        // B2: Small landscape (800x120), small portrait (120x300), and degenerate (40x40)
        // viewports must never panic on clamp bounds.
        for vp in [
            Viewport::new(800.0, 120.0),
            Viewport::new(120.0, 300.0),
            Viewport::new(40.0, 40.0),
            Viewport::new(12.0, 12.0),
        ] {
            let mut frame = RenderFrame::default();
            frame.camera = engine_common::Camera2::new(RenderPoint::ZERO, 120.0);
            let mut frames = vec![frame];
            overlay_speech_bubbles(
                &mut frames,
                vp,
                crate::render::FrameLayout::EqualHorizontal,
                &state,
                &bubbles,
            );
            for layer in &frames[0].layers {
                for prim in &layer.primitives {
                    if let RenderPrimitive::Polygon(poly) = prim {
                        for pt in &poly.points {
                            assert!(pt.x.is_finite() && pt.y.is_finite());
                        }
                    }
                }
            }
        }

        // N7: Classic Spacewars (2 player panes + 2 minimaps) draws speech only on
        // player panes and emits visible speech text while suppressing world text.
        let mut frames = vec![RenderFrame::default(); 4];
        for frame in &mut frames {
            frame.camera = engine_common::Camera2::new(RenderPoint::ZERO, 120.0);
            frame.push_primitive(
                10,
                RenderPrimitive::Text(RenderText {
                    position: RenderPoint::ZERO,
                    text: "world-label".into(),
                    color: RenderColor::rgb(1.0, 1.0, 1.0),
                    size: 14.0,
                    anchor: TextAnchor::Center,
                }),
            );
        }
        let vp = Viewport::new(1280.0, 720.0);
        overlay_speech_bubbles(
            &mut frames,
            vp,
            crate::render::FrameLayout::SpacewarsLocalPlay,
            &state,
            &bubbles,
        );
        // Player panes (0, 1) receive bubbles; minimaps (2, 3) do not.
        for player_idx in [0usize, 1] {
            assert!(
                frames[player_idx]
                    .layers
                    .iter()
                    .any(|l| l.z == SPEECH_BUBBLE_LAYER),
                "player pane {player_idx} must render speech bubble"
            );
        }
        for map_idx in [2usize, 3] {
            assert!(
                !frames[map_idx]
                    .layers
                    .iter()
                    .any(|l| l.z >= SPEECH_BUBBLE_LAYER),
                "minimap pane {map_idx} must not render speech bubbles"
            );
        }
        let overlay = crate::render::raster_text_overlay(
            &frames,
            vp,
            crate::render::FrameLayout::SpacewarsLocalPlay,
        );
        assert!(
            !overlay.is_empty(),
            "Classic Spacewars must still project speech bubble text into the text overlay"
        );
        assert!(
            overlay.iter().all(|p| p.text.as_str() != "world-label"),
            "Classic Spacewars must keep non-speech world text suppressed"
        );

        // N2: 90-degree rotated camera keeps speech lines stacked vertically upright
        // in screen space rather than colliding onto a single screen y coordinate.
        let mut rot_frame = RenderFrame::default();
        rot_frame.camera = engine_common::Camera2::new(RenderPoint::ZERO, 120.0);
        rot_frame.camera.rotation = std::f32::consts::FRAC_PI_2;
        let mut rot_frames = vec![rot_frame];
        let rot_vp = Viewport::new(800.0, 480.0);
        overlay_speech_bubbles(
            &mut rot_frames,
            rot_vp,
            crate::render::FrameLayout::EqualHorizontal,
            &state,
            &bubbles,
        );
        let rot_overlay = crate::render::raster_text_overlay(
            &rot_frames,
            rot_vp,
            crate::render::FrameLayout::EqualHorizontal,
        );
        assert!(
            rot_overlay.len() >= 2,
            "expected multi-line bubble on rotated camera"
        );
        assert!(
            rot_overlay.iter().all(|p| p.text_centered),
            "speech bubble lines must use exact Slint centering"
        );
        assert!(
            (rot_overlay[1].text_y - rot_overlay[0].text_y) > 8.0,
            "rotated-camera speech lines must stack downward in screen Y ({:?})",
            rot_overlay
                .iter()
                .map(|p| (p.text.as_str(), p.text_x, p.text_y))
                .collect::<Vec<_>>()
        );
        assert!(
            estimate_speech_line_width("iiiiiiiiii", 16.0)
                < estimate_speech_line_width("WWWWWWWWWW", 16.0) * 0.5,
            "narrow glyphs should size bubbles noticeably tighter than wide glyphs"
        );
    }

    #[test]
    fn blocked_completed_lease_latches_terminal_failed_and_preserves_tick() {
        let mut table = LeaseTable::default();
        let status = table.set(
            "clock.crow:0",
            DirectorGoal::new(
                DirectorDirective::Exit,
                spacewars_control::DirectorTarget::Exit {
                    side: spacewars_control::DirectorExitSide::Right,
                },
                5_000,
            ),
            Some([0.0, 2.0]),
        );
        assert!(table.get("clock.crow:0").unwrap().is_executing());
        assert!(!table.get("clock.crow:0").unwrap().is_terminal_complete());

        table.record_completed_lease("clock.crow:0", LeaseEvalStatus::Blocked, 120);
        let lease = table.get("clock.crow:0").unwrap();
        assert!(lease.terminal_failed);
        assert!(lease.is_terminal_complete());
        assert!(!lease.is_executing());
        let completed = table.completed_leases();
        assert_eq!(completed.len(), 1);
        assert_eq!(completed[0].lease_id, status.lease_id);
        assert_eq!(completed[0].status, "blocked");
        assert_eq!(completed[0].completed_tick, 120);

        // Repeated Blocked reports preserve the first completion tick.
        table.record_completed_lease("clock.crow:0", LeaseEvalStatus::Blocked, 240);
        assert_eq!(table.completed_leases()[0].completed_tick, 120);

        // A later definitive Arrived outcome still supersedes Blocked.
        table.record_completed_lease("clock.crow:0", LeaseEvalStatus::Arrived, 260);
        let updated = table.completed_leases();
        assert_eq!(updated[0].status, "arrived");
        assert_eq!(updated[0].completed_tick, 260);

        // Clearing an already-arrived lease does not downgrade it to "cleared".
        let _ = table.clear(Some("clock.crow:0"));
        assert_eq!(table.completed_leases()[0].status, "arrived");
        assert_eq!(table.completed_leases()[0].completed_tick, 260);
    }

    #[test]
    fn lease_table_records_authoritative_cleared_replaced_and_expired_without_touching_obscured_flock()
     {
        let mut table = LeaseTable::default();
        table.sync_completed_leases(10);

        let flock = table.set(
            "clock.crow",
            DirectorGoal::new(
                DirectorDirective::GoTo,
                spacewars_control::DirectorTarget::Digit { slot: 1 },
                5_000,
            ),
            None,
        );
        let indiv = table.set(
            "clock.crow:0",
            DirectorGoal::new(
                DirectorDirective::GoTo,
                spacewars_control::DirectorTarget::Digit { slot: 2 },
                5_000,
            ),
            None,
        );
        // Obscuring flock lease with an individual crow lease does NOT complete flock lease!
        assert!(table.completed_leases().is_empty());

        // Clearing the individual lease records ONLY the individual lease as "cleared";
        // flock lease remains active and uncompleted.
        table.sync_completed_leases(25);
        let _ = table.clear(Some("clock.crow:0"));
        let completed = table.completed_leases();
        assert_eq!(completed.len(), 1);
        assert_eq!(completed[0].lease_id, indiv.lease_id);
        assert_eq!(completed[0].actor, "clock.crow:0");
        assert_eq!(completed[0].status, "cleared");
        assert_eq!(completed[0].completed_tick, 25);
        assert!(table.get("clock.crow").is_some());

        // Replacing the flock lease records the old flock lease as "replaced".
        table.sync_completed_leases(40);
        let flock2 = table.set(
            "clock.crow",
            DirectorGoal::new(
                DirectorDirective::GoTo,
                spacewars_control::DirectorTarget::Digit { slot: 3 },
                16, // 1 tick at 60 Hz
            ),
            None,
        );
        assert_eq!(table.completed_leases().len(), 2);
        assert_eq!(table.completed_leases()[1].lease_id, flock.lease_id);
        assert_eq!(table.completed_leases()[1].status, "replaced");

        // Expiring the replacement lease records it as "expired".
        table.sync_completed_leases(41);
        let expired = table.tick_all();
        assert_eq!(expired.len(), 1);
        let completed = table.completed_leases();
        assert_eq!(completed.len(), 3);
        assert_eq!(completed[2].lease_id, flock2.lease_id);
        assert_eq!(completed[2].status, "expired");
        assert_eq!(completed[2].completed_tick, 41);
    }
}
