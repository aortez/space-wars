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
        .heavy_launch_mut(0)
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

#[test]
fn autonomous_orbital_rendezvous_separates_performs_eva_boards_starship_and_flies_away() {
    let mut state = SurfaceSortieScenario::init_crewed_rendezvous_trial(42)
        .expect("orbital rendezvous pad initializes");
    assert!(state.is_crewed_rendezvous_trial());
    assert!(!state.world.ships[0].dead);
    assert_eq!(state.location(0), PilotLocation::OnFoot);

    let start = state.heavy_launch(0).expect("heavy launch observation");
    assert!(start.orbital_target);
    assert!(!start.boarded);
    let planet_center = state.world.planets[0].position;
    let ship0 = start.target_ship.expect("orbiting starship present");
    let start_orbit_r = ship0.distance_to(planet_center);
    assert!(
        (start_orbit_r - RENDEZVOUS_ORBIT_RADIUS).abs() < 1.0,
        "expected circular orbit at r={RENDEZVOUS_ORBIT_RADIUS}, got {start_orbit_r:.2}"
    );

    let mut launcher = state
        .rendezvous_controller()
        .expect("rendezvous controller initializes");
    assert!(matches!(launcher.stage(), RendezvousStage::Assemble(_)));

    let mut saw_wait = false;
    let mut saw_turn = false;
    let mut saw_coast = false;
    let mut saw_separate = false;
    let mut saw_eva = false;
    let mut saw_board = false;
    let mut saw_aboard = false;
    let mut energy_before_eva = 1.0_f32;
    let mut energy_at_board = 1.0_f32;
    let mut wait_start_tick = 0_u64;
    let mut liftoff_tick = 0_u64;
    let mut sep_info = String::new();
    let mut min_eva_dist = f32::INFINITY;
    let mut min_eva_rel_speed = f32::INFINITY;

    for _ in 0..8500 {
        let prev = launcher.stage();
        let actions = state
            .rendezvous_launcher_actions(&mut launcher)
            .expect("rendezvous actions");
        let stage = launcher.stage();
        if stage != prev {
            match stage {
                RendezvousStage::WaitWindow => {
                    saw_wait = true;
                    wait_start_tick = state.tick();
                }
                RendezvousStage::GravityTurn => {
                    saw_turn = true;
                    liftoff_tick = state.tick();
                }
                RendezvousStage::Coast => saw_coast = true,
                RendezvousStage::Separate => {
                    saw_separate = true;
                    if let Some(snap) = state.spaceling_snapshot(0) {
                        energy_before_eva = snap.energy;
                        let obs = state.heavy_launch(0).unwrap();
                        let rel = snap.motion.position - planet_center;
                        let r = rel.length();
                        let up = rel / r;
                        let tang = Vec2::new(up.y, -up.x);
                        let vr = snap.motion.linear_velocity.dot(up);
                        let vt = snap.motion.linear_velocity.dot(tang);
                        let ship_p = obs.target_ship.unwrap() - planet_center;
                        let phase_ccw =
                            libm::atan2f(rel.x * ship_p.y - rel.y * ship_p.x, rel.dot(ship_p));
                        sep_info = format!(
                            "sep@tick={} r={r:.1} vr={vr:.1} vt={vt:.1} phase_ccw={phase_ccw:+.2} dist={:.1} rel_v={:.1} fuel={:.3}",
                            state.tick(),
                            obs.target_distance,
                            obs.target_rel_speed,
                            obs.tank.fuel
                        );
                    }
                }
                RendezvousStage::EvaApproach => {
                    saw_eva = true;
                    assert_eq!(
                        SurfaceSortieScenario::camera_target(&state, 0, false)
                            .camera
                            .rotation,
                        0.0,
                        "EVA approach should unwind to north-up"
                    );
                }
                RendezvousStage::BoardShip => {
                    saw_board = true;
                    if let Some(snap) = state.spaceling_snapshot(0) {
                        energy_at_board = snap.energy;
                    }
                }
                RendezvousStage::AboardFlight => {
                    saw_aboard = true;
                    assert_eq!(
                        SurfaceSortieScenario::camera_target(&state, 0, false)
                            .camera
                            .rotation,
                        0.0,
                        "starship flight should remain north-up"
                    );
                }
                _ => {}
            }
        }
        SurfaceSortieScenario::step(&mut state, &actions, STEP);
        assert_ne!(
            launcher.stage(),
            RendezvousStage::Stopped,
            "RendezvousLauncher halted unexpectedly at tick {} (prev={:?}, obs={:?}, ship_dead={})",
            state.tick(),
            prev,
            state.heavy_launch(0),
            state.world.ships[0].dead
        );
        if matches!(
            launcher.stage(),
            RendezvousStage::EvaApproach | RendezvousStage::BoardShip
        ) {
            let obs = state.heavy_launch(0).unwrap();
            min_eva_dist = min_eva_dist.min(obs.target_distance);
            min_eva_rel_speed = min_eva_rel_speed.min(obs.target_rel_speed);
        }
        if launcher.stage() == RendezvousStage::Complete {
            break;
        }
    }

    let end = state
        .heavy_launch(0)
        .expect("heavy launch remains observable after boarding");
    let final_ship_r = state
        .world
        .physics
        .world
        .motion(state.world.physics.ship_body(0))
        .unwrap()
        .position
        .distance_to(state.world.planets[0].position);
    let booster_r = end.booster.distance_to(state.world.planets[0].position);

    assert_eq!(
        launcher.stage(),
        RendezvousStage::Complete,
        "did not finish orbital rendezvous: stage={:?}, tick={}, wait_start={}, liftoff={}, {sep_info}, min_eva_dist={:.2} m, min_eva_rel_v={:.2} m/s, obs={:?}",
        launcher.stage(),
        state.tick(),
        wait_start_tick,
        liftoff_tick,
        min_eva_dist,
        min_eva_rel_speed,
        end
    );
    assert!(
        saw_wait && saw_turn && saw_coast && saw_separate && saw_eva && saw_board && saw_aboard,
        "expected every mission stage: wait={saw_wait} turn={saw_turn} coast={saw_coast} sep={saw_separate} eva={saw_eva} board={saw_board} aboard={saw_aboard}"
    );
    assert!(
        liftoff_tick.saturating_sub(wait_start_tick) < 900,
        "starship should pass into launch window on the first pass after assembly (waited {} ticks)",
        liftoff_tick.saturating_sub(wait_start_tick)
    );
    assert!(
        energy_at_board < energy_before_eva && energy_at_board > 0.05,
        "microgravity EVA should spend real suit energy with margin: before={energy_before_eva:.3}, at_board={energy_at_board:.3}"
    );
    assert!(end.boarded && !end.harnessed);
    assert_eq!(state.location(0), PilotLocation::Aboard(VehicleId(0)));
    assert!(state.spaceling_snapshot(0).is_none());
    assert!(
        booster_r > 85.0,
        "spent booster should remain drifting in space after separation, r={booster_r:.1} m"
    );
    assert!(
        final_ship_r > RENDEZVOUS_ORBIT_RADIUS + 18.0,
        "boarded starship should climb away under its own engine, final r={final_ship_r:.1} m"
    );
}

#[test]
fn orbital_boarding_gate_refuses_harnessed_far_or_fast_approaches_and_accepts_matched_eva() {
    let mut state = SurfaceSortieScenario::init_crewed_rendezvous_trial(42)
        .expect("orbital rendezvous pad initializes");

    // 1. On the ground, the orbiting ship is not landed -> ShipNotSettled.
    assert_eq!(state.try_transfer(0), TransferResult::ShipNotSettled);

    // 2. While strapped into the booster harness at orbital altitude right
    //    beside a real hull hatch, the orbital boarding gate refuses boarding
    //    (MustBeSupported) until the pilot explicitly unlatches the harness.
    let hatches = state.ship_hatches(0).expect("orbiting hatches");
    let ship_motion = state
        .world
        .physics
        .world
        .motion(state.world.physics.ship_body(0))
        .unwrap();
    let pilot_body = state.pilots[0].body().unwrap().body();
    let tank_body = state
        .world
        .terrain
        .heavy_launch(0)
        .unwrap()
        .tank
        .as_ref()
        .unwrap()
        .body();
    let harness_joint = state.world.terrain.heavy_launch(0).unwrap().pad.harness;
    assert!(state.world.physics.world.set_pose(
        tank_body,
        hatches[0] + Vec2::new(1.0, -0.8),
        0.0,
        true
    ));
    assert!(state.world.physics.world.set_pose(
        pilot_body,
        hatches[0] + Vec2::new(1.0, 0.0),
        0.0,
        true
    ));
    assert!(state.world.physics.world.set_velocity(
        pilot_body,
        ship_motion.linear_velocity,
        0.0,
        true
    ));
    state
        .world
        .physics
        .world
        .insert_connection(
            harness_joint,
            engine_rapier::world::ConnectionSpec {
                root_body: tank_body,
                body: pilot_body,
                root: hatches[0] + Vec2::new(1.0, -0.4),
                axis: Vec2::Y,
                connection: engine_material::Connection::new(
                    engine_material::HULL,
                    engine_material::Beam::new(0.25, 0.25, 0.4),
                )
                .unwrap(),
                bends: false,
            },
        )
        .unwrap();
    assert!(
        state.pilots[0]
            .body_mut()
            .unwrap()
            .attach_harness(&mut state.world.physics.world, harness_joint)
    );
    assert_eq!(state.try_transfer(0), TransferResult::MustBeSupported);
    assert!(
        state.pilots[0]
            .body_mut()
            .unwrap()
            .detach_harness(&mut state.world.physics.world)
    );

    // 3. Unharnessed at orbital altitude, 15 m away (> 5.0 m) -> TooFar.
    assert!(state.world.physics.world.set_pose(
        pilot_body,
        hatches[0] + Vec2::new(15.0, 0.0),
        0.0,
        true
    ));
    assert!(state.world.physics.world.set_velocity(
        pilot_body,
        ship_motion.linear_velocity,
        0.0,
        true
    ));
    assert_eq!(state.try_transfer(0), TransferResult::TooFar);

    // 4. Within 2.0 m of real hull hatch, but flying past at 14 m/s (> 8.0 m/s)
    //    -> MustBeSupported.
    assert!(state.world.physics.world.set_pose(
        pilot_body,
        hatches[0] + Vec2::new(2.0, 0.0),
        0.0,
        true
    ));
    assert!(state.world.physics.world.set_velocity(
        pilot_body,
        ship_motion.linear_velocity + Vec2::new(14.0, 0.0),
        0.0,
        true
    ));
    assert_eq!(state.try_transfer(0), TransferResult::MustBeSupported);

    // 5. Within 2.0 m of real hull hatch AND velocity matched (1.5 m/s <= 8.0 m/s)
    //    -> Boarded into PilotLocation::Aboard(VehicleId(0))!
    assert!(state.world.physics.world.set_velocity(
        pilot_body,
        ship_motion.linear_velocity + Vec2::new(1.5, 0.0),
        0.0,
        true
    ));
    assert!(state.heavy_launch(0).unwrap().orbital_ready);
    assert_eq!(state.try_transfer(0), TransferResult::Boarded);
    assert_eq!(state.location(0), PilotLocation::Aboard(VehicleId(0)));
    assert!(state.heavy_launch(0).unwrap().boarded);
}

#[test]
fn field_rescue_excavates_real_trench_anchors_sills_and_boards_orbiting_starship() {
    let mut state = SurfaceSortieScenario::init_field_rescue_trial(42).expect("field rescue trial");
    assert!(state.is_field_rescue_trial());
    assert!(!state.is_crewed_rendezvous_trial());

    // Start on completely intact, unexcavated planetary rock with neither rail
    // sill anchored yet.
    assert_eq!(
        state.mining_observation(0).unwrap().removed_cells,
        0,
        "planet must start 100% intact before the pilot mines"
    );
    let start = state.heavy_launch(0).expect("heavy launch observation");
    assert!(start.field_prep);
    assert!(start.orbital_target);
    assert!(
        !start.trench_clear,
        "intact rock must block the blast trench"
    );
    assert!(
        start.trench_depth < 0.25,
        "expected intact surface at pit throat, got {:.2} m",
        start.trench_depth
    );
    assert_eq!(
        start.sills,
        [None, None],
        "both rail sills must start unanchored"
    );

    let mut launcher = state
        .field_rescue_controller()
        .expect("field rescue controller");
    assert_eq!(launcher.stage(), FieldRescueStage::AnchorLeftSill);

    let mut saw_mining_beam = false;
    let mut saw_trench_clear = false;
    let mut saw_left_anchor = false;
    let mut saw_right_anchor = false;
    let mut saw_assemble = false;
    let mut saw_gravity_turn = false;
    let mut saw_eva = false;
    let mut saw_boarded = false;
    let mut prev_stage = launcher.stage();

    for tick in 0..10_500 {
        let actions = state
            .field_rescue_actions(&mut launcher)
            .expect("field rescue actions");
        SurfaceSortieScenario::step(&mut state, &actions, STEP);
        let obs = state.heavy_launch(0).unwrap();
        if state
            .mining_observation(0)
            .is_some_and(|m| m.held && m.beam.is_some())
        {
            saw_mining_beam = true;
        }
        if obs.trench_clear && obs.trench_depth >= 2.15 {
            saw_trench_clear = true;
        }
        if obs.sills[0].is_some() {
            saw_left_anchor = true;
        }
        if obs.sills[1].is_some() {
            saw_right_anchor = true;
        }
        match launcher.stage() {
            FieldRescueStage::Rendezvous(RendezvousStage::Assemble(_)) => {
                saw_assemble = true;
                assert!(
                    obs.trench_clear,
                    "trench_clear must stay true once the sled rolls over the hand-dug pit (tick {tick}, obs={obs:?})"
                );
            }
            FieldRescueStage::Rendezvous(RendezvousStage::WaitWindow) => {
                assert!(
                    obs.trench_clear,
                    "trench_clear must stay true while awaiting launch window (tick {tick})"
                );
            }
            FieldRescueStage::Rendezvous(RendezvousStage::GravityTurn) => saw_gravity_turn = true,
            FieldRescueStage::Rendezvous(
                RendezvousStage::Separate | RendezvousStage::EvaApproach,
            ) => saw_eva = true,
            FieldRescueStage::Rendezvous(RendezvousStage::AboardFlight) => saw_boarded = true,
            FieldRescueStage::Stopped | FieldRescueStage::Rendezvous(RendezvousStage::Stopped) => {
                let suit = state.spaceling_snapshot(0);
                let pose = state.heavy_pad_pose();
                let local = suit.zip(pose).map(|(s, (o, u, r))| {
                    let d = s.motion.position - o;
                    Vec2::new(d.dot(r), d.dot(u))
                });
                panic!(
                    "FieldRescueLauncher halted at tick {tick} (prev={prev_stage:?}, stage={:?}, removed={}, local={local:?}, obs={obs:?})",
                    launcher.stage(),
                    state.mining_observation(0).unwrap().removed_cells,
                );
            }
            FieldRescueStage::Rendezvous(RendezvousStage::Complete) => break,
            _ => {}
        }
        prev_stage = launcher.stage();
    }

    let final_obs = state.heavy_launch(0).unwrap();
    assert_eq!(
        launcher.stage(),
        FieldRescueStage::Rendezvous(RendezvousStage::Complete),
        "did not finish field rescue: stage={:?}, saw_eva={saw_eva}, saw_boarded={saw_boarded}, obs={final_obs:?}",
        launcher.stage(),
    );
    assert!(
        saw_mining_beam,
        "pilot must fire real SurfaceMiningAction beam"
    );
    assert!(
        state.mining_observation(0).unwrap().removed_cells > 0,
        "mining laser must actually remove real rock cells"
    );
    assert!(
        saw_trench_clear,
        "hand-mined trench must pass 2.0 m exhaust clearance"
    );
    assert!(
        saw_left_anchor,
        "pilot must anchor left sill into solid rock"
    );
    assert!(
        saw_right_anchor,
        "pilot must anchor right sill into solid rock"
    );
    assert!(saw_assemble, "must hand off to canonical CrewLauncher");
    assert!(
        saw_gravity_turn,
        "must launch out of the hand-dug trench into gravity turn"
    );
    assert!(saw_eva, "must separate and fly microgravity EVA");
    assert!(
        saw_boarded,
        "must board the live orbiting Spacewars starship"
    );
    assert!(final_obs.boarded);
    assert_eq!(state.location(0), PilotLocation::Aboard(VehicleId(0)));
}

#[test]
fn field_rescue_refuses_unanchored_sills_shallow_trench_and_overmined_bank() {
    // 1. Unbolted sills refuse CrewLauncher assembly before anchoring.
    let state = SurfaceSortieScenario::init_field_rescue_trial(42).expect("field rescue trial");
    assert_eq!(
        state.crew_launch_controller().unwrap().stage(),
        CrewLaunchStage::Stopped,
        "unbolted rail sills must fail pad_intact until anchored"
    );

    // 2. Over-mining the rock bank directly beneath LEFT_SILL refuses rock anchoring
    //    even if the pilot stands steadily on LEFT_SILL holding J / RB for 2 seconds.
    let mut undermined =
        SurfaceSortieScenario::init_field_rescue_trial(42).expect("field rescue trial");
    let (pad_origin, pad_up, pad_right) = undermined.heavy_pad_pose().unwrap();
    let frame = undermined.planet_motion(0);
    let crater_world = pad_origin + pad_right * -1.85 - pad_up * 0.45;
    let crater_local = (crater_world - frame.position).rotate_radians(-frame.angle);
    let cell = undermined
        .world
        .terrain
        .planets
        .get(&0)
        .unwrap()
        .field
        .local_to_cell(crater_local)
        .unwrap();
    undermined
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
    for _ in 0..5 {
        SurfaceSortieScenario::step(&mut undermined, &[], STEP);
    }

    // Place the pilot cleanly on the left tail of LEFT_SILL and hold J / RB for 2 s.
    let (pad_origin, pad_up, pad_right) = undermined.heavy_pad_pose().unwrap();
    let frame = undermined.planet_motion(0);
    let stand = pad_origin
        + pad_right * -3.65
        + pad_up * (SILL_TOP + SurfaceSortieState::spec().half_height() + 0.02);
    let pilot_body = undermined.pilots[0].body().unwrap().body();
    assert!(undermined.world.physics.world.set_pose(
        pilot_body,
        stand,
        rotation_for_direction(pad_up),
        true
    ));
    assert!(undermined.world.physics.world.set_velocity(
        pilot_body,
        motion::point_velocity(frame, stand),
        frame.angular_velocity,
        true
    ));
    for _ in 0..120 {
        let actions = SurfaceSortieAction::default().with_launch(PlayerId::PLAYER_1, true, false);
        SurfaceSortieScenario::step(&mut undermined, &actions, STEP);
    }
    assert!(
        undermined.heavy_launch(0).unwrap().sills[0].is_none(),
        "over-mined rock footing must refuse sill anchoring honestly"
    );
}

