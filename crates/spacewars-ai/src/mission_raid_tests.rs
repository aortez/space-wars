//! Tests for Planetary Start orbital raids and anti-air turret keep-out.

use super::*;
use crate::mission_policy::MissionPolicy;
use engine_common::Scenario;
use scenario_spacewars::surface_sortie::{
    FoundryStage, LandingPhase, SurfaceSortieScenario,
    mission::{MISSION_TURRET_RANGE, MissionDefenseTarget},
};
use std::time::Duration;

const DT: Duration = Duration::from_nanos(16_666_667);

fn base_planetary_raid_fixture() -> (MaterialMissionPilot, MissionObservationV1, usize) {
    let mut state = SurfaceSortieScenario::init_material_match(42);
    state.enable_seeded_atmospheres(42);
    state.enable_seeded_planet_water(42);
    assert!(state.enable_planetary_start());
    SurfaceSortieScenario::step(&mut state, &[], DT);

    let mut o = state.mission_observation(1, None);
    let target_planet = o
        .launch_sites
        .iter()
        .find(|s| s.hostile)
        .expect("hostile Planetary Start site")
        .planet;
    let planet = o
        .planets
        .iter()
        .find(|p| p.index == target_planet)
        .cloned()
        .expect("target planet");
    let site = o
        .launch_sites
        .iter()
        .find(|s| s.hostile)
        .copied()
        .expect("hostile site");

    o.sun = None;
    o.local.sun = None;
    o.opponent = None;
    o.local.combat.target = None;
    let p = &mut o.local.combat.recovery.flight.pilot;
    let owner = p.owner;
    p.tick = 120;
    p.controls_armed = true;
    p.queries_ready = true;
    p.ship_available = true;
    p.ship_form = ShipForm::Ship;
    p.ship_health = 100.0;
    p.location = PilotLocation::Aboard(p.vehicle);
    p.landing.phase = LandingPhase::Flying;
    p.landing.supported_feet = 0;
    p.planet = planet.clone();
    let ship_pos = site.foundry_position + site.pad_up * TURRET_POST_RANGE;
    p.ship.position = ship_pos;
    p.ship.velocity = planet.velocity_at(ship_pos);
    let aim_down = (-site.pad_up).normalized();
    p.ship.angle = libm::atan2f(-aim_down.x, aim_down.y);
    p.ship.spin = 0.0;
    o.local.combat.laser_available = true;
    o.local.combat.cannon_ready = true;

    let bot = MaterialMissionPilot::with_policy(
        BrainReset {
            actor: owner,
            episode_seed: 42,
        },
        Default::default(),
        MissionPolicy::Legacy,
    );
    (bot, o, target_planet)
}

#[test]
fn standard_match_leaves_launch_sites_empty_and_planetary_start_reports_honest_sight() {
    // 1. Standard Start: Ships match leaves launch_sites empty and read-only.
    let standard = SurfaceSortieScenario::init_material_match(42);
    let o_std = standard.mission_observation(0, None);
    assert!(
        o_std.launch_sites.is_empty(),
        "standard Start: Ships match must emit zero launch_sites"
    );
    assert_eq!(standard.mission_observation(0, None), o_std);

    // 2. Planetary Start exposes both seats' launch sites with accurate
    //    hostile/pre_launch flags and honest visibility.
    let mut planetary = SurfaceSortieScenario::init_material_match(42);
    planetary.enable_seeded_atmospheres(42);
    planetary.enable_seeded_planet_water(42);
    assert!(planetary.enable_planetary_start());
    SurfaceSortieScenario::step(&mut planetary, &[], DT);
    let o_plan = planetary.mission_observation(1, None);
    assert_eq!(o_plan.launch_sites.len(), 2);
    let hostile = o_plan
        .launch_sites
        .iter()
        .find(|s| s.hostile)
        .expect("seat 1 sees seat 0's hostile launch site");
    assert_eq!(hostile.owner, PlayerId::PLAYER_1);
    assert!(hostile.pre_launch);
    assert!(
        !hostile.foundry_visible,
        "grounded seat 1 without a ship must not report sight line to rival foundry"
    );
}

