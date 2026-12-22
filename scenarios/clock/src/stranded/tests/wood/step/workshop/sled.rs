//! Replay the duel, first storm, tree fall and proof burn. The only
//! difference in the control run comes after the pilot pulls the pin.
use super::*;

fn load(state: &ClockState) -> [BodyMotion; 2] {
    let shop = workshop(state);
    let world = state.arena.world().unwrap();
    [shop.stand.unwrap().timber.body, shop.jet.body()].map(|id| world.motion(id).unwrap())
}

fn launching() -> ClockState {
    let (mut state, _) = freight::with_gate();
    freight::wait_for(&mut state, Work::Driving, 20);
    state
}

#[test]
fn refit_the_same_motor_and_move_the_loaded_deck_without_a_push_at_launch() {
    let (mut state, _) = freight::with_gate();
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
        let rig = shop.stand.unwrap();
        assert_eq!(rig.clamp, bench.clamp);
        let sawn = matches!(shop.stage, Work::Clearing | Work::Driving);
        assert_eq!(rig.timber.body != bench.timber.body, sawn);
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
            Work::Sawing | Work::Clearing | Work::Driving => {
                assert!(fitted && at_pin);
                assert!(world.connection(bench.foot).is_none());
                assert!(rig.clamped(world, &shop.jet));
                assert_eq!(
                    info.delivery.unwrap().plank,
                    bench.timber.body.entity.value()
                );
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
    let bench = workshop(&state).stand.unwrap();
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
        assert!(libm::sinf(block.angle - start[0].angle).abs() < 0.03);
        if info.firing {
            pulses += 1;
            burnout = Some(travel);
        }
        if shop.stage == Work::AwaitingPickup {
            assert!(travel >= 0.5);
            assert!(travel > burnout.unwrap() + 0.2);
            assert!(block.linear_velocity.length() < 0.05);
            assert!((1..500).contains(&info.remaining_ms));
            break;
        }
    }
    assert_eq!(workshop(&state).stage, Work::AwaitingPickup);
    assert!((1..SECOND / 2).contains(&pulses));

    // Stop the job before the first horizontal pulse. Neither the
    // unclamping nor the pilot's return trip should propel the load.
    let mut idle = launching();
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
    block_at(state, 1.55);
}

pub(super) fn block_at(state: &mut ClockState, distance: f32) {
    let [block, jet] = load(state);
    let side = (block.position.x - jet.position.x).signum();
    let id = PhysicsId::new(canonical::TEST_OBSTACLES.start);
    let world = state.arena.held_mut(Owner::Stranded).unwrap();
    assert!(world.insert_body(
        BodyId::new(id, BodyRole::PRIMARY),
        BodySpec {
            kind: BodyKind::Fixed,
            position: block.position + Vec2::X * (distance * side),
            ..Default::default()
        },
        &[ColliderSpec::ball(
            ColliderId::new(id, ColliderRole::PRIMARY, 0),
            0.12
        )]
    ));
}

#[test]
fn leave_the_proven_stand_intact_if_both_lift_and_runway_are_blocked() {
    let (mut state, _) = freight::with_gate();
    block_lane(&mut state);
    for _ in 0..8 * SECOND {
        advance_clock(&mut state);
    }
    let shop = workshop(&state);
    assert_eq!(shop.stage, Work::Tested);
    assert!(
        spaceling(&state)
            .diagnostics()
            .workshop
            .unwrap()
            .delivery
            .is_none()
    );
    assert!(
        shop.stand
            .unwrap()
            .secured(state.arena.world().unwrap(), &shop.jet)
    );
    assert!((shop.jet.remaining() - 0.5).abs() < 1e-5);
}

#[test]
fn a_new_obstacle_cuts_thrust_before_the_next_physics_step() {
    let mut state = launching();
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
    let mut state = freight::proven(60);
    freight::wait_for(&mut state, Work::Turning, 20);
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

#[test]
fn landing_on_the_motor_still_leaves_a_way_to_pick_it_up() {
    let mut state = until(Work::Fetching);
    let pilot = spaceling(&state);
    let shop = workshop(&state);
    let jet = shop.jet.body();
    let casing = shop.jet.collider();
    let target = pilot.place.feet();
    let world = state.arena.held_mut(Owner::Stranded).unwrap();
    // A loose motor can move after the pilot chooses the landing.
    assert!(world.set_pose(jet, target + Vec2::Y * thruster::HALF.y, 0., true));
    assert!(world.set_velocity(jet, Vec2::ZERO, 0., true));

    let mut aboard = false;
    let mut held = false;
    for _ in 0..scavenging::LIMIT {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        let world = state.arena.world().unwrap();
        let suit = pilot.spaceling.snapshot(world).unwrap();
        if suit.support.is_some_and(|s| s.collider == casing) {
            aboard = true;
        }
        if let Some(grip) = pilot.spaceling.grip(world) {
            assert!(aboard);
            assert_eq!(grip.collider, casing);
            assert!(suit.support.is_none_or(|s| s.collider != casing));
            held = true;
        }
        if workshop(&state).stage == Work::Tested {
            assert!(aboard && held);
            assert_eq!(workshop(&state).jet.body(), jet);
            return;
        }
    }
    panic!("the pilot never brought back the motor");
}
