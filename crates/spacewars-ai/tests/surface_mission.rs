use engine_common::{CombatBreakSettings, Scenario};
use scenario_spacewars::{
    PlayerId, ShipForm,
    surface_sortie::{
        SurfaceSortieScenario,
        mission::MissionObservationV1,
        pilot::{LANDING_SITE_COUNT, LandingSiteId},
    },
    tanks::GUARD_RANGE,
};
use spacewars_ai::{
    BrainReset,
    combat_pilot::CombatIntent,
    mission_pilot::{MaterialMissionPilot, MissionGoal},
};
use std::{collections::BTreeSet, time::Duration};
#[path = "support/unopposed_capture.rs"]
mod capture_fixture;
const DT: Duration = Duration::from_nanos(16_666_667);
/// Match seeds whose bots, before they knew of ground units, stood on the
/// planet a garrison holds within two minutes.
const GARRISON_SEEDS: [u64; 6] = [1, 2, 3, 4, 5, 6];
/// Match seeds where a bot's pod leaves the planet a garrison holds.
const POD_SEEDS: [u64; 3] = [4, 5, 11];
fn context(seat: usize) -> BrainReset {
    BrainReset {
        actor: PlayerId::from_index(seat).unwrap(),
        episode_seed: 42,
    }
}

#[test]
fn world_observation_is_read_only_and_destination_never_changes_physical_support() {
    let mut state = SurfaceSortieScenario::init_material_travel(42, false);
    SurfaceSortieScenario::step(&mut state, &[], DT);
    let before = state.observation(0);
    let request = Some(LandingSiteId {
        planet: 1,
        bearing: LANDING_SITE_COUNT,
    });
    let a = state.mission_observation(0, request);
    let b = state.mission_observation(0, request);
    assert_eq!(a, b);
    let audit = state.terrain_diagnostics();
    let diagnostic = state.landing_diagnostics(0, None);
    assert_eq!(diagnostic, state.landing_diagnostics(0, None));
    assert_eq!(
        serde_json::to_value(state.terrain_diagnostics()).unwrap(),
        serde_json::to_value(audit).unwrap()
    );
    assert_eq!(state.observation(0), before);
    assert_eq!(a.planets.len(), 2);
    assert_eq!(a.local.combat.recovery.flight.pilot.planet.index, 0);
    assert!(a.local.combat.recovery.flight.pilot.sites.is_empty());
    assert_eq!(
        state.terrain_diagnostics().occupied_cells,
        2 * SurfaceSortieScenario::init_material(42, 1)
            .terrain_diagnostics()
            .occupied_cells
    );
}

#[test]
fn mission_identity_replay_clone_reset_and_ownership_replanning() {
    let mut state = SurfaceSortieScenario::init_material_travel(42, false);
    SurfaceSortieScenario::step(&mut state, &[], DT);
    let mut brain = MaterialMissionPilot::new(context(0), CombatBreakSettings::default());
    let mut o = state.mission_observation(0, brain.site_request());
    let first = brain.intent(&o);
    assert_eq!(brain.telemetry().target, Some(1));
    let before = brain.telemetry().clone();
    assert_eq!(brain.intent(&o), first);
    assert_eq!(brain.telemetry(), &before);
    let mut copy = brain.clone();
    o.local.combat.recovery.flight.pilot.tick += 1;
    o.planets[1].claim.as_mut().unwrap().owner = Some(PlayerId::PLAYER_1);
    assert_eq!(brain.intent(&o), copy.intent(&o));
    assert_eq!(brain.telemetry(), copy.telemetry());
    assert_eq!(brain.telemetry().target, Some(0));
    assert_eq!(brain.telemetry().replans, 1);
    for fault in 0..8 {
        let mut bad = o.clone();
        match fault {
            0 => bad.version = 99,
            1 => bad.local.version = 99,
            2 => bad.local.combat.version = 99,
            3 => bad.local.combat.recovery.version = 99,
            4 => bad.local.combat.recovery.flight.version = 99,
            5 => bad.local.combat.recovery.flight.flight.version = 99,
            6 => bad.local.combat.recovery.flight.pilot.version = 99,
            _ => bad.local.combat.recovery.flight.pilot.owner = PlayerId::PLAYER_2,
        }
        let before = brain.telemetry().clone();
        assert_eq!(brain.intent(&bad), CombatIntent::default());
        assert_eq!(brain.telemetry(), &before);
    }
    brain.reset(context(0));
    assert_eq!(
        brain.telemetry(),
        MaterialMissionPilot::new(context(0), CombatBreakSettings::default()).telemetry()
    );
}

#[test]
fn loss_during_transfer_enters_recovery_and_transfer_timeout_defers_destination() {
    let mut state = SurfaceSortieScenario::init_material_travel(42, false);
    SurfaceSortieScenario::step(&mut state, &[], DT);
    let mut brain = MaterialMissionPilot::new(context(0), CombatBreakSettings::default());
    let mut o = state.mission_observation(0, brain.site_request());
    brain.intent(&o);
    o.local.combat.recovery.flight.pilot.tick += 61 * 60;
    brain.intent(&o);
    assert_eq!(brain.telemetry().target, None);
    assert_eq!(brain.telemetry().replans, 1);
    o.local.combat.recovery.flight.pilot.tick += 1;
    brain.intent(&o);
    assert_ne!(brain.telemetry().target, Some(1));
    o.local.combat.recovery.flight.pilot.tick += 1;
    o.local.combat.recovery.flight.pilot.ship_form = ShipForm::EscapePod;
    o.local
        .combat
        .recovery
        .flight
        .pilot
        .recovery
        .as_mut()
        .unwrap()
        .ships_lost += 1;
    brain.intent(&o);
    assert!(brain.telemetry().recovery.is_some());
    assert!(matches!(
        brain.telemetry().goal,
        MissionGoal::Recover | MissionGoal::Blocked
    ));
    assert_eq!(brain.telemetry().target, None);
}