#[test]
fn raid_prioritizes_turret_then_canopy_then_foundry_and_breaks_off_honestly() {
    let (mut bot, mut o, target_planet) = base_planetary_raid_fixture();
    let site = o
        .launch_sites
        .iter_mut()
        .find(|s| s.hostile)
        .expect("hostile site");
    site.foundry_anchored = true;
    site.foundry_visible = true;
    let pad_up = site.pad_up;
    let hearth = site.foundry_position;
    let hearth_vel = site.foundry_velocity;
    let turret_pos = hearth + Vec2::new(-pad_up.y, pad_up.x) * 1.6;
    let ship_pos = turret_pos + pad_up * TURRET_POST_RANGE;
    site.canopy = Some(MissionDefenseTarget {
        position: hearth + pad_up * 3.9,
        velocity: hearth_vel,
        health_fraction: 1.0,
        armed: false,
        visible: true,
    });
    site.turret = Some(MissionDefenseTarget {
        position: turret_pos,
        velocity: hearth_vel,
        health_fraction: 1.0,
        armed: true,
        visible: true,
    });
    {
        let p = &mut o.local.combat.recovery.flight.pilot;
        p.ship.position = ship_pos;
        p.ship.velocity = hearth_vel;
        let aim_down = (-pad_up).normalized();
        p.ship.angle = libm::atan2f(-aim_down.x, aim_down.y);
    }

    // 1. Armed turret present: prioritizes Turret and fires cannon first.
    let intent = bot.intent(&o);
    assert_eq!(bot.telemetry.goal, MissionGoal::Raid);
    let raid = bot.telemetry.raid.expect("active raid telemetry");
    assert_eq!(raid.planet, target_planet);
    assert_eq!(raid.phase, RaidTargetKind::Turret);
    assert!(
        intent.weapons.cannon && !intent.weapons.laser,
        "raider should fire cannon cleanly without laser shooting down its own shell"
    );
    assert!(
        bot.label().contains("Planet"),
        "HUD label should include target planet: {}",
        bot.label()
    );

    // 2. Immediately after a cannon shot against an armed turret, executes an
    //    evasive tangential jink while the breech reloads.
    o.local.combat.recovery.flight.pilot.tick += 1;
    o.local.combat.cannon_ready = false;
    let jink = bot.intent(&o);
    assert_eq!(bot.telemetry.goal, MissionGoal::Raid);
    assert_eq!(bot.telemetry.reason, Some("evading anti-air flak"));
    assert!(!jink.weapons.laser && !jink.weapons.cannon);

    // 3. Once turret is destroyed, transitions smoothly to Canopy bombardment
    //    and fires staggered laser once shell clearance window passes.
    o.local.combat.recovery.flight.pilot.tick += SHELL_LASER_CLEARANCE_TICKS + 2;
    o.local.combat.cannon_ready = false;
    let canopy_pos = hearth + pad_up * 3.9;
    {
        let p = &mut o.local.combat.recovery.flight.pilot;
        let to_canopy = (canopy_pos - p.ship.position).normalized();
        p.ship.angle = libm::atan2f(-to_canopy.x, to_canopy.y);
    }
    o.launch_sites
        .iter_mut()
        .find(|s| s.hostile)
        .unwrap()
        .turret = None;
    let canopy_intent = bot.intent(&o);
    assert_eq!(bot.telemetry.goal, MissionGoal::Raid);
    assert_eq!(bot.telemetry.raid.unwrap().phase, RaidTargetKind::Canopy);
    assert!(canopy_intent.weapons.laser);

    // 4. Once canopy shatters, targets the exposed anchored FieldFoundry.
    o.local.combat.recovery.flight.pilot.tick += 1;
    {
        let p = &mut o.local.combat.recovery.flight.pilot;
        let to_hearth = (hearth - p.ship.position).normalized();
        p.ship.angle = libm::atan2f(-to_hearth.x, to_hearth.y);
    }
    o.launch_sites
        .iter_mut()
        .find(|s| s.hostile)
        .unwrap()
        .canopy = None;
    let foundry_intent = bot.intent(&o);
    assert_eq!(bot.telemetry.goal, MissionGoal::Raid);
    assert_eq!(bot.telemetry.raid.unwrap().phase, RaidTargetKind::Foundry);
    assert!(foundry_intent.weapons.laser);

    // 5. Taking heavy anti-air damage (< 65% of starting hull) drives off the
    //    raid honestly and starts the retry cooldown.
    o.local.combat.recovery.flight.pilot.tick += 1;
    o.local.combat.recovery.flight.pilot.ship_health = 60.0;
    let _ = bot.intent(&o);
    assert!(bot.telemetry.raid.is_none());
    assert!(bot.next_raid_tick > o.local.combat.recovery.flight.pilot.tick);
    assert!(
        bot.telemetry
            .events
            .iter()
            .any(|e| e.kind == "raid_ended" && e.reason == Some("anti-air fire drove off raid"))
    );
}

