//! Measure `RenderFrame` size, encoding reductions, retained geometry savings,
//! host prepare/encode cost, and guest decode cost for remote seats (#879).
//!
//! No protocol or sockets live here; runs deterministic Pizza, Scorched Earth
//! and Spacewars workloads headless and writes structured summaries.

mod codec;
mod workloads;

use serde::Serialize;
use std::{
    env, fs,
    path::{Path, PathBuf},
};
use workloads::{
    SPACEWARS_SEED1, SPACEWARS_SEED2, WorkloadSummary, run_pizza_ordinary, run_pizza_peak,
    run_scorched_barrage, run_spacewars_fixture,
};

#[derive(Debug, Serialize)]
struct Report {
    arch: String,
    os: String,
    every_frame: bool,
    workloads: Vec<WorkloadSummary>,
}

fn option(args: &[String], name: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == name).map(|w| w[1].clone())
}

fn print_summary(summary: &WorkloadSummary) {
    println!("\n=== {} ===", summary.workload);
    println!("{}", summary.description);
    for phase in &summary.phases {
        println!(
            "\n  [{}] n={} entities(mean/max)={:.1}/{} prims(mean/max)={:.1}/{} hints={:.1} (hinted_polys={:.1})",
            phase.phase,
            phase.samples,
            phase.mean_entities,
            phase.max_entities,
            phase.mean_primitives,
            phase.max_primitives,
            phase.mean_hints,
            phase.mean_hinted_polygons,
        );
        println!(
            "  step(mean/p95)={:.2}/{:.2} ms | prep_local={:.2}/{:.2} ms | prep_extra={:.2}/{:.2} ms | max_px_err(compact/ret)={:.3}/{:.3}",
            phase.mean_step_us / 1000.0,
            phase.p95_step_us / 1000.0,
            phase.mean_prepare_local_us / 1000.0,
            phase.p95_prepare_local_us / 1000.0,
            phase.mean_prepare_extra_us / 1000.0,
            phase.p95_prepare_extra_us / 1000.0,
            phase.max_px_err_compact,
            phase.max_px_err_retained,
        );
        println!(
            "  {:<24} {:>9} {:>9} {:>9} {:>10} {:>10} {:>10} {:>10} {:>9}",
            "method",
            "mean B",
            "p95 B",
            "max B",
            "60Hz KiB/s",
            "enc us",
            "enc p95",
            "decE us",
            "decR us"
        );
        for m in &phase.methods {
            println!(
                "  {:<24} {:>9.0} {:>9} {:>9} {:>10.1} {:>10.1} {:>10.1} {:>10.1} {:>9.1}",
                m.method,
                m.mean_bytes,
                m.p95_bytes,
                m.max_bytes,
                m.mean_kib_s_60hz,
                m.mean_encode_us,
                m.p95_encode_us,
                m.mean_decode_expand_us,
                m.mean_decode_ref_us,
            );
        }
        if let (Some(zb), Some(zk), Some(db), Some(dk)) = (
            phase.hz30_zstd_mean_bytes,
            phase.hz30_zstd_kib_s,
            phase.hz30_delta_mean_bytes,
            phase.hz30_delta_kib_s,
        ) {
            println!(
                "  30Hz stream: retained_compact_zstd1={:.0} B ({:.1} KiB/s) | retained_compact_delta={:.0} B ({:.1} KiB/s)",
                zb, zk, db, dk
            );
        }
    }
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let workload = option(&args, "--workload").unwrap_or_else(|| "all".to_string());
    let every_frame = args.iter().any(|a| a == "--every-frame");
    let out_dir: Option<PathBuf> = option(&args, "--out").map(PathBuf::from);
    if let Some(dir) = &out_dir {
        fs::create_dir_all(dir).expect("create --out directory");
    }
    let out_ref: Option<&Path> = out_dir.as_deref();

    let mut summaries = Vec::new();
    let run = |name: &str| workload == "all" || workload == name;

    if run("pizza-500") {
        summaries.push(run_pizza_ordinary(500, 3_600, out_ref));
        summaries.push(run_pizza_peak(500, 600, out_ref));
    }
    if run("pizza-5000") {
        summaries.push(run_pizza_ordinary(5_000, 1_800, out_ref));
        summaries.push(run_pizza_peak(5_000, 180, out_ref));
    }
    if run("scorched") {
        summaries.push(run_scorched_barrage(out_ref));
    }
    if run("spacewars-seed1") {
        summaries.extend(run_spacewars_fixture(
            &SPACEWARS_SEED1,
            every_frame,
            out_ref,
        ));
    }
    if run("spacewars-seed2") {
        summaries.extend(run_spacewars_fixture(
            &SPACEWARS_SEED2,
            every_frame,
            out_ref,
        ));
    }

    if summaries.is_empty() {
        eprintln!(
            "Unknown --workload '{workload}'. Use all, pizza-500, pizza-5000, scorched, spacewars-seed1, or spacewars-seed2."
        );
        std::process::exit(2);
    }

    for s in &summaries {
        print_summary(s);
    }

    let report = Report {
        arch: env::consts::ARCH.to_string(),
        os: env::consts::OS.to_string(),
        every_frame,
        workloads: summaries,
    };
    if let Some(dir) = &out_dir {
        let json = serde_json::to_vec_pretty(&report).expect("serialize summary");
        fs::write(dir.join("summary.json"), json).expect("write summary.json");
    }
}
