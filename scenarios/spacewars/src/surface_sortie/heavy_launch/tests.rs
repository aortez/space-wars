use super::*;
use engine_terrain::{Brush, EditMode, TerrainEdit};

fn step(state: &mut SurfaceSortieState, action: SurfaceSortieAction, tool: bool, fire: bool) {
    let actions = action.with_launch(PlayerId::PLAYER_1, tool, fire);
    SurfaceSortieScenario::step(state, &actions, STEP);
}

#[test]
fn canonical_crew_launcher_escapes_rotating_planet_carrying_armored_spaceling() {
    let mut state =
        SurfaceSortieScenario::init_crewed_escape_trial(42).expect("crewed escape pad initializes");
    let start_obs = state.heavy_launch(0).expect("heavy launch observation");
    assert!(
        !start_obs.exhaust_clear,
        "staged off-pit booster should have blocked exhaust"
    );
    assert!(!start_obs.sled_locked);
    assert!(!start_obs.mounted);
    assert!(!start_obs.harnessed);
    assert_eq!(start_obs.feedstock_count, 2);

    // Verify the pilot has real unmodified 250.7 kg armored suit mass.
    let pilot_mass = state
        .world
        .physics
        .world
        .body_mass(state.pilots[0].body().unwrap().body())
        .unwrap();
    assert!(
        (pilot_mass - 0.2507).abs() < 0.002,
        "expected canonical ~250.7 kg armored spaceling, got {pilot_mass:.4} t"
    );

    let mut launcher = state
        .crew_launch_controller()
        .expect("crew launcher initializes");
    assert_eq!(launcher.stage(), CrewLaunchStage::ApproachSled);

    let mut reached_burnout = false;
    let mut burnout_obs = start_obs;
    for _ in 0..4200 {
        let actions = state
            .crew_launcher_actions(&mut launcher)
            .expect("crew launcher actions");
        SurfaceSortieScenario::step(&mut state, &actions, STEP);
        assert_ne!(
            launcher.stage(),
            CrewLaunchStage::Stopped,
            "CrewLauncher halted unexpectedly on rotating 60 m planet"
        );
        if launcher.stage() == CrewLaunchStage::Launched {
            burnout_obs = state.heavy_launch(0).unwrap();
            reached_burnout = true;
            break;
        }
    }
    assert!(reached_burnout, "expected autonomous crewed burnout");
    assert!(burnout_obs.sled_locked);
    assert!(burnout_obs.mounted);
    assert!(burnout_obs.harnessed);
    assert!(burnout_obs.airborne);
    assert_eq!(burnout_obs.feedstock_count, 0);
    assert_eq!(burnout_obs.tank.fuel, 0.0);
    assert!(
        burnout_obs.escaped
            && burnout_obs.specific_energy > 0.0
            && burnout_obs.speed > burnout_obs.escape_speed,
        "expected crewed hyperbolic planetary escape at burnout: h={:.2} m, v={:.2} m/s, v_esc={:.2} m/s, E={:.1} J/kg",
        burnout_obs.height,
        burnout_obs.speed,
        burnout_obs.escape_speed,
        burnout_obs.specific_energy
    );

    // Coast for 3.0 s after burnout with zero input and verify the harnessed
    // 250.7 kg spaceling rides cleanly away into hyperbolic deep space.
    for _ in 0..180 {
        SurfaceSortieScenario::step(&mut state, &[], STEP);
    }
    let coast_obs = state.heavy_launch(0).unwrap();
    let pilot_pos = state.spaceling_snapshot(0).unwrap().motion.position;
    let pilot_height = pilot_pos.distance_to(state.world.planets[0].position) - SURFACE_RADIUS;
    assert!(
        coast_obs.harnessed,
        "pilot remains strapped in during coast"
    );
    assert!(
        coast_obs.escaped && coast_obs.height > burnout_obs.height + 60.0,
        "expected continued hyperbolic climb: burnout={:.1} m, coast={:.1} m, E={:.1}",
        burnout_obs.height,
        coast_obs.height,
        coast_obs.specific_energy
    );
    assert!(
        pilot_height > 120.0,
        "armored 250.7 kg spaceling itself should be > 120 m above planet surface, got {pilot_height:.1} m"
    );
}

