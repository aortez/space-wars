use super::*;

#[cfg(feature = "ccd-diagnostics")]
#[test]
fn ccd_shared_motion_rejects_before_contact_graph_lookup() {
    use rapier2d::counters::ccd_probe;

    for substeps in [1, 4] {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: Vec2::ZERO,
            max_ccd_substeps: substeps,
            ..Default::default()
        });
        // Individually fast, close enough to share swept AABB candidates, but
        // translating together. Their relative motion cannot close the gap.
        for id in [1, 2] {
            let (_, body, collider) = ball_ids(id);
            assert!(world.insert_body(
                body,
                BodySpec {
                    position: Vec2::new(id as f32 * 0.3, 0.0),
                    linear_velocity: Vec2::new(100.0, 0.0),
                    ccd_enabled: true,
                    can_sleep: false,
                    ..Default::default()
                },
                &[ColliderSpec::ball(collider, 0.1)]
            ));
        }
        // Cached balls read thickness inline without invoking `Shape::ccd_thickness`.
        ccd_probe::begin();
        world.step(1.0 / 60.0);
        let first = ccd_probe::finish();
        assert_eq!(first.primitive_thickness_calls, 0);

        ccd_probe::begin();
        world.step(1.0 / 60.0);
        let counts = ccd_probe::finish();
        assert!(counts.toi_calls > 0, "substeps={substeps}: {counts:?}");
        assert_eq!(counts.thickness_rejected, counts.toi_calls);
        assert_eq!(counts.primitive_thickness_calls, 0);
        assert_eq!(counts.contact_lookup_calls, 0, "{counts:?}");
        assert!(world.contact_events().is_empty());
        for id in [1, 2] {
            let motion = world.motion(ball_ids(id).1).unwrap();
            assert_eq!(motion.linear_velocity, Vec2::new(100.0, 0.0));
            assert!((motion.position.x - (id as f32 * 0.3 + 100.0 / 30.0)).abs() < 1e-5);
        }
    }
}

#[cfg(feature = "ccd-diagnostics")]
#[test]
fn ccd_counts_each_swept_pair_once_per_search_across_slot_boundaries() {
    use rapier2d::counters::ccd_probe;

    // Six separated balls per row sweep through each other's starting
    // positions. The last row straddles the bit table's 1,024-slot limit.
    // Alternating row directions prevent co-moving cluster pruning while
    // keeping each row's balls moving together without colliding.
    const ROWS: u64 = 171;
    const WIDTH: u64 = 6;
    let mut world = PhysicsWorld::new(PhysicsWorldConfig {
        gravity: Vec2::ZERO,
        max_ccd_substeps: 4,
        ..Default::default()
    });
    for slot in 0..ROWS * WIDTH {
        let (_, body, collider) = ball_ids(slot + 1);
        let row = slot / WIDTH;
        let vx = if row % 2 == 0 { 100.0 } else { -100.0 };
        assert!(world.insert_body(
            body,
            BodySpec {
                position: Vec2::new((slot % WIDTH) as f32 * 0.3, row as f32 * 2.0),
                linear_velocity: Vec2::new(vx, 0.0),
                ccd_enabled: true,
                can_sleep: false,
                ..Default::default()
            },
            &[ColliderSpec::ball(collider, 0.1)]
        ));
    }
    // Cached balls read thickness inline even above the 1,024-slot table,
    // avoiding `Shape::ccd_thickness` virtual dispatch on overflow slots too.
    world.step(1.0 / 60.0);
    for _ in 0..2 {
        ccd_probe::begin();
        world.step(1.0 / 60.0);
        let counts = ccd_probe::finish();
        // First impact and clamping each see both directions, including self.
        assert_eq!(counts.first_candidates, ROWS * WIDTH * WIDTH);
        assert_eq!(counts.clamp_candidates, ROWS * WIDTH * WIDTH);
        assert_eq!(counts.toi_calls, 2 * ROWS * (WIDTH * (WIDTH - 1) / 2));
        assert_eq!(counts.thickness_rejected, counts.toi_calls);
        assert_eq!(counts.primitive_thickness_calls, 0);
        assert!(world.contact_events().is_empty());
    }
}

#[cfg(feature = "ccd-diagnostics")]
#[test]
fn ccd_comoving_cluster_skips_bvh_and_preserves_outlier_hits() {
    use rapier2d::counters::ccd_probe;

    let mut world = PhysicsWorld::new(PhysicsWorldConfig {
        gravity: Vec2::ZERO,
        max_ccd_substeps: 4,
        ..Default::default()
    });
    let (_, wall, boundary) = ball_ids(1);
    assert!(world.insert_body(
        wall,
        BodySpec {
            kind: BodyKind::Fixed,
            ..Default::default()
        },
        &[ColliderSpec::polyline(
            boundary,
            vec![
                Vec2::new(-500.0, -500.0),
                Vec2::new(500.0, -500.0),
                Vec2::new(500.0, 500.0),
                Vec2::new(-500.0, 500.0),
                Vec2::new(-500.0, -500.0),
            ],
        )]
    ));
    // 24 co-moving balls far inside the boundary.
    for i in 0..24u64 {
        let (_, body, collider) = ball_ids(i + 2);
        assert!(world.insert_body(
            body,
            BodySpec {
                position: Vec2::new((i % 6) as f32 * 0.25, (i / 6) as f32 * 0.25),
                linear_velocity: Vec2::new(50.0, 0.0),
                ccd_enabled: true,
                can_sleep: false,
                ..Default::default()
            },
            &[ColliderSpec::ball(collider, 0.1)]
        ));
    }
    world.step(1.0 / 60.0);
    ccd_probe::begin();
    world.step(1.0 / 60.0);
    let quiet = ccd_probe::finish();
    assert_eq!(quiet.first_candidates, 0);
    assert_eq!(quiet.clamp_candidates, 0);
    assert_eq!(quiet.toi_calls, 0);

    // An oncoming outlier ball must still hit the front co-moving ball via CCD.
    let target_x = world.motion(ball_ids(7).1).unwrap().position.x;
    let (_, bullet, bullet_col) = ball_ids(100);
    assert!(world.insert_body(
        bullet,
        BodySpec {
            position: Vec2::new(target_x + 4.5, 0.0),
            linear_velocity: Vec2::new(-150.0, 0.0),
            ccd_enabled: true,
            can_sleep: false,
            ..Default::default()
        },
        &[ColliderSpec::ball(bullet_col, 0.1)]
    ));
    let mut collided = false;
    for _ in 0..3 {
        world.step(1.0 / 60.0);
        collided |= !world.contact_events().is_empty();
    }
    assert!(
        collided,
        "fast oncoming outlier must still collide with co-moving cluster"
    );
    assert!(
        world.motion(bullet).unwrap().linear_velocity.x > -100.0,
        "collision must deflect oncoming outlier"
    );
}

#[cfg(feature = "ccd-diagnostics")]
#[test]
fn ccd_rechecks_the_same_collider_after_a_radius_change() {
    use rapier2d::{counters::ccd_probe, parry::shape::SharedShape};

    let mut world = PhysicsWorld::new(PhysicsWorldConfig {
        max_ccd_substeps: 4,
        ..Default::default()
    });
    let bodies = [(1, 0.0, 115.0), (2, 0.7, 100.0)];
    for (id, x, speed) in bodies {
        let (_, body, collider) = ball_ids(id);
        assert!(world.insert_body(
            body,
            BodySpec {
                position: Vec2::new(x, 0.0),
                linear_velocity: Vec2::new(speed, 0.0),
                ccd_enabled: true,
                can_sleep: false,
                ..Default::default()
            },
            &[ColliderSpec::ball(collider, 0.1)]
        ));
    }
    let dt = 1.0 / 60.0;
    world.step(dt);
    let handle = world.collider_handle(ball_ids(2).2).unwrap();
    // Both balls travel fast, but the gap only closes by 0.25 m. Changing
    // the second radius moves their combined thickness across that limit.
    for radius in [0.1, 0.25, 0.1] {
        world.raw.colliders[handle].set_shape(SharedShape::ball(radius));
        for (id, x, _) in bodies {
            assert!(world.set_pose(ball_ids(id).1, Vec2::new(x, 0.0), 0.0, true));
        }
        ccd_probe::begin();
        world.step(dt);
        let counts = ccd_probe::finish();
        assert_eq!(counts.toi_calls, 2);
        // `set_shape(SharedShape::ball(..))` refreshes the inline ball radius,
        // so thickness updates immediately without calling `Shape::ccd_thickness`.
        assert_eq!(counts.primitive_thickness_calls, 0);
        assert_eq!(
            counts.thickness_rejected,
            if radius == 0.25 { 2 } else { 0 }
        );
        assert!(world.contact_events().is_empty());
    }
    // Mutating the ball radius in place via `shape_mut` invalidates the inline
    // cache and must re-measure via `ThicknessCache` on the next step.
    world.raw.colliders[handle]
        .shape_mut()
        .as_ball_mut()
        .unwrap()
        .radius = 0.25;
    for (id, x, _) in bodies {
        assert!(world.set_pose(ball_ids(id).1, Vec2::new(x, 0.0), 0.0, true));
    }
    ccd_probe::begin();
    world.step(dt);
    let counts = ccd_probe::finish();
    assert_eq!(counts.toi_calls, 2);
    assert_eq!(counts.primitive_thickness_calls, 1);
    assert_eq!(counts.thickness_rejected, 2);
    assert!(world.contact_events().is_empty());
}

#[cfg(feature = "ccd-diagnostics")]
#[test]
fn ccd_empty_polyline_proof_expires_and_never_skips_a_sweep() {
    use rapier2d::counters::ccd_probe;

    for substeps in [1, 4] {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: Vec2::ZERO,
            max_ccd_substeps: substeps,
            ..Default::default()
        });
        let (_, wall, boundary) = ball_ids(1);
        assert!(world.insert_body(
            wall,
            BodySpec {
                kind: BodyKind::Fixed,
                ..Default::default()
            },
            &[ColliderSpec::polyline(
                boundary,
                vec![
                    Vec2::new(-20.0, -20.0),
                    Vec2::new(20.0, -20.0),
                    Vec2::new(20.0, 20.0),
                    Vec2::new(-20.0, 20.0),
                    Vec2::new(-20.0, -20.0),
                ],
            )]
        ));
        // All swept boxes overlap the boundary box. None reach a segment.
        for id in 2..=9 {
            let (_, body, collider) = ball_ids(id);
            assert!(world.insert_body(
                body,
                BodySpec {
                    position: Vec2::new(0.0, id as f32),
                    linear_velocity: Vec2::new(100.0, 0.0),
                    ccd_enabled: true,
                    soft_ccd_prediction: if id == 9 { 0.25 } else { 0.0 },
                    can_sleep: false,
                    ..Default::default()
                },
                &[ColliderSpec::ball(collider, 0.1)]
            ));
        }
        let dt = 1.0 / 60.0;
        world.step(dt);
        let passes = if substeps == 1 { 1 } else { 2 };
        ccd_probe::begin();
        world.step(dt);
        let empty = ccd_probe::finish();
        assert_eq!(empty.contact_lookup_calls, 8 * passes);
        assert_eq!(empty.polyline_pairs_scanned, 8 * passes);
        assert_eq!(empty.empty_polyline_hits, 7 * passes);
        assert_eq!(empty.contact_lookup_calls, empty.toi_calls);

        // Travel 0.12 m parallel to the wall with 0.05 m clearance. Soft
        // prediction finds a point without a solver contact. The gap plus
        // the 0.10 m radius is enough to reject this sweep only if CCD
        // still reads the geometric point.
        let (_, ball, _) = ball_ids(9);
        // Establish tangential motion before moving the ball near the
        // wall so both searches see it instead of the last head-on speed.
        assert!(world.set_velocity(ball, Vec2::new(0.0, 7.2), 0.0, true));
        world.step(dt);
        assert!(world.set_pose(ball, Vec2::new(19.85, 9.0), 0.0, true));
        ccd_probe::begin();
        world.step(dt);
        let near = ccd_probe::finish();
        assert!(world.contact_points(boundary).is_empty());
        assert_eq!(near.empty_polyline_hits, 0);
        assert_eq!(near.contact_lookup_calls, near.toi_calls);
        assert_eq!(near.thickness_rejected, passes);

        // Actual contact disables reuse too, even for the other balls.
        assert!(world.set_pose(ball, Vec2::new(19.91, 9.0), 0.0, true));
        assert!(world.set_velocity(ball, Vec2::ZERO, 0.0, true));
        ccd_probe::begin();
        world.step(dt);
        let occupied = ccd_probe::finish();
        assert!(!world.contact_points(boundary).is_empty());
        assert!(occupied.polyline_pairs_scanned > 0);
        assert_eq!(occupied.empty_polyline_hits, 0);

        // No point at the start of the sweep. This shot would cross the
        // wall in one tick if the zero distance bypassed the actual cast.
        assert!(world.set_pose(ball, Vec2::new(19.0, 9.0), 0.0, true));
        assert!(world.set_velocity(ball, Vec2::new(100.0, 0.0), 0.0, true));
        ccd_probe::begin();
        world.step(dt);
        let crossing = ccd_probe::finish();
        assert!(crossing.empty_polyline_hits > 0);
        assert!(world.motion(ball).unwrap().position.x < 20.0);
        world.step(dt);
        assert!(world.motion(ball).unwrap().linear_velocity.x < 1.0);
    }
}

fn thickness_wall(collider: ColliderId, parts: usize, half_width: f32) -> ColliderSpec {
    ColliderSpec {
        shape: ColliderShape::Compound {
            children: (0..parts)
                .map(|i| CompoundChild {
                    shape: ColliderShape::Cuboid {
                        half_width,
                        half_height: 1.0,
                    },
                    position: Vec2::new(0.0, i as f32 * 2.0),
                    angle: 0.0,
                })
                .collect(),
        },
        ..ColliderSpec::ball(collider, 1.0)
    }
}

