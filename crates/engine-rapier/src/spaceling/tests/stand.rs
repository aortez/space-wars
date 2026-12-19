use super::*;
use crate::{
    spaceling::joinery::TestStand,
    thruster::{self, Thruster},
    tree::LooseWood,
    world::{JointId, JointRole},
};

#[test]
fn jump_over_the_engine_bring_it_back_and_fire_on_moving_ground() {
    for side in [-1., 1.] {
        cycle(0., 0., side);
        cycle(0.7, 2., side);
    }
}

fn cycle(angle: f32, speed: f32, side: f32) {
    let rotate = |v: Vec2| v.rotate_radians(angle);
    let right = rotate(Vec2::X) * side;
    let velocity = rotate(Vec2::X * speed);
    let gravity = rotate(GRAVITY);
    let mut world = PhysicsWorld::new(PhysicsWorldConfig {
        gravity,
        ..Default::default()
    });
    let support = ColliderId::new(FLOOR, ColliderRole::PRIMARY, 0);
    let floor = BodyId::new(FLOOR, BodyRole::PRIMARY);
    assert!(world.insert_body(
        floor,
        BodySpec {
            kind: BodyKind::KinematicVelocity,
            position: rotate(-Vec2::Y * 0.5),
            angle,
            linear_velocity: velocity,
            ..Default::default()
        },
        &[ColliderSpec::cuboid(support, 10., 0.5)]
    ));
    let timber = LooseWood {
        body: BodyId::new(PhysicsId::new(3), BodyRole::PRIMARY),
        half: Vec2::new(0.25, 0.25),
        rounded: false,
    };
    assert!(timber.insert(
        &mut world,
        BodySpec {
            position: rotate(Vec2::new(0.25 * side, 0.25)),
            angle,
            linear_velocity: velocity,
            ..Default::default()
        }
    ));
    let mut pilot = SpacelingAssembly::insert(
        &mut world,
        SPACELING,
        rotate(Vec2::new(-0.32 * side, 0.45)),
        angle,
        SpacelingSpec::default(),
    )
    .unwrap();
    assert!(world.set_velocity(pilot.body(), velocity, 0., true));
    // The nozzle faces the far side of the jet. The pilot has to
    // get over it first, then carry it back hanging from that end.
    let mut jet = Thruster::insert(
        &mut world,
        PhysicsId::new(4),
        BodyMotion {
            position: rotate(Vec2::new(-2. * side, 0.125)),
            angle: if side < 0. {
                angle + std::f32::consts::PI
            } else {
                angle
            },
            linear_velocity: velocity,
            angular_velocity: 0.,
        },
    )
    .unwrap();
    let job = TestStand {
        timber,
        support,
        foot: JointId::new(jet.body().entity, JointRole::new(1)),
        clamp: JointId::new(jet.body().entity, JointRole::PRIMARY),
    };
    let step = |w: &mut PhysicsWorld, p: &mut SpacelingAssembly, walk: f32, jump_held| {
        p.apply_control(
            w,
            SpacelingControl {
                walk: walk * side,
                jump_held,
            },
            gravity,
            DT,
        );
        w.step(DT);
    };
    for _ in 0..32 {
        step(&mut world, &mut pilot, 0., false);
    }
    let pose = |w: &PhysicsWorld| [timber.body, jet.body()].map(|id| w.motion(id).unwrap());
    assert!(!job.fasten(&pilot, &mut world, -side));
    let before = pose(&world);
    assert!(job.fasten(&pilot, &mut world, side));
    assert_eq!(pose(&world), before);
    let along = |w: &PhysicsWorld, p: &SpacelingAssembly, x: f32| {
        let dx =
            (w.motion(p.body()).unwrap().position - w.motion(floor).unwrap().position).dot(right);
        ((x - dx) * 1.4).clamp(-0.60, 0.60)
    };
    assert!(!job.fasten(&pilot, &mut world, side));
    for t in 0..140 {
        let walk = along(&world, &pilot, -2.6);
        step(&mut world, &mut pilot, walk, t < 22);
    }
    assert!(
        pilot.try_grip(&mut world, jet.collider(), side),
        "grip {:?}",
        pose(&world)
    );
    assert!(!job.mount(&mut pilot, &mut world, &jet));
    assert!(pilot.grip(&world).is_some());
    let mut flush = 0;
    for _ in 0..200 {
        let walk = along(&world, &pilot, -0.39);
        step(&mut world, &mut pilot, walk, false);
        if job.fits(&pilot, &world, &jet) {
            flush += 1;
            if flush == 18 {
                break;
            }
        } else {
            flush = 0;
        }
    }
    assert_eq!(flush, 18, "{angle} {speed} {side}");
    let before = pose(&world);
    let occupied = TestStand {
        clamp: job.foot,
        ..job
    };
    assert!(!occupied.mount(&mut pilot, &mut world, &jet));
    assert!(pilot.grip(&world).is_some());
    assert!(job.mount(&mut pilot, &mut world, &jet));
    assert!(pilot.grip(&world).is_none());
    assert_eq!(pose(&world), before);
    // A live clamp alone cannot open the valve. The pilot has to
    // back away and the exhaust must be clear, even between steps.
    assert_eq!(job.test_fire(&pilot, &mut world, &mut jet, DT), 0.);
    for _ in 0..110 {
        let walk = along(&world, &pilot, -2.5);
        step(&mut world, &mut pilot, walk, false);
    }
    let obstacle = PhysicsId::new(5);
    let pose = world.motion(jet.body()).unwrap();
    assert!(world.insert_body(
        BodyId::new(obstacle, BodyRole::PRIMARY),
        BodySpec {
            kind: BodyKind::Fixed,
            position: pose.position - Vec2::from_radians(pose.angle),
            ..Default::default()
        },
        &[ColliderSpec::ball(
            ColliderId::new(obstacle, ColliderRole::PRIMARY, 0),
            0.12
        )]
    ));
    assert_eq!(job.test_fire(&pilot, &mut world, &mut jet, DT), 0.);
    assert_eq!(jet.remaining(), thruster::BURN_SECONDS);
    assert!(world.remove_entity(obstacle));
    let idle = world.connection(job.clamp).unwrap().load.shear;
    // The anchoring springs oscillate. Average the extra shear over
    // a half-second burn to compare it with the free jet's thrust.
    let mut change = 0f32;
    for _ in 0..30 {
        assert_eq!(job.test_fire(&pilot, &mut world, &mut jet, DT), DT);
        step(&mut world, &mut pilot, 0., false);
        world.clear_body_forces(jet.body());
        assert!(job.secured(&world, &jet));
        change += (world.connection(job.clamp).unwrap().load.shear - idle).abs() / 30.;
    }
    assert!((change - thruster::THRUST).abs() < 0.05, "{change} kN");
    assert!((jet.remaining() - 0.5).abs() < 0.0001);
    assert!(world.remove_connection(job.foot));
    assert!(!job.secured(&world, &jet));
    assert_eq!(job.test_fire(&pilot, &mut world, &mut jet, DT), 0.);
}
