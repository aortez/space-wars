use super::*;
use crate::{
    spaceling::joinery::{PlankCut, TestStand},
    thruster::{self, Thruster},
    tree::LooseWood,
    world::{JointId, JointRole},
};

mod freight;

#[test]
fn jump_over_the_engine_bring_it_back_and_fire_on_moving_ground() {
    for side in [-1., 1.] {
        cycle(0., 0., side);
        cycle(0.7, 2., side);
    }
}

fn cycle(angle: f32, speed: f32, side: f32) {
    let (mut world, pilot, job, mut jet) = tested(angle, speed, side);
    assert!(world.remove_connection(job.foot));
    assert!(!job.secured(&world, &jet));
    assert_eq!(job.test_fire(&pilot, &mut world, &mut jet, DT), 0.);
}

fn tested(
    angle: f32,
    speed: f32,
    side: f32,
) -> (PhysicsWorld, SpacelingAssembly, TestStand, Thruster) {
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
    (world, pilot, job, jet)
}

#[test]
fn the_hand_turns_the_test_stand_into_a_sled_on_either_bank() {
    for (angle, speed) in [(0., 0.), (0.7, 2.)] {
        for side in [-1., 1.] {
            run_sled(angle, speed, side);
        }
    }
}

fn ready_to_launch(
    angle: f32,
    speed: f32,
    side: f32,
) -> (
    PhysicsWorld,
    SpacelingAssembly,
    TestStand,
    Thruster,
    crate::spaceling::joinery::SledRun,
) {
    let (mut world, mut pilot, rig, mut jet) = tested(angle, speed, side);
    let right = Vec2::X.rotate_radians(angle) * side;
    let casing = jet.body();
    let step = |w: &mut PhysicsWorld, p: &mut SpacelingAssembly, target: f32| {
        let center = w.motion(rig.timber.body).unwrap().position;
        let x = (w.motion(p.body()).unwrap().position - center).dot(right) + 0.25;
        let walk = ((target - x) * 1.4).clamp(-0.45, 0.18) * side;
        p.apply_control(
            w,
            SpacelingControl {
                walk,
                jump_held: false,
            },
            GRAVITY.rotate_radians(angle),
            DT,
        );
        w.step(DT);
        w.clear_body_forces(casing);
    };
    let pose = |w: &PhysicsWorld| [rig.timber.body, casing].map(|id| w.motion(id).unwrap());
    assert!(!rig.unmount(&mut pilot, &mut world, &jet, side));
    assert!(rig.secured(&world, &jet));
    for _ in 0..170 {
        step(&mut world, &mut pilot, -0.82);
    }
    assert!(!rig.unmount(&mut pilot, &mut world, &jet, -side));
    let before = pose(&world);
    assert!(rig.unmount(&mut pilot, &mut world, &jet, side));
    assert_eq!(pose(&world), before);
    assert!(rig.anchored(&world));
    assert_eq!(pilot.grip(&world).unwrap().collider, jet.collider());
    assert!(!rig.mount_low(&pilot, &mut world, &jet, side));
    // A short tug starts the turn. Let gravity and the floor finish it.
    step(&mut world, &mut pilot, -1.12);
    assert!(world.motion(jet.body()).unwrap().angular_velocity * side > 1.);
    assert!(pilot.release_grip(&mut world));
    for _ in 0..68 {
        step(&mut world, &mut pilot, -0.98);
    }
    assert!(!rig.mount_low(&pilot, &mut world, &jet, side));
    let mut flush = 0;
    for _ in 0..180 {
        let reach = 2. * thruster::HALF.x + pilot.spec().radius;
        step(&mut world, &mut pilot, 0.006 - reach);
        if rig
            .sled_mounting_point(&pilot, &world, &jet, side)
            .is_some()
        {
            flush += 1;
            if flush == 18 {
                break;
            }
        } else {
            flush = 0;
        }
    }
    assert_eq!(flush, 18, "{angle} {speed} {side} {:?}", pose(&world));
    let before = pose(&world);
    assert!(rig.mount_low(&pilot, &mut world, &jet, side));
    assert_eq!(pose(&world), before);
    assert!(!rig.unpin(&pilot, &mut world, -side));
    for _ in 0..122 {
        step(&mut world, &mut pilot, -2.5);
    }
    assert_eq!(rig.test_fire(&pilot, &mut world, &mut jet, DT), 0.);
    assert!(rig.launch(&pilot, &world, &jet, None).is_none());
    assert!(!rig.unpin(&pilot, &mut world, side));
    for _ in 0..188 {
        step(&mut world, &mut pilot, -0.53);
    }
    let before = pose(&world);
    // The hand reaches the peg, but the saw would run into it.
    assert!(
        rig.sawing_point(&pilot, &world, &jet, side, PlankCut::Tread)
            .is_none()
    );
    assert!(
        rig.unpin(&pilot, &mut world, side),
        "{angle} {side} {before:?}"
    );
    assert_eq!(pose(&world), before);
    assert!(rig.launch(&pilot, &world, &jet, None).is_none());
    for _ in 0..105 {
        step(&mut world, &mut pilot, -2.5);
    }
    let run = rig
        .launch(&pilot, &world, &jet, None)
        .expect("clear runway");
    assert!(!run.parked(&world, &jet));
    (world, pilot, rig, jet, run)
}

