use super::*;
use rapier2d::parry::query::DefaultQueryDispatcher;

const DT: f32 = 1.0 / 60.0;

fn candidate(world: &mut PhysicsWorld, id: u64, x: f32) -> ColliderHandle {
    let (_, body, collider) = ball_ids(id);
    assert!(world.insert_body(
        body,
        BodySpec {
            kind: BodyKind::Fixed,
            position: Vec2::new(x, 0.0),
            ..Default::default()
        },
        &[ColliderSpec::ball(collider, 0.25)]
    ));
    world.collider_handle(collider).unwrap()
}

#[test]
fn separated_balls_can_collide_at_speed_after_restoring_an_empty_pair() {
    for max_ccd_substeps in [1, 4] {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig {
            length_unit: 10.0,
            max_ccd_substeps,
            ..Default::default()
        });
        let fixed = candidate(&mut world, 1, 0.0);
        let (_, body, collider) = ball_ids(2);
        // The boxes overlap at one corner, with a gap between the circles.
        assert!(world.insert_body(
            body,
            BodySpec {
                position: Vec2::new(-0.45, 0.45),
                can_sleep: false,
                ccd_enabled: true,
                ..Default::default()
            },
            &[ColliderSpec::ball(collider, 0.25)]
        ));
        let moving = world.collider_handle(collider).unwrap();
        let mut reference = world.clone();
        reference
            .raw
            .narrow_phase
            .set_query_dispatcher(DefaultQueryDispatcher);
        world.step(DT);
        reference.step(DT);
        let pair = world.raw.narrow_phase.contact_pair(fixed, moving).unwrap();
        assert!(pair.manifolds.is_empty());
        let original = reference
            .raw
            .narrow_phase
            .contact_pair(fixed, moving)
            .unwrap();
        assert!(original.manifolds[0].points.is_empty());

        let mut restored = cloning::snapshot_clone(&world);
        for w in [&mut world, &mut restored, &mut reference] {
            assert!(w.set_velocity(body, Vec2::new(60.0, -60.0), 0.0, true));
        }
        let mut collided = false;
        for _ in 0..4 {
            for w in [&mut world, &mut restored, &mut reference] {
                w.step(DT);
            }
            cloning::assert_same(&world, &restored);
            assert_eq!(world.motion(body), reference.motion(body));
            assert_eq!(world.contact_events(), reference.contact_events());
            assert!(world.motion(body).unwrap().position.x < 0.0);
            collided |= !world.contact_events().is_empty();
        }
        assert!(collided);
    }
}

#[test]
fn repeated_pairs_after_restore_keep_their_original_order_across_the_slot_limit() {
    let mut world = PhysicsWorld::new(PhysicsWorldConfig::default());
    // Overlap three pairs, one entirely inside the table, one straddling
    // slot 1024 and one entirely above it. All other colliders stand alone.
    for id in 1..=1027 {
        let x = match id {
            2 | 1025 | 1027 => (id - 1) as f32,
            _ => id as f32,
        };
        candidate(&mut world, id, x);
    }
    world.step(DT);
    let pairs = |w: &PhysicsWorld| {
        w.raw
            .narrow_phase
            .contact_pairs()
            .map(|p| (p.collider1, p.collider2))
            .collect::<Vec<_>>()
    };
    let expected = pairs(&world);
    assert_eq!(expected.len(), 3);

    let mut restored = cloning::snapshot_clone(&world);
    let mut cloned = world.clone();
    for w in [&mut world, &mut restored, &mut cloned] {
        // Rebuild only the broad phase so it reports existing pairs again.
        // The restored narrow phase must rebuild its table before the first add.
        w.raw.broad_phase = BroadPhaseBvh::new();
        for id in 1..=1027 {
            let h = w.collider_handle(ball_ids(id).2).unwrap();
            let shape = w.raw.colliders[h].shared_shape().clone();
            w.raw.colliders[h].set_shape(shape);
        }
        w.step(DT);
        assert_eq!(pairs(w), expected);
    }
    cloning::assert_same(&world, &restored);
    cloning::assert_same(&world, &cloned);
}

#[test]
fn sensor_transfers_separation_and_slot_reuse_register_each_contact_once() {
    let mut world = PhysicsWorld::new(PhysicsWorldConfig::default());
    let a = candidate(&mut world, 1, 0.0);
    let b = candidate(&mut world, 2, 0.25);
    let c = candidate(&mut world, 3, 0.5);
    let (_, body, collider) = ball_ids(2);
    world.step(DT);
    assert_eq!(world.raw.narrow_phase.contact_pairs().count(), 3);

    // Both endpoints request the transfer of the same pair.
    for sensor in [true, false] {
        for h in [a, b] {
            world.raw.colliders[h].set_sensor(sensor);
        }
        world.step(DT);
        let phase = &world.raw.narrow_phase;
        assert_eq!(
            phase.intersection_pairs().count(),
            if sensor { 3 } else { 0 }
        );
        assert_eq!(phase.contact_pairs().count(), if sensor { 0 } else { 3 });
    }
    assert!(world.set_pose(body, Vec2::new(10.0, 0.0), 0.0, true));
    world.step(DT);
    assert_eq!(world.raw.narrow_phase.contact_pairs().count(), 1);
    assert!(world.set_pose(body, Vec2::new(0.25, 0.0), 0.0, true));
    world.step(DT);
    assert_eq!(world.raw.narrow_phase.contact_pairs().count(), 3);

    assert!(world.replace_colliders(body, collider.role, &[ColliderSpec::ball(collider, 0.25)]));
    let next = world.collider_handle(collider).unwrap();
    assert_eq!(next.into_raw_parts().0, b.into_raw_parts().0);
    assert_ne!(next, b);
    world.step(DT);
    let phase = &world.raw.narrow_phase;
    assert_eq!(phase.contact_pairs().count(), 3);
    assert!(phase.contact_pair(next, a).is_some());
    assert!(phase.contact_pair(c, next).is_some());
    assert!(phase.contact_pair(b, a).is_none());
}

#[test]
fn collect_events_false_skips_only_pairs_where_both_colliders_opt_out() {
    let mut world = PhysicsWorld::new(PhysicsWorldConfig::default());
    for (id, x, collect_events) in [(1, 0.0, false), (2, 0.3, false), (3, 0.6, true)] {
        let (_, body, collider) = ball_ids(id);
        let mut spec = ColliderSpec::ball(collider, 0.25);
        spec.collect_events = collect_events;
        assert!(world.insert_body(
            body,
            BodySpec {
                kind: BodyKind::Dynamic,
                position: Vec2::new(x, 0.0),
                can_sleep: false,
                ..Default::default()
            },
            &[spec],
        ));
    }
    world.step(DT);
    let pairs: Vec<_> = world
        .contact_events()
        .iter()
        .map(|e| {
            let a = e.collider_a.entity.0;
            let b = e.collider_b.entity.0;
            (a.min(b), a.max(b))
        })
        .collect();
    // Pair (1, 2) opted out on both sides; pair (2, 3) still emits because 3 opts in.
    assert_eq!(pairs, vec![(2, 3)]);
    // Both overlapping pairs still exist in Rapier and push bodies 1 and 2 apart.
    assert_eq!(world.raw.narrow_phase.contact_pairs().count(), 2);
    assert!(world.motion(ball_ids(1).1).unwrap().position.x < 0.0);
}