#[test]
fn isru_rescue_rock_mining_yields_zero_ore_while_ore_vein_calves_real_75kg_boulders() {
    for seed in [42_u64, 7, 13] {
        let state = SurfaceSortieScenario::init_isru_rescue_trial(seed)
            .expect("ISRU rescue trial finds a natural golden ORE deposit");
        let obs = state.heavy_launch(0).unwrap();
        assert!(obs.isru_mode);
        assert_eq!(state.mining_observation(0).unwrap().removed_cells, 0);
        assert_eq!(obs.sills, [None, None]);
        assert_eq!(obs.feedstock_count, 0, "zero pre-staged propellant blocks");
        assert!(!obs.tank_on_gantry, "salvaged 45 kg tank starts off gantry");
        assert!(
            obs.ore_target.is_some(),
            "natural golden ORE vein must be exposed on seed {seed}"
        );
    }

    // Mining plain ROCK beneath the blast throat removes rock cells without
    // calving any mineral ORE boulders.
    let mut state = SurfaceSortieScenario::init_isru_rescue_trial(42).expect("ISRU rescue trial");
    let (pad_origin, pad_up, _) = state.heavy_pad_pose().unwrap();
    let frame = state.planet_motion(0);
    let rock_world = pad_origin - pad_up * 0.85;
    let rock_local = (rock_world - frame.position).rotate_radians(-frame.angle);
    let rock_cell = state
        .world
        .terrain
        .planets
        .get(&0)
        .unwrap()
        .field
        .local_to_cell(rock_local)
        .unwrap();
    state
        .world
        .queue_planet_edit(
            0,
            TerrainEdit {
                brush: Brush::Circle {
                    center: rock_cell,
                    radius: 1,
                },
                mode: EditMode::Damage(100),
            },
        )
        .unwrap();
    for _ in 0..3 {
        SurfaceSortieScenario::step(&mut state, &[], STEP);
    }
    let after_rock = state.heavy_launch(0).unwrap();
    assert!(
        state.mining_observation(0).unwrap().removed_cells > 0,
        "rock edit must excavate planetary cells"
    );
    assert_eq!(
        after_rock.ore_spawned, 0,
        "plain ROCK excavation must not spawn golden ORE boulders"
    );
    assert_eq!(after_rock.feedstock_count, 0);

    // Mining real golden ORE cells (hardness 180 -> 2 laser pulses of 100)
    // physically calves a real dynamic 75.0 kg mineral ore boulder.
    let (ore_world, _) = state
        .nearest_surface_ore_cell_for(0)
        .expect("exposed golden ORE cell");
    let frame = state.planet_motion(0);
    let ore_local = (ore_world - frame.position).rotate_radians(-frame.angle);
    let ore_cell = state
        .world
        .terrain
        .planets
        .get(&0)
        .unwrap()
        .field
        .local_to_cell(ore_local)
        .unwrap();
    for _ in 0..2 {
        state
            .world
            .queue_planet_edit(
                0,
                TerrainEdit {
                    brush: Brush::Circle {
                        center: ore_cell,
                        radius: 1,
                    },
                    mode: EditMode::Damage(100),
                },
            )
            .unwrap();
        SurfaceSortieScenario::step(&mut state, &[], STEP);
    }
    let after_ore = state.heavy_launch(0).unwrap();
    assert!(
        after_ore.ore_cells_mined >= ORE_CELLS_PER_BOULDER,
        "expected >= 2 golden ORE cells excavated, got {}",
        after_ore.ore_cells_mined
    );
    assert!(
        after_ore.ore_spawned >= 1 && after_ore.feedstock_count >= 1,
        "excavated golden ORE cells must calve a real mineral ore boulder"
    );
    let boulder = state.world.terrain.heavy_launch(0).unwrap().feedstock[0];
    let mass = state
        .world
        .physics
        .world
        .body_mass(boulder.body)
        .expect("ore boulder mass");
    assert!(
        (mass - 0.075).abs() < 1e-4,
        "mined ore boulder must weigh exactly 75.0 kg (0.075 t), got {mass}"
    );
}

#[test]
fn isru_rescue_salvages_tank_mines_real_ore_airlifts_and_boards_orbiting_starship() {
    for seed in [0_u64, 42, 7] {
        run_isru_rescue_end_to_end(seed);
    }
}

fn run_isru_rescue_end_to_end(seed: u64) {
    let mut state = SurfaceSortieScenario::init_isru_rescue_trial(seed).expect("ISRU rescue trial");
    assert_eq!(state.mining_observation(0).unwrap().removed_cells, 0);
    let start = state.heavy_launch(0).unwrap();
    assert!(start.isru_mode);
    assert_eq!(start.sills, [None, None]);
    assert_eq!(start.feedstock_count, 0);
    assert!(!start.tank_on_gantry);
    assert_eq!(start.ore_on_gantry, 0);

    let mut launcher = state
        .isru_rescue_controller()
        .expect("ISRU rescue controller");
    assert_eq!(launcher.stage(), IsruRescueStage::AnchorLeftSill);

    let mut saw_trench_clear = false;
    let mut saw_tank_airlifted = false;
    let mut saw_ore_mined = false;
    let mut saw_ore_staged = false;
    let mut saw_assemble = false;
    let mut saw_fuel_full = false;
    let mut saw_gravity_turn = false;
    let mut saw_eva = false;
    let mut saw_boarded = false;
    let mut prev_stage = launcher.stage();

    for tick in 0..16_000 {
        let actions = state
            .isru_rescue_actions(&mut launcher)
            .expect("ISRU rescue actions");
        SurfaceSortieScenario::step(&mut state, &actions, STEP);
        let obs = state.heavy_launch(0).unwrap();
        if obs.trench_clear && obs.trench_depth >= 2.15 {
            saw_trench_clear = true;
        }
        if obs.tank_on_gantry {
            saw_tank_airlifted = true;
        }
        if obs.ore_cells_mined >= 2 * ORE_CELLS_PER_BOULDER && obs.ore_spawned >= 2 {
            saw_ore_mined = true;
        }
        if obs.ore_on_gantry >= 2 {
            saw_ore_staged = true;
        }
        if obs.tank.fuel >= 0.149 {
            saw_fuel_full = true;
        }
        match launcher.stage() {
            IsruRescueStage::Rendezvous(RendezvousStage::Assemble(_)) => {
                saw_assemble = true;
                assert!(
                    obs.trench_clear,
                    "trench_clear must remain true during assembly (tick {tick})"
                );
            }
            IsruRescueStage::Rendezvous(RendezvousStage::WaitWindow) => {
                assert!(
                    obs.trench_clear,
                    "trench_clear must remain true while waiting for starship window (tick {tick})"
                );
            }
            IsruRescueStage::Rendezvous(RendezvousStage::GravityTurn) => saw_gravity_turn = true,
            IsruRescueStage::Rendezvous(
                RendezvousStage::Separate | RendezvousStage::EvaApproach,
            ) => saw_eva = true,
            IsruRescueStage::Rendezvous(RendezvousStage::AboardFlight) => saw_boarded = true,
            IsruRescueStage::Stopped | IsruRescueStage::Rendezvous(RendezvousStage::Stopped) => {
                let suit = state.spaceling_snapshot(0);
                let pose = state.heavy_pad_pose();
                let local = suit.zip(pose).map(|(s, (o, u, r))| {
                    let d = s.motion.position - o;
                    Vec2::new(d.dot(r), d.dot(u))
                });
                let tank_local = pose.map(|(o, u, r)| {
                    let d = obs.tank.position - o;
                    Vec2::new(d.dot(r), d.dot(u))
                });
                let mining = state.mining_observation(0);
                let ore_cell = state.nearest_surface_ore_cell_for(0);
                let boulders: Vec<Vec2> = state
                    .world
                    .terrain
                    .heavy_launch(0)
                    .unwrap()
                    .feedstock
                    .iter()
                    .filter_map(|p| {
                        let m = state.world.physics.world.motion(p.body)?;
                        let (o, u, r) = pose?;
                        let d = m.position - o;
                        Some(Vec2::new(d.dot(r), d.dot(u)))
                    })
                    .collect();
                panic!(
                    "IsruRescueLauncher(seed={seed}) halted at tick {tick} (prev={prev_stage:?}, stage={:?}, removed={}, local={local:?}, tank_local={tank_local:?}, boulders={boulders:?}, suit_rel_v={:?}, grounded={:?}, mining={mining:?}, ore_cell={ore_cell:?}, obs={obs:?})",
                    launcher.stage(),
                    state.mining_observation(0).unwrap().removed_cells,
                    suit.map(|s| s.relative_speed),
                    suit.map(|s| s.grounded()),
                );
            }
            IsruRescueStage::Rendezvous(RendezvousStage::Complete) => break,
            _ => {}
        }
        prev_stage = launcher.stage();
    }

    let final_obs = state.heavy_launch(0).unwrap();
    assert_eq!(
        launcher.stage(),
        IsruRescueStage::Rendezvous(RendezvousStage::Complete),
        "did not finish ISRU rescue: stage={:?}, saw_tank={saw_tank_airlifted}, saw_ore={saw_ore_mined}, saw_staged={saw_ore_staged}, saw_eva={saw_eva}, obs={final_obs:?}",
        launcher.stage(),
    );
    assert!(saw_trench_clear, "must excavate real 2.2 m blast trench");
    assert!(
        saw_tank_airlifted,
        "must jetpack-airlift salvaged 45 kg tank from bare rock onto gantry"
    );
    assert!(
        saw_ore_mined,
        "must mine real golden ORE cells to calve >= 2 mineral ore boulders"
    );
    assert!(
        saw_ore_staged,
        "must airlift both self-mined 75 kg ore boulders onto gantry"
    );
    assert!(saw_assemble, "must hand off to canonical CrewLauncher");
    assert!(
        saw_fuel_full,
        "must press both mined ore boulders into 150 kg of live propellant"
    );
    assert!(
        saw_gravity_turn,
        "must launch out of hand-dug trench into orbit"
    );
    assert!(saw_eva, "must separate and fly microgravity EVA");
    assert!(saw_boarded, "must board the orbiting Spacewars starship");
    assert!(final_obs.boarded);
    assert_eq!(state.location(0), PilotLocation::Aboard(VehicleId(0)));
}

#[test]
fn scratch_pad_starts_with_zero_gantry_and_refuses_unbolted_or_misaligned_assembly() {
    for seed in [0_u64, 42, 7] {
        let state = SurfaceSortieScenario::init_scratch_pad_trial(seed)
            .unwrap_or_else(|| panic!("scratch pad trial failed to initialize on seed {seed}"));
        let obs = state.heavy_launch(0).unwrap();
        assert!(obs.scratch_pad);
        assert!(obs.isru_mode);
        assert!(obs.field_prep);
        assert_eq!(state.mining_observation(0).unwrap().removed_cells, 0);
        assert_eq!(obs.sills, [None, None]);
        assert_eq!(obs.piers, [None, None]);
        assert!(!obs.deck_bolted);
        assert_eq!(obs.feedstock_count, 0);
        assert!(!obs.tank_on_gantry);
        assert!(!obs.ready);

        let heavy = state.world.terrain.heavy_launch(0).unwrap();
        assert!(
            !heavy.pad.pad_intact(&state.world.physics.world),
            "pad_intact must be false while gantry piers and truss deck sit loose on rock"
        );
        for (name, body) in [
            ("front pier", heavy.pier.timber.body),
            ("rear pier", heavy.rear_pier.unwrap().timber.body),
            ("truss deck", heavy.pad.gantry_deck.body),
        ] {
            let mass = state.world.physics.world.body_mass(body).unwrap();
            assert!(
                (mass - 0.072).abs() < 1e-4,
                "{name} must weigh 72.0 kg (0.072 t), got {mass}"
            );
        }
    }

    // Holding the bolting tool on bare rock beside unpositioned piers refuses
    // to bolt any gantry structure.
    let mut state = SurfaceSortieScenario::init_scratch_pad_trial(42).expect("scratch pad");
    let hold_tool = SurfaceSortieAction::default().with_launch(PlayerId::PLAYER_1, true, false);
    for _ in 0..80 {
        SurfaceSortieScenario::step(&mut state, &hold_tool, STEP);
    }
    let obs = state.heavy_launch(0).unwrap();
    assert_eq!(obs.sills, [None, None]);
    assert_eq!(obs.piers, [None, None]);
    assert!(!obs.deck_bolted);
}

#[test]
fn scratch_pad_erects_gantry_mines_ore_launches_and_boards_orbiting_starship() {
    for seed in [0_u64, 42, 7] {
        run_scratch_pad_end_to_end(seed);
    }
}

fn run_scratch_pad_end_to_end(seed: u64) {
    let mut state = SurfaceSortieScenario::init_scratch_pad_trial(seed).expect("scratch pad");
    let start = state.heavy_launch(0).unwrap();
    assert!(start.scratch_pad);
    assert_eq!(start.sills, [None, None]);
    assert_eq!(start.piers, [None, None]);
    assert!(!start.deck_bolted);
    assert_eq!(start.feedstock_count, 0);

    let mut launcher = state
        .scratch_pad_controller()
        .expect("scratch pad controller");
    assert_eq!(launcher.stage(), ScratchPadStage::AnchorLeftSill);

    let mut saw_front_pier = false;
    let mut saw_rear_pier = false;
    let mut saw_deck_bolted = false;
    let mut saw_handoff = false;
    let mut saw_fuel_full = false;
    let mut saw_gravity_turn = false;
    let mut saw_eva = false;
    let mut saw_boarded = false;
    let mut prev_stage = launcher.stage();

    for tick in 0..24_000 {
        let actions = state
            .scratch_pad_actions(&mut launcher)
            .expect("scratch pad actions");
        SurfaceSortieScenario::step(&mut state, &actions, STEP);
        let obs = state.heavy_launch(0).unwrap();
        if obs.piers[0].is_some() {
            saw_front_pier = true;
        }
        if obs.piers[1].is_some() {
            saw_rear_pier = true;
        }
        if obs.deck_bolted {
            saw_deck_bolted = true;
        }
        if obs.tank.fuel >= 0.149 {
            saw_fuel_full = true;
        }
        match launcher.stage() {
            ScratchPadStage::HandOff(IsruRescueStage::Rendezvous(RendezvousStage::GravityTurn)) => {
                saw_handoff = true;
                saw_gravity_turn = true;
            }
            ScratchPadStage::HandOff(IsruRescueStage::Rendezvous(
                RendezvousStage::Separate | RendezvousStage::EvaApproach,
            )) => {
                saw_handoff = true;
                saw_eva = true;
            }
            ScratchPadStage::HandOff(IsruRescueStage::Rendezvous(
                RendezvousStage::AboardFlight,
            )) => {
                saw_handoff = true;
                saw_boarded = true;
            }
            ScratchPadStage::HandOff(IsruRescueStage::Rendezvous(RendezvousStage::Complete)) => {
                saw_handoff = true;
                break;
            }
            ScratchPadStage::Stopped
            | ScratchPadStage::HandOff(
                IsruRescueStage::Stopped | IsruRescueStage::Rendezvous(RendezvousStage::Stopped),
            ) => {
                let suit = state.spaceling_snapshot(0);
                let pose = state.heavy_pad_pose();
                let heavy = state.world.terrain.heavy_launch(0).unwrap();
                let to_loc = |b| {
                    let m = state.world.physics.world.motion(b)?;
                    let (o, u, r) = pose?;
                    let d = m.position - o;
                    Some((Vec2::new(d.dot(r), d.dot(u)), m.angle))
                };
                let pilot_loc = suit.zip(pose).map(|(s, (o, u, r))| {
                    let d = s.motion.position - o;
                    Vec2::new(d.dot(r), d.dot(u))
                });
                panic!(
                    "ScratchPadLauncher(seed={seed}) halted at tick {tick} (prev={prev_stage:?}, stage={:?}, pilot={pilot_loc:?}, front_pier={:?}, rear_pier={:?}, deck={:?}, tank={:?}, grounded={:?}, holding={:?}, obs={obs:?})",
                    launcher.stage(),
                    to_loc(heavy.pier.timber.body),
                    heavy.rear_pier.and_then(|p| to_loc(p.timber.body)),
                    to_loc(heavy.pad.gantry_deck.body),
                    heavy.tank.as_ref().and_then(|t| to_loc(t.body())),
                    suit.map(|s| s.grounded()),
                    state.pilots[0]
                        .body()
                        .and_then(|b| b.grip(&state.world.physics.world))
                        .map(|g| g.collider),
                );
            }
            ScratchPadStage::HandOff(_) => {
                saw_handoff = true;
            }
            _ => {}
        }
        prev_stage = launcher.stage();
    }

    let final_obs = state.heavy_launch(0).unwrap();
    assert_eq!(
        launcher.stage(),
        ScratchPadStage::HandOff(IsruRescueStage::Rendezvous(RendezvousStage::Complete)),
        "did not complete scratch-pad rescue (seed={seed}): stage={:?}, front={saw_front_pier}, rear={saw_rear_pier}, deck={saw_deck_bolted}, handoff={saw_handoff}, fuel={saw_fuel_full}, launch={saw_gravity_turn}, eva={saw_eva}, obs={final_obs:?}",
        launcher.stage(),
    );
    assert!(saw_front_pier, "must erect and bolt front 72 kg crib pier");
    assert!(saw_rear_pier, "must erect and bolt rear 72 kg crib pier");
    assert!(
        saw_deck_bolted,
        "must incrementally launch and bolt 3.10 m truss deck across both piers"
    );
    assert!(saw_handoff, "must hand off cleanly to IsruRescueLauncher");
    assert!(saw_fuel_full, "must press 150 kg mined ore propellant");
    assert!(saw_gravity_turn, "must launch out of hand-dug trench");
    assert!(saw_eva, "must separate and fly microgravity EVA");
    assert!(saw_boarded, "must board orbiting Spacewars starship");
    assert!(final_obs.boarded);
    assert_eq!(state.location(0), PilotLocation::Aboard(VehicleId(0)));
}

#[test]
fn foundry_starts_with_zero_gantry_or_tank_and_enforces_honest_smelting() {
    for seed in [0_u64, 42, 7] {
        let state = SurfaceSortieScenario::init_foundry_trial(seed)
            .unwrap_or_else(|| panic!("foundry trial failed to initialize on seed {seed}"));
        let obs = state.heavy_launch(0).unwrap();
        let foundry = obs.foundry.expect("foundry observation");
        assert!(obs.scratch_pad);
        assert!(obs.isru_mode);
        assert!(obs.field_prep);
        assert_eq!(state.mining_observation(0).unwrap().removed_cells, 0);
        assert!(!foundry.anchored);
        assert_eq!(foundry.casts_completed, 0);
        assert_eq!(foundry.active_recipe, Some(FoundryRecipe::FrontPier));
        assert!(!obs.tank_cast);
        assert_eq!(obs.sills, [None, None]);
        assert_eq!(obs.piers, [None, None]);
        assert!(!obs.deck_bolted);
        assert_eq!(obs.feedstock_count, 0);

        let heavy = state.world.terrain.heavy_launch(0).unwrap();
        let world = &state.world.physics.world;
        assert!(
            !heavy.pad.pad_intact(world),
            "pad_intact must be false when no gantry exists"
        );
        assert!(world.body_mass(heavy.pier.timber.body).is_none());
        assert!(
            world
                .body_mass(heavy.rear_pier.unwrap().timber.body)
                .is_none()
        );
        assert!(world.body_mass(heavy.pad.gantry_deck.body).is_none());
        assert!(heavy.tank.is_none());
        assert!(world.body_mass(physics::primary_body(HEAVY_TANK)).is_none());
    }

    // 1. Anchoring works on solid bedrock (`1.0 s`), and smelting without an
    //    ore boulder on the hearth refuses to cast anything.
    let mut state = SurfaceSortieScenario::init_foundry_trial(42).expect("foundry");
    let hold_tool = SurfaceSortieAction::default().with_launch(PlayerId::PLAYER_1, true, false);
    for _ in 0..80 {
        SurfaceSortieScenario::step(&mut state, &hold_tool, STEP);
    }
    let after_anchor = state.heavy_launch(0).unwrap();
    assert!(
        after_anchor.foundry.unwrap().anchored,
        "holding RB / J for 1 s on solid foundry hearth must bolt foundry to bedrock"
    );
    for _ in 0..120 {
        SurfaceSortieScenario::step(&mut state, &hold_tool, STEP);
    }
    let no_ore = state.heavy_launch(0).unwrap();
    assert_eq!(no_ore.foundry.unwrap().casts_completed, 0);
    assert!(
        state
            .world
            .physics
            .world
            .body_mass(physics::primary_body(GANTRY_PIER))
            .is_none(),
        "foundry must refuse casting without a real 75 kg ore boulder"
    );

    // 2. Cratering bedrock underneath the anchored foundry breaks its footing
    //    and halts smelting honestly.
    let (pad_origin, pad_up, pad_right) = state.heavy_pad_pose().unwrap();
    let frame = state.planet_motion(0);
    let under_foundry = pad_origin + pad_right * super::super::foundry::FOUNDRY_X - pad_up * 0.45;
    let local_under = (under_foundry - frame.position).rotate_radians(-frame.angle);
    let cell = state
        .world
        .terrain
        .planets
        .get(&0)
        .unwrap()
        .field
        .local_to_cell(local_under)
        .unwrap();
    state
        .world
        .queue_planet_edit(
            0,
            TerrainEdit {
                brush: Brush::Circle {
                    center: cell,
                    radius: 3,
                },
                mode: EditMode::Remove,
            },
        )
        .unwrap();
    for _ in 0..10 {
        SurfaceSortieScenario::step(&mut state, &[], STEP);
    }
    assert!(
        !state.heavy_launch(0).unwrap().foundry.unwrap().anchored,
        "cratering bedrock beneath foundry must break its structural anchor"
    );
}

