//! Repeatable baseline and candidate water comparison captures (#442).
//!
//! Runs the frozen `ComparisonCase` fixtures through both raw-geometry and
//! production raster/vector renderers, plus live Clock Rain, Aquarium, and
//! Meltdown sequences. Assertions always run in CI; setting
//! `SPACEWARS_WATER_COMPARISON_ARTIFACTS` writes JSON/CSV traces, PNG/SVG
//! captures, and a side-by-side HTML viewer outside the repository.

use super::*;
use engine_common::RenderFrame;
use scenario_clock::water_fixture::comparison::{
    COMPARISON_CONTRACT, ComparisonCase, ComparisonRunner, WaterProfile, trace_to_csv,
};
use serde_json::json;
use std::fmt::Write as _;

const VIEWPORT: Viewport = Viewport::new(800.0, 480.0);

fn pixel_diff_count(a: &SharedPixelBuffer<Rgb8Pixel>, b: &SharedPixelBuffer<Rgb8Pixel>) -> usize {
    a.as_slice()
        .iter()
        .zip(b.as_slice())
        .filter(|(a, b)| a != b)
        .count()
}

fn water_pixel_count(image: &SharedPixelBuffer<Rgb8Pixel>) -> usize {
    image.as_slice().iter().filter(|p| is_water(**p)).count()
}

fn validate_vector(frame: &RenderFrame, viewport: Viewport, label: &str) -> usize {
    let vector = render::scene_primitives_from_frames(std::slice::from_ref(frame), viewport);
    assert!(!vector.is_empty(), "{label}: empty vector output");
    assert!(
        vector.len() <= 5000,
        "{label}: vector primitive count {} exceeded bound",
        vector.len()
    );
    assert!(
        vector
            .iter()
            .all(|p| !p.commands.contains("NaN") && !p.commands.contains("inf")),
        "{label}: non-finite vector path"
    );
    vector.len()
}