#[test]
fn crewed_single_block_flies_suborbital_and_midflight_harness_bailout_cuts_thrust() {
    let mut state =
        SurfaceSortieScenario::init_crewed_escape_trial(42).expect("crewed escape pad initializes");
    // Remove one of the two 75 kg blocks so CrewLauncher fuels only 1 block
    // (75 kg, 1.50 s burn) -> crewed suborbital arc, then verify bailout.
    let second = state
        .world
        .terrain
        .heavy_launch
        .as_mut()
        .unwrap()
        .feedstock
        .pop()
        .unwrap();
    state.world.physics.world.remove_entity(second.body.entity);
    state.world.terrain.wood.remove(&second.body.entity);

    let mut launcher = state.crew_launch_controller().unwrap();
    for _ in 0..3600 {
        let actions = state.crew_launcher_actions(&mut launcher).unwrap();
        SurfaceSortieScenario::step(&mut state, &actions, STEP);
        assert_ne!(launcher.stage(), CrewLaunchStage::Stopped);
        if launcher.stage() == CrewLaunchStage::Launched {
            break;
        }
    }
    assert_eq!(launcher.stage(), CrewLaunchStage::Launched);
    let burnout = state.heavy_launch(0).unwrap();
    assert!(burnout.airborne && burnout.harnessed);
    assert!(
        !burnout.escaped && burnout.specific_energy < 0.0,
        "1 block (75 kg) should stay suborbital, got E={:.1}",
        burnout.specific_energy
    );
    for _ in 0..240 {
        SurfaceSortieScenario::step(&mut state, &[], STEP);
    }
    let coast = state.heavy_launch(0).unwrap();
    assert!(
        coast.apogee > 25.0 && !coast.escaped,
        "1-block crewed flight should reach > 25 m suborbital apogee, got {:.1} m",
        coast.apogee
    );

    // Now test mid-burn harness bailout with fresh 2-block launch.
    let mut bail = SurfaceSortieScenario::init_crewed_escape_trial(42).unwrap();
    let mut auto = bail.crew_launch_controller().unwrap();
    // Run autonomously until 0.6 s after liftoff (mid-burn).
    let mut air_ticks = 0;
    for _ in 0..4200 {
        let actions = bail.crew_launcher_actions(&mut auto).unwrap();
        SurfaceSortieScenario::step(&mut bail, &actions, STEP);
        if bail.heavy_launch(0).unwrap().airborne {
            air_ticks += 1;
            if air_ticks >= 36 {
                break;
            }
        }
    }
    let before_bail = bail.heavy_launch(0).unwrap();
    assert!(before_bail.airborne && before_bail.burning && before_bail.harnessed);
    assert!(before_bail.tank.fuel > 0.10);

    // Tap S / D-pad Down (brake_held) to unlatch harness mid-burn.
    step(
        &mut bail,
        SurfaceSortieAction {
            brake_held: true,
            ..Default::default()
        },
        false,
        true,
    );
    let after_bail = bail.heavy_launch(0).unwrap();
    assert!(
        !after_bail.harnessed,
        "S / Down should unlatch crew harness"
    );
    assert!(
        !after_bail.burning,
        "dead-man switch must cut thrust immediately on harness unlatch"
    );
    let preserved = after_bail.tank.fuel;
    // Holding fire afterwards spends zero remaining propellant.
    for _ in 0..10 {
        step(&mut bail, SurfaceSortieAction::default(), false, true);
    }
    assert_eq!(bail.heavy_launch(0).unwrap().tank.fuel, preserved);
}

#[test]
fn crewed_gimbal_steering_and_cratered_pad_halt_work_honestly() {
    // Run autonomously until right at harness lock (just before ignition), then
    // fork the live state to verify +1 vs -1 manual gimbal steering AND pad
    // cratering safety.
    let mut base = SurfaceSortieScenario::init_crewed_escape_trial(42).unwrap();
    let mut launcher = base.crew_launch_controller().unwrap();
    for _ in 0..4000 {
        if base.heavy_launch(0).unwrap().ready {
            break;
        }
        let actions = base.crew_launcher_actions(&mut launcher).unwrap();
        SurfaceSortieScenario::step(&mut base, &actions, STEP);
        assert_ne!(launcher.stage(), CrewLaunchStage::Stopped);
    }
    assert!(base.heavy_launch(0).unwrap().ready);

    // 1. Fork left (-1.0) vs right (+1.0) manual gimbal steering for 1.0 s.
    let mut left_run = base.clone();
    let mut right_run = base.clone();
    for _ in 0..60 {
        step(
            &mut left_run,
            SurfaceSortieAction {
                horizontal: -1.0,
                ..Default::default()
            },
            false,
            true,
        );
        step(
            &mut right_run,
            SurfaceSortieAction {
                horizontal: 1.0,
                ..Default::default()
            },
            false,
            true,
        );
    }
    let a0 = base.heavy_launch(0).unwrap().booster_angle;
    let a_left = left_run.heavy_launch(0).unwrap().booster_angle - a0;
    let a_right = right_run.heavy_launch(0).unwrap().booster_angle - a0;
    assert!(
        a_left > 0.15 && a_right < -0.15,
        "manual A/D gimbal steering should pitch opposite ways: left={a_left:+.3}, right={a_right:+.3}"
    );

    // 2. Crater the rock bank beneath LEFT_SILL -> disarms pad without spending
    //    propellant and halts CrewLauncher cleanly in Stopped.
    let mut cratered = base;
    let fuel_before = cratered.heavy_launch(0).unwrap().tank.fuel;
    let sill_pin = cratered.heavy_launch(0).unwrap().sills[0].unwrap();
    let frame = cratered.planet_motion(0);
    let local = (sill_pin - frame.position).rotate_radians(-frame.angle);
    let cell = cratered
        .world
        .terrain
        .planets
        .get(&0)
        .unwrap()
        .field
        .local_to_cell(local)
        .unwrap();
    cratered
        .world
        .queue_planet_edit(
            0,
            TerrainEdit {
                brush: Brush::Circle {
                    center: cell,
                    radius: 2,
                },
                mode: EditMode::Remove,
            },
        )
        .unwrap();
    for _ in 0..10 {
        SurfaceSortieScenario::step(&mut cratered, &[], STEP);
    }
    let obs = cratered.heavy_launch(0).unwrap();
    assert!(!obs.ready, "cratered sill must disarm heavy pad");
    step(&mut cratered, SurfaceSortieAction::default(), false, true);
    assert_eq!(cratered.heavy_launch(0).unwrap().tank.fuel, fuel_before);
    let resumed = cratered.crew_launch_controller().unwrap();
    assert_eq!(resumed.stage(), CrewLaunchStage::Stopped);
}
