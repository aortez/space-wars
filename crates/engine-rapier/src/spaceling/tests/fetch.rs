use super::*;
use crate::spaceling::{
    fetch::{Fetch, FetchAction, FetchStep},
    grip::{GripMotion, HandObservation},
};

fn block(world: &mut PhysicsWorld, object: u64, x: f32) -> ColliderId {
    let id = PhysicsId::new(object);
    let collider = ColliderId::new(id, ColliderRole::PRIMARY, 0);
    assert!(world.insert_body(
        BodyId::new(id, BodyRole::PRIMARY),
        BodySpec {
            kind: BodyKind::Fixed,
            position: Vec2::new(x, 0.5),
            ..Default::default()
        },
        &[ColliderSpec::cuboid(collider, 0.1, 0.5)]
    ));
    collider
}

#[test]
fn sight_reaches_beyond_the_hand_but_stops_at_walls_and_at_two_meters() {
    let (mut world, mut pilot) = floor_fixture(0., Vec2::ZERO);
    let left = block(&mut world, 3, -1.25);
    let right = block(&mut world, 4, 1.8);
    let far = block(&mut world, 5, -2.5);
    settle(&mut world, &mut pilot);
    let eligible = |id| [left, right, far].contains(&id);
    let scan = |world: &PhysicsWorld| pilot.visible_material(world, eligible);
    let initial = scan(&world);
    assert_eq!(
        initial.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        [3, 4]
    );
    assert!((initial[0].1.x + 1.15).abs() < 0.001);
    assert!(pilot.grip_target(&world, -1., eligible).is_none());
    assert!(pilot.grip_target(&world, 1., eligible).is_none());
    world.remove_entity(left.entity);
    block(&mut world, 6, 0.9); // Outside the filter, still opaque.
    world.step(DT);
    assert!(scan(&world).is_empty());
}

#[test]
fn several_visible_faces_of_a_fragment_give_one_nearby_place_to_try() {
    let (mut world, mut pilot) = floor_fixture(0., Vec2::ZERO);
    let object = PhysicsId::new(3);
    let face = |part, x, y| {
        let id = ColliderId::new(object, ColliderRole::PRIMARY, part);
        let mut collider = ColliderSpec::cuboid(id, 0.1, 0.1);
        collider.local_position = Vec2::new(x, y);
        collider
    };
    assert!(world.insert_body(
        BodyId::new(object, BodyRole::PRIMARY),
        BodySpec {
            kind: BodyKind::Fixed,
            ..Default::default()
        },
        &[face(0, 1.6, 0.8), face(1, 0.8, 0.25)]
    ));
    settle(&mut world, &mut pilot);
    let scan = |part: Option<u16>| {
        pilot.visible_material(&world, |id| {
            id.entity == object && part.is_none_or(|p| id.part == p)
        })
    };
    assert_eq!(scan(Some(0)).len(), 1);
    assert_eq!(scan(Some(1)).len(), 1);
    assert_eq!(scan(None), scan(Some(1)));
}

#[test]
fn an_empty_stretch_gets_one_sweep_in_each_direction() {
    for sign in [-1., 1.] {
        let (mut world, mut pilot) = floor_fixture(0., Vec2::ZERO);
        settle(&mut world, &mut pilot);
        let mut job = Fetch::new(sign * 1.5, -sign * 2.);
        let mut reached_limit = false;
        for _ in 0..360 {
            let suit = pilot.snapshot(&world).unwrap();
            let pos = suit.motion.position.x * sign;
            assert!((-2.05..1.55).contains(&pos));
            reached_limit |= pos < -1.88;
            let action = job.decide(&suit, None, Vec::new, |p| p.x, DT);
            assert!(!action.toggle);
            tick(
                &mut world,
                &mut pilot,
                SpacelingControl {
                    walk: action.walk,
                    jump_held: action.jump_held,
                },
                GRAVITY,
            );
        }
        assert!(reached_limit);
        assert!(pilot.snapshot(&world).unwrap().motion.position.x * sign > 1.38);
        assert_eq!(job.step(), FetchStep::Exhausted);
    }
}

