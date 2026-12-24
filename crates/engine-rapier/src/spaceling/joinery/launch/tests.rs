use super::*;
use crate::{
    SURFACE_GRAVITY,
    spaceling::{
        SpacelingControl, SpacelingSpec,
        shelter::build::{FLOORBOARD_HALF, Fastening},
    },
    world::{
        BodyKind, BodyMotion, BodyRole, BodySpec, ColliderId, ColliderRole, ColliderSpec,
        JointRole, PhysicsId, PhysicsWorldConfig,
    },
};
use std::f32::consts::FRAC_PI_2;

const DT: f32 = 1. / 60.;

fn timber(n: u64, half: Vec2) -> LooseWood {
    LooseWood {
        body: BodyId::new(PhysicsId::new(n), BodyRole::PRIMARY),
        half,
        rounded: false,
    }
}

#[test]
fn a_turning_split_pad_keeps_both_rims_and_clamps_at_the_achieved_pose() {
    let angle = 0.61;
    let spin = 0.015;
    let turn = |v: Vec2| v.rotate_radians(angle);
    let up = turn(Vec2::Y);
    let gravity = up * -SURFACE_GRAVITY;
    let mut w = PhysicsWorld::new(PhysicsWorldConfig {
        gravity,
        solver_iterations: 8,
        ..Default::default()
    });
    let floor = BodyId::new(PhysicsId::new(1), BodyRole::PRIMARY);
    let face = |part| ColliderId::new(floor.entity, ColliderRole::PRIMARY, part);
    let slab = |part, x, y: f32, half| {
        let mut c = ColliderSpec::cuboid(face(part), half, 0.1);
        c.local_position = Vec2::new(x, y - 0.1);
        c
    };
    assert!(w.insert_body(
        floor,
        BodySpec {
            kind: BodyKind::KinematicVelocity,
            angle,
            angular_velocity: spin,
            linear_velocity: turn(Vec2::X * 0.6),
            ..Default::default()
        },
        &[
            slab(0, -2.25, 0., 1.75),
            slab(1, -0.305, 0.14, 0.195),
            slab(2, 0.305, 0.14, 0.195)
        ]
    ));
    let guides = [0, 1].map(|i| {
        let x = if i == 0 { -0.272 } else { 0.401 };
        let height = if i == 0 { 0.18 } else { 0.205 };
        let piece = timber(i + 3, Vec2::new(0.15, height));
        let root = turn(Vec2::new(x, 0.14));
        let position = root + up * height;
        assert!(piece.insert(
            &mut w,
            BodySpec {
                position,
                angle,
                angular_velocity: spin,
                linear_velocity: turn(Vec2::X * 0.6) + Vec2::new(-position.y, position.x) * spin,
                ..Default::default()
            }
        ));
        let foot = JointId::new(piece.body.entity, JointRole::PRIMARY);
        w.insert_connection(
            foot,
            ConnectionSpec {
                root_body: floor,
                body: piece.body,
                root,
                axis: up,
                connection: Connection::new(WOOD, Beam::new(0.15, 0.15, height * 2.)).unwrap(),
                bends: false,
            },
        )
        .unwrap();
        TimberPeg {
            timber: piece,
            support: face(i as u16 + 1),
            foot,
        }
    });
    let position = turn(Vec2::Y * 0.32);
    let mut jet = Thruster::insert(
        &mut w,
        PhysicsId::new(5),
        BodyMotion {
            position,
            angle: angle + FRAC_PI_2,
            angular_velocity: spin,
            linear_velocity: turn(Vec2::X * 0.6) + Vec2::new(-position.y, position.x) * spin,
        },
    )
    .unwrap();
    let board = timber(6, FLOORBOARD_HALF);
    let position = turn(Vec2::Y * (0.5 + board.half.x));
    let linear_velocity = w.velocity_at_point(floor, position).unwrap();
    assert!(board.insert(
        &mut w,
        BodySpec {
            position,
            angle: angle + FRAC_PI_2,
            linear_velocity,
            angular_velocity: spin,
            ..Default::default()
        }
    ));
    let rig = LaunchCradle {
        guides,
        board,
        clamp: JointId::new(jet.body().entity, JointRole::PRIMARY),
        restraint: JointId::new(board.body.entity, JointRole::PRIMARY),
    };
    let pos = turn(Vec2::new(-0.65, 0.45));
    let mut pilot = SpacelingAssembly::insert(
        &mut w,
        PhysicsId::new(2),
        pos,
        angle,
        SpacelingSpec::default(),
    )
    .unwrap();
    assert!(w.set_velocity(
        pilot.body(),
        w.velocity_at_point(floor, pos).unwrap(),
        spin,
        true
    ));
    let mut tool = Fastening::default();
    for tick in 0..100 {
        pilot.apply_control(&mut w, SpacelingControl::default(), gravity, DT);
        w.step(DT);
        if tick >= 40 {
            let poses = |w: &PhysicsWorld| [w.motion(jet.body()), w.motion(board.body)];
            let before = poses(&w);
            let mut reference = rig;
            if tick % 2 == 0 {
                reference.guides[0].support = face(2);
            }
            tool.work_launch(reference, &jet, &pilot, &mut w, 1., true, DT);
            assert_eq!(poses(&w), before);
            assert_eq!(rig.mounted(&w, &jet), tick == 99);
        }
    }
    assert!(!rig.ready(&pilot, &w, &jet));
    for _ in 0..120 {
        let x = (w.motion(pilot.body()).unwrap().position - w.motion(floor).unwrap().position)
            .dot(turn(Vec2::X));
        pilot.apply_control(
            &mut w,
            SpacelingControl {
                walk: (-2.6 - x).clamp(-0.5, 0.5),
                jump_held: false,
            },
            gravity,
            DT,
        );
        w.step(DT);
    }
    assert!(rig.ready(&pilot, &w, &jet));
    let motor = jet.body();
    let flight = rig.ignite(&pilot, &mut w, &mut jet, DT).unwrap();
    w.step(DT);
    w.clear_body_forces(motor);
    let left = jet.remaining();
    assert!(w.remove_connection(rig.clamp));
    assert_eq!(flight.fire(&mut w, &mut jet, DT), 0.);
    assert_eq!(jet.remaining(), left);
}

