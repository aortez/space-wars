//! Replay the duel, first storm, tree fall and proof burn. The only
//! difference in the control run comes after the pilot pulls the pin.
use super::*;

fn load(state: &ClockState) -> [BodyMotion; 2] {
    let shop = workshop(state);
    let world = state.arena.world().unwrap();
    [shop.stand.unwrap().timber.body, shop.jet.body()].map(|id| world.motion(id).unwrap())
}

#[test]
fn refit_the_same_motor_and_move_the_block_without_a_push_at_launch() {
    let mut state = until(Work::Tested);
    let shop = workshop(&state);
    let bench = shop.stand.unwrap();
    let engine = shop.jet.body();
    let [wood, jet] = load(&state);
    let side = (wood.position.x - jet.position.x).signum();
    let world = state.arena.world().unwrap();
    let pin = bench.peg_head(world).unwrap();
    let far = (pin.x - wood.position.x) * side > 0.;
    let jumps = spaceling(&state).spaceling.snapshot(world).unwrap().jumps;
    let mut held = false;
    let mut loose = false;
    let mut fitted = false;
    let mut at_pin = false;
    for _ in 0..30 * SECOND {
        advance_clock(&mut state);
        let shop = workshop(&state);
        let pilot = spaceling(&state);
        let world = state.arena.world().unwrap();
        let info = pilot.diagnostics().workshop.unwrap();
        assert_eq!(info.remaining_ms, 500);
        assert!(!info.firing);
        assert_eq!(shop.jet.body(), engine);
        assert_eq!(shop.stand.unwrap().timber.body, bench.timber.body);
        let [block, motor] = load(&state);
        let grip = pilot.spaceling.grip(world);
        match shop.stage {
            Work::Tested | Work::Unclamping => assert!(bench.secured(world, &shop.jet)),
            Work::Turning | Work::Seating => {
                assert!(bench.anchored(world));
                assert!(world.connection(bench.clamp).is_none());
                if let Some(hand) = grip {
                    assert_eq!(hand.collider, shop.jet.collider());
                    held = true;
                } else {
                    loose = true;
                }
            }
            Work::Unpinning => {
                assert!(held && loose);
                assert!(grip.is_none());
                assert!(bench.secured(world, &shop.jet));
                assert!(motor.position.y < block.position.y);
                assert!(Vec2::from_radians(motor.angle).x * side > 0.99);
                fitted = true;
                if let Some(hand) = shop.hand {
                    assert!(hand.distance_to(pin) < 0.01);
                    assert!((pilot.feet.x - block.position.x) * (pin.x - block.position.x) > 0.);
                    at_pin = true;
                }
            }
            Work::Clearing | Work::Driving => {
                assert!(fitted && at_pin);
                assert!(world.connection(bench.foot).is_none());
                assert!(bench.clamped(world, &shop.jet));
                if shop.stage == Work::Driving {
                    assert_eq!(info.travel_mm, Some(0));
                    let suit = pilot.spaceling.snapshot(world).unwrap();
                    assert_eq!(suit.jumps - jumps, if far { 2 } else { 0 });
                    assert!(block.linear_velocity.length() < 0.02);
                    break;
                }
            }
            other => panic!("refit stopped at {other:?}"),
        }
    }
    assert_eq!(workshop(&state).stage, Work::Driving);
    let start = load(&state);
    let mut pulses = 0;
    let mut burnout = None;
    for _ in 0..90 {
        advance_clock(&mut state);
        let shop = workshop(&state);
        let world = state.arena.world().unwrap();
        let pilot = spaceling(&state);
        let info = pilot.diagnostics().workshop.unwrap();
        let [block, motor] = load(&state);
        let travel = (block.position.x - start[0].position.x) * side;
        assert!(bench.clamped(world, &shop.jet));
        assert!(world.connection(bench.foot).is_none());
        assert!(pilot.spaceling.grip(world).is_none());
        assert!((motor.position.x - pilot.feet.x) * side > 2.);
        assert!((travel * 1000. - info.travel_mm.unwrap() as f32).abs() < 1.);
        assert!((block.angle - start[0].angle).sin().abs() < 0.03);
        if info.firing {
            pulses += 1;
            burnout = Some(travel);
        }
        if shop.stage == Work::Parked {
            assert!(travel > 1.);
            assert!(travel > burnout.unwrap() + 0.2);
            assert!(block.linear_velocity.length() < 0.05);
            assert_eq!(info.remaining_ms, 0);
            break;
        }
    }
    assert_eq!(workshop(&state).stage, Work::Parked);
    assert_eq!(pulses, SECOND / 2);

    // Stop the job before the first horizontal pulse. Neither the
    // unclamping nor the pilot's return trip should propel the load.
    let mut idle = until(Work::Driving);
    assert_eq!(load(&idle), start);
    let pilot = idle.stranded.spaceling.as_mut().unwrap();
    pilot.interrupt_workshop(idle.arena.held_mut(Owner::Stranded).unwrap());
    for _ in 0..90 {
        advance_clock(&mut idle);
        let [block, _] = load(&idle);
        assert!(block.position.distance_to(start[0].position) < 0.005);
    }
    let shop = workshop(&idle);
    assert_eq!(shop.stage, Work::Stopped);
    assert!((shop.jet.remaining() - 0.5).abs() < 1e-5);
    assert!(bench.clamped(idle.arena.world().unwrap(), &shop.jet));
}

