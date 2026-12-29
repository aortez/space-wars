//! Cover-aware approach and departure around the existing physical surface loop.
//! This pilot consumes measured material cover and emits ordinary controls only.
pub use crate::landing_safety::SolarLandingPlan;
use crate::{
    BrainReset,
    combat_pilot::{CombatIntent, RulePilotV4},
    flight_pilot::FlightIntent,
    pilot::{PilotBrain, PilotGoal, PilotTelemetry, RulePilotV1},
    shortest_heading_error,
};
use engine_common::CombatBreakSettings;
use engine_core::Vec2;
use scenario_spacewars::{
    ShipForm,
    surface_sortie::{
        PilotLocation, SurfaceSortieAction, TransferResult,
        combat::TacticalSortieObservationV1,
        landing_objective::{LandingObjective, LandingObjectiveRoute},
        pilot::{LandingSiteId, PilotLandingSite},
    },
};
use serde::Serialize;

mod acquisition;
mod acquisition_wait;
mod actual_recovery;
mod cover_response;
mod cover_retry;
mod initial_cover;
mod selection;
pub use acquisition::{AcquisitionTelemetry, CandidateCheckCounts};
pub use acquisition_wait::{ACQUISITION_DEADLINE_TICKS, ACQUISITION_WAIT_PROFILE, AcquisitionWait};
pub use actual_recovery::{
    ACTUAL_ROUTE_ABORT_REASON, ACTUAL_ROUTE_RECOVERY_PROFILE, ActualRouteAbort, ActualRouteRecovery,
};
pub use cover_response::{
    COVER_RESPONSE_PROFILE, COVER_SEARCH_TICKS, CoverResponse, CoverSearch, MAX_COVER_PROBES,
};
pub use cover_retry::{COVER_RETRY_PROFILE, COVER_RETRY_TICKS, CoverRetryCooldown};
pub use initial_cover::{INITIAL_COVER_PROFILE, InitialCover, InitialCoverRequest};
pub(crate) use selection::exposed;
#[cfg(test)]
pub(crate) use selection::select as select_for_test;
pub use selection::{LandingChoiceComparison, LandingDirectionAssessment};
pub(crate) use selection::{approach_score, preferred_side};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TacticalGoal {
    Survey,
    SeekCover,
    Approach,
    Surface,
    Depart,
    Complete,
    Recover,
    Blocked,
}
impl TacticalGoal {
    pub fn label(self) -> &'static str {
        match self {
            Self::Survey => "choosing sheltered ground",
            Self::SeekCover => "circling into cover",
            Self::Approach => "descending behind cover",
            Self::Surface => "landing and capture",
            Self::Depart => "departing behind cover",
            Self::Complete => "capture sortie complete",
            Self::Recover => "recovering after sortie loss",
            Self::Blocked => "capture approach blocked",
        }
    }
}
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TacticalTelemetry {
    pub policy: &'static str,
    pub goal: TacticalGoal,
    pub goal_since: u64,
    pub started_tick: Option<u64>,
    pub completed_tick: Option<u64>,
    pub failed_tick: Option<u64>,
    pub failure: Option<&'static str>,
    pub replans: u32,
    pub cover_replans: u32,
    pub solar_replans: u32,
    pub circling_replans: u32,
    pub circling_remaining: Option<f32>,
    pub circling_progress_tick: Option<u64>,
    pub solar: Option<SolarLandingPlan>,
    pub invalidations: u32,
    pub objective_replans: u32,
    /// Cancelled live evidence is not a failed landing attempt.
    #[serde(skip_serializing_if = "is_zero")]
    pub live_invalidations: u32,
    /// Sites given up as they came within a tank's reach. Each is a replan,
    /// which counts against this budget of its own rather than the landing's
    /// retries, since the site failed no landing.
    #[serde(skip_serializing_if = "is_zero")]
    pub guarded_replans: u32,
    pub objective_route: Option<LandingObjectiveRoute>,
    pub exposed_ticks: u64,
    pub covered_ticks: u64,
    pub site: Option<LandingSiteId>,
    pub landing: PilotTelemetry,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub acquisition: Option<AcquisitionTelemetry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub acquisition_wait: Option<AcquisitionWait>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover_retry_cooldown: Option<CoverRetryCooldown>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover_response: Option<CoverResponse>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub initial_cover: Option<InitialCover>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actual_route_recovery: Option<ActualRouteRecovery>,
}
fn is_zero(value: &u32) -> bool {
    *value == 0
}
#[derive(Debug, Clone)]
pub struct TacticalSortiePilot {
    context: BrainReset,
    landing: RulePilotV1,
    combat: RulePilotV4,
    telemetry: TacticalTelemetry,
    site: Option<PilotLandingSite>,
    side: f32,
    long_approach: bool,
    pwm: f32,
    previous_tick: Option<u64>,
    previous_intent: CombatIntent,
    clear_since: Option<u64>,
    commit_descent: bool,
    approach_progress: Option<(f32, u64, u64)>,
    circling_progress: Option<(f32, u64)>,
    site_unavailable_since: Option<u64>,
    cover_lost_since: Option<u64>,
    rejected_sites: Vec<(LandingSiteId, u64)>,
    solar_rejected: Vec<(LandingSiteId, u64)>,
    /// The landing sites within the reach of a tank that opposes the seat,
    /// as the mission last named them.
    guarded_sites: Vec<LandingSiteId>,
    clearing_ground: bool,
    objective: Option<LandingObjective>,
    required_site: Option<LandingSiteId>,
    bounded_acquisition: bool,
}
impl TacticalSortiePilot {
    /// Read-only phase context for a separately validated timing reference.
    pub(crate) fn selected_approach(&self) -> Option<(f32, bool)> {
        self.site?;
        match self.telemetry.goal {
            TacticalGoal::SeekCover => Some((self.side, true)),
            TacticalGoal::Approach => Some((self.side, false)),
            _ => None,
        }
    }

