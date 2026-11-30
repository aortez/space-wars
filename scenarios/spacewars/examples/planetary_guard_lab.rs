//! Headless producer for the guard fixture's acceptance scenes (#240). Prints
//! each step's time and its guards' share of it, the budget counts, the checks
//! and a replay hash, and fails if a check does or a second run from the same
//! seed differs.
use clap::{Parser, ValueEnum};
use engine_common::DirtMode;
use scenario_spacewars::guard_fixture::{
    GUARD_FIXTURE_VERSION, GuardCase, GuardFixture, GuardSample,
};
use sha2::{Digest, Sha256};
use std::{
    error::Error,
    fs,
    path::PathBuf,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, ValueEnum)]
enum Shape {
    Round,
    Angular,
}

#[derive(Parser)]
struct Args {
    #[arg(long, value_enum)]
    shape: Shape,
    /// A scene's name, such as pursuit.
    #[arg(long, value_parser = scene)]
    case: GuardCase,
    #[arg(long, default_value_t = 42)]
    seed: u64,
    /// Optional local trace evidence; never part of measured timing.
    #[arg(long)]
    output: Option<PathBuf>,
}

fn scene(name: &str) -> Result<GuardCase, String> {
    let names = GuardCase::ALL.map(GuardCase::name).join(", ");
    GuardCase::ALL
        .into_iter()
        .find(|case| case.name() == name)
        .ok_or_else(|| format!("one of {names}"))
}

/// Runs `fixture` through its scene, timing each step apart from the script
/// and the sampling around it. Gives each step's sample with its time and its
/// guards' time, in microseconds.
fn run(fixture: &mut GuardFixture) -> (Vec<GuardSample>, Vec<[f64; 2]>) {
    let microseconds = |time: Duration| time.as_secs_f64() * 1_000_000.0;
    (0..fixture.case().steps())
        .map(|_| {
            fixture.prepare_step();
            let started = Instant::now();
            fixture.step();
            let step = microseconds(started.elapsed());
            let guards = microseconds(fixture.state.last_step_metrics.guard_time);
            (fixture.sample(), [step, guards])
        })
        .unzip()
}

fn main() -> Result<(), Box<dyn Error>> {
    let args = Args::parse();
    if let Some(path) = &args.output {
        fs::create_dir(path)?;
    }
    let shape = match args.shape {
        Shape::Round => DirtMode::Round,
        Shape::Angular => DirtMode::Angular,
    };
    let mut fixture = GuardFixture::new(args.seed, shape, args.case);
    let (trace, times) = run(&mut fixture);
    let assertions = fixture.assertions(&trace);
    let bytes = serde_json::to_vec(&trace)?;
    let replay_sha256 = format!("{:x}", Sha256::digest(&bytes));
    // Rebuild from the seed, independently of the timed world's contact caches.
    let (repeated, _) = run(&mut GuardFixture::new(args.seed, shape, args.case));
    let replay_matches = bytes == serde_json::to_vec(&repeated)?;
    let result = serde_json::json!({
        "schema_version":1,"fixture":GUARD_FIXTURE_VERSION,
        "shape":match args.shape {Shape::Round=>"round",Shape::Angular=>"angular"},
        "case":args.case.name(),"seed":args.seed,"steps":trace.len(),
        "replay_matches":replay_matches,"replay_sha256":replay_sha256,
        "step_us":times.iter().map(|t|t[0]).collect::<Vec<_>>(),
        "guard_us":times.iter().map(|t|t[1]).collect::<Vec<_>>(),
        "guard_plans":trace.iter().map(|s|s.guard_plans).collect::<Vec<_>>(),
        "sight_casts":trace.iter().map(|s|s.sight_casts).collect::<Vec<_>>(),
        "rounds_fired":trace.iter().map(|s|s.fired.len()).sum::<usize>(),
        "assertions":assertions,
    });
    if let Some(path) = &args.output {
        fs::write(path.join("trace.json"), bytes)?;
        fs::write(
            path.join("result.json"),
            serde_json::to_vec_pretty(&result)?,
        )?;
    }
    println!("{}", serde_json::to_string(&result)?);
    if !replay_matches || assertions.values().any(|&v| !v) {
        return Err("a scene's check or replay failed".into());
    }
    Ok(())
}
