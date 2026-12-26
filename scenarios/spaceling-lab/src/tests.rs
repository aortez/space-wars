use super::*;
use engine_rapier::spaceling::grip::GripMotion;

fn step(state: &mut SpacelingLabState, walk: f32, jump: bool) {
    SpacelingLabScenario::step(
        state,
        &[SpacelingLabAction::control(walk, jump)],
        Duration::from_secs_f64(1.0 / f64::from(FIXED_HZ)),
    );
}

#[test]
fn typed_controls_reject_malformed_and_nonfinite_input() {
    let controls = SpacelingLabAction {
        walk: -0.5,
        jump_held: false,
        shove_held: true,
        grip_held: false,
        switch_held: true,
        builder_held: true,
        counterweight_held: true,
        scavenge_held: true,
        fasten_held: true,
    };
    assert_eq!(
        SpacelingLabAction::decode(&controls.encode()),
        Some(controls)
    );
    assert_eq!(
        SpacelingLabAction::decode(&Action::scenario(
            CONTROL_V6,
            vec![0, 0, 0, 0, 0, 0, 0, 0, 0, 1]
        )),
        Some(SpacelingLabAction {
            counterweight_held: true,
            ..Default::default()
        })
    );
    assert_eq!(
        SpacelingLabAction::decode(&Action::scenario(
            CONTROL_V5,
            vec![0, 0, 0, 0, 0, 0, 0, 0, 1]
        )),
        Some(SpacelingLabAction {
            builder_held: true,
            ..Default::default()
        })
    );
    assert_eq!(
        SpacelingLabAction::decode(&Action::scenario(CONTROL_V4, vec![0, 0, 0, 0, 0, 0, 0, 1])),
        Some(SpacelingLabAction {
            switch_held: true,
            ..Default::default()
        })
    );
    assert_eq!(
        SpacelingLabAction::decode(&SpacelingLabAction::control(10.0, true)),
        Some(SpacelingLabAction {
            walk: 1.0,
            jump_held: true,
            shove_held: false,
            grip_held: false,
            switch_held: false,
            builder_held: false,
            counterweight_held: false,
            scavenge_held: false,
            fasten_held: false,
        })
    );
    for action in [
        Action::scenario(99, vec![0; 5]),
        Action::scenario(CONTROL_V8, vec![0; 11]),
        Action::scenario(CONTROL_V8, vec![0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2]),
        Action::scenario(CONTROL_V7, vec![0; 10]),
        Action::scenario(CONTROL_V7, vec![0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2]),
        Action::scenario(CONTROL_V6, vec![0; 9]),
        Action::scenario(CONTROL_V6, vec![0, 0, 0, 0, 0, 0, 0, 0, 0, 2]),
        Action::scenario(CONTROL_V5, vec![0; 8]),
        Action::scenario(CONTROL_V5, vec![0, 0, 0, 0, 0, 0, 0, 0, 2]),
        Action::scenario(CONTROL_V4, vec![0; 7]),
        Action::scenario(CONTROL_V4, vec![0, 0, 0, 0, 0, 0, 0, 2]),
        Action::scenario(CONTROL_V3, vec![0; 6]),
        Action::scenario(CONTROL_V3, vec![0, 0, 0, 0, 0, 0, 2]),
        Action::scenario(CONTROL_V1, vec![0; 4]),
        Action::scenario(CONTROL_V1, vec![0, 0, 0, 0, 2]),
        Action::scenario(CONTROL_V2, vec![0; 5]),
        Action::scenario(CONTROL_V2, vec![0; 7]),
        Action::scenario(CONTROL_V2, vec![0, 0, 0, 0, 0, 2]),
        SpacelingLabAction::control(f32::NAN, false),
        SpacelingLabAction::control(f32::INFINITY, false),
    ] {
        assert!(SpacelingLabAction::decode(&action).is_none());
    }
    assert_eq!(
        SpacelingLabAction::decode(&Action::scenario(CONTROL_V1, vec![0, 0, 0, 0, 1])),
        Some(SpacelingLabAction {
            walk: 0.0,
            jump_held: true,
            shove_held: false,
            grip_held: false,
            switch_held: false,
            builder_held: false,
            counterweight_held: false,
            scavenge_held: false,
            fasten_held: false,
        }),
    );
}

