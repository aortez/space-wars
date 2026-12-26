use super::*;

const BODY: BodyId = BodyId::new(PhysicsId::new(1), BodyRole::PRIMARY);
const AIR: Air = Air {
    density: 0.1,
    velocity: Vec2::ZERO,
};
const DT: f32 = 1.0 / 60.0;

fn id(part: u16) -> ColliderId {
    ColliderId::new(BODY.entity, ColliderRole::PRIMARY, part)
}

fn fixture(spec: BodySpec, colliders: &[ColliderSpec]) -> PhysicsWorld {
    let mut world = PhysicsWorld::new(PhysicsWorldConfig::default());
    assert!(world.insert_body(BODY, spec, colliders));
    world
}

fn run(world: &mut PhysicsWorld, geometry: &mut DragGeometry, air: Air) -> DragReport {
    world
        .apply_air_drag(BODY, geometry, DragModel::default(), DT, |_| Some(air))
        .unwrap()
}

fn speed(world: &PhysicsWorld) -> Vec2 {
    world.motion(BODY).unwrap().linear_velocity
}

#[test]
fn analytic_drag_sweeps_each_parameter_and_is_invariant_under_frame_changes() {
    let v = Vec2::new(3., 4.);
    for (rho, mass, area, coefficient, dt) in [
        (0.1, 2., 4., 1., 1.),
        (0.2, 2., 4., 1., 1.),
        (0.1, 1., 4., 1., 1.),
        (0.1, 2., 8., 1., 1.),
        (0.1, 2., 4., 2., 1.),
        (0.1, 2., 4., 1., 2.),
    ] {
        let ratio = 0.5 * rho * coefficient * area * 5.0 * dt / mass;
        for frame in [Vec2::ZERO, Vec2::new(32., -17.)] {
            let air = Air {
                density: rho,
                velocity: frame,
            };
            let j = drag_impulse(v + frame, mass, air, area, coefficient, dt).unwrap();
            assert!((v + j / mass - v / (1.0 + ratio)).length() < 1.0e-6);
        }
    }
}

#[test]
fn uniform_air_agrees_across_fixed_steps_and_substeps() {
    let initial = Vec2::new(60., 80.);
    let air = Air {
        velocity: Vec2::new(-10., 20.),
        ..AIR
    };
    for steps in [1, 30, 60, 120, 240] {
        let mut world = fixture(
            BodySpec {
                linear_velocity: initial + air.velocity,
                ..Default::default()
            },
            &[ColliderSpec::ball(id(0), 1.)],
        );
        let mut geometry = DragGeometry::default();
        let mass = world.body_mass(BODY).unwrap();
        let dt = 1.0 / steps as f32;
        for _ in 0..steps {
            let report = world
                .apply_air_drag(BODY, &mut geometry, DragModel::default(), dt, |_| Some(air))
                .unwrap();
            assert!((report.area - 2.0).abs() < 1.0e-6);
            world.step(dt);
        }
        let expected = initial / (1.0 + air.density * initial.length() / mass);
        assert!(
            (speed(&world) - air.velocity - expected).length() < 0.0001,
            "{steps} steps"
        );
    }
}

#[test]
fn extreme_light_and_fast_bodies_approach_the_flow_without_crossing_it() {
    for mass in [1.0e-10, 0.00001, 0.25, 123.45] {
        let mut ball = ColliderSpec::ball(id(0), 0.25);
        ball.mass_properties = Some(ColliderMassProperties {
            center: Vec2::ZERO,
            mass,
            inertia: mass * 0.01,
        });
        let mut world = fixture(
            BodySpec {
                linear_velocity: Vec2::new(1.0e6, -5.0e5),
                ..Default::default()
            },
            &[ball],
        );
        let mut geometry = DragGeometry::default();
        for velocity in [Vec2::ZERO, Vec2::new(17., -2.), Vec2::new(-100., 100.)] {
            let air = Air { velocity, ..AIR };
            for _ in 0..8 {
                let before = speed(&world) - velocity;
                run(&mut world, &mut geometry, air);
                let after = speed(&world) - velocity;
                assert!(after.length_squared() <= before.length_squared());
                assert!(after.x * before.x >= 0.0 && after.y * before.y >= 0.0);
            }
        }
    }
}