#[test]
fn water_comparison_fixtures_capture_raw_rendered_and_live_clock_baselines() {
    let output =
        std::env::var_os("SPACEWARS_WATER_COMPARISON_ARTIFACTS").map(std::path::PathBuf::from);
    if let Some(dir) = &output {
        std::fs::create_dir_all(dir).unwrap();
    }

    let profile = WaterProfile::BaselineV1;
    let mut html = String::from(
        "<!doctype html><meta charset=\"utf-8\"><title>Water Comparison Baseline (#442)</title>\
         <style>body{background:#101728;color:#eef2f7;font:14px system-ui;margin:20px}\
         h1,h2,h3{margin:16px 0 8px}table{border-collapse:collapse;margin:10px 0;font-size:13px}\
         th,td{border:1px solid #2b3850;padding:4px 8px;text-align:right}\
         th:first-child,td:first-child{text-align:left}\
         .row{display:flex;flex-wrap:wrap;gap:12px;margin-bottom:14px}\
         figure{margin:0;background:#172136;padding:8px;border-radius:6px}\
         figcaption{font-size:12px;color:#b8c7dc;margin-bottom:4px}\
         img{display:block;width:360px;height:auto;border:1px solid #2b3850}\
         a{color:#7cd8ff}</style>\
         <h1>Water Comparison Baseline (#442)</h1>\
         <p>Profile: <code>baseline-v1</code> · Paired raw solver geometry vs production renderer captures at 800×480.</p>",
    );

    let mut case_reports = Vec::new();
    writeln!(
        html,
        "<h2>Fixture Metrics Summary</h2><table><tr>\
         <th>Case</th><th>Peak amp (m)</th><th>Peak rough (m)</th>\
         <th>Late amp (m)</th><th>Late rel amp</th><th>Late rough (m)</th>\
         <th>Late depth (m)</th><th>Digit rough (m)</th>\
         <th>Attached</th><th>Sheets</th><th>Compact</th><th>Streak</th>\
         <th>Scheduled</th><th>Admitted</th><th>Drained</th><th>Cons err</th></tr>"
    )
    .unwrap();

    for case in ComparisonCase::ALL {
        let mut runner = ComparisonRunner::new(case, profile);
        let config = runner.frozen_config();
        let captures = case.capture_ticks();
        let total = case.total_ticks();
        let mut trace = Vec::with_capacity(total as usize);
        let mut capture_records = Vec::new();

        writeln!(
            html,
            "<h2>{} (<code>{}</code>)</h2><div class=\"row\">",
            case.title(),
            case.id()
        )
        .unwrap();

        for tick in 1..=total {
            let sample = runner.step();
            let bound =
                COMPARISON_CONTRACT.max_relative_conservation_error * sample.admitted.max(1.0);
            assert!(
                sample.conservation_error <= bound,
                "{} tick {tick}: conservation error {}",
                case.id(),
                sample.conservation_error
            );
            trace.push(sample);

            if !captures.contains(&tick) {
                continue;
            }
            let raw_frame = runner.raw_frame();
            let prod_frame = runner.production_frame();
            let raw_vec =
                validate_vector(&raw_frame, VIEWPORT, &format!("{} t{tick} raw", case.id()));
            let prod_vec = validate_vector(
                &prod_frame,
                VIEWPORT,
                &format!("{} t{tick} prod", case.id()),
            );
            let raw_pixels = raster(&raw_frame, VIEWPORT);
            let prod_pixels = raster(&prod_frame, VIEWPORT);
            let render_diff_pixels = pixel_diff_count(&raw_pixels, &prod_pixels);
            let prod_water_pixels = water_pixel_count(&prod_pixels);
            if sample.pooled + sample.in_flight > 0.5 {
                assert!(
                    prod_water_pixels > 20,
                    "{} t{tick}: expected visible water pixels, got {prod_water_pixels}",
                    case.id()
                );
            }

            if let Some(dir) = &output {
                let raw_png = format!("{}-t{tick:03}-raw.png", case.id());
                let prod_png = format!("{}-t{tick:03}-prod.png", case.id());
                let prod_svg = format!("{}-t{tick:03}-prod.svg", case.id());
                write_png(&dir.join(&raw_png), &raw_pixels);
                write_png(&dir.join(&prod_png), &prod_pixels);
                std::fs::write(dir.join(&prod_svg), svg(&prod_frame, VIEWPORT)).unwrap();
                writeln!(
                    html,
                    "<figure><figcaption>t={tick} ({:.2}s) RAW · amp={:.3}m rough={:.3}m subpx={}</figcaption><img src=\"{raw_png}\"></figure>\
                     <figure><figcaption>t={tick} ({:.2}s) PROD (<a href=\"{prod_svg}\">SVG</a>) · compact={} streak={} diff={}px</figcaption><img src=\"{prod_png}\"></figure>",
                    sample.time_s,
                    sample.peak_wave_amplitude,
                    sample.short_scale_roughness,
                    sample.subpixel_wet_columns,
                    sample.time_s,
                    sample.detached_compact_rendered,
                    sample.detached_streak_rendered,
                    render_diff_pixels,
                )
                .unwrap();
            }

            capture_records.push(json!({
                "tick": tick,
                "time_s": sample.time_s,
                "raw_vector_primitives": raw_vec,
                "prod_vector_primitives": prod_vec,
                "render_diff_pixels": render_diff_pixels,
                "prod_water_pixels": prod_water_pixels,
                "peak_wave_amplitude": sample.peak_wave_amplitude,
                "short_scale_roughness": sample.short_scale_roughness,
                "detached_compact_rendered": sample.detached_compact_rendered,
                "detached_streak_rendered": sample.detached_streak_rendered,
                "attached_streams": sample.attached_streams,
                "released_sheets": sample.released_sheets,
            }));
        }
        writeln!(html, "</div>").unwrap();

        let run = ComparisonRunner::run_all(case, profile);
        let s = &run.summary;
        assert_eq!(run.trace.len(), trace.len());
        if let Some(dir) = &output {
            std::fs::write(dir.join(format!("{}.csv", case.id())), trace_to_csv(&trace)).unwrap();
        }
        writeln!(
            html,
            "<tr><td>{}</td><td>{:.4}</td><td>{:.4}</td><td>{:.4}</td><td>{:.4}</td><td>{:.4}</td><td>{:.4}</td><td>{:.4}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{:.2}</td><td>{:.2}</td><td>{:.2}</td><td>{:.2e}</td></tr>",
            case.id(),
            s.peak_wave_amplitude,
            s.peak_short_scale_roughness,
            s.late_mean_wave_amplitude,
            s.late_mean_relative_amplitude,
            s.late_mean_short_scale_roughness,
            s.late_mean_wet_depth,
            s.late_mean_digit_roughness,
            s.total_attached_stream_samples,
            s.total_released_sheet_samples,
            s.total_detached_compact_samples,
            s.total_detached_streak_samples,
            s.final_scheduled,
            s.final_admitted,
            s.final_drained,
            s.max_conservation_error,
        )
        .unwrap();
        case_reports.push(json!({
            "case": case.id(),
            "title": case.title(),
            "config": config,
            "summary": s,
            "captures": capture_records,
        }));
    }
    writeln!(html, "</table>").unwrap();

    // Live Clock integration baselines: Rain (Heavy), Aquarium, and Meltdown at 800×480.
    let mut clock_reports = Vec::new();
    writeln!(html, "<h2>Live Clock Integration Baselines (800×480)</h2>").unwrap();
    let clock_cases: [(ClockEventKind, &[u64]); 3] = [
        (ClockEventKind::Rain, &[180, 600, 1260, 1800]),
        (ClockEventKind::Aquarium, &[240, 600, 1100, 1400]),
        (ClockEventKind::Meltdown, &[120, 300, 540, 840]),
    ];
    for (kind, sample_ticks) in clock_cases {
        let config = ClockConfig {
            aspect_ratio: VIEWPORT.width / VIEWPORT.height,
            time_format: engine_common::ClockTimeFormat::TwentyFourHour,
            event_profile: ClockEventProfile::Off,
            rain_amount: ClockRainAmount::Heavy,
            ..ClockConfig::default()
        };
        let mut state = ClockScenario::init(config, 7);
        let reading = ClockReading::new(8, 8, 0).unwrap();
        ClockScenario::step(
            &mut state,
            &[
                ClockAction::set_reading(reading),
                ClockAction::preview_event(kind),
            ],
            Duration::ZERO,
        );
        let max_tick = *sample_ticks.last().unwrap();
        let mut snapshots = Vec::new();
        writeln!(html, "<h3>Clock: {}</h3><div class=\"row\">", kind.as_str()).unwrap();
        for tick in 1..=max_tick {
            ClockScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
            if !sample_ticks.contains(&tick) {
                continue;
            }
            let frame = ClockScenario::render_frame(&state);
            let vec_count = validate_vector(
                &frame,
                VIEWPORT,
                &format!("clock-{} t{tick}", kind.as_str()),
            );
            let pixels = raster(&frame, VIEWPORT);
            let ledger = match kind {
                ClockEventKind::Rain => {
                    let s = state.rain_state().expect("active rain state");
                    let accounted = s.pooled_microunits
                        + s.in_flight_microunits
                        + s.drained_microunits
                        + s.reclaimed_microunits;
                    assert!(
                        s.injected_microunits.abs_diff(accounted) <= 10,
                        "clock rain ledger drift: injected={} accounted={accounted}",
                        s.injected_microunits
                    );
                    json!({
                        "scheduled_u": s.scheduled_microunits,
                        "injected_u": s.injected_microunits,
                        "pooled_u": s.pooled_microunits,
                        "in_flight_u": s.in_flight_microunits,
                        "drained_u": s.drained_microunits,
                        "reclaimed_u": s.reclaimed_microunits,
                        "parcels": s.parcels,
                        "source_limited_ticks": s.source_limited_ticks,
                        "water_limited_ticks": s.water_limited_ticks,
                    })
                }
                ClockEventKind::Aquarium => {
                    let s = state.aquarium_state().expect("active aquarium state");
                    let accounted = s.pooled_microunits
                        + s.in_flight_microunits
                        + s.drained_microunits
                        + s.reclaimed_microunits;
                    assert!(
                        s.injected_microunits.abs_diff(accounted) <= 10,
                        "clock aquarium ledger drift: injected={} accounted={accounted}",
                        s.injected_microunits
                    );
                    json!({
                        "injected_u": s.injected_microunits,
                        "pooled_u": s.pooled_microunits,
                        "in_flight_u": s.in_flight_microunits,
                        "drained_u": s.drained_microunits,
                        "reclaimed_u": s.reclaimed_microunits,
                        "parcels": s.water_parcels,
                        "water_limited_ticks": s.water_limited_ticks,
                    })
                }
                ClockEventKind::Meltdown => {
                    let s = state.meltdown_state().expect("active meltdown state");
                    let accounted = s.solid_microunits
                        + s.pooled_microunits
                        + s.spilling_microunits
                        + s.drained_microunits
                        + s.reclaimed_microunits;
                    assert!(
                        s.initial_microunits.abs_diff(accounted) <= 20,
                        "clock meltdown ledger drift: initial={} accounted={accounted}",
                        s.initial_microunits
                    );
                    json!({
                        "initial_u": s.initial_microunits,
                        "solid_u": s.solid_microunits,
                        "pooled_u": s.pooled_microunits,
                        "spilling_u": s.spilling_microunits,
                        "drained_u": s.drained_microunits,
                        "reclaimed_u": s.reclaimed_microunits,
                        "parcels": s.spill_parcels,
                        "capacity_limited_ticks": s.capacity_limited_ticks,
                    })
                }
                _ => unreachable!(),
            };

            if let Some(dir) = &output {
                let png = format!("clock-{}-t{tick:04}.png", kind.as_str());
                write_png(&dir.join(&png), &pixels);
                writeln!(
                    html,
                    "<figure><figcaption>{} t={tick} ({:.1}s) · vec={vec_count}</figcaption><img src=\"{png}\"></figure>",
                    kind.as_str(),
                    tick as f64 / 60.0,
                )
                .unwrap();
            }
            snapshots.push(json!({
                "tick": tick,
                "vector_primitives": vec_count,
                "ledger": ledger,
            }));
        }
        writeln!(html, "</div>").unwrap();
        clock_reports.push(json!({
            "event": kind.as_str(),
            "seed": 7,
            "viewport": [VIEWPORT.width, VIEWPORT.height],
            "snapshots": snapshots,
        }));
    }

    if let Some(dir) = &output {
        let report = json!({
            "issue": 442,
            "profile": profile.id(),
            "contract": COMPARISON_CONTRACT,
            "cases": case_reports,
            "clock_baselines": clock_reports,
        });
        std::fs::write(
            dir.join("summary.json"),
            serde_json::to_string_pretty(&report).unwrap(),
        )
        .unwrap();
        std::fs::write(dir.join("index.html"), html).unwrap();
    }
}

