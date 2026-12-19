use super::*;
use crate::{
    spaceling::joinery::Cleat,
    tree::LooseWood,
    world::{JointId, JointRole},
};
use std::f32::consts::FRAC_PI_2;

const FOOT: JointId = JointId::new(FLOOR, JointRole::PRIMARY);
const SEAM: JointId = JointId::new(PhysicsId::new(3), JointRole::PRIMARY);

fn bench(angle: f32, speed: f32, gap: f32) -> (PhysicsWorld, SpacelingAssembly, Cleat) {
    let rotate = |v: Vec2| v.rotate_radians(angle);
    let gravity = rotate(GRAVITY);
    let velocity = rotate(Vec2::X * speed);
    let mut world = PhysicsWorld::new(PhysicsWorldConfig {
        gravity,
        ..Default::default()
    });
    let support = ColliderId::new(FLOOR, ColliderRole::PRIMARY, 0);
    assert!(world.insert_body(
        BodyId::new(FLOOR, BodyRole::PRIMARY),
        BodySpec {
            kind: BodyKind::KinematicVelocity,
            position: rotate(-Vec2::Y * 0.5),
            angle,
            linear_velocity: velocity,
            ..Default::default()
        },
        &[ColliderSpec::cuboid(support, 3., 0.5)],
    ));
    let mut board = |id, x, height: f32| {
        let wood = LooseWood {
            body: BodyId::new(PhysicsId::new(id), BodyRole::PRIMARY),
            half: Vec2::new(height * 0.5, 0.25),
            rounded: false,
        };
        assert!(wood.insert(
            &mut world,
            BodySpec {
                position: rotate(Vec2::new(x, height * 0.5)),
                angle: angle + FRAC_PI_2,
                linear_velocity: velocity,
                ..Default::default()
            }
        ));
        wood
    };
    let job = Cleat {
        step: board(3, -0.5 - gap, 0.25),
        block: board(4, 0., 0.1875),
        support,
    };
    let mut pilot = SpacelingAssembly::insert(
        &mut world,
        SPACELING,
        rotate(Vec2::new(0., 0.65)),
        angle,
        SpacelingSpec::default(),
    )
    .unwrap();
    assert!(world.set_velocity(pilot.body(), velocity, 0., true));
    for _ in 0..60 {
        pilot.apply_control(&mut world, SpacelingControl::default(), gravity, DT);
        world.step(DT);
    }
    (world, pilot, job)
}

#[test]
fn the_hand_can_fit_a_cleat_on_a_moving_floor_in_the_local_gravity_frame() {
    let (mut world, pilot, job) = bench(0.7, 2., 0.002);
    assert!(job.fitting_point(&pilot, &world, 1.).is_none());
    assert!(job.fitting_point(&pilot, &world, -1.).is_some());
    let pose = |w: &PhysicsWorld| [job.block, job.step].map(|p| w.motion(p.body).unwrap());
    let before = pose(&world);
    assert!(job.fasten(&pilot, &mut world, -1., FOOT, SEAM));
    assert_eq!(pose(&world), before);
    let (base, angle) = world.connection_pose(FOOT).unwrap();
    assert!((angle - (0.7 + FRAC_PI_2)).abs() < 1e-4);
    assert!(!job.fasten(&pilot, &mut world, -1., FOOT, SEAM));
    for _ in 0..60 {
        world.step(DT);
    }
    assert_eq!(world.joint_count(), 2);
    let (here, _) = world.connection_pose(FOOT).unwrap();
    assert!(here.distance_to(base + Vec2::from_radians(0.7) * 2.) < 1e-4);
    assert_eq!(world.connection(FOOT).unwrap().body, job.block.body);
    assert_eq!(world.connection(SEAM).unwrap().body, job.step.body);
    assert!(world.remove_entity(FLOOR));
    assert!(!world.contains_joint(FOOT));
    assert!(world.connection_pose(FOOT).is_none());
    assert!(world.contains_joint(SEAM));
}

