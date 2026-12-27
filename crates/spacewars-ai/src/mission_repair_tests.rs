//! Focused tests for Planetary Start orbital field-repair retreats
//! (`MissionGoal::Repair`) and fortified forward outpost raids.

use super::*;
use engine_common::Scenario;
use scenario_spacewars::surface_sortie::{
    LandingPhase, SurfaceSortieScenario,
    mission::{MissionDefenseTarget, MissionLaunchSite},
};
use std::time::Duration;

fn planetary_repair_fixture() -> (MaterialMissionPilot, MissionObservationV1, usize) {
    let mut state = SurfaceSortieScenario::init_material_match(42);
    assert!(state.enable_planetary_start());
    let dt = Duration::from_nanos(16_666_667);
    for _ in 0..5 {
        SurfaceSortieScenario::step(&mut state, &[], dt);
    }
    let mut o = state.mission_observation(0, None);
    let home_planet = o
        .launch_sites
        .iter()
        .find(|s| !s.hostile)
        .expect("seat 0 home launch site")
        .planet;
    let bot = MaterialMissionPilot::new(
        BrainReset {
            actor: PlayerId::PLAYER_1,
            episode_seed: 42,
        },
        CombatBreakSettings::default(),
    );
    let p = &mut o.local.combat.recovery.flight.pilot;
    p.ship_available = true;
    p.ship_form = ShipForm::Ship;
    p.location = PilotLocation::Aboard(p.vehicle);
    p.controls_armed = true;
    p.ship_health = 38.0;
    let planet = o
        .planets
        .iter()
        .find(|pl| pl.index == home_planet)
        .unwrap()
        .clone();
    let up = Vec2::new(0.8, 0.6).normalized();
    let hearth_pos = planet.motion.position + up * (planet.radius * 0.98);
    let hearth_vel = planet.velocity_at(hearth_pos);
    // Position friendly anchored foundry on home_planet and damaged ship nearby.
    o.launch_sites = vec![MissionLaunchSite {
        owner: PlayerId::PLAYER_1,
        hostile: false,
        planet: home_planet,
        pre_launch: false,
        forward_outpost: false,
        pad_up: up,
        foundry_position: hearth_pos,
        foundry_velocity: hearth_vel,
        foundry_anchored: true,
        foundry_visible: true,
        canopy: None,
        turret: Some(MissionDefenseTarget {
            position: hearth_pos,
            velocity: hearth_vel,
            health_fraction: 1.0,
            armed: true,
            visible: true,
        }),
    }];
    o.local.combat.recovery.flight.pilot.planet = planet.clone();
    o.local.combat.recovery.flight.pilot.ship.position = hearth_pos + up * 18.0;
    o.local.combat.recovery.flight.pilot.ship.velocity = hearth_vel;
    o.local.combat.recovery.flight.pilot.ship.angle = libm::atan2f(-up.x, up.y);
    (bot, o, home_planet)
}

#[test]
fn damaged_planetary_bot_enters_repair_retreat_holds_landed_and_exits_once_healed() {
    let (mut bot, mut o, home_planet) = planetary_repair_fixture();

    // 1. Hull at 38% (< 48%) with friendly anchored foundry enters MissionGoal::Repair.
    let intent = bot.intent(&o);
    assert_eq!(bot.telemetry.goal, MissionGoal::Repair);
    let sortie = bot.telemetry.repair.expect("active repair sortie");
    assert_eq!(sortie.planet, home_planet);
    assert!(
        bot.label().contains("Planet"),
        "HUD label should include repair planet: {}",
        bot.label()
    );
    assert!(!intent.weapons.laser && !intent.weapons.cannon);

    // 2. Once settled Landed within FOUNDRY_REPAIR_RANGE, holds quiet while repairing.
    o.local.combat.recovery.flight.pilot.tick += 1;
    let hearth_pos = o.launch_sites[0].foundry_position;
    let up = o.launch_sites[0].pad_up;
    o.local.combat.recovery.flight.pilot.ship.position = hearth_pos + up * 4.0;
    o.local.combat.recovery.flight.pilot.landing.phase = LandingPhase::Landed;
    o.local.combat.recovery.flight.pilot.landing.planet = Some(home_planet);
    let hold = bot.intent(&o);
    assert_eq!(bot.telemetry.goal, MissionGoal::Repair);
    assert_eq!(
        bot.telemetry.reason,
        Some("repairing hull at field foundry")
    );
    assert!(bot.telemetry.repair.unwrap().landed_tick.is_some());
    assert_eq!(hold, CombatIntent::default());

    // 3. Once hull reaches >= 92%, cleanly concludes repair and resumes match.
    o.local.combat.recovery.flight.pilot.tick += 1;
    o.local.combat.recovery.flight.pilot.ship_health = 95.0;
    let _ = bot.intent(&o);
    assert!(bot.telemetry.repair.is_none());
    assert!(
        bot.telemetry
            .events
            .iter()
            .any(|e| e.kind == "repair_ended" && e.reason == Some("hull repaired"))
    );
}