#[test]
fn non_raiding_bot_keeps_out_of_hostile_defense_turret_and_filters_landing_sites() {
    let (mut bot, mut o, target_planet) = base_planetary_raid_fixture();
    let planet = o
        .planets
        .iter()
        .find(|p| p.index == target_planet)
        .cloned()
        .unwrap();
    let site = o.launch_sites.iter_mut().find(|s| s.hostile).unwrap();
    // Rival has already reached orbit (`pre_launch = false`), so this bot is
    // transiting/capturing rather than raiding — it must keep out of the
    // armed turret's 130 m anti-air envelope.
    site.pre_launch = false;
    let pad_up = site.pad_up;
    let turret_pos = site.foundry_position;
    let turret_vel = site.foundry_velocity;
    site.turret = Some(MissionDefenseTarget {
        position: turret_pos,
        velocity: turret_vel,
        health_fraction: 1.0,
        armed: true,
        visible: true,
    });
    let owner = site.owner;

    // Position the ship inside TURRET_KEEP_OUT (148 m) and above GROUND_BAND.
    let ship_pos = turret_pos + pad_up * (MISSION_TURRET_RANGE - 15.0);
    let p = &mut o.local.combat.recovery.flight.pilot;
    p.ship.position = ship_pos;
    p.ship.velocity = planet.velocity_at(ship_pos);

    let _ = bot.intent(&o);
    assert_eq!(bot.telemetry.reason, Some(keep_out::LEAVING_TURRET));
    assert_eq!(bot.leaving_turret, Some(owner));

    // Also ensure landing sites near the armed turret are screened out.
    let guarded_count = keep_out::guarded_sites(&o).count();
    let nearby_sites = o
        .local
        .combat
        .recovery
        .flight
        .pilot
        .sites
        .iter()
        .filter(|s| s.vehicle_position.distance_to(turret_pos) < keep_out::TURRET_CLEAR - 10.0)
        .count();
    assert!(
        guarded_count >= nearby_sites,
        "all landing sites inside turret reach must be screened out"
    );
}

