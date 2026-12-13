//! Command-line access to the job owner used by the Training view.
use clap::{Args, Subcommand, ValueEnum};
use engine_agent::{
    duck_analysis::{self, AnalysisConfig, AnalysisSuite},
    duck_recipe,
    trainer::{Trainer, TrainerConfig},
    training_workers::{EpisodePool, WorkerConfig},
};
use engine_common::ClockDuckCoursePattern;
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
        #[arg(long)]
        seed: Option<u64>,
        #[arg(long)]
        generations: Option<u32>,
        #[arg(long)]
        workers: Option<usize>,
        /// Start from a compatible genome file or a content ID in --genome-dir.
        #[arg(long, value_name = "FILE_OR_ID")]
        start_from: Vec<String>,
        #[arg(long, requires = "start_from")]
        genome_dir: Option<PathBuf>,
        /// Return after this many generations, leaving the run resumable.
        #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
        stop_after: Option<u32>,
        #[command(flatten)]
        settings: Settings,
    },
    /// Continue an exact checkpoint from the same engine build.
    Resume {
        directory: PathBuf,
        #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
        stop_after: Option<u32>,
    },
    /// Score the last saved champion, scripted duck and random play on both
    /// doors of qualification courses, which no run trains or checks on.
    Evaluate {
        directory: PathBuf,
        /// Saved genome file or ID in the run's store. Defaults to the latest champion.
        #[arg(long, value_name = "FILE_OR_ID")]
        genome: Option<String>,
        /// Restrict the held-out suite to this course pattern.
        #[arg(long, value_parser = pattern)]
        pattern: Option<ClockDuckCoursePattern>,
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
        #[command(flatten)]
        settings: Settings,
    },
    /// Analyze trained vs. untrained behavior, sensory reliance, weight drift,
    /// and population diversity across one or more saved runs (read-only).
    Analyze {
        /// One or more Clock duck training run directories.
        #[arg(required = true)]
        directories: Vec<PathBuf>,
        /// Restrict the held-out suite to a single course pattern.
        #[arg(long, value_parser = pattern, conflicts_with = "suite")]
        pattern: Option<ClockDuckCoursePattern>,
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
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub(super) enum AnalyzeSuiteArg {
    Auto,
    #[value(name = "2d")]
    Curriculum2d,
    #[value(name = "1d")]
    Classic1d,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub(super) enum OutputFormat {
    Table,
    Json,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub(super) enum Recipe {
    DuckClock,
}

fn pattern(value: &str) -> Result<ClockDuckCoursePattern, String> {
    ClockDuckCoursePattern::parse_slug(value).ok_or_else(|| {
        format!(
            "Unknown pattern '{value}'. Choose platforms, terraces, two-jump, shortcut, parkour, steps, overhangs, forks, parkour-2d or dense-2d."
        )
    })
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
    case_mix: Option<Vec<ClockDuckCoursePattern>>,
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
            if auto && config.case_mix.iter().all(|p| !p.is_2d()) {
                config.case_mix = vec![ClockDuckCoursePattern::Steps];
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
) -> Result<(), Box<dyn std::error::Error>> {
    let until = match stop_after {
        Some(n) => trainer
            .completed()
            .saturating_add(n)
            .min(trainer.config().generations),
        None => trainer.config().generations,
    };
    let mut out = io::stdout().lock();
    while trainer.completed() < until {
        let generation = trainer.run_generation()?;
        serde_json::to_writer(&mut out, generation.summary())?;
        writeln!(out)?;
        out.flush()?;
    }
    Ok(())
}

pub(super) fn run(command: Command) -> Result<(), Box<dyn std::error::Error>> {
    match command {
        Command::Train {
            recipe: Recipe::DuckClock,
            out,
            seed,
            generations,
            workers,
            start_from,
            genome_dir,
            stop_after,
            settings,
        } => {
            let mut config = TrainerConfig::default();
            if let Some(seed) = seed {
                config.seed = seed;
            }
            if let Some(n) = generations {
                config.generations = n;
            }
            if let Some(n) = workers {
                config.workers = n;
            }
            settings.apply(&mut config);
            let store = genome_dir.unwrap_or_else(|| PathBuf::from("genomes"));
            let seeds = start_from
                .iter()
                .map(|value| warm_genome(value, &store))
                .collect::<Result<Vec<_>, _>>()?;
            advance(Trainer::seeded(config, out, seeds)?, stop_after)
        }
        Command::Resume {
            directory,
            stop_after,
        } => advance(Trainer::resume(directory)?, stop_after),
        Command::Evaluate {
            directory,
            genome,
            pattern,
            seed,
            cases,
            workers,
        } => {
            let pool = EpisodePool::new(workers.map_or_else(WorkerConfig::default, |workers| {
                WorkerConfig::Fixed { workers }
            }))?;
            let champion = match genome {
                Some(value) => warm_genome(&value, &directory.join("genomes"))?,
                None => Trainer::read_champion(&directory)?,
            };
            let report =
                duck_recipe::evaluate_held_out(&champion, seed, cases, pattern, Some(&pool))?;
            let mut out = io::stdout().lock();
            serde_json::to_writer(&mut out, &report)?;
            writeln!(out)?;
            Ok(())
        }
        Command::Edit {
            directory,
            settings,
        } => {
            let generation = Trainer::modify_edit(&directory, |config| {
                let previous = config.clone();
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
        } => {
            let pool = EpisodePool::new(workers.map_or_else(WorkerConfig::default, |workers| {
                WorkerConfig::Fixed { workers }
            }))?;
            let resolved_suite = match pattern {
                Some(p) => AnalysisSuite::Pattern(p),
                None => match suite {
                    AnalyzeSuiteArg::Auto => AnalysisSuite::Auto,
                    AnalyzeSuiteArg::Curriculum2d => AnalysisSuite::Curriculum2d,
                    AnalyzeSuiteArg::Classic1d => AnalysisSuite::Classic1d,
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
                ClockDuckCoursePattern::TwoJump,
                ClockDuckCoursePattern::Platforms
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
        assert_eq!(config.case_mix, ClockDuckCoursePattern::CURRICULUM_2D);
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
        assert_eq!(pattern, Some(ClockDuckCoursePattern::Steps));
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
}