#[test]
fn foundry_quarries_ore_smelts_gantry_and_tank_launches_and_boards_starship() {
    for seed in [0_u64, 42, 7] {
        run_foundry_end_to_end(seed);
    }
}

fn run_foundry_end_to_end(seed: u64) {
    let mut state = SurfaceSortieScenario::init_foundry_trial(seed).expect("foundry");
    let start = state.heavy_launch(0).unwrap();
    assert!(!start.foundry.unwrap().anchored);
    assert!(!start.tank_cast);
    assert_eq!(start.feedstock_count, 0);

    let mut launcher = state.foundry_controller().expect("foundry controller");
    assert_eq!(launcher.stage(), FoundryStage::AnchorFoundry);

    let mut saw_foundry_anchored = false;
    let mut saw_all_four_casts = false;
    let mut saw_deck_bolted = false;
    let mut saw_handoff = false;
    let mut saw_fuel_full = false;
    let mut saw_gravity_turn = false;
    let mut saw_eva = false;
    let mut saw_boarded = false;
    let mut prev_stage = launcher.stage();

    for tick in 0..34_000 {
        let actions = state
            .foundry_actions(&mut launcher)
            .expect("foundry actions");
        SurfaceSortieScenario::step(&mut state, &actions, STEP);
        let obs = state.heavy_launch(0).unwrap();
        if let Some(f) = obs.foundry {
            if f.anchored {
                saw_foundry_anchored = true;
            }
            if f.casts_completed >= 4 {
                saw_all_four_casts = true;
            }
        }
        if obs.deck_bolted {
            saw_deck_bolted = true;
        }
        if obs.tank.fuel >= 0.149 {
            saw_fuel_full = true;
        }
        match launcher.stage() {
            FoundryStage::HandOff(IsruRescueStage::Rendezvous(RendezvousStage::GravityTurn)) => {
                saw_handoff = true;
                saw_gravity_turn = true;
            }
            FoundryStage::HandOff(IsruRescueStage::Rendezvous(
                RendezvousStage::Separate | RendezvousStage::EvaApproach,
            )) => {
                saw_handoff = true;
                saw_eva = true;
            }
            FoundryStage::HandOff(IsruRescueStage::Rendezvous(RendezvousStage::AboardFlight)) => {
                saw_handoff = true;
                saw_boarded = true;
            }
            FoundryStage::HandOff(IsruRescueStage::Rendezvous(RendezvousStage::Complete)) => {
                saw_handoff = true;
                break;
            }
            FoundryStage::Stopped
            | FoundryStage::HandOff(
                IsruRescueStage::Stopped | IsruRescueStage::Rendezvous(RendezvousStage::Stopped),
            ) => {
                let suit = state.spaceling_snapshot(0);
                let pose = state.heavy_pad_pose();
                let heavy = state.world.terrain.heavy_launch(0).unwrap();
                let to_loc = |b| {
                    let m = state.world.physics.world.motion(b)?;
                    let (o, u, r) = pose?;
                    let d = m.position - o;
                    Some((Vec2::new(d.dot(r), d.dot(u)), m.angle))
                };
                let pilot_loc = suit.zip(pose).map(|(s, (o, u, r))| {
                    let d = s.motion.position - o;
                    Vec2::new(d.dot(r), d.dot(u))
                });
                let ores: Vec<_> = heavy
                    .feedstock
                    .iter()
                    .filter_map(|p| to_loc(p.body))
                    .collect();
                let (o, u, r) = pose.unwrap();
                let s_depth = |dx: f32| {
                    state
                        .world
                        .physics
                        .material_ground_ray(0, o + r * dx + u * SILL_TOP, -u, 6.0)
                        .map_or(6.0, |h| (h.distance - SILL_TOP).max(0.0))
                };
                let depths = [
                    s_depth(-0.14),
                    s_depth(-0.10),
                    s_depth(0.0),
                    s_depth(0.10),
                    s_depth(0.14),
                ];
                let ls = to_loc(heavy.sills[0].timber.body);
                let rs = to_loc(heavy.sills[1].timber.body);
                let frags = state.world.terrain.fragments.len();
                panic!(
                    "FoundryLauncher(seed={seed}) halted at tick {tick} (prev={prev_stage:?}, stage={:?}, pilot={pilot_loc:?}, energy={:?}, rel_speed={:?}, support={:?}, depths={depths:?}, ls={ls:?}, rs={rs:?}, frags={frags}, front_pier={:?}, rear_pier={:?}, deck={:?}, tank={:?}, ores={ores:?}, grounded={:?}, holding={:?}, obs={obs:?})",
                    launcher.stage(),
                    suit.map(|s| s.energy),
                    suit.map(|s| s.relative_speed),
                    suit.and_then(|s| s.support.map(|c| c.collider.entity)),
                    to_loc(heavy.pier.timber.body),
                    heavy.rear_pier.and_then(|p| to_loc(p.timber.body)),
                    to_loc(heavy.pad.gantry_deck.body),
                    heavy.tank.as_ref().and_then(|t| to_loc(t.body())),
                    suit.map(|s| s.grounded()),
                    state.pilots[0]
                        .body()
                        .and_then(|b| b.grip(&state.world.physics.world))
                        .map(|g| g.collider),
                );
            }
            FoundryStage::HandOff(_) => {
                saw_handoff = true;
            }
            _ => {}
        }
        prev_stage = launcher.stage();
    }

    let final_obs = state.heavy_launch(0).unwrap();
    assert_eq!(
        launcher.stage(),
        FoundryStage::HandOff(IsruRescueStage::Rendezvous(RendezvousStage::Complete)),
        "did not complete foundry rescue (seed={seed}): stage={:?}, anchored={saw_foundry_anchored}, casts={saw_all_four_casts}, deck={saw_deck_bolted}, handoff={saw_handoff}, fuel={saw_fuel_full}, launch={saw_gravity_turn}, eva={saw_eva}, obs={final_obs:?}",
        launcher.stage(),
    );
    assert!(saw_foundry_anchored, "must anchor Field Foundry to bedrock");
    assert!(
        saw_all_four_casts,
        "must smelt all 4 hardware parts (front pier, rear pier, truss deck, heavy tank)"
    );
    assert!(
        final_obs.ore_spawned >= 6 && final_obs.ore_cells_mined >= 12,
        "must quarry at least 6 real 75 kg ore boulders (450 kg of planet), got {} boulders / {} cells",
        final_obs.ore_spawned,
        final_obs.ore_cells_mined
    );
    assert!(saw_deck_bolted, "must erect and bolt forged truss gantry");
    assert!(saw_handoff, "must hand off cleanly to IsruRescueLauncher");
    assert!(saw_fuel_full, "must press 150 kg mined ore propellant");
    assert!(saw_gravity_turn, "must launch out of hand-dug trench");
    assert!(saw_eva, "must separate and fly microgravity EVA");
    assert!(saw_boarded, "must board orbiting Spacewars starship");
    assert!(final_obs.boarded);
    assert_eq!(state.location(0), PilotLocation::Aboard(VehicleId(0)));
}

#[test]
fn planetary_start_initializes_per_seat_foundries_on_orbiting_match_planets_avoiding_lakes() {
    for seed in [0_u64, 1, 7, 42] {
        let mut state = SurfaceSortieScenario::init_material_match(seed);
        state.enable_seeded_atmospheres(seed);
        state.enable_seeded_planet_water(seed);
        assert!(
            state.enable_planetary_start(),
            "planetary start must initialize cleanly on 3-planet match seed {seed}"
        );
        assert_eq!(
            state.tick(),
            0,
            "enable_planetary_start must keep tick == 0"
        );
        assert!(state.is_planetary_start());
        assert_eq!(state.world.terrain.heavy_launches.len(), 2);

        let p0 = state.world.terrain.heavy_launch(0).unwrap().planet;
        let p1 = state.world.terrain.heavy_launch(1).unwrap().planet;
        assert_ne!(p0, p1, "seats must start on distinct orbiting planets");

        for seat in 0..2 {
            let obs = state.heavy_launch(seat).expect("seat heavy launch obs");
            let foundry = obs.foundry.expect("seat foundry obs");
            assert!(!foundry.anchored);
            assert_eq!(foundry.casts_completed, 0);
            assert!(!obs.tank_cast);
            assert!(!obs.core_cast);
            assert!(!obs.core_mounted);
            assert!(obs.scratch_ship);
            assert!(!obs.orbital_target);
            assert!(obs.deploy_altitude >= 36.0);
            assert!(!obs.deck_bolted);
            assert_eq!(obs.sills, [None, None]);
            assert_eq!(obs.feedstock_count, 0);
            assert!(!obs.boarded);
            assert!(!obs.boarded_once);
            assert!(
                obs.target_ship.is_none() && state.world.ships[seat].dead,
                "Planetary Start seat {seat} must have zero pre-placed ship in orbit"
            );
            assert_eq!(state.location(seat), PilotLocation::OnFoot);
        }

        // Step 600 ticks (10 seconds) with neutral inputs: orbiting planets
        // revolve around the sun, no free ship is conjured before launch, and
        // both pads remain intact and dry.
        for _ in 0..600 {
            SurfaceSortieScenario::step(&mut state, &[], STEP);
        }
        assert!(
            state.match_result_message().is_none(),
            "no pilot should die during 10s idle on seed {seed}"
        );
        for seat in 0..2 {
            let obs = state.heavy_launch(seat).unwrap();
            assert!(
                state.world.ships[seat].dead && !obs.boarded,
                "no ship may be conjured while idle before scratch launch on seed {seed}"
            );
            assert!(!obs.broken, "pad must not break while idle on seed {seed}");
        }
    }

    // Verify 4-seat 5-planet roster initializes all 4 distinct launch sites.
    let roster = match_rules::MatchRoster::teams(&[
        SideId::SIDE_1,
        SideId::SIDE_2,
        SideId::SIDE_1,
        SideId::SIDE_2,
    ]);
    let mut four = SurfaceSortieScenario::init_material_match_roster(42, roster);
    four.enable_seeded_atmospheres(42);
    four.enable_seeded_planet_water(42);
    assert!(four.enable_planetary_start());
    assert_eq!(four.world.terrain.heavy_launches.len(), 4);
    let mut planets = std::collections::BTreeSet::new();
    for seat in 0..4 {
        let heavy = four.world.terrain.heavy_launch(seat).unwrap();
        assert!(planets.insert(heavy.planet));
        assert!(four.heavy_launch(seat).unwrap().foundry.is_some());
    }
}

#[test]
fn planetary_start_two_seats_smelt_launch_and_board_orbiting_starships_in_live_match() {
    for seed in [42_u64, 7] {
        let mut state = SurfaceSortieScenario::init_material_match(seed);
        state.enable_seeded_atmospheres(seed);
        state.enable_seeded_planet_water(seed);
        assert!(state.enable_planetary_start());

        let mut launchers = [
            state
                .foundry_controller_for(0)
                .expect("seat 0 foundry launcher"),
            state
                .foundry_controller_for(1)
                .expect("seat 1 foundry launcher"),
        ];
        let mut boarded = [false; 2];
        let mut saw_core_mounted = [false; 2];
        let mut deploy_ticks = [0u32; 2];

        for tick in 0..44_000 {
            let mut actions = Vec::new();
            for seat in 0..2 {
                if boarded[seat] {
                    continue;
                }
                if let Some(seat_actions) = state.foundry_actions(&mut launchers[seat]) {
                    actions.extend(seat_actions);
                }
            }
            SurfaceSortieScenario::step(&mut state, &actions, STEP);
            for seat in 0..2 {
                if !boarded[seat] {
                    let obs = state.heavy_launch(seat).unwrap();
                    saw_core_mounted[seat] |= obs.core_mounted;
                    if obs.boarded {
                        boarded[seat] = true;
                        deploy_ticks[seat] = tick;
                        assert!(obs.boarded_once);
                        assert!(
                            saw_core_mounted[seat],
                            "seat {seat} must forge and mount its StarshipCore before deploying"
                        );
                        assert_eq!(state.location(seat), PilotLocation::Aboard(VehicleId(seat)));
                        let ship = &state.world.ships[seat];
                        assert!(!ship.dead && ship.form == ShipForm::Ship);
                        let heavy = state.world.terrain.heavy_launch(seat).unwrap();
                        assert!(
                            state
                                .world
                                .physics
                                .world
                                .motion(heavy.booster.body())
                                .is_some(),
                            "spent HeavyBooster lower stage must stay drifting in space"
                        );
                        assert!(
                            state
                                .world
                                .physics
                                .world
                                .motion(physics::primary_body(heavy.ids.starship_core))
                                .is_none(),
                            "StarshipCore rigid body should transition into the live Spacewars starship"
                        );
                    } else if matches!(
                        launchers[seat].stage(),
                        FoundryStage::Stopped
                            | FoundryStage::HandOff(
                                IsruRescueStage::Stopped
                                    | IsruRescueStage::Rendezvous(RendezvousStage::Stopped)
                            )
                    ) {
                        let heavy = state.world.terrain.heavy_launch(seat).unwrap();
                        let planet = state.world.planets[heavy.planet];
                        let atmo = state.atmosphere_profiles().get(heavy.planet).copied();
                        let pad = state.heavy_pad_pose_for(seat);
                        let pilot_loc =
                            state
                                .spaceling_snapshot(seat)
                                .zip(pad)
                                .map(|(s, (o, u, r))| {
                                    let d = s.motion.position - o;
                                    (
                                        Vec2::new(d.dot(r), d.dot(u)),
                                        s.grounded(),
                                        s.energy,
                                        s.relative_speed,
                                    )
                                });
                        let ores: Vec<_> = heavy
                            .feedstock
                            .iter()
                            .filter_map(|p| {
                                let m = state.world.physics.world.motion(p.body)?;
                                let (o, u, r) = pad?;
                                let d = m.position - o;
                                Some(Vec2::new(d.dot(r), d.dot(u)))
                            })
                            .collect();
                        panic!(
                            "Planetary Start seat {seat} (seed={seed}, planet={}, R={:.1}, atmo={atmo:?}) halted at tick {tick}: stage={:?}, other_boarded={}, other_stage={:?}, pilot={pilot_loc:?}, ores={ores:?}, obs={obs:?}",
                            heavy.planet,
                            planet.radius,
                            launchers[seat].stage(),
                            boarded[1 - seat],
                            launchers[1 - seat].stage(),
                        );
                    }
                }
            }
            if boarded[0] && boarded[1] {
                break;
            }
        }
        assert!(
            boarded[0] && boarded[1],
            "both seats must finish scratch-built StarshipCore launch on seed {seed}: boarded={boarded:?}, deploy_ticks={deploy_ticks:?}, stages=[{:?}, {:?}]",
            launchers[0].stage(),
            launchers[1].stage(),
        );
        // Once commissioned in a live match, controls remain intact for real
        // flight and the match continues cleanly without game-over.
        assert!(state.match_result_message().is_none());
    }
}

#[test]
fn planetary_start_orbital_raid_unbolts_foundry_and_sill_and_engineer_repairs_autonomously() {
    let mut state = SurfaceSortieScenario::init_material_match(42);
    state.enable_seeded_atmospheres(42);
    state.enable_seeded_planet_water(42);
    assert!(state.enable_planetary_start());

    let mut launcher = state
        .foundry_controller_for(0)
        .expect("seat 0 foundry launcher");
    // Let seat 0 anchor its foundry, bolt both sills, and forge & bolt front pier.
    let mut reached_front_pier = false;
    for _ in 0..8_000 {
        let actions = state.foundry_actions(&mut launcher).unwrap();
        SurfaceSortieScenario::step(&mut state, &actions, STEP);
        let obs = state.heavy_launch(0).unwrap();
        if obs.foundry.unwrap().anchored && obs.sills[0].is_some() && obs.piers[0].is_some() {
            reached_front_pier = true;
            break;
        }
    }
    assert!(
        reached_front_pier,
        "seat 0 should bolt foundry, sills, and front pier before orbital raid: stage={:?}",
        launcher.stage()
    );

    // Simulate an orbital strike cratering the exact bedrock footing beneath
    // left_sill's original bolt (`x = -2.45 m`) so its structural HULL anchor
    // releases via real terrain removal while intact bedrock survives along the
    // sill's tail, and also knocking loose the foundry anchor bolt.
    let home = state.world.terrain.heavy_launch(0).unwrap().planet;
    let sill_pin = state.heavy_launch(0).unwrap().sills[0].unwrap();
    let frame = state.planet_frame(home);
    let local_under = (sill_pin - frame.position).rotate_radians(-frame.angle);
    let cell = state
        .world
        .terrain
        .planets
        .get(&home)
        .unwrap()
        .field
        .local_to_cell(local_under)
        .unwrap();
    state
        .world
        .queue_planet_edit(
            home,
            TerrainEdit {
                brush: Brush::Circle {
                    center: cell,
                    radius: 2,
                },
                mode: EditMode::Remove,
            },
        )
        .unwrap();
    let foundry_foot = state
        .world
        .terrain
        .heavy_launch(0)
        .unwrap()
        .foundry
        .as_ref()
        .unwrap()
        .hearth
        .foot;
    assert!(state.world.physics.world.remove_connection(foundry_foot));
    for _ in 0..10 {
        SurfaceSortieScenario::step(&mut state, &[], STEP);
    }

    let damaged = state.heavy_launch(0).unwrap();
    assert!(!damaged.foundry.unwrap().anchored);
    assert!(damaged.sills[0].is_none());
    assert!(!damaged.ready);
    // HUD offers actionable repair instead of a terminal "Pad failed" dead end.
    let hud = state.player_hud_for_viewer(0);
    let title = hud.prompt.as_ref().map(|p| p.title.as_str()).unwrap_or("");
    assert!(
        title.contains("Anchor field foundry") || title.contains("Re-anchor"),
        "expected repair/anchor prompt after orbital raid, got {title:?}"
    );

    // Autonomous engineer detects the raid damage, re-anchors the foundry AND
    // left sill onto surviving bedrock, clears the failures, and advances.
    let mut repaired = false;
    for _ in 0..2_500 {
        let actions = state.foundry_actions(&mut launcher).unwrap();
        SurfaceSortieScenario::step(&mut state, &actions, STEP);
        let obs = state.heavy_launch(0).unwrap();
        assert_ne!(
            launcher.stage(),
            FoundryStage::Stopped,
            "engineer must repair raid damage instead of halting: obs={obs:?}"
        );
        if obs.foundry.unwrap().anchored && obs.sills[0].is_some() && !obs.broken {
            repaired = true;
            break;
        }
    }
    assert!(
        repaired,
        "engineer must re-bolt both foundry and left sill after raid: stage={:?}, obs={:?}",
        launcher.stage(),
        state.heavy_launch(0)
    );
}

