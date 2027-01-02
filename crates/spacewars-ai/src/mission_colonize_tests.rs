//! Unit and live physics E2E tests for Planetary Start autonomous forward
//! outpost colonization (`MissionGoal::Colonize`) and cratered-outpost
//! re-fortification.

use super::*;
use crate::mission_policy::MissionPolicy;
use engine_common::{Action, Scenario};
use scenario_spacewars::surface_sortie::{
    ForwardOutpostBuilder, ForwardOutpostStage, LandingPhase, PilotLocation, SurfaceSortieScenario,
    TransferResult, mission::MissionOutpostOpportunity,
};
use std::time::Duration;

fn planetary_colonize_fixture() -> (MaterialMissionPilot, MissionObservationV1, usize) {
    let mut state = SurfaceSortieScenario::init_material_match(42);
    assert!(state.enable_planetary_start());
    let dt = Duration::from_nanos(16_666_667);
    for _ in 0..5 {
        SurfaceSortieScenario::step(&mut state, &[], dt);
    }
    let mut o = state.mission_observation(0, None);
    let target_planet = 1;
    let planet = o
        .planets
        .iter_mut()
        .find(|pl| pl.index == target_planet)
        .expect("neutral Planet 1");
    if let Some(claim) = planet.claim.as_mut() {
        claim.owner = Some(PlayerId::PLAYER_1);
        claim.opposition.ground_units = 0;
    }
    let planet_clone = planet.clone();
    let up = Vec2::new(0.0, 1.0);
    let spot = planet_clone.motion.position + up * (planet_clone.radius * 0.99);
    let spot_vel = planet_clone.velocity_at(spot);

    o.opponent = None;
    o.opponents.clear();
    o.tanks.clear();
    o.outpost_opportunities = vec![MissionOutpostOpportunity {
        planet: target_planet,
        kit_loaded: true,
        needs_service: false,
        needs_upgrade: false,
        landing_spot: spot,
        pad_up: up,
    }];
    let p = &mut o.local.combat.recovery.flight.pilot;
    p.ship_available = true;
    p.ship_form = ShipForm::Ship;
    p.location = PilotLocation::Aboard(p.vehicle);
    p.controls_armed = true;
    p.ship_health = 100.0;
    p.planet = planet_clone;
    p.ship.position = spot + up * 24.0;
    p.ship.velocity = spot_vel;
    p.ship.angle = libm::atan2f(-up.x, up.y);

    let bot = MaterialMissionPilot::new(BrainReset {
        actor: PlayerId::PLAYER_1,
        episode_seed: 42,
    });
    (bot, o, target_planet)
}

