use super::*;

/// A landing ship's shapes: a convex hull, a turned cuboid and two ball feet,
/// all away from the assembly's origin.
fn ship() -> Vec<ColliderSpec> {
    let id = |part| ColliderId::new(PhysicsId::new(7), ColliderRole::PRIMARY, part);
    let hull = ColliderSpec::convex_polygon(
        id(0),
        vec![
            Vec2::new(-4.0, -2.5),
            Vec2::new(4.5, -2.0),
            Vec2::new(5.5, 0.5),
            Vec2::new(1.0, 3.5),
            Vec2::new(-3.0, 3.0),
            Vec2::new(-5.0, 0.0),
        ],
    );
    let fin = ColliderSpec {
        local_position: Vec2::new(-4.5, 2.0),
        local_angle: 0.6,
        ..ColliderSpec::cuboid(id(1), 1.5, 0.4)
    };
    let foot = |part, x| ColliderSpec {
        local_position: Vec2::new(x, -3.4),
        ..ColliderSpec::ball(id(part), 0.6)
    };
    vec![hull, fin, foot(2, -3.0), foot(3, 3.5)]
}

/// Tests the capsule against every shape, as the clearance test did before it
/// set far poses aside.
fn tested_shape_by_shape(
    colliders: &[ColliderSpec],
    half_segment: f32,
    radius: f32,
) -> impl Fn(Vec2, f32, Vec2, f32) -> bool {
    let capsule = ColliderBuilder::capsule_y(half_segment, radius).build();
    let shapes: Vec<_> = colliders
        .iter()
        .map(|c| build_collider(c, false).unwrap())
        .collect();
    move |point, angle, assembly_position, assembly_angle| {
        let pose = Pose::new(to_rapier(point), angle);
        let assembly = Pose::new(to_rapier(assembly_position), assembly_angle);
        shapes.iter().all(|shape| {
            rapier2d::parry::query::intersection_test(
                &pose,
                capsule.shape(),
                &(assembly * shape.position()),
                shape.shape(),
            ) == Ok(false)
        })
    }
}

/// A small deterministic generator of numbers in [0, 1).
struct Numbers(u64);

impl Numbers {
    fn next(&mut self) -> f32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
}

#[test]
fn far_poses_are_clear_as_testing_each_shape_says() {
    for colliders in [ship(), {
        // A polyline is not convex, so every pose is tested shape by shape.
        let mut colliders = ship();
        colliders.push(ColliderSpec {
            shape: ColliderShape::Polyline {
                vertices: vec![
                    Vec2::new(-6.0, -4.0),
                    Vec2::new(0.0, -5.0),
                    Vec2::new(6.0, -4.0),
                ],
            },
            ..ColliderSpec::ball(
                ColliderId::new(PhysicsId::new(7), ColliderRole::PRIMARY, 4),
                1.0,
            )
        });
        colliders
    }] {
        let (half_segment, radius) = (0.5, 0.32);
        let test = PhysicsWorld::capsule_assembly_clearance_test(
            &colliders,
            half_segment,
            radius,
            CollisionGroups::ALL,
        );
        let expected = tested_shape_by_shape(&colliders, half_segment, radius);
        let mut numbers = Numbers(0x5EED);
        let (mut clear, mut blocked, mut far) = (0, 0, 0);
        for _ in 0..200_000 {
            // Assemblies far from the world's origin, as on a planet's surface.
            let at = Vec2::new(
                (numbers.next() - 0.5) * 8_000.0,
                (numbers.next() - 0.5) * 8_000.0,
            );
            let turn = numbers.next() * std::f32::consts::TAU;
            let bearing = numbers.next() * std::f32::consts::TAU;
            let distance = numbers.next() * 24.0;
            let point = at + Vec2::new(libm::cosf(bearing), libm::sinf(bearing)) * distance;
            let angle = numbers.next() * std::f32::consts::TAU;
            let answer = test(point, angle, at, turn);
            assert_eq!(
                answer,
                expected(point, angle, at, turn),
                "capsule at {point:?} turned {angle}, assembly at {at:?} turned {turn}"
            );
            if answer {
                clear += 1;
            } else {
                blocked += 1;
            }
            far += usize::from(distance > 9.0);
        }
        assert!(clear > 100_000 && blocked > 10_000 && far > 100_000);
    }
}
