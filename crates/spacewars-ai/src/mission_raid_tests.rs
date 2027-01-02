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

    // 4. Once canopy shatters, targets the exposed anchored FieldFoundry: holds
    //    zero-damage ship laser so cannon reloads never starve, and fires
    //    cannon once reloaded.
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
    assert!(
        !foundry_intent.weapons.laser,
        "raider must not waste weapon energy firing zero-damage laser at FieldFoundry"
    );
    o.local.combat.recovery.flight.pilot.tick += 1;
    o.local.combat.cannon_ready = true;
    let foundry_cannon = bot.intent(&o);
    assert!(foundry_cannon.weapons.cannon && !foundry_cannon.weapons.laser);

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
fn raid_conserves_capacitor_for_cannon_reloads_and_skips_foundry_laser() {
    use scenario_spacewars::weapons::WeaponSupplyObservation;

    let (mut bot, mut o, _) = base_planetary_raid_fixture();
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
    site.turret = None;
    site.canopy = Some(MissionDefenseTarget {
        position: hearth + pad_up * 3.9,
        velocity: hearth_vel,
        health_fraction: 1.0,
        armed: false,
        visible: true,
    });
    {
        let p = &mut o.local.combat.recovery.flight.pilot;
        p.ship.position = hearth + pad_up * CANOPY_POST_RANGE;
        p.ship.velocity = hearth_vel;
        let aim_down = (-pad_up).normalized();
        p.ship.angle = libm::atan2f(-aim_down.x, aim_down.y);
    }
    o.local.combat.cannon_ready = false;
    o.local.combat.laser_available = true;

    // 1. Healthy capacitor (>= 45%): fires laser at Canopy armor while cannon reloads.
    o.local.combat.supply = Some(WeaponSupplyObservation {
        energy_percent: 55.0,
        rounds_loaded: 0,
        reload_progress: Some(0.5),
        laser_recharging: false,
    });
    let burst = bot.intent(&o);
    assert_eq!(bot.telemetry.goal, MissionGoal::Raid);
    assert!(burst.weapons.laser);

    // 2. Drops below 30%: pauses laser so 25% cannon reload is never starved.
    o.local.combat.recovery.flight.pilot.tick += 1;
    o.local.combat.supply = Some(WeaponSupplyObservation {
        energy_percent: 24.0,
        rounds_loaded: 0,
        reload_progress: None,
        laser_recharging: false,
    });
    assert!(!bot.intent(&o).weapons.laser);

    // 3. Hysteresis holds laser off while recharging through 35% -> resumes at 45%.
    o.local.combat.recovery.flight.pilot.tick += 1;
    o.local.combat.supply = Some(WeaponSupplyObservation {
        energy_percent: 35.0,
        rounds_loaded: 1,
        reload_progress: None,
        laser_recharging: false,
    });
    assert!(!bot.intent(&o).weapons.laser);

    o.local.combat.recovery.flight.pilot.tick += 1;
    o.local.combat.supply = Some(WeaponSupplyObservation {
        energy_percent: 45.0,
        rounds_loaded: 1,
        reload_progress: None,
        laser_recharging: false,
    });
    assert!(bot.intent(&o).weapons.laser);

    // 4. Even at 100% energy, never fires zero-damage laser at exposed FieldFoundry.
    o.local.combat.recovery.flight.pilot.tick += 1;
    o.launch_sites
        .iter_mut()
        .find(|s| s.hostile)
        .unwrap()
        .canopy = None;
    o.local.combat.supply = Some(WeaponSupplyObservation {
        energy_percent: 100.0,
        rounds_loaded: 0,
        reload_progress: Some(0.2),
        laser_recharging: false,
    });
    assert!(!bot.intent(&o).weapons.laser);
}