#[test]
fn planetary_start_foundry_smelts_ore_into_operational_base_minerals() {
    let mut state = SurfaceSortieScenario::init_material_match(42);
    state.enable_base_construction(Duration::from_secs(1));
    assert!(state.enable_planetary_start());
    let home = state.world.terrain.heavy_launch(0).unwrap().planet;

    // Anchor seat 0's Field Foundry first.
    let mut launcher = state.foundry_controller_for(0).unwrap();
    for _ in 0..800 {
        let actions = state.foundry_actions(&mut launcher).unwrap();
        SurfaceSortieScenario::step(&mut state, &actions, STEP);
        if state.heavy_launch(0).unwrap().foundry.unwrap().anchored {
            break;
        }
    }
    assert!(state.heavy_launch(0).unwrap().foundry.unwrap().anchored);

    // Step just off the left edge of the anchored foundry onto solid bedrock,
    // hold claim to raise seat 0's flag, and wait for its planetary base while
    // staying within induction reach of the hearth.
    let foundry_id = state.world.terrain.heavy_launch(0).unwrap().ids.foundry;
    for _ in 0..80 {
        let on_rock = state
            .spaceling_snapshot(0)
            .is_some_and(|s| s.support.is_some_and(|c| c.collider.entity != foundry_id));
        if on_rock {
            break;
        }
        let actions = [SurfaceSortieAction {
            horizontal: -0.5,
            ..Default::default()
        }
        .encode(PlayerId::PLAYER_1)];
        SurfaceSortieScenario::step(&mut state, &actions, STEP);
    }
    let mut operational = false;
    for _ in 0..1_800 {
        let claim_held = state.committed_owner(home) != Some(PlayerId::PLAYER_1);
        let actions = [SurfaceSortieAction {
            claim_held,
            ..Default::default()
        }
        .encode(PlayerId::PLAYER_1)];
        SurfaceSortieScenario::step(&mut state, &actions, STEP);
        if state
            .base_project(home)
            .is_some_and(|p| p.phase == crate::surface_sortie::BasePhase::Operational)
        {
            operational = true;
            break;
        }
    }
    assert!(
        operational,
        "seat 0 homeworld base should become operational: {:?}",
        state.base_project(home)
    );

    // Mark post-launch persistent foundry mode and drain base minerals slightly
    // so there is clear room for a +25 refined ingot pour.
    state
        .world
        .terrain
        .heavy_launch_mut(0)
        .unwrap()
        .boarded_once = true;
    let base_id = state.base_project(home).unwrap().id.unwrap();
    let _ = state.spend_base_resource(
        base_id,
        PlayerId::PLAYER_1,
        crate::bases::stores::Resource::Minerals,
        100.0,
    );
    let minerals_before = state
        .base_project(home)
        .unwrap()
        .stores
        .unwrap()
        .minerals
        .amount;
    assert!(minerals_before < 1.0);

    // Stage a real 75 kg mined golden ORE boulder on the anchored hearth.
    let (pad_origin, pad_up, pad_right) = state.heavy_pad_pose_for(0).unwrap();
    let frame = state.planet_frame(home);
    let boulder_pos = pad_origin
        + pad_right * super::super::foundry::FOUNDRY_X
        + pad_up * (SILL_TOP + ORE_BOULDER_HALF + 0.04);
    let boulder_id = PhysicsId::new(44_095);
    let wood = insert_gantry_part(
        &mut state,
        boulder_id,
        Vec2::splat(ORE_BOULDER_HALF),
        0.075,
        0.85,
        boulder_pos,
        rotation_for_direction(pad_up),
        frame,
    )
    .expect("stage 75 kg ore boulder");
    let body = wood.body;
    {
        let heavy = state.world.terrain.heavy_launch_mut(0).unwrap();
        heavy.feedstock.push(wood);
        heavy.ore_boulders.insert(boulder_id);
    }
    for _ in 0..25 {
        SurfaceSortieScenario::step(&mut state, &[], STEP);
    }

    let before_smelt = state.heavy_launch(0).unwrap().foundry.unwrap();
    assert_eq!(
        before_smelt.active_recipe,
        Some(FoundryRecipe::MineralIngot)
    );
    assert!(before_smelt.ore_ready);

    // Hold RB / J for 1.6 s to smelt the 75 kg ore boulder into base minerals.
    let energy_before = state.spaceling_snapshot(0).unwrap().energy;
    for _ in 0..100 {
        let actions = SurfaceSortieAction::default().with_launch(PlayerId::PLAYER_1, true, false);
        SurfaceSortieScenario::step(&mut state, &actions, STEP);
        if state.world.physics.world.motion(body).is_none() {
            break;
        }
    }
    assert!(
        state.world.physics.world.motion(body).is_none(),
        "75 kg ore boulder must be physically consumed"
    );
    let energy_after = state.spaceling_snapshot(0).unwrap().energy;
    assert!(
        energy_after < energy_before - 0.10,
        "induction pour must consume real suit energy: {energy_before} -> {energy_after}"
    );
    let stores = state.base_project(home).unwrap().stores.unwrap();
    assert!(
        stores.minerals.amount >= 25.0,
        "smelting MineralIngot must credit +25 minerals into base stores: {:?}",
        stores.minerals
    );
    assert!(
        (stores.minerals.amount + stores.minerals.spent - stores.minerals.credited).abs() < 1e-6,
        "base ledger accounting must stay exact: {:?}",
        stores.minerals
    );
    let after_smelt = state.heavy_launch(0).unwrap().foundry.unwrap();
    assert!((after_smelt.minerals_smelted - 25.0).abs() < 1e-4);
}

#[test]
fn planetary_start_anchored_foundry_doubles_ship_rebuild_speed_until_unbolted() {
    let mut base_state = SurfaceSortieScenario::init_material_match(42);
    assert!(base_state.enable_planetary_start());
    let home = base_state.world.terrain.heavy_launch(0).unwrap().planet;

    // Anchor seat 0's Field Foundry first, then walk cleanly off the 1.7 m hearth
    // onto bare planetary bedrock, stop cleanly, and raise seat 0's homeworld flag.
    let stop = SurfaceSortieAction::default().with_launch(PlayerId::PLAYER_1, false, false);
    let mut launcher = base_state.foundry_controller_for(0).unwrap();
    for _ in 0..600 {
        let actions = base_state.foundry_actions(&mut launcher).unwrap();
        SurfaceSortieScenario::step(&mut base_state, &actions, STEP);
        if base_state
            .heavy_launch(0)
            .unwrap()
            .foundry
            .unwrap()
            .anchored
        {
            break;
        }
    }
    assert!(
        base_state
            .heavy_launch(0)
            .unwrap()
            .foundry
            .unwrap()
            .anchored
    );
    for _ in 0..80 {
        let actions = [SurfaceSortieAction {
            horizontal: -0.8,
            ..Default::default()
        }
        .encode(PlayerId::PLAYER_1)];
        SurfaceSortieScenario::step(&mut base_state, &actions, STEP);
    }
    let claim = [SurfaceSortieAction {
        claim_held: true,
        ..Default::default()
    }
    .encode(PlayerId::PLAYER_1)];
    for _ in 0..300 {
        SurfaceSortieScenario::step(&mut base_state, &claim, STEP);
        if base_state.committed_owner(home) == Some(PlayerId::PLAYER_1) {
            break;
        }
    }
    assert_eq!(
        base_state.committed_owner(home),
        Some(PlayerId::PLAYER_1),
        "claim={:?}, snap={:?}",
        base_state.claim_observation(home, 0),
        base_state.spaceling_snapshot(0),
    );

    // Before achieving first scratch-built spaceflight, standing still on the
    // claimed homeworld must NOT trigger SurfaceRecovery to conjure a free ship.
    for _ in 0..300 {
        SurfaceSortieScenario::step(&mut base_state, &stop, STEP);
    }
    assert!(
        base_state.world.ships[0].dead,
        "SurfaceRecovery must remain locked until first spaceflight is achieved"
    );
    assert_eq!(base_state.observation(0).recovery.unwrap().rebuilds, 0);

    // Simulate post-launch combat ship loss (after achieving spaceflight):
    // Branch B: intact anchored foundry -> 2x (4.0 s) foundry-assisted rebuild.
    base_state
        .world
        .terrain
        .heavy_launch_mut(0)
        .unwrap()
        .boarded_once = true;
    let mut anchored = base_state;
    // Branch A: identical footing with foundry anchor broken -> standard 8.0 s rebuild.
    let mut unanchored = anchored.clone();
    let foot = unanchored
        .world
        .terrain
        .heavy_launch(0)
        .unwrap()
        .foundry
        .as_ref()
        .unwrap()
        .hearth
        .foot;
    assert!(unanchored.world.physics.world.remove_connection(foot));

    for s in [&mut unanchored, &mut anchored] {
        let vehicle = s.pilots[0].vehicle.0;
        let tick = s.tick();
        s.world.ships[vehicle].dead = true;
        let ship = &mut s.world.ships[vehicle];
        s.pilots[0].vehicle_destroyed(ship, tick);
    }

    // Step 4.5 seconds (`270` ticks): the anchored-foundry seat completes its
    // 4.0 s rebuild (or enters placement), while the unanchored seat is only
    // ~56% through its 8.0 s rebuild.
    let mut saw_foundry_hud = false;
    let mut unbolted_drops_to_8s = false;
    for tick in 0..270 {
        SurfaceSortieScenario::step(&mut anchored, &stop, STEP);
        SurfaceSortieScenario::step(&mut unanchored, &stop, STEP);
        if tick == 60 {
            let rec_a = anchored.observation(0).recovery.unwrap();
            let rec_u = unanchored.observation(0).recovery.unwrap();
            assert!(rec_a.foundry_assisted);
            assert!((rec_a.rebuild_required_seconds - 4.0).abs() < 1e-4);
            assert!(!rec_u.foundry_assisted);
            assert!((rec_u.rebuild_required_seconds - 8.0).abs() < 1e-4);
            assert!(rec_a.rebuild_progress > rec_u.rebuild_progress * 1.7);
            let hud = anchored.player_hud_for_viewer(0);
            saw_foundry_hud = hud
                .prompt
                .as_ref()
                .is_some_and(|p| p.title.contains("Foundry-assisted rebuild"));

            // Fork at 1 s and unbolt the foundry anchor: rebuild must drop back to 8.0 s.
            let mut raided = anchored.clone();
            let foot = raided
                .world
                .terrain
                .heavy_launch(0)
                .unwrap()
                .foundry
                .as_ref()
                .unwrap()
                .hearth
                .foot;
            assert!(raided.world.physics.world.remove_connection(foot));
            SurfaceSortieScenario::step(&mut raided, &stop, STEP);
            let rec_r = raided.observation(0).recovery.unwrap();
            unbolted_drops_to_8s =
                !rec_r.foundry_assisted && (rec_r.rebuild_required_seconds - 8.0).abs() < 1e-4;
        }
    }
    assert!(
        saw_foundry_hud,
        "HUD must show Foundry-assisted rebuild cue"
    );
    assert!(
        unbolted_drops_to_8s,
        "unbolting the foundry mid-rebuild must drop rebuild speed back to 8.0 s"
    );
    let rec_u_end = unanchored.observation(0).recovery.unwrap();
    assert_eq!(
        rec_u_end.rebuilds, 0,
        "unanchored 8s rebuild must not finish at 4.5 s"
    );
    let rec_a_end = anchored.observation(0).recovery.unwrap();
    assert!(
        rec_a_end.rebuilds >= 1 || rec_a_end.rebuild_progress >= 0.99,
        "anchored 4s foundry-assisted rebuild must reach completion by 4.5 s: {rec_a_end:?}"
    );
}

#[test]
fn planetary_start_hud_reports_stage_badge_launch_window_and_rival_in_orbit() {
    let mut state = SurfaceSortieScenario::init_material_match(42);
    assert!(state.enable_planetary_start());

    let obs0 = state.heavy_launch(0).unwrap();
    assert!(!obs0.rival_in_orbit);
    assert!(obs0.scratch_ship && obs0.target_ship.is_none());
    let hud0 = state.player_hud_for_viewer(0);
    assert_eq!(hud0.note, "Launch pad active");
    assert!(
        hud0.prompt
            .as_ref()
            .is_some_and(|p| p.title.starts_with("[1/6] ")),
        "expected [1/6] stage tag on initial pad prompt: {:?}",
        hud0.prompt
    );

    // Put rival seat 1 aboard its commissioned starship and check seat 0's alert.
    state.world.ships[1].dead = false;
    state.world.ships[1].life = state.world.ships[1].life_max;
    state.world.ships[1].form = ShipForm::Ship;
    assert!(state.pilots[1].board(Occupancy::Ship).is_some());
    let obs0_after = state.heavy_launch(0).unwrap();
    assert!(obs0_after.rival_in_orbit);
    let hud0_after = state.player_hud_for_viewer(0);
    assert!(
        hud0_after.note.contains("RIVAL IN ORBIT"),
        "expected RIVAL IN ORBIT alert in seat 0 HUD note, got {:?}",
        hud0_after.note
    );
}

#[test]
fn planetary_start_scratch_deploy_refuses_ground_or_atmosphere_and_reforges_lost_core() {
    let mut state = SurfaceSortieScenario::init_material_match(42);
    state.enable_seeded_atmospheres(42);
    state.enable_seeded_planet_water(42);
    assert!(state.enable_planetary_start());

    // On the ground at tick 0, stage separation must be refused cleanly.
    assert!(!state.scratch_deploy_ready(1));
    assert!(!state.try_deploy_scratch_starship(1));

    // Advance seat 1 autonomously until it mounts its forged 45 kg StarshipCore
    // and lifts off into powered ascent inside the atmosphere.
    let mut launcher = state.foundry_controller_for(1).unwrap();
    let mut saw_airborne_refused = false;
    let mut saw_deploy_hud = false;
    let mut deployed = false;
    for _ in 0..22_000 {
        let actions = state.foundry_actions(&mut launcher).unwrap();
        SurfaceSortieScenario::step(&mut state, &actions, STEP);
        let obs = state.heavy_launch(1).unwrap();
        if obs.airborne && !obs.scratch_deploy_ready && !obs.boarded {
            assert!(!state.try_deploy_scratch_starship(1));
            saw_airborne_refused = true;
        }
        if obs.scratch_deploy_ready && !obs.boarded {
            let hud = state.player_hud_for_viewer(1);
            saw_deploy_hud |= hud
                .prompt
                .as_ref()
                .is_some_and(|p| p.title.contains("[6/6] SPACE CLEAR"));
        }
        if obs.boarded {
            deployed = true;
            break;
        }
    }
    assert!(
        saw_airborne_refused,
        "deployment must be refused while climbing inside the atmosphere"
    );
    assert!(
        saw_deploy_hud,
        "HUD must display [6/6] SPACE CLEAR once clear of the atmosphere"
    );
    assert!(deployed, "seat 1 must deploy its scratch-built starship");
    assert!(state.world.ships[1].weapon_supply().is_some());
    assert!(!state.world.ships[1].dead && !state.world.ships[1].fragmented);
}