fn thickness_test_world(substeps: usize) -> PhysicsWorld {
    let mut world = PhysicsWorld::new(PhysicsWorldConfig {
        max_ccd_substeps: substeps,
        ..Default::default()
    });
    let (_, wall, wall_collider) = ball_ids(1);
    assert!(world.insert_body(
        wall,
        BodySpec {
            kind: BodyKind::Fixed,
            ..Default::default()
        },
        &[thickness_wall(wall_collider, 2, 0.2)]
    ));
    let (_, ball, ball_collider) = ball_ids(2);
    assert!(world.insert_body(
        ball,
        BodySpec {
            position: Vec2::new(-1.0, 0.0),
            linear_velocity: Vec2::new(100.0, 0.0),
            ccd_enabled: true,
            can_sleep: false,
            ..Default::default()
        },
        &[ColliderSpec::ball(ball_collider, 0.1)]
    ));
    world
}

#[cfg(feature = "ccd-diagnostics")]
#[test]
fn ccd_compound_thickness_persists_across_steps_until_invalidated() {
    use rapier2d::counters::ccd_probe;

    for substeps in [0, 1, 4] {
        let mut world = thickness_test_world(substeps);
        // The engine normalizes its public setting to at least one. Exercise
        // Rapier's disabled-CCD branch directly as well.
        world.raw.integration_parameters.max_ccd_substeps = substeps;
        for tick in 0..3 {
            // Establish Rapier's integrated CCD velocity without an impact;
            // new bodies otherwise start with zero previous-step CCD velocity.
            world.set_pose(ball_ids(2).1, Vec2::new(-4.0, 0.0), 0.0, true);
            world.set_velocity(ball_ids(2).1, Vec2::new(100.0, 0.0), 0.0, true);
            world.step(1.0 / 60.0);
            // Re-arm the same collision each tick. Tick 0 populates the
            // persistent cache; subsequent ticks reuse cached thicknesses with
            // zero misses until a shape edit invalidates the entry.
            world.set_pose(ball_ids(2).1, Vec2::new(-1.0, 0.0), 0.0, true);
            world.set_velocity(ball_ids(2).1, Vec2::new(100.0, 0.0), 0.0, true);
            ccd_probe::begin();
            world.step(1.0 / 60.0);
            let counts = ccd_probe::finish();
            if substeps == 0 {
                assert_eq!(counts.compound_lookups, 0);
                assert_eq!(counts.compound_misses, 0);
                assert_eq!(counts.primitive_thickness_calls, 0);
            } else {
                let expected_misses = u64::from(tick == 0);
                assert_eq!(
                    counts.compound_misses, expected_misses,
                    "tick={tick}: {counts:?}"
                );
                assert_eq!(counts.primitive_thickness_calls, 0);
                assert_eq!(counts.compound_children, expected_misses * 2);
                assert!(counts.clamp_candidates > 0);
                if substeps > 1 {
                    assert!(world.raw.physics_pipeline.counters.ccd.num_substeps > 1);
                    assert!(counts.first_candidates > 0);
                    assert!(counts.compound_lookups > counts.compound_misses);
                }
            }
        }
        // Replacing the compound collider's shape must invalidate the cached
        // thickness and re-measure on the next step.
        if substeps > 0 {
            let wall_col = ball_ids(1).2;
            let wall_body = ball_ids(1).1;
            assert!(world.replace_colliders(
                wall_body,
                wall_col.role,
                &[thickness_wall(wall_col, 3, 0.15)],
            ));
            world.set_pose(ball_ids(2).1, Vec2::new(-1.0, 0.0), 0.0, true);
            world.set_velocity(ball_ids(2).1, Vec2::new(100.0, 0.0), 0.0, true);
            ccd_probe::begin();
            world.step(1.0 / 60.0);
            let counts = ccd_probe::finish();
            assert_eq!(counts.compound_misses, 1, "substeps={substeps}: {counts:?}");
            assert_eq!(counts.compound_children, 3);
            assert_eq!(counts.primitive_thickness_calls, 0);
        }
    }
}

#[test]
fn ccd_thickness_shape_edits_and_handle_reuse_keep_snapshot_continuation() {
    for substeps in [1, 4] {
        let mut world = thickness_test_world(substeps);
        let (_, wall, collider) = ball_ids(1);
        let original_handle = world.collider_handle(collider).unwrap();
        for stage in 0..5 {
            let spec = match stage {
                0 => thickness_wall(collider, 2, 0.2),
                1 => thickness_wall(collider, 1, 0.01),
                2 => ColliderSpec::ball(collider, 0.3),
                3 => thickness_wall(collider, 3, 0.05),
                _ => thickness_wall(collider, 4, 0.1),
            };
            if stage == 4 {
                assert!(world.replace_colliders(wall, collider.role, &[spec]));
                let new_handle = world.collider_handle(collider).unwrap();
                assert_eq!(
                    new_handle.into_raw_parts().0,
                    original_handle.into_raw_parts().0
                );
                assert_ne!(new_handle, original_handle, "exercise a reused arena slot");
            } else if stage > 0 {
                // Exercise an edit under the same raw handle as well as
                // compound -> primitive -> compound transitions.
                let shape = build_collider(&spec, true).unwrap().shared_shape().clone();
                world.raw.colliders[original_handle].set_shape(shape);
            }
            world.set_pose(ball_ids(2).1, Vec2::new(-1.0, 0.0), 0.0, true);
            world.set_velocity(ball_ids(2).1, Vec2::new(100.0, 0.0), 0.0, true);
            let mut restored =
                PhysicsWorld::from_snapshot_bytes(&world.snapshot_bytes().unwrap()).unwrap();
            let mut cloned = world.clone();
            #[cfg(feature = "ccd-diagnostics")]
            rapier2d::counters::ccd_probe::begin();
            world.step(1.0 / 60.0);
            #[cfg(feature = "ccd-diagnostics")]
            {
                let counts = rapier2d::counters::ccd_probe::finish();
                let children = match stage {
                    0 => 2,
                    1 => 1,
                    2 => 0,
                    3 => 3,
                    _ => 4,
                };
                assert_eq!(counts.compound_misses, u64::from(children > 0));
                assert_eq!(counts.compound_children, children);
            }
            restored.step(1.0 / 60.0);
            cloned.step(1.0 / 60.0);
            super::cloning::assert_same(&cloned, &restored);
            assert_eq!(world.contact_events(), restored.contact_events());
            assert_eq!(
                world.snapshot_bytes().unwrap(),
                restored.snapshot_bytes().unwrap(),
                "substeps={substeps}, stage={stage}"
            );
            assert!(
                world.motion(ball_ids(2).1).unwrap().position.x < 0.0,
                "CCD must stop the ball before it passes through the edited wall"
            );
        }
    }
}

#[test]
fn compound_sweep_pruning_preserves_physics_and_snapshot_continuation() {
    use rapier2d::parry::query::DefaultQueryDispatcher;

    for kind in [
        BodyKind::Fixed,
        BodyKind::KinematicPosition,
        BodyKind::KinematicVelocity,
    ] {
        for substeps in [1, 4] {
            let mut filtered = PhysicsWorld::new(PhysicsWorldConfig {
                gravity: Vec2::new(0.0, -50.0),
                max_ccd_substeps: substeps,
                ..Default::default()
            });
            let (_, ground, ground_collider) = ball_ids(1);
            assert!(
                filtered.insert_body(
                    ground,
                    BodySpec {
                        kind,
                        ..Default::default()
                    },
                    &[ColliderSpec {
                        shape: ColliderShape::Compound {
                            children: (-12..=12)
                                .map(|x| CompoundChild {
                                    shape: ColliderShape::Cuboid {
                                        half_width: 0.5,
                                        half_height: 0.1
                                    },
                                    position: Vec2::new(x as f32, 0.0),
                                    angle: 0.0,
                                })
                                .collect(),
                        },
                        ..ColliderSpec::ball(ground_collider, 1.0)
                    }]
                )
            );
            let (_, clump, clump_collider) = ball_ids(2);
            assert!(
                filtered.insert_body(
                    clump,
                    BodySpec {
                        position: Vec2::new(0.0, 6.0),
                        linear_velocity: Vec2::new(3.0, -20.0),
                        angular_velocity: 2.0,
                        ccd_enabled: true,
                        ..Default::default()
                    },
                    &[ColliderSpec {
                        shape: ColliderShape::Compound {
                            children: (0..4)
                                .map(|x| CompoundChild {
                                    shape: ColliderShape::Cuboid {
                                        half_width: 0.5,
                                        half_height: 0.3
                                    },
                                    position: Vec2::new(x as f32 - 1.5, (x % 2) as f32 * 0.2),
                                    angle: 0.0,
                                })
                                .collect(),
                        },
                        ..ColliderSpec::ball(clump_collider, 1.0)
                    }]
                )
            );
            let (_, ball, ball_collider) = ball_ids(3);
            assert!(filtered.insert_body(
                ball,
                BodySpec {
                    position: Vec2::new(-4.0, 14.0),
                    linear_velocity: Vec2::new(1.0, -100.0),
                    ccd_enabled: true,
                    ..Default::default()
                },
                &[ColliderSpec::ball(ball_collider, 0.15)]
            ));
            let mut restored = filtered.clone();
            let mut reference = filtered.clone();
            reference
                .raw
                .narrow_phase
                .set_query_dispatcher(DefaultQueryDispatcher);
            let mut impacted = false;
            for tick in 1..=180 {
                for world in [&mut filtered, &mut restored, &mut reference] {
                    if kind == BodyKind::KinematicPosition {
                        let t = tick as f32 / 60.0;
                        world.set_next_kinematic_pose(ground, Vec2::new(t * 0.5, 0.0), t * 0.02);
                    } else if kind == BodyKind::KinematicVelocity {
                        world.set_velocity(ground, Vec2::new(0.5, 0.0), 0.02, true);
                    }
                    world.step(1.0 / 60.0);
                }
                impacted |= !filtered.contact_events().is_empty();
                assert_eq!(
                    filtered.contact_events(),
                    reference.contact_events(),
                    "kind={kind:?}, substeps={substeps}, tick={tick}"
                );
                for body in [ground, clump, ball] {
                    assert_eq!(
                        filtered.motion(body),
                        reference.motion(body),
                        "kind={kind:?}, substeps={substeps}, tick={tick}, body={body:?}"
                    );
                }
                assert_eq!(
                    filtered.contact_events(),
                    restored.contact_events(),
                    "kind={kind:?}, substeps={substeps}, tick={tick}"
                );
                assert_eq!(
                    filtered.snapshot_bytes().unwrap(),
                    restored.snapshot_bytes().unwrap(),
                    "kind={kind:?}, substeps={substeps}, tick={tick}"
                );
                if tick == 90 {
                    restored =
                        PhysicsWorld::from_snapshot_bytes(&filtered.snapshot_bytes().unwrap())
                            .unwrap();
                    reference =
                        PhysicsWorld::from_snapshot_bytes(&reference.snapshot_bytes().unwrap())
                            .unwrap();
                    reference
                        .raw
                        .narrow_phase
                        .set_query_dispatcher(DefaultQueryDispatcher);
                }
            }
            assert!(impacted);
        }
    }
}

#[test]
fn ccd_uses_ground_velocity_when_rejecting_slow_relative_motion() {
    for kind in [BodyKind::KinematicPosition, BodyKind::KinematicVelocity] {
        for compound in [false, true] {
            for substeps in [1, 4] {
                for speed in [2.5, 5.0] {
                    ccd_passenger_clearance(kind, compound, substeps, speed);
                }
            }
        }
    }
}

fn ccd_passenger_clearance(kind: BodyKind, compound: bool, substeps: usize, speed: f32) {
    let mut world = PhysicsWorld::new(PhysicsWorldConfig {
        max_ccd_substeps: substeps,
        ..Default::default()
    });
    let (_, platform, floor) = ball_ids(3);
    let children = [-20.0, 20.0].map(|x| CompoundChild {
        shape: ColliderShape::Cuboid {
            half_width: 20.0,
            half_height: 0.2,
        },
        position: Vec2::new(x, -0.2),
        angle: 0.0,
    });
    let colliders = if compound {
        vec![ColliderSpec {
            shape: ColliderShape::Compound {
                children: children.to_vec(),
            },
            ..ColliderSpec::ball(floor, 1.0)
        }]
    } else {
        children
            .into_iter()
            .enumerate()
            .map(|(i, child)| ColliderSpec {
                shape: child.shape,
                local_position: child.position,
                ..ColliderSpec::ball(ColliderId::new(platform.entity, floor.role, i as u16), 1.0)
            })
            .collect()
    };
    assert!(world.insert_body(
        platform,
        BodySpec {
            kind,
            linear_velocity: Vec2::new(0.0, 24.0),
            ..Default::default()
        },
        &colliders
    ));
    let (_, passenger, passenger_collider) = ball_ids(1);
    let start = Vec2::new(-0.2, 0.16);
    let velocity = Vec2::new(speed, 24.0);
    assert!(world.insert_body(
        passenger,
        BodySpec {
            position: start,
            linear_velocity: velocity,
            ccd_enabled: true,
            ..Default::default()
        },
        &[ColliderSpec {
            friction: 0.0,
            ..ColliderSpec::ball(passenger_collider, 0.15)
        }]
    ));
    // Both bodies have the same normal velocity and a 0.01-unit gap. Their
    // relative motion is too slow to need CCD. Zeroing the floor's CCD velocity
    // instead counts their shared transport as impact speed and can clamp the
    // passenger against ground already placed at its future pose.
    for tick in 1..=30 {
        let time = tick as f32 / 60.0;
        let target = Vec2::new(0.0, 24.0 * time);
        if kind == BodyKind::KinematicPosition {
            world.set_next_kinematic_pose(platform, target, 0.0);
        }
        world.step(1.0 / 60.0);
        let pose = world.motion(passenger).unwrap();
        assert!(
            pose.position.distance_to(start + velocity * time) < 0.002,
            "{kind:?}, compound={compound}, substeps={substeps}, speed={speed}, tick={tick}: {pose:?}"
        );
        assert!(world.motion(platform).unwrap().position.distance_to(target) < 0.0001);
    }
}