#[test]
fn raid_prefers_unguarded_pads_and_respects_planetary_doctrines() {
    use scenario_spacewars::surface_sortie::PlanetaryDoctrine;

    // 1. Target priority prefers a farther UNGUARDED pre-launch pad over a
    //    closer flak-guarded pre-launch pad so fast raiders cash in on naked
    //    rushers before trading hull with flak.
    let (_bot, mut o, guarded_planet) = base_planetary_raid_fixture();
    let mut unguarded = o.launch_sites[0];
    let guarded = o.launch_sites.iter_mut().find(|s| s.hostile).unwrap();
    guarded.foundry_anchored = true;
    guarded.pre_launch = true;
    guarded.turret = Some(MissionDefenseTarget {
        position: guarded.foundry_position,
        velocity: guarded.foundry_velocity,
        health_fraction: 1.0,
        armed: true,
        visible: true,
    });
    let guarded_pos = guarded.foundry_position;
    let guarded_up = guarded.pad_up;
    unguarded.owner = PlayerId::PLAYER_3;
    unguarded.planet = if guarded_planet == 0 { 1 } else { 0 };
    unguarded.hostile = true;
    unguarded.pre_launch = true;
    unguarded.foundry_anchored = true;
    unguarded.turret = None;
    unguarded.canopy = None;
    unguarded.foundry_position = guarded_pos + guarded_up * 400.0;
    o.launch_sites.push(unguarded);

    let (chosen, aim) =
        raid_target(&o, PlanetaryDoctrine::Balanced).expect("should select a raid target");
    assert_eq!(chosen.owner, PlayerId::PLAYER_3);
    assert_eq!(aim.kind, RaidTargetKind::Foundry);

    // 2. Against a flak-guarded pad while an unclaimed neutral planet exists:
    //    - Rusher dives in anyway and stays in the fight down to 50% hull.
    //    - Fortifier skips the flak raid in favor of expansion/colonization.
    let mut flak_only = o.clone();
    flak_only
        .launch_sites
        .retain(|s| !s.hostile || s.planet == guarded_planet);
    if let Some(neutral) = flak_only
        .planets
        .iter_mut()
        .find(|p| p.index != guarded_planet)
        && let Some(claim) = neutral.claim.as_mut()
    {
        claim.owner = None;
        claim.opposition.ground_units = 0;
    }

    assert!(
        raid_target(&flak_only, PlanetaryDoctrine::Fortifier).is_none(),
        "Fortifier should skip flak-guarded raids while unclaimed neutral planets exist"
    );
    // Balanced still engages nearby armed flak, but prefers claiming a closer
    // unclaimed neutral planet over flying across the solar system into
    // distant (> 350 m) armed flak.
    let mut distant_flak = flak_only.clone();
    if let Some(neutral) = distant_flak
        .planets
        .iter()
        .find(|p| p.claim.as_ref().is_some_and(|c| c.owner.is_none()))
        .cloned()
        && let Some(site) = distant_flak.launch_sites.iter_mut().find(|s| s.hostile)
    {
        distant_flak
            .local
            .combat
            .recovery
            .flight
            .pilot
            .ship
            .position = neutral.motion.position + Vec2::new(0.0, neutral.radius + 90.0);
        site.foundry_position = neutral.motion.position + Vec2::new(650.0, 0.0);
    }
    assert!(
        raid_target(&distant_flak, PlanetaryDoctrine::Balanced).is_none(),
        "Balanced should claim a closer unclaimed neutral planet before crossing the solar system into distant flak"
    );
    assert!(
        raid_target(&distant_flak, PlanetaryDoctrine::Rusher).is_some(),
        "Rusher should still dive across the system to press a flak-guarded homeworld raid"
    );
    let (mut rusher, mut ro, _) = base_planetary_raid_fixture();
    rusher.configure_planetary_doctrine(PlanetaryDoctrine::Rusher);
    let rsite = ro.launch_sites.iter_mut().find(|s| s.hostile).unwrap();
    rsite.foundry_anchored = true;
    rsite.turret = Some(MissionDefenseTarget {
        position: rsite.foundry_position,
        velocity: rsite.foundry_velocity,
        health_fraction: 1.0,
        armed: true,
        visible: true,
    });
    let _ = rusher.intent(&ro);
    assert_eq!(rusher.telemetry.goal, MissionGoal::Raid);
    // At 60% hull (below Balanced's 65% floor, above Rusher's 50% floor),
    // Rusher stays committed to the flak duel.
    ro.local.combat.recovery.flight.pilot.tick += 1;
    ro.local.combat.recovery.flight.pilot.ship_health = 60.0;
    let _ = rusher.intent(&ro);
    assert_eq!(
        rusher.telemetry.goal,
        MissionGoal::Raid,
        "Rusher should press flak raids down to 50% hull"
    );
    // Below 50% hull, Rusher still breaks off honestly.
    ro.local.combat.recovery.flight.pilot.tick += 1;
    ro.local.combat.recovery.flight.pilot.ship_health = 45.0;
    let _ = rusher.intent(&ro);
    assert!(rusher.telemetry.raid.is_none());
}