#[test]
fn planetary_start_foundry_canopy_intercepts_orbital_fire_and_shatters_when_destroyed() {
    let mut state = SurfaceSortieScenario::init_material_match(42);
    assert!(state.enable_planetary_start());
    let home = state.world.terrain.heavy_launch(0).unwrap().planet;

    // Anchor seat 0's Field Foundry and left rail sill so the pilot can stand
    // cleanly on `LEFT_SILL` while pouring the overhead canopy.
    let mut launcher = state.foundry_controller_for(0).unwrap();
    for _ in 0..1_200 {
        let actions = state.foundry_actions(&mut launcher).unwrap();
        SurfaceSortieScenario::step(&mut state, &actions, STEP);
        let obs = state.heavy_launch(0).unwrap();
        if obs.foundry.unwrap().anchored && obs.sills[0].is_some() {
            break;
        }
    }
    assert!(state.heavy_launch(0).unwrap().foundry.unwrap().anchored);
    assert!(state.heavy_launch(0).unwrap().sills[0].is_some());

    // Stage a real 75 kg golden ORE boulder atop the anchored hearth and select
    // `FoundryRecipe::FoundryCanopy`.
    let (pad_origin, pad_up, pad_right) = state.heavy_pad_pose_for(0).unwrap();
    let frame = state.planet_frame(home);
    let boulder_pos = pad_origin
        + pad_right * super::super::foundry::FOUNDRY_X
        + pad_up * (SILL_TOP + ORE_BOULDER_HALF + 0.04);
    let boulder_id = PhysicsId::new(44_096);
    let wood = insert_gantry_part(
        &mut state,
        boulder_id,
        Vec2::splat(ORE_BOULDER_HALF),
        0.075,
        0.85,
        boulder_pos,
        rotation_for_direction(pad_up),
        frame,
    )
    .expect("stage 75 kg ore boulder");
    {
        let heavy = state.world.terrain.heavy_launch_mut(0).unwrap();
        heavy.feedstock.push(wood);
        heavy.ore_boulders.insert(boulder_id);
        heavy.foundry.as_mut().unwrap().selected_recipe = Some(FoundryRecipe::FoundryCanopy);
    }
    for _ in 0..25 {
        SurfaceSortieScenario::step(&mut state, &[], STEP);
    }
    let before = state.heavy_launch(0).unwrap();
    assert_eq!(
        before.foundry.unwrap().active_recipe,
        Some(FoundryRecipe::FoundryCanopy)
    );
    assert!(before.foundry.unwrap().ore_ready);
    assert!(before.foundry.unwrap().bed_clear);

    // Hold RB / J for 1.6 s to pour the 72 kg alloy blast canopy overhead.
    for _ in 0..105 {
        let actions = SurfaceSortieAction::default().with_launch(PlayerId::PLAYER_1, true, false);
        SurfaceSortieScenario::step(&mut state, &actions, STEP);
        if state.heavy_launch(0).unwrap().canopy.is_some() {
            break;
        }
    }
    let after_cast = state.heavy_launch(0).unwrap();
    let canopy = after_cast
        .canopy
        .expect("FoundryCanopy must be cast and structurally mounted");
    assert!(canopy.anchored, "canopy must bolt structurally to foundry");
    assert!((canopy.health - defense::CANOPY_MAX_HEALTH).abs() < 1e-4);
    let canopy_mass = state
        .world
        .physics
        .world
        .body_mass(physics::primary_body(
            state
                .world
                .terrain
                .heavy_launch(0)
                .unwrap()
                .ids
                .foundry_canopy,
        ))
        .expect("canopy rigid body mass");
    assert!(
        (canopy_mass - 0.072).abs() < 0.002,
        "canopy mass must be 72 kg, got {canopy_mass:.4} t"
    );
    let hud_note = state.player_hud_for_viewer(0).note;
    assert!(
        hud_note.contains("Canopy 100%"),
        "HUD should report intact canopy armor, got {hud_note:?}"
    );

    // Move seat 0 pilot directly underneath the canopy atop the foundry hearth
    // so an unobstructed downward beam/shell would otherwise hit the pilot.
    let (pad_origin, pad_up, pad_right) = state.heavy_pad_pose_for(0).unwrap();
    let frame = state.planet_frame(home);
    let under_pos = pad_origin
        + pad_right * super::super::foundry::FOUNDRY_X
        + pad_up * (SILL_TOP + SurfaceSortieState::spec().half_height() + 0.03);
    let pilot_body = state.pilots[0].body().unwrap().body();
    assert!(state.world.physics.world.set_pose(
        pilot_body,
        under_pos,
        rotation_for_direction(pad_up),
        true
    ));
    state.world.physics.world.set_velocity(
        pilot_body,
        motion::point_velocity(frame, under_pos),
        frame.angular_velocity,
        true,
    );

    // Position hostile seat 1's live ship 26 m straight above the foundry roof,
    // pointing straight down through the canopy toward the pilot underneath.
    let canopy_pos = state.heavy_launch(0).unwrap().canopy.unwrap().position;
    let ship_center = canopy_pos + pad_up * 26.0;
    let down = -pad_up;
    {
        let _ = state.pilots[1].board(Occupancy::Ship);
        state
            .world
            .physics
            .world
            .remove_entity(pilot_physics_id(PlayerId::PLAYER_2));
        let ship = &mut state.world.ships[1];
        ship.dead = false;
        ship.fragmented = false;
        ship.life = ship.life_max;
        ship.form = ShipForm::Ship;
        ship.position = ship_center - SHIP_PIVOT;
        ship.velocity = frame.linear_velocity;
        ship.direction = down;
        ship.rotation_radians = rotation_for_direction(down);
        ship.omega = 0.0;
    }
    state
        .world
        .physics
        .reconcile_surface_vehicle(1, &state.world.ships[1]);
    state.pilots[1].controls_armed = true;

    let pilot_health_before = state.observation(0).pilot_vitals.unwrap().health;

    // 1. Fire hostile ship laser straight down for 20 ticks: the beam must
    //    terminate on the canopy roof, damage the canopy's armor, and leave
    //    the sheltered pilot underneath completely unharmed.
    let fire_laser = [combat::SurfaceWeaponAction {
        laser: true,
        cannon: false,
    }
    .encode(PlayerId::PLAYER_2)];
    for _ in 0..20 {
        // Keep the raider aimed straight down above the rotating canopy.
        let c_pos = state.heavy_launch(0).unwrap().canopy.unwrap().position;
        let (_, up, _) = state.heavy_pad_pose_for(0).unwrap();
        let f = state.planet_frame(home);
        let s = &mut state.world.ships[1];
        s.position = c_pos + up * 26.0 - SHIP_PIVOT;
        s.velocity = f.linear_velocity;
        s.direction = -up;
        s.rotation_radians = rotation_for_direction(-up);
        s.omega = 0.0;
        state
            .world
            .physics
            .reconcile_surface_vehicle(1, &state.world.ships[1]);
        SurfaceSortieScenario::step(&mut state, &fire_laser, STEP);
    }
    let after_laser = state.heavy_launch(0).unwrap().canopy.unwrap();
    assert!(
        after_laser.health < defense::CANOPY_MAX_HEALTH - 1.0,
        "canopy must absorb real laser armor damage: {:.2}/{:.2}",
        after_laser.health,
        after_laser.max_health
    );
    assert_eq!(
        state.observation(0).pilot_vitals.unwrap().health,
        pilot_health_before,
        "sheltered pilot underneath FoundryCanopy must take zero laser damage"
    );

    // Turn off seat 1's laser and park its ship clear before firing direct shells
    // (otherwise the still-active beam intercepts its own shell in midair).
    let cease_fire = [combat::SurfaceWeaponAction {
        laser: false,
        cannon: false,
    }
    .encode(PlayerId::PLAYER_2)];
    {
        let (_, up, _) = state.heavy_pad_pose_for(0).unwrap();
        let c_pos = state.heavy_launch(0).unwrap().canopy.unwrap().position;
        state.world.ships[1].position = c_pos + up * 90.0 - SHIP_PIVOT;
        state.world.ships[1].set_laser(false);
        state.world.ships[1].laser_beam = None;
        state
            .world
            .physics
            .reconcile_surface_vehicle(1, &state.world.ships[1]);
    }
    SurfaceSortieScenario::step(&mut state, &cease_fire, STEP);

    // 2. Fire direct Spacewars cannon shells straight down onto the canopy roof:
    //    first shell damages canopy and stops dead above the pilot; repeated
    //    direct shells shatter the canopy into real DebrisKind::Fragment shards.
    let mut shattered = false;
    let mut fragments_spawned = 0usize;
    for shot in 0..5 {
        let Some(c) = state.heavy_launch(0).unwrap().canopy else {
            shattered = true;
            break;
        };
        let (_, up, _) = state.heavy_pad_pose_for(0).unwrap();
        let canopy_vel = state
            .world
            .physics
            .world
            .motion(physics::primary_body(
                state
                    .world
                    .terrain
                    .heavy_launch(0)
                    .unwrap()
                    .ids
                    .foundry_canopy,
            ))
            .map_or_else(
                || motion::point_velocity(state.planet_frame(home), c.position),
                |m| m.linear_velocity,
            );
        let mut shell = DebrisState::new_shell(
            1,
            state.tick(),
            c.position + up * 10.0,
            canopy_vel - up * 220.0,
            0.0,
        );
        shell.inertial_mass = Some(crate::weapons::ROUND_MASS);
        let frags_before = state
            .world
            .debris
            .iter()
            .filter(|d| d.kind == DebrisKind::Fragment)
            .count();
        state.world.debris.push(shell);
        for _ in 0..10 {
            SurfaceSortieScenario::step(&mut state, &cease_fire, STEP);
        }
        let frags_after = state
            .world
            .debris
            .iter()
            .filter(|d| d.kind == DebrisKind::Fragment)
            .count();
        if shot == 0 {
            let mid = state
                .heavy_launch(0)
                .unwrap()
                .canopy
                .expect("canopy must survive the first direct cannon shell");
            assert!(
                mid.health < after_laser.health - 40.0,
                "direct shell must deal ~45 HP armor damage: {:.1} -> {:.1}",
                after_laser.health,
                mid.health
            );
            assert_eq!(
                state.observation(0).pilot_vitals.unwrap().health,
                pilot_health_before,
                "canopy must stop the direct cannon shell above the sheltered pilot"
            );
        }
        if state.heavy_launch(0).unwrap().canopy.is_none() {
            shattered = true;
            fragments_spawned = frags_after.saturating_sub(frags_before);
            break;
        }
    }
    assert!(
        shattered,
        "sustained direct orbital fire must shatter FoundryCanopy at 0 HP: canopy={:?}",
        state.heavy_launch(0).and_then(|o| o.canopy)
    );
    assert!(
        fragments_spawned >= 2,
        "shattering FoundryCanopy must burst real DebrisKind::Fragment shards, got {fragments_spawned}"
    );
    assert!(
        state
            .world
            .physics
            .world
            .motion(physics::primary_body(
                state
                    .world
                    .terrain
                    .heavy_launch(0)
                    .unwrap()
                    .ids
                    .foundry_canopy,
            ))
            .is_none(),
        "shattered canopy body must be removed so a replacement can be forged"
    );
}

#[test]
fn planetary_start_defense_turret_anchors_tracks_fires_real_shells_and_disarms_if_cratered() {
    let mut state = SurfaceSortieScenario::init_material_match(42);
    assert!(state.enable_planetary_start());
    let home = state.world.terrain.heavy_launch(0).unwrap().planet;

    // Anchor seat 0's Field Foundry and left rail sill.
    let mut launcher = state.foundry_controller_for(0).unwrap();
    for _ in 0..1_200 {
        let actions = state.foundry_actions(&mut launcher).unwrap();
        SurfaceSortieScenario::step(&mut state, &actions, STEP);
        let obs = state.heavy_launch(0).unwrap();
        if obs.foundry.unwrap().anchored && obs.sills[0].is_some() {
            break;
        }
    }

    // Stage a real 75 kg golden ORE boulder and smelt `DefenseTurret`.
    let (pad_origin, pad_up, pad_right) = state.heavy_pad_pose_for(0).unwrap();
    let frame = state.planet_frame(home);
    let boulder_pos = pad_origin
        + pad_right * super::super::foundry::FOUNDRY_X
        + pad_up * (SILL_TOP + ORE_BOULDER_HALF + 0.04);
    let boulder_id = PhysicsId::new(44_097);
    let wood = insert_gantry_part(
        &mut state,
        boulder_id,
        Vec2::splat(ORE_BOULDER_HALF),
        0.075,
        0.85,
        boulder_pos,
        rotation_for_direction(pad_up),
        frame,
    )
    .expect("stage 75 kg ore boulder");
    {
        let heavy = state.world.terrain.heavy_launch_mut(0).unwrap();
        heavy.feedstock.push(wood);
        heavy.ore_boulders.insert(boulder_id);
        heavy.foundry.as_mut().unwrap().selected_recipe = Some(FoundryRecipe::DefenseTurret);
    }
    for _ in 0..25 {
        SurfaceSortieScenario::step(&mut state, &[], STEP);
    }
    for _ in 0..105 {
        let actions = SurfaceSortieAction::default().with_launch(PlayerId::PLAYER_1, true, false);
        SurfaceSortieScenario::step(&mut state, &actions, STEP);
        if state.heavy_launch(0).unwrap().turret.is_some() {
            break;
        }
    }
    let cast_turret = state
        .heavy_launch(0)
        .unwrap()
        .turret
        .expect("DefenseTurret must be cast onto hearth");
    assert!(
        !cast_turret.anchored,
        "freshly cast turret on hearth must start unanchored"
    );

    // Put hostile seat 1's live ship 36 m directly overhead: unanchored turret
    // MUST refuse to fire!
    let place_raider = |state: &mut SurfaceSortieState, offset_up: f32, offset_right: f32| {
        let (_, up, right) = state.heavy_pad_pose_for(0).unwrap();
        let f = state.planet_frame(home);
        let t_pos = state.heavy_launch(0).unwrap().turret.unwrap().position;
        if state.pilots[1].on_foot() {
            let _ = state.pilots[1].board(Occupancy::Ship);
            state
                .world
                .physics
                .world
                .remove_entity(pilot_physics_id(PlayerId::PLAYER_2));
        }
        let s = &mut state.world.ships[1];
        s.dead = false;
        s.fragmented = false;
        s.form = ShipForm::Ship;
        s.position = t_pos + up * offset_up + right * offset_right - SHIP_PIVOT;
        s.velocity = f.linear_velocity;
        s.direction = -up;
        s.rotation_radians = rotation_for_direction(-up);
        s.omega = 0.0;
        state
            .world
            .physics
            .reconcile_surface_vehicle(1, &state.world.ships[1]);
    };
    state.world.ships[1].life = state.world.ships[1].life_max;
    place_raider(&mut state, 36.0, 0.0);
    for _ in 0..90 {
        place_raider(&mut state, 36.0, 0.0);
        SurfaceSortieScenario::step(&mut state, &[], STEP);
    }
    assert_eq!(
        state.heavy_launch(0).unwrap().turret.unwrap().shots_fired,
        0,
        "unanchored turret must NEVER fire"
    );

    // Park hostile raider safely in orbit around planet 2 (keeping
    // `rival_in_orbit` true without falling into the Sun or ending the match)
    // while FoundryLauncher carries the 72 kg turret onto bedrock and bolts it.
    state
        .world
        .terrain
        .heavy_launch_mut(0)
        .unwrap()
        .canopy_casts = defense::MAX_AUTO_DEFENSE_CASTS;
    let park_raider_safe = |state: &mut SurfaceSortieState| {
        let p2 = state.world.planets[2];
        let f2 = state.planet_frame(2);
        let s = &mut state.world.ships[1];
        s.dead = false;
        s.fragmented = false;
        s.life = s.life_max;
        s.form = ShipForm::Ship;
        s.position = p2.position + Vec2::Y * (p2.radius + 70.0) - SHIP_PIVOT;
        s.velocity = f2.linear_velocity;
        s.omega = 0.0;
        state
            .world
            .physics
            .reconcile_surface_vehicle(1, &state.world.ships[1]);
    };
    park_raider_safe(&mut state);
    let mut deploy_bot = state.foundry_controller_for(0).unwrap();
    for _ in 0..3_600 {
        park_raider_safe(&mut state);
        let actions = state.foundry_actions(&mut deploy_bot).unwrap();
        SurfaceSortieScenario::step(&mut state, &actions, STEP);
        if state
            .heavy_launch(0)
            .unwrap()
            .turret
            .is_some_and(|t| t.anchored)
        {
            break;
        }
    }
    let bolted = state.heavy_launch(0).unwrap().turret.unwrap();
    assert!(
        bolted.anchored && bolted.pin.is_some(),
        "FoundryLauncher must carry and bedrock-anchor DefenseTurret: stage={:?}, turret={bolted:?}",
        deploy_bot.stage(),
    );
    assert!(
        state.player_hud_for_viewer(0).note.contains("Turret armed"),
        "HUD must show Turret armed once bolted: {:?}",
        state.player_hud_for_viewer(0).note
    );

    // Test horizon / terrain occlusion refusal: hostile ship tucked below the
    // planet horizon behind rock must NEVER be fired at.
    let shots_before_occluded = state.heavy_launch(0).unwrap().turret.unwrap().shots_fired;
    for _ in 0..60 {
        place_raider(&mut state, -25.0, -35.0);
        SurfaceSortieScenario::step(&mut state, &[], STEP);
    }
    assert_eq!(
        state.heavy_launch(0).unwrap().turret.unwrap().shots_fired,
        shots_before_occluded,
        "turret must hold fire when target is below horizon / occluded by terrain"
    );

    // Now hover hostile seat 1's ship 34 m directly overhead in clear sky:
    // turret must track, fire real ground cannon rounds, and damage the ship!
    state.world.ships[1].life = state.world.ships[1].life_max;
    let ship_life_before = state.world.ships[1].life;
    let mut saw_turret_shell = false;
    for _ in 0..200 {
        place_raider(&mut state, 34.0, 2.0);
        SurfaceSortieScenario::step(&mut state, &[], STEP);
        if state
            .world
            .debris
            .iter()
            .any(|d| d.kind == DebrisKind::Shell && d.turret_round && !d.dead)
        {
            saw_turret_shell = true;
        }
    }
    let after_fire = state.heavy_launch(0).unwrap().turret.unwrap();
    assert!(
        after_fire.shots_fired >= 2,
        "anchored turret must fire multiple cannon rounds at overhead raider, got {}",
        after_fire.shots_fired
    );
    assert!(
        saw_turret_shell,
        "turret must spawn real DebrisKind::Shell ground cannon rounds"
    );
    assert!(
        state.world.ships[1].life < ship_life_before,
        "turret shells must deal real kinetic/blast damage to raiding ship: {:.1} -> {:.1}",
        ship_life_before,
        state.world.ships[1].life
    );

    // Crater the bedrock directly beneath `turret.pin`: canonical terrain
    // release must sever the HULL bolt and immediately disarm the turret.
    let pin_world = after_fire.pin.expect("anchored turret pin");
    let frame = state.planet_frame(home);
    let pin_local = (pin_world - frame.position).rotate_radians(-frame.angle);
    let cell = state
        .world
        .terrain
        .planets
        .get(&home)
        .unwrap()
        .field
        .local_to_cell(pin_local)
        .expect("bedrock cell beneath turret pin");
    state
        .world
        .queue_planet_edit(
            home,
            TerrainEdit {
                brush: Brush::Circle {
                    center: cell,
                    radius: 2,
                },
                mode: EditMode::Remove,
            },
        )
        .expect("queue crater under turret");
    for _ in 0..5 {
        SurfaceSortieScenario::step(&mut state, &[], STEP);
    }
    let disarmed = state.heavy_launch(0).unwrap().turret.unwrap();
    assert!(
        !disarmed.anchored,
        "cratering bedrock under turret must release its HULL pin via canonical terrain release"
    );
    let shots_after_crater = disarmed.shots_fired;
    for _ in 0..110 {
        place_raider(&mut state, 34.0, 0.0);
        SurfaceSortieScenario::step(&mut state, &[], STEP);
    }
    assert_eq!(
        state.heavy_launch(0).unwrap().turret.unwrap().shots_fired,
        shots_after_crater,
        "cratered unbolted turret must stay completely disarmed"
    );
}

#[test]
fn planetary_start_engineer_reactively_fortifies_when_rival_reaches_orbit() {
    let mut state = SurfaceSortieScenario::init_material_match(42);
    state.enable_seeded_atmospheres(42);
    state.enable_seeded_planet_water(42);
    assert!(state.enable_planetary_start());

    // Place hostile seat 1 aboard a live ship in orbit near planet 2 so
    // `rival_in_orbit` is true for seat 0 from early in its build.
    let p2 = state.world.planets[2];
    let p2_vel = state.planet_frame(2).linear_velocity;
    let _ = state.pilots[1].board(Occupancy::Ship);
    state
        .world
        .physics
        .world
        .remove_entity(pilot_physics_id(PlayerId::PLAYER_2));
    {
        let ship = &mut state.world.ships[1];
        ship.dead = false;
        ship.fragmented = false;
        ship.life = ship.life_max;
        ship.form = ShipForm::Ship;
        ship.position = p2.position + Vec2::Y * (p2.radius + 70.0) - SHIP_PIVOT;
        ship.velocity = p2_vel;
    }
    state
        .world
        .physics
        .reconcile_surface_vehicle(1, &state.world.ships[1]);

    let mut launcher = state
        .foundry_controller_for(0)
        .expect("seat 0 foundry launcher");
    let mut saw_canopy = false;
    let mut saw_turret_anchored = false;
    let mut deployed = false;

    for tick in 0..54_000 {
        // Keep rival seat 1 safely parked in orbit around planet 2.
        let p2_now = state.world.planets[2];
        let f2 = state.planet_frame(2);
        state.world.ships[1].position =
            p2_now.position + Vec2::Y * (p2_now.radius + 70.0) - SHIP_PIVOT;
        state.world.ships[1].velocity = f2.linear_velocity;
        state
            .world
            .physics
            .reconcile_surface_vehicle(1, &state.world.ships[1]);

        let actions = state.foundry_actions(&mut launcher).unwrap();
        SurfaceSortieScenario::step(&mut state, &actions, STEP);
        let obs = state.heavy_launch(0).unwrap();
        saw_canopy |= obs.canopy.is_some_and(|c| c.anchored);
        saw_turret_anchored |= obs.turret.is_some_and(|t| t.anchored);
        if obs.boarded {
            deployed = true;
            break;
        }
        assert_ne!(
            launcher.stage(),
            FoundryStage::Stopped,
            "seat 0 halted at tick {tick} while fortifying & launching: t_loc={:?}, p_loc={:?}, obs={obs:?}",
            obs.turret
                .and_then(|t| state.heavy_pad_pose_for(0).map(|(o, u, r)| {
                    let d = t.position - o;
                    Vec2::new(d.dot(r), d.dot(u))
                })),
            state
                .spaceling_snapshot(0)
                .and_then(|s| state.heavy_pad_pose_for(0).map(|(o, u, r)| {
                    let d = s.motion.position - o;
                    (
                        Vec2::new(d.dot(r), d.dot(u)),
                        s.grounded(),
                        s.support.map(|x| x.collider.entity),
                    )
                })),
        );
    }
    assert!(
        saw_canopy,
        "engineer must reactively forge and mount FoundryCanopy when rival reaches orbit"
    );
    assert!(
        saw_turret_anchored,
        "engineer must reactively forge, carry, and bedrock-anchor DefenseTurret when rival reaches orbit"
    );
    assert!(
        deployed,
        "fortified engineer must still complete its scratch-built StarshipCore launch and commission its starship: stage={:?}, obs={:?}",
        launcher.stage(),
        state.heavy_launch(0)
    );
}

