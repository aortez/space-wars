//! Forecast access to an existing flag with the proposed landed hull present.
//! These bounded measurements guide site selection, never transfer or claim permissions.
use super::*;
use ground_navigation::{
    GROUND_REFRESH_TICKS, GROUND_SAMPLES, GroundMap, GroundNode, GroundRouteDiagnostics,
};
use pilot::{LandingSiteId, PilotObservationV1};

mod diagnostics;
pub use diagnostics::{
    JetpackLandingDiagnostic, LandingModelMeasurement, LandingModelPair, LandingSiteTopology,
    LandingTopology, TopologyRoute,
};

pub const MAX_OBJECTIVE_SITES: usize = 8;

/// Versioned sensor semantics, selected by the policy rather than by the world.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ObjectivePlanning {
    #[default]
    Legacy,
    JointRoundTrip,
    JetpackRoundTrip,
}
impl ObjectivePlanning {
    pub fn is_legacy(&self) -> bool {
        *self == Self::Legacy
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct LandingObjective {
    pub planet: usize,
    pub revision: u64,
    pub owner: PlayerId,
    /// Flag position in the retained planet's local frame.
    pub position: Vec2,
    pub range: f32,
}

impl LandingObjective {
    pub fn read(p: &PilotObservationV1) -> Option<Self> {
        let claim = p.planet.claim.as_ref()?;
        let flag = claim.flag.filter(|_| claim.owner != Some(p.owner))?;
        Some(Self {
            planet: p.planet.index,
            revision: p.planet.revision,
            owner: flag.player,
            position: (flag.position - p.planet.motion.position)
                .rotate_radians(-p.planet.motion.angle),
            range: claim.flag_interaction_range - 0.2,
        })
    }

    pub fn matches(self, other: Self) -> bool {
        self.revision == other.revision && self.same_flag(other)
    }

    pub fn same_flag(self, other: Self) -> bool {
        self.planet == other.planet
            && self.owner == other.owner
            && self.position.distance_to(other.position) < 0.5
            && (self.range - other.range).abs() < 0.01
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LandingObjectiveRoute {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crossing: Option<jetpack::forecast::VehicleCrossingForecast>,

    /// Absent for the check at the actual touchdown pose.
    pub site: Option<LandingSiteId>,
    pub outbound: GroundRouteDiagnostics,
    pub returning: Option<GroundRouteDiagnostics>,
    /// Jointly selected flag footing. Absent from the historical sensor profile.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<GroundNode>,
}

impl LandingObjectiveRoute {
    pub fn cost(&self) -> Option<f32> {
        if self.crossing.is_some_and(|c| !c.is_valid()) {
            return None;
        }
        let returning = self.returning.as_ref()?;
        if [&self.outbound, returning].iter().any(|r| {
            r.failure.is_some()
                || r.partial
                || !r.length.is_finite()
                || r.length < 0.0
                || r.start_node.is_none()
                || r.reachable_nodes == 0
                || r.destination_nodes == 0
                || r.jumps > GROUND_SAMPLES
                || r.flights > usize::from(self.crossing.is_some())
        }) {
            return None;
        }
        // Express the round trip at walking speed in the flight selector's
        // distance units (38 / 5 = 7.6), with a small per-jump time allowance.
        let flight_cost = self.crossing.map_or(0.0, |c| {
            // Include a full recharge and use the slower measured direction.
            let seconds = c.flights.iter().map(|f| f.seconds).fold(0.0, f32::max)
                + engine_rapier::spaceling::jetpack::RECHARGE_SECONDS;
            (seconds * 38.0 - c.plan.start.distance_to(c.plan.destination) * 7.6).max(0.0)
        });
        Some(
            (self.outbound.length + returning.length) * 7.6
                + (self.outbound.jumps + returning.jumps) as f32 * 15.0
                + (self.outbound.flights + returning.flights) as f32 * flight_cost,
        )
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LandingObjectiveSurvey {
    #[serde(skip_serializing_if = "ObjectivePlanning::is_legacy")]
    pub planning: ObjectivePlanning,
    pub version: u32,
    pub actor: PlayerId,
    pub tick: u64,
    /// Publication after live dependency checks; `tick` remains the source tick.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub validated_tick: Option<u64>,
    /// Only the returned successful paths were revalidated. Omitted candidates
    /// are unknown; optimality and negative results from the old map may be stale.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub validated_routes_only: bool,
    pub objective: LandingObjective,
    pub sites: Vec<LandingObjectiveRoute>,
    pub actual: Option<LandingObjectiveRoute>,
}

impl LandingObjectiveSurvey {
    pub fn is_current(&self, tick: u64) -> bool {
        self.tick == tick
            || self.validated_tick == Some(tick)
                && self.tick <= tick
                && tick - self.tick <= live_planning::MAX_SURVEY_AGE_TICKS
    }
}

impl SurfaceSortieState {
    pub(super) fn landing_objective_survey(
        &self,
        player: usize,
        p: &PilotObservationV1,
        cover: &[combat::LandingCover],
        planning: ObjectivePlanning,
    ) -> Option<LandingObjectiveSurvey> {
        #[cfg(feature = "sensor-profile")]
        let _profile = super::sensor_profile::Scope::new("landing_objective_survey");
        if p.planet
            .claim
            .as_ref()
            .and_then(|claim| claim.owner)
            .is_some_and(|owner| self.world.same_side(owner.index(), player))
        {
            return None;
        }
        let objective = LandingObjective::read(p)?;
        if !p.queries_ready
            || !matches!(p.location, PilotLocation::Aboard(_))
            || p.ship_form != ShipForm::Ship
            || !p.ship_available
            || !(p.tick + ground_navigation::ground_refresh_offset(player))
                .is_multiple_of(GROUND_REFRESH_TICKS)
        {
            return None;
        }
        if planning == ObjectivePlanning::JetpackRoundTrip {
            use engine_core::planning::PlanningJob;
            let mut job = self.objective_job_with_planning(
                player,
                p,
                cover,
                std::sync::Arc::new(self.world.physics.world.query_snapshot()),
                None,
                false,
                planning,
            )?;
            while job.next_work().is_some() {
                job.step();
            }
            return job.output().cloned();
        }
        // Forecast ground jumps at the objective, rather than using an airborne
        // ship's weaker gravity or an absent spaceling's zero acceleration.
        let flag =
            p.planet.motion.position + objective.position.rotate_radians(p.planet.motion.angle);
        let gravity = self
            .world
            .planets
            .iter()
            .map(|body| compatibility::source_acceleration(body.position, body.mass, flag).length())
            .sum::<f32>()
            + self.world.sun.map_or(0.0, |sun| {
                compatibility::source_acceleration(sun.position, sun.mass, flag).length()
            });
        let map = self.survey_ground_with_gravity(
            player,
            p.planet.index,
            0..GROUND_SAMPLES as u16,
            true,
            gravity,
        )?;
        let ship = self.replacement_ship(player);
        let spec = Self::spec();
        let clearance_radius = physics::SpacewarsPhysics::surface_vehicle_clearance_radius(&ship)
            + spec.half_height()
            + 0.02;
        let preview = self.world.physics.surface_vehicle_capsule_clearance(
            self.pilots[player].vehicle.0,
            &ship,
            spec.half_segment,
            spec.radius + 0.02,
        );
        #[cfg(feature = "sensor-profile")]
        let clearance_samples = super::sensor_profile::Counter::new("objective_clearance_samples");
        #[cfg(feature = "sensor-profile")]
        let hull_tests = super::sensor_profile::Counter::new("objective_hull_tests");
        let measure = |id, vehicle: Vec2, angle: f32, hatch: Vec2, hatches: [Option<Vec2>; 2]| {
            #[cfg(feature = "sensor-profile")]
            let _profile = super::sensor_profile::Scope::new("landing_objective_candidate");
            let avoiding = map.avoiding(gravity, |position| {
                #[cfg(feature = "sensor-profile")]
                clearance_samples.add(1);
                let world =
                    p.planet.motion.position + position.rotate_radians(p.planet.motion.angle);
                world.distance_to(vehicle) > clearance_radius || {
                    #[cfg(feature = "sensor-profile")]
                    hull_tests.add(1);
                    preview(
                        world,
                        rotation_for_direction(position) + p.planet.motion.angle,
                        vehicle,
                        angle,
                    )
                }
            });
            let hatch = (hatch - p.planet.motion.position).rotate_radians(-p.planet.motion.angle);
            let hatches = hatches.map(|h| {
                h.map(|point| {
                    (point - p.planet.motion.position).rotate_radians(-p.planet.motion.angle)
                })
            });
            measure_route(&avoiding, id, hatch, hatches, objective, planning)
        };
        let mut candidates: Vec<_> = p.sites.iter().collect();
        candidates.sort_by(|a, b| {
            a.hatch_position
                .distance_to(flag)
                .total_cmp(&b.hatch_position.distance_to(flag))
        });
        // Reserve half the bounded shortlist for sheltered alternatives. A
        // short exposed walk must not hide every usable covered approach.
        let mut shortlisted: Vec<_> = candidates
            .iter()
            .copied()
            .take(MAX_OBJECTIVE_SITES / 2)
            .collect();
        for candidate in candidates
            .iter()
            .copied()
            .filter(|site| {
                cover
                    .iter()
                    .any(|c| c.site == site.id && c.grounded && c.approach && c.departure)
            })
            .chain(candidates.iter().copied())
        {
            if shortlisted.len() == MAX_OBJECTIVE_SITES {
                break;
            }
            if !shortlisted.iter().any(|site| site.id == candidate.id) {
                shortlisted.push(candidate);
            }
        }
        let sites = shortlisted
            .into_iter()
            .map(|site| {
                measure(
                    Some(site.id),
                    site.vehicle_position,
                    rotation_for_direction(site.normal),
                    site.hatch_position,
                    site.boarding_hatches,
                )
            })
            .collect();
        let actual = if p.landing.phase == LandingPhase::Landed {
            p.hatch.map(|hatch| {
                measure(
                    None,
                    p.ship.position,
                    p.ship.angle,
                    hatch,
                    p.boarding_hatches,
                )
            })
        } else {
            None
        };
        Some(LandingObjectiveSurvey {
            planning,
            version: 1,
            actor: p.owner,
            tick: p.tick,
            validated_tick: None,
            validated_routes_only: false,
            objective,
            sites,
            actual,
        })
    }
}

fn measure_route(
    map: &GroundMap,
    site: Option<LandingSiteId>,
    hatch: Vec2,
    hatches: [Option<Vec2>; 2],
    objective: LandingObjective,
    planning: ObjectivePlanning,
) -> LandingObjectiveRoute {
    #[cfg(feature = "sensor-profile")]
    let _profile = super::sensor_profile::Scope::new("landing_objective_routes");
    let routes = map.routes();
    if !planning.is_legacy() {
        let trip =
            routes.round_trip_to_hatches(hatch, objective.position, objective.range, hatches);
        return LandingObjectiveRoute {
            crossing: None,
            site,
            outbound: trip.outbound.diagnostics,
            returning: trip.returning.map(|r| r.diagnostics),
            endpoint: trip.endpoint,
        };
    }
    let outbound = routes.route_to_actor_target(hatch, objective.position, objective.range);
    let returning = outbound
        .path
        .last()
        .and_then(|id| map.nodes.iter().find(|n| n.id == *id))
        .map(|node| routes.route_to_hatches(node.position, hatches).diagnostics);
    LandingObjectiveRoute {
        crossing: None,
        endpoint: None,
        site,
        outbound: outbound.diagnostics,
        returning,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ground_navigation::{GroundEdge, GroundEdgeKind, GroundNode, GroundRouteFailure};

    #[test]
    fn one_way_ground_is_not_a_round_trip_and_partial_routes_are_not_access() {
        let mut map = GroundMap {
            version: 1,
            actor: PlayerId::PLAYER_1,
            planet: 0,
            revision: 1,
            tick: 0,
            nodes: (0..4)
                .map(|id| GroundNode {
                    id,
                    position: Vec2::new(f32::from(id) * 2.0, 60.0),
                    normal: Vec2::Y,
                })
                .collect(),
            edges: (0..3)
                .map(|id| GroundEdge {
                    from: id,
                    to: id + 1,
                    kind: GroundEdgeKind::Walk,
                    length: 2.0,
                })
                .collect(),
            rejected: vec![],
        };
        let objective = LandingObjective {
            planet: 0,
            revision: 1,
            owner: PlayerId::PLAYER_2,
            position: Vec2::new(6.0, 60.9),
            range: 1.0,
        };
        let start = Vec2::new(0.0, 60.0);
        let one_way = measure_route(
            &map,
            None,
            start,
            [Some(start), None],
            objective,
            ObjectivePlanning::Legacy,
        );
        assert!(one_way.outbound.failure.is_none());
        assert_eq!(
            one_way.returning.as_ref().unwrap().failure,
            Some(GroundRouteFailure::Disconnected)
        );
        assert!(one_way.cost().is_none());
        map.edges.extend((0..3).map(|id| GroundEdge {
            from: id + 1,
            to: id,
            kind: GroundEdgeKind::Walk,
            length: 2.0,
        }));
        assert!(
            measure_route(
                &map,
                None,
                start,
                [Some(start), None],
                objective,
                ObjectivePlanning::Legacy
            )
            .cost()
            .is_some()
        );
        map.edges.clear();
        let disconnected = measure_route(
            &map,
            None,
            start,
            [Some(start), None],
            objective,
            ObjectivePlanning::Legacy,
        );
        assert!(disconnected.cost().is_none());
        assert!(disconnected.returning.is_none());
    }

    #[test]
    fn objective_surveys_are_bounded_read_only_and_absent_without_an_enemy_flag() {
        let mut state = SurfaceSortieScenario::init_material_combat(42);
        for _ in 0..GROUND_REFRESH_TICKS {
            SurfaceSortieScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
        }
        let mut p = state.pilot_observation(0, None);
        assert!(
            state
                .landing_objective_survey(0, &p, &[], ObjectivePlanning::Legacy)
                .is_none()
        );
        // Supply a target observation while retaining the real material and hull
        // geometry. This sensor test makes no claim or ownership transition.
        let site = p.sites[0];
        let claim = p.planet.claim.as_mut().unwrap();
        claim.owner = Some(PlayerId::PLAYER_2);
        claim.flag = Some(PlanetFlagObservation {
            player: PlayerId::PLAYER_2,
            position: site.hatch_position,
            normal: site.normal,
            raised_fraction: 1.0,
        });
        let before = state.world.physics.world.snapshot_bytes().unwrap();
        let audit = state.terrain_diagnostics();
        let survey = state
            .landing_objective_survey(0, &p, &[], ObjectivePlanning::Legacy)
            .unwrap();
        assert!(!survey.sites.is_empty() && survey.sites.len() <= MAX_OBJECTIVE_SITES);
        assert_eq!(
            survey,
            state
                .landing_objective_survey(0, &p, &[], ObjectivePlanning::Legacy)
                .unwrap()
        );
        assert_eq!(state.world.physics.world.snapshot_bytes().unwrap(), before);
        assert_eq!(
            serde_json::to_value(state.terrain_diagnostics()).unwrap(),
            serde_json::to_value(audit).unwrap()
        );
        p.sites = vec![site];
        assert_eq!(
            state
                .landing_objective_survey(0, &p, &[], ObjectivePlanning::Legacy)
                .unwrap()
                .sites
                .len(),
            1
        );
        p.tick += 1;
        assert!(
            state
                .landing_objective_survey(0, &p, &[], ObjectivePlanning::Legacy)
                .is_none()
        );
        p.tick -= 1;
        state.world.physics.material_queries_dirty = true;
        assert!(
            state
                .landing_objective_survey(0, &p, &[], ObjectivePlanning::Legacy)
                .is_none()
        );
        assert!(state.world.physics.material_queries_dirty);
        state.world.physics.material_queries_dirty = false;
        p.planet.claim.as_mut().unwrap().owner = Some(p.owner);
        assert!(
            state
                .landing_objective_survey(0, &p, &[], ObjectivePlanning::Legacy)
                .is_none()
        );
    }
}
