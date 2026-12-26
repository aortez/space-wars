//! Command-line access to the job owner used by the Training view.
use clap::{Args, Subcommand, ValueEnum};
use engine_agent::{
    creature_brains,
    duck_analysis::{self, AnalysisConfig, AnalysisSuite},
    duck_recipe,
    remote::{
        AttachedServer, DEFAULT_PORT, ManagedServeOptions, ManagedServer, ServeOptions,
        WatchServeOptions, WatchServer, normalize_remote_addr,
    },
    trainer::{Trainer, TrainerConfig},
    training_workers::{EpisodePool, WorkerConfig},
};
use engine_common::{CoursePattern, CreatureTask};
use spacewars_ai::{c3::C3Genome, model::MAX_MODEL_BYTES};
use std::{
    fs::File,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

#[derive(Debug, Subcommand)]
pub(super) enum Command {
    /// Start a population and write one JSON record per completed generation.
    Train {
        #[arg(value_enum)]
        recipe: Recipe,
        /// Directory for checkpoints, genomes, replays and generation history.
        #[arg(long)]
        out: PathBuf,
        /// External `.nes` ROM image path for user-supplied NES recipes (e.g. `nes-smb`).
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
        /// Optional external `.nes` ROM path override (e.g. for `nes-smb` runs).
        #[arg(long, value_name = "PATH")]
        rom: Option<PathBuf>,
        #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
        stop_after: Option<u32>,
        #[command(flatten)]
        serve_args: AttachServeArgs,
    },
    /// Run a persistent headless trainer daemon that remote UI heads can attach to.
    Serve {
        /// Default training task when starting a fresh run (`duck-clock`, `spaceling-flat`, `spaceling-planet`, `nes-falling`, or `nes-smb`).
        #[arg(long, value_enum, default_value_t = Recipe::DuckClock)]
        recipe: Recipe,
        /// Root directory where managed runs (`run-*`) and `last-run` are stored.
        #[arg(long)]
        root: PathBuf,
        /// Optional external `.nes` ROM image path for `nes-smb` managed runs.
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
        /// Override evaluation task (enables cross-body transfer tests such as
        /// evaluating a Clock Duck genome on `spaceling-flat` or `nes-falling`).
        #[arg(long, value_enum)]
        task: Option<Recipe>,
        /// Optional external `.nes` ROM image path for `nes-smb` evaluation.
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
        /// One or more training run directories.
        #[arg(required = true)]
        directories: Vec<PathBuf>,
        /// Optional external `.nes` ROM image path for `nes-smb` analysis.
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
}

#[derive(Debug, Subcommand)]
pub(super) enum BrainCommand {
    /// Promote a training run's champion (or a specific genome file/ID) into the C3 brain library.
    Promote {
        /// Saved training run directory containing `checkpoint.json` and `genomes/`.
        run_dir: PathBuf,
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
    #[value(name = "spaceling-flat")]
    SpacelingFlat,
    #[value(name = "spaceling-planet")]
    SpacelingPlanet,
    #[value(name = "nes-falling")]
    NesFalling,
    #[value(name = "nes-smb")]
    NesSmb,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub(super) enum OutputFormat {
    Table,
    Json,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub(super) enum Recipe {
    DuckClock,
    SpacelingFlat,
    SpacelingPlanet,
    NesFalling,
    NesSmb,
}

impl Recipe {
    const fn task(self) -> CreatureTask {
        match self {
            Self::DuckClock => CreatureTask::ClockDuck,
            Self::SpacelingFlat => CreatureTask::SpacelingFlat,
            Self::SpacelingPlanet => CreatureTask::SpacelingPlanet,
            Self::NesFalling => CreatureTask::NesFalling,
            Self::NesSmb => CreatureTask::NesSmb,
        }
    }
}

fn pattern(value: &str) -> Result<CoursePattern, String> {
    CoursePattern::parse_slug(value).ok_or_else(|| {
        format!(
            "Unknown pattern '{value}'. Choose platforms, terraces, two-jump, shortcut, parkour, steps, overhangs, forks, parkour-2d, dense-2d, flat-gaps, steps-boulders, platforms-jetpack, rough-shove, planet-loop, planet-ridges, planet-jetpack, planet-shove, falling-survive, falling-arcade, falling-night, falling-turbo, smb-1-1, smb-1-2, smb-1-3, smb-1-4, smb-world-1, smb-water, smb-world-2, smb-mid-game, smb-late-game or smb-full-game."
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
    /// Automatically graduate through 2D tiers (steps -> dense-2d) at >= 75% exits.
    #[arg(long)]
    auto_curriculum: Option<bool>,
    /// Soft machine CPU target (%) when running with automatic workers (`workers = 0`).
    #[arg(long, value_parser = clap::value_parser!(u8).range(1..=100))]
    target_cpu: Option<u8>,
    /// Number of semi-isolated island demes (`1` disables islands).
    #[arg(long)]
    islands: Option<usize>,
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
                Recipe::SpacelingFlat => TrainerConfig::spaceling_flat(),
                Recipe::SpacelingPlanet => TrainerConfig::spaceling_planet(),
                Recipe::NesFalling => TrainerConfig::nes_falling(),
                Recipe::NesSmb => TrainerConfig::nes_smb(rom),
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
                Recipe::SpacelingFlat => TrainerConfig::spaceling_flat(),
                Recipe::SpacelingPlanet => TrainerConfig::spaceling_planet(),
                Recipe::NesFalling => TrainerConfig::nes_falling(),
                Recipe::NesSmb => TrainerConfig::nes_smb(rom),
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
            if default_config.task == CreatureTask::NesSmb {
                let _ = engine_agent::nes_training::smb::resolve_rom_for_run(
                    default_config.rom_path.as_deref(),
                    None,
                    default_config.rom_identity.as_deref(),
                )?;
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
                "Remote Clock duck trainer '{}' listening on {} (root: {})",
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
            if resolved_task == CreatureTask::NesSmb {
                let saved_rom = saved_cfg
                    .as_ref()
                    .filter(|c| c.task == CreatureTask::NesSmb)
                    .and_then(|c| c.rom_path.as_deref());
                let expected_id = saved_cfg
                    .as_ref()
                    .filter(|c| c.task == CreatureTask::NesSmb)
                    .and_then(|c| c.rom_identity.as_deref());
                let image = engine_agent::nes_training::smb::resolve_rom_for_run(
                    rom.as_deref(),
                    saved_rom,
                    expected_id,
                )?;
                engine_agent::nes_training::smb::register_rom_image(image);
            }
            let pool = EpisodePool::new(workers.map_or_else(WorkerConfig::default, |workers| {
                WorkerConfig::Fixed { workers }
            }))?;
            let champion = match genome {
                Some(value) => warm_genome(&value, &directory.join("genomes"))?,
                None => Trainer::read_champion(&directory)?,
            };
            let report = duck_recipe::evaluate_held_out_for_task(
                resolved_task,
                &champion,
                seed,
                cases,
                pattern,
                Some(&pool),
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
            let mut smb_saved_path: Option<PathBuf> = None;
            let mut smb_expected_ids: Vec<String> = Vec::new();
            let mut needs_smb = pattern.is_some_and(|p| p.task() == CreatureTask::NesSmb)
                || matches!(suite, AnalyzeSuiteArg::NesSmb);
            for dir in &directories {
                if let Ok(cfg) = Trainer::read_config(dir)
                    && cfg.task == CreatureTask::NesSmb
                {
                    needs_smb = true;
                    if smb_saved_path.is_none() {
                        smb_saved_path = cfg.rom_path;
                    }
                    if let Some(id) = cfg.rom_identity {
                        smb_expected_ids.push(id);
                    }
                }
            }
            if needs_smb {
                let first_expected = smb_expected_ids.first().map(String::as_str);
                let image = engine_agent::nes_training::smb::resolve_rom_for_run(
                    rom.as_deref(),
                    smb_saved_path.as_deref(),
                    first_expected,
                )?;
                for expected in &smb_expected_ids {
                    engine_agent::nes_training::smb::verify_rom_identity(&image, expected)?;
                }
                engine_agent::nes_training::smb::register_rom_image(image);
            }
            let pool = EpisodePool::new(workers.map_or_else(WorkerConfig::default, |workers| {
                WorkerConfig::Fixed { workers }
            }))?;
            let resolved_suite = match pattern {
                Some(p) => AnalysisSuite::Pattern(p),
                None => match suite {
                    AnalyzeSuiteArg::Auto => AnalysisSuite::Auto,
                    AnalyzeSuiteArg::Curriculum2d => AnalysisSuite::Curriculum2d,
                    AnalyzeSuiteArg::Classic1d => AnalysisSuite::Classic1d,
                    AnalyzeSuiteArg::SpacelingFlat => AnalysisSuite::SpacelingFlat,
                    AnalyzeSuiteArg::SpacelingPlanet => AnalysisSuite::SpacelingPlanet,
                    AnalyzeSuiteArg::NesFalling => AnalysisSuite::NesFalling,
                    AnalyzeSuiteArg::NesSmb => AnalysisSuite::NesSmb,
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
    }
}

fn resolve_brain_library(
    override_dir: Option<PathBuf>,
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    match override_dir {
        Some(dir) => Ok(dir),
        None => Ok(creature_brains::default_library_dir()?),
    }
}

fn run_brain_command(action: BrainCommand) -> Result<(), Box<dyn std::error::Error>> {
    match action {
        BrainCommand::Promote {
            run_dir,
            name,
            genome,
            library,
            out,
            compress,
            notes,
            overwrite,
        } => {
            let entry =
                creature_brains::build_entry_from_run(&run_dir, &name, genome.as_deref(), notes)?;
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
            "steps,overhangs,forks,parkour-2d,dense-2d",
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
}