#[test]
fn ccd_still_stops_at_a_moving_kinematic_wall() {
    for kind in [BodyKind::KinematicPosition, BodyKind::KinematicVelocity] {
        for substeps in [1, 4] {
            let mut world = PhysicsWorld::new(PhysicsWorldConfig {
                max_ccd_substeps: substeps,
                ..Default::default()
            });
            let (_, wall, wall_collider) = ball_ids(3);
            assert!(world.insert_body(
                wall,
                BodySpec {
                    kind,
                    linear_velocity: Vec2::new(24.0, 0.0),
                    ..Default::default()
                },
                &[ColliderSpec::cuboid(wall_collider, 0.2, 20.0)]
            ));
            let (_, ball, ball_collider) = ball_ids(1);
            assert!(world.insert_body(
                ball,
                BodySpec {
                    position: Vec2::new(-1.0, 0.0),
                    linear_velocity: Vec2::new(100.0, 0.0),
                    ccd_enabled: true,
                    ..Default::default()
                },
                &[ColliderSpec::ball(ball_collider, 0.15)]
            ));
            let mut impacted = false;
            for tick in 1..=30 {
                let target = Vec2::new(24.0 * (tick as f32 / 60.0), 0.0);
                if kind == BodyKind::KinematicPosition {
                    world.set_next_kinematic_pose(wall, target, 0.0);
                }
                world.step(1.0 / 60.0);
                impacted |= world
                    .contact_events()
                    .iter()
                    .any(|event| event.impulse_magnitude > 0.0);
                assert!(world.motion(wall).unwrap().position.distance_to(target) < 0.0001);
                let motion = world.motion(ball).unwrap();
                // Allow transient penetration before the next contact solve.
                assert!(
                    motion.position.x < target.x - 0.30,
                    "{kind:?}, substeps={substeps}, tick={tick}: {motion:?}"
                );
            }
            assert!(impacted, "report the real impact while the wall moves");
            assert!((world.motion(ball).unwrap().position.x - 11.65).abs() < 0.01);
            assert!((world.motion(ball).unwrap().linear_velocity.x - 24.0).abs() < 0.01);
        }
    }
}

#[test]
fn ccd_substeps_keep_prescribed_kinematic_motion_uniform() {
    prescribed_motion_substeps(0.0, Vec2::ZERO);
    prescribed_motion_substeps(0.04, Vec2::new(1.5, 0.2));
}

fn prescribed_motion_substeps(turn: f32, offset: Vec2) {
    let mut world = PhysicsWorld::new(PhysicsWorldConfig {
        gravity: Vec2::ZERO,
        max_ccd_substeps: 4,
        ..Default::default()
    });
    let (_, platform, platform_collider) = ball_ids(3);
    assert!(world.insert_body(
        platform,
        BodySpec {
            kind: BodyKind::KinematicPosition,
            position: Vec2::new(0.0, -4.0),
            ..Default::default()
        },
        &[ColliderSpec {
            local_position: offset,
            ..ColliderSpec::cuboid(platform_collider, 3.0, 0.2)
        }]
    ));
    let (_, ball, ball_collider) = ball_ids(1);
    assert!(world.insert_body(
        ball,
        BodySpec {
            position: Vec2::new(-1.0, 0.0),
            linear_velocity: Vec2::new(100.0, 0.0),
            ccd_enabled: true,
            ..Default::default()
        },
        &[ColliderSpec {
            restitution: 1.0,
            ..ColliderSpec::ball(ball_collider, 0.25)
        }]
    ));
    let (_, obstacle, obstacle_collider) = ball_ids(2);
    assert!(world.insert_body(
        obstacle,
        BodySpec {
            kind: BodyKind::Fixed,
            ..Default::default()
        },
        &[ColliderSpec {
            restitution: 1.0,
            ..ColliderSpec::ball(obstacle_collider, 0.25)
        }]
    ));
    world.refresh_mass_properties(platform);
    let mut subdivided = false;
    for tick in 0..4 {
        let target = Vec2::new((tick + 1) as f32 * 0.4, -4.0);
        let angle = (tick + 1) as f32 * turn;
        let expected_velocity = (target + offset.rotate_radians(angle)
            - world.center_of_mass(platform).unwrap())
            * 60.0;
        world.set_next_kinematic_pose(platform, target, angle);
        let mut restored =
            PhysicsWorld::from_snapshot_bytes(&world.snapshot_bytes().unwrap()).unwrap();
        world.step(1.0 / 60.0);
        restored.step(1.0 / 60.0);
        assert_eq!(world.motion(platform), restored.motion(platform));
        assert_eq!(
            world.raw.bodies[world.body_handle(platform).unwrap()].body_type(),
            RigidBodyType::KinematicPositionBased
        );
        let substeps = world.raw.physics_pipeline.counters.ccd.num_substeps;
        subdivided |= substeps > 1;
        let motion = world.motion(platform).unwrap();
        assert!(motion.position.distance_to(target) < 0.00001);
        assert!((motion.angle - angle).abs() < 0.00001);
        assert!(
            (motion.angular_velocity - turn * 60.0).abs() < 0.00001,
            "spin {} expected {}",
            motion.angular_velocity,
            turn * 60.0
        );
        assert!(
            motion.linear_velocity.distance_to(expected_velocity) < 0.001,
            "tick {tick}, CCD substeps {substeps}: {motion:?}"
        );
    }
    assert!(subdivided, "exercise a resolving CCD subdivision");
}

fn child(x: f32) -> CompoundChild {
    CompoundChild {
        shape: ColliderShape::Cuboid {
            half_width: 0.25,
            half_height: 0.1,
        },
        position: Vec2::new(x, 0.0),
        angle: 0.0,
    }
}

#[test]
fn compound_reports_each_child_impact_and_restores_contacts() {
    let mut results = Vec::new();
    for compound in [false, true] {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: Vec2::ZERO,
            ..Default::default()
        });
        let (entity, body, collider) = ball_ids(1);
        let children = vec![child(-0.3), child(0.3)];
        let colliders = if compound {
            vec![ColliderSpec {
                shape: ColliderShape::Compound { children },
                ..ColliderSpec::ball(collider, 1.0)
            }]
        } else {
            children
                .into_iter()
                .enumerate()
                .map(|(i, c)| ColliderSpec {
                    shape: c.shape,
                    local_position: c.position,
                    ..ColliderSpec::ball(ColliderId::new(entity, BALL_COLLIDER, i as u16), 1.0)
                })
                .collect()
        };
        assert!(world.insert_body(
            body,
            BodySpec {
                kind: BodyKind::Fixed,
                ..Default::default()
            },
            &colliders
        ));
        let (_, ball, ball_collider) = ball_ids(2);
        assert!(world.insert_body(
            ball,
            BodySpec {
                position: Vec2::new(0.0, 0.55),
                linear_velocity: Vec2::new(0.0, -3.0),
                ..Default::default()
            },
            &[ColliderSpec::ball(ball_collider, 0.5)]
        ));
        let mut restored =
            PhysicsWorld::from_snapshot_bytes(&world.snapshot_bytes().unwrap()).unwrap();
        world.step(1.0 / 60.0);
        restored.step(1.0 / 60.0);
        assert_eq!(world.motion(ball), restored.motion(ball));
        assert_eq!(world.contact_events(), restored.contact_events());
        let events = world.contact_events();
        assert_eq!(
            events.len(),
            2,
            "two child hits must survive event deduplication"
        );
        for (i, event) in events.iter().enumerate() {
            assert_eq!(event.collider_a.entity, entity);
            assert_eq!(event.subshape_a, compound.then_some(i as u32));
            assert_eq!(event.subshape_b, None);
            assert!(event.impulse_magnitude > 0.0);
            assert!(event.local_contact_a.unwrap().position.y > 0.09);
            assert!(world.collider_handle(event.collider_a).is_some());
        }
        assert_eq!(world.surface_contacts(ball_collider).count(), 2);
        results.push(events.iter().map(|e| e.impulse_magnitude).sum::<f32>());
    }
    assert!((results[0] - results[1]).abs() < 0.0001);
}

#[test]
fn compound_ccd_keeps_the_child_hit_after_separation() {
    let mut impact_ticks = Vec::new();
    for compound in [false, true] {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: Vec2::ZERO,
            max_ccd_substeps: 4,
            ..Default::default()
        });
        let (_, ground, collider) = ball_ids(1);
        let shape = if compound {
            ColliderShape::Compound {
                children: vec![child(0.0), child(10.0)],
            }
        } else {
            child(0.0).shape
        };
        assert!(world.insert_body(
            ground,
            BodySpec {
                kind: BodyKind::Fixed,
                ..Default::default()
            },
            &[ColliderSpec {
                restitution: 1.0,
                shape,
                ..ColliderSpec::ball(collider, 1.0)
            }]
        ));
        let (_, ball, ball_collider) = ball_ids(2);
        assert!(world.insert_body(
            ball,
            BodySpec {
                position: Vec2::new(0.0, 1.0),
                linear_velocity: Vec2::new(0.0, -200.0),
                ccd_enabled: true,
                ..Default::default()
            },
            &[ColliderSpec {
                restitution: 1.0,
                ..ColliderSpec::ball(ball_collider, 0.1)
            }]
        ));
        // CCD can clamp at the end of one step and resolve at the next. Use
        // the same four-tick contract as the existing transient-impact test.
        let mut hit = None;
        for tick in 0..4 {
            let metrics = world.step(1.0 / 60.0);
            assert!(
                world.motion(ball).unwrap().position.y >= 0.19,
                "no tunneling"
            );
            if metrics.contact_pairs == 0
                && let Some(event) = world.contact_events().first().copied()
            {
                hit = Some(event);
                impact_ticks.push(tick);
                break;
            }
        }
        let event = hit.expect("retain the callback hit after separation");
        assert_eq!(event.subshape_a, compound.then_some(0));
        assert!(event.impulse_magnitude > 0.0);
        assert!(event.local_contact_a.unwrap().position.y > 0.09);
        assert!(world.motion(ball).unwrap().linear_velocity.y > 0.0);
    }
    assert_eq!(impact_ticks[0], impact_ticks[1]);
}

#[test]
fn compound_against_compound_preserves_both_child_identities() {
    let mut world = PhysicsWorld::new(PhysicsWorldConfig {
        gravity: Vec2::ZERO,
        ..Default::default()
    });
    for (id, fixed) in [(1, true), (2, false)] {
        let (_, body, collider) = ball_ids(id);
        assert!(world.insert_body(
            body,
            BodySpec {
                kind: if fixed {
                    BodyKind::Fixed
                } else {
                    BodyKind::Dynamic
                },
                position: Vec2::new(0.0, if fixed { 0.0 } else { 0.19 }),
                linear_velocity: if fixed {
                    Vec2::ZERO
                } else {
                    Vec2::new(0.0, -3.0)
                },
                ..Default::default()
            },
            &[ColliderSpec {
                shape: ColliderShape::Compound {
                    children: vec![child(-0.5), child(0.5)]
                },
                ..ColliderSpec::ball(collider, 1.0)
            }]
        ));
    }
    world.step(1.0 / 60.0);
    let keys: Vec<_> = world
        .contact_events()
        .iter()
        .map(|e| (e.subshape_a, e.subshape_b))
        .collect();
    assert_eq!(keys, vec![(Some(0), Some(0)), (Some(1), Some(1))]);
    assert!(
        world
            .contact_events()
            .iter()
            .all(|e| e.impulse_magnitude > 0.0)
    );
}

#[test]
fn invalid_compound_replacements_are_atomic() {
    let mut world = PhysicsWorld::new(PhysicsWorldConfig::default());
    let body = insert_ball(&mut world, 1, Vec2::ZERO);
    let (_, _, id) = ball_ids(1);
    let before = world.snapshot_bytes().unwrap();
    for children in [
        vec![],
        vec![CompoundChild {
            position: Vec2::new(f32::NAN, 0.0),
            ..child(0.0)
        }],
        vec![CompoundChild {
            shape: ColliderShape::Compound {
                children: vec![child(0.0)],
            },
            ..child(0.0)
        }],
        vec![CompoundChild {
            shape: ColliderShape::Polyline {
                vertices: vec![Vec2::ZERO, Vec2::X],
            },
            ..child(0.0)
        }],
    ] {
        assert!(!world.replace_colliders(
            body,
            BALL_COLLIDER,
            &[ColliderSpec {
                shape: ColliderShape::Compound { children },
                ..ColliderSpec::ball(id, 1.0)
            }]
        ));
        assert_eq!(world.snapshot_bytes().unwrap(), before);
    }
}

