use super::*;
use crate::gpu_scene::PlanMode;
use engine_common::{
    Camera2, PolygonGeometry, PolygonGeometryHint, RenderCircle, RenderColor, RenderPoint,
    RenderPolygon, RenderPrimitive, RenderText, Stroke,
};
use std::sync::Arc;

fn compare(frames: &[RenderFrame], viewport: Viewport, layout: FrameLayout) {
    for retain in [false, true] {
        let build = |mode| build_with_storage(frames, viewport, layout, 1.0, retain, mode);
        // Debug includes every point/style, pass/clip and accepted hint, but not
        // Vec capacity. Also compare rejection reasons, not just success/failure.
        let expected = format!("{:?}", build(PlanMode::Reference));
        assert_eq!(expected, format!("{:?}", build(PlanMode::Reserved)));
        for mode in [PlanMode::Scratch, PlanMode::Prepared, PlanMode::Lazy] {
            let mut scratch = scratch::Scratch::default();
            for _ in 0..2 {
                let result =
                    build_reusing(frames, viewport, layout, 1., retain, mode, scratch.take())
                        .map(projected);
                assert_eq!(expected, format!("{result:?}"), "{mode:?}");
                if let Ok(plan) = result {
                    scratch.recycle(plan);
                }
            }
        }
    }
}

/// The plan as one that projects every point would have made it.
fn projected(mut plan: Plan) -> Plan {
    for pass in &mut plan.passes {
        let (Pass::Direct { scene, .. } | Pass::Minimap { scene, .. }) = pass;
        scene.project();
    }
    plan
}

#[test]
fn reserved_storage_preserves_live_scenes_and_changing_viewports() {
    use crate::client_scenarios::{self, RenderBackend, ScenarioStartMode};
    let viewport = Viewport::new(1024., 768.);
    let mut scratch = scratch::Scratch::default();
    for id in ["clock", "pizza", "spacewars"] {
        let mut scenario = client_scenarios::registration(id)
            .unwrap()
            .create(
                7,
                &engine_common::Settings::default(),
                viewport,
                ScenarioStartMode::Normal,
            )
            .unwrap();
        for tick in 0..=240 {
            if [0, 120, 240].contains(&tick) {
                let frames = scenario.render_frames(RenderBackend::Raster, viewport);
                let before = frames.clone();
                for v in [viewport, Viewport::new(801., 481.)] {
                    compare(&frames, v, scenario.frame_layout());
                    for height in [44., 640.] {
                        let mut zoomed = frames.clone();
                        for f in &mut zoomed {
                            f.camera.height = height;
                        }
                        compare(&zoomed, v, scenario.frame_layout());
                        let expected = build_with_storage(
                            &zoomed,
                            v,
                            scenario.frame_layout(),
                            1.,
                            true,
                            PlanMode::Reference,
                        )
                        .unwrap();
                        let reused = build_reusing(
                            &zoomed,
                            v,
                            scenario.frame_layout(),
                            1.,
                            true,
                            PlanMode::Prepared,
                            scratch.take(),
                        )
                        .unwrap();
                        assert_eq!(format!("{expected:?}"), format!("{reused:?}"));
                        scratch.recycle(reused);
                    }
                }
                assert_eq!(frames, before);
            }
            scenario.step(&[], std::time::Duration::from_nanos(16_666_667));
        }
    }
    assert!(scratch.reuses > 0);
    assert!(scratch.high_water_bytes <= scratch::LIMIT_BYTES);
}

