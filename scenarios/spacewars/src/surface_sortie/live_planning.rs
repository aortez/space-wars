//! Opt-in incremental landing-objective measurements. Ordinary v9/v10 APIs stay synchronous.
use super::*;
use engine_core::planning::{
    JobLimits, JobPoll, PlanningJob, PlanningQueue, PlanningReport, RequestToken, Work, WorkKind,
};
use engine_rapier::world::{QueryArea, QueryFrame, QueryRegion, QuerySnapshot};
use ground_navigation::{
    GroundMap, GroundMeasurements, GroundRoundTripJob, GroundSurveyJob, ReusedGroundWork,
};
use landing_objective::{
    LandingObjective, LandingObjectiveRoute, LandingObjectiveSurvey, ObjectivePlanning,
};
use pilot::{LandingSiteId, LandingSiteQuery, PilotObservationV1};
use std::{
    collections::BTreeMap,
    sync::{Arc, Weak},
    time::Instant,
};

mod actual_probe;
mod avoiding;
mod destinations;
mod diagnostics;
pub use diagnostics::{
    ActualLocalAttemptFailure, ExhaustedWalkingAttempt, ObjectiveWorkEvidence, PublicationDecision,
    PublicationEvidence, RouteResultCounts, UnsupportedWalkingCorridor,
};
mod early_candidates;
mod flag_survey;
pub use flag_survey::{
    FlagSurveyEnvelope, FlagSurveyGeometry, FlagSurveyPlanner, FlagSurveyRequest, FlagSurveySample,
    FlagSurveyTelemetry, FlagSurveyValidation,
};
mod covered_handoff;
mod objective_job;
mod query_budget;
pub use covered_handoff::{COVERED_HANDOFF_PROFILE, CoveredRequestHandoff};
pub use destinations::DestinationCoverTelemetry;
use destinations::Destinations;
use query_budget::QueryBudget;
mod route_dependencies;
use avoiding::{AvoidingJob, HullPreview};
pub use early_candidates::EarlyCandidateTelemetry;
use early_candidates::EarlyCandidates;
use objective_job::ObjectiveSurveyJob;
use route_dependencies::RouteDependenciesJob;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy)]
struct Candidate {
    site: Option<LandingSiteId>,
    vehicle: Vec2,
    angle: f32,
    hatch: Vec2,
    boarding_hatches: [Option<Vec2>; 2],
}