pub(super) fn block_lane(state: &mut ClockState) {
    let [block, jet] = load(state);
    let side = (block.position.x - jet.position.x).signum();
    let id = PhysicsId::new(canonical::TEST_OBSTACLES.start);
    let world = state.arena.held_mut(Owner::Stranded).unwrap();
    assert!(world.insert_body(
        BodyId::new(id, BodyRole::PRIMARY),
        BodySpec {
            kind: BodyKind::Fixed,
            position: block.position + Vec2::X * (1.55 * side),
            ..Default::default()
        },
        &[ColliderSpec::ball(
            ColliderId::new(id, ColliderRole::PRIMARY, 0),
            0.12
        )]
    ));
}

#[test]
fn leave_the_proven_stand_intact_if_the_runway_is_blocked() {
    let mut state = until(Work::Tested);
    block_lane(&mut state);
    for _ in 0..8 * SECOND {
        advance_clock(&mut state);
    }
    let shop = workshop(&state);
    assert_eq!(shop.stage, Work::Tested);
    assert!(
        shop.stand
            .unwrap()
            .secured(state.arena.world().unwrap(), &shop.jet)
    );
    assert!((shop.jet.remaining() - 0.5).abs() < 1e-5);
}

#[test]
fn a_new_obstacle_cuts_thrust_before_the_next_physics_step() {
    let mut state = until(Work::Driving);
    for _ in 0..5 {
        advance_clock(&mut state);
    }
    let shop = workshop(&state);
    let charge = shop.jet.remaining();
    let bench = shop.stand.unwrap();
    assert_eq!(shop.fired, 35);
    block_lane(&mut state);
    advance_clock(&mut state);
    let pilot = spaceling(&state);
    let info = pilot.diagnostics().workshop.unwrap();
    assert_eq!(info.stage, Work::Stopped);
    assert!(!info.firing);
    assert!(info.travel_mm.unwrap() > 0);
    let shop = workshop(&state);
    assert_eq!(shop.jet.remaining(), charge);
    assert!(bench.clamped(state.arena.world().unwrap(), &shop.jet));
}

#[test]
fn an_interrupted_turn_releases_the_engine_and_keeps_the_peg() {
    let mut state = until(Work::Turning);
    let bench = workshop(&state).stand.unwrap();
    assert!(
        spaceling(&state)
            .spaceling
            .grip(state.arena.world().unwrap())
            .is_some()
    );
    start(&mut state, ClockEventKind::Rain);
    let shop = workshop(&state);
    let world = state.arena.world().unwrap();
    assert_eq!(shop.stage, Work::Stopped);
    assert!(spaceling(&state).spaceling.grip(world).is_none());
    assert!(bench.anchored(world));
    assert!(!bench.clamped(world, &shop.jet));
    assert!(world.contains_body(shop.jet.body()));
    assert!((shop.jet.remaining() - 0.5).abs() < 1e-5);
}

#[test]
fn tip_an_engine_resting_on_either_end_before_hauling_it() {
    for sign in [-1., 1.] {
        let mut state = until(Work::Fetching);
        let jet = workshop(&state).jet.body();
        let floor = spaceling(&state).layout.floor_y;
        // The opening above leaves the jet horizontal. Reproduce the
        // two end-on landings while the pilot is away at the stand.
        let world = state.arena.held_mut(Owner::Stranded).unwrap();
        let x = world.motion(jet).unwrap().position.x;
        assert!(world.set_pose(
            jet,
            Vec2::new(x, floor + thruster::HALF.x),
            sign * std::f32::consts::FRAC_PI_2,
            true
        ));
        assert!(world.set_velocity(jet, Vec2::ZERO, 0., true));

        let mut gripped = false;
        let mut tumbled = false;
        let mut picked_up = false;
        for _ in 0..30 * SECOND {
            advance_clock(&mut state);
            let shop = workshop(&state);
            let world = state.arena.world().unwrap();
            let pilot = spaceling(&state);
            let grip = pilot.spaceling.grip(world);
            let motion = world.motion(jet).unwrap();
            let axis = Vec2::from_radians(motion.angle);
            match shop.stage {
                Work::Tipping => {
                    if let Some(hand) = grip {
                        assert_eq!(hand.collider, shop.jet.collider());
                        assert!(axis.y * sign > 0.99);
                        gripped = true;
                    } else if axis.x.abs() > 0.99 {
                        tumbled = true;
                    }
                }
                Work::Carrying => {
                    assert!(gripped && tumbled);
                    let hand = grip.unwrap();
                    assert_eq!(hand.collider, shop.jet.collider());
                    if !picked_up {
                        assert!(axis.x * hand.side > 0.95);
                    }
                    picked_up = true;
                }
                Work::Tested | Work::Stopped => break,
                _ => {}
            }
        }
        let shop = workshop(&state);
        assert!(picked_up);
        assert_eq!(shop.stage, Work::Tested);
        assert_eq!(shop.jet.body(), jet);
        assert_eq!(shop.fired, SECOND / 2);
    }
}