#[test]
fn last_valid_action_wins_and_zero_duration_does_not_advance() {
    let mut state = SpacelingLabScenario::init(SpacelingLabConfig::default(), 0);
    let before = SpacelingLabScenario::observe(&state).payload;
    SpacelingLabScenario::step(
        &mut state,
        &[SpacelingLabAction::control(1.0, true)],
        Duration::ZERO,
    );
    assert_eq!(before, SpacelingLabScenario::observe(&state).payload);
    SpacelingLabScenario::step(
        &mut state,
        &[
            SpacelingLabAction::control(-1.0, true),
            SpacelingLabAction::control(1.0, false),
            SpacelingLabAction::control(f32::NAN, true),
        ],
        Duration::from_secs_f64(1.0 / 60.0),
    );
    assert_eq!(
        state.control,
        SpacelingControl {
            walk: 1.0,
            jump_held: false
        }
    );
}

#[test]
fn repeated_actions_reproduce_observations_and_render_frames() {
    let mut first = SpacelingLabScenario::init(SpacelingLabConfig::default(), 42);
    let initial = SpacelingLabScenario::render_frame(&first);
    let mut second = SpacelingLabScenario::init(SpacelingLabConfig::default(), 42);
    for tick in 0..1800 {
        let walk = if tick < 900 { 1.0 } else { -1.0 };
        let jump = tick % 240 < 8;
        let action =
            SpacelingLabAction::with_grip(walk, jump, tick > 0 && tick % 800 < 8, tick % 71 < 3);
        for state in [&mut first, &mut second] {
            SpacelingLabScenario::step(
                state,
                std::slice::from_ref(&action),
                Duration::from_secs_f64(1.0 / f64::from(FIXED_HZ)),
            );
        }
        assert_eq!(
            SpacelingLabScenario::observe(&first).payload,
            SpacelingLabScenario::observe(&second).payload
        );
    }
    assert_eq!(
        SpacelingLabScenario::render_frame(&first),
        SpacelingLabScenario::render_frame(&second)
    );
    assert_eq!(
        initial,
        SpacelingLabScenario::render_frame(&SpacelingLabScenario::init(
            SpacelingLabConfig::default(),
            42
        ))
    );
    assert!(first.spaceling_snapshot().jumps > 2);
    assert!(first.landings > 2);
    assert_eq!(first.shoves, 3);
}

#[test]
fn precision_steps_turn_the_live_and_training_suits_together() {
    use crate::training::{SpacelingCase, SpacelingDriver, SpacelingEpisode, case_uses_planet};
    use engine_common::{SpacelingCoursePattern, brain_controls::SpacelingControls};

    let flat_seed = (1..100_u64)
        .find(|&s| !case_uses_planet(s, SpacelingCoursePattern::ALL[0]))
        .unwrap();
    let planet_seed = (1..100_u64)
        .find(|&s| case_uses_planet(s, SpacelingCoursePattern::ALL[0]))
        .unwrap();
    let mut lab = SpacelingLabScenario::init(Default::default(), 0);
    let mut flat = SpacelingEpisode::new(
        SpacelingCase::seeded(flat_seed, SpacelingCoursePattern::ALL[0], false),
        SpacelingDriver::External,
    )
    .unwrap();
    let mut planet = SpacelingEpisode::new(
        SpacelingCase::seeded(planet_seed, SpacelingCoursePattern::ALL[0], false),
        SpacelingDriver::External,
    )
    .unwrap();
    assert!(!flat.is_planet() && planet.is_planet());
    // The builder can approach the last centimeter at 4% of walking speed.
    for (move_milli, side) in [(-40, -1.), (0, -1.), (10, -1.), (11, 1.), (-10, 1.)] {
        let controls = SpacelingControls {
            move_milli,
            ..Default::default()
        };
        step(&mut lab, f32::from(move_milli) / 1000., false);
        flat.step(controls);
        planet.step(controls);
        assert_eq!([lab.facing, flat.facing(), planet.facing()], [side; 3]);
    }
}

