//! A world-level coordinator around the existing physical surface tasks.
use crate::{
    BrainReset,
    combat_pilot::{CombatIntent, CombatPilotTelemetry, RulePilotV4},
    defended,
    flight_pilot::FlightIntent,
    recovery_task::{RecoverShipTask, RecoveryTelemetry, TaskStatus},
    shortest_heading_error,
    tactical_capture::{CaptureTelemetry, TacticalCapturePilot},
};
use engine_core::Vec2;
use scenario_spacewars::{
    MAX_SPACEWARS_SEATS, PlayerId, ShipForm,
    surface_sortie::{
        PilotLocation, SurfaceSortieAction,
        landing_objective::ObjectivePlanning,
        mission::{LandingSurveyStamp, MissionObservationV1, MissionSensorRequest},
        pilot::{LANDING_SITE_COUNT, LandingSiteId, LandingSiteQuery, PilotPlanetObservation},
    },
};
use serde::Serialize;

mod tank_trip;

#[path = "mission_acquisition_defense.rs"]
mod acquisition_defense;
#[path = "mission_capture_escape.rs"]
mod capture_escape;
pub use acquisition_defense::{
    ACQUISITION_CLEARANCE_PROFILE, ACQUISITION_DEFENSE_PROFILE, AcquisitionClearance,
    AcquisitionClearanceCheck, AcquisitionDefense, AcquisitionDefenseAttempt,
};
#[path = "mission_escape_travel.rs"]
mod escape_travel;
pub use escape_travel::{ESCAPE_TRAVEL_PROFILE, EscapeTravel, EscapeTravelAttempt};
#[path = "mission_transfer_approach.rs"]
mod transfer_approach;
pub use transfer_approach::{
    LearnedEntries, TRANSFER_APPROACH_PROFILE, TransferApproach, TransferApproachSample,
};
#[path = "mission_transfer_speed.rs"]
mod transfer_speed;
pub use transfer_speed::{
    TRANSFER_SPEED_PROFILE, TransferSpeed, TransferSpeedLimit, TransferSpeedSample,
};
#[path = "mission_pursuit_health.rs"]
mod pursuit_health;
pub use capture_escape::{CAPTURE_ESCAPE_PROFILE, CaptureEscape, CaptureEscapeAttempt};
pub use pursuit_health::{
    PURSUIT_HEALTH_PROFILE, PursuitHealthCheck, PursuitHealthDecision, PursuitHealthTelemetry,
};
#[path = "mission_pursuit_climb_laser.rs"]
mod pursuit_climb_laser;
pub use pursuit_climb_laser::{
    PURSUIT_CLIMB_LASER_PROFILE, PursuitClimbLaserCheck, PursuitClimbLaserDecision,
    PursuitClimbLaserSource, PursuitClimbLaserTelemetry,
};

#[path = "mission_destination.rs"]
mod destination;
pub use destination::{DestinationPlanningTelemetry, DestinationProbeResult, DestinationSwitch};
#[path = "mission_landing_handoff.rs"]
mod landing_handoff;
pub use landing_handoff::LandingHandoff;

#[path = "mission_destination_retry.rs"]
mod destination_retry;
pub use destination_retry::{
    DESTINATION_RETRY_PROFILE, DestinationFailure, DestinationFailureContext,
    DestinationFailureKind, DestinationRetryAdmission, DestinationRetryDecision,
    DestinationRetryTelemetry, DestinationSelectionPath,
};

#[path = "mission_transfer_forecast.rs"]
mod transfer_forecast;
pub use transfer_forecast::{
    TransferForecastEnd, TransferForecastJob, TransferForecastReport, TransferScanClock,
};

#[path = "mission_transfer_queue.rs"]
mod transfer_queue;
pub use transfer_queue::{
    ArrivalSurveyPlan, TransferForecastQueue, TransferForecastState, TransferQueuePhase,
};

#[path = "mission_transfer_comparison.rs"]
mod transfer_comparison;
pub use transfer_comparison::{TransferComparisonJob, TransferComparisonReport};
#[path = "mission_arrival_local.rs"]
mod arrival_local;
#[path = "mission_arrival_preference.rs"]
mod arrival_preference;
#[path = "mission_first_scan_success.rs"]
mod first_scan_success;
#[path = "mission_remote_arrival.rs"]
mod remote_arrival;
pub use arrival_local::{ArrivalLocalReference, ArrivalLocalReport};
pub use arrival_preference::{
    ArrivalPreferenceReport, ArrivalSiteAssessment, ArrivalSitePreference,
};
pub use first_scan_success::{FirstScanSuccessReference, FirstScanSuccessReport};
pub use remote_arrival::{
    RemoteArrivalDirection, RemoteArrivalFrame, RemoteArrivalScreen, RemoteArrivalSite,
};
#[path = "mission_remote_surveys.rs"]
mod remote_surveys;
pub use remote_surveys::{RemoteSurveyMemory, RemoteSurveySnapshot};
pub type TransferComparisonQueue = TransferForecastQueue<TransferComparisonJob>;

#[path = "mission_assault.rs"]
mod assault;
pub use assault::Assault;
#[path = "mission_raid.rs"]
mod raid;
pub use raid::{OrbitalRaid, RaidTargetKind};
#[path = "mission_repair.rs"]
mod repair;
pub use repair::FieldRepairSortie;
#[path = "mission_colonize.rs"]
mod colonize;
pub use colonize::ColonizeSortie;
#[path = "mission_defended_recovery.rs"]
mod defended_recovery;
#[path = "mission_disengagement.rs"]
mod disengagement;
#[path = "mission_keep_out.rs"]
mod keep_out;
#[path = "mission_pod_survival.rs"]
mod pod_survival;
#[path = "mission_ship_orders.rs"]
mod ship_orders;
pub use disengagement::{
    ContinuationReport, DisengagementAttempt, MissionDisengagement, Successor, SuccessorComparison,
    SuccessorComparisonJob, SuccessorContinuation,
};

pub const MISSION_POLICY: &str = "material_mission_v9";
const PURSUIT_BUDGET_TICKS: u64 = 30 * 60;
const PURSUIT_RETRY_TICKS: u64 = 12 * 60;
const PURSUIT_LOST_SIGHT_TICKS: u64 = 6 * 60;
const PURSUIT_CLIMB_CLEARANCE: f32 = 140.0;
/// How far above the altitude that releases a climb its leg's goal lies,
/// so the learned host is still climbing when the pilot takes the ship on.
const CLIMB_GOAL_MARGIN: f32 = 60.0;
/// How far above the launch band a learned host's pursuit climb holds
/// against the opponent's range, so its leg clears the band's edge.
const PURSUIT_CLIMB_EDGE_HOLD: f32 = 20.0;
pub const HUNT_CLEARANCE_HANDOFF_PROFILE: &str = "material_hunt_clearance_handoff_v1";

#[cfg(test)]
#[path = "mission_defended_tests.rs"]
mod defended_tests;
#[cfg(test)]
#[path = "mission_hunt_clearance_tests.rs"]
mod hunt_clearance_tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MissionGoal {
    Select,
    Launch,
    Transfer,
    Capture,
    Recover,
    Patrol,
    Hunt,
    Disengage,
    Watch,
    AvoidSun,
    Blocked,
    Assault,
    Raid,
    Repair,
    Colonize,
    TankTrip,
}