#[test]
fn vacuum_pause_and_relative_rest_are_exact_and_a_tailwind_can_accelerate() {
    let mut geometry = DragGeometry::default();
    let mut world = fixture(BodySpec::default(), &[ColliderSpec::ball(id(0), 1.)]);
    let flow = Air {
        velocity: Vec2::X * 20.,
        ..AIR
    };
    assert_eq!(run(&mut world, &mut geometry, AIR).impulse, Vec2::ZERO);
    let report = run(&mut world, &mut geometry, flow);
    assert!(report.impulse.x > 0.0);
    let coast = speed(&world);
    assert!(coast.x > 0.0 && coast.x < flow.velocity.x);
    assert_eq!(
        run(&mut world, &mut geometry, Air::default()).impulse,
        Vec2::ZERO
    );
    world
        .apply_air_drag(BODY, &mut geometry, DragModel::default(), 0., |_| {
            panic!("paused")
        })
        .unwrap();
    assert_eq!(speed(&world), coast);
    assert!(run(&mut world, &mut geometry, AIR).impulse.x < 0.0);
}

#[test]
fn partition_rotation_and_replacement_use_the_live_silhouette_and_solver_mass() {
    let spec = BodySpec {
        linear_velocity: Vec2::X * 30.0,
        ..Default::default()
    };
    let whole = ColliderSpec::cuboid(id(0), 1., 3.);
    let halves = [0, 1].map(|i| ColliderSpec {
        local_position: Vec2::X * (i as f32 - 0.5),
        ..ColliderSpec::cuboid(id(i), 0.5, 3.)
    });
    let compound = ColliderSpec {
        shape: ColliderShape::Compound {
            children: halves
                .iter()
                .map(|h| CompoundChild {
                    shape: h.shape.clone(),
                    position: h.local_position,
                    angle: 0.,
                })
                .collect(),
        },
        ..whole.clone()
    };
    let mut geometry = DragGeometry::default();
    let mut reference = fixture(spec, std::slice::from_ref(&whole));
    let expected = run(&mut reference, &mut geometry, AIR);
    assert_eq!(expected.area, 6.);
    for partition in [halves.as_slice(), std::slice::from_ref(&compound)] {
        let mut split = fixture(spec, partition);
        let result = run(&mut split, &mut geometry, AIR);
        assert_eq!(result, expected);
        assert_eq!(speed(&split), speed(&reference));
    }
    let mut world = fixture(spec, &[whole]);
    assert_eq!(run(&mut world, &mut geometry, AIR).area, 6.);
    assert!(world.set_pose(BODY, Vec2::ZERO, std::f32::consts::FRAC_PI_2, true));
    assert!((run(&mut world, &mut geometry, AIR).area - 2.).abs() < 1.0e-5);
    assert!(world.set_cuboid(id(0), Vec2::splat(0.25), Vec2::ZERO));
    assert!(world.refresh_mass_properties(BODY));
    let v = speed(&world);
    let small = run(&mut world, &mut geometry, AIR);
    assert!((small.area - 0.5).abs() < 1.0e-6);
    assert!((speed(&world) - (v + small.impulse / 0.25)).length() < 1.0e-6);
}

#[test]
fn gaps_sensors_capsules_and_offset_mass_are_respected() {
    let mut capsule = ColliderSpec::capsule(id(0), 1., 0.5);
    capsule.local_position = Vec2::Y * 4.;
    let mut sensor = ColliderSpec::ball(id(1), 100.);
    sensor.sensor = true;
    sensor.density = 0.;
    let mut world = fixture(
        BodySpec {
            linear_velocity: Vec2::X * 30.,
            angular_velocity: 2.,
            ..Default::default()
        },
        &[capsule, sensor, ColliderSpec::ball(id(2), 0.5)],
    );
    let com = world.center_of_mass(BODY).unwrap();
    assert!(com.y > 1.);
    let model = DragModel {
        thickness: 1.5,
        ..Default::default()
    };
    let result = world
        .apply_air_drag(BODY, &mut DragGeometry::default(), model, DT, |point| {
            assert_eq!(point, com);
            Some(AIR)
        })
        .unwrap();
    assert_eq!(result.area, 6.);
    assert_eq!(world.motion(BODY).unwrap().angular_velocity, 2.);
}