#[test]
fn raid_escalates_per_site_cooldown_and_pivots_to_planet_capture() {
    use scenario_spacewars::surface_sortie::PlanetaryDoctrine;

    let (mut bot, mut o, target_planet) = base_planetary_raid_fixture();
    bot.configure_planetary_doctrine(PlanetaryDoctrine::Rusher);
    let site_a_owner = {
        let site = o.launch_sites.iter_mut().find(|s| s.hostile).unwrap();
        site.foundry_anchored = true;
        site.foundry_visible = true;
        site.turret = None;
        site.canopy = None;
        site.owner
    };
    // Ensure an unclaimed neutral planet exists so the pilot has an open
    // capture objective to pivot into once its opening raid finishes.
    if let Some(neutral) = o.planets.iter_mut().find(|p| p.index != target_planet)
        && let Some(claim) = neutral.claim.as_mut()
    {
        claim.owner = None;
        claim.opposition.pilots = 0;
        claim.opposition.ground_units = 0;
    }

    // 1. Opening raid starts immediately and engages Site A.
    let _ = bot.intent(&o);
    assert_eq!(bot.telemetry.goal, MissionGoal::Raid);
    assert_eq!(bot.telemetry.raid.unwrap().target_owner, site_a_owner);

    // 2. When Site A's raid budget elapses, Site A enters a 95 s per-site
    //    cooldown while another rival (Site B) remains raidable after the
    //    15 s clean breather.
    let end_tick = o.local.combat.recovery.flight.pilot.tick + RAID_TICKS;
    o.local.combat.recovery.flight.pilot.tick = end_tick;
    let _ = bot.intent(&o);
    assert!(bot.telemetry.raid.is_none());
    assert_eq!(bot.raid_site_attempts[site_a_owner.index()], 1);
    assert_eq!(
        bot.raid_site_next_tick[site_a_owner.index()],
        end_tick + SITE_RAID_COOLDOWN_1
    );

    // 3. 30 s later (past the 15 s global breather, still inside Site A's 95 s
    //    per-site cooldown), Rusher does NOT loop back onto Site A — it pivots
    //    into planet capture instead.
    o.local.combat.recovery.flight.pilot.tick = end_tick + 30 * 60;
    let _ = bot.intent(&o);
    assert_ne!(
        bot.telemetry.goal,
        MissionGoal::Raid,
        "Rusher must pivot into planet capture instead of re-raiding Site A during its 95 s per-site cooldown"
    );

    // 4. Adding a fresh unguarded Rival B lets the healthy Rusher sweep Site B
    //    immediately while Site A remains on per-site cooldown.
    let mut site_b = *o.launch_sites.iter().find(|s| s.hostile).unwrap();
    site_b.owner = PlayerId::PLAYER_3;
    site_b.planet = if target_planet == 0 { 1 } else { 0 };
    o.launch_sites.push(site_b);
    bot.telemetry.target = None;
    o.local.combat.recovery.flight.pilot.tick = end_tick + 30 * 60 + 1;
    let _ = bot.intent(&o);
    assert_eq!(bot.telemetry.goal, MissionGoal::Raid);
    assert_eq!(
        bot.telemetry.raid.unwrap().target_owner,
        PlayerId::PLAYER_3,
        "healthy Rusher should still sweep a different unguarded rival while Site A cools down"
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

#[test]
fn grounded_pre_launch_worker_does_not_preempt_raid_into_hunt() {
    use scenario_spacewars::surface_sortie::combat::CombatTarget;

    let (mut bot, mut o, _) = base_planetary_raid_fixture();
    let (site_owner, pad_up, hearth, hearth_vel) = {
        let site = o.launch_sites.iter_mut().find(|s| s.hostile).unwrap();
        site.pre_launch = true;
        site.foundry_anchored = true;
        site.foundry_visible = true;
        site.turret = None;
        site.canopy = None;
        (
            site.owner,
            site.pad_up,
            site.foundry_position,
            site.foundry_velocity,
        )
    };
    // 1. Grounded rival spaceling working on foot beside its pre-launch
    //    foundry (`ship_form: None`, distance ~104 m < 400 m) stays on Raid.
    o.local.combat.target = Some(CombatTarget {
        owner: site_owner,
        health: 100.0,
        health_fraction: 1.0,
        ship_form: None,
        tank: None,
        visible: true,
        ground_occluded: false,
        motion: PilotMotion {
            position: hearth,
            velocity: hearth_vel,
            angle: 0.0,
            spin: 0.0,
        },
    });

    let _ = bot.intent(&o);
    assert_eq!(
        bot.telemetry.goal,
        MissionGoal::Raid,
        "orbital raider must stay on Raid instead of chasing a grounded pre-launch worker with Hunt"
    );
    assert!(
        bot.telemetry.pursuit.is_none(),
        "grounded pre-launch worker must not trigger orbital Hunt pursuit"
    );

    // 2. An airborne ascending pilot (`ship_form: None`, 51 m above the
    //    foundry) is NOT treated as a grounded surface worker even if
    //    `pre_launch` were still true, so orbital pursuit engages cleanly.
    let mut ascent_bot = MaterialMissionPilot::with_policy(
        BrainReset {
            actor: o.local.combat.recovery.flight.pilot.owner,
            episode_seed: 42,
        },
        MissionPolicy::Legacy,
    );
    let mut ascent_o = o.clone();
    ascent_o
        .local
        .combat
        .target
        .as_mut()
        .unwrap()
        .motion
        .position = hearth + pad_up * 51.0;
    let _ = ascent_bot.intent(&ascent_o);
    assert!(
        ascent_bot.telemetry.pursuit.is_some()
            && matches!(
                ascent_bot.telemetry.goal,
                MissionGoal::Hunt | MissionGoal::Watch
            ),
        "airborne ascending pilot (51 m above pad) must trigger orbital pursuit: goal={:?}, pursuit={:?}",
        ascent_bot.telemetry.goal,
        ascent_bot.telemetry.pursuit
    );

    // 3. Clearing `pre_launch` on powered ascent (while `ship_form` is still
    //    `None`) also allows orbital pursuit immediately.
    o.local.combat.recovery.flight.pilot.tick += 1;
    o.launch_sites
        .iter_mut()
        .find(|s| s.hostile && s.owner == site_owner)
        .unwrap()
        .pre_launch = false;
    let _ = bot.intent(&o);
    assert!(
        bot.telemetry.pursuit.is_some()
            && matches!(bot.telemetry.goal, MissionGoal::Hunt | MissionGoal::Watch),
        "clearing pre_launch during powered ascent must resume orbital pursuit even while ship_form is None: goal={:?}, pursuit={:?}",
        bot.telemetry.goal,
        bot.telemetry.pursuit
    );
}

#[test]
fn foundry_raid_aims_beside_hearth_footing_and_alternates_sides() {
    // 1. Unit geometry: footing aim clears the 0.85 m hearth half-width and
    //    alternates open quarry side (-pad_right) then opposite side (+pad_right).
    let up = Vec2::Y;
    let hearth = Vec2::new(10.0, 20.0);
    let a0 = foundry_footing_aim(hearth, up, 0);
    let a1 = foundry_footing_aim(hearth, up, 1);
    let a2 = foundry_footing_aim(hearth, up, 2);
    assert!(a0.x < hearth.x - 0.85 && a0.y < hearth.y);
    assert!(a1.x > hearth.x + 0.85 && a1.y < hearth.y);
    assert!(a2.x < a0.x);

    // 2. Live `MaterialMissionPilot` raid against an exposed anchored
    //    FieldFoundry steers off-center toward `-pad_right` on shot 0,
    //    publishes the same footing target to C3 `ShipOrders`, and flips
    //    toward `+pad_right` after firing its first confirmed foundry shot.
    let (mut bot, mut o, _) = base_planetary_raid_fixture();
    let (pad_up, hearth, hearth_vel) = {
        let site = o.launch_sites.iter_mut().find(|s| s.hostile).unwrap();
        site.foundry_anchored = true;
        site.foundry_visible = true;
        site.turret = None;
        site.canopy = None;
        (site.pad_up, site.foundry_position, site.foundry_velocity)
    };
    {
        let p = &mut o.local.combat.recovery.flight.pilot;
        p.ship.position = hearth + pad_up * CANOPY_POST_RANGE;
        p.ship.velocity = hearth_vel;
        let straight_down = (-pad_up).normalized();
        p.ship.angle = libm::atan2f(-straight_down.x, straight_down.y);
        p.ship.spin = 0.0;
    }
    o.local.combat.cannon_ready = true;
    o.local.combat.laser_available = true;

    let shot0 = bot.intent(&o);
    assert_eq!(bot.telemetry.goal, MissionGoal::Raid);
    assert_eq!(bot.telemetry.raid.unwrap().phase, RaidTargetKind::Foundry);
    assert!(shot0.weapons.cannon && !shot0.weapons.laser);
    assert_eq!(bot.telemetry.raid.unwrap().foundry_shots, 1);
    let orders0 = bot
        .ship_orders()
        .and_then(|so| so.fire_target)
        .expect("C3 ship orders fire target on shot 0");
    assert!(
        orders0
            .position
            .distance_to(foundry_footing_aim(hearth, pad_up, 0))
            < 1e-4,
        "C3 ShipOrders must share shot 0 foundry footing target"
    );
    let turn0 = shot0.flight.controls.horizontal;
    assert!(
        turn0.abs() > 1e-4,
        "shot 0 should steer off dead-center hearth toward the exposed bedrock footing"
    );

    o.local.combat.recovery.flight.pilot.tick += 1;
    let shot1 = bot.intent(&o);
    let orders1 = bot
        .ship_orders()
        .and_then(|so| so.fire_target)
        .expect("C3 ship orders fire target on shot 1");
    assert!(
        orders1
            .position
            .distance_to(foundry_footing_aim(hearth, pad_up, 1))
            < 1e-4,
        "C3 ShipOrders must share shot 1 alternating footing target"
    );
    let turn1 = shot1.flight.controls.horizontal;
    assert!(
        turn0 * turn1 < 0.0,
        "shot 1 should alternate to the opposite bedrock footing side: turn0={turn0}, turn1={turn1}"
    );
}

#[test]
fn friendly_fire_suppression_does_not_advance_foundry_footing_sequence() {
    use scenario_spacewars::surface_sortie::mission::MissionOpponent;

    let (mut bot, mut o, _) = base_planetary_raid_fixture();
    let (pad_up, hearth, hearth_vel) = {
        let site = o.launch_sites.iter_mut().find(|s| s.hostile).unwrap();
        site.foundry_anchored = true;
        site.foundry_visible = true;
        site.turret = None;
        site.canopy = None;
        (site.pad_up, site.foundry_position, site.foundry_velocity)
    };
    let ship_pos = hearth + pad_up * CANOPY_POST_RANGE;
    {
        let p = &mut o.local.combat.recovery.flight.pilot;
        p.ship.position = ship_pos;
        p.ship.velocity = hearth_vel;
        let straight_down = (-pad_up).normalized();
        p.ship.angle = libm::atan2f(-straight_down.x, straight_down.y);
        p.ship.spin = 0.0;
    }
    o.local.combat.cannon_ready = true;
    o.local.combat.laser_available = true;
    // Place an allied ship directly in the muzzle corridor halfway down to the hearth.
    o.allies.push(MissionOpponent {
        owner: PlayerId::PLAYER_3,
        motion: PilotMotion {
            position: hearth + pad_up * (CANOPY_POST_RANGE * 0.5),
            velocity: hearth_vel,
            angle: 0.0,
            spin: 0.0,
        },
        tank: None,
    });

    for _ in 0..3 {
        let suppressed = bot.intent(&o);
        assert!(
            !suppressed.weapons.cannon,
            "friendly-fire guard must hold cannon fire while an ally crosses the corridor"
        );
        let raid = bot.telemetry.raid.expect("active raid");
        assert_eq!(raid.cannon_shots, 0);
        assert_eq!(raid.foundry_shots, 0);
        let fire_pos = bot
            .ship_orders()
            .and_then(|so| so.fire_target)
            .expect("ship orders fire target")
            .position;
        assert!(
            fire_pos.distance_to(foundry_footing_aim(hearth, pad_up, 0)) < 1e-4,
            "suppressed shots must keep footing aim locked on shot 0"
        );
        o.local.combat.recovery.flight.pilot.tick += 1;
    }

    // Once the ally clears the corridor, shot 0 fires cleanly and advances foundry_shots to 1.
    o.allies.clear();
    let fired = bot.intent(&o);
    assert!(fired.weapons.cannon);
    let raid = bot.telemetry.raid.expect("active raid");
    assert_eq!(raid.cannon_shots, 1);
    assert_eq!(raid.foundry_shots, 1);
}

#[test]
fn multi_seat_airborne_attacker_outranks_grounded_pre_launch_worker() {
    use crate::multi_seat::MultiSeatView;
    use scenario_spacewars::{
        SideId,
        surface_sortie::{
            combat::CombatTarget,
            mission::{MissionMatchContext, MissionOpponent, SeatMatchContext},
        },
    };

    let (mut bot, mut o, _) = base_planetary_raid_fixture();
    let (worker_owner, pad_up, hearth, hearth_vel) = {
        let site = o.launch_sites.iter_mut().find(|s| s.hostile).unwrap();
        site.pre_launch = true;
        site.foundry_anchored = true;
        site.foundry_visible = true;
        site.turret = None;
        site.canopy = None;
        (
            site.owner,
            site.pad_up,
            site.foundry_position,
            site.foundry_velocity,
        )
    };
    let my_owner = o.local.combat.recovery.flight.pilot.owner;
    let ship_pos = hearth + pad_up * CANOPY_POST_RANGE;
    let attacker_owner = PlayerId::PLAYER_3;
    let attacker_pos = ship_pos + Vec2::new(pad_up.y, -pad_up.x) * 95.0;
    {
        let p = &mut o.local.combat.recovery.flight.pilot;
        p.ship.position = ship_pos;
        p.ship.velocity = hearth_vel;
        o.local.combat.weapons.last_hit_taken_tick = Some(p.tick.saturating_sub(5));
    }
    o.match_context = Some(MissionMatchContext {
        remaining_seconds: None,
        owned_planets: [1, 1],
        pilots_alive: [true, true],
        pilot_health: [100.0, 100.0],
        finished: false,
        seats: Some(vec![
            SeatMatchContext {
                owner: worker_owner,
                side: SideId::SIDE_1,
                alive: true,
                health: 100.0,
                owned_planets: 1,
            },
            SeatMatchContext {
                owner: my_owner,
                side: SideId::SIDE_2,
                alive: true,
                health: 100.0,
                owned_planets: 1,
            },
            SeatMatchContext {
                owner: attacker_owner,
                side: SideId::SIDE_3,
                alive: true,
                health: 100.0,
                owned_planets: 1,
            },
        ]),
    });
    let worker_motion = PilotMotion {
        position: hearth,
        velocity: hearth_vel,
        angle: 0.0,
        spin: 0.0,
    };
    let attacker_motion = PilotMotion {
        position: attacker_pos,
        velocity: hearth_vel,
        angle: 0.0,
        spin: 0.0,
    };
    o.opponents = vec![
        MissionOpponent {
            owner: worker_owner,
            motion: worker_motion,
            tank: None,
        },
        MissionOpponent {
            owner: attacker_owner,
            motion: attacker_motion,
            tank: None,
        },
    ];
    o.local.combat.targets = vec![
        CombatTarget {
            owner: worker_owner,
            health: 100.0,
            health_fraction: 1.0,
            ship_form: None,
            tank: None,
            visible: true,
            ground_occluded: false,
            motion: worker_motion,
        },
        CombatTarget {
            owner: attacker_owner,
            health: 100.0,
            health_fraction: 1.0,
            ship_form: Some(ShipForm::Ship),
            tank: None,
            visible: true,
            ground_occluded: false,
            motion: attacker_motion,
        },
    ];

    let mut view = MultiSeatView::default();
    let projected = view.project(&o, None, false);
    assert_eq!(
        projected.opponent.map(|op| op.owner),
        Some(attacker_owner),
        "nearby attacking airborne starship must outrank a grounded pre-launch worker"
    );

    let _ = bot.intent(&projected);
    assert!(
        bot.telemetry.pursuit.is_some()
            && matches!(bot.telemetry.goal, MissionGoal::Hunt | MissionGoal::Watch),
        "orbital bot under fire from an airborne attacker must engage pursuit rather than ignoring it behind a grounded worker: goal={:?}, pursuit={:?}",
        bot.telemetry.goal,
        bot.telemetry.pursuit
    );
}

#[test]
fn live_exposed_foundry_raid_clears_ascent_pre_launch_and_unbolts_hearth() {
    // Full live physics E2E: Seat 1 anchors its FieldFoundry on Planet 2 and
    // pauses (unfortified, exposed hearth). Seat 0 builds, lifts off under
    // real powered ascent (verifying `pre_launch` clears while ascending!),
    // flies interplanetary, and drops real ship cannon shells onto Seat 1's
    // exposed bedrock footing until the hearth anchor releases cleanly.
    let mut state = SurfaceSortieScenario::init_material_match(42);
    state.enable_seeded_atmospheres(42);
    state.enable_seeded_planet_water(42);
    assert!(state.enable_planetary_start());

    let mut launcher0 = state
        .foundry_controller_for_with_doctrine(0, PlanetaryDoctrine::Rusher)
        .expect("seat 0 foundry launcher");
    let mut launcher1 = state
        .foundry_controller_for_with_doctrine(1, PlanetaryDoctrine::Balanced)
        .expect("seat 1 foundry launcher");
    let mut orbital_bot0 = MaterialMissionPilot::with_policy(
        BrainReset {
            actor: PlayerId::PLAYER_1,
            episode_seed: 42,
        },
        MissionPolicy::Legacy,
    );

    let mut seat1_parked = false;
    let mut seat0_in_orbit = false;
    let mut saw_ascent_clears_pre_launch = false;
    let mut saw_foundry_unbolted = false;
    let mut raid_shots = 0u32;

    for _tick in 0..32_000_u32 {
        let mut actions = Vec::new();
        if !seat1_parked
            && state
                .heavy_launch(1)
                .is_some_and(|o| o.foundry.is_some_and(|f| f.anchored) && o.sills[1].is_some())
            && state.spaceling_snapshot(1).is_some_and(|s| s.grounded())
        {
            seat1_parked = true;
        }
        if !seat1_parked && let Some(a1) = state.foundry_actions(&mut launcher1) {
            actions.extend(a1);
        }
        if !seat0_in_orbit {
            if let Some(a0) = state.foundry_actions(&mut launcher0) {
                actions.extend(a0);
            }
        } else {
            let o0 = state.mission_observation(0, orbital_bot0.site_request());
            let intent = orbital_bot0.intent(&o0);
            if let Some(raid) = orbital_bot0.telemetry().raid {
                raid_shots = raid_shots.max(raid.foundry_shots);
            }
            actions.extend(intent.encode(PlayerId::PLAYER_1));
        }

        SurfaceSortieScenario::step(&mut state, &actions, DT);

        if !seat0_in_orbit
            && state
                .heavy_launch(0)
                .is_some_and(|obs| obs.airborne && !obs.boarded)
        {
            let site0 = state
                .mission_observation(1, None)
                .launch_sites
                .into_iter()
                .find(|s| s.hostile && s.owner == PlayerId::PLAYER_1)
                .expect("seat 0 site visible during powered ascent");
            assert!(
                !site0.pre_launch,
                "ascending scratch rocket must clear pre_launch immediately on liftoff"
            );
            saw_ascent_clears_pre_launch = true;
        }
        if !seat0_in_orbit && state.heavy_launch(0).is_some_and(|obs| obs.boarded) {
            seat0_in_orbit = true;
        }
        if seat0_in_orbit
            && state
                .heavy_launch(1)
                .and_then(|o| o.foundry)
                .is_some_and(|f| !f.anchored)
        {
            saw_foundry_unbolted = true;
            break;
        }
    }

    assert!(
        saw_ascent_clears_pre_launch,
        "test must observe powered ascent clearing pre_launch"
    );
    assert!(
        seat0_in_orbit,
        "seat 0 must launch its scratch starship into orbit"
    );
    assert!(
        saw_foundry_unbolted && raid_shots > 0 && raid_shots <= 8,
        "live exposed-foundry raid must crater bedrock and unbolt seat 1 hearth cleanly (unbolted={saw_foundry_unbolted}, foundry_shots={raid_shots}, outcome={:?}, p0_loc={:?}, p1_loc={:?}, goal={:?}, reason={:?}, events={:?})",
        state.match_outcome(),
        state.location(0),
        state.location(1),
        orbital_bot0.telemetry().goal,
        orbital_bot0.telemetry().reason,
        orbital_bot0.telemetry().events
    );
}