#[test]
fn both_joints_need_a_close_fit_a_free_hand_and_two_free_identities() {
    let (mut world, pilot, job) = bench(0., 0., 0.03);
    let face = ColliderId::new(job.step.body.entity, ColliderRole::PRIMARY, 0);
    assert!(pilot.grip_point(&world, face, -1.).is_some());
    assert!(!job.fasten(&pilot, &mut world, -1., FOOT, SEAM));
    assert_eq!(world.joint_count(), 0);

    let (mut world, mut pilot, job) = bench(0., 0., 0.002);
    assert!(job.fitting_point(&pilot, &world, -1.).is_some());
    assert!(!job.fasten(&pilot, &mut world, -1., FOOT, FOOT));
    assert!(world.connection(FOOT).is_none());
    assert!(pilot.try_grip(&mut world, face, -1.));
    assert!(!job.fasten(&pilot, &mut world, -1., FOOT, SEAM));
    assert!(pilot.release_grip(&mut world));
    assert!(world.remove_entity(job.step.body.entity));
    assert!(!job.fasten(&pilot, &mut world, -1., FOOT, SEAM));
    assert_eq!(world.joint_count(), 0);
}

#[test]
fn overload_can_tear_the_joinery_apart() {
    let (mut world, pilot, job) = bench(0., 0., 0.002);
    assert!(job.fasten(&pilot, &mut world, -1., FOOT, SEAM));
    assert!(world.apply_impulse(job.step.body, Vec2::Y * 4., true));
    world.step(DT);
    assert!([FOOT, SEAM].iter().any(|&id| {
        !world.contains_joint(id)
            && world.connection(id).unwrap().failure.is_some()
            && world.connection_pose(id).is_none()
    }));
}

#[test]
fn recovering_a_free_pair_preserves_both_boards_on_a_moving_floor() {
    let (mut world, pilot, job) = bench(0.7, 2., 0.002);
    assert!(job.fasten(&pilot, &mut world, -1., FOOT, SEAM));
    assert!(job.dismantling_point(&pilot, &world, -1., SEAM).is_none());
    assert!(!job.dismantle(&pilot, &mut world, -1., SEAM));
    assert_eq!(world.joint_count(), 2);
    assert!(world.remove_connection(FOOT));
    let point = job.dismantling_point(&pilot, &world, -1., SEAM).unwrap();
    assert_eq!(Some(point), job.fitting_point(&pilot, &world, -1.));
    assert!(!job.dismantle(&pilot, &mut world, 1., SEAM));
    assert!(!job.dismantle(&pilot, &mut world, -1., FOOT));
    let boards = |w: &PhysicsWorld| {
        [job.block.body, job.step.body].map(|id| (w.motion(id).unwrap(), w.body_mass(id).unwrap()))
    };
    let before = boards(&world);
    assert!(job.dismantle(&pilot, &mut world, -1., SEAM));
    assert_eq!(boards(&world), before);
    assert!(world.connection(SEAM).is_none());
    assert!(!job.dismantle(&pilot, &mut world, -1., SEAM));
    assert_eq!(world.identity_fault(), None);
    assert!(job.fasten(&pilot, &mut world, -1., FOOT, SEAM));
}

#[test]
fn the_last_moment_still_needs_the_same_seam_and_a_free_hand() {
    let (mut world, mut pilot, job) = bench(0., 0., 0.002);
    assert!(job.fasten(&pilot, &mut world, -1., FOOT, SEAM));
    assert!(world.remove_connection(FOOT));
    assert!(job.dismantling_point(&pilot, &world, -1., SEAM).is_some());
    let reversed = Cleat {
        block: job.step,
        step: job.block,
        ..job
    };
    assert!(!reversed.dismantle(&pilot, &mut world, -1., SEAM));
    let face = ColliderId::new(job.step.body.entity, ColliderRole::PRIMARY, 0);
    assert!(pilot.try_grip(&mut world, face, -1.));
    assert!(!job.dismantle(&pilot, &mut world, -1., SEAM));
    assert!(pilot.release_grip(&mut world));
    assert!(world.remove_entity(FLOOR));
    assert!(!job.dismantle(&pilot, &mut world, -1., SEAM));
    assert!(world.contains_joint(SEAM));
}

