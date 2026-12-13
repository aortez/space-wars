use super::*;
use crate::raster::{RasterOptions, RasterRenderer, primitive_count};
use scenario_spacewars::surface_sortie::{comparison::TerrainSurface, impact::RecoveryDisruption};

#[test]
fn source_point_pool_preserves_frames_and_hints_through_edits_zoom_and_replacement() {
    let mut pool =
        engine_common::RenderPointPool::new(crate::gpu_scene::source_control::LIMIT_BYTES);
    for surface in [
        TerrainSurface::Blocks,
        TerrainSurface::Contour,
        TerrainSurface::Interpolated,
    ] {
        let mut scenario = SurfaceSortieClientScenario::new(
            SurfaceSortieScenario::init_material_arena_surface_trial(42, false, 1.7, surface),
        );
        scenario.step(&[], Duration::from_nanos(16_666_667));
        for edited in [false, true] {
            if edited {
                assert!(scenario.state.queue_recovery_disruption(
                    0,
                    RecoveryDisruption::GroundRouteNode { node: 0, radius: 8 }
                ));
                for _ in 0..12 {
                    scenario.step(&[], Duration::from_nanos(16_666_667));
                }
                assert!(scenario.state.mining_observation(0).unwrap().removed_cells > 0);
            }
            for viewport in [
                Viewport::new(1024., 768.),
                Viewport::new(641., 361.),
                Viewport::new(361., 641.),
            ] {
                let reference = scenario.render_frames(viewport);
                let pooled = scenario.render_frames_pooled(viewport, &mut pool).unwrap();
                assert_eq!(reference, pooled);
                for (a, b) in reference.iter().zip(&pooled) {
                    assert_eq!(a.geometry_hints.len(), b.geometry_hints.len());
                    for (a, b) in a.geometry_hints.iter().zip(&b.geometry_hints) {
                        assert_eq!(
                            (a.layer, a.first, a.position, a.angle),
                            (b.layer, b.first, b.position, b.angle)
                        );
                        assert_eq!(a.geometry.polygons(), b.geometry.polygons());
                    }
                }
                pool.recycle(pooled);
            }
            let mut camera = SurfaceSortieScenario::camera_target(&scenario.state, 0, false).camera;
            for height in [44., 640., 44.] {
                camera.height = height;
                for center in [
                    camera.center,
                    engine_common::RenderPoint::new(-1.0e6, 1.0e6),
                ] {
                    let camera = engine_common::Camera2::new(center, height);
                    let viewport = Some(engine_common::RenderPoint::new(512., 768.));
                    let reference = SurfaceSortieScenario::player_frame_with_camera(
                        &scenario.state,
                        0,
                        camera,
                        viewport,
                    );
                    let pooled = SurfaceSortieScenario::player_frame_with_storage(
                        &scenario.state,
                        0,
                        camera,
                        viewport,
                        &mut pool,
                    );
                    assert_eq!(reference, pooled);
                    pool.recycle(vec![pooled]);
                }
            }
        }
    }
    assert!(pool.reuses > 1000);
    assert_eq!(pool.discards, 0);
    assert!(pool.high_water_bytes <= crate::gpu_scene::source_control::LIMIT_BYTES);
}

#[test]
fn chunk_culling_matches_reference_pixels_across_surfaces_edits_and_resizes() {
    let mut removed_primitives = 0;
    for surface in [
        TerrainSurface::Blocks,
        TerrainSurface::Contour,
        TerrainSurface::Interpolated,
    ] {
        for (case, state) in [
            (
                "arena0",
                SurfaceSortieScenario::init_material_arena_surface_trial(42, false, 0.0, surface),
            ),
            (
                "arena1.7",
                SurfaceSortieScenario::init_material_arena_surface_trial(42, false, 1.7, surface),
            ),
            (
                "single",
                SurfaceSortieScenario::init_surface_comparison(42, 1, surface),
            ),
        ] {
            let mut scenario = SurfaceSortieClientScenario::new(state);
            scenario.step(&[], Duration::from_nanos(16_666_667));
            let players = scenario.state.player_count();
            let mut full_raster = RasterRenderer::new();
            let mut culled_raster = RasterRenderer::new();
            for edited in [false, true] {
                if edited {
                    assert!(scenario.state.queue_recovery_disruption(
                        0,
                        RecoveryDisruption::GroundRouteNode { node: 0, radius: 8 }
                    ));
                    for _ in 0..12 {
                        scenario.step(&[], Duration::from_nanos(16_666_667));
                    }
                    assert!(scenario.state.mining_observation(0).unwrap().removed_cells > 0);
                }
                for viewport in [
                    Viewport::new(320.0, 240.0),
                    Viewport::new(321.0, 117.0),
                    Viewport::new(117.0, 321.0),
                ] {
                    let full = scenario.render_frames_reference(viewport).unwrap();
                    let culled = scenario.render_frames(viewport);
                    assert_eq!(culled, scenario.render_frames(viewport));
                    assert_eq!(&full[players..], &culled[players..], "minimaps changed");
                    assert_eq!(
                        crate::render::raster_text_overlay(
                            &full,
                            viewport,
                            scenario.frame_layout()
                        ),
                        crate::render::raster_text_overlay(
                            &culled,
                            viewport,
                            scenario.frame_layout()
                        )
                    );
                    removed_primitives += primitive_count(&full) - primitive_count(&culled);
                    let options = RasterOptions::default();
                    let a = full_raster.image_from_frames_with_layout(
                        &full,
                        viewport,
                        scenario.frame_layout(),
                        options,
                    );
                    let b = culled_raster.image_from_frames_with_layout(
                        &culled,
                        viewport,
                        scenario.frame_layout(),
                        options,
                    );
                    assert!(
                        a.to_rgb8().unwrap().as_slice() == b.to_rgb8().unwrap().as_slice(),
                        "pixels changed: surface={surface:?}, case={case}, edited={edited}, viewport={viewport:?}"
                    );
                }
            }
        }
    }
    assert!(
        removed_primitives > 10000,
        "must exercise meaningful culling"
    );
}