#[test]
fn standard_ships_match_never_enters_repair_and_unanchored_foundry_aborts_repair() {
    let (mut bot, mut o, _) = planetary_repair_fixture();
    // Standard Start: Ships match (empty launch_sites) never enters Repair.
    let mut standard = o.clone();
    standard.launch_sites.clear();
    let _ = bot.intent(&standard);
    assert_ne!(bot.telemetry.goal, MissionGoal::Repair);
    assert!(bot.telemetry.repair.is_none());

    // In Planetary Start, cratering/unanchoring the friendly foundry aborts repair cleanly.
    o.local.combat.recovery.flight.pilot.tick += 1;
    let _ = bot.intent(&o);
    assert_eq!(bot.telemetry.goal, MissionGoal::Repair);
    o.local.combat.recovery.flight.pilot.tick += 1;
    o.launch_sites[0].foundry_anchored = false;
    let _ = bot.intent(&o);
    assert!(bot.telemetry.repair.is_none());
    assert!(
        bot.telemetry
            .events
            .iter()
            .any(|e| e.kind == "repair_ended" && e.reason == Some("friendly foundry unavailable"))
    );
}

#[test]
fn orbital_bot_raids_hostile_fortified_forward_outpost_after_launch() {
    let (mut bot, mut o, home_planet) = planetary_repair_fixture();
    let rival_planet = (home_planet + 1) % o.planets.len();
    let planet = o
        .planets
        .iter()
        .find(|pl| pl.index == rival_planet)
        .unwrap()
        .clone();
    let up = Vec2::Y;
    let hearth_pos = planet.motion.position + up * (planet.radius * 0.98);
    let hearth_vel = planet.velocity_at(hearth_pos);
    // Healthy ship (100% hull) encounters a hostile post-launch fortified Forward Outpost!
    o.local.combat.cannon_ready = true;
    o.local.combat.recovery.flight.pilot.ship_health = 100.0;
    o.local.combat.recovery.flight.pilot.planet = planet;
    o.local.combat.recovery.flight.pilot.ship.position = hearth_pos + up * 102.0;
    o.local.combat.recovery.flight.pilot.ship.velocity = hearth_vel;
    let aim_down = (-up).normalized();
    o.local.combat.recovery.flight.pilot.ship.angle = libm::atan2f(-aim_down.x, aim_down.y);
    o.launch_sites = vec![MissionLaunchSite {
        owner: PlayerId::PLAYER_2,
        hostile: true,
        planet: rival_planet,
        pre_launch: false,
        forward_outpost: true,
        pad_up: up,
        foundry_position: hearth_pos,
        foundry_velocity: hearth_vel,
        foundry_anchored: true,
        foundry_visible: true,
        canopy: None,
        turret: Some(MissionDefenseTarget {
            position: hearth_pos,
            velocity: hearth_vel,
            health_fraction: 1.0,
            armed: true,
            visible: true,
        }),
    }];
    let intent = bot.intent(&o);
    assert_eq!(bot.telemetry.goal, MissionGoal::Raid);
    let raid = bot
        .telemetry
        .raid
        .expect("raid against fortified forward outpost");
    assert_eq!(raid.planet, rival_planet);
    assert_eq!(raid.phase, RaidTargetKind::Turret);
    assert!(intent.weapons.cannon);
}
