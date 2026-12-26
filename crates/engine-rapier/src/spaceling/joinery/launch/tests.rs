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

#[test]
fn pegged_timber_sills_form_the_vent_throat_and_releasing_either_closes_the_valve() {
    let angle = 0.52;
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
    let bank = |part, x| {
        let mut c = ColliderSpec::cuboid(face(part), 2.0, 0.5);
        c.local_position = Vec2::new(x, -0.5);
        c
    };
    // A rough 1.0 m pit (one Spacewars terrain cell wide) between two banks,
    // still far wider than a 24 cm motor casing.
    assert!(w.insert_body(
        floor,
        BodySpec {
            kind: BodyKind::KinematicVelocity,
            angle,
            angular_velocity: spin,
            linear_velocity: turn(Vec2::X * 0.4),
            ..Default::default()
        },
        &[bank(0, -2.5), bank(1, 2.5)],
    ));
    let sill_half = Vec2::new(0.75, 0.20);
    let sill_top = 2. * sill_half.y;
    let sill_xs = [-0.115 - sill_half.x, 0.115 + sill_half.x];
    let sills: [TimberPeg; 2] = std::array::from_fn(|i| {
        let piece = timber(i as u64 + 10, sill_half);
        let position = turn(Vec2::new(sill_xs[i], sill_half.y));
        let velocity = w.velocity_at_point(floor, position).unwrap();
        assert!(piece.insert(
            &mut w,
            BodySpec {
                position,
                angle,
                linear_velocity: velocity,
                angular_velocity: spin,
                ..Default::default()
            }
        ));
        let foot = JointId::new(piece.body.entity, JointRole::PRIMARY);
        let pin_x = sill_xs[i];
        w.set_damping(piece.body, crate::tree::DRAG, crate::tree::DRAG);
        w.insert_connection(
            foot,
            ConnectionSpec {
                root_body: floor,
                body: piece.body,
                root: turn(Vec2::new(pin_x, 0.)),
                axis: up,
                connection: Connection::new(WOOD, Beam::new(0.15, 0.20, sill_top)).unwrap(),
                bends: false,
            },
        )
        .unwrap();
        TimberPeg {
            timber: piece,
            support: face(i as u16),
            foot,
        }
    });
    let guides: [TimberPeg; 2] = std::array::from_fn(|i| {
        let x = if i == 0 { -0.273 } else { 0.41 };
        let half = if i == 0 {
            Vec2::new(0.151, thruster::HALF.x)
        } else {
            Vec2::new(0.16, 0.25)
        };
        let piece = timber(i as u64 + 3, half);
        let root = turn(Vec2::new(x, sill_top));
        let position = root + up * half.y;
        let velocity = w.velocity_at_point(floor, position).unwrap();
        assert!(piece.insert(
            &mut w,
            BodySpec {
                position,
                angle,
                linear_velocity: velocity,
                angular_velocity: spin,
                ..Default::default()
            }
        ));
        let foot = JointId::new(piece.body.entity, JointRole::PRIMARY);
        w.insert_connection(
            foot,
            ConnectionSpec {
                root_body: sills[i].timber.body,
                body: piece.body,
                root,
                axis: up,
                connection: Connection::new(WOOD, Beam::new(0.15, 0.15, half.y * 2.)).unwrap(),
                bends: false,
            },
        )
        .unwrap();
        TimberPeg {
            timber: piece,
            support: solid(sills[i].timber),
            foot,
        }
    });
    let motor_pos = turn(Vec2::Y * (sill_top + thruster::HALF.x));
    let motor_vel = w.velocity_at_point(floor, motor_pos).unwrap();
    let mut jet = Thruster::insert(
        &mut w,
        PhysicsId::new(5),
        BodyMotion {
            position: motor_pos,
            angle: angle + FRAC_PI_2,
            linear_velocity: motor_vel,
            angular_velocity: spin,
        },
    )
    .unwrap();
    let board = timber(6, FLOORBOARD_HALF);
    let board_pos = turn(Vec2::Y * (sill_top + 2. * thruster::HALF.x + board.half.x));
    let board_vel = w.velocity_at_point(floor, board_pos).unwrap();
    assert!(board.insert(
        &mut w,
        BodySpec {
            position: board_pos,
            angle: angle + FRAC_PI_2,
            linear_velocity: board_vel,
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
    // Pilot stands on the left sill to clamp the nose board.
    let pilot_pos = turn(Vec2::new(-0.65, sill_top + 0.45));
    let mut pilot = SpacelingAssembly::insert(
        &mut w,
        PhysicsId::new(2),
        pilot_pos,
        angle,
        SpacelingSpec::default(),
    )
    .unwrap();
    assert!(w.set_velocity(
        pilot.body(),
        w.velocity_at_point(floor, pilot_pos).unwrap(),
        spin,
        true
    ));
    let mut tool = Fastening::default();
    let step_pad = |w: &mut PhysicsWorld, pilot: &mut SpacelingAssembly, walk: f32| {
        let floor_pose = w.motion(floor).unwrap();
        let g = Vec2::Y.rotate_radians(floor_pose.angle) * -SURFACE_GRAVITY;
        assert!(w.set_gravity(g));
        pilot.apply_control(
            w,
            SpacelingControl {
                walk,
                jump_held: false,
            },
            g,
            DT,
        );
        w.step(DT);
    };
    for tick in 0..140 {
        step_pad(&mut w, &mut pilot, 0.);
        if tick >= 60 && !rig.mounted(&w, &jet) {
            tool.work_launch(rig, &jet, &pilot, &mut w, 1., true, DT);
        }
    }
    assert!(rig.mounted(&w, &jet));

    // Walk off the sill onto the rock bank 2.6 m clear of the motor and settle.
    for tick in 0..200 {
        let floor_pose = w.motion(floor).unwrap();
        let along = Vec2::from_radians(floor_pose.angle);
        let x = (w.motion(pilot.body()).unwrap().position - floor_pose.position).dot(along);
        let walk = if tick < 160 {
            (-2.6 - x).clamp(-0.5, 0.5)
        } else {
            0.
        };
        step_pad(&mut w, &mut pilot, walk);
    }
    assert!(rig.ready(&pilot, &w, &jet));

    // Releasing either sill's ground anchor immediately disarms ignition
    // without spending propellant.
    for sill in sills {
        let mut broken = w.clone();
        let mut spare = jet.clone();
        assert!(broken.remove_connection(sill.foot));
        assert!(!rig.ready(&pilot, &broken, &spare));
        assert!(rig.ignite(&pilot, &mut broken, &mut spare, DT).is_none());
        assert_eq!(spare.remaining(), thruster::BURN_SECONDS);
    }

    // With both sills anchored, ignition succeeds and climbs cleanly.
    let flight = rig.ignite(&pilot, &mut w, &mut jet, DT).unwrap();
    for _ in 0..15 {
        w.step(DT);
        w.clear_body_forces(jet.body());
        assert_eq!(flight.fire(&mut w, &mut jet, DT), DT);
    }
    w.step(DT);
    w.clear_body_forces(jet.body());
    let climb = (w.motion(jet.body()).unwrap().position - w.motion(floor).unwrap().position)
        .dot(up)
        - (sill_top + thruster::HALF.x);
    assert!(climb > 0.4, "expected lift off sill pad, got {climb}");
}

#[test]
fn spent_thruster_requires_pressed_propellant_and_lost_clamp_saves_tank_fuel() {
    use crate::thruster::tank;

    let gravity = -Vec2::Y * SURFACE_GRAVITY;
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
            kind: BodyKind::Fixed,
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
        let height = if i == 0 { 0.18 } else { 0.22 };
        let piece = timber(i + 3, Vec2::new(0.15, height));
        let root = Vec2::new(x, 0.14);
        assert!(piece.insert(
            &mut w,
            BodySpec {
                position: root + Vec2::Y * height,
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
                axis: Vec2::Y,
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
    // Spent 0.0 s thruster + dry 12.5 kg propellant tank seated on the motor nose.
    let mut jet = Thruster::insert_with_charge(
        &mut w,
        PhysicsId::new(5),
        BodyMotion {
            position: Vec2::Y * 0.32,
            angle: FRAC_PI_2,
            linear_velocity: Vec2::ZERO,
            angular_velocity: 0.,
        },
        0.0,
    )
    .unwrap();
    let mut tank = PropellantTank::insert(
        &mut w,
        PhysicsId::new(6),
        BodyMotion {
            position: Vec2::Y * (0.5 + tank::HALF.x),
            angle: FRAC_PI_2,
            linear_velocity: Vec2::ZERO,
            angular_velocity: 0.,
        },
        0.0,
    )
    .unwrap();
    let feedstock = timber(7, FLOORBOARD_HALF);
    assert!(feedstock.insert(
        &mut w,
        BodySpec {
            position: Vec2::Y * (0.5 + 2.0 * tank::HALF.x + FLOORBOARD_HALF.x),
            angle: FRAC_PI_2,
            ..Default::default()
        }
    ));
    let mut stock = vec![feedstock];
    let rig = LaunchCradle {
        guides,
        board: tank.as_payload(),
        clamp: JointId::new(jet.body().entity, JointRole::PRIMARY),
        restraint: JointId::new(tank.body().entity, JointRole::PRIMARY),
    };
    let mut pilot = SpacelingAssembly::insert(
        &mut w,
        PhysicsId::new(2),
        Vec2::new(-0.65, 0.45),
        0.0,
        SpacelingSpec::default(),
    )
    .unwrap();
    let mut tool = Fastening::default();
    for _ in 0..40 {
        pilot.apply_control(&mut w, SpacelingControl::default(), gravity, DT);
        w.step(DT);
    }

    // Dry tank + spent motor cannot ignite even before pressing.
    assert!(!rig.ready_with_tank(&pilot, &w, &jet, Some(&tank)));

    // First 1.0 s hold presses the feedstock board into the tank (12.5 -> 23.75 kg).
    let mut consumed = None;
    for _ in 0..65 {
        pilot.apply_control(&mut w, SpacelingControl::default(), gravity, DT);
        w.step(DT);
        if let Some(id) = tool.work_launch_with_press(
            rig,
            &jet,
            Some(&mut tank),
            &stock,
            &pilot,
            &mut w,
            1.0,
            true,
            DT,
        ) {
            consumed = Some(id);
            stock.retain(|p| p.body.entity != id);
        }
    }
    assert_eq!(consumed, Some(feedstock.body.entity));
    assert!((tank.fuel() - 0.01125).abs() < 1e-6);
    assert!(!rig.mounted(&w, &jet));

    // Release button once, then hold 1.0 s again to clamp the fueled tank to the motor.
    tool.work_launch_with_press(
        rig,
        &jet,
        Some(&mut tank),
        &stock,
        &pilot,
        &mut w,
        1.0,
        false,
        DT,
    );
    for _ in 0..65 {
        pilot.apply_control(&mut w, SpacelingControl::default(), gravity, DT);
        w.step(DT);
        let _ = tool.work_launch_with_press(
            rig,
            &jet,
            Some(&mut tank),
            &stock,
            &pilot,
            &mut w,
            1.0,
            true,
            DT,
        );
    }
    assert!(rig.mounted(&w, &jet));

    // Step clear of the pad and ignite purely from tank propellant.
    for _ in 0..120 {
        let x = w.motion(pilot.body()).unwrap().position.x;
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
    assert!(rig.ready_with_tank(&pilot, &w, &jet, Some(&tank)));
    let fuel_before = tank.fuel();
    let flight = rig
        .ignite_with_tank(&pilot, &mut w, &mut jet, Some(&mut tank), DT)
        .expect("tank-fed spent motor ignites");
    w.step(DT);
    w.clear_body_forces(jet.body());
    assert!(tank.fuel() < fuel_before, "burning drained tank propellant");

    // Breaking the clamp mid-flight cuts propellant flow and saves remaining fuel.
    let saved = tank.fuel();
    assert!(w.remove_connection(rig.clamp));
    assert_eq!(
        flight.fire_with_tank(&mut w, &mut jet, Some(&mut tank), DT),
        0.0
    );
    assert_eq!(tank.fuel(), saved);
}
