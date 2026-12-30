//! Opt-in shared-world pilot/vehicle experiment. Not the ordinary capture game.

use super::*;
use engine_rapier::{
    spaceling::{
        SpacelingAssembly, SpacelingBalance, SpacelingControl, SpacelingSnapshot, SpacelingSpec,
    },
    world::{BodyId as PhysicsBodyId, PhysicsId},
};

use crate::tanks::{TankId, TankLease};

pub mod asteroids;
mod base_service;
mod base_sites;
pub use base_service::{BaseService, CareStatus, ENERGY_PER_HEALTH, HEALING_PER_SECOND};
mod construction;
pub use construction::{BASE_BUILD_TIME, BaseChange, BaseEvent, BasePhase, BaseProject};
pub mod camera;
pub use base_sites::{BaseSearch, SiteStatus};
mod claim;
pub mod claim_footing;
pub mod combat;
pub mod comparison;
pub mod compatibility;
pub mod destination_cover;
pub mod evergreen;
pub use evergreen::{
    EVERGREEN_CROSSCUT_SECONDS, EVERGREEN_FUEL_BLOCK_MASS, EVERGREEN_FUEL_MIN_MASS,
    EVERGREEN_PRUNE_SECONDS, EVERGREEN_SAW_REACH, EvergreenCutKind, EvergreenCutObservation,
    EvergreenOffcutObservation, EvergreenTreeObservation, MAX_PLANETARY_TREES,
};
mod field_trial;
pub use field_trial::FieldBuildObservation;
pub(crate) mod foundry;
pub use foundry::{FoundryObservation, FoundryRecipe};
pub(crate) mod heavy_launch;
pub use engine_rapier::spaceling::shelter::crew_launch::{CrewLaunchStage, CrewLauncher};
pub use heavy_launch::{
    BASE_REPAIR_ENERGY_PER_HP, CanopyObservation, FOUNDRY_BASE_REPAIR_RATE, FOUNDRY_REPAIR_RANGE,
    FOUNDRY_REPAIR_RATE, FieldRepairObservation, FieldRescueLauncher, FieldRescueStage,
    ForwardOutpostBuilder, ForwardOutpostDeployObservation, ForwardOutpostObservation,
    ForwardOutpostStage, FoundryLauncher, FoundryStage, HeavyLaunchObservation, IsruRescueLauncher,
    IsruRescueStage, MAX_FORWARD_OUTPOSTS, OUTPOST_DEPLOY_SECONDS, OUTPOST_SHIP_RANGE,
    PlanetaryDoctrine, RendezvousLauncher, RendezvousStage, ScratchPadLauncher, ScratchPadStage,
    TurretObservation,
};
pub(crate) mod launch;
pub use engine_rapier::spaceling::shelter::launch::{LaunchStage, Launcher};
pub use launch::{LaunchObservation, TankObservation};
pub(crate) mod workshop;
pub use workshop::WorkshopObservation;
pub mod flight;
pub mod flight_calibration;
pub mod flight_environment;
pub mod flight_policy_observation;
pub mod flight_sensing;
pub mod free_flight;
pub mod garrison;
pub mod grass;
mod grip_trial;
pub use grip_trial::HatchTrial;
mod ground_diagnostics;
pub mod ground_navigation;
pub mod ground_posture;
mod hand;
pub use hand::SurfaceHand;
pub mod hud;
pub mod impact;
pub mod jetpack;
mod landing;
mod landing_diagnostics;
pub mod landing_gear;
pub mod landing_objective;
pub mod live_planning;
pub mod match_rules;
pub use match_rules::{
    MatchEndReason, MatchObservation, MatchOutcome, MatchRoster, MatchRosterObservation,
    SideStanding, default_match_time_limit,
};
mod material;
pub mod mission;
pub(crate) mod motion;
mod outpost;
pub mod pilot;
pub mod pod_righting;
mod polar;
mod profiles;
pub mod projectile_diagnostics;
mod query_footprint;
pub mod rebuild_placement;
mod recovery;
pub mod recovery_sensors;
mod render;
pub use render::{ATMOSPHERE_BANDS, ATMOSPHERE_LAYER};
pub mod return_trial;
pub mod salvage;
pub use salvage::{
    BOOSTER_SCRAP_MASS, DEFENSE_SCRAP_MASS, DEFENSE_SPALL_SHARD_MASS, DEFENSE_WRECK_MASS,
    HEAVY_WRECK_MASS, SALVAGE_INGOT_MASS, SALVAGE_PLATE_MASS, SHIP_WRECK_MAX_ALTITUDE,
    SalvageIngotObservation, SalvageObservation, SalvageScrapObservation, SalvageTargetKind,
    TORCH_CUT_DRAIN_PER_SEC, TORCH_CUT_SECONDS, TORCH_MIN_SUIT_ENERGY, TORCH_REACH_RANGE,
    WreckKind, WreckObservation,
};
mod scene;
pub use scene::{SurfaceScenePlanet, SurfaceSceneSeat, SurfaceSceneSnapshot};
#[cfg(feature = "sensor-profile")]
pub mod sensor_profile;
pub mod ship_episode;
pub mod ship_training;
pub(crate) mod solar;
pub mod surface_forces;
mod tank_access;
mod tank_assembly;
pub use tank_assembly::{
    TANK_CANDIDATES, TANK_RETRY, TANK_SEARCH_WORK, TankAdmissionError, TankSearch,
};
mod tank_control;
pub use tank_control::SurfaceTankAction;
mod tank_production;
pub use tank_production::{TankJob, TankLossReason, TankProduction, TankRecipe, TankWait};
pub mod transfer_environment;
mod travel;
pub use claim::{
    PlanetClaimObservation, PlanetClaimPhase, PlanetClaimStatus, PlanetFlagObservation,
};
pub use flight::{SurfaceFlightAction, SurfaceWingAction};
pub use landing::{LandingPhase, LandingTelemetry};
pub use material::{SurfaceMiningAction, SurfaceMiningObservation, dirt_config};
pub use motion::{SurfaceMotionMetrics, SurfaceMotionObservation, SurfaceMotionPreset};
pub use outpost::{CaptureStatus, OutpostId, OutpostObservation, RepairStatus};
pub use profiles::GeneratedSurfaceProfile;
pub use recovery::{SurfaceRecoveryObservation, SurfaceRecoveryStatus};
pub use solar::{SolarExposure, SolarHazard};
#[cfg(test)]
mod tests;

const CONTROL_V2: u32 = 0x5355_0002;
pub(super) fn pilot_physics_id(player: PlayerId) -> PhysicsId {
    PhysicsId::new(40_000 + player.index() as u64)
}
const SURFACE_RADIUS: f32 = 60.0;
const BOARDING_RANGE: f32 = 3.0;
/// Microgravity EVA boarding envelope around either real hull hatch `(±8, -5)`
/// of a live orbiting Spacewars starship.
pub(super) const ORBITAL_BOARDING_RANGE: f32 = 5.0;
pub(super) const ORBITAL_BOARDING_SPEED: f32 = 8.0;
pub(super) const ORBITAL_MIN_ALTITUDE: f32 = 20.0;

// Index zero remains the normal exit. Index one mirrors it across the hull.
fn hatch_offset(form: ShipForm, side: usize) -> Vec2 {
    let offset = if form == ShipForm::Ship {
        Vec2::new(8.0, -5.0)
    } else {
        Vec2::new(2.8, -0.65)
    };
    Vec2::new(offset.x * [1.0, -1.0][side], offset.y)
}
const SETTLED_SPEED: f32 = 2.0;

pub struct SurfaceSortieScenario;

/// Persistent creature identity, including while there is no external body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct SpacelingId(pub u64);

/// Vehicle identity is independent of the owning player and occupying creature.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct VehicleId(pub usize);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PilotLocation {
    Aboard(VehicleId),
    OnFoot,
    /// In its own tank.
    InTank(TankId),
}