#[test]
fn a_rotating_beacon_moves_without_starting_a_new_attempt_until_capture() {
    let mut state = SpacelingLabScenario::init(Default::default(), 0);
    let mut beacon = PlanetBeacon::default();
    let first = state.advance_brain_goal(&mut beacon);
    for _ in 0..600 {
        step(&mut state, 1., false);
        let next = state.advance_brain_goal(&mut beacon);
        if next.id != first.id {
            assert_eq!(next.id, first.id + 1);
            assert_eq!(state.advance_brain_goal(&mut beacon), next);
            return;
        }
        assert_ne!(first.position, next.position);
        let offset = next.position - state.planet.center;
        assert_eq!(
            next.velocity,
            Vec2::new(-offset.y, offset.x) * state.config.planet_angular_velocity
        );
    }
    panic!("a walking pilot never captured the first beacon");
}

#[test]
fn spaceling_can_walk_around_both_bumps_and_whole_planet() {
    for direction in [-1.0, 1.0] {
        let mut state = SpacelingLabScenario::init(SpacelingLabConfig::default(), 0);
        for _ in 0..120 {
            step(&mut state, 0.0, false);
        }
        let mut total_angle = 0.0;
        let mut previous_angle = std::f32::consts::FRAC_PI_2;
        let mut supported = 0;
        for _ in 0..2400 {
            step(&mut state, direction, false);
            let snapshot = state.spaceling_snapshot();
            let position = snapshot.motion.position;
            let angle = libm::atan2f(position.y, position.x);
            total_angle += (angle - previous_angle + std::f32::consts::PI)
                .rem_euclid(std::f32::consts::TAU)
                - std::f32::consts::PI;
            previous_angle = angle;
            assert!(
                position.length() > PLANET_RADIUS + 0.3,
                "inside terrain: {snapshot:?}"
            );
            assert!(
                position.length() < PLANET_RADIUS + 3.0,
                "escaped terrain: {snapshot:?}"
            );
            supported += usize::from(snapshot.grounded());
        }
        assert!(
            total_angle * -direction > std::f32::consts::TAU,
            "direction {direction} moved only {total_angle} radians"
        );
        assert!(supported > 1800, "grounded only {supported}/2400");
        assert_eq!(
            state.spaceling_snapshot().knockdowns,
            0,
            "normal walking is not a knockdown"
        );
    }
}

