use super::*;

#[test]
fn creature_reads_the_same_course_at_two_body_sizes_and_gravity_directions() {
    use policy::{CreatureBody, CreatureContext, ObjectKind};

    fn read_course(length: f32, angle: f32) -> policy::CreatureObservation {
        let mut world = PhysicsWorld::new(Default::default());
        let origin = Vec2::new(12., -40.);
        let actor = block(&mut world, 1, origin, Vec2::splat(0.5 * length));
        let ledge = block(&mut world, 2, origin, Vec2::new(1.25, 0.3) * length);
        let ledge = BodyId::new(ledge, BodyRole::PRIMARY);
        world.set_pose(
            ledge,
            origin + (Vec2::new(3., -1.) * length).rotate_radians(angle),
            angle,
            false,
        );
        world.step(1. / 60.);
        let body = CreatureBody {
            id: BodyId::new(actor, BodyRole::PRIMARY),
            body_length: length,
            width: length,
            height: length,
            top_speed: 5. * length,
            jump_height: 2. * length,
            gravity: (Vec2::new(0., -20.) * length).rotate_radians(angle),
            health_fraction: 1.,
            support: None,
            energy_fraction: 0.25,
            ledge_grip: 0.0,
            submerged_fraction: 0.0,
            dive_reserve_fraction: 1.0,
            dive_recharging: false,
            can_run: false,
            can_dive: true,
        };
        let sensor = PolarSensor::for_body_length(length).unwrap();
        assert_eq!(sensor.config().radial_edges[1], 0.25 * length);
        assert_eq!(sensor.config().radial_edges[23], 37.5 * length);
        body.observe(
            &world,
            &sensor,
            CreatureContext {
                goal: crate::navigation::NavigationGoal::target(
                    0,
                    origin + (Vec2::X * 3. * length).rotate_radians(angle),
                    Vec2::ZERO,
                ),
                remaining_seconds: 15.,
                previous_move: -0.5,
                previous_jump: true,
                previous_run: true,
                previous_dive: false,
            },
            |_| ObjectKind::OtherSolid,
        )
        .unwrap()
    }

    let reference = read_course(8., 0.);
    let other = read_course(2., 1.1);
    assert_eq!(reference.geometry.cells.len(), 23 * 64);
    assert_eq!(reference.geometry.rays.len(), 128);
    assert!(reference.geometry.nearest[1] > 0.);
    assert!(reference.geometry.rays.iter().any(|ray| ray[0] == 1.));
    assert_eq!(
        reference.objects.iter().filter(|row| row[0] == 1.).count(),
        1
    );
    assert_eq!(reference.self_goal[0], 3. / 37.5);
    assert_eq!(reference.self_goal[12], -20. / policy::ACCELERATION_SCALE);
    assert_eq!(reference.self_goal[19], 0.25);
    assert_eq!(&reference.self_goal[27..31], &[-0.5, 1., 0., 0.]);
    assert_eq!(&reference.self_goal[31..40], &[0.; 9]);
    for (i, (a, b)) in reference.values().zip(other.values()).enumerate() {
        assert!((a - b).abs() < 1e-5, "feature {i}: {a} / {b}");
    }
}