#[test]
fn water_443_pool_settling_compares_baseline_and_candidate_profiles() {
    let output = std::env::var_os("SPACEWARS_WATER_443_ARTIFACTS").map(std::path::PathBuf::from);
    if let Some(dir) = &output {
        std::fs::create_dir_all(dir).unwrap();
    }

    let mut html = String::from(
        "<!doctype html><meta charset=\"utf-8\"><title>Water Pool Settling (#443): BaselineV1 vs CandidateV1</title>\
         <style>body{background:#101728;color:#eef2f7;font:14px system-ui;margin:20px}\
         h1,h2,h3{margin:16px 0 8px}table{border-collapse:collapse;margin:10px 0;font-size:13px}\
         th,td{border:1px solid #2b3850;padding:4px 8px;text-align:right}\
         th:first-child,td:first-child{text-align:left}\
         .pair{display:grid;grid-template-columns:repeat(2,minmax(320px,1fr));gap:10px;margin-bottom:14px}\
         figure{margin:0;background:#172136;padding:8px;border-radius:6px}\
         figcaption{font-size:12px;color:#b8c7dc;margin-bottom:4px}\
         img{display:block;width:100%;max-width:480px;height:auto;border:1px solid #2b3850}\
         .good{color:#7ef2a6}</style>\
         <h1>Water Pool Settling (#443): BaselineV1 vs CandidateV1</h1>\
         <p>Side-by-side raw solver geometry and production raster captures at 800×480.</p>\
         <h2>Metrics Delta Summary</h2><table><tr>\
         <th>Case</th><th>Peak amp (m)</th><th>Retained</th>\
         <th>Late amp (m)</th><th>Late flr rough (m)</th><th>Rough delta</th>\
         <th>Digit rough (m)</th><th>Drained</th><th>Cons err (cand)</th></tr>",
    );

    let mut case_sections = String::new();
    let mut reports = Vec::new();

    for case in ComparisonCase::ALL {
        let mut base_runner = ComparisonRunner::new(case, WaterProfile::BaselineV1);
        let mut cand_runner = ComparisonRunner::new(case, WaterProfile::CandidateV1);
        let captures = case.capture_ticks();
        let total = case.total_ticks();
        let mut base_trace = Vec::with_capacity(total as usize);
        let mut cand_trace = Vec::with_capacity(total as usize);

        writeln!(
            case_sections,
            "<h2>{} (<code>{}</code>)</h2>",
            case.title(),
            case.id()
        )
        .unwrap();

        let mut total_prod_diff_pixels = 0usize;
        for tick in 1..=total {
            let bs = base_runner.step();
            let cs = cand_runner.step();
            let bound = COMPARISON_CONTRACT.max_relative_conservation_error * cs.admitted.max(1.0);
            assert!(
                cs.conservation_error <= bound,
                "{} candidate tick {tick}: conservation error {}",
                case.id(),
                cs.conservation_error
            );
            base_trace.push(bs);
            cand_trace.push(cs);

            if !captures.contains(&tick) {
                continue;
            }
            let base_raw = base_runner.raw_frame();
            let cand_raw = cand_runner.raw_frame();
            let base_prod = base_runner.production_frame();
            let cand_prod = cand_runner.production_frame();
            validate_vector(
                &cand_raw,
                VIEWPORT,
                &format!("{} t{tick} cand raw", case.id()),
            );
            validate_vector(
                &cand_prod,
                VIEWPORT,
                &format!("{} t{tick} cand prod", case.id()),
            );

            let base_prod_px = raster(&base_prod, VIEWPORT);
            let cand_prod_px = raster(&cand_prod, VIEWPORT);
            let diff_px = pixel_diff_count(&base_prod_px, &cand_prod_px);
            total_prod_diff_pixels += diff_px;

            if case == ComparisonCase::BasinStill {
                assert_eq!(
                    diff_px, 0,
                    "still basin must remain visually identical at t={tick}"
                );
            }

            if let Some(dir) = &output {
                let base_raw_px = raster(&base_raw, VIEWPORT);
                let cand_raw_px = raster(&cand_raw, VIEWPORT);
                let b_raw_png = format!("{}-t{tick:03}-base-raw.png", case.id());
                let c_raw_png = format!("{}-t{tick:03}-cand-raw.png", case.id());
                let b_prod_png = format!("{}-t{tick:03}-base-prod.png", case.id());
                let c_prod_png = format!("{}-t{tick:03}-cand-prod.png", case.id());
                write_png(&dir.join(&b_raw_png), &base_raw_px);
                write_png(&dir.join(&c_raw_png), &cand_raw_px);
                write_png(&dir.join(&b_prod_png), &base_prod_px);
                write_png(&dir.join(&c_prod_png), &cand_prod_px);
                writeln!(
                    case_sections,
                    "<div class=\"pair\">\
                     <figure><figcaption>t={tick} ({:.2}s) BASELINE PROD · amp={:.3}m flrRough={:.4}m</figcaption><img src=\"{b_prod_png}\"></figure>\
                     <figure><figcaption>t={tick} ({:.2}s) CANDIDATE PROD · amp={:.3}m flrRough={:.4}m (diff={diff_px}px)</figcaption><img src=\"{c_prod_png}\"></figure>\
                     <figure><figcaption>t={tick} ({:.2}s) BASELINE RAW</figcaption><img src=\"{b_raw_png}\"></figure>\
                     <figure><figcaption>t={tick} ({:.2}s) CANDIDATE RAW</figcaption><img src=\"{c_raw_png}\"></figure>\
                     </div>",
                    bs.time_s,
                    bs.peak_wave_amplitude,
                    bs.floor_short_scale_roughness,
                    cs.time_s,
                    cs.peak_wave_amplitude,
                    cs.floor_short_scale_roughness,
                    bs.time_s,
                    cs.time_s,
                )
                .unwrap();
            }
        }

        if matches!(
            case,
            ComparisonCase::BasinSmallImpulse
                | ComparisonCase::BasinLargeImpulse
                | ComparisonCase::ClockFloorWave
        ) {
            assert!(
                total_prod_diff_pixels > 0,
                "{}: expected visible rendering difference between baseline and candidate",
                case.id()
            );
        }

        let b_run = ComparisonRunner::run_all(case, WaterProfile::BaselineV1);
        let c_run = ComparisonRunner::run_all(case, WaterProfile::CandidateV1);
        let bs = &b_run.summary;
        let cs = &c_run.summary;
        let retain_pct = if bs.peak_wave_amplitude > 1e-9 {
            100.0 * cs.peak_wave_amplitude / bs.peak_wave_amplitude
        } else {
            100.0
        };
        let rough_delta_pct = if bs.late_mean_floor_roughness > 1e-9 {
            100.0 * (cs.late_mean_floor_roughness - bs.late_mean_floor_roughness)
                / bs.late_mean_floor_roughness
        } else {
            0.0
        };

        writeln!(
            html,
            "<tr><td>{}</td><td>{:.4} → {:.4}</td><td>{:.1}%</td><td>{:.4} → {:.4}</td>\
             <td>{:.4} → {:.4}</td><td class=\"good\">{:+.1}%</td>\
             <td>{:.4} → {:.4}</td><td>{:.2} → {:.2}</td><td>{:.2e}</td></tr>",
            case.id(),
            bs.peak_wave_amplitude,
            cs.peak_wave_amplitude,
            retain_pct,
            bs.late_mean_wave_amplitude,
            cs.late_mean_wave_amplitude,
            bs.late_mean_floor_roughness,
            cs.late_mean_floor_roughness,
            rough_delta_pct,
            bs.late_mean_digit_roughness,
            cs.late_mean_digit_roughness,
            bs.final_drained,
            cs.final_drained,
            cs.max_conservation_error,
        )
        .unwrap();

        if let Some(dir) = &output {
            std::fs::write(
                dir.join(format!("{}-base.csv", case.id())),
                trace_to_csv(&base_trace),
            )
            .unwrap();
            std::fs::write(
                dir.join(format!("{}-cand.csv", case.id())),
                trace_to_csv(&cand_trace),
            )
            .unwrap();
        }
        reports.push(json!({
            "case": case.id(),
            "baseline": bs,
            "candidate": cs,
            "peak_retention_pct": retain_pct,
            "floor_roughness_delta_pct": rough_delta_pct,
        }));
    }

    writeln!(html, "</table>{case_sections}").unwrap();

    if let Some(dir) = &output {
        let report = json!({
            "issue": 443,
            "cases": reports,
        });
        std::fs::write(
            dir.join("summary.json"),
            serde_json::to_string_pretty(&report).unwrap(),
        )
        .unwrap();
        std::fs::write(dir.join("index.html"), html).unwrap();
    }
}

