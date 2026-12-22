use super::*;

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