#[test]
fn lab_shove_is_edge_triggered_and_recovers_on_the_rotating_planet() {
    use engine_rapier::spaceling::SpacelingBalance;

    for direction in [-1.0, 1.0] {
        for walking_ticks in [0, 300, 900] {
            let mut state = SpacelingLabScenario::init(SpacelingLabConfig::default(), 0);
            for _ in 0..walking_ticks {
                step(&mut state, direction, false);
            }
            for _ in 0..120 {
                step(&mut state, 0.0, false);
            }
            // Face the requested direction, including when starting at the top.
            step(&mut state, direction, false);
            let mut saw_knockdown = false;
            let mut saw_recovery = false;
            for _ in 0..1200 {
                SpacelingLabScenario::step(
                    &mut state,
                    &[SpacelingLabAction::with_shove(0.0, false, true)],
                    Duration::from_secs_f64(1.0 / 60.0),
                );
                let snapshot = state.spaceling_snapshot();
                saw_knockdown |= snapshot.balance == SpacelingBalance::KnockedDown;
                saw_recovery |= snapshot.balance == SpacelingBalance::Recovering;
                if snapshot.recoveries > 0 {
                    break;
                }
            }
            let snapshot = state.spaceling_snapshot();
            assert!(
                saw_knockdown && saw_recovery,
                "{direction}/{walking_ticks}: {snapshot:?}"
            );
            assert_eq!(
                snapshot.recoveries, 1,
                "{direction}/{walking_ticks}: {snapshot:?}"
            );
            assert_eq!(state.shoves, 1, "holding shove must not auto-repeat");
            assert!(snapshot.grounded());
            assert_eq!(state.physics.body_count(), 2 + WOOD.len());
            assert_eq!(state.physics.collider_count(), 4 + WOOD.len());
            for _ in 0..30 {
                step(&mut state, 0.0, false);
            }
            SpacelingLabScenario::step(
                &mut state,
                &[SpacelingLabAction::with_shove(0.0, false, true)],
                Duration::from_secs_f64(1.0 / 60.0),
            );
            assert_eq!(state.shoves, 2, "releasing permits another shove");
            let fresh = SpacelingLabScenario::init(SpacelingLabConfig::default(), 0);
            assert_eq!(fresh.shoves, 0);
            assert_eq!(fresh.spaceling_snapshot().knockdowns, 0);
            assert!(fresh.last_shove.is_none());
        }
    }
}

#[test]
fn holding_jump_lands_once_and_diagnostics_match_physical_support() {
    let mut state = SpacelingLabScenario::init(SpacelingLabConfig::default(), 0);
    for _ in 0..120 {
        step(&mut state, 0.0, false);
    }
    let initial_landings = state.landings;
    let mut peak = 0.0_f32;
    for _ in 0..240 {
        step(&mut state, 0.0, true);
        peak = peak.max(state.spaceling_snapshot().motion.position.length());
    }
    let snapshot = state.spaceling_snapshot();
    // Its center stands 0.45 m up and it jumps 1.78 m.
    assert!(peak > PLANET_RADIUS + 1.95);
    assert!(snapshot.grounded());
    assert_eq!(snapshot.jumps, 1);
    assert_eq!(state.landings, initial_landings + 1);
    assert!(state.last_airtime_ticks > 30);
    assert_eq!(snapshot.support.unwrap().collider.entity, PLANET_ID);
}

#[test]
fn zero_gravity_and_invalid_configuration_remain_finite() {
    let mut state = SpacelingLabScenario::init(
        SpacelingLabConfig {
            gravity_acceleration: 0.0,
            planet_angular_velocity: 0.0,
        },
        0,
    );
    for _ in 0..120 {
        step(&mut state, 0.0, true);
    }
    assert_eq!(state.gravity, Vec2::ZERO);
    assert_eq!(state.spaceling_snapshot().jumps, 0);
    assert!(!state.spaceling_snapshot().grounded());
    let invalid = SpacelingLabScenario::init(
        SpacelingLabConfig {
            gravity_acceleration: f32::NAN,
            planet_angular_velocity: f32::INFINITY,
        },
        0,
    );
    assert_eq!(invalid.config, SpacelingLabConfig::default());
}
fn settled() -> SpacelingLabState {
    let mut state = SpacelingLabScenario::init(Default::default(), 0);
    for _ in 0..120 {
        step(&mut state, 0.0, false);
    }
    state
}

fn grip_step(state: &mut SpacelingLabState, walk: f32, grip: bool, shove: bool) {
    SpacelingLabScenario::step(
        state,
        &[SpacelingLabAction::with_grip(walk, false, shove, grip)],
        Duration::from_secs_f64(1.0 / f64::from(FIXED_HZ)),
    );
}