#[test]
fn ccd_decelerating_fast_bodies_do_not_escape_polyline_boundary() {
    let radius = 200.0_f32;
    let segments = 192usize;
    let mut ring: Vec<Vec2> = (0..segments)
        .map(|i| {
            let theta = std::f32::consts::TAU * (i as f32) / (segments as f32);
            Vec2::new(radius * libm::cosf(theta), radius * libm::sinf(theta))
        })
        .collect();
    ring.push(ring[0]);

    for substeps in [1, 4] {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: Vec2::ZERO,
            length_unit: 10.0,
            max_ccd_substeps: substeps,
            ..Default::default()
        });
        let (_, wall_body, wall_collider) = ball_ids(1);
        assert!(world.insert_body(
            wall_body,
            BodySpec {
                kind: BodyKind::Fixed,
                ..Default::default()
            },
            &[ColliderSpec {
                shape: ColliderShape::Polyline {
                    vertices: ring.clone(),
                },
                ..ColliderSpec::ball(wall_collider, 1.0)
            }]
        ));

        // 18 co-moving fast cuboids heading toward +X under strong inward
        // deceleration (exercises ComovingPartition's outlier clear-disk check),
        // plus 1 opposite-direction fast cuboid heading toward -X (outlier,
        // exercises the non-comoving skip_polyline check).
        let mut tracked = Vec::new();
        for i in 0..18u64 {
            let (_, body, collider) = ball_ids(10 + i);
            let y = (i as f32 - 8.5) * 1.2;
            assert!(world.insert_body(
                body,
                BodySpec {
                    position: Vec2::new(190.0, y),
                    linear_velocity: Vec2::ZERO,
                    ccd_enabled: true,
                    can_sleep: false,
                    ..Default::default()
                },
                &[ColliderSpec {
                    shape: ColliderShape::Cuboid {
                        half_width: 0.5,
                        half_height: 0.5,
                    },
                    ..ColliderSpec::ball(collider, 0.5)
                }]
            ));
            tracked.push((
                body,
                Vec2::new(196.7, y),
                Vec2::new(300.0, 0.0),
                Vec2::new(-6000.0, 0.0),
            ));
        }

        let (_, outlier_body, outlier_collider) = ball_ids(100);
        assert!(world.insert_body(
            outlier_body,
            BodySpec {
                position: Vec2::new(-190.0, 0.0),
                linear_velocity: Vec2::ZERO,
                ccd_enabled: true,
                can_sleep: false,
                ..Default::default()
            },
            &[ColliderSpec {
                shape: ColliderShape::Cuboid {
                    half_width: 0.5,
                    half_height: 0.5,
                },
                ..ColliderSpec::ball(outlier_collider, 0.5)
            }]
        ));
        tracked.push((
            outlier_body,
            Vec2::new(-196.7, 0.0),
            Vec2::new(-300.0, 0.0),
            Vec2::new(6000.0, 0.0),
        ));

        // First step computes collider mass properties so `apply_acceleration`
        // uses non-zero mass and establishes live broad-phase entries.
        world.step(1.0 / 60.0);
        for &(body, pos, vel, acc) in &tracked {
            assert!(world.set_pose(body, pos, 0.0, true));
            assert!(world.set_velocity(body, vel, 0.0, true));
            assert!(world.apply_acceleration(body, acc, true));
        }

        world.step(1.0 / 60.0);
        for &(body, _, _, _) in &tracked {
            let pos = world.motion(body).unwrap().position;
            assert!(
                pos.length() < radius,
                "substeps={substeps}: fast decelerating body {body:?} escaped circular boundary at {pos:?} (r={})",
                pos.length()
            );
        }
        // Verify exact motion equivalence against an unpartitioned single-body
        // reference for both a co-moving member (entity 18) and the outlier (100).
        for (probe_body, pos0, vel0, acc0) in [
            (
                ball_ids(18).1,
                Vec2::new(196.7, (8.0 - 8.5) * 1.2),
                Vec2::new(300.0, 0.0),
                Vec2::new(-6000.0, 0.0),
            ),
            (
                outlier_body,
                Vec2::new(-196.7, 0.0),
                Vec2::new(-300.0, 0.0),
                Vec2::new(6000.0, 0.0),
            ),
        ] {
            let mut single = PhysicsWorld::new(PhysicsWorldConfig {
                gravity: Vec2::ZERO,
                length_unit: 10.0,
                max_ccd_substeps: substeps,
                ..Default::default()
            });
            assert!(single.insert_body(
                wall_body,
                BodySpec {
                    kind: BodyKind::Fixed,
                    ..Default::default()
                },
                &[ColliderSpec {
                    shape: ColliderShape::Polyline {
                        vertices: ring.clone(),
                    },
                    ..ColliderSpec::ball(wall_collider, 1.0)
                }]
            ));
            let (_, sb, sc) = ball_ids(probe_body.entity.value());
            assert!(single.insert_body(
                sb,
                BodySpec {
                    position: Vec2::new(pos0.x.signum() * 190.0, pos0.y),
                    linear_velocity: Vec2::ZERO,
                    ccd_enabled: true,
                    can_sleep: false,
                    ..Default::default()
                },
                &[ColliderSpec {
                    shape: ColliderShape::Cuboid {
                        half_width: 0.5,
                        half_height: 0.5,
                    },
                    ..ColliderSpec::ball(sc, 0.5)
                }]
            ));
            single.step(1.0 / 60.0);
            assert!(single.set_pose(sb, pos0, 0.0, true));
            assert!(single.set_velocity(sb, vel0, 0.0, true));
            assert!(single.apply_acceleration(sb, acc0, true));
            single.step(1.0 / 60.0);
            assert_eq!(
                world.motion(probe_body),
                single.motion(sb),
                "substeps={substeps}: partitioned motion differed from unpartitioned reference for {probe_body:?}"
            );
        }
    }
}

#[test]
fn custom_query_dispatcher_is_not_bypassed_by_narrow_phase_fast_paths() {
    use rapier2d::parry::{
        math::{Pose, Real, Vector},
        query::{
            ClosestPoints, Contact, ContactManifold, ContactManifoldsWorkspace,
            NonlinearRigidMotion, PersistentQueryDispatcher, QueryDispatcher, ShapeCastHit,
            ShapeCastOptions, Unsupported, details::NormalConstraints,
        },
        shape::Shape,
    };
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    #[derive(Clone)]
    struct RejectAllDispatcher {
        contact_manifold_calls: Arc<AtomicUsize>,
    }

    impl QueryDispatcher for RejectAllDispatcher {
        fn intersection_test(
            &self,
            _: &Pose,
            _: &dyn Shape,
            _: &dyn Shape,
        ) -> Result<bool, Unsupported> {
            Ok(false)
        }
        fn distance(&self, _: &Pose, _: &dyn Shape, _: &dyn Shape) -> Result<Real, Unsupported> {
            Ok(Real::MAX)
        }
        fn contact(
            &self,
            _: &Pose,
            _: &dyn Shape,
            _: &dyn Shape,
            _: Real,
        ) -> Result<Option<Contact>, Unsupported> {
            Ok(None)
        }
        fn closest_points(
            &self,
            _: &Pose,
            _: &dyn Shape,
            _: &dyn Shape,
            _: Real,
        ) -> Result<ClosestPoints, Unsupported> {
            Ok(ClosestPoints::Disjoint)
        }
        fn cast_shapes(
            &self,
            _: &Pose,
            _: Vector,
            _: &dyn Shape,
            _: &dyn Shape,
            _: ShapeCastOptions,
        ) -> Result<Option<ShapeCastHit>, Unsupported> {
            Ok(None)
        }
        fn cast_shapes_nonlinear(
            &self,
            _: &NonlinearRigidMotion,
            _: &dyn Shape,
            _: &NonlinearRigidMotion,
            _: &dyn Shape,
            _: Real,
            _: Real,
            _: bool,
        ) -> Result<Option<ShapeCastHit>, Unsupported> {
            Ok(None)
        }
    }

    impl<ManifoldData: Default + Clone, ContactData: Default + Copy>
        PersistentQueryDispatcher<ManifoldData, ContactData> for RejectAllDispatcher
    {
        fn contact_manifolds(
            &self,
            _: &Pose,
            _: &dyn Shape,
            _: &dyn Shape,
            _: Real,
            manifolds: &mut Vec<ContactManifold<ManifoldData, ContactData>>,
            workspace: &mut Option<ContactManifoldsWorkspace>,
        ) -> Result<(), Unsupported> {
            self.contact_manifold_calls.fetch_add(1, Ordering::Relaxed);
            manifolds.clear();
            *workspace = None;
            Ok(())
        }
        fn contact_manifold_convex_convex(
            &self,
            _: &Pose,
            _: &dyn Shape,
            _: &dyn Shape,
            _: Option<&dyn NormalConstraints>,
            _: Option<&dyn NormalConstraints>,
            _: Real,
            manifold: &mut ContactManifold<ManifoldData, ContactData>,
        ) -> Result<(), Unsupported> {
            self.contact_manifold_calls.fetch_add(1, Ordering::Relaxed);
            manifold.clear();
            Ok(())
        }
    }

    let mut world = PhysicsWorld::new(PhysicsWorldConfig {
        gravity: Vec2::ZERO,
        ..Default::default()
    });
    let calls = Arc::new(AtomicUsize::new(0));
    world
        .raw
        .narrow_phase
        .set_query_dispatcher(RejectAllDispatcher {
            contact_manifold_calls: Arc::clone(&calls),
        });

    let poly_shape = ColliderShape::ConvexPolygon {
        vertices: vec![
            Vec2::new(-1.0, -1.0),
            Vec2::new(1.0, -1.0),
            Vec2::new(1.0, 1.0),
            Vec2::new(-1.0, 1.0),
        ],
    };
    let compound_shape = ColliderShape::Compound {
        children: vec![CompoundChild {
            shape: poly_shape.clone(),
            position: Vec2::ZERO,
            angle: 0.0,
        }],
    };
    let polyline_shape = ColliderShape::Polyline {
        vertices: vec![
            Vec2::new(-10.0, -10.0),
            Vec2::new(10.0, -10.0),
            Vec2::new(10.0, 10.0),
            Vec2::new(-10.0, 10.0),
            Vec2::new(-10.0, -10.0),
        ],
    };

    // Overlapping pairs covering (Ball, Ball), (ConvexPolygon, Ball),
    // (Compound, Ball), (Compound, Compound), and (Polyline, Ball).
    let pairs: [(u64, Vec2, ColliderShape, ColliderShape); 5] = [
        (
            10,
            Vec2::new(0.0, 0.0),
            ColliderShape::Ball { radius: 0.5 },
            ColliderShape::Ball { radius: 0.5 },
        ),
        (
            20,
            Vec2::new(50.0, 0.0),
            poly_shape.clone(),
            ColliderShape::Ball { radius: 0.5 },
        ),
        (
            30,
            Vec2::new(100.0, 0.0),
            compound_shape.clone(),
            ColliderShape::Ball { radius: 0.5 },
        ),
        (
            40,
            Vec2::new(150.0, 0.0),
            compound_shape.clone(),
            compound_shape,
        ),
        (
            50,
            Vec2::new(200.0, 0.0),
            polyline_shape,
            ColliderShape::Ball { radius: 0.5 },
        ),
    ];
    for (base_id, center, shape_a, shape_b) in pairs {
        let (_, body_a, col_a) = ball_ids(base_id);
        let (_, body_b, col_b) = ball_ids(base_id + 1);
        assert!(world.insert_body(
            body_a,
            BodySpec {
                kind: BodyKind::Fixed,
                position: center,
                ..Default::default()
            },
            &[ColliderSpec {
                shape: shape_a,
                ..ColliderSpec::ball(col_a, 0.5)
            }]
        ));
        assert!(world.insert_body(
            body_b,
            BodySpec {
                kind: BodyKind::Dynamic,
                position: center + Vec2::new(0.25, 0.0),
                linear_velocity: Vec2::new(-5.0, 0.0),
                ..Default::default()
            },
            &[ColliderSpec {
                shape: shape_b,
                ..ColliderSpec::ball(col_b, 0.5)
            }]
        ));
    }

    world.step(1.0 / 60.0);
    assert!(
        world.contact_events().is_empty(),
        "RejectAllDispatcher must suppress all contacts, got {:?}",
        world.contact_events()
    );
    assert!(
        calls.load(Ordering::Relaxed) >= 5,
        "custom dispatcher must be invoked for every overlapping pair, got {} calls",
        calls.load(Ordering::Relaxed)
    );
}

#[test]
fn ccd_moving_dynamic_polyline_blocks_balls_at_and_above_partition_threshold() {
    for substeps in [1, 4] {
        let mut results = Vec::new();
        for ball_count in [1usize, 15, 16, 18] {
            let mut world = PhysicsWorld::new(PhysicsWorldConfig {
                gravity: Vec2::ZERO,
                max_ccd_substeps: substeps,
                ..Default::default()
            });
            let (_, box_body, box_col) = ball_ids(1);
            // Dynamic non-CCD square polyline moving left at 180 m/s: its right
            // edge moves from x=10 to x=7 over 1/60 s.
            let polyline = ColliderShape::Polyline {
                vertices: vec![
                    Vec2::new(-10.0, -10.0),
                    Vec2::new(10.0, -10.0),
                    Vec2::new(10.0, 10.0),
                    Vec2::new(-10.0, 10.0),
                    Vec2::new(-10.0, -10.0),
                ],
            };
            assert!(world.insert_body(
                box_body,
                BodySpec {
                    kind: BodyKind::Dynamic,
                    position: Vec2::ZERO,
                    linear_velocity: Vec2::new(-180.0, 0.0),
                    ccd_enabled: false,
                    ..Default::default()
                },
                &[ColliderSpec {
                    shape: polyline,
                    ..ColliderSpec::ball(box_col, 0.1)
                }],
            ));
            let mut probe_body = None;
            for i in 0..ball_count {
                let (_, b, c) = ball_ids(100 + i as u64);
                let y = if i == 0 { 0.0 } else { (i as f32 - 8.0) * 0.4 };
                if i == 0 {
                    probe_body = Some(b);
                }
                assert!(world.insert_body(
                    b,
                    BodySpec {
                        kind: BodyKind::Dynamic,
                        position: Vec2::new(6.0, y),
                        linear_velocity: Vec2::new(120.0, 0.0),
                        ccd_enabled: true,
                        ..Default::default()
                    },
                    &[ColliderSpec::ball(c, 0.1)],
                ));
            }
            world.step(1.0 / 60.0);
            let final_x = world.motion(probe_body.unwrap()).unwrap().position.x;
            assert!(
                final_x < 7.0,
                "ball tunneled past moving polyline edge at x=7 (substeps={substeps}, count={ball_count}, x={final_x})"
            );
            results.push((ball_count, final_x));
        }
        // Threshold transition 15 -> 16 must not alter collision behavior.
        assert!(
            (results[1].1 - results[2].1).abs() < 1.0e-3,
            "15 vs 16 CCD balls diverged: {results:?}"
        );
    }
}