pub const MAX_SURVEY_AGE_TICKS: u64 = 120;
const REFRESH_TICKS: u64 = 30;
const MAX_SNAPSHOT_COLLIDERS: usize = 8192;
const MAX_SNAPSHOT_BODIES: usize = 8192;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ObjectiveWorkState {
    Pending,
    Ready,
    Stale,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct FlightForecastWork {
    pub started: u64,
    pub approved: u64,
    pub rejected: BTreeMap<&'static str, u64>,
}

/// Finished measurements against retained snapshots, before live validation.
/// Candidate counts include work in later-cancelled requests; a measured
/// success is neither a published plan nor a physical execution.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ObjectiveMeasurementWork {
    pub finished_surveys: u64,
    pub finished_candidates: u64,
    pub successful_candidates: u64,
    pub powered_candidates: u64,
    pub failures: BTreeMap<&'static str, u64>,
    #[serde(skip_serializing_if = "is_zero")]
    pub focused_started: u64,
    #[serde(skip_serializing_if = "is_zero")]
    pub focused_completed: u64,
    #[serde(skip_serializing_if = "is_zero")]
    pub focused_successes: u64,
    #[serde(skip_serializing_if = "is_zero")]
    pub corridor_started: u64,
    #[serde(skip_serializing_if = "is_zero")]
    pub corridor_completed: u64,
    #[serde(skip_serializing_if = "is_zero")]
    pub corridor_successes: u64,
    #[serde(skip_serializing_if = "is_zero")]
    pub extended_started: u64,
    #[serde(skip_serializing_if = "is_zero")]
    pub extended_completed: u64,
    #[serde(skip_serializing_if = "is_zero")]
    pub extended_successes: u64,
    #[serde(skip_serializing_if = "is_zero")]
    pub powered_corridor_started: u64,
    #[serde(skip_serializing_if = "is_zero")]
    pub powered_corridor_completed: u64,
    #[serde(skip_serializing_if = "is_zero")]
    pub powered_corridor_successes: u64,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub powered_corridor_failures: BTreeMap<&'static str, u64>,
}
fn is_zero(value: &u64) -> bool {
    *value == 0
}
impl ObjectiveMeasurementWork {
    fn record(&mut self, route: &LandingObjectiveRoute) {
        use ground_navigation::GroundRouteFailure;
        self.finished_candidates += 1;
        if route.cost().is_some() {
            self.successful_candidates += 1;
            self.powered_candidates += u64::from(route.crossing.is_some());
        } else {
            let reason = match route.outbound.failure {
                Some(GroundRouteFailure::NoStartFooting) => "no_start_footing",
                Some(GroundRouteFailure::NoDestinationFooting) => "no_destination_footing",
                Some(GroundRouteFailure::Disconnected) => "disconnected",
                None => "invalid_result",
            };
            *self.failures.entry(reason).or_default() += 1;
        }
    }
    fn add_since(&mut self, new: &Self, old: &Self) {
        for (&reason, &count) in &new.powered_corridor_failures {
            *self.powered_corridor_failures.entry(reason).or_default() += count
                - old
                    .powered_corridor_failures
                    .get(reason)
                    .copied()
                    .unwrap_or(0);
        }
        self.powered_corridor_started +=
            new.powered_corridor_started - old.powered_corridor_started;
        self.powered_corridor_completed +=
            new.powered_corridor_completed - old.powered_corridor_completed;
        self.powered_corridor_successes +=
            new.powered_corridor_successes - old.powered_corridor_successes;
        self.extended_started += new.extended_started - old.extended_started;
        self.extended_completed += new.extended_completed - old.extended_completed;
        self.extended_successes += new.extended_successes - old.extended_successes;
        self.corridor_started += new.corridor_started - old.corridor_started;
        self.corridor_completed += new.corridor_completed - old.corridor_completed;
        self.corridor_successes += new.corridor_successes - old.corridor_successes;
        self.focused_started += new.focused_started - old.focused_started;
        self.focused_completed += new.focused_completed - old.focused_completed;
        self.focused_successes += new.focused_successes - old.focused_successes;
        self.finished_surveys += new.finished_surveys - old.finished_surveys;
        self.finished_candidates += new.finished_candidates - old.finished_candidates;
        self.successful_candidates += new.successful_candidates - old.successful_candidates;
        self.powered_candidates += new.powered_candidates - old.powered_candidates;
        for (&reason, &count) in &new.failures {
            *self.failures.entry(reason).or_default() +=
                count - old.failures.get(reason).copied().unwrap_or(0);
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct LivePlanningTelemetry {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub covered_request_handoffs: BTreeMap<usize, u64>,
    #[serde(skip_serializing_if = "is_zero")]
    pub walk_probe_restarts: u64,
    #[serde(skip_serializing_if = "is_zero")]
    pub unsupported_walk_probe_restarts: u64,
    pub submitted: u64,
    /// Completed surveys that passed publication-time validation at least once.
    pub completed: u64,
    pub measurements_by_actor: BTreeMap<usize, ObjectiveMeasurementWork>,
    /// Requests retired before finishing all candidates despite finding at
    /// least one successful candidate, whether or not it was published early.
    pub retired_partial_successes_by_actor: BTreeMap<usize, u64>,
    pub early_candidates: EarlyCandidateTelemetry,
    pub published: u64,
    /// Deliveries with at least one successful route and matching current site.
    /// This does not imply controller selection or physical execution.
    pub publications_with_current_sites: u64,
    /// Repeated validations retained past refresh while landing scans are absent.
    pub held_for_site_refresh: u64,
    pub completed_by_actor: BTreeMap<usize, u64>,
    pub published_by_actor: BTreeMap<usize, u64>,
    /// Powered entries delivered after both field and geometry validation;
    /// repeated deliveries count again and do not imply a physical flight.
    pub powered_route_publications: u64,
    pub flight_forecasts: FlightForecastWork,
    pub flight_environment_checks: u64,
    pub flight_environment_mismatches: u64,
    pub jump_gravity_checks: u64,
    pub jump_gravity_mismatches: u64,
    /// Counts entries rejected for changed scalar jump gravity, including repeats.
    pub withheld_jump_routes: u64,
    pub gravity_independent_validations: u64,
    /// Counts entries withheld during validation, including repeated checks.
    pub withheld_flight_routes: u64,
    pub flight_independent_validations: u64,
    pub invalidations: BTreeMap<&'static str, u64>,
    pub deferred_capacity: u64,
    pub deferred_snapshot_limit: u64,
    pub graph: u64,
    pub physics_queries: u64,
    pub max_ready_age_ticks: u64,
    pub max_request_completion_ticks: u64,
    pub reused_requests: u64,
    pub reused_ground: ReusedGroundWork,
    pub reuse_rejections: BTreeMap<&'static str, u64>,
    /// Work in retired requests that never published. Some of their ground
    /// measurements may have been salvaged, so this is not all wasted work.
    pub retired_unpublished_graph: u64,
    pub retired_unpublished_queries: u64,
    pub snapshot_builds: u64,
    pub snapshot_max_bodies: usize,
    pub snapshot_max_colliders: usize,
    pub max_retained_requests: usize,
    pub snapshot_total_ms: f64,
    pub snapshot_max_ms: f64,
    pub validation_total_ms: f64,
    pub validation_max_ms: f64,
    pub region_area_tests: u64,
    pub route_checks: u64,
    pub route_area_tests: u64,
    pub route_unrelated_changes: u64,
    pub withheld_route_entries: u64,
    pub local_publications: u64,
    pub max_route_areas: usize,
    pub parked_restarts: u64,
    pub max_parked_requests: usize,
}

/// Source pose in the planet's local frame; it carries no route permission.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ActualLanding {
    pub vehicle: Vec2,
    pub angle: f32,
    pub exit: Vec2,
    pub boarding_hatches: [Option<Vec2>; 2],
}
impl ActualLanding {
    fn changed(self, new: Self) -> bool {
        self.vehicle.distance_to(new.vehicle) > 0.002
            || self.exit.distance_to(new.exit) > 0.002
            || self
                .boarding_hatches
                .into_iter()
                .zip(new.boarding_hatches)
                .any(|(old, new)| match (old, new) {
                    (Some(a), Some(b)) => a.distance_to(b) > 0.002,
                    (None, None) => false,
                    _ => true,
                })
            || libm::sinf((self.angle - new.angle) * 0.5).abs() > 0.0001
    }
    pub fn matches(self, p: &PilotObservationV1) -> bool {
        LiveObjectivePlanner::actual(p).is_some_and(|current| !self.changed(current))
    }
}

#[derive(Clone)]
struct Request {
    token: RequestToken,
    query: LandingSiteQuery,
    covered_handoff: Option<CoveredRequestHandoff>,
    objective: LandingObjective,
    tick: u64,
    measurement_tick: u64,
    seen: u64,
    completed: bool,
    published: bool,
    partial_visible: bool,
    probed_sites: u64,
    position: Vec2,
    angle: f32,
    gravity: f32,
    planning: ObjectivePlanning,
    jetpack_available: bool,
    flight_dependent: bool,
    flight_environment: Option<jetpack::forecast::FlightEnvironment>,
    flight_work: FlightForecastWork,
    measurement_work: ObjectiveMeasurementWork,
    actual: Option<ActualLanding>,
    snapshot: Arc<QuerySnapshot>,
    reused: ReusedGroundWork,
    graph: u64,
    physics_queries: u64,
}

#[derive(Clone)]
struct Parked {
    objective: LandingObjective,
    measurements: Box<GroundMeasurements>,
    seen: u64,
}

/// Observe each active planner, then call `advance` once before the shared
/// physics step. All jobs share one allowance. Reset on a new match/episode.
/// The budget covers only landing-objective work; immediate observations and
/// on-foot/recovery surveys retain their existing synchronous behavior.
#[derive(Clone)]
pub struct LiveObjectivePlanner {
    queue: PlanningQueue<u64, ObjectiveSurveyJob>,
    requests: BTreeMap<usize, Request>,
    parked: BTreeMap<usize, Parked>,
    capacity: usize,
    allowance: Work,
    reuse_ground: bool,
    local_dependencies: bool,
    early_candidates: Option<EarlyCandidates>,
    focused_candidates: bool,
    requested_corridors: bool,
    extended_corridors: bool,
    walk_feedback: bool,
    walk_bounds_feedback: bool,
    powered_corridors: bool,
    actual_failure_players: std::collections::BTreeSet<usize>,
    covered_handoff_players: std::collections::BTreeSet<usize>,
    focused_cursor: BTreeMap<usize, (LandingObjective, usize)>,
    query_budget: QueryBudget,
    destinations: Destinations,
    last_observed: Option<u64>,
    last_advanced: Option<u64>,
    shared: Option<(u64, Weak<QuerySnapshot>)>,
    telemetry: LivePlanningTelemetry,
}
impl LiveObjectivePlanner {
    pub fn new(capacity: usize, allowance: Work) -> Self {
        Self {
            queue: PlanningQueue::new(capacity),
            requests: BTreeMap::new(),
            parked: BTreeMap::new(),
            capacity,
            allowance,
            reuse_ground: false,
            local_dependencies: false,
            early_candidates: None,
            focused_candidates: false,
            requested_corridors: false,
            extended_corridors: false,
            walk_feedback: false,
            walk_bounds_feedback: false,
            powered_corridors: false,
            actual_failure_players: Default::default(),
            covered_handoff_players: Default::default(),
            focused_cursor: BTreeMap::new(),
            query_budget: QueryBudget::default(),
            destinations: Destinations::default(),
            last_observed: None,
            last_advanced: None,
            shared: None,
            telemetry: Default::default(),
        }
    }
    /// Opt in to retaining footings and walking clearance across compatible
    /// request restarts. Jump measurements and hull overlays are always rebuilt.
    pub fn with_ground_reuse(mut self) -> Self {
        self.reuse_ground = true;
        self
    }
    pub fn reuses_ground(&self) -> bool {
        self.reuse_ground
    }
    /// Allow a coherent survey to finish while obstacles move, then validate
    /// successful directed paths locally. Negative results still require the
    /// complete region to match. This also enables compatible ground reuse.
    pub fn with_route_dependencies(mut self) -> Self {
        self.reuse_ground = true;
        self.local_dependencies = true;
        self
    }
    pub fn uses_route_dependencies(&self) -> bool {
        self.local_dependencies
    }
    /// Publish independently validated positive candidates while the remaining
    /// survey runs. Deferred landing scans may receive one current site check,
    /// charged to the same allowance before dispatch. Requires local paths.
    pub fn with_early_candidates(mut self) -> Self {
        assert!(
            self.local_dependencies,
            "early candidates require route dependencies"
        );
        self.early_candidates = Some(EarlyCandidates);
        self
    }
    pub fn uses_early_candidates(&self) -> bool {
        self.early_candidates.is_some()
    }
    /// Measure one nearby walking corridor before building the whole map.
    /// Successes use ordinary route validation and early delivery; failures
    /// remain unknown. Rotate candidates on fresh requests to avoid starvation.
    pub fn with_focused_candidates(mut self) -> Self {
        assert!(
            self.uses_early_candidates(),
            "focused candidates require early delivery"
        );
        self.focused_candidates = true;
        self
    }
    pub fn uses_focused_candidates(&self) -> bool {
        self.focused_candidates
    }
    /// Try longer, bidirectionally measured walks for selected sites and the
    /// actual touchdown pose. Failure never publishes a negative route result.
    pub fn with_requested_corridors(mut self) -> Self {
        assert!(
            self.uses_focused_candidates(),
            "requested corridors require focused candidates"
        );
        self.requested_corridors = true;
        self
    }
    pub fn uses_requested_corridors(&self) -> bool {
        self.requested_corridors
    }
    /// Extend selected/actual walking corridors without changing the original
    /// short-route dispatch sequence or any query and validation thresholds.
    pub fn with_extended_corridors(mut self) -> Self {
        assert!(
            self.uses_requested_corridors(),
            "extended corridors require requested corridors"
        );
        self.extended_corridors = true;
        self
    }
    pub fn uses_extended_corridors(&self) -> bool {
        self.extended_corridors
    }
    /// Publish completed walking hypotheses for bounded cover scheduling.
    /// No unsuccessful hypothesis becomes a route verdict or a permission.
    pub fn with_walk_feedback(mut self) -> Self {
        assert!(
            self.uses_extended_corridors(),
            "walk feedback requires extended corridors"
        );
        self.walk_feedback = true;
        self
    }
    pub fn uses_walk_feedback(&self) -> bool {
        self.walk_feedback
    }
    /// Let cover scheduling skip a walking method outside its angular bound.
    /// This is separate from completing an unsuccessful measured attempt.
    pub fn with_walk_bounds_feedback(mut self) -> Self {
        assert!(
            self.uses_walk_feedback(),
            "walk bounds require walk feedback"
        );
        self.walk_bounds_feedback = true;
        self
    }
    pub fn uses_walk_bounds_feedback(&self) -> bool {
        self.walk_bounds_feedback
    }
    /// Measure one selected/actual powered route with the original source age.
    pub fn with_powered_corridors(mut self) -> Self {
        assert!(
            self.uses_walk_bounds_feedback(),
            "powered corridors require walking feedback and bounds"
        );
        self.powered_corridors = true;
        self
    }
    pub fn uses_powered_corridors(&self) -> bool {
        self.powered_corridors
    }
    /// Historical failure of the actual pose's completed local walk/powered
    /// attempt. Full fallback continues; no negative route is certified.
    pub fn with_actual_failure_feedback(
        mut self,
        players: impl IntoIterator<Item = usize>,
    ) -> Self {
        assert!(self.uses_powered_corridors());
        self.actual_failure_players = players.into_iter().collect();
        self
    }
    pub fn actual_failure_players(&self) -> &std::collections::BTreeSet<usize> {
        &self.actual_failure_players
    }
    /// A current covered-site request may replace one unfinished ordinary scan.
    /// Existing targeted work and usable results retain priority.
    pub fn with_covered_request_handoff(
        mut self,
        players: impl IntoIterator<Item = usize>,
    ) -> Self {
        assert!(
            self.uses_powered_corridors(),
            "covered handoff requires the bounded route pipeline"
        );
        self.covered_handoff_players = players.into_iter().collect();
        self
    }
    pub fn covered_handoff_players(&self) -> &std::collections::BTreeSet<usize> {
        &self.covered_handoff_players
    }
    pub fn allowance(&self) -> Work {
        self.allowance
    }
    pub fn telemetry(&self) -> &LivePlanningTelemetry {
        &self.telemetry
    }
    pub fn reset(&mut self) {
        self.queue.reset();
        self.requests.clear();
        self.parked.clear();
        self.focused_cursor.clear();
        self.shared = None;
        self.last_observed = None;
        self.last_advanced = None;
        if let Some(early) = &mut self.early_candidates {
            *early = EarlyCandidates;
        }
        self.query_budget = QueryBudget::default();
        self.destinations = Destinations::default();
        self.telemetry = Default::default();
    }
    pub fn remove(&mut self, player: usize) {
        self.focused_cursor.remove(&player);
        self.destinations.remove(player);
        self.remove_objective(player);
    }
    fn remove_objective(&mut self, player: usize) {
        self.parked.remove(&player);
        self.retire(player);
    }
    fn retire(&mut self, player: usize) -> Option<ObjectiveSurveyJob> {
        if let Some(request) = self.requests.remove(&player) {
            if !request.published {
                self.telemetry.retired_unpublished_graph += request.graph;
                self.telemetry.retired_unpublished_queries += request.physics_queries;
            }
            let job = self.queue.take(request.token)?;
            if job.output().is_none()
                && (job.measurement_work().successful_candidates > 0
                    || job.measurement_work().focused_successes > 0
                    || job.measurement_work().corridor_successes > 0)
            {
                *self
                    .telemetry
                    .retired_partial_successes_by_actor
                    .entry(player)
                    .or_default() += 1;
            }
            return Some(job);
        }
        None
    }
    fn invalidate(&mut self, player: usize, reason: &'static str) {
        self.remove_objective(player);
        *self.telemetry.invalidations.entry(reason).or_default() += 1;
    }
    fn actual(p: &PilotObservationV1) -> Option<ActualLanding> {
        if p.landing.phase != LandingPhase::Landed {
            return None;
        }
        let local =
            |point: Vec2| (point - p.planet.motion.position).rotate_radians(-p.planet.motion.angle);
        Some(ActualLanding {
            vehicle: local(p.ship.position),
            angle: p.ship.angle - p.planet.motion.angle,
            exit: local(p.hatch?),
            boarding_hatches: p.boarding_hatches.map(|h| h.map(local)),
        })
    }
    fn same_objective(old: LandingObjective, new: LandingObjective) -> bool {
        old.matches(new)
            && old.position.distance_to(new.position) <= 0.002
            && (old.range - new.range).abs() <= 0.0001
    }
    fn valid(
        state: &SurfaceSortieState,
        player: usize,
        p: &PilotObservationV1,
        request: &Request,
        objective: LandingObjective,
        local_dependencies: bool,
    ) -> Result<(), &'static str> {
        if !Self::same_objective(request.objective, objective) {
            return Err("objective_changed");
        }
        if request.measurement_tick > p.tick
            || p.tick - request.measurement_tick > MAX_SURVEY_AGE_TICKS
            || request
                .covered_handoff
                .is_some_and(|h| p.tick > h.deadline_tick)
        {
            return Err("expired");
        }
        let actual = Self::actual(p);
        if actual.is_some() != request.actual.is_some() {
            return Err("touchdown_changed");
        }
        if let (Some(old), Some(new)) = (request.actual, actual)
            && old.changed(new)
        {
            return Err("hatch_moved");
        }
        // Local validation can preserve successful walks and independently
        // forecast flights. Keep this job's original scalar jump hypothesis;
        // do not discard unrelated work or reinterpret its negative answers.
        if !local_dependencies && !Self::jump_gravity_valid(state, p, request) {
            return Err("gravity_changed");
        }
        if request.planning == ObjectivePlanning::JetpackRoundTrip
            && request.jetpack_available != state.pilots[player].jetpack_charge.is_some()
        {
            return Err("jetpack_changed");
        }
        // Local validation can still deliver ground routes from this coherent
        // survey. Certify its flight-dependent answers at publication instead.
        if !local_dependencies && !Self::flight_environment_valid(state, p, request) {
            return Err("flight_environment_changed");
        }
        if local_dependencies {
            Ok(())
        } else {
            Self::geometry_valid(state, player, p, request, request.gravity)
        }
    }
    fn jump_gravity_valid(
        state: &SurfaceSortieState,
        p: &PilotObservationV1,
        request: &Request,
    ) -> bool {
        (state.objective_gravity(p) - request.gravity).abs() <= 0.01
    }
    fn flight_environment_valid(
        state: &SurfaceSortieState,
        p: &PilotObservationV1,
        request: &Request,
    ) -> bool {
        !request.flight_dependent
            || request.flight_environment.as_ref().is_some_and(|old| {
                jetpack::forecast::FlightEnvironment::read(state, p)
                    .is_some_and(|new| old.compatible(&new))
            })
    }
    fn geometry_valid(
        state: &SurfaceSortieState,
        player: usize,
        p: &PilotObservationV1,
        request: &Request,
        gravity: f32,
    ) -> Result<(), &'static str> {
        let spec = SurfaceSortieState::spec();
        let radius =
            p.planet.radius + 12.0 + spec.jump_speed.powi(2) / (2.0 * gravity.max(1.0)) * 0.85;
        let radius = if request.planning == ObjectivePlanning::JetpackRoundTrip {
            radius.max(p.planet.radius + jetpack::forecast::FORECAST_REGION_HEIGHT)
        } else {
            radius
        };
        if !request.snapshot.matches_region(
            &state.world.physics.world,
            QueryRegion {
                previous_position: request.position,
                previous_angle: request.angle,
                current_position: p.planet.motion.position,
                current_angle: p.planet.motion.angle,
                radius,
                groups: spec.collision_groups,
                excluded: &[
                    pilot_physics_id(p.owner),
                    state
                        .world
                        .physics
                        .surface_vehicle_entity(state.pilots[player].vehicle.0),
                ],
            },
        ) {
            return Err("obstacles_changed");
        }
        Ok(())
    }