    pub fn new(context: BrainReset, breaks: CombatBreakSettings) -> Self {
        let landing = RulePilotV1::new(context);
        Self {
            context,
            combat: RulePilotV4::with_combat_breaks(context, breaks),
            telemetry: TacticalTelemetry {
                policy: "tactical_sortie_v1",
                goal: TacticalGoal::Survey,
                goal_since: 0,
                started_tick: None,
                completed_tick: None,
                failed_tick: None,
                failure: None,
                replans: 0,
                cover_replans: 0,
                solar_replans: 0,
                circling_replans: 0,
                circling_remaining: None,
                circling_progress_tick: None,
                solar: None,
                invalidations: 0,
                objective_replans: 0,
                live_invalidations: 0,
                guarded_replans: 0,
                objective_route: None,
                exposed_ticks: 0,
                covered_ticks: 0,
                site: None,
                landing: landing.telemetry().clone(),
                acquisition: None,
                acquisition_wait: None,
                cover_retry_cooldown: None,
                cover_response: None,
                initial_cover: None,
                actual_route_recovery: None,
            },
            landing,
            site: None,
            side: 1.0,
            long_approach: false,
            pwm: 0.0,
            previous_tick: None,
            previous_intent: CombatIntent::default(),
            clear_since: None,
            commit_descent: false,
            approach_progress: None,
            circling_progress: None,
            site_unavailable_since: None,
            cover_lost_since: None,
            rejected_sites: Vec::new(),
            solar_rejected: Vec::new(),
            guarded_sites: Vec::new(),
            clearing_ground: false,
            objective: None,
            required_site: None,
            bounded_acquisition: false,
        }
    }
    /// Current capture missions tolerate transient cover/clearance changes and
    /// budget cover searches separately. Historical V1 retains its old policy.
    pub(crate) fn with_committed_descent(context: BrainReset, breaks: CombatBreakSettings) -> Self {
        let mut pilot = Self::new(context, breaks);
        pilot.commit_descent = true;
        pilot
    }
    pub fn reset(&mut self, context: BrainReset) {
        let commit = self.commit_descent;
        let required = self.required_site;
        let bounded_acquisition = self.bounded_acquisition;
        let cover_retry_cooldown = self.telemetry.cover_retry_cooldown.is_some();
        let cover_response = self.telemetry.cover_response.is_some();
        let initial_cover = self.telemetry.initial_cover.is_some();
        let actual_route_recovery = self.telemetry.actual_route_recovery.is_some();
        *self = Self::new(context, self.combat.telemetry().breaks.config);
        self.commit_descent = commit;
        self.required_site = required;
        self.bounded_acquisition = bounded_acquisition;
        self.enable_cover_retry_cooldown(cover_retry_cooldown);
        self.enable_cover_response(cover_response);
        self.enable_initial_cover(initial_cover);
        self.enable_actual_route_recovery(actual_route_recovery);
    }
    /// Explicit continuation trials may constrain selection, but still need
    /// current material, solar and objective-route evidence for this ID.
    pub(crate) fn requiring_site(mut self, site: LandingSiteId) -> Self {
        self.required_site = Some(site);
        self
    }
    pub(crate) fn release_site_constraint(&mut self) {
        self.required_site = None;
    }
    pub fn combat_telemetry(&self) -> &crate::combat_pilot::CombatPilotTelemetry {
        self.combat.telemetry()
    }
    pub(crate) fn selected_site(&self) -> Option<PilotLandingSite> {
        self.site
    }
    pub(crate) fn approach_side(&self) -> f32 {
        self.side
    }
    pub(crate) fn long_approach(&self) -> bool {
        self.long_approach
    }
    pub(crate) fn clearing_ground(&self) -> bool {
        self.clearing_ground
    }
    pub(crate) fn site_unavailable(&self) -> bool {
        self.site_unavailable_since.is_some()
    }
    pub fn telemetry(&self) -> &TacticalTelemetry {
        &self.telemetry
    }
    pub fn label(&self) -> &'static str {
        if self.telemetry.failed_tick.is_some() || self.telemetry.completed_tick.is_some() {
            self.combat.label()
        } else if self.clearing_ground {
            "lifting clear to retry landing"
        } else if self.telemetry.goal == TacticalGoal::Surface {
            self.landing.telemetry().goal.label()
        } else {
            self.telemetry.goal.label()
        }
    }
    pub fn site_request(&self) -> Option<LandingSiteId> {
        if self.telemetry.failed_tick.is_some() || self.telemetry.completed_tick.is_some() {
            self.combat.site_request()
        } else {
            self.site
                .map(|s| s.id)
                .or(self.required_site)
                .or_else(|| self.cover_probe_request())
        }
    }
    fn goal(&mut self, goal: TacticalGoal, tick: u64) {
        if self.telemetry.goal != goal {
            self.telemetry.goal = goal;
            self.telemetry.goal_since = tick;
        }
    }
    pub fn intent(&mut self, o: &TacticalSortieObservationV1) -> CombatIntent {
        let p = &o.combat.recovery.flight.pilot;
        if o.version != 1
            || o.combat.version != 2
            || o.combat.recovery.version != 1
            || o.combat.recovery.flight.version != 2
            || o.combat.recovery.flight.flight.version != 1
            || p.version != 1
            || p.owner != self.context.actor
        {
            return CombatIntent::default();
        }
        if self.previous_tick == Some(p.tick) {
            return self.previous_intent;
        }
        self.begin_acquisition(o);
        let intent = self.choose(o);
        if self.site.is_some() {
            self.finish_acquisition(p.tick, "selected");
        }
        self.telemetry.landing = self.landing.telemetry().clone();
        self.telemetry.site = self.site.map(|s| s.id);
        if let Some(acquisition) = &mut self.telemetry.acquisition {
            acquisition.selected_site = self.telemetry.site;
        }
        self.previous_tick = Some(p.tick);
        self.previous_intent = intent;
        intent
    }

    fn begin_acquisition(&mut self, o: &TacticalSortieObservationV1) {
        self.telemetry.acquisition = self
            .commit_descent
            .then(|| AcquisitionTelemetry::new(o, self.required_site, self.site.map(|s| s.id)));
    }
    fn acquisition_reason(&mut self, reason: &'static str) {
        if let Some(acquisition) = &mut self.telemetry.acquisition {
            acquisition.reason = reason;
        }
    }
    pub(crate) fn reject_acquisition_evidence(
        &mut self,
        o: &TacticalSortieObservationV1,
        reason: &'static str,
    ) {
        self.begin_acquisition(o);
        self.acquisition_reason(reason);
        self.prepare_initial_cover(o);
        self.check_acquisition_deadline(o);
        self.check_cover_search_deadline(o);
    }

    /// A composing mission may abort its added work while retaining V1's
    /// existing combat/recovery fallback. Historical V1 never calls this hook.
    pub(crate) fn abort(&mut self, tick: u64, reason: &'static str) {
        self.finish_cover_search(tick, "capture_aborted");
        self.telemetry.failed_tick.get_or_insert(tick);
        self.telemetry.failure = Some(reason);
        self.goal(TacticalGoal::Blocked, tick);
    }
    fn replan(&mut self, tick: u64) {
        self.telemetry.replans += 1;
        self.site = None;
        self.objective = None;
        self.telemetry.objective_route = None;
        self.long_approach = false;
        self.telemetry.solar = None;
        self.approach_progress = None;
        self.circling_progress = None;
        self.telemetry.circling_remaining = None;
        self.telemetry.circling_progress_tick = None;
        self.site_unavailable_since = None;
        self.cover_lost_since = None;
        self.landing = RulePilotV1::new(self.context);
        self.goal(TacticalGoal::Survey, tick);
    }
    fn retry_landing(&mut self, tick: u64) {
        if self.commit_descent {
            if let Some(site) = self.site {
                self.rejected_sites.push((site.id, site.revision));
            }
            self.clearing_ground = true;
        }
        self.replan(tick);
    }
    fn replan_for_cover(&mut self, tick: u64) {
        self.remember_cover_rejection(tick);
        self.arm_cover_response(tick);
        self.replan(tick);
        if self.commit_descent {
            self.telemetry.cover_replans += 1;
        }
    }
    /// An interrupted approach must not resume its rejected solar corridor.
    /// Claims and boarding milestones survive escapes during departure.
    pub(crate) fn reject_solar_approach(&mut self, tick: u64) {
        if !self.commit_descent || self.landing.telemetry().claimed_tick.is_some() {
            return;
        }
        if let Some(site) = self.site {
            self.solar_rejected.push((site.id, tick + 30 * 60));
            self.replan(tick);
            self.telemetry.site = None;
            self.telemetry.solar_replans += 1;
        }
    }
    /// Names the landing sites within the reach of a tank that opposes the
    /// seat. The sortie chooses none of them, and gives up its own should it
    /// become one before the ship lands.
    pub(crate) fn set_guarded_sites(&mut self, sites: impl IntoIterator<Item = LandingSiteId>) {
        self.guarded_sites.clear();
        self.guarded_sites.extend(sites);
    }
    /// Starts again the times in which the approach must make progress and
    /// a missing site must return, for a sortie the mission has flown
    /// elsewhere for a while, so that the time away fails no landing.
    pub(crate) fn restart_progress(&mut self) {
        self.approach_progress = None;
        self.circling_progress = None;
        self.telemetry.circling_remaining = None;
        self.telemetry.circling_progress_tick = None;
        self.site_unavailable_since = None;
    }
    /// Starts the time in which the approach must make progress, as an
    /// approach under way does.
    #[cfg(test)]
    pub(crate) fn start_approach_progress(&mut self, tick: u64) {
        self.approach_progress = Some((f32::INFINITY, tick, tick));
    }
    /// Whether a time in which the landing must make progress is running.
    #[cfg(test)]
    pub(crate) fn timing_progress(&self) -> bool {
        self.approach_progress.is_some()
            || self.circling_progress.is_some()
            || self.site_unavailable_since.is_some()
    }
    fn choose(&mut self, o: &TacticalSortieObservationV1) -> CombatIntent {
        let c = &o.combat;
        let p = &c.recovery.flight.pilot;
        if self.telemetry.failed_tick.is_some() || self.telemetry.completed_tick.is_some() {
            self.acquisition_reason("controller_finished");
            return self.combat.intent(c);
        }
        if !p.ship_available || p.ship_form != ShipForm::Ship {
            self.finish_cover_search(p.tick, "ship_unavailable");
            self.acquisition_reason("ship_unavailable");
            self.telemetry.failed_tick.get_or_insert(p.tick);
            self.telemetry.failure = Some("ship lost during capture sortie");
            self.goal(TacticalGoal::Recover, p.tick);
            return self.combat.intent(c);
        }
        if !c.recovery.flight.flight.enabled {
            self.acquisition_reason("flight_disabled");
            return CombatIntent::default();
        }
        if !p.controls_armed {
            self.acquisition_reason("controls_unarmed");
            return CombatIntent::default();
        }
        self.prepare_initial_cover(o);
        if self.check_acquisition_deadline(o) || self.check_cover_search_deadline(o) {
            return self.combat.intent(c);
        }
        if !p.queries_ready {
            self.acquisition_reason("queries_unavailable");
            return CombatIntent {
                flight: FlightIntent {
                    controls: SurfaceSortieAction {
                        brake_held: true,
                        ..Default::default()
                    },
                    ..Default::default()
                },
                ..Default::default()
            };
        }
        let start = *self.telemetry.started_tick.get_or_insert(p.tick);
        if p.tick.saturating_sub(start) > 150 * 60
            || self.telemetry.replans
                - self.telemetry.cover_replans
                - self.telemetry.solar_replans
                - self.telemetry.live_invalidations
                - self.telemetry.guarded_replans
                >= 4
            || self.telemetry.cover_replans >= 8
            || self.telemetry.solar_replans >= 8
            || self.telemetry.guarded_replans >= 8
        {
            self.acquisition_reason("capture_limit");
            self.finish_cover_search(p.tick, "capture_limit");
            self.telemetry.failed_tick = Some(p.tick);
            self.telemetry.failure = Some("capture approach exhausted its time or retry budget");
            self.goal(TacticalGoal::Blocked, p.tick);
            return self.combat.intent(c);
        }
        let exposed = selection::exposed(o);
        if matches!(p.location, PilotLocation::Aboard(_)) {
            self.telemetry.exposed_ticks += u64::from(exposed);
            self.telemetry.covered_ticks += u64::from(!exposed);
        }
        let offset = p.ship.position - p.planet.motion.position;
        let radius = offset.length();
        let up = offset.normalized();
        let tangent = Vec2::new(-up.y, up.x);
        let relative = p.ship.velocity - p.planet.velocity_at(p.ship.position);
        let altitude = radius - p.planet.radius;
        if !matches!(p.location, PilotLocation::Aboard(_)) {
            self.finish_cover_search(p.tick, "on_foot");
            self.acquisition_reason("on_foot");
            self.goal(TacticalGoal::Surface, p.tick);
            return CombatIntent {
                flight: FlightIntent {
                    controls: self.landing.intent(p),
                    ..Default::default()
                },
                ..Default::default()
            };
        }
        if self.landing.telemetry().claimed_tick.is_some()
            && p.last_transfer == TransferResult::Boarded
        {
            self.acquisition_reason("departing");
            // Keep the existing transfer/milestone bookkeeping while guiding the
            // launch with observed motion and cover instead of a radial climb.
            let lift = self.landing.intent(p);
            self.goal(TacticalGoal::Depart, p.tick);
            if self.commit_descent && p.landing.supported_feet > 0 {
                // Lift clear before requesting a lateral departure. Supported
                // feet can prevent the rotation needed for that flight vector.
                return CombatIntent {
                    flight: FlightIntent {
                        controls: lift,
                        ..Default::default()
                    },
                    ..Default::default()
                };
            }
            if let Some(enemy) = c.target {
                self.side = if tangent.dot(enemy.motion.position - p.ship.position) >= 0.0 {
                    -1.0
                } else {
                    1.0
                };
            }
            if self.commit_descent {
                self.side = crate::landing_safety::departure_side(o, self.side);
            }
            let clear = altitude > 60.0 && relative.length() > 18.0 && !exposed;
            if clear {
                let since = *self.clear_since.get_or_insert(p.tick);
                if p.tick - since >= 180 {
                    self.telemetry.completed_tick = Some(p.tick);
                    self.goal(TacticalGoal::Complete, p.tick);
                }
            } else {
                self.clear_since = None;
            }
            return self.guide(
                o,
                up * 18.0 + tangent * self.side * 38.0 * (altitude / 35.0).clamp(0.0, 1.0),
                Vec2::ZERO,
            );
        }
        if self.clearing_ground {
            if p.landing.supported_feet == 0 && p.landing.altitude > 25.0 {
                self.clearing_ground = false;
            } else {
                self.acquisition_reason("clearing_ground");
                return CombatIntent {
                    flight: FlightIntent {
                        controls: SurfaceSortieAction {
                            horizontal: crate::pilot::heading(p, up),
                            primary_held: up.dot(Vec2::Y.rotate_radians(p.ship.angle)) > 0.9,
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    ..Default::default()
                };
            }
        }
        let objective = self
            .commit_descent
            .then(|| LandingObjective::read(p))
            .flatten();
        if self.prepare_cover_search(o, objective) {
            return self.wait_for_site(o, 12.0);
        }
        let survey = o.landing_objective.as_ref().filter(|survey| {
            let reason = selection::survey_rejection(o, objective, survey);
            if let Some(acquisition) = &mut self.telemetry.acquisition {
                acquisition.survey_rejected_by = reason;
            }
            reason.is_none()
        });
        let selected_route_revoked = self.site.is_some_and(|site| {
            survey.is_some_and(|s| {
                s.validated_routes_only
                    && !s
                        .sites
                        .iter()
                        .any(|r| r.site == Some(site.id) && r.cost().is_some())
                    && s.actual.as_ref().and_then(|r| r.cost()).is_none()
            })
        });
        if objective.is_some()
            && (selected_route_revoked || o.objective_work
                == Some(
                    scenario_spacewars::surface_sortie::live_planning::ObjectiveWorkState::Stale,
                ))
        {
            self.acquisition_reason(if selected_route_revoked {
                "selected_route_revoked"
            } else {
                "objective_stale"
            });
            self.telemetry.objective_replans += 1;
            self.telemetry.live_invalidations += 1;
            self.replan(p.tick);
            return if p.landing.phase == scenario_spacewars::surface_sortie::LandingPhase::Landed {
                CombatIntent::default()
            } else {
                self.wait_for_site(o, 5.0)
            };
        }
        if self.site.is_some()
            && match (self.objective, objective) {
                (Some(old), Some(new)) => !old.same_flag(new),
                (None, None) => false,
                _ => true,
            }
        {
            self.acquisition_reason("objective_changed");
            self.telemetry.objective_replans += 1;
            self.replan(p.tick);
            return self.guide(o, up * 5.0, Vec2::ZERO);
        }
        if let (Some(site), Some(old), Some(new), Some(survey)) =
            (self.site, self.objective, objective, survey)
            && old.revision != new.revision
        {
            if let Some(route) = survey
                .sites
                .iter()
                .find(|r| r.site == Some(site.id) && r.cost().is_some())
            {
                self.objective = Some(new);
                self.telemetry.objective_route = Some(route.clone());
            } else if survey.actual.as_ref().and_then(|r| r.cost()).is_none() {
                self.acquisition_reason("objective_revision_changed");
                self.telemetry.objective_replans += 1;
                self.replan(p.tick);
                return self.guide(o, up * 5.0, Vec2::ZERO);
            }
        }
        if self.commit_descent
            && p.landing.phase == scenario_spacewars::surface_sortie::LandingPhase::Landed
            && p.ship_transfer_ready()
        {
            if let Some(required) = self.required_site
                && !p.sites.iter().any(|site| {
                    self.site.is_some_and(|chosen| chosen.id == required)
                        && site.id == required
                        && site.revision == p.planet.revision
                        && p.ship.position.distance_to(site.vehicle_position) <= 10.0
                })
            {
                self.acquisition_reason("landed_outside_required_site");
                self.abort(
                    p.tick,
                    "landed outside the currently measured required site",
                );
                return CombatIntent::default();
            }
            if let Some(objective) = objective {
                if survey
                    .and_then(|s| s.actual.as_ref())
                    .and_then(|r| r.cost())
                    .is_none()
                    && self.abort_failed_actual_attempt(o, objective)
                {
                    return CombatIntent::default();
                }
                let Some(survey) = survey else {
                    self.acquisition_reason("actual_route_unavailable");
                    return CombatIntent::default();
                };
                if survey
                    .actual
                    .as_ref()
                    .and_then(|route| route.cost())
                    .is_none()
                {
                    self.acquisition_reason("actual_route_unusable");
                    self.telemetry.objective_replans += 1;
                    self.retry_landing(p.tick);
                    return CombatIntent::default();
                }
            }
            // Physical landing and hatch access can finish an approach at a
            // different valid point from the planner's proposed site.
            self.acquisition_reason("physically_landed");
            self.finish_acquisition(p.tick, "landed");
            self.finish_cover_search(p.tick, "physically_landed");
            self.goal(TacticalGoal::Surface, p.tick);
            return CombatIntent {
                flight: FlightIntent {
                    controls: self.landing.intent(p),
                    ..Default::default()
                },
                ..Default::default()
            };
        }
        if p.site_query.is_deferred() {
            self.acquisition_reason("scan_deferred");
            // Preserve the existing clearance climb while awaiting usable
            // candidates, without treating deferred data as rejected ground.
            return self.wait_for_site(o, 12.0);
        }
        if let Some(site) = self.site {
            if let Some(updated) = p.sites.iter().find(|s| {
                s.id == site.id
                    && (s.revision == site.revision
                        || (s.local_position.distance_to(site.local_position) < 1.0
                            && s.normal.dot(site.normal) > 0.99))
            }) {
                self.site = Some(*updated);
                self.site_unavailable_since = None;
                if self.guarded_sites.contains(&updated.id) {
                    self.telemetry.invalidations += 1;
                    self.telemetry.guarded_replans += 1;
                    self.acquisition_reason("selected_site_guarded");
                    self.replan(p.tick);
                    return self.guide(o, up * 12.0, Vec2::ZERO);
                }
            } else {
                if self.commit_descent && p.planet.revision == site.revision {
                    let since = *self.site_unavailable_since.get_or_insert(p.tick);
                    if p.tick.saturating_sub(since) < 60 {
                        self.acquisition_reason("selected_site_temporarily_unavailable");
                        // Moving debris can briefly obstruct a sound site.
                        // Hold clear while the complete clearance survey retries.
                        return self.guide(o, up * 5.0, Vec2::ZERO);
                    }
                }
                self.telemetry.invalidations += 1;
                self.acquisition_reason("selected_site_invalidated");
                self.replan(p.tick);
                return self.guide(o, up * 12.0, Vec2::ZERO);
            }
        }
        if self.site.is_none() {
            self.solar_rejected.retain(|(_, until)| p.tick < *until);
            let mut unknown = Vec::new();
            let (selected, checks) =
                selection::select(self, o, objective, survey, exposed, |row| {
                    if self.cover_required(o, exposed)
                        && matches!(row.rejection, Some("route_absent" | "survey_unavailable"))
                        && !unknown.contains(&row.site)
                    {
                        unknown.push(row.site);
                    }
                });
            self.record_cover_exclusions(p.tick, checks.cover_cooldown);
            self.record_cover_filter(p.tick, checks.cover_required);
            if let Some(acquisition) = &mut self.telemetry.acquisition {
                acquisition.checks = checks;
            }
            if let Some((site, side, solar, _)) = selected {
                self.finish_initial_cover(p.tick, "selected_site", Some(site.id), Some(exposed));
                self.finish_selected_cover_search(o, site, survey);
                self.acquisition_reason("selected_site");
                self.site = Some(site);
                self.objective = objective;
                self.telemetry.objective_route = survey
                    .and_then(|s| s.sites.iter().find(|r| r.site == Some(site.id)))
                    .cloned();
                self.telemetry.solar = solar;
                self.landing = if self.commit_descent {
                    RulePilotV1::with_committed_descent(self.context, site)
                } else {
                    RulePilotV1::with_site(self.context, site)
                };
                self.side = side;
                let short = angle_between(
                    up,
                    (site.vehicle_position - p.planet.motion.position).normalized(),
                );
                self.long_approach =
                    solar.is_some() && short.abs() >= 0.2 && short.signum() != side;
                self.goal(TacticalGoal::SeekCover, p.tick);
            } else {
                if let Some(intent) = self.search_cover_routes(o, objective, survey, &unknown) {
                    return intent;
                }
                self.acquisition_reason(if p.sites.is_empty() {
                    if matches!(
                        p.site_query,
                        scenario_spacewars::surface_sortie::pilot::LandingSiteQuery::NotRequested
                    ) {
                        "scan_not_requested"
                    } else {
                        "no_measured_candidates"
                    }
                } else {
                    "candidates_rejected"
                });
                // A completed edit may temporarily leave no valid site. Climb
                // and survey again within the mission's overall time budget.
                return self.wait_for_site(o, 12.0);
            }
        }
        let site = self.site.unwrap();
        let site_up = (site.vehicle_position - p.planet.motion.position).normalized();
        let short = angle_between(up, site_up);
        if short.abs() < 0.2 {
            self.long_approach = false;
        }
        let angle = if self.long_approach {
            crate::landing_safety::directed_angle(short, self.side)
        } else {
            short
        };
        let height = (p.ship.position - site.vehicle_position).dot(site.normal);
        let side_error =
            (site.vehicle_position - p.ship.position).dot(Vec2::new(site.normal.y, -site.normal.x));
        let cover = o.cover.iter().find(|s| s.site == site.id);
        let ground_covered = cover.is_some_and(|s| s.grounded);
        let covered = cover.is_some_and(|s| s.grounded && s.approach);
        let cover_lost = if self.commit_descent {
            if exposed && !ground_covered {
                let since = *self.cover_lost_since.get_or_insert(p.tick);
                p.tick.saturating_sub(since) >= 2 * 60
            } else {
                self.cover_lost_since = None;
                false
            }
        } else {
            true
        };
        if self.telemetry.goal == TacticalGoal::SeekCover {
            if angle.abs() < 0.2
                && relative.dot(tangent).abs() < 18.0
                && (covered || (ground_covered && height < 40.0) || !exposed)
            {
                self.circling_progress = None;
                self.goal(TacticalGoal::Approach, p.tick);
            } else if angle.abs() < 0.2
                && !covered
                && exposed
                && p.tick.saturating_sub(self.telemetry.goal_since) > 120
            {
                self.replan_for_cover(p.tick);
                return self.guide(o, tangent * self.side * 35.0 + up * 5.0, Vec2::ZERO);
            } else {
                if self.commit_descent {
                    // Measure the remaining arc in the selected planet's
                    // moving frame. Repeated oscillations must not refresh the
                    // budget simply because half of each oscillation closes.
                    let remaining =
                        angle.abs() * (p.planet.radius + 60.0) + (altitude - 60.0).abs();
                    let (best, progress) =
                        self.circling_progress.get_or_insert((remaining, p.tick));
                    if remaining < *best - 2.0 {
                        *best = remaining;
                        *progress = p.tick;
                    }
                    self.telemetry.circling_remaining = Some(remaining);
                    self.telemetry.circling_progress_tick = Some(*progress);
                    if p.tick.saturating_sub(*progress) > 10 * 60 {
                        self.telemetry.circling_replans += 1;
                        self.retry_landing(p.tick);
                        return self.guide(o, up * 12.0, Vec2::ZERO);
                    }
                }
                let speed = (angle * radius * 0.9).clamp(-45.0, 45.0);
                let vertical = ((p.planet.radius + 60.0 - radius) * 0.8).clamp(-12.0, 18.0);
                let world_velocity = p.ship.velocity - p.planet.motion.velocity;
                let centripetal = -up * world_velocity.dot(tangent).powi(2) / radius.max(1.0);
                return self.guide(o, tangent * speed + up * vertical, centripetal);
            }
        }
        if matches!(
            self.telemetry.goal,
            TacticalGoal::Approach | TacticalGoal::Surface
        ) && height > 35.0
            && cover_lost
            && exposed
            && !ground_covered
            && p.tick.saturating_sub(self.telemetry.goal_since) > 120
        {
            // Close to sheltered ground, finish descending instead of climbing
            // back into the opponent's firing line.
            self.replan_for_cover(p.tick);
            return self.guide(o, up * 16.0, Vec2::ZERO);
        }
        if self.telemetry.goal == TacticalGoal::Approach {
            if self.commit_descent {
                let distance = p.ship.position.distance_to(site.vehicle_position);
                let (previous, window, progress) = self
                    .approach_progress
                    .get_or_insert((distance, p.tick, p.tick));
                if p.tick.saturating_sub(*window) >= 60 {
                    if distance < *previous - 0.5 {
                        *progress = p.tick;
                    }
                    *previous = distance;
                    *window = p.tick;
                }
                if p.tick.saturating_sub(*progress) > 10 * 60 {
                    self.retry_landing(p.tick);
                    return self.guide(o, up * 12.0, Vec2::ZERO);
                }
            }
            if height < 15.0 && side_error.abs() < 1.0 && relative.length() < 4.0 {
                self.goal(TacticalGoal::Surface, p.tick);
            } else {
                let target_height = if side_error.abs() > 8.0 { 30.0 } else { 12.0 };
                let desired = site.normal * ((target_height - height) * 0.7).clamp(-12.0, 10.0)
                    + Vec2::new(site.normal.y, -site.normal.x)
                        * (side_error * 1.0).clamp(-10.0, 10.0);
                return self.guide(o, desired, Vec2::ZERO);
            }
        }
        let controls = self.landing.intent(p);
        if self.landing.telemetry().goal == PilotGoal::Reposition {
            self.retry_landing(p.tick);
        }
        CombatIntent {
            flight: FlightIntent {
                controls,
                ..Default::default()
            },
            ..Default::default()
        }
    }
    fn guide(
        &mut self,
        o: &TacticalSortieObservationV1,
        desired: Vec2,
        feedforward: Vec2,
    ) -> CombatIntent {
        let f = &o.combat.recovery.flight;
        let p = &f.pilot;
        let relative = p.ship.velocity - p.planet.velocity_at(p.ship.position);
        let brake = desired.length() < 10.0 || relative.length() > desired.length() + 4.0;
        let acceleration = (desired - relative) * 2.0 - p.flight_acceleration() + feedforward
            - if brake {
                f.flight.limits.braking(relative)
            } else {
                Vec2::ZERO
            };
        let direction = acceleration.normalized();
        let error = shortest_heading_error(direction.rotate_radians(-p.ship.angle));
        let spin = -error * 3.0;
        let assist = if p.landing.assist_strength > 0.0 {
            p.planet.motion.spin
        } else {
            0.0
        };
        let horizontal = ((assist - (spin - (p.ship.spin - spin) * 0.2))
            / f.flight.limits.turn_speed)
            .clamp(-1.0, 1.0);
        let available = f.flight.limits.thrust_acceleration
            * f.flight.limits.thrust_fraction(f.flight.forward_speed);
        let aligned = Vec2::Y.rotate_radians(p.ship.angle).dot(direction) > 0.97;
        let duty = if aligned && available > 0.01 {
            (acceleration.length() / available).clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.pwm = (self.pwm + duty).min(2.0);
        let thrust = self.pwm >= 1.0;
        if thrust {
            self.pwm -= 1.0;
        }
        CombatIntent {
            flight: FlightIntent {
                controls: SurfaceSortieAction {
                    horizontal,
                    primary_held: thrust,
                    brake_held: brake,
                    interact_held: false,
                    claim_held: false,
                },
                ..Default::default()
            },
            ..Default::default()
        }
    }
}
pub(crate) fn angle_between(a: Vec2, b: Vec2) -> f32 {
    libm::atan2f(a.x * b.y - a.y * b.x, a.dot(b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_common::Scenario;
    use scenario_spacewars::{
        PlayerId,
        surface_sortie::{SurfaceSortieScenario, combat::SurfaceWeaponAction},
    };
    use std::time::Duration;
    const DT: Duration = Duration::from_nanos(16_666_667);
    pub(super) fn context() -> BrainReset {
        BrainReset {
            actor: PlayerId::PLAYER_1,
            episode_seed: 42,
        }
    }
    pub(super) fn observation() -> TacticalSortieObservationV1 {
        let mut state = SurfaceSortieScenario::init_material_combat(42);
        SurfaceSortieScenario::step(&mut state, &[], DT);
        state.tactical_sortie_observation(0, None)
    }

    #[test]
    fn deferred_survey_waits_without_rejecting_ground_and_accepts_the_fresh_scan() {
        use scenario_spacewars::surface_sortie::pilot::LandingSiteQuery;
        let mut o = observation();
        let sites = o.combat.recovery.flight.pilot.sites.clone();
        let mut pilot =
            TacticalSortiePilot::with_committed_descent(context(), CombatBreakSettings::default());
        let mut waiting = pilot.clone();
        for tick in 1..15 {
            let p = &mut o.combat.recovery.flight.pilot;
            p.tick = tick;
            p.controls_armed = true;
            p.site_query = LandingSiteQuery::Deferred { next_tick: 15 };
            p.sites.clear();
            let mut no_candidates = o.clone();
            no_candidates.combat.recovery.flight.pilot.site_query = LandingSiteQuery::Survey;
            let action = pilot.intent(&o);
            assert_eq!(action, waiting.intent(&no_candidates));
            assert!(!action.flight.controls.interact_held);
            assert_eq!(pilot.site_request(), None);
            assert_eq!(pilot.telemetry().invalidations, 0);
            assert_eq!(pilot.telemetry().replans, 0);
            assert!(pilot.telemetry().failed_tick.is_none());
            assert!(pilot.rejected_sites.is_empty());
            let evidence = pilot.telemetry().acquisition.unwrap();
            assert_eq!(evidence.tick, tick);
            assert_eq!(evidence.reason, "scan_deferred");
            assert_eq!(evidence.checks, CandidateCheckCounts::default());
            assert_eq!(
                waiting.telemetry().acquisition.unwrap().reason,
                "no_measured_candidates"
            );
        }
        let p = &mut o.combat.recovery.flight.pilot;
        p.tick = 15;
        p.site_query = LandingSiteQuery::Survey;
        p.sites = sites;
        pilot.intent(&o);
        assert!(pilot.site_request().is_some());
        assert_eq!(
            pilot.telemetry().acquisition.unwrap().reason,
            "selected_site"
        );
        assert!(pilot.telemetry().acquisition.unwrap().checks.eligible > 0);
    }

    #[test]
    fn acquisition_records_solar_rejections_without_turning_them_into_ground_failures() {
        let mut o = observation();
        o.combat.recovery.flight.pilot.controls_armed = true;
        o.sun = Some(scenario_spacewars::surface_sortie::SolarHazard {
            position: o.combat.recovery.flight.pilot.planet.motion.position,
            radius: 10_000.0,
            heat_radius: 10_024.0,
        });
        let mut pilot =
            TacticalSortiePilot::with_committed_descent(context(), CombatBreakSettings::default());
        let action = pilot.intent(&o);
        let evidence = pilot.telemetry().acquisition.unwrap();
        assert_eq!(evidence.reason, "candidates_rejected");
        assert_eq!(evidence.checks.directions, 2 * evidence.sites_available);
        assert_eq!(evidence.checks.unsafe_solar, evidence.checks.directions);
        assert_eq!(evidence.checks.route_unusable, 0);
        assert!(evidence.selected_site.is_none());
        assert_eq!(pilot.telemetry().replans, 0);
        assert_eq!(pilot.intent(&o), action);
        assert_eq!(pilot.telemetry().acquisition.unwrap(), evidence);
        pilot.reset(context());
        assert!(pilot.telemetry().acquisition.is_none());
    }

    #[test]
    fn current_capture_prefers_nearby_ground_unless_exposed() {
        use scenario_spacewars::surface_sortie::combat::LandingCover;
        let mut o = observation();
        let near = o.combat.recovery.flight.pilot.sites[0];
        let far = o.combat.recovery.flight.pilot.sites[1];
        let p = &mut o.combat.recovery.flight.pilot;
        p.controls_armed = true;
        let up = (near.vehicle_position - p.planet.motion.position).normalized();
        p.ship.position = near.vehicle_position + up * 60.0;
        p.sites = vec![near, far];
        o.cover = vec![
            LandingCover {
                site: near.id,
                grounded: false,
                approach: false,
                departure: false,
            },
            LandingCover {
                site: far.id,
                grounded: true,
                approach: true,
                departure: true,
            },
        ];
        for exposed in [false, true] {
            let target = o.combat.target.as_mut().unwrap();
            target.motion.position = o.combat.recovery.flight.pilot.ship.position + up * 100.0;
            target.ground_occluded = !exposed;
            let mut pilot = TacticalSortiePilot::with_committed_descent(
                context(),
                CombatBreakSettings::default(),
            );
            pilot.intent(&o);
            assert_eq!(
                pilot.site_request(),
                Some(if exposed { far.id } else { near.id })
            );
        }
    }
    #[test]
    fn solar_escape_rejects_the_interrupted_site_temporarily_and_preserves_departures() {
        let mut o = observation();
        let site = o.combat.recovery.flight.pilot.sites[0];
        let mut pilot =
            TacticalSortiePilot::with_committed_descent(context(), CombatBreakSettings::default());
        pilot.site = Some(site);
        pilot.reject_solar_approach(1);
        let p = &mut o.combat.recovery.flight.pilot;
        p.tick = 2;
        p.controls_armed = true;
        p.sites = vec![site];
        pilot.intent(&o);
        assert_eq!(pilot.site_request(), None);
        assert_eq!(pilot.telemetry().solar_replans, 1);
        assert_eq!(pilot.telemetry().invalidations, 0);
        o.combat.recovery.flight.pilot.tick = 30 * 60 + 1;
        pilot.intent(&o);
        assert_eq!(pilot.site_request(), Some(site.id));

        // A real claim recorded by the landing controller must survive an
        // emergency during boarding/departure; it is not a fresh approach.
        let p = &mut o.combat.recovery.flight.pilot;
        p.tick += 1;
        p.location = PilotLocation::OnFoot;
        p.planet.claim.as_mut().unwrap().owner = Some(p.owner);
        pilot.intent(&o);
        assert!(pilot.telemetry().landing.claimed_tick.is_some());
        let before = pilot.telemetry().clone();
        pilot.reject_solar_approach(2000);
        assert_eq!(pilot.telemetry(), &before);
        pilot.reset(context());
        assert!(pilot.solar_rejected.is_empty());
    }
    #[test]
    fn landing_retry_lifts_clear_and_rejects_the_unchanged_failed_site() {
        let mut o = observation();
        let sites = o.combat.recovery.flight.pilot.sites.clone();
        assert!(sites.len() > 1);
        let site = sites[0];
        let mut pilot =
            TacticalSortiePilot::with_committed_descent(context(), CombatBreakSettings::default());
        pilot.site = Some(site);
        pilot.retry_landing(1);
        let p = &mut o.combat.recovery.flight.pilot;
        p.tick = 2;
        p.controls_armed = true;
        p.ship.position = site.vehicle_position;
        let up = (p.ship.position - p.planet.motion.position).normalized();
        p.ship.angle = libm::atan2f(-up.x, up.y);
        p.landing.supported_feet = 1;
        p.landing.altitude = 0.0;
        p.transfer = TransferResult::ShipNotSettled;
        let action = pilot.intent(&o);
        assert!(action.flight.controls.primary_held);
        assert!(!action.flight.controls.interact_held);
        assert_eq!(pilot.site_request(), None);
        assert_eq!(pilot.label(), "lifting clear to retry landing");
        let p = &mut o.combat.recovery.flight.pilot;
        p.tick += 1;
        p.landing.supported_feet = 0;
        p.landing.altitude = 26.0;
        p.ship.position += up * 35.0;
        p.sites = vec![site];
        pilot.intent(&o);
        assert_eq!(pilot.site_request(), None);
        let mut after_edit = pilot.clone();
        let p = &mut o.combat.recovery.flight.pilot;
        p.tick += 1;
        p.sites = sites;
        pilot.intent(&o);
        assert!(pilot.site_request().is_some());
        assert_ne!(pilot.site_request(), Some(site.id));
        assert_eq!(pilot.telemetry().replans, 1);

        // A new material revision can make the same bearing usable again.
        let p = &mut o.combat.recovery.flight.pilot;
        p.planet.revision += 1;
        p.sites = vec![PilotLandingSite {
            revision: p.planet.revision,
            ..site
        }];
        after_edit.intent(&o);
        assert_eq!(after_edit.site_request(), Some(site.id));
        pilot.reset(context());
        assert!(pilot.rejected_sites.is_empty());
        assert!(!pilot.clearing_ground);
        assert!(pilot.commit_descent);
    }
    #[test]
    fn tactical_policy_validates_repeats_and_resets_without_changing_configuration() {
        let mut brain = TacticalSortiePilot::new(
            context(),
            CombatBreakSettings {
                interval_seconds: 8,
                duration_seconds: 4,
            },
        );
        let initial = brain.clone();
        let mut o = observation();
        o.version += 1;
        assert_eq!(brain.intent(&o), CombatIntent::default());
        o.version = 1;
        o.combat.recovery.flight.pilot.owner = PlayerId::PLAYER_2;
        assert_eq!(brain.intent(&o), CombatIntent::default());
        o.combat.recovery.flight.pilot.owner = PlayerId::PLAYER_1;
        let first = brain.intent(&o);
        let telemetry = brain.telemetry().clone();
        assert_eq!(first.weapons, SurfaceWeaponAction::default());
        assert_eq!(brain.intent(&o), first);
        assert_eq!(brain.telemetry(), &telemetry);
        brain.reset(context());
        assert_eq!(brain.telemetry(), initial.telemetry());
        assert_eq!(brain.combat.telemetry(), initial.combat.telemetry());
        assert_eq!(brain.intent(&o), first);
    }
    #[test]
    fn dirty_queries_wait_and_destroyed_sites_trigger_a_fresh_survey() {
        let mut brain = TacticalSortiePilot::new(context(), CombatBreakSettings::default());
        let mut o = observation();
        brain.intent(&o);
        let site = brain.site_request().unwrap();
        assert!(
            o.cover
                .iter()
                .any(|c| c.site == site && c.grounded && c.approach && c.departure)
        );
        let p = &mut o.combat.recovery.flight.pilot;
        p.tick += 1;
        p.queries_ready = false;
        p.sites.clear();
        let intent = brain.intent(&o);
        assert!(intent.flight.controls.brake_held);
        assert_eq!(brain.site_request(), Some(site));
        assert_eq!(brain.telemetry().invalidations, 0);
        o.combat.recovery.flight.pilot.tick += 1;
        o.combat.recovery.flight.pilot.queries_ready = true;
        brain.intent(&o);
        assert_eq!(brain.site_request(), None);
        assert_eq!(brain.telemetry().invalidations, 1);
        assert_eq!(brain.telemetry().replans, 1);
        // An empty world survey cannot leave the pilot circling forever.
        o.combat.recovery.flight.pilot.tick += 151 * 60;
        brain.intent(&o);
        assert_eq!(brain.telemetry().goal, TacticalGoal::Blocked);
        assert!(brain.telemetry().failed_tick.is_some());
    }
    #[test]
    fn final_descent_commits_to_sheltered_ground_but_high_exposed_approach_replans() {
        let mut o = observation();
        let site = o.combat.recovery.flight.pilot.sites[0];
        for (height, grounded, replan) in [(20.0, true, false), (80.0, false, true)] {
            let mut brain = TacticalSortiePilot::new(context(), CombatBreakSettings::default());
            brain.site = Some(site);
            brain.landing = RulePilotV1::with_site(context(), site);
            brain.telemetry.goal = TacticalGoal::Approach;
            let p = &mut o.combat.recovery.flight.pilot;
            p.tick = 150;
            p.ship.position = site.vehicle_position + site.normal * height;
            p.ship.velocity = p.planet.velocity_at(p.ship.position);
            let target = o.combat.target.as_mut().unwrap();
            target.motion.position = p.ship.position + Vec2::X * 80.0;
            target.ground_occluded = false;
            o.cover = vec![scenario_spacewars::surface_sortie::combat::LandingCover {
                site: site.id,
                grounded,
                approach: false,
                departure: false,
            }];
            let intent = brain.intent(&o);
            assert_eq!(intent.weapons, SurfaceWeaponAction::default());
            assert_eq!(brain.site_request().is_none(), replan);
        }
    }
    #[test]
    fn committed_descent_tolerates_cover_changes_but_replans_for_stalls_and_lost_ground() {
        let mut o = observation();
        let site = o.combat.recovery.flight.pilot.sites[0];
        let mut brain =
            TacticalSortiePilot::with_committed_descent(context(), CombatBreakSettings::default());
        brain.site = Some(site);
        brain.telemetry.goal = TacticalGoal::Approach;
        let p = &mut o.combat.recovery.flight.pilot;
        p.tick = 150;
        p.ship.position = site.vehicle_position + site.normal * 80.0;
        p.ship.velocity = p.planet.velocity_at(p.ship.position);
        let target = o.combat.target.as_mut().unwrap();
        target.motion.position = p.ship.position + Vec2::X * 80.0;
        target.ground_occluded = false;
        for cover in &mut o.cover {
            cover.grounded = false;
            cover.approach = false;
        }
        brain.intent(&o);
        assert_eq!(brain.site_request(), Some(site.id));
        let mut exposure = brain.clone();
        let mut exposed = o.clone();
        exposed.combat.recovery.flight.pilot.tick += 119;
        exposure.intent(&exposed);
        assert_eq!(exposure.site_request(), Some(site.id));
        exposed.combat.recovery.flight.pilot.tick += 1;
        exposure.intent(&exposed);
        assert_eq!(exposure.site_request(), None);
        assert_eq!(exposure.telemetry().cover_replans, 1);
        assert!(exposure.telemetry().failed_tick.is_none());
        let mut lost_ground = brain.clone();
        let mut obstruction = brain.clone();
        let mut blocked = o.clone();
        blocked.combat.recovery.flight.pilot.sites.clear();
        blocked.combat.recovery.flight.pilot.tick += 1;
        obstruction.intent(&blocked);
        assert_eq!(obstruction.site_request(), Some(site.id));
        blocked.combat.recovery.flight.pilot.planet.revision += 1;
        lost_ground.intent(&blocked);
        assert_eq!(lost_ground.telemetry().invalidations, 1);
        assert_eq!(lost_ground.site_request(), None);
        blocked.combat.recovery.flight.pilot.tick += 61;
        obstruction.intent(&blocked);
        assert_eq!(obstruction.site_request(), None);
        for cover in &mut o.cover {
            cover.grounded = true;
            cover.approach = true;
        }
        // A new impact can push the ship farther away. Subsequent actual
        // descent must count without beating its pre-impact closest approach.
        for (tick, height) in [(210, 110.0), (510, 100.0), (810, 90.0)] {
            let p = &mut o.combat.recovery.flight.pilot;
            p.tick = tick;
            p.ship.position = site.vehicle_position + site.normal * height;
            brain.intent(&o);
            assert_eq!(brain.site_request(), Some(site.id));
        }
        o.combat.recovery.flight.pilot.tick += 601;
        brain.intent(&o);
        assert_eq!(brain.site_request(), None);
        assert_eq!(brain.telemetry().replans, 1);
        brain.reset(context());
        assert!(brain.commit_descent);
        assert!(brain.approach_progress.is_none());
    }

    #[test]
    fn a_restart_gives_the_landing_its_full_times_again() {
        let mut brain = TacticalSortiePilot::new(context(), Default::default());
        brain.approach_progress = Some((50.0, 100, 100));
        brain.circling_progress = Some((80.0, 100));
        brain.telemetry.circling_remaining = Some(80.0);
        brain.telemetry.circling_progress_tick = Some(100);
        brain.site_unavailable_since = Some(100);
        brain.restart_progress();
        assert_eq!(brain.approach_progress, None);
        assert_eq!(brain.circling_progress, None);
        assert_eq!(brain.telemetry.circling_remaining, None);
        assert_eq!(brain.telemetry.circling_progress_tick, None);
        assert_eq!(brain.site_unavailable_since, None);
    }

    #[test]
    fn circling_stall_retries_once_and_real_arc_progress_keeps_the_site() {
        let mut o = observation();
        o.combat.target = None;
        o.sun = None;
        let site = o.combat.recovery.flight.pilot.sites[0];
        let center = o.combat.recovery.flight.pilot.planet.motion.position;
        let radius = o.combat.recovery.flight.pilot.planet.radius + 60.0;
        let site_up = (site.vehicle_position - center).normalized();
        let mut brain =
            TacticalSortiePilot::with_committed_descent(context(), CombatBreakSettings::default());
        brain.site = Some(site);
        brain.telemetry.goal = TacticalGoal::SeekCover;
        let mut advancing = brain.clone();
        // A ship rocking back and forth around the same bearing never gets
        // closer overall. Merely closing during each half-cycle is not progress.
        for tick in 0..=660 {
            let p = &mut o.combat.recovery.flight.pilot;
            p.tick = tick;
            p.ship.position =
                center + site_up.rotate_radians(if tick % 120 < 60 { 1.0 } else { 1.1 }) * radius;
            p.ship.velocity = p.planet.velocity_at(p.ship.position);
            p.landing.phase = scenario_spacewars::surface_sortie::LandingPhase::Flying;
            brain.intent(&o);
            if brain.telemetry().circling_replans > 0 {
                assert!(tick <= 601);
                break;
            }
        }
        assert_eq!(brain.telemetry().circling_replans, 1);
        assert_eq!(brain.site_request(), None);
        assert!(brain.clearing_ground);
        assert!(brain.rejected_sites.contains(&(site.id, site.revision)));
        // The long safe route can legitimately take more than ten seconds.
        advancing.long_approach = true;
        advancing.side = 1.0;
        for (tick, arc) in [
            (0, 5.0_f32),
            (300, 4.0),
            (600, 3.0),
            (900, 2.0),
            (1200, 1.0),
        ] {
            let p = &mut o.combat.recovery.flight.pilot;
            p.tick = tick;
            p.ship.position = center + site_up.rotate_radians(-arc) * radius;
            p.ship.velocity = p.planet.velocity_at(p.ship.position);
            advancing.intent(&o);
            assert_eq!(advancing.site_request(), Some(site.id));
            assert_eq!(advancing.telemetry().circling_replans, 0);
        }
        brain.reset(context());
        assert!(brain.circling_progress.is_none());
        assert_eq!(brain.telemetry().circling_replans, 0);
    }

    #[test]
    fn ship_loss_hands_off_to_recovery_even_when_full_ship_flight_is_disabled() {
        let mut o = observation();
        let mut brain = TacticalSortiePilot::new(context(), CombatBreakSettings::default());
        o.combat.recovery.flight.pilot.ship_form = ShipForm::EscapePod;
        o.combat.recovery.flight.flight.enabled = false;
        assert_eq!(brain.intent(&o).weapons, SurfaceWeaponAction::default());
        assert!(brain.telemetry().failed_tick.is_some());
        assert!(brain.combat.telemetry().recovery.is_some());
        assert_eq!(brain.telemetry().goal, TacticalGoal::Recover);
    }
    #[test]
    fn departure_requires_continuous_clear_flight_and_later_combat_loss_preserves_success() {
        let mut o = observation();
        let mut brain = TacticalSortiePilot::new(context(), CombatBreakSettings::default());
        let aboard = o.combat.recovery.flight.pilot.location;
        let p = &mut o.combat.recovery.flight.pilot;
        p.location = PilotLocation::OnFoot;
        p.planet.claim.as_mut().unwrap().owner = Some(PlayerId::PLAYER_1);
        p.transfer = TransferResult::Ready;
        brain.intent(&o);
        assert!(brain.telemetry().landing.claimed_tick.is_some());
        let p = &mut o.combat.recovery.flight.pilot;
        p.location = aboard;
        p.last_transfer = TransferResult::Boarded;
        p.ship.position = p.planet.motion.position + Vec2::Y * (p.planet.radius + 80.0);
        p.ship.velocity = p.planet.velocity_at(p.ship.position) + Vec2::Y * 25.0;
        o.combat.target.as_mut().unwrap().motion.position = p.ship.position + Vec2::X * 100.0;
        o.combat.target.as_mut().unwrap().ground_occluded = true;
        for tick in 2..=181 {
            o.combat.recovery.flight.pilot.tick = tick;
            brain.intent(&o);
            assert!(brain.telemetry().completed_tick.is_none());
        }
        o.combat.recovery.flight.pilot.tick = 182;
        o.combat.target.as_mut().unwrap().ground_occluded = false;
        brain.intent(&o);
        assert!(brain.clear_since.is_none());
        o.combat.target.as_mut().unwrap().ground_occluded = true;
        for tick in 183..=363 {
            o.combat.recovery.flight.pilot.tick = tick;
            brain.intent(&o);
        }
        assert_eq!(brain.telemetry().completed_tick, Some(363));
        o.combat.recovery.flight.pilot.tick = 364;
        o.combat.recovery.flight.pilot.ship_form = ShipForm::EscapePod;
        assert_eq!(brain.intent(&o).weapons, SurfaceWeaponAction::default());
        assert!(brain.combat.telemetry().recovery.is_some());
        assert!(brain.telemetry().failed_tick.is_none());
        assert_eq!(brain.telemetry().completed_tick, Some(363));
    }
    #[test]
    fn physical_capture_and_departure_complete_with_and_without_interceptor_fire() {
        for fire in [false, true] {
            let mut state = SurfaceSortieScenario::init_material_combat(42);
            let breaks = CombatBreakSettings {
                interval_seconds: 8,
                duration_seconds: 4,
            };
            let mut pilot = TacticalSortiePilot::new(context(), breaks);
            let mut opponent = RulePilotV4::with_combat_breaks(
                BrainReset {
                    actor: PlayerId::PLAYER_2,
                    ..context()
                },
                breaks,
            );
            for _ in 0..60 * 60 {
                let intent =
                    pilot.intent(&state.tactical_sortie_observation(0, pilot.site_request()));
                let mut other =
                    opponent.intent(&state.combat_observation(1, opponent.site_request()));
                if !fire {
                    other.weapons = SurfaceWeaponAction::default();
                }
                let mut actions = intent.encode(PlayerId::PLAYER_1).to_vec();
                actions.extend(other.encode(PlayerId::PLAYER_2));
                SurfaceSortieScenario::step(&mut state, &actions, DT);
                if pilot.telemetry().completed_tick.is_some() {
                    break;
                }
            }
            let t = pilot.telemetry();
            assert!(
                t.failed_tick.is_none() && t.completed_tick.is_some(),
                "fire={fire}: {t:?}"
            );
            let landed = t.landing.landed_tick.unwrap();
            let claimed = t.landing.claimed_tick.unwrap();
            let boarded = t.landing.boarded_tick.unwrap();
            assert!(landed < claimed && claimed < boarded && boarded < t.completed_tick.unwrap());
            let observation = state.pilot_observation(0, None);
            assert_eq!(
                observation.planet.claim.unwrap().owner,
                Some(PlayerId::PLAYER_1)
            );
            assert!(matches!(observation.location, PilotLocation::Aboard(_)));
            assert_eq!(observation.ship_form, ShipForm::Ship);
            assert!(state.terrain_diagnostics().issues.is_empty());
            assert_eq!(state.combat_telemetry(0).shells_fired, 0);
            assert_eq!(state.combat_telemetry(1).shells_fired > 0, fire);
        }
    }

    #[test]
    fn required_site_waits_for_fresh_evidence_and_never_exits_at_an_unrelated_landing() {
        let mut o = observation();
        let required = o.combat.recovery.flight.pilot.sites[1];
        let other = o.combat.recovery.flight.pilot.sites[0];
        let mut stale = required;
        stale.revision += 1;
        let p = &mut o.combat.recovery.flight.pilot;
        p.controls_armed = true;
        p.sites = vec![other, stale];
        let mut pilot =
            TacticalSortiePilot::with_committed_descent(context(), CombatBreakSettings::default())
                .requiring_site(required.id);
        pilot.intent(&o);
        assert!(pilot.site.is_none());
        assert_eq!(pilot.site_request(), Some(required.id));
        assert!(pilot.telemetry.failed_tick.is_none());
        o.combat.recovery.flight.pilot.tick += 1;
        o.combat.recovery.flight.pilot.sites = vec![other, required];
        pilot.intent(&o);
        assert_eq!(pilot.site_request(), Some(required.id));
        let p = &mut o.combat.recovery.flight.pilot;
        p.tick += 1;
        p.landing.phase = scenario_spacewars::surface_sortie::LandingPhase::Landed;
        p.transfer = TransferResult::Ready;
        p.ship.position = required.vehicle_position + Vec2::X * 100.0;
        let action = pilot.intent(&o);
        assert!(!action.flight.controls.interact_held);
        assert_eq!(
            pilot.telemetry.failure,
            Some("landed outside the currently measured required site")
        );
    }

    #[test]
    fn releasing_a_site_constraint_keeps_the_task_and_allows_current_alternatives() {
        let mut o = observation();
        let required = o.combat.recovery.flight.pilot.sites[1];
        let other = o.combat.recovery.flight.pilot.sites[0];
        let p = &mut o.combat.recovery.flight.pilot;
        p.controls_armed = true;
        p.sites = vec![other];
        let mut pilot =
            TacticalSortiePilot::with_committed_descent(context(), CombatBreakSettings::default())
                .requiring_site(required.id);
        pilot.intent(&o);
        assert!(pilot.site.is_none());
        let started = pilot.telemetry.started_tick;
        pilot.release_site_constraint();
        o.combat.recovery.flight.pilot.tick += 1;
        pilot.intent(&o);
        assert_eq!(pilot.site_request(), Some(other.id));
        assert_eq!(pilot.telemetry.started_tick, started);
    }

    #[test]
    fn required_site_physically_lands_claims_boards_and_departs() {
        let mut state = SurfaceSortieScenario::init_material_combat(42);
        SurfaceSortieScenario::step(&mut state, &[], DT);
        let o = state.tactical_sortie_observation(0, None);
        let p = &o.combat.recovery.flight.pilot;
        let site = p
            .sites
            .iter()
            .filter(|site| {
                o.cover.iter().any(|cover| {
                    cover.site == site.id && cover.grounded && cover.approach && cover.departure
                })
            })
            .min_by(|a, b| {
                a.vehicle_position
                    .distance_to(p.ship.position)
                    .total_cmp(&b.vehicle_position.distance_to(p.ship.position))
            })
            .unwrap()
            .id;
        let mut pilot =
            TacticalSortiePilot::with_committed_descent(context(), CombatBreakSettings::default())
                .requiring_site(site);
        let mut opposed_ticks = 0;
        for _ in 0..60 * 60 {
            let o = state.tactical_sortie_observation(0, pilot.site_request());
            let intent = pilot.intent(&o);
            if o.combat.recovery.flight.pilot.planet.claim.as_ref().is_some_and(|c|
                c.status == scenario_spacewars::surface_sortie::PlanetClaimStatus::OpposingSurfaceForces)
            {
                opposed_ticks += 1;
                assert!(pilot.telemetry.landing.claimed_tick.is_none());
                assert_eq!(o.combat.recovery.flight.pilot.planet.claim.as_ref().unwrap().owner, None);
            }
            if let Some(selected) = pilot.telemetry.site {
                assert_eq!(selected, site);
            }
            // The idle opponent genuinely defends this planet. After proving
            // that the bot cannot claim, let it depart through normal controls.
            let mut actions = intent.encode(PlayerId::PLAYER_1).to_vec();
            actions.push(
                scenario_spacewars::surface_sortie::SurfaceSortieAction {
                    primary_held: opposed_ticks >= 180,
                    ..Default::default()
                }
                .encode(PlayerId::PLAYER_2),
            );
            SurfaceSortieScenario::step(&mut state, &actions, DT);
            if pilot.telemetry.completed_tick.is_some() || pilot.telemetry.failed_tick.is_some() {
                break;
            }
        }
        let t = pilot.telemetry();
        assert!(opposed_ticks >= 180);
        assert!(
            t.completed_tick.is_some() && t.failed_tick.is_none(),
            "{t:?}"
        );
        let landed = t.landing.landed_tick.unwrap();
        let claimed = t.landing.claimed_tick.unwrap();
        let boarded = t.landing.boarded_tick.unwrap();
        assert!(landed < claimed && claimed < boarded && boarded < t.completed_tick.unwrap());
        assert!(state.terrain_diagnostics().issues.is_empty());
    }
}