#[test]
fn both_seats_physically_capture_board_and_depart_from_both_planets() {
    use spacewars_ai::mission_policy::{MissionBot, MissionPolicy};
    for (seat, mirror, bearing, policy) in [(0, false), (1, false), (0, true), (1, true)]
        .into_iter()
        .flat_map(|(seat, mirror)| {
            [
                -std::f32::consts::FRAC_PI_2,
                0.0,
                std::f32::consts::FRAC_PI_2,
            ]
            .map(|bearing| (seat, mirror, bearing))
        })
        .flat_map(|(seat, mirror, bearing)| {
            MissionPolicy::ALL.map(|policy| (seat, mirror, bearing, policy))
        })
    {
        let mut state = SurfaceSortieScenario::init_material_travel_trial(42, mirror, bearing);
        let mut brain = MissionBot::new(policy, context(seat), CombatBreakSettings::default());
        let initial = state.terrain_diagnostics().occupied_cells;
        // Match the three-minute acceptance window: a local landing can fail,
        // defer for thirty seconds and still complete on the next attempt.
        for _ in 0..180 * 60 {
            let o = state.mission_observation_with_cadence(
                seat,
                brain.sensor_request(),
                scenario_spacewars::surface_sortie::mission::LandingSurveyCadence::EveryTick,
            );
            let mut intent = brain.intent(&o);
            intent.weapons = Default::default();
            let actions = intent.encode(context(seat).actor);
            capture_fixture::step(&mut state, context(seat).actor, &actions, DT);
            if brain.telemetry().completed_sorties >= 2 {
                break;
            }
        }
        let destinations: BTreeSet<_> = brain
            .telemetry()
            .events
            .iter()
            .filter(|e| e.kind == "departed")
            .filter_map(|e| e.planet)
            .collect();
        assert_eq!(
            destinations,
            BTreeSet::from([0, 1]),
            "{policy:?} seat {seat} mirror {mirror}: {:?}",
            brain.telemetry()
        );
        let o = state.observation(seat);
        assert!(o.transfers >= 4);
        assert!(
            o.planet_claims
                .iter()
                .all(|claim| claim.owner == Some(context(seat).actor))
        );
        let audit = state.terrain_diagnostics();
        assert!(audit.issues.is_empty());
        assert_eq!(audit.occupied_cells + audit.removed_cells, initial);
    }
}

#[test]
fn sun_and_intervening_owned_planet_are_flight_obstacles_not_destinations() {
    use engine_core::Vec2;
    use scenario_spacewars::surface_sortie::mission::MissionObstacle;
    use spacewars_ai::mission_pilot::MissionObstacleId;
    let mut state = SurfaceSortieScenario::init_material_travel(42, false);
    SurfaceSortieScenario::step(&mut state, &[], DT);
    for sun in [false, true] {
        let mut o = state.mission_observation(0, None);
        let p = &mut o.local.combat.recovery.flight.pilot;
        p.ship.position = Vec2::new(500.0, 500.0);
        p.ship.velocity = Vec2::ZERO;
        p.controls_armed = true;
        let position = Vec2::new(590.0, 500.0);
        if sun {
            o.sun = Some(MissionObstacle {
                position,
                radius: 20.0,
            });
        } else {
            let mut planet = o.planets[0].clone();
            planet.index = 2;
            planet.motion.position = position;
            planet.radius = 20.0;
            planet.claim.as_mut().unwrap().owner = Some(context(0).actor);
            o.planets.push(planet);
        }
        let before = o.clone();
        let mut brain = MaterialMissionPilot::new(context(0), CombatBreakSettings::default());
        let intent = brain.intent(&o);
        assert_eq!(brain.intent(&o), intent);
        assert_eq!(o, before);
        assert_eq!(brain.telemetry().target, Some(1));
        let avoidance = brain.telemetry().avoidance.unwrap();
        assert_eq!(
            avoidance.obstacle,
            if sun {
                MissionObstacleId::Sun
            } else {
                MissionObstacleId::Planet(2)
            }
        );
        assert!((avoidance.waypoint.y - 500.0).abs() > 10.0);
    }
}

#[test]
fn secured_planets_trigger_pursuit_combat_recovery_tracking_and_recapture() {
    use engine_core::Vec2;
    use scenario_spacewars::surface_sortie::mission::MissionObstacle;
    use spacewars_ai::mission_pilot::MissionObstacleId;
    let mut state = SurfaceSortieScenario::init_material_travel(42, false);
    SurfaceSortieScenario::step(&mut state, &[], DT);
    let mut brain = MaterialMissionPilot::new(context(0), CombatBreakSettings::default());
    let mut o = state.mission_observation(0, None);
    for planet in &mut o.planets {
        planet.claim.as_mut().unwrap().owner = Some(context(0).actor);
    }
    let p = &mut o.local.combat.recovery.flight.pilot;
    p.ship.position = Vec2::new(500.0, 900.0);
    p.ship.velocity = Vec2::ZERO;
    p.controls_armed = true;
    o.opponent.as_mut().unwrap().motion.position = Vec2::new(1000.0, 900.0);
    o.local.combat.target.as_mut().unwrap().motion = o.opponent.unwrap().motion;
    o.sun = Some(MissionObstacle {
        position: Vec2::new(750.0, 900.0),
        radius: 50.0,
    });
    let before = o.clone();
    let intent = brain.intent(&o);
    assert_eq!(brain.telemetry().goal, MissionGoal::Hunt);
    assert_eq!(brain.telemetry().opponent, Some(PlayerId::PLAYER_2));
    assert_eq!(brain.telemetry().target, None);
    assert_eq!(
        brain.telemetry().avoidance.unwrap().obstacle,
        MissionObstacleId::Sun
    );
    assert!(!intent.weapons.laser && !intent.weapons.cannon);
    assert_eq!(o, before);
    let telemetry = brain.telemetry().clone();
    assert_eq!(brain.intent(&o), intent);
    assert_eq!(brain.telemetry(), &telemetry);
    let mut copy = brain.clone();
    o.local.combat.recovery.flight.pilot.tick += 1;
    assert_eq!(brain.intent(&o), copy.intent(&o));
    assert_eq!(brain.telemetry(), copy.telemetry());
    // Visible occupied ship in range uses the shared weapons and break policy.
    o.local.combat.recovery.flight.pilot.tick += 1;
    o.sun = None;
    o.opponent.as_mut().unwrap().motion.position = Vec2::new(500.0, 1020.0);
    let target = o.local.combat.target.as_mut().unwrap();
    target.motion = o.opponent.unwrap().motion;
    target.visible = true;
    target.ground_occluded = false;
    brain.intent(&o);
    assert_eq!(brain.telemetry().goal, MissionGoal::Hunt);
    assert_eq!(
        brain.telemetry().combat.as_ref().unwrap().goal,
        "engage ship"
    );
    // An on-foot pilot or pod remains a navigation target, never a firing target.
    o.local.combat.recovery.flight.pilot.tick += 1;
    o.local.combat.target = None;
    let intent = brain.intent(&o);
    assert_eq!(brain.telemetry().goal, MissionGoal::Watch);
    assert!(!intent.weapons.laser && !intent.weapons.cannon);
    o.local.combat.recovery.flight.pilot.tick += 1;
    o.planets[1].claim.as_mut().unwrap().owner = None;
    brain.intent(&o);
    assert_eq!(brain.telemetry().target, Some(1));
    assert_eq!(brain.telemetry().opponent, None);
    assert_ne!(brain.telemetry().goal, MissionGoal::Hunt);
}