#[test]
fn creature_eight_sector_touch_ring_reports_walls_chimneys_slopes_and_rotates_with_gravity() {
    use policy::{CreatureBody, CreatureContext, ObjectKind};

    fn observe_contacts(angle: f32, walls: &[(Vec2, Vec2, f32)], ledge_grip: f32) -> [f32; 9] {
        let mut world = PhysicsWorld::new(Default::default());
        let r = 1.0_f32;
        let actor_entity = PhysicsId::new(1);
        let actor_body = BodyId::new(actor_entity, BodyRole::PRIMARY);
        assert!(world.insert_body(
            actor_body,
            BodySpec {
                kind: BodyKind::Dynamic,
                position: Vec2::ZERO,
                gravity_scale: 0.0,
                can_sleep: false,
                ..Default::default()
            },
            &[ColliderSpec::ball(
                ColliderId::new(actor_entity, ColliderRole::PRIMARY, 0),
                r,
            )],
        ));
        for (idx, &(local_pos, half, local_angle)) in walls.iter().enumerate() {
            let entity = PhysicsId::new(10 + idx as u64);
            let body = BodyId::new(entity, BodyRole::PRIMARY);
            assert!(world.insert_body(
                body,
                BodySpec {
                    kind: BodyKind::Fixed,
                    position: local_pos.rotate_radians(angle),
                    angle: angle + local_angle,
                    ..Default::default()
                },
                &[ColliderSpec::cuboid(
                    ColliderId::new(entity, ColliderRole::PRIMARY, 0),
                    half.x,
                    half.y,
                )],
            ));
        }
        world.step(1.0 / 60.0);
        let body = CreatureBody {
            id: actor_body,
            body_length: 2.0 * r,
            width: 2.0 * r,
            height: 2.0 * r,
            top_speed: 10.0,
            jump_height: 4.5,
            gravity: Vec2::new(0.0, -18.0).rotate_radians(angle),
            health_fraction: 1.0,
            support: None,
            energy_fraction: 1.0,
            ledge_grip,
            submerged_fraction: 0.0,
            dive_reserve_fraction: 1.0,
            dive_recharging: false,
            can_run: true,
            can_dive: true,
        };
        let sensor = PolarSensor::for_body_length(2.0 * r).unwrap();
        let obs = body
            .observe(
                &world,
                &sensor,
                CreatureContext {
                    goal: crate::navigation::NavigationGoal::target(0, Vec2::ZERO, Vec2::ZERO),
                    remaining_seconds: 10.0,
                    previous_move: 0.0,
                    previous_jump: false,
                    previous_run: false,
                    previous_dive: false,
                },
                |_| ObjectKind::OtherSolid,
            )
            .unwrap();
        obs.self_goal[31..40].try_into().unwrap()
    }

    // 1. East wall (+X) lights up touch_e (index 0) and rotates identically with gravity.
    let east_0 = observe_contacts(
        0.0,
        &[(Vec2::new(1.495, 0.0), Vec2::new(0.5, 2.0), 0.0)],
        0.0,
    );
    let east_rot = observe_contacts(
        1.1,
        &[(Vec2::new(1.495, 0.0), Vec2::new(0.5, 2.0), 0.0)],
        0.0,
    );
    assert!(east_0[0] > 0.99, "expected touch_e=1.0, got {east_0:?}");
    assert!(east_0[1..8].iter().all(|&v| v < 0.01), "got {east_0:?}");
    for (a, b) in east_0.iter().zip(&east_rot) {
        assert!(
            (a - b).abs() < 1e-4,
            "gravity rotation mismatch: {east_0:?} vs {east_rot:?}"
        );
    }

    // 2. Narrow chimney lights up BOTH touch_e (0) and touch_w (4) simultaneously.
    let chimney = observe_contacts(
        0.0,
        &[
            (Vec2::new(1.495, 0.0), Vec2::new(0.5, 2.0), 0.0),
            (Vec2::new(-1.495, 0.0), Vec2::new(0.5, 2.0), 0.0),
        ],
        0.0,
    );
    assert!(
        chimney[0] > 0.99 && chimney[4] > 0.99,
        "chimney must report both touch_e and touch_w simultaneously, got {chimney:?}"
    );

    // 3. Ceiling (+Y) -> touch_n (2); floor (-Y) -> touch_s (6); 45 deg NE wall -> touch_ne (1).
    let ceiling = observe_contacts(
        0.0,
        &[(Vec2::new(0.0, 1.495), Vec2::new(2.0, 0.5), 0.0)],
        0.0,
    );
    assert!(ceiling[2] > 0.99, "expected touch_n=1.0, got {ceiling:?}");
    let floor = observe_contacts(
        0.0,
        &[(Vec2::new(0.0, -1.495), Vec2::new(2.0, 0.5), 0.0)],
        -1.0,
    );
    assert!(
        floor[6] > 0.99 && floor[8] == -1.0,
        "expected touch_s=1.0 & ledge_grip=-1, got {floor:?}"
    );
    let diag_dir = Vec2::new(1.0, 1.0).normalized();
    let diag = observe_contacts(
        0.7,
        &[(
            diag_dir * 1.495,
            Vec2::new(0.5, 2.0),
            std::f32::consts::FRAC_PI_4,
        )],
        1.0,
    );
    assert!(
        diag[1] > 0.99 && diag[8] == 1.0,
        "expected rotated 45-deg NE contact in touch_ne + ledge_grip=+1, got {diag:?}"
    );

    let observe_touch =
        |world: &PhysicsWorld, actor: BodyId, body_length: f32, width: f32, height: f32| {
            let body = CreatureBody {
                id: actor,
                body_length,
                width,
                height,
                top_speed: 10.0,
                jump_height: 4.5,
                gravity: Vec2::new(0.0, -18.0),
                health_fraction: 1.0,
                support: None,
                energy_fraction: 1.0,
                ledge_grip: 0.0,
                submerged_fraction: 0.0,
                dive_reserve_fraction: 1.0,
                dive_recharging: false,
                can_run: true,
                can_dive: true,
            };
            let sensor = PolarSensor::for_body_length(body_length).unwrap();
            let obs = body
                .observe(
                    world,
                    &sensor,
                    CreatureContext {
                        goal: crate::navigation::NavigationGoal::target(
                            0,
                            Vec2::new(10.0, 0.0),
                            Vec2::ZERO,
                        ),
                        remaining_seconds: 10.0,
                        previous_move: 0.0,
                        previous_jump: false,
                        previous_run: false,
                        previous_dive: false,
                    },
                    |_| ObjectKind::OtherSolid,
                )
                .unwrap();
            let mut ring = [0.0_f32; 8];
            ring.copy_from_slice(&obs.self_goal[31..39]);
            ring
        };

    // 4. Nonphysical colliders (solver impulses disabled) must NOT generate touch signals.
    {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: Vec2::ZERO,
            ..Default::default()
        });
        let actor = BodyId::new(PhysicsId::new(1), BodyRole::PRIMARY);
        assert!(world.insert_body(
            actor,
            BodySpec {
                kind: BodyKind::Dynamic,
                position: Vec2::ZERO,
                ..Default::default()
            },
            &[ColliderSpec::ball(
                ColliderId::new(actor.entity, ColliderRole::PRIMARY, 0),
                1.0,
            )],
        ));
        let ghost_body = BodyId::new(PhysicsId::new(2), BodyRole::PRIMARY);
        let mut ghost_col = ColliderSpec::cuboid(
            ColliderId::new(ghost_body.entity, ColliderRole::PRIMARY, 0),
            0.5,
            2.0,
        );
        ghost_col.solver_groups = CollisionGroups::NONE;
        assert!(world.insert_body(
            ghost_body,
            BodySpec {
                kind: BodyKind::Fixed,
                position: Vec2::new(1.45, 0.0),
                ..Default::default()
            },
            &[ghost_col],
        ));
        world.step(1.0 / 60.0);
        assert!(
            world
                .body_surface_contacts(actor)
                .any(|c| !c.impulses_enabled),
            "fixture must produce a solver-disabled narrow-phase contact"
        );
        let ring = observe_touch(&world, actor, 2.0, 2.0, 2.0);
        assert!(
            ring.iter().all(|&v| v == 0.0),
            "nonphysical collider must not trigger touch ring: {ring:?}"
        );
    }

    // 5. Departing speculative contacts (~1 mm gap) must NOT generate touch signals.
    for recession_speed in [2.0_f32, 10.0_f32] {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: Vec2::ZERO,
            ..Default::default()
        });
        let actor = BodyId::new(PhysicsId::new(1), BodyRole::PRIMARY);
        assert!(world.insert_body(
            actor,
            BodySpec {
                kind: BodyKind::Dynamic,
                position: Vec2::ZERO,
                ..Default::default()
            },
            &[ColliderSpec::ball(
                ColliderId::new(actor.entity, ColliderRole::PRIMARY, 0),
                1.0,
            )],
        ));
        let wall = BodyId::new(PhysicsId::new(2), BodyRole::PRIMARY);
        assert!(world.insert_body(
            wall,
            BodySpec {
                kind: BodyKind::KinematicVelocity,
                position: Vec2::new(1.501, 0.0),
                linear_velocity: Vec2::ZERO,
                ..Default::default()
            },
            &[ColliderSpec::cuboid(
                ColliderId::new(wall.entity, ColliderRole::PRIMARY, 0),
                0.5,
                2.0,
            )],
        ));
        world.step(1.0 / 60.0);
        world.set_velocity(wall, Vec2::new(recession_speed, 0.0), 0.0, true);
        assert!(
            world
                .body_surface_contacts(actor)
                .any(|c| c.impulses_enabled && c.separation > 0.0 && c.separation < 0.015),
            "fixture must produce a live +1 mm speculative contact"
        );
        let ring = observe_touch(&world, actor, 2.0, 2.0, 2.0);
        assert!(
            ring.iter().all(|&v| v == 0.0),
            "departing speculative wall (recession={recession_speed}) must not trigger touch ring: {ring:?}"
        );
    }

    // 6. Rotating elongated body separating at its contact tip must use
    //    contact-point velocity (`v + omega x r`) rather than CoM velocity.
    {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: Vec2::ZERO,
            ..Default::default()
        });
        let actor = BodyId::new(PhysicsId::new(1), BodyRole::PRIMARY);
        // Horizontal capsule along X (half_segment = 1.0, radius = 0.5 -> tip at x = 1.5),
        // with a static wall just below the right tip at y = -0.501.
        assert!(world.insert_body(
            actor,
            BodySpec {
                kind: BodyKind::Dynamic,
                position: Vec2::ZERO,
                angle: std::f32::consts::FRAC_PI_2,
                ..Default::default()
            },
            &[ColliderSpec::capsule(
                ColliderId::new(actor.entity, ColliderRole::PRIMARY, 0),
                1.0,
                0.5,
            )],
        ));
        let floor = BodyId::new(PhysicsId::new(2), BodyRole::PRIMARY);
        assert!(world.insert_body(
            floor,
            BodySpec {
                kind: BodyKind::Fixed,
                position: Vec2::new(1.0, -1.001),
                ..Default::default()
            },
            &[ColliderSpec::cuboid(
                ColliderId::new(floor.entity, ColliderRole::PRIMARY, 0),
                0.5,
                0.5,
            )],
        ));
        world.step(1.0 / 60.0);
        // Counter-clockwise spin swings the right tip (+x) upward (+y, away from floor)
        // even though linear CoM velocity is zero.
        world.set_velocity(actor, Vec2::ZERO, 3.0, true);
        assert!(
            world
                .body_surface_contacts(actor)
                .any(|c| c.impulses_enabled && c.normal.y > 0.7 && c.separation > 0.0),
            "fixture must produce a live speculative contact under the rotating tip"
        );
        let ring = observe_touch(&world, actor, 3.0, 3.0, 1.0);
        assert!(
            ring.iter().all(|&v| v == 0.0),
            "separating rotating tip must not trigger touch ring: {ring:?}"
        );
    }

    // 7. Supplied `support` must go through the same separation filter (e.g., rising
    //    off the floor on jump takeoff does not inject a phantom `touch_s = 1.0`).
    {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: Vec2::ZERO,
            ..Default::default()
        });
        let actor = BodyId::new(PhysicsId::new(1), BodyRole::PRIMARY);
        assert!(world.insert_body(
            actor,
            BodySpec {
                kind: BodyKind::Dynamic,
                position: Vec2::ZERO,
                ..Default::default()
            },
            &[ColliderSpec::ball(
                ColliderId::new(actor.entity, ColliderRole::PRIMARY, 0),
                1.0,
            )],
        ));
        let floor = BodyId::new(PhysicsId::new(2), BodyRole::PRIMARY);
        assert!(world.insert_body(
            floor,
            BodySpec {
                kind: BodyKind::Fixed,
                position: Vec2::new(0.0, -1.495),
                ..Default::default()
            },
            &[ColliderSpec::cuboid(
                ColliderId::new(floor.entity, ColliderRole::PRIMARY, 0),
                2.0,
                0.5,
            )],
        ));
        world.step(1.0 / 60.0);
        let support = world
            .body_surface_contacts(actor)
            .find(|c| c.impulses_enabled && c.normal.y > 0.7)
            .expect("initial floor support");
        // Immediately after jump takeoff, actor rises rapidly away from the floor.
        world.set_velocity(actor, Vec2::new(0.0, 14.0), 0.0, true);
        let body = CreatureBody {
            id: actor,
            body_length: 2.0,
            width: 2.0,
            height: 2.0,
            top_speed: 10.0,
            jump_height: 4.5,
            gravity: Vec2::new(0.0, -18.0),
            health_fraction: 1.0,
            support: Some(support),
            energy_fraction: 1.0,
            ledge_grip: 0.0,
            submerged_fraction: 0.0,
            dive_reserve_fraction: 1.0,
            dive_recharging: false,
            can_run: true,
            can_dive: true,
        };
        let sensor = PolarSensor::for_body_length(2.0).unwrap();
        let obs = body
            .observe(
                &world,
                &sensor,
                CreatureContext {
                    goal: crate::navigation::NavigationGoal::target(
                        0,
                        Vec2::new(10.0, 0.0),
                        Vec2::ZERO,
                    ),
                    remaining_seconds: 10.0,
                    previous_move: 0.0,
                    previous_jump: true,
                    previous_run: false,
                    previous_dive: false,
                },
                |_| ObjectKind::OtherSolid,
            )
            .unwrap();
        assert!(
            obs.self_goal[31..39].iter().all(|&v| v == 0.0),
            "departing jump takeoff must filter supplied support from touch ring: {:?}",
            &obs.self_goal[31..39]
        );
    }

    // 8. Offset-CoM rotating body must compute contact velocity around center of mass,
    //    not the body origin (so a ball displaced +1 m from body origin spinning at 3 rad/s
    //    keeps its valid floor contact where CoM-relative normal velocity is zero).
    {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: Vec2::ZERO,
            ..Default::default()
        });
        let actor = BodyId::new(PhysicsId::new(1), BodyRole::PRIMARY);
        let mut offset_ball =
            ColliderSpec::ball(ColliderId::new(actor.entity, ColliderRole::PRIMARY, 0), 1.0);
        offset_ball.local_position = Vec2::new(1.0, 0.0);
        assert!(world.insert_body(
            actor,
            BodySpec {
                kind: BodyKind::Dynamic,
                position: Vec2::ZERO,
                ..Default::default()
            },
            &[offset_ball],
        ));
        let floor = BodyId::new(PhysicsId::new(2), BodyRole::PRIMARY);
        assert!(world.insert_body(
            floor,
            BodySpec {
                kind: BodyKind::Fixed,
                position: Vec2::new(1.0, -1.495),
                ..Default::default()
            },
            &[ColliderSpec::cuboid(
                ColliderId::new(floor.entity, ColliderRole::PRIMARY, 0),
                2.0,
                0.5,
            )],
        ));
        world.step(1.0 / 60.0);
        world.set_velocity(actor, Vec2::ZERO, 3.0, true);
        let ring = observe_touch(&world, actor, 2.0, 2.0, 2.0);
        assert!(
            ring[6] > 0.99,
            "offset-CoM spinning ball must keep its south floor touch: {ring:?}"
        );
    }
}
#[test]
fn hit_velocities_include_rotation_and_preserve_misses_and_inside_hits() {
    let mut world = PhysicsWorld::new(Default::default());
    let id = BodyId::new(PhysicsId::new(7), BodyRole::PRIMARY);
    let collider = ColliderId::new(id.entity, ColliderRole::PRIMARY, 0);
    assert!(world.insert_body(
        id,
        BodySpec {
            position: Vec2::new(15.0, 0.0),
            linear_velocity: Vec2::new(2.0, -1.0),
            angular_velocity: 0.4,
            can_sleep: false,
            ..Default::default()
        },
        &[ColliderSpec::cuboid(collider, 2.0, 3.0)]
    ));
    world.step(1.0 / 60.0);
    let observation = read(&sensor(), &world);
    let motion = world.motion(id).unwrap();
    let com = world.center_of_mass(id).unwrap();
    let expected = |point: Vec2| {
        let r = point - com;
        motion.linear_velocity + Vec2::new(-r.y, r.x) * motion.angular_velocity
    };
    assert_eq!(observation.nearest_collider, Some(collider));
    assert!(
        (observation.nearest_surface_velocity.unwrap()
            - expected(observation.nearest_point.unwrap()))
        .length()
            < 0.00001
    );
    let mut hits = 0;
    let mut misses = 0;
    for ray in &observation.rays {
        if let Some(d) = ray.distance {
            let point = Vec2::new(libm::cosf(ray.bearing), libm::sinf(ray.bearing)) * d;
            assert!((ray.surface_velocity.unwrap() - expected(point)).length() < 0.00001);
            hits += 1;
        } else {
            assert!(ray.collider.is_none() && ray.surface_velocity.is_none());
            misses += 1;
        }
    }
    assert!(hits > 0 && misses > 0);
    let inside = sensor()
        .observe(&world, motion.position, 0.0, Default::default())
        .unwrap();
    assert_eq!(inside.nearest_distance, Some(0.0));
    assert_eq!(inside.nearest_collider, Some(collider));
    let empty = sensor()
        .observe(&world, Vec2::new(200.0, 200.0), 0.0, Default::default())
        .unwrap();
    assert!(empty.nearest_collider.is_none() && empty.nearest_surface_velocity.is_none());
}