    fn salvage(
        &mut self,
        state: &SurfaceSortieState,
        player: usize,
        p: &PilotObservationV1,
    ) -> Option<Box<GroundMeasurements>> {
        if !self.reuse_ground {
            self.remove_objective(player);
            return None;
        }
        if self.local_dependencies {
            // This remains one coherent, possibly stale, world hypothesis.
            // Publication must certify the selected paths in the live world;
            // negative answers still require the complete region to match.
            return self
                .retire(player)
                .map(ObjectiveSurveyJob::into_measurements);
        }
        let request = self.requests.get(&player)?;
        // Check geometry even when the earlier validity check stopped at a
        // gravity/hatch change. A lower gravity also expands the jump region.
        let clock = Instant::now();
        let valid = Self::geometry_valid(state, player, p, request, state.objective_gravity(p));
        let ms = clock.elapsed().as_secs_f64() * 1000.0;
        self.telemetry.validation_total_ms += ms;
        self.telemetry.validation_max_ms = self.telemetry.validation_max_ms.max(ms);
        if let Err(reason) = valid {
            *self.telemetry.reuse_rejections.entry(reason).or_default() += 1;
            self.remove_objective(player);
            return None;
        }
        self.retire(player)
            .map(ObjectiveSurveyJob::into_measurements)
    }