#[test]
fn thrust_alone_tumbles_an_eccentric_load_in_free_flight() {
    // Isolate the powered part of flight, already clear of both guides.
    // Keep total mass and lever arm the same when mirroring the ballast.
    for side in [-1., 0., 1.] {
        let mut w = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: -Vec2::Y * SURFACE_GRAVITY,
            ..Default::default()
        });
        let mut jet = Thruster::insert(
            &mut w,
            PhysicsId::new(3),
            BodyMotion {
                position: Vec2::ZERO,
                angle: FRAC_PI_2,
                linear_velocity: Vec2::ZERO,
                angular_velocity: 0.,
            },
        )
        .unwrap();
        let board = timber(4, FLOORBOARD_HALF);
        assert!(board.insert(
            &mut w,
            BodySpec {
                position: Vec2::Y * (thruster::HALF.x + FLOORBOARD_HALF.x),
                angle: FRAC_PI_2,
                ..Default::default()
            }
        ));
        w.step(DT);
        let root = w.motion(jet.body()).unwrap().position + Vec2::Y * thruster::HALF.x;
        let joint = TestStand::face_clamp(
            board,
            &w,
            &jet,
            root,
            Vec2::Y,
            Vec2::X * thruster::HALF.y,
            Beam::new(0.10, thruster::HALF.y, thruster::HALF.x),
        )
        .unwrap();
        let clamp = JointId::new(jet.body().entity, JointRole::PRIMARY);
        w.insert_connection(clamp, joint).unwrap();
        let mut block = ColliderSpec::cuboid(
            ColliderId::new(board.body.entity, ColliderRole::PRIMARY, 1),
            0.04,
            0.05,
        );
        block.local_position = Vec2::new(board.half.x + 0.04, 0.17 * side);
        block.density = WOOD.density * 0.5;
        assert!(w.insert_collider(board.body, &block));
        assert!(w.refresh_mass_properties(board.body));
        let flight = VerticalFlight {
            motor: jet.body(),
            board: board.body,
            clamp,
        };
        for _ in 0..30 {
            assert_eq!(flight.fire(&mut w, &mut jet, DT), DT);
            w.step(DT);
            w.clear_body_forces(jet.body());
        }
        let jet = w.motion(jet.body()).unwrap();
        if side == 0. {
            assert!(jet.angular_velocity.abs() < 0.001 && jet.linear_velocity.x.abs() < 0.001);
        } else {
            assert!(
                jet.angular_velocity * side > 3. && jet.linear_velocity.x * side < -1.,
                "{jet:?}"
            );
        }
    }
}