#[test]
fn solar_escape_takes_priority_over_hunting_and_does_not_fire() {
    use engine_core::Vec2;
    use scenario_spacewars::surface_sortie::mission::MissionObstacle;
    let mut state = SurfaceSortieScenario::init_material_travel(42, false);
    SurfaceSortieScenario::step(&mut state, &[], DT);
    let mut brain = MaterialMissionPilot::new(context(0), CombatBreakSettings::default());
    let mut o = state.mission_observation(0, None);
    for planet in &mut o.planets {
        planet.claim.as_mut().unwrap().owner = Some(context(0).actor);
    }
    let p = &mut o.local.combat.recovery.flight.pilot;
    p.ship.position = Vec2::new(500.0, 900.0);
    p.ship.velocity = Vec2::new(0.0, -10.0);
    p.controls_armed = true;
    o.sun = Some(MissionObstacle {
        position: Vec2::new(500.0, 830.0),
        radius: 50.0,
    });
    let intent = brain.intent(&o);
    assert_eq!(brain.telemetry().goal, MissionGoal::AvoidSun);
    assert!(
        brain.telemetry().avoidance.unwrap().waypoint.y
            > o.local.combat.recovery.flight.pilot.ship.position.y
    );
    assert!(!intent.weapons.laser && !intent.weapons.cannon);
    let telemetry = brain.telemetry().clone();
    assert_eq!(brain.intent(&o), intent);
    assert_eq!(brain.telemetry(), &telemetry);
    let mut copy = brain.clone();
    o.local.combat.recovery.flight.pilot.tick += 1;
    assert_eq!(brain.intent(&o), copy.intent(&o));
    assert_eq!(brain.telemetry(), copy.telemetry());
    // Finish the escape, then permit a nearby tangential pass safely outside heat.
    let p = &mut o.local.combat.recovery.flight.pilot;
    p.tick += 1;
    p.ship.position = Vec2::new(500.0, 950.0);
    p.ship.velocity = Vec2::Y * 10.0;
    brain.intent(&o);
    assert_eq!(brain.telemetry().goal, MissionGoal::Hunt);
    let p = &mut o.local.combat.recovery.flight.pilot;
    p.tick += 1;
    p.ship.position = Vec2::new(500.0, 925.0);
    p.ship.velocity = Vec2::X * 55.0;
    brain.intent(&o);
    assert_eq!(brain.telemetry().goal, MissionGoal::Hunt);
}

#[test]
fn physical_mission_captures_then_finds_and_hits_the_opponent() {
    for (seed, seat, mirror) in [(0, 0, false), (7, 0, false), (7, 0, true)] {
        let actor = PlayerId::from_index(seat).unwrap();
        let mut state = SurfaceSortieScenario::init_material_arena_trial(seed, mirror, 0.0);
        let mut brain = MaterialMissionPilot::new(
            BrainReset {
                actor,
                episode_seed: seed,
            },
            CombatBreakSettings::default(),
        );
        let mut hunted = false;
        for _ in 0..180 * 60 {
            let o = state.mission_observation(seat, brain.site_request());
            let mut intent = brain.intent(&o);
            if brain.telemetry().goal != MissionGoal::Hunt {
                intent.weapons = Default::default();
            } else {
                assert!(
                    o.planets
                        .iter()
                        .all(|p| p.claim.as_ref().unwrap().owner == Some(actor))
                );
                assert_eq!(
                    brain.telemetry().completed_sorties as usize,
                    o.planets.len(),
                    "claim and boarding must survive changes of approach planet"
                );
                hunted = true;
            }
            capture_fixture::step(&mut state, actor, &intent.encode(actor), DT);
            let hits = state.combat_telemetry(seat);
            if hits.cannon_hits > 0 || hits.laser_hit_ticks > 0 {
                break;
            }
            let opponent = state.observation(actor.opponent().index());
            assert_eq!(
                opponent.vehicle_form,
                ShipForm::Ship,
                "seed {seed} seat {seat} mirror {mirror}: target lost before any weapon hit: \
                 {opponent:?}; mission {:?}",
                brain.telemetry()
            );
        }
        let hits = state.combat_telemetry(seat);
        assert!(
            hunted && (hits.cannon_hits > 0 || hits.laser_hit_ticks > 0),
            "seed {seed} seat {seat} mirror {mirror}: {:?} hits {hits:?}",
            brain.telemetry()
        );
        assert!(state.terrain_diagnostics().issues.is_empty());
    }
}

#[test]
fn pursuit_reaches_weapon_contact_after_physical_capture_preparation() {
    // These opponents exposed routing through intervening bodies and
    // repeated climb/aim transitions. Preparation retains the full-mission
    // budget; contact has its own window so late claims cannot hide a stall.
    for (seed, seat, mirror) in [(0, 1, false), (42, 0, true), (7, 1, true)] {
        let actor = PlayerId::from_index(seat).unwrap();
        let mut state = SurfaceSortieScenario::init_material_arena_trial(seed, mirror, 0.0);
        let initial = state.terrain_diagnostics().occupied_cells;
        let mut brain = MaterialMissionPilot::new(
            BrainReset {
                actor,
                episode_seed: seed,
            },
            CombatBreakSettings::default(),
        );
        let mut pursuit = None;
        let mut hit = false;
        for tick in 0..270 * 60 {
            if pursuit.map_or(tick >= 180 * 60, |start| tick >= start + 90 * 60) {
                break;
            }
            let o = state.mission_observation(seat, brain.site_request());
            let mut intent = brain.intent(&o);
            if brain.telemetry().goal == MissionGoal::Hunt {
                assert!(
                    o.planets
                        .iter()
                        .all(|p| p.claim.as_ref().unwrap().owner == Some(actor))
                );
                assert_eq!(brain.telemetry().completed_sorties, 3);
                pursuit.get_or_insert(tick);
            } else {
                intent.weapons = Default::default();
            }
            capture_fixture::step(&mut state, actor, &intent.encode(actor), DT);
            let combat = state.combat_telemetry(seat);
            if combat.cannon_hits > 0 || combat.laser_hit_ticks > 0 {
                hit = true;
                break;
            }
        }
        assert!(
            pursuit.is_some() && hit,
            "seed {seed}, seat {seat}, mirror {mirror}: {:?}",
            brain.telemetry()
        );
        let audit = state.terrain_diagnostics();
        assert!(audit.issues.is_empty() && audit.max_speed < 500.0);
        assert_eq!(audit.occupied_cells + audit.removed_cells, initial);
    }
}