#[test]
fn contact_events_survive_solver_group_exclusion_and_match_clone() {
    let mut world = PhysicsWorld::new(PhysicsWorldConfig {
        gravity: Vec2::new(0.0, -20.0),
        ..Default::default()
    });
    let (_, floor_body, floor_col) = ball_ids(1);
    assert!(world.insert_body(
        floor_body,
        BodySpec {
            kind: BodyKind::Fixed,
            position: Vec2::new(0.0, -0.5),
            ..Default::default()
        },
        &[ColliderSpec {
            shape: ColliderShape::Cuboid {
                half_width: 10.0,
                half_height: 0.5,
            },
            ..ColliderSpec::ball(floor_col, 0.5)
        }],
    ));
    let (_, ball_body, ball_col) = ball_ids(2);
    assert!(world.insert_body(
        ball_body,
        BodySpec {
            kind: BodyKind::Dynamic,
            position: Vec2::new(0.0, 0.5),
            ..Default::default()
        },
        &[ColliderSpec::ball(ball_col, 0.5)],
    ));

    world.step(1.0 / 60.0);
    assert_eq!(world.contact_events().len(), 1);
    assert!(world.contact_events()[0].impulse_magnitude > 0.0);

    let changed = world.replace_solver_groups(CollisionGroups::ALL, CollisionGroups::NONE);
    assert_eq!(changed, 2);

    for step in 1..=3 {
        world.step(1.0 / 60.0);
        let cloned = world.clone();
        assert_eq!(
            world.contact_events().len(),
            1,
            "step {step}: persistent contact excluded by solver groups must still report an event"
        );
        assert_eq!(
            world.contact_events(),
            cloned.contact_events(),
            "step {step}: live and cloned worlds must report identical contact events"
        );
    }
}

#[test]
fn tank_route_query_detects_tiny_overlaps_at_large_world_coordinates() {
    let check_obstacle = |label: &str, pos: Vec2, shape: ColliderShape| {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: Vec2::ZERO,
            ..Default::default()
        });
        let (_, body, col) = ball_ids(1);
        assert!(world.insert_body(
            body,
            BodySpec {
                kind: BodyKind::Fixed,
                position: pos,
                ..Default::default()
            },
            &[ColliderSpec {
                shape,
                ..ColliderSpec::ball(col, 0.5)
            }],
        ));
        let clear_options = RayCastOptions {
            max_distance: 0.0,
            collision_groups: CollisionGroups::NONE,
            ..Default::default()
        };
        let mut budget = 1024;
        let res = world
            .tank_route_query(
                Vec2::new(2200.0, 0.0),
                -Vec2::Y,
                clear_options,
                Vec2::new(2200.0, 0.0),
                std::f32::consts::FRAC_PI_2,
                1.2,
                0.4,
                CollisionGroups::ALL,
                &mut budget,
            )
            .unwrap();
        assert!(
            !res.1,
            "tiny {label} overlap at x=2200 must not be pruned as clear"
        );
    };

    check_obstacle(
        "cuboid",
        Vec2::new(2200.0_f32 + 1.8501, 0.0),
        ColliderShape::Cuboid {
            half_width: 0.25011,
            half_height: 1.0,
        },
    );
    check_obstacle(
        "ball",
        Vec2::new(2200.0_f32 - 1.8501, 0.0),
        ColliderShape::Ball { radius: 0.25011 },
    );

    // Compound root AABB must also apply coordinate-aware padding and preserve
    // child budget metering when a barely overlapping child sits at x=2200.
    let mut compound_world = PhysicsWorld::new(PhysicsWorldConfig {
        gravity: Vec2::ZERO,
        ..Default::default()
    });
    let (_, cbody, ccol) = ball_ids(3);
    assert!(
        compound_world.insert_body(
            cbody,
            BodySpec {
                kind: BodyKind::Fixed,
                position: Vec2::new(2200.0_f32 + 1.8501, 0.0),
                ..Default::default()
            },
            &[ColliderSpec {
                shape: ColliderShape::Compound {
                    children: [0.0_f32, 3.0]
                        .map(|y| CompoundChild {
                            position: Vec2::new(0.0, y),
                            angle: 0.0,
                            shape: ColliderShape::Cuboid {
                                half_width: 0.25011,
                                half_height: 1.0,
                            },
                        })
                        .to_vec(),
                },
                ..ColliderSpec::ball(ccol, 0.5)
            }],
        )
    );
    let query_compound = |budget: &mut usize| {
        compound_world.tank_route_query(
            Vec2::new(2200.0, 0.0),
            -Vec2::Y,
            RayCastOptions {
                max_distance: 0.0,
                collision_groups: CollisionGroups::NONE,
                ..Default::default()
            },
            Vec2::new(2200.0, 0.0),
            std::f32::consts::FRAC_PI_2,
            1.2,
            0.4,
            CollisionGroups::ALL,
            budget,
        )
    };
    let mut enough = 3;
    assert_eq!(query_compound(&mut enough), Ok((None, false)));
    assert_eq!(enough, 0);
    let mut short = 1;
    assert_eq!(query_compound(&mut short), Err(()));
    assert_eq!(short, 0);
}

#[test]
fn contact_event_ccd_dedup_is_deterministic_across_collider_roles() {
    let run = |extra_role: u32| {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: Vec2::new(0.0, -18.0),
            max_ccd_substeps: 2,
            ..Default::default()
        });
        let body = |i| BodyId::new(PhysicsId::new(i), BodyRole::PRIMARY);
        let col = |i| {
            ColliderId::new(
                PhysicsId::new(i),
                ColliderRole::new(if i == 16 { extra_role } else { 0 }),
                0,
            )
        };
        let mut floor = ColliderSpec::cuboid(col(0), 256.0, 0.5);
        floor.friction = 0.0;
        assert!(world.insert_body(
            body(0),
            BodySpec {
                kind: BodyKind::Fixed,
                ..Default::default()
            },
            &[floor],
        ));
        for i in 1..=16u64 {
            let mut ball = ColliderSpec::ball(col(i), 0.5);
            ball.friction = 0.0;
            assert!(world.insert_body(
                body(i),
                BodySpec {
                    kind: BodyKind::Dynamic,
                    position: Vec2::new(2.0 * i as f32, 1.0),
                    linear_velocity: Vec2::new(12.0, 0.0),
                    lock_rotation: true,
                    can_sleep: false,
                    ..Default::default()
                },
                &[ball],
            ));
        }
        // Unrelated fast CCD projectile forces two real CCD substeps so every
        // sliding ball produces equal-impulse duplicate contacts across substeps.
        assert!(world.insert_body(
            body(17),
            BodySpec {
                kind: BodyKind::Dynamic,
                position: Vec2::new(-10.0, 4.5),
                linear_velocity: Vec2::new(0.0, -300.0),
                ccd_enabled: true,
                gravity_scale: 0.0,
                can_sleep: false,
                ..Default::default()
            },
            &[ColliderSpec::ball(col(17), 0.5)],
        ));
        world.step(1.0 / 120.0);
        let metrics = world.step(1.0 / 60.0);
        assert_eq!(metrics.ccd_substeps, 2);
        world
            .contact_events()
            .iter()
            .find(|e| e.collider_b.entity == PhysicsId::new(11))
            .copied()
            .expect("probe ball 11 must have a contact event")
    };

    let packed = run(0);
    let fallback = run(65_536);
    assert_eq!(packed.impulse_magnitude, fallback.impulse_magnitude);
    assert_eq!(packed.point, fallback.point);
    assert_eq!(packed, fallback);
}

#[test]
fn narrow_phase_polyline_clear_disk_preserves_leaf_aabb_pfm_warmstart() {
    use rapier2d::parry::query::DefaultQueryDispatcher;

    // A convex polygon flying toward a diagonal segment of a circular polyline
    // overlaps that segment's BVH leaf AABB several meters before reaching the
    // segment itself, seeding Parry's PFM `local_n1` warm-start. The fast 2D
    // clear-disk shortcut must not skip that leaf AABB overlap.
    let radius = 1_200.0_f32;
    let segments = 192usize;
    let ring: Vec<Vec2> = (0..=segments)
        .map(|i| {
            let a = std::f32::consts::TAU * i as f32 / segments as f32;
            Vec2::new(libm::cosf(a) * radius, libm::sinf(a) * radius)
        })
        .collect();
    let ship_hull = vec![
        Vec2::new(5.5, 0.0),
        Vec2::new(-3.8, 3.6),
        Vec2::new(-4.4, -3.6),
    ];

    let build = |use_fast_2d: bool| {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: Vec2::ZERO,
            ..Default::default()
        });
        if !use_fast_2d {
            world
                .raw
                .narrow_phase
                .set_query_dispatcher(DefaultQueryDispatcher);
        }
        let boundary_entity = PhysicsId::new(1);
        assert!(world.insert_body(
            BodyId::new(boundary_entity, BodyRole::PRIMARY),
            BodySpec {
                kind: BodyKind::Fixed,
                position: Vec2::new(radius, radius),
                ..Default::default()
            },
            &[ColliderSpec::polyline(
                ColliderId::new(boundary_entity, ColliderRole::PRIMARY, 0),
                ring.clone(),
            )],
        ));
        let ship_entity = PhysicsId::new(2);
        let ship_body = BodyId::new(ship_entity, BodyRole::PRIMARY);
        let mut hull = ColliderSpec::convex_polygon(
            ColliderId::new(ship_entity, ColliderRole::PRIMARY, 0),
            ship_hull.clone(),
        );
        hull.restitution = 0.6;
        assert!(world.insert_body(
            ship_body,
            BodySpec {
                kind: BodyKind::Dynamic,
                position: Vec2::new(1769.0, 166.0),
                angle: 1.08,
                linear_velocity: Vec2::new(35.0, -90.0),
                angular_velocity: -0.9,
                can_sleep: false,
                ..Default::default()
            },
            &[hull],
        ));
        (world, ship_body)
    };

    let (mut fast, fast_body) = build(true);
    let (mut reference, ref_body) = build(false);

    let mut saw_empty_warmstart = false;
    let mut saw_impact = false;
    for _ in 0..45 {
        fast.step(1.0 / 60.0);
        reference.step(1.0 / 60.0);
        let fast_pair = fast.raw.contact_pairs().next();
        let ref_pair = reference.raw.contact_pairs().next();
        assert_eq!(
            fast_pair.map(|p| p.manifolds.len()),
            ref_pair.map(|p| p.manifolds.len()),
        );
        if let (Some(fp), Some(rp)) = (fast_pair, ref_pair) {
            for (fm, rm) in fp.manifolds.iter().zip(rp.manifolds.iter()) {
                assert_eq!(fm.subshape1, rm.subshape1);
                assert_eq!(fm.subshape2, rm.subshape2);
                assert_eq!(fm.points.len(), rm.points.len());
                assert_eq!(fm.local_n1.x.to_bits(), rm.local_n1.x.to_bits());
                assert_eq!(fm.local_n1.y.to_bits(), rm.local_n1.y.to_bits());
                if fm.points.is_empty() && fm.local_n1.length_squared() > 0.0 {
                    saw_empty_warmstart = true;
                }
            }
        }
        if !fast.contact_events().is_empty() {
            saw_impact = true;
        }
        let fm = fast.motion(fast_body).unwrap();
        let rm = reference.motion(ref_body).unwrap();
        assert_eq!(fm.position.x.to_bits(), rm.position.x.to_bits());
        assert_eq!(fm.position.y.to_bits(), rm.position.y.to_bits());
        assert_eq!(fm.angle.to_bits(), rm.angle.to_bits());
        assert_eq!(
            fm.linear_velocity.x.to_bits(),
            rm.linear_velocity.x.to_bits()
        );
        assert_eq!(
            fm.linear_velocity.y.to_bits(),
            rm.linear_velocity.y.to_bits()
        );
        assert_eq!(fm.angular_velocity.to_bits(), rm.angular_velocity.to_bits());
    }
    assert!(
        saw_empty_warmstart,
        "test must exercise leaf-AABB warmstart"
    );
    assert!(
        saw_impact,
        "test must exercise boundary impact after warmstart"
    );
}

#[test]
fn contact_events_fall_back_when_tiny_timestep_suppresses_rapier_callback() {
    let mut world = PhysicsWorld::new(PhysicsWorldConfig {
        gravity: Vec2::ZERO,
        ..Default::default()
    });
    let (_, floor_body, floor_col) = ball_ids(1);
    assert!(world.insert_body(
        floor_body,
        BodySpec {
            kind: BodyKind::Fixed,
            ..Default::default()
        },
        &[ColliderSpec::cuboid(floor_col, 1.0, 0.5)],
    ));
    let (_, ball_body, ball_col) = ball_ids(2);
    assert!(world.insert_body(
        ball_body,
        BodySpec {
            position: Vec2::new(0.0, 1.0),
            linear_velocity: Vec2::new(0.0, -1.0),
            can_sleep: false,
            ..Default::default()
        },
        &[ColliderSpec::ball(ball_col, 0.5)],
    ));
    // `rapier2d::utils::inv(1e-20) == 0.0`, suppressing Rapier's force callback.
    assert_eq!(world.step(1.0e-20).contact_pairs, 1);
    let cloned = world.clone();
    assert_eq!(world.contact_events().len(), 1);
    assert_eq!(world.contact_events(), cloned.contact_events());
}