#[test]
fn a_stalled_load_is_tried_once_even_if_it_stays_in_view() {
    let (mut world, mut pilot) = floor_fixture(0., Vec2::ZERO);
    let fixed = block(&mut world, 3, -1.35);
    settle(&mut world, &mut pilot);
    let mut job = Fetch::new(0.5, -2.);
    let eligible = |id| id == fixed;
    let mut facing = 1.;
    let mut toggles = 0;
    let mut stalled = false;
    for _ in 0..480 {
        let hand = pilot.observe_hand(&world, facing, Some(eligible));
        stalled |= matches!(
            hand,
            Some(HandObservation::Holding {
                motion: GripMotion::Stalled,
                ..
            })
        );
        let action = job.decide(
            &pilot.snapshot(&world).unwrap(),
            hand,
            || pilot.visible_material(&world, eligible),
            |p| p.x,
            DT,
        );
        toggles += u32::from(action.toggle);
        pilot.control_grip(
            &mut world,
            &mut facing,
            action.walk,
            action.toggle,
            eligible,
        );
        tick(
            &mut world,
            &mut pilot,
            SpacelingControl {
                walk: action.walk,
                jump_held: action.jump_held,
            },
            GRAVITY,
        );
    }
    assert!(stalled && pilot.grip(&world).is_none());
    assert_eq!(toggles, 2);
    assert_eq!(job.step(), FetchStep::Exhausted);
    assert!(job.sightings().any(|s| s.object == 3 && s.rejected));
}

#[test]
fn a_moving_target_updates_its_position_but_a_replacement_needs_a_new_decision() {
    let (mut world, mut pilot) = floor_fixture(0., Vec2::ZERO);
    let mut job = Fetch::new(1.5, -2.);
    let along = |p: Vec2| p.x;
    let falling = pilot.snapshot(&world).unwrap();
    let action = job.decide(&falling, None, || panic!("airborne"), along, DT);
    assert_eq!(action, FetchAction::default());
    settle(&mut world, &mut pilot);
    let suit = pilot.snapshot(&world).unwrap();
    let at = |x| Vec2::new(x, 0.5);
    job.decide(&suit, None, || vec![(8, at(0.9)), (9, at(-0.7))], along, DT);
    assert_eq!(job.target(), Some(9));
    let walk = job.decide(&suit, None, || vec![(9, at(0.7))], along, DT);
    assert!(walk.walk > 0.);
    let other = HandObservation::Reachable {
        object: 7,
        point: at(0.39),
    };
    let action = job.decide(&suit, Some(other), || vec![(9, at(0.39))], along, DT);
    assert!(!action.toggle);
    let action = job.decide(&suit, Some(other), || vec![(7, at(0.39))], along, DT);
    assert!(!action.toggle);
    assert_eq!(job.step(), FetchStep::TryAnother);
    assert!(job.sightings().any(|s| s.object == 9 && s.rejected));
}

fn held(object: u64, x: f32, motion: GripMotion) -> Option<HandObservation> {
    Some(HandObservation::Holding {
        object,
        point: Vec2::new(x, 0.5),
        side: x.signum(),
        force: 1.,
        motion,
    })
}

#[test]
fn only_a_nearby_piece_in_the_path_of_a_pull_justifies_a_detour() {
    let (mut world, mut pilot) = floor_fixture(0., Vec2::ZERO);
    settle(&mut world, &mut pilot);
    let suit = pilot.snapshot(&world).unwrap();
    // The load itself, wood behind, ahead or overhead, and a stalled push.
    for (object, x, y, side) in [
        (3, 0.2, 0.5, -1.),
        (4, -0.2, 0.5, -1.),
        (4, 0.6, 0.5, -1.),
        (4, 0.2, 1.5, -1.),
        (4, 0.2, 0.5, 1.),
    ] {
        let mut job = Fetch::new(1., -2.).with_load(3, 0.4 * side);
        let action = job.decide(
            &suit,
            held(3, 0.4 * side, GripMotion::Stalled),
            || vec![(object, Vec2::new(x, y))],
            |p| p.x,
            DT,
        );
        assert!(action.toggle);
        assert!(job.clearance().is_none());
        assert_eq!(job.step(), FetchStep::TryAnother);
    }
}