#[test]
fn exact_hit_ties_use_stable_ids_not_insertion_order() {
    let mut observations = Vec::new();
    for order in [[2, 1], [1, 2]] {
        let mut world = PhysicsWorld::new(Default::default());
        for id in order {
            block(&mut world, id, Vec2::new(15.0, 0.0), Vec2::new(1.0, 3.0));
        }
        world.step(1.0 / 60.0);
        let observation = read(&sensor(), &world);
        assert_eq!(
            observation.nearest_collider.unwrap().entity,
            PhysicsId::new(1)
        );
        assert!(
            observation
                .rays
                .iter()
                .filter_map(|r| r.collider)
                .all(|c| c.entity == PhysicsId::new(1))
        );
        assert_eq!(read(&sensor(), &world.clone()), observation);
        observations.push(observation);
    }
    assert_eq!(observations[0], observations[1]);
}

#[test]
fn solid_radius_uses_local_shapes_and_ignores_sensor_bounds() {
    let mut world = PhysicsWorld::new(Default::default());
    let body = BodyId::new(PhysicsId::new(1), BodyRole::PRIMARY);
    let mut solid = ColliderSpec::ball(ColliderId::new(body.entity, ColliderRole::PRIMARY, 0), 2.0);
    solid.local_position = Vec2::new(3.0, 0.0);
    let mut sensor = ColliderSpec::ball(
        ColliderId::new(body.entity, ColliderRole::PRIMARY, 1),
        1000.0,
    );
    sensor.sensor = true;
    assert!(world.insert_body(
        body,
        BodySpec {
            kind: BodyKind::Fixed,
            ..Default::default()
        },
        &[solid, sensor]
    ));
    assert_eq!(world.body_solid_radius(body), Some(5.0));
    assert_eq!(
        world.body_solid_radius_about(body, Vec2::new(3.0, 0.0)),
        Some(2.0)
    );
    assert_eq!(
        world.body_solid_radius_about(body, Vec2::new(f32::NAN, 0.0)),
        None
    );
    world.set_pose(body, Vec2::new(100.0, 200.0), 1.2, false);
    assert_eq!(world.body_solid_radius(body), Some(5.0));
}