#[test]
fn reserved_storage_preserves_filtering_hints_and_error_validation() {
    let mut frame = RenderFrame::new(Camera2::new(RenderPoint::ZERO, 100.));
    for (index, count) in [2, 3, 4, 5, 8, 17, 64].into_iter().enumerate() {
        let points = (0..count)
            .map(|i| {
                let angle = i as f32 / count as f32 * std::f32::consts::TAU;
                RenderPoint::new(angle.cos() * 8., angle.sin() * 8.)
            })
            .collect();
        let polygon = RenderPolygon::filled(points, RenderColor::RED);
        frame.push_primitive(0, RenderPrimitive::Polygon(polygon.clone()));
        if count >= 3 {
            frame.geometry_hints.push(PolygonGeometryHint {
                layer: 0,
                first: index,
                geometry: Arc::new(PolygonGeometry::new(vec![polygon]).unwrap()),
                position: RenderPoint::ZERO,
                angle: 0.,
            });
        }
    }
    frame.push_primitive(
        -1,
        RenderPrimitive::Circle(RenderCircle::filled(
            RenderPoint::ZERO,
            0.001,
            RenderColor::GREEN,
        )),
    );
    frame.push_primitive(
        -1,
        RenderPrimitive::Text(RenderText::new(RenderPoint::ZERO, "overlay")),
    );
    let check = |frame: &RenderFrame| {
        compare(
            &[frame.clone(), frame.clone(), frame.clone(), frame.clone()],
            Viewport::new(641., 481.),
            FrameLayout::SpacewarsLocalPlay,
        )
    };
    check(&frame);
    let accepted = build_with_storage(
        &[frame.clone()],
        Viewport::new(640., 480.),
        FrameLayout::EqualHorizontal,
        1.,
        true,
        PlanMode::Reserved,
    )
    .unwrap();
    assert_eq!(accepted.passes[0].scene().retained.len(), 6);
    frame.geometry_hints[0].first = usize::MAX;
    frame.geometry_hints[1].layer = usize::MAX;
    frame.geometry_hints[2].angle = f32::NAN;
    // A hint covering a skipped primitive is rejected by either policy.
    frame.layers[0].primitives[3] =
        RenderPrimitive::Text(RenderText::new(RenderPoint::ZERO, "skip"));
    check(&frame);
    for bad in [
        RenderPrimitive::Polygon(RenderPolygon::filled(
            vec![RenderPoint::ZERO, RenderPoint::new(f32::NAN, 1.)],
            RenderColor::RED,
        )),
        RenderPrimitive::Polygon(RenderPolygon {
            points: vec![RenderPoint::ZERO, RenderPoint::new(1., 2.)],
            fill: None,
            stroke: Some(Stroke::new(RenderColor::RED, f32::INFINITY)),
        }),
        RenderPrimitive::Circle(RenderCircle::filled(
            RenderPoint::ZERO,
            f32::NAN,
            RenderColor::RED,
        )),
        RenderPrimitive::Circle(RenderCircle::filled(
            RenderPoint::ZERO,
            10.,
            RenderColor::rgba(f32::NAN, 0., 0., 1.),
        )),
    ] {
        let mut f = frame.clone();
        f.push_primitive(20, bad);
        check(&f);
        assert!(
            build_with_storage(
                &[f],
                Viewport::new(640., 480.),
                FrameLayout::EqualHorizontal,
                1.,
                true,
                PlanMode::Reserved
            )
            .is_err()
        );
    }
    frame.camera.height = 0.;
    check(&frame);
}

