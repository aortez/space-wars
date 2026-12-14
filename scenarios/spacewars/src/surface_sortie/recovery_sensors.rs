//! Additive task sensors. Historical V1/V2 observations retain their semantics.
use super::*;
use flight::PilotObservationV2;
use pilot::{LANDING_SITE_COUNT, LandingSiteId, LandingSiteQuery, PilotLandingSite};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RecoveryTaskObservationV1 {
    pub version: u32,
    pub flight: PilotObservationV2,
    /// Candidate sites for the current vehicle geometry, including pod feet
    /// and hatch. Empty while queries are dirty, or the vehicle is unavailable.
    pub sites: Vec<PilotLandingSite>,
    /// Bounded, read-only outer-surface sampling for on-foot tasks. Historical
    /// flight/pilot observations and their policies remain unchanged.
    pub ground: Option<ground_navigation::GroundMap>,
    pub rebuild: Option<rebuild_placement::RebuildRelocationSurvey>,
    pub jetpack: Option<jetpack::JetpackNavigationObservation>,
    pub pod_righting: Option<pod_righting::PodRightingObservation>,
    pub posture: Option<ground_posture::GroundPostureObservation>,
    pub claim_footing: Option<claim_footing::ClaimFootingSurvey>,
}
impl SurfaceSortieState {
    /// Read-only replay instrumentation: retain the recorded survey cadence
    /// while reconstructing a controller from its original task start.
    #[cfg(feature = "sensor-profile")]
    pub fn recovery_observation_for_replay(
        &self,
        player: usize,
        query: LandingSiteQuery,
    ) -> RecoveryTaskObservationV1 {
        self.recovery_task_observation_with_query(player, query)
    }

    /// On-foot traversal and return use the current ship's entrances. Skip
    /// surveying prospective landing sites on every step of the walk.
    pub fn ground_task_observation(&self, player: usize) -> RecoveryTaskObservationV1 {
        self.recovery_task_observation_with_query(player, LandingSiteQuery::NotRequested)
    }

    pub fn recovery_task_observation(
        &self,
        player: usize,
        site: Option<LandingSiteId>,
    ) -> RecoveryTaskObservationV1 {
        self.recovery_task_observation_with_query(player, site.into())
    }

    pub(super) fn recovery_task_observation_with_query(
        &self,
        player: usize,
        query: LandingSiteQuery,
    ) -> RecoveryTaskObservationV1 {
        self.recovery_task_observation_with_search(player, query, None)
    }

    /// Experimental caller-owned search progress. Repeated reads with the
    /// same request cannot consume candidates or mutate the native world.
    #[cfg(feature = "terrain-recovery")]
    pub fn recovery_observation_with_rebuild_search(
        &self,
        player: usize,
        query: LandingSiteQuery,
        search: &rebuild_placement::RebuildSearchProgress,
    ) -> RecoveryTaskObservationV1 {
        self.recovery_task_observation_with_search(player, query, Some(search))
    }

    fn recovery_task_observation_with_search(
        &self,
        player: usize,
        query: LandingSiteQuery,
        search: Option<&rebuild_placement::RebuildSearchProgress>,
    ) -> RecoveryTaskObservationV1 {
        #[cfg(feature = "sensor-profile")]
        let _profile = super::sensor_profile::Scope::new("recovery_task_observation");
        let flight = self.flight_pilot_observation_with_query(player, query);
        let p = &flight.pilot;
        let sites = if !p.queries_ready || !p.ship_available {
            Vec::new()
        } else if p.ship_form == ShipForm::Ship {
            p.sites.clone()
        } else if let LandingSiteQuery::Selected(id) = query {
            self.vehicle_landing_site(player, id, true)
                .into_iter()
                .collect()
        } else if query == LandingSiteQuery::Survey {
            (0..LANDING_SITE_COUNT)
                .filter_map(|bearing| {
                    self.vehicle_landing_site(
                        player,
                        LandingSiteId {
                            planet: p.planet.index,
                            bearing,
                        },
                        true,
                    )
                })
                .collect()
        } else {
            Vec::new()
        };
        let ground = self.ground_navigation_map(player);
        let claim_footing = self.claim_footing_survey(p, ground.as_ref());
        let posture = self.ground_posture_observation(player, p);
        let rebuild = if let Some(search) = search {
            self.rebuild_relocation_survey_with_search(player, Some(search))
        } else {
            self.rebuild_relocation_survey(player)
        };
        let jetpack = self.jetpack_navigation_with_ground(player, ground.as_ref());
        let pod_righting = self.pilots.get(player).and_then(|pilot| {
            pilot.pod_righting_observation(
                &self.world.physics,
                &self.world.ships[pilot.vehicle.0],
                &p.landing,
            )
        });
        RecoveryTaskObservationV1 {
            version: 1,
            flight,
            sites,
            ground,
            rebuild,
            jetpack,
            pod_righting,
            posture,
            claim_footing,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pod_sensors_are_additive_read_only_and_wait_for_clean_queries() {
        let mut state = SurfaceSortieScenario::init_material(42, 1);
        let dt = Duration::from_nanos(16_666_667);
        SurfaceSortieScenario::step(&mut state, &[], dt);
        let old = state.flight_pilot_observation(0, None);
        assert_eq!(state.recovery_task_observation(0, None).flight, old);
        let health = state.world.ships[0].life_max;
        state.world.ships[0].translate_life(-health);
        SurfaceSortieScenario::step(&mut state, &[], dt);
        let before = state.world.tick;
        let bodies = state.world.physics.world.body_count();
        let old = state.flight_pilot_observation(0, None);
        assert!(old.pilot.sites.is_empty());
        let observation = state.recovery_task_observation(0, None);
        assert_eq!(observation.flight, old);
        assert!(!observation.sites.is_empty());
        assert!(observation.sites.len() <= usize::from(LANDING_SITE_COUNT));
        assert_eq!(state.world.tick, before);
        assert_eq!(state.world.physics.world.body_count(), bodies);
        state.world.physics.material_queries_dirty = true;
        assert!(state.recovery_task_observation(0, None).sites.is_empty());
        assert!(state.world.physics.material_queries_dirty);
    }
}