#[test]
fn live_asymmetric_planetary_start_orbital_bot_raids_fortified_rival_with_real_flak_duel() {
    // Full live physics E2E: Seat 1 builds and launches its scratch-built
    // StarshipCore from Planet 2, then hands off seamlessly to real
    // `MaterialMissionPilot`, while Seat 0 starts building on Planet 0 slightly
    // behind so Seat 0 reactively forges `FoundryCanopy` + `DefenseTurret`
    // right as Seat 1 flies interplanetary to raid Planet 0!
    let mut state = SurfaceSortieScenario::init_material_match(42);
    state.enable_seeded_atmospheres(42);
    state.enable_seeded_planet_water(42);
    assert!(state.enable_planetary_start());

    let mut launcher0 = state
        .foundry_controller_for(0)
        .expect("seat 0 foundry launcher");
    let mut launcher1 = state
        .foundry_controller_for(1)
        .expect("seat 1 foundry launcher");
    let mut orbital_bot1 = MaterialMissionPilot::with_policy(
        BrainReset {
            actor: PlayerId::PLAYER_2,
            episode_seed: 42,
        },
        Default::default(),
        MissionPolicy::Legacy,
    );

    let mut seat1_in_orbit = false;
    let mut seat1_launch_tick = 0u32;
    let mut saw_canopy = false;
    let mut saw_turret_armed = false;
    let mut saw_raid = false;
    let mut raid_cannon_shots = 0u32;
    let mut raid_firing_ticks = 0u64;
    let mut turret_shots_fired = 0u32;
    let mut saw_defense_hit = false;
    let mut saw_ship_damage = false;
    let mut raid_initial_hull = 0.0f32;
    let mut saw_raid_end = false;

    let mut seat0_parked = false;
    let mut seat0_resumed = false;
    for tick in 0..42_000_u32 {
        let mut actions = Vec::new();
        // Seat 0 bolts its FieldFoundry and both rail sills and steps onto
        // solid quarry rock, then pauses until Seat 1 commissions its scratch
        // starship in orbit. On the exact tick Seat 1 launches, Seat 0 resumes
        // and reactively fortifies (`FoundryCanopy` + `DefenseTurret`) while
        // Seat 1's `MaterialMissionPilot` flies interplanetary to raid Planet 0.
        if !seat0_parked
            && state.heavy_launch(0).is_some_and(|obs0| {
                obs0.foundry.is_some_and(|f| f.anchored)
                    && obs0.sills[0].is_some()
                    && obs0.sills[1].is_some()
                    && obs0.ore_cells_mined >= 1
            })
            && state.spaceling_snapshot(0).is_some_and(|s| s.grounded())
        {
            seat0_parked = true;
        }
        if seat1_in_orbit && !seat0_resumed {
            launcher0 = state
                .foundry_controller_for(0)
                .expect("seat 0 resumed foundry launcher");
            seat0_resumed = true;
        }
        if (!seat0_parked || seat0_resumed)
            && let Some(a0) = state.foundry_actions(&mut launcher0)
        {
            actions.extend(a0);
        }
        if !seat1_in_orbit {
            if let Some(a1) = state.foundry_actions(&mut launcher1) {
                actions.extend(a1);
            }
        } else {
            let o1 = state.mission_observation(1, orbital_bot1.site_request());
            let intent = orbital_bot1.intent(&o1);
            actions.extend(intent.encode(PlayerId::PLAYER_2));
            let t = orbital_bot1.telemetry();
            if t.goal == MissionGoal::Raid {
                saw_raid = true;
                if let Some(raid) = t.raid {
                    raid_cannon_shots = raid_cannon_shots.max(raid.cannon_shots);
                    raid_firing_ticks = raid_firing_ticks.max(raid.firing_ticks);
                    if raid_initial_hull == 0.0 {
                        raid_initial_hull = raid.hull;
                    }
                }
            }
            if raid_initial_hull > 0.0
                && o1.local.combat.recovery.flight.pilot.ship_health < raid_initial_hull - 1.0
            {
                saw_ship_damage = true;
            }
            if t.events.iter().any(|e| e.kind == "raid_ended") {
                saw_raid_end = true;
            }
        }

        SurfaceSortieScenario::step(&mut state, &actions, DT);

        if !seat1_in_orbit && state.heavy_launch(1).is_some_and(|obs| obs.boarded) {
            seat1_in_orbit = true;
            seat1_launch_tick = tick;
        }
        if let Some(obs0) = state.heavy_launch(0) {
            if let Some(c) = obs0.canopy {
                if c.anchored {
                    saw_canopy = true;
                }
                if c.health < c.max_health - 0.5 {
                    saw_defense_hit = true;
                }
            } else if saw_canopy {
                saw_defense_hit = true;
            }
            if let Some(t) = obs0.turret {
                if t.anchored {
                    saw_turret_armed = true;
                }
                turret_shots_fired = turret_shots_fired.max(t.shots_fired);
                if t.health < t.max_health - 0.5 {
                    saw_defense_hit = true;
                }
            } else if saw_turret_armed {
                saw_defense_hit = true;
            }
            assert_ne!(
                launcher0.stage(),
                FoundryStage::Stopped,
                "seat 0 halted under orbital raid at tick {tick}: obs0={obs0:?}"
            );
        }

        // Stop once the full live duel has played out (both sides engaged with
        // real weapons and either a defense took real damage, the ship took
        // real flak damage, or the raid concluded cleanly).
        if saw_canopy
            && saw_turret_armed
            && saw_raid
            && raid_cannon_shots > 0
            && turret_shots_fired > 0
            && (saw_defense_hit || saw_ship_damage || saw_raid_end)
            && tick > seat1_launch_tick + 3_600
        {
            break;
        }
    }

    assert!(seat1_in_orbit, "seat 1 must launch its scratch starship");
    assert!(
        saw_canopy && saw_turret_armed,
        "seat 0 must reactively forge FoundryCanopy ({saw_canopy}) and deploy DefenseTurret ({saw_turret_armed})"
    );
    assert!(
        saw_raid,
        "orbital bot seat 1 must autonomously launch MissionGoal::Raid against rival launch site (events={:?})",
        orbital_bot1.telemetry().events
    );
    assert!(
        raid_cannon_shots > 0 || raid_firing_ticks > 0,
        "orbital raider must engage rival launch complex with live ship weapons (cannon={raid_cannon_shots}, firing_ticks={raid_firing_ticks}, events={:?})",
        orbital_bot1.telemetry().events
    );
    assert!(
        turret_shots_fired > 0,
        "anchored DefenseTurret must return live anti-air flak against the raiding ship (cannon={raid_cannon_shots}, firing_ticks={raid_firing_ticks}, events={:?})",
        orbital_bot1.telemetry().events
    );
    assert!(
        saw_defense_hit || saw_ship_damage,
        "live orbital raid duel must register real physical weapon hits on either defenses or raiding ship"
    );
}