fn sensor() -> PolarSensor {
    PolarSensor::new(PolarConfig {
        sectors: 16,
        radial_edges: vec![0., 10., 20., 40., 80.],
        angular_samples: 2,
        radial_samples: 2,
    })
    .unwrap()
}

fn block(world: &mut PhysicsWorld, id: u64, position: Vec2, half: Vec2) -> PhysicsId {
    let entity = PhysicsId::new(id);
    assert!(world.insert_body(
        BodyId::new(entity, BodyRole::PRIMARY),
        BodySpec {
            position,
            kind: BodyKind::Fixed,
            ..Default::default()
        },
        &[ColliderSpec::cuboid(
            ColliderId::new(entity, ColliderRole::PRIMARY, 0),
            half.x,
            half.y
        )]
    ));
    entity
}

fn read(sensor: &PolarSensor, world: &PhysicsWorld) -> PolarObservation {
    sensor
        .observe(world, Vec2::ZERO, 0., PolarFilter::default())
        .unwrap()
}

#[test]
fn farther_geometry_survives_a_nearer_occluder() {
    let mut w = PhysicsWorld::new(Default::default());
    block(&mut w, 1, Vec2::new(15., 2.), Vec2::new(1., 4.));
    block(&mut w, 2, Vec2::new(55., 5.), Vec2::new(2., 8.));
    w.step(1. / 60.);
    let before = w.snapshot_bytes().unwrap();
    let o = read(&sensor(), &w);
    assert!(o.cells[16].overlap_coverage > 0.);
    assert_eq!(o.cells[32].overlap_coverage, 0.);
    assert!(o.cells[48].overlap_coverage > 0.);
    assert!(o.rays[0].distance.unwrap() < 20.);
    assert!((o.nearest_distance.unwrap() - 14.).abs() < 0.001);
    assert_eq!(before, w.snapshot_bytes().unwrap());
    assert_eq!(o, read(&sensor(), &w));
}

#[test]
fn thin_wall_between_samples_is_visible_to_overlap_channel() {
    let mut w = PhysicsWorld::new(Default::default());
    block(&mut w, 1, Vec2::new(15., 0.), Vec2::new(1., 0.01));
    w.step(1. / 60.);
    let o = read(&sensor(), &w);
    assert!(o.cells.iter().all(|c| c.sampled_occupancy == 0.));
    assert!(o.rays.iter().all(|r| r.distance.is_none()));
    assert!(o.cells[16].overlap_coverage > 0.);
    assert!(
        o.cells[31].overlap_coverage > 0.,
        "angular seam must touch both sectors"
    );
    assert!((o.nearest_distance.unwrap() - 14.).abs() < 0.001);
}

#[test]
fn frame_rotation_is_equivariant_and_edits_refresh_after_step() {
    let mut w = PhysicsWorld::new(Default::default());
    let entity = block(&mut w, 1, Vec2::new(15., 3.), Vec2::new(1., 2.));
    w.step(1. / 60.);
    let s = sensor();
    let initial = read(&s, &w);
    let angle = 1.17;
    let translation = Vec2::new(80., -12.);
    w.set_pose(
        BodyId::new(entity, BodyRole::PRIMARY),
        translation + Vec2::new(15., 3.).rotate_radians(angle),
        angle,
        false,
    );
    w.step(1. / 60.);
    let rotated = s
        .observe(&w, translation, angle, PolarFilter::default())
        .unwrap();
    assert_eq!(initial.cells, rotated.cells);
    assert!((initial.nearest_distance.unwrap() - rotated.nearest_distance.unwrap()).abs() < 0.001);
    for (a, b) in initial.rays.iter().zip(&rotated.rays) {
        assert_eq!(a.distance.is_some(), b.distance.is_some());
        if let (Some(a), Some(b)) = (a.distance, b.distance) {
            assert!((a - b).abs() < 0.001);
        }
    }
    w.remove_entity(entity);
    w.step(1. / 60.);
    let empty = read(&s, &w);
    assert!(empty.cells.iter().all(|c| c.overlap_coverage == 0.));
    block(&mut w, 2, Vec2::new(30., 5.), Vec2::new(1., 4.));
    w.step(1. / 60.);
    assert!(read(&s, &w).cells.iter().any(|c| c.overlap_coverage > 0.));
}

#[test]
fn filters_exclude_actor_and_sensors_without_hiding_other_solids() {
    let mut w = PhysicsWorld::new(Default::default());
    let actor = block(&mut w, 1, Vec2::ZERO, Vec2::new(2., 3.));
    let id = PhysicsId::new(2);
    w.insert_body(
        BodyId::new(id, BodyRole::PRIMARY),
        BodySpec::default(),
        &[ColliderSpec {
            sensor: true,
            ..ColliderSpec::ball(ColliderId::new(id, ColliderRole::PRIMARY, 0), 1.)
        }],
    );
    w.step(1. / 60.);
    let s = sensor();
    assert_eq!(read(&s, &w).nearest_distance, Some(0.));
    let excluded = [actor];
    let filter = PolarFilter {
        excluded: &excluded,
        ..Default::default()
    };
    assert!(
        s.observe(&w, Vec2::ZERO, 0., filter)
            .unwrap()
            .nearest_distance
            .is_none()
    );
    assert_eq!(
        s.observe(
            &w,
            Vec2::ZERO,
            0.,
            PolarFilter {
                include_sensors: true,
                ..filter
            }
        )
        .unwrap()
        .nearest_distance,
        Some(0.)
    );
    assert!(w.polar_geometry_outlines(filter).unwrap().is_empty());
    assert!(
        s.observe(
            &w,
            Vec2::ZERO,
            0.,
            PolarFilter {
                groups: CollisionGroups::NONE,
                ..Default::default()
            }
        )
        .unwrap()
        .nearest_distance
        .is_none()
    );
}