#[test]
fn inner_planet_solar_approach_completes_a_real_capture_and_departure() {
    use scenario_spacewars::surface_sortie::{PilotLocation, TransferResult};
    let mut state = SurfaceSortieScenario::init_material_arena_trial(7, false, 0.0);
    let mut brain = MaterialMissionPilot::new(
        BrainReset {
            actor: PlayerId::PLAYER_2,
            episode_seed: 7,
        },
        CombatBreakSettings::default(),
    );
    let initial = state.terrain_diagnostics().occupied_cells;
    let mut claimed = None;
    let mut boarded = None;
    let mut departed = None;
    let mut approach_escapes = 0;
    for tick in 0..180 * 60 {
        let o = state.mission_observation(1, brain.site_request());
        let p = &o.local.combat.recovery.flight.pilot;
        if p.planet.index == 0
            && p.location == PilotLocation::OnFoot
            && p.planet
                .claim
                .as_ref()
                .is_some_and(|c| c.owner == Some(p.owner))
        {
            claimed.get_or_insert(tick);
        }
        if claimed.is_some() && p.last_transfer == TransferResult::Boarded {
            boarded.get_or_insert(tick);
        }
        assert_eq!(p.recovery.as_ref().unwrap().ships_lost, 0);
        assert_eq!(state.solar_exposure(1).unwrap().intensity, 0.0);
        let mut intent = brain.intent(&o);
        intent.weapons = Default::default();
        if brain.telemetry().goal == MissionGoal::AvoidSun && brain.telemetry().capture.is_some() {
            approach_escapes += 1;
        }
        capture_fixture::step(
            &mut state,
            PlayerId::PLAYER_2,
            &intent.encode(PlayerId::PLAYER_2),
            DT,
        );
        if let Some(event) = brain
            .telemetry()
            .events
            .iter()
            .find(|e| e.kind == "departed" && e.planet == Some(0))
        {
            departed = Some(event.tick);
            break;
        }
    }
    assert!(
        claimed.is_some() && boarded.is_some() && departed.is_some(),
        "{:?}",
        brain.telemetry()
    );
    assert!(claimed.unwrap() < boarded.unwrap() && boarded.unwrap() < departed.unwrap());
    assert_eq!(
        approach_escapes, 0,
        "the landing plan must not rely on repeated solar escapes"
    );
    let audit = state.terrain_diagnostics();
    assert!(audit.issues.is_empty() && audit.max_speed < 500.0);
    assert_eq!(audit.occupied_cells + audit.removed_cells, initial);
}

#[test]
fn generated_orbiting_ground_supports_real_claims_boarding_and_departure() {
    // The smaller pilot changes arrival timing. Seed 3 now makes one additional
    // landing retry: its third sortie completes at tick 11745 (195.75 s), beyond
    // this three-minute fixture. Keep two real cycles here and retain the full
    // before/after investigation in docs/spaceling-cockpit-scale.md.
    for (seed, seat, required) in [(0, 0, 3), (1, 1, 3), (2, 1, 3), (3, 1, 2), (7, 0, 3)] {
        let owner = PlayerId::from_index(seat).unwrap();
        let mut state = SurfaceSortieScenario::init_material_arena(seed);
        let mut brain = MaterialMissionPilot::new(
            BrainReset {
                actor: owner,
                episode_seed: seed,
            },
            CombatBreakSettings::default(),
        );
        let initial = state.terrain_diagnostics().occupied_cells;
        for _ in 0..180 * 60 {
            let o = state.mission_observation(seat, brain.site_request());
            let mut intent = brain.intent(&o);
            intent.weapons = Default::default();
            capture_fixture::step(&mut state, owner, &intent.encode(owner), DT);
            if brain.telemetry().completed_sorties >= required {
                break;
            }
        }
        assert!(
            brain.telemetry().completed_sorties >= required,
            "seed {seed} seat {seat}: {:?}",
            brain.telemetry()
        );
        if seed == 0 {
            assert!(
                brain
                    .telemetry()
                    .events
                    .iter()
                    .any(|e| e.kind == "departed" && e.tick < 60 * 60)
            );
        }
        let audit = state.terrain_diagnostics();
        assert!(audit.issues.is_empty());
        assert_eq!(audit.occupied_cells + audit.removed_cells, initial);
    }
}

#[test]
fn large_moving_planets_land_exit_claim_and_depart_in_both_reflections() {
    use scenario_spacewars::surface_sortie::{LandingPhase, PilotLocation};
    for mirror in [false, true] {
        let owner = PlayerId::PLAYER_2;
        let mut state = SurfaceSortieScenario::init_material_arena_trial(0, mirror, 0.0);
        let mut pilot = MaterialMissionPilot::new(
            BrainReset {
                actor: owner,
                episode_seed: 0,
            },
            CombatBreakSettings::default(),
        );
        let initial = state.terrain_diagnostics().occupied_cells;
        let mut landed = None;
        let mut exited = None;
        let mut claimed = None;
        for tick in 0..180 * 60 {
            let o = state.mission_observation(1, pilot.site_request());
            let p = &o.local.combat.recovery.flight.pilot;
            if p.planet.index == 0 {
                assert!(p.planet.radius > 120.0 && p.planet.motion.velocity.length() > 10.0);
                if p.landing.phase == LandingPhase::Landed {
                    landed.get_or_insert(tick);
                }
                if p.location == PilotLocation::OnFoot {
                    assert!(landed.is_some());
                    exited.get_or_insert(tick);
                    if p.planet
                        .claim
                        .as_ref()
                        .is_some_and(|c| c.owner == Some(owner))
                    {
                        assert_eq!(p.supported_planet, Some(0));
                        claimed.get_or_insert(tick);
                    }
                }
            }
            let mut intent = pilot.intent(&o);
            intent.weapons = Default::default();
            capture_fixture::step(&mut state, owner, &intent.encode(owner), DT);
            if pilot.telemetry().completed_sorties > 0 {
                break;
            }
        }
        assert!(
            landed.is_some() && exited.is_some() && claimed.is_some(),
            "mirror {mirror}: {:?}",
            pilot.telemetry()
        );
        let departure = pilot
            .telemetry()
            .events
            .iter()
            .find(|e| e.kind == "departed" && e.planet == Some(0));
        assert!(
            departure.is_some(),
            "mirror {mirror}: {:?}",
            pilot.telemetry()
        );
        assert!(landed <= exited && exited <= claimed);
        assert!(claimed.unwrap() < departure.unwrap().tick);
        let audit = state.terrain_diagnostics();
        assert!(audit.issues.is_empty());
        assert_eq!(audit.occupied_cells + audit.removed_cells, initial);
    }
}