#[test]
fn planetary_start_diegetic_guides_minimap_and_alignment_prompts_respond_honestly() {
    use engine_common::RenderPrimitive;

    let count_flak_rings = |frame: &engine_common::RenderFrame| -> usize {
        frame
            .layers
            .iter()
            .flat_map(|layer| &layer.primitives)
            .filter(|prim| {
                matches!(
                    prim,
                    RenderPrimitive::Circle(c)
                        if (c.radius - defense::TURRET_RANGE).abs() < 0.5
                )
            })
            .count()
    };

    // Standard `Start: Ships` minimap must have zero Planetary Start flak rings.
    let standard = SurfaceSortieScenario::init_material_match(42);
    let std_map = SurfaceSortieScenario::minimap_frame(&standard, 0, 16.0 / 9.0);
    assert_eq!(count_flak_rings(&std_map), 0);

    // Planetary Start match with rival Seat 1 in orbit on Planet 2 so Seat 0
    // runs the full foundry + gantry + trench + canopy + turret progression.
    let mut state = SurfaceSortieScenario::init_material_match(42);
    state.enable_seeded_atmospheres(42);
    state.enable_seeded_planet_water(42);
    assert!(state.enable_planetary_start());

    let p2 = state.world.planets[2];
    let p2_vel = state.planet_frame(2).linear_velocity;
    let _ = state.pilots[1].board(Occupancy::Ship);
    state
        .world
        .physics
        .world
        .remove_entity(pilot_physics_id(PlayerId::PLAYER_2));
    {
        let ship = &mut state.world.ships[1];
        ship.dead = false;
        ship.fragmented = false;
        ship.life = ship.life_max;
        ship.form = ShipForm::Ship;
        ship.position = p2.position + Vec2::Y * (p2.radius + 70.0) - SHIP_PIVOT;
        ship.velocity = p2_vel;
    }
    state
        .world
        .physics
        .reconcile_surface_vehicle(1, &state.world.ships[1]);

    // Orbital Seat 1 immediately sees rival surface launch tactical note.
    let orbital_hud0 = state.player_hud(1);
    assert!(
        orbital_hud0.note.contains("Rival on surface"),
        "orbital pilot should see rival-on-surface cue, got {:?}",
        orbital_hud0.note
    );

    let mut launcher = state
        .foundry_controller_for(0)
        .expect("seat 0 foundry launcher");
    let mut saw_front_aligned_prompt = false;
    let mut saw_rear_aligned_prompt = false;
    let mut saw_deck_aligned_prompt = false;
    let mut saw_bedrock_ready_prompt = false;
    let mut saw_blueprint_lines = false;
    let mut turret_anchored = false;

    for tick in 0..38_000 {
        let p2_now = state.world.planets[2];
        let f2 = state.planet_frame(2);
        state.world.ships[1].position =
            p2_now.position + Vec2::Y * (p2_now.radius + 70.0) - SHIP_PIVOT;
        state.world.ships[1].velocity = f2.linear_velocity;
        state
            .world
            .physics
            .reconcile_surface_vehicle(1, &state.world.ships[1]);

        let actions = state.foundry_actions(&mut launcher).unwrap();
        SurfaceSortieScenario::step(&mut state, &actions, STEP);
        let obs = state.heavy_launch(0).unwrap();
        let hud = state.player_hud(0);
        if obs.pier_aligned[0]
            && hud
                .prompt
                .as_ref()
                .is_some_and(|p| p.title.contains("FRONT PIER ALIGNED"))
        {
            saw_front_aligned_prompt = true;
        }
        if obs.pier_aligned[1]
            && hud
                .prompt
                .as_ref()
                .is_some_and(|p| p.title.contains("REAR PIER ALIGNED"))
        {
            saw_rear_aligned_prompt = true;
        }
        if obs.deck_aligned
            && hud
                .prompt
                .as_ref()
                .is_some_and(|p| p.title.contains("TRUSS DECK ALIGNED"))
        {
            saw_deck_aligned_prompt = true;
        }
        if obs.turret.is_some_and(|t| !t.anchored && t.bedrock_ready)
            && hud
                .prompt
                .as_ref()
                .is_some_and(|p| p.title.contains("BEDROCK READY"))
        {
            saw_bedrock_ready_prompt = true;
        }
        if !saw_blueprint_lines
            && obs
                .foundry
                .is_some_and(|f| f.anchored && f.active_recipe.is_some())
            && tick % 60 == 0
        {
            let world_frame = super::super::render::frame(&state, 0);
            let layer8_count = world_frame
                .layers
                .iter()
                .find(|l| l.z == 8)
                .map_or(0, |l| l.primitives.len());
            if layer8_count >= 4 {
                saw_blueprint_lines = true;
            }
        }
        if obs.canopy.is_some_and(|c| c.anchored)
            && obs.turret.is_some_and(|t| t.anchored)
            && obs.deck_bolted
        {
            turret_anchored = true;
            break;
        }
    }

    assert!(
        saw_blueprint_lines,
        "anchored foundry should render diegetic mold blueprint lines on layer 8"
    );
    assert!(
        saw_front_aligned_prompt,
        "front pier alignment should surface FRONT PIER ALIGNED prompt"
    );
    assert!(
        saw_rear_aligned_prompt,
        "rear pier alignment should surface REAR PIER ALIGNED prompt"
    );
    assert!(
        saw_deck_aligned_prompt,
        "truss deck alignment should surface TRUSS DECK ALIGNED prompt"
    );
    assert!(
        saw_bedrock_ready_prompt,
        "unanchored defense turret on solid rock should surface BEDROCK READY prompt"
    );
    assert!(turret_anchored, "seat 0 should anchor canopy and turret");

    // Once DefenseTurret is anchored, minimap draws its 130 m anti-air flak ring.
    let armed_map = SurfaceSortieScenario::minimap_frame(&state, 1, 16.0 / 9.0);
    assert_eq!(
        count_flak_rings(&armed_map),
        1,
        "minimap must display 130 m anti-air flak ring for armed DefenseTurret"
    );

    // Move hostile Seat 1's orbital ship inside the 130 m flak envelope above
    // Seat 0's anchored DefenseTurret and verify live target-lock HUD + visuals.
    let mut saw_lock_cues = false;
    for _ in 0..90 {
        let obs0 = state.heavy_launch(0).unwrap();
        let t_pos = obs0.turret.unwrap().position;
        let p0 = state.world.planets[0];
        let up = (t_pos - p0.position).normalized();
        let f0 = state.planet_frame(0);
        state.world.ships[1].position = t_pos + up * 88.0 - SHIP_PIVOT;
        state.world.ships[1].velocity = f0.linear_velocity;
        state
            .world
            .physics
            .reconcile_surface_vehicle(1, &state.world.ships[1]);

        SurfaceSortieScenario::step(&mut state, &[], STEP);
        let obs0 = state.heavy_launch(0).unwrap();
        if obs0.turret.is_some_and(|t| {
            t.target_locked && t.locked_seat == Some(1) && t.target_position.is_some()
        }) {
            let hud0 = state.player_hud(0);
            let hud1 = state.player_hud(1);
            assert!(
                hud0.note.contains("UNDER ORBITAL RAID"),
                "defender HUD should warn UNDER ORBITAL RAID when turret locks raider, got {:?}",
                hud0.note
            );
            assert!(
                hud1.note.contains("AA TURRET LOCK"),
                "raiding orbital HUD note should warn AA TURRET LOCK, got {:?}",
                hud1.note
            );
            let p1 = hud1.prompt.expect("raider AA TURRET LOCK warning prompt");
            assert!(p1.warning && p1.title == "AA TURRET LOCK", "got {p1:?}");
            // Render both defender and raider frames cleanly while locked.
            let f_def = super::super::render::frame(&state, 0);
            let f_atk = super::super::render::frame(&state, 1);
            let map_locked = SurfaceSortieScenario::minimap_frame(&state, 1, 16.0 / 9.0);
            assert!(!f_def.layers.is_empty() && !f_atk.layers.is_empty());
            assert_eq!(count_flak_rings(&map_locked), 1);
            saw_lock_cues = true;
            break;
        }
    }
    assert!(
        saw_lock_cues,
        "expected anchored DefenseTurret to lock onto overhead hostile ship and emit HUD/minimap alerts"
    );
}

#[test]
fn planetary_start_four_seat_mixed_human_and_bot_renders_hud_and_minimap_cleanly() {
    let roster = match_rules::MatchRoster::teams(&[
        SideId::SIDE_1,
        SideId::SIDE_2,
        SideId::SIDE_1,
        SideId::SIDE_2,
    ]);
    let mut state = SurfaceSortieScenario::init_material_match_roster(42, roster);
    state.enable_seeded_atmospheres(42);
    state.enable_seeded_planet_water(42);
    assert!(state.enable_planetary_start());

    // Seat 0 stays human (idle on homeworld); Seats 1, 2, 3 run autonomous FoundryLaunchers.
    let mut bots: Vec<FoundryLauncher> = (1..4)
        .map(|seat| {
            state
                .foundry_controller_for(seat)
                .expect("bot seat foundry launcher")
        })
        .collect();

    for tick in 0..3_600 {
        let mut actions = Vec::new();
        for bot in &mut bots {
            if let Some(a) = state.foundry_actions(bot) {
                actions.extend(a);
            }
        }
        SurfaceSortieScenario::step(&mut state, &actions, STEP);
        for (idx, bot) in bots.iter().enumerate() {
            assert_ne!(
                bot.stage(),
                FoundryStage::Stopped,
                "4-seat bot {} halted at tick {tick}",
                idx + 1
            );
        }
    }

    // All 3 autonomous bots should have bolted their Field Foundry and begun quarrying.
    for seat in 1..4 {
        let obs = state.heavy_launch(seat).expect("bot launch site");
        assert!(
            obs.foundry.is_some_and(|f| f.anchored),
            "4-seat bot {seat} should have anchored its Field Foundry within 60 s"
        );
        assert!(
            obs.sills[0].is_some() && obs.sills[1].is_some(),
            "4-seat bot {seat} should have bolted both rail sills within 60 s"
        );
    }

    // Verify all 4 split-screen panes (world, minimap, HUD) render cleanly with zero panics.
    for seat in 0..4 {
        let hud = state.player_hud_for_viewer(seat);
        assert!(
            hud.prompt.is_some(),
            "seat {seat} should display an active Planetary Start stage prompt"
        );
        let world = super::super::render::frame(&state, seat);
        let map = SurfaceSortieScenario::minimap_frame(&state, seat, 16.0 / 9.0);
        assert!(
            world
                .layers
                .iter()
                .map(|l| l.primitives.len())
                .sum::<usize>()
                > 20,
            "seat {seat} world frame should render cleanly"
        );
        assert!(
            map.layers.iter().map(|l| l.primitives.len()).sum::<usize>() > 15,
            "seat {seat} minimap should render all 5 planets and 4 launch complexes"
        );
    }
}

#[test]
fn planetary_start_neutral_planets_have_dry_ore_and_landed_ship_field_repair_works_honestly() {
    let mut state = SurfaceSortieScenario::init_material_match(42);
    state.enable_seeded_atmospheres(42);
    state.enable_seeded_planet_water(42);
    assert!(state.enable_planetary_start());

    // Neutral Planet 1 (non-homeworld in 3-planet 1v1 match) must carry natural dry golden ORE.
    let home0 = state.world.terrain.heavy_launch(0).unwrap().planet;
    let home1 = state.world.terrain.heavy_launch(1).unwrap().planet;
    let neutral_planet = (0..state.world.planets.len())
        .find(|&p| p != home0 && p != home1)
        .expect("neutral planet in 3-planet match");
    let p_pos = state.world.planets[neutral_planet].position;
    let p_rad = state.world.planets[neutral_planet].radius;
    assert!(
        state
            .nearest_ore_cell_on_planet(neutral_planet, p_pos + Vec2::Y * p_rad)
            .is_some(),
        "Planetary Start must seed natural dry golden ORE on neutral expansion worlds"
    );

    // Anchor seat 0's homeworld Field Foundry using canonical FoundryLauncher.
    let mut bot0 = state.foundry_controller_for(0).expect("seat 0 foundry bot");
    for _ in 0..1_200 {
        let actions = state.foundry_actions(&mut bot0).unwrap_or_default();
        SurfaceSortieScenario::step(&mut state, &actions, STEP);
        if state.has_anchored_foundry_on(home0, 0) {
            break;
        }
    }
    assert!(
        state.has_anchored_foundry_on(home0, 0),
        "seat 0 should anchor home Field Foundry"
    );

    // Put seat 0 into its post-launch live starship, landed cleanly on its real
    // rear landing gear beside the anchored foundry (~11 m along the surface,
    // well inside FOUNDRY_REPAIR_RANGE = 24 m) at 35% hull HP, and verify
    // standalone field repair (+6 HP/s) through real Rapier physics!
    let f_pos = state.heavy_launch(0).unwrap().foundry.unwrap().position;
    let f_up = state.heavy_launch(0).unwrap().pad_up.unwrap();
    let f_right = Vec2::new(f_up.y, -f_up.x);
    let f_frame = state.planet_frame(home0);
    let ray_r0 = state.world.planets[home0].radius * 1.35 + 4.0;
    // Find clear, level dry rock well clear of the sled/booster/foundry (within
    // FOUNDRY_REPAIR_RANGE = 24 m) where both rear landing feet (`±3.0 m`) sit
    // evenly on solid ground.
    let land_hit = [-14.0_f32, -16.0, -12.0, 14.0, 16.0, 18.0, -18.0]
        .into_iter()
        .find_map(|dx| {
            let probe_up = (f_pos + f_right * dx - f_frame.position).normalized();
            let probe_r = Vec2::new(probe_up.y, -probe_up.x);
            let hc = state.world.physics.material_ground_ray(
                home0,
                f_frame.position + probe_up * ray_r0,
                -probe_up,
                ray_r0,
            )?;
            let hl = state.world.physics.material_ground_ray(
                home0,
                f_frame.position + probe_up * ray_r0 - probe_r * 3.0,
                -probe_up,
                ray_r0,
            )?;
            let hr = state.world.physics.material_ground_ray(
                home0,
                f_frame.position + probe_up * ray_r0 + probe_r * 3.0,
                -probe_up,
                ray_r0,
            )?;
            if state.world.is_world_point_wet(home0, hc.point, 0.35)
                || state.world.is_world_point_wet(home0, hl.point, 0.35)
                || state.world.is_world_point_wet(home0, hr.point, 0.35)
            {
                return None;
            }
            let rc = (hc.point - f_frame.position).dot(probe_up);
            let rl = (hl.point - f_frame.position).dot(probe_up);
            let rr = (hr.point - f_frame.position).dot(probe_up);
            if (rl - rr).abs() > 1.2 || hc.normal.dot(probe_up) < 0.80 {
                return None;
            }
            let top_r = rc.max(rl).max(rr);
            let ground_pt = f_frame.position + probe_up * top_r;
            let center = ground_pt + probe_up * 5.65;
            let clear = state.world.physics.world.current_cuboid_is_clear(
                center,
                rotation_for_direction(probe_up),
                Vec2::new(5.2, 5.2),
                engine_rapier::world::CollisionGroups::ALL,
                &[],
            );
            (clear && center.distance_to(f_pos) < FOUNDRY_REPAIR_RANGE - 1.5)
                .then_some((ground_pt, probe_up))
        })
        .expect("clear level dry landing spot within FOUNDRY_REPAIR_RANGE on homeworld");
    let (land_pt, land_up) = land_hit;
    if let Some(body) = state.pilots[0].board(Occupancy::Ship) {
        let _ = body;
        state
            .world
            .physics
            .world
            .remove_entity(pilot_physics_id(state.pilots[0].owner));
    }
    let ship_center = land_pt + land_up * 5.65;
    let planet_body0 = state.world.physics.planet_body(home0);
    let ship_vel = state
        .world
        .physics
        .world
        .velocity_at_point(planet_body0, ship_center)
        .unwrap();
    let planet_spin = state
        .world
        .physics
        .world
        .motion(planet_body0)
        .unwrap()
        .angular_velocity;
    let mut ship = state.replacement_ship(0);
    ship.position = ship_center - SHIP_PIVOT;
    ship.rotation_radians = rotation_for_direction(land_up);
    ship.direction = land_up;
    ship.velocity = ship_vel;
    ship.omega = physics::control_angular_velocity(&ship, planet_spin);
    ship.dead = false;
    ship.life = 35.0;
    ship.form = ShipForm::Ship;
    state.world.ships[0] = ship;
    state
        .world
        .physics
        .reconcile_surface_vehicle(0, &state.world.ships[0]);
    let sb0 = state.world.physics.ship_body(0);
    if let Some(cur_vel) = state
        .world
        .physics
        .world
        .velocity_at_point(sb0, ship_center)
    {
        let _ = state
            .world
            .physics
            .world
            .apply_velocity_delta(sb0, ship_vel - cur_vel, true);
    }
    state.pilots[0].planet = home0;
    state.pilots[0].controls_armed = false;
    state.pilots[0].input = SurfaceSortieAction::default();
    state.pilots[0].outpost_kit_loaded = false;
    state
        .world
        .terrain
        .heavy_launch_mut(0)
        .unwrap()
        .boarded_once = true;

    let neutral = [SurfaceSortieAction::default().encode(PlayerId::PLAYER_1)];
    let mut saw_repair_hud_and_arc = false;
    for _ in 0..240 {
        SurfaceSortieScenario::step(&mut state, &neutral, STEP);
        if let Some(rep) = state.field_repair_observation(0)
            && rep.active
        {
            assert!(
                rep.kit_loaded,
                "visiting anchored foundry must restock Forward Foundry Kit"
            );
            assert!(
                (rep.rate_per_second - FOUNDRY_REPAIR_RATE).abs() < 0.01,
                "expected standalone 6 HP/s repair rate, got {}",
                rep.rate_per_second
            );
            let hud = state.player_hud(0);
            assert!(
                hud.note.contains("FIELD REPAIR"),
                "HUD note should report FIELD REPAIR, got {:?}",
                hud.note
            );
            let world_frame = super::super::render::frame(&state, 0);
            let layer8 = world_frame
                .layers
                .iter()
                .find(|l| l.z == 8)
                .map_or(0, |l| l.primitives.len());
            assert!(
                layer8 >= 8,
                "field repair must draw weld-arc beam primitives on layer 8"
            );
            saw_repair_hud_and_arc = true;
        }
    }
    assert!(
        saw_repair_hud_and_arc,
        "expected active field repair observation, HUD note, and weld-arc rendering (landing={:?}, life={})",
        state.pilots[0].landing, state.world.ships[0].life
    );
    assert!(
        state.world.ships[0].life > 42.0,
        "expected ship hull to repair upward from 35 HP, got {}",
        state.world.ships[0].life
    );
    assert!(
        state.pilots[0].outpost_kit_loaded,
        "landed visit to anchored foundry must restock outpost_kit_loaded"
    );

    // Unanchoring (cratering) the foundry must cut field repair immediately!
    let foot = state
        .world
        .terrain
        .heavy_launch(0)
        .unwrap()
        .foundry
        .as_ref()
        .unwrap()
        .hearth
        .foot;
    let _ = state.world.physics.world.remove_connection(foot);
    assert!(!state.has_anchored_foundry_on(home0, 0));
    let life_before_cut = state.world.ships[0].life;
    SurfaceSortieScenario::step(&mut state, &[], STEP);
    assert!(
        state.field_repair_observation(0).is_none(),
        "cratering/unbolting foundry must stop field repair immediately"
    );
    assert!(
        (state.world.ships[0].life - life_before_cut).abs() < 1e-4,
        "unbolted foundry must not repair hull"
    );
}

