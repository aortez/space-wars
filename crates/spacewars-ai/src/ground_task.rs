//! Shared, bounded spaceling traversal over measured material ground.
use crate::BrainReset;
use crate::jetpack_crossing::{CrossingTelemetry, JetpackCrossingPilot};
use engine_core::Vec2;
use scenario_spacewars::spaceling_geometry::HALF_HEIGHT;
use scenario_spacewars::surface_sortie::jetpack::CrossingPlan;
use scenario_spacewars::surface_sortie::{
    LandingPhase, PilotLocation, SurfaceSortieAction, TransferResult,
    ground_navigation::{
        GROUND_NEIGHBOR_SPAN, GROUND_SAMPLES, GroundEdgeKind, GroundMap, GroundRouteDiagnostics,
        HATCH_APPROACH_RANGE,
    },
    ground_posture::{CRAWL_DISTANCE, CrawlStep, SpacelingBalance, SpacelingGetUpResult},
    recovery_sensors::RecoveryTaskObservationV1,
};
use serde::Serialize;

mod claim;
mod flag_approach;
pub use flag_approach::FlagApproach;
mod hatch;
mod jetpack;
mod posture;
mod rejoin;
mod staging;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GroundDestination {
    Flag,
    Hatch,
    Rebuild { planet: usize, position: Vec2 },
}
/// Recoverable return failures, distinct from malformed sensors or route errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ShipReturnFailure {
    OtherPlanet,
    NoGroundedHatch,
    UnsettledShip,
    NoStandingRoute,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GroundGoal {
    Survey,
    Walk,
    Jump,
    GetUp,
    Crawl,
    Rejoin,
    Recharge,
    JetpackLift,
    JetpackCross,
    JetpackLand,
    Settle,
    WaitForShip,
    ClearHatch,
    Arrived,
    Blocked,
}
impl GroundGoal {
    pub fn label(self) -> &'static str {
        match self {
            Self::Survey => "checking a ground route",
            Self::Walk => "walking along the ground route",
            Self::Jump => "jumping a ground obstacle",
            Self::GetUp => "getting up on the route",
            Self::Crawl => "crawling clear to stand up",
            Self::Rejoin => "walking clear to rejoin the ground route",
            Self::Recharge => "recharging for the ground route",
            Self::JetpackLift => "jetpack: climbing over an obstacle",
            Self::JetpackCross => "jetpack: crossing toward the objective",
            Self::JetpackLand => "jetpack: landing to resume the route",
            Self::Settle => "waiting for stable footing",
            Self::ClearHatch => "clearing the hatch",
            Self::WaitForShip => "waiting for the assigned ship to land",
            Self::Arrived => "at the ground destination",
            Self::Blocked => "ground route blocked",
        }
    }
}
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GroundTelemetry {
    pub policy: &'static str,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub continuous_walk: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub live_claim_stopping_disabled: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub precise_rebuild: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hatch_supported_arrival: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub staging_seed_tick: Option<u64>,
    pub destination: GroundDestination,
    pub goal: GroundGoal,
    pub reason: Option<&'static str>,
    pub started_tick: Option<u64>,
    pub last_progress_tick: u64,
    pub revision: Option<u64>,
    pub target: Option<Vec2>,
    pub path: Vec<u16>,
    pub waypoint: usize,
    pub replans: u32,
    pub invalidations: u32,
    pub jumps: u32,
    pub route: Option<GroundRouteDiagnostics>,
    pub crossing: Option<CrossingTelemetry>,
    pub jetpack_crossings: u32,
    pub flight_interruptions: u32,
    pub partial_routes: u32,
    pub displacements: u32,
    pub get_up_repositions: u32,
    pub start_repositions: u32,
    pub crawl_direction: Option<f32>,
    pub crawl_target: Option<Vec2>,
    pub claim_relocations: u32,
    pub claim_target: Option<Vec2>,
    pub return_failure: Option<ShipReturnFailure>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clearance: Option<engine_rapier::spaceling::clearance::ClearanceStep>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flag_approach: Option<FlagApproach>,
}
#[derive(Debug, Clone)]
pub struct GroundNavigationTask {
    terrain_launch_forecast: Option<
        scenario_spacewars::surface_sortie::jetpack::forecast::terrain::TerrainCrossingForecast,
    >,
    terrain_launch_tick: Option<u64>,
    terrain_flight_required: bool,
    active_flight_checks: bool,
    active_flight:
        Option<scenario_spacewars::surface_sortie::jetpack::forecast::VehicleFlightRequest>,
    launch_forecast:
        Option<scenario_spacewars::surface_sortie::jetpack::forecast::VehicleCrossingForecast>,
    last_flight_check: Option<u64>,
    joint_flag: bool,
    powered_flag: bool,
    flag_survey_tick: Option<u64>,
    context: BrainReset,
    telemetry: GroundTelemetry,
    map: Option<GroundMap>,
    best_distance: f32,
    missing_since: Option<u64>,
    jump_tick: Option<u64>,
    was_jumping: bool,
    previous_tick: Option<u64>,
    previous_action: SurfaceSortieAction,
    last_plan_tick: Option<u64>,
    crossing_plan: Option<CrossingPlan>,
    crossing_task: Option<JetpackCrossingPilot>,
    settling_after_interrupt: bool,
    settling_after_displacement: bool,
    crawl_started: Option<u64>,
    crawl_origin: Option<Vec2>,
    crawl_step: Option<(u64, u64, CrawlStep)>,
    claim_relocation: claim::ClaimRelocation,
    hatch: Option<hatch::HatchWork>,
    hatch_missing_since: Option<u64>,
    hatch_unsettled_since: Option<u64>,
    rejoin: Option<rejoin::GroundRejoin>,
    rejoin_target_directed: bool,
}
impl GroundNavigationTask {
    pub fn new(context: BrainReset, destination: GroundDestination) -> Self {
        Self {
            active_flight_checks: false,
            terrain_launch_forecast: None,
            terrain_launch_tick: None,
            terrain_flight_required: false,
            active_flight: None,
            launch_forecast: None,
            last_flight_check: None,
            joint_flag: false,
            powered_flag: false,
            flag_survey_tick: None,
            context,
            telemetry: GroundTelemetry {
                policy: "ground_navigation_v10",
                continuous_walk: false,
                live_claim_stopping_disabled: false,
                precise_rebuild: false,
                hatch_supported_arrival: false,
                staging_seed_tick: None,
                destination,
                goal: GroundGoal::Survey,
                reason: None,
                started_tick: None,
                last_progress_tick: 0,
                revision: None,
                target: None,
                path: Vec::new(),
                waypoint: 0,
                replans: 0,
                invalidations: 0,
                jumps: 0,
                route: None,
                crossing: None,
                jetpack_crossings: 0,
                flight_interruptions: 0,
                partial_routes: 0,
                displacements: 0,
                get_up_repositions: 0,
                start_repositions: 0,
                crawl_direction: None,
                crawl_target: None,
                claim_relocations: 0,
                claim_target: None,
                return_failure: None,
                clearance: None,
                flag_approach: None,
            },
            map: None,
            best_distance: f32::INFINITY,
            missing_since: None,
            jump_tick: None,
            was_jumping: false,
            previous_tick: None,
            previous_action: SurfaceSortieAction::default(),
            last_plan_tick: None,
            crossing_plan: None,
            crossing_task: None,
            settling_after_interrupt: false,
            settling_after_displacement: false,
            crawl_started: None,
            crawl_origin: None,
            crawl_step: None,
            claim_relocation: claim::ClaimRelocation::default(),
            hatch: None,
            hatch_missing_since: None,
            hatch_unsettled_since: None,
            rejoin: None,
            rejoin_target_directed: false,
        }
    }
    pub fn with_vehicle_forecasts(context: BrainReset, destination: GroundDestination) -> Self {
        let mut task = Self::new(context, destination);
        task.powered_flag = true;
        task.telemetry.policy = "ground_navigation_v12";
        task
    }
    pub fn telemetry(&self) -> &GroundTelemetry {
        &self.telemetry
    }
    /// Arrival can precede waypoint advancement after a displacement. Keep
    /// subsequent footing corrections aimed at the measured final node.
    pub(crate) fn retain_arrived_rebuild(&mut self) -> Option<u16> {
        if self.telemetry.goal != GroundGoal::Arrived || !self.telemetry.precise_rebuild {
            return None;
        }
        let target = self.telemetry.target?;
        let id = *self.telemetry.path.last()?;
        let node = self.map.as_ref()?.nodes.iter().find(|n| n.id == id)?;
        if node.position.distance_to(target) > 0.01 {
            return None;
        }
        self.telemetry.waypoint = self.telemetry.path.len() - 1;
        Some(id)
    }
    /// Maintain walking speed through ordinary route interiors. Endpoints,
    /// sharp turns, jumps and unsupported motion retain proportional steering.
    /// Like other control changes, this takes effect on the next uncached tick.
    pub fn set_continuous_walk(&mut self, enabled: bool) {
        self.telemetry.continuous_walk = enabled;
    }
    /// Diagnostic ablation of stopping during a supported native flag raise.
    /// Route planning, continuous walking and flight checks remain independent.
    pub fn set_live_claim_stopping(&mut self, enabled: bool) {
        self.telemetry.live_claim_stopping_disabled = !enabled;
    }
    /// Refined placement needs the measured footing itself, rather than a
    /// nearby endpoint already inside the ordinary rebuild arrival envelope.
    pub fn set_precise_rebuild(&mut self, enabled: bool) {
        self.telemetry.precise_rebuild = enabled
            && matches!(
                self.telemetry.destination,
                GroundDestination::Rebuild { .. }
            );
    }
    /// Proximity to a hatch while airborne does not identify landing ground.
    /// Keep following the measured route until actual support allows settling.
    #[cfg(feature = "terrain-recovery")]
    pub fn set_hatch_supported_arrival(&mut self, enabled: bool) {
        self.telemetry.hatch_supported_arrival = enabled;
    }
    pub fn reset(&mut self, context: BrainReset) {
        let rejoin_target_directed = self.rejoin_target_directed;
        let active_flight_checks = self.active_flight_checks;
        let continuous_walk = self.telemetry.continuous_walk;
        let live_claim_stopping_disabled = self.telemetry.live_claim_stopping_disabled;
        let precise_rebuild = self.telemetry.precise_rebuild;
        let hatch_supported_arrival = self.telemetry.hatch_supported_arrival;
        *self = if self.joint_flag {
            Self::with_flag_planning(context, None, self.powered_flag)
        } else if self.powered_flag {
            Self::with_vehicle_forecasts(context, self.telemetry.destination)
        } else {
            Self::new(context, self.telemetry.destination)
        };
        self.telemetry.continuous_walk = continuous_walk;
        self.telemetry.live_claim_stopping_disabled = live_claim_stopping_disabled;
        self.set_precise_rebuild(precise_rebuild);
        self.telemetry.hatch_supported_arrival = hatch_supported_arrival;
        self.active_flight_checks = active_flight_checks;
        self.rejoin_target_directed = rejoin_target_directed;
    }
    pub fn is_crossing(&self) -> bool {
        self.crossing_task.is_some() || self.settling_after_interrupt
    }
    /// A task for `destination` still settling from a crossing it broke off,
    /// for tests of what a recovery does partway through a crossing.
    #[cfg(test)]
    pub(crate) fn settling_from_crossing(
        context: BrainReset,
        destination: GroundDestination,
    ) -> Self {
        let mut task = Self::new(context, destination);
        task.settling_after_interrupt = true;
        task
    }
    /// Finish an active landing before following a changed objective.
    pub fn retarget(&mut self, destination: GroundDestination) {
        self.telemetry.destination = destination;
        self.telemetry.staging_seed_tick = None;
        self.telemetry.precise_rebuild = false;
        self.telemetry.flag_approach = None;
        self.joint_flag = false;
        self.flag_survey_tick = None;
        self.hatch_missing_since = None;
        self.hatch_unsettled_since = None;
        self.telemetry.return_failure = None;
        self.hatch = None;
        self.telemetry.clearance = None;
        self.claim_relocation = claim::ClaimRelocation::default();
        self.telemetry.claim_target = None;
        self.telemetry.target = None;
        self.rejoin = None;
        self.rejoin_target_directed = false;
        self.clear_route();
    }
    fn block(&mut self, reason: &'static str) {
        self.telemetry.goal = GroundGoal::Blocked;
        self.telemetry.reason = Some(reason);
    }
    fn clear_route(&mut self) {
        self.telemetry.path.clear();
        self.telemetry.waypoint = 0;
        self.best_distance = f32::INFINITY;
        self.last_plan_tick = None;
        self.crossing_plan = None;
    }
    pub fn step(&mut self, o: &RecoveryTaskObservationV1) -> SurfaceSortieAction {
        let p = &o.flight.pilot;
        if let Some(forecast) = o
            .jetpack
            .as_ref()
            .and_then(|j| j.terrain_flight.as_ref())
            .and_then(|s| s.forecast)
            && o.ground
                .as_ref()
                .is_some_and(|map| forecast.valid_for(map, p.tick))
        {
            self.terrain_launch_forecast = Some(forecast);
        }
        if self.active_flight_checks
            && let Some(forecast) = o.jetpack.as_ref().and_then(|j| j.vehicle_forecast)
            && forecast.valid_at(p.tick)
        {
            self.launch_forecast = Some(forecast);
        }
        if o.version != 1
            || o.flight.version != 2
            || o.flight.flight.version != 1
            || p.version != 1
            || p.owner != self.context.actor
        {
            self.block("ground observation identity/version mismatch");
            return SurfaceSortieAction::default();
        }
        if self.previous_tick == Some(p.tick) {
            return self.previous_action;
        }
        if self.previous_tick.is_some_and(|tick| p.tick < tick) {
            self.block("ground observation tick moved backwards");
            return SurfaceSortieAction::default();
        }
        let action = self.choose(o);
        self.was_jumping = action.primary_held;
        self.previous_tick = Some(p.tick);
        self.previous_action = action;
        action
    }
    fn choose(&mut self, o: &RecoveryTaskObservationV1) -> SurfaceSortieAction {
        let p = &o.flight.pilot;
        let mut action = SurfaceSortieAction::default();
        if self.telemetry.goal == GroundGoal::Blocked || !p.controls_armed {
            return action;
        }
        let start = *self.telemetry.started_tick.get_or_insert(p.tick);
        if p.location != PilotLocation::OnFoot {
            return action;
        }
        let Some(actor) = p.actor else {
            self.block("spaceling unavailable");
            return action;
        };
        if !p.queries_ready {
            self.crawl_step = None;
            self.telemetry.goal = GroundGoal::Survey;
            if p.tick.saturating_sub(start) > 90 * 60 {
                self.block("ground traversal exceeded ninety seconds");
            }
            return action;
        }
        if self.crawl_started.is_some() && !p.balanced && p.supported_planet != Some(p.planet.index)
        {
            self.crawl_step = None;
            self.telemetry.crawl_target = None;
            self.telemetry.goal = GroundGoal::Settle;
            if self
                .crawl_started
                .is_some_and(|since| p.tick - since > 8 * 60)
            {
                self.block("unable to crawl clear for standing");
            }
            return action;
        }
        if self.is_crossing() {
            if p.tick.saturating_sub(start) > 90 * 60 {
                self.block("ground traversal exceeded ninety seconds");
                return action;
            }
            if self.crossing_task.is_some() {
                return self.follow_crossing(o);
            }
            if p.supported_planet != Some(p.planet.index) {
                self.telemetry.goal = GroundGoal::Settle;
                return action;
            }
            self.settling_after_interrupt = false;
            self.telemetry.last_progress_tick = p.tick;
        }
        if self.telemetry.destination == GroundDestination::Hatch
            && p.landing.phase == LandingPhase::Landed
            && p.landing.supported_feet == 2
            && p.landing
                .planet
                .is_some_and(|planet| planet != p.planet.index)
        {
            // A ground route stays on the actor's retained planet. Finish any
            // active flight above, then wait for real contact before handoff.
            self.telemetry.target = None;
            self.clear_route();
            if p.supported_planet == Some(p.planet.index) {
                self.telemetry.return_failure = Some(ShipReturnFailure::OtherPlanet);
                self.block("assigned ship is landed on another planet");
            } else if p.tick.saturating_sub(start) > 90 * 60 {
                self.block("ground traversal exceeded ninety seconds");
            } else {
                self.telemetry.goal = GroundGoal::Settle;
            }
            return action;
        }
        if self.telemetry.destination == GroundDestination::Hatch
            && p.boarding_hatches.iter().any(Option::is_some)
        {
            self.hatch_missing_since = None;
        }
        let mut target = match self.telemetry.destination {
            GroundDestination::Flag => p
                .planet
                .claim
                .as_ref()
                .filter(|c| c.owner != Some(p.owner))
                .and_then(|c| c.flag)
                .map(|flag| flag.position),
            GroundDestination::Hatch => {
                // Keep a selected entrance while following its route. If it is
                // lost, the next plan searches both remaining entrances again.
                let retained = self
                    .telemetry
                    .target
                    .filter(|_| !self.telemetry.path.is_empty())
                    .map(|t| p.planet.motion.position + t.rotate_radians(p.planet.motion.angle))
                    .and_then(|t| {
                        p.nearest_boarding_hatch(t)
                            .filter(|h| h.distance_to(t) <= 0.5)
                    });
                retained.or_else(|| p.nearest_boarding_hatch(actor.position))
            }
            GroundDestination::Rebuild { planet, position } => {
                if planet != p.planet.index {
                    self.block("rebuild footing is on another planet");
                    return action;
                }
                Some(p.planet.motion.position + position.rotate_radians(p.planet.motion.angle))
            }
        };
        let local =
            |point: Vec2| (point - p.planet.motion.position).rotate_radians(-p.planet.motion.angle);
        let mut target_local = target.map(local);
        let foot = local(actor.position - p.actor_up * HALF_HEIGHT);
        if let Some(map) = &self.map
            && !self.telemetry.path.is_empty()
            && self
                .telemetry
                .path
                .iter()
                .skip(self.telemetry.waypoint.saturating_sub(1))
                .filter_map(|id| map.nodes.iter().find(|n| n.id == *id))
                .map(|n| foot.distance_to(n.position))
                .min_by(f32::total_cmp)
                .is_some_and(|distance| distance > 6.0)
        {
            // A collision can throw the actor far beyond an ordinary jump.
            // Let actual contacts settle it, then plan from its new footing.
            self.telemetry.displacements += 1;
            self.telemetry.invalidations += 1;
            self.clear_route();
            self.map = None;
            self.settling_after_displacement = true;
        }
        if self.settling_after_displacement {
            if p.tick.saturating_sub(start) > 90 * 60 {
                self.block("ground traversal exceeded ninety seconds");
                return action;
            }
            if p.supported_planet != Some(p.planet.index) {
                self.telemetry.goal = GroundGoal::Settle;
                return action;
            }
            self.settling_after_displacement = false;
            self.telemetry.last_progress_tick = p.tick;
        }
        if !p.balanced && p.supported_planet == Some(p.planet.index) {
            // A knockdown opens the hand. Reassess both doors and what
            // is still reachable from the place where we get back up.
            self.hatch = None;
            self.telemetry.clearance = None;
            if p.tick.saturating_sub(start) > 90 * 60 {
                self.block("ground traversal exceeded ninety seconds");
                return action;
            }
            return self.recover_posture(o, target_local);
        }
        if p.balanced
            && (matches!(self.telemetry.goal, GroundGoal::GetUp | GroundGoal::Crawl)
                || self.crawl_started.is_some())
        {
            self.telemetry.last_progress_tick = p.tick;
            self.best_distance = f32::INFINITY;
            if self.crawl_started.take().is_some() {
                self.clear_route();
                self.map = None;
            }
            self.crawl_origin = None;
            self.crawl_step = None;
            self.telemetry.crawl_direction = None;
            self.telemetry.crawl_target = None;
        }
        if self.telemetry.destination == GroundDestination::Hatch
            && let Some(action) = self.clear_hatch(p, actor.position)
        {
            return action;
        }
        if !self.update_map(o) {
            return action;
        }
        let planned_target = if self.joint_flag {
            if p.tick.saturating_sub(start) > 90 * 60 {
                self.block("ground traversal exceeded ninety seconds");
                return action;
            }
            let Some(target) = self.planned_flag_target(o, foot) else {
                return action;
            };
            target
        } else {
            None
        };
        if let Some(planned) = planned_target {
            target = Some(planned);
            target_local = target.map(local);
        } else if self.telemetry.destination == GroundDestination::Flag {
            let Some(chosen) = self.claim_target(o, target, foot) else {
                return action;
            };
            target = chosen;
            target_local = target.map(local);
        }
        if self
            .telemetry
            .target
            .zip(target_local)
            .is_some_and(|(a, b)| a.distance_to(b) > 0.5)
            || self.telemetry.target.is_some() != target_local.is_some()
        {
            self.clear_route();
            self.missing_since = None;
            self.telemetry.last_progress_tick = p.tick;
            self.telemetry.target = target_local;
        }
        let Some(target) = target else {
            self.telemetry.goal = if self.telemetry.destination == GroundDestination::Flag {
                GroundGoal::Arrived
            } else if self.telemetry.destination == GroundDestination::Hatch {
                GroundGoal::WaitForShip
            } else {
                GroundGoal::Survey
            };
            if self.telemetry.destination == GroundDestination::Flag
                && p.balanced
                && p.supported_planet == Some(p.planet.index)
                && p.planet.claim.as_ref().is_some_and(|c| {
                    c.owner != Some(p.owner)
                        && c.status
                            != scenario_spacewars::surface_sortie::PlanetClaimStatus::ApproachFlag
                })
            {
                action.claim_held = true;
            }
            if self.telemetry.destination == GroundDestination::Hatch {
                let since = *self.hatch_missing_since.get_or_insert(p.tick);
                if p.tick - since > 15 * 60 {
                    self.telemetry.return_failure = Some(ShipReturnFailure::NoGroundedHatch);
                    self.block("assigned ship has no grounded hatch");
                } else if p.tick.saturating_sub(start) > 90 * 60 {
                    self.block("ground traversal exceeded ninety seconds");
                }
            }
            return action;
        };
        let range = match self.telemetry.destination {
            GroundDestination::Flag
                if planned_target.is_some() || self.telemetry.claim_target.is_some() =>
            {
                0.45
            }
            GroundDestination::Flag => p.planet.claim.as_ref().map_or(2.8, |claim| {
                if claim.claimant == Some(p.owner)
                    && matches!(
                        claim.status,
                        scenario_spacewars::surface_sortie::PlanetClaimStatus::Lowering
                            | scenario_spacewars::surface_sortie::PlanetClaimStatus::Raising
                            | scenario_spacewars::surface_sortie::PlanetClaimStatus::OpposingSurfaceForces
                            | scenario_spacewars::surface_sortie::PlanetClaimStatus::Contested
                    )
                {
                    claim.flag_interaction_range
                } else {
                    claim.flag_interaction_range - 0.2
                }
            }),
            GroundDestination::Hatch => HATCH_APPROACH_RANGE,
            GroundDestination::Rebuild { .. } => 1.4,
        };
        if self.telemetry.destination == GroundDestination::Hatch {
            if p.transfer != TransferResult::ShipNotSettled {
                self.hatch_unsettled_since = None;
            } else if actor.position.distance_to(target) < range
                && p.supported_planet == Some(p.planet.index)
            {
                self.hatch_unsettled_since.get_or_insert(p.tick);
            }
            if self
                .hatch_unsettled_since
                .is_some_and(|since| p.tick.saturating_sub(since) > 15 * 60)
            {
                self.telemetry.return_failure = Some(ShipReturnFailure::UnsettledShip);
                self.block("assigned ship did not settle at the hatch");
                return action;
            }
        }
        let arrived = if self.telemetry.precise_rebuild {
            foot.distance_to(local(target)) < 0.12
        } else {
            actor.position.distance_to(target) < range
        };
        let arrived = arrived
            && (self.telemetry.destination != GroundDestination::Hatch
                || p.transfer_tank.is_none())
            && (!self.telemetry.hatch_supported_arrival
                || self.telemetry.destination != GroundDestination::Hatch
                || p.supported_planet == Some(p.planet.index)
                || p.ship_transfer_ready());
        if arrived {
            self.telemetry.goal = if self.telemetry.claim_target.is_some() {
                GroundGoal::Settle
            } else if self.telemetry.destination == GroundDestination::Hatch
                && p.transfer == TransferResult::ShipNotSettled
            {
                // Reaching the hatch is progress once; waiting beside an
                // unboardable ship must not continually renew the host budget.
                GroundGoal::WaitForShip
            } else if p.supported_planet == Some(p.planet.index) {
                self.telemetry.last_progress_tick = p.tick;
                GroundGoal::Arrived
            } else {
                // Brief contact loss at the destination needs a quiet landing.
                // Resuming an old jump edge here repeatedly interrupts claims.
                GroundGoal::Settle
            };
            if self.telemetry.destination == GroundDestination::Flag
                && matches!(
                    self.telemetry.goal,
                    GroundGoal::Arrived | GroundGoal::Settle
                )
                && p.balanced
                && p.supported_planet == Some(p.planet.index)
                && p.planet.claim.as_ref().is_some_and(|c| {
                    c.owner != Some(p.owner)
                        && c.status
                            != scenario_spacewars::surface_sortie::PlanetClaimStatus::ApproachFlag
                })
            {
                action.claim_held = true;
            }
            if p.tick.saturating_sub(start) > 90 * 60 && self.telemetry.goal != GroundGoal::Arrived
            {
                self.block("ground traversal exceeded ninety seconds");
            }
            return action;
        }
        if p.tick.saturating_sub(start) > 90 * 60 {
            self.block("ground traversal exceeded ninety seconds");
            return action;
        }
        let Some(map) = &self.map else {
            self.telemetry.goal = GroundGoal::Survey;
            return action;
        };
        if self.telemetry.path.is_empty() {
            self.telemetry.goal = GroundGoal::Survey;
            if self.rejoin.is_some() && self.last_plan_tick == Some(map.tick) {
                return self.rejoin_ground(o);
            }
            if o.jetpack.as_ref().is_some_and(|pack| !pack.surveyed) {
                // Compare walking and powered routes from the same completed
                // survey, including immediately after a landing or interruption.
                return action;
            }
            if self.last_plan_tick == Some(map.tick) {
                return action;
            }
            self.last_plan_tick = Some(map.tick);
            self.telemetry.replans += 1;
            let (route, crossing, selected_target) =
                self.route_with_jetpack(map, foot, target_local.unwrap(), range, o);
            self.telemetry.target = Some(selected_target);
            self.crossing_plan = crossing;
            self.terrain_flight_required = crossing.is_some_and(|plan| {
                o.jetpack
                    .as_ref()
                    .and_then(|j| j.terrain_flight.as_ref())
                    .and_then(|s| s.forecast)
                    .is_some_and(|f| {
                        plan.same_corridor(&f.plan) || plan.same_corridor(&f.plan.reversed())
                    })
            });
            self.telemetry.route = Some(route.diagnostics.clone());
            if !route.path.is_empty() {
                self.rejoin = None;
                self.telemetry.partial_routes += u32::from(route.diagnostics.partial);
                self.telemetry.path = route.path;
                self.telemetry.waypoint = 0;
                self.telemetry.last_progress_tick = p.tick;
                self.missing_since = None;
            } else {
                if route.diagnostics.failure == Some(scenario_spacewars::surface_sortie::ground_navigation::GroundRouteFailure::NoStartFooting)
                    && route.diagnostics.start_distance.is_some_and(|distance| distance <= 8.0)
                    && p.balanced && p.supported_planet == Some(p.planet.index)
                    && (self.rejoin.is_some() || o.posture.as_ref().is_some_and(|posture| !posture.standing_clear))
                {
                    let node = map.nodes.iter().find(|n| Some(n.id) == route.diagnostics.start_node).unwrap();
                    if self.rejoin.is_none() {
                        self.rejoin = Some(rejoin::GroundRejoin::new(p.tick, local(actor.position), node.position));
                        self.telemetry.start_repositions += 1;
                    }
                    return self.rejoin_ground(o);
                }
                self.rejoin = None;
                let since = *self.missing_since.get_or_insert(p.tick);
                self.telemetry.goal = GroundGoal::Survey;
                if p.tick - since > 5 * 60 {
                    self.block(if o.jetpack.is_some() {
                        "no measured walk/jump/jetpack route to destination"
                    } else {
                        "no measured walk/jump route to destination"
                    });
                }
                return action;
            }
        }
        let index = self.telemetry.waypoint;
        if let Some(plan) = &self.crossing_plan
            && index + 1 == self.telemetry.path.len()
            && foot.distance_to(plan.start) < 1.5
            && p.supported_planet == Some(p.planet.index)
            && p.balanced
        {
            self.crossing_task = Some(JetpackCrossingPilot::traversal(self.context, *plan));
            self.terrain_launch_tick = None;
            self.active_flight = None;
            self.last_flight_check = None;
            return self.follow_crossing(o);
        }
        let node_id = self.telemetry.path[index];
        let Some(node) = map.nodes.iter().find(|n| n.id == node_id) else {
            self.clear_route();
            return action;
        };
        let next = p.planet.motion.position + node.position.rotate_radians(p.planet.motion.angle);
        let right = Vec2::new(p.actor_up.y, -p.actor_up.x);
        let error = (next - actor.position).dot(right);
        let distance = foot.distance_to(node.position);
        if distance < 0.85
            && p.supported_planet == Some(p.planet.index)
            && index + 1 == self.telemetry.path.len()
            && self.crossing_plan.is_none()
            && self.telemetry.route.as_ref().is_some_and(|r| r.partial)
        {
            self.clear_route();
            self.telemetry.goal = GroundGoal::Survey;
            return action;
        }
        if distance < 0.85
            && p.supported_planet == Some(p.planet.index)
            && index + 1 < self.telemetry.path.len()
        {
            self.telemetry.waypoint += 1;
            self.best_distance = f32::INFINITY;
            self.telemetry.last_progress_tick = p.tick;
            return action;
        }
        if distance < self.best_distance - 0.2 {
            self.best_distance = distance;
            self.telemetry.last_progress_tick = p.tick;
        }
        if p.tick.saturating_sub(self.telemetry.last_progress_tick) > 8 * 60 {
            self.block("spaceling stopped making progress on ground route");
            return action;
        }
        let jump_edge = index > 0
            && map.edges.iter().any(|e| {
                e.from == self.telemetry.path[index - 1]
                    && e.to == node_id
                    && e.kind == GroundEdgeKind::Jump
            });
        let stuck = p.tick.saturating_sub(self.telemetry.last_progress_tick) > 45;
        // A step almost directly above the actor has little horizontal error.
        // It still needs a physical jump after ordinary walking stops advancing.
        let overhead_step = stuck && (next - actor.position).dot(p.actor_up) > 0.2;
        action.horizontal = (error * 1.8 / 5.0).clamp(-1.0, 1.0);
        // Interior samples mark continued walking, not separate stopping
        // points. Keep the measured route and its ordinary waypoint checks;
        // only remove their repeated proportional slowdown on forward legs.
        if self.telemetry.continuous_walk
            && p.supported_planet == Some(p.planet.index)
            && p.balanced
            && error.abs() > 0.25
            && index > 0
            && index + 1 < self.telemetry.path.len()
            && self.telemetry.path[index - 1..=index + 1]
                .windows(2)
                .all(|pair| {
                    map.edges.iter().any(|edge| {
                        edge.from == pair[0]
                            && edge.to == pair[1]
                            && edge.kind == GroundEdgeKind::Walk
                    })
                })
            && let Some(previous) = map
                .nodes
                .iter()
                .find(|n| n.id == self.telemetry.path[index - 1])
            && let Some(following) = map
                .nodes
                .iter()
                .find(|n| n.id == self.telemetry.path[index + 1])
        {
            let incoming = node.position - previous.position;
            let outgoing = following.position - node.position;
            let local_right = right.rotate_radians(-p.planet.motion.angle);
            if incoming.dot(outgoing) > 0.0
                && incoming.dot(local_right) * error > 0.0
                && outgoing.dot(local_right) * error > 0.0
            {
                action.horizontal = error.signum();
            }
        }
        self.telemetry.goal = if p.supported_planet.is_some() {
            GroundGoal::Walk
        } else {
            GroundGoal::Jump
        };
        let wants_jump = p.supported_planet == Some(p.planet.index)
            && (jump_edge && error.abs() > 0.9 || stuck)
            && (error.abs() > 0.25 || overhead_step)
            && !self.was_jumping;
        if wants_jump && p.actor_energy < engine_rapier::spaceling::JUMP_FULL_ENERGY {
            // Catch breath while grounded so the next jump launches at full
            // strength instead of chaining nerfed hops while walking.
            action.horizontal = 0.0;
            self.telemetry.goal = GroundGoal::Recharge;
        } else if wants_jump && self.jump_tick.is_none_or(|t| p.tick - t > 36) {
            action.primary_held = true;
            self.jump_tick = Some(p.tick);
            self.telemetry.jumps += 1;
            self.telemetry.goal = GroundGoal::Jump;
        } else if self.was_jumping
            && self
                .jump_tick
                .is_some_and(|t| p.tick > t && p.tick - t < 30)
            && actor.velocity.dot(p.actor_up) > 0.0
            && o.jetpack.as_ref().is_none_or(|j| !j.burning)
        {
            // Hold Jump through ascent so ordinary ground hops reach full height;
            // when a jetpack is equipped, release as soon as lift engages so
            // ground traversal conserves fuel.
            action.primary_held = true;
        }
        action
    }
    fn update_map(&mut self, o: &RecoveryTaskObservationV1) -> bool {
        let p = &o.flight.pilot;
        if self
            .map
            .as_ref()
            .is_some_and(|m| m.planet != p.planet.index || m.revision != p.planet.revision)
        {
            if self
                .map
                .as_ref()
                .is_some_and(|m| m.planet != p.planet.index)
            {
                self.rejoin = None;
            }
            self.telemetry.invalidations += 1;
            self.clear_route();
            self.map = None;
        }
        if let Some(map) = &o.ground {
            if map.version != 1
                || map.actor != p.owner
                || map.planet != p.planet.index
                || map.revision != p.planet.revision
                || map.nodes.len() > GROUND_SAMPLES
                || map.edges.len() > GROUND_SAMPLES * GROUND_NEIGHBOR_SPAN * 2
            {
                self.block("ground map identity/version or bounds mismatch");
                return false;
            }
            let mut ids = [false; GROUND_SAMPLES];
            let invalid_nodes = map.nodes.iter().any(|n| {
                let id = usize::from(n.id);
                if id >= GROUND_SAMPLES
                    || ids[id]
                    || !n.position.x.is_finite()
                    || !n.position.y.is_finite()
                    || !n.normal.x.is_finite()
                    || !n.normal.y.is_finite()
                {
                    return true;
                }
                ids[id] = true;
                false
            });
            if map.tick != p.tick
                || invalid_nodes
                || map.edges.iter().any(|e| {
                    usize::from(e.from) >= GROUND_SAMPLES
                        || usize::from(e.to) >= GROUND_SAMPLES
                        || !ids[usize::from(e.from)]
                        || !ids[usize::from(e.to)]
                        || !e.length.is_finite()
                        || e.length <= 0.0
                        || e.kind == GroundEdgeKind::Jetpack
                })
            {
                self.block("invalid ground map geometry");
                return false;
            }
            if self
                .telemetry
                .path
                .windows(2)
                .skip(self.telemetry.waypoint.saturating_sub(1))
                .any(|pair| {
                    !map.edges
                        .iter()
                        .any(|e| e.from == pair[0] && e.to == pair[1])
                })
            {
                self.telemetry.invalidations += 1;
                self.clear_route();
            }
            self.map = Some(map.clone());
            self.telemetry.revision = Some(map.revision);
        }
        true
    }
}