    #[cfg(test)]
    fn locally_validated(
        state: &SurfaceSortieState,
        player: usize,
        p: &PilotObservationV1,
        request: &Request,
        job: &ObjectiveSurveyJob,
        survey: LandingObjectiveSurvey,
        telemetry: &mut LivePlanningTelemetry,
    ) -> Option<LandingObjectiveSurvey> {
        Self::locally_validated_with_evidence(state, player, p, request, job, survey, telemetry).0
    }
    fn locally_validated_with_evidence(
        state: &SurfaceSortieState,
        player: usize,
        p: &PilotObservationV1,
        request: &Request,
        job: &ObjectiveSurveyJob,
        mut survey: LandingObjectiveSurvey,
        telemetry: &mut LivePlanningTelemetry,
    ) -> (Option<LandingObjectiveSurvey>, PublicationEvidence) {
        let mut evidence = PublicationEvidence {
            decision: PublicationDecision::MissingActualReturn,
            partial_survey: survey.validated_routes_only,
            source: RouteResultCounts::read(&survey),
            whole_region_valid: None,
            scalar_gravity_valid: None,
            flight_environment_valid: None,
            expired_or_changed_crossings: 0,
            retained_routes: 0,
        };
        // Partial prospective answers cannot stand in for an unfinished actual
        // return route, even when the entire snapshot is still unchanged.
        if survey.validated_routes_only
            && request.actual.is_some()
            && survey.actual.as_ref().is_none_or(|r| r.cost().is_none())
        {
            return (None, evidence);
        }
        let gravity_valid = Self::jump_gravity_valid(state, p, request);
        telemetry.jump_gravity_checks += 1;
        telemetry.jump_gravity_mismatches += u64::from(!gravity_valid);
        let uses_jump = |r: &LandingObjectiveRoute| {
            r.outbound.jumps > 0 || r.returning.as_ref().is_some_and(|r| r.jumps > 0)
        };
        let flight_valid = Self::flight_environment_valid(state, p, request);
        let crossing_valid = |r: &LandingObjectiveRoute| {
            r.crossing
                .is_none_or(|c| flight_valid && c.valid_at(p.tick))
        };
        let corridor_valid = |r: &LandingObjectiveRoute| {
            job.corridor_rise_valid(r.site, || state.objective_gravity(p))
        };
        telemetry.flight_environment_checks += u64::from(request.flight_dependent);
        telemetry.flight_environment_mismatches += u64::from(!flight_valid);
        let excluded = [
            pilot_physics_id(p.owner),
            state
                .world
                .physics
                .surface_vehicle_entity(state.pilots[player].vehicle.0),
        ];
        let region = QueryFrame {
            previous_position: request.position,
            previous_angle: request.angle,
            current_position: p.planet.motion.position,
            current_angle: p.planet.motion.angle,
            excluded: &excluded,
        };
        // The full-survey shortcut must use the same conservative transform
        // bound as the selected paths, including long colliders with distant
        // origins. Keep the circular region to avoid unmeasured box corners.
        let spec = SurfaceSortieState::spec();
        let radius = p.planet.radius
            + 12.0
            + spec.jump_speed.powi(2) / (2.0 * request.gravity.max(1.0)) * 0.85;
        let radius = if request.planning == ObjectivePlanning::JetpackRoundTrip {
            radius.max(p.planet.radius + jetpack::forecast::FORECAST_REGION_HEIGHT)
        } else {
            radius
        };
        let whole = request.snapshot.validate_region(
            &state.world.physics.world,
            QueryRegion {
                previous_position: request.position,
                previous_angle: request.angle,
                current_position: p.planet.motion.position,
                current_angle: p.planet.motion.angle,
                radius,
                groups: spec.collision_groups,
                excluded: &excluded,
            },
        );
        telemetry.region_area_tests += whole.area_tests;
        evidence.whole_region_valid = Some(whole.valid);
        evidence.scalar_gravity_valid = Some(gravity_valid);
        evidence.flight_environment_valid = Some(flight_valid);
        evidence.expired_or_changed_crossings = survey
            .sites
            .iter()
            .chain(survey.actual.iter())
            .filter(|r| !crossing_valid(r))
            .count();
        if whole.valid
            && gravity_valid
            && flight_valid
            && survey
                .sites
                .iter()
                .chain(survey.actual.iter())
                .all(|r| crossing_valid(r) && corridor_valid(r))
        {
            evidence.decision = PublicationDecision::WholeSurvey;
            evidence.retained_routes = evidence.source.entries;
            return (Some(survey), evidence);
        }
        let mut valid = Vec::new();
        for (site, areas) in job.dependencies() {
            // Ordinary jump arcs use the retained scalar gravity; walks do
            // not, and powered segments have their own trajectory certificate.
            // Changed hypotheses never certify an old negative answer.
            let route = survey
                .sites
                .iter()
                .chain(survey.actual.iter())
                .find(|r| r.site == *site);
            if !route.is_some_and(|r| {
                r.cost().is_some()
                    && (gravity_valid || !uses_jump(r))
                    && crossing_valid(r)
                    && corridor_valid(r)
            }) {
                continue;
            }
            if whole.valid {
                valid.push(*site);
                continue;
            }
            telemetry.route_checks += 1;
            telemetry.max_route_areas = telemetry.max_route_areas.max(areas.len());
            let check = request
                .snapshot
                .validate_areas(&state.world.physics.world, region, areas);
            telemetry.route_area_tests += check.area_tests;
            telemetry.route_unrelated_changes += check.unrelated_changes;
            if check.valid {
                valid.push(*site);
            }
        }
        let before = survey.sites.len() + usize::from(survey.actual.is_some());
        telemetry.withheld_flight_routes += survey
            .sites
            .iter()
            .chain(survey.actual.iter())
            .filter(|r| !crossing_valid(r))
            .count() as u64;
        if !gravity_valid {
            telemetry.withheld_jump_routes += survey
                .sites
                .iter()
                .chain(survey.actual.iter())
                .filter(|r| uses_jump(r))
                .count() as u64;
        }
        survey
            .sites
            .retain(|r| r.cost().is_some() && valid.contains(&r.site));
        survey.actual = survey
            .actual
            .filter(|r| r.cost().is_some() && valid.contains(&None));
        telemetry.withheld_route_entries +=
            (before - survey.sites.len() - usize::from(survey.actual.is_some())) as u64;
        if (survey.sites.is_empty() && survey.actual.is_none())
            || (request.actual.is_some() && survey.actual.is_none())
        {
            evidence.decision = if request.actual.is_some() && survey.actual.is_none() {
                PublicationDecision::MissingActualReturn
            } else {
                PublicationDecision::NoValidatedRoutes
            };
            return (None, evidence);
        }
        survey.validated_routes_only = true;
        telemetry.flight_independent_validations += u64::from(!flight_valid);
        telemetry.gravity_independent_validations += u64::from(!gravity_valid);
        evidence.decision = PublicationDecision::ValidatedRoutes;
        evidence.retained_routes = survey.sites.len() + usize::from(survey.actual.is_some());
        (Some(survey), evidence)
    }

