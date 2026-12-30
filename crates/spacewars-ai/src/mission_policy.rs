//! Material mission identities shared by interactive and headless hosts.
use crate::{BrainReset, mission_pilot::MaterialMissionPilot};
use engine_common::CombatBreakSettings;
use scenario_spacewars::surface_sortie::landing_objective::ObjectivePlanning;
use serde::Serialize;

pub const POWERED_CAPTURE_PROFILE: &str = "mission_powered_capture_v1";

#[cfg(feature = "terrain-recovery")]
mod recovery_profile;
#[cfg(feature = "terrain-recovery")]
pub use recovery_profile::MissionRecoveryProfile;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub enum MissionPolicy {
    #[default]
    #[serde(rename = "material_mission_v9")]
    Legacy,
    #[serde(rename = "material_mission_v10")]
    Planner,
    #[serde(rename = "material_mission_v11")]
    JetpackPlanner,
    #[serde(rename = "material_mission_v12")]
    DestinationPlanner,
    #[serde(rename = "material_mission_v13")]
    ValuePlanner,
    /// Experimental remote flag evidence; selectable by the headless host.
    #[serde(rename = "material_mission_v14")]
    SurveyValuePlanner,
    /// Experimental handoff of the destination's costed landing site.
    #[serde(rename = "material_mission_v15")]
    LandingPlanPlanner,
    /// Experimental refresh and approach ranking of the two neutral survey sites.
    #[serde(rename = "material_mission_v16")]
    ApproachSurveyPlanner,
}
impl MissionPolicy {
    pub const ALL: [Self; 8] = [
        Self::Legacy,
        Self::Planner,
        Self::JetpackPlanner,
        Self::DestinationPlanner,
        Self::ValuePlanner,
        Self::SurveyValuePlanner,
        Self::LandingPlanPlanner,
        Self::ApproachSurveyPlanner,
    ];
    pub fn selects_destination(self) -> bool {
        matches!(
            self,
            Self::DestinationPlanner
                | Self::ValuePlanner
                | Self::SurveyValuePlanner
                | Self::LandingPlanPlanner
                | Self::ApproachSurveyPlanner
        )
    }
    pub fn consumes_flag_surveys(self) -> bool {
        matches!(
            self,
            Self::SurveyValuePlanner | Self::LandingPlanPlanner | Self::ApproachSurveyPlanner
        )
    }
    pub(crate) fn carries_landing_plan(id: &str) -> bool {
        id == Self::LandingPlanPlanner.id() || id == Self::ApproachSurveyPlanner.id()
    }
    pub fn id(self) -> &'static str {
        match self {
            Self::Legacy => "material_mission_v9",
            Self::Planner => "material_mission_v10",
            Self::JetpackPlanner => "material_mission_v11",
            Self::DestinationPlanner => "material_mission_v12",
            Self::ValuePlanner => "material_mission_v13",
            Self::SurveyValuePlanner => "material_mission_v14",
            Self::LandingPlanPlanner => "material_mission_v15",
            Self::ApproachSurveyPlanner => "material_mission_v16",
        }
    }
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Legacy => "Legacy bot v9",
            Self::Planner => "Planner bot v10",
            Self::JetpackPlanner => "Jetpack bot v11",
            Self::DestinationPlanner => "Destination bot v12",
            Self::ValuePlanner => "Value bot v13",
            Self::SurveyValuePlanner => "Survey value bot v14",
            Self::LandingPlanPlanner => "Landing plan bot v15",
            Self::ApproachSurveyPlanner => "Approach survey bot v16",
        }
    }
    pub fn objective_planning(self) -> ObjectivePlanning {
        match self {
            Self::Legacy => ObjectivePlanning::Legacy,
            Self::Planner
            | Self::DestinationPlanner
            | Self::ValuePlanner
            | Self::SurveyValuePlanner
            | Self::LandingPlanPlanner
            | Self::ApproachSurveyPlanner => ObjectivePlanning::JointRoundTrip,
            Self::JetpackPlanner => ObjectivePlanning::JetpackRoundTrip,
        }
    }
    pub fn descriptor(self) -> PolicyDescriptor {
        PolicyDescriptor {
            policy: self,
            sensor_profile: match self {
                Self::Legacy => "mission_cadenced_sequential_routes_v1",
                Self::Planner => "mission_cadenced_joint_routes_v1",
                Self::JetpackPlanner => "mission_cadenced_jetpack_routes_v1",
                Self::DestinationPlanner => "mission_cadenced_joint_routes_capture_choice_v1",
                Self::ValuePlanner => "mission_cadenced_joint_routes_capture_value_v1",
                Self::SurveyValuePlanner => "mission_cadenced_joint_routes_survey_value_v1",
                Self::LandingPlanPlanner => "mission_cadenced_joint_routes_landing_plan_v1",
                Self::ApproachSurveyPlanner => "mission_cadenced_joint_routes_approach_survey_v1",
            },
            // Cadence bounds frequency, not work. No equal-budget claim yet.
            planning_work_quota: None,
        }
    }
}
impl std::str::FromStr for MissionPolicy {
    type Err = String;
    fn from_str(id: &str) -> Result<Self, Self::Err> {
        Self::ALL.into_iter().find(|p| p.id() == id)
            .ok_or_else(|| format!("unknown mission policy {id:?}; expected material_mission_v9 through material_mission_v16"))
    }
}
#[derive(Debug, Clone, Copy, Serialize)]
pub struct PolicyDescriptor {
    pub policy: MissionPolicy,
    pub sensor_profile: &'static str,
    pub planning_work_quota: Option<u32>,
}

