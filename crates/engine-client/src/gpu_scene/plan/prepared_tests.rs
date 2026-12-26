use super::*;
use engine_common::{PolygonGeometry, PolygonGeometryHint, RenderPolygon};
use std::sync::Arc;

#[test]
fn prepared_camera_preserves_point_bits_and_error_boundaries() {
    // Include cancellation, overflow, subnormals, signed zero and non-finite
    // inputs, not just well-conditioned origin-centered camera examples.
    let mut values = vec![
        0.,
        -0.,
        1.,
        -1.,
        0.1,
        -0.1,
        f32::MIN_POSITIVE,
        f32::from_bits(1),
        f32::MAX,
        -f32::MAX,
        f32::NAN,
        f32::INFINITY,
    ];
    let mut seed = 93_u32;
    for _ in 0..256 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        values.push(f32::from_bits(seed));
    }
    for viewport in [
        Viewport::new(1024., 768.),
        Viewport::new(361., 641.),
        Viewport {
            x: 17.25,
            y: -0.5,
            width: 0.125,
            height: 8191.,
        },
    ] {
        for center in [
            RenderPoint::ZERO,
            RenderPoint::new(-12345.67, 321.125),
            RenderPoint::new(1.0e20, -1.0e20),
            RenderPoint::new(f32::MAX, f32::MAX),
        ] {
            for height in [44., 640., 0.001, f32::MIN_POSITIVE, f32::MAX] {
                let camera = Camera2::new(center, height);
                let reference = Projection::new(&camera, viewport).unwrap();
                let mut prepared = Projection::new(&camera, viewport).unwrap();
                prepared.prepared = Some(PreparedCamera::new(camera, viewport));
                for &x in &values {
                    let point = RenderPoint::new(x, -x * 0.37);
                    let bits =
                        |p: Result<RenderPoint, String>| p.map(|p| (p.x.to_bits(), p.y.to_bits()));
                    assert_eq!(
                        bits(reference.point(point)),
                        bits(prepared.point(point)),
                        "{camera:?} {viewport:?} {point:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn prepared_rotations_keep_exact_hint_validation() {
    let geometry = Arc::new(
        PolygonGeometry::new(vec![RenderPolygon::filled(
            vec![
                RenderPoint::new(-13.125, 0.01),
                RenderPoint::new(2.57, -4.),
                RenderPoint::new(0.001, 19.),
            ],
            RenderColor::RED,
        )])
        .unwrap(),
    );
    for angle in [
        0.,
        -0.,
        0.31,
        -2.98,
        std::f32::consts::TAU,
        1234567.,
        f32::MAX,
    ] {
        for position in [RenderPoint::ZERO, RenderPoint::new(321.5, -17.75)] {
            let mut world = geometry.polygons()[0].clone();
            for p in &mut world.points {
                let v =
                    Vec2::new(position.x, position.y) + Vec2::new(p.x, p.y).rotate_radians(angle);
                *p = RenderPoint::new(v.x, v.y);
            }
            let hint = PolygonGeometryHint {
                layer: 0,
                first: 0,
                geometry: geometry.clone(),
                position,
                angle,
            };
            let mut moved = world.clone();
            moved.points[0].x = f32::from_bits(moved.points[0].x.to_bits() ^ 1);
            let mut recolored = world.clone();
            recolored.fill = Some(Fill::new(RenderColor::GREEN));
            let mut shorter = world.clone();
            shorter.points.pop();
            let mut invalid = hint.clone();
            invalid.angle = f32::NAN;
            for (hint, polygon, matches) in [
                (&hint, &world, true),
                (&hint, &moved, false),
                (&hint, &recolored, false),
                (&hint, &shorter, false),
                (&invalid, &world, false),
            ] {
                let primitives = [RenderPrimitive::Polygon(polygon.clone())];
                for mode in [PlanMode::Scratch, PlanMode::Prepared, PlanMode::Lazy] {
                    assert_eq!(hint_matches(hint, &primitives, mode), matches);
                }
                // The lazy plan's own check places the same groups.
                let position = Vec2::new(hint.position.x, hint.position.y);
                let compared = compare(hint, &primitives, position, libm::sincosf(hint.angle));
                assert_eq!(!matches!(compared, Match::No), matches);
            }
        }
    }
}

#[test]
fn rotated_camera_preserves_prepared_projection_and_retained_placements() {
    let geometry = Arc::new(
        PolygonGeometry::new(vec![RenderPolygon::filled(
            vec![
                RenderPoint::new(-3.0, -1.5),
                RenderPoint::new(4.0, -1.0),
                RenderPoint::new(1.5, 3.5),
            ],
            RenderColor::GREEN,
        )])
        .unwrap(),
    );
    let viewport = Viewport::new(800.0, 480.0);
    let position = RenderPoint::new(12.5, -7.25);
    let group_angle = 0.65_f32;
    for cam_rot in [
        -2.4_f32,
        -std::f32::consts::FRAC_PI_2,
        0.0,
        1.1,
        std::f32::consts::PI,
    ] {
        let camera = Camera2::with_rotation(RenderPoint::new(10.0, -5.0), 40.0, cam_rot);
        let reference = Projection::new(&camera, viewport).unwrap();
        let mut prepared = Projection::new(&camera, viewport).unwrap();
        prepared.prepared = Some(PreparedCamera::new(camera, viewport));
        for pt in [
            RenderPoint::new(10.0, -5.0),
            RenderPoint::new(25.0, 3.0),
            RenderPoint::new(-8.0, -19.0),
        ] {
            let bits = |p: Result<RenderPoint, String>| p.map(|p| (p.x.to_bits(), p.y.to_bits()));
            assert_eq!(bits(reference.point(pt)), bits(prepared.point(pt)));
        }

        let mut world = geometry.polygons()[0].clone();
        let (s, c) = libm::sincosf(group_angle);
        for p in &mut world.points {
            *p = world_point(Vec2::new(position.x, position.y), (s, c), *p);
        }
        let mut frame = RenderFrame::new(camera);
        frame.push_primitive(0, RenderPrimitive::Polygon(world));
        frame.geometry_hints.push(PolygonGeometryHint {
            layer: 0,
            first: 0,
            geometry: geometry.clone(),
            position,
            angle: group_angle,
        });
        let ref_scene = frame_scene(
            &frame,
            viewport,
            (800, 480),
            None,
            true,
            PlanMode::Reference,
            None,
        )
        .unwrap();
        assert_eq!(ref_scene.retained.len(), 1);
        assert!(ref_scene.retained[0].matches(&ref_scene));

        let mut lazy_scene = frame_scene(
            &frame,
            viewport,
            (800, 480),
            None,
            true,
            PlanMode::Lazy,
            None,
        )
        .unwrap();
        assert_eq!(lazy_scene.retained.len(), 1);
        assert!(lazy_scene.retained[0].unprojected.is_some());
        lazy_scene.project();
        assert_eq!(lazy_scene.draws.len(), ref_scene.draws.len());
        assert!(lazy_scene.retained[0].matches(&lazy_scene));
        let (Shape::Polygon(a), Shape::Polygon(b)) =
            (&ref_scene.draws[0].shape, &lazy_scene.draws[0].shape)
        else {
            panic!("expected polygons");
        };
        assert_eq!(a, b);
    }
}