    pub fn observe(
        &mut self,
        state: &SurfaceSortieState,
        player: usize,
        o: &mut combat::TacticalSortieObservationV1,
    ) {
        self.observe_with_planning(state, player, o, ObjectivePlanning::JointRoundTrip);
    }
    pub fn observe_with_planning(
        &mut self,
        state: &SurfaceSortieState,
        player: usize,
        o: &mut combat::TacticalSortieObservationV1,
        planning: ObjectivePlanning,
    ) {
        assert!(!planning.is_legacy());
        if self
            .requests
            .get(&player)
            .is_some_and(|r| r.planning != planning)
        {
            self.invalidate(player, "policy_changed");
        }
        let p = &o.combat.recovery.flight.pilot;
        assert!(
            player < state.pilots.len()
                && p.owner == state.pilots[player].owner
                && p.tick == state.world.tick
        );
        if self.last_observed.is_some_and(|tick| p.tick < tick) {
            self.reset();
        }
        self.last_observed = Some(p.tick);
        o.landing_objective = None;
        o.objective_work = None;
        o.objective_evidence = None;
        let Some(objective) = LandingObjective::read(p).filter(|_| {
            p.queries_ready
                && p.ship_available
                && p.ship_form == ShipForm::Ship
                && matches!(p.location, PilotLocation::Aboard(_))
        }) else {
            self.remove_objective(player);
            return;
        };
        o.objective_evidence = Some(ObjectiveWorkEvidence::new(p.tick, objective));
        let mut invalidation = None;
        let mut measurements = None;
        let was_parked = self.parked.contains_key(&player);
        if let Some(parked) = self.parked.remove(&player) {
            o.objective_evidence.as_mut().unwrap().source_objective = Some(parked.objective);
            o.objective_evidence.as_mut().unwrap().measurement_tick =
                Some(parked.measurements.tick);
            if !Self::same_objective(parked.objective, objective) {
                invalidation = Some("objective_changed");
            } else if parked.measurements.tick > p.tick
                || p.tick - parked.measurements.tick > MAX_SURVEY_AGE_TICKS
            {
                invalidation = Some("expired");
            } else {
                measurements = Some(parked.measurements);
            }
            if let Some(reason) = invalidation {
                o.objective_evidence.as_mut().unwrap().invalidated_by = Some(reason);
                *self.telemetry.invalidations.entry(reason).or_default() += 1;
            }
        }
        let covered_handoff = self.covered_handoff_candidate(state, player, o, objective);
        if covered_handoff.is_some() {
            self.retire(player);
            // Replacement geometry and its environment share this new epoch.
            // Charged old work remains in the ledger; never relabel its snapshot.
            measurements = None;
        }
        // A new, currently scanned candidate can replace a finished walking
        // probe's fallback. Preserve its charged work; the replacement takes a
        // fresh snapshot instead of relabeling the old measurements as fresh.
        let replace_probe = self.requests.get(&player).and_then(|request| {
            if !self.walk_feedback
                || request.actual.is_some()
                || Self::actual(p).is_some()
                || Self::valid(state, player, p, request, objective, true).is_err()
            {
                return None;
            }
            let job = self.queue.job(request.token)?;
            if job.output().is_some() {
                return None;
            }
            let (old, unsupported) =
                job.exhausted_walk().map(|site| (site, false)).or_else(|| {
                    self.walk_bounds_feedback
                        .then(|| job.unsupported_walk())
                        .flatten()
                        .map(|(site, _)| (site, true))
                })?;
            matches!(p.site_query, LandingSiteQuery::Selected(id)
                if id != old && p.sites.iter().any(|s| s.id == id))
            .then_some(unsupported)
        });
        if let Some(unsupported) = replace_probe {
            self.retire(player);
            if unsupported {
                self.telemetry.unsupported_walk_probe_restarts += 1;
            } else {
                self.telemetry.walk_probe_restarts += 1;
            }
        }
        if let Some(request) = self.requests.get_mut(&player) {
            o.objective_evidence.as_mut().unwrap().request(request);
            request.seen = p.tick;
            let clock = Instant::now();
            let valid = Self::valid(
                state,
                player,
                p,
                request,
                objective,
                self.local_dependencies,
            );
            let ms = clock.elapsed().as_secs_f64() * 1000.0;
            self.telemetry.validation_total_ms += ms;
            self.telemetry.validation_max_ms = self.telemetry.validation_max_ms.max(ms);
            match valid {
                Err(reason) => {
                    invalidation = Some(reason);
                    o.objective_evidence.as_mut().unwrap().invalidated_by = Some(reason);
                    if matches!(
                        reason,
                        "gravity_changed" | "touchdown_changed" | "hatch_moved"
                    ) {
                        measurements = self.salvage(state, player, p);
                        *self.telemetry.invalidations.entry(reason).or_default() += 1;
                    } else {
                        self.invalidate(player, reason);
                    }
                }
                Ok(()) => match self.queue.poll(request.token, &request.tick) {
                    JobPoll::Ready(survey) => {
                        let survey = survey.clone();
                        let survey = if self.local_dependencies {
                            let clock = Instant::now();
                            let (result, evidence) = Self::locally_validated_with_evidence(
                                state,
                                player,
                                p,
                                request,
                                self.queue.job(request.token).unwrap(),
                                survey,
                                &mut self.telemetry,
                            );
                            o.objective_evidence.as_mut().unwrap().publication = Some(evidence);
                            let ms = clock.elapsed().as_secs_f64() * 1000.0;
                            self.telemetry.validation_total_ms += ms;
                            self.telemetry.validation_max_ms =
                                self.telemetry.validation_max_ms.max(ms);
                            result
                        } else {
                            Some(survey)
                        };
                        if let Some(mut survey) = survey {
                            let first = !request.completed;
                            if first {
                                request.completed = true;
                                self.telemetry.completed += 1;
                                *self.telemetry.completed_by_actor.entry(player).or_default() += 1;
                                self.telemetry.max_ready_age_ticks = self
                                    .telemetry
                                    .max_ready_age_ticks
                                    .max(p.tick - request.measurement_tick);
                                self.telemetry.max_request_completion_ticks = self
                                    .telemetry
                                    .max_request_completion_ticks
                                    .max(p.tick - request.tick);
                            }
                            let refresh_due = p.tick - request.tick >= REFRESH_TICKS;
                            let wait_for_sites = self.local_dependencies
                                && request.actual.is_none()
                                && matches!(
                                    p.site_query,
                                    LandingSiteQuery::Deferred { .. }
                                        | LandingSiteQuery::NotRequested
                                );
                            if self.local_dependencies || first || !refresh_due {
                                request.published = true;
                                survey.validated_tick = Some(p.tick);
                                self.telemetry.publications_with_current_sites +=
                                    u64::from(survey.sites.iter().any(|r| {
                                        r.cost().is_some()
                                            && p.sites.iter().any(|s| r.site == Some(s.id))
                                    }));
                                self.telemetry.local_publications +=
                                    u64::from(survey.validated_routes_only);
                                self.telemetry.powered_route_publications += survey
                                    .sites
                                    .iter()
                                    .chain(survey.actual.iter())
                                    .filter(|r| r.crossing.is_some())
                                    .count()
                                    as u64;
                                o.landing_objective = Some(survey);
                                o.objective_work = Some(ObjectiveWorkState::Ready);
                                self.telemetry.published += 1;
                                *self.telemetry.published_by_actor.entry(player).or_default() += 1;
                                self.telemetry.held_for_site_refresh +=
                                    u64::from(refresh_due && wait_for_sites);
                                if first || !refresh_due || wait_for_sites {
                                    return;
                                }
                            }
                            // Deliver the revalidated old result alongside the
                            // current landing scan before starting replacement
                            // work. Deferred scans retain this same bounded job;
                            // neither path renews the original measurement age.
                            measurements = self.salvage(state, player, p);
                        } else {
                            invalidation = Some("routes_changed");
                            o.objective_evidence.as_mut().unwrap().invalidated_by =
                                Some("routes_changed");
                            self.invalidate(player, "routes_changed");
                        }
                    }
                    JobPoll::Pending => {
                        if self.walk_bounds_feedback {
                            o.objective_evidence.as_mut().unwrap().unsupported_walk = self
                                .queue
                                .job(request.token)
                                .unwrap()
                                .unsupported_walk()
                                .filter(|(site, _)| {
                                    p.site_query == LandingSiteQuery::Selected(*site)
                                        && p.sites.iter().any(|s| s.id == *site)
                                })
                                .map(|(site, bounds)| UnsupportedWalkingCorridor {
                                    actor: p.owner,
                                    site,
                                    required_steps: bounds.required_steps,
                                    max_steps: bounds.max_steps,
                                });
                        }
                        if self.walk_feedback {
                            o.objective_evidence.as_mut().unwrap().exhausted_walk = self
                                .queue
                                .job(request.token)
                                .unwrap()
                                .exhausted_walk()
                                .filter(|&site| {
                                    p.site_query == LandingSiteQuery::Selected(site)
                                        && p.sites.iter().any(|s| s.id == site)
                                })
                                .map(|site| ExhaustedWalkingAttempt {
                                    actor: p.owner,
                                    site,
                                });
                        }
                        if let Some(early) = &mut self.early_candidates {
                            early.observe(
                                state,
                                player,
                                o,
                                request,
                                self.queue.job(request.token).unwrap(),
                                &mut self.telemetry,
                                self.allowance,
                                self.capacity,
                                self.last_advanced,
                                &mut self.query_budget,
                            );
                        } else {
                            o.objective_work = Some(ObjectiveWorkState::Pending);
                        }
                        if self.actual_failure_players.contains(&player)
                            && o.objective_work == Some(ObjectiveWorkState::Pending)
                            && let Some(pose) = request.actual
                            && let Some(reason) = self
                                .queue
                                .job(request.token)
                                .unwrap()
                                .actual_local_failure()
                        {
                            o.objective_evidence.as_mut().unwrap().actual_local_failure =
                                Some(ActualLocalAttemptFailure {
                                    actor: o.combat.recovery.flight.pilot.owner,
                                    pose,
                                    reason,
                                });
                        }
                        return;
                    }
                    JobPoll::Stale => {
                        invalidation = Some("cancelled");
                        o.objective_evidence.as_mut().unwrap().invalidated_by = Some("cancelled");
                        self.invalidate(player, "cancelled");
                    }
                },
            }
        }
        if o.landing_objective.is_none() {
            o.objective_work = Some(
                if invalidation.is_some_and(|r| r != "expired" && r != "touchdown_changed") {
                    ObjectiveWorkState::Stale
                } else {
                    ObjectiveWorkState::Pending
                },
            );
        }
        if self.requests.len() + self.parked.len() == self.capacity {
            o.objective_evidence
                .as_mut()
                .unwrap()
                .submission_deferred_by = Some("capacity");
            self.telemetry.deferred_capacity += 1;
            return;
        }
        if state.world.physics.world.collider_count() > MAX_SNAPSHOT_COLLIDERS
            || state.world.physics.world.body_count() > MAX_SNAPSHOT_BODIES
        {
            o.objective_evidence
                .as_mut()
                .unwrap()
                .submission_deferred_by = Some("snapshot_limit");
            self.telemetry.deferred_snapshot_limit += 1;
            return;
        }
        if p.sites.is_empty() && Self::actual(p).is_none() {
            o.objective_evidence
                .as_mut()
                .unwrap()
                .submission_deferred_by = Some("no_current_sites");
            if self.local_dependencies
                && let Some(measurements) = measurements
            {
                self.parked.insert(
                    player,
                    Parked {
                        objective,
                        measurements,
                        seen: p.tick,
                    },
                );
                self.telemetry.parked_restarts += u64::from(!was_parked);
                self.telemetry.max_parked_requests =
                    self.telemetry.max_parked_requests.max(self.parked.len());
            }
            return;
        }
        // A forecast's kinematic environment and geometry must share one source
        // epoch. Discard warm geometry for this opt-in powered planner, including
        // its full fallback when no selected/actual local pass is available;
        // never relabel old measurements with the current environment's clock.
        if self.powered_corridors && planning == ObjectivePlanning::JetpackRoundTrip {
            measurements = None;
        }
        let snapshot = measurements
            .as_ref()
            .map(|m| Arc::clone(&m.snapshot))
            .or_else(|| {
                self.shared
                    .as_ref()
                    .filter(|(tick, _)| *tick == p.tick)
                    .and_then(|(_, s)| s.upgrade())
            })
            .unwrap_or_else(|| {
                let clock = Instant::now();
                let snapshot = Arc::new(state.world.physics.world.query_snapshot());
                let ms = clock.elapsed().as_secs_f64() * 1000.0;
                self.telemetry.snapshot_builds += 1;
                self.telemetry.snapshot_total_ms += ms;
                self.telemetry.snapshot_max_ms = self.telemetry.snapshot_max_ms.max(ms);
                let (bodies, colliders) = snapshot.counts();
                self.telemetry.snapshot_max_bodies = self.telemetry.snapshot_max_bodies.max(bodies);
                self.telemetry.snapshot_max_colliders =
                    self.telemetry.snapshot_max_colliders.max(colliders);
                self.shared = Some((p.tick, Arc::downgrade(&snapshot)));
                snapshot
            });
        let measurement_tick = measurements.as_ref().map_or(p.tick, |m| m.tick);
        let position = measurements
            .as_ref()
            .map_or(p.planet.motion.position, |m| m.position);
        let angle = measurements
            .as_ref()
            .map_or(p.planet.motion.angle, |m| m.angle);
        let reused = measurements.is_some();
        if let Some(job) = state.objective_job_with_planning(
            player,
            p,
            &o.cover,
            Arc::clone(&snapshot),
            measurements,
            self.local_dependencies,
            planning,
        ) {
            let job = if self.focused_candidates {
                let (_, cursor) = self
                    .focused_cursor
                    .entry(player)
                    .and_modify(|(old, cursor)| {
                        if !Self::same_objective(*old, objective) {
                            *old = objective;
                            *cursor = 0;
                        }
                    })
                    .or_insert((objective, 0));
                let job = job.with_focused_candidate(*cursor);
                *cursor = (*cursor + 1) % landing_objective::MAX_OBJECTIVE_SITES;
                job
            } else {
                job
            };
            let job = if self.extended_corridors {
                job.with_extended_corridor(p.site_query)
            } else if self.requested_corridors {
                job.with_requested_corridor(p.site_query)
            } else {
                job
            };
            let token = self
                .queue
                .submit(
                    player as u64,
                    p.tick,
                    JobLimits::default(),
                    if self.powered_corridors {
                        job.with_powered_corridor(p.site_query)
                    } else {
                        job
                    },
                )
                .unwrap();
            self.requests.insert(
                player,
                Request {
                    token,
                    query: p.site_query,
                    covered_handoff,
                    objective,
                    tick: p.tick,
                    measurement_tick,
                    seen: p.tick,
                    completed: false,
                    published: false,
                    partial_visible: false,
                    probed_sites: 0,
                    position,
                    angle,
                    gravity: state.objective_gravity(p),
                    planning,
                    jetpack_available: state.pilots[player].jetpack_charge.is_some(),
                    flight_dependent: false,
                    flight_environment: (planning == ObjectivePlanning::JetpackRoundTrip)
                        .then(|| jetpack::forecast::FlightEnvironment::read(state, p))
                        .flatten(),
                    flight_work: FlightForecastWork::default(),
                    measurement_work: ObjectiveMeasurementWork::default(),
                    actual: Self::actual(p),
                    snapshot,
                    reused: ReusedGroundWork::default(),
                    graph: 0,
                    physics_queries: 0,
                },
            );
            let evidence = o.objective_evidence.as_mut().unwrap();
            if evidence.request_tick.is_none() && evidence.invalidated_by.is_none() {
                evidence.request(self.requests.get(&player).unwrap());
            }
            self.telemetry.submitted += 1;
            if covered_handoff.is_some() {
                *self
                    .telemetry
                    .covered_request_handoffs
                    .entry(player)
                    .or_default() += 1;
            }
            self.telemetry.reused_requests += u64::from(reused);
            self.telemetry.max_retained_requests = self
                .telemetry
                .max_retained_requests
                .max(self.requests.len() + self.parked.len());
        }
    }