#[test]
fn a_piece_rejected_as_a_load_can_still_be_pushed_aside() {
    let (mut world, mut pilot) = floor_fixture(0., Vec2::ZERO);
    settle(&mut world, &mut pilot);
    let suit = pilot.snapshot(&world).unwrap();
    let trunk = Vec2::new(0.2, 0.5);
    let log = Vec2::new(-0.4, 0.5);
    let mut job = Fetch::new(1., -2.).with_load(4, trunk.x);
    let step =
        |job: &mut Fetch, hand| job.decide(&suit, hand, || vec![(3, log), (4, trunk)], |p| p.x, DT);
    step(&mut job, held(4, trunk.x, GripMotion::Stalled));
    assert_eq!(job.step(), FetchStep::TryAnother);
    let reachable = Some(HandObservation::Reachable {
        object: 3,
        point: log,
    });
    for _ in 0..45 {
        if step(&mut job, reachable).toggle {
            break;
        }
    }
    assert_eq!(job.step(), FetchStep::Grip);
    assert_eq!(job.target(), Some(3));
    assert!(job.sightings().any(|s| s.object == 4 && s.rejected));
    assert!(step(&mut job, held(3, log.x, GripMotion::Stalled)).toggle);
    assert_eq!(job.step(), FetchStep::ClearPath);
    assert_eq!(job.clearance().unwrap().obstacle(), Some(4));
}

#[test]
fn a_second_stall_cannot_start_another_detour_for_the_same_load() {
    let (mut world, mut pilot) = floor_fixture(0., Vec2::ZERO);
    settle(&mut world, &mut pilot);
    let suit = pilot.snapshot(&world).unwrap();
    for toward in [-1., 1.] {
        let load = Vec2::new(-0.4 * toward, 0.5);
        let obstacle = Vec2::new(0.2 * toward, 0.5);
        let mut job = Fetch::new(toward, -2. * toward).with_load(3, load.x);
        let step = |job: &mut Fetch, hand| {
            job.decide(&suit, hand, || vec![(3, load), (4, obstacle)], |p| p.x, DT)
        };
        let initial = Some(HandObservation::Reachable {
            object: 3,
            point: load,
        });
        let other = Some(HandObservation::Reachable {
            object: 4,
            point: obstacle,
        });
        let stalled = held(3, load.x, GripMotion::Stalled);
        assert!(step(&mut job, stalled).toggle);
        assert_eq!(job.step(), FetchStep::ClearPath);
        assert_eq!(job.clearance().unwrap().obstacle(), Some(4));
        for _ in 0..40 {
            if step(&mut job, initial).walk * toward > 0. {
                break;
            }
        }
        // If the obstruction rolled clear, go straight back for the load.
        let mut rolled = job;
        let farther = Some(HandObservation::Reachable {
            object: 4,
            point: Vec2::new(0.45 * toward, 0.5),
        });
        assert_eq!(step(&mut rolled, farther), FetchAction::default());
        assert_eq!(rolled.step(), FetchStep::Approach);
        assert_eq!(rolled.target(), Some(3));
        assert!(step(&mut rolled, initial).toggle);

        assert!(!step(&mut job, other).toggle);
        assert!(step(&mut job, other).toggle);
        assert!(step(&mut job, held(4, obstacle.x, GripMotion::Trying)).walk * toward > 0.);
        // The near face has swung clear before the suit or the trunk's
        // center has moved a suit width. Release while it can still roll.
        assert!(!step(&mut job, held(4, 0.45 * toward, GripMotion::Trying)).toggle);
        assert!(step(&mut job, held(4, 0.51 * toward, GripMotion::Trying)).toggle);
        assert_eq!(job.target(), Some(3));
        assert!(!step(&mut job, initial).toggle);
        assert_eq!(job.step(), FetchStep::Approach);
        assert!(step(&mut job, initial).toggle);
        assert_eq!(job.step(), FetchStep::Grip);
        assert!(step(&mut job, stalled).toggle);
        assert_eq!(job.step(), FetchStep::TryAnother);
        assert!(job.sightings().any(|p| p.object == 3 && p.rejected));
    }
}