#[test]
fn occupied_points_are_never_in_cells_marked_clear() {
    let mut w = PhysicsWorld::new(Default::default());
    for i in 0..40 {
        let a = i as f32 * 2.399_963_1;
        let r = 2. + (i % 7) as f32 * 10.;
        block(
            &mut w,
            i + 1,
            Vec2::new(libm::cosf(a), libm::sinf(a)) * r,
            Vec2::new(0.02, 0.03),
        );
    }
    w.step(1. / 60.);
    let s = sensor();
    let o = read(&s, &w);
    for motion in w.motions() {
        let p = motion.motion.position;
        let r = p.length();
        let a = libm::atan2f(p.y, p.x).rem_euclid(TAU);
        let sector = (a / TAU * s.config.sectors as f32) as usize;
        let band = s
            .config
            .radial_edges
            .windows(2)
            .position(|b| r >= b[0] && r < b[1])
            .unwrap();
        assert!(
            o.cells[band * s.config.sectors + sector].overlap_coverage > 0.,
            "{p:?}"
        );
    }
}

#[test]
fn bad_configurations_and_poses_are_errors_not_empty_space() {
    for config in [
        PolarConfig {
            sectors: 0,
            ..Default::default()
        },
        PolarConfig {
            radial_edges: vec![0., f32::NAN],
            ..Default::default()
        },
        PolarConfig {
            radial_edges: vec![0., 2., 1.],
            ..Default::default()
        },
        PolarConfig {
            angular_samples: 0,
            ..Default::default()
        },
        PolarConfig {
            radial_edges: vec![],
            ..Default::default()
        },
    ] {
        assert!(PolarSensor::new(config).is_err());
    }
    // Extreme narrow bands at large radii either succeed cleanly with valid
    // subcells or return an Err rather than panicking in any build profile.
    for (config, expect_err) in [
        (
            PolarConfig {
                sectors: 64,
                radial_edges: vec![0., 16000., 16000.016],
                angular_samples: 2,
                radial_samples: 8,
            },
            false,
        ),
        (
            PolarConfig {
                sectors: 64,
                radial_edges: vec![0., 40000., 40000.016],
                angular_samples: 2,
                radial_samples: 8,
            },
            true,
        ),
    ] {
        match PolarSensor::new(config) {
            Ok(built) => {
                assert!(!expect_err, "expected unrepresentable subcell error");
                let obs = built
                    .observe(
                        &PhysicsWorld::new(Default::default()),
                        Vec2::ZERO,
                        0.0,
                        Default::default(),
                    )
                    .unwrap();
                assert_eq!(obs.cells.len(), 64 * 2);
            }
            Err(_) => {}
        }
    }
    assert!(
        sensor()
            .observe(
                &PhysicsWorld::new(Default::default()),
                Vec2::ZERO,
                f32::NAN,
                Default::default()
            )
            .is_err()
    );
}

