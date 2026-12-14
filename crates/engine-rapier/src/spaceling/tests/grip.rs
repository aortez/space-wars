use super::*;
use crate::spaceling::grip::MAX_FORCE;

const OBJECT: PhysicsId = PhysicsId::new(3);
const BODY: BodyId = BodyId::new(OBJECT, BodyRole::PRIMARY);
const FACE: ColliderId = ColliderId::new(OBJECT, ColliderRole::PRIMARY, 0);

fn fixture(kind: BodyKind) -> (PhysicsWorld, SpacelingAssembly) {
    let (mut world, pilot) = floor_fixture(0.0, Vec2::ZERO);
    assert!(world.insert_body(
        BODY,
        BodySpec {
            kind,
            position: Vec2::new(0.62, 1.0),
            ..Default::default()
        },
        &[ColliderSpec::cuboid(FACE, 0.18, 0.08)],
    ));
    world.step(DT);
    (world, pilot)
}

#[test]
fn acquisition_checks_reach_direction_and_occlusion() {
    let (mut world, mut pilot) = fixture(BodyKind::Dynamic);
    assert!(pilot.grip_point(&world, FACE, 1.0).is_some());
    assert!(!pilot.try_grip(&mut world, pilot.collider(), 1.0));
    for side in [-1.0, 0.0, f32::NAN] {
        assert!(!pilot.try_grip(&mut world, FACE, side));
    }
    let wall = PhysicsId::new(4);
    assert!(world.insert_body(
        BodyId::new(wall, BodyRole::PRIMARY),
        BodySpec {
            kind: BodyKind::Fixed,
            position: Vec2::new(0.30, 1.2),
            ..Default::default()
        },
        &[ColliderSpec::cuboid(
            ColliderId::new(wall, ColliderRole::PRIMARY, 0),
            0.04,
            0.5
        )]
    ));
    world.step(DT);
    assert!(!pilot.try_grip(&mut world, FACE, 1.0));
    world.remove_entity(wall);
    world.set_pose(BODY, Vec2::new(1.2, 1.0), 0.0, true);
    world.step(DT);
    assert!(!pilot.try_grip(&mut world, FACE, 1.0));
    assert_eq!(world.joint_count(), 0);
}

#[test]
fn catching_an_end_turns_the_load_and_conserves_linear_momentum_in_free_flight() {
    let (mut world, mut pilot) = fixture(BodyKind::Dynamic);
    let before = world.motion(BODY).unwrap();
    assert!(pilot.try_grip(&mut world, FACE, 1.0));
    assert_eq!(world.motion(BODY).unwrap(), before);
    assert!(!pilot.try_grip(&mut world, FACE, 1.0));
    let anchor = world
        .world_point_to_body(BODY, pilot.grip(&world).unwrap().point)
        .unwrap();
    assert!(anchor.x < -0.16);
    tick(
        &mut world,
        &mut pilot,
        SpacelingControl::default(),
        Vec2::ZERO,
    );
    let grip = pilot.grip(&world).unwrap();
    assert!(grip.force > 0.0 && grip.force <= MAX_FORCE + 1e-4);
    assert!(
        grip.point
            .distance_to(world.body_point_to_world(BODY, anchor).unwrap())
            < 1e-5
    );
    let load = world.motion(BODY).unwrap();
    assert!(load.angular_velocity.abs() > 0.1);
    let momentum =
        |body| world.motion(body).unwrap().linear_velocity * world.body_mass(body).unwrap();
    assert!((momentum(BODY) + momentum(pilot.body())).length() < 1e-5);
    assert!(pilot.release_grip(&mut world));
    assert_eq!(world.motion(BODY).unwrap(), load);
    assert_eq!(world.joint_count(), 0);
}

#[test]
fn pulling_against_a_fixed_point_tugs_the_suit_then_slips() {
    let (mut world, mut pilot) = fixture(BodyKind::Fixed);
    let fixed = world.motion(BODY).unwrap();
    assert!(pilot.try_grip(&mut world, FACE, 1.0));
    tick(
        &mut world,
        &mut pilot,
        SpacelingControl::default(),
        Vec2::ZERO,
    );
    let velocity = world.motion(pilot.body()).unwrap().linear_velocity;
    assert!(velocity.length() > 0.0);
    world.set_velocity(pilot.body(), Vec2::new(-5.0, 0.0), 0.0, true);
    for _ in 0..12 {
        tick(
            &mut world,
            &mut pilot,
            SpacelingControl::default(),
            Vec2::ZERO,
        );
    }
    assert!(pilot.grip(&world).is_none());
    assert_eq!(world.joint_count(), 0);
    assert_eq!(world.motion(BODY).unwrap(), fixed);
}

#[test]
fn removal_and_going_limp_leave_no_grip() {
    let (mut world, mut pilot) = fixture(BodyKind::Dynamic);
    assert!(pilot.try_grip(&mut world, FACE, 1.0));
    assert!(world.remove_entity(OBJECT));
    assert!(pilot.grip(&world).is_none());
    tick(
        &mut world,
        &mut pilot,
        SpacelingControl::default(),
        Vec2::ZERO,
    );
    assert_eq!(world.joint_count(), 0);
    assert!(world.identity_fault().is_none());

    let (mut world, mut pilot) = fixture(BodyKind::Dynamic);
    assert!(pilot.try_grip(&mut world, FACE, 1.0));
    pilot.go_limp(&mut world);
    assert!(pilot.grip(&world).is_none());
    assert_eq!(world.joint_count(), 0);
    assert!(!pilot.try_grip(&mut world, FACE, 1.0));
}
