//! Command-line access to the job owner used by the Training view.
use clap::{Args, Subcommand, ValueEnum};
use engine_agent::{
    c3_ship_host, creature_brains, creature_task,
    duck_analysis::{self, AnalysisConfig, AnalysisSuite},
    duck_recipe, match_bench,
    remote::{
        AttachedServer, DEFAULT_PORT, ManagedServeOptions, ManagedServer, QueueJobSpec,
        QueueJobStatus, QueueSnapshot, QueueStopConditions, RemoteClient, RemoteEvent,
        RemoteRunState, RunCardSummary, RunSeedSource, ServeOptions, WatchServeOptions,
        WatchServer, format_slice_duration, normalize_remote_addr,
    },
    trainer::{
        GenerationSummary, Phase, RunSeedMode, SmbSimBackend, TankTotals, Trainer, TrainerConfig,
    },
    training_workers::{EpisodePool, WorkerConfig},
};
use engine_common::{CoursePattern, CreatureTask};
use serde::Serialize;
use spacewars_ai::{c3::C3Genome, model::MAX_MODEL_BYTES};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

mod tank_bench;

#[derive(Debug, Subcommand)]
pub(super) enum Command {
    /// Start a population and write one JSON record per completed generation.
    Train {
        #[arg(value_enum)]
        recipe: Recipe,
        /// Directory for checkpoints, genomes, replays and generation history.
        #[arg(long)]
        out: PathBuf,
        /// External `.nes` ROM image path for user-supplied NES recipes (e.g. `nes-smb`, `nes-contra`).
        #[arg(long, value_name = "PATH")]
        rom: Option<PathBuf>,
        #[arg(long)]
        seed: Option<u64>,
        #[arg(long)]
        generations: Option<u32>,
        #[arg(long)]
        workers: Option<usize>,
        /// Start from a compatible genome file or a content ID in --genome-dir.
        #[arg(long, value_name = "FILE_OR_ID", conflicts_with_all = ["start_from_run", "start_from_champion"])]
        start_from: Vec<String>,
        #[arg(long, requires = "start_from")]
        genome_dir: Option<PathBuf>,
        /// Seed the new run with the kept population from an existing compatible run directory.
        #[arg(long, value_name = "RUN_DIR", conflicts_with = "start_from_champion")]
        start_from_run: Option<PathBuf>,
        /// Seed slot 0 with the validated champion from an existing compatible run directory.
        #[arg(long, value_name = "RUN_DIR")]
        start_from_champion: Option<PathBuf>,
        /// Return after this many generations, leaving the run resumable.
        #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
        stop_after: Option<u32>,
        #[command(flatten)]
        serve_args: AttachServeArgs,
        #[command(flatten)]
        settings: Settings,
    },
    /// Continue an exact checkpoint from the same engine build.
    Resume {
        directory: PathBuf,
        /// Optional external `.nes` ROM path override (e.g. for `nes-smb` / `nes-contra` runs).
        #[arg(long, value_name = "PATH")]
        rom: Option<PathBuf>,
        #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
        stop_after: Option<u32>,
        #[command(flatten)]
        serve_args: AttachServeArgs,
    },
    /// Run a persistent headless trainer daemon that remote UI heads can attach to.
    Serve {
        /// Default training task when starting a fresh run (`duck-clock`, `crow-clock`, `tank-clock`, `spaceling`, `ship-spacewars`, `nes-falling`, `nes-smb`, or `nes-contra`).
        #[arg(long, value_enum, default_value_t = Recipe::DuckClock)]
        recipe: Recipe,
        /// Root directory where managed runs (`run-*`) and `last-run` are stored.
        #[arg(long)]
        root: PathBuf,
        /// Optional external `.nes` ROM image path for user-supplied NES managed runs (e.g. `nes-smb`, `nes-contra`).
        #[arg(long, value_name = "PATH")]
        rom: Option<PathBuf>,
        /// Additional run directories or parent folders to expose alongside the managed run.
        #[arg(long = "watch-dir")]
        watch_dirs: Vec<PathBuf>,
        /// TCP listen address (`host:port`, default `0.0.0.0:7878`).
        #[arg(long, default_value = "0.0.0.0:7878")]
        bind: String,
        /// Display name advertised over mDNS and shown in attached heads. Defaults to hostname.
        #[arg(long)]
        name: Option<String>,
        /// Advertise `_spacewars-trainer._tcp` via Avahi mDNS when available.
        #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
        advertise: bool,
        /// Reject control and edit commands from attached heads (view-only server).
        #[arg(long)]
        read_only: bool,
        /// Resume `last-run` (or start a fresh run with the configured settings) on boot.
        #[arg(long)]
        auto_start: bool,
        #[arg(long)]
        seed: Option<u64>,
        #[arg(long)]
        generations: Option<u32>,
        #[arg(long)]
        workers: Option<usize>,
        #[command(flatten)]
        settings: Settings,
    },
    /// Watch one or more existing live background or saved run directories over TCP
    /// without acquiring `worker.lock` or interrupting running jobs.
    Watch {
        /// Run directories or parent folders containing run subdirectories.
        #[arg(required = true)]
        paths: Vec<PathBuf>,
        /// TCP listen address (`host:port`, default `0.0.0.0:7878`).
        #[arg(long, default_value = "0.0.0.0:7878")]
        bind: String,
        /// Display name advertised over mDNS and shown in attached heads. Defaults to hostname.
        #[arg(long)]
        name: Option<String>,
        /// Advertise `_spacewars-trainer._tcp` via Avahi mDNS when available.
        #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
        advertise: bool,
        /// Disallow next-generation Steer edits on watched live runs (strictly view-only).
        #[arg(long)]
        read_only: bool,
    },
    /// Score the last saved champion, scripted duck and random play on both
    /// doors of qualification courses, which no run trains or checks on.
    Evaluate {
        directory: PathBuf,
        /// Override evaluation task (enables cross-body transfer tests for compatible
        /// genome bindings, such as evaluating a Clock Duck genome on `spaceling` or `nes-falling`).
        #[arg(long, value_enum)]
        task: Option<Recipe>,
        /// Optional external `.nes` ROM image path for user-supplied NES evaluation (e.g. `nes-smb`, `nes-contra`).
        #[arg(long, value_name = "PATH")]
        rom: Option<PathBuf>,
        /// Saved genome file or ID in the run's store. Defaults to the latest champion.
        #[arg(long, value_name = "FILE_OR_ID")]
        genome: Option<String>,
        /// Restrict the held-out suite to this course pattern.
        #[arg(long, value_parser = pattern)]
        pattern: Option<CoursePattern>,
        /// Independent suite seed. Use a fresh seed for final qualification.
        #[arg(long, default_value_t = 1)]
        seed: u64,
        /// Number of mirrored pairs per policy.
        #[arg(long, default_value_t = 4)]
        cases: usize,
        /// Fixed worker count. Omit to use the normal CPU target.
        #[arg(long)]
        workers: Option<usize>,
    },
    /// Propose an edit for the job's next generation boundary.
    Edit {
        directory: PathBuf,
        /// Raise or adjust the run's generation limit (up to 100000; cannot go below completed).
        #[arg(long)]
        generations: Option<u32>,
        #[command(flatten)]
        settings: Settings,
    },
    /// Analyze trained vs. untrained behavior, sensory reliance, weight drift,
    /// and population diversity across one or more saved runs (read-only).
    Analyze {
        /// One or more local training run directories, or remote run names/labels when `--remote` is set.
        #[arg(required = true)]
        directories: Vec<PathBuf>,
        /// Run analysis on a remote `engine-agent serve` daemon (`host` or `host:port`) instead of reading local directories.
        #[arg(long)]
        remote: Option<String>,
        /// Optional external `.nes` ROM image path for user-supplied NES analysis (e.g. `nes-smb`, `nes-contra`).
        #[arg(long, value_name = "PATH")]
        rom: Option<PathBuf>,
        /// Restrict the held-out suite to a single course pattern.
        #[arg(long, value_parser = pattern, conflicts_with = "suite")]
        pattern: Option<CoursePattern>,
        /// Course suite preset when `--pattern` is not specified.
        #[arg(long, value_enum, default_value_t = AnalyzeSuiteArg::Auto)]
        suite: AnalyzeSuiteArg,
        /// Independent qualification seed.
        #[arg(long, default_value_t = 1)]
        seed: u64,
        /// Mirrored course pairs per evaluated pattern.
        #[arg(long, default_value_t = 4)]
        cases: usize,
        /// Stratified sample size from the kept breeding population (`0` = all).
        #[arg(long, default_value_t = 12)]
        population_sample: usize,
        /// Number of historical archived champions to evaluate (`0` = skip).
        #[arg(long, default_value_t = 5)]
        archive_points: usize,
        /// Number of independent untrained C3 random baselines to pool.
        #[arg(long, default_value_t = 5)]
        untrained: usize,
        /// Shared probe observations for sensory sensitivity and action diversity.
        #[arg(long, default_value_t = 128)]
        probes: usize,
        /// Output format (`table` renders Markdown tables; `json` writes full structured data).
        #[arg(long, value_enum, default_value_t = OutputFormat::Table)]
        format: OutputFormat,
        /// Fixed worker count. Omit to use the normal CPU target.
        #[arg(long)]
        workers: Option<usize>,
        /// Skip whole-episode closed-loop champion lesion knockouts.
        #[arg(long)]
        no_lesions: bool,
    },
    /// Manage the named C3 creature brain library used by live scenarios.
    Brain {
        #[command(subcommand)]
        action: BrainCommand,
    },
    /// Manage the FIFO training job queue on a remote `engine-agent serve` daemon.
    Queue {
        /// Remote trainer address (`host` or `host:port`). Defaults to
        /// `SPACEWARS_TRAINING_REMOTE` or `127.0.0.1:7878`.
        #[arg(long, global = true)]
        remote: Option<String>,
        #[command(subcommand)]
        action: QueueCommand,
    },
    /// Play a saved tank from both sides against the scripted Scorched Earth or Clock bots.
    TankBench(tank_bench::Options),
    /// Run parallel headless 1v1 Spacewars matches (seat-swapped per seed) to benchmark
    /// a C3 ship brain or bot controller against other bots and diff against a saved baseline.
    MatchBench {
        /// Candidate bot controller (`c3-ship`, `recovery-v1`, `learned-flight-v1`, `value-v13`,
        /// `mission-v12`, `planner-bot`, or `legacy-bot`).
        #[arg(long, default_value = "c3-ship")]
        candidate: String,
        /// One or more opponent bot controllers (comma-separated or repeated; defaults to
        /// `recovery-v1,learned-flight-v1`).
        #[arg(long = "opponent", value_delimiter = ',', default_values_t = vec!["recovery-v1".to_string(), "learned-flight-v1".to_string()])]
        opponents: Vec<String>,
        /// C3 ship brain slug, genome ID, `builtin:<slug>`, or file path for `c3-ship` candidate.
        /// Defaults to the highest-generation `SpacewarsShip` brain in the local library.
        #[arg(long)]
        brain: Option<String>,
        /// Optional C3 ship brain specifier when an opponent is also `c3-ship` (brain vs brain).
        #[arg(long)]
        opponent_brain: Option<String>,
        /// Override the C3 brain library directory. Defaults to `<config-dir>/training/creature-brains`.
        #[arg(long)]
        library: Option<PathBuf>,
        /// Hand `weapons_free` combat orders back to scripted `MissionBot` so C3 flies nav + landing only.
        #[arg(long)]
        no_c3_combat: bool,
        /// Seed range or list (e.g. `1..=6`, `1,2,3`). Each seed runs twice (swapped seats).
        #[arg(long, default_value = "1..=6")]
        seeds: String,
        /// Simulated match length limit in seconds (`0` for unlimited).
        #[arg(long, default_value_t = 180)]
        seconds: u64,
        /// Omit the government tank garrison (pure ship-vs-ship transfer, capture, and combat).
        #[arg(long)]
        no_garrison: bool,
        /// Enable Planetary Start (both pilots build and launch rockets from scratch).
        #[arg(long)]
        planetary: bool,
        /// Parallel worker threads. Defaults to rayon's thread pool.
        #[arg(long)]
        workers: Option<usize>,
        /// Output format (`table` renders a summary + optional baseline delta; `json` prints full JSON).
        #[arg(long, value_enum, default_value_t = OutputFormat::Table)]
        format: OutputFormat,
        /// Save the full structured JSON report to this path for later `--baseline` comparisons.
        #[arg(long, value_name = "PATH")]
        json_out: Option<PathBuf>,
        /// Compare against a previously saved JSON report and print inline deltas.
        #[arg(long, value_name = "PATH")]
        baseline: Option<PathBuf>,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub(super) enum QueueDirection {
    Up,
    Down,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub(super) enum ToggleArg {
    On,
    Off,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub(super) enum QueueModeArg {
    Equal,
    Priority,
}

#[derive(Debug, Subcommand)]
pub(super) enum QueueCommand {
    /// Print active, queued, and recent completed jobs on the remote trainer.
    List {
        #[arg(long, value_enum, default_value_t = OutputFormat::Table)]
        format: OutputFormat,
    },
    /// List discoverable training runs in the remote trainer's catalog (active, managed, and archived).
    Runs {
        #[arg(long, value_enum, default_value_t = OutputFormat::Table)]
        format: OutputFormat,
    },
    /// Inspect generation history, curriculum tier transitions, promotion cadence, and behavior for a remote run.
    Inspect {
        /// Run name in the remote catalog, queue label (e.g. `smb-v1`), numeric queue ID, or server run path.
        run: String,
        /// Number of most recent generations to include in the frontier tail (`1..=50`).
        #[arg(long, default_value_t = 5, value_parser = clap::value_parser!(u32).range(1..=50))]
        last: u32,
        #[arg(long, value_enum, default_value_t = OutputFormat::Table)]
        format: OutputFormat,
    },
    /// Append a new training run to the end of the FIFO queue.
    AddTrain {
        #[arg(value_enum)]
        recipe: Recipe,
        /// Friendly label / slug for this queued job (also usable as seed/resume target by later jobs).
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        seed: Option<u64>,
        #[arg(long)]
        generations: Option<u32>,
        #[arg(long)]
        workers: Option<usize>,
        /// Seed population from a named catalog run or earlier queued job label.
        #[arg(
            long,
            value_name = "RUN_OR_LABEL",
            conflicts_with = "start_from_champion"
        )]
        start_from_run: Option<String>,
        /// Seed slot 0 with the champion from a named catalog run or earlier queued job label.
        #[arg(long, value_name = "RUN_OR_LABEL")]
        start_from_champion: Option<String>,
        /// Optional early stop: maximum active wall-clock minutes.
        #[arg(long)]
        max_minutes: Option<u32>,
        /// Optional early stop: generations without a champion promotion.
        #[arg(long)]
        stagnation_limit: Option<u32>,
        /// Optional early stop: stop once curriculum reaches at least this tier index.
        #[arg(long)]
        target_tier: Option<u8>,
        /// Run `engine-agent analyze` automatically when this job finishes and save under `<root>/reports/`.
        #[arg(long)]
        auto_analyze: bool,
        /// Optional external `.nes` ROM image path for user-supplied NES jobs (e.g. `nes-smb`, `nes-contra`).
        #[arg(long, value_name = "PATH")]
        rom: Option<PathBuf>,
        #[command(flatten)]
        settings: Settings,
    },
    /// Append a resume/extension job for an existing run directory, catalog name, or earlier queue label.
    AddResume {
        /// Run name in the server catalog, earlier queue job label, or absolute run path on the server.
        run: String,
        #[arg(long)]
        name: Option<String>,
        /// New absolute generation cap (mutually exclusive with `--add-generations`).
        #[arg(long, conflicts_with = "add_generations")]
        generations: Option<u32>,
        /// Relative extra generations to add on top of the run's completed generations.
        #[arg(long)]
        add_generations: Option<u32>,
        /// Optional early stop: maximum active wall-clock minutes.
        #[arg(long)]
        max_minutes: Option<u32>,
        /// Optional early stop: generations without a champion promotion.
        #[arg(long)]
        stagnation_limit: Option<u32>,
        /// Optional early stop: stop once curriculum reaches at least this tier index.
        #[arg(long)]
        target_tier: Option<u8>,
        /// Run `engine-agent analyze` automatically when this job finishes and save under `<root>/reports/`.
        #[arg(long)]
        auto_analyze: bool,
    },
    /// Remove a pending queued job by numeric ID.
    Remove { id: u64 },
    /// Move an active or queued job earlier (`up`) or later (`down`) in FIFO order.
    Move {
        id: u64,
        #[arg(value_enum)]
        direction: QueueDirection,
        #[arg(long, default_value_t = 1)]
        steps: u32,
    },
    /// Abort the in-progress generation immediately when a reorder yield or end-live is pending.
    SwitchNow,
    /// Cancel a pending reorder yield by moving the live job back to the front of the queue.
    CancelSwitch,
    /// Gracefully end/skip the active job after its current generation and advance FIFO.
    Skip,
    /// Hold queue auto-advancement after the current job finishes (`on` / `off`).
    PauseAfter {
        #[arg(value_enum)]
        state: ToggleArg,
    },
    /// Configure top-N active window (`--slots 1` = FIFO, `2..=16` = time-slice) and wall-clock slice length.
    Schedule {
        /// Number of top queue slots in the active rotation window (`1` = strict FIFO, `2..=16` = round-robin).
        #[arg(long)]
        slots: Option<u8>,
        /// Wall-clock time slice in minutes per turn (mutually exclusive with `--slice-seconds`).
        #[arg(long, conflicts_with = "slice_seconds")]
        slice_minutes: Option<u32>,
        /// Wall-clock time slice in seconds per turn (mutually exclusive with `--slice-minutes`).
        #[arg(long)]
        slice_seconds: Option<u32>,
        /// How wall-clock time is divided among active slots (`equal` round-robin or `priority` 75/25 & 50/25/rest).
        #[arg(long, value_enum)]
        mode: Option<QueueModeArg>,
    },
    /// Pause an individual queue job in place (skips it during rotation; yields if currently live).
    Pause { id: u64 },
    /// Resume a paused queue job so it participates in rotation again.
    Resume { id: u64 },
    /// Clear all pending queued jobs without interrupting the active job.
    Clear,
    /// Remove finished, stopped, skipped, cancelled, and failed jobs from queue history.
    Prune,
}

#[derive(Debug, Subcommand)]
pub(super) enum BrainCommand {
    /// Promote a training run's champion (or a specific genome file/ID) into the C3 brain library.
    Promote {
        /// Saved training run directory containing `checkpoint.json` and `genomes/`,
        /// or (with `--remote`) a remote run name, queue label (e.g. `ship-v5`), or job ID (`#35`).
        run_dir: PathBuf,
        /// Pull the latest champion from a remote trainer daemon (e.g. `framework.local:7878`)
        /// instead of reading a local run directory.
        #[arg(long, value_name = "HOST:PORT")]
        remote: Option<String>,
        /// Human-friendly name for this brain (also derives its slug).
        #[arg(long)]
        name: String,
        /// Optional genome file path or ID within the run. Defaults to the latest champion.
        #[arg(long, value_name = "FILE_OR_ID")]
        genome: Option<String>,
        /// Override the C3 brain library directory. Defaults to `<config-dir>/training/creature-brains`.
        #[arg(long)]
        library: Option<PathBuf>,
        /// Write directly to an explicit `.json` or `.json.zst` file (or `-` for stdout)
        /// instead of the library directory.
        #[arg(long, value_name = "PATH")]
        out: Option<PathBuf>,
        /// Write zstd-compressed `.json.zst` (implied when `--out` ends with `.json.zst`).
        #[arg(long)]
        compress: bool,
        /// Optional notes describing this brain.
        #[arg(long)]
        notes: Option<String>,
        /// Replace an existing brain with the same slug.
        #[arg(long)]
        overwrite: bool,
    },
    /// List saved C3 creature brains in the library.
    List {
        /// Override the C3 brain library directory.
        #[arg(long)]
        library: Option<PathBuf>,
        /// Output format (`table` or `json`).
        #[arg(long, value_enum, default_value_t = OutputFormat::Table)]
        format: OutputFormat,
    },
    /// Print metadata and contract details for a single saved C3 creature brain.
    Show {
        /// Brain slug or genome ID (full or >= 8 hex prefix).
        brain: String,
        /// Override the C3 brain library directory.
        #[arg(long)]
        library: Option<PathBuf>,
    },
    /// Delete a saved C3 creature brain by slug.
    Delete {
        /// Brain slug to remove.
        slug: String,
        /// Override the C3 brain library directory.
        #[arg(long)]
        library: Option<PathBuf>,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub(super) enum AnalyzeSuiteArg {
    Auto,
    #[value(name = "2d")]
    Curriculum2d,
    #[value(name = "1d")]
    Classic1d,
    #[value(name = "clock-crow")]
    ClockCrow,
    #[value(name = "clock-tank")]
    ClockTank,
    #[value(name = "spaceling")]
    Spaceling,
    #[value(name = "spacewars-ship")]
    SpacewarsShip,
    #[value(name = "nes-falling")]
    NesFalling,
    #[value(name = "nes-smb")]
    NesSmb,
    #[value(name = "nes-smb-gym")]
    NesSmbGym,
    #[value(name = "nes-contra")]
    NesContra,
    #[value(name = "nes-smb2")]
    NesSmb2,
    #[value(name = "nes-bubble-bobble")]
    NesBubbleBobble,
    #[value(name = "nes-smb3")]
    NesSmb3,
    #[value(name = "nes-life-force")]
    NesLifeForce,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub(super) enum OutputFormat {
    Table,
    Json,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub(super) enum Recipe {
    DuckClock,
    CrowClock,
    TankClock,
    Spaceling,
    ShipSpacewars,
    NesFalling,
    NesSmb,
    NesSmbGym,
    NesContra,
    NesSmb2,
    NesBubbleBobble,
    NesSmb3,
    NesLifeForce,
}

impl Recipe {
    const fn task(self) -> CreatureTask {
        match self {
            Self::DuckClock => CreatureTask::ClockDuck,
            Self::CrowClock => CreatureTask::ClockCrow,
            Self::TankClock => CreatureTask::ClockTank,
            Self::Spaceling => CreatureTask::Spaceling,
            Self::ShipSpacewars => CreatureTask::SpacewarsShip,
            Self::NesFalling => CreatureTask::NesFalling,
            Self::NesSmb => CreatureTask::NesSmb,
            Self::NesSmbGym => CreatureTask::NesSmbGym,
            Self::NesContra => CreatureTask::NesContra,
            Self::NesSmb2 => CreatureTask::NesSmb2,
            Self::NesBubbleBobble => CreatureTask::NesBubbleBobble,
            Self::NesSmb3 => CreatureTask::NesSmb3,
            Self::NesLifeForce => CreatureTask::NesLifeForce,
        }
    }
}

fn pattern(value: &str) -> Result<CoursePattern, String> {
    CoursePattern::parse_slug(value).ok_or_else(|| {
        format!(
            "Unknown pattern '{value}'. Choose platforms, terraces, two-jump, shortcut, parkour, steps, overhangs, forks, parkour-2d, dense-2d, tanks, crow-flight, crow-perches, crow-digits, crow-forage, tank-patrol, tank-range, tank-hills, tank-cover, tank-digits, tank-duel, spaceling-footing, spaceling-gaps, spaceling-jetpack, spaceling-recovery, spaceling-carry, ship-flight, ship-terrain, ship-landing, ship-gunnery, ship-dogfight, falling-survive, falling-arcade, falling-night, falling-turbo, smb-1-1..smb-full-game, contra-1..contra-full-game, smb2-1-1..smb2-full-game, bb-r1..bb-full-run, smb3-1-1..smb3-full-game, or lf-1..lf-full-2p."
        )
    })
}

#[derive(Debug, Default, Args)]
pub(super) struct AttachServeArgs {
    /// Expose this CLI training run to remote UI heads (optional `host:port`, default `0.0.0.0:7878`).
    #[arg(long, num_args = 0..=1, default_missing_value = "0.0.0.0:7878", value_name = "ADDR")]
    serve: Option<String>,
    /// Display name advertised when `--serve` is active. Defaults to hostname.
    #[arg(long, requires = "serve")]
    serve_name: Option<String>,
    /// Advertise `_spacewars-trainer._tcp` over Avahi mDNS when `--serve` is active.
    #[arg(long, requires = "serve", default_value_t = true, action = clap::ArgAction::Set)]
    serve_advertise: bool,
    /// Make attached heads read-only when `--serve` is active.
    #[arg(long, requires = "serve")]
    serve_read_only: bool,
}

impl AttachServeArgs {
    fn into_options(self) -> Result<Option<ServeOptions>, String> {
        let Some(bind) = self.serve else {
            return Ok(None);
        };
        let normalized = if bind.contains(':') {
            bind
        } else {
            normalize_remote_addr(&bind)?
        };
        Ok(Some(ServeOptions {
            bind: normalized,
            host_name: self.serve_name,
            advertise_mdns: self.serve_advertise,
            read_only: self.serve_read_only,
        }))
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub(super) enum SmbSimArg {
    Nes,
    Sketch,
}

impl From<SmbSimArg> for SmbSimBackend {
    fn from(value: SmbSimArg) -> Self {
        match value {
            SmbSimArg::Nes => Self::Nes,
            SmbSimArg::Sketch => Self::Sketch,
        }
    }
}

#[derive(Debug, Default, Args)]
pub(super) struct Settings {
    /// Genomes kept each generation. Each generation also scores as many children.
    #[arg(long)]
    population: Option<usize>,
    /// Weights each child changes by N(0, sigma).
    #[arg(long)]
    perturbations: Option<usize>,
    /// Weights each child redraws from N(0, 2 sigma).
    #[arg(long)]
    resets: Option<usize>,
    #[arg(long)]
    sigma: Option<f32>,
    /// Raise the mutation while the champion goes without improving.
    #[arg(long)]
    adaptive_mutation: Option<bool>,
    #[arg(long)]
    tournament: Option<usize>,
    #[arg(long)]
    cases_per_generation: Option<usize>,
    /// Comma-separated course patterns.
    #[arg(long, value_delimiter = ',', value_parser = pattern)]
    case_mix: Option<Vec<CoursePattern>>,
    /// Automatically graduate through curriculum tiers (steps -> dense-2d -> tanks) at >= 75% exits.
    #[arg(long)]
    auto_curriculum: Option<bool>,
    /// Soft machine CPU target (%) when running with automatic workers (`workers = 0`).
    #[arg(long, value_parser = clap::value_parser!(u8).range(1..=100))]
    target_cpu: Option<u8>,
    /// Number of semi-isolated island demes (`1` disables islands).
    #[arg(long)]
    islands: Option<usize>,
    /// Simulator backend for `nes-smb-gym` population scoring (`nes` default, `sketch` opt-in).
    #[arg(long, value_enum)]
    smb_sim: Option<SmbSimArg>,
}

impl Settings {
    fn apply(self, config: &mut TrainerConfig) {
        if let Some(n) = self.population {
            config.population = n;
        }
        if let Some(n) = self.perturbations {
            config.perturbations = n;
        }
        if let Some(n) = self.resets {
            config.resets = n;
        }
        if let Some(sigma) = self.sigma {
            config.sigma = sigma;
        }
        if let Some(adaptive) = self.adaptive_mutation {
            config.adaptive_mutation = adaptive;
        }
        if let Some(n) = self.tournament {
            config.tournament = n;
        }
        if let Some(n) = self.cases_per_generation {
            config.cases_per_generation = n;
        }
        if let Some(mix) = self.case_mix {
            config.case_mix = mix;
        }
        if let Some(auto) = self.auto_curriculum {
            config.auto_curriculum = auto;
            if auto
                && config
                    .case_mix
                    .iter()
                    .all(|p| p.curriculum_tier().is_none())
            {
                config.case_mix = vec![config.task.default_pattern()];
            }
        }
        if let Some(target_cpu) = self.target_cpu {
            config.target_cpu_percent = target_cpu;
        }
        if let Some(islands) = self.islands {
            config.islands = islands;
        }
        if let Some(smb_sim) = self.smb_sim {
            config.smb_sim = smb_sim.into();
        }
    }
}

fn warm_genome(value: &str, store: &Path) -> Result<C3Genome, Box<dyn std::error::Error>> {
    let is_id = value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit());
    let path = if is_id {
        store.join(format!("{value}.json"))
    } else {
        PathBuf::from(value)
    };
    let mut bytes = Vec::new();
    File::open(&path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .take(MAX_MODEL_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    let genome = C3Genome::from_json(&bytes)?;
    if is_id && value != genome.id() {
        return Err(format!("Stored genome {value} differs from its content identity").into());
    }
    Ok(genome)
}

fn advance(
    mut trainer: Trainer,
    stop_after: Option<u32>,
    serve_options: Option<ServeOptions>,
) -> Result<(), Box<dyn std::error::Error>> {
    let start_completed = trainer.completed();
    let target_until = |t: &Trainer| {
        let limit = t.effective_generations();
        match stop_after {
            Some(n) => start_completed.saturating_add(n).min(limit),
            None => limit,
        }
    };
    let server = match serve_options {
        Some(opts) => {
            let s = AttachedServer::start(opts)?;
            s.attach_trainer(&trainer)?;
            eprintln!(
                "Serving live Clock duck training '{}' on {}",
                s.host_name(),
                s.local_addr()
            );
            Some(s)
        }
        None => None,
    };
    let mut out = io::stdout().lock();
    while trainer.completed() < target_until(&trainer) {
        if let Some(ref s) = server
            && !s.wait_between_generations()
        {
            break;
        }
        if trainer.completed() >= target_until(&trainer) {
            break;
        }
        let generation = if let Some(ref s) = server {
            let workers = trainer.worker_control();
            match trainer.run_generation_live(|gen_num, cfg, latest| {
                s.on_scoring(gen_num, cfg.clone(), workers.clone(), latest);
            }) {
                Ok(gen_rec) => {
                    s.on_finished(&gen_rec);
                    gen_rec
                }
                Err(err) => {
                    s.on_failed(err.clone());
                    return Err(err.into());
                }
            }
        } else {
            trainer.run_generation()?
        };
        serde_json::to_writer(&mut out, generation.summary())?;
        writeln!(out)?;
        out.flush()?;
    }
    if let Some(s) = server {
        if trainer.completed() >= trainer.effective_generations() {
            s.on_complete();
        }
        s.shutdown();
    }
    Ok(())
}

pub(super) fn run(command: Command) -> Result<(), Box<dyn std::error::Error>> {
    match command {
        Command::Train {
            recipe,
            out,
            rom,
            seed,
            generations,
            workers,
            start_from,
            genome_dir,
            start_from_run,
            start_from_champion,
            stop_after,
            serve_args,
            settings,
        } => {
            let mut config = match recipe {
                Recipe::DuckClock => TrainerConfig::default(),
                Recipe::CrowClock => TrainerConfig::clock_crow(),
                Recipe::TankClock => TrainerConfig::clock_tank(),
                Recipe::Spaceling => TrainerConfig::spaceling(),
                Recipe::ShipSpacewars => TrainerConfig::spacewars_ship(),
                Recipe::NesFalling => TrainerConfig::nes_falling(),
                Recipe::NesSmb => TrainerConfig::nes_smb(rom),
                Recipe::NesSmbGym => TrainerConfig::nes_smb_gym(rom),
                Recipe::NesContra => TrainerConfig::nes_contra(rom),
                Recipe::NesSmb2 => TrainerConfig::nes_smb2(rom),
                Recipe::NesBubbleBobble => TrainerConfig::nes_bubble_bobble(rom),
                Recipe::NesSmb3 => TrainerConfig::nes_smb3(rom),
                Recipe::NesLifeForce => TrainerConfig::nes_life_force(rom),
            };
            if let Some(seed) = seed {
                config.seed = seed;
            }
            if let Some(n) = generations {
                config.generations = n;
            }
            if let Some(n) = workers {
                config.workers = n;
            }
            let explicit_mix = settings.case_mix.is_some();
            settings.apply(&mut config);
            let seeds = if let Some(dir) = start_from_run {
                let data = Trainer::load_seed_from_run(
                    &dir,
                    engine_agent::trainer::RunSeedMode::Population,
                    config.population,
                )?;
                if !explicit_mix {
                    Trainer::apply_run_seed_tier(
                        &mut config,
                        &data,
                        engine_agent::trainer::RunSeedMode::Population,
                    );
                }
                data.genomes
            } else if let Some(dir) = start_from_champion {
                Trainer::load_seed_from_run(
                    &dir,
                    engine_agent::trainer::RunSeedMode::Champion,
                    config.population,
                )?
                .genomes
            } else {
                let store = genome_dir.unwrap_or_else(|| PathBuf::from("genomes"));
                start_from
                    .iter()
                    .map(|value| warm_genome(value, &store))
                    .collect::<Result<Vec<_>, _>>()?
            };
            let serve_options = serve_args.into_options()?;
            advance(
                Trainer::seeded(config, out, seeds)?,
                stop_after,
                serve_options,
            )
        }
        Command::Resume {
            directory,
            rom,
            stop_after,
            serve_args,
        } => {
            let serve_options = serve_args.into_options()?;
            advance(
                Trainer::resume_with_rom(directory, rom)?,
                stop_after,
                serve_options,
            )
        }
        Command::Serve {
            recipe,
            root,
            rom,
            watch_dirs,
            bind,
            name,
            advertise,
            read_only,
            auto_start,
            seed,
            generations,
            workers,
            settings,
        } => {
            let mut default_config = match recipe {
                Recipe::DuckClock => TrainerConfig::curriculum_2d(),
                Recipe::CrowClock => TrainerConfig::clock_crow(),
                Recipe::TankClock => TrainerConfig::clock_tank(),
                Recipe::Spaceling => TrainerConfig::spaceling(),
                Recipe::ShipSpacewars => TrainerConfig::spacewars_ship(),
                Recipe::NesFalling => TrainerConfig::nes_falling(),
                Recipe::NesSmb => TrainerConfig::nes_smb(rom),
                Recipe::NesSmbGym => TrainerConfig::nes_smb_gym(rom),
                Recipe::NesContra => TrainerConfig::nes_contra(rom),
                Recipe::NesSmb2 => TrainerConfig::nes_smb2(rom),
                Recipe::NesBubbleBobble => TrainerConfig::nes_bubble_bobble(rom),
                Recipe::NesSmb3 => TrainerConfig::nes_smb3(rom),
                Recipe::NesLifeForce => TrainerConfig::nes_life_force(rom),
            };
            default_config.generations = 25_000;
            if let Some(seed) = seed {
                default_config.seed = seed;
            }
            if let Some(n) = generations {
                default_config.generations = n;
            }
            if let Some(n) = workers {
                default_config.workers = n;
            }
            settings.apply(&mut default_config);
            default_config.validate()?;
            match default_config.task {
                CreatureTask::NesSmb => {
                    let _ = engine_agent::nes_training::smb::resolve_rom_for_run(
                        default_config.rom_path.as_deref(),
                        None,
                        default_config.rom_identity.as_deref(),
                    )?;
                }
                CreatureTask::NesSmbGym => {
                    let _ = engine_agent::nes_training::smb::resolve_gym_rom_for_run(
                        default_config.rom_path.as_deref(),
                        None,
                        default_config.rom_identity.as_deref(),
                    )?;
                }
                CreatureTask::NesContra => {
                    let _ = engine_agent::nes_training::contra::resolve_rom_for_run(
                        default_config.rom_path.as_deref(),
                        None,
                        default_config.rom_identity.as_deref(),
                    )?;
                }
                CreatureTask::NesSmb2 => {
                    let _ = engine_agent::nes_training::smb2::resolve_rom_for_run(
                        default_config.rom_path.as_deref(),
                        None,
                        default_config.rom_identity.as_deref(),
                    )?;
                }
                CreatureTask::NesBubbleBobble => {
                    let _ = engine_agent::nes_training::bubble_bobble::resolve_rom_for_run(
                        default_config.rom_path.as_deref(),
                        None,
                        default_config.rom_identity.as_deref(),
                    )?;
                }
                CreatureTask::NesSmb3 => {
                    let _ = engine_agent::nes_training::smb3::resolve_rom_for_run(
                        default_config.rom_path.as_deref(),
                        None,
                        default_config.rom_identity.as_deref(),
                    )?;
                }
                CreatureTask::NesLifeForce => {
                    let _ = engine_agent::nes_training::life_force::resolve_rom_for_run(
                        default_config.rom_path.as_deref(),
                        None,
                        default_config.rom_identity.as_deref(),
                    )?;
                }
                _ => {}
            }
            let bind_addr = if bind.contains(':') {
                bind
            } else {
                format!("{bind}:{DEFAULT_PORT}")
            };
            let server = ManagedServer::start(ManagedServeOptions {
                root: root.clone(),
                watch_dirs,
                serve: ServeOptions {
                    bind: bind_addr,
                    host_name: name,
                    advertise_mdns: advertise,
                    read_only,
                },
                auto_start,
                default_config,
            })?;
            eprintln!(
                "Remote trainer '{}' listening on {} (root: {})",
                server.host_name(),
                server.local_addr(),
                root.display()
            );
            server.wait();
            Ok(())
        }
        Command::Watch {
            paths,
            bind,
            name,
            advertise,
            read_only,
        } => {
            let bind_addr = if bind.contains(':') {
                bind
            } else {
                format!("{bind}:{DEFAULT_PORT}")
            };
            let server = WatchServer::start(WatchServeOptions {
                paths: paths.clone(),
                serve: ServeOptions {
                    bind: bind_addr,
                    host_name: name,
                    advertise_mdns: advertise,
                    read_only,
                },
            })?;
            eprintln!(
                "Watching Clock duck run(s) '{}' on {} ({} path(s))",
                server.host_name(),
                server.local_addr(),
                paths.len()
            );
            server.wait();
            Ok(())
        }
        Command::Evaluate {
            directory,
            task,
            rom,
            genome,
            pattern,
            seed,
            cases,
            workers,
        } => {
            let saved_cfg = Trainer::read_config(&directory).ok();
            let resolved_task = task
                .map(Recipe::task)
                .or_else(|| pattern.map(CoursePattern::task))
                .or_else(|| saved_cfg.as_ref().map(|cfg| cfg.task))
                .unwrap_or(CreatureTask::ClockDuck);
            let validated_rom = if matches!(
                resolved_task,
                CreatureTask::NesSmb | CreatureTask::NesSmbGym
            ) {
                let saved_rom = saved_cfg
                    .as_ref()
                    .filter(|c| matches!(c.task, CreatureTask::NesSmb | CreatureTask::NesSmbGym))
                    .and_then(|c| c.rom_path.as_deref());
                let expected_id = saved_cfg
                    .as_ref()
                    .filter(|c| matches!(c.task, CreatureTask::NesSmb | CreatureTask::NesSmbGym))
                    .and_then(|c| c.rom_identity.as_deref());
                let image = if resolved_task == CreatureTask::NesSmbGym {
                    engine_agent::nes_training::smb::resolve_gym_rom_for_run(
                        rom.as_deref(),
                        saved_rom,
                        expected_id,
                    )?
                } else {
                    engine_agent::nes_training::smb::resolve_rom_for_run(
                        rom.as_deref(),
                        saved_rom,
                        expected_id,
                    )?
                };
                engine_agent::nes_training::smb::register_rom_image(std::sync::Arc::clone(&image));
                Some(image)
            } else if resolved_task == CreatureTask::NesContra {
                let saved_rom = saved_cfg
                    .as_ref()
                    .filter(|c| c.task == CreatureTask::NesContra)
                    .and_then(|c| c.rom_path.as_deref());
                let expected_id = saved_cfg
                    .as_ref()
                    .filter(|c| c.task == CreatureTask::NesContra)
                    .and_then(|c| c.rom_identity.as_deref());
                let image = engine_agent::nes_training::contra::resolve_rom_for_run(
                    rom.as_deref(),
                    saved_rom,
                    expected_id,
                )?;
                engine_agent::nes_training::contra::register_rom_image(std::sync::Arc::clone(
                    &image,
                ));
                Some(image)
            } else if resolved_task == CreatureTask::NesSmb2 {
                let saved_rom = saved_cfg
                    .as_ref()
                    .filter(|c| c.task == CreatureTask::NesSmb2)
                    .and_then(|c| c.rom_path.as_deref());
                let expected_id = saved_cfg
                    .as_ref()
                    .filter(|c| c.task == CreatureTask::NesSmb2)
                    .and_then(|c| c.rom_identity.as_deref());
                let image = engine_agent::nes_training::smb2::resolve_rom_for_run(
                    rom.as_deref(),
                    saved_rom,
                    expected_id,
                )?;
                engine_agent::nes_training::smb2::register_rom_image(std::sync::Arc::clone(&image));
                Some(image)
            } else if resolved_task == CreatureTask::NesBubbleBobble {
                let saved_rom = saved_cfg
                    .as_ref()
                    .filter(|c| c.task == CreatureTask::NesBubbleBobble)
                    .and_then(|c| c.rom_path.as_deref());
                let expected_id = saved_cfg
                    .as_ref()
                    .filter(|c| c.task == CreatureTask::NesBubbleBobble)
                    .and_then(|c| c.rom_identity.as_deref());
                let image = engine_agent::nes_training::bubble_bobble::resolve_rom_for_run(
                    rom.as_deref(),
                    saved_rom,
                    expected_id,
                )?;
                engine_agent::nes_training::bubble_bobble::register_rom_image(
                    std::sync::Arc::clone(&image),
                );
                Some(image)
            } else if resolved_task == CreatureTask::NesSmb3 {
                let saved_rom = saved_cfg
                    .as_ref()
                    .filter(|c| c.task == CreatureTask::NesSmb3)
                    .and_then(|c| c.rom_path.as_deref());
                let expected_id = saved_cfg
                    .as_ref()
                    .filter(|c| c.task == CreatureTask::NesSmb3)
                    .and_then(|c| c.rom_identity.as_deref());
                let image = engine_agent::nes_training::smb3::resolve_rom_for_run(
                    rom.as_deref(),
                    saved_rom,
                    expected_id,
                )?;
                engine_agent::nes_training::smb3::register_rom_image(std::sync::Arc::clone(&image));
                Some(image)
            } else if resolved_task == CreatureTask::NesLifeForce {
                let saved_rom = saved_cfg
                    .as_ref()
                    .filter(|c| c.task == CreatureTask::NesLifeForce)
                    .and_then(|c| c.rom_path.as_deref());
                let expected_id = saved_cfg
                    .as_ref()
                    .filter(|c| c.task == CreatureTask::NesLifeForce)
                    .and_then(|c| c.rom_identity.as_deref());
                let image = engine_agent::nes_training::life_force::resolve_rom_for_run(
                    rom.as_deref(),
                    saved_rom,
                    expected_id,
                )?;
                engine_agent::nes_training::life_force::register_rom_image(std::sync::Arc::clone(
                    &image,
                ));
                Some(image)
            } else {
                None
            };
            let pool = EpisodePool::new(workers.map_or_else(WorkerConfig::default, |workers| {
                WorkerConfig::Fixed { workers }
            }))?;
            let champion = match genome {
                Some(value) => warm_genome(&value, &directory.join("genomes"))?,
                None => Trainer::read_champion(&directory)?,
            };
            let report = duck_recipe::evaluate_held_out_for_task_with_rom(
                resolved_task,
                &champion,
                seed,
                cases,
                pattern,
                Some(&pool),
                validated_rom,
            )?;
            let mut out = io::stdout().lock();
            serde_json::to_writer(&mut out, &report)?;
            writeln!(out)?;
            Ok(())
        }
        Command::Edit {
            directory,
            generations,
            settings,
        } => {
            let generation = Trainer::modify_edit(&directory, |config| {
                let previous = config.clone();
                if let Some(n) = generations {
                    config.generations = n;
                }
                settings.apply(config);
                if previous == *config {
                    return Err("The proposed settings already match this run".into());
                }
                Ok(())
            })?;
            eprintln!("Accepted settings for generation {generation}.");
            Ok(())
        }
        Command::Analyze {
            directories,
            remote,
            rom,
            pattern,
            suite,
            seed,
            cases,
            population_sample,
            archive_points,
            untrained,
            probes,
            format,
            workers,
            no_lesions,
        } => {
            let resolved_suite = match pattern {
                Some(p) => AnalysisSuite::Pattern(p),
                None => match suite {
                    AnalyzeSuiteArg::Auto => AnalysisSuite::Auto,
                    AnalyzeSuiteArg::Curriculum2d => AnalysisSuite::Curriculum2d,
                    AnalyzeSuiteArg::Classic1d => AnalysisSuite::Classic1d,
                    AnalyzeSuiteArg::ClockCrow => AnalysisSuite::ClockCrow,
                    AnalyzeSuiteArg::ClockTank => AnalysisSuite::ClockTank,
                    AnalyzeSuiteArg::Spaceling => AnalysisSuite::Spaceling,
                    AnalyzeSuiteArg::SpacewarsShip => AnalysisSuite::SpacewarsShip,
                    AnalyzeSuiteArg::NesFalling => AnalysisSuite::NesFalling,
                    AnalyzeSuiteArg::NesSmb => AnalysisSuite::NesSmb,
                    AnalyzeSuiteArg::NesSmbGym => AnalysisSuite::NesSmbGym,
                    AnalyzeSuiteArg::NesContra => AnalysisSuite::NesContra,
                    AnalyzeSuiteArg::NesSmb2 => AnalysisSuite::NesSmb2,
                    AnalyzeSuiteArg::NesBubbleBobble => AnalysisSuite::NesBubbleBobble,
                    AnalyzeSuiteArg::NesSmb3 => AnalysisSuite::NesSmb3,
                    AnalyzeSuiteArg::NesLifeForce => AnalysisSuite::NesLifeForce,
                },
            };
            let config = AnalysisConfig {
                suite: resolved_suite,
                seed,
                cases_per_pattern: cases,
                population_sample,
                archive_points,
                untrained_count: untrained,
                probe_observations: probes,
                include_lesions: !no_lesions,
            };
            if let Some(remote_addr) = remote {
                return run_remote_analyze(remote_addr, &directories, config, format);
            }
            let mut smb_saved_path: Option<PathBuf> = None;
            let mut smb_expected_ids: Vec<String> = Vec::new();
            let mut needs_smb_gym = pattern.is_some_and(|p| p.task() == CreatureTask::NesSmbGym)
                || matches!(suite, AnalyzeSuiteArg::NesSmbGym);
            let mut needs_smb = pattern.is_some_and(|p| p.task() == CreatureTask::NesSmb)
                || matches!(suite, AnalyzeSuiteArg::NesSmb)
                || needs_smb_gym;
            let mut contra_saved_path: Option<PathBuf> = None;
            let mut contra_expected_ids: Vec<String> = Vec::new();
            let mut needs_contra = pattern.is_some_and(|p| p.task() == CreatureTask::NesContra)
                || matches!(suite, AnalyzeSuiteArg::NesContra);
            let mut smb2_saved_path: Option<PathBuf> = None;
            let mut smb2_expected_ids: Vec<String> = Vec::new();
            let mut needs_smb2 = pattern.is_some_and(|p| p.task() == CreatureTask::NesSmb2)
                || matches!(suite, AnalyzeSuiteArg::NesSmb2);
            let mut bb_saved_path: Option<PathBuf> = None;
            let mut bb_expected_ids: Vec<String> = Vec::new();
            let mut needs_bb = pattern.is_some_and(|p| p.task() == CreatureTask::NesBubbleBobble)
                || matches!(suite, AnalyzeSuiteArg::NesBubbleBobble);
            let mut smb3_saved_path: Option<PathBuf> = None;
            let mut smb3_expected_ids: Vec<String> = Vec::new();
            let mut needs_smb3 = pattern.is_some_and(|p| p.task() == CreatureTask::NesSmb3)
                || matches!(suite, AnalyzeSuiteArg::NesSmb3);
            let mut lf_saved_path: Option<PathBuf> = None;
            let mut lf_expected_ids: Vec<String> = Vec::new();
            let mut needs_lf = pattern.is_some_and(|p| p.task() == CreatureTask::NesLifeForce)
                || matches!(suite, AnalyzeSuiteArg::NesLifeForce);
            for dir in &directories {
                if let Ok(cfg) = Trainer::read_config(dir) {
                    if matches!(cfg.task, CreatureTask::NesSmb | CreatureTask::NesSmbGym) {
                        needs_smb = true;
                        if cfg.task == CreatureTask::NesSmbGym {
                            needs_smb_gym = true;
                        }
                        if smb_saved_path.is_none() {
                            smb_saved_path = cfg.rom_path;
                        }
                        if let Some(id) = cfg.rom_identity {
                            smb_expected_ids.push(id);
                        }
                    } else if cfg.task == CreatureTask::NesContra {
                        needs_contra = true;
                        if contra_saved_path.is_none() {
                            contra_saved_path = cfg.rom_path;
                        }
                        if let Some(id) = cfg.rom_identity {
                            contra_expected_ids.push(id);
                        }
                    } else if cfg.task == CreatureTask::NesSmb2 {
                        needs_smb2 = true;
                        if smb2_saved_path.is_none() {
                            smb2_saved_path = cfg.rom_path;
                        }
                        if let Some(id) = cfg.rom_identity {
                            smb2_expected_ids.push(id);
                        }
                    } else if cfg.task == CreatureTask::NesBubbleBobble {
                        needs_bb = true;
                        if bb_saved_path.is_none() {
                            bb_saved_path = cfg.rom_path;
                        }
                        if let Some(id) = cfg.rom_identity {
                            bb_expected_ids.push(id);
                        }
                    } else if cfg.task == CreatureTask::NesSmb3 {
                        needs_smb3 = true;
                        if smb3_saved_path.is_none() {
                            smb3_saved_path = cfg.rom_path;
                        }
                        if let Some(id) = cfg.rom_identity {
                            smb3_expected_ids.push(id);
                        }
                    } else if cfg.task == CreatureTask::NesLifeForce {
                        needs_lf = true;
                        if lf_saved_path.is_none() {
                            lf_saved_path = cfg.rom_path;
                        }
                        if let Some(id) = cfg.rom_identity {
                            lf_expected_ids.push(id);
                        }
                    }
                }
            }
            if needs_smb {
                let first_expected = smb_expected_ids.first().map(String::as_str);
                let image = if needs_smb_gym {
                    engine_agent::nes_training::smb::resolve_gym_rom_for_run(
                        rom.as_deref(),
                        smb_saved_path.as_deref(),
                        first_expected,
                    )?
                } else {
                    engine_agent::nes_training::smb::resolve_rom_for_run(
                        rom.as_deref(),
                        smb_saved_path.as_deref(),
                        first_expected,
                    )?
                };
                for expected in &smb_expected_ids {
                    engine_agent::nes_training::smb::verify_rom_identity(&image, expected)?;
                }
                engine_agent::nes_training::smb::register_rom_image(image);
            }
            if needs_contra {
                let first_expected = contra_expected_ids.first().map(String::as_str);
                let image = engine_agent::nes_training::contra::resolve_rom_for_run(
                    rom.as_deref(),
                    contra_saved_path.as_deref(),
                    first_expected,
                )?;
                for expected in &contra_expected_ids {
                    engine_agent::nes_training::contra::verify_rom_identity(&image, expected)?;
                }
                engine_agent::nes_training::contra::register_rom_image(image);
            }
            if needs_smb2 {
                let first_expected = smb2_expected_ids.first().map(String::as_str);
                let image = engine_agent::nes_training::smb2::resolve_rom_for_run(
                    rom.as_deref(),
                    smb2_saved_path.as_deref(),
                    first_expected,
                )?;
                for expected in &smb2_expected_ids {
                    engine_agent::nes_training::smb2::verify_rom_identity(&image, expected)?;
                }
                engine_agent::nes_training::smb2::register_rom_image(image);
            }
            if needs_bb {
                let first_expected = bb_expected_ids.first().map(String::as_str);
                let image = engine_agent::nes_training::bubble_bobble::resolve_rom_for_run(
                    rom.as_deref(),
                    bb_saved_path.as_deref(),
                    first_expected,
                )?;
                for expected in &bb_expected_ids {
                    engine_agent::nes_training::bubble_bobble::verify_rom_identity(
                        &image, expected,
                    )?;
                }
                engine_agent::nes_training::bubble_bobble::register_rom_image(image);
            }
            if needs_smb3 {
                let first_expected = smb3_expected_ids.first().map(String::as_str);
                let image = engine_agent::nes_training::smb3::resolve_rom_for_run(
                    rom.as_deref(),
                    smb3_saved_path.as_deref(),
                    first_expected,
                )?;
                for expected in &smb3_expected_ids {
                    engine_agent::nes_training::smb3::verify_rom_identity(&image, expected)?;
                }
                engine_agent::nes_training::smb3::register_rom_image(image);
            }
            if needs_lf {
                let first_expected = lf_expected_ids.first().map(String::as_str);
                let image = engine_agent::nes_training::life_force::resolve_rom_for_run(
                    rom.as_deref(),
                    lf_saved_path.as_deref(),
                    first_expected,
                )?;
                for expected in &lf_expected_ids {
                    engine_agent::nes_training::life_force::verify_rom_identity(&image, expected)?;
                }
                engine_agent::nes_training::life_force::register_rom_image(image);
            }
            let pool = EpisodePool::new(workers.map_or_else(WorkerConfig::default, |workers| {
                WorkerConfig::Fixed { workers }
            }))?;
            let report = duck_analysis::analyze_runs(&directories, &config, Some(&pool))?;
            let mut out = io::stdout().lock();
            match format {
                OutputFormat::Table => {
                    write!(out, "{}", duck_analysis::format::render_markdown(&report))?;
                }
                OutputFormat::Json => {
                    serde_json::to_writer(&mut out, &report)?;
                    writeln!(out)?;
                }
            }
            Ok(())
        }
        Command::Brain { action } => run_brain_command(action),
        Command::TankBench(options) => tank_bench::run(options),
        Command::Queue { remote, action } => run_queue_command(remote, action),
        Command::MatchBench {
            candidate,
            opponents,
            brain,
            opponent_brain,
            library,
            no_c3_combat,
            seeds,
            seconds,
            no_garrison,
            planetary,
            workers,
            format,
            json_out,
            baseline,
        } => run_match_bench_command(
            &candidate,
            &opponents,
            brain.as_deref(),
            opponent_brain.as_deref(),
            library,
            !no_c3_combat,
            &seeds,
            seconds,
            !no_garrison,
            planetary,
            workers,
            format,
            json_out,
            baseline,
        ),
    }
}

fn resolve_queue_remote(explicit: Option<String>) -> Result<String, Box<dyn std::error::Error>> {
    let raw = explicit
        .or_else(|| std::env::var("SPACEWARS_TRAINING_REMOTE").ok())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("127.0.0.1:{DEFAULT_PORT}"));
    Ok(normalize_remote_addr(&raw)?)
}

fn run_queue_command(
    remote: Option<String>,
    action: QueueCommand,
) -> Result<(), Box<dyn std::error::Error>> {
    let addr = resolve_queue_remote(remote)?;
    let read_only = matches!(
        action,
        QueueCommand::List { .. } | QueueCommand::Runs { .. } | QueueCommand::Inspect { .. }
    );
    let (client, welcome) =
        RemoteClient::connect_blocking(addr, read_only, std::time::Duration::from_secs(6))?;
    let handle = client.handle();
    if let QueueCommand::Runs { format } = action {
        let (runs, queue) = fetch_remote_catalog_and_queue(&client, &handle);
        client.disconnect();
        print_remote_runs(&welcome.host_name, &runs, queue.as_ref(), format)?;
        return Ok(());
    }
    if let QueueCommand::Inspect { run, last, format } = action {
        let (runs, queue) = fetch_remote_catalog_and_queue(&client, &handle);
        let resolved_name = resolve_remote_run_name(&run, &runs, queue.as_ref())?;
        let history = handle.get_run_history(&resolved_name)?;
        client.disconnect();
        let report = build_remote_inspect_report(
            &welcome.host_name,
            &resolved_name,
            runs.iter().find(|r| r.name == resolved_name),
            queue.as_ref(),
            &history,
            last as usize,
        )?;
        print_remote_inspect(&report, format)?;
        return Ok(());
    }
    let (snapshot, format) = match action {
        QueueCommand::List { format } => (handle.get_queue()?, format),
        QueueCommand::Runs { .. } | QueueCommand::Inspect { .. } => unreachable!(),
        QueueCommand::AddTrain {
            recipe,
            name,
            seed,
            generations,
            workers,
            start_from_run,
            start_from_champion,
            max_minutes,
            stagnation_limit,
            target_tier,
            auto_analyze,
            rom,
            settings,
        } => {
            let mut config = match recipe {
                Recipe::DuckClock => TrainerConfig::curriculum_2d(),
                Recipe::CrowClock => TrainerConfig::clock_crow(),
                Recipe::TankClock => TrainerConfig::clock_tank(),
                Recipe::Spaceling => TrainerConfig::spaceling(),
                Recipe::ShipSpacewars => TrainerConfig::spacewars_ship(),
                Recipe::NesFalling => TrainerConfig::nes_falling(),
                Recipe::NesSmb => TrainerConfig::nes_smb(rom),
                Recipe::NesSmbGym => TrainerConfig::nes_smb_gym(rom),
                Recipe::NesContra => TrainerConfig::nes_contra(rom),
                Recipe::NesSmb2 => TrainerConfig::nes_smb2(rom),
                Recipe::NesBubbleBobble => TrainerConfig::nes_bubble_bobble(rom),
                Recipe::NesSmb3 => TrainerConfig::nes_smb3(rom),
                Recipe::NesLifeForce => TrainerConfig::nes_life_force(rom),
            };
            if let Some(seed) = seed {
                config.seed = seed;
            }
            if let Some(g) = generations {
                config.generations = g;
            }
            if let Some(w) = workers {
                config.workers = w;
            }
            settings.apply(&mut config);
            let seed_source = if let Some(run_name) = start_from_run {
                Some(RunSeedSource::Run {
                    run_name,
                    mode: RunSeedMode::Population,
                })
            } else {
                start_from_champion.map(|run_name| RunSeedSource::Run {
                    run_name,
                    mode: RunSeedMode::Champion,
                })
            };
            let snap = handle.queue_enqueue(
                name,
                QueueJobSpec::Train {
                    config,
                    seed: seed_source,
                },
                QueueStopConditions {
                    max_minutes,
                    stagnation_limit,
                    target_tier,
                },
                auto_analyze,
            )?;
            (snap, OutputFormat::Table)
        }
        QueueCommand::AddResume {
            run,
            name,
            generations,
            add_generations,
            max_minutes,
            stagnation_limit,
            target_tier,
            auto_analyze,
        } => {
            let snap = handle.queue_enqueue(
                name,
                QueueJobSpec::Resume {
                    run_name: run,
                    target_generations: generations,
                    add_generations,
                },
                QueueStopConditions {
                    max_minutes,
                    stagnation_limit,
                    target_tier,
                },
                auto_analyze,
            )?;
            (snap, OutputFormat::Table)
        }
        QueueCommand::Remove { id } => (handle.queue_remove(id)?, OutputFormat::Table),
        QueueCommand::Move {
            id,
            direction,
            steps,
        } => {
            let mag = steps.max(1).min(i32::MAX as u32) as i32;
            let delta = match direction {
                QueueDirection::Up => -mag,
                QueueDirection::Down => mag,
            };
            (handle.queue_move(id, delta)?, OutputFormat::Table)
        }
        QueueCommand::SwitchNow => (handle.queue_switch_now()?, OutputFormat::Table),
        QueueCommand::CancelSwitch => (handle.queue_cancel_yield()?, OutputFormat::Table),
        QueueCommand::Skip => (handle.queue_skip_active()?, OutputFormat::Table),
        QueueCommand::PauseAfter { state } => {
            let pause = matches!(state, ToggleArg::On);
            (
                handle.queue_set_pause_after_current(pause)?,
                OutputFormat::Table,
            )
        }
        QueueCommand::Schedule {
            slots,
            slice_minutes,
            slice_seconds,
            mode,
        } => {
            let slice_secs = match (slice_minutes, slice_seconds) {
                (Some(mins), _) => Some(
                    mins.checked_mul(60)
                        .ok_or("slice_minutes overflowed seconds")?,
                ),
                (None, Some(secs)) => Some(secs),
                (None, None) => None,
            };
            let schedule_mode = mode.map(|m| match m {
                QueueModeArg::Equal => engine_agent::remote::QueueScheduleMode::Equal,
                QueueModeArg::Priority => engine_agent::remote::QueueScheduleMode::Priority,
            });
            let snap = if slots.is_none() && slice_secs.is_none() && schedule_mode.is_none() {
                handle.get_queue()?
            } else {
                handle.queue_set_schedule(slots, slice_secs, schedule_mode)?
            };
            (snap, OutputFormat::Table)
        }
        QueueCommand::Pause { id } => (handle.queue_set_job_paused(id, true)?, OutputFormat::Table),
        QueueCommand::Resume { id } => {
            (handle.queue_set_job_paused(id, false)?, OutputFormat::Table)
        }
        QueueCommand::Clear => (handle.queue_clear()?, OutputFormat::Table),
        QueueCommand::Prune => (handle.queue_prune()?, OutputFormat::Table),
    };
    client.disconnect();
    print_queue(&welcome.host_name, &snapshot, format)?;
    Ok(())
}

fn print_queue(
    host_name: &str,
    snapshot: &QueueSnapshot,
    format: OutputFormat,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut out = io::stdout().lock();
    match format {
        OutputFormat::Json => {
            serde_json::to_writer_pretty(&mut out, snapshot)?;
            writeln!(out)?;
        }
        OutputFormat::Table => {
            let slots = snapshot.effective_active_slots();
            let slice_secs = snapshot.effective_slice_seconds();
            let mode = if slots > 1 {
                let mode_tag = match snapshot.schedule_mode {
                    engine_agent::remote::QueueScheduleMode::Equal => "EQUAL",
                    engine_agent::remote::QueueScheduleMode::Priority => "PRIORITY",
                };
                format!(
                    "TOP {} · {} · {} SLICE",
                    slots,
                    mode_tag,
                    format_slice_duration(slice_secs)
                )
            } else {
                "FIFO".to_string()
            };
            let hold = if snapshot.pause_after_current {
                "AUTO-NEXT HOLD"
            } else {
                "AUTO-NEXT ON"
            };
            let yield_tag = if snapshot.is_yielding() {
                ", SWITCH PENDING"
            } else if snapshot.is_slice_due() {
                ", SLICE DUE"
            } else {
                ""
            };
            writeln!(
                out,
                "Queue on '{host_name}' ({mode} · {hold}{yield_tag}, {} queued, {} total):",
                snapshot.queued_count(),
                snapshot.items.len()
            )?;
            if snapshot.items.is_empty() {
                writeln!(out, "  (empty)")?;
                return Ok(());
            }
            writeln!(
                out,
                "  {:>4}  {:<9}  {:<22}  {:<12}  {:<12}  {:<18}  DETAIL",
                "ID", "STATUS", "LABEL", "TASK", "PROGRESS", "STOPS"
            )?;
            let next_target_id = snapshot.next_rotation_target_id();
            let yielding = snapshot.is_yielding();
            for item in &snapshot.items {
                let in_window = snapshot.in_active_window(item.id);
                let status = if item.status == QueueJobStatus::Running && yielding {
                    "Yielding"
                } else if item.status == QueueJobStatus::Queued && item.paused {
                    "Paused"
                } else if item.status == QueueJobStatus::Queued
                    && Some(item.id) == next_target_id
                    && (yielding || slots > 1)
                {
                    "Next"
                } else if item.status == QueueJobStatus::Queued && slots > 1 && in_window {
                    "Active"
                } else {
                    item.status.label()
                };
                let task = item.task.map_or("resume", |t| t.slug());
                let progress = if item.target_generations > 0 {
                    format!("{}/{}", item.completed_generations, item.target_generations)
                } else {
                    format!("{}", item.completed_generations)
                };
                let mut stops = item.stop.summary();
                if item.auto_analyze {
                    if !stops.is_empty() {
                        stops.push_str(" · ");
                    }
                    stops.push_str("analyze");
                }
                if stops.is_empty() {
                    stops = "-".into();
                }
                let mut detail_parts = Vec::new();
                if slots > 1
                    && in_window
                    && let Some(pct) = snapshot.share_percent_for(item.id)
                {
                    let budget_secs = snapshot.slice_budget_seconds_for(item.id);
                    if item.status == QueueJobStatus::Running
                        && snapshot.has_runnable_queued_in_window()
                    {
                        detail_parts.push(format!(
                            "slice {}/{} ({})",
                            format_slice_duration(snapshot.current_slice_elapsed_seconds),
                            format_slice_duration(budget_secs),
                            engine_agent::remote::format_share_percent(pct),
                        ));
                    } else if snapshot.runnable_in_window_count() > 1 {
                        detail_parts.push(format!(
                            "{} · {}",
                            engine_agent::remote::format_share_percent(pct),
                            format_slice_duration(budget_secs),
                        ));
                    }
                } else if item.status == QueueJobStatus::Running
                    && slots > 1
                    && snapshot.has_runnable_queued_in_window()
                {
                    detail_parts.push(format!(
                        "slice {}/{}",
                        format_slice_duration(snapshot.current_slice_elapsed_seconds),
                        format_slice_duration(slice_secs),
                    ));
                }
                if item.status == QueueJobStatus::Queued
                    && let Some(dep) = snapshot.blocking_dependency(item)
                {
                    detail_parts.push(format!("waiting on {dep}"));
                }
                let base_detail = item
                    .reason
                    .clone()
                    .or_else(|| item.run_dir_name.clone())
                    .unwrap_or_else(|| match &item.spec {
                        QueueJobSpec::Train { .. } => "train".into(),
                        QueueJobSpec::Resume { run_name, .. } => format!("resume {run_name}"),
                    });
                detail_parts.push(base_detail);
                let detail = detail_parts.join(" · ");
                writeln!(
                    out,
                    "  {:>4}  {:<9}  {:<22}  {:<12}  {:<12}  {:<18}  {}",
                    item.id, status, item.label, task, progress, stops, detail,
                )?;
            }
        }
    }
    Ok(())
}

/// Fetches the server's queue snapshot (acting as an ordered TCP barrier after
/// the initial `Welcome`/`Snapshot`/`Runs`/`Queue` handshake frames) and drains
/// the latest `RemoteEvent::Runs` catalog snapshot.
fn fetch_remote_catalog_and_queue(
    client: &RemoteClient,
    handle: &engine_agent::remote::RemoteHandle,
) -> (Vec<RunCardSummary>, Option<QueueSnapshot>) {
    let queue = handle.get_queue().ok();
    let mut runs = Vec::new();
    while let Ok(ev) = client.events().try_recv() {
        if let RemoteEvent::Runs(r) = ev {
            runs = r;
        }
    }
    if runs.is_empty() {
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(300);
        while let Some(rem) = deadline.checked_duration_since(std::time::Instant::now()) {
            match client.events().recv_timeout(rem) {
                Ok(RemoteEvent::Runs(r)) => {
                    runs = r;
                    break;
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
    }
    (runs, queue)
}

fn queue_item_matches_run(item: &engine_agent::remote::QueueItem, run_name: &str) -> bool {
    let Some(dir_name) = item.run_dir_name.as_deref() else {
        return false;
    };
    run_name == dir_name || run_name.ends_with(&format!("/{dir_name}"))
}

fn resolve_remote_run_name(
    query: &str,
    runs: &[RunCardSummary],
    queue: Option<&QueueSnapshot>,
) -> Result<String, String> {
    let q = query.trim();
    if q.is_empty() {
        return Err("Run name or queue label cannot be empty".into());
    }
    // 1. Exact catalog run name match.
    if let Some(found) = runs.iter().find(|r| r.name == q) {
        return Ok(found.name.clone());
    }
    // 2. Basename match (handles server paths like `/var/lib/spacewars-trainer/managed/run-...`).
    let basename = Path::new(q)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(q);
    if let Some(found) = runs
        .iter()
        .find(|r| r.name == basename || r.name.ends_with(&format!("/{basename}")))
    {
        return Ok(found.name.clone());
    }
    // 3. Queue label, numeric job ID (`14` or `#14`), or run_dir_name/path match.
    if let Some(qsnap) = queue {
        let numeric_id = q.trim_start_matches('#').parse::<u64>().ok();
        if let Some(item) = qsnap.items.iter().find(|item| {
            item.label == q
                || numeric_id.is_some_and(|id| item.id == id)
                || item.run_dir_name.as_deref() == Some(q)
                || item.run_dir_name.as_deref() == Some(basename)
                || item.run_dir_path.as_deref() == Some(q)
        }) {
            if let Some(found) = runs.iter().find(|r| queue_item_matches_run(item, &r.name)) {
                return Ok(found.name.clone());
            }
            if let Some(dir_name) = item.run_dir_name.as_deref() {
                return Ok(dir_name.to_owned());
            }
            return Err(format!(
                "Queue job #{} ({}) has not started a run directory yet",
                item.id, item.label
            ));
        }
    }
    // 4. Unique case-insensitive suffix or `run-<label>-` prefix match in catalog.
    let q_lower = q.to_ascii_lowercase();
    let run_prefix = format!("run-{q_lower}-");
    let matches: Vec<&RunCardSummary> = runs
        .iter()
        .filter(|r| {
            let r_lower = r.name.to_ascii_lowercase();
            let leaf = r_lower.rsplit('/').next().unwrap_or(&r_lower);
            leaf == q_lower || leaf.starts_with(&run_prefix)
        })
        .collect();
    if matches.len() == 1 {
        return Ok(matches[0].name.clone());
    }
    let available: Vec<String> = runs
        .iter()
        .take(10)
        .map(|r| {
            let label = queue
                .and_then(|qs| qs.items.iter().find(|i| queue_item_matches_run(i, &r.name)))
                .map(|i| i.label.as_str())
                .filter(|s| !s.is_empty());
            match label {
                Some(l) => format!("{l} ({})", r.name),
                None => r.name.clone(),
            }
        })
        .collect();
    Err(format!(
        "Remote run '{q}' not found in catalog. Available runs: {}",
        if available.is_empty() {
            "(none)".into()
        } else {
            available.join(", ")
        }
    ))
}

fn run_remote_analyze(
    remote: String,
    targets: &[PathBuf],
    config: AnalysisConfig,
    format: OutputFormat,
) -> Result<(), Box<dyn std::error::Error>> {
    let addr = resolve_queue_remote(Some(remote))?;
    let (client, _welcome) =
        RemoteClient::connect_blocking(addr, true, std::time::Duration::from_secs(6))?;
    let handle = client.handle();
    let (runs, queue) = fetch_remote_catalog_and_queue(&client, &handle);
    let mut combined: Option<duck_analysis::AnalysisReport> = None;
    for target in targets {
        let query = target.to_string_lossy();
        let resolved_name = resolve_remote_run_name(&query, &runs, queue.as_ref())?;
        handle.select_run(resolved_name)?;
        let bundle = handle.run_insights_cancellable(config.clone(), None)?;
        match &mut combined {
            None => combined = Some(bundle.report),
            Some(acc) => acc.runs.extend(bundle.report.runs),
        }
    }
    client.disconnect();
    let report = combined.ok_or("No remote runs specified for analysis")?;
    let mut out = io::stdout().lock();
    match format {
        OutputFormat::Table => {
            write!(out, "{}", duck_analysis::format::render_markdown(&report))?;
        }
        OutputFormat::Json => {
            serde_json::to_writer(&mut out, &report)?;
            writeln!(out)?;
        }
    }
    Ok(())
}

#[derive(Debug, Serialize)]
struct RemoteRunListEntry {
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    queue_id: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    queue_status: Option<String>,
    task: String,
    state: RemoteRunState,
    display_state: String,
    completed_generations: u32,
    target_generations: u32,
    is_live: bool,
    is_managed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    curriculum_tier: Option<u8>,
    mix_label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    phase: Option<Phase>,
    #[serde(skip_serializing_if = "Option::is_none")]
    champion_generation: Option<u32>,
    champion_worse_exits: u32,
    champion_better_exits: u32,
    episodes_per_second: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    left_exit_rate: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    right_exit_rate: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    fall_rate: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    run_rate: Option<f32>,
}

fn print_remote_runs(
    host_name: &str,
    runs: &[RunCardSummary],
    queue: Option<&QueueSnapshot>,
    format: OutputFormat,
) -> Result<(), Box<dyn std::error::Error>> {
    let entries: Vec<RemoteRunListEntry> = runs
        .iter()
        .map(|r| {
            let qitem =
                queue.and_then(|qs| qs.items.iter().find(|i| queue_item_matches_run(i, &r.name)));
            let is_parked = !r.is_live
                && r.state == RemoteRunState::Stopped
                && qitem.is_some_and(|item| {
                    item.status == QueueJobStatus::Queued
                        && !item.paused
                        && queue.is_some_and(|qs| qs.in_active_window(item.id))
                });
            let display_state = if r.is_live {
                "live".to_owned()
            } else if is_parked {
                "parked".to_owned()
            } else {
                format!("{:?}", r.state).to_ascii_lowercase()
            };
            RemoteRunListEntry {
                name: r.name.clone(),
                queue_id: qitem.map(|i| i.id),
                label: qitem.map(|i| i.label.clone()).filter(|s| !s.is_empty()),
                queue_status: qitem.map(|i| {
                    if is_parked {
                        "Parked (active slice window)".to_owned()
                    } else {
                        i.status.label().to_owned()
                    }
                }),
                task: r.task.slug().to_owned(),
                state: r.state,
                display_state,
                completed_generations: r.completed,
                target_generations: r.generations,
                is_live: r.is_live,
                is_managed: r.is_managed,
                curriculum_tier: r.curriculum_tier,
                mix_label: r.mix_label.clone(),
                phase: r.phase,
                champion_generation: r.champion_generation,
                champion_worse_exits: r.champion_worse_exits,
                champion_better_exits: r.champion_better_exits,
                episodes_per_second: r.episodes_per_second,
                left_exit_rate: r.left_exit_rate,
                right_exit_rate: r.right_exit_rate,
                fall_rate: r.fall_rate,
                run_rate: r.run_rate,
            }
        })
        .collect();
    let mut out = io::stdout().lock();
    match format {
        OutputFormat::Json => {
            serde_json::to_writer_pretty(
                &mut out,
                &serde_json::json!({
                    "host": host_name,
                    "runs": entries,
                }),
            )?;
            writeln!(out)?;
        }
        OutputFormat::Table => {
            writeln!(out, "Runs on '{host_name}' ({} total):", entries.len())?;
            if entries.is_empty() {
                writeln!(out, "  (none)")?;
                return Ok(());
            }
            writeln!(
                out,
                "  {:<28}  {:<14}  {:<14}  {:<10}  {:<12}  {:<6}  MIX",
                "RUN", "LABEL", "TASK", "STATE", "PROGRESS", "TIER"
            )?;
            for e in &entries {
                let label = e.label.as_deref().unwrap_or("-");
                let progress = format!("{}/{}", e.completed_generations, e.target_generations);
                let tier = e
                    .curriculum_tier
                    .map_or_else(|| "-".into(), |t| format!("T{t}"));
                writeln!(
                    out,
                    "  {:<28}  {:<14}  {:<14}  {:<10}  {:<12}  {:<6}  {}",
                    e.name, label, e.task, e.display_state, progress, tier, e.mix_label
                )?;
            }
        }
    }
    Ok(())
}

#[derive(Debug, Serialize)]
struct TierTransition {
    generation: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    tier: Option<u8>,
    case_mix: Vec<String>,
}

#[derive(Debug, Serialize)]
struct InspectGenSnapshot {
    #[serde(skip_serializing_if = "Option::is_none")]
    tank_population: Option<[TankTotals; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tank_promotion_sample: Option<[TankTotals; 2]>,
    generation: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    curriculum_tier: Option<u8>,
    case_mix: Vec<String>,
    phase: Phase,
    promoted: bool,
    champion_generation: u32,
    door_exits: [[u32; 2]; 2],
    elapsed_seconds: f64,
    episodes_per_second: f64,
    best_terms: BTreeMap<String, f64>,
    mean_terms: BTreeMap<String, f64>,
    champion_terms: BTreeMap<String, f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    champion_review_terms: Option<BTreeMap<String, f64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    behavior: Option<BTreeMap<String, f64>>,
}

#[derive(Debug, Serialize)]
struct BrainContractSummary {
    profile: String,
    senses: String,
    controls: Vec<String>,
    decision_cadence: &'static str,
    observation_layout: &'static str,
    sensory_notes: &'static str,
}

#[derive(Debug, Serialize)]
struct CompactGenSnapshot {
    generation: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    curriculum_tier: Option<u8>,
    phase: Phase,
    promoted: bool,
    door_exits: [[u32; 2]; 2],
    elapsed_seconds: f64,
    best_terms: BTreeMap<String, f64>,
}

#[derive(Debug, Serialize)]
struct RemoteRunInspectReport {
    host: String,
    run_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    queue_id: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    label: Option<String>,
    task: String,
    brain_contract: BrainContractSummary,
    scoring_contract: creature_task::ScoringContract,
    #[serde(skip_serializing_if = "Option::is_none")]
    state: Option<RemoteRunState>,
    completed_generations: u32,
    target_generations: u32,
    history_points: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    current_tier: Option<u8>,
    current_case_mix: Vec<String>,
    phase: Phase,
    champion_generation: u32,
    stagnation_generations: u32,
    robust_promotions: usize,
    term_labels: [String; 6],
    tier_transitions: Vec<TierTransition>,
    first_generation: InspectGenSnapshot,
    champion_generation_summary: InspectGenSnapshot,
    latest_generation: InspectGenSnapshot,
    recent: Vec<CompactGenSnapshot>,
}

fn brain_contract_for_task(task: CreatureTask) -> BrainContractSummary {
    let binding = creature_task::binding_for_task(task);
    let observation_layout = match task {
        CreatureTask::ClockDuck => {
            "creature_polar_v2: 23x64 polar solid + hazard occupancy (0..37.5 BL, 22.5° pooled), 128 depth rays (11.25° pooled), nearest solid point, 32 ego objects (4-head attention), 31 self/goal channels"
        }
        CreatureTask::NesFalling | CreatureTask::NesSmb | CreatureTask::NesSmbGym => {
            "creature_polar_v2: 23x64 polar solid + hazard occupancy (288 px screen-matched horizon, 22.5° pooled), 128 depth rays (11.25° pooled), nearest solid point, 32 hazard-first ego objects (4-head attention), 31 self/goal channels"
        }
        CreatureTask::ClockCrow => {
            "crow_polar_v1: 23x64 polar solid + hazard occupancy (0..37.5 BL), 128 depth rays, nearest solid point, 32 ego objects (4-head attention), 31 self/goal + crow flight/perch/energy extras"
        }
        CreatureTask::ClockTank => {
            "tank_polar_v5: 23x64 polar solid + hazard occupancy (0..37.5 BL), 128 depth rays, nearest solid point, 32 ego objects (4-head attention), 31 self/goal + turret, combat, orders, hull pitch, wheel contacts, recent own impact and fine goal displacement"
        }
        CreatureTask::Spaceling => {
            "spaceling_polar_v1: 23x64 polar solid + hazard occupancy (0..37.5 BL), 128 depth rays, nearest solid point, 32 ego objects (4-head attention), 31 self/goal + jetpack/water/carry/task extras"
        }
        CreatureTask::SpacewarsShip => {
            "ship_polar_v2: 23x64 polar solid + hazard occupancy (0..37.5 BL, 300 m), 128 depth rays, nearest solid point, 32 ego objects (4-head attention), 31 self/goal + fine near-goal pos/vel, wing/feet/heat/weapon/order extras"
        }
        CreatureTask::NesContra => {
            "contra_polar_v1: 23x64 polar solid + hazard occupancy (288 px horizon), 128 depth rays, nearest solid point, 32 hazard-first ego objects (4-head attention), 31 self/goal + aim/weapon/scroll/boss extras"
        }
        CreatureTask::NesSmb2 => {
            "smb2_polar_v1: 23x64 polar solid + hazard occupancy (288 px horizon), 128 depth rays, nearest solid point, 32 hazard-first ego objects (4-head attention), 31 self/goal + carry/charge/door/subspace/boss extras"
        }
        CreatureTask::NesBubbleBobble => {
            "bubble_bobble_polar_v1: 23x64 polar solid + hazard occupancy (288 px horizon), 128 depth rays, nearest solid point, 32 hazard-first ego objects (4-head attention), 31 self/goal + facing/bubble/trapped/hurry extras"
        }
        CreatureTask::NesSmb3 => {
            "smb3_polar_v1: 23x64 polar solid + hazard occupancy (288 px horizon), 128 depth rays, nearest solid point, 32 hazard-first ego objects (4-head attention), 31 self/goal + suit/P-meter/fly/water/boss extras"
        }
        CreatureTask::NesLifeForce => {
            "life_force_polar_v1: 23x64 polar solid + hazard occupancy (288 px horizon), 128 depth rays, nearest solid point, 32 hazard-first ego objects (4-head attention), 31 self/goal + orientation/scroll/Gradius-power-bar/boss/2P-partner extras"
        }
    };
    let sensory_notes = match task {
        CreatureTask::ClockDuck => {
            "Full Rapier 2D physics surfaces (floors, walls, ledges, doors, water) with physical wall-slide/wall-jump mechanics and 16 fast + 16 MGU memory units."
        }
        CreatureTask::ClockCrow => {
            "Full Rapier 2D physics geometry, perch targets, destructible clock digits, and stamina/wing-state channels."
        }
        CreatureTask::ClockTank => {
            "Terrain/destructible clock-digit geometry, enemy tank and shell hazards stamped into hazard_cells, turret aim/elevation, reload/ammo state, and move/fire directives."
        }
        CreatureTask::Spaceling => {
            "Rapier 2D terrain, water, gaps, jetpack fuel/thrust state, carrying/footing flags, and task goal vectors."
        }
        CreatureTask::SpacewarsShip => {
            "Destructible planet terrain, gravity/spin frame, enemy ship and shells stamped into hazard_cells, ship hull/fuel/weapon-heat/shield/swept-wings state, and waypoint/landing/gunnery directives."
        }
        CreatureTask::NesFalling => {
            "RAM-extracted platforms, hazards (stamped into hazard_cells + objects), coins, player kinematics and grounded flag; 288 px viewport horizon; no raw NES pixels."
        }
        CreatureTask::NesSmb | CreatureTask::NesSmbGym => {
            "16x13 visible solid tile bitmask fused without inter-tile seam markers; dynamic lifts, hazards/firebars/hammers stamped into hazard_cells + hazard-first objects, coins/flagpole/waypoint as ego objects; 288 px viewport horizon; integer pixel pos & vx/vy, grounded flag, HUD timer; omits NES subpixels ($0400/$0433), facing register ($0033), and raw pixels."
        }
        CreatureTask::NesContra => {
            "RAM-extracted solid/one-way platforms, enemies/projectiles stamped into hazard_cells + hazard-first objects, destructible turrets/boss cores, 8-way aim/facing and weapon state; 288 px viewport horizon; no raw NES pixels."
        }
        CreatureTask::NesSmb2 => {
            "RAM-extracted solid/climbable tiles, enemies/spike hazards stamped into hazard_cells + hazard-first objects, vegetables/keys/doors/Birdo eggs, crouch-charge & carry state; 288 px viewport horizon; no raw NES pixels."
        }
        CreatureTask::NesBubbleBobble => {
            "RAM-extracted 28x24 room tile bitmask, enemies/hazards stamped into hazard_cells + hazard-first objects, bubbles (empty & trapped), fruits/items, facing & hurry-up state; 288 px viewport horizon; no raw NES pixels."
        }
        CreatureTask::NesSmb3 => {
            "Camera-aligned 18x17 horizontal / full 16-col vertical tile grid with P-switch swaps, moving lifts, active enemies & SpecialObj projectiles stamped into hazard_cells + hazard-first objects, suit/P-meter/fly/water/boss extras; 288 px viewport horizon; no raw NES pixels."
        }
        CreatureTask::NesLifeForce => {
            "Scroll-aligned 33x25 live $0500 ($E3B8) terrain collision bitmap (H & V stages), 17 object slots (enemies/bullets stamped into hazard_cells + hazard-first objects, capsules, Options), Gradius power bar, boss weakpoint/HP, and 2P co-op partner; 288 px viewport horizon; no raw NES pixels."
        }
    };
    BrainContractSummary {
        profile: binding.profile,
        senses: binding.senses,
        controls: binding.required_controls,
        decision_cadence: "1 tick (60 Hz)",
        observation_layout,
        sensory_notes,
    }
}

fn compact_snapshot_from_gen(g: &GenerationSummary, labels: &[&str; 6]) -> CompactGenSnapshot {
    CompactGenSnapshot {
        generation: g.generation,
        curriculum_tier: g.curriculum_tier,
        phase: g.phase,
        promoted: g.robust.as_ref().is_some_and(|r| r.promoted),
        door_exits: g.door_exits,
        elapsed_seconds: (g.elapsed_seconds * 100.0).round() / 100.0,
        best_terms: labeled_terms(labels, g.best_terms),
    }
}

fn labeled_terms(labels: &[&str; 6], values: [f64; 6]) -> BTreeMap<String, f64> {
    labels
        .iter()
        .zip(values)
        .map(|(k, v)| ((*k).to_owned(), (v * 1000.0).round() / 1000.0))
        .collect()
}

fn snapshot_from_gen(g: &GenerationSummary, labels: &[&str; 6]) -> InspectGenSnapshot {
    InspectGenSnapshot {
        tank_population: g.behavior.and_then(|b| b.tank),
        tank_promotion_sample: g
            .robust
            .as_ref()
            .filter(|r| r.promoted)
            .and_then(|r| r.tank),
        generation: g.generation,
        curriculum_tier: g.curriculum_tier,
        case_mix: g
            .config
            .case_mix
            .iter()
            .map(|p| p.slug().to_owned())
            .collect(),
        phase: g.phase,
        promoted: g.robust.as_ref().is_some_and(|r| r.promoted),
        champion_generation: g.champion.generation,
        door_exits: g.door_exits,
        elapsed_seconds: (g.elapsed_seconds * 100.0).round() / 100.0,
        episodes_per_second: (g.episodes_per_second * 100.0).round() / 100.0,
        best_terms: labeled_terms(labels, g.best_terms),
        mean_terms: labeled_terms(labels, g.mean_terms),
        champion_terms: labeled_terms(labels, g.champion.fitness.worse.terms()),
        champion_review_terms: g
            .champion
            .fitness
            .review
            .map(|r| labeled_terms(labels, r.worse.terms())),
        behavior: g
            .behavior
            .map(|b| creature_task::labeled_behavior(g.config.task, b)),
    }
}

fn build_remote_inspect_report(
    host_name: &str,
    run_name: &str,
    card: Option<&RunCardSummary>,
    queue: Option<&QueueSnapshot>,
    history: &[GenerationSummary],
    last_n: usize,
) -> Result<RemoteRunInspectReport, String> {
    let first = history
        .first()
        .ok_or_else(|| format!("Run '{run_name}' has no completed generations yet"))?;
    let latest = history.last().unwrap();
    let task = latest.config.task;
    let is_2d = if task != CreatureTask::ClockDuck {
        false
    } else if latest.config.auto_curriculum {
        let tier = latest
            .curriculum_tier
            .or_else(|| {
                latest
                    .config
                    .case_mix
                    .first()
                    .and_then(|p| p.curriculum_tier())
            })
            .unwrap_or(0);
        engine_common::ClockDuckCoursePattern::from_tier(tier)
            .is_some_and(engine_common::ClockDuckCoursePattern::is_2d)
    } else {
        !latest.config.case_mix.is_empty() && latest.config.case_mix.iter().all(|p| p.is_2d())
    };
    let labels = creature_task::term_names(task, is_2d);
    let qitem = queue.and_then(|qs| {
        qs.items
            .iter()
            .find(|i| queue_item_matches_run(i, run_name))
    });

    let mut tier_transitions = Vec::new();
    let mut robust_promotions = 0usize;
    for g in history {
        if g.robust.as_ref().is_some_and(|r| r.promoted) {
            robust_promotions += 1;
        }
        let mix: Vec<String> = g
            .config
            .case_mix
            .iter()
            .map(|p| p.slug().to_owned())
            .collect();
        let changed = tier_transitions.last().is_none_or(|prev: &TierTransition| {
            prev.tier != g.curriculum_tier || prev.case_mix != mix
        });
        if changed {
            tier_transitions.push(TierTransition {
                generation: g.generation,
                tier: g.curriculum_tier,
                case_mix: mix,
            });
        }
    }

    let champ_gen_num = latest.champion.generation;
    let champ_rec = history
        .iter()
        .rev()
        .find(|g| g.generation == champ_gen_num)
        .unwrap_or(latest);
    let tail_start = history.len().saturating_sub(last_n.clamp(1, 50));
    let recent: Vec<CompactGenSnapshot> = history[tail_start..]
        .iter()
        .map(|g| compact_snapshot_from_gen(g, &labels))
        .collect();

    Ok(RemoteRunInspectReport {
        host: host_name.to_owned(),
        run_name: run_name.to_owned(),
        queue_id: qitem.map(|i| i.id),
        label: qitem.map(|i| i.label.clone()).filter(|s| !s.is_empty()),
        task: task.slug().to_owned(),
        brain_contract: brain_contract_for_task(task),
        scoring_contract: creature_task::scoring_contract(task, is_2d, &latest.config.case_mix),
        state: card.map(|c| c.state),
        completed_generations: card
            .map_or(latest.generation, |c| c.completed.max(latest.generation)),
        target_generations: latest.config.generations,
        history_points: history.len(),
        current_tier: latest.curriculum_tier,
        current_case_mix: latest
            .config
            .case_mix
            .iter()
            .map(|p| p.slug().to_owned())
            .collect(),
        phase: latest.phase,
        champion_generation: champ_gen_num,
        stagnation_generations: latest.generation.saturating_sub(champ_gen_num),
        robust_promotions,
        term_labels: labels.map(str::to_owned),
        tier_transitions,
        first_generation: snapshot_from_gen(first, &labels),
        champion_generation_summary: snapshot_from_gen(champ_rec, &labels),
        latest_generation: snapshot_from_gen(latest, &labels),
        recent,
    })
}

fn print_remote_inspect(
    report: &RemoteRunInspectReport,
    format: OutputFormat,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut out = io::stdout().lock();
    match format {
        OutputFormat::Json => {
            serde_json::to_writer_pretty(&mut out, report)?;
            writeln!(out)?;
        }
        OutputFormat::Table => {
            let title = match &report.label {
                Some(l) => format!("{l} ({})", report.run_name),
                None => report.run_name.clone(),
            };
            writeln!(
                out,
                "Run {title} on '{}' — {} · gen {}/{} · tier {:?} ({}) · phase {:?} · {} promotions (champion gen {}, stagnation {}g)",
                report.host,
                report.task,
                report.completed_generations,
                report.target_generations,
                report.current_tier,
                report.current_case_mix.join(","),
                report.phase,
                report.robust_promotions,
                report.champion_generation,
                report.stagnation_generations,
            )?;
            writeln!(
                out,
                "  Brain: {} · {} · {} · controls=[{}]",
                report.brain_contract.profile,
                report.brain_contract.senses,
                report.brain_contract.decision_cadence,
                report.brain_contract.controls.join(", "),
            )?;
            writeln!(
                out,
                "  Scoring ({}): {} — {}",
                report.scoring_contract.order,
                report.scoring_contract.term_priority.join(" > "),
                report.scoring_contract.tier_focus,
            )?;
            if !report.scoring_contract.inactive_terms.is_empty() {
                writeln!(
                    out,
                    "  Inactive terms on this tier: {}",
                    report.scoring_contract.inactive_terms.join(", ")
                )?;
            }
            writeln!(
                out,
                "  Latest best terms: {:?}",
                report.latest_generation.best_terms
            )?;
            writeln!(
                out,
                "  Latest mean terms: {:?}",
                report.latest_generation.mean_terms
            )?;
            writeln!(
                out,
                "  Champion terms (gen {}): {:?}",
                report.champion_generation, report.champion_generation_summary.champion_terms
            )?;
            for (label, sides) in [
                (
                    "Latest population",
                    report.latest_generation.tank_population,
                ),
                (
                    "Champion promotion sample",
                    report.champion_generation_summary.tank_promotion_sample,
                ),
            ] {
                if let Some(sides) = sides {
                    for (side, t) in ["left", "right"].into_iter().zip(sides) {
                        writeln!(
                            out,
                            "  {label} ({side})  patrols {}/{}  kills {}/{}  shots {}  unauthorized {}  hits {}  dealt {:.1} HP  self-damage {:.1} HP  self-kills {}  rollovers {}",
                            t.completed_patrols,
                            t.patrols,
                            t.kills,
                            t.armed_visits,
                            t.shots,
                            t.unauthorized_shots,
                            t.hits,
                            t.damage_dealt,
                            t.self_damage,
                            t.self_kills,
                            t.rollovers
                        )?;
                    }
                }
            }
            if let Some(b) = &report.latest_generation.behavior {
                let parts: Vec<String> = b
                    .iter()
                    .map(|(k, v)| {
                        if let Some(stem) = k.strip_suffix("_fraction") {
                            format!("{stem}={:.0}%", v * 100.0)
                        } else if let Some(stem) = k.strip_suffix("_hz") {
                            format!("{stem}={v:.2}Hz")
                        } else {
                            format!("{k}={v:.2}")
                        }
                    })
                    .collect();
                writeln!(out, "  Behavior: {}", parts.join(" "))?;
            }
        }
    }
    Ok(())
}

fn resolve_brain_library(
    override_dir: Option<PathBuf>,
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    match override_dir {
        Some(dir) => Ok(dir),
        None => Ok(creature_brains::default_library_dir()?),
    }
}

#[allow(clippy::too_many_arguments)]
fn run_match_bench_command(
    candidate_spec: &str,
    opponent_specs: &[String],
    brain_spec: Option<&str>,
    opponent_brain_spec: Option<&str>,
    library: Option<PathBuf>,
    c3_combat: bool,
    seeds_spec: &str,
    seconds: u64,
    garrison: bool,
    planetary: bool,
    workers: Option<usize>,
    format: OutputFormat,
    json_out: Option<PathBuf>,
    baseline_path: Option<PathBuf>,
) -> Result<(), Box<dyn std::error::Error>> {
    let candidate = match_bench::parse_bot_controller(candidate_spec)?;
    let mut opponents = Vec::with_capacity(opponent_specs.len());
    for spec in opponent_specs {
        opponents.push(match_bench::parse_bot_controller(spec)?);
    }
    if opponents.is_empty() {
        return Err("at least one --opponent is required".into());
    }
    let seeds = match_bench::parse_seeds(seeds_spec)?;

    let needs_c3 = candidate == engine_common::SpacewarsController::C3ShipBot
        || opponents.contains(&engine_common::SpacewarsController::C3ShipBot);
    let lib_dir = if needs_c3 {
        resolve_brain_library(library).ok()
    } else {
        None
    };

    let candidate_driver = if candidate == engine_common::SpacewarsController::C3ShipBot {
        let resolved = c3_ship_host::resolve_ship_driver(lib_dir.as_deref(), brain_spec)?;
        if resolved.is_none() && brain_spec.is_none() {
            return Err(
                "no SpacewarsShip brain found in local library; pass --brain <SLUG_OR_PATH> or promote one first (`engine-agent brain promote --remote framework.local:7878 ship-v5 --name ship-v5`)"
                    .into(),
            );
        }
        resolved
    } else {
        None
    };
    let opponent_driver = if opponents.contains(&engine_common::SpacewarsController::C3ShipBot) {
        let spec = opponent_brain_spec.or(brain_spec);
        let resolved = c3_ship_host::resolve_ship_driver(lib_dir.as_deref(), spec)?;
        if resolved.is_none() && spec.is_none() {
            return Err(
                "opponent `c3-ship` requires a SpacewarsShip brain in local library or `--opponent-brain <SLUG_OR_PATH>`"
                    .into(),
            );
        }
        resolved
    } else {
        None
    };

    let baseline = match baseline_path {
        Some(path) => {
            let text = std::fs::read_to_string(&path)?;
            let parsed: match_bench::MatchBenchReport = serde_json::from_str(&text)?;
            Some(parsed)
        }
        None => None,
    };

    let config = match_bench::MatchBenchConfig {
        candidate,
        candidate_driver,
        opponents,
        opponent_driver,
        c3_combat,
        seeds,
        seconds,
        garrison,
        planetary,
        workers,
    };
    let report = match_bench::run_match_bench(&config)?;

    if let Some(path) = json_out {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, serde_json::to_vec_pretty(&report)?)?;
    }

    let mut out = io::stdout().lock();
    match format {
        OutputFormat::Table => {
            write!(
                out,
                "{}",
                match_bench::format_table(&report, baseline.as_ref())
            )?;
        }
        OutputFormat::Json => {
            serde_json::to_writer_pretty(&mut out, &report)?;
            writeln!(out)?;
        }
    }
    Ok(())
}

fn remote_champion(
    remote_addr: String,
    query: &str,
    name: &str,
    notes: Option<String>,
) -> Result<creature_brains::CreatureBrainEntry, Box<dyn std::error::Error>> {
    let addr = resolve_queue_remote(Some(remote_addr))?;
    let (client, _welcome) =
        RemoteClient::connect_blocking(addr, true, std::time::Duration::from_secs(6))?;
    let handle = client.handle();
    let (runs, queue) = fetch_remote_catalog_and_queue(&client, &handle);
    let resolved_name = resolve_remote_run_name(query, &runs, queue.as_ref())?;
    let task = runs
        .iter()
        .find(|r| r.name == resolved_name)
        .map(|r| r.task)
        .ok_or_else(|| format!("Resolved run '{resolved_name}' missing from remote catalog"))?;
    let (generation, arc_genome, _sample_case) = handle.get_run_champion(&resolved_name)?;
    client.disconnect();
    let source_run_id = Path::new(&resolved_name)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(&resolved_name)
        .to_owned();
    Ok(creature_brains::build_entry_from_genome(
        name,
        task,
        (*arc_genome).clone(),
        Some(generation),
        Some(source_run_id),
        notes,
    )?)
}

fn run_brain_command(action: BrainCommand) -> Result<(), Box<dyn std::error::Error>> {
    match action {
        BrainCommand::Promote {
            run_dir,
            remote,
            name,
            genome,
            library,
            out,
            compress,
            notes,
            overwrite,
        } => {
            let entry = if let Some(remote_addr) = remote {
                if genome.is_some() {
                    return Err(
                        "`--genome` is only supported for local run directories; `--remote` always promotes the run's latest champion"
                            .into(),
                    );
                }
                remote_champion(remote_addr, &run_dir.to_string_lossy(), &name, notes)?
            } else {
                creature_brains::build_entry_from_run(&run_dir, &name, genome.as_deref(), notes)?
            };
            if let Some(out_path) = out {
                if out_path.as_os_str() == "-" {
                    let bytes = creature_brains::encode_entry_bytes(&entry, compress)?;
                    let mut stdout = io::stdout().lock();
                    stdout.write_all(&bytes)?;
                    return Ok(());
                }
                let saved = creature_brains::save_to_path(&out_path, &entry, overwrite)?;
                let mut stdout = io::stdout().lock();
                writeln!(
                    stdout,
                    "Saved C3 brain '{}' (slug={}, task={}, gen={}, genome={}) -> {}",
                    entry.origin.name,
                    entry.slug,
                    entry.origin.task.slug(),
                    entry
                        .origin
                        .generation
                        .map_or_else(|| "-".into(), |g| g.to_string()),
                    &entry.genome_id[..12.min(entry.genome_id.len())],
                    saved.display(),
                )?;
                return Ok(());
            }
            let lib_dir = resolve_brain_library(library)?;
            let saved = if compress {
                creature_brains::save_compressed(&lib_dir, &entry, overwrite)?
            } else {
                creature_brains::save(&lib_dir, &entry, overwrite)?
            };
            let mut stdout = io::stdout().lock();
            writeln!(
                stdout,
                "Saved C3 brain '{}' (slug={}, task={}, gen={}, genome={}) -> {}",
                entry.origin.name,
                entry.slug,
                entry.origin.task.slug(),
                entry
                    .origin
                    .generation
                    .map_or_else(|| "-".into(), |g| g.to_string()),
                &entry.genome_id[..12.min(entry.genome_id.len())],
                saved.display(),
            )?;
            Ok(())
        }
        BrainCommand::List { library, format } => {
            let lib_dir = resolve_brain_library(library)?;
            let catalog = creature_brains::list(&lib_dir);
            let mut out = io::stdout().lock();
            match format {
                OutputFormat::Json => {
                    #[derive(serde::Serialize)]
                    struct BrainSummary<'a> {
                        slug: &'a str,
                        name: &'a str,
                        task: &'a str,
                        generation: Option<u32>,
                        genome_id: &'a str,
                        source_run_id: Option<&'a str>,
                        notes: Option<&'a str>,
                    }
                    let rows: Vec<BrainSummary<'_>> = catalog
                        .entries
                        .iter()
                        .map(|e| BrainSummary {
                            slug: &e.slug,
                            name: &e.origin.name,
                            task: e.origin.task.slug(),
                            generation: e.origin.generation,
                            genome_id: &e.genome_id,
                            source_run_id: e.origin.source_run_id.as_deref(),
                            notes: e.origin.notes.as_deref(),
                        })
                        .collect();
                    serde_json::to_writer_pretty(&mut out, &rows)?;
                    writeln!(out)?;
                }
                OutputFormat::Table => {
                    if catalog.entries.is_empty() {
                        writeln!(out, "No saved C3 creature brains in {}", lib_dir.display())?;
                    } else {
                        writeln!(out, "| Slug | Name | Task | Gen | Genome | Run |")?;
                        writeln!(out, "| --- | --- | --- | ---: | --- | --- |")?;
                        for e in &catalog.entries {
                            writeln!(
                                out,
                                "| {} | {} | {} | {} | {} | {} |",
                                e.slug,
                                e.origin.name,
                                e.origin.task.slug(),
                                e.origin
                                    .generation
                                    .map_or_else(|| "-".into(), |g| g.to_string()),
                                &e.genome_id[..12.min(e.genome_id.len())],
                                e.origin.source_run_id.as_deref().unwrap_or("-"),
                            )?;
                        }
                    }
                    for warning in &catalog.warnings {
                        eprintln!("warning: {warning}");
                    }
                }
            }
            Ok(())
        }
        BrainCommand::Show { brain, library } => {
            let lib_dir = resolve_brain_library(library)?;
            let entry = creature_brains::load_spec(&lib_dir, &brain)?;
            #[derive(serde::Serialize)]
            struct BrainDetails<'a> {
                slug: &'a str,
                genome_id: &'a str,
                parameters: usize,
                binding: &'a engine_common::brain_controls::BrainBinding,
                origin: &'a creature_brains::CreatureBrainOrigin,
            }
            let details = BrainDetails {
                slug: &entry.slug,
                genome_id: &entry.genome_id,
                parameters: entry.genome.parameter_count(),
                binding: &entry.binding,
                origin: &entry.origin,
            };
            let mut out = io::stdout().lock();
            serde_json::to_writer_pretty(&mut out, &details)?;
            writeln!(out)?;
            Ok(())
        }
        BrainCommand::Delete { slug, library } => {
            let lib_dir = resolve_brain_library(library)?;
            creature_brains::delete(&lib_dir, &slug)?;
            let mut out = io::stdout().lock();
            writeln!(out, "Deleted C3 brain '{slug}' from {}", lib_dir.display())?;
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[test]
    fn train_and_edit_share_the_same_sparse_settings() {
        let parsed = crate::Args::try_parse_from([
            "engine-agent",
            "train",
            "duck-clock",
            "--population",
            "12",
            "--case-mix",
            "two-jump,platforms",
            "--out",
            "/tmp/duck",
        ])
        .unwrap();
        let Some(Command::Train { settings, .. }) = parsed.command else {
            panic!("train")
        };
        let mut config = TrainerConfig::default();
        settings.apply(&mut config);
        assert_eq!(config.population, 12);
        assert_eq!(
            config.case_mix,
            [
                CoursePattern::ClockDuck(engine_common::ClockDuckCoursePattern::TwoJump),
                CoursePattern::ClockDuck(engine_common::ClockDuckCoursePattern::Platforms),
            ]
        );
        let parsed = crate::Args::try_parse_from([
            "engine-agent",
            "edit",
            "/tmp/duck",
            "--sigma",
            "0.2",
            "--adaptive-mutation",
            "true",
            "--islands",
            "3",
        ])
        .unwrap();
        let Some(Command::Edit { settings, .. }) = parsed.command else {
            panic!("edit")
        };
        let expected = TrainerConfig {
            sigma: 0.2,
            adaptive_mutation: true,
            islands: 3,
            ..config.clone()
        };
        settings.apply(&mut config);
        assert_eq!(config, expected);
    }

    #[test]
    fn cli_accepts_2d_patterns_and_auto_curriculum() {
        let parsed = crate::Args::try_parse_from([
            "engine-agent",
            "train",
            "duck-clock",
            "--case-mix",
            "steps,overhangs,forks,parkour-2d,dense-2d,tanks",
            "--auto-curriculum",
            "true",
            "--out",
            "/tmp/duck2d",
        ])
        .unwrap();
        let Some(Command::Train { settings, .. }) = parsed.command else {
            panic!("train")
        };
        let mut config = TrainerConfig::default();
        settings.apply(&mut config);
        assert!(config.auto_curriculum);
        assert_eq!(config.case_mix, CreatureTask::ClockDuck.curriculum_tiers());
    }

    #[test]
    fn cli_accepts_smb_sim_backend_flag() {
        let parsed = crate::Args::try_parse_from([
            "engine-agent",
            "train",
            "nes-smb-gym",
            "--smb-sim",
            "sketch",
            "--out",
            "/tmp/smb-sketch",
        ])
        .unwrap();
        let Some(Command::Train { settings, .. }) = parsed.command else {
            panic!("train")
        };
        let mut config = TrainerConfig::nes_smb_gym(None);
        assert_eq!(config.smb_sim, SmbSimBackend::Nes);
        settings.apply(&mut config);
        assert_eq!(config.smb_sim, SmbSimBackend::Sketch);
        assert!(config.validate().is_ok());
    }

    #[test]
    fn analyze_cli_parses_single_multi_and_rejects_pattern_plus_suite() {
        let parsed = crate::Args::try_parse_from([
            "engine-agent",
            "analyze",
            "/tmp/run-a",
            "/tmp/run-b",
            "--pattern",
            "steps",
            "--population-sample",
            "0",
            "--format",
            "json",
            "--workers",
            "2",
        ])
        .unwrap();
        let Some(Command::Analyze {
            directories,
            pattern,
            population_sample,
            format,
            workers,
            ..
        }) = parsed.command
        else {
            panic!("analyze")
        };
        assert_eq!(
            directories,
            vec![PathBuf::from("/tmp/run-a"), PathBuf::from("/tmp/run-b")]
        );
        assert_eq!(
            pattern,
            Some(CoursePattern::ClockDuck(
                engine_common::ClockDuckCoursePattern::Steps
            ))
        );
        assert_eq!(population_sample, 0);
        assert!(matches!(format, OutputFormat::Json));
        assert_eq!(workers, Some(2));

        assert!(
            crate::Args::try_parse_from([
                "engine-agent",
                "analyze",
                "/tmp/run-a",
                "--pattern",
                "steps",
                "--suite",
                "2d",
            ])
            .is_err()
        );
    }

    #[test]
    fn serve_and_attach_serve_cli_flags_parse() {
        let parsed = crate::Args::try_parse_from([
            "engine-agent",
            "serve",
            "--root",
            "/var/lib/spacewars-trainer/duck-clock",
            "--watch-dir",
            "/tmp/ablation-a",
            "--watch-dir",
            "/tmp/ablation-b",
            "--bind",
            "0.0.0.0:7878",
            "--name",
            "framework",
            "--auto-start",
            "--islands",
            "3",
        ])
        .unwrap();
        let Some(Command::Serve {
            root,
            watch_dirs,
            bind,
            name,
            advertise,
            read_only,
            auto_start,
            settings,
            ..
        }) = parsed.command
        else {
            panic!("serve");
        };
        assert_eq!(root, PathBuf::from("/var/lib/spacewars-trainer/duck-clock"));
        assert_eq!(
            watch_dirs,
            vec![
                PathBuf::from("/tmp/ablation-a"),
                PathBuf::from("/tmp/ablation-b")
            ]
        );
        assert_eq!(bind, "0.0.0.0:7878");
        assert_eq!(name.as_deref(), Some("framework"));
        assert!(advertise);
        assert!(!read_only);
        assert!(auto_start);
        assert_eq!(settings.islands, Some(3));

        // `--serve` works both bare (default address) and with an explicit bind address.
        let bare = crate::Args::try_parse_from([
            "engine-agent",
            "train",
            "duck-clock",
            "--out",
            "/tmp/r1",
            "--serve",
        ])
        .unwrap();
        let Some(Command::Train { serve_args, .. }) = bare.command else {
            panic!("train");
        };
        let opts = serve_args.into_options().unwrap().unwrap();
        assert_eq!(opts.bind, "0.0.0.0:7878");
        assert!(opts.advertise_mdns);

        let custom = crate::Args::try_parse_from([
            "engine-agent",
            "resume",
            "/tmp/r1",
            "--serve",
            "127.0.0.1:9001",
            "--serve-name",
            "lab",
            "--serve-advertise",
            "false",
            "--serve-read-only",
        ])
        .unwrap();
        let Some(Command::Resume { serve_args, .. }) = custom.command else {
            panic!("resume");
        };
        let opts = serve_args.into_options().unwrap().unwrap();
        assert_eq!(opts.bind, "127.0.0.1:9001");
        assert_eq!(opts.host_name.as_deref(), Some("lab"));
        assert!(!opts.advertise_mdns);
        assert!(opts.read_only);

        let watch = crate::Args::try_parse_from([
            "engine-agent",
            "watch",
            "/tmp/phase1/s1-A",
            "/tmp/phase1/s2-B",
            "--bind",
            "0.0.0.0:7879",
            "--name",
            "garden-watch",
            "--read-only",
        ])
        .unwrap();
        let Some(Command::Watch {
            paths,
            bind,
            name,
            read_only,
            ..
        }) = watch.command
        else {
            panic!("watch");
        };
        assert_eq!(
            paths,
            vec![
                PathBuf::from("/tmp/phase1/s1-A"),
                PathBuf::from("/tmp/phase1/s2-B")
            ]
        );
        assert_eq!(bind, "0.0.0.0:7879");
        assert_eq!(name.as_deref(), Some("garden-watch"));
        assert!(read_only);
    }

    #[test]
    fn brain_cli_parses_promote_list_show_and_delete() {
        let promote = crate::Args::try_parse_from([
            "engine-agent",
            "brain",
            "promote",
            "/tmp/run-1",
            "--name",
            "Duck V13",
            "--notes",
            "variable jump",
            "--overwrite",
        ])
        .unwrap();
        let Some(Command::Brain {
            action:
                BrainCommand::Promote {
                    run_dir,
                    name,
                    notes,
                    overwrite,
                    ..
                },
        }) = promote.command
        else {
            panic!("brain promote");
        };
        assert_eq!(run_dir, PathBuf::from("/tmp/run-1"));
        assert_eq!(name, "Duck V13");
        assert_eq!(notes.as_deref(), Some("variable jump"));
        assert!(overwrite);

        let remote_promote = crate::Args::try_parse_from([
            "engine-agent",
            "brain",
            "promote",
            "--remote",
            "framework.local:7878",
            "ship-v5",
            "--name",
            "ship-v5",
            "--overwrite",
        ])
        .unwrap();
        let Some(Command::Brain {
            action:
                BrainCommand::Promote {
                    run_dir,
                    remote,
                    name,
                    overwrite,
                    ..
                },
        }) = remote_promote.command
        else {
            panic!("remote brain promote");
        };
        assert_eq!(run_dir, PathBuf::from("ship-v5"));
        assert_eq!(remote.as_deref(), Some("framework.local:7878"));
        assert_eq!(name, "ship-v5");
        assert!(overwrite);

        let bench = crate::Args::try_parse_from([
            "engine-agent",
            "match-bench",
            "--candidate",
            "c3-ship",
            "--brain",
            "ship-v5",
            "--opponent",
            "recovery-v1,learned-flight-v1",
            "--no-c3-combat",
            "--seeds",
            "1..=4",
            "--seconds",
            "120",
            "--no-garrison",
            "--json-out",
            "/tmp/out.json",
            "--baseline",
            "/tmp/base.json",
        ])
        .unwrap();
        let Some(Command::MatchBench {
            candidate,
            opponents,
            brain,
            no_c3_combat,
            seeds,
            seconds,
            no_garrison,
            json_out,
            baseline,
            ..
        }) = bench.command
        else {
            panic!("match-bench command");
        };
        assert_eq!(candidate, "c3-ship");
        assert_eq!(opponents, vec!["recovery-v1", "learned-flight-v1"]);
        assert_eq!(brain.as_deref(), Some("ship-v5"));
        assert!(no_c3_combat);
        assert_eq!(seeds, "1..=4");
        assert_eq!(seconds, 120);
        assert!(no_garrison);
        assert_eq!(json_out, Some(PathBuf::from("/tmp/out.json")));
        assert_eq!(baseline, Some(PathBuf::from("/tmp/base.json")));

        assert!(matches!(
            crate::Args::try_parse_from(["engine-agent", "brain", "list", "--format", "json"])
                .unwrap()
                .command,
            Some(Command::Brain {
                action: BrainCommand::List {
                    format: OutputFormat::Json,
                    ..
                }
            })
        ));
        assert!(matches!(
            crate::Args::try_parse_from(["engine-agent", "brain", "show", "duck-v13"])
                .unwrap()
                .command,
            Some(Command::Brain {
                action: BrainCommand::Show { .. }
            })
        ));
        assert!(matches!(
            crate::Args::try_parse_from(["engine-agent", "brain", "delete", "duck-v13"])
                .unwrap()
                .command,
            Some(Command::Brain {
                action: BrainCommand::Delete { .. }
            })
        ));
    }

    #[test]
    fn queue_cli_parses_add_train_add_resume_and_control_commands() {
        let add = crate::Args::try_parse_from([
            "engine-agent",
            "queue",
            "--remote",
            "framework.local:7878",
            "add-train",
            "tank-clock",
            "--name",
            "tank-v1",
            "--generations",
            "2000",
            "--islands",
            "4",
            "--max-minutes",
            "240",
            "--stagnation-limit",
            "1000",
            "--target-tier",
            "2",
            "--auto-analyze",
        ])
        .unwrap();
        let Some(Command::Queue {
            remote,
            action:
                QueueCommand::AddTrain {
                    recipe: Recipe::TankClock,
                    name,
                    generations,
                    max_minutes,
                    stagnation_limit,
                    target_tier,
                    auto_analyze,
                    settings,
                    ..
                },
        }) = add.command
        else {
            panic!("queue add-train");
        };
        assert_eq!(remote.as_deref(), Some("framework.local:7878"));
        assert_eq!(name.as_deref(), Some("tank-v1"));
        assert_eq!(generations, Some(2000));
        assert_eq!(settings.islands, Some(4));
        assert_eq!(max_minutes, Some(240));
        assert_eq!(stagnation_limit, Some(1000));
        assert_eq!(target_tier, Some(2));
        assert!(auto_analyze);

        let resume = crate::Args::try_parse_from([
            "engine-agent",
            "queue",
            "add-resume",
            "/var/lib/spacewars-trainer/clock-crow/crow-v1-4k",
            "--add-generations",
            "4000",
            "--max-minutes",
            "180",
        ])
        .unwrap();
        assert!(matches!(
            resume.command,
            Some(Command::Queue {
                action: QueueCommand::AddResume {
                    add_generations: Some(4000),
                    max_minutes: Some(180),
                    ..
                },
                ..
            })
        ));
        assert!(matches!(
            crate::Args::try_parse_from([
                "engine-agent",
                "queue",
                "move",
                "3",
                "up",
                "--steps",
                "2"
            ])
            .unwrap()
            .command,
            Some(Command::Queue {
                action: QueueCommand::Move {
                    id: 3,
                    direction: QueueDirection::Up,
                    steps: 2,
                },
                ..
            })
        ));
        assert!(matches!(
            crate::Args::try_parse_from(["engine-agent", "queue", "pause-after", "on"])
                .unwrap()
                .command,
            Some(Command::Queue {
                action: QueueCommand::PauseAfter {
                    state: ToggleArg::On
                },
                ..
            })
        ));
        assert!(matches!(
            crate::Args::try_parse_from([
                "engine-agent",
                "queue",
                "schedule",
                "--slots",
                "3",
                "--slice-minutes",
                "20",
                "--mode",
                "priority"
            ])
            .unwrap()
            .command,
            Some(Command::Queue {
                action: QueueCommand::Schedule {
                    slots: Some(3),
                    slice_minutes: Some(20),
                    slice_seconds: None,
                    mode: Some(QueueModeArg::Priority),
                },
                ..
            })
        ));
        assert!(matches!(
            crate::Args::try_parse_from([
                "engine-agent",
                "queue",
                "schedule",
                "--slice-seconds",
                "45"
            ])
            .unwrap()
            .command,
            Some(Command::Queue {
                action: QueueCommand::Schedule {
                    slots: None,
                    slice_minutes: None,
                    slice_seconds: Some(45),
                    mode: None,
                },
                ..
            })
        ));
        assert!(
            crate::Args::try_parse_from([
                "engine-agent",
                "queue",
                "schedule",
                "--slice-minutes",
                "10",
                "--slice-seconds",
                "60",
            ])
            .is_err()
        );
        assert!(matches!(
            crate::Args::try_parse_from(["engine-agent", "queue", "pause", "4"])
                .unwrap()
                .command,
            Some(Command::Queue {
                action: QueueCommand::Pause { id: 4 },
                ..
            })
        ));
        assert!(matches!(
            crate::Args::try_parse_from(["engine-agent", "queue", "resume", "4"])
                .unwrap()
                .command,
            Some(Command::Queue {
                action: QueueCommand::Resume { id: 4 },
                ..
            })
        ));
        assert!(matches!(
            crate::Args::try_parse_from([
                "engine-agent",
                "queue",
                "--remote",
                "framework.local:7878",
                "runs",
                "--format",
                "json",
            ])
            .unwrap()
            .command,
            Some(Command::Queue {
                remote: Some(_),
                action: QueueCommand::Runs {
                    format: OutputFormat::Json
                },
            })
        ));
        assert!(matches!(
            crate::Args::try_parse_from([
                "engine-agent",
                "queue",
                "inspect",
                "smb-v1",
                "--last",
                "15",
                "--format",
                "json",
            ])
            .unwrap()
            .command,
            Some(Command::Queue {
                action: QueueCommand::Inspect {
                    last: 15,
                    format: OutputFormat::Json,
                    ..
                },
                ..
            })
        ));
        assert!(matches!(
            crate::Args::try_parse_from([
                "engine-agent",
                "analyze",
                "--remote",
                "framework.local:7878",
                "--format",
                "json",
                "smb-v1",
            ])
            .unwrap()
            .command,
            Some(Command::Analyze {
                remote: Some(_),
                format: OutputFormat::Json,
                ..
            })
        ));
    }

    #[test]
    fn resolve_remote_run_name_matches_catalog_label_id_and_server_path() {
        let runs = vec![RunCardSummary {
            name: "managed/run-smb-v1-1798284673".into(),
            run_id: "abc".into(),
            task: CreatureTask::NesSmb,
            completed: 436,
            generations: 8000,
            is_live: true,
            is_managed: true,
            selected: true,
            state: RemoteRunState::Running,
            seed: 1,
            population: 100,
            cases_per_generation: 6,
            islands: 4,
            adaptive_mutation: true,
            auto_curriculum: true,
            curriculum_tier: Some(1),
            mix_label: "SMB Auto".into(),
            phase: Some(Phase::Plateau),
            champion_generation: Some(397),
            champion_worse_exits: 1,
            champion_better_exits: 1,
            episodes_per_second: 55.0,
            left_exit_rate: Some(0.1),
            right_exit_rate: Some(0.1),
            fall_rate: Some(0.8),
            run_rate: Some(0.99),
            progress_sparkline: vec![],
        }];
        let queue = QueueSnapshot {
            version: engine_agent::remote::QUEUE_VERSION,
            next_id: 15,
            pause_after_current: false,
            active_slots: 4,
            schedule_mode: engine_agent::remote::QueueScheduleMode::Priority,
            slice_seconds: 900,
            current_slice_elapsed_seconds: 10,
            current_slice_elapsed_ms: 10_000,
            items: vec![engine_agent::remote::QueueItem {
                id: 14,
                label: "smb-v1".into(),
                spec: QueueJobSpec::Train {
                    config: TrainerConfig::nes_smb(None),
                    seed: None,
                },
                stop: QueueStopConditions::default(),
                auto_analyze: true,
                status: QueueJobStatus::Running,
                paused: false,
                task: Some(CreatureTask::NesSmb),
                run_dir_name: Some("run-smb-v1-1798284673".into()),
                run_dir_path: Some(
                    "/var/lib/spacewars-trainer/managed/run-smb-v1-1798284673".into(),
                ),
                run_id: Some("abc".into()),
                started_at_unix: Some(1),
                finished_at_unix: None,
                elapsed_seconds: 100,
                elapsed_ms: 100_000,
                completed_generations: 436,
                target_generations: 8000,
                curriculum_tier: Some(1),
                reason: None,
                report_path: None,
            }],
        };

        for query in [
            "managed/run-smb-v1-1798284673",
            "run-smb-v1-1798284673",
            "/var/lib/spacewars-trainer/managed/run-smb-v1-1798284673",
            "smb-v1",
            "14",
            "#14",
        ] {
            assert_eq!(
                resolve_remote_run_name(query, &runs, Some(&queue)).unwrap(),
                "managed/run-smb-v1-1798284673",
                "query={query}"
            );
        }
        assert!(resolve_remote_run_name("nonexistent", &runs, Some(&queue)).is_err());
    }

    #[test]
    fn scoring_contract_explains_lexicographic_resets_and_ship_dwell_terms() {
        let ship_t0 = creature_task::scoring_contract(
            CreatureTask::SpacewarsShip,
            true,
            &[CoursePattern::SpacewarsShip(
                engine_common::SpacewarsShipCoursePattern::ShipFlight,
            )],
        );
        assert_eq!(ship_t0.order, "lexicographic");
        assert!(ship_t0.inactive_terms.is_empty());
        assert!(ship_t0.tier_focus.contains("dwell-started episodes"));
        assert!(ship_t0.tier_focus.contains("800/1000"));
        assert!(ship_t0.tier_focus.contains("in-zone stabilization"));
        assert!(ship_t0.resetting_residual_terms.contains(&"Milestones"));
        assert!(ship_t0.resetting_residual_terms.contains(&"Hits"));

        let ship_t3 = creature_task::scoring_contract(
            CreatureTask::SpacewarsShip,
            true,
            &[CoursePattern::SpacewarsShip(
                engine_common::SpacewarsShipCoursePattern::ShipGunnery,
            )],
        );
        assert!(ship_t3.inactive_terms.is_empty());
        assert!(ship_t3.tier_focus.contains("damage quarters"));

        let smb = creature_task::scoring_contract(
            CreatureTask::NesSmb,
            true,
            &[CoursePattern::NesSmb(
                engine_common::NesSmbCoursePattern::Smb1_2,
            )],
        );
        assert!(smb.resetting_residual_terms.contains(&"Distance"));
        assert!(smb.note.contains("reset to 0"));
        assert!(smb.note.contains("75% graduation bar"));
        assert!(ship_t0.note.contains("75% graduation bar"));

        let gym_bidir = creature_task::scoring_contract(
            CreatureTask::NesSmbGym,
            true,
            &[CoursePattern::NesSmbGym(
                engine_common::NesSmbGymCoursePattern::GymRooms,
            )],
        );
        assert_eq!(gym_bidir.inactive_terms, vec!["Segments"]);
        assert_eq!(gym_bidir.resetting_residual_terms, vec!["Distance"]);
        assert!(gym_bidir.note.contains("persistent off-spawn liveness"));
        assert!(gym_bidir.note.contains("75% graduation bar"));

        let gym_combos = creature_task::scoring_contract(
            CreatureTask::NesSmbGym,
            true,
            &[CoursePattern::NesSmbGym(
                engine_common::NesSmbGymCoursePattern::GymCombos,
            )],
        );
        assert!(gym_combos.inactive_terms.is_empty());
        assert!(gym_combos.note.contains("bidirectional 1-screen rooms"));
    }

    #[test]
    fn labeled_behavior_uses_task_specific_fields_without_duck_leakage() {
        let sample = engine_agent::trainer::GenerationBehavior {
            tank: None,
            run_fraction: 0.72,
            jump_fraction: 0.896,
            jump_press_hz: 1.42,
            grounded_jump_fraction: 0.5,
            dive_fraction: 0.03,
            ledge_fraction: 0.54,
            airborne_fraction: 1.0,
            fall_fraction: 0.12,
            goal_push_fraction: 0.88,
            left_exit_fraction: 0.25,
            right_exit_fraction: 0.5,
            wall_jumps_per_visit: 0.0,
            wall_slide_fraction: 0.0,
            blast_knocks_per_visit: 0.0,
            left_move_fraction: 0.15,
            jumps_per_visit: 4.5,
            jumps_per_clear: 3.2,
        };

        let ship = creature_task::labeled_behavior(CreatureTask::SpacewarsShip, sample);
        assert_eq!(ship.get("thrust_fraction"), Some(&0.896));
        assert_eq!(ship.get("thrust_pulse_hz"), Some(&1.42));
        assert_eq!(ship.get("brake_or_wings_fraction"), Some(&0.72));
        assert_eq!(ship.get("weapon_fire_fraction"), Some(&0.03));
        assert_eq!(ship.get("wings_swept_fraction"), Some(&0.54));
        assert_eq!(ship.get("in_flight_fraction"), Some(&1.0));
        assert_eq!(ship.get("crash_fraction"), Some(&0.12));
        for forbidden in [
            "jump_fraction",
            "jump_press_hz",
            "run_fraction",
            "dive_fraction",
            "ledge_fraction",
            "wall_jumps_per_visit",
            "wall_slide_fraction",
            "goal_push_fraction",
        ] {
            assert!(
                !ship.contains_key(forbidden),
                "SpacewarsShip behavior leaked duck key '{forbidden}'"
            );
        }

        let tank = creature_task::labeled_behavior(CreatureTask::ClockTank, sample);
        assert_eq!(tank.get("fire_held_fraction"), Some(&0.896));
        assert_eq!(tank.get("right_success_fraction"), Some(&0.5));
        assert!(!tank.contains_key("right_victory_fraction"));
        let terms = creature_task::scoring_contract(CreatureTask::ClockTank, true, &[]);
        assert_eq!(terms.term_priority[0], "Successes");
        assert_eq!(terms.resetting_residual_terms, terms.term_priority[1..5]);
        assert!(terms.tier_focus.contains("patrol"));
        assert_eq!(tank.get("reload_ready_fraction"), Some(&0.54));
        assert_eq!(tank.get("destroyed_fraction"), Some(&0.12));
        assert!(!tank.contains_key("jump_fraction"));
        assert!(!tank.contains_key("ledge_fraction"));
        assert!(!tank.contains_key("wall_slide_fraction"));

        let smb = creature_task::labeled_behavior(CreatureTask::NesSmb, sample);
        assert_eq!(smb.get("run_b_fraction"), Some(&0.72));
        assert_eq!(smb.get("powered_up_fraction"), Some(&0.54));
        assert_eq!(smb.get("death_fraction"), Some(&0.12));
        assert!(!smb.contains_key("ledge_fraction"));
        assert!(!smb.contains_key("wall_slide_fraction"));

        let bb = creature_task::labeled_behavior(CreatureTask::NesBubbleBobble, sample);
        assert_eq!(bb.get("bubble_fire_fraction"), Some(&0.72));
        assert!(!bb.contains_key("dive_fraction"));
        assert!(!bb.contains_key("ledge_fraction"));

        let lf = creature_task::labeled_behavior(CreatureTask::NesLifeForce, sample);
        assert_eq!(lf.get("fire_fraction"), Some(&0.896));
        assert_eq!(lf.get("power_up_fraction"), Some(&0.72));
        assert_eq!(lf.get("upgraded_fraction"), Some(&0.54));
        assert!(!lf.contains_key("jump_fraction"));
        assert!(!lf.contains_key("ledge_fraction"));
        assert!(!lf.contains_key("airborne_fraction"));

        let duck = creature_task::labeled_behavior(CreatureTask::ClockDuck, sample);
        assert!(duck.contains_key("ledge_fraction"));
        assert!(duck.contains_key("wall_jumps_per_visit"));
        assert!(duck.contains_key("wall_slide_fraction"));
    }
}