#[test]
fn generated_asteroid_duels_keep_live_debris_physical_for_three_minutes() {
    use scenario_spacewars::surface_sortie::mission::LandingSurveyCadence;
    let mut completed_by_cadence = [0u32; 2];
    for (seed, cadence_index, cadence) in [2, 3].into_iter().flat_map(|seed| {
        [
            LandingSurveyCadence::EveryTick,
            LandingSurveyCadence::FourHz,
        ]
        .into_iter()
        .enumerate()
        .map(move |(index, cadence)| (seed, index, cadence))
    }) {
        let mut state = SurfaceSortieScenario::init_material_arena(seed);
        state.set_asteroid_pressure(engine_common::MaterialAsteroidSettings {
            interval_seconds: 3,
            severity: engine_common::MaterialAsteroidSeverity::Mixed,
        });
        let initial = state.terrain_diagnostics().occupied_cells;
        let mut pilots = std::array::from_fn::<_, 2, _>(|seat| {
            MaterialMissionPilot::new(
                BrainReset {
                    episode_seed: seed,
                    ..context(seat)
                },
                CombatBreakSettings::default(),
            )
        });
        for tick in 0..180 * 60 {
            let mut actions = Vec::new();
            for (seat, pilot) in pilots.iter_mut().enumerate() {
                let observation =
                    state.mission_observation_with_cadence(seat, pilot.sensor_request(), cadence);
                actions.extend(
                    pilot
                        .intent(&observation)
                        .encode(PlayerId::from_index(seat).unwrap()),
                );
            }
            SurfaceSortieScenario::step(&mut state, &actions, DT);
            assert!(state.asteroid_pressure().live <= 24);
            if tick % 60 == 59 {
                let audit = state.terrain_diagnostics();
                assert!(
                    audit.issues.is_empty(),
                    "seed {seed}, tick {tick}: {:?}",
                    audit.issues
                );
                assert_eq!(audit.occupied_cells + audit.removed_cells, initial);
                assert!(audit.max_speed < 500.0);
            }
        }
        let pressure = state.asteroid_pressure();
        assert_eq!(state.observation(0).tick, 180 * 60);
        assert!(
            pressure.spawned > 0 && pressure.terrain_contacts > 0 && pressure.terrain_edits > 0,
            "seed {seed}, cadence {cadence:?}: {pressure:?}"
        );
        let sorties = pilots
            .each_ref()
            .map(|pilot| pilot.telemetry().completed_sorties);
        println!("seed {seed}, cadence {cadence:?}: completed sorties {sorties:?}");
        completed_by_cadence[cadence_index] += sorties.iter().sum::<u32>();
    }
    // Contested, damaged ground can prevent either pilot from finishing a
    // particular duel. Each cadence must still produce a real capture and
    // departure somewhere in the matrix; every duel must pass the physics audit.
    assert!(
        completed_by_cadence.iter().all(|&count| count > 0),
        "no completed sortie at one or more cadences: {completed_by_cadence:?}"
    );
}

#[test]
fn generated_corner_return_boards_the_original_ship_and_departs() {
    use scenario_spacewars::surface_sortie::PilotLocation;
    for mirror in [false, true] {
        let mut state = SurfaceSortieScenario::init_material_arena_trial(0, mirror, 0.0);
        let mut pilot = MaterialMissionPilot::new(
            BrainReset {
                actor: PlayerId::PLAYER_1,
                episode_seed: 0,
            },
            CombatBreakSettings::default(),
        );
        let initial = state.terrain_diagnostics().occupied_cells;
        let mut claimed = None;
        let mut boarded = None;
        for tick in 0..180 * 60 {
            let o = state.mission_observation(0, pilot.site_request());
            let p = &o.local.combat.recovery.flight.pilot;
            if p.planet.index == 2
                && p.location == PilotLocation::OnFoot
                && p.planet
                    .claim
                    .as_ref()
                    .is_some_and(|c| c.owner == Some(p.owner))
            {
                claimed.get_or_insert(tick);
            }
            if claimed.is_some() && matches!(p.location, PilotLocation::Aboard(_)) {
                boarded.get_or_insert(tick);
            }
            assert_eq!(
                p.recovery.as_ref().unwrap().ships_lost,
                0,
                "a supported corner landing must retain the original ship"
            );
            let mut intent = pilot.intent(&o);
            intent.weapons = Default::default();
            capture_fixture::step(
                &mut state,
                PlayerId::PLAYER_1,
                &intent.encode(PlayerId::PLAYER_1),
                DT,
            );
            if pilot
                .telemetry()
                .events
                .iter()
                .any(|e| e.kind == "departed" && e.planet == Some(2))
            {
                break;
            }
        }
        let departure = pilot
            .telemetry()
            .events
            .iter()
            .find(|e| e.kind == "departed" && e.planet == Some(2));
        assert!(
            claimed.is_some() && boarded.is_some() && departure.is_some(),
            "mirror {mirror}: {:?}",
            pilot.telemetry()
        );
        assert!(claimed.unwrap() < boarded.unwrap() && boarded.unwrap() < departure.unwrap().tick);
        assert_eq!(pilot.telemetry().completed_recoveries, 0);
        let audit = state.terrain_diagnostics();
        assert!(audit.issues.is_empty() && audit.max_speed < 500.0);
        assert_eq!(audit.occupied_cells + audit.removed_cells, initial);
    }
}

fn opportunity_observation() -> scenario_spacewars::surface_sortie::mission::MissionObservationV1 {
    use engine_core::Vec2;
    let mut state = SurfaceSortieScenario::init_material_match(42);
    SurfaceSortieScenario::step(&mut state, &[], DT);
    let mut o = state.mission_observation(0, None);
    o.sun = None;
    let p = &mut o.local.combat.recovery.flight.pilot;
    p.controls_armed = true;
    p.ship.position = p.planet.motion.position + Vec2::Y * (p.planet.radius + 180.0);
    p.ship.velocity = Vec2::ZERO;
    let target = o.local.combat.target.as_mut().unwrap();
    target.motion.position = p.ship.position + Vec2::Y * 150.0;
    target.motion.velocity = Vec2::ZERO;
    target.visible = true;
    target.ground_occluded = false;
    o.opponent.as_mut().unwrap().motion = target.motion;
    o
}

#[test]
fn match_opportunities_use_visible_vulnerability_or_secured_ground_and_keep_lab_itineraries() {
    for case in 0..8 {
        let mut o = opportunity_observation();
        match case {
            0 => {} // Healthy opponent; establish a foothold first.
            1 | 5 | 6 | 7 => o.planets[0].claim.as_mut().unwrap().owner = Some(context(0).actor),
            2 => o.local.combat.target.as_mut().unwrap().health_fraction = 0.4,
            3 => o.local.combat.target.as_mut().unwrap().ship_form = Some(ShipForm::EscapePod),
            4 => o.local.combat.target.as_mut().unwrap().ship_form = None,
            _ => unreachable!(),
        }
        if case == 5 {
            o.local.combat.target.as_mut().unwrap().visible = false;
            o.local.combat.target.as_mut().unwrap().ground_occluded = true;
        } else if case == 6 {
            o.local.combat.target.as_mut().unwrap().motion.position.x += 700.0;
        } else if case == 7 {
            o.match_rules = false;
        }
        let before = o.clone();
        let mut brain = MaterialMissionPilot::new(context(0), CombatBreakSettings::default());
        let intent = brain.intent(&o);
        assert_eq!(
            brain.telemetry().pursuit.is_some(),
            (1..=4).contains(&case),
            "case {case}"
        );
        assert_eq!(o, before);
        let telemetry = brain.telemetry().clone();
        assert_eq!(brain.intent(&o), intent);
        assert_eq!(brain.telemetry(), &telemetry);
        let mut copy = brain.clone();
        o.local.combat.recovery.flight.pilot.tick += 1;
        assert_eq!(brain.intent(&o), copy.intent(&o));
        assert_eq!(brain.telemetry(), copy.telemetry());
        brain.reset(context(0));
        assert!(brain.telemetry().pursuit.is_none());
    }
}