#[test]
fn planetary_start_multi_planet_forward_outpost_deploys_mines_fortifies_and_fires_real_flak() {
    let mut state = SurfaceSortieScenario::init_material_match(42);
    state.enable_seeded_atmospheres(42);
    state.enable_seeded_planet_water(42);
    assert!(state.enable_planetary_start());

    let home0 = state.world.terrain.heavy_launch(0).unwrap().planet;
    let home1 = state.world.terrain.heavy_launch(1).unwrap().planet;
    let planet1 = (0..state.world.planets.len())
        .find(|&p| p != home0 && p != home1)
        .expect("neutral Planet 1");

    // Advance 2 ticks so Rapier's material query pipeline is fresh after init,
    // and clear Planet 1's neutral garrison tank (as if cleared from orbit).
    for _ in 0..2 {
        SurfaceSortieScenario::step(&mut state, &[], STEP);
    }
    state.world.clear_tanks();
    SurfaceSortieScenario::step(&mut state, &[], STEP);

    // Put seat 0 post-launch with a loaded Forward Foundry Kit, and place seat 0
    // + landed starship beside Planet 1's natural golden ORE vein.
    state
        .world
        .terrain
        .heavy_launch_mut(0)
        .unwrap()
        .boarded_once = true;
    state.pilots[0].outpost_kit_loaded = true;

    let frame1 = state.planet_frame(planet1);
    let ore_pos = state
        .nearest_ore_cell_on_planet(
            planet1,
            frame1.position + Vec2::Y * state.world.planets[planet1].radius,
        )
        .expect("natural dry golden ORE on Planet 1");
    let ore_up = (ore_pos - frame1.position).normalized();
    let ore_right = Vec2::new(ore_up.y, -ore_up.x);
    let ray_r = state.world.planets[planet1].radius * 1.35 + 4.0;
    let ground_hit = state
        .world
        .physics
        .material_ground_ray(
            planet1,
            frame1.position + ore_up * ray_r + ore_right * 3.2,
            -ore_up,
            ray_r,
        )
        .expect("dry solid rock beside Planet 1 ore vein");
    let up = (ground_hit.point - frame1.position).normalized();
    let right = Vec2::new(up.y, -up.x);
    let angle = rotation_for_direction(up);

    // Park live landed starship cleanly on its real rear landing gear ~10.5 m
    // away on Planet 1 (within OUTPOST_SHIP_RANGE = 16 m and clear of pilot).
    let ship_up = (ground_hit.point + right * 10.5 - frame1.position).normalized();
    let ship_hit = state
        .world
        .physics
        .material_ground_ray(planet1, frame1.position + ship_up * ray_r, -ship_up, ray_r)
        .expect("solid landing spot beside Planet 1 outpost");
    let ship_pos = ship_hit.point + ship_up * 5.8;
    let planet_body1 = state.world.physics.planet_body(planet1);
    let ship_vel1 = state
        .world
        .physics
        .world
        .velocity_at_point(planet_body1, ship_pos)
        .unwrap();
    let planet_spin1 = state
        .world
        .physics
        .world
        .motion(planet_body1)
        .unwrap()
        .angular_velocity;
    let mut ship = state.replacement_ship(0);
    ship.position = ship_pos - SHIP_PIVOT;
    ship.rotation_radians = rotation_for_direction(ship_up);
    ship.direction = ship_up;
    ship.velocity = ship_vel1;
    ship.omega = physics::control_angular_velocity(&ship, planet_spin1);
    ship.dead = false;
    ship.life = ship.life_max;
    ship.form = ShipForm::Ship;
    state.world.ships[0] = ship;
    state
        .world
        .physics
        .reconcile_surface_vehicle(0, &state.world.ships[0]);

    // Place seat 0's spaceling on foot right on the solid rock shelf beside the ore vein.
    let spec = SurfaceSortieState::spec();
    let pilot_pos = ground_hit.point + up * (spec.half_height() + 0.04);
    let pilot_body = state.pilots[0].body().unwrap().body();
    let _ = state
        .world
        .physics
        .world
        .set_pose(pilot_body, pilot_pos, angle, true);
    let _ = state.world.physics.world.set_velocity(
        pilot_body,
        motion::point_velocity(frame1, pilot_pos),
        frame1.angular_velocity,
        true,
    );
    state.pilots[0].planet = planet1;
    state.pilots[0].controls_armed = true;
    state.pilots[0].facing = -1.0;

    // Before Planet 1 is claimed, Forward Foundry deployment must stay locked.
    assert!(
        state.forward_outpost_deploy_observation(0).is_none(),
        "cannot deploy Forward Foundry on an unclaimed planet"
    );
    // Stand steady on Planet 1 and hold the flag button to let the starship
    // settle Landed on its real rear gear AND earn the real physical flag claim (~3 s).
    let claim_p1 = [SurfaceSortieAction {
        claim_held: true,
        ..Default::default()
    }
    .encode(PlayerId::PLAYER_1)];
    for _ in 0..320 {
        SurfaceSortieScenario::step(&mut state, &claim_p1, STEP);
        if state.committed_owner(planet1) == Some(PlayerId::PLAYER_1)
            && state.pilots[0].landing.phase == LandingPhase::Landed
        {
            break;
        }
    }
    SurfaceSortieScenario::step(
        &mut state,
        &[SurfaceSortieAction::default().encode(PlayerId::PLAYER_1)],
        STEP,
    );
    assert_eq!(
        state.committed_owner(planet1),
        Some(PlayerId::PLAYER_1),
        "standing on Planet 1 should earn a real planet claim (claim={:?}, suit={:?})",
        state.claim_observation(planet1, 0),
        state.spaceling_snapshot(0)
    );
    assert_eq!(
        state.pilots[0].landing.phase,
        LandingPhase::Landed,
        "parked ship on Planet 1 should settle Landed on real rear feet"
    );
    let deploy_obs = state
        .forward_outpost_deploy_observation(0)
        .expect("deploy observation on claimed Planet 1");
    assert!(
        deploy_obs.can_deploy,
        "expected clear bedrock deploy site on Planet 1, got {deploy_obs:?}"
    );
    let hud_before = state.player_hud(0);
    assert!(
        hud_before
            .prompt
            .as_ref()
            .is_some_and(|p| p.title.contains("DEPLOY FORWARD FOUNDRY")),
        "expected DEPLOY FORWARD FOUNDRY prompt, got {:?}",
        hud_before.prompt
    );

    // Phase 1: Deploy Foundry -> Mine Planet 1 ORE -> Smelt & Bolt DefenseTurret
    // -> Smelt & Bolt overhead 140 HP FoundryCanopy = hardened Stronghold!
    let mut builder = ForwardOutpostBuilder::new(0, planet1).with_mineral_smelting(false);
    let mut saw_deploy = false;
    let mut saw_ore = false;
    let mut saw_turret_cast = false;
    let mut saw_bedrock_ready = false;
    for tick in 0..4_800 {
        let (act, fasten, mine) = builder.step(&state);
        let actions = [
            act.encode(PlayerId::PLAYER_1),
            SurfaceWingAction { closed: fasten }.encode(PlayerId::PLAYER_1),
            mine.encode(PlayerId::PLAYER_1),
        ];
        SurfaceSortieScenario::step(&mut state, &actions, STEP);
        if !saw_deploy && state.has_anchored_foundry_on(planet1, 0) {
            saw_deploy = true;
            assert!(
                !state.pilots[0].outpost_kit_loaded,
                "deploying forward foundry must consume ship's Forward Foundry Kit"
            );
            assert!(
                state.forward_outpost_deploy_observation(0).is_none(),
                "cannot deploy a second duplicate forward foundry on the same planet"
            );
        }
        if let Some(out) = state
            .forward_outpost_observations()
            .into_iter()
            .find(|o| o.planet == planet1)
        {
            if out.ore_cells_mined > 0 {
                saw_ore = true;
            }
            if out.turret.is_some() {
                saw_turret_cast = true;
            }
            if out.turret.is_some_and(|t| t.bedrock_ready) {
                saw_bedrock_ready = true;
            }
        }
        if builder.is_done() {
            break;
        }
        if tick == 4_799 {
            let outposts = state.forward_outpost_observations();
            let suit = state.spaceling_snapshot(0);
            let ore_t = outposts
                .first()
                .and_then(|o| state.nearest_ore_cell_on_planet(planet1, o.foundry.position));
            let b_pos = state
                .world
                .terrain
                .forward_outposts
                .iter()
                .find(|o| o.planet == planet1)
                .and_then(|o| o.feedstock.first())
                .and_then(|p| state.world.physics.world.motion(p.body))
                .map(|m| m.position);
            panic!(
                "ForwardOutpostBuilder did not finish in 80 s: stage={:?}, hand={:?}, b_pos={:?}, suit={:?}, ore_target={:?}, mining={:?}, outposts={:?}",
                builder.stage(),
                state.hand(0),
                b_pos,
                suit.map(|s| (s.motion.position, s.balance, s.relative_speed)),
                ore_t,
                state.mining_observation(0),
                outposts
            );
        }
    }
    assert!(saw_deploy, "should deploy forward foundry on Planet 1");
    assert!(saw_ore, "should mine Planet 1 golden ORE");
    assert!(
        saw_turret_cast,
        "should smelt 72 kg DefenseTurret on Planet 1"
    );
    assert!(saw_bedrock_ready, "should align turret on Planet 1 bedrock");
    assert!(
        builder.is_done(),
        "forward stronghold (turret + canopy) should complete"
    );

    // Phase 1 verified: anchored FieldFoundry + anchored 130 m DefenseTurret +
    // anchored 140 HP overhead FoundryCanopy = hardened Stronghold!
    let out_done = state
        .forward_outpost_observations()
        .into_iter()
        .find(|o| o.planet == planet1)
        .expect("completed forward outpost observation");
    assert!(
        out_done.stronghold,
        "forward outpost must become a hardened stronghold (turret + canopy): {out_done:?}"
    );
    assert!(
        out_done.canopy.is_some_and(|c| c.anchored),
        "forward outpost must smelt and bolt overhead 140 HP FoundryCanopy"
    );
    // Verify landed/on-foot Stronghold capability badges appear in the HUD.
    let hud_stronghold = state.player_hud(0);
    assert!(
        hud_stronghold
            .prompt
            .as_ref()
            .is_some_and(|p| p.title.contains("Stronghold") || p.detail.contains("Flak")),
        "HUD should show Stronghold capability badge beside completed outpost: {:?}",
        hud_stronghold.prompt
    );

    // Phase 2: Once Planet 1's Base finishes constructing and enters a mineral
    // shortage waiting for a defending tank, MissionObservationV1 advertises
    // `needs_upgrade: true` (even without a Forward Foundry Kit), and returning
    // with `ForwardOutpostBuilder` mines & hauls golden ORE underneath the live
    // bolted FoundryCanopy and smelts MineralIngot loads directly into the Base
    // ledger until the mineral shortage clears!
    for _ in 0..3_600 {
        if state
            .forward_outpost_observations()
            .into_iter()
            .find(|o| o.planet == planet1)
            .is_some_and(|o| o.base_operational && o.base_waiting_minerals)
        {
            break;
        }
        SurfaceSortieScenario::step(&mut state, &[], STEP);
    }
    let out_hungry = state
        .forward_outpost_observations()
        .into_iter()
        .find(|o| o.planet == planet1)
        .expect("forward outpost after base becomes operational");
    assert!(
        out_hungry.base_operational && out_hungry.base_waiting_minerals,
        "Planet 1 Base should become operational and wait for minerals: {out_hungry:?}"
    );
    assert!(
        state.pilots[0].outpost_kit_loaded,
        "established forward stronghold (casts_completed > 0) should restock landed starship's Forward Foundry Kit"
    );
    // Verify `needs_upgrade: true` advertises even when the ship carries no kit.
    state.pilots[0].outpost_kit_loaded = false;
    let m0_upgrade = state.mission_observation(0, None);
    assert!(
        m0_upgrade.outpost_opportunities.iter().any(|opp| {
            opp.planet == planet1 && !opp.needs_service && opp.needs_upgrade && !opp.kit_loaded
        }),
        "mineral-short Base at hardened forward outpost must advertise needs_upgrade=true without requiring a kit: {:?}",
        m0_upgrade.outpost_opportunities
    );
    state.pilots[0].outpost_kit_loaded = true;
    let mut econ_builder = ForwardOutpostBuilder::new(0, planet1);
    let mut saw_smelt_minerals = false;
    for _ in 0..4_800 {
        let (act, fasten, mine) = econ_builder.step(&state);
        if econ_builder.stage() == ForwardOutpostStage::SmeltMinerals {
            saw_smelt_minerals = true;
        }
        let actions = [
            act.encode(PlayerId::PLAYER_1),
            SurfaceWingAction { closed: fasten }.encode(PlayerId::PLAYER_1),
            mine.encode(PlayerId::PLAYER_1),
        ];
        SurfaceSortieScenario::step(&mut state, &actions, STEP);
        if econ_builder.is_done() {
            break;
        }
    }
    assert!(
        saw_smelt_minerals && econ_builder.is_done(),
        "ForwardOutpostBuilder must smelt MineralIngot under live bolted canopy: stage={:?}, out={:?}",
        econ_builder.stage(),
        state.forward_outpost_observations()
    );
    let out_fed = state
        .forward_outpost_observations()
        .into_iter()
        .find(|o| o.planet == planet1)
        .expect("forward outpost after mineral smelting");
    assert!(
        out_fed.foundry.minerals_smelted >= 25.0,
        "forward outpost must refine >= 25 base minerals for mineral-short operational Base: {out_fed:?}"
    );
    assert!(
        !out_fed.base_waiting_minerals,
        "refining MineralIngot batches must clear Base mineral shortage: {out_fed:?}"
    );
    let base_stores = state
        .base_project(planet1)
        .and_then(|p| p.stores)
        .expect("Planet 1 operational base stores");
    assert!(
        (base_stores.minerals.amount + base_stores.minerals.spent - base_stores.minerals.credited)
            .abs()
            < 1e-4,
        "Base mineral ledger must conserve exact accounting (amount + spent == credited): {base_stores:?}"
    );
    let m0_after_fed = state.mission_observation(0, None);
    assert!(
        !m0_after_fed
            .outpost_opportunities
            .iter()
            .any(|opp| opp.planet == planet1),
        "cleared Base mineral shortage must remove needs_upgrade opportunity: {:?}",
        m0_after_fed.outpost_opportunities
    );

    // Verify recipe cycling on the deployed Forward Outpost.
    let cycled = state
        .cycle_foundry_recipe_for(0)
        .expect("recipe cycle on forward outpost");
    assert!(matches!(
        cycled,
        super::foundry::FoundryRecipe::FoundryCanopy
            | super::foundry::FoundryRecipe::MineralIngot
            | super::foundry::FoundryRecipe::DefenseTurret
    ));

    // Verify MissionObservationV1 publishes the hostile fortified Forward Outpost
    // to seat 1 AND minimap renders its 130 m flak ring!
    let m1 = state.mission_observation(1, None);
    let fwd_site = m1
        .launch_sites
        .iter()
        .find(|s| s.forward_outpost && s.planet == planet1)
        .expect("MissionObservationV1 must expose deployed Forward Outpost");
    assert!(fwd_site.hostile && !fwd_site.pre_launch && fwd_site.foundry_anchored);
    assert!(fwd_site.turret.is_some_and(|t| t.armed));
    let map = SurfaceSortieScenario::minimap_frame(&state, 1, 16.0 / 9.0);
    assert!(
        map.layers
            .iter()
            .flat_map(|l| l.primitives.iter())
            .any(|p| matches!(
                p,
                engine_common::RenderPrimitive::Circle(c)
                    if (c.radius - super::defense::TURRET_RANGE).abs() < 1.0
            )),
        "minimap must render 130 m anti-air flak ring around armed forward outpost turret"
    );

    // Fly hostile seat 1's ship overhead inside 130 m of Planet 1's forward
    // DefenseTurret and verify it locks (AA TURRET LOCK) and fires real flak shells!
    if let Some(_) = state.pilots[1].board(Occupancy::Ship) {
        state
            .world
            .physics
            .world
            .remove_entity(pilot_physics_id(state.pilots[1].owner));
    }
    let mut ship1 = state.replacement_ship(1);
    ship1.dead = false;
    ship1.form = ShipForm::Ship;
    ship1.life = ship1.life_max;
    state.world.ships[1] = ship1;
    let mut fired = false;
    let mut saw_aa_lock = false;
    for _ in 0..120 {
        let out = state
            .forward_outpost_observations()
            .into_iter()
            .find(|o| o.planet == planet1)
            .unwrap();
        let t_pos = out.turret.unwrap().position;
        let f_pos = out.foundry.position;
        let p1 = state.world.planets[planet1];
        let t_up = (t_pos - p1.position).normalized();
        let t_right = Vec2::new(t_up.y, -t_up.x);
        let open_side = if (t_pos - f_pos).dot(t_right) >= 0.0 {
            1.0
        } else {
            -1.0
        };
        let f1 = state.planet_frame(planet1);
        // Realistic ~60° overhead flak pass (~78 m < 130 m) on the open-sky
        // side of the turret clear of the outpost's own overhead FoundryCanopy.
        state.world.ships[1].position =
            t_pos + t_up * 68.0 + t_right * (open_side * 38.0) - SHIP_PIVOT;
        state.world.ships[1].velocity = f1.linear_velocity;
        state
            .world
            .physics
            .reconcile_surface_vehicle(1, &state.world.ships[1]);
        SurfaceSortieScenario::step(&mut state, &[], STEP);
        let out = state
            .forward_outpost_observations()
            .into_iter()
            .find(|o| o.planet == planet1)
            .unwrap();
        let t = out.turret.unwrap();
        if t.target_locked && t.locked_seat == Some(1) {
            let hud1 = state.player_hud(1);
            if hud1.note.contains("AA TURRET LOCK") {
                saw_aa_lock = true;
            }
        }
        if t.shots_fired > 0 {
            fired = true;
            break;
        }
    }
    assert!(
        saw_aa_lock,
        "hostile ship overhead of forward outpost turret should see AA TURRET LOCK HUD warning"
    );
    assert!(
        fired,
        "forward outpost DefenseTurret on Planet 1 must fire real anti-air flak rounds at hostile ship"
    );
}

#[test]
fn planetary_start_bot_deliberately_claims_homeworld_and_idle_pauses_never_raise_flags() {
    let mut state = SurfaceSortieScenario::init_material_match(42);
    state.enable_seeded_atmospheres(42);
    state.enable_seeded_planet_water(42);
    assert!(state.enable_planetary_start());
    let home0 = state.world.terrain.heavy_launch(0).unwrap().planet;

    // Standing idle or walking/pausing on bare rock without holding claim_held
    // must never start raising a flag accidentally.
    let mut idle_state = state.clone();
    for _ in 0..80 {
        SurfaceSortieScenario::step(
            &mut idle_state,
            &[SurfaceSortieAction {
                horizontal: -0.6,
                ..Default::default()
            }
            .encode(PlayerId::PLAYER_1)],
            STEP,
        );
    }
    for _ in 0..240 {
        SurfaceSortieScenario::step(&mut idle_state, &[], STEP);
    }
    let idle_claim = idle_state.claim_observation(home0, 0).unwrap();
    assert_eq!(idle_claim.owner, None);
    assert!(idle_claim.flag.is_none());
    assert_eq!(idle_claim.progress, 0.0);
    assert!(matches!(
        idle_claim.status,
        PlanetClaimStatus::Ready | PlanetClaimStatus::NeedSettle
    ));

    // Autonomous FoundryLauncher anchors foundry + sills, explicitly enters
    // ClaimHomeworld, plants the homeworld flag cleanly onto solid bedrock,
    // and keeps that flag intact through the first quarry mining pass.
    let mut launcher = state
        .foundry_controller_for(0)
        .expect("seat 0 foundry launcher");
    let mut saw_claim_stage = false;
    let mut mined_after_claim = false;
    for _ in 0..1_800 {
        let actions = state.foundry_actions(&mut launcher).unwrap();
        SurfaceSortieScenario::step(&mut state, &actions, STEP);
        if launcher.stage() == FoundryStage::ClaimHomeworld {
            saw_claim_stage = true;
        }
        if matches!(launcher.stage(), FoundryStage::FeedFoundryFor(_)) {
            mined_after_claim = true;
            break;
        }
    }
    assert!(
        saw_claim_stage,
        "FoundryLauncher must deliberately enter ClaimHomeworld at match start"
    );
    assert!(
        mined_after_claim,
        "FoundryLauncher must proceed cleanly from ClaimHomeworld into quarry mining: stage={:?}",
        launcher.stage()
    );
    let claimed = state.claim_observation(home0, 0).unwrap();
    assert_eq!(claimed.owner, Some(PlayerId::PLAYER_1));
    assert!(claimed.flag.is_some());
}

