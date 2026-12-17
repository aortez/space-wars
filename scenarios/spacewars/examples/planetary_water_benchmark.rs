//! Paired simulation and render-extraction benchmark for Spacewars planetary
//! water (#1044): isolated two-body polar oceans + multi-gravity droplets, live
//! `spacewars-water` fixture, and paired dry-vs-lake Material Spacewars matches.

use std::{
    hint::black_box,
    time::{Duration, Instant},
};

use engine_common::{Camera2, RenderPoint, Scenario};
use scenario_spacewars::{
    SpacewarsScenario,
    planetary_water::{PlanetaryWaterFixture, water_fixture_controls},
    surface_sortie::SurfaceSortieScenario,
};

const DT: Duration = Duration::from_nanos(16_666_667);

fn percentile(sorted: &[f64], frac: f64) -> f64 {
    let idx = ((sorted.len().saturating_sub(1)) as f64 * frac).round() as usize;
    sorted[idx.min(sorted.len().saturating_sub(1))]
}

fn bench_isolated_planetary_water() {
    let mut fixture = PlanetaryWaterFixture::new();
    fixture.blast_crater(0.7, 9);
    fixture.trigger_moon_splash();

    for _ in 0..60 {
        fixture.step(1.0 / 60.0);
    }

    let mut step_us = Vec::with_capacity(600);
    for _ in 0..600 {
        let start = Instant::now();
        black_box(&mut fixture).step(1.0 / 60.0);
        step_us.push(start.elapsed().as_secs_f64() * 1e6);
    }
    step_us.sort_by(f64::total_cmp);

    println!(
        "isolated_two_body  planets=2 cols=128+64 droplets={:<3} step_us p50={:.1} p95={:.1} p99={:.1}",
        fixture.water.droplets().len(),
        percentile(&step_us, 0.50),
        percentile(&step_us, 0.95),
        percentile(&step_us, 0.99),
    );

    for (label, cam_h, vp_h) in [
        ("orbital_480p", 220.0, 480.0),
        ("orbital_1080p", 220.0, 1080.0),
        ("closeup_768p", 45.0, 768.0),
    ] {
        let mut arc_us = Vec::with_capacity(200);
        let mut arcs_count = 0usize;
        let mut verts_count = 0usize;
        for _ in 0..200 {
            let start = Instant::now();
            let arcs = black_box(&fixture.water).render_arcs(cam_h, vp_h);
            arc_us.push(start.elapsed().as_secs_f64() * 1e6);
            arcs_count = arcs.len();
            verts_count = arcs.iter().map(|a| a.polygon.len()).sum();
        }
        arc_us.sort_by(f64::total_cmp);
        println!(
            "render_arcs        view={:<13} arcs={arcs_count} verts={verts_count:<4} extract_us p50={:.1} p95={:.1}",
            label,
            percentile(&arc_us, 0.50),
            percentile(&arc_us, 0.95),
        );
    }
}

fn bench_live_spacewars_water() {
    let mut state = SpacewarsScenario::init_water_fixture(42);
    SpacewarsScenario::step(&mut state, &[water_fixture_controls(true, false)], DT);
    SpacewarsScenario::step(&mut state, &[water_fixture_controls(false, false)], DT);
    for _ in 0..30 {
        SpacewarsScenario::step(&mut state, &[], DT);
    }

    let mut step_ms = Vec::with_capacity(360);
    for _ in 0..360 {
        let start = Instant::now();
        SpacewarsScenario::step(black_box(&mut state), &[], DT);
        step_ms.push(start.elapsed().as_secs_f64() * 1e3);
    }
    step_ms.sort_by(f64::total_cmp);
    let diag = state.planetary_water_diagnostics().unwrap();
    println!(
        "spacewars_water    planets={} droplets={:<3} transfers={:<2} step_ms p50={:.3} p95={:.3} p99={:.3}",
        diag.planets,
        diag.droplets,
        diag.inter_body_transfers,
        percentile(&step_ms, 0.50),
        percentile(&step_ms, 0.95),
        percentile(&step_ms, 0.99),
    );
}

fn bench_material_match_paired() {
    // Identify which planet seed 42 selects for its continental lake so both
    // dry and wet render-frame primitive counts frame that exact planet.
    // Planetary water draws on layers `PLANET_LAYER + 2..=PLANET_LAYER + 4` (`-8..=-6`).
    let mut probe = SurfaceSortieScenario::init_material_match(42);
    assert_eq!(probe.enable_seeded_planet_water(42), 1);
    let wet_planet_idx = probe.wet_planet_indices().into_iter().next().unwrap_or(0);

    for (label, enable_water) in [("material_dry", false), ("material_lakes", true)] {
        let mut state = SurfaceSortieScenario::init_material_match(42);
        if enable_water {
            let seeded = state.enable_seeded_planet_water(42);
            assert_eq!(seeded, 1);
        }
        for _ in 0..30 {
            SurfaceSortieScenario::step(&mut state, &[], DT);
        }
        let mut step_ms = Vec::with_capacity(360);
        for _ in 0..360 {
            let start = Instant::now();
            SurfaceSortieScenario::step(black_box(&mut state), &[], DT);
            step_ms.push(start.elapsed().as_secs_f64() * 1e3);
        }
        step_ms.sort_by(f64::total_cmp);

        let target = state.planets()[wet_planet_idx];
        let orbital = SurfaceSortieScenario::player_frame_with_camera(
            &state,
            0,
            Camera2::new(
                RenderPoint::new(target.position.x, target.position.y),
                target.radius * 2.7,
            ),
            Some(RenderPoint::new(1024.0, 768.0)),
        );
        let prims: usize = orbital.layers.iter().map(|l| l.primitives.len()).sum();
        let water_prims: usize = orbital
            .layers
            .iter()
            .filter(|l| (-8..=-6).contains(&l.z))
            .map(|l| l.primitives.len())
            .sum();
        println!(
            "{label:<18} planets={} wet={} focus_planet={wet_planet_idx} prims={prims:<4} water_prims={water_prims:<3} step_ms p50={:.3} p95={:.3} p99={:.3}",
            state.planets().len(),
            state.planetary_water_diagnostics().map_or(0, |d| d.planets),
            percentile(&step_ms, 0.50),
            percentile(&step_ms, 0.95),
            percentile(&step_ms, 0.99),
        );
    }
}

fn main() {
    bench_isolated_planetary_water();
    bench_live_spacewars_water();
    bench_material_match_paired();
}