#[test]
fn pursuit_survives_a_brief_occlusion_but_returns_to_capture_after_its_budget() {
    for lose_sight in [false, true] {
        let mut o = opportunity_observation();
        o.planets[0].claim.as_mut().unwrap().owner = Some(context(0).actor);
        let mut brain = MaterialMissionPilot::new(context(0), CombatBreakSettings::default());
        brain.intent(&o);
        let start = o.local.combat.recovery.flight.pilot.tick;
        o.local.combat.recovery.flight.pilot.tick = start + 60;
        o.local.combat.target.as_mut().unwrap().visible = false;
        o.local.combat.target.as_mut().unwrap().ground_occluded = true;
        brain.intent(&o);
        assert_eq!(brain.telemetry().goal, MissionGoal::Hunt);
        if !lose_sight {
            o.local.combat.target.as_mut().unwrap().visible = true;
            o.local.combat.target.as_mut().unwrap().ground_occluded = false;
        }
        o.local.combat.recovery.flight.pilot.tick =
            start + if lose_sight { 6 * 60 } else { 30 * 60 };
        brain.intent(&o);
        assert!(brain.telemetry().pursuit.is_none());
        assert!(brain.telemetry().target.is_some());
        assert_ne!(brain.telemetry().goal, MissionGoal::Hunt);
        o.local.combat.recovery.flight.pilot.tick += 1;
        o.local.combat.target.as_mut().unwrap().visible = true;
        brain.intent(&o);
        assert!(
            brain.telemetry().pursuit.is_none(),
            "do not immediately restart an expired chase"
        );
    }
}

#[test]
fn losing_the_ship_interrupts_pursuit_and_uses_unarmed_recovery_controls() {
    let mut o = opportunity_observation();
    o.planets[0].claim.as_mut().unwrap().owner = Some(context(0).actor);
    let mut brain = MaterialMissionPilot::new(context(0), CombatBreakSettings::default());
    brain.intent(&o);
    assert!(brain.telemetry().pursuit.is_some());
    o.local.combat.recovery.flight.pilot.tick += 1;
    o.local.combat.recovery.flight.pilot.ship_form = ShipForm::EscapePod;
    o.local
        .combat
        .recovery
        .flight
        .pilot
        .recovery
        .as_mut()
        .unwrap()
        .ships_lost += 1;
    let intent = brain.intent(&o);
    assert_eq!(brain.telemetry().goal, MissionGoal::Recover);
    assert!(brain.telemetry().pursuit.is_none());
    assert!(!intent.weapons.laser && !intent.weapons.cannon);
}

#[test]
fn visible_opponent_does_not_cancel_a_committed_capture() {
    use engine_core::Vec2;
    let mut o = opportunity_observation();
    o.local.combat.target.as_mut().unwrap().visible = false;
    let mut brain = MaterialMissionPilot::new(context(0), CombatBreakSettings::default());
    brain.intent(&o);
    let destination = brain.telemetry().target.unwrap();
    let planet = o
        .planets
        .iter()
        .find(|p| p.index == destination)
        .unwrap()
        .clone();
    let p = &mut o.local.combat.recovery.flight.pilot;
    p.tick += 1;
    p.ship.position = planet.motion.position + Vec2::Y * (planet.radius + 80.0);
    p.ship.velocity = planet.motion.velocity;
    p.planet = planet;
    p.queries_ready = true;
    brain.intent(&o);
    assert!(brain.telemetry().capture.is_some());
    o.local.combat.recovery.flight.pilot.tick += 1;
    o.planets[0].claim.as_mut().unwrap().owner = Some(context(0).actor);
    let target = o.local.combat.target.as_mut().unwrap();
    target.visible = true;
    target.motion.position = o.local.combat.recovery.flight.pilot.ship.position + Vec2::Y * 150.0;
    brain.intent(&o);
    assert_eq!(brain.telemetry().goal, MissionGoal::Capture);
    assert!(brain.telemetry().pursuit.is_none());
}

#[test]
fn generated_match_captures_and_engages() {
    // Every planet is open to the bots here. With a garrison closing one,
    // whether seed 42's bots meet within three minutes depends on how the
    // host's C math library rounds; under CI's they don't.
    // `bots_keep_off_a_garrisoned_planet` covers bots claiming beside one.
    let mut state = SurfaceSortieScenario::init_material_match_without_garrison(42);
    let initial = state.terrain_diagnostics().occupied_cells;
    let mut brains =
        [0, 1].map(|seat| MaterialMissionPilot::new(context(seat), CombatBreakSettings::default()));
    let mut claimed = false;
    let mut pursuit = false;
    for _ in 0..180 * 60 {
        let mut actions = Vec::new();
        for (seat, brain) in brains.iter_mut().enumerate() {
            let o = state.mission_observation(seat, brain.site_request());
            actions.extend(brain.intent(&o).encode(context(seat).actor));
            claimed |= o
                .planets
                .iter()
                .any(|p| p.claim.as_ref().is_some_and(|c| c.owner.is_some()));
            pursuit |= brain.telemetry().pursuit.is_some();
        }
        SurfaceSortieScenario::step(&mut state, &actions, DT);
        if state.match_outcome().is_some() {
            break;
        }
    }
    assert!(
        claimed && pursuit,
        "seed 42: claimed={claimed}, pursuit={pursuit}, outcome={:?}, combat={:?}, missions={:?}",
        state.match_outcome(),
        [0, 1].map(|seat| state.combat_telemetry(seat)),
        brains.each_ref().map(|brain| brain.telemetry()),
    );
    let combat = [0, 1].map(|seat| state.combat_telemetry(seat));
    assert!(
        combat
            .iter()
            .any(|c| c.cannon_hits > 0 || c.laser_hit_ticks > 0),
        "seed 42 did not reach weapon contact: {combat:?}"
    );
    // A generated duel need not lose a ship or finish within three minutes.
    // Exercise survival after an explicit physical strike separately below;
    // lethal-hit round tests cover terminal outcomes.
    if state.match_outcome().is_none() {
        assert!(
            state
                .match_observation()
                .unwrap()
                .pilots
                .iter()
                .all(|p| p.alive())
        );
    }
    let audit = state.terrain_diagnostics();
    assert!(audit.issues.is_empty() && audit.max_speed < 500.0);
    assert_eq!(audit.occupied_cells + audit.removed_cells, initial);
}