#[test]
fn a_press_lifts_the_stick_and_a_second_press_drops_it() {
    let mut state = settled();
    let stick = WOOD[0].body;
    let height = |state: &SpacelingLabState| {
        state.physics.motion(stick).unwrap().position.length() - PLANET_RADIUS
    };
    assert!((0.04..0.09).contains(&height(&state)));
    for _ in 0..50 {
        grip_step(&mut state, 0.0, true, false);
        assert_eq!(state.grip().unwrap().collider.entity, stick.entity);
    }
    assert!(height(&state) > WOOD[0].half.x);
    assert_eq!(state.grip().unwrap().motion, GripMotion::Holding);
    assert_eq!(SpacelingLabScenario::observe(&state).payload[0], 11);
    let start = state.physics.motion(stick).unwrap().position;
    for _ in 0..30 {
        step(&mut state, 1.0, false);
    }
    assert!(state.grip().is_some());
    assert!(state.physics.motion(stick).unwrap().position.x > start.x + 0.7);
    grip_step(&mut state, 0.0, true, false);
    assert!(state.grip().is_none());
    for _ in 0..120 {
        grip_step(&mut state, 0.0, true, false);
    }
    assert_eq!(state.physics.joint_count(), 0);
    assert_eq!(state.slips, 0);
    assert!(height(&state) < 0.17);
}

#[test]
fn pulling_the_branch_raises_one_end_and_knockdown_releases_it() {
    let mut state = settled();
    let branch = WOOD[1];
    for _ in 0..37 {
        step(&mut state, 1.0, false);
    }
    for _ in 0..36 {
        step(&mut state, 0.0, false);
    }
    for i in 0..65 {
        grip_step(&mut state, if i < 40 { 0.0 } else { -1.0 }, true, false);
    }
    let grip = state.grip().unwrap();
    assert_eq!(grip.collider.entity, branch.body.entity);
    let far = state
        .physics
        .body_point_to_world(branch.body, branch.half)
        .unwrap();
    assert!(grip.point.length() > far.length() + 0.1);
    assert!(state.spaceling_snapshot().relative_speed < -1.0);
    assert_eq!(state.facing, 1.0);
    grip_step(&mut state, 0.0, true, true);
    assert_eq!(state.spaceling_snapshot().knockdowns, 1);
    assert_eq!(
        state.grip_loss(),
        Some(engine_rapier::spaceling::grip::GripLoss::KnockedDown)
    );
    for _ in 0..180 {
        grip_step(&mut state, 0.0, true, false);
    }
    assert_eq!(state.slips, 1);
    assert!(state.grip().is_none());
    assert_eq!(state.physics.joint_count(), 0);
}

#[test]
fn backing_up_drags_an_evergreen_segment_along_the_moving_ground() {
    let mut state = settled();
    let log = WOOD[2].body;
    assert!((state.physics.body_mass(log).unwrap() - 0.15).abs() < 1e-5);
    for _ in 0..21 {
        step(&mut state, -1.0, false);
    }
    for _ in 0..36 {
        step(&mut state, 0.0, false);
    }
    let local = |state: &SpacelingLabState| {
        state
            .physics
            .motion(log)
            .unwrap()
            .position
            .rotate_radians(-state.planet.angle)
    };
    let start = local(&state);
    for i in 0..88 {
        grip_step(&mut state, if i < 40 { 0.0 } else { 1.0 }, i == 0, false);
        assert_eq!(state.grip().unwrap().collider.entity, log.entity);
        assert!(local(&state).length() < PLANET_RADIUS + 0.34);
    }
    assert!(local(&state).x > start.x + 1.0);
    assert_eq!(state.grip().unwrap().motion, GripMotion::Moving);
    assert_eq!(state.facing, -1.0);
}

#[test]
fn a_grip_on_a_slope_slips_without_moving_the_planet() {
    let mut state = settled();
    for i in 0..240 {
        if state.target().is_some_and(|(id, _)| id.entity == PLANET_ID) {
            break;
        }
        // Jump the branch so it does not get pushed up the slope ahead of us.
        step(&mut state, 1.0, i == 26);
    }
    grip_step(&mut state, 0.0, true, false);
    assert_eq!(state.grip().unwrap().collider.entity, PLANET_ID);
    for _ in 0..120 {
        grip_step(&mut state, -1.0, true, false);
    }
    assert_eq!(state.slips, 1);
    assert!(state.grip().is_none());
    let Ground::Planet(assembly) = &state.ground else {
        unreachable!()
    };
    let planet = state.physics.motion(assembly.body()).unwrap();
    assert_eq!(planet.position, state.planet.center);
    assert!((planet.angle - state.planet.angle).abs() < 1e-5);
}