#[test]
fn a_lost_mount_cuts_the_engine_even_with_a_charge() {
    let (mut world, pilot, rig, mut jet, run) = ready_to_launch(0., 0., 1.);
    assert_eq!(run.fire(&pilot, &mut world, &mut jet, DT), DT);
    world.step(DT);
    world.clear_body_forces(jet.body());
    let charge = jet.remaining();
    assert!(charge > 0.);
    assert!(world.remove_connection(rig.clamp));
    assert_eq!(run.fire(&pilot, &mut world, &mut jet, DT), 0.);
    assert_eq!(jet.remaining(), charge);
    assert!(!run.parked(&world, &jet));
}

fn run_sled(angle: f32, speed: f32, side: f32) {
    let (mut world, mut pilot, rig, mut jet, run) = ready_to_launch(angle, speed, side);
    let up = Vec2::Y.rotate_radians(angle);
    let right = Vec2::X.rotate_radians(angle) * side;
    let launch = world.motion(rig.timber.body).unwrap().position;
    for n in 0..90 {
        if n == 8 {
            // A fresh obstacle on either side closes the valve immediately.
            for offset in [1.2, -1.2] {
                let block = PhysicsId::new(9);
                let at = world.motion(rig.timber.body).unwrap().position;
                assert!(world.insert_body(
                    BodyId::new(block, BodyRole::PRIMARY),
                    BodySpec {
                        kind: BodyKind::Fixed,
                        position: at + right * offset - up * 0.1,
                        ..Default::default()
                    },
                    &[ColliderSpec::ball(
                        ColliderId::new(block, ColliderRole::PRIMARY, 0),
                        0.08
                    )]
                ));
                let fuel = jet.remaining();
                assert_eq!(run.fire(&pilot, &mut world, &mut jet, DT), 0.);
                assert_eq!(jet.remaining(), fuel);
                assert!(world.remove_entity(block));
            }
        }
        let burn = run.fire(&pilot, &mut world, &mut jet, DT);
        assert_eq!(burn > 0., n < 30, "{angle} {side} {n}");
        pilot.apply_control(
            &mut world,
            SpacelingControl::default(),
            GRAVITY.rotate_radians(angle),
            DT,
        );
        world.step(DT);
        world.clear_body_forces(jet.body());
        assert!(rig.clamped(&world, &jet));
    }
    let (distance, pace) = run.motion(&world).unwrap();
    assert!((1.0..1.6).contains(&distance), "{distance} {pace}");
    let actual = world.motion(rig.timber.body).unwrap().position - launch;
    assert!((actual.dot(right) - side * speed * 90. * DT - distance).abs() < 0.002);
    assert!(pace.abs() < 0.02);
    assert!(run.parked(&world, &jet));
    assert_eq!(jet.remaining(), 0.);
}

#[test]
fn low_mounted_mill_motor_unclamps_only_from_motor_side_within_reach() {
    let (mut world, mut pilot, rig, jet, _run) = ready_to_launch(0., 0., 1.);
    assert!(rig.clamped(&world, &jet));
    // Pilot retreated to x = -2.5 during ready_to_launch -> out of reach.
    assert!(rig.low_unclamping_point(&pilot, &world, &jet, 1.).is_none());
    assert!(!rig.unmount_low(&mut pilot, &mut world, &jet, 1.));

    // Walk snug behind the horizontal motor facing the timber block (same
    // stance used by mount_low) and settle cleanly.
    for i in 0..240 {
        let jet_x = world.motion(jet.body()).unwrap().position.x;
        let x = world.motion(pilot.body()).unwrap().position.x;
        let walk = if i < 220 {
            (((jet_x - 0.35) - x) * 1.6).clamp(-0.4, 0.4)
        } else {
            0.0
        };
        pilot.apply_control(
            &mut world,
            SpacelingControl {
                walk,
                jump_held: false,
            },
            GRAVITY,
            DT,
        );
        world.step(DT);
    }
    // Facing away refuses; facing the clamp releases the real FixedJoint cleanly.
    assert!(
        rig.low_unclamping_point(&pilot, &world, &jet, -1.)
            .is_none()
    );
    assert!(rig.low_unclamping_point(&pilot, &world, &jet, 1.).is_some());
    assert!(rig.unmount_low(&mut pilot, &mut world, &jet, 1.));
    assert!(!rig.clamped(&world, &jet));
    assert!(world.connection(rig.clamp).is_none());
}
