//! Two openings reach the same job with different tank landings. Keep
//! the duel, the fall, the operator, the material and the running face.
use super::*;
use engine_common::ClockSledDelivery;

fn proven(first_delay: u64) -> ClockState {
    for delay in [first_delay, 220] {
        let mut state = first_shower_after(4. / 3., 3268, [12, 28, 6], advance_clock, delay);
        drop_tree(&mut state, advance_clock);
        for _ in 0..60 * SECOND {
            advance_clock(&mut state);
            let Some(pilot) = &state.stranded.spaceling else {
                break;
            };
            if pilot
                .workshop
                .as_ref()
                .is_some_and(|s| s.stage == Work::Tested)
            {
                return state;
            }
        }
    }
    panic!("neither opening supplied a test stand")
}

fn planned() -> ClockState {
    let mut state = proven(150);
    wait_for(&mut state, Work::Sawing, 15);
    state
}

fn wait_for(state: &mut ClockState, stage: Work, seconds: u64) {
    for _ in 0..seconds * SECOND {
        if workshop(state).stage == stage {
            return;
        }
        advance_clock(state);
    }
    panic!("wanted {stage:?}, got {:?}", spaceling(state).diagnostics())
}

fn target(state: &ClockState) -> ClockSledDelivery {
    spaceling(state)
        .diagnostics()
        .workshop
        .unwrap()
        .delivery
        .unwrap()
}

#[test]
fn a_near_peg_lets_the_pilot_send_the_sled_through_a_low_opening() {
    let mut state = proven(240);
    let shop = workshop(&state);
    let bench = shop.stand.unwrap();
    let world = state.arena.world().unwrap();
    let start = world.motion(bench.timber.body).unwrap().position;
    let side = (start.x - world.motion(shop.jet.body()).unwrap().position.x).signum();
    assert!((bench.peg_head(world).unwrap().x - start.x) * side < 0.);
    // A 60 cm opening admits the 50 cm sled. The operator is 90 cm tall.
    let floor = spaceling(&state).layout.floor_y;
    let id = PhysicsId::new(canonical::TEST_OBSTACLES.start);
    let gate = ColliderId::new(id, ColliderRole::PRIMARY, 0);
    let world = state.arena.held_mut(Owner::Stranded).unwrap();
    assert!(world.insert_body(
        BodyId::new(id, BodyRole::PRIMARY),
        BodySpec {
            kind: BodyKind::Fixed,
            position: Vec2::new(start.x + side * 0.35, floor + 1.),
            ..Default::default()
        },
        &[ColliderSpec::cuboid(gate, 0.05, 0.4)]
    ));
    wait_for(&mut state, Work::Driving, 20);
    let sled = workshop(&state).stand.unwrap();
    for _ in 0..2 * SECOND {
        advance_clock(&mut state);
        let world = state.arena.world().unwrap();
        assert!(world.surface_contacts(gate).next().is_none());
        let shop = workshop(&state);
        if matches!(shop.stage, Work::AwaitingPickup | Work::Parked) {
            assert!(sled.clamped(world, &shop.jet));
            // Even the trailing edge of the original timber is through.
            let x = world.motion(bench.timber.body).unwrap().position.x;
            assert!((x - start.x) * side > 0.40 + bench.timber.half.x);
            return;
        }
    }
    panic!("sled failed to clear the opening")
}

fn deliver() -> (ClockState, BodyId) {
    let mut state = planned();
    let job = target(&state);
    let original = workshop(&state).stand.unwrap();
    let plank = original.timber.body;
    assert_eq!(plank.entity.value(), job.plank);
    assert_eq!(job.error_mm, None);
    assert_eq!(job.pickup_mm.abs_diff(job.target_mm), 650);
    assert!(!original.anchored(state.arena.world().unwrap()));
    wait_for(&mut state, Work::Driving, 10);
    let rig = workshop(&state).stand.unwrap();
    let deck = rig.timber.body;
    assert_ne!(plank, deck);
    let world = state.arena.world().unwrap();
    assert!((world.body_mass(deck).unwrap() - 0.045).abs() < 1e-5);
    assert!((world.body_mass(plank).unwrap() - 0.030).abs() < 1e-5);
    assert!(state.grove.iter().any(|tree| {
        [deck, plank]
            .iter()
            .all(|id| tree.offcuts().iter().any(|w| w.body == *id))
    }));
    let initial = world.motion(plank).unwrap().position.x;
    wait_for(&mut state, Work::AwaitingPickup, 2);
    let pilot = spaceling(&state);
    let info = pilot.diagnostics().workshop.unwrap();
    let world = state.arena.world().unwrap();
    assert!(rig.clamped(world, &workshop(&state).jet));
    let cargo = ColliderId::new(plank.entity, ColliderRole::PRIMARY, 0);
    assert!(
        world
            .surface_contacts(cargo)
            .any(|c| c.collider.entity == deck.entity && c.normal.y > 0.99)
    );
    assert!(pilot.spaceling.grip(world).is_none());
    let x = world.motion(plank).unwrap().position.x;
    assert!((x - initial).abs() >= 0.5);
    assert!((x * 1000. - job.target_mm as f32).abs() <= 70.);
    assert!((1..500).contains(&info.remaining_ms));
    assert_eq!(target(&state).target_mm, job.target_mm);
    assert!(target(&state).error_mm.unwrap().abs() <= 70);

    // The old roof vanishes while the wood waits on the floor.
    let old = blocks_of(&state)
        .into_iter()
        .find(|b| b.key == job.site)
        .unwrap();
    let mut gone = false;
    let mut gripped = false;
    for _ in 0..115 * SECOND {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        let world = state.arena.world().unwrap();
        let diag = pilot.diagnostics();
        let trip = diag.wood_trip.unwrap();
        let suit = pilot.spaceling.snapshot(world).unwrap();
        assert_eq!(trip.entity, job.plank);
        assert_eq!(diag.workshop.unwrap().remaining_ms, info.remaining_ms);
        if pilot.digits[3] == Some(1) && !gone {
            assert_eq!(workshop(&state).stage, Work::AwaitingPickup);
            assert!(!blocks_of(&state).contains(&old));
            gone = true;
        }
        if trip.stage == Stage::Carrying {
            assert!(gone);
            assert_eq!(
                pilot.spaceling.grip(world).unwrap().collider.entity,
                plank.entity
            );
            gripped |= pilot.feet.y > pilot.layout.floor_y + 10.;
        }
        if trip.stage == Stage::Delivered && trip.step_on.is_some() {
            assert!(gripped);
            assert_eq!(trip.step_on, Some(job.site));
            assert_ne!(pilot.perch.unwrap().surface, old.surface);
            assert_eq!(workshop(&state).stage, Work::Parked);
            assert_eq!(suit.support.unwrap().collider.entity, plank.entity);
            assert!(pilot.spaceling.grip(world).is_none());
            assert!(rig.clamped(world, &workshop(&state).jet));
            return (state, plank);
        }
    }
    panic!(
        "never stood on the plank: {:?}",
        spaceling(&state).diagnostics()
    )
}