#[test]
fn speculative_sliding_ball_preserves_signed_zero_warmstart_tangent_bits() {
    use rapier2d::parry::query::DefaultQueryDispatcher;

    let build = |vx: f32| {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: Vec2::ZERO,
            ..Default::default()
        });
        let (_, floor_body, floor_col) = ball_ids(1);
        assert!(world.insert_body(
            floor_body,
            BodySpec {
                kind: BodyKind::Fixed,
                position: Vec2::new(0.0, -0.5),
                ..Default::default()
            },
            &[ColliderSpec {
                shape: ColliderShape::Cuboid {
                    half_width: 10.0,
                    half_height: 0.5,
                },
                ..ColliderSpec::ball(floor_col, 0.5)
            }],
        ));
        let (_, ball_body, ball_col) = ball_ids(2);
        assert!(world.insert_body(
            ball_body,
            BodySpec {
                kind: BodyKind::Dynamic,
                position: Vec2::new(0.0, 0.5 + 0.001),
                linear_velocity: Vec2::new(vx, 0.0),
                ..Default::default()
            },
            &[ColliderSpec::ball(ball_col, 0.5)],
        ));
        world
    };

    let mut saw_neg_zero = false;
    let mut saw_pos_zero = false;
    for vx in [-1.0_f32, 1.0_f32] {
        let mut fast = build(vx);
        let mut reference = build(vx);
        reference
            .raw
            .narrow_phase
            .set_query_dispatcher(DefaultQueryDispatcher);
        fast.step(1.0 / 60.0);
        reference.step(1.0 / 60.0);

        let fast_bits: Vec<u32> = fast
            .raw
            .contact_pairs()
            .flat_map(|p| p.manifolds.iter())
            .flat_map(|m| m.points.iter())
            .map(|pt| pt.data.warmstart_tangent_impulse[0].to_bits())
            .collect();
        let ref_bits: Vec<u32> = reference
            .raw
            .contact_pairs()
            .flat_map(|p| p.manifolds.iter())
            .flat_map(|m| m.points.iter())
            .map(|pt| pt.data.warmstart_tangent_impulse[0].to_bits())
            .collect();
        assert!(!fast_bits.is_empty());
        saw_neg_zero |= fast_bits.contains(&(-0.0_f32).to_bits());
        saw_pos_zero |= fast_bits.contains(&0.0_f32.to_bits());
        assert_eq!(fast_bits, ref_bits);
        assert_eq!(
            fast.snapshot_bytes().unwrap(),
            reference.snapshot_bytes().unwrap()
        );
    }
    assert!(
        saw_neg_zero && saw_pos_zero,
        "opposite sliding directions must exercise both -0.0 and +0.0 warm-start tangent bits"
    );
}

#[test]
fn frictionless_box_two_point_tangents_preserve_signed_zero_bits() {
    let mut world = PhysicsWorld::new(PhysicsWorldConfig {
        gravity: Vec2::ZERO,
        ..Default::default()
    });
    // Insert dynamic cuboid FIRST to exercise the 2-contact `has1` branch.
    let (_, box_body, box_col) = ball_ids(1);
    let mut box_spec = ColliderSpec::cuboid(box_col, 0.5, 0.5);
    box_spec.friction = 0.0;
    assert!(world.insert_body(
        box_body,
        BodySpec {
            kind: BodyKind::Dynamic,
            position: Vec2::new(0.0, 1.0),
            linear_velocity: Vec2::new(0.0, -1.0),
            can_sleep: false,
            ..Default::default()
        },
        &[box_spec],
    ));
    let (_, floor_body, floor_col) = ball_ids(2);
    let mut floor_spec = ColliderSpec::cuboid(floor_col, 10.0, 0.5);
    floor_spec.friction = 0.0;
    assert!(world.insert_body(
        floor_body,
        BodySpec {
            kind: BodyKind::Fixed,
            ..Default::default()
        },
        &[floor_spec],
    ));
    world.step(1.0 / 60.0);

    let bits: Vec<u32> = world
        .raw
        .contact_pairs()
        .flat_map(|p| p.manifolds.iter())
        .flat_map(|m| m.points.iter())
        .map(|pt| pt.data.warmstart_tangent_impulse[0].to_bits())
        .collect();
    assert_eq!(bits, [(-0.0_f32).to_bits(); 2]);
}

#[test]
fn ccd_thickness_cache_invalidates_after_inplace_shape_mut_and_collision_pipeline() {
    use rapier2d::prelude::CollisionPipeline;

    let mut world = PhysicsWorld::new(PhysicsWorldConfig {
        gravity: Vec2::ZERO,
        max_ccd_substeps: 4,
        ..Default::default()
    });
    let (_, wall_body, wall_col) = ball_ids(1);
    assert!(world.insert_body(
        wall_body,
        BodySpec {
            kind: BodyKind::Fixed,
            ..Default::default()
        },
        &[ColliderSpec::ball(wall_col, 5.0)],
    ));
    let (_, mover_body, mover_col) = ball_ids(2);
    assert!(world.insert_body(
        mover_body,
        BodySpec {
            kind: BodyKind::Dynamic,
            position: Vec2::new(-6.0, 0.0),
            linear_velocity: Vec2::new(120.0, 0.0),
            ccd_enabled: true,
            can_sleep: false,
            ..Default::default()
        },
        &[ColliderSpec::ball(mover_col, 0.1)],
    ));
    let dt = 1.0 / 60.0;
    // Populate persistent thickness cache with wall radius 5.0: sweeping from
    // -6.0 to -4.0 overlaps the radius-5.0 wall's AABB, so `TOIEntry` queries
    // the wall's thickness (5.0) and defers to narrow-phase because the 2.0
    // step displacement is smaller than the combined thickness (5.1).
    world.step(dt);
    let warm_x = world.motion(mover_body).unwrap().position.x;
    assert!(
        (warm_x - (-4.0)).abs() < 0.05,
        "warm-up step must sweep into radius-5.0 wall and cache thickness 5.0 (x={warm_x})"
    );

    // Shrink the wall in place via `shape_mut()` (same Arc address) and let an
    // intervening `CollisionPipeline::step` consume `modified_colliders`.
    let wall_h = world.collider_handle(wall_col).unwrap();
    let ptr_before = world.raw.colliders[wall_h].shared_shape().0.as_ref() as *const _ as *const ();
    world.raw.colliders[wall_h]
        .shape_mut()
        .as_ball_mut()
        .unwrap()
        .radius = 0.2;
    let ptr_after = world.raw.colliders[wall_h].shared_shape().0.as_ref() as *const _ as *const ();
    assert_eq!(ptr_before, ptr_after, "shape_mut must mutate in place");
    let mut col_pipeline = CollisionPipeline::new();
    col_pipeline.step(
        world.raw.integration_parameters.prediction_distance(),
        &mut world.raw.islands,
        &mut world.raw.broad_phase,
        &mut world.raw.narrow_phase,
        &mut world.raw.bodies,
        &mut world.raw.colliders,
        &(),
        &(),
    );

    assert!(world.set_pose(mover_body, Vec2::new(-1.0, 0.0), 0.0, true));
    assert!(world.set_velocity(mover_body, Vec2::new(120.0, 0.0), 0.0, true));
    world.step(dt);

    let final_x = world.motion(mover_body).unwrap().position.x;
    assert!(
        final_x > -0.9 && final_x < 0.0,
        "CCD mover must advance and stop at shrunk ball instead of tunneling or stalling (x={final_x})"
    );
}

#[test]
fn ccd_thickness_cache_invalidates_across_worlds_and_overflow_compounds() {
    use rapier2d::prelude::{
        BroadPhaseBvh, CCDSolver, ColliderBuilder, ColliderSet, CollisionPipeline, Compound,
        ImpulseJointSet, IntegrationParameters, IslandManager, MultibodyJointSet, NarrowPhase,
        PhysicsPipeline, RigidBodyBuilder, RigidBodySet, SharedShape, Vector,
    };

    let mut pipeline = PhysicsPipeline::new();
    let params = IntegrationParameters {
        dt: 1.0 / 60.0,
        max_ccd_substeps: 4,
        ..Default::default()
    };

    // Keep one SharedShape alive across worlds so we can deterministically
    // reuse the exact same Arc address at arena slot 0 with a smaller radius.
    let mut wall_shape = SharedShape::ball(5.0);
    let wall_ptr_before = wall_shape.0.as_ref() as *const _ as *const ();

    // World 1 caches slot 0 at radius 5.0 by sweeping the mover into it.
    {
        let mut bodies = RigidBodySet::new();
        let mut colliders = ColliderSet::new();
        let mut bp = BroadPhaseBvh::new();
        let mut np = NarrowPhase::new();
        let mut islands = IslandManager::new();
        let mut joints = ImpulseJointSet::new();
        let mut mb = MultibodyJointSet::new();
        let mut ccd = CCDSolver::new();

        let wall = bodies.insert(RigidBodyBuilder::fixed().build());
        colliders.insert_with_parent(
            ColliderBuilder::new(wall_shape.clone()).build(),
            wall,
            &mut bodies,
        );
        let mover = bodies.insert(
            RigidBodyBuilder::dynamic()
                .translation(Vector::new(-6.0, 0.0))
                .linvel(Vector::new(120.0, 0.0))
                .ccd_enabled(true)
                .can_sleep(false)
                .build(),
        );
        colliders.insert_with_parent(ColliderBuilder::ball(0.1).build(), mover, &mut bodies);
        pipeline.step(
            Vector::ZERO,
            &params,
            &mut islands,
            &mut bp,
            &mut np,
            &mut bodies,
            &mut colliders,
            &mut joints,
            &mut mb,
            &mut ccd,
            &(),
            &(),
        );
        let warm_x = bodies[mover].translation().x;
        assert!(
            (warm_x - (-4.0)).abs() < 0.05,
            "World 1 warm-up must sweep into radius-5.0 wall and cache thickness 5.0 (x={warm_x})"
        );
    }

    // Mutate the released SharedShape in place to radius 0.2 (identical Arc
    // address, identical slot 0 / generation 0 in World 2).
    wall_shape.make_mut().as_ball_mut().unwrap().radius = 0.2;
    let wall_ptr_after = wall_shape.0.as_ref() as *const _ as *const ();
    assert_eq!(
        wall_ptr_before, wall_ptr_after,
        "cross-world fixture must reuse exact Arc address"
    );

    // World 2 reuses the same `PhysicsPipeline` with slot 0 at radius 0.2.
    // Let `CollisionPipeline::step` consume the wall's `modified_colliders`
    // before inserting the active mover so physics registers the mover in
    // `islands` while never seeing `wall` as modified.
    let mut bodies = RigidBodySet::new();
    let mut colliders = ColliderSet::new();
    let mut bp = BroadPhaseBvh::new();
    let mut np = NarrowPhase::new();
    let mut islands = IslandManager::new();
    let mut joints = ImpulseJointSet::new();
    let mut mb = MultibodyJointSet::new();
    let mut ccd = CCDSolver::new();

    let wall = bodies.insert(RigidBodyBuilder::fixed().build());
    let wall_col =
        colliders.insert_with_parent(ColliderBuilder::new(wall_shape).build(), wall, &mut bodies);
    assert_eq!(wall_col.into_raw_parts(), (0, 0));
    let mut col_pipeline = CollisionPipeline::new();
    col_pipeline.step(
        params.prediction_distance(),
        &mut islands,
        &mut bp,
        &mut np,
        &mut bodies,
        &mut colliders,
        &(),
        &(),
    );

    let mover = bodies.insert(
        RigidBodyBuilder::dynamic()
            .translation(Vector::new(-1.0, 0.0))
            .linvel(Vector::new(120.0, 0.0))
            .ccd_enabled(true)
            .can_sleep(false)
            .build(),
    );
    colliders.insert_with_parent(ColliderBuilder::ball(0.1).build(), mover, &mut bodies);
    pipeline.step(
        Vector::ZERO,
        &params,
        &mut islands,
        &mut bp,
        &mut np,
        &mut bodies,
        &mut colliders,
        &mut joints,
        &mut mb,
        &mut ccd,
        &(),
        &(),
    );
    let x_slot0 = bodies[mover].translation().x;
    assert!(
        x_slot0 > -0.9 && x_slot0 < 0.0,
        "CCD mover must advance and stop at World 2 slot-0 ball (x={x_slot0})"
    );

    // Push past the 1,024-slot fast table into `overflow_compounds`.
    for i in 0..1030 {
        colliders.insert(
            ColliderBuilder::ball(0.05)
                .translation(Vector::new(500.0 + i as f32, 500.0))
                .build(),
        );
    }
    let ov_wall = bodies.insert(
        RigidBodyBuilder::fixed()
            .translation(Vector::new(0.0, 20.0))
            .build(),
    );
    let mut ov_col = colliders.insert_with_parent(
        ColliderBuilder::compound(vec![(
            rapier2d::math::Pose::IDENTITY,
            SharedShape::ball(5.0),
        )])
        .build(),
        ov_wall,
        &mut bodies,
    );
    assert!(ov_col.into_raw_parts().0 >= 1024);
    bodies[mover].set_translation(Vector::new(-6.0, 20.0), true);
    bodies[mover].set_linvel(Vector::new(120.0, 0.0), true);
    pipeline.step(
        Vector::ZERO,
        &params,
        &mut islands,
        &mut bp,
        &mut np,
        &mut bodies,
        &mut colliders,
        &mut joints,
        &mut mb,
        &mut ccd,
        &(),
        &(),
    );
    let warm_ov_x = bodies[mover].translation().x;
    assert!(
        (warm_ov_x - (-4.0)).abs() < 0.05,
        "overflow compound warm-up must sweep into radius-5.0 wall and cache thickness 5.0 (x={warm_ov_x})"
    );
    #[cfg(feature = "ccd-diagnostics")]
    assert_eq!(
        pipeline.ccd_overflow_cache_len(),
        1,
        "overflow compound warm-up must populate the overflow thickness cache"
    );

    // Mutate the overflow compound IN PLACE via `shape_mut()` (same handle,
    // same Arc address) and consume `modified_colliders` via CollisionPipeline.
    let ov_ptr_before = colliders[ov_col].shared_shape().0.as_ref() as *const _ as *const ();
    *colliders[ov_col].shape_mut().as_compound_mut().unwrap() = Compound::new(vec![(
        rapier2d::math::Pose::IDENTITY,
        SharedShape::ball(0.2),
    )]);
    let ov_ptr_after = colliders[ov_col].shared_shape().0.as_ref() as *const _ as *const ();
    assert_eq!(
        ov_ptr_before, ov_ptr_after,
        "overflow compound shape_mut must mutate in place"
    );
    col_pipeline.step(
        params.prediction_distance(),
        &mut islands,
        &mut bp,
        &mut np,
        &mut bodies,
        &mut colliders,
        &(),
        &(),
    );
    bodies[mover].set_translation(Vector::new(-1.0, 20.0), true);
    bodies[mover].set_linvel(Vector::new(120.0, 0.0), true);
    pipeline.step(
        Vector::ZERO,
        &params,
        &mut islands,
        &mut bp,
        &mut np,
        &mut bodies,
        &mut colliders,
        &mut joints,
        &mut mb,
        &mut ccd,
        &(),
        &(),
    );
    let x_overflow = bodies[mover].translation().x;
    assert!(
        x_overflow > -0.9 && x_overflow < 0.0,
        "CCD mover must advance and stop at shrunk overflow compound (x={x_overflow})"
    );

    // Repeatedly remove and recreate the overflow compound across intervening
    // CollisionPipeline steps (which consume `removed_colliders`), verifying
    // the slot-keyed overflow cache stays bounded at 1 entry and never serves
    // stale measurements.
    let ov_slot = ov_col.into_raw_parts().0;
    for _ in 0..32 {
        colliders.remove(ov_col, &mut islands, &mut bodies, true);
        col_pipeline.step(
            params.prediction_distance(),
            &mut islands,
            &mut bp,
            &mut np,
            &mut bodies,
            &mut colliders,
            &(),
            &(),
        );
        ov_col = colliders.insert_with_parent(
            ColliderBuilder::compound(vec![(
                rapier2d::math::Pose::IDENTITY,
                SharedShape::ball(0.2),
            )])
            .build(),
            ov_wall,
            &mut bodies,
        );
        assert_eq!(ov_col.into_raw_parts().0, ov_slot);
        bodies[mover].set_translation(Vector::new(-1.0, 20.0), true);
        bodies[mover].set_linvel(Vector::new(120.0, 0.0), true);
        pipeline.step(
            Vector::ZERO,
            &params,
            &mut islands,
            &mut bp,
            &mut np,
            &mut bodies,
            &mut colliders,
            &mut joints,
            &mut mb,
            &mut ccd,
            &(),
            &(),
        );
        let x_recreated = bodies[mover].translation().x;
        assert!(
            x_recreated > -0.9 && x_recreated < 0.0,
            "recreated overflow compound must stop mover (x={x_recreated})"
        );
    }
    #[cfg(feature = "ccd-diagnostics")]
    assert_eq!(
        pipeline.ccd_overflow_cache_len(),
        1,
        "overflow thickness cache must overwrite reused arena slots rather than accumulate generations"
    );
}