#[test]
fn drag_composes_with_force_and_respects_locks_sleep_and_body_kind() {
    let mut geometry = DragGeometry::default();
    let mut world = fixture(
        BodySpec {
            linear_velocity: Vec2::X * 30.,
            lock_rotation: true,
            ..Default::default()
        },
        &[ColliderSpec::cuboid(id(0), 0.5, 0.5)],
    );
    assert!(world.apply_force(BODY, Vec2::Y * 60., true));
    run(&mut world, &mut geometry, AIR);
    world.step(DT);
    assert!(speed(&world).x < 30.0);
    assert!((speed(&world).y - 1.0).abs() < 1.0e-5);
    assert!(world.body_rotation_locked(BODY).unwrap());
    world
        .body_mut(BODY)
        .unwrap()
        .set_locked_axes(LockedAxes::TRANSLATION_LOCKED_X, true);
    let before = speed(&world);
    let report = run(&mut world, &mut geometry, AIR);
    assert_eq!(report.impulse.x, 0.);
    assert_eq!(speed(&world).x, before.x);
    assert!(speed(&world).y < before.y);
    world.body_mut(BODY).unwrap().sleep();
    assert_eq!(
        run(
            &mut world,
            &mut geometry,
            Air {
                velocity: Vec2::X,
                ..AIR
            }
        ),
        DragReport::default()
    );
    assert!(world.body_mut(BODY).unwrap().is_sleeping());
    for kind in [
        BodyKind::Fixed,
        BodyKind::KinematicVelocity,
        BodyKind::KinematicPosition,
    ] {
        let mut other = fixture(
            BodySpec {
                kind,
                ..Default::default()
            },
            &[ColliderSpec::ball(id(0), 1.)],
        );
        assert_eq!(
            run(
                &mut other,
                &mut geometry,
                Air {
                    velocity: Vec2::X,
                    ..AIR
                }
            ),
            DragReport::default()
        );
        assert_eq!(speed(&other), Vec2::ZERO);
    }
}

#[test]
fn invalid_inputs_are_diagnosed_without_applying_an_impulse() {
    let v = Vec2::X;
    for bad in [f32::NAN, f32::INFINITY, -1.] {
        assert_eq!(
            drag_impulse(v, bad, AIR, 1., 1., DT),
            Err(DragError::InvalidMass)
        );
        assert_eq!(
            drag_impulse(v, 1., AIR, bad, 1., DT),
            Err(DragError::InvalidGeometry)
        );
        assert_eq!(
            drag_impulse(v, 1., AIR, 1., bad, DT),
            Err(DragError::InvalidCoefficient)
        );
        assert_eq!(
            drag_impulse(v, 1., AIR, 1., 1., bad),
            Err(DragError::InvalidStep)
        );
        let air = Air {
            density: bad,
            ..AIR
        };
        let mut world = fixture(
            BodySpec {
                linear_velocity: v,
                ..Default::default()
            },
            &[ColliderSpec::ball(id(0), 1.)],
        );
        assert_eq!(
            world.apply_air_drag(
                BODY,
                &mut DragGeometry::default(),
                DragModel::default(),
                DT,
                |_| Some(air)
            ),
            Err(DragError::InvalidAir)
        );
        assert_eq!(speed(&world), v);
    }
}

#[test]
fn phase_timers_preserve_the_report_and_motion_on_cold_and_cached_shapes() {
    let make_world = || {
        fixture(
            BodySpec {
                linear_velocity: Vec2::new(20., -5.),
                ..Default::default()
            },
            &[ColliderSpec::ball(id(0), 1.)],
        )
    };
    let mut reference = make_world();
    let mut profiled = make_world();
    let mut untimed = DragGeometry::default();
    let mut timed = DragGeometry::default();
    let mut timings = DragTimings::default();
    for air in [AIR, AIR, Air::default(), AIR] {
        let expected = run(&mut reference, &mut untimed, air);
        let observed = profiled
            .apply_air_drag_profiled(
                BODY,
                &mut timed,
                DragModel::default(),
                DT,
                |_| Some(air),
                Some(&mut timings),
            )
            .unwrap();
        assert_eq!(observed, expected);
        assert_eq!(speed(&profiled), speed(&reference));
        reference.step(DT);
        profiled.step(DT);
    }
}
