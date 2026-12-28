use super::*;
use crate::spaceling::grip::{Haul, MAX_FORCE};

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
fn only_plan_an_end_grip_on_loose_timber_within_the_hand_limit() {
    let (fixed, _) = fixture(BodyKind::Fixed);
    assert!(!Haul::can_drag_end(&fixed, BODY, crate::SURFACE_GRAVITY));

    let (mut world, mut pilot) = fixture(BodyKind::Dynamic);
    let limit = 2. * MAX_FORCE / world.body_mass(BODY).unwrap();
    assert!(!Haul::can_drag_end(&world, BODY, 0.));
    assert!(!Haul::can_drag_end(&world, BODY, limit * 1.01));
    assert!(Haul::can_drag_end(&world, BODY, limit * 0.99));
    assert!(pilot.try_grip(&mut world, FACE, 1.));
    assert!(!Haul::can_drag_end(&world, BODY, limit * 0.99));
}

#[test]
fn reaching_for_a_point_needs_a_free_hand_in_range() {
    let (mut world, mut pilot) = fixture(BodyKind::Dynamic);
    let center = world.motion(pilot.body()).unwrap().position;
    let near = center + Vec2::X * 0.3;
    assert!(pilot.can_reach_point(&world, 1., near));
    assert!(!pilot.can_reach_point(&world, -1., near));
    assert!(!pilot.can_reach_point(&world, -1., center - Vec2::X * 0.66));
    assert!(pilot.try_grip(&mut world, FACE, 1.));
    assert!(!pilot.can_reach_point(&world, 1., near));
}

#[test]
fn acquisition_checks_reach_direction_and_occlusion() {
    let (mut world, mut pilot) = fixture(BodyKind::Dynamic);
    assert!(pilot.grip_point(&world, FACE, 1.0).is_some());
    assert!(!pilot.try_grip(&mut world, pilot.collider(), 1.0));
    for side in [-1.0, 0.0, f32::NAN] {
        assert!(!pilot.try_grip(&mut world, FACE, side));
    }
    let target = world.motion(pilot.body()).unwrap().position + Vec2::X * 0.4;
    assert!(pilot.can_reach_point(&world, 1., target));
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
    assert!(!pilot.can_reach_point(&world, 1., target));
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
    assert_eq!(
        pilot.grip_loss(),
        Some(crate::spaceling::grip::GripLoss::Slipped)
    );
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
    assert_eq!(
        pilot.grip_loss(),
        Some(crate::spaceling::grip::GripLoss::KnockedDown)
    );
    assert!(pilot.grip(&world).is_none());
    assert_eq!(world.joint_count(), 0);
    assert!(!pilot.try_grip(&mut world, FACE, 1.0));
}

#[test]
fn the_hand_distinguishes_losing_the_load_from_letting_go() {
    use crate::spaceling::grip::GripLoss;

    let (mut world, mut pilot) = fixture(BodyKind::Dynamic);
    let mut facing = 1.;
    let allowed = |id| id == FACE;
    assert!(pilot.grip_target(&world, facing, |_| false).is_none());
    pilot.control_grip(&mut world, &mut facing, 0., true, allowed);
    assert_eq!(pilot.grip(&world).unwrap().collider, FACE);
    pilot.control_grip(&mut world, &mut facing, -1., true, allowed);
    assert!(pilot.grip(&world).is_none());
    assert_eq!(pilot.grip_loss(), None);
    assert_eq!(facing, 1.);
    pilot.control_grip(&mut world, &mut facing, 0., true, allowed);
    assert!(world.remove_entity(OBJECT));
    tick(
        &mut world,
        &mut pilot,
        SpacelingControl::default(),
        Vec2::ZERO,
    );
    assert_eq!(pilot.grip_loss(), Some(GripLoss::Removed));
    for _ in 0..61 {
        tick(
            &mut world,
            &mut pilot,
            SpacelingControl::default(),
            Vec2::ZERO,
        );
    }
    assert_eq!(pilot.grip_loss(), None);
    assert_eq!(world.joint_count(), 0);
}

#[test]
fn rebuilding_a_shape_only_breaks_the_grip_if_the_held_point_disappears() {
    let (mut world, mut pilot) = fixture(BodyKind::Dynamic);
    assert!(pilot.try_grip(&mut world, FACE, 1.0));
    for width in [0.18, 0.06] {
        assert!(world.replace_colliders(
            BODY,
            ColliderRole::PRIMARY,
            &[ColliderSpec::cuboid(FACE, width, 0.08)]
        ));
        pilot.apply_control(&mut world, SpacelingControl::default(), Vec2::ZERO, DT);
        assert_eq!(pilot.grip(&world).is_some(), width == 0.18);
    }
    assert_eq!(
        pilot.grip_loss(),
        Some(crate::spaceling::grip::GripLoss::Removed)
    );
    assert!(world.contains_body(BODY));
    assert_eq!(world.joint_count(), 0);
}

#[test]
fn a_pull_tracks_the_load_relative_to_moving_ground_and_resets_when_reversing() {
    use crate::spaceling::grip::GripMotion;
    let drift = Vec2::new(-2., 0.);
    let (mut world, mut pilot) = floor_fixture(0., drift);
    settle(&mut world, &mut pilot);
    let center = world.motion(pilot.body()).unwrap().position;
    assert!(world.insert_body(
        BODY,
        BodySpec {
            kind: BodyKind::KinematicVelocity,
            position: center + Vec2::X * 0.5,
            linear_velocity: drift,
            ..Default::default()
        },
        &[ColliderSpec::cuboid(FACE, 0.10, 0.12)]
    ));
    tick(&mut world, &mut pilot, SpacelingControl::default(), GRAVITY);
    assert!(pilot.try_grip(&mut world, FACE, 1.));
    // A gentle pull stays in reach of the immovable handle long enough to
    // see it start and stop. A full walk would pull the hand loose.
    let walk = -0.05;
    let mut pull = |world: &mut PhysicsWorld, walk, count| {
        for _ in 0..count {
            tick(
                world,
                &mut pilot,
                SpacelingControl {
                    walk,
                    ..Default::default()
                },
                GRAVITY,
            );
        }
        pilot.grip(world).unwrap().motion
    };
    let start = world.motion(BODY).unwrap().position;
    assert_eq!(pull(&mut world, walk, 15), GripMotion::Trying);
    assert_eq!(pull(&mut world, walk, 20), GripMotion::Stalled);
    assert!(start.x - world.motion(BODY).unwrap().position.x > 1.);
    assert!(world.set_velocity(BODY, drift - Vec2::X * 0.25, 0., true));
    assert_eq!(pull(&mut world, walk, 20), GripMotion::Moving);
    assert!(world.set_velocity(BODY, drift, 0., true));
    assert_eq!(pull(&mut world, walk, 40), GripMotion::Stalled);
    assert_eq!(pull(&mut world, -walk, 1), GripMotion::Trying);
    assert_eq!(pull(&mut world, 0., 1), GripMotion::Holding);
}