#[test]
fn standard_ships_match_never_colonizes_and_unit_colonize_lifecycle_completes_cleanly() {
    // 1. Standard Start: Ships match emits zero outpost_opportunities and never
    //    enters MissionGoal::Colonize.
    let mut std_state = SurfaceSortieScenario::init_material_match(42);
    let dt = Duration::from_nanos(16_666_667);
    for _ in 0..5 {
        SurfaceSortieScenario::step(&mut std_state, &[], dt);
    }
    let o_std = std_state.mission_observation(0, None);
    assert!(
        o_std.outpost_opportunities.is_empty(),
        "standard Start: Ships match must emit zero outpost_opportunities"
    );

    let (mut bot, mut o, target_planet) = planetary_colonize_fixture();
    let mut empty_opp = o.clone();
    empty_opp.outpost_opportunities.clear();
    let _ = bot.intent(&empty_opp);
    assert_ne!(bot.telemetry.goal, MissionGoal::Colonize);
    assert!(bot.telemetry.colonize.is_none());

    // 2. Low hull (< COLONIZE_MIN_HULL) defers colonization.
    o.local.combat.recovery.flight.pilot.tick += 1;
    let mut damaged = o.clone();
    damaged.local.combat.recovery.flight.pilot.ship_health = 50.0;
    let _ = bot.intent(&damaged);
    assert_ne!(bot.telemetry.goal, MissionGoal::Colonize);

    // 2b. Active pre-launch rival launch complex defers colonization so the
    //     orbital bot presses its Assault/Raid window before disembarking.
    let mut prelaunch_rival = o.clone();
    prelaunch_rival.local.combat.recovery.flight.pilot.tick += 1;
    if let Some(site) = prelaunch_rival.launch_sites.iter_mut().find(|s| s.hostile) {
        site.pre_launch = true;
        site.foundry_anchored = true;
    }
    assert!(
        colonize_candidate(&prelaunch_rival).is_none(),
        "pre-launch rival with anchored foundry must defer starting colonization"
    );
    let mut bot_prelaunch = MaterialMissionPilot::new(BrainReset {
        actor: PlayerId::PLAYER_1,
        episode_seed: 42,
    });
    let _ = bot_prelaunch.intent(&prelaunch_rival);
    assert_ne!(bot_prelaunch.telemetry.goal, MissionGoal::Colonize);

    // 3. When multiple opportunities exist, prefer `needs_service: true`
    //    (repair/finish an existing forward outpost) over a fresh planet.
    let mut multi = o.clone();
    multi.local.combat.recovery.flight.pilot.tick += 1;
    let repair_planet = 2;
    if let Some(p2) = multi
        .planets
        .iter_mut()
        .find(|pl| pl.index == repair_planet)
        && let Some(claim) = p2.claim.as_mut()
    {
        claim.owner = Some(PlayerId::PLAYER_1);
        claim.opposition.ground_units = 0;
    }
    let p2_pos = multi
        .planets
        .iter()
        .find(|pl| pl.index == repair_planet)
        .unwrap()
        .motion
        .position;
    multi.outpost_opportunities.push(MissionOutpostOpportunity {
        planet: repair_planet,
        kit_loaded: false,
        needs_service: true,
        needs_upgrade: false,
        landing_spot: p2_pos + Vec2::Y * 50.0,
        pad_up: Vec2::Y,
    });
    let mut bot_priority = MaterialMissionPilot::new(BrainReset {
        actor: PlayerId::PLAYER_1,
        episode_seed: 42,
    });
    let _ = bot_priority.intent(&multi);
    assert_eq!(bot_priority.telemetry.goal, MissionGoal::Colonize);
    assert_eq!(
        bot_priority.telemetry.colonize.unwrap().planet,
        repair_planet
    );
    assert!(bot_priority.telemetry.colonize.unwrap().servicing_existing);

    // 3b. Fresh kit colonization outranks optional stronghold/mineral upgrades
    //     (`needs_upgrade`), while `needs_upgrade` alone still launches a
    //     service sortie even with `kit_loaded == false`.
    let mut upgrade_vs_fresh = o.clone();
    upgrade_vs_fresh.local.combat.recovery.flight.pilot.tick += 1;
    if let Some(p2) = upgrade_vs_fresh
        .planets
        .iter_mut()
        .find(|pl| pl.index == repair_planet)
        && let Some(claim) = p2.claim.as_mut()
    {
        claim.owner = Some(PlayerId::PLAYER_1);
        claim.opposition.ground_units = 0;
    }
    upgrade_vs_fresh
        .outpost_opportunities
        .push(MissionOutpostOpportunity {
            planet: repair_planet,
            kit_loaded: false,
            needs_service: false,
            needs_upgrade: true,
            landing_spot: p2_pos + Vec2::Y * 50.0,
            pad_up: Vec2::Y,
        });
    assert_eq!(
        colonize_candidate(&upgrade_vs_fresh).map(|c| c.planet),
        Some(target_planet),
        "fresh kit colonization should outrank optional outpost upgrade"
    );
    let mut upgrade_only = upgrade_vs_fresh.clone();
    upgrade_only
        .outpost_opportunities
        .retain(|opp| opp.needs_upgrade);
    let mut bot_upgrade = MaterialMissionPilot::new(BrainReset {
        actor: PlayerId::PLAYER_1,
        episode_seed: 42,
    });
    let _ = bot_upgrade.intent(&upgrade_only);
    assert_eq!(bot_upgrade.telemetry.goal, MissionGoal::Colonize);
    assert_eq!(
        bot_upgrade.telemetry.colonize.unwrap().planet,
        repair_planet
    );
    assert!(bot_upgrade.telemetry.colonize.unwrap().servicing_existing);

    // 4. Healthy ship enters MissionGoal::Colonize for target_planet.
    o.local.combat.recovery.flight.pilot.tick += 1;
    let _ = bot.intent(&o);
    assert_eq!(bot.telemetry.goal, MissionGoal::Colonize);
    assert_eq!(bot.telemetry.colonize.unwrap().planet, target_planet);
    assert!(
        bot.label().contains("Planet"),
        "HUD label should name target planet: {}",
        bot.label()
    );

    // 5. Landed and TransferResult::Ready settles for 6 ticks then pulses interact_held.
    let spot = o.outpost_opportunities[0].landing_spot;
    let up = o.outpost_opportunities[0].pad_up;
    o.local.combat.recovery.flight.pilot.ship.position = spot + up * 2.0;
    o.local.combat.recovery.flight.pilot.landing.phase = LandingPhase::Landed;
    o.local.combat.recovery.flight.pilot.landing.planet = Some(target_planet);
    o.local.combat.recovery.flight.pilot.transfer = TransferResult::Ready;
    let mut saw_interact = false;
    for _ in 0..10 {
        o.local.combat.recovery.flight.pilot.tick += 1;
        let intent = bot.intent(&o);
        assert_eq!(bot.telemetry.goal, MissionGoal::Colonize);
        if intent.flight.controls.interact_held {
            saw_interact = true;
            break;
        }
    }
    assert!(
        saw_interact,
        "colonization pilot must pulse interact_held once settled at landing spot"
    );

    // 6. OnFoot + 1-tick disarmed blip must NOT cancel Colonize or start RecoverShipTask!
    o.local.combat.recovery.flight.pilot.tick += 1;
    o.local.combat.recovery.flight.pilot.location = PilotLocation::OnFoot;
    o.local.combat.recovery.flight.pilot.controls_armed = false;
    let _ = bot.intent(&o);
    assert!(
        bot.telemetry.colonize.is_some(),
        "1-tick post-exit disarm must preserve active colonize sortie"
    );
    assert!(bot.recovery.is_none());

    o.local.combat.recovery.flight.pilot.tick += 1;
    o.local.combat.recovery.flight.pilot.controls_armed = true;
    let hold = bot.intent(&o);
    assert_eq!(bot.telemetry.goal, MissionGoal::Colonize);
    assert!(bot.telemetry.colonize.unwrap().disembarked_tick.is_some());
    assert!(bot.recovery.is_none());
    assert_eq!(hold, CombatIntent::default());

    // 7. Re-boarding after fortification (opportunity resolved) ends Colonize cleanly!
    o.local.combat.recovery.flight.pilot.tick += 1;
    let vehicle = o.local.combat.recovery.flight.pilot.vehicle;
    o.local.combat.recovery.flight.pilot.location = PilotLocation::Aboard(vehicle);
    o.outpost_opportunities.clear();
    let _ = bot.intent(&o);
    assert!(bot.telemetry.colonize.is_none());
    assert!(
        bot.telemetry
            .events
            .iter()
            .any(|e| e.kind == "colonize_completed" && e.planet == Some(target_planet)),
        "expected colonize_completed event, got {:?}",
        bot.telemetry.events
    );
}