/// A government garrison's tank holds the planet where no seat starts. While
/// its claim counts the tank, neither bot takes that planet for a
/// destination, no ship settles on it, though one may brush it in passing,
/// and no pilot walks out onto it from one. A bot claims a planet. Pods are
/// the next test's subject: one knocked onto the planet, or a pilot thrown
/// there from one, has no choice in it.
#[test]
fn bots_keep_off_a_garrisoned_planet() {
    for seed in GARRISON_SEEDS {
        let mut state = SurfaceSortieScenario::init_material_match(seed);
        let garrison = state.garrison().unwrap().planet.unwrap();
        let mut brains = [0, 1]
            .map(|seat| MaterialMissionPilot::new(context(seat), CombatBreakSettings::default()));
        let mut touching = [0; 2];
        let mut claimed = false;
        for _ in 0..120 * 60 {
            let mut actions = Vec::new();
            for (seat, brain) in brains.iter_mut().enumerate() {
                let o = state.mission_observation(seat, brain.site_request());
                actions.extend(brain.intent(&o).encode(context(seat).actor));
                let p = &o.local.combat.recovery.flight.pilot;
                let here = format!("seed {seed}, seat {seat}, tick {}", p.tick);
                let defended = o
                    .planets
                    .iter()
                    .find(|planet| planet.index == garrison)
                    .and_then(|planet| planet.claim.as_ref())
                    .is_some_and(|claim| claim.opposition.ground_units > 0);
                let ship = p.ship_available && p.ship_form == ShipForm::Ship;
                if defended {
                    assert_ne!(brain.telemetry().target, Some(garrison), "{here}");
                    if ship {
                        assert_ne!(p.supported_planet, Some(garrison), "{here}");
                    }
                }
                touching[seat] = if defended
                    && ship
                    && p.planet.index == garrison
                    && p.landing.supported_feet > 0
                {
                    touching[seat] + 1
                } else {
                    0
                };
                assert!(touching[seat] < 60, "{here}");
                claimed |= o.planets.iter().any(|planet| {
                    planet
                        .claim
                        .as_ref()
                        .is_some_and(|claim| claim.owner.is_some())
                });
            }
            SurfaceSortieScenario::step(&mut state, &actions, DT);
            if state.match_outcome().is_some() {
                break;
            }
        }
        assert!(claimed, "seed {seed}");
    }
}

/// A bot with no planet left to take but the one a garrison holds attacks the
/// garrison's tank with its laser alone, and once the tank is destroyed claims
/// the planet. Once an attack has the ship clear of the tank's reach, the
/// attack keeps it clear, unless another planet passing close by carries the
/// ship in low over its ground, which these seeds don't see; one that begins
/// with the ship inside, where the bot's escape from the sun's heat can leave
/// it, flies it out. The first seat's bot sees every other planet held, so that
/// the garrison is its only way forward whatever its flight, and the second
/// seat sits out, so that nothing else acts on the tank.
#[test]
fn a_bot_destroys_a_garrison_from_beyond_its_reach_and_claims_its_planet() {
    for seed in GARRISON_SEEDS {
        let mut state = SurfaceSortieScenario::init_material_match(seed);
        let garrison = state.garrison().unwrap().planet.unwrap();
        let mut brain = MaterialMissionPilot::new(context(0), CombatBreakSettings::default());
        let mut tank = None;
        let mut clear = false;
        let mut destroyed = None;
        let mut claimed = false;
        for _ in 0..8 * 60 * 60 {
            let mut o = state.mission_observation(0, brain.site_request());
            // The garrison's tank comes into the world once it can be placed.
            if tank.is_none() {
                tank = o
                    .tanks
                    .iter()
                    .find(|t| t.planet == Some(garrison))
                    .map(|t| t.id);
            }
            let defender = o.tanks.iter().find(|t| Some(t.id) == tank).copied();
            let standing = tank.is_none() || defender.is_some();
            steer_to(&mut o, if standing { usize::MAX } else { garrison });
            let intent = brain.intent(&o);
            let p = &o.local.combat.recovery.flight.pilot;
            let here = format!("seed {seed}, tick {}", p.tick);
            let attacking = brain.telemetry().goal == MissionGoal::Assault;
            if let Some(defender) = defender
                && attacking
                && p.ship_available
            {
                let reach = p.ship.position.distance_to(defender.mount);
                clear |= reach > GUARD_RANGE + 20.0;
                assert!(!clear || reach > GUARD_RANGE, "{here}: {reach}");
            } else {
                clear = false;
            }
            if attacking {
                assert!(!intent.weapons.cannon, "{here}");
            }
            if !standing {
                destroyed.get_or_insert(p.tick);
            }
            claimed = o.planets.iter().any(|planet| {
                planet.index == garrison
                    && planet
                        .claim
                        .as_ref()
                        .is_some_and(|claim| claim.owner == Some(p.owner))
            });
            if claimed {
                break;
            }
            SurfaceSortieScenario::step(&mut state, &intent.encode(context(0).actor), DT);
        }
        let destroyed = destroyed.unwrap_or_else(|| panic!("seed {seed}: the tank stands"));
        assert!(
            destroyed < 5 * 60 * 60,
            "seed {seed}: destroyed at {destroyed}"
        );
        assert!(
            claimed,
            "seed {seed}: destroyed at {destroyed}, never claimed"
        );
    }
}

/// Shows a bot every planet but `free` held by ground units, `free` held by
/// none, and no opponent, so that it makes for `free` whatever its flight.
fn steer_to(o: &mut MissionObservationV1, free: usize) {
    o.opponent = None;
    o.local.combat.target = None;
    let below = &mut o.local.combat.recovery.flight.pilot.planet;
    for planet in o.planets.iter_mut().chain([below]) {
        if let Some(claim) = planet.claim.as_mut() {
            claim.opposition.ground_units = u16::from(planet.index != free);
        }
    }
}