#[test]
fn deferred_retained_groups_match_materialized_frames_across_gpu_raster_and_vector() {
    use crate::gpu_scene::{
        PlanMode,
        mesh::MeshBuilder,
        presentation,
        retained::{Cache, Policy},
        stroke_culling::Control,
    };

    let mut scenario =
        SurfaceSortieClientScenario::new(SurfaceSortieScenario::init_material_arena_surface_trial(
            42,
            false,
            1.7,
            TerrainSurface::Contour,
        ));
    scenario.step(&[], Duration::from_nanos(16_666_667));
    assert!(scenario.state.queue_recovery_disruption(
        0,
        RecoveryDisruption::GroundRouteNode { node: 0, radius: 8 }
    ));
    for _ in 0..12 {
        scenario.step(&[], Duration::from_nanos(16_666_667));
    }

    let viewport = Viewport::new(512.0, 384.0);
    let mut pool =
        engine_common::RenderPointPool::new(crate::gpu_scene::source_control::LIMIT_BYTES);
    let materialized = scenario.frames_with_storage(viewport, true, Some(&mut pool), false);
    let deferred = scenario.frames_with_storage(viewport, true, Some(&mut pool), true);

    #[cfg(feature = "pi-kiosk-gpu")]
    assert!(
        !deferred[0].retained_groups.is_empty(),
        "GPU build must emit deferred retained groups for cached terrain chunks"
    );
    assert!(deferred[0].geometry_hints.is_empty());
    assert_eq!(primitive_count(&materialized), primitive_count(&deferred));

    // Also test explicit retained_groups unconditionally so desktop CI exercises
    // empty-primitive layers, mid-layer and trailing groups, and rotations.
    let mut synthetic_deferred = deferred.clone();
    let mut synthetic_materialized = materialized.clone();
    {
        use engine_common::{
            Fill, PolygonGeometry, RenderColor, RenderLayer, RenderPoint, RenderPolygon,
            RetainedPolygonGroup, Stroke,
        };
        use std::sync::Arc;

        let local_polys = vec![
            RenderPolygon {
                points: vec![
                    RenderPoint::new(-8.0, -4.0),
                    RenderPoint::new(6.0, -5.0),
                    RenderPoint::new(7.0, 5.0),
                    RenderPoint::new(-7.0, 6.0),
                ],
                fill: Some(Fill::new(RenderColor::rgb(0.22, 0.36, 0.45))),
                stroke: Some(Stroke::new(RenderColor::rgb(0.22, 0.36, 0.45), 0.75)),
            },
            RenderPolygon {
                points: vec![
                    RenderPoint::new(10.0, -2.0),
                    RenderPoint::new(15.0, -1.0),
                    RenderPoint::new(12.0, 4.0),
                ],
                fill: Some(Fill::new(RenderColor::rgb(0.53, 0.49, 0.25))),
                stroke: Some(Stroke::new(RenderColor::rgb(0.53, 0.49, 0.25), 0.75)),
            },
        ];
        let geom = Arc::new(PolygonGeometry::new(local_polys).unwrap());
        let layer_idx = synthetic_deferred[0].layers.len();
        synthetic_deferred[0].layers.push(RenderLayer {
            z: -19,
            primitives: Vec::new(),
        });
        let cam = synthetic_deferred[0].camera.center;
        for (dx, dy, angle) in [(-12.0, 3.0, 0.42_f32), (14.0, -6.0, -1.17_f32)] {
            synthetic_deferred[0]
                .retained_groups
                .push(RetainedPolygonGroup {
                    layer: layer_idx,
                    first: 0,
                    geometry: geom.clone(),
                    position: RenderPoint::new(cam.x + dx, cam.y + dy),
                    angle,
                });
        }
        // Also place a mid-layer and trailing group on an existing non-empty layer.
        let existing_layer = synthetic_deferred[0]
            .layers
            .iter()
            .position(|l| l.primitives.len() >= 2)
            .unwrap();
        let mid = 1;
        let end = synthetic_deferred[0].layers[existing_layer]
            .primitives
            .len();
        for first in [mid, end] {
            synthetic_deferred[0]
                .retained_groups
                .push(RetainedPolygonGroup {
                    layer: existing_layer,
                    first,
                    geometry: geom.clone(),
                    position: RenderPoint::new(cam.x + 2.0, cam.y + 4.0),
                    angle: 0.9,
                });
        }
        synthetic_materialized[0] = synthetic_deferred[0].clone();
        synthetic_materialized[0].materialize_retained_groups();
    }

    // Materializing retained groups reproduces the ordinary frame identically.
    let mut expanded = deferred.clone();
    for frame in &mut expanded {
        frame.materialize_retained_groups();
    }
    assert_eq!(materialized, expanded);

    for (materialized, deferred) in [
        (&materialized, &deferred),
        (&synthetic_materialized, &synthetic_deferred),
    ] {
        assert_eq!(primitive_count(materialized), primitive_count(deferred));

        // Text overlay output is identical.
        assert_eq!(
            crate::render::raster_text_overlay(materialized, viewport, scenario.frame_layout()),
            crate::render::raster_text_overlay(deferred, viewport, scenario.frame_layout())
        );

        // Raster renderer output is byte-identical.
        let mut raster_a = RasterRenderer::new();
        let mut raster_b = RasterRenderer::new();
        let img_a = raster_a.image_from_frames_with_layout(
            materialized,
            viewport,
            scenario.frame_layout(),
            RasterOptions::default(),
        );
        let img_b = raster_b.image_from_frames_with_layout(
            deferred,
            viewport,
            scenario.frame_layout(),
            RasterOptions::default(),
        );
        assert_eq!(
            img_a.to_rgb8().unwrap().as_slice(),
            img_b.to_rgb8().unwrap().as_slice()
        );

        // GPU planner modes (Lazy, Prepared, Reference) and retained triangle mesh
        // encoding produce bit-identical draws, vertices, and indices.
        for mode in [PlanMode::Lazy, PlanMode::Prepared, PlanMode::Reference] {
            for retain in [true, false] {
                let plan_a = presentation::build_reusing(
                    materialized,
                    viewport,
                    scenario.frame_layout(),
                    1.0,
                    retain,
                    mode,
                    None,
                )
                .unwrap();
                let plan_b = presentation::build_reusing(
                    deferred,
                    viewport,
                    scenario.frame_layout(),
                    1.0,
                    retain,
                    mode,
                    None,
                )
                .unwrap();
                assert_eq!(plan_a.shapes(), plan_b.shapes());
                let mut cache_a = Cache::default();
                let mut cache_b = Cache::default();
                let mut mesh_a = MeshBuilder::default();
                let mut mesh_b = MeshBuilder::default();
                mesh_a.stroke_culling = Control::Conservative;
                mesh_b.stroke_culling = Control::Conservative;
                cache_a.begin_frame();
                cache_b.begin_frame();
                for (pass_a, pass_b) in plan_a.passes.iter().zip(&plan_b.passes) {
                    cache_a
                        .rebuild_clipped(
                            pass_a.scene(),
                            &pass_a.scene().retained,
                            &mut mesh_a,
                            Policy::HybridCulled,
                            pass_a.clip(),
                        )
                        .unwrap();
                    cache_b
                        .rebuild_clipped(
                            pass_b.scene(),
                            &pass_b.scene().retained,
                            &mut mesh_b,
                            Policy::HybridCulled,
                            pass_b.clip(),
                        )
                        .unwrap();
                    assert!(
                        mesh_a
                            .buffers
                            .vertices
                            .iter()
                            .flatten()
                            .map(|v| v.to_bits())
                            .eq(mesh_b
                                .buffers
                                .vertices
                                .iter()
                                .flatten()
                                .map(|v| v.to_bits())),
                        "vertex mismatch for mode={mode:?} retain={retain}"
                    );
                    assert_eq!(
                        mesh_a.buffers.indices, mesh_b.buffers.indices,
                        "index mismatch for mode={mode:?} retain={retain}"
                    );
                }
            }
        }
    }
}