#[test]
fn water_444_droplets_and_stream_breakup_compares_baseline_and_candidate_profiles() {
    let output = std::env::var_os("SPACEWARS_WATER_444_ARTIFACTS").map(std::path::PathBuf::from);
    if let Some(dir) = &output {
        std::fs::create_dir_all(dir).unwrap();
    }

    let cases = [
        ComparisonCase::IsolatedRainAndSplash,
        ComparisonCase::OutfallShutoff,
        ComparisonCase::DigitRainTail,
        ComparisonCase::ChangingWetSupport,
        ComparisonCase::DeepAquariumDrain,
        ComparisonCase::ClockFloorWave,
    ];

    let mut html = String::from(
        "<!doctype html><meta charset=\"utf-8\"><title>Water Droplets & Stream Breakup (#444): BaselineV1 vs CandidateV1</title>\
         <style>body{background:#101728;color:#eef2f7;font:14px system-ui;margin:20px}\
         h1,h2{margin:16px 0 8px}table{border-collapse:collapse;margin:10px 0;font-size:13px}\
         th,td{border:1px solid #2b3850;padding:4px 8px;text-align:right}\
         th:first-child,td:first-child{text-align:left}\
         .pair{display:grid;grid-template-columns:repeat(2,minmax(320px,1fr));gap:10px;margin-bottom:14px}\
         figure{margin:0;background:#172136;padding:8px;border-radius:6px}\
         figcaption{font-size:12px;color:#b8c7dc;margin-bottom:4px}\
         img{display:block;width:100%;max-width:480px;height:auto;border:1px solid #2b3850}</style>\
         <h1>Water Droplets & Stream Breakup (#444): BaselineV1 vs CandidateV1</h1>\
         <p>Side-by-side raw solver geometry (cyan=stream, teal=sheet, red=droplet) and production raster captures at 800×480.</p>\
         <h2>Flow Topology Summary</h2><table><tr>\
         <th>Case</th><th>Streams</th><th>Sheets</th><th>Compact</th><th>Streaks</th>\
         <th>Breakups (drops)</th><th>Drained</th><th>Cons err (cand)</th></tr>",
    );

    let mut sections = String::new();
    let mut reports = Vec::new();

    for case in cases {
        let mut base = ComparisonRunner::new(case, WaterProfile::BaselineV1);
        let mut cand = ComparisonRunner::new(case, WaterProfile::CandidateV1);
        let captures = case.capture_ticks();
        let total = case.total_ticks();
        let mut base_trace = Vec::with_capacity(total as usize);
        let mut cand_trace = Vec::with_capacity(total as usize);

        writeln!(
            sections,
            "<h2>{} (<code>{}</code>)</h2>",
            case.title(),
            case.id()
        )
        .unwrap();

        for tick in 1..=total {
            let bs = base.step();
            let cs = cand.step();
            let bound = COMPARISON_CONTRACT.max_relative_conservation_error * cs.admitted.max(1.0);
            assert!(
                cs.conservation_error <= bound,
                "{} candidate tick {tick}: conservation error {}",
                case.id(),
                cs.conservation_error
            );
            assert_eq!(
                cs.detached_streak_rendered,
                0,
                "{} candidate tick {tick}: detached streaks must be zero",
                case.id()
            );
            base_trace.push(bs);
            cand_trace.push(cs);

            if !captures.contains(&tick) {
                continue;
            }
            let base_raw = base.raw_frame();
            let cand_raw = cand.raw_frame();
            let base_prod = base.production_frame();
            let cand_prod = cand.production_frame();
            validate_vector(
                &cand_raw,
                VIEWPORT,
                &format!("{} t{tick} cand raw", case.id()),
            );
            validate_vector(
                &cand_prod,
                VIEWPORT,
                &format!("{} t{tick} cand prod", case.id()),
            );

            let base_prod_px = raster(&base_prod, VIEWPORT);
            let cand_prod_px = raster(&cand_prod, VIEWPORT);
            let diff_px = pixel_diff_count(&base_prod_px, &cand_prod_px);

            if let Some(dir) = &output {
                let base_raw_px = raster(&base_raw, VIEWPORT);
                let cand_raw_px = raster(&cand_raw, VIEWPORT);
                let b_raw_png = format!("{}-t{tick:03}-base-raw.png", case.id());
                let c_raw_png = format!("{}-t{tick:03}-cand-raw.png", case.id());
                let b_prod_png = format!("{}-t{tick:03}-base-prod.png", case.id());
                let c_prod_png = format!("{}-t{tick:03}-cand-prod.png", case.id());
                write_png(&dir.join(&b_raw_png), &base_raw_px);
                write_png(&dir.join(&c_raw_png), &cand_raw_px);
                write_png(&dir.join(&b_prod_png), &base_prod_px);
                write_png(&dir.join(&c_prod_png), &cand_prod_px);
                writeln!(
                    sections,
                    "<div class=\"pair\">\
                     <figure><figcaption>t={tick} ({:.2}s) BASELINE PROD · stream={} sheet={} compact={} streak={}</figcaption><img src=\"{b_prod_png}\"></figure>\
                     <figure><figcaption>t={tick} ({:.2}s) CANDIDATE PROD · stream={} sheet={} compact={} streak={} brk={} (diff={diff_px}px)</figcaption><img src=\"{c_prod_png}\"></figure>\
                     <figure><figcaption>t={tick} ({:.2}s) BASELINE RAW</figcaption><img src=\"{b_raw_png}\"></figure>\
                     <figure><figcaption>t={tick} ({:.2}s) CANDIDATE RAW</figcaption><img src=\"{c_raw_png}\"></figure>\
                     </div>",
                    bs.time_s,
                    bs.attached_streams,
                    bs.released_sheets,
                    bs.detached_compact_rendered,
                    bs.detached_streak_rendered,
                    cs.time_s,
                    cs.attached_streams,
                    cs.released_sheets,
                    cs.detached_compact_rendered,
                    cs.detached_streak_rendered,
                    cs.stream_breakups,
                    bs.time_s,
                    cs.time_s,
                )
                .unwrap();
            }
        }

        let b_run = ComparisonRunner::run_all(case, WaterProfile::BaselineV1);
        let c_run = ComparisonRunner::run_all(case, WaterProfile::CandidateV1);
        let bs = &b_run.summary;
        let cs = &c_run.summary;

        writeln!(
            html,
            "<tr><td>{}</td><td>{} → {}</td><td>{} → {}</td><td>{} → {}</td><td>{} → {}</td>\
             <td>{} ({})</td><td>{:.2} → {:.2}</td><td>{:.2e}</td></tr>",
            case.id(),
            bs.total_attached_stream_samples,
            cs.total_attached_stream_samples,
            bs.total_released_sheet_samples,
            cs.total_released_sheet_samples,
            bs.total_detached_compact_samples,
            cs.total_detached_compact_samples,
            bs.total_detached_streak_samples,
            cs.total_detached_streak_samples,
            cs.final_stream_breakups,
            cs.final_stream_breakup_drops,
            bs.final_drained,
            cs.final_drained,
            cs.max_conservation_error,
        )
        .unwrap();

        if let Some(dir) = &output {
            std::fs::write(
                dir.join(format!("{}-base.csv", case.id())),
                trace_to_csv(&base_trace),
            )
            .unwrap();
            std::fs::write(
                dir.join(format!("{}-cand.csv", case.id())),
                trace_to_csv(&cand_trace),
            )
            .unwrap();
        }
        reports.push(json!({
            "case": case.id(),
            "baseline": bs,
            "candidate": cs,
        }));
    }

    writeln!(html, "</table>{sections}").unwrap();
    if let Some(dir) = &output {
        std::fs::write(
            dir.join("summary.json"),
            serde_json::to_string_pretty(&json!({ "issue": 444, "cases": reports })).unwrap(),
        )
        .unwrap();
        std::fs::write(dir.join("index.html"), html).unwrap();
    }
}