/// Selection owns its sensor semantics as well as its controller. The legacy
/// constructor remains pinned; shared flight/combat/recovery tasks are reused.
#[derive(Debug, Clone)]
pub struct MissionBot(MaterialMissionPilot);
impl MissionBot {
    pub fn new(policy: MissionPolicy, context: BrainReset, breaks: CombatBreakSettings) -> Self {
        Self(MaterialMissionPilot::with_policy(context, breaks, policy))
    }
    /// Historical terrain switch; does not select supported hatch arrival.
    /// Use the paired mission decision driver for its native sensor options.
    #[cfg(feature = "terrain-recovery")]
    pub fn with_terrain_recovery(mut self, enabled: bool) -> Self {
        self.0.configure_terrain_recovery(enabled);
        self
    }
    /// Select physical rebuild search independently of enhanced recovery sensing.
    /// Configure after enabling terrain recovery and before the first intent.
    #[cfg(feature = "terrain-recovery")]
    pub fn with_native_rebuild_refinement(mut self, enabled: bool) -> Self {
        self.0.configure_native_rebuild_refinement(enabled);
        self
    }
    /// Select a complete experimental recovery profile before the first intent.
    /// Use `decide_with_terrain_recovery` to pair its sensors and native options.
    #[cfg(feature = "terrain-recovery")]
    pub fn with_recovery_profile(mut self, profile: MissionRecoveryProfile) -> Self {
        self.0
            .configure_terrain_recovery(profile != MissionRecoveryProfile::Standard);
        self.0
            .set_hatch_supported_arrival(profile.supported_hatch_arrival());
        self.0
            .configure_native_rebuild_refinement(profile.native_refinement());
        self
    }
    /// Opt-in v13 route/controller comparison, configured before the first intent.
    pub fn with_powered_capture(mut self, enabled: bool) -> Self {
        self.0.configure_powered_capture(enabled);
        self
    }
    /// Select the Planetary Start strategic doctrine (`Rusher`, `Balanced`,
    /// or `Fortifier`), orthogonal to flight/planning capability.
    pub fn with_planetary_doctrine(
        mut self,
        doctrine: scenario_spacewars::surface_sortie::PlanetaryDoctrine,
    ) -> Self {
        self.0.configure_planetary_doctrine(doctrine);
        self
    }
    pub fn planetary_doctrine(&self) -> scenario_spacewars::surface_sortie::PlanetaryDoctrine {
        self.0.planetary_doctrine()
    }
    pub fn with_active_flight_checks(mut self, enabled: bool) -> Self {
        self.0.configure_active_flight_checks(enabled);
        self
    }
    /// Diagnostic ablation only; powered sensors and planning stay enabled.
    pub fn with_live_claim_stopping(mut self, enabled: bool) -> Self {
        self.0.configure_live_claim_stopping(enabled);
        self
    }
    /// Opt-in hull comparison for new ownership-based pursuits.
    pub fn with_pursuit_health(mut self, enabled: bool) -> Self {
        self.0.configure_pursuit_health(enabled);
        self
    }
    /// Opt-in v13 laser opportunity during required pursuit climbs.
    pub fn with_pursuit_climb_laser(mut self, enabled: bool) -> Self {
        self.0.configure_pursuit_climb_laser(enabled);
        self
    }
    /// Opt-in v13 present-heading laser gate; flight and cannon aim are unchanged.
    pub fn with_direct_laser_window(mut self, enabled: bool) -> Self {
        self.0.configure_direct_laser_window(enabled);
        self
    }
    /// Experimental continuity of an active clearance climb while hunting.
    pub fn with_hunt_clearance_handoff(mut self, enabled: bool) -> Self {
        self.0.configure_hunt_clearance_handoff(enabled);
        self
    }
    /// Opt-in v13 defense while airborne and still awaiting the first capture site.
    pub fn with_acquisition_defense(mut self, enabled: bool) -> Self {
        self.0.configure_acquisition_defense(enabled);
        self
    }
    /// Opt-in forecast admission for an already enabled acquisition defense.
    pub fn with_acquisition_clearance(mut self, enabled: bool) -> Self {
        self.0.configure_acquisition_clearance(enabled);
        self
    }
    /// Opt-in first-site deadline and local waiting guidance for comparison.
    pub fn with_bounded_acquisition(mut self, enabled: bool) -> Self {
        self.0.bounded_acquisition = enabled;
        self
    }
    /// Opt-in response to confirmed cover failures; standard defaults omit it.
    pub fn with_cover_response(mut self, enabled: bool) -> Self {
        assert!(!enabled || self.0.policy() == MissionPolicy::ValuePlanner);
        assert!(enabled || !self.0.initial_cover);
        self.0.cover_response = enabled;
        self
    }
    /// Opt-in initial qualification; requires the bounded cover response.
    pub fn with_initial_cover(mut self, enabled: bool) -> Self {
        self.0.configure_initial_cover(enabled);
        self
    }
    /// Opt-in bounded waiting after a failed native local actual-hatch attempt.
    pub fn with_actual_route_recovery(mut self, enabled: bool) -> Self {
        self.0.configure_actual_route_recovery(enabled);
        self
    }
    /// Opt-in escape after a witnessed local actual-hatch capture abort.
    pub fn with_capture_escape(mut self, enabled: bool) -> Self {
        self.0.configure_capture_escape(enabled);
        self
    }
    /// Opt-in bounded transfer commitment following actual-hatch escape.
    pub fn with_escape_travel(mut self, enabled: bool) -> Self {
        self.0.configure_escape_travel(enabled);
        self
    }
    /// Opt-in clear entry geometry during the committed post-escape transfer.
    pub fn with_transfer_approach(mut self, enabled: bool) -> Self {
        self.0.configure_transfer_approach(enabled);
        self
    }
    /// Opt-in relative closing-speed limits during committed transfer.
    pub fn with_transfer_speed(mut self, enabled: bool) -> Self {
        self.0.configure_transfer_speed(enabled);
        self
    }
    /// Publish transfer legs for a learned flight host; the pilot's own
    /// transfer controls remain its fallback tick by tick.
    pub fn with_learned_transfer(mut self, enabled: bool) -> Self {
        self.0.configure_learned_transfer(enabled);
        self
    }
    /// Opt-in capture-failure context for initial and switched destinations.
    pub fn with_destination_retry(mut self, enabled: bool) -> Self {
        assert!(!enabled || self.0.policy() == MissionPolicy::ValuePlanner);
        self.0.enable_destination_retry(enabled);
        self
    }
    /// Opt-in v13 capture retry experiment; policy defaults leave it disabled.
    pub fn with_cover_retry_cooldown(mut self, enabled: bool) -> Self {
        assert!(!enabled || self.0.policy() == MissionPolicy::ValuePlanner);
        self.0.cover_retry_cooldown = enabled;
        self
    }
    /// Opt-in headless experiment; standard policy selection leaves it disabled.
    pub fn with_pursuit_disengagement(mut self, enabled: bool) -> Self {
        self.0.enable_pursuit_disengagement(enabled);
        self
    }
    /// Records successor forecasts without changing the mission's decisions.
    /// Requires an enabled pursuit-disengagement experiment.
    pub fn with_disengagement_handoff_probe(mut self, enabled: bool) -> Self {
        self.0.configure_handoff_probe(enabled);
        self
    }
    /// Request diagnostic destination material/cover evidence during escape.
    /// Requires a host using the shared live-planning adapter.
    pub fn with_destination_cover_probe(mut self, enabled: bool) -> Self {
        self.0.configure_destination_cover_probe(enabled);
        self
    }
    /// Experimental wall-aware escape and successor-transfer guidance. Requires
    /// pursuit disengagement; default policies retain their previous controls.
    pub fn with_disengagement_boundary_guidance(mut self, enabled: bool) -> Self {
        self.0.configure_disengagement_boundary(enabled);
        self
    }
}
impl std::ops::Deref for MissionBot {
    type Target = MaterialMissionPilot;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl std::ops::DerefMut for MissionBot {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_common::Scenario;
    use scenario_spacewars::{PlayerId, surface_sortie::SurfaceSortieScenario};
    use std::time::Duration;

    #[test]
    fn live_claim_ablation_preserves_powered_sensing_and_reset_configuration() {
        let context = BrainReset {
            actor: PlayerId::PLAYER_1,
            episode_seed: 42,
        };
        let powered = MissionBot::new(MissionPolicy::ValuePlanner, context, Default::default())
            .with_powered_capture(true)
            .with_active_flight_checks(true);
        assert!(!powered.telemetry().live_claim_stopping_disabled);
        assert!(
            serde_json::to_value(powered.telemetry())
                .unwrap()
                .get("live_claim_stopping_disabled")
                .is_none()
        );
        let mut ablated = powered.clone().with_live_claim_stopping(false);
        assert_eq!(
            serde_json::to_value(ablated.descriptor()).unwrap(),
            serde_json::to_value(powered.descriptor()).unwrap(),
        );
        let request = ablated.sensor_request();
        assert_eq!(
            request.objective_planning,
            powered.sensor_request().objective_planning
        );
        assert!(request.vehicle_flight.is_none() && request.destination_cover.is_none());
        assert_eq!(request.site, powered.sensor_request().site);
        assert!(request.last_survey.is_none());
        assert_eq!(
            ablated.objective_planning(),
            ObjectivePlanning::JetpackRoundTrip
        );
        let mut state = SurfaceSortieScenario::init_material_travel(42, false);
        SurfaceSortieScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
        let observation =
            state.mission_observation_with_cadence(0, ablated.sensor_request(), Default::default());
        let mut copy = ablated.clone();
        assert_eq!(ablated.intent(&observation), copy.intent(&observation));
        ablated.reset(context);
        assert!(ablated.telemetry().powered_capture);
        assert!(ablated.telemetry().live_claim_stopping_disabled);
        let request = ablated.sensor_request();
        assert_eq!(
            request.objective_planning,
            powered.sensor_request().objective_planning
        );
        assert!(request.vehicle_flight.is_none() && request.destination_cover.is_none());
        assert_eq!(request.site, powered.sensor_request().site);
        assert!(request.last_survey.is_none());
    }

    #[test]
    #[should_panic]
    fn live_claim_ablation_requires_powered_capture() {
        MissionBot::new(
            MissionPolicy::ValuePlanner,
            BrainReset {
                actor: PlayerId::PLAYER_1,
                episode_seed: 42,
            },
            Default::default(),
        )
        .with_live_claim_stopping(false);
    }

    #[test]
    fn identity_sensor_profile_clone_and_reset_remain_bound_to_selection() {
        let mut state = SurfaceSortieScenario::init_material_travel(42, false);
        SurfaceSortieScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
        let context = BrainReset {
            actor: PlayerId::PLAYER_1,
            episode_seed: 42,
        };
        for policy in MissionPolicy::ALL {
            assert_eq!(policy.id().parse::<MissionPolicy>().unwrap(), policy);
            let mut bot = MissionBot::new(policy, context, CombatBreakSettings::default());
            assert_eq!(
                bot.sensor_request().objective_planning,
                policy.objective_planning()
            );
            let o =
                state.mission_observation_with_cadence(0, bot.sensor_request(), Default::default());
            let mut copy = bot.clone();
            let action = bot.intent(&o);
            assert_eq!(copy.intent(&o), action);
            assert_eq!(bot.intent(&o), action);
            assert_eq!(bot.telemetry(), copy.telemetry());
            bot.reset(context);
            assert_eq!(bot.telemetry().policy, policy.id());
            assert_eq!(
                bot.sensor_request().objective_planning,
                policy.objective_planning()
            );
            assert_eq!(
                bot.telemetry(),
                MissionBot::new(policy, context, CombatBreakSettings::default()).telemetry()
            );
        }
        assert!("material_mission_latest".parse::<MissionPolicy>().is_err());
        assert_eq!(
            MaterialMissionPilot::new(context, CombatBreakSettings::default())
                .telemetry()
                .policy,
            MissionPolicy::Legacy.id()
        );
    }
}