#[test]
fn separating_contact_with_negative_zero_friction_preserves_signed_zero_tangent_bits() {
    let run = |friction: f32| {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: Vec2::ZERO,
            ..Default::default()
        });
        let (_, b1, c1) = ball_ids(1);
        let (_, b2, c2) = ball_ids(2);
        let mut s1 = ColliderSpec::ball(c1, 0.5);
        s1.friction = friction;
        let mut s2 = ColliderSpec::ball(c2, 0.5);
        s2.friction = friction;
        assert!(world.insert_body(
            b1,
            BodySpec {
                kind: BodyKind::Fixed,
                ..Default::default()
            },
            &[s1],
        ));
        assert!(world.insert_body(
            b2,
            BodySpec {
                kind: BodyKind::Dynamic,
                position: Vec2::new(1.0, 0.0),
                linear_velocity: Vec2::new(1.0, 1.0),
                can_sleep: false,
                ..Default::default()
            },
            &[s2],
        ));
        world.step(1.0 / 60.0);
        let bits: Vec<u32> = world
            .raw
            .contact_pairs()
            .flat_map(|p| p.manifolds.iter())
            .flat_map(|m| m.points.iter())
            .map(|pt| pt.data.warmstart_tangent_impulse[0].to_bits())
            .collect();
        assert_eq!(bits.len(), 1);
        bits[0]
    };

    // `-0.0 * +0.0 == -0.0`, whose symmetric clamp interval `[+0.0, -0.0]`
    // clamps negative candidate tangent impulses to `+0.0`, whereas `+0.0`
    // friction clamps to `-0.0`.
    assert_eq!(run(-0.0_f32), 0.0_f32.to_bits());
    assert_eq!(run(0.0_f32), (-0.0_f32).to_bits());
}

#[test]
fn overflowing_normal_impulse_with_zero_friction_panics_like_checked_clamp() {
    let mut world = PhysicsWorld::new(PhysicsWorldConfig {
        gravity: Vec2::ZERO,
        ..Default::default()
    });
    let (_, floor_b, floor_c) = ball_ids(1);
    let mut floor_spec = ColliderSpec::ball(floor_c, 0.5);
    floor_spec.friction = 0.0;
    assert!(world.insert_body(
        floor_b,
        BodySpec {
            kind: BodyKind::Fixed,
            ..Default::default()
        },
        &[floor_spec],
    ));
    let (_, ball_b, ball_c) = ball_ids(2);
    let mut ball_spec = ColliderSpec::ball(ball_c, 0.5);
    ball_spec.friction = 0.0;
    ball_spec.mass_properties = Some(ColliderMassProperties {
        center: Vec2::ZERO,
        mass: 1.0e18,
        inertia: 1.0e18,
    });
    assert!(world.insert_body(
        ball_b,
        BodySpec {
            kind: BodyKind::Dynamic,
            position: Vec2::new(0.0, 1.0),
            linear_velocity: Vec2::new(0.0, -1.0e21),
            can_sleep: false,
            ..Default::default()
        },
        &[ball_spec],
    ));

    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        world.step(1.0 / 60.0);
    }));
    let err = res.expect_err(
        "0.0 * inf friction limit must hit checked clamp panic instead of propagating NaN",
    );
    let msg = err
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| err.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("");
    assert!(
        msg.contains("min > max") || msg.contains("NaN"),
        "expected checked f32::clamp panic, got: {msg:?}"
    );
}

#[test]
fn rebuild_events_preserves_signed_zero_separation_on_weaker_impulse_ties() {
    let mk_event = |entity_a: u64, entity_b: u64, impulse: f32, sep: Option<f32>| ContactEvent {
        collider_a: ColliderId::new(PhysicsId::new(entity_a), ColliderRole::new(1), 0),
        subshape_a: None,
        collider_b: ColliderId::new(PhysicsId::new(entity_b), ColliderRole::new(1), 0),
        subshape_b: None,
        point: Some(Vec2::ZERO),
        local_contact_a: None,
        local_contact_b: None,
        normal: Vec2::X,
        impulse: Vec2::new(impulse, 0.0),
        impulse_magnitude: impulse,
        solver_contacts: 1,
        minimum_separation: sep,
    };

    // 21 events matching the insertion/quicksort threshold where compact 56B
    // keys and direct 128B ContactEvents diverge on weaker equal-impulse ties
    // (`[2.0, 1.0, 1.0]` with `[0.0001, -0.0, +0.0]` separations).
    let mut raw = Vec::new();
    for i in 0..18u64 {
        raw.push(mk_event(10 + (17 - i), 100 + i, 3.0 + i as f32, Some(0.01)));
    }
    raw.push(mk_event(1, 2, 1.0, Some(-0.0)));
    raw.push(mk_event(1, 2, 2.0, Some(0.0001)));
    raw.push(mk_event(1, 2, 1.0, Some(0.0)));

    let mut reference = raw.clone();
    reference.sort_unstable_by(|left, right| {
        (
            left.collider_a,
            left.subshape_a,
            left.collider_b,
            left.subshape_b,
        )
            .cmp(&(
                right.collider_a,
                right.subshape_a,
                right.collider_b,
                right.subshape_b,
            ))
            .then_with(|| right.impulse_magnitude.total_cmp(&left.impulse_magnitude))
    });
    reference.dedup_by(|removed, retained| {
        let same = (
            removed.collider_a,
            removed.subshape_a,
            removed.collider_b,
            removed.subshape_b,
        ) == (
            retained.collider_a,
            retained.subshape_a,
            retained.collider_b,
            retained.subshape_b,
        );
        if same {
            retained.minimum_separation = retained
                .minimum_separation
                .into_iter()
                .chain(removed.minimum_separation)
                .reduce(f32::min);
        }
        same
    });

    let mut world = PhysicsWorld::new(PhysicsWorldConfig::default());
    {
        let mut collected = world
            .contact_event_collector
            .events
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        collected.extend_from_slice(&raw);
    }
    world.rebuild_events();

    assert_eq!(world.contact_events().len(), reference.len());
    for (got, want) in world.contact_events().iter().zip(reference.iter()) {
        assert_eq!(got.collider_a, want.collider_a);
        assert_eq!(got.collider_b, want.collider_b);
        assert_eq!(
            got.impulse_magnitude.to_bits(),
            want.impulse_magnitude.to_bits()
        );
        assert_eq!(
            got.minimum_separation.map(f32::to_bits),
            want.minimum_separation.map(f32::to_bits),
            "signed-zero minimum_separation bits must match direct ContactEvent sort"
        );
    }
}

#[test]
fn collider_inline_ball_radius_invalidates_on_shape_mut_set_shape_copy_from_and_serde() {
    use rapier2d::parry::shape::SharedShape;

    let make_world = |radius: f32, use_shape_mut: bool, use_serde: bool| {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: Vec2::ZERO,
            max_ccd_substeps: 4,
            ..Default::default()
        });
        let (_, b1, c1) = ball_ids(1);
        let (_, b2, c2) = ball_ids(2);
        assert!(world.insert_body(
            b1,
            BodySpec {
                kind: BodyKind::Fixed,
                position: Vec2::ZERO,
                ..Default::default()
            },
            &[ColliderSpec::ball(
                c1,
                if use_shape_mut { 0.1 } else { radius }
            )],
        ));
        assert!(world.insert_body(
            b2,
            BodySpec {
                kind: BodyKind::Dynamic,
                position: Vec2::new(1.1, 0.0),
                linear_velocity: Vec2::new(-30.0, 0.0),
                ccd_enabled: true,
                can_sleep: false,
                ..Default::default()
            },
            &[ColliderSpec::ball(c2, 0.2)],
        ));
        if use_shape_mut {
            let h1 = world.collider_handle(c1).unwrap();
            world.raw.colliders[h1]
                .shape_mut()
                .as_ball_mut()
                .unwrap()
                .radius = radius;
        }
        if use_serde {
            world = PhysicsWorld::from_snapshot_bytes(&world.snapshot_bytes().unwrap()).unwrap();
        }
        for _ in 0..3 {
            world.step(1.0 / 60.0);
        }
        let m = world.motion(b2).unwrap();
        (
            m.position.x.to_bits(),
            m.position.y.to_bits(),
            m.linear_velocity.x.to_bits(),
            m.linear_velocity.y.to_bits(),
            world.contact_events().len(),
        )
    };

    let reference = make_world(0.5, false, false);
    assert_eq!(make_world(0.5, true, false), reference);
    assert_eq!(make_world(0.5, false, true), reference);
    assert_eq!(make_world(0.5, true, true), reference);

    // Exercise Ball -> Cuboid -> Ball via `set_shape` and `copy_from`.
    let mut world = PhysicsWorld::new(PhysicsWorldConfig::default());
    let (_, b1, c1) = ball_ids(1);
    assert!(world.insert_body(
        b1,
        BodySpec {
            kind: BodyKind::Fixed,
            ..Default::default()
        },
        &[ColliderSpec::ball(c1, 0.4)],
    ));
    let h1 = world.collider_handle(c1).unwrap();
    let cuboid = rapier2d::prelude::ColliderBuilder::cuboid(0.2, 0.8).build();
    world.raw.colliders[h1].set_shape(cuboid.shared_shape().clone());
    assert_eq!(
        world.raw.colliders[h1].compute_aabb(),
        cuboid.compute_aabb()
    );
    let big_ball = rapier2d::prelude::ColliderBuilder::ball(0.75).build();
    world.raw.colliders[h1].copy_from(&big_ball);
    assert_eq!(
        world.raw.colliders[h1].compute_aabb(),
        big_ball.compute_aabb()
    );
    world.raw.colliders[h1].set_shape(SharedShape::ball(0.3));
    assert_eq!(
        world.raw.colliders[h1].compute_aabb(),
        rapier2d::prelude::ColliderBuilder::ball(0.3)
            .build()
            .compute_aabb()
    );
}

#[test]
fn narrow_phase_active_edge_indices_stays_exact_across_mutations_and_serde() {
    let assert_active_matches_full = |world: &PhysicsWorld, exact_after_step: bool| {
        let raw_indexed: Vec<_> = world
            .raw
            .narrow_phase
            .active_contact_pairs()
            .map(|p| (p.collider1, p.collider2))
            .collect();
        let filtered_indexed: Vec<_> = world
            .raw
            .narrow_phase
            .active_contact_pairs()
            .filter(|p| p.has_any_active_contact())
            .map(|p| (p.collider1, p.collider2))
            .collect();
        let full: Vec<_> = world
            .raw
            .narrow_phase
            .contact_pairs()
            .filter(|p| p.has_any_active_contact())
            .map(|p| (p.collider1, p.collider2))
            .collect();
        assert_eq!(filtered_indexed, full);
        if exact_after_step {
            assert_eq!(raw_indexed, full);
        }
    };

    // Build >1,000 overlapping pairs to exercise the parallel narrow-phase
    // active-edge index, plus removals, separation, and serde restoration.
    let mut world = PhysicsWorld::new(PhysicsWorldConfig {
        gravity: Vec2::ZERO,
        ..Default::default()
    });
    for i in 0..55u64 {
        let (_, body, col) = ball_ids(i + 1);
        assert!(world.insert_body(
            body,
            BodySpec {
                kind: BodyKind::Dynamic,
                position: Vec2::new((i % 11) as f32 * 0.05, (i / 11) as f32 * 0.05),
                can_sleep: false,
                ..Default::default()
            },
            &[ColliderSpec::ball(col, 0.4)],
        ));
    }
    world.step(1.0 / 60.0);
    assert!(
        world.raw.narrow_phase.contact_pair_count() >= 1_000,
        "expected >= 1,000 pairs to exercise parallel active-edge path, got {}",
        world.raw.narrow_phase.contact_pair_count()
    );
    assert_active_matches_full(&world, true);

    // Removing a collider invalidates `active_edge_indices`; iteration must
    // still match the full contact graph immediately and after the next step.
    assert!(world.remove_entity(ball_ids(1).0));
    assert_active_matches_full(&world, true);
    world.step(1.0 / 60.0);
    assert_active_matches_full(&world, true);

    // Deserializing clears `active_edges_valid` and `no_active_contacts`, so
    // `active_contact_pairs` conservatively visits all non-empty manifolds
    // until the next step rebuilds the compact index.
    let mut restored = PhysicsWorld::from_snapshot_bytes(&world.snapshot_bytes().unwrap()).unwrap();
    assert_active_matches_full(&restored, false);
    restored.step(1.0 / 60.0);
    assert_active_matches_full(&restored, true);
}