#[test]
fn lazy_plans_leave_only_exact_finite_groups_without_draws() {
    let art = Arc::new(
        PolygonGeometry::new(vec![
            RenderPolygon::filled(
                vec![
                    RenderPoint::ZERO,
                    RenderPoint::new(6., 0.),
                    RenderPoint::new(0., 4.),
                ],
                RenderColor::RED,
            ),
            RenderPolygon {
                points: vec![
                    RenderPoint::new(-2., -1.),
                    RenderPoint::new(3., -1.5),
                    RenderPoint::new(2., 2.),
                    RenderPoint::new(-1., 3.),
                ],
                fill: None,
                stroke: Some(Stroke::new(RenderColor::WHITE, 1.5)),
            },
        ])
        .unwrap(),
    );
    // Art too small for the minimaps' overview filter, on the debris layer
    // (z 1) that it filters.
    let speck = Arc::new(
        PolygonGeometry::new(vec![RenderPolygon::filled(
            vec![
                RenderPoint::ZERO,
                RenderPoint::new(0.5, 0.),
                RenderPoint::new(0., 0.5),
            ],
            RenderColor::GREEN,
        )])
        .unwrap(),
    );
    let place = |frame: &mut RenderFrame,
                 z: i32,
                 art: &Arc<PolygonGeometry>,
                 position: RenderPoint,
                 angle: f32| {
        let layer = frame.layers.iter().position(|l| l.z == z);
        let first = layer.map_or(0, |l| frame.layers[l].primitives.len());
        for polygon in art.polygons() {
            let mut world = polygon.clone();
            for p in &mut world.points {
                let v = engine_core::Vec2::new(position.x, position.y)
                    + engine_core::Vec2::new(p.x, p.y).rotate_radians(angle);
                *p = RenderPoint::new(v.x, v.y);
            }
            frame.push_primitive(z, RenderPrimitive::Polygon(world));
        }
        frame.geometry_hints.push(PolygonGeometryHint {
            layer: frame.layers.iter().position(|l| l.z == z).unwrap(),
            first,
            geometry: art.clone(),
            position,
            angle,
        });
    };
    let mut frame = RenderFrame::new(Camera2::new(RenderPoint::new(4., 2.), 100.));
    frame.push_primitive(
        0,
        RenderPrimitive::Circle(RenderCircle::filled(
            RenderPoint::ZERO,
            3.,
            RenderColor::GREEN,
        )),
    );
    place(&mut frame, 0, &art, RenderPoint::new(10., 5.), 0.3);
    frame.push_primitive(
        0,
        RenderPrimitive::Text(RenderText::new(RenderPoint::ZERO, "between")),
    );
    place(&mut frame, 0, &art, RenderPoint::new(-20., 7.), -1.1);
    place(&mut frame, 0, &art, RenderPoint::ZERO, 0.);
    place(&mut frame, 1, &speck, RenderPoint::new(3., 3.), 0.);
    let viewport = Viewport::new(641., 481.);
    // Each pass's placed groups, and how many of them the plan left lazy.
    let lazy = |frame: &RenderFrame| {
        let frames = [frame.clone(), frame.clone(), frame.clone(), frame.clone()];
        compare(&frames, viewport, FrameLayout::SpacewarsLocalPlay);
        let plan = build_reusing(
            &frames,
            viewport,
            FrameLayout::SpacewarsLocalPlay,
            1.,
            true,
            PlanMode::Lazy,
            None,
        )
        .unwrap();
        plan.passes
            .iter()
            .map(|pass| {
                let placed = &pass.scene().retained;
                let left = placed.iter().filter(|p| p.unprojected.is_some()).count();
                (placed.len(), left)
            })
            .collect::<Vec<_>>()
    };
    // The minimaps' filter drops the speck, whose group they don't place.
    assert_eq!(lazy(&frame), [(4, 4), (4, 4), (3, 3), (3, 3)]);
    // A world point equal to its hint's but for a zero's sign is placed, but
    // its layer is projected.
    let mut signed = frame.clone();
    let RenderPrimitive::Polygon(p) = &mut signed.layers[0].primitives[6] else {
        panic!("the third group's first polygon");
    };
    assert_eq!(p.points[0], RenderPoint::ZERO);
    p.points[0].x = -0.;
    assert_eq!(lazy(&signed), [(4, 1), (4, 1), (3, 0), (3, 0)]);
    // As is one with such a style.
    let mut signed = frame.clone();
    let RenderPrimitive::Polygon(p) = &mut signed.layers[0].primitives[6] else {
        panic!("the third group's first polygon");
    };
    let fill = p.fill.as_mut().unwrap();
    assert_eq!(fill.color.g.to_bits(), 0);
    fill.color.g = -0.;
    assert_eq!(lazy(&signed), [(4, 1), (4, 1), (3, 0), (3, 0)]);
    // So is a layer with overlapping groups, of which the plan places one.
    let mut overlapping = frame.clone();
    let duplicate = overlapping.geometry_hints[1].clone();
    overlapping.geometry_hints.push(duplicate);
    assert_eq!(lazy(&overlapping), [(4, 1), (4, 1), (3, 0), (3, 0)]);
    // And a layer with a group whose points might not all project to finite
    // ones, here because its extent is beyond f32's range.
    let far = Arc::new(
        PolygonGeometry::new(vec![RenderPolygon::filled(
            vec![
                RenderPoint::ZERO,
                RenderPoint::new(2.0e38, 0.),
                RenderPoint::new(0., 1.),
            ],
            RenderColor::BLUE,
        )])
        .unwrap(),
    );
    let mut vast = frame.clone();
    vast.camera.height = 1.0e6;
    place(&mut vast, 2, &far, RenderPoint::ZERO, 0.);
    assert_eq!(lazy(&vast), [(5, 4), (5, 4), (4, 3), (4, 3)]);
    // A group that isn't its hint's isn't placed, and the others stay lazy.
    let mut moved = frame.clone();
    let RenderPrimitive::Polygon(p) = &mut moved.layers[0].primitives[4] else {
        panic!("the second group's first polygon");
    };
    p.points[2].y = f32::from_bits(p.points[2].y.to_bits() ^ 1);
    assert_eq!(lazy(&moved), [(3, 3), (3, 3), (2, 2), (2, 2)]);
    // Points that don't project to finite ones fail every plan alike.
    let mut overflowing = frame.clone();
    overflowing.camera.height = 1.;
    place(&mut overflowing, 2, &far, RenderPoint::ZERO, 0.);
    let frames = [
        overflowing.clone(),
        overflowing.clone(),
        overflowing.clone(),
        overflowing,
    ];
    compare(&frames, viewport, FrameLayout::SpacewarsLocalPlay);
    assert!(
        build_reusing(
            &frames,
            viewport,
            FrameLayout::SpacewarsLocalPlay,
            1.,
            true,
            PlanMode::Lazy,
            None
        )
        .is_err()
    );
}