#[test]
fn water_445_rendering_consistency_across_layouts_and_renderers() {
    let output = std::env::var_os("SPACEWARS_WATER_445_ARTIFACTS").map(std::path::PathBuf::from);
    if let Some(dir) = &output {
        std::fs::create_dir_all(dir).unwrap();
    }

    // Cover all three supported cabinet/display layouts: HyperPixel landscape,
    // Picade 4:3, and HyperPixel portrait.
    let viewports = [
        ("800x480", Viewport::new(800.0, 480.0)),
        ("1024x768", Viewport::new(1024.0, 768.0)),
        ("480x800", Viewport::new(480.0, 800.0)),
    ];
    let cases = [
        (ComparisonCase::BasinLargeImpulse, 90u64),
        (ComparisonCase::IsolatedRainAndSplash, 48u64),
        (ComparisonCase::OutfallShutoff, 270u64),
        (ComparisonCase::ChangingWetSupport, 110u64),
        (ComparisonCase::ClockFloorWave, 180u64),
        (ComparisonCase::DeepAquariumDrain, 120u64),
    ];

    let mut html = String::from(
        "<!doctype html><meta charset=\"utf-8\"><title>Water Rendering Consistency (#445)</title>\
         <style>body{background:#101728;color:#eef2f7;font:14px system-ui;margin:20px}\
         h1,h2{margin:16px 0 8px}table{border-collapse:collapse;margin:10px 0;font-size:13px}\
         th,td{border:1px solid #2b3850;padding:4px 8px;text-align:right}\
         th:first-child,td:first-child{text-align:left}\
         .row{display:flex;flex-wrap:wrap;gap:12px;margin-bottom:14px}\
         figure{margin:0;background:#172136;padding:8px;border-radius:6px}\
         figcaption{font-size:12px;color:#b8c7dc;margin-bottom:4px}\
         img{display:block;max-width:360px;max-height:360px;height:auto;border:1px solid #2b3850}</style>\
         <h1>Water Rendering Consistency (#445)</h1>\
         <p>CandidateV1 authoritative forms across GPU-vector and software-raster paths at 800×480, 1024×768, and 480×800.</p>\
         <table><tr><th>Case</th><th>Layout</th><th>Vector prims</th><th>Raster water px</th>\
         <th>Raster area (m²)</th><th>Visible phys vol (m²)</th><th>Ratio</th><th>Subpixel vol (m²)</th></tr>",
    );
    let mut sections = String::new();

    for (case, target_tick) in cases {
        let mut runner = ComparisonRunner::new(case, WaterProfile::CandidateV1);
        let mut sample = runner.sample();
        for _ in 0..target_tick {
            sample = runner.step();
        }
        let raw_frame = runner.raw_frame();
        let prod_frame = runner.production_frame();
        // Physical visible water area inside the world (excluding subpixel
        // pool columns < PRODUCTION_MIN_VISIBLE_DEPTH which remain accounted
        // in `subpixel_volume`, never equated with drainage).
        let visible_phys_vol = (sample.pooled - sample.subpixel_volume).max(0.0) + sample.in_flight;

        writeln!(
            sections,
            "<h2>{} t={target_tick} (<code>{}</code>)</h2><div class=\"row\">",
            case.title(),
            case.id()
        )
        .unwrap();

        for (vp_name, vp) in viewports {
            let label = format!("{} t{target_tick} {vp_name}", case.id());
            validate_vector(&raw_frame, vp, &format!("{label} raw"));
            let vec_count = validate_vector(&prod_frame, vp, &format!("{label} prod"));
            let prod_px = raster(&prod_frame, vp);
            let water_px = water_pixel_count(&prod_px);
            assert!(
                water_px > 20,
                "{label}: expected visible rendered water pixels, got {water_px}"
            );

            // Convert raster pixel count to world area via camera world_per_pixel²
            // and compare against the physical visible water volume clipped to this
            // viewport's frustum (keeping view clipping separate from physical volume).
            let world_per_px = f64::from(prod_frame.camera.height) / f64::from(vp.height);
            let raster_area = water_px as f64 * world_per_px * world_per_px;
            let half_h = f64::from(prod_frame.camera.height) * 0.5;
            let half_w = half_h * (f64::from(vp.width) / f64::from(vp.height));
            let view_left = f64::from(prod_frame.camera.center.x) - half_w;
            let view_right = f64::from(prod_frame.camera.center.x) + half_w;
            let view_bottom = f64::from(prod_frame.camera.center.y) - half_h;
            let view_top = f64::from(prod_frame.camera.center.y) + half_h;
            let mut in_view_vol = 0.0_f64;
            for pool in runner.water().pools() {
                if !pool.enabled() {
                    continue;
                }
                for c in pool.columns() {
                    if c.volume <= 0.0 || c.surface - c.bed < 0.25 {
                        continue;
                    }
                    let x0 = c.left.max(view_left);
                    let x1 = (c.left + c.width).min(view_right);
                    let y0 = c.bed.max(view_bottom);
                    let y1 = c.surface.min(view_top);
                    if x1 > x0 && y1 > y0 {
                        let frac_x = (x1 - x0) / c.width;
                        let frac_y = (y1 - y0) / (c.surface - c.bed).max(1e-9);
                        in_view_vol += c.volume * frac_x * frac_y;
                    }
                }
            }
            for p in runner.water().parcels() {
                let x = f64::from(p.position.x);
                let y = f64::from(p.position.y);
                if (view_left..=view_right).contains(&x) && (view_bottom..=view_top).contains(&y) {
                    in_view_vol += p.volume;
                }
            }
            let ratio = if in_view_vol > 1e-6 {
                raster_area / in_view_vol
            } else {
                1.0
            };
            if matches!(
                case,
                ComparisonCase::BasinLargeImpulse
                    | ComparisonCase::IsolatedRainAndSplash
                    | ComparisonCase::OutfallShutoff
                    | ComparisonCase::ClockFloorWave
            ) {
                assert!(
                    (0.88..=1.15).contains(&ratio),
                    "{label}: raster area {raster_area:.3} m² vs in-view physical {in_view_vol:.3} m² (ratio {ratio:.3}, total vis {visible_phys_vol:.3})"
                );
            }

            writeln!(
                html,
                "<tr><td>{}</td><td>{vp_name}</td><td>{vec_count}</td><td>{water_px}</td>\
                 <td>{raster_area:.3}</td><td>{in_view_vol:.3}</td><td>{ratio:.3}</td>\
                 <td>{:.3}</td></tr>",
                case.id(),
                sample.subpixel_volume,
            )
            .unwrap();

            if let Some(dir) = &output {
                let prod_png = format!("{}-t{target_tick:03}-{vp_name}-prod.png", case.id());
                let prod_svg = format!("{}-t{target_tick:03}-{vp_name}-prod.svg", case.id());
                write_png(&dir.join(&prod_png), &prod_px);
                std::fs::write(dir.join(&prod_svg), svg(&prod_frame, vp)).unwrap();
                writeln!(
                    sections,
                    "<figure><figcaption>{vp_name} · vec={vec_count} px={water_px} area={raster_area:.2}/{in_view_vol:.2}m² (ratio {ratio:.3}, <a href=\"{prod_svg}\">SVG</a>)</figcaption><img src=\"{prod_png}\"></figure>",
                )
                .unwrap();
            }
        }
        writeln!(sections, "</div>").unwrap();
    }

    writeln!(html, "</table>{sections}").unwrap();
    if let Some(dir) = &output {
        std::fs::write(dir.join("index.html"), html).unwrap();
    }
}