#[test]
fn broad_phase_pair_bits_handles_growth_and_overflow_above_slot_limit() {
    let mut world = PhysicsWorld::new(PhysicsWorldConfig {
        gravity: Vec2::ZERO,
        ..Default::default()
    });
    // Populate > 1,030 colliders with overlapping pairs spread across
    // progressive `PairBits` power-of-two capacities (<64, 64..256, 256..1024),
    // the exact `(1023, 1024)` slot-limit boundary, and `(1025, 1026)` overflow.
    let pairs: &[(u64, u64, f32)] = &[
        (0, 1, 100.0),
        (60, 61, 200.0),
        (250, 251, 300.0),
        (1023, 1024, 400.0),
        (1025, 1026, 500.0),
    ];
    let mut placed = std::collections::HashMap::new();
    for &(a, b, base_x) in pairs {
        placed.insert(a, base_x);
        placed.insert(b, base_x + 0.15);
    }

    for slot in 0..1030u64 {
        let (_, body, col) = ball_ids(slot + 1);
        let x = placed
            .get(&slot)
            .copied()
            .unwrap_or(10_000.0 + (slot as f32) * 5.0);
        assert!(world.insert_body(
            body,
            BodySpec {
                kind: BodyKind::Dynamic,
                position: Vec2::new(x, 0.0),
                can_sleep: false,
                ..Default::default()
            },
            &[ColliderSpec::ball(col, 0.25)],
        ));
        // Step incrementally at capacity boundaries so `PairBits` grows across
        // multiple allocations before hitting `SLOT_LIMIT = 1024`.
        if matches!(slot, 1 | 61 | 251) {
            world.step(1.0 / 60.0);
        }
    }
    world.step(1.0 / 60.0);

    for &(a, b, _) in pairs {
        let ha = world.collider_handle(ball_ids(a + 1).2).unwrap();
        let hb = world.collider_handle(ball_ids(b + 1).2).unwrap();
        assert_eq!(ha.into_raw_parts().0, a as u32);
        assert_eq!(hb.into_raw_parts().0, b as u32);
        assert!(
            world.raw.narrow_phase.contact_pair(ha, hb).is_some(),
            "expected overlapping pair ({a}, {b}) in narrow phase"
        );
    }
    assert_eq!(world.raw.narrow_phase.contact_pair_count(), pairs.len());

    // Separate every pair and confirm `DeletePair` clears bit-table, boundary,
    // and overflow pairs alike.
    for (idx, &(a, b, _)) in pairs.iter().enumerate() {
        assert!(world.set_pose(
            ball_ids(a + 1).1,
            Vec2::new(50_000.0 + (idx as f32) * 20.0, 0.0),
            0.0,
            true,
        ));
        assert!(world.set_pose(
            ball_ids(b + 1).1,
            Vec2::new(50_010.0 + (idx as f32) * 20.0, 0.0),
            0.0,
            true,
        ));
    }
    world.step(1.0 / 60.0);
    for &(a, b, _) in pairs {
        let ha = world.collider_handle(ball_ids(a + 1).2).unwrap();
        let hb = world.collider_handle(ball_ids(b + 1).2).unwrap();
        assert!(
            world.raw.narrow_phase.contact_pair(ha, hb).is_none(),
            "separated pair ({a}, {b}) must be removed"
        );
    }
    assert_eq!(world.raw.narrow_phase.contact_pair_count(), 0);
}

#[test]
fn ccd_predict_impacts_preserves_signed_zero_and_nan_rotation_aabb_bits() {
    use rapier2d::math::{Pose, Rotation, Vector};
    use rapier2d::prelude::{
        BroadPhaseBvh, CCDSolver, ColliderBuilder, ColliderSet, ImpulseJointSet,
        IntegrationParameters, IslandManager, MultibodyJointSet, NarrowPhase, PhysicsPipeline,
        QueryFilter, RigidBodyBuilder, RigidBodySet,
    };

    for (radius, next_pose) in [
        (0.0_f32, Pose::translation(-0.0, 0.0)),
        (
            0.25_f32,
            Pose {
                rotation: Rotation {
                    re: f32::NAN,
                    im: 0.0,
                },
                translation: Vector::ZERO,
            },
        ),
    ] {
        let mut islands = IslandManager::new();
        let mut bp = BroadPhaseBvh::new();
        let mut np = NarrowPhase::new();
        let mut bodies = RigidBodySet::new();
        let mut colliders = ColliderSet::new();
        let mut pipeline = PhysicsPipeline::new();
        let mut ccd = CCDSolver::new();
        let params = IntegrationParameters::default();

        let rb = bodies.insert(
            RigidBodyBuilder::kinematic_position_based()
                .ccd_enabled(true)
                .translation(Vector::new(2.0, 0.0)),
        );
        let co = colliders.insert_with_parent(ColliderBuilder::ball(radius), rb, &mut bodies);
        bodies[rb].set_next_kinematic_position(Pose::translation(1.0, 0.0));
        pipeline.step(
            Vector::ZERO,
            &params,
            &mut islands,
            &mut bp,
            &mut np,
            &mut bodies,
            &mut colliders,
            &mut ImpulseJointSet::new(),
            &mut MultibodyJointSet::new(),
            &mut ccd,
            &(),
            &(),
        );
        assert!(bodies[rb].is_ccd_active());

        bodies[rb].set_next_kinematic_position(next_pose);
        let mut ccd_bp = BroadPhaseBvh::new();
        ccd.predict_impacts_at_next_positions(
            &params,
            &islands,
            &bodies,
            &colliders,
            &mut ccd_bp,
            &np,
            &(),
            &(),
        );
        let qp = ccd_bp.as_query_pipeline(
            np.query_dispatcher(),
            &bodies,
            &colliders,
            QueryFilter::default(),
        );
        let actual = qp
            .bvh
            .leaf_node(co.into_raw_parts().0)
            .unwrap()
            .aabb()
            .mins
            .x;
        let composed = bodies[rb].next_position() * *colliders[co].position_wrt_parent().unwrap();
        let expected = colliders[co].compute_swept_aabb(&composed).mins.x;
        if expected.is_nan() {
            assert!(
                actual.is_nan(),
                "expected NaN swept AABB min_x for radius={radius}, got {actual:?}"
            );
        } else {
            assert_eq!(
                actual.to_bits(),
                expected.to_bits(),
                "swept AABB min_x bits must match Pose composition for radius={radius}"
            );
        }
    }
}

#[test]
fn narrow_phase_parallel_join_repeated_or_omitted_workers_preserve_unique_active_edges() {
    use rapier2d::math::Vector;
    use rapier2d::prelude::{
        BroadPhaseBvh, CCDSolver, ColliderBuilder, ColliderSet, ImpulseJointSet,
        IntegrationParameters, IslandManager, MultibodyJointSet, NarrowPhase, PhysicsPipeline,
        RigidBodyBuilder, RigidBodySet,
    };

    fn repeat_both(a: &mut (dyn FnMut() + Send), b: &mut (dyn FnMut() + Send)) {
        a();
        a();
        b();
        b();
    }
    fn omit_right(a: &mut (dyn FnMut() + Send), _b: &mut (dyn FnMut() + Send)) {
        a();
    }
    fn omit_both(_a: &mut (dyn FnMut() + Send), _b: &mut (dyn FnMut() + Send)) {}

    let run = |join_fn: Option<fn(&mut (dyn FnMut() + Send), &mut (dyn FnMut() + Send))>| {
        let mut islands = IslandManager::new();
        let mut bp = BroadPhaseBvh::new();
        let mut np = NarrowPhase::new();
        if let Some(f) = join_fn {
            np.set_parallel_join(Some(f));
        }
        let mut bodies = RigidBodySet::new();
        let mut colliders = ColliderSet::new();
        let mut joints = ImpulseJointSet::new();
        let mut mb = MultibodyJointSet::new();
        let mut pipeline = PhysicsPipeline::new();
        let mut ccd = CCDSolver::new();
        let params = IntegrationParameters::default();

        for i in 0..55u32 {
            let rb = bodies.insert(
                RigidBodyBuilder::dynamic()
                    .translation(Vector::new((i % 11) as f32 * 0.05, (i / 11) as f32 * 0.05))
                    .can_sleep(false),
            );
            colliders.insert_with_parent(ColliderBuilder::ball(0.4), rb, &mut bodies);
        }
        pipeline.step(
            Vector::ZERO,
            &params,
            &mut islands,
            &mut bp,
            &mut np,
            &mut bodies,
            &mut colliders,
            &mut joints,
            &mut mb,
            &mut ccd,
            &(),
            &(),
        );
        assert!(np.contact_pair_count() >= 1_000);
        let active: Vec<_> = np
            .active_contact_pairs()
            .map(|p| (p.collider1, p.collider2))
            .collect();
        let full: Vec<_> = np
            .contact_pairs()
            .filter(|p| p.has_any_active_contact())
            .map(|p| (p.collider1, p.collider2))
            .collect();
        assert_eq!(active, full);
        // Step a second time so `select_active_contacts` also exercises the
        // safe ascending slice split over `active_edge_indices`.
        pipeline.step(
            Vector::ZERO,
            &params,
            &mut islands,
            &mut bp,
            &mut np,
            &mut bodies,
            &mut colliders,
            &mut joints,
            &mut mb,
            &mut ccd,
            &(),
            &(),
        );
        let pos: Vec<(u32, u32)> = bodies
            .iter()
            .map(|(_, b)| (b.translation().x.to_bits(), b.translation().y.to_bits()))
            .collect();
        (active.len(), pos)
    };

    let reference = run(None);
    assert_eq!(run(Some(repeat_both)), reference);
    assert_eq!(run(Some(omit_right)), reference);
    assert_eq!(run(Some(omit_both)), reference);
}

#[test]
fn narrow_phase_caught_hook_panic_invalidates_active_edge_index_serial_and_parallel() {
    use rapier2d::math::Vector;
    use rapier2d::pipeline::{ActiveHooks, PairFilterContext, PhysicsHooks};
    use rapier2d::prelude::{
        BroadPhaseBvh, CCDSolver, ColliderBuilder, ColliderSet, ImpulseJointSet,
        IntegrationParameters, IslandManager, MultibodyJointSet, NarrowPhase, PhysicsPipeline,
        RigidBodyBuilder, RigidBodySet, SolverFlags,
    };

    struct PanicHook;
    impl PhysicsHooks for PanicHook {
        fn filter_contact_pair(&self, _context: &PairFilterContext) -> Option<SolverFlags> {
            panic!("injected filter_contact_pair panic");
        }
    }

    for (count, use_join) in [(4u32, false), (64u32, true)] {
        let mut islands = IslandManager::new();
        let mut bp = BroadPhaseBvh::new();
        let mut np = NarrowPhase::new();
        if use_join {
            np.set_parallel_join(Some(engine_core::parallel::join_dyn));
        }
        let mut bodies = RigidBodySet::new();
        let mut colliders = ColliderSet::new();
        let mut joints = ImpulseJointSet::new();
        let mut mb = MultibodyJointSet::new();
        let mut pipeline = PhysicsPipeline::new();
        let mut ccd = CCDSolver::new();
        let params = IntegrationParameters::default();

        for i in 0..count {
            let rb = bodies.insert(
                RigidBodyBuilder::dynamic()
                    .translation(Vector::new((i % 8) as f32 * 0.01, (i / 8) as f32 * 0.01))
                    .can_sleep(false),
            );
            colliders.insert_with_parent(
                ColliderBuilder::ball(0.5).active_hooks(ActiveHooks::FILTER_CONTACT_PAIRS),
                rb,
                &mut bodies,
            );
        }

        // First step establishes active contacts and sets `active_edges_valid = true`.
        pipeline.step(
            Vector::ZERO,
            &params,
            &mut islands,
            &mut bp,
            &mut np,
            &mut bodies,
            &mut colliders,
            &mut joints,
            &mut mb,
            &mut ccd,
            &(),
            &(),
        );
        let expected_pairs = (count * (count - 1) / 2) as usize;
        assert_eq!(np.contact_pair_count(), expected_pairs);
        assert_eq!(np.active_contact_pairs().count(), expected_pairs);

        // Second step panics inside `filter_contact_pair`; after catching the
        // unwind, `active_contact_pairs()` must fall back to a full scan rather
        // than returning an empty or partial cleared index.
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            pipeline.step(
                Vector::ZERO,
                &params,
                &mut islands,
                &mut bp,
                &mut np,
                &mut bodies,
                &mut colliders,
                &mut joints,
                &mut mb,
                &mut ccd,
                &PanicHook,
                &(),
            );
        }))
        .is_err();
        assert!(panicked);

        let active: Vec<_> = np
            .active_contact_pairs()
            .filter(|p| p.has_any_active_contact())
            .map(|p| (p.collider1, p.collider2))
            .collect();
        let full: Vec<_> = np
            .contact_pairs()
            .filter(|p| p.has_any_active_contact())
            .map(|p| (p.collider1, p.collider2))
            .collect();
        assert!(!full.is_empty());
        assert_eq!(active, full, "count={count}, use_join={use_join}");
    }
}
