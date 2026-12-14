//! Opt-in weapons and read-only tactical sensors for the material flight scale.
//! Shots, occlusion, damage and ship loss use the shared Spacewars step.
use super::*;
use pilot::{LandingSiteId, LandingSiteQuery, MaterialFlightStart, PilotMotion};
use recovery_sensors::RecoveryTaskObservationV1;

const WEAPON_ACTION: u32 = 0x5355_0005;
pub const CANNON_RECOIL: f32 = 8.0;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SurfaceWeaponAction {
    pub laser: bool,
    pub cannon: bool,
}
impl SurfaceWeaponAction {
    pub fn encode(self, owner: PlayerId) -> Action {
        Action::scenario(
            WEAPON_ACTION,
            vec![owner.index() as u8, self.laser as u8, self.cannon as u8],
        )
    }
    pub fn decode(action: &Action) -> Option<(PlayerId, Self)> {
        let Action::Scenario {
            kind: WEAPON_ACTION,
            payload,
        } = action
        else {
            return None;
        };
        if payload.len() != 3 || payload[1..].iter().any(|v| *v > 1) {
            return None;
        }
        Some((
            PlayerId::from_index(payload[0] as usize)?,
            Self {
                laser: payload[1] != 0,
                cannon: payload[2] != 0,
            },
        ))
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct CombatTelemetry {
    pub shells_fired: u64,
    pub cannon_hits: u64,
    pub laser_hit_ticks: u64,
    pub last_hit_taken_tick: Option<u64>,
    pub last_hit_source: Option<&'static str>,
}
#[derive(Debug, Clone, Default)]
pub(crate) struct CombatSeat {
    pub input: SurfaceWeaponAction,
    pub telemetry: CombatTelemetry,
}
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct CombatTarget {
    pub owner: PlayerId,
    pub motion: PilotMotion,
    pub health: f32,
    pub health_fraction: f32,
    /// A pilot with neither a ship nor a tank is on foot.
    pub ship_form: Option<ShipForm>,
    /// The same chassis listed in the mission's tanks. Health is its armor.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tank: Option<TankId>,
    /// First-solid query to the target center, excluding the observing actor.
    pub visible: bool,
    pub ground_occluded: bool,
}
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CombatObservationV2 {
    pub version: u32,
    pub recovery: RecoveryTaskObservationV1,
    /// Nearest living opponent, at the body carrying that pilot.
    pub target: Option<CombatTarget>,
    /// All living opponents in matches with more than two seats, nearest first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub targets: Vec<CombatTarget>,
    pub laser_available: bool,
    pub cannon_ready: bool,
    pub supply: Option<weapons::WeaponSupplyObservation>,
    pub weapons: CombatTelemetry,
}

/// Cover is measured against surviving planet material, never inferred from
/// the old circular outline or a detached fragment. One requested site keeps
/// steady flight queries bounded; a survey samples at most 64 sites.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct LandingCover {
    pub site: LandingSiteId,
    pub grounded: bool,
    pub approach: bool,
    pub departure: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TacticalSortieObservationV1 {
    pub version: u32,
    pub combat: CombatObservationV2,
    pub cover: Vec<LandingCover>,
    pub landing_objective: Option<landing_objective::LandingObjectiveSurvey>,
    /// The same conservative acceleration at the flag used by ground-route
    /// surveys. It is independent of the observing ship's altitude; zero when
    /// there is no flag objective. This is cheap source math, not a query/solve.
    pub objective_gravity: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub objective_work: Option<live_planning::ObjectiveWorkState>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub objective_evidence: Option<live_planning::ObjectiveWorkEvidence>,
    pub sun: Option<SolarHazard>,
    /// Prescribed circular motion about the sun, absent for linear fixtures.
    pub planet_orbit_omega: Option<f32>,
}

impl SurfaceSortieScenario {
    /// Fixed initial conditions for paired landing trials. Health is set only
    /// during construction; subsequent damage and recovery remain physical.
    pub fn init_material_combat_trial(
        seed: u64,
        starts: &[(PlayerId, MaterialFlightStart)],
        health_percent: [f32; 2],
    ) -> SurfaceSortieState {
        let mut state = Self::init_material_combat_flight(seed, starts);
        for (seat, health) in health_percent.into_iter().enumerate() {
            assert!(health.is_finite() && (1.0..=100.0).contains(&health));
            let ship = &mut state.world.ships[state.pilots[seat].vehicle.0];
            ship.life = ship.life_max * health / 100.0;
        }
        state
    }

    pub fn init_material_combat(seed: u64) -> SurfaceSortieState {
        Self::init_material_combat_flight(
            seed,
            &[
                (
                    PlayerId::PLAYER_1,
                    MaterialFlightStart {
                        bearing: -0.5,
                        altitude: 90.0,
                        radial_speed: 0.0,
                        lateral_speed: 0.0,
                        heading_offset: 0.0,
                    },
                ),
                (
                    PlayerId::PLAYER_2,
                    MaterialFlightStart {
                        bearing: 0.5,
                        altitude: 90.0,
                        radial_speed: 0.0,
                        lateral_speed: 0.0,
                        heading_offset: 0.0,
                    },
                ),
            ],
        )
    }
    /// Initial placements only; no scripted damage, ownership or recovery.
    pub fn init_material_combat_flight(
        seed: u64,
        starts: &[(PlayerId, MaterialFlightStart)],
    ) -> SurfaceSortieState {
        let mut state = Self::init_material_flight(seed, 2, starts);
        state.enable_pilot_combat();
        state
    }
}
impl SurfaceSortieState {
    pub(super) fn enable_pilot_combat(&mut self) {
        self.enable_jetpacks();
        for pilot in &mut self.pilots {
            pilot.combat = Some(CombatSeat::default());
            self.world.ships[pilot.vehicle.0].enable_weapon_supply();
        }
    }

    pub fn tactical_sortie_observation(
        &self,
        player: usize,
        site: Option<LandingSiteId>,
    ) -> TacticalSortieObservationV1 {
        self.tactical_sortie_observation_with_query(player, site.into())
    }

    pub(super) fn tactical_sortie_observation_with_query(
        &self,
        player: usize,
        query: LandingSiteQuery,
    ) -> TacticalSortieObservationV1 {
        self.tactical_sortie_observation_with_planning(player, query, Default::default())
    }

    /// Explicit policy sensor profile; the historical observation API remains legacy.
    pub fn tactical_sortie_observation_with_planning(
        &self,
        player: usize,
        query: LandingSiteQuery,
        planning: landing_objective::ObjectivePlanning,
    ) -> TacticalSortieObservationV1 {
        self.tactical_sortie_observation_profile(player, query, planning, true)
    }

    pub fn tactical_sortie_observation_for_live_planning(
        &self,
        player: usize,
        query: LandingSiteQuery,
    ) -> TacticalSortieObservationV1 {
        self.tactical_sortie_observation_profile(
            player,
            query,
            landing_objective::ObjectivePlanning::JointRoundTrip,
            false,
        )
    }

    pub fn tactical_sortie_observation_for_live_profile(
        &self,
        player: usize,
        query: LandingSiteQuery,
        planning: landing_objective::ObjectivePlanning,
    ) -> TacticalSortieObservationV1 {
        assert!(!planning.is_legacy());
        self.tactical_sortie_observation_profile(player, query, planning, false)
    }

    pub(super) fn tactical_sortie_observation_profile(
        &self,
        player: usize,
        query: LandingSiteQuery,
        planning: landing_objective::ObjectivePlanning,
        objective_surveys: bool,
    ) -> TacticalSortieObservationV1 {
        #[cfg(feature = "sensor-profile")]
        let _profile = super::sensor_profile::Scope::new("tactical_sortie_observation");
        let combat = self.combat_observation_with_query(player, query);
        self.tactical_sortie_from_combat(player, combat, planning, objective_surveys)
    }

    /// Reuse the same local sensor composition with one enhanced recovery read.
    #[cfg(feature = "terrain-recovery")]
    pub(super) fn tactical_sortie_with_rebuild_search(
        &self,
        player: usize,
        query: LandingSiteQuery,
        planning: landing_objective::ObjectivePlanning,
        search: &rebuild_placement::RebuildSearchProgress,
    ) -> TacticalSortieObservationV1 {
        #[cfg(feature = "sensor-profile")]
        let _profile = super::sensor_profile::Scope::new("tactical_sortie_observation");
        let combat = self.combat_observation_with_rebuild_search(player, query, search);
        self.tactical_sortie_from_combat(player, combat, planning, true)
    }

    fn tactical_sortie_from_combat(
        &self,
        player: usize,
        mut combat: CombatObservationV2,
        planning: landing_objective::ObjectivePlanning,
        objective_surveys: bool,
    ) -> TacticalSortieObservationV1 {
        if planning == landing_objective::ObjectivePlanning::JetpackRoundTrip {
            self.add_vehicle_forecast(player, &mut combat.recovery);
        }
        let cover: Vec<_> = combat
            .recovery
            .flight
            .pilot
            .sites
            .iter()
            .map(|site| self.landing_cover_with_queries(site, combat.target, || true))
            .collect();
        TacticalSortieObservationV1 {
            version: 1,
            objective_work: None,
            objective_evidence: None,
            objective_gravity: self.objective_gravity(&combat.recovery.flight.pilot),
            landing_objective: objective_surveys
                .then(|| {
                    self.landing_objective_survey(
                        player,
                        &combat.recovery.flight.pilot,
                        &cover,
                        planning,
                    )
                })
                .flatten(),
            combat,
            cover,
            sun: self.solar_hazard(),
            planet_orbit_omega: self.world.sun.and_then(|_| {
                matches!(
                    self.motion_preset,
                    SurfaceMotionPreset::Orbit
                        | SurfaceMotionPreset::Generated
                        | SurfaceMotionPreset::GeneratedSurfaceV1
                )
                .then_some(self.world.planets[self.motion_planet_index(player)].orbit_omega)
            }),
        }
    }

    pub fn combat_enabled(&self) -> bool {
        self.pilots.first().is_some_and(|p| p.combat.is_some())
    }
    pub fn combat_telemetry(&self, player: usize) -> CombatTelemetry {
        self.pilots[player]
            .combat
            .as_ref()
            .map_or(CombatTelemetry::default(), |c| c.telemetry)
    }
    pub(super) fn read_weapon_actions(&mut self, actions: &[Action]) {
        for (owner, action) in actions.iter().filter_map(SurfaceWeaponAction::decode) {
            if let Some(combat) = self
                .pilots
                .get_mut(owner.index())
                .and_then(|p| p.combat.as_mut())
            {
                combat.input = action;
            }
        }
    }
    pub fn combat_observation(
        &self,
        player: usize,
        site: Option<LandingSiteId>,
    ) -> CombatObservationV2 {
        self.combat_observation_with_query(player, site.into())
    }

    pub(super) fn combat_observation_with_query(
        &self,
        player: usize,
        query: LandingSiteQuery,
    ) -> CombatObservationV2 {
        #[cfg(feature = "sensor-profile")]
        let _profile = super::sensor_profile::Scope::new("combat_observation");
        let recovery = self.recovery_task_observation_with_query(player, query);
        self.combat_observation_from_recovery(player, recovery)
    }

    /// Explicit experimental recovery sensing without a second ordinary survey.
    #[cfg(feature = "terrain-recovery")]
    pub fn combat_observation_with_rebuild_search(
        &self,
        player: usize,
        query: LandingSiteQuery,
        search: &rebuild_placement::RebuildSearchProgress,
    ) -> CombatObservationV2 {
        let recovery = self.recovery_observation_with_rebuild_search(player, query, search);
        self.combat_observation_from_recovery(player, recovery)
    }

    fn combat_observation_from_recovery(
        &self,
        player: usize,
        recovery: RecoveryTaskObservationV1,
    ) -> CombatObservationV2 {
        let p = &recovery.flight.pilot;
        let ship = &self.world.ships[p.vehicle.0];
        let observer = self.occupied_body(&self.pilots[player]);
        let observer_origin = self
            .world
            .physics
            .world
            .motion(observer)
            .map(|motion| motion.position);
        let mut ranked_targets: Vec<(f32, usize, CombatTarget)> = self
            .pilots
            .iter()
            .enumerate()
            .filter_map(|(seat, other)| {
                if self.world.same_side(player, seat) || other.vitals.is_some_and(|v| !v.alive()) {
                    return None;
                }
                let (entity, health, maximum, ship_form) = match other.occupancy {
                    Occupancy::OnFoot(_) => (
                        MechanicalEntity::Spaceling(seat),
                        other.vitals?.health,
                        match_rules::PILOT_HEALTH,
                        None,
                    ),
                    Occupancy::Tank(id) => (
                        MechanicalEntity::Tank(id.entity()),
                        self.world.physics.tanks.health(id)?,
                        crate::tanks::TANK_HEALTH,
                        None,
                    ),
                    Occupancy::Ship => {
                        let target = &self.world.ships[other.vehicle.0];
                        if target.dead
                            || target.form == ShipForm::EscapePod && other.vitals.is_none()
                        {
                            return None;
                        }
                        let maximum = if target.form == ShipForm::EscapePod {
                            match_rules::POD_HULL_HEALTH
                        } else {
                            target.life_max.max(1.0)
                        };
                        (
                            MechanicalEntity::Ship(other.vehicle.0),
                            target.life,
                            maximum,
                            Some(target.form),
                        )
                    }
                };
                let motion = self.world.physics.world.motion(self.occupied_body(other))?;
                let trace = p
                    .queries_ready
                    .then(|| {
                        let origin = observer_origin?;
                        let delta = motion.position - origin;
                        self.world.physics.trace_sight(
                            observer.entity,
                            origin,
                            delta.normalized(),
                            delta.length(),
                        )
                    })
                    .flatten();
                let visible = trace.is_some_and(|hit| hit.target == Some(entity));
                let ground_occluded = trace.is_some_and(|hit| {
                    matches!(
                        hit.target,
                        Some(MechanicalEntity::Body(_) | MechanicalEntity::TerrainFragment(_))
                    )
                });
                let dist_sq = observer_origin
                    .map_or(0.0, |origin| (motion.position - origin).length_squared());
                Some((
                    dist_sq,
                    seat,
                    CombatTarget {
                        owner: other.owner,
                        health,
                        health_fraction: health / maximum,
                        ship_form,
                        tank: other.tank(),
                        visible,
                        ground_occluded,
                        motion: PilotMotion {
                            position: motion.position,
                            velocity: motion.linear_velocity,
                            angle: motion.angle,
                            spin: motion.angular_velocity,
                        },
                    },
                ))
            })
            .collect();
        ranked_targets.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let target = ranked_targets.first().map(|(_, _, target)| *target);
        let targets = if self.player_count() > 2 {
            ranked_targets
                .into_iter()
                .map(|(_, _, target)| target)
                .collect()
        } else {
            Vec::new()
        };
        let available = self.combat_enabled()
            && p.controls_armed
            && p.ship_available
            && p.ship_form == ShipForm::Ship
            && matches!(p.location, PilotLocation::Aboard(_));
        CombatObservationV2 {
            version: 2,
            target,
            targets,
            laser_available: available
                && ship
                    .armament
                    .as_ref()
                    .is_some_and(|a| a.laser_ready(ship.delta_time)),
            cannon_ready: available
                && ship.cannon_cooldown_remaining <= 0.0
                && ship.armament.as_ref().is_some_and(|a| a.cannon_ready()),
            supply: ship.weapon_supply(),
            weapons: self.combat_telemetry(player),
            recovery,
        }
    }
}

/// Read contact indices before debris cleanup compacts the shared collection.
pub(crate) fn record_hits(world: &SpacewarsState, pilots: &mut [SurfacePilot]) {
    for hit in &world.laser_hits {
        if let LaserTarget::Ship(target) | LaserTarget::Spaceling(target) = hit.target {
            if let Some(c) = pilots
                .iter_mut()
                .find(|p| p.vehicle.0 == hit.shooter)
                .and_then(|p| p.combat.as_mut())
            {
                c.telemetry.laser_hit_ticks += 1;
            }
            record_taken(pilots, target, world.tick + 1, "laser");
        }
    }
    for hit in &world.ship_debris_collisions {
        let Some(debris) = world.debris.get(hit.debris) else {
            continue;
        };
        if debris.kind == DebrisKind::Shell {
            record_missile_hit(pilots, hit.ship, debris.seat(), world.tick + 1);
        }
    }
    for hit in &world.blast_hits {
        let (MechanicalEntity::Ship(target) | MechanicalEntity::Spaceling(target)) = hit.target
        else {
            continue;
        };
        // A blast's hit is its shell's, counted once: a shell that struck the
        // body counted its hit there already.
        if shots::charged(world, hit.source, hit.target).is_some() {
            continue;
        }
        let seat = match hit.side {
            Some(Allegiance::Player(player)) => Some(player.index()),
            _ => None,
        };
        record_missile_hit(pilots, target, seat, world.tick + 1);
    }
}
pub(super) fn record_missile_hit(
    pilots: &mut [SurfacePilot],
    target: usize,
    shooter: Option<usize>,
    tick: u64,
) {
    if let Some(c) = pilots
        .iter_mut()
        .find(|p| Some(p.owner.index()) == shooter)
        .and_then(|p| p.combat.as_mut())
    {
        c.telemetry.cannon_hits += 1;
    }
    record_taken(pilots, target, tick, "cannon");
}
fn record_taken(pilots: &mut [SurfacePilot], target: usize, tick: u64, source: &'static str) {
    if let Some(c) = pilots
        .iter_mut()
        .find(|p| p.vehicle.0 == target)
        .and_then(|p| p.combat.as_mut())
    {
        c.telemetry.last_hit_taken_tick = Some(tick);
        c.telemetry.last_hit_source = Some(source);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const DT: Duration = Duration::from_nanos(16_666_667);
    #[test]
    fn tactical_cover_is_bounded_read_only_and_uses_current_material() {
        use engine_terrain::{Brush, EditMode, TerrainEdit};
        let mut state = SurfaceSortieScenario::init_material_combat(42);
        assert!(state.tactical_sortie_observation(0, None).cover.is_empty());
        SurfaceSortieScenario::step(&mut state, &[], DT);
        let before = SurfaceSortieScenario::observe(&state);
        let survey = state.tactical_sortie_observation(0, None);
        assert!(!survey.cover.is_empty() && survey.cover.len() <= 64);
        assert!(
            survey
                .cover
                .iter()
                .any(|c| c.grounded && c.approach && c.departure)
        );
        assert!(survey.cover.iter().any(|c| !c.grounded));
        assert_eq!(survey, state.tactical_sortie_observation(0, None));
        assert_eq!(
            before.payload,
            SurfaceSortieScenario::observe(&state).payload
        );
        let site = survey.combat.recovery.flight.pilot.sites[0];
        let requested = state.tactical_sortie_observation(0, Some(site.id));
        assert_eq!(requested.cover.len(), 1);
        assert_eq!(requested.cover[0].site, site.id);

        // Removing the surveyed footing invalidates the query until the shared
        // step rebuilds colliders. Neither sensor can make the old site usable.
        let cell = state.world.terrain.planets[&0]
            .field
            .local_to_cell(site.local_position - site.local_position.normalized() * 0.1)
            .unwrap();
        state
            .world
            .queue_planet_edit(
                0,
                TerrainEdit {
                    brush: Brush::Circle {
                        center: cell,
                        radius: 10,
                    },
                    mode: EditMode::Remove,
                },
            )
            .unwrap();
        SpacewarsScenario::prepare_terrain(&mut state.world, &[]);
        let dirty = state.tactical_sortie_observation(0, Some(site.id));
        assert!(!dirty.combat.recovery.flight.pilot.queries_ready);
        assert!(dirty.cover.is_empty());
        SurfaceSortieScenario::step(&mut state, &[], DT);
        let changed = state.tactical_sortie_observation(0, Some(site.id));
        let pilot = &changed.combat.recovery.flight.pilot;
        assert!(pilot.queries_ready && pilot.planet.revision > site.revision);
        assert!(
            pilot.sites.is_empty()
                || pilot.sites[0]
                    .local_position
                    .distance_to(site.local_position)
                    > 2.0
        );
        assert_eq!(changed.cover.len(), pilot.sites.len());
    }

    #[test]
    fn trial_health_is_initial_only_and_full_health_preserves_existing_fixture() {
        let ordinary = SurfaceSortieScenario::init_material_combat_flight(42, &[]);
        let full = SurfaceSortieScenario::init_material_combat_trial(42, &[], [100.0; 2]);
        assert_eq!(
            SurfaceSortieScenario::observe(&ordinary).payload,
            SurfaceSortieScenario::observe(&full).payload
        );
        let half = SurfaceSortieScenario::init_material_combat_trial(42, &[], [100.0, 50.0]);
        for seat in 0..2 {
            let a = full.pilot_observation(seat, None);
            let b = half.pilot_observation(seat, None);
            assert_eq!(a.ship, b.ship);
            assert_eq!(b.ship_health, if seat == 0 { 100.0 } else { 50.0 });
        }
    }
    #[test]
    fn surface_pod_keeps_resolved_motion_without_legacy_damage_kick() {
        let mut state = SurfaceSortieScenario::init_material_combat(42);
        let ship = &mut state.world.ships[0];
        ship.velocity = Vec2::new(24.0, -18.0);
        let origin = ship.position + physics::ship_pivot(ship.form);
        ship.translate_life_with_impulse(-1000.0, Vec2::new(1000.0, -1000.0));
        state.pilots[0].vehicle_destroyed(ship, state.world.tick + 1);
        assert_eq!(ship.form, ShipForm::EscapePod);
        assert_eq!(ship.velocity, Vec2::new(24.0, -18.0));
        assert_eq!(ship.position + physics::ship_pivot(ship.form), origin);
        assert!(ship.weapon_supply().is_none());
    }
    fn face_target(state: &mut SurfaceSortieState) {
        let direction = (state.pilot_observation(1, None).ship.position
            - state.pilot_observation(0, None).ship.position)
            .normalized();
        let ship = &mut state.world.ships[0];
        ship.direction = direction;
        ship.rotation_radians = rotation_for_direction(direction);
        let body = state.world.physics.ship_body(0);
        state.world.physics.world.set_pose(
            body,
            ship.position + SHIP_PIVOT,
            ship.rotation_radians,
            true,
        );
    }
    #[test]
    fn weapons_use_shared_hits_recoil_and_transfer_release_gate() {
        let mut state = SurfaceSortieScenario::init_material_combat(42);
        SurfaceSortieScenario::step(&mut state, &[], DT);
        face_target(&mut state);
        let before = state.world.ships[1].life;
        let laser = SurfaceWeaponAction {
            laser: true,
            cannon: false,
        }
        .encode(PlayerId::PLAYER_1);
        for _ in 0..20 {
            SurfaceSortieScenario::step(&mut state, std::slice::from_ref(&laser), DT);
        }
        assert!(state.world.ships[1].life < before);
        assert!(state.combat_telemetry(0).laser_hit_ticks > 0);
        assert_eq!(state.damage_observation(1).last_source, Some("laser"));
        let before = state.world.ships[0].velocity;
        SurfaceSortieScenario::step(
            &mut state,
            &[SurfaceWeaponAction {
                laser: false,
                cannon: true,
            }
            .encode(PlayerId::PLAYER_1)],
            DT,
        );
        assert_eq!(state.combat_telemetry(0).shells_fired, 1);
        let recoil = state.world.ships[0].velocity.distance_to(before);
        assert!((7.0..9.0).contains(&recoil), "{recoil}");
        state.world.ships[0].translate_life(-1000.0);
        SurfaceSortieScenario::step(&mut state, &[], DT);
        assert_eq!(state.world.ships[0].form, ShipForm::EscapePod);
        assert!(state.combat_observation(0, None).supply.is_none());
        assert!(!state.pilots[0].controls_armed);
        SurfaceSortieScenario::step(&mut state, &[], DT);
        assert!(
            !state.pilots[0].controls_armed,
            "held weapon must not rearm the pod"
        );
        assert!(state.world.ships[0].laser_beam.is_none());
        assert_eq!(state.combat_telemetry(0).shells_fired, 1);
        SurfaceSortieScenario::step(
            &mut state,
            &[SurfaceWeaponAction::default().encode(PlayerId::PLAYER_1)],
            DT,
        );
        assert!(state.pilots[0].controls_armed);
        assert!(state.combat_observation(1, None).target.is_none());
    }
    #[test]
    fn material_occludes_lasers_and_cannon_uses_queued_terrain_damage() {
        let start = |bearing| MaterialFlightStart {
            bearing,
            altitude: 30.0,
            radial_speed: 0.0,
            lateral_speed: 0.0,
            heading_offset: 0.0,
        };
        let mut state = SurfaceSortieScenario::init_material_combat_flight(
            7,
            &[
                (PlayerId::PLAYER_1, start(0.0)),
                (PlayerId::PLAYER_2, start(std::f32::consts::PI)),
            ],
        );
        SurfaceSortieScenario::step(&mut state, &[], DT);
        face_target(&mut state);
        assert!(!state.combat_observation(0, None).target.unwrap().visible);
        let before = state.world.ships[1].life;
        for _ in 0..10 {
            SurfaceSortieScenario::step(
                &mut state,
                &[SurfaceWeaponAction {
                    laser: true,
                    cannon: false,
                }
                .encode(PlayerId::PLAYER_1)],
                DT,
            );
        }
        assert_eq!(state.world.ships[1].life, before);
        assert!(
            state
                .world
                .laser_hits
                .iter()
                .any(|h| matches!(h.target, LaserTarget::Body(BodyId::Planet(0))))
        );
        let initial = state.terrain_diagnostics().occupied_cells;
        SurfaceSortieScenario::step(
            &mut state,
            &[SurfaceWeaponAction {
                laser: false,
                cannon: true,
            }
            .encode(PlayerId::PLAYER_1)],
            DT,
        );
        for _ in 0..60 {
            SurfaceSortieScenario::step(
                &mut state,
                &[SurfaceWeaponAction::default().encode(PlayerId::PLAYER_1)],
                DT,
            );
        }
        assert!(state.terrain_diagnostics().occupied_cells < initial);
        assert!(state.terrain_diagnostics().issues.is_empty());
    }
    #[test]
    fn combat_sensors_and_actions_are_opt_in_and_read_only() {
        let mut state = SurfaceSortieScenario::init_material(42, 2);
        SurfaceSortieScenario::step(&mut state, &[], DT);
        SurfaceSortieScenario::step(
            &mut state,
            &[SurfaceWeaponAction {
                laser: true,
                cannon: true,
            }
            .encode(PlayerId::PLAYER_1)],
            DT,
        );
        assert!(!state.combat_enabled());
        assert!(state.combat_observation(0, None).supply.is_none());
        assert!(
            state
                .world
                .debris
                .iter()
                .all(|d| d.kind != DebrisKind::Shell)
        );
        let mut state = SurfaceSortieScenario::init_material_combat(42);
        let tick = state.world.tick;
        let bodies = state.world.physics.world.body_count();
        assert!(!state.combat_observation(0, None).target.unwrap().visible);
        assert_eq!(state.world.tick, tick);
        assert_eq!(state.world.physics.world.body_count(), bodies);
        state.world.physics.material_queries_dirty = false;
        let action = SurfaceWeaponAction {
            laser: true,
            cannon: false,
        };
        assert_eq!(
            SurfaceWeaponAction::decode(&action.encode(PlayerId::PLAYER_2)),
            Some((PlayerId::PLAYER_2, action))
        );
        assert!(
            SurfaceWeaponAction::decode(&Action::scenario(WEAPON_ACTION, vec![0, 2, 0])).is_none()
        );
    }

    #[test]
    fn held_weapons_share_supply_and_pause_clone_and_replay_preserve_reload() {
        let mut state = SurfaceSortieScenario::init_material_combat(42);
        SurfaceSortieScenario::step(&mut state, &[], DT);
        let action = SurfaceWeaponAction {
            laser: true,
            cannon: true,
        }
        .encode(PlayerId::PLAYER_1);
        SurfaceSortieScenario::step(&mut state, std::slice::from_ref(&action), DT);
        assert_eq!(state.combat_telemetry(0).shells_fired, 1);
        assert!(state.world.ships[0].laser_beam.is_none());
        assert_eq!(
            state
                .combat_observation(0, None)
                .supply
                .unwrap()
                .energy_percent,
            100.0
        );
        SurfaceSortieScenario::step(&mut state, std::slice::from_ref(&action), DT);
        assert!(state.world.ships[0].laser_beam.is_some());
        let o = state.combat_observation(0, None);
        let supply = o.supply.unwrap();
        assert_eq!(supply.rounds_loaded, 1);
        assert!((supply.energy_percent - 74.8).abs() < 0.001);
        assert_eq!(supply.reload_progress, Some(0.0));
        let opponent = state.combat_observation(1, None).supply.unwrap();
        assert_eq!(opponent.rounds_loaded, 2);
        assert_eq!(opponent.energy_percent, 100.0);
        SurfaceSortieScenario::step(&mut state, &[], Duration::ZERO);
        assert_eq!(state.combat_observation(0, None), o);
        let mut other = state.clone();
        for _ in 0..180 {
            SurfaceSortieScenario::step(&mut state, std::slice::from_ref(&action), DT);
            SurfaceSortieScenario::step(&mut other, std::slice::from_ref(&action), DT);
            assert_eq!(
                state.combat_observation(0, None),
                other.combat_observation(0, None)
            );
        }
        assert!(state.combat_telemetry(0).shells_fired <= 3);
    }
}