#[test]
fn planetary_start_snaps_water_poses_after_orbit_widening_so_no_seat_spawns_wet() {
    use crate::surface_sortie::MatchRoster;
    for seed in [7u64, 13, 42, 99] {
        let mut state =
            SurfaceSortieScenario::init_material_match_roster(seed, MatchRoster::free_for_all(4));
        state.enable_seeded_atmospheres(seed);
        state.enable_seeded_wind(seed);
        state.enable_seeded_storms(seed);
        state.enable_seeded_planet_water(seed);
        state.enable_water_cycle(Default::default());
        assert!(
            state.enable_planetary_start(),
            "seed {seed} must initialize 4-seat Planetary Start"
        );
        state.enable_lake_wildlife();
        state.enable_match_plants_with_climate(Default::default());
        let _ = state.enable_planetary_evergreens(seed);
        SurfaceSortieScenario::step(&mut state, &[], STEP);
        for seat in 0..4 {
            let suit = state.spaceling_snapshot(seat).expect("seat pilot on foot");
            assert!(
                !suit.swimming,
                "seed {seed} seat {seat} spawned underwater after orbit widening: {suit:?}"
            );
        }
    }
}

#[test]
fn planetary_doctrines_control_proactive_reactive_and_turret_first_fortification() {
    use super::foundry::FoundryRecipe;
    use super::heavy_launch::PlanetaryDoctrine;

    // 1. Multi-seat deterministic rotation always surfaces all 3 doctrines in
    //    3- and 4-seat matches, while keeping 1v1 Balanced by default.
    assert_eq!(
        PlanetaryDoctrine::for_multi_seat(42, 0, 2),
        PlanetaryDoctrine::Balanced
    );
    assert_eq!(
        PlanetaryDoctrine::for_multi_seat(42, 1, 2),
        PlanetaryDoctrine::Balanced
    );
    for seed in 0..4u64 {
        let mix: Vec<_> = (0..4)
            .map(|seat| PlanetaryDoctrine::for_multi_seat(seed, seat, 4))
            .collect();
        assert!(
            mix.contains(&PlanetaryDoctrine::Rusher),
            "seed={seed}: {mix:?}"
        );
        assert!(
            mix.contains(&PlanetaryDoctrine::Balanced),
            "seed={seed}: {mix:?}"
        );
        assert!(
            mix.contains(&PlanetaryDoctrine::Fortifier),
            "seed={seed}: {mix:?}"
        );
    }

    // 2. Fortifier proactively schedules DefenseTurret right after claiming its
    //    homeworld (before FrontPier) even with zero rivals in orbit.
    let mut state = SurfaceSortieScenario::init_material_match(42);
    state.enable_seeded_atmospheres(42);
    state.enable_seeded_planet_water(42);
    assert!(state.enable_planetary_start());
    let mut fortifier = state
        .foundry_controller_for_with_doctrine(0, PlanetaryDoctrine::Fortifier)
        .expect("fortifier launcher");
    let mut saw_proactive_turret = false;
    for _ in 0..2_000 {
        let actions = state.foundry_actions(&mut fortifier).unwrap();
        SurfaceSortieScenario::step(&mut state, &actions, STEP);
        if matches!(
            fortifier.stage(),
            FoundryStage::MineOreFor(FoundryRecipe::DefenseTurret)
                | FoundryStage::FeedFoundryFor(FoundryRecipe::DefenseTurret)
                | FoundryStage::Smelt(FoundryRecipe::DefenseTurret)
                | FoundryStage::PlaceTurret
        ) {
            saw_proactive_turret = true;
            break;
        }
    }
    assert!(
        saw_proactive_turret,
        "Fortifier must proactively forge DefenseTurret before FrontPier with no rival in orbit: stage={:?}",
        fortifier.stage()
    );
    assert!(
        state.heavy_launch(0).unwrap().piers[0].is_none(),
        "proactive DefenseTurret must begin before FrontPier erection"
    );

    // 3. With a rival already in orbit after sills are anchored:
    //    - Balanced prioritizes DefenseTurret BEFORE FoundryCanopy.
    //    - Rusher never pauses for defenses and proceeds straight to FrontPier.
    let p2 = state.world.planets[2];
    let p2_vel = state.planet_frame(2).linear_velocity;
    let _ = state.pilots[1].board(Occupancy::Ship);
    state
        .world
        .physics
        .world
        .remove_entity(pilot_physics_id(PlayerId::PLAYER_2));
    {
        let ship = &mut state.world.ships[1];
        ship.dead = false;
        ship.fragmented = false;
        ship.life = ship.life_max;
        ship.form = ShipForm::Ship;
        ship.position = p2.position + Vec2::Y * (p2.radius + 70.0) - SHIP_PIVOT;
        ship.velocity = p2_vel;
    }
    state
        .world
        .physics
        .reconcile_surface_vehicle(1, &state.world.ships[1]);
    SurfaceSortieScenario::step(&mut state, &[], STEP);

    let balanced = state
        .foundry_controller_for_with_doctrine(0, PlanetaryDoctrine::Balanced)
        .expect("balanced launcher");
    assert!(
        matches!(
            balanced.stage(),
            FoundryStage::MineOreFor(FoundryRecipe::DefenseTurret)
                | FoundryStage::FeedFoundryFor(FoundryRecipe::DefenseTurret)
                | FoundryStage::Smelt(FoundryRecipe::DefenseTurret)
                | FoundryStage::PlaceTurret
        ),
        "Balanced must reactively arm DefenseTurret first when rival is already in orbit: stage={:?}",
        balanced.stage()
    );

    let rusher = state
        .foundry_controller_for_with_doctrine(0, PlanetaryDoctrine::Rusher)
        .expect("rusher launcher");
    assert!(
        matches!(
            rusher.stage(),
            FoundryStage::MineOreFor(FoundryRecipe::FrontPier)
                | FoundryStage::FeedFoundryFor(FoundryRecipe::FrontPier)
                | FoundryStage::Smelt(FoundryRecipe::FrontPier)
        ),
        "Rusher must skip defenses even with rival in orbit and rush FrontPier: stage={:?}",
        rusher.stage()
    );
}

#[test]
fn dead_or_crash_recovered_pilot_clears_pre_launch_flag_in_mission_observation() {
    let mut state = SurfaceSortieScenario::init_material_match(42);
    state.enable_seeded_atmospheres(42);
    state.enable_seeded_planet_water(42);
    assert!(state.enable_planetary_start());
    SurfaceSortieScenario::step(&mut state, &[], STEP);

    let before = state
        .mission_observation(1, None)
        .launch_sites
        .into_iter()
        .find(|s| s.hostile)
        .expect("hostile site before death");
    assert!(
        before.pre_launch,
        "living pre-launch rival must report pre_launch=true"
    );

    // 1. Completed crash recovery ends the opening launch phase cleanly.
    let mut crashed = state.clone();
    crashed
        .world
        .terrain
        .heavy_launch_mut(0)
        .expect("seat 0 heavy site")
        .crash_recovered = true;
    let after_crash = crashed
        .mission_observation(1, None)
        .launch_sites
        .into_iter()
        .find(|s| s.hostile)
        .expect("hostile site after crash recovery");
    assert!(
        !after_crash.pre_launch,
        "crash-recovered rival must clear pre_launch"
    );

    // 2. Pilot death clears pre_launch while keeping hostile site visible for turret keep-out.
    let tick = state.tick();
    let vitals = state.pilots[0]
        .vitals
        .as_mut()
        .expect("match rules pilot vitals");
    vitals.health = 0.0;
    vitals.death_tick = Some(tick);

    let after = state
        .mission_observation(1, None)
        .launch_sites
        .into_iter()
        .find(|s| s.hostile)
        .expect("hostile site still visible for turret keep-out after death");
    assert!(
        !after.pre_launch,
        "dead pre-launch rival must clear pre_launch so orbital bots do not keep raiding an empty pad"
    );
}

#[test]
fn windy_deck_target_bias_opposes_atmosphere_wind_direction() {
    let mut checked_pos = false;
    let mut checked_neg = false;
    for seed in 1u64..=8 {
        let mut state = SurfaceSortieScenario::init_material_match(seed);
        state.enable_seeded_atmospheres(seed);
        state.enable_seeded_wind(seed);
        assert!(state.enable_planetary_start());
        SurfaceSortieScenario::step(&mut state, &[], STEP);
        let field = state.atmosphere_field().expect("atmosphere field");

        for seat in 0..2 {
            let heavy = state.world.terrain.heavy_launch(seat).unwrap();
            let wind = state.planet_winds().get(heavy.planet).copied().unwrap_or(0);
            if wind == 0 {
                continue;
            }
            let (pad_origin, pad_up, pad_right) = state.heavy_pad_pose_for(seat).unwrap();
            let sample = field
                .sample(pad_origin + pad_up * 4.0)
                .expect("atmosphere sample above pad");
            let frame = state.planet_frame(heavy.planet);
            let carried = motion::point_velocity(frame, pad_origin + pad_up * 4.0);
            let wind_along_pad = (sample.air.velocity - carried).dot(pad_right);
            let upwind_bias = super::scratch_pad::launch_deck_upwind_bias(wind);
            assert!(
                wind_along_pad * upwind_bias < 0.0,
                "deck bias must point upwind against live atmospheric flow: seed={seed}, seat={seat}, wind={wind}, wind_along_pad={wind_along_pad}, upwind_bias={upwind_bias}"
            );
            if wind > 0 {
                checked_pos = true;
            } else {
                checked_neg = true;
            }
        }
        if checked_pos && checked_neg {
            break;
        }
    }
    assert!(checked_pos && checked_neg);
}

#[test]
fn planetary_start_windy_front_pier_and_deck_bolting_stay_healthy_across_seeds() {
    for (seed, max_front_pier_tick, max_deck_tick) in [
        (2u64, 4_500u32, 9_500u32),
        (8u64, 4_500u32, 9_500u32),
        (21u64, 4_500u32, 9_500u32),
        (22u64, 4_500u32, 9_500u32),
        (25u64, 4_500u32, 9_500u32),
        (42u64, 4_500u32, 9_500u32),
    ] {
        let mut state = SurfaceSortieScenario::init_material_match(seed);
        state.set_match_time_limit(None);
        state.enable_seeded_atmospheres(seed);
        state.enable_seeded_wind(seed);
        state.enable_seeded_storms(seed);
        state.enable_seeded_planet_water(seed);
        assert!(state.enable_planetary_start());

        let mut launchers = [
            state
                .foundry_controller_for_with_doctrine(0, PlanetaryDoctrine::Balanced)
                .expect("seat 0 launcher"),
            state
                .foundry_controller_for_with_doctrine(1, PlanetaryDoctrine::Balanced)
                .expect("seat 1 launcher"),
        ];
        let mut front_pier_tick = None;
        let mut deck_tick = None;
        for tick in 0..max_deck_tick {
            let mut actions = Vec::new();
            for launcher in &mut launchers {
                if let Some(a) = state.foundry_actions(launcher) {
                    actions.extend(a);
                }
            }
            SurfaceSortieScenario::step(&mut state, &actions, STEP);
            let obs0 = state.heavy_launch(0).expect("seat 0 heavy obs");
            assert_ne!(
                launchers[0].stage(),
                FoundryStage::Stopped,
                "seed={seed} seat 0 halted prematurely at tick {tick}: obs0={obs0:?}"
            );
            if front_pier_tick.is_none() && obs0.piers[0].is_some() {
                front_pier_tick = Some(tick);
            }
            if obs0.deck_bolted {
                deck_tick = Some(tick);
                break;
            }
        }
        let fp = front_pier_tick.unwrap_or_else(|| {
            panic!(
                "seed={seed} seat 0 failed to bolt FrontPier within {max_deck_tick} ticks: stage={:?}",
                launchers[0].stage()
            )
        });
        assert!(
            fp <= max_front_pier_tick,
            "seed={seed} seat 0 FrontPier bolt regressed to tick {fp} (limit {max_front_pier_tick})"
        );
        assert!(
            deck_tick.is_some(),
            "seed={seed} seat 0 failed to bolt TrussDeck within {max_deck_tick} ticks: front_pier={fp}, stage={:?}",
            launchers[0].stage()
        );
    }
}

#[test]
fn forward_outpost_hauls_ore_cleanly_on_orbiting_planets_seeds_8_and_23() {
    for seed in [8u64, 23u64] {
        let mut state = SurfaceSortieScenario::init_material_match(seed);
        state.enable_seeded_atmospheres(seed);
        state.enable_seeded_planet_water(seed);
        assert!(state.enable_planetary_start());

        let home0 = state.world.terrain.heavy_launch(0).unwrap().planet;
        let home1 = state.world.terrain.heavy_launch(1).unwrap().planet;
        let planet1 = (0..state.world.planets.len())
            .find(|&p| p != home0 && p != home1)
            .expect("neutral Planet 1");

        for _ in 0..2 {
            SurfaceSortieScenario::step(&mut state, &[], STEP);
        }
        state.world.clear_tanks();
        SurfaceSortieScenario::step(&mut state, &[], STEP);

        state
            .world
            .terrain
            .heavy_launch_mut(0)
            .unwrap()
            .boarded_once = true;
        state.pilots[0].outpost_kit_loaded = true;

        let frame1 = state.planet_frame(planet1);
        let ore_pos = state
            .nearest_ore_cell_on_planet(
                planet1,
                frame1.position + Vec2::Y * state.world.planets[planet1].radius,
            )
            .expect("natural dry golden ORE on Planet 1");
        let ore_up = (ore_pos - frame1.position).normalized();
        let ore_right = Vec2::new(ore_up.y, -ore_up.x);
        let ray_r = state.world.planets[planet1].radius * 1.35 + 4.0;
        let ground_hit = state
            .world
            .physics
            .material_ground_ray(
                planet1,
                frame1.position + ore_up * ray_r + ore_right * 3.2,
                -ore_up,
                ray_r,
            )
            .expect("dry solid rock beside Planet 1 ore vein");
        let up = (ground_hit.point - frame1.position).normalized();
        let right = Vec2::new(up.y, -up.x);
        let angle = rotation_for_direction(up);

        let ship_up = (ground_hit.point + right * 10.5 - frame1.position).normalized();
        let ship_hit = state
            .world
            .physics
            .material_ground_ray(planet1, frame1.position + ship_up * ray_r, -ship_up, ray_r)
            .expect("solid landing spot beside Planet 1 outpost");
        let ship_pos = ship_hit.point + ship_up * 5.8;
        let planet_body1 = state.world.physics.planet_body(planet1);
        let ship_vel1 = state
            .world
            .physics
            .world
            .velocity_at_point(planet_body1, ship_pos)
            .unwrap();
        let planet_spin1 = state
            .world
            .physics
            .world
            .motion(planet_body1)
            .unwrap()
            .angular_velocity;
        let mut ship = state.replacement_ship(0);
        ship.position = ship_pos - SHIP_PIVOT;
        ship.rotation_radians = rotation_for_direction(ship_up);
        ship.direction = ship_up;
        ship.velocity = ship_vel1;
        ship.omega = physics::control_angular_velocity(&ship, planet_spin1);
        ship.dead = false;
        ship.life = ship.life_max;
        ship.form = ShipForm::Ship;
        state.world.ships[0] = ship;
        state
            .world
            .physics
            .reconcile_surface_vehicle(0, &state.world.ships[0]);

        let spec = SurfaceSortieState::spec();
        let pilot_pos = ground_hit.point + up * (spec.half_height() + 0.04);
        let pilot_body = state.pilots[0].body().unwrap().body();
        let _ = state
            .world
            .physics
            .world
            .set_pose(pilot_body, pilot_pos, angle, true);
        let _ = state.world.physics.world.set_velocity(
            pilot_body,
            motion::point_velocity(frame1, pilot_pos),
            frame1.angular_velocity,
            true,
        );
        state.pilots[0].planet = planet1;
        state.pilots[0].controls_armed = true;
        state.pilots[0].facing = -1.0;

        let claim_p1 = [SurfaceSortieAction {
            claim_held: true,
            ..Default::default()
        }
        .encode(PlayerId::PLAYER_1)];
        for _ in 0..320 {
            SurfaceSortieScenario::step(&mut state, &claim_p1, STEP);
            if state.committed_owner(planet1) == Some(PlayerId::PLAYER_1)
                && state.pilots[0].landing.phase == LandingPhase::Landed
            {
                break;
            }
        }
        SurfaceSortieScenario::step(
            &mut state,
            &[SurfaceSortieAction::default().encode(PlayerId::PLAYER_1)],
            STEP,
        );

        let mut builder = ForwardOutpostBuilder::new(0, planet1).with_mineral_smelting(false);
        let mut saw_airborne_orbiting_approach = false;
        for _ in 0..4_800 {
            let (act, fasten, mine) = builder.step(&state);
            if builder.stage() == ForwardOutpostStage::HaulOre
                && state.pilots[0]
                    .body()
                    .and_then(|b| b.grip(&state.world.physics.world))
                    .is_none()
                && let Some(suit) = state.spaceling_snapshot(0)
                && !suit.grounded()
                && !suit.needs_get_up()
                && suit.relative_speed.abs() > 4.0
                && let Some(outpost) = state
                    .world
                    .terrain
                    .forward_outposts
                    .iter()
                    .find(|o| o.planet == planet1)
                && let Some(piece) = outpost.feedstock.first()
                && let Some(bm) = state.world.physics.world.motion(piece.body)
            {
                let frame = state.planet_frame(planet1);
                let suit_up = (suit.motion.position - frame.position).normalized();
                let suit_right = Vec2::new(suit_up.y, -suit_up.x);
                let b_up = (bm.position - frame.position).normalized();
                let arc = libm::atan2f(suit_up.x * b_up.y - suit_up.y * b_up.x, suit_up.dot(b_up));
                let dx = -arc * outpost.surface_radius;
                let rel_v = (suit.motion.linear_velocity - bm.linear_velocity).dot(suit_right);
                if dx.abs() > 0.72 && rel_v.abs() < 1.5 && act.horizontal != 0.0 {
                    assert!(
                        act.horizontal * dx > 0.0,
                        "seed={seed} airborne orbital velocity ({:.2} m/s) must never reverse-brake HaulOre away from boulder (dx={dx:.3}, rel_v={rel_v:.3}, h={:.2})",
                        suit.relative_speed,
                        act.horizontal,
                    );
                    saw_airborne_orbiting_approach = true;
                }
            }
            let actions = [
                act.encode(PlayerId::PLAYER_1),
                SurfaceWingAction { closed: fasten }.encode(PlayerId::PLAYER_1),
                mine.encode(PlayerId::PLAYER_1),
            ];
            SurfaceSortieScenario::step(&mut state, &actions, STEP);
            if builder.is_done() {
                break;
            }
        }
        assert!(
            saw_airborne_orbiting_approach,
            "seed={seed} test must exercise airborne orbital HaulOre approach with high world velocity and low boulder-relative velocity"
        );
        assert!(
            builder.is_done(),
            "seed={seed} ForwardOutpostBuilder stalled on orbiting planet at stage {:?}: outposts={:?}",
            builder.stage(),
            state.forward_outpost_observations()
        );
        assert!(
            state
                .forward_outpost_observations()
                .iter()
                .any(|o| o.planet == planet1 && o.stronghold),
            "seed={seed} must finish hardened forward stronghold cleanly"
        );
    }
}