/// What a pilot occupies. Only a pilot out on foot has an external body.
// There is one per pilot, so the body is inline rather than boxed.
#[allow(clippy::large_enum_variant)]
#[derive(Clone)]
enum Occupancy {
    /// Out on foot, in its external body.
    OnFoot(SpacelingAssembly),
    /// Aboard its own ship, or the escape pod that ship became.
    Ship,
    /// Aboard its own tank, whose lease it holds.
    Tank(TankId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TransferResult {
    Ready,
    Exited,
    Boarded,
    ShipNotSettled,
    ExitBlocked,
    TooFar,
    MustBeSupported,
    VehicleUnavailable,
    /// The pilot asked its tank to brake, and waits for it and itself to
    /// settle.
    BoardingRequested,
    /// The pilot called off its request to board.
    BoardingCanceled,
    /// The tank or the pilot didn't settle while the request waited.
    BoardingTimedOut,
    TankNotSettled,
    /// The tank the pilot waited to board was destroyed.
    TankLost,
}

impl TransferResult {
    pub fn label(self) -> &'static str {
        match self {
            Self::Ready => "Ready for a surface sortie",
            Self::Exited => "Disembarked; B / X boards at the access marker",
            Self::Boarded => "Aboard the same ship; ready to pilot",
            Self::ShipNotSettled => "Land rear-first and settle before entering or exiting",
            Self::ExitBlocked => "Surface access blocked; no safe exit",
            Self::TooFar => "Return to either cyan hatch beside the landed ship",
            Self::MustBeSupported => "Stand and settle at the access marker to board",
            Self::VehicleUnavailable => "Vehicle unavailable; restart this experiment",
            Self::BoardingRequested => "Tank braking; stand still at its hatch",
            Self::BoardingCanceled => "Boarding canceled",
            Self::BoardingTimedOut => "The tank wasn't ready in time; B / X to try again",
            Self::TankNotSettled => "The tank must stand still to get in or out",
            Self::TankLost => "The tank was destroyed",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SurfaceSortieAction {
    pub horizontal: f32,
    /// Thrust aboard; fresh-press jump on foot.
    pub primary_held: bool,
    pub interact_held: bool,
    /// Brake aboard. A fresh press on foot grips, releases or picks up a seed.
    pub brake_held: bool,
    /// Hold on foot to plant/raise your planet flag or haul down a rival's.
    pub claim_held: bool,
}

impl SurfaceSortieAction {
    pub fn encode(self, player: PlayerId) -> Action {
        let mut payload = self.horizontal.to_le_bytes().to_vec();
        payload.extend([
            self.primary_held as u8,
            self.interact_held as u8,
            self.brake_held as u8,
        ]);
        payload.push(player.index() as u8);
        payload.push(self.claim_held as u8);
        Action::scenario(CONTROL_V2, payload)
    }

    pub fn decode(action: &Action) -> Option<(PlayerId, Self)> {
        let Action::Scenario {
            kind: CONTROL_V2,
            payload,
        } = action
        else {
            return None;
        };
        if !matches!(payload.len(), 8 | 9)
            || payload[4..7].iter().any(|&value| value > 1)
            || payload.get(8).is_some_and(|&value| value > 1)
        {
            return None;
        }
        let horizontal = f32::from_le_bytes(payload[..4].try_into().ok()?);
        let player = PlayerId::from_index(payload[7] as usize)?;
        horizontal.is_finite().then_some((
            player,
            Self {
                horizontal: horizontal.clamp(-1.0, 1.0),
                primary_held: payload[4] != 0,
                interact_held: payload[5] != 0,
                brake_held: payload[6] != 0,
                claim_held: payload.get(8).is_some_and(|&value| value != 0),
            },
        ))
    }
}

#[derive(Clone)]
pub struct SurfaceSortieState {
    surface_comparison: Option<engine_terrain::TerrainSurface>,
    grip_trial: bool,
    pub(crate) world: SpacewarsState,
    motion_preset: SurfaceMotionPreset,
    generated_case: Option<compatibility::GeneratedSurfaceCase>,
    pub(crate) pilots: Vec<SurfacePilot>,
    pub(crate) outposts: Vec<outpost::SurfaceOutpost>,
    claims: Vec<claim::SurfacePlanetClaim>,
    base_sites: base_sites::Requests,
    construction: Option<construction::Construction>,
    production: Option<tank_production::Production>,
    surface_forces: surface_forces::SurfaceForces,
    mining: Option<material::SurfaceMining>,
    grass: Option<Box<grass::Bed>>,
    planting: Option<Box<grass::MatchPlanting>>,
    damage: impact::SurfaceDamageState,
    asteroids: asteroids::AsteroidPressure,
    round: Option<match_rules::MatchRound>,
    garrison: Option<garrison::Garrison>,
    #[cfg(feature = "sensor-profile")]
    rebuild_local_forecasts: Option<Vec<rebuild_placement::RebuildLocalForecast>>,
    #[cfg(feature = "sensor-profile")]
    rebuild_selection: Option<rebuild_placement::selection::SelectionState>,
    #[cfg(feature = "sensor-profile")]
    rebuild_preview_events: Vec<serde_json::Value>,
}

#[derive(Clone)]
pub(super) struct SurfacePilot {
    motion_metrics: SurfaceMotionMetrics,
    idle_anchor: Option<(bool, Vec2)>,
    input: SurfaceSortieAction,
    flight_input: Option<SurfaceFlightAction>,
    interact_was_held: bool,
    brake_was_held: bool,
    missed_grip: Option<u64>,
    /// Belongs to the pilot through transfers, even when the suit has no body.
    carried_seed: Option<grass::CarriedSeed>,
    last_sowing_tick: Option<u64>,
    fastening: Option<engine_rapier::spaceling::shelter::build::Fastening>,
    pub(crate) controls_armed: bool,
    tank_input: tank_control::TankInputSource,
    wing_input: bool,
    flight_enabled: bool,
    flight_control_mode: flight::FlightControlMode,
    pub(super) combat: Option<combat::CombatSeat>,
    vitals: Option<match_rules::PilotVitals>,
    care: base_service::PilotCare,
    damage: impact::SurfaceDamageObservation,
    transfers: u64,
    last_transfer: TransferResult,
    /// Presentation-only age of the last transfer attempt; not a gameplay gate.
    last_transfer_tick: Option<u64>,
    landing: LandingTelemetry,
    landing_gear: landing_gear::LandingGear,
    pod_righting: pod_righting::PodRightingState,
    recovery: Option<recovery::SurfaceRecovery>,
    rebuild_refinement: bool,
    rebuild_contact_frame: bool,
    rebuild_radial_placement: bool,
    #[cfg(feature = "sensor-profile")]
    rebuild_preview_normal: Option<rebuild_placement::RebuildPreviewNormal>,
    rebuild_support_alignment: bool,
    id: SpacelingId,
    pub(super) owner: PlayerId,
    /// The pilot's own ship, or the escape pod it became, regardless of what
    /// the pilot occupies.
    vehicle: VehicleId,
    /// Approach frame, not proof of contact or permission to board/repair.
    pub(crate) planet: usize,
    travel_enabled: bool,
    occupancy: Occupancy,
    /// The pilot's request to board its tank, while it waits.
    tank_boarding: Option<tank_access::TankBoarding>,
    /// The six pieces awaiting this seat's release at the end of the damage step.
    pub(super) pending_wreck: Vec<DebrisState>,
    pub(crate) control: SpacelingControl,
    gravity: Vec2,
    facing: f32,
    jetpack_charge: Option<f32>,
    gait_phase: f32,
    pub(super) ship_gravity_delta: Vec2,
    pub(super) outpost_kit_loaded: bool,
    pub(super) outpost_deploy_elapsed: f32,
    pub(super) field_repair: Option<heavy_launch::outpost::FieldRepairObservation>,
    pub(super) salvage_cut: Option<salvage::ActiveTorchCut>,
    pub(super) evergreen_cut: Option<evergreen::ActiveEvergreenCut>,
}

impl SurfacePilot {
    fn new(owner: PlayerId, planet: usize, travel_enabled: bool) -> Self {
        Self {
            id: SpacelingId(owner.index() as u64 + 1),
            owner,
            vehicle: VehicleId(owner.index()),
            planet,
            travel_enabled,
            occupancy: Occupancy::Ship,
            tank_boarding: None,
            pending_wreck: Vec::new(),
            control: SpacelingControl::default(),
            gravity: Vec2::ZERO,
            facing: 1.0,
            jetpack_charge: None,
            gait_phase: 0.0,
            ship_gravity_delta: Vec2::ZERO,
            outpost_kit_loaded: false,
            outpost_deploy_elapsed: 0.0,
            field_repair: None,
            salvage_cut: None,
            evergreen_cut: None,
            motion_metrics: SurfaceMotionMetrics::default(),
            idle_anchor: None,
            input: SurfaceSortieAction::default(),
            flight_input: None,
            interact_was_held: false,
            brake_was_held: false,
            missed_grip: None,
            carried_seed: None,
            last_sowing_tick: None,
            fastening: None,
            controls_armed: false,
            tank_input: tank_control::TankInputSource::default(),
            wing_input: false,
            flight_enabled: false,
            flight_control_mode: flight::FlightControlMode::default(),
            combat: None,
            vitals: None,
            care: Default::default(),
            damage: impact::SurfaceDamageObservation::default(),
            transfers: 0,
            last_transfer: TransferResult::Ready,
            last_transfer_tick: None,
            landing: LandingTelemetry::default(),
            landing_gear: landing_gear::LandingGear::default(),
            pod_righting: pod_righting::PodRightingState::default(),
            recovery: None,
            rebuild_refinement: false,
            rebuild_contact_frame: false,
            rebuild_radial_placement: false,
            #[cfg(feature = "sensor-profile")]
            rebuild_preview_normal: None,
            rebuild_support_alignment: false,
        }
    }

    /// Passive normal-scale comparison actor for the shared tank fixture.
    pub(super) fn tank_comparison(world: &mut SpacewarsState) -> Self {
        Self::standing(world, PlayerId::PLAYER_1, Vec2::new(540.0, 555.0), 0.0)
    }

    /// A passive pilot of `owner`'s on foot, put at `position` turned by
    /// `angle`, for the shared tank fixtures.
    pub(super) fn standing(
        world: &mut SpacewarsState,
        owner: PlayerId,
        position: Vec2,
        angle: f32,
    ) -> Self {
        let mut pilot = Self::new(owner, 0, false);
        pilot.set_on_foot(
            SpacelingAssembly::insert(
                &mut world.physics.world,
                pilot_physics_id(pilot.owner),
                position,
                angle,
                SurfaceSortieState::spec(),
            )
            .expect("passive pilot admission"),
        );
        pilot
    }

    /// The pilot's external body, while it is out on foot.
    pub(crate) fn body(&self) -> Option<&SpacelingAssembly> {
        match &self.occupancy {
            Occupancy::OnFoot(body) => Some(body),
            Occupancy::Ship | Occupancy::Tank(_) => None,
        }
    }

    pub(crate) fn body_mut(&mut self) -> Option<&mut SpacelingAssembly> {
        match &mut self.occupancy {
            Occupancy::OnFoot(body) => Some(body),
            Occupancy::Ship | Occupancy::Tank(_) => None,
        }
    }

    /// The tank the pilot is aboard, if it is aboard one.
    pub(super) fn tank(&self) -> Option<TankId> {
        match self.occupancy {
            Occupancy::Tank(tank) => Some(tank),
            Occupancy::OnFoot(_) | Occupancy::Ship => None,
        }
    }

    fn on_foot(&self) -> bool {
        matches!(self.occupancy, Occupancy::OnFoot(_))
    }

    /// Whether the pilot is aboard its own ship, or the pod that ship became.
    pub(super) fn aboard_ship(&self) -> bool {
        matches!(self.occupancy, Occupancy::Ship)
    }

    /// Puts the pilot out on foot in `body`, its external body.
    pub(crate) fn set_on_foot(&mut self, body: SpacelingAssembly) {
        debug_assert!(!self.on_foot(), "the pilot already has an external body");
        self.care.tagged = false;
        self.occupancy = Occupancy::OnFoot(body);
        self.missed_grip = None;
    }

    /// Takes the pilot aboard `vehicle` if it is out on foot, and returns the
    /// external body it leaves, for the caller to take out of the physics
    /// world. A pilot anywhere else stays where it is.
    fn board(&mut self, vehicle: Occupancy) -> Option<SpacelingAssembly> {
        debug_assert!(!matches!(vehicle, Occupancy::OnFoot(_)));
        match std::mem::replace(&mut self.occupancy, vehicle) {
            Occupancy::OnFoot(body) => Some(body),
            other => {
                self.occupancy = other;
                None
            }
        }
    }

    pub(super) fn render_comparison(
        &self,
        physics: &physics::SpacewarsPhysics,
        frame: &mut RenderFrame,
    ) {
        if let Some(snapshot) = self.snapshot(physics) {
            render::draw_spaceling(
                frame,
                snapshot,
                self.facing,
                self.gait_phase,
                RenderColor::rgb(0.25, 0.93, 0.8),
                None,
                None,
            );
        }
    }

    pub(super) fn snapshot(
        &self,
        physics: &physics::SpacewarsPhysics,
    ) -> Option<SpacelingSnapshot> {
        self.body()?.snapshot(&physics.world)
    }

    pub(super) fn apply_gravity_and_control(
        &mut self,
        physics: &mut physics::SpacewarsPhysics,
        velocity_delta: Vec2,
        dt: f32,
    ) {
        if let Occupancy::OnFoot(body) = &mut self.occupancy {
            self.gravity = velocity_delta / dt;
            body.apply_control_with_queries(
                &mut physics.world,
                self.control,
                self.gravity,
                dt,
                !physics.material_queries_dirty,
            );
            physics.apply_gravity_delta(body.body(), velocity_delta, dt);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SurfaceSessionObservation {
    pub version: u32,
    pub players: Vec<SurfaceSortieObservation>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub terrain: Vec<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grass: Option<grass::GrassObservation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub planting: Option<grass::MatchPlanting>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub round: Option<match_rules::MatchObservation>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub surface_forces: Vec<surface_forces::SurfaceForceObservation>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub base_events: Vec<BaseEvent>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SurfaceSortieObservation {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surface_comparison: Option<&'static str>,
    pub version: u32,
    pub generated_case: Option<compatibility::GeneratedSurfaceCase>,
    pub travel_enabled: bool,
    pub ship_support_planet: Option<usize>,
    pub pilot_support_planet: Option<usize>,
    pub tick: u64,
    pub spaceling: SpacelingId,
    pub owner: PlayerId,
    pub vehicle: VehicleId,
    pub location: PilotLocation,
    pub position: Vec2,
    pub velocity: Vec2,
    pub angle: f32,
    pub grounded: bool,
    pub balance: &'static str,
    pub jumps: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hand: Option<SurfaceHand>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub carried_seed: Option<grass::CarriedSeed>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field_build: Option<FieldBuildObservation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workshop: Option<WorkshopObservation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub launch: Option<LaunchObservation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heavy_launch: Option<HeavyLaunchObservation>,
    pub ship_position: Vec2,
    pub ship_health: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pilot_vitals: Option<match_rules::PilotVitals>,
    pub solar: Option<SolarExposure>,
    pub ship_available: bool,
    pub vehicle_form: ShipForm,
    pub recovery: Option<SurfaceRecoveryObservation>,
    pub access_position: Vec2,
    pub transfers: u64,
    pub last_transfer: TransferResult,
    pub controls_armed: bool,
    pub physical_bodies: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mining: Option<SurfaceMiningObservation>,
    pub landing: LandingTelemetry,
    pub outpost: Option<OutpostObservation>,
    pub outposts: Vec<OutpostObservation>,
    pub planet_claim: Option<PlanetClaimObservation>,
    pub planet_claims: Vec<PlanetClaimObservation>,
    pub motion: SurfaceMotionObservation,
    pub motion_metrics: SurfaceMotionMetrics,
}

impl SurfaceSortieState {
    fn observation_version(&self) -> u32 {
        if !self.claims.is_empty() {
            12
        } else if self.has_material_ground() {
            11
        } else {
            10
        }
    }
    /// Current shared simulation tick, without issuing any physical queries.
    pub fn tick(&self) -> u64 {
        self.world.tick
    }

    /// Timings from the shared world step, including terrain preparation.
    /// Seat input, support, landing, claim and recovery work in the surrounding
    /// sortie step is not included. Nested Rapier timers must not be summed.
    pub fn last_step_metrics(&self) -> crate::SpacewarsStepMetrics {
        self.world.last_step_metrics
    }

    /// The tanks' control work in the most recent step.
    pub fn tank_work(&self) -> crate::tanks::TankWork {
        self.world.tank_work()
    }

    /// Optional linear candidate-graph scan, excluded from step timing.
    pub fn physics_pair_diagnostics(&self) -> engine_rapier::world::PhysicsPairDiagnostics {
        self.world.physics.world.pair_diagnostics()
    }

    /// Exact native solver state for the opt-in fixed-input CCD experiment.
    #[cfg(feature = "ccd-diagnostics")]
    pub fn ccd_physics_snapshot(&self) -> Vec<u8> {
        self.world
            .physics
            .world
            .snapshot_bytes()
            .expect("native CCD snapshot")
    }

    pub fn player_count(&self) -> usize {
        self.pilots.len()
    }

    pub fn spaceling_snapshot(&self, player: usize) -> Option<SpacelingSnapshot> {
        self.pilots[player].snapshot(&self.world.physics)
    }

    pub fn location(&self, player: usize) -> PilotLocation {
        let pilot = &self.pilots[player];
        match pilot.occupancy {
            Occupancy::OnFoot(_) => PilotLocation::OnFoot,
            Occupancy::Ship => PilotLocation::Aboard(pilot.vehicle),
            Occupancy::Tank(tank) => PilotLocation::InTank(tank),
        }
    }

    /// True once the post-transfer neutral-input gate has rearmed for `player`.
    pub fn controls_armed(&self, player: usize) -> bool {
        self.pilots
            .get(player)
            .is_some_and(|pilot| pilot.controls_armed)
    }

    /// True when `player` is currently aboard a live full starship that can be
    /// driven by the `ship_polar_v1` C3 controller (excludes escape pods).
    pub fn can_drive_ship_c3(&self, player: usize) -> bool {
        self.ship_live_orders(player).is_some()
    }

    /// True when `player`'s pilot is alive (or vitals are not enabled).
    pub fn pilot_alive(&self, player: usize) -> bool {
        self.pilots
            .get(player)
            .is_some_and(|pilot| pilot.vitals.is_none_or(|v| v.alive()))
    }

    /// Releases latched control inputs for `player` (used on live controller
    /// handoffs so stale bot/C3/human commands do not keep moving the body).
    pub fn release_seat_controls(&mut self, player: usize) {
        let Some(pilot) = self.pilots.get_mut(player) else {
            return;
        };
        pilot.input = SurfaceSortieAction::default();
        pilot.flight_input = None;
        pilot.wing_input = false;
        pilot.control = SpacelingControl::default();
        if let Some(combat) = &mut pilot.combat {
            combat.input = combat::SurfaceWeaponAction::default();
        }
        if let Some(ship) = self.world.ships.get_mut(pilot.vehicle.0) {
            ship.set_thrust(0.0);
            ship.set_turn(0.0);
            ship.set_brake(0.0);
            ship.set_laser(false);
            ship.set_cannon(false);
            ship.laser_beam = None;
        }
    }

    /// The physics body that carries `pilot`: its external body while it is
    /// out on foot, the body of its ship, or of the escape pod that ship
    /// became, while it is aboard, or its tank's chassis while it is in one.
    fn occupied_body(&self, pilot: &SurfacePilot) -> PhysicsBodyId {
        match &pilot.occupancy {
            Occupancy::OnFoot(body) => body.body(),
            Occupancy::Ship => self.world.physics.ship_body(pilot.vehicle.0),
            Occupancy::Tank(tank) => self
                .world
                .physics
                .tanks
                .chassis_body(*tank)
                .expect("a pilot's tank is live"),
        }
    }

    pub fn observation(&self, player: usize) -> SurfaceSortieObservation {
        let ship = &self.world.ships[self.pilots[player].vehicle.0];
        let snapshot = self.spaceling_snapshot(player);
        let tank = self.pilots[player].tank();
        let chassis = tank.and_then(|tank| self.tank_chassis(tank));
        // The motion of whatever carries the pilot.
        let (position, velocity, angle) = match (snapshot, chassis) {
            (Some(s), _) => (s.motion.position, s.motion.linear_velocity, s.motion.angle),
            (None, Some(c)) => (c.position, c.linear_velocity, c.angle),
            (None, None) => (ship.position, ship.velocity, ship.rotation_radians),
        };
        SurfaceSortieObservation {
            surface_comparison: self.surface_comparison.map(|s| match s {
                engine_terrain::TerrainSurface::Blocks => "blocks",
                engine_terrain::TerrainSurface::Contour => "contour-v1",
                engine_terrain::TerrainSurface::Interpolated => "interpolated-v1",
            }),
            version: self.observation_version(),
            generated_case: self.generated_case,
            travel_enabled: self.travel_enabled(),
            ship_support_planet: self.ship_support_planet(player),
            pilot_support_planet: self.pilot_support_planet(player),
            tick: self.world.tick,
            spaceling: self.pilots[player].id,
            owner: self.pilots[player].owner,
            vehicle: self.pilots[player].vehicle,
            location: self.location(player),
            position,
            velocity,
            angle,
            grounded: snapshot.is_some_and(SpacelingSnapshot::grounded),
            balance: match snapshot {
                Some(s) => match s.balance {
                    SpacelingBalance::Balanced => "BALANCED",
                    SpacelingBalance::KnockedDown => "KNOCKED DOWN",
                    SpacelingBalance::Recovering => "RECOVERING",
                },
                None if tank.is_some() => "IN TANK",
                None => "ABOARD",
            },
            jumps: snapshot.map_or(0, |s| s.jumps),
            hand: self.hand(player),
            carried_seed: self.pilots[player].carried_seed,
            field_build: self.field_build(player),
            workshop: self.workshop(player),
            launch: self.launch(player),
            heavy_launch: self.heavy_launch(player),
            ship_position: ship.position,
            ship_health: ship.life,
            pilot_vitals: self.pilots[player].vitals,
            solar: self.solar_exposure(player),
            ship_available: self.vehicle_available(player),
            vehicle_form: ship.form,
            recovery: self.pilots[player]
                .recovery
                .as_ref()
                .map(|r| r.observation()),
            access_position: self.access_position(player),
            transfers: self.pilots[player].transfers,
            last_transfer: self.pilots[player].last_transfer,
            controls_armed: self.pilots[player].controls_armed,
            physical_bodies: self.world.physics.world.body_count(),
            mining: self.mining_observation(player),
            landing: self.pilots[player].landing,
            outpost: self
                .focused_outpost(player)
                .map(|post| post.observation(&self.world.planets[post.planet], player)),
            outposts: self
                .outposts
                .iter()
                .map(|post| post.observation(&self.world.planets[post.planet], player))
                .collect(),
            planet_claim: self.claim_observation(self.motion_planet_index(player), player),
            planet_claims: (0..self.claims.len())
                .filter_map(|planet| self.claim_observation(planet, player))
                .collect(),
            motion: self.motion_observation(player),
            motion_metrics: self.pilots[player].motion_metrics,
        }
    }

    fn access_up(&self, player: usize) -> Vec2 {
        if self
            .world
            .terrain
            .planets
            .contains_key(&self.pilots[player].planet)
        {
            if let Some(hit) = self.material_access(player) {
                return hit.normal;
            }
        }
        let ship = &self.world.ships[self.pilots[player].vehicle.0];
        // A surface access point beside the *actual* ship. No elevated berth
        // or fixed planet marker; the physical landing gate is checked first.
        let local = hatch_offset(ship.form, 0);
        let hatch = ship.position
            + physics::ship_pivot(ship.form)
            + local.rotate_radians(ship.rotation_radians);
        let Some(planet) = self.world.planets.get(self.pilots[player].planet) else {
            return Vec2::Y;
        };
        (hatch - planet.position).normalized()
    }

    /// World-space boarding hatch position for `player`'s own ship or escape
    /// pod when accessible.
    pub fn ship_access_position(&self, player: usize) -> Option<Vec2> {
        self.vehicle_accessible(player)
            .then(|| self.access_position(player))
    }

    /// True when `player`'s on-foot spaceling is currently gripping a handle.
    pub fn pilot_gripping(&self, player: usize) -> bool {
        let Some(pilot) = self.pilots.get(player) else {
            return false;
        };
        let Occupancy::OnFoot(body) = &pilot.occupancy else {
            return false;
        };
        body.grip(&self.world.physics.world).is_some()
    }

    /// True when `player`'s raw grip/brake input was held on the previous tick.
    pub fn pilot_brake_held(&self, player: usize) -> bool {
        self.pilots
            .get(player)
            .is_some_and(|pilot| pilot.brake_was_held)
    }

    fn access_position(&self, player: usize) -> Vec2 {
        if self
            .world
            .terrain
            .planets
            .contains_key(&self.pilots[player].planet)
        {
            return self.material_access(player).map_or_else(
                || self.world.ships[self.pilots[player].vehicle.0].position,
                |hit| hit.point,
            );
        }
        let Some(planet) = self.world.planets.get(self.pilots[player].planet) else {
            return self.world.ships[self.pilots[player].vehicle.0].position;
        };
        planet.position + self.access_up(player) * (planet.radius * BODY_BOUNDS_RADIUS_SCALE)
    }

    /// Measured entrances, independently unavailable without floor/clearance.
    /// The on-foot pilot is excluded from its own entrance clearance test.
    fn boarding_access(&self, player: usize) -> [Option<(Vec2, Vec2)>; 2] {
        let pilot = &self.pilots[player];
        let ship = &self.world.ships[pilot.vehicle.0];
        let spec = Self::spec();
        let clear = self.world.physics.world.capsule_clearance_test(
            spec.half_segment,
            spec.radius + 0.04,
            spec.collision_groups,
            Some(pilot_physics_id(pilot.owner)),
        );
        if self.world.terrain.planets.contains_key(&pilot.planet) {
            let Some(body) = self
                .world
                .physics
                .world
                .motion(self.world.physics.ship_body(pilot.vehicle.0))
            else {
                return [None; 2];
            };
            return self
                .material_boarding_with_clearance(
                    pilot.planet,
                    ship.form,
                    body.position,
                    body.angle,
                    clear,
                )
                .map(|hit| hit.map(|h| (h.point, h.normal)));
        }
        let Some(planet) = self.world.planets.get(pilot.planet) else {
            return [None; 2];
        };
        [0, 1].map(|side| {
            let hatch = ship.position
                + physics::ship_pivot(ship.form)
                + hatch_offset(ship.form, side).rotate_radians(ship.rotation_radians);
            let up = (hatch - planet.position).normalized();
            let point = planet.position + up * (planet.radius * BODY_BOUNDS_RADIUS_SCALE);
            clear(
                point + up * (spec.half_height() + 0.12),
                rotation_for_direction(up),
            )
            .then_some((point, up))
        })
    }

    pub(crate) fn spec() -> SpacelingSpec {
        SpacelingSpec {
            collision_groups: physics::spaceling_collision_groups(),
            ..SpacelingSpec::default()
        }
    }

    fn vehicle_available(&self, player: usize) -> bool {
        let ship = &self.world.ships[self.pilots[player].vehicle.0];
        !ship.dead
            && ship.form == ShipForm::Ship
            && ship.owner_id == self.pilots[player].owner.index()
    }

    fn vehicle_accessible(&self, player: usize) -> bool {
        let ship = &self.world.ships[self.pilots[player].vehicle.0];
        self.vehicle_available(player)
            || (self.pilots[player].recovery.is_some()
                && !ship.dead
                && ship.owner_id == self.pilots[player].owner.index())
    }

    fn vehicle_settled(&self, player: usize) -> bool {
        self.pilots[player].landing.phase == LandingPhase::Landed
    }

    /// Shared by the action gate and read-only controller sensors.
    fn transfer_readiness(&self, player: usize) -> TransferResult {
        self.transfer_target(player).1
    }

    /// A transfer on foot can be ready at a tank even when the ship is
    /// unavailable. Report which one the next press would actually reach.
    fn transfer_target(&self, player: usize) -> (Option<TankId>, TransferResult) {
        match self.pilots[player].occupancy {
            Occupancy::OnFoot(_) => match self.tank_target(player) {
                Some(tank) => (Some(tank), self.tank_boarding_readiness(player, tank)),
                None => (None, self.ship_readiness(player)),
            },
            Occupancy::Ship => (None, self.ship_readiness(player)),
            Occupancy::Tank(tank) => (Some(tank), self.tank_exit_readiness(tank)),
        }
    }

    /// World positions of the two real hull airlock hatches on `player`'s live
    /// ship (in clear space beside the port and starboard wings).
    pub(super) fn ship_hatches(&self, player: usize) -> Option<[Vec2; 2]> {
        if !self.vehicle_accessible(player) {
            return None;
        }
        let ship = &self.world.ships[self.pilots[player].vehicle.0];
        let body = self
            .world
            .physics
            .world
            .motion(self.world.physics.ship_body(self.pilots[player].vehicle.0));
        let (center, angle) = body.map_or(
            (
                ship.position + physics::ship_pivot(ship.form),
                ship.rotation_radians,
            ),
            |m| (m.position, m.angle),
        );
        Some([0, 1].map(|side| center + hatch_offset(ship.form, side).rotate_radians(angle)))
    }

    /// Nearest orbital airlock hatch and relative velocity of `player`'s
    /// on-foot spaceling with respect to its orbiting starship.
    pub(super) fn orbital_hatch_approach(&self, player: usize) -> Option<(Vec2, f32, Vec2, f32)> {
        let snapshot = self.spaceling_snapshot(player)?;
        let hatches = self.ship_hatches(player)?;
        let ship = &self.world.ships[self.pilots[player].vehicle.0];
        let ship_vel = self
            .world
            .physics
            .world
            .motion(self.world.physics.ship_body(self.pilots[player].vehicle.0))
            .map_or(ship.velocity, |m| m.linear_velocity);
        let pilot_pos = snapshot.motion.position;
        let (hatch, dist) = hatches
            .into_iter()
            .map(|h| (h, pilot_pos.distance_to(h)))
            .min_by(|a, b| a.1.total_cmp(&b.1))?;
        let rel_vel = snapshot.motion.linear_velocity - ship_vel;
        Some((hatch, dist, rel_vel, rel_vel.length()))
    }

    /// Microgravity orbital EVA boarding gate: an unharnessed, balanced
    /// airborne pilot at orbital altitude (`>= ORBITAL_MIN_ALTITUDE`) can
    /// board its live orbiting starship when within `ORBITAL_BOARDING_RANGE`
    /// of either real hull hatch and matched within `ORBITAL_BOARDING_SPEED`.
    fn orbital_ship_readiness(
        &self,
        player: usize,
        snapshot: SpacelingSnapshot,
    ) -> Option<TransferResult> {
        let pilot = &self.pilots[player];
        let body = pilot.body()?;
        let planet = self.world.planets.get(pilot.planet)?;
        let ship = &self.world.ships[pilot.vehicle.0];
        let ship_center = self
            .world
            .physics
            .world
            .motion(self.world.physics.ship_body(pilot.vehicle.0))
            .map_or(ship.position + physics::ship_pivot(ship.form), |m| {
                m.position
            });
        let pilot_altitude = snapshot.motion.position.distance_to(planet.position) - planet.radius;
        let ship_altitude = ship_center.distance_to(planet.position) - planet.radius;
        if snapshot.grounded()
            || pilot_altitude < ORBITAL_MIN_ALTITUDE
            || ship_altitude < ORBITAL_MIN_ALTITUDE
        {
            return None;
        }
        // Must unlatch any structural booster harness before EVA boarding.
        if body.harness(&self.world.physics.world).is_some() {
            return Some(TransferResult::MustBeSupported);
        }
        let (_, dist, _, rel_speed) = self.orbital_hatch_approach(player)?;
        if dist > ORBITAL_BOARDING_RANGE {
            return Some(TransferResult::TooFar);
        }
        if snapshot.balance != SpacelingBalance::Balanced || rel_speed > ORBITAL_BOARDING_SPEED {
            return Some(TransferResult::MustBeSupported);
        }
        Some(TransferResult::Ready)
    }

    /// Whether `player`'s pilot can board its ship, or get out of it, now,
    /// and if not, why.
    fn ship_readiness(&self, player: usize) -> TransferResult {
        if !self.vehicle_accessible(player) {
            return TransferResult::VehicleUnavailable;
        }
        if !self.vehicle_settled(player) {
            if let Some(snapshot) = self.spaceling_snapshot(player)
                && let Some(orbital) = self.orbital_ship_readiness(player, snapshot)
            {
                return orbital;
            }
            return TransferResult::ShipNotSettled;
        }
        if let Some(snapshot) = self.spaceling_snapshot(player) {
            let entrances = self.boarding_access(player);
            if entrances.iter().all(Option::is_none) {
                return TransferResult::ExitBlocked;
            }
            if !entrances
                .iter()
                .flatten()
                .any(|(point, _)| snapshot.motion.position.distance_to(*point) <= BOARDING_RANGE)
            {
                return TransferResult::TooFar;
            }
            let relative = snapshot.motion.linear_velocity
                - motion::point_velocity(self.planet_motion(player), snapshot.motion.position);
            if !snapshot.grounded()
                || !snapshot.support.is_some_and(|support| {
                    physics::is_planet_surface_support(support.collider, self.pilots[player].planet)
                })
                || snapshot.balance != SpacelingBalance::Balanced
                || relative.length() > SETTLED_SPEED
            {
                return TransferResult::MustBeSupported;
            }
        } else {
            if self
                .world
                .terrain
                .planets
                .contains_key(&self.pilots[player].planet)
                && self.material_access(player).is_none()
            {
                return TransferResult::ExitBlocked;
            }
            let spec = Self::spec();
            let up = self.access_up(player);
            let position = self.access_position(player) + up * (spec.half_height() + 0.12);
            let angle = rotation_for_direction(up);
            if self.exit_reserved(position) {
                return TransferResult::ExitBlocked;
            }
            if !self.world.physics.world.capsule_is_clear(
                position,
                angle,
                spec.half_segment,
                spec.radius + 0.04,
                spec.collision_groups,
            ) {
                return TransferResult::ExitBlocked;
            }
        }
        TransferResult::Ready
    }

    /// Whether another pilot's body stands too near `position` for a pilot
    /// to get out there. Rapier's broad-phase queries describe the completed
    /// step, so a body that another seat's transfer put out this tick isn't
    /// indexed yet. This reserves a conservative capsule-sized clearance using
    /// the bounded pilot list and authoritative body poses, without another
    /// physics step.
    fn exit_reserved(&self, position: Vec2) -> bool {
        let spec = Self::spec();
        self.pilots.iter().any(|pilot| {
            pilot.snapshot(&self.world.physics).is_some_and(|snapshot| {
                snapshot.motion.position.distance_to(position) < spec.half_height() * 2.0 + 0.04
            })
        })
    }

    /// Answers `player`'s press of the transfer control. A press while a
    /// request to board waits calls it off.
    fn try_transfer(&mut self, player: usize) -> TransferResult {
        if self.pilots[player].tank_boarding.is_some() {
            self.cancel_tank_request(player);
            return TransferResult::BoardingCanceled;
        }
        match self.pilots[player].occupancy {
            Occupancy::OnFoot(_) => {
                if self.try_deploy_scratch_starship(player) {
                    return TransferResult::Boarded;
                }
                match self.tank_target(player) {
                    Some(tank) => self.request_tank(player, tank),
                    None => self.board_ship(player),
                }
            }
            Occupancy::Ship => self.exit_ship(player),
            Occupancy::Tank(tank) => self.exit_tank(player, tank),
        }
    }

    fn board_ship(&mut self, player: usize) -> TransferResult {
        let readiness = self.ship_readiness(player);
        if readiness != TransferResult::Ready {
            return readiness;
        }
        // The creature remains alive/owned; only its external physical
        // representation disappears while it occupies the existing ship.
        let body = self.pilots[player]
            .board(Occupancy::Ship)
            .expect("pilot on foot");
        if let Some(pack) = body.jetpack() {
            self.pilots[player].jetpack_charge = Some(pack.charge);
        }
        self.world
            .physics
            .world
            .remove_entity(pilot_physics_id(self.pilots[player].owner));
        TransferResult::Boarded
    }

    fn exit_ship(&mut self, player: usize) -> TransferResult {
        let readiness = self.ship_readiness(player);
        if readiness != TransferResult::Ready {
            return readiness;
        }
        let spec = Self::spec();
        let up = self.access_up(player);
        let position = self.access_position(player) + up * (spec.half_height() + 0.12);
        let angle = rotation_for_direction(up);
        let Some(mut body) = SpacelingAssembly::insert(
            &mut self.world.physics.world,
            pilot_physics_id(self.pilots[player].owner),
            position,
            angle,
            spec,
        ) else {
            return TransferResult::ExitBlocked;
        };
        if let Some(charge) = self.pilots[player].jetpack_charge {
            assert!(body.equip_jetpack(charge));
        }
        let surface = self.planet_motion(player);
        self.world.physics.world.set_velocity(
            body.body(),
            motion::point_velocity(surface, position),
            surface.angular_velocity,
            true,
        );
        self.pilots[player].set_on_foot(body);
        TransferResult::Exited
    }
}

impl Scenario for SurfaceSortieScenario {
    type State = SurfaceSortieState;
    type Config = SurfaceMotionPreset;

    fn init(motion_preset: SurfaceMotionPreset, seed: u64) -> SurfaceSortieState {
        if matches!(
            motion_preset,
            SurfaceMotionPreset::Generated | SurfaceMotionPreset::GeneratedSurfaceV1
        ) {
            return compatibility::GeneratedSurfaceCase::new(seed, 0, 0)
                .with_profile(if motion_preset == SurfaceMotionPreset::Generated {
                    GeneratedSurfaceProfile::Raw
                } else {
                    GeneratedSurfaceProfile::SurfaceV1
                })
                .init()
                .expect("default generated world has a planet");
        }
        let mut world = SpacewarsScenario::init(
            SpacewarsConfig {
                universe_radius: 500,
                use_planets: false,
                use_starfield: false,
                asteroid_probability_per_sec: 0.0,
                ..SpacewarsConfig::default()
            },
            seed,
        );
        let mut planet = PlanetState {
            position: Vec2::splat(500.0),
            radius: SURFACE_RADIUS,
            mass: surface_mass(SURFACE_RADIUS),
            color: Color::scale_255(30.0, 55.0, 65.0),
            owner_id: None,
            capturing_player_id: None,
            previous_docked_ship: None,
            dock_contest_time: 0.0,
            taking_ownership_time: 0.0,
            building_new_ship_time: 0.0,
            orbit_radius: 0.0,
            orbit_angle: 0.0,
            orbit_omega: 0.0,
            wrapper_angle: std::f32::consts::FRAC_PI_2,
            wrapper_omega: 0.015,
        };
        world.sun = motion_preset.configure(&mut planet);
        world.planets = vec![planet];
        Self::on_surface(world, motion_preset, 0, Vec2::Y, Some(-0.34))
    }

    fn step(state: &mut SurfaceSortieState, actions: &[Action], dt: Duration) -> StepResult {
        // This fixture uses the same 60 Hz fixed-step contract as Spacewars.
        if dt.is_zero() || state.match_outcome().is_some() {
            return StepResult::default();
        }
        state
            .asteroids
            .begin_step(&mut state.world, dt.as_secs_f32());
        // Invalidate edited support before either seat can transfer or use it.
        let footings = state.material_footings();
        let attached = state.grass.as_mut().map(|bed| bed.track(&mut state.world));
        let prepared = SpacewarsScenario::prepare_terrain(&mut state.world, &[]);
        if let (Some(bed), Some(attached)) = (&mut state.grass, attached) {
            #[cfg(feature = "plant-qualification")]
            let start = std::time::Instant::now();
            bed.reconcile(&mut state.world, attached, state.planting.as_deref());
            bed.prepare_damage(&mut state.world);
            #[cfg(feature = "plant-qualification")]
            {
                bed.profile.prepare += start.elapsed();
            }
        } else {
            state.world.grass_damage = None;
        }
        state.reconcile_material_support(footings);
        state.read_mining_actions(actions);
        state.read_wing_actions(actions);
        state.read_impact_actions(actions);
        state.read_weapon_actions(actions);
        for (player, input) in actions.iter().filter_map(SurfaceSortieAction::decode) {
            if let Some(pilot) = state.pilots.get_mut(player.index()) {
                pilot.input = input;
                pilot.flight_input = None;
            }
        }
        for (player, input) in actions.iter().filter_map(SurfaceFlightAction::decode) {
            if let Some(pilot) = state.pilots.get_mut(player.index()) {
                pilot.flight_input = Some(input);
            }
        }
        // Bounded seat-local samples; no per-tick actor collection allocation.
        let samples: [_; MAX_SPACEWARS_SEATS] = std::array::from_fn(|player| {
            (player < state.player_count()).then(|| motion::StepSample::read(state, player))
        });
        let mut tank_inputs = [None; MAX_SPACEWARS_SEATS];
        for (owner, input) in actions.iter().filter_map(SurfaceTankAction::decode) {
            tank_inputs[owner.index()] = Some(input);
        }
        let mut effective_inputs = [SurfaceSortieAction::default(); MAX_SPACEWARS_SEATS];
        for (player, effective) in effective_inputs
            .iter_mut()
            .enumerate()
            .take(state.player_count())
        {
            if state.pilots[player].vitals.is_some_and(|v| !v.alive()) {
                let pilot = &mut state.pilots[player];
                pilot.controls_armed = false;
                pilot.control = SpacelingControl::default();
                let ship = &mut state.world.ships[pilot.vehicle.0];
                ship.set_thrust(0.0);
                ship.set_turn(0.0);
                ship.set_brake(0.0);
                ship.set_laser(false);
                ship.set_cannon(false);
                ship.laser_beam = None;
                continue;
            }
            let input = state.pilots[player].input;
            let tank_input = tank_inputs[player];
            state.pilots[player].update_tank_input_source(tank_input);
            let mut transfer = None;
            if !state.pilots[player].controls_armed {
                state.pilots[player].controls_armed = input == SurfaceSortieAction::default()
                    && state.pilots[player]
                        .flight_input
                        .is_none_or(|a| a == SurfaceFlightAction::default())
                    && tank_input.is_none_or(SurfaceTankAction::neutral)
                    && !state.pilots[player].wing_input
                    && !state.damage.held[player]
                    && state.pilots[player]
                        .combat
                        .as_ref()
                        .is_none_or(|c| c.input == combat::SurfaceWeaponAction::default());
            } else {
                *effective = input;
                if state.update_scuttle_input(player, input, dt) {
                    *effective = SurfaceSortieAction::default();
                } else if input.interact_held && !state.pilots[player].interact_was_held {
                    transfer = Some(state.try_transfer(player));
                }
            }
            if let Some(result) = transfer.or_else(|| state.advance_tank_request(player)) {
                state.pilots[player].last_transfer = result;
                state.pilots[player].last_transfer_tick = Some(state.world.tick);
                if matches!(result, TransferResult::Exited | TransferResult::Boarded) {
                    state.pilots[player].transfers += 1;
                    state.pilots[player].controls_armed = false;
                    *effective = SurfaceSortieAction::default();
                }
            }
            let pilot = &mut state.pilots[player];
            pilot.interact_was_held = input.interact_held;
            let on_foot = pilot.on_foot();
            let aboard = pilot.aboard_ship();
            pilot.control = if on_foot {
                SpacelingControl {
                    walk: effective.horizontal,
                    jump_held: effective.primary_held,
                }
            } else {
                SpacelingControl::default()
            };
            pilot.control_hand(&mut state.world, *effective, state.grass.as_deref_mut());
            let ship = &mut state.world.ships[pilot.vehicle.0];
            let analog = if pilot.controls_armed {
                pilot.flight_input
            } else {
                None
            };
            ship.set_thrust(if aboard && !ship.dead && pilot.controls_armed {
                analog.map_or(f32::from(effective.primary_held), |a| a.thrust)
            } else {
                0.0
            });
            ship.set_turn(if !aboard || ship.dead {
                0.0
            } else {
                effective.horizontal
            });
            ship.set_brake(if aboard && !ship.dead && pilot.controls_armed {
                analog.map_or(f32::from(effective.brake_held), |a| a.brake)
            } else {
                0.0
            });
            let weapons = pilot
                .combat
                .as_ref()
                .map_or(combat::SurfaceWeaponAction::default(), |c| c.input);
            let armed = pilot.controls_armed && aboard && !ship.dead && ship.form == ShipForm::Ship;
            ship.set_laser(armed && weapons.laser);
            ship.set_cannon(armed && weapons.cannon);
            state.control_occupied_tank(player, tank_input, dt.as_secs_f32());
            state.control_fastening(player, dt.as_secs_f32());
            if state.is_workshop_trial() {
                state.control_workshop(player, dt.as_secs_f32());
            } else if state.is_launch_trial() {
                state.control_launch(player, dt.as_secs_f32());
            } else if state.has_heavy_launch_for(player) {
                state.control_heavy_launch(player, dt.as_secs_f32());
                state.control_forward_outposts(player, dt.as_secs_f32());
                state.control_salvage(player, dt.as_secs_f32());
                state.station_keep_orbital_ship(player);
            }
            state.control_evergreens(player, dt.as_secs_f32());
        }
        state.update_base_doors();
        // Schedule terrain, solve gravity, and step Rapier exactly once for all seats.
        let match_dt = dt;
        let dt = dt.as_secs_f32();
        state.update_surface_wings(dt);
        let damage_before = state.damage_sample();
        for planet in &mut state.world.planets {
            state.motion_preset.advance(planet, state.world.sun, dt);
        }
        let result = SpacewarsScenario::step_with_surface_pilots(
            &mut state.world,
            &[],
            Duration::from_secs_f32(dt),
            &mut state.pilots,
            Some(prepared),
            Some(&mut state.asteroids),
            false,
            state.garrison.as_mut(),
            Some(&mut state.surface_forces),
        );
        // Charge the actor that entered this damage step before a lost pod
        // or tank puts the same pilot back on foot.
        state.record_surface_damage(damage_before);
        state.release_destroyed_pods();
        state.release_lost_tank_crews();
        state.reconcile_recovery_vehicles();
        state.advance_match_time(match_dt);
        if state.finish_round(false) {
            state.update_construction(match_dt);
            return result;
        }
        let claim_held = effective_inputs.map(|input| input.claim_held);
        for (player, (before, effective)) in samples.into_iter().zip(effective_inputs).enumerate() {
            let Some(before) = before else { continue };
            let pilot = &mut state.pilots[player];
            pilot.select_approach_planet(&state.world.physics, &state.world.planets);
            if let Some(planet) = state.world.planets.get(pilot.planet) {
                pilot.landing.update(
                    &state.world.physics,
                    pilot.vehicle.0,
                    pilot.planet,
                    planet,
                    &state.world.ships[pilot.vehicle.0],
                    dt,
                );
            } else {
                pilot.landing = LandingTelemetry::default();
            }
            pilot
                .landing_gear
                .advance(&pilot.landing, &state.world.ships[pilot.vehicle.0], dt);
            if let Some(snapshot) = pilot.snapshot(&state.world.physics) {
                pilot.gait_phase = (pilot.gait_phase + snapshot.relative_speed.abs() * dt * 5.0)
                    .rem_euclid(std::f32::consts::TAU);
            }
            state.record_motion_step(player, before, effective);
        }
        // Resolve all claimants together, then service each eligible vehicle once.
        state.update_outpost(Duration::from_secs_f32(dt));
        state.update_planet_claims(match_dt, claim_held);
        state.update_recovery(Duration::from_secs_f32(dt));
        state.spawn_mined_isru_ore();
        state.update_mining();
        state.update_construction(match_dt);
        state.step_foundry_field_service(match_dt);
        state.step_evergreens();
        if let Some(bed) = &mut state.grass {
            #[cfg(feature = "plant-qualification")]
            let start = std::time::Instant::now();
            bed.apply_failures(&mut state.world);
            bed.advance(&mut state.world, dt, state.planting.as_deref());
            #[cfg(feature = "plant-qualification")]
            bed.profile.finish(start.elapsed());
        }
        state.finish_round(true);
        result
    }

    fn observe(state: &SurfaceSortieState) -> Observation {
        Observation {
            payload: serde_json::to_vec(&SurfaceSessionObservation {
                version: state.observation_version(),
                players: (0..state.player_count())
                    .map(|player| state.observation(player))
                    .collect(),
                terrain: terrain::observation(&state.world).payload,
                grass: state.grass_observation(),
                planting: state.match_planting().cloned(),
                round: state.match_observation(),
                surface_forces: state.surface_force_observations(),
                base_events: state.base_events().to_vec(),
            })
            .expect("finite sortie observation"),
        }
    }

    fn render_frame(state: &SurfaceSortieState) -> RenderFrame {
        render::frame(state, 0)
    }

    fn tick_model() -> TickModel {
        TickModel::FixedTimestep { hz: 60 }
    }
}

impl SurfaceSortieState {
    pub fn sides(&self) -> &[SideId] {
        &self.world.sides
    }

    pub fn seat_side(&self, seat: usize) -> SideId {
        self.world.seat_side(seat)
    }

    pub fn same_side(&self, a: usize, b: usize) -> bool {
        self.world.same_side(a, b)
    }
}

impl SurfaceSortieScenario {
    fn on_surface(
        mut world: SpacewarsState,
        motion_preset: SurfaceMotionPreset,
        planet_index: usize,
        up: Vec2,
        terminal_angle: Option<f32>,
    ) -> SurfaceSortieState {
        let planet = world.planets[planet_index];
        // Begin just above the rear feet. Only initial placement is prescribed;
        // all subsequent motion is dynamic, including the unoccupied ship.
        let center = planet.position + up * (planet.radius * BODY_BOUNDS_RADIUS_SCALE + 5.5);
        world.ships[0].position = center - SHIP_PIVOT;
        world.ships[0].rotation_radians = rotation_for_direction(up);
        world.ships[0].direction = up;
        world.ships[0].velocity = motion_preset.initial_velocity(&planet)
            + Vec2::new(-(center - planet.position).y, (center - planet.position).x)
                * planet.wrapper_omega;
        world.ships[0].life = world.ships[0].life_max * 0.75;
        world.physics = physics::SpacewarsPhysics::new(
            world.config.universe_radius as f32,
            &world.ships,
            world.sun,
            &world.planets,
        );
        world.physics.enable_surface_sortie(&[0], &world.ships);
        world.spaceport_contacts.clear();
        let outposts = terminal_angle
            .into_iter()
            .map(|angle| {
                assert!(
                    world
                        .physics
                        .insert_surface_terminal(planet_index, planet.radius, angle)
                );
                outpost::SurfaceOutpost::new(
                    OutpostId(planet_index as u64 + 1),
                    planet_index,
                    angle,
                )
            })
            .collect();
        SurfaceSortieState {
            surface_comparison: None,
            grip_trial: false,
            world,
            motion_preset,
            generated_case: None,
            pilots: vec![SurfacePilot::new(PlayerId::PLAYER_1, planet_index, false)],
            outposts,
            claims: Vec::new(),
            base_sites: Default::default(),
            construction: None,
            production: None,
            surface_forces: Default::default(),
            mining: None,
            grass: None,
            planting: None,
            damage: impact::SurfaceDamageState::default(),
            asteroids: asteroids::AsteroidPressure::default(),
            round: None,
            garrison: None,
            #[cfg(feature = "sensor-profile")]
            rebuild_local_forecasts: None,
            #[cfg(feature = "sensor-profile")]
            rebuild_selection: None,
            #[cfg(feature = "sensor-profile")]
            rebuild_preview_events: Vec::new(),
        }
    }

    /// Genuine planetless open-space flight world at Spacewars world scale
    /// (no planets or sun, real ship inertia/thrusters/wings/weapons).
    pub fn init_open_space_flight(
        seed: u64,
        players: usize,
        starts: &[(PlayerId, pilot::MaterialFlightStart)],
    ) -> SurfaceSortieState {
        assert!((1..=SPACEWARS_PLAYER_COUNT).contains(&players));
        let mut world = SpacewarsScenario::init(
            SpacewarsConfig {
                universe_radius: 500,
                use_planets: false,
                use_starfield: false,
                asteroid_probability_per_sec: 0.0,
                ..SpacewarsConfig::default()
            },
            seed,
        );
        world.sun = None;
        world.planets.clear();
        world.terrain.legacy_services = false;
        let center = Vec2::splat(world.config.universe_radius as f32);
        let mut pilots = Vec::with_capacity(players);
        for player in 0..players {
            let ship = &mut world.ships[player];
            ship.position = center - SHIP_PIVOT;
            ship.velocity = Vec2::ZERO;
            ship.rotation_radians = 0.0;
            ship.direction = Vec2::Y;
            ship.life = ship.life_max;
            let mut pilot = SurfacePilot::new(PlayerId::from_index(player).unwrap(), 0, true);
            pilot.flight_enabled = true;
            pilots.push(pilot);
        }
        world.physics = physics::SpacewarsPhysics::new(
            world.config.universe_radius as f32,
            &world.ships,
            None,
            &world.planets,
        );
        world
            .physics
            .enable_surface_sortie(&(0..players).collect::<Vec<_>>(), &world.ships);
        world.spaceport_contacts.clear();
        let mut state = SurfaceSortieState {
            surface_comparison: None,
            grip_trial: false,
            world,
            motion_preset: SurfaceMotionPreset::Stationary,
            generated_case: None,
            pilots,
            outposts: Vec::new(),
            claims: Vec::new(),
            base_sites: Default::default(),
            construction: None,
            production: None,
            surface_forces: Default::default(),
            mining: None,
            grass: None,
            planting: None,
            damage: impact::SurfaceDamageState::default(),
            asteroids: asteroids::AsteroidPressure::default(),
            round: None,
            garrison: None,
            #[cfg(feature = "sensor-profile")]
            rebuild_local_forecasts: None,
            #[cfg(feature = "sensor-profile")]
            rebuild_selection: None,
            #[cfg(feature = "sensor-profile")]
            rebuild_preview_events: Vec::new(),
        };
        for &(owner, start) in starts {
            assert!(owner.index() < players);
            assert!(
                [
                    start.bearing,
                    start.altitude,
                    start.radial_speed,
                    start.lateral_speed,
                    start.heading_offset,
                ]
                .into_iter()
                .all(f32::is_finite)
            );
            let up = Vec2::Y.rotate_radians(start.bearing);
            let position = center + up * start.altitude;
            let velocity = up * start.radial_speed + Vec2::new(up.y, -up.x) * start.lateral_speed;
            let angle = rotation_for_direction(up) + start.heading_offset;
            let ship = &mut state.world.ships[owner.index()];
            ship.position = position - SHIP_PIVOT;
            ship.velocity = velocity;
            ship.rotation_radians = angle;
            ship.direction = Vec2::Y.rotate_radians(angle);
            let body = state.world.physics.ship_body(owner.index());
            assert!(
                state
                    .world
                    .physics
                    .world
                    .set_pose(body, position, angle, true)
            );
            assert!(
                state
                    .world
                    .physics
                    .world
                    .set_velocity(body, velocity, 0.0, true)
            );
        }
        state.world.physics.material_queries_dirty = true;
        state
    }

    pub fn player_frame(state: &SurfaceSortieState, player: usize) -> RenderFrame {
        render::frame(state, player)
    }

    /// Stateless framing intent; the client owns smoothing and hysteresis history.
    pub fn camera_target(
        state: &SurfaceSortieState,
        player: usize,
        hold_combat_frame: bool,
    ) -> camera::CameraTarget {
        camera::target(state, player, hold_combat_frame)
    }

    /// Cull and draw against the displayed camera, not the unsmoothed target.
    /// `None` requests an uncropped reference frame with the same camera.
    pub fn player_frame_with_camera(
        state: &SurfaceSortieState,
        player: usize,
        camera: Camera2,
        viewport: Option<engine_common::RenderPoint>,
    ) -> RenderFrame {
        render::frame_with_camera(state, player, camera, viewport)
    }

    /// Same owned render contract, optionally supplied with reusable point
    /// allocations. Every terrain point/style is still produced afresh.
    pub fn player_frame_with_storage(
        state: &SurfaceSortieState,
        player: usize,
        camera: Camera2,
        viewport: Option<engine_common::RenderPoint>,
        points: &mut engine_common::RenderPointPool,
    ) -> RenderFrame {
        render::frame_with_storage(state, player, camera, viewport, Some(points), false)
    }

    /// Same player frame, carrying cached terrain chunks as unmaterialized
    /// `retained_groups` so the GPU lazy planner avoids building and comparing
    /// world-space terrain points every frame.
    pub fn player_frame_deferred(
        state: &SurfaceSortieState,
        player: usize,
        camera: Camera2,
        viewport: Option<engine_common::RenderPoint>,
        points: &mut engine_common::RenderPointPool,
    ) -> RenderFrame {
        render::frame_with_storage(state, player, camera, viewport, Some(points), true)
    }

    /// Omit terrain chunks outside this player's pixel viewport before creating
    /// draw primitives. Pass the smallest raster viewport that may display it;
    /// this keeps conservative stroke padding when the image is downscaled.
    pub fn player_frame_in_view(
        state: &SurfaceSortieState,
        player: usize,
        viewport: engine_common::RenderPoint,
    ) -> RenderFrame {
        render::frame_in_view(state, player, Some(viewport))
    }

    /// Fixed-scale north-up world context; the client overlays this second frame.
    pub fn minimap_frame(
        state: &SurfaceSortieState,
        player: usize,
        viewport_aspect: f32,
    ) -> RenderFrame {
        render::minimap(state, player, viewport_aspect)
    }

    pub fn minimap_frame_with_camera(
        state: &SurfaceSortieState,
        player: usize,
        viewport_aspect: f32,
        camera: Camera2,
    ) -> RenderFrame {
        render::minimap_with_camera(state, player, viewport_aspect, camera)
    }
}