#[test]
fn the_hand_cannot_use_a_known_joint_id_to_open_a_different_weld() {
    use crate::world::ConnectionSpec;

    let (mut world, pilot, job) = bench(0., 0., 0.002);
    assert!(job.fasten(&pilot, &mut world, -1., FOOT, SEAM));
    let connection = world.connection(SEAM).unwrap().connection;
    let (root, _) = world.connection_pose(SEAM).unwrap();
    assert!(world.remove_connection(FOOT));
    for (point, axis) in [(root + Vec2::X, -Vec2::X), (root, Vec2::Y)] {
        assert!(world.remove_connection(SEAM));
        world
            .insert_connection(
                SEAM,
                ConnectionSpec {
                    root_body: job.block.body,
                    body: job.step.body,
                    root: point,
                    axis,
                    connection,
                    bends: false,
                },
            )
            .unwrap();
        assert!(job.fitting_point(&pilot, &world, -1.).is_some());
        assert!(!job.dismantle(&pilot, &mut world, -1., SEAM));
        assert!(world.contains_joint(SEAM));
    }
}

#[test]
fn a_short_pull_can_close_a_gap_on_a_moving_surface() {
    let (mut world, mut pilot, job) = bench(0.41, 1.2, 0.075);
    let up = pilot.snapshot(&world).unwrap().up;
    let right = Vec2::new(up.y, -up.x);
    let stance = job.pull_offset(&world, up).unwrap();
    let from_gravity = job.pull_offset(&world, -world.gravity()).unwrap();
    assert!(stance.distance_to(from_gravity) < 1e-5);
    assert!(job.pull_offset(&world, Vec2::ZERO).is_none());
    assert!(stance.dot(up).abs() < 1e-5);
    assert!(stance.dot(right) > 0.);
    assert!(!job.fasten(&pilot, &mut world, -1., FOOT, SEAM));
    let step = ColliderId::new(job.step.body.entity, ColliderRole::PRIMARY, 0);
    let block = ColliderId::new(job.block.body.entity, ColliderRole::PRIMARY, 0);
    for tick in 0..120 {
        let suit = pilot.snapshot(&world).unwrap();
        assert_eq!(suit.support.unwrap().collider, block);
        let center = world.motion(job.block.body).unwrap().position;
        let aim = if tick < 50 { center + stance } else { center };
        let distance = (aim - suit.motion.position).dot(right);
        if tick == 50 {
            assert!(pilot.try_grip(&mut world, step, -1.));
        }
        if tick == 51 {
            assert_eq!(pilot.grip(&world).unwrap().collider, step);
            pilot.release_grip(&mut world);
        }
        let walk = if (50..59).contains(&tick) {
            0.
        } else {
            (8. * distance).clamp(-0.35, 0.35) / pilot.spec().walk_speed
        };
        let gravity = world.gravity();
        pilot.apply_control(
            &mut world,
            SpacelingControl {
                walk,
                jump_held: false,
            },
            gravity,
            DT,
        );
        world.step(DT);
    }
    assert_eq!(world.joint_count(), 0);
    assert!(job.fasten(&pilot, &mut world, -1., FOOT, SEAM));
    assert!(job.pull_offset(&world, up).is_none());
    assert_eq!(world.joint_count(), 2);
}

#[test]
fn a_pull_needs_two_close_free_boards_on_the_same_support() {
    let (mut world, pilot, job) = bench(0., 0., 0.15);
    assert!(job.pull_offset(&world, Vec2::Y).is_none());
    assert!(!job.fasten(&pilot, &mut world, -1., FOOT, SEAM));
    let (mut world, pilot, job) = bench(0., 0., 0.002);
    assert!(job.pull_offset(&world, Vec2::Y).is_none());
    assert!(job.fasten(&pilot, &mut world, -1., FOOT, SEAM));
    let (mut world, _, job) = bench(0., 0., 0.05);
    assert!(job.pull_offset(&world, Vec2::Y).is_some());
    assert!(world.remove_entity(FLOOR));
    assert!(job.pull_offset(&world, Vec2::Y).is_none());
}