#[test]
fn live_planetary_start_orbital_bot_autonomously_claims_colonizes_fortifies_and_reboards() {
    // Full end-to-end live physics test:
    // Both seats run canonical Planetary Start on seed 42 (with atmospheres +
    // planetary water). Once both launch their scratch-built starships into
    // space, Seat 0's live `MaterialMissionPilot` claims neutral Planet 1
    // (clearing any defender, landing, claiming, departing), then enters
    // `MissionGoal::Colonize`, flies to Planet 1's scouted dry golden `ORE`
    // bedrock spot, lands gently, disembarks, hands off to
    // `ForwardOutpostBuilder::for_colonization` to unpack & bolt a real
    // `ForwardOutpost` FieldFoundry, mine a real 75 kg golden ORE boulder,
    // smelt & bolt a real 130 m anti-air `DefenseTurret`, walk back to its
    // parked starship (`BoardShip`), re-board, and lift back into orbit!
    let mut state = SurfaceSortieScenario::init_material_match_without_garrison(7);
    state.set_match_time_limit(None);
    state.enable_seeded_atmospheres(7);
    state.enable_seeded_planet_water(7);
    assert!(state.enable_planetary_start());

    let mut launchers = [state.foundry_controller_for(0), None];
    let mut builders: [Option<ForwardOutpostBuilder>; 2] = [None, None];
    let mut bots = [
        MaterialMissionPilot::with_policy(
            BrainReset {
                actor: PlayerId::PLAYER_1,
                episode_seed: 7,
            },
            MissionPolicy::ValuePlanner,
        ),
        MaterialMissionPilot::with_policy(
            BrainReset {
                actor: PlayerId::PLAYER_2,
                episode_seed: 7,
            },
            MissionPolicy::ValuePlanner,
        ),
    ];

    let dt = Duration::from_nanos(16_666_667);
    let mut saw_colonize_goal = false;
    let mut saw_builder_active = false;
    let mut saw_board_ship_stage = false;
    let mut colonized_planet: Option<usize> = None;
    let mut colonizer_seat: Option<usize> = None;
    let mut saw_reboarded_after_fortify = false;

    // Seat 0 builds and launches from Planet 0, claims neutral Planet 1, and
    // autonomously colonizes, fortifies, and re-boards!
    for _tick in 0..45_000_u32 {
        let mut actions: Vec<Action> = Vec::new();
        for seat in 0..2 {
            // Keep Seat 1 parked at its homeworld orbit once launched so this
            // test cleanly exercises autonomous colonization without turning
            // into a random mid-air dogfight before Planet 1 is claimed.
            if seat == 1 && launchers[seat].is_none() {
                continue;
            }
            if let Some(mut launcher) = launchers[seat] {
                if state
                    .heavy_launch(seat)
                    .is_none_or(|obs| obs.boarded || obs.launch_phase_complete())
                {
                    launchers[seat] = None;
                } else {
                    if let Some(a) = state.foundry_actions(&mut launcher) {
                        actions.extend(a);
                    }
                    if launcher.stage() == scenario_spacewars::surface_sortie::FoundryStage::Stopped
                        && state
                            .heavy_launch(seat)
                            .is_some_and(|obs| obs.launch_phase_complete())
                    {
                        launchers[seat] = None;
                    } else {
                        launchers[seat] = Some(launcher);
                        continue;
                    }
                }
            }

            if builders[seat].is_none()
                && bots[seat].telemetry.goal == MissionGoal::Colonize
                && let Some(sortie) = bots[seat].telemetry.colonize
                && state.location(seat) == PilotLocation::OnFoot
            {
                builders[seat] = state.forward_outpost_controller_for(seat, sortie.planet);
                if builders[seat].is_some() {
                    saw_builder_active = true;
                }
            }
            if let Some(mut builder) = builders[seat].take()
                && state.location(seat) == PilotLocation::OnFoot
                && !builder.is_done()
            {
                if builder.stage() == ForwardOutpostStage::BoardShip {
                    saw_board_ship_stage = true;
                }
                if let Some(a) = state.forward_outpost_actions(&mut builder) {
                    actions.extend(a);
                }
                if builder.stage() == ForwardOutpostStage::BoardShip {
                    saw_board_ship_stage = true;
                }
                if !builder.is_done() {
                    builders[seat] = Some(builder);
                    continue;
                }
            }

            let o = state.mission_observation_with_cadence(
                seat,
                bots[seat].sensor_request(),
                Default::default(),
            );
            let intent = bots[seat].intent(&o);
            if bots[seat].telemetry.goal == MissionGoal::Colonize {
                saw_colonize_goal = true;
                colonizer_seat = Some(seat);
            }
            actions.extend(intent.encode(PlayerId::from_index(seat).unwrap()));
        }

        SurfaceSortieScenario::step(&mut state, &actions, dt);

        if let Some(seat) = colonizer_seat
            && let Some(outpost) = state.forward_outpost_observations().into_iter().find(|o| {
                o.owner == seat
                    && o.foundry.anchored
                    && o.turret.is_some_and(|t| t.anchored)
                    && o.canopy.is_some_and(|c| c.anchored)
                    && o.stronghold
            })
        {
            colonized_planet = Some(outpost.planet);
            if matches!(state.location(seat), PilotLocation::Aboard(_))
                && bots[seat].telemetry.colonize.is_none()
                && bots[seat]
                    .telemetry
                    .events
                    .iter()
                    .any(|e| e.kind == "colonize_completed")
            {
                saw_reboarded_after_fortify = true;
                break;
            }
        }
    }

    assert!(
        saw_colonize_goal,
        "orbital bot must autonomously enter MissionGoal::Colonize after claiming a neutral planet: l0={:?}, l1={:?}, h0={:?}, h1={:?}, p0_goal={:?}, p0_events={:?}, p0_opps={:?}",
        launchers[0].map(|l| l.stage()),
        launchers[1].map(|l| l.stage()),
        state
            .heavy_launch(0)
            .map(|h| (h.boarded, h.airborne, h.ready)),
        state
            .heavy_launch(1)
            .map(|h| (h.boarded, h.airborne, h.ready)),
        bots[0].telemetry.goal,
        bots[0].telemetry.events,
        state.mission_observation(0, None).outpost_opportunities
    );
    assert!(
        saw_builder_active,
        "orbital bot must land and disembark into ForwardOutpostBuilder::for_colonization: p0_goal={:?}, p0_reason={:?}, p0_events={:?}",
        bots[0].telemetry.goal, bots[0].telemetry.reason, bots[0].telemetry.events
    );
    assert!(
        saw_board_ship_stage,
        "ForwardOutpostBuilder must transition to BoardShip after fortifying: tick={}, colonizer={colonizer_seat:?}, stage={:?}, outposts={:?}, goal={:?}, events={:?}",
        state.tick(),
        colonizer_seat.and_then(|s| builders[s].as_ref().map(|b| b.stage())),
        state.forward_outpost_observations(),
        colonizer_seat.map(|s| bots[s].telemetry.goal),
        colonizer_seat.map(|s| &bots[s].telemetry.events),
    );
    let planet = colonized_planet.unwrap_or_else(|| {
        panic!(
            "autonomous bot must deploy forward foundry, mine ORE, smelt and bolt DefenseTurret + FoundryCanopy: colonizer={colonizer_seat:?}, stage={:?}, outposts={:?}, events={:?}",
            colonizer_seat.and_then(|s| builders[s].as_ref().map(|b| b.stage())),
            state.forward_outpost_observations(),
            colonizer_seat.map(|s| &bots[s].telemetry.events),
        )
    });
    assert!(
        saw_reboarded_after_fortify,
        "autonomous bot must re-board its starship and complete MissionGoal::Colonize after fortifying Planet {planet}: tick={}, outcome={:?}/{:?}, loc={:?}, stage={:?}, transfer={:?}, suit={:?}, ship={:?}, goal={:?}, events={:?}",
        state.tick(),
        state.match_outcome(),
        state.match_result_message(),
        state.location(0),
        builders[0].as_ref().map(|b| b.stage()),
        state
            .mission_observation(0, None)
            .local
            .combat
            .recovery
            .flight
            .pilot
            .transfer,
        state.spaceling_snapshot(0).map(|s| (
            s.grounded(),
            s.balance,
            s.relative_speed,
            s.motion.position,
            s.support.map(|c| c.collider)
        )),
        state
            .mission_observation(0, None)
            .local
            .combat
            .recovery
            .flight
            .pilot
            .ship
            .position,
        bots[0].telemetry.goal,
        bots[0].telemetry.events
    );
    assert!(state.has_anchored_foundry_on(planet, 0));
    let m_after = state.mission_observation(0, None);
    assert!(
        !m_after
            .outpost_opportunities
            .iter()
            .any(|opp| opp.planet == planet),
        "fortified planet must no longer advertise a colonization opportunity"
    );
    // Verify enemy seat 1 honestly sees the newly fortified Forward Stronghold
    // (anchored foundry + armed 130 m turret + 140 HP overhead blast canopy)!
    let m1 = state.mission_observation(1, None);
    assert!(
        m1.launch_sites.iter().any(|s| {
            s.forward_outpost
                && s.hostile
                && s.planet == planet
                && s.foundry_anchored
                && s.turret.is_some_and(|t| t.armed)
                && s.canopy.is_some()
        }),
        "rival seat must observe the bot's fortified forward stronghold (turret + canopy) in MissionObservationV1::launch_sites"
    );
}
