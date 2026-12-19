//! A loose motor may no longer be where the pod left it.
use super::*;

#[test]
fn approach_an_engine_by_the_wall_from_inside_the_frame() {
    let mut state = until(Work::Pinning);
    let old = spaceling_mut(&mut state).workshop.take().unwrap();
    let jet = old.jet.body();
    let world = state.arena.world().unwrap();
    let at = world.motion(jet).unwrap().position;
    let shop = Workshop::new(old.jet, world);
    let pilot = spaceling_mut(&mut state);
    pilot.workshop = Some(shop);
    // Bring the edge of the visible floor up to the loose engine.
    // The real flight path and the tree on the bank stay unchanged.
    let left = at.x - 0.5;
    pilot.layout.bounds_min.x += left - pilot.floor_span()[0];
    let floor = pilot.layout.floor_y;
    freight::wait_for(&mut state, Work::Fetching, 5);
    let landing = spaceling(&state).place.feet();
    assert_eq!(landing, Vec2::new(at.x + 1., floor));

    // The only nozzle-side landing is now beyond the safe floor.
    let world = state.arena.held_mut(Owner::Stranded).unwrap();
    assert!(world.set_pose(jet, at, 0., true));
    for _ in 0..8 * SECOND {
        advance_clock(&mut state);
        assert!(spaceling(&state).place.feet().x >= left);
        if workshop(&state).stage == Work::Stopped {
            no_hand_joint(&state);
            return;
        }
    }
    panic!("the pilot kept searching outside the frame");
}

#[test]
fn the_pilot_checks_for_crows_before_crossing_to_the_nozzle() {
    let mut state = until(Work::Fetching);
    let jet = workshop(&state).jet.body();
    let landing = spaceling(&state).place.feet();
    let world = state.arena.held_mut(Owner::Stranded).unwrap();
    let at = landing + Vec2::new(-1., thruster::HALF.y);
    assert!(world.set_pose(jet, at, 0., true));
    assert!(world.set_velocity(jet, Vec2::ZERO, 0., true));
    for _ in 0..8 * SECOND {
        advance_clock(&mut state);
        if spaceling(&state).flight.is_none() {
            break;
        }
    }
    assert_eq!(workshop(&state).stage, Work::Fetching);
    assert_eq!(spaceling(&state).phase, Phase::Standing);
    let mut view = state.stranded_view();
    view.birds = one_crow(None, Some(landing - Vec2::X * 2.1));
    let world = state.arena.held_mut(Owner::Stranded).unwrap();
    let pilot = state.stranded.spaceling.as_mut().unwrap();
    let suit = pilot.spaceling.snapshot(world).unwrap();
    assert!(pilot.tend_workshop(world, suit, view));
    assert!(pilot.flight.is_none());
    assert_eq!(workshop(&state).stage, Work::Stopped);
}

#[test]
fn the_pilot_faces_the_walk_while_searching_for_a_missing_engine() {
    let mut state = until(Work::Fetching);
    let jet = workshop(&state).jet.body();
    let world = state.arena.held_mut(Owner::Stranded).unwrap();
    let at = world.motion(jet).unwrap().position;
    assert!(world.set_pose(jet, at - Vec2::X * 5., 0., true));
    for _ in 0..10 * SECOND {
        advance_clock(&mut state);
        let pilot = spaceling(&state);
        if pilot.flight.is_none() && pilot.control.walk != 0. {
            assert_eq!(workshop(&state).stage, Work::Fetching);
            let world = state.arena.world().unwrap();
            assert!(
                pilot
                    .spaceling
                    .visible_material(world, |id| id.entity == jet.entity)
                    .is_empty()
            );
            assert_eq!(pilot.facing, pilot.control.walk.signum());
            assert!(pilot.stride().is_some());
            return;
        }
    }
    panic!("never searched for the engine on foot");
}

#[test]
fn a_slight_lean_is_not_a_completed_pull() {
    for tilt in [-1., 1.] {
        tip_leaning_engine(tilt);
    }
}

fn tip_leaning_engine(tilt: f32) {
    let mut state = until(Work::Fetching);
    let jet = workshop(&state).jet.body();
    let floor = spaceling(&state).layout.floor_y;
    let approach = spaceling(&state).place.feet().x;
    let world = state.arena.held_mut(Owner::Stranded).unwrap();
    let x = world.motion(jet).unwrap().position.x;
    let side = (x - approach).signum();
    // A 22 mm chip under either corner leaves the casing leaning
    // about six degrees before the pilot takes hold.
    let chip = PhysicsId::new(canonical::TEST_OBSTACLES.start);
    assert!(world.insert_body(
        BodyId::new(chip, BodyRole::PRIMARY),
        BodySpec {
            kind: BodyKind::Fixed,
            position: Vec2::new(x + tilt * side * 0.12, floor + 0.011),
            ..Default::default()
        },
        &[ColliderSpec::cuboid(
            ColliderId::new(chip, ColliderRole::PRIMARY, 0),
            0.03,
            0.011
        )]
    ));
    assert!(world.set_pose(
        jet,
        Vec2::new(x, floor + thruster::HALF.x + 0.011),
        std::f32::consts::FRAC_PI_2 + tilt * side * 0.1,
        true,
    ));
    assert!(world.set_velocity(jet, Vec2::ZERO, 0., true));
    freight::wait_for(&mut state, Work::Tipping, 10);
    let motion = state.arena.world().unwrap().motion(jet).unwrap();
    let lean = Vec2::from_radians(motion.angle);
    assert!(lean.x * side * tilt < -0.06 && lean.y > 0.99, "{motion:?}");
    freight::wait_for(&mut state, Work::Carrying, 8);
    let hand = spaceling(&state)
        .spaceling
        .grip(state.arena.world().unwrap())
        .unwrap();
    assert_eq!(hand.collider, workshop(&state).jet.collider());
}