impl MissionGoal {
    pub fn label(self) -> &'static str {
        match self {
            Self::Select => "choosing a planet",
            Self::Launch => "climbing for transfer",
            Self::Transfer => "travelling to planet",
            Self::Capture => "landing and capture",
            Self::Recover => "recovering ship",
            Self::Patrol => "waiting to resume capture",
            Self::Hunt => "hunting opponent",
            Self::Disengage => "breaking contact before landing",
            Self::Watch => "following opponent / awaiting ship",
            Self::AvoidSun => "escaping solar heat",
            Self::Blocked => "mission blocked",
            Self::Assault => "attacking a planet's defender",
            Self::Raid => "raiding rival launch site",
            Self::Repair => "returning to field foundry for repair",
            Self::Colonize => "colonizing planet with forward foundry",
            Self::TankTrip => "visiting a friendly tank",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MissionEvent {
    pub tick: u64,
    pub planet: Option<usize>,
    pub kind: &'static str,
    pub reason: Option<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MissionTelemetry {
    pub policy: &'static str,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub powered_capture: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub live_claim_stopping_disabled: bool,
    pub goal: MissionGoal,
    pub goal_since: u64,
    pub target: Option<usize>,
    pub completed_sorties: u32,
    pub completed_recoveries: u32,
    pub replans: u32,
    pub frame_changes: u32,
    pub reason: Option<&'static str>,
    pub events: Vec<MissionEvent>,
    pub capture: Option<CaptureTelemetry>,
    pub recovery: Option<RecoveryTelemetry>,
    pub avoidance: Option<MissionAvoidance>,
    pub opponent: Option<PlayerId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rival: Option<PlayerId>,
    pub combat: Option<CombatPilotTelemetry>,
    pub pursuit: Option<MissionPursuit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hunt_clearance_handoff: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pursuit_health: Option<PursuitHealthTelemetry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pursuit_climb_laser: Option<PursuitClimbLaserTelemetry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disengagement: Option<MissionDisengagement>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub destination_planning: Option<DestinationPlanningTelemetry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub destination_retry: Option<DestinationRetryTelemetry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capture_escape: Option<CaptureEscape>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub acquisition_defense: Option<AcquisitionDefense>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub acquisition_clearance: Option<AcquisitionClearance>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub escape_travel: Option<EscapeTravel>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transfer_approach: Option<TransferApproach>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transfer_speed: Option<TransferSpeed>,
    /// The flight stack a host flies the transfer legs with.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub learned_transfer: Option<&'static str>,
    /// The entries the host was given for the legs, by tick.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub learned_entries: Option<LearnedEntries>,
    /// The attack under way on a planet's defending tanks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assault: Option<Assault>,
    /// The orbital raid under way against a rival Planetary Start launch site.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub raid: Option<OrbitalRaid>,
    /// The field-repair retreat under way toward a friendly anchored Field Foundry.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repair: Option<FieldRepairSortie>,
    /// The forward-outpost colonization sortie under way toward a claimed planet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub colonize: Option<ColonizeSortie>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct MissionPursuit {
    pub started_tick: u64,
    pub last_visible_tick: u64,
    pub reason: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MissionObstacleId {
    Planet(usize),
    Sun,
    /// The reach of a tank that opposes the seat.
    Tank(scenario_spacewars::tanks::TankId),
    /// The anti-air flak reach of a hostile Planetary Start defense turret.
    Turret(PlayerId),
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct MissionAvoidance {
    pub obstacle: MissionObstacleId,
    pub waypoint: Vec2,
}

/// What a published leg flies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LegKind {
    /// The destination's entry point.
    Transfer,
    /// A point up the ship's radial, above the launch band or the pursuit
    /// climb's clearance.
    Climb,
}

/// A leg of the mission's flight for a learned flight host: the goal in the
/// world this tick and the identity the host starts an attempt on. Published
/// only while the pilot's priorities leave the ship to the transfer or the
/// climb; the handoff, a recovery, a pursuit, a solar escape or leaving a
/// tank's reach withdraws it, and a transfer's while its line to the entry
/// passes a tank's reach.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct FlightLeg {
    pub kind: LegKind,
    pub tick: u64,
    /// The tick the leg began: the destination's selection for a transfer,
    /// the climb's first tick for a climb. A new one is a new leg.
    pub started_tick: u64,
    /// The planet whose frame the goal rests in: a transfer's destination,
    /// the planet a climb leaves.
    pub target: usize,
    pub goal: Vec2,
    pub goal_velocity: Vec2,
    /// From the ship to the goal.
    pub distance: f32,
}

/// A climb leg under way, for the leg's identity: the planet it leaves,
/// the altitude that releases it and its first tick. The goal itself is
/// found again every tick.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Climb {
    planet: usize,
    release_altitude: f32,
    started_tick: u64,
    last_tick: u64,
}

#[derive(Debug, Clone)]
pub struct MaterialMissionPilot {
    tank_trip: Option<tank_trip::TankTrip>,
    active_flight_checks: bool,
    policy: crate::mission_policy::MissionPolicy,
    context: BrainReset,
    telemetry: MissionTelemetry,
    capture: Option<TacticalCapturePilot>,
    recovery: Option<RecoverShipTask>,
    #[cfg(feature = "terrain-recovery")]
    terrain_recovery: bool,
    #[cfg(feature = "terrain-recovery")]
    native_rebuild_refinement: bool,
    #[cfg(feature = "terrain-recovery")]
    hatch_supported_arrival: bool,
    patrol: RulePilotV4,
    deferred: Vec<(usize, u64)>,
    selected_tick: u64,
    best_distance: f32,
    progress_tick: u64,
    seen_losses: u64,
    last_frame: Option<usize>,
    pwm: f32,
    escaping_sun: bool,
    pursuit_climb: Option<usize>,
    departure_obstacle: Option<usize>,
    solar_detour: Option<(usize, f32)>,
    previous_tick: Option<u64>,
    previous_intent: CombatIntent,
    next_pursuit_tick: u64,
    last_survey: Option<LandingSurveyStamp>,
    pub(crate) bounded_acquisition: bool,
    pub(crate) cover_retry_cooldown: bool,
    pub(crate) cover_response: bool,
    pub(crate) initial_cover: bool,
    pub(crate) actual_route_recovery: bool,
    destination_switched: bool,
    landing_reference: Option<crate::mission_evaluation::CostedLandingReference>,
    learned_transfer: bool,
    leg: Option<FlightLeg>,
    ship_orders: Option<scenario_spacewars::surface_sortie::ship_episode::ShipOrders>,
    climb: Option<Climb>,
    learned_bearing: Option<transfer_approach::LearnedBearing>,
    pod_departure: Option<defended_recovery::PodDeparture>,
    pod_departure_retry_tick: u64,
    /// The first tick after an attack given up for a cause that the pilot
    /// may start another.
    next_assault_tick: u64,
    /// The first tick after a raid given up or completed that the pilot may
    /// start another orbital raid.
    next_raid_tick: u64,
    /// Completed raid attempts and per-target-seat next eligible raid ticks so
    /// orbital bots fly decisive opening rush strikes, then pivot into planet
    /// capture and match closure instead of looping on one launch pad forever.
    raid_site_attempts: [u8; MAX_SPACEWARS_SEATS],
    raid_site_next_tick: [u64; MAX_SPACEWARS_SEATS],
    /// The first tick after a field-repair sortie aborted that the pilot may
    /// start another repair retreat.
    next_repair_tick: u64,
    /// The first tick after an aborted forward-outpost colonization sortie
    /// that the pilot may start another colonization attempt.
    next_colonize_tick: u64,
    /// The tank whose reach the ship is leaving, if any.
    leaving: Option<keep_out::Leaving>,
    /// The hostile defense turret whose anti-air reach the ship is leaving.
    leaving_turret: Option<PlayerId>,
    /// The tick combat was last held back from the opponent, because the
    /// line to it passed a tank's reach.
    combat_withheld: Option<u64>,
    /// When the launch that climbed out of a gap, as a launch does beside a
    /// tank, began, so that it goes on doing so for the rest of that launch.
    gap_launch: Option<u64>,
    pod_survival: pod_survival::PodSurvival,
    multi_seat: crate::multi_seat::MultiSeatView,
    planetary_doctrine: scenario_spacewars::surface_sortie::PlanetaryDoctrine,
}

/// Maximum distance from a hostile `pre_launch` Field Foundry within which an
/// on-foot rival (`ship_form == None`, not in a tank) is treated as a surface
/// launch-complex worker rather than an ascending/airborne orbital target.
const PRE_LAUNCH_WORKER_SITE_RADIUS: f32 = 45.0;

pub(crate) fn is_grounded_pre_launch_worker(
    o: &MissionObservationV1,
    owner: PlayerId,
    ship_form: Option<ShipForm>,
    in_tank: bool,
    position: Vec2,
) -> bool {
    ship_form.is_none()
        && !in_tank
        && o.launch_sites.iter().any(|site| {
            site.hostile
                && site.pre_launch
                && site.owner == owner
                && position.distance_to(site.foundry_position) <= PRE_LAUNCH_WORKER_SITE_RADIUS
        })
}

impl MaterialMissionPilot {
    pub fn new(context: BrainReset) -> Self {
        Self::with_policy(context, crate::mission_policy::MissionPolicy::Legacy)
    }
    pub(crate) fn with_policy(
        context: BrainReset,
        policy: crate::mission_policy::MissionPolicy,
    ) -> Self {
        Self {
            tank_trip: None,
            active_flight_checks: false,
            policy,
            context,
            telemetry: MissionTelemetry {
                policy: policy.id(),
                powered_capture: false,
                live_claim_stopping_disabled: false,
                goal: MissionGoal::Select,
                goal_since: 0,
                target: None,
                completed_sorties: 0,
                completed_recoveries: 0,
                replans: 0,
                frame_changes: 0,
                reason: None,
                events: Vec::new(),
                capture: None,
                recovery: None,
                avoidance: None,
                opponent: None,
                rival: None,
                combat: None,
                pursuit: None,
                hunt_clearance_handoff: None,
                pursuit_health: None,
                pursuit_climb_laser: None,
                disengagement: None,
                destination_planning: policy
                    .selects_destination()
                    .then(DestinationPlanningTelemetry::default),
                destination_retry: None,
                capture_escape: None,
                acquisition_defense: None,
                acquisition_clearance: None,
                escape_travel: None,
                transfer_approach: None,
                transfer_speed: None,
                learned_transfer: None,
                learned_entries: None,
                assault: None,
                raid: None,
                repair: None,
                colonize: None,
            },
            capture: None,
            recovery: None,
            #[cfg(feature = "terrain-recovery")]
            terrain_recovery: false,
            #[cfg(feature = "terrain-recovery")]
            native_rebuild_refinement: false,
            #[cfg(feature = "terrain-recovery")]
            hatch_supported_arrival: false,
            patrol: RulePilotV4::new(context),
            deferred: Vec::new(),
            selected_tick: 0,
            best_distance: f32::INFINITY,
            progress_tick: 0,
            seen_losses: 0,
            last_frame: None,
            pwm: 0.0,
            escaping_sun: false,
            pursuit_climb: None,
            departure_obstacle: None,
            solar_detour: None,
            previous_tick: None,
            previous_intent: CombatIntent::default(),
            next_pursuit_tick: 0,
            last_survey: None,
            bounded_acquisition: false,
            cover_retry_cooldown: false,
            cover_response: false,
            initial_cover: false,
            actual_route_recovery: false,
            destination_switched: false,
            landing_reference: None,
            learned_transfer: false,
            leg: None,
            ship_orders: None,
            climb: None,
            learned_bearing: None,
            pod_departure: None,
            pod_departure_retry_tick: 0,
            next_assault_tick: 0,
            next_raid_tick: 0,
            raid_site_attempts: [0; MAX_SPACEWARS_SEATS],
            raid_site_next_tick: [0; MAX_SPACEWARS_SEATS],
            next_repair_tick: 0,
            next_colonize_tick: 0,
            leaving: None,
            leaving_turret: None,
            combat_withheld: None,
            gap_launch: None,
            pod_survival: pod_survival::PodSurvival::default(),
            multi_seat: crate::multi_seat::MultiSeatView::default(),
            planetary_doctrine: scenario_spacewars::surface_sortie::PlanetaryDoctrine::Balanced,
        }
    }
    pub fn reset(&mut self, context: BrainReset) {
        let planetary_doctrine = self.planetary_doctrine;
        #[cfg(feature = "terrain-recovery")]
        let terrain_recovery = self.terrain_recovery;
        #[cfg(feature = "terrain-recovery")]
        let native_rebuild_refinement = self.native_rebuild_refinement;
        #[cfg(feature = "terrain-recovery")]
        let hatch_supported_arrival = self.hatch_supported_arrival;
        let pursuit_health = self.telemetry.pursuit_health.is_some();
        let pursuit_climb_laser = self.telemetry.pursuit_climb_laser.is_some();
        let direct_laser_window = self.patrol.telemetry().laser_window_profile.is_some();
        let hunt_clearance_handoff = self.telemetry.hunt_clearance_handoff.is_some();
        let active_flight_checks = self.active_flight_checks;
        let bounded_acquisition = self.bounded_acquisition;
        let cover_retry_cooldown = self.cover_retry_cooldown;
        let cover_response = self.cover_response;
        let initial_cover = self.initial_cover;
        let actual_route_recovery = self.actual_route_recovery;
        let capture_escape = self.telemetry.capture_escape.is_some();
        let acquisition_defense = self.telemetry.acquisition_defense.is_some();
        let acquisition_clearance = self.telemetry.acquisition_clearance.is_some();
        let escape_travel = self.telemetry.escape_travel.is_some();
        let transfer_approach = self.telemetry.transfer_approach.is_some();
        let transfer_speed = self.telemetry.transfer_speed.is_some();
        let learned_transfer = self.learned_transfer;
        let powered_capture = self.telemetry.powered_capture;
        let live_claim_stopping = !self.telemetry.live_claim_stopping_disabled;
        let destination_retry = self.telemetry.destination_retry.is_some();
        let disengagement = self.telemetry.disengagement.is_some();
        let handoff = self
            .telemetry
            .disengagement
            .as_ref()
            .map(|d| (d.handoff_probe, d.boundary_aware, d.cover_probe));
        *self = Self::with_policy(context, self.policy);
        #[cfg(feature = "terrain-recovery")]
        self.configure_terrain_recovery(terrain_recovery);
        #[cfg(feature = "terrain-recovery")]
        self.configure_native_rebuild_refinement(native_rebuild_refinement);
        #[cfg(feature = "terrain-recovery")]
        self.set_hatch_supported_arrival(hatch_supported_arrival);
        self.configure_pursuit_health(pursuit_health);
        self.configure_pursuit_climb_laser(pursuit_climb_laser);
        self.configure_direct_laser_window(direct_laser_window);
        self.configure_hunt_clearance_handoff(hunt_clearance_handoff);
        self.bounded_acquisition = bounded_acquisition;
        self.cover_retry_cooldown = cover_retry_cooldown;
        self.cover_response = cover_response;
        self.configure_initial_cover(initial_cover);
        self.configure_actual_route_recovery(actual_route_recovery);
        self.configure_capture_escape(capture_escape);
        self.configure_acquisition_defense(acquisition_defense);
        self.configure_acquisition_clearance(acquisition_clearance);
        self.configure_escape_travel(escape_travel);
        self.configure_transfer_approach(transfer_approach);
        self.configure_transfer_speed(transfer_speed);
        self.configure_learned_transfer(learned_transfer);
        self.configure_powered_capture(powered_capture);
        self.configure_live_claim_stopping(live_claim_stopping);
        self.configure_active_flight_checks(active_flight_checks);
        self.enable_destination_retry(destination_retry);
        self.enable_pursuit_disengagement(disengagement);
        self.planetary_doctrine = planetary_doctrine;
        if let Some((probe, boundary, cover)) = handoff {
            self.configure_handoff_probe(probe);
            self.configure_disengagement_boundary(boundary);
            self.configure_destination_cover_probe(cover);
        }
    }
    pub fn telemetry(&self) -> &MissionTelemetry {
        &self.telemetry
    }
    pub fn policy(&self) -> crate::mission_policy::MissionPolicy {
        self.policy
    }
    pub fn planetary_doctrine(&self) -> scenario_spacewars::surface_sortie::PlanetaryDoctrine {
        self.planetary_doctrine
    }
    pub fn configure_planetary_doctrine(
        &mut self,
        doctrine: scenario_spacewars::surface_sortie::PlanetaryDoctrine,
    ) {
        self.planetary_doctrine = doctrine;
    }
    pub(crate) fn configure_powered_capture(&mut self, enabled: bool) {
        assert!(!enabled || self.policy == crate::mission_policy::MissionPolicy::ValuePlanner);
        assert!(enabled || !self.telemetry.live_claim_stopping_disabled);
        assert!(
            self.previous_tick.is_none() && self.capture.is_none(),
            "configure powered capture before the first intent"
        );
        self.telemetry.powered_capture = enabled;
    }
    pub(crate) fn configure_active_flight_checks(&mut self, enabled: bool) {
        assert!(!enabled || self.telemetry.powered_capture);
        assert!(self.previous_tick.is_none() && self.capture.is_none());
        self.active_flight_checks = enabled;
    }
    pub(crate) fn configure_live_claim_stopping(&mut self, enabled: bool) {
        assert!(enabled || self.telemetry.powered_capture);
        assert!(self.previous_tick.is_none() && self.capture.is_none());
        self.telemetry.live_claim_stopping_disabled = !enabled;
    }
    /// The instance owns both its sensor semantics and its local controller.
    pub fn objective_planning(&self) -> ObjectivePlanning {
        if self.telemetry.powered_capture {
            ObjectivePlanning::JetpackRoundTrip
        } else {
            self.policy.objective_planning()
        }
    }
    pub fn descriptor(&self) -> crate::mission_policy::PolicyDescriptor {
        let mut descriptor = self.policy.descriptor();
        if self.telemetry.powered_capture {
            descriptor.sensor_profile = "mission_cadenced_jetpack_routes_capture_value_v1";
        }
        descriptor
    }
    pub fn label(&self) -> String {
        let task = if matches!(
            self.telemetry.reason,
            Some(keep_out::LEAVING | keep_out::LEAVING_TURRET)
        ) {
            self.telemetry.reason.unwrap_or(keep_out::LEAVING)
        } else if self.telemetry.goal == MissionGoal::Capture {
            self.capture
                .as_ref()
                .map_or(self.telemetry.goal.label(), |c| c.label())
        } else if self.telemetry.goal == MissionGoal::Recover {
            // Active survival or departure reasons take precedence over a
            // retained recovery task's last phase label.
            self.telemetry
                .reason
                .or_else(|| self.telemetry.recovery.as_ref().map(|r| r.label()))
                .unwrap_or_else(|| self.telemetry.goal.label())
        } else if let Some(combat) = &self.telemetry.combat {
            combat.goal
        } else {
            self.telemetry.reason.unwrap_or(self.telemetry.goal.label())
        };
        let planet = if self.telemetry.goal == MissionGoal::Assault {
            self.telemetry.assault.map(|assault| assault.planet)
        } else if self.telemetry.goal == MissionGoal::Raid {
            self.telemetry.raid.map(|raid| raid.planet)
        } else if self.telemetry.goal == MissionGoal::Repair {
            self.telemetry.repair.map(|repair| repair.planet)
        } else if self.telemetry.goal == MissionGoal::Colonize {
            self.telemetry.colonize.map(|colonize| colonize.planet)
        } else {
            self.telemetry.target
        };
        planet.map_or_else(|| task.to_owned(), |p| format!("Planet {p}: {task}"))
    }
    pub fn site_request(&self) -> Option<LandingSiteId> {
        if let Some(task) = &self.recovery {
            return task.site_request();
        }
        if let Some(task) = &self.capture {
            return task.site_request();
        }
        // No surface survey during travel. This invalid bearing explicitly
        // requests no site; the sensor still publishes all physical gates.
        Some(LandingSiteId {
            planet: self.telemetry.target.unwrap_or(0),
            bearing: LANDING_SITE_COUNT,
        })
    }

    pub fn sensor_request(&self) -> MissionSensorRequest {
        MissionSensorRequest {
            vehicle_flight: self
                .capture
                .as_ref()
                .and_then(|c| c.vehicle_flight_request()),
            destination_cover: self
                .disengaging()
                .then(|| self.telemetry.disengagement.as_ref().unwrap().cover_request)
                .flatten(),
            objective_planning: self.objective_planning(),
            site: self.site_request(),
            last_survey: self.last_survey,
        }
    }
    /// Publish transfer legs for a learned flight host instead of relying on
    /// the pilot's own transfer controls. The pilot still computes those
    /// controls every tick, so a host can fall back to them tick by tick.
    pub(crate) fn configure_learned_transfer(&mut self, enabled: bool) {
        assert!(
            self.previous_tick.is_none(),
            "configure before the first intent"
        );
        self.learned_transfer = enabled;
        self.telemetry.learned_transfer = enabled.then_some(crate::flight_stack::STACK_ID_V3);
        self.telemetry.learned_entries = enabled.then_some(LearnedEntries::default());
    }
    pub fn learned_transfer(&self) -> bool {
        self.learned_transfer
    }
    /// The leg published by the last intent, if that intent left the flying
    /// to a learned host.
    pub fn flight_leg(&self) -> Option<FlightLeg> {
        self.leg
    }
    /// Orthogonal executive [`ShipOrders`] derived from the last mission tick
    /// for a unified C3 ship brain (`ship_polar_v2` / `ship_controls_v1`), or
    /// `None` when the tick belongs to scripted on-foot, escape-pod, tank, or
    /// hatch-exit control.
    pub fn ship_orders(
        &self,
    ) -> Option<scenario_spacewars::surface_sortie::ship_episode::ShipOrders> {
        self.ship_orders
    }
    /// Whether a leg may be published this tick: the binding is on and the
    /// pilot is aboard an armed, flyable ship with its feet off the ground.
    fn leg_allowed(&self, o: &MissionObservationV1) -> bool {
        let c = &o.local.combat;
        let p = &c.recovery.flight.pilot;
        self.learned_transfer
            && p.controls_armed
            && p.ship_available
            && p.ship_form == ShipForm::Ship
            && c.recovery.flight.flight.enabled
            && matches!(p.location, PilotLocation::Aboard(_))
            && p.landing.supported_feet == 0
    }
    /// Publish a climb leg for a learned host out of the planet `index`,
    /// which the pilot's own rule releases `release_altitude` above its
    /// radius. The goal lies ahead of the ship along the pilot's own climb
    /// direction, up the radial or outward from both bodies in a gap, by the
    /// altitude still to climb plus the goal margin, so it rides the ship's
    /// radial as the pilot's own climb does and stays ahead of the ship until
    /// the rule releases the climb; a climb that is interrupted, changes
    /// planet or changes its release altitude is a new leg. The pilot's own
    /// climb flies any tick the host refuses it.
    fn publish_climb(&mut self, o: &MissionObservationV1, index: usize, release_altitude: f32) {
        if !self.leg_allowed(o) {
            return;
        }
        let p = &o.local.combat.recovery.flight.pilot;
        let anchor = o
            .planets
            .iter()
            .find(|planet| planet.index == index)
            .unwrap_or(&p.planet);
        let (velocity, direction, gap) = self.climb_direction(o, index);
        let gap = gap.is_some();
        let above = p.ship.position.distance_to(anchor.motion.position) - anchor.radius;
        let reach = (release_altitude - above).max(0.0) + CLIMB_GOAL_MARGIN;
        let goal = p.ship.position + direction * reach;
        let mut climb = self
            .climb
            .filter(|climb| {
                climb.planet == anchor.index
                    && climb.release_altitude == release_altitude
                    && climb.last_tick + 1 == p.tick
            })
            .unwrap_or(Climb {
                planet: anchor.index,
                release_altitude,
                started_tick: p.tick,
                last_tick: p.tick,
            });
        climb.last_tick = p.tick;
        self.leg = Some(FlightLeg {
            kind: LegKind::Climb,
            tick: p.tick,
            started_tick: climb.started_tick,
            target: anchor.index,
            goal,
            // In a gap the goal rides the frame between the bodies, as the
            // pilot's own climb does; otherwise its planet's spinning frame.
            goal_velocity: if gap {
                velocity
            } else {
                anchor.velocity_at(goal)
            },
            distance: reach,
        });
        self.climb = Some(climb);
    }
    pub(crate) fn configure_initial_cover(&mut self, enabled: bool) {
        assert!(
            self.previous_tick.is_none(),
            "configure before the first intent"
        );
        assert!(
            !enabled
                || (self.policy() == crate::mission_policy::MissionPolicy::ValuePlanner
                    && self.cover_response)
        );
        self.initial_cover = enabled;
    }
    pub(crate) fn configure_actual_route_recovery(&mut self, enabled: bool) {
        assert!(
            self.previous_tick.is_none(),
            "configure before the first intent"
        );
        assert!(!enabled || self.policy() == crate::mission_policy::MissionPolicy::ValuePlanner);
        assert!(enabled || self.telemetry.capture_escape.is_none());
        self.actual_route_recovery = enabled;
    }
    fn new_capture_task(&self, o: &MissionObservationV1) -> TacticalCapturePilot {
        let mut capture =
            TacticalCapturePilot::with_planning(self.context, self.objective_planning())
                .with_bounded_acquisition(self.bounded_acquisition)
                .with_active_flight_checks(self.active_flight_checks)
                .with_live_claim_stopping(!self.telemetry.live_claim_stopping_disabled)
                .with_cover_retry_cooldown(self.cover_retry_cooldown)
                .with_cover_response(self.cover_response)
                .with_initial_cover(self.initial_cover)
                .with_actual_route_recovery(self.actual_route_recovery);
        if let Some(reference) = self.landing_reference {
            capture = capture.requiring_site(reference.site);
        }
        capture.start_acquisition(&o.local);
        capture
    }
    /// Host-only same-observation reassessment of a fresh native landing choice.
    /// The caller must supply the observation used for this tick's intent; this
    /// does not authorize a remote site or refresh its historical evidence.
    pub fn landing_choice_comparison(
        &self,
        o: &MissionObservationV1,
        reference: LandingSiteId,
    ) -> Result<crate::tactical_sortie::LandingChoiceComparison, &'static str> {
        let p = &o.local.combat.recovery.flight.pilot;
        if self.previous_tick != Some(p.tick)
            || self.telemetry.goal != MissionGoal::Capture
            || self.telemetry.target != Some(p.planet.index)
            || self.recovery.is_some()
        {
            return Err("no current native capture intent");
        }
        self.capture
            .as_ref()
            .ok_or("capture task unavailable")?
            .landing_choice_comparison(&o.local, reference)
    }
    /// Observational first-choice timing, with combat cover recorded separately.
    /// Supply the exact immutable observation used for this tick's intent. The
    /// native controller validates the choice; no report enters its decisions.
    pub fn landing_choice_with_neutral_timing(
        &self,
        o: &MissionObservationV1,
        reference: LandingSiteId,
    ) -> Result<
        (
            crate::tactical_sortie::LandingChoiceComparison,
            crate::mission_evaluation::NeutralCaptureTiming,
        ),
        &'static str,
    > {
        let choice = self.landing_choice_comparison(o, reference)?;
        let timing = crate::mission_evaluation::neutral_capture_timing(o, &self.telemetry, &choice);
        Ok((choice, timing))
    }
    fn goal(&mut self, goal: MissionGoal, tick: u64) {
        if self.telemetry.goal != goal {
            self.telemetry.goal = goal;
            self.telemetry.goal_since = tick;
        }
    }
    fn event(&mut self, tick: u64, kind: &'static str, reason: Option<&'static str>) {
        self.planet_event(tick, self.telemetry.target, kind, reason);
    }
    fn planet_event(
        &mut self,
        tick: u64,
        planet: Option<usize>,
        kind: &'static str,
        reason: Option<&'static str>,
    ) {
        // Bounded history for an indefinitely running interactive scene.
        if self.telemetry.events.len() == 128 {
            self.telemetry.events.remove(0);
        }
        self.telemetry.events.push(MissionEvent {
            tick,
            planet,
            kind,
            reason,
        });
    }
    fn reconsider(&mut self, tick: u64, reason: &'static str, defer: bool) {
        self.end_escape_travel(tick, reason);
        self.invalidate_landing_handoff(tick, reason);
        self.event(tick, "replan", Some(reason));
        if defer && let Some(planet) = self.telemetry.target {
            self.deferred.retain(|(p, _)| *p != planet);
            self.deferred.push((planet, tick + 30 * 60));
        }
        self.telemetry.replans += 1;
        self.telemetry.target = None;
        self.capture = None;
        self.solar_detour = None;
        self.pursuit_climb = None;
        self.departure_obstacle = None;
        self.goal(MissionGoal::Select, tick);
    }
    pub fn intent(&mut self, o: &MissionObservationV1) -> CombatIntent {
        self.intent_with_continuation(o, None)
    }
    /// Experimental destination policies consume only a completed, revalidated comparison.
    /// Other identities follow their original path even when evidence is ready.
    pub fn intent_with_evaluation(
        &mut self,
        o: &MissionObservationV1,
        evaluator: &crate::mission_evaluation::MissionEvaluator,
    ) -> CombatIntent {
        let selection = self
            .policy
            .selects_destination()
            .then(|| evaluator.selection(o, &self.telemetry))
            .flatten();
        self.intent_with_planning(o, None, selection)
    }
    fn intent_with_continuation(
        &mut self,
        o: &MissionObservationV1,
        continuation: Option<&mut SuccessorContinuation>,
    ) -> CombatIntent {
        self.intent_with_planning(o, continuation, None)
    }
    fn intent_with_planning(
        &mut self,
        o: &MissionObservationV1,
        continuation: Option<&mut SuccessorContinuation>,
        selection: Option<crate::mission_evaluation::CaptureSelection>,
    ) -> CombatIntent {
        self.intent_with_inputs(o, continuation, selection, None, false)
    }

    /// Offline, externally nominated transfer experiment. Call before ordinary
    /// intent on the nominated tick. Rejected nominations retain ordinary
    /// selection, and later ticks use the regular evaluator/controller again.
    pub fn intent_with_destination_probe(
        &mut self,
        o: &MissionObservationV1,
        evaluator: &crate::mission_evaluation::MissionEvaluator,
        destination: usize,
    ) -> (CombatIntent, DestinationProbeResult) {
        let mut probe = DestinationProbeResult {
            destination,
            accepted: false,
            reason: Some("higher priority control"),
        };
        let selection = self
            .policy
            .selects_destination()
            .then(|| evaluator.selection(o, &self.telemetry))
            .flatten();
        let intent = self.intent_with_inputs(o, None, selection, Some(&mut probe), false);
        (intent, probe)
    }

    /// Offline second intervention: defer new pursuit during this nominated
    /// transfer only. The caller must opt in on every tick; no bot setting or
    /// observation is changed. Existing pursuits, recovery and safety retain
    /// priority. The source tick itself always uses ordinary nomination.
    pub fn intent_for_transfer_calibration(
        &mut self,
        o: &MissionObservationV1,
        evaluator: &crate::mission_evaluation::MissionEvaluator,
        destination: usize,
        source_tick: u64,
    ) -> CombatIntent {
        let p = &o.local.combat.recovery.flight.pilot;
        let defer_new_pursuit = self.selected_tick == source_tick
            && self.destination_switched
            && self.telemetry.target == Some(destination)
            && p.tick > source_tick
            && p.tick - source_tick <= 60 * 60
            && self.capture.is_none()
            && self.recovery.is_none()
            && self.telemetry.pursuit.is_none()
            && !self.disengaging()
            && p.ship_available
            && p.ship_form == ShipForm::Ship
            && matches!(p.location, PilotLocation::Aboard(_));
        let selection = self
            .policy
            .selects_destination()
            .then(|| evaluator.selection(o, &self.telemetry))
            .flatten();
        self.intent_with_inputs(o, None, selection, None, defer_new_pursuit)
    }

    fn intent_with_inputs(
        &mut self,
        o: &MissionObservationV1,
        mut continuation: Option<&mut SuccessorContinuation>,
        selection: Option<crate::mission_evaluation::CaptureSelection>,
        probe: Option<&mut DestinationProbeResult>,
        defer_new_pursuit: bool,
    ) -> CombatIntent {
        let c = &o.local.combat;
        let f = &c.recovery.flight;
        let p = &f.pilot;
        if o.version != 1
            || o.local.version != 1
            || c.version != 2
            || c.recovery.version != 1
            || f.version != 2
            || f.flight.version != 1
            || p.version != 1
            || p.owner != self.context.actor
        {
            if let Some(probe) = probe {
                probe.reason = Some("observation version or actor mismatch");
            }
            self.ship_orders = None;
            return CombatIntent::default();
        }
        if self.previous_tick == Some(p.tick) {
            if let Some(probe) = probe {
                probe.reason = Some("control already issued for source tick");
            }
            return self.previous_intent;
        }
        if o.match_context
            .as_ref()
            .is_some_and(|m| m.seats.is_some() && !crate::multi_seat::seat_alive(m, p.owner))
        {
            self.leg = None;
            self.ship_orders = None;
            self.capture = None;
            self.recovery = None;
            self.telemetry.target = None;
            self.telemetry.opponent = None;
            self.telemetry.rival = None;
            self.telemetry.combat = None;
            self.telemetry.reason = Some("pilot eliminated");
            self.previous_tick = Some(p.tick);
            self.previous_intent = CombatIntent::default();
            return CombatIntent::default();
        }
        let view =
            self.multi_seat
                .project(o, self.telemetry.target, self.telemetry.pursuit.is_some());
        let raw = o;
        let o = &*view;
        let p = &o.local.combat.recovery.flight.pilot;
        self.telemetry.rival = self.multi_seat.rival();
        if let Some(intent) = self.tank_trip_intent(o) {
            self.leg = None;
            self.ship_orders = None;
            self.previous_tick = Some(p.tick);
            self.previous_intent = intent;
            return intent;
        }
        self.refresh_destination_failures(o);
        if self.last_frame.is_some_and(|index| index != p.planet.index) {
            self.telemetry.frame_changes += 1;
        }
        self.last_frame = Some(p.planet.index);
        if p.queries_ready && p.site_query == LandingSiteQuery::Survey {
            self.last_survey = Some(LandingSurveyStamp {
                tick: p.tick,
                planet: p.planet.index,
                form: p.ship_form,
            });
        }
        self.prepare_landing_handoff(o);
        let mut result = self.choose_with_continuation(
            o,
            continuation.as_deref_mut(),
            selection,
            probe,
            defer_new_pursuit,
        );
        self.end_passed_over_assault(o);
        self.end_passed_over_raid(o);
        self.end_passed_over_repair(o);
        self.end_passed_over_colonize(o);
        self.finish_escape_travel_frame(o, &mut result);
        crate::multi_seat::suppress_friendly_fire(raw, &mut result);
        self.observe_landing_handoff(o);
        self.telemetry.capture = self.capture.as_ref().map(|c| c.telemetry().clone());
        self.telemetry.recovery = self.recovery.as_ref().map(|r| r.telemetry().clone());
        self.ship_orders = self.derive_ship_orders(o, result);
        self.commit_raid_weapons(p.tick, result.weapons);
        self.previous_tick = Some(p.tick);
        self.previous_intent = result;
        if let Some(trial) = continuation {
            trial.record_sortie(self, o);
        }
        result
    }
    fn choose(&mut self, o: &MissionObservationV1) -> CombatIntent {
        self.choose_with_continuation(o, None, None, None, false)
    }
    fn choose_with_continuation(
        &mut self,
        o: &MissionObservationV1,
        mut continuation: Option<&mut SuccessorContinuation>,
        selection: Option<crate::mission_evaluation::CaptureSelection>,
        probe: Option<&mut DestinationProbeResult>,
        defer_new_pursuit: bool,
    ) -> CombatIntent {
        let continued_climb = matches!(self.telemetry.goal, MissionGoal::Hunt | MissionGoal::Watch)
            .then_some(self.pursuit_climb)
            .flatten();
        self.telemetry.avoidance = None;
        self.telemetry.opponent = None;
        self.telemetry.combat = None;
        self.telemetry.reason = None;
        self.leg = None;
        self.ship_orders = None;
        let c = &o.local.combat;
        let p = &c.recovery.flight.pilot;
        self.update_capture_escape(o);
        self.update_acquisition_defense(o);
        self.observe_escape_travel(o);
        let losses = p.recovery.as_ref().map_or(0, |r| r.ships_lost);
        let replacing = self.recovery.as_ref().is_some_and(|task| {
            task.telemetry().goal == crate::recovery_task::RecoveryGoal::Scuttle
        });
        self.restart_unopposed_recovery(o);
        self.update_pod_departure(o);
        // A pod's departure takes the place of a recovery, but a ship lost
        // ends the mission it flew either way.
        if losses > self.seen_losses && !replacing
            || self.pod_departure.is_none()
                && self.recovery.is_none()
                && (!p.ship_available
                    || p.ship_form != ShipForm::Ship
                    || !matches!(p.location, PilotLocation::Aboard(_))
                        && self.capture.is_none()
                        && self.telemetry.colonize.is_none())
        {
            self.end_disengagement(p.tick, "recovery required");
            self.end_pursuit(p.tick, "ship or surface recovery required");
            self.reconsider(p.tick, "ship or surface recovery required", false);
            if self.pod_departure.is_none() {
                self.recovery = Some(RecoverShipTask::new(self.context));
                #[cfg(feature = "terrain-recovery")]
                self.configure_recovery_task();
            }
        }
        self.seen_losses = losses;
        self.observe_pod_survival(o);
        // A destination that opposing ground units come to hold is dropped
        // here, before sun avoidance, disarmed controls or anything else below
        // can return and keep it. A pilot out of its ship there leaves its
        // capture for a recovery, which starts on the next tick, rather than
        // set off on foot for another planet.
        if let Some(target) = self.telemetry.target
            && o.planets.iter().any(|planet| {
                planet.index == target
                    && planet
                        .claim
                        .as_ref()
                        .is_none_or(|c| c.owner != Some(p.owner))
                    && defended(planet)
            })
        {
            self.reconsider(p.tick, "destination defended", false);
            if !matches!(p.location, PilotLocation::Aboard(_)) {
                return CombatIntent::default();
            }
        }
        if p.controls_armed
            && p.ship_available
            && matches!(p.location, PilotLocation::Aboard(_))
            && let Some(sun) = o.sun
        {
            let radial = p.ship.position - sun.position;
            let up = radial.normalized();
            // A fast tangential pass can be safe even beside the inner planet.
            // Predict closest approach instead of treating all nearby flight as
            // an inward fall, and finish one escape before resuming the task.
            let closest_time = (-radial.dot(p.ship.velocity)
                / p.ship.velocity.length_squared().max(0.01))
            .clamp(0.0, 2.0);
            let closest = (radial + p.ship.velocity * closest_time).length();
            if closest < sun.radius + 32.0 {
                if !self.escaping_sun
                    && let Some(capture) = &mut self.capture
                {
                    capture.reject_solar_approach(p.tick);
                    self.telemetry.capture = Some(capture.telemetry().clone());
                }
                self.escaping_sun = true;
            } else if radial.length() > sun.radius + 48.0 && p.ship.velocity.dot(up) >= 0.0 {
                self.escaping_sun = false;
            }
            if self.escaping_sun {
                if let Some(trial) = &mut continuation {
                    trial.stop(self, p.tick, "solar avoidance");
                }
                self.goal(MissionGoal::AvoidSun, p.tick);
                self.telemetry.avoidance = Some(MissionAvoidance {
                    obstacle: MissionObstacleId::Sun,
                    waypoint: sun.position + up * (sun.radius + 110.0),
                });
                return self.pod_sun_escape_intent(o, up);
            }
        }
        if let Some(intent) = self.keep_out_intent(o) {
            if let Some(trial) = &mut continuation {
                trial.stop(self, p.tick, keep_out::LEAVING);
            }
            return intent;
        }
        if let Some(trial) = continuation
            && let Some(intent) = trial.flight_intent(self, o)
        {
            return intent;
        }
        if let Some(intent) = self.pod_boundary_intent(o) {
            return intent;
        }
        if let Some(intent) = self.pod_departure_intent(o) {
            return intent;
        }
        if let Some(intent) = self.pod_return_intent(o) {
            return intent;
        }
        if let Some(intent) = self.airborne_pilot_intent(o) {
            return intent;
        }
        if let Some(recovery) = &mut self.recovery {
            let flight = recovery.step(&c.recovery);
            let status = recovery.telemetry().status;
            let reason = recovery.telemetry().reason;
            self.goal(
                if status == TaskStatus::Blocked {
                    MissionGoal::Blocked
                } else {
                    MissionGoal::Recover
                },
                p.tick,
            );
            if status == TaskStatus::Succeeded {
                self.telemetry.completed_recoveries += 1;
                self.event(p.tick, "recovered", None);
                self.recovery = None;
                self.goal(MissionGoal::Select, p.tick);
            } else if status == TaskStatus::Blocked {
                self.telemetry.reason = reason;
                self.goal(MissionGoal::Blocked, p.tick);
            }
            return CombatIntent {
                flight,
                ..Default::default()
            };
        }
        if !p.controls_armed {
            return CombatIntent::default();
        }
        if self.telemetry.colonize.is_some()
            && !matches!(p.location, PilotLocation::Aboard(_))
            && let Some(intent) = self.colonize_intent(o, false)
        {
            return intent;
        }
        if let Some(intent) = self.capture_escape_intent(o) {
            return intent;
        }
        if let Some(intent) = self.acquisition_defense_intent(o) {
            return intent;
        }
        self.prepare_escape_travel(o);
        if self.pursuit_opportunity(o, defer_new_pursuit) {
            return self.continue_hunt(o, continued_climb);
        }
        if let Some(intent) = self.disengagement_intent(o) {
            return intent;
        }
        if self.telemetry.repair.is_some()
            && let Some(intent) = self.repair_intent(o, false)
        {
            return intent;
        }
        if let Some(intent) = self.finishing_assault_intent(o) {
            return intent;
        }
        if let Some(intent) = self.raid_intent(o, self.capture.is_none()) {
            return intent;
        }
        if let Some(intent) = self.repair_intent(o, self.capture.is_none()) {
            return intent;
        }
        if let Some(intent) = self.colonize_intent(o, self.capture.is_none()) {
            return intent;
        }
        self.telemetry.reason = None;
        let owned = |planet: &PilotPlanetObservation| {
            planet
                .claim
                .as_ref()
                .is_some_and(|c| c.owner == Some(p.owner))
        };
        if let Some(target) = self.telemetry.target {
            let planet = o.planets.iter().find(|planet| planet.index == target);
            let aboard_unclaimed_capture = self.capture.as_ref().is_some_and(|c| {
                matches!(p.location, PilotLocation::Aboard(_))
                    && c.telemetry().landing.claimed_tick.is_none()
            });
            if planet.is_none() {
                self.reconsider(p.tick, "destination disappeared", true);
            } else if (self.capture.is_none() || aboard_unclaimed_capture)
                && planet.is_some_and(owned)
            {
                self.reconsider(p.tick, "destination already secured", false);
            }
        }
        let nominated = if let Some(probe) = probe {
            self.apply_destination_probe(o, probe);
            probe.accepted
        } else {
            false
        };
        if !nominated && let Some(selection) = selection {
            self.apply_destination_selection(o, selection);
        }
        if self.telemetry.target.is_none() {
            self.deferred.retain(|(_, until)| p.tick < *until);
            let candidates: Vec<_> = o
                .planets
                .iter()
                .filter(|planet| {
                    !owned(planet)
                        && !defended(planet)
                        && (o.launch_sites.is_empty()
                            || !planet
                                .claim
                                .as_ref()
                                .is_some_and(|c| c.opposition.pilots > 0))
                        && !self
                            .deferred
                            .iter()
                            .any(|(index, _)| *index == planet.index)
                })
                .collect();
            let nearest = |candidates: &[&PilotPlanetObservation]| {
                let other = candidates
                    .iter()
                    .any(|planet| planet.index != p.planet.index);
                candidates
                    .iter()
                    .copied()
                    .filter(|planet| !other || planet.index != p.planet.index)
                    .min_by(|a, b| {
                        a.motion
                            .position
                            .distance_to(p.ship.position)
                            .total_cmp(&b.motion.position.distance_to(p.ship.position))
                    })
                    .map(|planet| planet.index)
            };
            let original = nearest(&candidates);
            let selected = if self.telemetry.destination_retry.is_some() {
                let admitted: Vec<_> = candidates
                    .into_iter()
                    .filter(|planet| self.destination_retry_admitted(o, planet.index))
                    .collect();
                nearest(&admitted)
            } else {
                original
            };
            if original != selected
                && let Some(rejected) = original
            {
                self.record_destination_retry_rejection(
                    o,
                    DestinationSelectionPath::Initial,
                    rejected,
                    selected,
                );
            }
            if let Some(planet) = selected {
                self.record_destination_retry_admission(
                    o,
                    DestinationSelectionPath::Initial,
                    planet,
                );
                self.destination_switched = false;
                self.telemetry.target = Some(planet);
                self.selected_tick = p.tick;
                self.progress_tick = p.tick;
                self.best_distance = f32::INFINITY;
                self.event(p.tick, "selected", None);
            } else {
                // With no planet to take now, the pilot attacks the hostile
                // tanks that hold a planet, to open it for a claim. Otherwise
                // it waits while a planet it could take is deferred, or held
                // back for another to be retried first. Once every planet is
                // its own or defended, it hunts.
                if let Some(intent) = self.assault_intent(o, true) {
                    return intent;
                }
                if o.planets
                    .iter()
                    .any(|planet| !owned(planet) && !defended(planet))
                {
                    self.goal(MissionGoal::Patrol, p.tick);
                    self.telemetry.reason = Some("waiting before another landing attempt");
                    // Combat flies at an opponent in sight knowing nothing of
                    // tanks, so the ship waits as with none in sight while
                    // the line to the opponent passes a tank's reach.
                    if c.target
                        .is_some_and(|target| !self.combat_line_clear(o, target.motion.position))
                    {
                        let mut unseen = c.clone();
                        unseen.target = None;
                        return self.patrol.intent(&unseen);
                    }
                    return self.patrol.intent(c);
                }
                return self.continue_hunt(o, continued_climb);
            }
        }
        let target = o
            .planets
            .iter()
            .find(|planet| Some(planet.index) == self.telemetry.target)
            .unwrap();
        let distance = p.ship.position.distance_to(target.motion.position);
        if let Some(capture) = &mut self.capture {
            let t = capture.telemetry();
            // The coordinator owns the interplanetary departure. Once the real
            // claim/boarding milestones are observed and the ship clears this
            // planet, it can route onward without depending on the nearest frame.
            let departed = t.landing.claimed_tick.is_some()
                && t.landing.boarded_tick.is_some()
                && matches!(p.location, PilotLocation::Aboard(_))
                && distance > target.radius + 70.0;
            if t.completed_tick.is_some() || departed {
                self.finish_landing_handoff(p.tick);
                self.telemetry.completed_sorties += 1;
                self.event(p.tick, "departed", None);
                self.telemetry.target = None;
                self.capture = None;
                self.departure_obstacle = None;
                self.goal(MissionGoal::Select, p.tick);
                return CombatIntent::default();
            }
            if let Some(reason) = t.failure {
                let abort = t
                    .actual_route_recovery
                    .as_ref()
                    .and_then(|r| r.abort)
                    .filter(|a| {
                        t.failed_tick == Some(a.tick)
                            && reason == crate::tactical_sortie::ACTUAL_ROUTE_ABORT_REASON
                    });
                self.reconsider(p.tick, reason, true);
                if let Some(abort) = abort {
                    self.start_capture_escape(o, abort);
                }
                return CombatIntent::default();
            }
            if (p.planet.index != target.index || self.departure_obstacle.is_some())
                && matches!(p.location, PilotLocation::Aboard(_))
            {
                if let Some(boarded) = t.landing.boarded_tick
                    && t.landing.claimed_tick.is_some()
                {
                    // Local landing sensors now describe a different planet.
                    // Retain the completed physical claim/boarding milestones,
                    // but let world guidance finish clearing the original body.
                    if p.tick.saturating_sub(boarded) > 30 * 60 {
                        self.reconsider(p.tick, "departure did not clear its planet", true);
                        return CombatIntent::default();
                    }
                    // Keep world guidance after the nearest frame switches
                    // back, or local departure can send us into the gap again.
                    let obstacle = *self.departure_obstacle.get_or_insert(p.planet.index);
                    let near = o
                        .planets
                        .iter()
                        .find(|planet| planet.index == obstacle)
                        .unwrap_or(&p.planet);
                    let near_up = (p.ship.position - near.motion.position).normalized();
                    if near.index != target.index
                        && p.ship.position.distance_to(near.motion.position) < near.radius + 90.0
                    {
                        let target_up = (p.ship.position - target.motion.position).normalized();
                        // Move outward from both bodies. Directly between them,
                        // preserve tangential motion to escape opposing normals.
                        let sum = near_up + target_up;
                        let velocity = (near.motion.velocity + target.motion.velocity) * 0.5;
                        let tangent = Vec2::new(-target_up.y, target_up.x);
                        let direction = if sum.length_squared() > 0.01 {
                            sum.normalized()
                        } else if (p.ship.velocity - velocity).dot(tangent) < 0.0 {
                            -tangent
                        } else {
                            tangent
                        };
                        self.goal(MissionGoal::Capture, p.tick);
                        self.telemetry.reason = Some("clearing both nearby planets");
                        return self.guide(o, velocity + direction * 25.0);
                    }
                    let falling = (-(p.ship.velocity - near.motion.velocity).dot(near_up)).max(0.0);
                    let planet = if p.ship.position.distance_to(near.motion.position)
                        < near.radius + 70.0 + falling * falling / 50.0
                    {
                        near
                    } else {
                        target
                    };
                    let up = (p.ship.position - planet.motion.position).normalized();
                    self.goal(MissionGoal::Capture, p.tick);
                    self.telemetry.reason = Some("finishing departure across approach frames");
                    return self.guide(o, planet.motion.velocity + up * 25.0);
                }
                self.reconsider(p.tick, "left destination approach frame", false);
                return CombatIntent::default();
            }
            capture.set_guarded_sites(keep_out::guarded_sites(o));
            let intent = capture.intent(&o.local);
            if self.telemetry.destination_retry.is_some()
                && capture.telemetry().failed_tick == Some(p.tick)
            {
                let failure = capture.telemetry().clone();
                self.remember_capture_failure(o, &failure);
            }
            self.goal(MissionGoal::Capture, p.tick);
            return self.acquisition_defense_handoff(o, intent);
        }
        if p.tick.saturating_sub(self.selected_tick) > escape_travel::TRANSFER_TICKS
            || p.tick.saturating_sub(self.progress_tick) > escape_travel::TRANSFER_PROGRESS_TICKS
        {
            self.reconsider(p.tick, "transfer exhausted its progress budget", true);
            return CombatIntent::default();
        }
        if distance < self.best_distance - 2.0 {
            self.best_distance = distance;
            self.progress_tick = p.tick;
        }
        if p.planet.index == target.index
            && distance < target.radius + 105.0
            && (p.ship.velocity - target.motion.velocity).length() < 18.0
            && p.queries_ready
        {
            self.capture = Some(self.new_capture_task(o));
            self.solar_detour = None;
            self.event(p.tick, "arrived", None);
            self.goal(MissionGoal::Capture, p.tick);
            // Neutral handoff; the next observation surveys local landing sites.
            return CombatIntent::default();
        }
        let entry = self.transfer_entry(o, target);
        let up = (p.ship.position - p.planet.motion.position).normalized();
        let altitude = p.ship.position.distance_to(p.planet.motion.position) - p.planet.radius;
        let relative = p.ship.velocity - p.planet.motion.velocity;
        let falling = (-relative.dot(up)).max(0.0);
        let mut speed_brake = false;
        // The launch climb clears the surface before a transfer. The band
        // yields only while a learned host flies the transfer leg, which it
        // does on exactly the ticks it leaves the seat in learned control
        // after a transfer decision: the stack keeps its own clearances and
        // the band must not take the ship back every time its route runs
        // low. Any other low tick climbs first, and the host flies that
        // climb as a leg of its own.
        let flying_transfer = p.learned_control && self.telemetry.goal == MissionGoal::Transfer;
        let launching = altitude < 70.0 + falling * falling / 50.0 && !flying_transfer;
        let desired = if launching {
            self.goal(MissionGoal::Launch, p.tick);
            self.progress_tick = p.tick;
            self.publish_climb(o, p.planet.index, 70.0);
            self.launch_velocity(o)
        } else {
            self.goal(MissionGoal::Transfer, p.tick);
            self.record_transfer_approach_guidance(p.tick);
            // The stack flies to the point it is given, so its leg takes a
            // clear entry: one that another planet's orbit has carried into
            // its margin would park the ship at that planet's surface, where
            // the handoff cannot fire, and one inside the sun's margin would
            // hold it at the heat. The pilot's own flight keeps its entry.
            // The stack knows nothing of tanks and flies straight, so while
            // its line to the entry passes a tank's reach, the pilot's own
            // flight takes the ship round it.
            if self.leg_allowed(o) {
                let entry = self.learned_entry(o, target, entry);
                if !keep_out::crosses_reach(o, p.ship.position, entry) {
                    self.leg = Some(FlightLeg {
                        kind: LegKind::Transfer,
                        tick: p.tick,
                        started_tick: self.selected_tick,
                        target: target.index,
                        goal: entry,
                        goal_velocity: target.velocity_at(entry),
                        distance: p.ship.position.distance_to(entry),
                    });
                }
            }
            let waypoint = self.route_waypoint(o, entry, Some(target.index));
            let delta = waypoint - p.ship.position;
            let ordinary = self.detour_velocity(o, target.motion.velocity)
                + delta.normalized() * (delta.length() * 0.7).min(55.0);
            let (velocity, brake) = self.transfer_velocity(o, ordinary);
            speed_brake = brake;
            velocity
        };
        self.guide_with_brake(o, desired, speed_brake)
    }
    fn end_pursuit(&mut self, tick: u64, reason: &'static str) {
        if self.telemetry.pursuit.take().is_some() {
            self.event(tick, "pursuit_ended", Some(reason));
            self.next_pursuit_tick = tick + PURSUIT_RETRY_TICKS;
            self.pursuit_climb = None;
            self.solar_detour = None;
        }
    }

    fn pursuit_opportunity(&mut self, o: &MissionObservationV1, defer_new: bool) -> bool {
        if self.disengaging() {
            return false;
        }
        let c = &o.local.combat;
        let p = &c.recovery.flight.pilot;
        // Finish the committed landing, on-foot objective and departure before
        // changing missions. Solar escape and recovery have already taken priority.
        if !o.match_rules
            || self.capture.is_some()
            || !matches!(p.location, PilotLocation::Aboard(_))
            || !p.ship_available
            || p.ship_form != ShipForm::Ship
        {
            self.end_pursuit(p.tick, "surface task takes priority");
            return false;
        }
        let Some(target) = c.target else {
            self.end_pursuit(p.tick, "opponent unavailable");
            return false;
        };
        // The defender and its driver are one actor. Leave a crewed tank to
        // the usual guard avoidance and assault plans, even mid-pursuit.
        if target.tank.is_some() {
            self.end_pursuit(p.tick, "opponent boarded a tank");
            return false;
        }
        // Leave grounded pre-launch Planetary Start workers to `MissionGoal::Raid`
        // (which targets their launch complex directly) instead of breaking off
        // raids or transfers into an orbital `Hunt` that loops above surface
        // altitude. Standard `Start: Ships` matches leave `o.launch_sites` empty.
        if is_grounded_pre_launch_worker(
            o,
            target.owner,
            target.ship_form,
            target.tank.is_some(),
            target.motion.position,
        ) {
            self.end_pursuit(p.tick, "pre-launch worker handled by raid");
            return false;
        }
        let distance = target.motion.position.distance_to(p.ship.position);
        if let Some(pursuit) = &mut self.telemetry.pursuit {
            if target.visible {
                pursuit.last_visible_tick = p.tick;
            }
            let reason = if p.tick.saturating_sub(pursuit.started_tick) >= PURSUIT_BUDGET_TICKS {
                Some("pursuit budget exhausted")
            } else if distance > 600.0 {
                Some("opponent left local range")
            } else if p.tick.saturating_sub(pursuit.last_visible_tick) >= PURSUIT_LOST_SIGHT_TICKS {
                Some("opponent remained hidden")
            } else if keep_out::guarded(
                o,
                target.motion.position,
                if self.combat_held(p.tick) {
                    keep_out::CHASE_CLEAR
                } else {
                    keep_out::CLEAR
                },
            ) {
                Some("opponent within a tank's reach")
            } else {
                None
            };
            if let Some(reason) = reason {
                self.end_pursuit(p.tick, reason);
                if reason == "pursuit budget exhausted" {
                    self.start_disengagement(o);
                }
                return false;
            }
            return true;
        }
        if p.tick < self.next_pursuit_tick
            || !target.visible
            || keep_out::nears(
                o,
                target.motion.position,
                target.motion.velocity,
                keep_out::CHASE_CLEAR,
            )
        {
            return false;
        }
        let vulnerable = target.ship_form != Some(ShipForm::Ship) || target.health_fraction < 0.5;
        let established = o.planets.iter().any(|planet| {
            planet
                .claim
                .as_ref()
                .is_some_and(|claim| claim.owner == Some(p.owner))
        });
        let under_fire = c
            .weapons
            .last_hit_taken_tick
            .is_some_and(|tick| p.tick.saturating_sub(tick) < 3 * 60);
        let (reason, discretionary) = if vulnerable && distance < 400.0 {
            ("nearby vulnerable opponent", false)
        } else if under_fire && distance < 300.0 {
            ("responding to incoming fire", false)
        } else if established && distance < 300.0 {
            ("nearby opponent after securing ground", true)
        } else {
            return false;
        };
        // Offline calibration changes only this new-mission decision. All
        // ordinary eligibility, pursuit maintenance and safety ran above.
        if defer_new {
            return false;
        }
        if self.defer_escape_travel_pursuit(o, reason) {
            return false;
        }
        if discretionary && !self.admit_discretionary_pursuit(o) {
            return false;
        }
        self.reconsider(p.tick, "pausing travel for nearby opponent", false);
        self.telemetry.pursuit = Some(MissionPursuit {
            started_tick: p.tick,
            last_visible_tick: p.tick,
            reason,
        });
        self.event(p.tick, "pursuit_started", Some(reason));
        true
    }

    pub(crate) fn configure_direct_laser_window(&mut self, enabled: bool) {
        assert!(!enabled || self.policy == crate::mission_policy::MissionPolicy::ValuePlanner);
        assert!(
            self.previous_tick.is_none(),
            "configure before the first intent"
        );
        self.patrol.set_direct_laser_window(enabled);
    }

    pub(crate) fn configure_hunt_clearance_handoff(&mut self, enabled: bool) {
        assert!(!enabled || self.policy == crate::mission_policy::MissionPolicy::ValuePlanner);
        assert!(
            self.previous_tick.is_none(),
            "configure before the first intent"
        );
        self.telemetry.hunt_clearance_handoff = enabled.then_some(HUNT_CLEARANCE_HANDOFF_PROFILE);
    }

    fn continue_hunt(
        &mut self,
        o: &MissionObservationV1,
        continued_climb: Option<usize>,
    ) -> CombatIntent {
        // Pursuit timers can end/restart while the mission keeps hunting. Carry
        // its active safety climb through that bookkeeping, but not through a
        // different selected mission. hunt still checks normal clearance/range.
        if self.telemetry.hunt_clearance_handoff.is_some()
            && o.opponent.is_some()
            && self.pursuit_climb.is_none()
        {
            self.pursuit_climb = continued_climb;
        }
        self.hunt(o)
    }

    fn hunt(&mut self, o: &MissionObservationV1) -> CombatIntent {
        let c = &o.local.combat;
        let p = &c.recovery.flight.pilot;
        let Some(opponent) = o.opponent else {
            self.goal(MissionGoal::Watch, p.tick);
            self.telemetry.reason = Some("waiting for opponent");
            return self.patrol.intent(c);
        };
        self.telemetry.opponent = Some(opponent.owner);
        self.goal(
            if c.target.is_some() {
                MissionGoal::Hunt
            } else {
                MissionGoal::Watch
            },
            p.tick,
        );
        let up = (p.ship.position - p.planet.motion.position).normalized();
        let altitude = p.ship.position.distance_to(p.planet.motion.position) - p.planet.radius;
        let relative = p.ship.velocity - p.planet.motion.velocity;
        let falling = (-relative.dot(up)).max(0.0);
        if let Some(index) = self.pursuit_climb {
            let anchor = o.planets.iter().find(|planet| planet.index == index);
            let cleared = anchor.is_none_or(|planet| {
                let radial = p.ship.position - planet.motion.position;
                let relative = p.ship.velocity - planet.motion.velocity;
                radial.length() > planet.radius + PURSUIT_CLIMB_CLEARANCE
                    && -relative.dot(radial.normalized()) < 4.0
                    && o.planets.iter().all(|other| {
                        p.ship.position.distance_to(other.motion.position)
                            > other.radius + PURSUIT_CLIMB_CLEARANCE
                    })
            });
            // The opponent's range releases the climb as the ship crosses the
            // band and the band starts it again the next tick the ship sinks
            // back. The pilot's own climb carries the ship over the edge, but
            // a learned host turns its nose before it thrusts, so its leg
            // would end every few ticks at the edge with the pilot's own ticks
            // between. Its leg holds until the ship is clear of the edge.
            let edge = p.learned_control
                && altitude < 70.0 + falling * falling / 50.0 + PURSUIT_CLIMB_EDGE_HOLD;
            if cleared || (opponent.motion.position.distance_to(p.ship.position) > 300.0 && !edge) {
                self.pursuit_climb = None;
            }
        }
        if self.pursuit_climb.is_none() && altitude < 70.0 + falling * falling / 50.0 {
            self.pursuit_climb = Some(p.planet.index);
        }
        if let Some(index) = self.pursuit_climb {
            self.telemetry.reason = Some("climbing for a firing pass");
            // A learned host climbs toward a goal past the clearance, so the
            // ship is still rising when the rule above releases it.
            self.publish_climb(o, index, PURSUIT_CLIMB_CLEARANCE);
            let intent = self.guide(o, self.pursuit_climb_velocity(o, index));
            return self.pursuit_climb_laser_intent(o, intent, PursuitClimbLaserSource::Mission);
        }
        // Combat flies at the opponent knowing nothing of tanks, so it takes
        // the ship only while the line to the opponent keeps clear of every
        // tank's reach.
        if let Some(target) = c.target
            && !target.ground_occluded
            && target.motion.position.distance_to(p.ship.position) < 250.0
            && self.combat_line_clear(o, target.motion.position)
        {
            let intent = self.patrol.intent(c);
            // An inward firing turn needs more room than a grazing navigation
            // pass. Finish the climb before asking combat to aim again; merely
            // crossing its minimum clearance can repeat climb/aim forever.
            self.pursuit_climb =
                (self.patrol.telemetry().goal == "climb clear of ground").then_some(p.planet.index);
            self.telemetry.combat = Some(self.patrol.telemetry().clone());
            if self.pursuit_climb.is_some() {
                return self.pursuit_climb_laser_intent(o, intent, PursuitClimbLaserSource::Combat);
            }
            return intent;
        }
        // Approach the opponent's actual world position, including their
        // recovery location. Bounds reserve flight room; they never authorize
        // fire. A tank's reach is such a bound, so a ship waits beside it for
        // an opponent within it.
        let mut entry = opponent.motion.position + opponent.motion.velocity;
        for (position, radius) in o
            .planets
            .iter()
            .map(|planet| (planet.motion.position, planet.radius))
            .chain(o.sun.map(|sun| (sun.position, sun.radius)))
            .chain(keep_out::guards(o).map(|guard| (guard.mount, guard.route_radius)))
        {
            if entry.distance_to(position) < radius + 110.0 {
                let radial = entry - position;
                let up = if radial.length() > 0.01 {
                    radial.normalized()
                } else {
                    (p.ship.position - position).normalized()
                };
                entry = position + up * (radius + 110.0);
            }
        }
        let waypoint = self.route_waypoint(o, entry, None);
        let delta = waypoint - p.ship.position;
        self.guide(
            o,
            self.detour_velocity(o, opponent.motion.velocity)
                + delta.normalized() * (delta.length() * 0.7).min(55.0),
        )
    }
    /// The velocity of the launch climb: straight up from the planet below,
    /// or, once that climb would pass a tank's reach with another planet
    /// close by, out of the gap between the two, as a pursuit's climb goes,
    /// for the rest of the launch while the gap lasts. Straight up from the
    /// planet below would turn back across the gap where that planet
    /// changes. The ship lifts off straight up, as a capture's departure
    /// does, since its feet on the ground can keep it from leaning over, and
    /// turns out of the gap as it rises, fully by 35 units up or the middle
    /// of the gap. In a narrow gap, it caps its straight-up speed against the
    /// opposite ground and holds the turn inside [`Self::steer`]'s alignment
    /// cone while it still needs lift to reach the middle of the gap, so the
    /// first tick off the ground cannot cut thrust and drop it back onto its
    /// feet. It may go back across the gap to keep off a tank, which a
    /// pursuit's climb doesn't, having no such lift-off to hold the ship off
    /// the ground.
    fn launch_velocity(&mut self, o: &MissionObservationV1) -> Vec2 {
        let p = &o.local.combat.recovery.flight.pilot;
        let ship = p.ship.position;
        let up = (ship - p.planet.motion.position).normalized();
        let straight = p.planet.motion.velocity + up * 18.0;
        // The launch is under way since its goal was last set.
        let launch = self.telemetry.goal_since;
        if self.gap_launch != Some(launch) && !keep_out::crosses_reach(o, ship, ship + up * 70.0) {
            return straight;
        }
        let (velocity, direction, across) = self.climb_direction(o, p.planet.index);
        let Some(across) = across else {
            return straight;
        };
        self.gap_launch = Some(launch);
        let direction = keep_out::gap_side(o, ship, up, across, direction);
        let altitude = ship.distance_to(p.planet.motion.position) - p.planet.radius;
        let other_ground = o
            .planets
            .iter()
            .filter(|planet| planet.index != p.planet.index)
            .map(|planet| ship.distance_to(planet.motion.position) - planet.radius)
            .fold(f32::INFINITY, f32::min);
        let half_gap = ((altitude + other_ground) * 0.5).min(35.0);
        let climb = ((other_ground - 5.0).max(0.0) * 0.6).clamp(3.0, 18.0);
        let lift = p.planet.motion.velocity + up * climb;
        let out = velocity + direction * 18.0;
        let target = if p.landing.supported_feet > 0 {
            0.0
        } else {
            (altitude / half_gap).clamp(0.0, 1.0)
        };
        let climb_speed = (p.ship.velocity - p.planet.motion.velocity).dot(up);
        let down_g = (-p.flight_acceleration().dot(up)).max(0.0);
        let needs_lift = target > 0.0
            && target < 0.999
            && altitude + climb_speed * 0.5 - 0.125 * down_g < half_gap;
        let turned = if needs_lift {
            self.follow_launch_turn(o, lift, out, target)
        } else {
            target
        };
        lift * (1.0 - turned) + out * turned
    }
    /// Holds a gap launch's turn to what the ship's nose can follow without
    /// cutting off thrust in [`Self::steer`]. In a narrow gap, jumping straight
    /// to `target` on the first tick off the ground can put the required
    /// acceleration outside `steer`'s alignment cone (`0.97`), cutting thrust at
    /// lift-off and letting gravity pull the ship back onto its feet. When any
    /// blend in `[0, target]` lies inside the cone, takes the farthest one
    /// toward `target`; if the ship is already turned far away from the whole
    /// arc, returns `target` so it rotates at full turn rate.
    fn follow_launch_turn(
        &self,
        o: &MissionObservationV1,
        lift: Vec2,
        out: Vec2,
        target: f32,
    ) -> f32 {
        const FOLLOW_COSINE: f32 = 0.974;
        if target <= 0.0 {
            return 0.0;
        }
        let f = &o.local.combat.recovery.flight;
        let p = &f.pilot;
        let nose = Vec2::Y.rotate_radians(p.ship.angle);
        let relative = p.ship.velocity - p.planet.velocity_at(p.ship.position);
        let braking = f.flight.limits.braking(relative);
        let aligned = |t: f32| {
            let desired = lift * (1.0 - t) + out * t;
            let brake =
                desired.length() < 10.0 || p.ship.velocity.length() > desired.length() + 4.0;
            let acceleration = (desired - p.ship.velocity) * 2.0
                - p.flight_acceleration()
                - if brake { braking } else { Vec2::ZERO };
            acceleration.length_squared() <= 1e-6
                || nose.dot(acceleration.normalized()) >= FOLLOW_COSINE
        };
        if aligned(target) {
            return target;
        }
        const STEPS: usize = 16;
        let mut last_ok = None;
        for step in 0..STEPS {
            let t = target * (step as f32 / STEPS as f32);
            if aligned(t) {
                last_ok = Some(t);
            }
        }
        let Some(mut lo) = last_ok else {
            return target;
        };
        let mut hi = (lo + target / STEPS as f32).min(target);
        for _ in 0..8 {
            let mid = (lo + hi) * 0.5;
            if aligned(mid) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        lo
    }
    fn pursuit_climb_velocity(&self, o: &MissionObservationV1, index: usize) -> Vec2 {
        let (velocity, direction, _) = self.climb_direction(o, index);
        velocity + direction * 18.0
    }
    /// The pilot's own climb out of the planet `index`: the frame velocity
    /// the climb rides, the direction it lifts along, and, when that is the
    /// outward direction of a gap between two bodies rather than the
    /// planet's radial, the direction to the ship from the other body's
    /// center.
    fn climb_direction(
        &self,
        o: &MissionObservationV1,
        index: usize,
    ) -> (Vec2, Vec2, Option<Vec2>) {
        let p = &o.local.combat.recovery.flight.pilot;
        let anchor = o
            .planets
            .iter()
            .find(|planet| planet.index == index)
            .unwrap_or(&p.planet);
        let up = (p.ship.position - anchor.motion.position).normalized();
        let other = o
            .planets
            .iter()
            .filter(|planet| planet.index != anchor.index)
            .filter(|planet| {
                p.ship.position.distance_to(planet.motion.position)
                    < planet.radius + PURSUIT_CLIMB_CLEARANCE
            })
            .min_by(|a, b| {
                (p.ship.position.distance_to(a.motion.position) - a.radius)
                    .total_cmp(&(p.ship.position.distance_to(b.motion.position) - b.radius))
            });
        let Some(other) = other else {
            return (anchor.motion.velocity, up, None);
        };
        // Keep the climb's original frame across nearest-planet changes. In a
        // gap, lifting from just one body can push the ship toward the other.
        let across = (p.ship.position - other.motion.position).normalized();
        let sum = up + across;
        let velocity = (anchor.motion.velocity + other.motion.velocity) * 0.5;
        let tangent = Vec2::new(-up.y, up.x);
        let direction = if sum.length_squared() > 0.01 {
            sum.normalized()
        } else if (p.ship.velocity - velocity).dot(tangent) < 0.0 {
            -tangent
        } else {
            tangent
        };
        (velocity, direction, Some(across))
    }
    fn detour_velocity(&self, o: &MissionObservationV1, destination_velocity: Vec2) -> Vec2 {
        // Transfers, pursuit and a pod's departure can pass several moving
        // obstacles. Follow the local waypoint's frame instead of adding a
        // distant destination's velocity while circling a planet or the
        // stationary sun. An attack's travel keeps its destination's
        // velocity except on the solar detour below. In the frame of a planet
        // it rounds, a ship can fly faster along that planet's sun side and
        // into the sun's heat.
        if (matches!(
            self.telemetry.goal,
            MissionGoal::Hunt | MissionGoal::Watch | MissionGoal::Transfer | MissionGoal::Disengage
        ) || self.pod_departure.is_some()
            || self.pod_survival.fast_return.is_some())
            && let Some(avoidance) = self.telemetry.avoidance
        {
            match avoidance.obstacle {
                MissionObstacleId::Sun => return Vec2::ZERO,
                MissionObstacleId::Planet(index) => {
                    if let Some(planet) = o.planets.iter().find(|p| p.index == index) {
                        return planet.motion.velocity;
                    }
                }
                MissionObstacleId::Tank(id) => {
                    if let Some(tank) = o.tanks.iter().find(|t| t.id == id) {
                        return tank.motion.velocity;
                    }
                }
                MissionObstacleId::Turret(owner) => {
                    if let Some(turret) = o
                        .launch_sites
                        .iter()
                        .find(|s| s.owner == owner)
                        .and_then(|s| s.turret)
                    {
                        return turret.velocity;
                    }
                }
            }
        }
        if let Some((index, _)) = self.solar_detour
            && self
                .telemetry
                .avoidance
                .is_some_and(|a| a.obstacle == MissionObstacleId::Planet(index))
            && let Some(planet) = o.planets.iter().find(|p| p.index == index)
        {
            planet.motion.velocity
        } else {
            destination_velocity
        }
    }
    fn route_waypoint(
        &mut self,
        o: &MissionObservationV1,
        entry: Vec2,
        destination: Option<usize>,
    ) -> Vec2 {
        let p = &o.local.combat.recovery.flight.pilot;
        let obstacles: Vec<_> = o
            .planets
            .iter()
            .filter(|planet| Some(planet.index) != destination)
            .map(|planet| {
                (
                    MissionObstacleId::Planet(planet.index),
                    planet.motion.position,
                    planet.radius,
                )
            })
            .chain(
                o.sun
                    .map(|sun| (MissionObstacleId::Sun, sun.position, sun.radius)),
            )
            .chain(
                self.opposing_guards(o)
                    .map(|guard| (guard.obstacle, guard.mount, guard.route_radius)),
            )
            .collect();
        // Recheck each detour, since avoiding one body can obstruct a line
        // that was clear of another. Visit each body at most once per decision.
        let mut destination_point = entry;
        let mut selected = None;
        let mut visited = Vec::new();
        for _ in 0..obstacles.len() {
            let delta = destination_point - p.ship.position;
            let direction = delta.normalized();
            let encounter = |center: Vec2, radius: f32| {
                let offset = center - p.ship.position;
                // Inside a flight margin, an outward leg is already escaping
                // that body. Do not turn back merely to get around its margin.
                if offset.length() < radius + 65.0 && offset.dot(delta) <= 0.0 {
                    return f32::INFINITY;
                }
                if crate::landing_safety::distance_to_segment(
                    center,
                    p.ship.position,
                    destination_point,
                ) >= radius + 65.0
                {
                    return f32::INFINITY;
                }
                let along = offset.dot(direction);
                let perpendicular = (offset.length_squared() - along * along).max(0.0);
                (along - ((radius + 65.0).powi(2) - perpendicular).max(0.0).sqrt()).max(0.0)
            };
            let mut candidates = obstacles
                .iter()
                .filter(|(id, _, _)| !visited.contains(id))
                .filter(|(_, center, radius)| encounter(*center, *radius).is_finite());
            // Preserve an already clear local leg. If a detour crosses another
            // body, route around the first obstruction on that actual leg.
            let obstacle = if selected.is_none() {
                candidates.next()
            } else {
                candidates.min_by(|a, b| encounter(a.1, a.2).total_cmp(&encounter(b.1, b.2)))
            };
            let Some(&(id, position, radius)) = obstacle else {
                break;
            };
            let (waypoint, detour) =
                self.obstacle_waypoint(o, destination_point, id, position, radius);
            if detour.is_some() {
                self.solar_detour = detour;
            }
            selected = Some(MissionAvoidance {
                obstacle: id,
                waypoint,
            });
            visited.push(id);
            destination_point = waypoint;
        }
        self.telemetry.avoidance = selected;
        if selected.is_none() {
            self.solar_detour = None;
        }
        destination_point
    }
    fn obstacle_waypoint(
        &self,
        o: &MissionObservationV1,
        entry: Vec2,
        id: MissionObstacleId,
        position: Vec2,
        radius: f32,
    ) -> (Vec2, Option<(usize, f32)>) {
        let ship = o.local.combat.recovery.flight.pilot.ship.position;
        let radial = (ship - position).normalized();
        let toward = (entry - position).normalized();
        let angle = libm::atan2f(
            radial.x * toward.y - radial.y * toward.x,
            radial.dot(toward),
        );
        let mut turn = if angle.abs() < 0.01 {
            0.5
        } else {
            angle.clamp(-0.5, 0.5)
        };
        if let MissionObstacleId::Planet(index) = id
            && let Some((previous, side)) = self.solar_detour
            && previous == index
        {
            turn = side * 0.5;
        }
        let waypoint = position + radial.rotate_radians(turn) * (radius + 105.0);
        if let MissionObstacleId::Planet(index) = id
            && let Some(sun) = o.sun
        {
            let clearance =
                |point| crate::landing_safety::distance_to_segment(sun.position, ship, point);
            let opposite = position + radial.rotate_radians(-turn) * (radius + 105.0);
            if clearance(waypoint) < sun.radius + 36.0 && clearance(opposite) > clearance(waypoint)
            {
                return (opposite, Some((index, -turn.signum())));
            }
        }
        (waypoint, None)
    }
    fn guide(&mut self, o: &MissionObservationV1, desired_world: Vec2) -> CombatIntent {
        self.guide_with_brake(o, desired_world, false)
    }
    fn guide_with_brake(
        &mut self,
        o: &MissionObservationV1,
        desired_world: Vec2,
        force_brake: bool,
    ) -> CombatIntent {
        let (desired_world, boundary_brake) = self.boundary_guidance(o, desired_world);
        let p = &o.local.combat.recovery.flight.pilot;
        let brake = force_brake
            || boundary_brake
            || desired_world.length() < 10.0
            || p.ship.velocity.length() > desired_world.length() + 4.0;
        self.steer(o, desired_world, brake)
    }
    /// Turns and thrusts the ship toward `desired_world`, and holds its brake,
    /// which slows it against the ground of the planet below it, if `brake`.
    fn steer(
        &mut self,
        o: &MissionObservationV1,
        desired_world: Vec2,
        brake: bool,
    ) -> CombatIntent {
        let f = &o.local.combat.recovery.flight;
        let p = &f.pilot;
        let relative = p.ship.velocity - p.planet.velocity_at(p.ship.position);
        let acceleration = (desired_world - p.ship.velocity) * 2.0
            - p.flight_acceleration()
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

#[cfg(feature = "terrain-recovery")]
mod terrain_recovery;

#[cfg(test)]
mod acquisition_tests {
    use super::*;
    use engine_common::Scenario;
    use scenario_spacewars::surface_sortie::{SurfaceSortieScenario, mission::MissionObstacle};
    use std::time::Duration;

    #[test]
    fn direct_laser_window_is_opt_in_and_survives_mission_reset() {
        use crate::mission_policy::{MissionBot, MissionPolicy};
        let context = BrainReset {
            actor: PlayerId::PLAYER_1,
            episode_seed: 42,
        };
        let mut bot = MissionBot::new(MissionPolicy::ValuePlanner, context);
        assert!(bot.patrol.telemetry().laser_window_profile.is_none());
        bot = bot.with_direct_laser_window(true);
        let profile = Some(crate::combat_pilot::DIRECT_LASER_WINDOW_PROFILE);
        assert_eq!(bot.patrol.telemetry().laser_window_profile, profile);
        bot.reset(context);
        assert_eq!(bot.patrol.telemetry().laser_window_profile, profile);
        assert_eq!(bot.clone().patrol.telemetry().laser_window_profile, profile);
    }

    #[test]
    fn active_flight_checks_are_opt_in_and_survive_clone_and_reset() {
        use crate::mission_policy::{MissionBot, MissionPolicy};
        let context = BrainReset {
            actor: PlayerId::PLAYER_1,
            episode_seed: 42,
        };
        let baseline =
            MissionBot::new(MissionPolicy::ValuePlanner, context).with_powered_capture(true);
        assert!(!baseline.active_flight_checks);
        let mut bot = baseline.with_active_flight_checks(true);
        for _ in 0..2 {
            assert!(bot.active_flight_checks && bot.clone().active_flight_checks);
            assert!(bot.sensor_request().vehicle_flight.is_none());
            bot.reset(context);
        }
    }

    #[test]
    fn powered_capture_binds_sensor_and_controller_through_clone_and_reset() {
        use crate::mission_policy::{MissionBot, MissionPolicy};
        let mut state = SurfaceSortieScenario::init_material_travel(42, false);
        SurfaceSortieScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
        let context = BrainReset {
            actor: PlayerId::PLAYER_1,
            episode_seed: 42,
        };
        for enabled in [false, true] {
            let mut bot =
                MissionBot::new(MissionPolicy::ValuePlanner, context).with_powered_capture(enabled);
            for _ in 0..2 {
                let planning = if enabled {
                    ObjectivePlanning::JetpackRoundTrip
                } else {
                    ObjectivePlanning::JointRoundTrip
                };
                assert_eq!(bot.sensor_request().objective_planning, planning);
                let o = state.mission_observation_with_cadence(
                    0,
                    bot.sensor_request(),
                    Default::default(),
                );
                let capture = bot.new_capture_task(&o);
                assert_eq!(
                    capture.telemetry().policy,
                    if enabled {
                        "tactical_sortie_v12"
                    } else {
                        "tactical_sortie_v11"
                    }
                );
                let mut copy = bot.clone();
                assert_eq!(copy.intent(&o), bot.intent(&o));
                assert_eq!(copy.telemetry(), bot.telemetry());
                assert_eq!(bot.telemetry().powered_capture, enabled);
                assert_eq!(
                    serde_json::to_value(bot.telemetry())
                        .unwrap()
                        .get("powered_capture")
                        .is_some(),
                    enabled
                );
                assert_eq!(bot.descriptor().sensor_profile.contains("jetpack"), enabled);
                bot.reset(context);
            }
        }
    }

    #[test]
    #[should_panic(expected = "configure powered capture before the first intent")]
    fn powered_capture_cannot_change_an_active_controller() {
        use crate::mission_policy::{MissionBot, MissionPolicy};
        let state = SurfaceSortieScenario::init_material_travel(42, false);
        let mut bot = MissionBot::new(
            MissionPolicy::ValuePlanner,
            BrainReset {
                actor: PlayerId::PLAYER_1,
                episode_seed: 42,
            },
        );
        bot.intent(&state.mission_observation(0, None));
        let _ = bot.with_powered_capture(true);
    }

    #[test]
    fn cover_retry_option_reaches_new_capture_tasks_and_survives_mission_reset() {
        use crate::mission_policy::{MissionBot, MissionPolicy};
        let mut state = SurfaceSortieScenario::init_material_travel(42, false);
        SurfaceSortieScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
        let o = state.mission_observation(0, None);
        let context = BrainReset {
            actor: o.local.combat.recovery.flight.pilot.owner,
            episode_seed: 42,
        };
        for enabled in [false, true] {
            let mut bot = MissionBot::new(MissionPolicy::ValuePlanner, context)
                .with_cover_retry_cooldown(enabled);
            for _ in 0..2 {
                let capture = bot.new_capture_task(&o);
                assert_eq!(capture.telemetry().cover_retry_cooldown.is_some(), enabled);
                if enabled {
                    let memory = capture.telemetry().cover_retry_cooldown.as_ref().unwrap();
                    assert!(memory.rejected.is_empty());
                    assert_eq!(memory.blocked_selections, 0);
                }
                bot.reset(context);
            }
        }
    }

    #[test]
    fn cover_response_option_reaches_new_capture_tasks_and_survives_mission_reset() {
        use crate::mission_policy::{MissionBot, MissionPolicy};
        let mut state = SurfaceSortieScenario::init_material_travel(42, false);
        SurfaceSortieScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
        let o = state.mission_observation(0, None);
        let context = BrainReset {
            actor: o.local.combat.recovery.flight.pilot.owner,
            episode_seed: 42,
        };
        for enabled in [false, true] {
            let mut bot =
                MissionBot::new(MissionPolicy::ValuePlanner, context).with_cover_response(enabled);
            for _ in 0..2 {
                let capture = bot.new_capture_task(&o);
                assert_eq!(capture.telemetry().cover_response.is_some(), enabled);
                if enabled {
                    let memory = capture.telemetry().cover_response.as_ref().unwrap();
                    assert!(memory.search.is_none());
                    assert_eq!(memory.failures, 0);
                }
                bot.reset(context);
            }
        }
    }

    #[test]
    fn initial_cover_option_reaches_capture_tasks_and_resets_without_progress() {
        use crate::mission_policy::{MissionBot, MissionPolicy};
        let mut state = SurfaceSortieScenario::init_material_travel(42, false);
        SurfaceSortieScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
        let o = state.mission_observation(0, None);
        let context = BrainReset {
            actor: o.local.combat.recovery.flight.pilot.owner,
            episode_seed: 42,
        };
        for enabled in [false, true] {
            let mut bot = MissionBot::new(MissionPolicy::ValuePlanner, context)
                .with_cover_response(true)
                .with_initial_cover(enabled);
            for _ in 0..2 {
                let mut capture = bot.new_capture_task(&o);
                assert_eq!(capture.telemetry().initial_cover.is_some(), enabled);
                capture.intent(&o.local);
                capture.reset(context);
                assert_eq!(
                    capture.telemetry().initial_cover,
                    enabled.then(crate::tactical_sortie::InitialCover::default)
                );
                bot.reset(context);
            }
        }
    }

    #[test]
    fn actual_route_recovery_reaches_capture_tasks_and_resets_without_progress() {
        use crate::mission_policy::{MissionBot, MissionPolicy};
        let mut state = SurfaceSortieScenario::init_material_travel(42, false);
        SurfaceSortieScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
        let o = state.mission_observation(0, None);
        let context = BrainReset {
            actor: o.local.combat.recovery.flight.pilot.owner,
            episode_seed: 42,
        };
        for enabled in [false, true] {
            let mut bot = MissionBot::new(MissionPolicy::ValuePlanner, context)
                .with_actual_route_recovery(enabled);
            for _ in 0..2 {
                let mut capture = bot.new_capture_task(&o);
                assert_eq!(capture.telemetry().actual_route_recovery.is_some(), enabled);
                capture.intent(&o.local);
                capture.reset(context);
                assert_eq!(
                    capture.telemetry().actual_route_recovery,
                    enabled.then(crate::tactical_sortie::ActualRouteRecovery::default)
                );
                bot = bot.clone();
                bot.reset(context);
            }
        }
    }

    #[test]
    #[should_panic]
    fn initial_cover_requires_an_enabled_cover_response() {
        use crate::mission_policy::{MissionBot, MissionPolicy};
        MissionBot::new(
            MissionPolicy::ValuePlanner,
            BrainReset {
                actor: PlayerId::PLAYER_1,
                episode_seed: 42,
            },
        )
        .with_initial_cover(true);
    }

    #[test]
    fn acquisition_failure_defers_the_planet_and_solar_escape_keeps_priority() {
        let mut state = SurfaceSortieScenario::init_material_travel(42, false);
        SurfaceSortieScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
        let mut o = state.mission_observation(0, None);
        o.sun = None;
        o.local.sun = None;
        o.opponent = None;
        o.local.combat.target = None;
        for planet in &mut o.planets {
            planet.claim.as_mut().unwrap().owner = None;
        }
        let p = &mut o.local.combat.recovery.flight.pilot;
        p.tick = 100;
        p.controls_armed = true;
        p.queries_ready = true;
        p.ship.position = p.planet.motion.position + Vec2::Y * (p.planet.radius + 80.0);
        p.ship.velocity = p.planet.motion.velocity;
        let planet = p.planet.index;
        let context = BrainReset {
            actor: p.owner,
            episode_seed: 42,
        };
        let mut bot = MaterialMissionPilot::new(context);
        bot.bounded_acquisition = true;
        bot.telemetry.target = Some(planet);
        bot.selected_tick = p.tick;
        bot.progress_tick = p.tick;
        bot.intent(&o);
        let wait = bot
            .telemetry
            .capture
            .as_ref()
            .unwrap()
            .acquisition_wait
            .unwrap();
        assert_eq!(wait.started_tick, 100);
        let mut solar = bot.clone();
        o.local.combat.recovery.flight.pilot.tick = wait.deadline_tick;
        let mut hot = o.clone();
        hot.sun = Some(MissionObstacle {
            position: hot.local.combat.recovery.flight.pilot.ship.position + Vec2::X,
            radius: 200.0,
        });
        let escape = solar.intent(&hot);
        assert_eq!(solar.telemetry.goal, MissionGoal::AvoidSun);
        assert_eq!(escape.weapons, Default::default());
        assert!(solar.telemetry.capture.as_ref().unwrap().failure.is_none());
        assert_eq!(
            solar
                .telemetry
                .capture
                .as_ref()
                .unwrap()
                .acquisition_wait
                .unwrap()
                .deadline_tick,
            wait.deadline_tick
        );

        bot.intent(&o);
        assert_eq!(
            bot.telemetry.capture.as_ref().unwrap().failure,
            Some("landing site acquisition deadline exhausted")
        );
        assert_eq!(bot.telemetry.capture.as_ref().unwrap().replans, 0);
        o.local.combat.recovery.flight.pilot.tick += 1;
        bot.intent(&o);
        assert_eq!(bot.telemetry.target, None);
        assert_eq!(
            bot.deferred,
            vec![(planet, wait.deadline_tick + 1 + 30 * 60)]
        );
        o.local.combat.recovery.flight.pilot.tick += 1;
        bot.intent(&o);
        assert_ne!(bot.telemetry.target, Some(planet));
        bot.reset(context);
        assert!(bot.bounded_acquisition);
        assert!(bot.capture.is_none());
        assert!(bot.deferred.is_empty());
    }
}

#[cfg(test)]
mod solar_route_tests {
    use super::*;
    use engine_common::Scenario;
    use scenario_spacewars::{
        PlayerId,
        surface_sortie::{SurfaceSortieScenario, mission::MissionObstacle},
    };
    use std::time::Duration;

    #[test]
    fn a_clear_destination_line_does_not_make_its_planet_detour_clear() {
        let mut state = SurfaceSortieScenario::init_material_travel(42, false);
        SurfaceSortieScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
        let mut o = state.mission_observation(0, None);
        o.local.combat.recovery.flight.pilot.ship.position = Vec2::ZERO;
        o.planets.truncate(1);
        o.planets[0].motion.position = Vec2::new(200.0, 100.0);
        o.planets[0].radius = 60.0;
        o.sun = Some(MissionObstacle {
            position: Vec2::new(60.0, -90.0),
            radius: 10.0,
        });
        let entry = Vec2::new(1000.0, 0.0);
        let clearance = |center, waypoint| {
            crate::landing_safety::distance_to_segment(center, Vec2::ZERO, waypoint)
        };
        let sun = o.sun.unwrap();
        assert!(clearance(sun.position, entry) > sun.radius + 65.0);
        let mut brain = MaterialMissionPilot::new(BrainReset {
            actor: PlayerId::PLAYER_1,
            episode_seed: 42,
        });
        brain.telemetry.goal = MissionGoal::Transfer;
        let (unchecked, _) = brain.obstacle_waypoint(
            &o,
            entry,
            MissionObstacleId::Planet(0),
            o.planets[0].motion.position,
            60.0,
        );
        assert!(clearance(sun.position, unchecked) < sun.radius + 65.0);
        let waypoint = brain.route_waypoint(&o, entry, None);
        assert_eq!(
            brain.telemetry.avoidance.unwrap().obstacle,
            MissionObstacleId::Sun
        );
        assert!(clearance(sun.position, waypoint) > sun.radius + 65.0);
        assert!(clearance(o.planets[0].motion.position, waypoint) > 125.0);
        assert_eq!(brain.detour_velocity(&o, Vec2::X * 20.0), Vec2::ZERO);
    }

    #[test]
    fn pursuit_climbs_clear_of_both_planets_across_approach_frame_changes() {
        let mut state = SurfaceSortieScenario::init_material_travel(42, false);
        SurfaceSortieScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
        let mut o = state.mission_observation(0, None);
        o.sun = None;
        o.local.combat.target = None;
        for (planet, x) in o.planets.iter_mut().zip([-115.0, 115.0]) {
            planet.motion.position = Vec2::new(x, 0.0);
            planet.motion.velocity = Vec2::new(2.0, 3.0);
            planet.motion.spin = 0.0;
            planet.radius = 60.0;
        }
        let position = Vec2::new(0.0, 20.0);
        {
            // A ship in flight between the planets, as a learned host's leg
            // requires.
            let f = &mut o.local.combat.recovery.flight;
            f.flight.enabled = true;
            let p = &mut f.pilot;
            p.ship.position = position;
            p.ship.velocity = Vec2::new(2.0, 3.0);
            p.controls_armed = true;
            p.ship_available = true;
            p.ship_form = ShipForm::Ship;
            p.landing.supported_feet = 0;
        }
        o.opponent.as_mut().unwrap().motion.position = position + Vec2::Y * 100.0;
        let context = BrainReset {
            actor: PlayerId::PLAYER_1,
            episode_seed: 42,
        };
        let mut brain = MaterialMissionPilot::new(context);
        brain.configure_learned_transfer(true);
        assert!(matches!(
            o.local.combat.recovery.flight.pilot.location,
            PilotLocation::Aboard(_)
        ));
        let started = o.local.combat.recovery.flight.pilot.tick;
        for frame in [0, 1, 0, 1] {
            o.local.combat.recovery.flight.pilot.planet = o.planets[frame].clone();
            let before = o.clone();
            let mut copy = brain.clone();
            let intent = brain.hunt(&o);
            assert_eq!(intent, copy.hunt(&o));
            assert_eq!(o, before);
            assert_eq!(brain.pursuit_climb, Some(0));
            assert_eq!(brain.telemetry.reason, Some("climbing for a firing pass"));
            assert_eq!(intent.weapons, Default::default());
            let velocity = brain.pursuit_climb_velocity(&o, 0);
            assert!((velocity - Vec2::new(2.0, 21.0)).length() < 0.001);
            for planet in &o.planets {
                assert!(
                    (velocity - planet.motion.velocity)
                        .dot((position - planet.motion.position).normalized())
                        > 0.0
                );
            }
            // The climb is a leg for a learned host, one leg across the
            // frame changes, anchored on the planet the climb began on and
            // lifting out of the gap by the altitude still to climb from that
            // planet plus 60, riding the frame between the bodies.
            let leg = brain.flight_leg().expect("the climb is a leg");
            assert_eq!(
                (leg.kind, leg.target, leg.started_tick),
                (LegKind::Climb, 0, started)
            );
            let above = position.distance_to(o.planets[0].motion.position) - 60.0;
            let goal = position + Vec2::Y * (140.0 - above + 60.0);
            assert!(leg.goal.distance_to(goal) < 0.001, "{:?}", leg.goal);
            assert!((leg.distance - (140.0 - above + 60.0)).abs() < 0.001);
            assert_eq!(leg.goal_velocity, Vec2::new(2.0, 3.0));
            o.local.combat.recovery.flight.pilot.tick += 1;
        }
        // Once both bodies are clear, pursuit may resume without a new timer,
        // and the climb's leg is withdrawn.
        o.local.combat.recovery.flight.pilot.ship.position = Vec2::Y * 300.0;
        o.local.combat.recovery.flight.pilot.ship.velocity = Vec2::new(2.0, 21.0);
        o.opponent.as_mut().unwrap().motion.position = Vec2::Y * 400.0;
        brain.leg = None;
        brain.hunt(&o);
        assert_eq!(brain.pursuit_climb, None);
        assert_eq!(brain.flight_leg(), None);
        brain.pursuit_climb = Some(0);
        brain.reset(context);
        assert_eq!(brain.pursuit_climb, None);
        assert_eq!(brain.flight_leg(), None);
    }

    #[test]
    fn pursuit_midpoint_escape_keeps_tangential_motion() {
        let mut state = SurfaceSortieScenario::init_material_travel(42, false);
        SurfaceSortieScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
        let mut o = state.mission_observation(0, None);
        for (planet, x) in o.planets.iter_mut().zip([-115.0, 115.0]) {
            planet.motion.position = Vec2::new(x, 0.0);
            planet.motion.velocity = Vec2::ZERO;
            planet.radius = 60.0;
        }
        o.local.combat.recovery.flight.pilot.ship.position = Vec2::ZERO;
        let brain = MaterialMissionPilot::new(BrainReset {
            actor: PlayerId::PLAYER_1,
            episode_seed: 42,
        });
        for side in [-1.0, 1.0] {
            o.local.combat.recovery.flight.pilot.ship.velocity = Vec2::Y * side;
            assert_eq!(brain.pursuit_climb_velocity(&o, 0), Vec2::Y * (18.0 * side));
            assert_eq!(brain.pursuit_climb_velocity(&o, 1), Vec2::Y * (18.0 * side));
        }
    }

    #[test]
    fn travel_routes_around_the_first_obstacle_independent_of_world_order() {
        let mut state = SurfaceSortieScenario::init_material_travel(42, false);
        SurfaceSortieScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
        let original = state.mission_observation(0, None);
        for (goal, sun) in [MissionGoal::Hunt, MissionGoal::Watch, MissionGoal::Transfer]
            .into_iter()
            .flat_map(|goal| [false, true].map(|sun| (goal, sun)))
        {
            let mut o = original.clone();
            o.local.combat.recovery.flight.pilot.ship.position = Vec2::ZERO;
            for (planet, x) in o.planets.iter_mut().zip([800.0, 200.0]) {
                planet.motion.position = Vec2::new(x, 0.0);
                planet.radius = 60.0;
            }
            o.sun = None;
            let expected = if sun {
                o.planets.truncate(1);
                o.sun = Some(MissionObstacle {
                    position: Vec2::new(200.0, 0.0),
                    radius: 60.0,
                });
                MissionObstacleId::Sun
            } else {
                MissionObstacleId::Planet(1)
            };
            let mut brain = MaterialMissionPilot::new(BrainReset {
                actor: PlayerId::PLAYER_1,
                episode_seed: 42,
            });
            brain.telemetry.goal = goal;
            let entry = Vec2::new(1000.0, 0.0);
            let waypoint = brain.route_waypoint(&o, entry, None);
            assert_eq!(brain.telemetry.avoidance.unwrap().obstacle, expected);
            assert!(
                crate::landing_safety::distance_to_segment(
                    Vec2::new(200.0, 0.0),
                    Vec2::ZERO,
                    waypoint
                ) > 125.0
            );
            o.planets.reverse();
            assert_eq!(brain.route_waypoint(&o, entry, None), waypoint);
        }
    }

    #[test]
    fn solar_detour_stays_on_the_clear_side_and_tracks_the_obstructing_planet() {
        let mut state = SurfaceSortieScenario::init_material_travel(42, false);
        SurfaceSortieScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
        let mut o = state.mission_observation(0, None);
        o.sun = Some(MissionObstacle {
            position: Vec2::ZERO,
            radius: 198.0,
        });
        o.planets.truncate(1);
        o.planets[0].motion.position = Vec2::new(320.0, 0.0);
        o.planets[0].motion.velocity = Vec2::new(4.0, 3.0);
        o.planets[0].radius = 60.0;
        let center = o.planets[0].motion.position;
        o.local.combat.recovery.flight.pilot.ship.position =
            center + Vec2::X.rotate_radians(130_f32.to_radians()) * 120.0;
        let context = BrainReset {
            actor: PlayerId::PLAYER_1,
            episode_seed: 42,
        };
        let mut brain = MaterialMissionPilot::new(context);
        let first = brain.route_waypoint(&o, center - Vec2::X * 20.0, Some(1));
        assert_eq!(brain.solar_detour, Some((0, -1.0)));
        assert!(
            crate::landing_safety::distance_to_segment(
                Vec2::ZERO,
                o.local.combat.recovery.flight.pilot.ship.position,
                first
            ) > 234.0
        );
        let next = brain.route_waypoint(&o, center + Vec2::X * 20.0, Some(1));
        assert_eq!(first, next);
        assert_eq!(
            brain.detour_velocity(&o, Vec2::X * -50.0),
            Vec2::new(4.0, 3.0)
        );
        o.local.combat.recovery.flight.pilot.ship.position = center + Vec2::X * 200.0;
        let clear = o.local.combat.recovery.flight.pilot.ship.position + Vec2::X * 100.0;
        assert_eq!(brain.route_waypoint(&o, clear, Some(1)), clear);
        assert_eq!(brain.solar_detour, None);
        for goal in [MissionGoal::Hunt, MissionGoal::Watch, MissionGoal::Transfer] {
            brain.telemetry.goal = goal;
            brain.telemetry.avoidance = Some(MissionAvoidance {
                obstacle: MissionObstacleId::Planet(0),
                waypoint: first,
            });
            assert_eq!(
                brain.detour_velocity(&o, Vec2::X * -50.0),
                Vec2::new(4.0, 3.0)
            );
            brain.telemetry.avoidance = Some(MissionAvoidance {
                obstacle: MissionObstacleId::Sun,
                waypoint: first,
            });
            assert_eq!(brain.detour_velocity(&o, Vec2::X * -50.0), Vec2::ZERO);
            brain.telemetry.avoidance = None;
            assert_eq!(brain.detour_velocity(&o, Vec2::X * -50.0), Vec2::X * -50.0);
        }
        brain.reset(context);
        assert_eq!(brain.solar_detour, None);
    }
}