    /// Register remote demand without querying the world or advancing local work.
    pub fn observe_destination_cover(
        &mut self,
        state: &SurfaceSortieState,
        player: usize,
        o: &mut mission::MissionObservationV1,
        request: Option<destination_cover::DestinationCoverRequest>,
    ) {
        self.destinations
            .observe(state, player, o, request, &mut self.queue, self.capacity);
    }
    pub fn is_destination_cover_work(&self, token: RequestToken) -> bool {
        self.destinations.owns_token(token)
    }
    pub fn destination_cover_telemetry(&self) -> &DestinationCoverTelemetry {
        &self.destinations.telemetry
    }
    pub fn destination_cover_observations(
        &self,
        tick: u64,
    ) -> Vec<(usize, destination_cover::DestinationCoverObservation)> {
        self.destinations.snapshots(tick)
    }
    /// Dispatch local work first, then diagnostic cover using only unused query
    /// allowance. Repeated calls cannot spend again; absent actors are retired.
    pub fn advance_with_state(&mut self, state: &SurfaceSortieState) -> Option<PlanningReport> {
        self.advance_inner(state.world.tick, Some(state))
    }
    pub fn advance(&mut self, tick: u64) -> Option<PlanningReport> {
        self.advance_inner(tick, None)
    }
    fn advance_inner(
        &mut self,
        tick: u64,
        state: Option<&SurfaceSortieState>,
    ) -> Option<PlanningReport> {
        if self.last_advanced == Some(tick) {
            return None;
        }
        let removed: Vec<_> = self
            .requests
            .iter()
            .filter(|(_, r)| r.seen != tick)
            .map(|(&p, _)| p)
            .chain(
                self.parked
                    .iter()
                    .filter(|(_, p)| p.seen != tick)
                    .map(|(&p, _)| p),
            )
            .collect();
        for player in removed {
            self.remove_objective(player);
        }
        self.query_budget.prepare_tick(tick, self.last_advanced);
        let probe_queries = self.query_budget.charged_queries();
        let mut report = self.queue.advance(Work {
            physics_queries: self.allowance.physics_queries - probe_queries,
            ..self.allowance
        });
        for allocation in &report.jobs {
            let request = self
                .requests
                .get_mut(&(allocation.request.actor as usize))
                .unwrap();
            request.graph += u64::from(allocation.charged.graph);
            request.physics_queries += u64::from(allocation.charged.physics_queries);
            let job = self.queue.job(request.token).unwrap();
            let measurements = job.measurement_work();
            self.telemetry
                .measurements_by_actor
                .entry(allocation.request.actor as usize)
                .or_default()
                .add_since(measurements, &request.measurement_work);
            request.measurement_work = measurements.clone();
            request.flight_dependent = job.uses_flight_environment();
            let flight = job.flight_work();
            self.telemetry.flight_forecasts.started += flight.started - request.flight_work.started;
            self.telemetry.flight_forecasts.approved +=
                flight.approved - request.flight_work.approved;
            for (&reason, &count) in &flight.rejected {
                *self
                    .telemetry
                    .flight_forecasts
                    .rejected
                    .entry(reason)
                    .or_default() += count
                    - request
                        .flight_work
                        .rejected
                        .get(reason)
                        .copied()
                        .unwrap_or(0);
            }
            request.flight_work = flight.clone();
            let reused = job.reused();
            self.telemetry.reused_ground.nodes += reused.nodes - request.reused.nodes;
            self.telemetry.reused_ground.walks += reused.walks - request.reused.walks;
            self.telemetry.reused_ground.physics_queries +=
                reused.physics_queries - request.reused.physics_queries;
            request.reused = reused;
        }
        self.destinations.retain_seen(tick);
        if let Some(state) = state {
            let remaining =
                self.allowance.physics_queries - report.charged.physics_queries - probe_queries;
            self.destinations.advance(
                state,
                &mut self.query_budget,
                remaining,
                self.allowance,
                self.capacity,
                &self.requests,
                &self.parked,
            );
        }
        self.query_budget.account(&mut report, self.allowance);
        self.telemetry.graph += u64::from(report.charged.graph);
        self.telemetry.physics_queries += u64::from(report.charged.physics_queries);
        self.last_advanced = Some(tick);
        Some(report)
    }
}