#[test]
fn the_plank_that_rode_the_sled_keeps_boots_dry_on_a_later_digit() {
    let mut first = None;
    for keep in [true, false] {
        let (mut state, plank) = deliver();
        for _ in 0..SECOND {
            advance_clock(&mut state);
        }
        let mark = (
            state.simulation_tick(),
            spaceling(&state).feet,
            target(&state),
        );
        assert_eq!(*first.get_or_insert(mark), mark);
        if !keep {
            // Give the same storm the same pilot on bare stone.
            let floor = spaceling(&state).layout.floor_y;
            let world = state.arena.world_mut().unwrap();
            let angle = world.motion(plank).unwrap().angle;
            assert!(world.set_pose(plank, Vec2::new(1., floor + 1.), angle, true));
        }
        start(&mut state, ClockEventKind::Rain);
        let mut wet = 0;
        for _ in 0..20 * SECOND {
            advance_clock(&mut state);
            let Some(ActiveEvent::Rain(rain)) = &state.active_event else {
                panic!("short shower");
            };
            let pilot = spaceling(&state);
            let ledge = pilot.perch.unwrap();
            if keep {
                let suit = pilot
                    .spaceling
                    .snapshot(state.arena.world().unwrap())
                    .unwrap();
                assert_eq!(suit.support.unwrap().collider.entity, plank.entity);
            }
            if ledge.wet_boot(rain, pilot.feet, pilot.angle) {
                wet += 1;
            }
        }
        if keep {
            assert_eq!(wet, 0);
        } else {
            assert!(wet > 5 * SECOND);
        }
    }
}

fn interrupted_launch() -> ClockState {
    let mut state = planned();
    wait_for(&mut state, Work::Clearing, 10);
    read(&mut state, [12, 31, 0]);
    wait_for(&mut state, Work::AwaitingLedge, 5);
    for _ in 0..5 * SECOND {
        advance_clock(&mut state);
        assert_eq!(workshop(&state).stage, Work::AwaitingLedge);
    }
    assert_eq!(
        spaceling(&state)
            .diagnostics()
            .workshop
            .unwrap()
            .remaining_ms,
        500
    );
    no_hand_joint(&state);
    state
}

#[test]
fn a_digit_change_before_ignition_saves_the_charge_for_a_fresh_ledge() {
    let mut state = interrupted_launch();
    let goal = target(&state);
    read(&mut state, [12, 32, 0]);
    wait_for(&mut state, Work::Driving, 30);
    assert_eq!(target(&state), goal);
    wait_for(&mut state, Work::AwaitingPickup, 2);
    assert!(target(&state).error_mm.unwrap().abs() <= 70);
}

#[test]
fn an_obstruction_while_the_sled_waits_prevents_a_restart() {
    let mut state = interrupted_launch();
    sled::block_lane(&mut state);
    read(&mut state, [12, 32, 0]);
    wait_for(&mut state, Work::Stopped, 30);
    let info = spaceling(&state).diagnostics().workshop.unwrap();
    assert_eq!(info.remaining_ms, 500);
    assert_eq!(info.travel_mm, None);
}

#[test]
fn a_load_knocked_off_during_the_return_cannot_be_collected() {
    let mut state = planned();
    wait_for(&mut state, Work::Unloading, 110);
    let plank = BodyId::new(PhysicsId::new(target(&state).plank), BodyRole::PRIMARY);
    let world = state.arena.world_mut().unwrap();
    assert!(world.set_velocity(plank, Vec2::new(3., 5.), 0., true));
    wait_for(&mut state, Work::Stopped, 10);
    no_hand_joint(&state);
    assert_eq!(
        spaceling(&state).diagnostics().wood_trip.unwrap().step_on,
        None
    );
}