fn brute_force_observe(
    sensor: &PolarSensor,
    world: &PhysicsWorld,
    origin: Vec2,
    angle: f32,
    options: PolarFilter<'_>,
) -> PolarObservation {
    let predicate = |_: ColliderHandle, c: &Collider| {
        decode_collider(c.user_data).is_none_or(|id| !options.excluded.contains(&id.entity))
    };
    let filter = QueryFilter {
        flags: if options.include_sensors {
            QueryFilterFlags::empty()
        } else {
            QueryFilterFlags::EXCLUDE_SENSORS
        },
        groups: Some(options.groups.to_rapier()),
        predicate: Some(&predicate),
        ..Default::default()
    };
    let query = world.raw.query_pipeline_with_filter(filter);
    let frame = Pose::new(to_rapier(origin), angle);
    let per_cell = sensor.per_cell;
    let mut cells = Vec::new();
    for (bounds, shapes) in sensor
        .subcell_bounds
        .chunks_exact(per_cell)
        .zip(sensor.subcell_shapes.chunks_exact(per_cell))
    {
        let mut points = 0;
        let mut overlaps = 0;
        for (b, s) in bounds.iter().zip(shapes) {
            let point = frame * b.center_rapier;
            let pt_hit = query.intersect_point(point).next().is_some();
            points += usize::from(pt_hit);
            let pose = frame * s.pose;
            overlaps += usize::from(
                pt_hit
                    || query
                        .intersect_shape(pose, s.shape.as_ref())
                        .next()
                        .is_some(),
            );
        }
        cells.push(PolarCell {
            sampled_occupancy: points as f32 / per_cell as f32,
            overlap_coverage: overlaps as f32 / per_cell as f32,
        });
    }
    let velocity_at = |id: ColliderId, point: Vec2| {
        let body = world.collider_body(id).unwrap();
        world.velocity_at_point(body, point).unwrap()
    };
    let range = sensor.range;
    let count = sensor.rays.len();
    let rays = (0..count)
        .map(|i| {
            let bearing = sensor.rays[i].bearing;
            let direction = Vector::new(libm::cosf(angle + bearing), libm::sinf(angle + bearing));
            let hit = query
                .intersect_ray(Ray::new(to_rapier(origin), direction), range, true)
                .filter_map(|(_, collider, hit)| {
                    Some((decode_collider(collider.user_data)?, hit.time_of_impact))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
            let surface_velocity = hit.map(|(id, d)| {
                let point = origin + Vec2::new(direction.x, direction.y) * d;
                velocity_at(id, point)
            });
            PolarRay {
                bearing,
                distance: hit.map(|(_, d)| d),
                collider: hit.map(|(id, _)| id),
                surface_velocity,
            }
        })
        .collect();
    let nearest = query
        .project_point(to_rapier(origin), range, true)
        .and_then(|(_, p)| {
            let distance = (p.point - to_rapier(origin)).length();
            let bounds = Aabb::new(
                to_rapier(origin) - Vector::splat(distance + 0.001),
                to_rapier(origin) + Vector::splat(distance + 0.001),
            );
            query
                .intersect_aabb_conservative(bounds)
                .filter_map(|(_, collider)| {
                    let id = decode_collider(collider.user_data)?;
                    let point = collider.shape().project_point(
                        collider.position(),
                        to_rapier(origin),
                        true,
                    );
                    let point = from_rapier(point.point);
                    let distance = point.distance_to(origin);
                    (distance <= range).then_some((id, point, distance))
                })
                .min_by(|a, b| a.2.total_cmp(&b.2).then_with(|| a.0.cmp(&b.0)))
        });
    PolarObservation {
        version: 2,
        config: sensor.config.clone(),
        origin,
        angle,
        cells,
        rays,
        nearest_distance: nearest.map(|(_, _, d)| d),
        nearest_point: nearest.map(|(_, p, _)| p),
        nearest_collider: nearest.map(|(id, _, _)| id),
        nearest_surface_velocity: nearest.map(|(id, p, _)| velocity_at(id, p)),
        native_queries: 0,
        max_arc_overreach: sensor.max_arc_overreach,
    }
}

fn assert_matches_bruteforce(sensor: &PolarSensor, world: &PhysicsWorld, origin: Vec2, angle: f32) {
    let fast = sensor
        .observe(world, origin, angle, PolarFilter::default())
        .unwrap();
    let reference = brute_force_observe(sensor, world, origin, angle, PolarFilter::default());
    assert!(
        fast.cells
            .iter()
            .all(|c| c.overlap_coverage >= c.sampled_occupancy),
        "overlap_coverage must upper-bound sampled_occupancy at {origin:?}"
    );
    assert_eq!(
        fast.cells, reference.cells,
        "cells mismatch at {origin:?} angle={angle}"
    );
    if sensor.matches_body_length(0.5) {
        let observer = policy::Observer {
            origin,
            origin_velocity: Vec2::new(1.25, -0.75),
            angle,
            body_length: 0.5,
        };
        let policy_geom = observer
            .observe(world, sensor, PolarFilter::default())
            .unwrap();
        let expected_cells: Vec<[f32; 2]> = fast
            .cells
            .iter()
            .map(|c| [c.sampled_occupancy, c.overlap_coverage])
            .collect();
        assert_eq!(policy_geom.cells, expected_cells);
        let dist = policy::DISTANCE_SCALE * observer.body_length;
        for (i, (got, raw)) in policy_geom.rays.iter().zip(&fast.rays).enumerate() {
            let expected = match (raw.distance, raw.surface_velocity, raw.collider) {
                (Some(d), Some(v), Some(_)) => {
                    let rv = observer.speed(v - observer.origin_velocity);
                    [1.0, d / dist, rv.x, rv.y]
                }
                _ => [0.0; 4],
            };
            for k in 0..4 {
                assert_eq!(
                    got[k].to_bits(),
                    expected[k].to_bits(),
                    "policy ray {i}[{k}] diverged at {origin:?} angle={angle}"
                );
            }
            assert_eq!(policy_geom.ray_sources[i], raw.collider);
        }
        assert_eq!(policy_geom.nearest_source, fast.nearest_collider);
    }
    assert_eq!(
        fast.nearest_collider, reference.nearest_collider,
        "nearest collider at {origin:?} angle={angle}"
    );
    assert_eq!(fast.nearest_point, reference.nearest_point);
    assert_eq!(fast.nearest_distance, reference.nearest_distance);
    match (
        fast.nearest_surface_velocity,
        reference.nearest_surface_velocity,
    ) {
        (Some(va), Some(vb)) => {
            assert!(
                (va - vb).length() < 1e-4,
                "nearest velocity mismatch: {va:?} vs {vb:?}"
            );
        }
        (None, None) => {}
        other => panic!("nearest velocity presence mismatch: {other:?}"),
    }
    for (i, (a, b)) in fast.rays.iter().zip(&reference.rays).enumerate() {
        assert_eq!(
            a.collider, b.collider,
            "ray {i} collider at {origin:?} angle={angle}"
        );
        match (a.distance, b.distance) {
            (Some(da), Some(db)) => {
                assert!((da - db).abs() < 1e-4, "ray {i}: {da} vs {db}");
            }
            (None, None) => {}
            other => panic!("ray {i} hit mismatch: {other:?}"),
        }
        match (a.surface_velocity, b.surface_velocity) {
            (Some(va), Some(vb)) => {
                assert!(
                    (va - vb).length() < 1e-4,
                    "ray {i} velocity mismatch: {va:?} vs {vb:?}"
                );
            }
            (None, None) => {}
            other => panic!("ray {i} velocity presence mismatch: {other:?}"),
        }
    }
}

#[test]
fn optimized_observe_matches_bruteforce_bvh_queries() {
    let creature = PolarSensor::for_body_length(0.5).unwrap();
    for twin_order in [[3_u64, 4_u64], [4_u64, 3_u64]] {
        let mut w = PhysicsWorld::new(Default::default());
        // Mix of fixed platforms, thin seam-straddling wall, tie-breaking twins,
        // ball, moving/spinning body, compound, and polyline.
        block(&mut w, 1, Vec2::new(3.5, -1.2), Vec2::new(2.0, 0.3));
        block(&mut w, 2, Vec2::new(-4.0, 0.0), Vec2::new(1.5, 0.01));
        for id in twin_order {
            let entity = PhysicsId::new(id);
            let mut spec =
                ColliderSpec::cuboid(ColliderId::new(entity, ColliderRole::PRIMARY, 0), 0.4, 0.8);
            spec.solver_groups = CollisionGroups::NONE;
            assert!(w.insert_body(
                BodyId::new(entity, BodyRole::PRIMARY),
                BodySpec {
                    position: Vec2::new(2.0, 2.5),
                    can_sleep: false,
                    ..Default::default()
                },
                &[spec]
            ));
        }
        let ball_id = PhysicsId::new(5);
        assert!(w.insert_body(
            BodyId::new(ball_id, BodyRole::PRIMARY),
            BodySpec {
                position: Vec2::new(-1.0, 1.5),
                kind: BodyKind::Fixed,
                ..Default::default()
            },
            &[ColliderSpec::ball(
                ColliderId::new(ball_id, ColliderRole::PRIMARY, 0),
                0.7,
            )]
        ));
        let mover_id = PhysicsId::new(6);
        assert!(w.insert_body(
            BodyId::new(mover_id, BodyRole::PRIMARY),
            BodySpec {
                position: Vec2::new(-2.5, -2.0),
                linear_velocity: Vec2::new(1.2, -0.7),
                angular_velocity: 0.65,
                can_sleep: false,
                ..Default::default()
            },
            &[ColliderSpec::cuboid(
                ColliderId::new(mover_id, ColliderRole::PRIMARY, 0),
                0.5,
                0.3,
            )]
        ));
        let compound_id = PhysicsId::new(7);
        let mut compound_spec = ColliderSpec::cuboid(
            ColliderId::new(compound_id, ColliderRole::PRIMARY, 0),
            0.1,
            0.1,
        );
        compound_spec.shape = ColliderShape::Compound {
            children: vec![
                CompoundChild {
                    shape: ColliderShape::Cuboid {
                        half_width: 0.6,
                        half_height: 0.25,
                    },
                    position: Vec2::new(-0.3, 0.0),
                    angle: 0.3,
                },
                CompoundChild {
                    shape: ColliderShape::Ball { radius: 0.35 },
                    position: Vec2::new(0.4, 0.2),
                    angle: 0.0,
                },
            ],
        };
        assert!(w.insert_body(
            BodyId::new(compound_id, BodyRole::PRIMARY),
            BodySpec {
                position: Vec2::new(1.8, -2.6),
                linear_velocity: Vec2::new(-0.5, 0.8),
                angular_velocity: -0.4,
                can_sleep: false,
                ..Default::default()
            },
            &[compound_spec]
        ));
        let poly_id = PhysicsId::new(8);
        assert!(w.insert_body(
            BodyId::new(poly_id, BodyRole::PRIMARY),
            BodySpec {
                position: Vec2::new(-0.4, 3.4),
                kind: BodyKind::Fixed,
                ..Default::default()
            },
            &[ColliderSpec::polyline(
                ColliderId::new(poly_id, ColliderRole::PRIMARY, 0),
                vec![
                    Vec2::new(-1.5, -0.2),
                    Vec2::new(0.0, 0.4),
                    Vec2::new(1.5, -0.1),
                ],
            )]
        ));
        w.step(1. / 60.);
        for id in twin_order {
            let body = BodyId::new(PhysicsId::new(id), BodyRole::PRIMARY);
            assert!(w.set_velocity(
                body,
                Vec2::new(0.0, if id == 3 { 1.5 } else { -1.5 }),
                0.0,
                false,
            ));
        }

        for (origin, angle) in [
            (Vec2::ZERO, 0.0_f32),
            (Vec2::new(1.25, -0.5), 0.0),
            (Vec2::new(-1.0, 1.5), 0.0), // origin inside ball
            (Vec2::new(0.3, -0.7), 1.17),
            (Vec2::new(-2.1, 0.9), -2.4),
        ] {
            assert_matches_bruteforce(&creature, &w, origin, angle);
        }
    }
}

#[test]
fn composite_and_polyline_ray_ties_ignore_insertion_order() {
    let s = sensor();

    type SpecBuilder = fn(ColliderId) -> ColliderSpec;
    // Overlapping single-child and multichild compounds (outside and inside hits)
    // plus overlapping polylines, each with opposite Y velocities per ID.
    let cases: [(&str, Vec2, SpecBuilder); 4] = [
        ("single_child_compound", Vec2::ZERO, |cid| {
            let mut spec = ColliderSpec::cuboid(cid, 1.0, 1.0);
            spec.shape = ColliderShape::Compound {
                children: vec![CompoundChild {
                    shape: ColliderShape::Cuboid {
                        half_width: 2.0,
                        half_height: 3.0,
                    },
                    position: Vec2::ZERO,
                    angle: 0.0,
                }],
            };
            spec
        }),
        ("multichild_rotated_compound", Vec2::ZERO, |cid| {
            let mut spec = ColliderSpec::cuboid(cid, 1.0, 1.0);
            spec.shape = ColliderShape::Compound {
                children: vec![
                    CompoundChild {
                        shape: ColliderShape::Cuboid {
                            half_width: 2.0,
                            half_height: 1.5,
                        },
                        position: Vec2::new(-0.5, -1.0),
                        angle: 0.25,
                    },
                    CompoundChild {
                        shape: ColliderShape::Cuboid {
                            half_width: 1.8,
                            half_height: 2.0,
                        },
                        position: Vec2::new(0.2, 1.0),
                        angle: -0.35,
                    },
                ],
            };
            spec
        }),
        ("inside_compound_zero_toi", Vec2::new(15.0, 0.0), |cid| {
            let mut spec = ColliderSpec::cuboid(cid, 1.0, 1.0);
            spec.shape = ColliderShape::Compound {
                children: vec![CompoundChild {
                    shape: ColliderShape::Cuboid {
                        half_width: 2.0,
                        half_height: 3.0,
                    },
                    position: Vec2::ZERO,
                    angle: 0.0,
                }],
            };
            spec
        }),
        ("overlapping_polyline", Vec2::ZERO, |cid| {
            ColliderSpec::polyline(
                cid,
                vec![
                    Vec2::new(-2.0, -3.5),
                    Vec2::new(-2.0, 0.0),
                    Vec2::new(-2.0, 3.5),
                ],
            )
        }),
    ];

    for (label, origin, make_spec) in cases {
        let mut observations = Vec::new();
        for order in [[2_u64, 1_u64], [1_u64, 2_u64]] {
            let mut world = PhysicsWorld::new(Default::default());
            for id in order {
                let entity = PhysicsId::new(id);
                let cid = ColliderId::new(entity, ColliderRole::PRIMARY, 0);
                let mut spec = make_spec(cid);
                spec.solver_groups = CollisionGroups::NONE;
                assert!(world.insert_body(
                    BodyId::new(entity, BodyRole::PRIMARY),
                    BodySpec {
                        position: Vec2::new(15.0, 0.0),
                        can_sleep: false,
                        ..Default::default()
                    },
                    &[spec]
                ));
            }
            world.step(1.0 / 60.0);
            for id in order {
                let body = BodyId::new(PhysicsId::new(id), BodyRole::PRIMARY);
                assert!(world.set_velocity(
                    body,
                    Vec2::new(0.0, if id == 1 { 1.0 } else { -1.0 }),
                    0.0,
                    false,
                ));
            }
            assert_matches_bruteforce(&s, &world, origin, 0.0);
            let obs = s.observe(&world, origin, 0.0, Default::default()).unwrap();
            let hit_rays: Vec<_> = obs.rays.iter().filter(|r| r.collider.is_some()).collect();
            assert!(
                !hit_rays.is_empty(),
                "{label}: expected at least one ray hit"
            );
            assert!(
                hit_rays
                    .iter()
                    .all(|r| r.collider.unwrap().entity == PhysicsId::new(1)),
                "{label} order {order:?}: expected ID 1 to win all ray ties"
            );
            assert!(
                hit_rays.iter().all(|r| r.surface_velocity.unwrap().y > 0.5),
                "{label} order {order:?}: expected ID 1 velocity"
            );
            observations.push(obs);
        }
        assert_eq!(observations[0], observations[1], "{label}");
    }
}

#[test]
fn translated_rotated_grazing_and_nearest_ties_match_bruteforce() {
    let sensor = PolarSensor::for_body_length(8.0).unwrap();

    // Translated, rotated grazing cuboid at 0°, 90°, and 180° relative rotations.
    let origin = Vec2::new(2500.0, 1200.0);
    let angle = 1.599_000_1_f32;
    for rel_rot in [0.0_f32, std::f32::consts::FRAC_PI_2, PI] {
        let mut world = PhysicsWorld::new(Default::default());
        let entity = PhysicsId::new(1);
        assert!(world.insert_body(
            BodyId::new(entity, BodyRole::PRIMARY),
            BodySpec {
                position: Vec2::new(2494.7175, 1299.8605),
                angle: angle + rel_rot,
                kind: BodyKind::Fixed,
                ..Default::default()
            },
            &[ColliderSpec::cuboid(
                ColliderId::new(entity, ColliderRole::PRIMARY, 0),
                0.01,
                0.01,
            )]
        ));
        world.step(1.0 / 60.0);
        assert_matches_bruteforce(&sensor, &world, origin, angle);
        let obs = sensor
            .observe(&world, origin, angle, Default::default())
            .unwrap();
        assert!(
            obs.rays[0].distance.is_some(),
            "rel_rot={rel_rot}: ray 0 must hit the translated grazing cuboid"
        );
    }

    // Translated, rotated nearest-collider tie across both insertion orders,
    // using elongated rotated rectangles matching the original pruning counterexample.
    let mut nearest_obs = Vec::new();
    for order in [[2_u64, 1_u64], [1_u64, 2_u64]] {
        let mut world = PhysicsWorld::new(Default::default());
        for id in order {
            let entity = PhysicsId::new(id);
            let mut spec =
                ColliderSpec::cuboid(ColliderId::new(entity, ColliderRole::PRIMARY, 0), 0.1, 2.0);
            spec.solver_groups = CollisionGroups::NONE;
            assert!(world.insert_body(
                BodyId::new(entity, BodyRole::PRIMARY),
                BodySpec {
                    position: Vec2::new(2599.2603, 1212.14),
                    angle: 0.1217,
                    can_sleep: false,
                    ..Default::default()
                },
                &[spec]
            ));
        }
        world.step(1.0 / 60.0);
        for id in order {
            let body = BodyId::new(PhysicsId::new(id), BodyRole::PRIMARY);
            assert!(world.set_velocity(
                body,
                Vec2::new(0.0, if id == 1 { 2.0 } else { -2.0 }),
                0.0,
                false,
            ));
        }
        assert_matches_bruteforce(&sensor, &world, origin, 0.1217);
        let obs = sensor
            .observe(&world, origin, 0.1217, Default::default())
            .unwrap();
        assert_eq!(obs.nearest_collider.unwrap().entity, PhysicsId::new(1));
        assert!(obs.nearest_surface_velocity.unwrap().y > 1.0);
        nearest_obs.push(obs);
    }
    assert_eq!(nearest_obs[0], nearest_obs[1]);

    // Translated axis-aligned cuboid lying directly on a subcell center boundary
    // must match native world-space containment in sampled occupancy.
    let creature = PolarSensor::for_body_length(0.5).unwrap();
    for half in [0.125_f32, 0.125_000_1_f32] {
        let mut world = PhysicsWorld::new(Default::default());
        block(
            &mut world,
            1,
            Vec2::new(11.937_481, -39.998_466),
            Vec2::splat(half),
        );
        world.step(1.0 / 60.0);
        assert_matches_bruteforce(&creature, &world, Vec2::new(12.0, -40.0), 0.0);
    }

    // Large unwrapped observer angles must preserve native ray hits when
    // `angle + bearing` rounds relative to `bearing`.
    for large_angle in [512.0_f32, 4096.0_f32] {
        let mut world = PhysicsWorld::new(Default::default());
        let ray0_dir = {
            let a = large_angle + sensor.rays[0].bearing;
            Vec2::new(libm::cosf(a), libm::sinf(a))
        };
        block(&mut world, 1, ray0_dir * 250.0, Vec2::splat(0.01));
        world.step(1.0 / 60.0);
        assert_matches_bruteforce(&sensor, &world, Vec2::ZERO, large_angle);
        let obs = sensor
            .observe(&world, Vec2::ZERO, large_angle, Default::default())
            .unwrap();
        assert!(
            obs.rays[0].distance.is_some(),
            "angle={large_angle}: ray 0 must hit target on native ray direction"
        );
    }
}

#[test]
fn shared_sensor_and_observe_into_match_fresh_observations() {
    let a = PolarSensor::shared_for_body_length(0.5).unwrap();
    let b = PolarSensor::shared_for_body_length(0.5).unwrap();
    assert!(std::sync::Arc::ptr_eq(&a, &b));
    assert!(PolarSensor::shared_for_body_length(0.0).is_err());
    assert!(PolarSensor::shared_for_body_length(f32::NAN).is_err());

    let mut world = PhysicsWorld::new(Default::default());
    block(&mut world, 1, Vec2::new(1.5, 0.0), Vec2::new(0.5, 1.0));
    block(&mut world, 2, Vec2::new(-2.0, 1.0), Vec2::new(0.4, 0.4));
    world.step(1.0 / 60.0);

    let mut reused = policy::PolicyGeometry::default();
    for (origin, angle) in [(Vec2::ZERO, 0.0_f32), (Vec2::new(4.0, -3.0), 0.7)] {
        let observer = policy::Observer {
            origin,
            origin_velocity: Vec2::new(0.5, -0.25),
            angle,
            body_length: 0.5,
        };
        let fresh = observer
            .observe(&world, &a, PolarFilter::default())
            .unwrap();
        observer
            .observe_into(&world, &b, PolarFilter::default(), &mut reused)
            .unwrap();
        assert_eq!(reused, fresh);
    }
}

#[test]
fn touching_cuboid_faces_preserve_signed_zero_distance_and_winner() {
    let sensor = PolarSensor::for_body_length(0.5).unwrap();
    let specs = [
        (1_u64, Vec2::new(1.0, 0.0), Vec2::new(0.0, 1.0)),
        (2_u64, Vec2::new(-1.0, 0.0), Vec2::new(0.0, -1.0)),
    ];
    for reverse in [false, true] {
        let mut world = PhysicsWorld::new(Default::default());
        let order: Vec<_> = if reverse {
            specs.into_iter().rev().collect()
        } else {
            specs.into_iter().collect()
        };
        for (id, position, _) in &order {
            let entity = PhysicsId::new(*id);
            let mut collider =
                ColliderSpec::cuboid(ColliderId::new(entity, ColliderRole::PRIMARY, 0), 1.0, 1.0);
            collider.solver_groups = CollisionGroups::NONE;
            assert!(world.insert_body(
                BodyId::new(entity, BodyRole::PRIMARY),
                BodySpec {
                    kind: BodyKind::KinematicVelocity,
                    position: *position,
                    can_sleep: false,
                    ..Default::default()
                },
                &[collider],
            ));
        }
        world.step(1.0 / 60.0);
        for (id, _, velocity) in &order {
            let body = BodyId::new(PhysicsId::new(*id), BodyRole::PRIMARY);
            assert!(world.set_velocity(body, *velocity, 0.0, false));
        }

        for angle in [0.0_f32, 0.25_f32] {
            let fast = sensor
                .observe(&world, Vec2::ZERO, angle, PolarFilter::default())
                .unwrap();
            let reference =
                brute_force_observe(&sensor, &world, Vec2::ZERO, angle, PolarFilter::default());
            let observer = policy::Observer {
                origin: Vec2::ZERO,
                origin_velocity: Vec2::ZERO,
                angle,
                body_length: 0.5,
            };
            let policy_geom = observer
                .observe(&world, &sensor, PolarFilter::default())
                .unwrap();
            let dist_scale = policy::DISTANCE_SCALE * observer.body_length;

            // Confirm the boundary case actually exercises a signed `-0.0` entry hit.
            assert!(
                reference
                    .rays
                    .iter()
                    .any(|r| r.distance.map(f32::to_bits) == Some((-0.0_f32).to_bits())),
                "expected at least one -0.0 boundary hit (reverse={reverse}, angle={angle})"
            );

            for (i, ((got, ref_ray), pol_ray)) in fast
                .rays
                .iter()
                .zip(&reference.rays)
                .zip(&policy_geom.rays)
                .enumerate()
            {
                assert_eq!(
                    got.collider, ref_ray.collider,
                    "ray {i} collider mismatch (reverse={reverse}, angle={angle})"
                );
                assert_eq!(
                    got.distance.map(f32::to_bits),
                    ref_ray.distance.map(f32::to_bits),
                    "ray {i} distance bits mismatch (reverse={reverse}, angle={angle})"
                );
                assert_eq!(
                    got.surface_velocity, ref_ray.surface_velocity,
                    "ray {i} velocity mismatch (reverse={reverse}, angle={angle})"
                );
                let expected_pol =
                    match (ref_ray.distance, ref_ray.surface_velocity, ref_ray.collider) {
                        (Some(d), Some(v), Some(_)) => {
                            let rv = observer.speed(v);
                            [1.0, d / dist_scale, rv.x, rv.y]
                        }
                        _ => [0.0; 4],
                    };
                for k in 0..4 {
                    assert_eq!(
                        pol_ray[k].to_bits(),
                        expected_pol[k].to_bits(),
                        "ray {i} policy[{k}] mismatch (reverse={reverse}, angle={angle})"
                    );
                }
            }
        }
    }
}