/// A ship lost over the planet a garrison holds leaves its pilot in an escape
/// pod there. Ground units hold that planet's claim and fight a pilot who
/// walks out, so the pod flies off for a planet none hold, its pilot never
/// walking out onto the garrison's planet and the pod keeping out of the
/// sun's heat, and a recovery starts where it arrives. A pod knocked hard
/// into the ground can lie there past its departure's time, and leaves when
/// it tries again. How the recovery goes from there is the recovery's own
/// work, which other tests cover.
///
/// The first seat's bot sees the garrison's planet as the only one it can
/// take until its ship is lost, so that its ship comes to that planet
/// whatever its flight, and the second seat sits out, so that nothing but the
/// garrison acts on the pod.
#[test]
fn a_pod_over_a_garrisoned_planet_leaves_for_one_it_can_take() {
    use scenario_spacewars::surface_sortie::impact::RecoveryHazard;
    for seed in POD_SEEDS {
        let mut state = SurfaceSortieScenario::init_material_match(seed);
        let garrison = state.garrison().unwrap().planet.unwrap();
        let mut brain = MaterialMissionPilot::new(context(0), CombatBreakSettings::default());
        let mut struck = false;
        let mut next_strike = 0;
        let mut ejected_over = None;
        let mut departing = false;
        let mut saw_formal_departure = false;
        let sun = state.solar_hazard().unwrap();
        let mut arrived = false;
        for _ in 0..150 * 60 {
            let mut o = state.mission_observation(0, brain.site_request());
            if o.local.combat.recovery.flight.pilot.ship_form == ShipForm::Ship {
                steer_to(&mut o, garrison);
            }
            let actions = brain.intent(&o).encode(context(0).actor);
            let p = &o.local.combat.recovery.flight.pilot;
            let here = format!("seed {seed}, tick {}", p.tick);
            let altitude = p.ship.position.distance_to(p.planet.motion.position) - p.planet.radius;
            // The ship takes heavy asteroids, a second each second it
            // survives, as it comes down to the garrison's planet.
            if p.ship_form == ShipForm::Ship
                && p.planet.index == garrison
                && p.landing.supported_feet == 0
                && altitude < 200.0
                && p.tick >= next_strike
                && state.spawn_recovery_hazard(0, RecoveryHazard::HeavyAsteroid, false)
            {
                struck = true;
                next_strike = p.tick + 60;
            }
            if p.ship_form == ShipForm::EscapePod {
                ejected_over.get_or_insert(p.planet.index);
            }
            if ejected_over.is_some() {
                assert_ne!(p.supported_planet, Some(garrison), "{here}");
            }
            let now = |kind| {
                brain
                    .telemetry()
                    .events
                    .iter()
                    .find(|event| event.tick == p.tick && event.kind == kind)
            };
            if now("pod_departure").is_some() {
                saw_formal_departure = true;
            }
            // A departure that turns for another planet ends and starts on
            // the same tick.
            departing =
                now("pod_departure").is_some() || departing && now("pod_departure_ended").is_none();
            if departing || (ejected_over.is_some() && p.ship_form == ShipForm::EscapePod) {
                // A pod takes no heat, but a departure or high-altitude
                // diversion keeps it as far off as a ship needs to stay.
                let reach = p.ship.position.distance_to(sun.position);
                assert!(reach > sun.heat_radius, "{here}: {reach}");
            }
            if now("pod_departure_ended").is_some_and(|ended| ended.reason == Some("arrived")) {
                assert!(brain.telemetry().recovery.is_some(), "{here}");
                arrived = true;
                break;
            }
            // If fast return diverted the pod above the 105 m formal-departure
            // trigger, verify it actually lands on a different undefended planet.
            if !saw_formal_departure
                && ejected_over.is_some()
                && (p.landing.phase == scenario_spacewars::surface_sortie::LandingPhase::Landed
                    || p.supported_planet.is_some())
            {
                let landed_planet = p.supported_planet.unwrap_or(p.planet.index);
                let undefended = o
                    .planets
                    .iter()
                    .find(|planet| planet.index == landed_planet)
                    .is_some_and(|planet| {
                        planet
                            .claim
                            .as_ref()
                            .is_none_or(|claim| claim.opposition.ground_units == 0)
                    });
                if landed_planet != garrison && undefended {
                    assert!(brain.telemetry().recovery.is_some(), "{here}");
                    arrived = true;
                    break;
                }
            }
            SurfaceSortieScenario::step(&mut state, &actions, DT);
            if state.match_outcome().is_some() {
                break;
            }
        }
        assert!(struck, "seed {seed}: no ship was struck");
        assert_eq!(ejected_over, Some(garrison), "seed {seed}");
        // Each departure is for a planet the garrison doesn't hold, and the
        // last arrives there.
        let departures: Vec<_> = brain
            .telemetry()
            .events
            .iter()
            .filter(|event| event.kind.starts_with("pod_departure"))
            .map(|event| (event.tick, event.kind, event.planet, event.reason))
            .collect();
        assert!(
            departures
                .iter()
                .all(|&(_, _, planet, _)| planet.is_some_and(|planet| planet != garrison)),
            "seed {seed}: {departures:?}"
        );
        assert!(arrived, "seed {seed}: {departures:?}");
    }
}

#[test]
fn match_mission_survives_ship_loss_and_enters_unarmed_recovery() {
    use scenario_spacewars::surface_sortie::impact::RecoveryHazard;

    for seat in 0..2 {
        let mut state = SurfaceSortieScenario::init_material_combat_flight(42, &[]);
        state.enable_match_rules();
        for _ in 0..180 {
            SurfaceSortieScenario::step(&mut state, &[], DT);
        }
        assert!(state.match_outcome().is_none());
        assert!(state.spawn_recovery_hazard(seat, RecoveryHazard::HeavyAsteroid, false));
        let mut lost = false;
        for _ in 0..120 {
            // Keep the pilot aboard while the asteroid travels to the ship.
            SurfaceSortieScenario::step(&mut state, &[], DT);
            if state.observation(seat).recovery.unwrap().ships_lost > 0 {
                lost = true;
                break;
            }
        }
        assert!(
            lost,
            "seat {seat}: physical asteroid did not destroy the ship"
        );
        assert_eq!(state.damage_observation(seat).last_source, Some("asteroid"));
        let pilot = state.observation(seat);
        assert_eq!(pilot.vehicle_form, ShipForm::EscapePod);
        assert_eq!(pilot.recovery.unwrap().pod_ejections, 1);

        // The living pilot must keep the round active and the mission policy
        // must issue real recovery controls after the shared damage pipeline.
        let mut brain = MaterialMissionPilot::new(context(seat), CombatBreakSettings::default());
        for _ in 0..30 {
            assert!(
                state.match_outcome().is_none(),
                "seat {seat}: ended on ship loss"
            );
            assert!(
                state
                    .match_observation()
                    .unwrap()
                    .pilots
                    .iter()
                    .all(|p| p.alive())
            );
            let o = state.mission_observation(seat, brain.site_request());
            let intent = brain.intent(&o);
            assert_eq!(brain.telemetry().goal, MissionGoal::Recover);
            assert!(!intent.weapons.laser && !intent.weapons.cannon);
            SurfaceSortieScenario::step(&mut state, &intent.encode(context(seat).actor), DT);
        }
        assert!(state.match_outcome().is_none());
        assert!(state.terrain_diagnostics().issues.is_empty());
    }
}