#[test]
fn the_shared_clearance_controller_can_free_a_spot_on_the_lab_planet() {
    use engine_rapier::spaceling::clearance::{Clearance, ClearanceStep};
    use engine_rapier::spaceling::grip::HandObservation;

    // Approach the branch and log from opposite directions. The lab goal
    // is simply to move each one 60 cm along the turning surface.
    for (index, walk, ticks) in [(1, 1., 37), (2, -1., 21)] {
        let mut state = settled();
        for _ in 0..ticks {
            step(&mut state, walk, false);
        }
        for _ in 0..36 {
            step(&mut state, 0., false);
        }
        let object = WOOD[index].body;
        let local_x = |state: &SpacelingLabState, position: Vec2| {
            position.rotate_radians(-state.planet.angle).x
        };
        let wood = |state: &SpacelingLabState| {
            local_x(state, state.physics.motion(object).unwrap().position)
        };
        let start = wood(&state);
        let mut task = Clearance::new(object.entity.value(), -walk);
        let mut held = false;
        for _ in 0..200 {
            let p = state.spaceling_snapshot();
            let hand = state.spaceling.observe_hand(
                &state.physics,
                state.facing,
                Some(SpacelingLabState::handles(&state.ground)),
            );
            held |= matches!(hand, Some(HandObservation::Holding { object: id, .. }) if id == object.entity.value());
            let clear = (start - wood(&state)) * walk > 0.60;
            let action = task.decide(
                hand,
                clear,
                p.grounded(),
                local_x(&state, p.motion.position),
                1. / FIXED_HZ as f32,
            );
            grip_step(&mut state, action.walk, action.toggle, false);
            if task.finished() {
                break;
            }
        }
        assert!(held);
        assert_eq!(task.step(), ClearanceStep::Clear, "sample {index}");
        assert!(state.grip().is_none());
        assert!((start - wood(&state)) * walk > 0.55);
    }
}

#[test]
fn planet_camera_stays_horizon_up_and_keeps_hud_upright_as_spaceling_walks_around() {
    use engine_common::{Camera2, RenderPoint, RenderPrimitive};

    let mut state = SpacelingLabScenario::init(SpacelingLabConfig::default(), 0);
    for _ in 0..600 {
        step(&mut state, 1.0, false);
    }
    let snap = state.spaceling_snapshot();
    assert!(
        snap.up.x.abs() > 0.25,
        "spaceling should walk well off north: up={:?}",
        snap.up
    );
    let frame = SpacelingLabScenario::render_frame(&state);
    let expected_rot = Camera2::rotation_for_up(snap.up.x, snap.up.y);
    assert!((frame.camera.rotation - expected_rot).abs() < 1e-5);
    let overhead = snap.motion.position + snap.up * 2.0;
    let uv = frame
        .camera
        .world_to_viewport(RenderPoint::new(overhead.x, overhead.y), 16.0 / 9.0);
    assert!((uv.x - 0.5).abs() < 1e-3 && uv.y < 0.3, "{uv:?}");
    let title = frame
        .layers
        .iter()
        .flat_map(|l| &l.primitives)
        .find_map(|p| match p {
            RenderPrimitive::Text(t) if t.text == "SPACELING LAB" => Some(t.position),
            _ => None,
        })
        .expect("title text");
    let title_uv = frame.camera.world_to_viewport(title, 16.0 / 9.0);
    assert!(
        (title_uv.x - 0.5).abs() < 1e-3 && title_uv.y < 0.1,
        "HUD title should stay at top center of viewport: {title_uv:?}"
    );
}