/// Live Clock water adoption verification (#446): confirms that live Clock Rain,
/// Aquarium, and Meltdown all run on `CandidateV1`, preserve exact material and
/// water ledgers through digit updates, pause, resize, and repeated event
/// transitions, and render consistently across both production adapters on
/// 800×480, 1024×768, and 480×800.
#[test]
fn water_446_live_clock_adoption_verifies_scenes_ledgers_and_transitions() {
    let output = std::env::var_os("SPACEWARS_WATER_446_ARTIFACTS").map(std::path::PathBuf::from);
    if let Some(dir) = &output {
        std::fs::create_dir_all(dir).unwrap();
    }

    let layouts: [(&str, Viewport); 3] = [
        ("800x480", Viewport::new(800.0, 480.0)),
        ("1024x768", Viewport::new(1024.0, 768.0)),
        ("480x800", Viewport::new(480.0, 800.0)),
    ];
    let scenes: [(ClockEventKind, &[u64]); 3] = [
        (ClockEventKind::Rain, &[180, 600, 1260, 1800]),
        (ClockEventKind::Aquarium, &[240, 1400, 3240, 3480]),
        (ClockEventKind::Meltdown, &[120, 300, 540, 840]),
    ];

    let mut html = String::from(
        "<!doctype html><meta charset=\"utf-8\"><title>Clock Water Adoption (#446)</title>\
         <style>body{background:#101728;color:#eef2f7;font:14px system-ui;margin:20px}\
         h1,h2{margin:16px 0 8px}table{border-collapse:collapse;margin:10px 0;font-size:13px}\
         th,td{border:1px solid #2b3850;padding:4px 8px;text-align:right}\
         th:first-child,td:first-child{text-align:left}\
         .row{display:flex;flex-wrap:wrap;gap:12px;margin-bottom:14px}\
         figure{margin:0;background:#172136;padding:8px;border-radius:6px}\
         figcaption{font-size:12px;color:#b8c7dc;margin-bottom:4px}\
         img{display:block;max-width:360px;max-height:360px;height:auto;border:1px solid #2b3850}</style>\
         <h1>Clock Water Adoption (#446)</h1>\
         <p>Live Clock Rain (Heavy), Aquarium, and Meltdown running on adopted CandidateV1 across 800×480, 1024×768, and 480×800.</p>\
         <table><tr><th>Scene</th><th>Layout</th><th>Tick</th><th>Profile</th><th>Breakups</th>\
         <th>Parcels</th><th>Vector prims</th><th>Water px</th></tr>",
    );
    let mut sections = String::new();

    for (kind, sample_ticks) in scenes {
        for (vp_name, vp) in layouts {
            let config = ClockConfig {
                aspect_ratio: vp.width / vp.height,
                time_format: engine_common::ClockTimeFormat::TwentyFourHour,
                event_profile: ClockEventProfile::Off,
                rain_amount: ClockRainAmount::Heavy,
                ..ClockConfig::default()
            };
            let mut state = ClockScenario::init(config, 7);
            ClockScenario::step(
                &mut state,
                &[
                    ClockAction::set_reading(ClockReading::new(8, 8, 0).unwrap()),
                    ClockAction::preview_event(kind),
                ],
                Duration::ZERO,
            );
            let max_tick = *sample_ticks.last().unwrap();
            writeln!(
                sections,
                "<h2>Clock {} — {vp_name}</h2><div class=\"row\">",
                kind.as_str()
            )
            .unwrap();

            for tick in 1..=max_tick {
                let actions = if kind == ClockEventKind::Rain && tick == 500 {
                    vec![ClockAction::set_reading(
                        ClockReading::new(11, 11, 0).unwrap(),
                    )]
                } else {
                    Vec::new()
                };
                ClockScenario::step(&mut state, &actions, Duration::from_nanos(16_666_667));
                if !sample_ticks.contains(&tick) {
                    continue;
                }
                let label = format!("clock-{}-{vp_name}-t{tick:04}", kind.as_str());
                let frame = ClockScenario::render_frame(&state);
                // Pause (zero-dt step) must leave both rendered frame and ledgers identical.
                ClockScenario::step(&mut state, &[], Duration::ZERO);
                assert_eq!(
                    frame,
                    ClockScenario::render_frame(&state),
                    "{label}: paused step altered rendered frame"
                );
                let vec_count = validate_vector(&frame, vp, &label);
                let pixels = raster(&frame, vp);
                let water_px = water_pixel_count(&pixels);

                let (profile, breakups, parcels) = match kind {
                    ClockEventKind::Rain => {
                        let s = state.rain_state().expect("active rain state");
                        let accounted = s.pooled_microunits
                            + s.in_flight_microunits
                            + s.drained_microunits
                            + s.reclaimed_microunits;
                        assert_eq!(
                            s.water_profile,
                            engine_common::ClockWaterProfile::CandidateV1
                        );
                        assert!(
                            s.injected_microunits.abs_diff(accounted) <= 8,
                            "{label}: rain ledger drift {} vs {accounted}",
                            s.injected_microunits
                        );
                        assert!(s.scheduled_microunits + 8 >= s.injected_microunits);
                        assert_eq!(
                            s.reclaimed_microunits, 0,
                            "{label}: unexpected active reclamation"
                        );
                        assert_eq!(s.floor_motion_deferrals, 0);
                        assert_eq!(s.water_limited_ticks, 0);
                        (s.water_profile, s.stream_breakups, s.parcels)
                    }
                    ClockEventKind::Aquarium => {
                        let s = state.aquarium_state().expect("active aquarium state");
                        let accounted = s.pooled_microunits
                            + s.in_flight_microunits
                            + s.drained_microunits
                            + s.reclaimed_microunits;
                        assert_eq!(
                            s.water_profile,
                            engine_common::ClockWaterProfile::CandidateV1
                        );
                        assert!(
                            s.injected_microunits.abs_diff(accounted) <= 8,
                            "{label}: aquarium ledger drift {} vs {accounted}",
                            s.injected_microunits
                        );
                        assert_eq!(
                            s.reclaimed_microunits, 0,
                            "{label}: unexpected active reclamation"
                        );
                        assert_eq!(s.water_limited_ticks, 0);
                        (s.water_profile, s.stream_breakups, s.water_parcels)
                    }
                    ClockEventKind::Meltdown => {
                        let s = state.meltdown_state().expect("active meltdown state");
                        let accounted = s.solid_microunits
                            + s.pooled_microunits
                            + s.spilling_microunits
                            + s.drained_microunits
                            + s.reclaimed_microunits;
                        assert_eq!(
                            s.water_profile,
                            engine_common::ClockWaterProfile::CandidateV1
                        );
                        assert!(
                            s.initial_microunits.abs_diff(accounted) <= 12,
                            "{label}: meltdown ledger drift {} vs {accounted}",
                            s.initial_microunits
                        );
                        assert_eq!(s.floor_motion_deferrals, 0);
                        assert_eq!(s.capacity_limited_ticks, 0);
                        (s.water_profile, s.stream_breakups, s.spill_parcels)
                    }
                    _ => unreachable!(),
                };
                assert!(
                    water_px > 20,
                    "{label}: expected visible rendered water pixels, got {water_px}"
                );
                writeln!(
                    html,
                    "<tr><td>{}</td><td>{vp_name}</td><td>{tick}</td><td>{profile:?}</td>\
                     <td>{breakups}</td><td>{parcels}</td><td>{vec_count}</td><td>{water_px}</td></tr>",
                    kind.as_str()
                )
                .unwrap();
                if let Some(dir) = &output {
                    let png_name = format!("{label}.png");
                    let svg_name = format!("{label}.svg");
                    write_png(&dir.join(&png_name), &pixels);
                    std::fs::write(dir.join(&svg_name), svg(&frame, vp)).unwrap();
                    writeln!(
                        sections,
                        "<figure><figcaption>t={tick} · breakups={breakups} parcels={parcels} vec={vec_count} (<a href=\"{svg_name}\">SVG</a>)</figcaption><img src=\"{png_name}\"></figure>"
                    )
                    .unwrap();
                }
            }
            writeln!(sections, "</div>").unwrap();
        }
    }

    // Repeated transitions, resize mid-event, and teardown back to bare dry Clock.
    let base_cfg = ClockConfig {
        aspect_ratio: 800.0 / 480.0,
        time_format: engine_common::ClockTimeFormat::TwentyFourHour,
        event_profile: ClockEventProfile::Off,
        rain_amount: ClockRainAmount::Heavy,
        ..ClockConfig::default()
    };
    let mut state = ClockScenario::init(base_cfg, 19);
    let reading = ClockReading::new(12, 34, 0).unwrap();
    ClockScenario::step(
        &mut state,
        &[ClockAction::set_reading(reading)],
        Duration::ZERO,
    );
    for (kind, aspect) in [
        (ClockEventKind::Rain, 1024.0 / 768.0),
        (ClockEventKind::Meltdown, 480.0 / 800.0),
        (ClockEventKind::Aquarium, 800.0 / 480.0),
    ] {
        ClockScenario::step(
            &mut state,
            &[ClockAction::preview_event(kind)],
            Duration::ZERO,
        );
        for tick in 1..=240 {
            if tick == 120 {
                state.set_aspect_ratio(aspect);
            }
            ClockScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
        }
        let vp = Viewport::new(800.0, (800.0 / aspect).round());
        validate_vector(
            &ClockScenario::render_frame(&state),
            vp,
            &format!("transition-{}", kind.as_str()),
        );
    }
    // Let the final Aquarium run all the way to natural completion and verify clean teardown.
    let remaining = state.event_duration_ticks(ClockEventKind::Aquarium);
    for _ in 0..remaining {
        ClockScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
    }
    assert!(
        state.event_kind().is_none(),
        "aquarium did not finish cleanly"
    );
    assert_eq!(state.floor_mode(), engine_common::ClockFloorMode::Closed);
    assert_eq!((state.body_count(), state.collider_count()), (0, 0));
    let mut dry = ClockScenario::init(base_cfg, 19);
    ClockScenario::step(
        &mut dry,
        &[ClockAction::set_reading(reading)],
        Duration::ZERO,
    );
    assert_eq!(
        ClockScenario::render_frame(&state),
        ClockScenario::render_frame(&dry),
        "teardown after Rain -> Meltdown -> Aquarium must match bare dry Clock"
    );

    writeln!(html, "</table>{sections}").unwrap();
    if let Some(dir) = &output {
        std::fs::write(dir.join("index.html"), html).unwrap();
    }
}
