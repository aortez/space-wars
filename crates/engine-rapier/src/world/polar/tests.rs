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
    assert_eq!(&reference.self_goal[27..], &[-0.5, 1., 0., 0.]);
    for (i, (a, b)) in reference.values().zip(other.values()).enumerate() {
        assert!((a - b).abs() < 1e-5, "feature {i}: {a} / {b}");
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

#[test]
fn solid_radius_cache_tracks_body_enablement_across_steps() {
    let mut world = PhysicsWorld::new(Default::default());
    let body = BodyId::new(PhysicsId::new(10), BodyRole::PRIMARY);
    let solid = ColliderSpec::ball(ColliderId::new(body.entity, ColliderRole::PRIMARY, 0), 2.0);
    assert!(world.insert_body(
        body,
        BodySpec {
            kind: BodyKind::Dynamic,
            ..Default::default()
        },
        &[solid]
    ));
    assert_eq!(world.body_solid_radius(body), Some(2.0));
    assert_eq!(world.body_solid_radius_about(body, Vec2::ZERO), Some(2.0));

    assert!(world.set_body_enabled(body, false));
    assert_eq!(world.body_solid_radius(body), None);
    assert_eq!(world.body_solid_radius_about(body, Vec2::ZERO), None);
    assert_eq!(world.solid_body_motions(PhysicsId::new(99)).count(), 0);

    world.step(1.0 / 60.0);
    assert_eq!(world.body_solid_radius(body), None);
    assert_eq!(world.body_solid_radius_about(body, Vec2::ZERO), None);
    assert_eq!(world.solid_body_motions(PhysicsId::new(99)).count(), 0);

    assert!(world.set_body_enabled(body, true));
    world.step(1.0 / 60.0);
    assert_eq!(world.body_solid_radius(body), Some(2.0));
    assert_eq!(world.body_solid_radius_about(body, Vec2::ZERO), Some(2.0));
    assert_eq!(world.solid_body_motions(PhysicsId::new(99)).count(), 1);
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

#[test]
fn chunk_compound_terrain_matches_bruteforce() {
    use crate::terrain::{TerrainAssembly, TerrainColliders, TerrainSpec};
    use engine_terrain::{Material, MaterialId, Terrain, TerrainGeometry, TerrainSurface};

    let terrain = Terrain::generate(
        40,
        24,
        0.5,
        vec![Material {
            id: MaterialId(1),
            hardness: 10,
        }],
        |c| {
            let crater_dx = c.x - 18;
            let crater_dy = c.y - 10;
            let hill_dx = c.x - 28;
            let hill_dy = c.y - 12;
            let in_crater = crater_dx * crater_dx + crater_dy * crater_dy <= 25;
            let in_hill = hill_dx * hill_dx + hill_dy * hill_dy <= 16;
            if (c.y <= 10 || in_hill) && !in_crater {
                MaterialId(1)
            } else {
                MaterialId::VOID
            }
        },
    )
    .unwrap();
    let geometry = TerrainGeometry::with_surface(&terrain, TerrainSurface::Interpolated);
    let mut world = PhysicsWorld::new(Default::default());
    let _assembly = TerrainAssembly::insert(
        &mut world,
        PhysicsId::new(10),
        BodySpec {
            kind: BodyKind::Fixed,
            position: Vec2::new(0.0, -4.0),
            ..Default::default()
        },
        &terrain,
        &geometry,
        TerrainSpec {
            surface: TerrainSurface::Interpolated,
            colliders: TerrainColliders::ChunkCompound,
            ..Default::default()
        },
    )
    .unwrap();
    // Also add a rotated dynamic compound to cover non-identity compound poses.
    let mut rotated = ColliderSpec::cuboid(
        ColliderId::new(PhysicsId::new(20), ColliderRole::PRIMARY, 0),
        0.5,
        0.5,
    );
    rotated.shape = ColliderShape::Compound {
        children: vec![
            CompoundChild {
                shape: ColliderShape::Cuboid {
                    half_width: 0.7,
                    half_height: 0.35,
                },
                position: Vec2::new(-0.4, 0.2),
                angle: 0.0,
            },
            CompoundChild {
                shape: ColliderShape::ConvexPolygon {
                    vertices: vec![
                        Vec2::new(0.0, -0.3),
                        Vec2::new(0.6, 0.0),
                        Vec2::new(0.1, 0.5),
                    ],
                },
                position: Vec2::new(0.5, -0.1),
                angle: 0.4,
            },
        ],
    };
    assert!(world.insert_body(
        BodyId::new(PhysicsId::new(20), BodyRole::PRIMARY),
        BodySpec {
            kind: BodyKind::Fixed,
            position: Vec2::new(1.2, 1.8),
            angle: 0.37,
            ..Default::default()
        },
        &[rotated],
    ));
    world.step(1.0 / 60.0);

    let sensor = PolarSensor::for_body_length(0.5).unwrap();
    for (origin, angle) in [
        (Vec2::new(-1.5, 1.5), 0.0_f32),
        (Vec2::new(0.2, 0.8), 0.0_f32),
        (Vec2::new(2.5, 2.2), 0.0_f32),
        (Vec2::new(0.0, 1.2), 0.42_f32),
    ] {
        assert_matches_bruteforce(&sensor, &world, origin, angle);
    }
}

#[test]
fn fast_aabb_angular_span_conservatively_covers_all_corners() {
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next_f32 = || {
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        let bits = (state.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 40) as u32;
        (bits as f32 / (1u32 << 24) as f32) * 20.0 - 10.0
    };
    for _ in 0..10_000 {
        let a = next_f32();
        let b = next_f32();
        let c = next_f32();
        let d = next_f32();
        let x0 = a.min(b);
        let x1 = a.max(b);
        let y0 = c.min(d);
        let y1 = c.max(d);
        let aabb = Aabb::new(Vector::new(x0, y0), Vector::new(x1, y1));
        if let Some((a_lo, a_hi)) = aabb_angular_span(&aabb) {
            assert!(a_hi >= a_lo, "inverted span {a_lo}..{a_hi} for {aabb:?}");
            let span = a_hi - a_lo;
            for (x, y) in [(x0, y0), (x0, y1), (x1, y0), (x1, y1)] {
                let theta = libm::atan2f(y, x);
                let delta = (theta - a_lo).rem_euclid(TAU);
                assert!(
                    delta <= span + 1e-5,
                    "corner ({x},{y}) theta={theta} outside span [{a_lo}, {a_hi}] (delta={delta}, span={span}) for {aabb:?}"
                );
            }
        }
    }
}

#[test]
fn rotated_compound_cuboid_and_enclosing_polyline_match_bruteforce() {
    let mut world = PhysicsWorld::new(Default::default());

    // Enclosing circular polyline ring (radius 40 m centered at (40, 40)),
    // matching Spacewars' world boundary topology.
    let ring_center = Vec2::new(40.0, 40.0);
    let ring_radius = 40.0;
    let ring_verts: Vec<Vec2> = (0..=48)
        .map(|i| {
            let a = (i % 48) as f32 * TAU / 48.0;
            Vec2::new(libm::cosf(a), libm::sinf(a)) * ring_radius
        })
        .collect();
    let ring_entity = PhysicsId::new(901);
    assert!(world.insert_body(
        BodyId::new(ring_entity, BodyRole::PRIMARY),
        BodySpec {
            kind: BodyKind::Fixed,
            position: ring_center,
            ..Default::default()
        },
        &[ColliderSpec::polyline(
            ColliderId::new(ring_entity, ColliderRole::PRIMARY, 0),
            ring_verts,
        )],
    ));

    // Spinning/rotated compound terrain chunk with axis-aligned cuboids + convex slopes.
    let chunk_entity = PhysicsId::new(902);
    let slope_a = vec![
        Vec2::new(-1.0, -0.5),
        Vec2::new(1.5, -0.5),
        Vec2::new(0.8, 1.1),
        Vec2::new(-0.9, 0.7),
    ];
    let slope_b = vec![
        Vec2::new(-0.7, -0.8),
        Vec2::new(1.2, -0.4),
        Vec2::new(0.4, 0.9),
    ];
    let chunk_collider = ColliderSpec {
        shape: ColliderShape::Compound {
            children: vec![
                CompoundChild {
                    position: Vec2::new(-2.0, -1.5),
                    angle: 0.0,
                    shape: ColliderShape::Cuboid {
                        half_width: 1.5,
                        half_height: 1.0,
                    },
                },
                CompoundChild {
                    position: Vec2::new(1.2, 0.6),
                    angle: 0.0,
                    shape: ColliderShape::Cuboid {
                        half_width: 0.9,
                        half_height: 1.4,
                    },
                },
                CompoundChild {
                    position: Vec2::new(0.0, 2.2),
                    angle: 0.0,
                    shape: ColliderShape::ConvexPolygon { vertices: slope_a },
                },
                CompoundChild {
                    position: Vec2::new(-3.2, 1.1),
                    angle: 0.35,
                    shape: ColliderShape::ConvexPolygon { vertices: slope_b },
                },
            ],
        },
        ..ColliderSpec::ball(ColliderId::new(chunk_entity, ColliderRole::PRIMARY, 0), 1.0)
    };
    assert!(world.insert_body(
        BodyId::new(chunk_entity, BodyRole::PRIMARY),
        BodySpec {
            kind: BodyKind::KinematicPosition,
            position: ring_center + Vec2::new(2.0, -1.5),
            angle: 0.63,
            ..Default::default()
        },
        &[chunk_collider],
    ));

    // Rotated standalone cuboid.
    let box_entity = PhysicsId::new(903);
    assert!(world.insert_body(
        BodyId::new(box_entity, BodyRole::PRIMARY),
        BodySpec {
            kind: BodyKind::Fixed,
            position: ring_center + Vec2::new(-5.0, 3.0),
            angle: -0.91,
            ..Default::default()
        },
        &[ColliderSpec {
            shape: ColliderShape::Cuboid {
                half_width: 1.8,
                half_height: 0.75,
            },
            ..ColliderSpec::ball(ColliderId::new(box_entity, ColliderRole::PRIMARY, 0), 1.0)
        }],
    ));

    let sensor = PolarSensor::for_body_length(0.5).unwrap(); // 18.75 m range
    // Test both interior positions (polyline completely outside range -> BVH empty cull)
    // and near-boundary positions (polyline intersects sensor -> segment fast path),
    // across multiple rotated sensor angles including axis-straddling orientations.
    for (origin, angle) in [
        (ring_center + Vec2::new(-1.0, 0.5), 0.0_f32),
        (ring_center + Vec2::new(-1.0, 0.5), 0.37_f32),
        (ring_center + Vec2::new(3.5, -2.5), -1.23_f32),
        (ring_center + Vec2::new(-4.0, 2.0), 2.71_f32),
        (ring_center + Vec2::new(0.5, 4.0), std::f32::consts::PI),
        (ring_center + Vec2::new(33.0, 2.0), 0.51_f32),
        (ring_center + Vec2::new(-28.0, -22.0), -2.05_f32),
    ] {
        assert_matches_bruteforce(&sensor, &world, origin, angle);
    }
}

#[test]
fn stamp_polar_hazards_uses_exact_annular_wedges_handles_seams_reuse_and_explicit_radius() {
    use policy::{
        CREATURE_OBJECT_WIDTH, OBJECT_CAPACITY, ObjectKind, POLAR_CELL_COUNT, stamp_polar_hazards,
        stamp_polar_hazards_from_objects,
    };

    // 1. Exact annular wedge: disk at (202, 193)/288 with r=4/288 sits ~6.36 px below the 45°
    //    boundary of sector 8, so it must light sector 7 without leaking into sector 8.
    let mut buf = Vec::new();
    let d_diag = (202.0 / 288.0, 193.0 / 288.0, 4.0 / 288.0);
    stamp_polar_hazards([d_diag], &mut buf);
    assert_eq!(buf.len(), POLAR_CELL_COUNT);
    assert!(
        (0..23).any(|b| buf[b * 64 + 7] > 0.0),
        "diagonal disk must stamp into sector 7"
    );
    assert!(
        (0..23).all(|b| buf[b * 64 + 8] == 0.0),
        "diagonal disk 6.36 px below 45° must not leak into disjoint sector 8"
    );

    // 2. Angular seam at 0/2π, outer-radius grazing contact, order/duplicate invariance.
    let a = (0.50, 0.0, 0.03); // straddles sector 0 and sector 63 across +x seam
    let b = (1.02, 0.0, 0.03); // center beyond 1.0, disk reaches 0.99 inside outer band 22
    let mut ab = Vec::new();
    let mut ba_dup = Vec::new();
    stamp_polar_hazards([a, b], &mut ab);
    stamp_polar_hazards([b, a, a], &mut ba_dup);
    assert_eq!(ab, ba_dup, "reordered/duplicated hazards must be bit-exact");
    assert!(
        (0..23).any(|band| ab[band * 64] > 0.0) && (0..23).any(|band| ab[band * 64 + 63] > 0.0),
        "disk centered on +x must span both sector 0 and sector 63 across the seam"
    );
    assert!(
        ab[22 * 64] > 0.0,
        "disk touching outer horizon from outside must stamp band 22"
    );

    // 3. Reused buffer clears cleanly when no hazards remain or all are out of range.
    stamp_polar_hazards([(2.0, 0.0, 0.05)], &mut ab);
    assert!(ab.is_empty());

    // 4. Explicit smaller positive hazard_radius is honored (not expanded to bounding radius).
    const MOTION: usize = 1 + ObjectKind::ClockExit as usize;
    let mut objs = [[0.0; CREATURE_OBJECT_WIDTH]; OBJECT_CAPACITY];
    objs[0][0] = 1.0;
    objs[0][ObjectKind::Sun as usize] = 1.0;
    objs[0][MOTION] = 202.0 / 288.0;
    objs[0][MOTION + 1] = 193.0 / 288.0;
    objs[0][MOTION + 7] = 24.0 / 288.0; // large bounding radius (would cross 45° into sector 8)
    objs[0][MOTION + 8] = 4.0 / 288.0; // smaller explicit hazard_radius (stays strictly in sector 7)
    objs[0][MOTION + 9] = 1.0;
    stamp_polar_hazards_from_objects(&objs, &mut buf);
    assert!(
        (0..23).all(|b| buf[b * 64 + 8] == 0.0),
        "smaller explicit hazard_radius must be honored instead of expanding to bounding radius"
    );
}
