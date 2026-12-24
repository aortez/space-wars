//! The Clock trainer runs DirtSim's evolution on a deterministic population
//! and commits one scored generation at a time.
use crate::{
    creature_task::{self, CreatureCase},
    duck_recipe::{
        self, DuckControls, DuckSwimCase, DuckSwimKind, DuckSwimPairFitness, DuckSwimProgress,
        DuckSwimScore, Fitness, Score, Visit,
    },
    evolution::runtime_id,
    training_workers::{EpisodePool, WorkerConfig, WorkerControl},
};
use engine_common::{
    ClockDuckCoursePattern, ClockDuckOutcome, CoursePattern, CreatureTask, SpacelingCoursePattern,
    SpacelingPlanetCoursePattern,
};
use serde::{Deserialize, Serialize};
use spacewars_ai::c3::{C3Genome, EvolutionDraws, PARAMETER_LIMIT};
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

mod selection;
mod store;
#[cfg(test)]
mod tests;

pub use crate::duck_recipe::MirrorAggregation;
pub use selection::{
    ArmStats, MIGRATION_INTERVAL, MIN_ARM_SHARE, Mutation, MutationArm, MutationStats, Phase,
    SelectionKey,
};
pub use store::Contract as TrainerContract;

/// How earlier curriculum tiers (`0..tier`) participate in training and promotion.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CurriculumReviewMode {
    /// Legacy default: mix review courses directly into every training and
    /// robust batch, summing review and primary exits equally.
    #[default]
    Mixed,
    /// Dedicate 100% of per-generation training and primary robust batches to
    /// the active curriculum tier, enforcing earlier-tier retention as a
    /// separate floor during robust champion promotion and graduation.
    PrimaryRobustRetention,
}

/// Outcome of attempting to persist a generation edit under the boundary lock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditOutcome {
    /// Edit persisted for the given effective generation.
    Scheduled(u32),
    /// No future unscheduled generation remains (for example, the final
    /// generation is already reserved or completed).
    NoFutureGeneration,
}

/// Maximum generations allowed in a single training run.
pub const MAX_GENERATIONS: u32 = 100_000;
/// Course sets a robust check plays, as DirtSim's robustFitnessEvaluationCount.
const ROBUST_SAMPLES: usize = 3;
/// Pure primary-tier mirrored pairs scored before advancing a 2D curriculum tier.
/// Requires >= 75% worse-door exits (6/8) on the primary tier alone so easier
/// review courses cannot push an unmastered policy into the next tier.
const GRADUATION_EXAM_CASES: usize = 8;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrainerConfig {
    /// Which creature / scenario task this run trains (`clock-duck` by default).
    #[serde(default)]
    pub task: CreatureTask,
    /// Genomes kept from each generation. Each generation after the first
    /// also scores as many children.
    pub population: usize,
    pub seed: u64,
    pub generations: u32,
    /// Distinct weights each child changes by N(0, sigma), spread over every layer.
    pub perturbations: usize,
    /// Weights each child redraws from N(0, 2 sigma).
    pub resets: usize,
    pub sigma: f32,
    /// Raises the mutation while the champion goes without improving, as
    /// DirtSim does.
    pub adaptive_mutation: bool,
    pub tournament: usize,
    pub case_mix: Vec<CoursePattern>,
    /// Training courses per generation, each visited from both doors. Each
    /// promotion check plays three more sets of this many.
    pub cases_per_generation: usize,
    pub workers: usize,
    /// Soft machine CPU target (%) when `workers == 0` (`WorkerConfig::Auto`).
    #[serde(default = "default_target_cpu_percent")]
    pub target_cpu_percent: u8,
    /// Advance automatically through the 2D course curriculum (Tiers 0–4) when
    /// the champion's robust median reaches >= 75% worse-door exits.
    #[serde(default)]
    pub auto_curriculum: bool,
    /// Number of semi-isolated island demes that split the population for
    /// breeding and selection, with periodic fixed one-way ring migration.
    /// Clamped at runtime so every island holds at least two genomes when possible.
    #[serde(default = "default_islands")]
    pub islands: usize,
    /// Generations between fixed one-way ring migrations (`0` disables migration).
    #[serde(default = "default_migration_interval")]
    pub migration_interval: u32,
    /// How earlier curriculum tiers are checked alongside the active tier.
    #[serde(default)]
    pub curriculum_review: CurriculumReviewMode,
    /// How left- and right-door scores combine across mirrored course pairs.
    #[serde(default)]
    pub mirror_aggregation: MirrorAggregation,
    /// Add one seeded 15-second mirrored composite bank-to-bank swim pair each
    /// generation alongside the dry courses (`CreatureTask::ClockDuck` only).
    #[serde(default)]
    pub swim_lesson: bool,
    /// Weight assigned to global swim percentile rank in multi-objective
    /// breeding (`0.0..=0.5`, default `0.20`) when `swim_lesson` is enabled.
    #[serde(default = "default_swim_weight")]
    pub swim_weight: f32,
    /// Optional per-island swim percentile weights (`0.0..=1.0`, one entry per
    /// effective island) enabling multi-objective island specialization (e.g.
    /// wet diving nursery -> balanced bridge -> dry specialist). Empty uses
    /// `swim_weight` uniformly across all islands.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub swim_island_weights: Vec<f32>,
    /// Fraction of training swim pairs replaced with mirrored in-water
    /// [`DuckSwimKind::BankExit`] exercises (`0.0..=0.5`, default `0.0`).
    /// Live qualification remains purely full composite courses regardless.
    #[serde(default)]
    pub swim_bank_exit_fraction: f32,
    /// Fraction of training swim pairs replaced with mirrored near-bank
    /// [`DuckSwimKind::BankReturn`] (return-to-pool-waypoint then exit)
    /// exercises (`0.0..=0.5`, with `swim_bank_exit_fraction +
    /// swim_bank_return_fraction <= 0.5`, default `0.0`).
    #[serde(default)]
    pub swim_bank_return_fraction: f32,
    /// Fraction of total training swim pairs drawn as in-water
    /// [`DuckSwimKind::PoolDive`] starts carved strictly from the `Submerged`
    /// budget (`0.0..=0.5` and `<= (1 - bank_exit - bank_return) * 0.75`,
    /// default `0.0`).
    #[serde(default)]
    pub swim_pool_dive_fraction: f32,
    /// When enabled alongside `swim_lesson`, evaluates a second mirrored
    /// [`DuckSwimKind::BankExit`] pair every generation in addition to the
    /// primary `Submerged`/`PoolDive`/`Surface` pair and averages their global
    /// swim percentiles (`0.5 * primary + 0.5 * bank_exit`) so diving and
    /// bank-climbing skills are selected simultaneously without slot-0 whiplash.
    #[serde(default)]
    pub swim_paired_bank_exit: bool,
    /// Mask polar `water_coverage` to empty while preserving immersion, dive
    /// reserve, and recharge body state (matched-shape A/B water-vision control).
    #[serde(default)]
    pub mask_water_map: bool,
}

fn default_target_cpu_percent() -> u8 {
    75
}

fn default_islands() -> usize {
    2
}

fn default_migration_interval() -> u32 {
    MIGRATION_INTERVAL
}

fn default_swim_weight() -> f32 {
    0.20
}

impl Default for TrainerConfig {
    fn default() -> Self {
        Self {
            task: CreatureTask::ClockDuck,
            population: 50,
            seed: 1,
            generations: 100,
            // DirtSim's budget and its raising. Random genomes need steps
            // this large to find their first jump: with 50 weights at 0.02
            // the kept genomes became one family that walks into the first
            // gap.
            perturbations: 200,
            resets: 1,
            sigma: 0.05,
            adaptive_mutation: true,
            tournament: 3,
            // The duck trains on Parkour, the courses with challenges. The
            // other patterns stay available to a run's mix.
            case_mix: vec![CoursePattern::ClockDuck(ClockDuckCoursePattern::Parkour)],
            // DirtSim scores four visits, two from each door, but its score
            // grows with how fast and how far a duck gets. Ours mostly counts
            // whether the duck left, and four visits rank ducks too poorly to
            // promote the right champion. Six courses rank them no better
            // than four for the visits they cost, as general-trainer.md
            // describes.
            cases_per_generation: 4,
            workers: 0,
            target_cpu_percent: default_target_cpu_percent(),
            auto_curriculum: false,
            islands: default_islands(),
            migration_interval: default_migration_interval(),
            curriculum_review: CurriculumReviewMode::default(),
            mirror_aggregation: MirrorAggregation::default(),
            swim_lesson: false,
            swim_weight: default_swim_weight(),
            swim_island_weights: Vec::new(),
            swim_bank_exit_fraction: 0.0,
            swim_bank_return_fraction: 0.0,
            swim_pool_dive_fraction: 0.0,
            swim_paired_bank_exit: false,
            mask_water_map: false,
        }
    }
}

impl TrainerConfig {
    /// Preset starting a progressive 2D curriculum run at Tier 0 (`Steps`),
    /// advancing automatically through Tier 5 (`Digits`) as exits reach 75%.
    /// Uses six mirrored course pairs per generation so Tier 2+ always pairs
    /// four primary courses with two stratified review slots (`tier - 1` plus
    /// an earlier tier) while reducing single-generation selection noise.
    pub fn curriculum_2d() -> Self {
        Self {
            task: CreatureTask::ClockDuck,
            case_mix: vec![CoursePattern::ClockDuck(ClockDuckCoursePattern::Steps)],
            cases_per_generation: 6,
            auto_curriculum: true,
            ..Self::default()
        }
    }

    /// Preset starting a Spacewars-scale flat Spaceling curriculum run at Tier 0
    /// (`FlatGaps`), advancing automatically through Tier 3 (`RoughShove`).
    pub fn spaceling_flat() -> Self {
        Self {
            task: CreatureTask::SpacelingFlat,
            case_mix: vec![CoursePattern::SpacelingFlat(
                SpacelingCoursePattern::FlatGaps,
            )],
            auto_curriculum: true,
            ..Self::default()
        }
    }

    /// Preset starting a Stage 1B curved rotating-planet Spaceling curriculum run
    /// at Tier 0 (`PlanetLoop`), advancing automatically through Tier 3 (`PlanetShove`).
    pub fn spaceling_planet() -> Self {
        Self {
            task: CreatureTask::SpacelingPlanet,
            case_mix: vec![CoursePattern::SpacelingPlanet(
                SpacelingPlanetCoursePattern::PlanetLoop,
            )],
            auto_curriculum: true,
            ..Self::default()
        }
    }

    /// Effective island count for this population size (at least 1, and at most
    /// `population / 2` so every island can hold a local leader and challenger).
    pub fn effective_islands(&self) -> usize {
        self.islands.clamp(1, (self.population / 2).max(1))
    }

    /// Swim percentile weight applied to `island` (`swim_weight` when
    /// `swim_island_weights` is empty).
    pub fn island_swim_weight(&self, island: usize) -> f32 {
        self.swim_island_weights
            .get(island)
            .copied()
            .unwrap_or(self.swim_weight)
    }

    /// True when swimming participates in breeding selection on at least one island.
    pub fn uses_swim_selection(&self) -> bool {
        self.swim_lesson
            && if self.swim_island_weights.is_empty() {
                self.swim_weight > 0.0
            } else {
                self.swim_island_weights.iter().any(|&w| w > 0.0)
            }
    }

    pub fn validate(&self) -> Result<(), String> {
        if !(2..=256).contains(&self.population)
            || !(1..=self.population).contains(&self.tournament)
            || !(1..=16).contains(&self.islands)
        {
            return Err(
                "Population must be 2–256, islands 1–16, and tournament size must fit the population"
                    .into(),
            );
        }
        if !(1..=MAX_GENERATIONS).contains(&self.generations)
            || !(1..=32).contains(&self.cases_per_generation)
            || self.workers > 64
            || !(1..=100).contains(&self.target_cpu_percent)
        {
            return Err(format!(
                "Choose 1–{MAX_GENERATIONS} generations, 1–32 cases, 0–64 workers and 1–100% CPU target"
            ));
        }
        if self.perturbations > 100_000
            || self.resets > 100_000
            || !(0.0..=PARAMETER_LIMIT).contains(&self.sigma)
        {
            return Err("Choose 0–100000 perturbations and resets, and a sigma of 0–8".into());
        }
        if self.case_mix.iter().any(|p| p.task() != self.task) {
            return Err(format!(
                "Every course pattern in case_mix must belong to task {}",
                self.task.slug()
            ));
        }
        if self.auto_curriculum && self.case_mix.iter().any(|p| p.curriculum_tier().is_none()) {
            return Err("Auto curriculum requires tiered curriculum course patterns".into());
        }
        if self.swim_lesson && self.task != CreatureTask::ClockDuck {
            return Err("Swim lessons are supported only for the Clock duck task".into());
        }
        if !self.swim_weight.is_finite() || !(0.0..=0.5).contains(&self.swim_weight) {
            return Err("Choose a swim_weight between 0.0 and 0.5".into());
        }
        if !self.swim_island_weights.is_empty() {
            if self.swim_island_weights.len() != self.effective_islands() {
                return Err(format!(
                    "swim_island_weights must have one entry per island ({}, got {})",
                    self.effective_islands(),
                    self.swim_island_weights.len()
                ));
            }
            if self
                .swim_island_weights
                .iter()
                .any(|w| !w.is_finite() || !(0.0..=1.0).contains(w))
            {
                return Err("Choose every swim_island_weights entry between 0.0 and 1.0".into());
            }
        }
        if !self.swim_bank_exit_fraction.is_finite()
            || !(0.0..=0.5).contains(&self.swim_bank_exit_fraction)
        {
            return Err("Choose a swim_bank_exit_fraction between 0.0 and 0.5".into());
        }
        if !self.swim_bank_return_fraction.is_finite()
            || !(0.0..=0.5).contains(&self.swim_bank_return_fraction)
        {
            return Err("Choose a swim_bank_return_fraction between 0.0 and 0.5".into());
        }
        if f64::from(self.swim_bank_exit_fraction) + f64::from(self.swim_bank_return_fraction)
            > 0.5 + 1e-6
        {
            return Err(
                "swim_bank_exit_fraction + swim_bank_return_fraction must be at most 0.5".into(),
            );
        }
        if self.swim_paired_bank_exit && self.swim_bank_exit_fraction > 0.0 {
            return Err(
                "Choose either swim_paired_bank_exit or swim_bank_exit_fraction > 0.0, not both"
                    .into(),
            );
        }
        if !self.swim_pool_dive_fraction.is_finite()
            || !(0.0..=0.5).contains(&self.swim_pool_dive_fraction)
        {
            return Err("Choose a swim_pool_dive_fraction between 0.0 and 0.5".into());
        }
        let submerged_budget = (1.0
            - f64::from(self.swim_bank_exit_fraction)
            - f64::from(self.swim_bank_return_fraction))
            * 0.75;
        if f64::from(self.swim_pool_dive_fraction) > submerged_budget + 1e-6 {
            return Err(
                "swim_pool_dive_fraction must fit within the remaining Submerged budget ((1 - bank_exit - bank_return) * 0.75)"
                    .into(),
            );
        }
        creature_task::training_cases(self.task, self.seed, 0, &self.case_mix, 1)
            .map_err(reason)?;
        Ok(())
    }

    /// The mutation these settings give each child.
    pub fn mutation(&self) -> Mutation {
        Mutation {
            perturbations: self.perturbations,
            resets: self.resets,
            sigma: self.sigma,
        }
    }

    fn validate_edit(&self, original: &Self) -> Result<(), String> {
        self.validate()?;
        if self.task != original.task || self.seed != original.seed {
            return Err("Run task and seed are fixed at creation".into());
        }
        Ok(())
    }

    pub fn worker_config(&self) -> WorkerConfig {
        if self.workers == 0 {
            WorkerConfig::Auto {
                target_cpu_percent: self.target_cpu_percent,
                max_workers: 0,
            }
        } else {
            WorkerConfig::Fixed {
                workers: self.workers,
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Replay {
    pub generation: u32,
    pub genome_id: String,
    #[serde(skip)]
    live_genome: Option<Arc<C3Genome>>,
    #[serde(flatten)]
    visit: Visit,
}

impl std::ops::Deref for Replay {
    type Target = Visit;
    fn deref(&self) -> &Visit {
        &self.visit
    }
}
impl Replay {
    /// Live scoring can publish a new offspring before its checkpoint is saved.
    pub fn live_genome(&self) -> Option<Arc<C3Genome>> {
        self.live_genome.clone()
    }
    pub fn controls_at(&self, tick: u64) -> DuckControls {
        self.visit.control_at(tick)
    }
    pub fn ticks(&self) -> u64 {
        self.visit.progress.tick
    }
}

/// One generation's most recently finished visit. A slow viewer skips visits
/// which have already been replaced. Taking a visit never interrupts scoring.
#[derive(Clone, Default)]
pub struct LatestVisit(Arc<Mutex<Completion>>);

#[derive(Default)]
struct Completion {
    index: usize,
    pending: Option<Arc<Replay>>,
}

impl LatestVisit {
    pub fn take(&self) -> Option<Arc<Replay>> {
        self.0.lock().unwrap().pending.take()
    }
}

/// Selects which genomes to copy when seeding a new run from an existing saved run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunSeedMode {
    /// Carry over the run's kept breeding population (preserving island order).
    Population,
    /// Seed slot 0 with the run's validated champion and fill remaining slots randomly.
    Champion,
}

/// Compatible genomes and source curriculum metadata loaded from a saved run.
#[derive(Debug, Clone)]
pub struct RunSeedData {
    pub genomes: Vec<C3Genome>,
    pub source_task: CreatureTask,
    pub source_tier: Option<u8>,
}

/// Population-wide behavioral telemetry summarized across every scored visit in a generation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GenerationBehavior {
    pub run_fraction: f32,
    pub jump_fraction: f32,
    pub jump_press_hz: f32,
    pub grounded_jump_fraction: f32,
    pub dive_fraction: f32,
    pub ledge_fraction: f32,
    pub airborne_fraction: f32,
    pub fall_fraction: f32,
    pub goal_push_fraction: f32,
    pub left_exit_fraction: f32,
    pub right_exit_fraction: f32,
    #[serde(default)]
    pub wall_jumps_per_visit: f32,
    #[serde(default)]
    pub wall_slide_fraction: f32,
    /// Fraction of mirrored course pairs exited from BOTH entrances.
    #[serde(default)]
    pub both_ways_exit_fraction: f32,
    /// Exit fraction on visits belonging to the active primary tier (or all visits when not in curriculum).
    #[serde(default)]
    pub primary_exit_fraction: f32,
    /// Exit fraction on curriculum review visits (`0.0` when no review visits were scored).
    #[serde(default)]
    pub review_exit_fraction: f32,
    /// Mean ledge-catch transitions per scored visit.
    #[serde(default)]
    pub ledge_catches_per_visit: f32,
    /// Mean dive-triggered ledge releases per scored visit.
    #[serde(default)]
    pub ledge_dive_releases_per_visit: f32,
}

/// Pairwise weight-space diversity across the kept population (read-only telemetry).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PopulationDiversity {
    pub within_island_distance: f32,
    pub between_island_distance: f32,
    pub island_leader_distance: f32,
    pub unique_genomes: u32,
}

/// Retention result for a single earlier curriculum tier inside [`ReviewRetention`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TierReviewRetention {
    pub tier: u8,
    pub exits: u32,
    pub visits: u32,
    pub min_exits: u32,
    pub passed: bool,
}

/// Separate earlier-tier retention check recorded under `PrimaryRobustRetention`.
/// Requires each reviewed earlier tier to independently pass its 50% exit floor
/// so an easier tier (e.g. `Steps`) cannot mask forgetting on `tier - 1` (e.g. `Overhangs`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewRetention {
    pub exits: u32,
    pub visits: u32,
    pub min_exits: u32,
    pub passed: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tiers: Vec<TierReviewRetention>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GenerationSummary {
    pub run_id: String,
    pub generation: u32,
    pub config: TrainerConfig,
    /// The generation's leader on its training courses: its exits,
    /// crossings, gaps, progress and ticks alive, totaled over the visits
    /// from its worse door.
    pub best_terms: [f64; 6],
    /// The leader's visits in entrance order (left, right), each [exits, visits].
    pub door_exits: [[u32; 2]; 2],
    /// The leader's robust check, when its fitness beat the champion's.
    pub robust: Option<RobustCheck>,
    /// The genome promoted last, which the best replay shows.
    pub champion: Champion,
    /// The mutation that bred this generation's children.
    pub mutation: Mutation,
    /// The training phase after this generation, which sets the next mutation
    /// in an adaptive run.
    pub phase: Phase,
    /// The mean and standard deviation over every genome scored.
    pub mean_terms: [f64; 6],
    pub spread_terms: [f64; 6],
    pub elapsed_seconds: f64,
    pub episodes_per_second: f64,
    /// Active 2D curriculum tier (`0..=4`) when `config.auto_curriculum` is on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curriculum_tier: Option<u8>,
    /// Recorded when this generation's champion graduated to the next 2D tier,
    /// including its apples-to-apples re-baselined fitness on `to_tier`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curriculum_graduation: Option<CurriculumGraduation>,
    /// Population-wide motor and outcome rates aggregated across all scored visits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub behavior: Option<GenerationBehavior>,
    /// Island migration, champion pinning, and per-arm mutation effectiveness telemetry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mutation_stats: Option<MutationStats>,
    /// Weight-space diversity across the kept breeding population and islands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diversity: Option<PopulationDiversity>,
    /// Composite swim-lesson progress, NES dry/wet rank diagnostics, and
    /// separate dual-qualified live candidate when `config.swim_lesson` is on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swim: Option<SwimSummary>,
}

/// Evaluation context under which a [`LiveChampion`] qualified.
/// Changing any of these fields (including tier graduation or toggling
/// `mask_water_map`) triggers revalidation or expiration of the incumbent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LiveChampionContext {
    pub tier: Option<u8>,
    pub case_mix: Vec<CoursePattern>,
    pub cases_per_generation: usize,
    pub curriculum_review: CurriculumReviewMode,
    pub mirror_aggregation: MirrorAggregation,
    pub mask_water_map: bool,
}

impl LiveChampionContext {
    fn from_config(config: &TrainerConfig, tier: Option<u8>) -> Self {
        let case_mix = match tier {
            Some(t) => vec![
                CoursePattern::from_task_tier(config.task, t).expect("clamped curriculum tier"),
            ],
            None => config.case_mix.clone(),
        };
        Self {
            tier,
            case_mix,
            cases_per_generation: config.cases_per_generation,
            curriculum_review: config.curriculum_review,
            mirror_aggregation: config.mirror_aggregation,
            mask_water_map: config.mask_water_map,
        }
    }
}

/// Separate live Clock candidate tracked independently of the dry curriculum
/// benchmark champion: requires demonstrated two-way swimming alongside
/// current-tier dry retention and earlier-tier reviews so marginal early swim
/// scores never veto dry tier progress while deployment still selects a
/// verified swimmer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LiveChampion {
    pub genome: String,
    pub generation: u32,
    pub context: LiveChampionContext,
    pub dry_fitness: Fitness,
    pub swim_both_ways: u32,
    pub swim_completed: u32,
    pub swim_visits: u32,
    pub swim_median: DuckSwimPairFitness,
}

/// Per-generation composite swim lesson telemetry and NES dry/wet diagnostics.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SwimSummary {
    pub submerged_case: bool,
    /// Explicit lesson kind (`submerged`, `surface`, `bank_exit`, `bank_return`, `pool_dive`).
    /// `None` only on pre-v8.1 records where `submerged_case` selects `Submerged` vs `Surface`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lesson_kind: Option<DuckSwimKind>,
    pub completion_fraction: f32,
    pub both_ways_fraction: f32,
    /// Fraction of visits reaching the underwater target (`None` on non-submerged draws).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub underwater_fraction: Option<f32>,
    pub surface_fraction: f32,
    pub far_bank_fraction: f32,
    /// Fraction of visits making any dry grounded contact past the far bank edge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub far_bank_contact_fraction: Option<f32>,
    /// Mean peak consecutive inland grounded streak (`0..=FAR_BANK_GROUNDED_TICKS`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mean_max_far_bank_streak: Option<f32>,
    /// Mean tick of `StageKind::Underwater` hit among submerged visits that reached it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mean_underwater_tick: Option<f32>,
    /// Mean tick of `StageKind::Surface` hit among visits that reached it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mean_surface_tick: Option<f32>,
    /// Mean horizontal error (in duck radii) from the surface waypoint on first ascent
    /// back to `<= 80%` immersion after tagging underwater.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mean_ascent_lateral_error_r: Option<f32>,
    /// Mean remaining ticks at `StageKind::Surface` hit among visits that reached it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mean_surface_remaining_ticks: Option<f32>,
    pub mean_stages: f32,
    pub mean_leg_progress: f32,
    pub mean_max_submerged: f32,
    pub mean_dive_ticks: f32,
    pub mean_swim_strokes: f32,
    /// Mean submerged ticks per visit where held Jump suppressed an available Dive request.
    pub mean_suppressed_dive_ticks: f32,
    pub nes_pairs: u32,
    pub nes_dry_ties: u32,
    pub nes_conflicts: u32,
    pub nes_wet_decided: u32,
    pub best_swim: DuckSwimPairFitness,
    /// Paired `BankExit` completion rate when `config.swim_paired_bank_exit` is enabled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paired_bank_exit_completion_fraction: Option<f32>,
    /// Paired `BankExit` two-way completion rate when `config.swim_paired_bank_exit` is enabled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paired_bank_exit_both_ways_fraction: Option<f32>,
    /// Paired `BankExit` far-bank grounded contact rate when `config.swim_paired_bank_exit` is enabled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paired_bank_exit_contact_fraction: Option<f32>,
    /// Paired `BankExit` mean peak inland grounded streak when `config.swim_paired_bank_exit` is enabled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paired_bank_exit_mean_max_streak: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live_champion: Option<LiveChampion>,
}

/// An automatic 2D curriculum tier advance triggered at the end of a generation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CurriculumGraduation {
    pub from_tier: u8,
    pub to_tier: u8,
    pub rebaselined: Fitness,
}

/// A genome that its robust check promoted.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Champion {
    pub genome: String,
    /// The generation whose robust check promoted it.
    pub generation: u32,
    /// The median fitness of that check.
    pub fitness: Fitness,
}

/// A leader's fitness on fresh sets of courses.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RobustCheck {
    pub genome: String,
    pub samples: Vec<Fitness>,
    /// The median sample.
    pub fitness: Fitness,
    /// The median beat the champion's, so the leader became champion.
    pub promoted: bool,
    /// Earlier-tier retention floor check when `CurriculumReviewMode::PrimaryRobustRetention`
    /// is active on `tier > 0`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<ReviewRetention>,
}

/// Read-only status probe of any saved or live-running Clock duck run directory.
#[derive(Debug, Clone)]
pub struct WatchedRunState {
    pub run_id: String,
    pub config: TrainerConfig,
    pub pending: Option<(TrainerConfig, u32)>,
    pub completed: u32,
    pub active_generation: Option<u32>,
    /// True when another trainer process currently holds `worker.lock`.
    pub is_live: bool,
}

/// One member of a run's saved breeding population, in checkpoint rank order.
#[derive(Debug, Clone)]
pub struct PopulationMember {
    pub rank: usize,
    pub genome: Arc<C3Genome>,
    pub training_fitness: Option<Fitness>,
}

/// Read-only snapshot of a saved (or live) training run for offline analysis.
#[derive(Debug, Clone)]
pub struct RunSnapshot {
    pub directory: PathBuf,
    pub run_id: String,
    pub completed: u32,
    pub config: TrainerConfig,
    pub effective_config: TrainerConfig,
    pub curriculum_tier: Option<u8>,
    pub phase: Phase,
    pub mutation: Mutation,
    pub champion: Option<(Champion, Arc<C3Genome>)>,
    pub population: Vec<PopulationMember>,
    /// Archived promoted champions in ascending generation order.
    pub archive: Vec<(Champion, Arc<C3Genome>)>,
    pub history: Vec<GenerationSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Generation {
    #[serde(flatten)]
    report: GenerationSummary,
    /// A child's visit, chosen apart from worker scheduling.
    pub current: Replay,
    /// The champion's best visit in the generation that promoted it.
    pub best: Replay,
    /// The visit that finished last.
    pub last_finished: Replay,
}
impl std::ops::Deref for Generation {
    type Target = GenerationSummary;
    fn deref(&self) -> &GenerationSummary {
        &self.report
    }
}
impl Generation {
    pub fn summary(&self) -> &GenerationSummary {
        &self.report
    }

    fn hold_genomes(&mut self, dir: &Path) -> Result<(), String> {
        // A pinned view can outlive the archive entries that supplied its weights.
        for replay in [&mut self.current, &mut self.best, &mut self.last_finished] {
            replay.live_genome = Some(Arc::new(store::load_genome(dir, &replay.genome_id)?));
        }
        Ok(())
    }
}

fn exits_by_entrance<'a>(visits: impl IntoIterator<Item = &'a Visit>) -> [[u32; 2]; 2] {
    let mut doors = [[0; 2]; 2];
    for visit in visits {
        let [exits, total] = &mut doors[usize::from(visit.case.entrance_right())];
        *exits += u32::from(visit.progress.outcome == Some(ClockDuckOutcome::Exited));
        *total += 1;
    }
    doors
}

fn summarize_generation_behavior<'a>(
    visits: impl IntoIterator<Item = &'a Visit>,
    primary_pattern: Option<CoursePattern>,
) -> Option<GenerationBehavior> {
    let mut total_visits = 0_u64;
    let mut falls = 0_u64;
    let mut left_exits = 0_u64;
    let mut left_total = 0_u64;
    let mut right_exits = 0_u64;
    let mut right_total = 0_u64;
    let mut primary_exits = 0_u64;
    let mut primary_total = 0_u64;
    let mut review_exits = 0_u64;
    let mut review_total = 0_u64;
    let mut pair_total = 0_u64;
    let mut pair_both_exits = 0_u64;
    let mut prev_pair_exited: Option<bool> = None;
    let mut active = 0_u64;
    let mut run = 0_u64;
    let mut jump = 0_u64;
    let mut dive = 0_u64;
    let mut presses = 0_u64;
    let mut grounded_presses = 0_u64;
    let mut ledge = 0_u64;
    let mut airborne = 0_u64;
    let mut goal_far = 0_u64;
    let mut goal_push = 0_u64;
    let mut wall_jumps = 0_u64;
    let mut wall_slide = 0_u64;
    let mut ledge_catches = 0_u64;
    let mut ledge_dive_releases = 0_u64;

    for visit in visits {
        total_visits += 1;
        let exited = visit.progress.outcome == Some(ClockDuckOutcome::Exited);
        if visit.case.entrance_right() {
            right_total += 1;
            right_exits += u64::from(exited);
        } else {
            left_total += 1;
            left_exits += u64::from(exited);
        }
        if let Some(first_exited) = prev_pair_exited.take() {
            pair_total += 1;
            pair_both_exits += u64::from(first_exited && exited);
        } else {
            prev_pair_exited = Some(exited);
        }
        let is_primary = primary_pattern.is_none_or(|p| visit.case.pattern() == p);
        if is_primary {
            primary_total += 1;
            primary_exits += u64::from(exited);
        } else {
            review_total += 1;
            review_exits += u64::from(exited);
        }
        falls += u64::from(visit.progress.outcome == Some(ClockDuckOutcome::Fell));
        if let Some(b) = visit.behavior {
            active += u64::from(b.active_ticks);
            run += u64::from(b.run_ticks);
            jump += u64::from(b.jump_ticks);
            dive += u64::from(b.dive_ticks);
            presses += u64::from(b.jump_presses);
            grounded_presses += u64::from(b.grounded_jump_presses);
            ledge += u64::from(b.ledge_ticks);
            airborne += u64::from(b.airborne_ticks);
            goal_far += u64::from(b.goal_far_ticks);
            goal_push += u64::from(b.goal_push_ticks);
            wall_jumps += u64::from(b.wall_jumps);
            wall_slide += u64::from(b.wall_slide_ticks);
            ledge_catches += u64::from(b.ledge_catches);
            ledge_dive_releases += u64::from(b.ledge_dive_releases);
        }
    }
    if active == 0 {
        return None;
    }
    let ratio = |num: u64, den: u64| {
        if den > 0 {
            (num as f64 / den as f64) as f32
        } else {
            0.0
        }
    };
    let active_seconds = active as f64 * f64::from(spacewars_ai::c3::DECISION_TICKS) / 60.0;
    Some(GenerationBehavior {
        run_fraction: ratio(run, active),
        jump_fraction: ratio(jump, active),
        jump_press_hz: if active_seconds > 0.0 {
            (presses as f64 / active_seconds) as f32
        } else {
            0.0
        },
        grounded_jump_fraction: ratio(grounded_presses, presses),
        dive_fraction: ratio(dive, active),
        ledge_fraction: ratio(ledge, active),
        airborne_fraction: ratio(airborne, active),
        fall_fraction: ratio(falls, total_visits),
        goal_push_fraction: ratio(goal_push, goal_far),
        left_exit_fraction: ratio(left_exits, left_total),
        right_exit_fraction: ratio(right_exits, right_total),
        wall_jumps_per_visit: ratio(wall_jumps, total_visits),
        wall_slide_fraction: ratio(wall_slide, active),
        both_ways_exit_fraction: ratio(pair_both_exits, pair_total),
        primary_exit_fraction: ratio(primary_exits, primary_total),
        review_exit_fraction: ratio(review_exits, review_total),
        ledge_catches_per_visit: ratio(ledge_catches, total_visits),
        ledge_dive_releases_per_visit: ratio(ledge_dive_releases, total_visits),
    })
}

fn summarize_diversity<T>(islands: &[Vec<(Arc<C3Genome>, T)>]) -> Option<PopulationDiversity> {
    let total: usize = islands.iter().map(Vec::len).sum();
    if total == 0 {
        return None;
    }
    let mut unique = std::collections::HashSet::with_capacity(total);
    let mut within_sum = 0.0_f64;
    let mut within_pairs = 0_u64;
    let mut between_sum = 0.0_f64;
    let mut between_pairs = 0_u64;
    let mut leader_sum = 0.0_f64;
    let mut leader_pairs = 0_u64;
    for (i, isl_a) in islands.iter().enumerate() {
        for (a_idx, (ga, _)) in isl_a.iter().enumerate() {
            unique.insert(ga.id());
            for (gb, _) in &isl_a[a_idx + 1..] {
                within_sum += ga.distance(gb);
                within_pairs += 1;
            }
        }
        for isl_b in &islands[i + 1..] {
            if let (Some((la, _)), Some((lb, _))) = (isl_a.first(), isl_b.first()) {
                leader_sum += la.distance(lb);
                leader_pairs += 1;
            }
            for (ga, _) in isl_a {
                for (gb, _) in isl_b {
                    between_sum += ga.distance(gb);
                    between_pairs += 1;
                }
            }
        }
    }
    let mean = |sum: f64, count: u64| {
        if count > 0 {
            (sum / count as f64) as f32
        } else {
            0.0
        }
    };
    Some(PopulationDiversity {
        within_island_distance: mean(within_sum, within_pairs),
        between_island_distance: mean(between_sum, between_pairs),
        island_leader_distance: mean(leader_sum, leader_pairs),
        unique_genomes: unique.len() as u32,
    })
}

/// A genome's fitness on courses whose visits come in pairs, left door first.
fn merged<'a>(visits: impl IntoIterator<Item = &'a Visit>, mode: MirrorAggregation) -> Fitness {
    let scores: Vec<Score> = visits.into_iter().map(|visit| visit.score).collect();
    duck_recipe::merged_with(scores.chunks(2).map(|pair| [pair[0], pair[1]]), mode)
}

fn primary_tier_pattern(task: CreatureTask, tier: Option<u8>) -> Option<CoursePattern> {
    tier.and_then(|t| {
        let clamped = t.min((task.tier_count() - 1) as u8);
        CoursePattern::from_task_tier(task, clamped)
    })
}

/// Picks the replay displayed in the Best pane when a champion is promoted.
/// Under auto-curriculum, prefers visits from the active primary tier so
/// shorter, faster-exiting retention review courses never hijack the Best pane.
fn pick_best_replay(visits: &[Arc<Replay>], task: CreatureTask, active_tier: Option<u8>) -> Replay {
    let preferred = primary_tier_pattern(task, active_tier);
    visits
        .iter()
        .max_by_key(|replay| {
            (
                preferred.is_some_and(|pattern| replay.visit.case.pattern() == pattern),
                replay.visit.score,
            )
        })
        .expect("at least one scored visit")
        .as_ref()
        .clone()
}

fn reason(err: impl std::fmt::Display) -> String {
    err.to_string()
}

pub struct Trainer {
    dir: PathBuf,
    state: store::Checkpoint,
    nes: selection::NesState,
    /// Previous NES base genome per island, aligned with `state.nes_bases`.
    nes_bases: Vec<Option<Arc<C3Genome>>>,
    pending: Option<store::Edit>,
    pool: EpisodePool,
    /// The kept genomes in their checkpoint order, or a new run's starting ones.
    population: Vec<Arc<C3Genome>>,
    latest: Option<Generation>,
    _owner: File,
}

impl Trainer {
    pub fn new(config: TrainerConfig, dir: PathBuf) -> Result<Self, String> {
        Self::seeded(config, dir, Vec::new())
    }

    pub fn seeded(
        config: TrainerConfig,
        dir: PathBuf,
        mut seeds: Vec<C3Genome>,
    ) -> Result<Self, String> {
        config.validate()?;
        if seeds.len() > config.population {
            return Err("More starting genomes than population slots".into());
        }
        let owner = store::lock_run(&dir)?;
        if dir.join(store::MANIFEST).exists() {
            return Err("Run already exists; resume it or choose a new directory".into());
        }
        let pool = EpisodePool::new(config.worker_config()).map_err(reason)?;
        store::prepare(&dir)?;
        seeds.extend(
            (seeds.len()..config.population).map(|slot| C3Genome::random(config.seed, slot)),
        );
        let population: Vec<_> = seeds.into_iter().map(Arc::new).collect();
        let state = store::Checkpoint::new(config, &population)?;
        store::save_population(&dir, &population)?;
        state.save(&dir)?;
        Ok(Self {
            dir,
            state,
            nes: selection::NesState::default(),
            nes_bases: Vec::new(),
            pending: None,
            pool,
            population,
            latest: None,
            _owner: owner,
        })
    }

    pub fn resume(dir: PathBuf) -> Result<Self, String> {
        let owner = store::lock_run(&dir)?;
        let state = store::Checkpoint::load(&dir)?;
        if state.runtime != runtime_id().map_err(reason)? {
            return Err("Exact resume requires the original executable and platform".into());
        }
        let population = state
            .population
            .iter()
            .map(|id| store::load_genome(&dir, id).map(Arc::new))
            .collect::<Result<Vec<_>, _>>()?;
        let expected_dim = population
            .first()
            .map_or(0, |genome| genome.parameter_count());
        let nes = state.load_nes(&dir, expected_dim)?;
        let nes_bases = state
            .nes_bases
            .iter()
            .map(|opt| match opt {
                Some(id) => store::load_genome(&dir, id).map(Arc::new).map(Some),
                None => Ok(None),
            })
            .collect::<Result<Vec<_>, _>>()?;
        let pending = state.edit(&dir)?;
        let mut latest = state.latest(&dir)?;
        if let Some(record) = &mut latest {
            record.hold_genomes(&dir)?;
        }
        let pool = EpisodePool::new(state.config.worker_config()).map_err(reason)?;
        store::restore_history(&dir, state.history_bytes)?;
        state.prune(&dir)?;
        Ok(Self {
            dir,
            state,
            nes,
            nes_bases,
            pending,
            pool,
            population,
            latest,
            _owner: owner,
        })
    }

    /// Training rolls forward across builds: a run that another build wrote
    /// is deleted with its genomes rather than resumed or carried over. A run
    /// that another process holds stays. Returns whether `dir` was deleted.
    pub fn delete_if_stale(dir: &Path) -> Result<bool, String> {
        let _owner = store::lock_run(dir)?;
        if store::written_by(dir) == Some(runtime_id().map_err(reason)?) {
            return Ok(false);
        }
        fs::remove_dir_all(dir).map_err(reason)?;
        Ok(true)
    }

    pub fn current_contract() -> TrainerContract {
        TrainerContract::default()
    }
    pub fn run_id(&self) -> &str {
        &self.state.run_id
    }
    pub fn directory(&self) -> &Path {
        &self.dir
    }
    pub fn completed(&self) -> u32 {
        self.state.completed
    }
    pub fn worker_control(&self) -> WorkerControl {
        self.pool.control()
    }
    pub fn config(&self) -> &TrainerConfig {
        &self.state.config
    }
    /// Effective generation limit, honoring any pending boundary edit on disk.
    pub fn effective_generations(&self) -> u32 {
        self.state
            .edit(&self.dir)
            .ok()
            .flatten()
            .or_else(|| self.pending.clone())
            .map_or(self.state.config.generations, |e| e.config.generations)
    }
    pub fn pending(&self) -> Option<&TrainerConfig> {
        self.pending.as_ref().map(|e| &e.config)
    }
    pub fn pending_generation(&self) -> Option<u32> {
        self.pending.as_ref().map(|e| e.effective_generation)
    }
    pub fn latest(&self) -> Option<&Generation> {
        self.latest.as_ref()
    }
    pub fn history(&self) -> Result<Vec<GenerationSummary>, String> {
        self.state.history(&self.dir)
    }

    pub fn read_config(dir: &Path) -> Result<TrainerConfig, String> {
        let state = store::Checkpoint::load(dir)?;
        Ok(state
            .edit(dir)?
            .map_or_else(|| state.effective_config(), |e| e.config))
    }

    /// The persistent edit mailbox is also available to a separate CLI process.
    pub fn submit_edit(dir: &Path, config: TrainerConfig) -> Result<u32, String> {
        store::submit_edit(dir, config).map(|edit| edit.effective_generation)
    }
    /// Changes fields on the latest pending settings while holding the generation boundary lock.
    pub fn modify_edit(
        dir: &Path,
        modify: impl FnOnce(&mut TrainerConfig) -> Result<(), String>,
    ) -> Result<u32, String> {
        store::modify_edit(dir, modify).map(|edit| edit.effective_generation)
    }
    /// Like [`Self::modify_edit`], but distinguishes a reserved/completed final
    /// generation (`Ok(EditOutcome::NoFutureGeneration)`) from I/O, lock, or
    /// validation failures (`Err`).
    pub fn try_modify_edit(
        dir: &Path,
        modify: impl FnOnce(&mut TrainerConfig) -> Result<(), String>,
    ) -> Result<EditOutcome, String> {
        Ok(match store::try_modify_edit(dir, modify)? {
            Some(edit) => EditOutcome::Scheduled(edit.effective_generation),
            None => EditOutcome::NoFutureGeneration,
        })
    }
    pub fn queue_edit(&mut self, config: TrainerConfig) -> Result<(), String> {
        self.pending = Some(store::submit_edit(&self.dir, config)?);
        Ok(())
    }

    /// Non-invasively probes a run directory's checkpoint, pending edit, and
    /// live-process lock state without requiring a matching build `runtime_id`.
    pub fn probe_run(dir: &Path) -> Result<WatchedRunState, String> {
        let state = store::Checkpoint::load(dir)?;
        let is_live = store::is_run_locked(dir);
        let active_generation = is_live
            .then(|| store::active_generation(dir, &state))
            .flatten();
        let pending = state
            .edit(dir)
            .ok()
            .flatten()
            .map(|e| (e.config, e.effective_generation));
        Ok(WatchedRunState {
            run_id: state.run_id.clone(),
            config: state.effective_config(),
            pending,
            completed: state.completed,
            active_generation,
            is_live,
        })
    }

    /// Reads a run's probe state, full summary history, and latest completed
    /// generation (with its genomes held in memory), retrying briefly if a
    /// concurrent background trainer is mid-checkpoint.
    pub fn read_watched_state(
        dir: &Path,
    ) -> Result<(WatchedRunState, Vec<GenerationSummary>, Option<Generation>), String> {
        let mut last_err = String::new();
        for attempt in 0..3 {
            match Self::read_watched_state_once(dir) {
                Ok(v) => return Ok(v),
                Err(err) => {
                    last_err = err;
                    if attempt < 2 {
                        std::thread::sleep(std::time::Duration::from_millis(25));
                    }
                }
            }
        }
        Err(last_err)
    }

    fn read_watched_state_once(
        dir: &Path,
    ) -> Result<(WatchedRunState, Vec<GenerationSummary>, Option<Generation>), String> {
        let state = store::Checkpoint::load(dir)?;
        let is_live = store::is_run_locked(dir);
        let active_generation = is_live
            .then(|| store::active_generation(dir, &state))
            .flatten();
        let pending = state
            .edit(dir)
            .ok()
            .flatten()
            .map(|e| (e.config, e.effective_generation));
        let history = state.history(dir)?;
        let latest = match state.latest(dir)? {
            Some(mut rec) => {
                rec.hold_genomes(dir)?;
                Some(rec)
            }
            None => None,
        };
        let probe = WatchedRunState {
            run_id: state.run_id.clone(),
            config: state.effective_config(),
            pending,
            completed: state.completed,
            active_generation,
            is_live,
        };
        Ok((probe, history, latest))
    }

    /// Reads only `generations.jsonl` summary history for a run directory
    /// without locking `worker.lock` or loading replays/genomes.
    pub fn read_history(dir: &Path) -> Result<Vec<GenerationSummary>, String> {
        let state = store::Checkpoint::load(dir)?;
        state.history(dir)
    }

    /// Reads the latest champion genome, its promotion generation, and a
    /// representative course case from the run's latest replay when available.
    pub fn read_champion_with_case(
        dir: &Path,
    ) -> Result<(u32, C3Genome, Option<CreatureCase>), String> {
        let state = store::Checkpoint::load(dir)?;
        let latest = state.latest(dir)?.ok_or("No generation has finished")?;
        let genome = Self::read_genome(dir, &latest.champion.genome)?;
        Ok((latest.champion.generation, genome, Some(latest.best.case)))
    }

    /// Watch a scored run without acquiring ownership or advancing a checkpoint.
    pub fn read_replay(
        dir: &Path,
        generation: Option<u32>,
    ) -> Result<(Generation, Vec<GenerationSummary>), String> {
        let state = store::Checkpoint::load(dir)?;
        let generation = generation.unwrap_or(state.completed);
        let mut record = state.record(dir, generation)?;
        record.hold_genomes(dir)?;
        let mut history = state.history(dir)?;
        history.truncate(generation as usize);
        if history.last() != Some(record.summary()) {
            return Err("Saved replay and generation history disagree".into());
        }
        Ok((record, history))
    }

    pub fn read_genome(dir: &Path, id: &str) -> Result<C3Genome, String> {
        store::load_genome(dir, id)
    }

    /// The run's latest dry champion.
    pub fn read_champion(dir: &Path) -> Result<C3Genome, String> {
        let state = store::Checkpoint::load(dir)?;
        let latest = state.latest(dir)?.ok_or("No generation has finished")?;
        Self::read_genome(dir, &latest.champion.genome)
    }

    /// The run's latest dual-qualified live swimmer candidate, returning an
    /// explicit error when none has qualified or when a saved record is stale
    /// relative to the run's committed context and current-tier dry threshold.
    pub fn read_live_champion(dir: &Path) -> Result<(LiveChampion, C3Genome), String> {
        let state = store::Checkpoint::load(dir)?;
        if !state.config.swim_lesson {
            return Err("Swim lesson is disabled for this run".to_owned());
        }
        let live = state
            .live_champion
            .clone()
            .ok_or_else(|| "No qualified live swimmer champion recorded for this run".to_owned())?;
        let expected_context =
            LiveChampionContext::from_config(&state.config, state.curriculum_tier);
        if live.context != expected_context {
            return Err("Saved live swimmer belongs to an outdated run context".to_owned());
        }
        if live.swim_both_ways < 2 || live.dry_fitness.worse.exits < 1 {
            return Err(
                "Saved live swimmer does not meet minimum qualification criteria".to_owned(),
            );
        }
        if (state.config.curriculum_review == CurriculumReviewMode::PrimaryRobustRetention
            || state.curriculum_tier.is_none())
            && let Some(latest) = state.latest(dir)?
        {
            let benchmark_exits = state
                .champion_override
                .unwrap_or(latest.champion.fitness)
                .worse
                .exits;
            let required = min_live_dry_exits(benchmark_exits);
            if live.dry_fitness.worse.exits < required {
                return Err(format!(
                    "Saved live swimmer has {} dry exits, below current required {required}",
                    live.dry_fitness.worse.exits
                ));
            }
        }
        let genome = Self::read_genome(dir, &live.genome)?;
        Ok((live, genome))
    }

    /// Loads compatible C3 genomes from an existing saved run (without requiring
    /// a matching executable `runtime_id`) for seeding a fresh run.
    pub fn load_seed_from_run(
        dir: &Path,
        mode: RunSeedMode,
        max_count: usize,
    ) -> Result<RunSeedData, String> {
        if max_count == 0 {
            return Err("Population must be at least 1".into());
        }
        let state = store::Checkpoint::load(dir)?;
        let genomes = match mode {
            RunSeedMode::Population => state
                .population
                .iter()
                .take(max_count)
                .map(|id| store::load_genome(dir, id))
                .collect::<Result<Vec<_>, _>>()?,
            RunSeedMode::Champion => {
                let id = if let Some(latest) = state.latest(dir)? {
                    latest.champion.genome.clone()
                } else if let Some(entry) = state.archive().last() {
                    entry.genome.clone()
                } else {
                    state
                        .population
                        .first()
                        .cloned()
                        .ok_or("Source run has no saved genomes")?
                };
                vec![store::load_genome(dir, &id)?]
            }
        };
        if genomes.is_empty() {
            return Err("Source run has no saved genomes".into());
        }
        Ok(RunSeedData {
            genomes,
            source_task: state.config.task,
            source_tier: state.curriculum_tier,
        })
    }

    /// When continuing a full population on the same task with `auto_curriculum`
    /// enabled, start the new run directly on the source run's active tier so
    /// evolution resumes right where the gene pool left off.
    pub fn apply_run_seed_tier(config: &mut TrainerConfig, seed: &RunSeedData, mode: RunSeedMode) {
        if mode == RunSeedMode::Population
            && config.auto_curriculum
            && seed.source_task == config.task
            && let Some(tier) = seed.source_tier
            && let Some(pattern) = CoursePattern::from_task_tier(config.task, tier)
        {
            config.case_mix = vec![pattern];
        }
    }

    /// Reads the sorted list of archived champions from `checkpoint.json`
    /// without loading any genome JSON files.
    pub fn read_archive_entries(dir: &Path) -> Result<Vec<Champion>, String> {
        let state = store::Checkpoint::load(dir)?;
        let mut entries = state.archive().to_vec();
        entries.sort_by(|a, b| {
            a.generation
                .cmp(&b.generation)
                .then_with(|| a.genome.cmp(&b.genome))
        });
        Ok(entries)
    }

    /// Read-only snapshot of a run's checkpoint, kept breeding population,
    /// archived champions, and generation history without locking the run or
    /// requiring the exact build `runtime_id`.
    ///
    /// Retries if a concurrent live trainer advances the checkpoint and prunes
    /// superseded genomes while the snapshot is being read.
    pub fn read_snapshot(dir: &Path) -> Result<RunSnapshot, String> {
        Self::read_snapshot_cancellable(dir, None)
    }

    /// Like [`Self::read_snapshot`], but checks `cancel` before every retry
    /// attempt, genome read, and history read so shutting down or superseding an
    /// analysis stops promptly even on large populations or archives.
    pub fn read_snapshot_cancellable(
        dir: &Path,
        cancel: Option<&AtomicBool>,
    ) -> Result<RunSnapshot, String> {
        let is_cancelled = || cancel.is_some_and(|flag| flag.load(Ordering::Relaxed));
        const MAX_ATTEMPTS: usize = 4;
        for attempt in 0..MAX_ATTEMPTS {
            if is_cancelled() {
                return Err(crate::duck_analysis::ANALYSIS_CANCELLED.into());
            }
            let state = store::Checkpoint::load(dir)?;
            let run_id = state.run_id.clone();
            let completed = state.completed;
            match Self::read_snapshot_from(dir, state, cancel) {
                Ok(snapshot) => return Ok(snapshot),
                Err(err) => {
                    if is_cancelled() {
                        return Err(crate::duck_analysis::ANALYSIS_CANCELLED.into());
                    }
                    let advanced = attempt + 1 < MAX_ATTEMPTS
                        && store::Checkpoint::load(dir).is_ok_and(|latest| {
                            latest.run_id != run_id || latest.completed != completed
                        });
                    if !advanced {
                        return Err(err);
                    }
                }
            }
        }
        unreachable!("snapshot retry loop always returns")
    }

    fn read_snapshot_from(
        dir: &Path,
        state: store::Checkpoint,
        cancel: Option<&AtomicBool>,
    ) -> Result<RunSnapshot, String> {
        let check_cancel = || -> Result<(), String> {
            if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                Err(crate::duck_analysis::ANALYSIS_CANCELLED.into())
            } else {
                Ok(())
            }
        };
        let mut cache: std::collections::HashMap<String, Arc<C3Genome>> =
            std::collections::HashMap::new();
        let mut load = |id: &str| -> Result<Arc<C3Genome>, String> {
            check_cancel()?;
            if let Some(genome) = cache.get(id) {
                return Ok(Arc::clone(genome));
            }
            let genome = Arc::new(store::load_genome(dir, id)?);
            cache.insert(id.to_owned(), Arc::clone(&genome));
            Ok(genome)
        };
        let mut population = Vec::with_capacity(state.population.len());
        for (rank, id) in state.population.iter().enumerate() {
            population.push(PopulationMember {
                rank,
                genome: load(id)?,
                training_fitness: state.fitness.get(rank).copied(),
            });
        }
        let mut archive_entries: Vec<Champion> = state.archive().to_vec();
        archive_entries.sort_by(|a, b| {
            a.generation
                .cmp(&b.generation)
                .then_with(|| a.genome.cmp(&b.genome))
        });
        let mut archive = Vec::with_capacity(archive_entries.len());
        for entry in archive_entries {
            let genome = load(&entry.genome)?;
            archive.push((entry, genome));
        }
        check_cancel()?;
        let history = state.history(dir)?;
        let champion = if state.completed > 0 {
            let entry = history
                .last()
                .map(|summary| summary.champion.clone())
                .or_else(|| archive.last().map(|(c, _)| c.clone()))
                .ok_or("No champion found in completed run")?;
            let genome = load(&entry.genome)?;
            Some((entry, genome))
        } else {
            None
        };
        Ok(RunSnapshot {
            directory: dir.to_path_buf(),
            run_id: state.run_id.clone(),
            completed: state.completed,
            effective_config: state.effective_config(),
            config: state.config,
            curriculum_tier: state.curriculum_tier,
            phase: state.phase.phase(),
            mutation: state.mutation,
            champion,
            population,
            archive,
            history,
        })
    }

    pub fn run_generation(&mut self) -> Result<Generation, String> {
        self.score_generation(false, |_, _, _| {}, None)
    }

    pub fn run_generation_with(
        &mut self,
        on_sample: impl Fn(&Replay) + Sync,
    ) -> Result<Generation, String> {
        self.run_generation_observed(|_, _| {}, on_sample)
    }

    /// Reports the reserved settings before evaluating any candidates.
    pub fn run_generation_observed(
        &mut self,
        on_start: impl FnOnce(u32, &TrainerConfig),
        on_sample: impl Fn(&Replay) + Sync,
    ) -> Result<Generation, String> {
        self.score_generation(false, |n, config, _| on_start(n, config), Some(&on_sample))
    }

    /// Opens a fresh, bounded live feed before dispatching this generation's visits.
    pub fn run_generation_live(
        &mut self,
        on_start: impl FnOnce(u32, &TrainerConfig, LatestVisit),
    ) -> Result<Generation, String> {
        self.score_generation(true, on_start, None)
    }

    fn score_generation(
        &mut self,
        live: bool,
        on_start: impl FnOnce(u32, &TrainerConfig, LatestVisit),
        on_sample: Option<&(dyn Fn(&Replay) + Sync)>,
    ) -> Result<Generation, String> {
        let generation = self.completed() + 1;
        if generation > self.effective_generations() {
            return Err("Run has reached its generation limit".into());
        }
        let start = Instant::now();
        let pending = store::schedule(&self.dir, &self.state)?;
        let mut config = pending
            .as_ref()
            .map_or(&self.state.config, |e| &e.config)
            .clone();
        if generation > config.generations {
            return Err("Run has reached its generation limit".into());
        }
        // Resolve the active 2D curriculum tier when auto_curriculum is on.
        // Only an edit that explicitly modified `case_mix` or `auto_curriculum`
        // overrides the stored automatic tier (sparse edits of unrelated fields
        // such as `sigma` preserve an automatic graduation).
        let active_tier = if config.auto_curriculum {
            let edit_changed_mix = pending.as_ref().is_some_and(|e| e.explicit_mix);
            let max_tier = (config.task.tier_count() - 1) as u8;
            let tier = if edit_changed_mix {
                config
                    .case_mix
                    .first()
                    .and_then(|p| p.curriculum_tier())
                    .unwrap_or(0)
            } else {
                self.state
                    .curriculum_tier
                    .or_else(|| config.case_mix.first().and_then(|p| p.curriculum_tier()))
                    .unwrap_or(0)
            }
            .min(max_tier);
            config.case_mix = vec![
                CoursePattern::from_task_tier(config.task, tier).expect("clamped curriculum tier"),
            ];
            Some(tier)
        } else {
            None
        };
        self.pool
            .control()
            .configure(config.worker_config())
            .map_err(reason)?;
        let prev_effective = self.state.effective_config();
        let dry_eval_changed = self.latest.is_some()
            && (config.cases_per_generation != prev_effective.cases_per_generation
                || config.auto_curriculum != prev_effective.auto_curriculum
                || active_tier != self.state.curriculum_tier
                || config.case_mix != prev_effective.case_mix
                || config.curriculum_review != prev_effective.curriculum_review
                || config.mirror_aggregation != prev_effective.mirror_aggregation);
        let swim_island_weights_changed = config.swim_island_weights.len()
            != prev_effective.swim_island_weights.len()
            || config
                .swim_island_weights
                .iter()
                .zip(&prev_effective.swim_island_weights)
                .any(|(a, b)| a.to_bits() != b.to_bits());
        let swim_breeding_changed = self.latest.is_some()
            && (config.swim_lesson != prev_effective.swim_lesson
                || (config.swim_lesson
                    && (config.swim_weight.to_bits() != prev_effective.swim_weight.to_bits()
                        || swim_island_weights_changed
                        || config.swim_bank_exit_fraction.to_bits()
                            != prev_effective.swim_bank_exit_fraction.to_bits()
                        || config.swim_bank_return_fraction.to_bits()
                            != prev_effective.swim_bank_return_fraction.to_bits()
                        || config.swim_pool_dive_fraction.to_bits()
                            != prev_effective.swim_pool_dive_fraction.to_bits()
                        || config.swim_paired_bank_exit != prev_effective.swim_paired_bank_exit
                        || config.mask_water_map != prev_effective.mask_water_map)));
        let islands_changed = self.latest.is_some() && {
            let parent_count = self.population.len();
            let prev_n = prev_effective
                .effective_islands()
                .min((parent_count / 2).max(1));
            let next_n = config.effective_islands().min((parent_count / 2).max(1));
            prev_n != next_n || (!self.nes.islands.is_empty() && self.nes.islands.len() != next_n)
        };
        let reset_nes_before_breed = dry_eval_changed
            || swim_breeding_changed
            || islands_changed
            || !config.adaptive_mutation;
        let empty_nes = selection::NesState::default();
        let (breed_nes, breed_bases): (&selection::NesState, &[Option<Arc<C3Genome>>]) =
            if reset_nes_before_breed {
                (&empty_nes, &[])
            } else {
                (&self.nes, &self.nes_bases)
            };
        let plan = self.breed(&config, generation, breed_nes, breed_bases)?;
        let population = plan.population;
        let first_child = plan.first_child;
        let mutation = plan.effective_mutation;
        // Each course's two visits sit next to each other, left door first.
        let cases: Vec<CreatureCase> = if let Some(tier) = active_tier {
            match config.curriculum_review {
                CurriculumReviewMode::Mixed => creature_task::curriculum_training_cases(
                    config.task,
                    config.seed,
                    u64::from(generation),
                    tier,
                    config.cases_per_generation,
                ),
                CurriculumReviewMode::PrimaryRobustRetention => {
                    creature_task::curriculum_primary_training_cases(
                        config.task,
                        config.seed,
                        u64::from(generation),
                        tier,
                        config.cases_per_generation,
                    )
                }
            }
        } else {
            creature_task::training_cases(
                config.task,
                config.seed,
                u64::from(generation),
                &config.case_mix,
                config.cases_per_generation,
            )
        }
        .map_err(reason)?
        .into_iter()
        .flatten()
        .collect();
        let tasks: Vec<_> = (0..population.len())
            .flat_map(|slot| (0..cases.len()).map(move |case| (slot, case)))
            .collect();
        // Keep the archived sample independent of worker scheduling.
        let children = population.len() - first_child;
        let sample_slot = if children == 0 {
            0
        } else {
            first_child + (generation as usize - 2) % children
        };
        let latest = LatestVisit::default();
        let results = self
            .pool
            .map_with_start(
                &tasks,
                || on_start(generation, &config, latest.clone()),
                |&(slot, case)| {
                    let visit = duck_recipe::run_model_masked(
                        cases[case],
                        &population[slot],
                        true,
                        config.mask_water_map,
                    )
                    .map_err(reason)?;
                    let replay = Arc::new(Replay {
                        generation,
                        genome_id: population[slot].id().into(),
                        live_genome: live.then(|| population[slot].clone()),
                        visit,
                    });
                    // Publish and select the archival replay at the same completion point.
                    *latest.0.lock().unwrap() = Completion {
                        index: slot * cases.len() + case,
                        pending: live.then(|| replay.clone()),
                    };
                    if slot == sample_slot
                        && case == 0
                        && let Some(on_sample) = on_sample
                    {
                        store::save_genome(&self.dir, &population[slot])?;
                        on_sample(&replay);
                    }
                    Ok::<_, String>(replay)
                },
            )
            .into_iter()
            .collect::<Result<Vec<_>, _>>()?;
        let fitness: Vec<Fitness> = results
            .chunks(cases.len())
            .map(|visits| {
                merged(
                    visits.iter().map(|replay| &replay.visit),
                    config.mirror_aggregation,
                )
            })
            .collect();
        let slot_island = |slot: usize| -> usize {
            if slot < first_child {
                selection::island_of(&plan.parent_ranges, slot)
            } else {
                plan.children[slot - first_child].island
            }
        };
        let swim_eval = if config.swim_lesson {
            let swim_seed = swim_gen_seed(config.seed, generation);
            let primary_exit_frac = if config.swim_paired_bank_exit {
                0.0
            } else {
                config.swim_bank_exit_fraction
            };
            let swim_pair = DuckSwimCase::pair_for_seed_with_lessons(
                swim_seed,
                primary_exit_frac,
                config.swim_bank_return_fraction,
                config.swim_pool_dive_fraction,
            );
            let paired_bank_pair = config.swim_paired_bank_exit.then(|| {
                let bank_seed = swim_seed ^ 0x4241_4E4B_5041_4952;
                let base = DuckSwimCase {
                    seed: bank_seed,
                    entrance_right: false,
                    width: 800,
                    height: 480,
                    kind: DuckSwimKind::BankExit,
                };
                [
                    base,
                    DuckSwimCase {
                        entrance_right: true,
                        ..base
                    },
                ]
            });
            let (swim_progress, paired_bank_eval) = if let Some(bank_pair) = paired_bank_pair {
                let all_tasks: Vec<(usize, DuckSwimCase)> = (0..population.len())
                    .flat_map(|slot| {
                        [
                            (slot, swim_pair[0]),
                            (slot, swim_pair[1]),
                            (slot, bank_pair[0]),
                            (slot, bank_pair[1]),
                        ]
                    })
                    .collect();
                let all_progress: Vec<DuckSwimProgress> = self
                    .pool
                    .map(&all_tasks, |&(slot, case)| {
                        duck_recipe::run_swim_model(case, &population[slot], config.mask_water_map)
                            .map_err(reason)
                    })
                    .into_iter()
                    .collect::<Result<Vec<_>, _>>()?;
                let mut primary = Vec::with_capacity(population.len() * 2);
                let mut bank_prog = Vec::with_capacity(population.len() * 2);
                for chunk in all_progress.chunks_exact(4) {
                    primary.push(chunk[0]);
                    primary.push(chunk[1]);
                    bank_prog.push(chunk[2]);
                    bank_prog.push(chunk[3]);
                }
                let bank_fit: Vec<DuckSwimPairFitness> = bank_prog
                    .chunks_exact(2)
                    .map(|pair| {
                        DuckSwimPairFitness::from_pair(
                            DuckSwimScore::from_progress(pair[0]),
                            DuckSwimScore::from_progress(pair[1]),
                        )
                    })
                    .collect();
                (primary, Some((bank_prog, bank_fit)))
            } else {
                let swim_tasks: Vec<(usize, usize)> = (0..population.len())
                    .flat_map(|slot| [(slot, 0), (slot, 1)])
                    .collect();
                let primary: Vec<DuckSwimProgress> = self
                    .pool
                    .map(&swim_tasks, |&(slot, door)| {
                        duck_recipe::run_swim_model(
                            swim_pair[door],
                            &population[slot],
                            config.mask_water_map,
                        )
                        .map_err(reason)
                    })
                    .into_iter()
                    .collect::<Result<Vec<_>, _>>()?;
                (primary, None)
            };
            let swim_fitness: Vec<DuckSwimPairFitness> = swim_progress
                .chunks_exact(2)
                .map(|pair| {
                    DuckSwimPairFitness::from_pair(
                        DuckSwimScore::from_progress(pair[0]),
                        DuckSwimScore::from_progress(pair[1]),
                    )
                })
                .collect();
            let (dry_pct, swim_pct, selection_keys) =
                selection::blended_selection_keys_with_paired_swim(
                    &fitness,
                    &swim_fitness,
                    paired_bank_eval.as_ref().map(|(_, fit)| fit.as_slice()),
                    |slot| config.island_swim_weight(slot_island(slot)),
                );
            Some((
                swim_pair[0].kind,
                swim_progress,
                swim_fitness,
                selection_keys,
                dry_pct,
                swim_pct,
                paired_bank_eval,
            ))
        } else {
            None
        };
        let swim_visit_count = swim_eval.as_ref().map_or(0, |(_, prog, _, _, _, _, pb)| {
            prog.len() + pb.as_ref().map_or(0, |(bp, _)| bp.len())
        });
        let use_swim_selection = config.uses_swim_selection();
        let ranked = selection::rank(&fitness, first_child);
        let leader = ranked[0];
        let (leader_island, dry_leader_arm) = if leader < first_child {
            (selection::island_of(&plan.parent_ranges, leader), None)
        } else {
            let meta = &plan.children[leader - first_child];
            (meta.island, Some(meta.arm))
        };
        let (blended_leader, leader_arm) = if use_swim_selection
            && let Some((_, _, swim_fit, sel_keys, dry_pct, swim_pct, _)) = &swim_eval
        {
            let bl = if config.swim_island_weights.is_empty() {
                selection::rank(sel_keys, first_child)[0]
            } else {
                let global_keys: Vec<SelectionKey> = (0..fitness.len())
                    .map(|i| {
                        selection::blended_selection_key(
                            fitness[i],
                            swim_fit[i],
                            dry_pct[i],
                            swim_pct[i],
                            config.swim_weight,
                        )
                    })
                    .collect();
                selection::rank(&global_keys, first_child)[0]
            };
            let arm = (bl >= first_child).then(|| plan.children[bl - first_child].arm);
            (bl, arm)
        } else {
            (leader, dry_leader_arm)
        };
        let mut phase = self.state.phase.clone();
        let mut checked = 0usize;
        let mut effective_override = self.state.champion_override;
        let mut rebaselined_best = None;
        if dry_eval_changed && let Some(last) = self.latest.as_ref() {
            let champ_genome = Arc::new(store::load_genome(&self.dir, &last.champion.genome)?);
            let (rebaselined, refreshed_best, extra) = self.rebaseline_champion(
                &config,
                generation,
                active_tier,
                &champ_genome,
                last.champion.generation,
                live,
            )?;
            checked += extra;
            effective_override = Some(rebaselined);
            rebaselined_best = Some(refreshed_best);
            phase = selection::PhaseTracker::default();
        }
        let benchmark_fitness =
            effective_override.or_else(|| self.latest.as_ref().map(|last| last.champion.fitness));
        let (robust, robust_checked) = self.robust_check(
            &config,
            generation,
            active_tier,
            &population[leader],
            fitness[leader],
            benchmark_fitness,
        )?;
        checked += robust_checked;
        phase.update(
            robust
                .as_ref()
                .filter(|check| check.review.as_ref().is_none_or(|r| r.passed))
                .map(|check| check.fitness),
        );
        let leader_visits = &results[leader * cases.len()..][..cases.len()];
        let (mut champion, mut best) = match &robust {
            Some(check) if check.promoted => (
                Champion {
                    genome: check.genome.clone(),
                    generation,
                    fitness: check.fitness,
                },
                pick_best_replay(leader_visits, config.task, active_tier),
            ),
            // A run's first robust check always promotes its leader.
            _ => {
                let last = self.latest.as_ref().ok_or("No champion to keep")?;
                let mut kept_champ = last.champion.clone();
                if let Some(rebaselined) = effective_override {
                    kept_champ.fitness = rebaselined;
                }
                (
                    kept_champ,
                    rebaselined_best.unwrap_or_else(|| last.best.clone()),
                )
            }
        };
        // Check automatic 2D curriculum graduation: when any robust-checked
        // leader (even one blocked from ordinary promotion by an older mixed-draw
        // tiebreaker) or newly re-baselined champion hits >= 75% worse-door exits,
        // confirm >= 75% (6/8) worse-door exits on a pure primary-tier exam so
        // easier review courses cannot trigger premature tier advances.
        let max_tier = (config.task.tier_count() - 1) as u8;
        let grad_threshold = (config.cases_per_generation * 3).div_ceil(4) as u32;
        let exam_threshold = (GRADUATION_EXAM_CASES * 3).div_ceil(4) as u32;
        let exam_candidate = if let Some(check) = &robust
            && check.fitness.worse.exits >= grad_threshold
        {
            Some((
                population[leader].clone(),
                check.genome.clone(),
                check.fitness,
                generation,
            ))
        } else if dry_eval_changed && champion.fitness.worse.exits >= grad_threshold {
            let champ_genome = if champion.genome == population[leader].id() {
                population[leader].clone()
            } else {
                Arc::new(store::load_genome(&self.dir, &champion.genome)?)
            };
            Some((
                champ_genome,
                champion.genome.clone(),
                champion.fitness,
                champion.generation,
            ))
        } else {
            None
        };
        let mut promoted_on_graduation = false;
        let (next_tier, next_override, curriculum_graduation) = if let Some(tier) = active_tier
            && tier < max_tier
            && let Some((cand_genome, cand_id, cand_fitness, cand_gen)) = exam_candidate
        {
            let (exam_fitness, exam_visits) =
                self.graduation_exam(&config, generation, tier, &cand_genome)?;
            checked += exam_visits;
            let review_ok = if config.curriculum_review
                == CurriculumReviewMode::PrimaryRobustRetention
                && tier > 0
            {
                if let Some(check) = &robust
                    && check.genome == cand_id
                    && let Some(review) = &check.review
                {
                    review.passed
                } else {
                    let (review, extra) =
                        self.review_retention_check(&config, generation, tier, &cand_genome)?;
                    checked += extra;
                    review.passed
                }
            } else {
                true
            };
            if exam_fitness.worse.exits >= exam_threshold && review_ok {
                let next_t = tier + 1;
                if champion.genome != cand_id {
                    champion = Champion {
                        genome: cand_id,
                        generation: cand_gen,
                        fitness: cand_fitness,
                    };
                    promoted_on_graduation = true;
                }
                // Re-score the graduating champion on fresh sets of the next tier so
                // subsequent generations compare apples-to-apples on Tier `next_t`,
                // and move the champion's Best replay onto a primary-tier visit.
                let (rebaselined, refreshed_best, extra) = self.rebaseline_champion(
                    &config,
                    generation,
                    Some(next_t),
                    &cand_genome,
                    champion.generation,
                    live,
                )?;
                checked += extra;
                best = refreshed_best;
                phase = selection::PhaseTracker::default();
                (
                    Some(next_t),
                    Some(rebaselined),
                    Some(CurriculumGraduation {
                        from_tier: tier,
                        to_tier: next_t,
                        rebaselined,
                    }),
                )
            } else {
                (active_tier, None, None)
            }
        } else {
            (active_tier, None, None)
        };
        let current = results[sample_slot * cases.len()].as_ref().clone();
        let last_index = latest.0.lock().unwrap().index;
        let last_finished = results[last_index].as_ref().clone();
        let mean_terms = std::array::from_fn(|i| {
            fitness.iter().map(|f| f.worse.terms()[i]).sum::<f64>() / fitness.len() as f64
        });
        let spread_terms = std::array::from_fn(|i| {
            (fitness
                .iter()
                .map(|f| (f.worse.terms()[i] - mean_terms[i]).powi(2))
                .sum::<f64>()
                / fitness.len() as f64)
                .sqrt()
        });
        let mut next_live_champion = if config.swim_lesson {
            self.state.live_champion.clone()
        } else {
            None
        };
        let mut live_champion_genome: Option<Arc<C3Genome>> = None;
        if let Some((_, _, swim_fitness, sel_keys, _, _, _)) = &swim_eval {
            let live_context = LiveChampionContext::from_config(&config, next_tier);
            let live_dry_cfg = live_dry_config(&config, next_tier);
            let same_tier_as_robust = curriculum_graduation.is_none();
            let can_reuse_robust = same_tier_as_robust
                && (config.curriculum_review == CurriculumReviewMode::PrimaryRobustRetention
                    || next_tier.is_none());
            let mixed_tier =
                config.curriculum_review == CurriculumReviewMode::Mixed && next_tier.is_some();
            let dry_champ_changed = dry_eval_changed
                || curriculum_graduation.is_some()
                || robust.as_ref().is_some_and(|c| c.promoted)
                || promoted_on_graduation;
            let load_genome_in_run = |id: &str| -> Result<Arc<C3Genome>, String> {
                if let Some(g) = population.iter().find(|g| g.id() == id) {
                    return Ok(Arc::clone(g));
                }
                store::load_genome(&self.dir, id).map(Arc::new)
            };
            // Resolve the active-tier-only dry benchmark lazily so Mixed-mode runs
            // pay zero extra visits unless an incumbent revalidates or a challenger
            // passes the 2-way swim gate.
            let mut cached_active_benchmark: Option<u32> =
                (!mixed_tier).then(|| next_override.unwrap_or(champion.fitness).worse.exits);
            let mut resolve_active_benchmark = |checked_acc: &mut usize| -> Result<u32, String> {
                if let Some(exits) = cached_active_benchmark {
                    return Ok(exits);
                }
                let champ_genome = load_genome_in_run(&champion.genome)?;
                let (rob, extra) = self.robust_check(
                    &live_dry_cfg,
                    generation,
                    next_tier,
                    &champ_genome,
                    Fitness::default(),
                    None,
                )?;
                *checked_acc += extra;
                let exits = rob.map_or(0, |r| r.fitness.worse.exits);
                cached_active_benchmark = Some(exits);
                Ok(exits)
            };

            // Revalidate or expire any incumbent whose evaluation context no longer matches
            // OR whose recorded active-tier dry exits fell below the rising required threshold
            // (including on the same tier and across resumes).
            if let Some(inc) = next_live_champion.clone() {
                let context_changed = inc.context != live_context;
                let needs_threshold_check = context_changed || !mixed_tier || dry_champ_changed;
                let needs_recheck = if context_changed {
                    true
                } else if needs_threshold_check {
                    let bench_exits = resolve_active_benchmark(&mut checked)?;
                    inc.dry_fitness.worse.exits < min_live_dry_exits(bench_exits)
                } else {
                    false
                };
                if needs_recheck {
                    let bench_exits = resolve_active_benchmark(&mut checked)?;
                    let inc_genome = load_genome_in_run(&inc.genome)?;
                    let (rechecked, extra) = self.evaluate_live_champion(
                        &live_dry_cfg,
                        generation,
                        next_tier,
                        &live_context,
                        bench_exits,
                        &inc_genome,
                        (can_reuse_robust && inc.genome == population[leader].id())
                            .then(|| robust.as_ref())
                            .flatten(),
                    )?;
                    checked += extra;
                    next_live_champion = rechecked;
                }
            }

            // Consider the blended leader, dry leader, and each island's local leader
            // whenever any completed both swim doors, preferring the strongest dry+swim
            // challenger so specialized islands can promote a dual-qualified swimmer.
            let mut candidate_slots = vec![blended_leader];
            if leader != blended_leader {
                candidate_slots.push(leader);
            }
            if !config.swim_island_weights.is_empty() {
                for island_idx in 0..plan.parent_ranges.len() {
                    let mut cands: Vec<usize> = plan.parent_ranges[island_idx].clone().collect();
                    if let Some(c_range) = plan.child_ranges.get(island_idx) {
                        cands.extend((first_child + c_range.start)..(first_child + c_range.end));
                    }
                    let isl_best = if config.island_swim_weight(island_idx) > 0.0 {
                        selection::rank_subset(&cands, sel_keys, first_child)
                            .first()
                            .copied()
                    } else {
                        selection::rank_subset(&cands, &fitness, first_child)
                            .first()
                            .copied()
                    };
                    if let Some(slot) = isl_best
                        && !candidate_slots.contains(&slot)
                    {
                        candidate_slots.push(slot);
                    }
                }
            }
            let challenger_slot = candidate_slots
                .into_iter()
                .filter(|&slot| swim_fitness[slot].worse.completed)
                .max_by(|&a, &b| {
                    fitness[a]
                        .cmp(&fitness[b])
                        .then_with(|| swim_fitness[a].cmp(&swim_fitness[b]))
                });
            if let Some(slot) = challenger_slot {
                let cand_id = population[slot].id();
                let incumbent_id = next_live_champion.as_ref().map(|c| c.genome.as_str());
                if incumbent_id != Some(cand_id) {
                    let bench_exits = resolve_active_benchmark(&mut checked)?;
                    let (cand_live, extra) = self.evaluate_live_champion(
                        &live_dry_cfg,
                        generation,
                        next_tier,
                        &live_context,
                        bench_exits,
                        &population[slot],
                        (can_reuse_robust && slot == leader)
                            .then(|| robust.as_ref())
                            .flatten(),
                    )?;
                    checked += extra;
                    if let Some(candidate) = cand_live {
                        let promote_live = if let Some(inc) = next_live_champion.as_ref() {
                            // Compare challenger and incumbent head-to-head on the exact same
                            // fresh active-tier dry and wet cases so a stale or lucky draw cannot block progress.
                            let inc_genome = load_genome_in_run(&inc.genome)?;
                            let (inc_fresh, extra_inc) = self.evaluate_live_champion(
                                &live_dry_cfg,
                                generation,
                                next_tier,
                                &live_context,
                                bench_exits,
                                &inc_genome,
                                (can_reuse_robust && inc.genome == population[leader].id())
                                    .then(|| robust.as_ref())
                                    .flatten(),
                            )?;
                            checked += extra_inc;
                            match inc_fresh {
                                Some(fresh_inc) => {
                                    if live_champion_key(&candidate) > live_champion_key(&fresh_inc)
                                    {
                                        true
                                    } else {
                                        next_live_champion = Some(fresh_inc);
                                        false
                                    }
                                }
                                None => true,
                            }
                        } else {
                            true
                        };
                        if promote_live {
                            live_champion_genome = Some(population[slot].clone());
                            next_live_champion = Some(candidate);
                        }
                    }
                }
            }
        }
        let num_islands = plan.parent_ranges.len();
        let mut survived_mask = vec![false; population.len()];
        type SurvivorEntry = (
            Arc<C3Genome>,
            (Fitness, Option<SelectionKey>, Option<usize>),
        );
        let mut island_survivors: Vec<Vec<SurvivorEntry>> = Vec::with_capacity(num_islands);
        for island_idx in 0..num_islands {
            let mut candidates: Vec<usize> = plan.parent_ranges[island_idx].clone().collect();
            if let Some(c_range) = plan.child_ranges.get(island_idx) {
                candidates.extend((first_child + c_range.start)..(first_child + c_range.end));
            }
            let target_len = plan
                .child_ranges
                .get(island_idx)
                .map_or_else(|| plan.parent_ranges[island_idx].len(), |r| r.len());
            let use_island_swim = use_swim_selection && config.island_swim_weight(island_idx) > 0.0;
            let kept_idx = if use_island_swim && let Some((_, _, _, sel_keys, _, _, _)) = &swim_eval
            {
                selection::keep_subset(&candidates, sel_keys, &population, first_child, target_len)
            } else {
                selection::keep_subset(&candidates, &fitness, &population, first_child, target_len)
            };
            for &idx in &kept_idx {
                survived_mask[idx] = true;
            }
            island_survivors.push(
                kept_idx
                    .into_iter()
                    .map(|idx| {
                        let sel = if use_swim_selection {
                            swim_eval.as_ref().map(|(_, _, _, sk, _, _, _)| sk[idx])
                        } else {
                            None
                        };
                        (population[idx].clone(), (fitness[idx], sel, Some(idx)))
                    })
                    .collect(),
            );
        }

        // Pin the validated robust champion inside its home island so noisy
        // single-generation draws never evict the best known policy.
        let target_champion_island =
            if robust.as_ref().is_some_and(|check| check.promoted) || promoted_on_graduation {
                leader_island.min(num_islands - 1)
            } else {
                self.state.champion_island.min(num_islands - 1)
            };
        let (champion_island, champion_pinned) = if let Some(isl) = island_survivors
            .iter()
            .position(|isl| isl.iter().any(|(g, _)| g.id() == champion.genome))
        {
            (isl, false)
        } else {
            let (champ_genome, champ_fitness, champ_sel, champ_slot) =
                if let Some(idx) = population.iter().position(|g| g.id() == champion.genome) {
                    let sel = if use_swim_selection {
                        swim_eval
                            .as_ref()
                            .map(|(_, _, swim_fit, _, dry_pct, swim_pct, _)| {
                                selection::blended_selection_key(
                                    fitness[idx],
                                    swim_fit[idx],
                                    dry_pct[idx],
                                    swim_pct[idx],
                                    config.island_swim_weight(target_champion_island),
                                )
                            })
                    } else {
                        None
                    };
                    (population[idx].clone(), fitness[idx], sel, Some(idx))
                } else {
                    (
                        Arc::new(store::load_genome(&self.dir, &champion.genome)?),
                        champion.fitness,
                        if use_swim_selection {
                            swim_eval.as_ref().map(|_| SelectionKey {
                                blended_rank: 0,
                                dry: champion.fitness,
                                swim: DuckSwimPairFitness::default(),
                            })
                        } else {
                            None
                        },
                        None,
                    )
                };
            if let Some(slot) = island_survivors[target_champion_island].last_mut() {
                *slot = (champ_genome, (champ_fitness, champ_sel, champ_slot));
            }
            (target_champion_island, true)
        };

        // Periodic fixed one-way ring migration shares island leaders without
        // overwriting any island's local leader or the pinned champion.
        // When islands use distinct swim weights, rescore each migrant under its
        // recipient island's weight so it competes honestly on the next generation.
        let migrated = selection::migrate_ring_mapped(
            &mut island_survivors,
            generation,
            config.migration_interval,
            &champion.genome,
            |_src, dst, &(fit, sel, opt_idx)| {
                let next_sel = if use_swim_selection
                    && let Some(idx) = opt_idx
                    && let Some((_, _, swim_fit, _, dry_pct, swim_pct, _)) = &swim_eval
                {
                    Some(selection::blended_selection_key(
                        fit,
                        swim_fit[idx],
                        dry_pct[idx],
                        swim_pct[idx],
                        config.island_swim_weight(dst),
                    ))
                } else {
                    sel
                };
                (fit, next_sel, opt_idx)
            },
        );
        let diversity = summarize_diversity(&island_survivors);

        let mut survivors = Vec::with_capacity(config.population);
        let mut survivor_fitness = Vec::with_capacity(config.population);
        let mut survivor_selection_keys = if use_swim_selection && swim_eval.is_some() {
            Vec::with_capacity(config.population)
        } else {
            Vec::new()
        };
        for island in island_survivors {
            for (genome, (fit, sel, _)) in island {
                survivors.push(genome);
                survivor_fitness.push(fit);
                if let Some(key) = sel {
                    survivor_selection_keys.push(key);
                }
            }
        }

        // Compute per-arm mutation effectiveness telemetry and update the
        // adaptive portfolio's credit EMAs.
        let mut arm_stats = std::array::from_fn(|i| ArmStats {
            arm: MutationArm::ALL[i],
            children: 0,
            beat_parent: 0,
            survived: 0,
            share: plan.arm_shares[i] as f32,
        });
        let (mut total_beat_parent, mut total_survived) = (0u32, 0u32);
        for (c_idx, meta) in plan.children.iter().enumerate() {
            let slot = first_child + c_idx;
            let entry = &mut arm_stats[meta.arm.index()];
            entry.children += 1;
            let use_isl_swim = use_swim_selection && config.island_swim_weight(meta.island) > 0.0;
            let beat = if use_isl_swim && let Some((_, _, _, sel_keys, _, _, _)) = &swim_eval {
                sel_keys[slot] > sel_keys[meta.parent_slot]
            } else {
                fitness[slot] > fitness[meta.parent_slot]
            };
            if beat {
                entry.beat_parent += 1;
                total_beat_parent += 1;
            }
            if survived_mask[slot] {
                entry.survived += 1;
                total_survived += 1;
            }
        }
        let nes_resets = plan.nes_invalidated.iter().filter(|&&v| v).count() as u32;
        let child_count = plan.children.len() as f32;
        let mutation_stats = Some(MutationStats {
            islands: num_islands,
            migrated,
            champion_pinned,
            child_beat_parent_fraction: if child_count > 0.0 {
                total_beat_parent as f32 / child_count
            } else {
                0.0
            },
            child_survived_fraction: if child_count > 0.0 {
                total_survived as f32 / child_count
            } else {
                0.0
            },
            leader_arm,
            nes_resets,
            arms: if config.adaptive_mutation {
                arm_stats.to_vec()
            } else {
                vec![arm_stats[MutationArm::Base.index()]]
            },
        });
        let mut next_portfolio = self.state.portfolio.clone();
        let mut next_nes = if reset_nes_before_breed {
            selection::NesState::default()
        } else {
            self.nes.clone()
        };
        let mut next_nes_bases = plan.nes_bases.clone();
        if dry_eval_changed || swim_breeding_changed || curriculum_graduation.is_some() {
            next_portfolio.reset();
        }
        let mut nes_pair_count = 0u32;
        let mut nes_dry_ties = 0u32;
        let mut nes_conflicts = 0u32;
        let mut nes_wet_decided = 0u32;
        if curriculum_graduation.is_some() || !config.adaptive_mutation {
            next_nes.reset();
            next_nes_bases.clear();
        } else if !plan.children.is_empty() {
            if !(dry_eval_changed || swim_breeding_changed) {
                next_portfolio.observe(&arm_stats, leader_arm);
            }
            if next_nes.islands.len() > num_islands {
                next_nes.islands.truncate(num_islands);
            }
            for island_idx in 0..num_islands {
                if plan
                    .nes_invalidated
                    .get(island_idx)
                    .copied()
                    .unwrap_or(false)
                {
                    next_nes.clear_island(island_idx);
                }
                let grad =
                    if let Some((_, _, swim_fit, sel_keys, _, swim_pct, paired_be)) = &swim_eval {
                        let pairs: Vec<(SelectionKey, SelectionKey, &[f32])> = plan
                            .nes_pairs
                            .iter()
                            .filter(|p| p.island == island_idx)
                            .map(|p| {
                                let pi = first_child + p.plus_child;
                                let mi = first_child + p.minus_child;
                                let dry_cmp = fitness[pi].cmp(&fitness[mi]);
                                let wet_cmp = if paired_be.is_some() {
                                    swim_pct[pi]
                                        .total_cmp(&swim_pct[mi])
                                        .then_with(|| swim_fit[pi].cmp(&swim_fit[mi]))
                                } else {
                                    swim_fit[pi].cmp(&swim_fit[mi])
                                };
                                let sel_cmp = sel_keys[pi].cmp(&sel_keys[mi]);
                                nes_pair_count += 1;
                                if dry_cmp == std::cmp::Ordering::Equal {
                                    nes_dry_ties += 1;
                                }
                                if dry_cmp != std::cmp::Ordering::Equal
                                    && wet_cmp != std::cmp::Ordering::Equal
                                    && dry_cmp != wet_cmp
                                {
                                    nes_conflicts += 1;
                                }
                                if sel_cmp != dry_cmp && sel_cmp != std::cmp::Ordering::Equal {
                                    nes_wet_decided += 1;
                                }
                                (sel_keys[pi], sel_keys[mi], p.eps.as_slice())
                            })
                            .collect();
                        selection::rank_nes_gradient(&pairs)
                    } else {
                        let pairs: Vec<(Fitness, Fitness, &[f32])> = plan
                            .nes_pairs
                            .iter()
                            .filter(|p| p.island == island_idx)
                            .map(|p| {
                                (
                                    fitness[first_child + p.plus_child],
                                    fitness[first_child + p.minus_child],
                                    p.eps.as_slice(),
                                )
                            })
                            .collect();
                        selection::rank_nes_gradient(&pairs)
                    };
                next_nes.update_island(island_idx, grad);
            }
        }

        // The kept genomes, NES base anchors, live candidate, and replayed children.
        let replayed = [sample_slot, last_index / cases.len()].map(|i| population[i].clone());
        let mut to_save =
            Vec::with_capacity(survivors.len() + replayed.len() + next_nes_bases.len() + 1);
        to_save.extend(survivors.iter().cloned());
        to_save.extend(replayed);
        to_save.extend(next_nes_bases.iter().flatten().cloned());
        if let Some(live_g) = live_champion_genome {
            to_save.push(live_g);
        }
        store::save_population(&self.dir, &to_save)?;
        let behavior = summarize_generation_behavior(
            results.iter().map(|r| &r.visit),
            primary_tier_pattern(config.task, active_tier),
        );
        let swim =
            swim_eval
                .as_ref()
                .map(|(lesson_kind, progress, swim_fit, _, _, _, paired_be)| {
                    summarize_swim_generation(
                        *lesson_kind,
                        progress,
                        swim_fit,
                        paired_be
                            .as_ref()
                            .map(|(bp, bf)| (bp.as_slice(), bf.as_slice())),
                        nes_pair_count,
                        nes_dry_ties,
                        nes_conflicts,
                        nes_wet_decided,
                        next_live_champion.clone(),
                    )
                });
        let elapsed_seconds = start.elapsed().as_secs_f64();
        let record = Generation {
            report: GenerationSummary {
                run_id: self.state.run_id.clone(),
                generation,
                config: config.clone(),
                best_terms: fitness[leader].worse.terms(),
                door_exits: exits_by_entrance(leader_visits.iter().map(|r| &r.visit)),
                robust,
                champion,
                mutation,
                phase: phase.phase(),
                mean_terms,
                spread_terms,
                elapsed_seconds,
                episodes_per_second: (tasks.len() + swim_visit_count + checked) as f64
                    / elapsed_seconds,
                curriculum_tier: active_tier,
                curriculum_graduation,
                behavior,
                mutation_stats,
                diversity,
                swim,
            },
            current,
            best,
            last_finished,
        };
        let nes_base_ids: Vec<Option<String>> = next_nes_bases
            .iter()
            .map(|opt| opt.as_ref().map(|g| g.id().to_owned()))
            .collect();
        let next = self.state.commit(
            &self.dir,
            &record,
            &survivors,
            survivor_fitness,
            phase,
            pending.as_ref(),
            next_tier,
            next_override,
            next_portfolio,
            champion_island,
            &next_nes,
            nes_base_ids,
            survivor_selection_keys,
            next_live_champion,
        )?;
        self.population = survivors;
        self.state = next;
        self.nes = next_nes;
        self.nes_bases = next_nes_bases;
        self.latest = Some(record.clone());
        self.pending = self.state.edit(&self.dir)?;
        self.state.prune(&self.dir)?;
        Ok(record)
    }

    /// DirtSim's robust check. When the leader's fitness beats the champion's,
    /// or there is no champion yet, the leader plays three fresh sets of
    /// courses. Their median fitness promotes it if that beats the champion's.
    /// Returns the check and its visit count.
    fn robust_check(
        &self,
        config: &TrainerConfig,
        generation: u32,
        active_tier: Option<u8>,
        leader: &Arc<C3Genome>,
        fitness: Fitness,
        benchmark: Option<Fitness>,
    ) -> Result<(Option<RobustCheck>, usize), String> {
        // When an incumbent already met the mixed graduation exit threshold on a
        // prior draw without passing the pure-tier exam, still let distinct
        // leaders that hit the same exit threshold run a robust check so a lucky
        // tiebreaker cannot permanently block curriculum graduation.
        let max_tier = (config.task.tier_count() - 1) as u8;
        let grad_threshold = (config.cases_per_generation * 3).div_ceil(4) as u32;
        let grad_retry_eligible = active_tier.is_some_and(|t| t < max_tier)
            && benchmark.is_some_and(|best| best.worse.exits >= grad_threshold)
            && fitness.worse.exits >= grad_threshold;
        if benchmark.is_some_and(|best| fitness <= best) && !grad_retry_eligible {
            return Ok((None, 0));
        }
        // Never re-check the already-pinned incumbent champion against itself:
        // doing so wastes visits and lets lucky re-rolls ratchet the stored
        // benchmark upward, locking out genuinely stronger challengers.
        if benchmark.is_some()
            && self
                .latest
                .as_ref()
                .is_some_and(|last| last.champion.genome == leader.id())
        {
            return Ok((None, 0));
        }
        let cases: Vec<CreatureCase> = (0..ROBUST_SAMPLES)
            .map(|sample| {
                if let Some(tier) = active_tier {
                    match config.curriculum_review {
                        CurriculumReviewMode::Mixed => creature_task::curriculum_robust_cases(
                            config.task,
                            config.seed,
                            u64::from(generation),
                            sample,
                            tier,
                            config.cases_per_generation,
                        ),
                        CurriculumReviewMode::PrimaryRobustRetention => {
                            creature_task::curriculum_primary_robust_cases(
                                config.task,
                                config.seed,
                                u64::from(generation),
                                sample,
                                tier,
                                config.cases_per_generation,
                            )
                        }
                    }
                } else {
                    creature_task::robust_cases(
                        config.task,
                        config.seed,
                        u64::from(generation),
                        sample,
                        &config.case_mix,
                        config.cases_per_generation,
                    )
                }
            })
            .collect::<Result<Vec<_>, _>>()
            .map_err(reason)?
            .into_iter()
            .flatten()
            .flatten()
            .collect();
        let visits = self
            .pool
            .map(&cases, |&case| {
                duck_recipe::run_model_masked(case, leader, false, config.mask_water_map)
                    .map_err(reason)
            })
            .into_iter()
            .collect::<Result<Vec<_>, _>>()?;
        let samples: Vec<Fitness> = visits
            .chunks(cases.len() / ROBUST_SAMPLES)
            .map(|chunk| merged(chunk, config.mirror_aggregation))
            .collect();
        let median = selection::median(&samples);
        let mut total_checked = visits.len();
        let review = if config.curriculum_review == CurriculumReviewMode::PrimaryRobustRetention
            && let Some(tier) = active_tier
            && tier > 0
        {
            let (retention, extra) =
                self.review_retention_check(config, generation, tier, leader)?;
            total_checked += extra;
            Some(retention)
        } else {
            None
        };
        let review_passed = review.as_ref().is_none_or(|r| r.passed);
        let promoted = benchmark.is_none_or(|best| median > best && review_passed);
        Ok((
            Some(RobustCheck {
                genome: leader.id().into(),
                samples,
                fitness: median,
                promoted,
                review,
            }),
            total_checked,
        ))
    }

    /// Evaluates `genome` on a fresh stratified set of earlier-tier review
    /// courses (`0..tier`) and checks a per-tier 50% retention floor so pure
    /// primary-tier training cannot promote a policy that forgot any reviewed
    /// earlier tier (e.g. `Steps` cannot subsidize forgetting `Overhangs`).
    fn review_retention_check(
        &self,
        config: &TrainerConfig,
        generation: u32,
        tier: u8,
        genome: &Arc<C3Genome>,
    ) -> Result<(ReviewRetention, usize), String> {
        let cases: Vec<CreatureCase> = creature_task::curriculum_review_cases(
            config.task,
            config.seed,
            u64::from(generation),
            tier,
        )
        .map_err(reason)?
        .into_iter()
        .flatten()
        .collect();
        if cases.is_empty() {
            return Ok((
                ReviewRetention {
                    exits: 0,
                    visits: 0,
                    min_exits: 0,
                    passed: true,
                    tiers: Vec::new(),
                },
                0,
            ));
        }
        let visits = self
            .pool
            .map(&cases, |&case| {
                duck_recipe::run_model_masked(case, genome, false, config.mask_water_map)
                    .map_err(reason)
            })
            .into_iter()
            .collect::<Result<Vec<_>, _>>()?;
        let retention = summarize_review_retention(&visits);
        Ok((retention, visits.len()))
    }

    /// Re-scores the incumbent champion on three fresh robust sets for
    /// `target_tier` (or `config.case_mix` when `None`) after a curriculum
    /// graduation or 1D/2D mode switch so future promotions compare
    /// apples-to-apples, and records the champion's best primary-tier replay
    /// for the new tier/mix.
    fn rebaseline_champion(
        &self,
        config: &TrainerConfig,
        generation: u32,
        target_tier: Option<u8>,
        champion: &Arc<C3Genome>,
        champion_generation: u32,
        live: bool,
    ) -> Result<(Fitness, Replay, usize), String> {
        let cases: Vec<CreatureCase> = (ROBUST_SAMPLES..2 * ROBUST_SAMPLES)
            .map(|sample| {
                if let Some(tier) = target_tier {
                    match config.curriculum_review {
                        CurriculumReviewMode::Mixed => creature_task::curriculum_robust_cases(
                            config.task,
                            config.seed,
                            u64::from(generation),
                            sample,
                            tier,
                            config.cases_per_generation,
                        ),
                        CurriculumReviewMode::PrimaryRobustRetention => {
                            creature_task::curriculum_primary_robust_cases(
                                config.task,
                                config.seed,
                                u64::from(generation),
                                sample,
                                tier,
                                config.cases_per_generation,
                            )
                        }
                    }
                } else {
                    creature_task::robust_cases(
                        config.task,
                        config.seed,
                        u64::from(generation),
                        sample,
                        &config.case_mix,
                        config.cases_per_generation,
                    )
                }
            })
            .collect::<Result<Vec<_>, _>>()
            .map_err(reason)?
            .into_iter()
            .flatten()
            .flatten()
            .collect();
        let visits = self
            .pool
            .map(&cases, |&case| {
                duck_recipe::run_model_masked(case, champion, false, config.mask_water_map)
                    .map_err(reason)
            })
            .into_iter()
            .collect::<Result<Vec<_>, _>>()?;
        let samples: Vec<Fitness> = visits
            .chunks(cases.len() / ROBUST_SAMPLES)
            .map(|chunk| merged(chunk, config.mirror_aggregation))
            .collect();
        let preferred = primary_tier_pattern(config.task, target_tier);
        let best_case = visits
            .iter()
            .max_by_key(|visit| {
                (
                    preferred.is_some_and(|p| visit.case.pattern() == p),
                    visit.score,
                )
            })
            .expect("at least one rebaseline visit")
            .case;
        let recorded =
            duck_recipe::run_model_masked(best_case, champion, true, config.mask_water_map)
                .map_err(reason)?;
        let replay = Replay {
            generation: champion_generation,
            genome_id: champion.id().into(),
            live_genome: live.then(|| champion.clone()),
            visit: recorded,
        };
        Ok((selection::median(&samples), replay, visits.len() + 1))
    }

    /// Scores `champion` on `GRADUATION_EXAM_CASES` pure primary-tier pairs
    /// (zero easier review courses) before advancing `curriculum_tier`.
    fn graduation_exam(
        &self,
        config: &TrainerConfig,
        generation: u32,
        tier: u8,
        champion: &Arc<C3Genome>,
    ) -> Result<(Fitness, usize), String> {
        let cases: Vec<CreatureCase> = creature_task::curriculum_graduation_cases(
            config.task,
            config.seed,
            u64::from(generation),
            tier,
            GRADUATION_EXAM_CASES,
        )
        .map_err(reason)?
        .into_iter()
        .flatten()
        .collect();
        let visits = self
            .pool
            .map(&cases, |&case| {
                duck_recipe::run_model_masked(case, champion, false, config.mask_water_map)
                    .map_err(reason)
            })
            .into_iter()
            .collect::<Result<Vec<_>, _>>()?;
        Ok((merged(&visits, config.mirror_aggregation), visits.len()))
    }

    /// Evaluates a candidate live Clock swimmer on 4 fresh held-out composite
    /// swim pairs (3 submerged + 1 surface-only = 8 visits) plus dry robust
    /// and earlier-tier retention checks. Returns `Ok((Some(LiveChampion), visits))`
    /// only when:
    /// 1. The candidate completes at least 2/4 held-out swim pairs in both directions,
    /// 2. Current-tier worse-door exits meet `((benchmark_dry_exits * 3) / 4).max(1)`
    ///    (never allowing a zero-exit swimmer to qualify), and
    /// 3. Earlier-tier review retention passes when active.
    #[allow(clippy::too_many_arguments)]
    fn evaluate_live_champion(
        &self,
        config: &TrainerConfig,
        generation: u32,
        active_tier: Option<u8>,
        context: &LiveChampionContext,
        benchmark_dry_exits: u32,
        candidate: &Arc<C3Genome>,
        reusable_robust: Option<&RobustCheck>,
    ) -> Result<(Option<LiveChampion>, usize), String> {
        let mut total_checked = 0usize;
        let base_seed = swim_gen_seed(config.seed, generation) ^ 0x4C49_5645_5357_494D;
        let mut swim_cases = Vec::with_capacity(8);
        for pair_idx in 0_u64..4 {
            let s = base_seed.wrapping_add(pair_idx.wrapping_mul(0x9E37_79B9_7F4A_7C15));
            let mut pair = DuckSwimCase::pair_for_seed(s);
            let kind = if pair_idx < 3 {
                DuckSwimKind::Submerged
            } else {
                DuckSwimKind::Surface
            };
            pair[0].kind = kind;
            pair[1].kind = kind;
            swim_cases.extend(pair);
        }
        let swim_progress: Vec<DuckSwimProgress> = self
            .pool
            .map(&swim_cases, |&case| {
                duck_recipe::run_swim_model(case, candidate, config.mask_water_map).map_err(reason)
            })
            .into_iter()
            .collect::<Result<Vec<_>, _>>()?;
        total_checked += swim_progress.len();

        let mut pair_scores: Vec<DuckSwimPairFitness> = swim_progress
            .chunks_exact(2)
            .map(|p| {
                DuckSwimPairFitness::from_pair(
                    DuckSwimScore::from_progress(p[0]),
                    DuckSwimScore::from_progress(p[1]),
                )
            })
            .collect();
        let swim_both_ways = pair_scores.iter().filter(|p| p.worse.completed).count() as u32;
        let swim_completed = swim_progress.iter().filter(|p| p.completed).count() as u32;
        if swim_both_ways < 2 {
            return Ok((None, total_checked));
        }
        pair_scores.sort();
        let swim_median = pair_scores[pair_scores.len() / 2];

        let (dry_gate, extra_dry) = self.check_live_champion_dry_gate(
            config,
            generation,
            active_tier,
            benchmark_dry_exits,
            candidate,
            reusable_robust,
        )?;
        total_checked += extra_dry;
        let Some(dry_fitness) = dry_gate else {
            return Ok((None, total_checked));
        };
        Ok((
            Some(LiveChampion {
                genome: candidate.id().into(),
                generation,
                context: context.clone(),
                dry_fitness,
                swim_both_ways,
                swim_completed,
                swim_visits: swim_progress.len() as u32,
                swim_median,
            }),
            total_checked,
        ))
    }

    /// Evaluates the pure active-tier dry retention gate for a live swimmer:
    /// always uses active-tier-only draws (even when the run uses Mixed review),
    /// enforces separate earlier-tier review retention when `active_tier > 0`,
    /// and requires `>= ceil(0.75 * benchmark_dry_exits).max(1)` worse-door exits.
    fn check_live_champion_dry_gate(
        &self,
        config: &TrainerConfig,
        generation: u32,
        active_tier: Option<u8>,
        benchmark_dry_exits: u32,
        candidate: &Arc<C3Genome>,
        reusable_robust: Option<&RobustCheck>,
    ) -> Result<(Option<Fitness>, usize), String> {
        let live_dry_cfg = live_dry_config(config, active_tier);
        let mut total_checked = 0usize;
        let can_reuse = config.curriculum_review == CurriculumReviewMode::PrimaryRobustRetention
            || active_tier.is_none();
        let (dry_fitness, review_passed) = if can_reuse
            && let Some(rob) = reusable_robust
            && rob.genome == candidate.id()
        {
            (rob.fitness, rob.review.as_ref().is_none_or(|r| r.passed))
        } else {
            let (rob, extra) = self.robust_check(
                &live_dry_cfg,
                generation,
                active_tier,
                candidate,
                Fitness::default(),
                None,
            )?;
            total_checked += extra;
            let Some(check) = rob else {
                return Ok((None, total_checked));
            };
            (
                check.fitness,
                check.review.as_ref().is_none_or(|r| r.passed),
            )
        };
        let min_exits = min_live_dry_exits(benchmark_dry_exits);
        if !review_passed || dry_fitness.worse.exits < min_exits {
            return Ok((None, total_checked));
        }
        Ok((Some(dry_fitness), total_checked))
    }

    /// The genomes a generation scores: the kept ones laid out by island, then
    /// as many children as `config.population`, each bred inside its own island
    /// from a tournament winner and mutated according to the active arm.
    fn breed(
        &self,
        config: &TrainerConfig,
        generation: u32,
        nes_state: &selection::NesState,
        prev_nes_bases: &[Option<Arc<C3Genome>>],
    ) -> Result<BreedPlan, String> {
        let baseline = config.mutation();
        if self.completed() == 0 {
            let mut result = self
                .population
                .iter()
                .take(config.population)
                .cloned()
                .collect::<Vec<_>>();
            result.extend(
                (result.len()..config.population)
                    .map(|i| Arc::new(C3Genome::random(config.seed, i))),
            );
            let first_child = result.len();
            let parent_ranges = selection::island_ranges(first_child, config.effective_islands());
            let arm_shares = if config.adaptive_mutation {
                self.state.portfolio.shares_for_phase(Phase::Normal)
            } else {
                let mut fixed = [0.0; MutationArm::COUNT];
                fixed[MutationArm::Base.index()] = 1.0;
                fixed
            };
            return Ok(BreedPlan {
                population: result,
                first_child,
                parent_ranges,
                child_ranges: Vec::new(),
                children: Vec::new(),
                nes_pairs: Vec::new(),
                nes_bases: Vec::new(),
                nes_invalidated: Vec::new(),
                effective_mutation: baseline,
                arm_shares,
            });
        }
        let parent_count = self.population.len();
        let child_count = config.population;
        let num_islands = config.effective_islands().min((parent_count / 2).max(1));
        let parent_ranges = selection::island_ranges(parent_count, num_islands);
        let child_ranges = selection::island_ranges(child_count, num_islands);
        let phase_now = self.state.phase.phase();
        let (arm_shares, arm_plan, effective_mutation) = if config.adaptive_mutation {
            (
                self.state.portfolio.shares_for_phase(phase_now),
                self.state.portfolio.assign_children(child_count, phase_now),
                self.state.portfolio.effective_mutation(baseline, phase_now),
            )
        } else {
            let mut fixed = [0.0; MutationArm::COUNT];
            fixed[MutationArm::Base.index()] = 1.0;
            (fixed, vec![MutationArm::Base; child_count], baseline)
        };
        let apply_decay = config.adaptive_mutation
            && baseline.sigma > 0.0
            && (baseline.perturbations > 0 || baseline.resets > 0);
        let mut result = self.population.clone();
        let mut children = Vec::with_capacity(child_count);
        let mut nes_pairs = Vec::new();
        let mut nes_bases = Vec::with_capacity(num_islands);
        let mut nes_invalidated = Vec::with_capacity(num_islands);
        let use_selection_keys = config.uses_swim_selection()
            && self.state.selection_keys.len() == self.population.len();
        for (island_idx, (p_range, c_range)) in parent_ranges.iter().zip(&child_ranges).enumerate()
        {
            let use_island_sel = use_selection_keys && config.island_swim_weight(island_idx) > 0.0;
            let p_fit = &self.state.fitness[p_range.clone()];
            let p_sel = use_island_sel.then(|| &self.state.selection_keys[p_range.clone()]);
            let leader_slot = p_range
                .clone()
                .max_by(|&a, &b| {
                    if use_island_sel {
                        self.state.selection_keys[a]
                            .cmp(&self.state.selection_keys[b])
                            .then(b.cmp(&a))
                    } else {
                        self.state.fitness[a]
                            .cmp(&self.state.fitness[b])
                            .then(b.cmp(&a))
                    }
                })
                .unwrap_or(p_range.start);
            let leader_genome = Arc::clone(&self.population[leader_slot]);
            let prev_base = prev_nes_bases.get(island_idx).and_then(|o| o.as_ref());
            let has_nes_momentum = nes_state
                .island(island_idx)
                .is_some_and(|s| !s.last_grad.is_empty() || !s.path.is_empty());
            let base_jumped = has_nes_momentum
                && prev_base.is_some_and(|prev| {
                    prev.id() != leader_genome.id()
                        && prev.distance(&leader_genome) >= selection::NES_BASE_JUMP_DISTANCE
                });
            nes_bases.push(Some(Arc::clone(&leader_genome)));
            nes_invalidated.push(base_jumped);
            let nes_slots: Vec<usize> = c_range
                .clone()
                .filter(|&ci| arm_plan[ci] == MutationArm::Nes)
                .collect();
            let mut nes_bred: Vec<(usize, Arc<C3Genome>)> = Vec::with_capacity(nes_slots.len());
            if !nes_slots.is_empty() {
                let nes_sigma = selection::arm_spec(MutationArm::Nes, baseline, phase_now)
                    .mutation
                    .sigma;
                if nes_sigma == 0.0 {
                    for &slot in &nes_slots {
                        nes_bred.push((slot, Arc::clone(&leader_genome)));
                    }
                } else {
                    let base_leader = if apply_decay {
                        leader_genome.with_soft_weight_decay()
                    } else {
                        (*leader_genome).clone()
                    };
                    let isl_state = (!base_jumped)
                        .then(|| nes_state.island(island_idx))
                        .flatten();
                    let last_grad = isl_state
                        .map(|s| s.last_grad.as_slice())
                        .filter(|g| !g.is_empty());
                    let path = isl_state
                        .filter(|s| !s.path.is_empty())
                        .map(|s| (s.path.as_slice(), s.path_rms()));
                    // Whenever >= 2 NES slots exist, reserve at least one mirrored pair (2 slots)
                    // so Rank-NES always produces fresh antithetic gradients.
                    let k = nes_slots.len();
                    let max_proposals = if k == 1 {
                        1
                    } else {
                        k.saturating_sub(2).min(2)
                    };
                    let mut cursor = 0usize;
                    if cursor < max_proposals
                        && let Some(g) = last_grad
                    {
                        let sigma_step = (nes_sigma * 1.25).min(spacewars_ai::c3::PARAMETER_LIMIT);
                        let child = base_leader
                            .with_scaled_direction(g, sigma_step)
                            .map_err(reason)?;
                        nes_bred.push((nes_slots[cursor], Arc::new(child)));
                        cursor += 1;
                    }
                    if cursor < max_proposals
                        && let Some((p, path_rms)) = path
                    {
                        let path_sigma =
                            nes_sigma * path_rms.clamp(selection::NES_PATH_MIN_RMS, 1.0);
                        let child = base_leader
                            .with_scaled_direction(p, path_sigma)
                            .map_err(reason)?;
                        nes_bred.push((nes_slots[cursor], Arc::new(child)));
                        cursor += 1;
                    }
                    let mut pair_idx = 0usize;
                    while cursor + 1 < k {
                        let plus_slot = nes_slots[cursor];
                        let minus_slot = nes_slots[cursor + 1];
                        let mut draws = EvolutionDraws::new(
                            config.seed,
                            generation as usize,
                            island_idx * 1024 + pair_idx,
                            b"nes-pair",
                        );
                        let (plus, minus, eps) = base_leader
                            .mutated_antithetic_pair(&mut draws, nes_sigma)
                            .map_err(reason)?;
                        nes_bred.push((plus_slot, Arc::new(plus)));
                        nes_bred.push((minus_slot, Arc::new(minus)));
                        nes_pairs.push(NesPair {
                            island: island_idx,
                            plus_child: plus_slot,
                            minus_child: minus_slot,
                            eps,
                        });
                        cursor += 2;
                        pair_idx += 1;
                    }
                    if cursor < k {
                        let single_slot = nes_slots[cursor];
                        let mut draws = EvolutionDraws::new(
                            config.seed,
                            generation as usize,
                            single_slot,
                            b"nes-single",
                        );
                        let (plus, _, _) = base_leader
                            .mutated_antithetic_pair(&mut draws, nes_sigma)
                            .map_err(reason)?;
                        nes_bred.push((single_slot, Arc::new(plus)));
                    }
                }
            }
            let mut nes_pos = 0usize;
            for child_idx in c_range.clone() {
                let arm = arm_plan[child_idx];
                if arm == MutationArm::Nes {
                    let (expected_slot, genome) = &nes_bred[nes_pos];
                    debug_assert_eq!(*expected_slot, child_idx);
                    nes_pos += 1;
                    result.push(Arc::clone(genome));
                    children.push(ChildOrigin {
                        island: island_idx,
                        parent_slot: leader_slot,
                        arm,
                    });
                    continue;
                }
                let mut draws =
                    EvolutionDraws::new(config.seed, generation as usize, child_idx, b"offspring");
                let local_parent = if let Some(sel) = p_sel {
                    selection::tournament(sel, config.tournament, &mut draws)
                } else {
                    selection::tournament(p_fit, config.tournament, &mut draws)
                };
                let parent_slot = p_range.start + local_parent;
                let spec = if config.adaptive_mutation {
                    selection::arm_spec(arm, baseline, phase_now)
                } else {
                    selection::MutationSpec {
                        arm: MutationArm::Base,
                        mutation: baseline,
                        scope: selection::MutationScope::AllLayers,
                    }
                };
                let parent_genome = if apply_decay {
                    self.population[parent_slot].with_soft_weight_decay()
                } else {
                    (*self.population[parent_slot]).clone()
                };
                let child_genome = match spec.scope {
                    selection::MutationScope::AllLayers => parent_genome
                        .mutated(
                            &mut draws,
                            spec.mutation.perturbations,
                            spec.mutation.resets,
                            spec.mutation.sigma,
                        )
                        .map_err(reason)?,
                    selection::MutationScope::SingleLayer => parent_genome
                        .mutated_single_layer(
                            &mut draws,
                            spec.mutation.perturbations,
                            spec.mutation.resets,
                            spec.mutation.sigma,
                        )
                        .map_err(reason)?,
                    selection::MutationScope::ActorRow => parent_genome
                        .mutated_actor_row(&mut draws, spec.mutation.sigma)
                        .map_err(reason)?,
                    selection::MutationScope::RecurrentUnit => parent_genome
                        .mutated_recurrent_unit(&mut draws, spec.mutation.sigma)
                        .map_err(reason)?,
                    selection::MutationScope::RankNes => unreachable!("handled above"),
                };
                result.push(Arc::new(child_genome));
                children.push(ChildOrigin {
                    island: island_idx,
                    parent_slot,
                    arm,
                });
            }
        }
        Ok(BreedPlan {
            population: result,
            first_child: parent_count,
            parent_ranges,
            child_ranges,
            children,
            nes_pairs,
            nes_bases,
            nes_invalidated,
            effective_mutation,
            arm_shares,
        })
    }
}

fn summarize_review_retention(visits: &[Visit]) -> ReviewRetention {
    let mut by_tier: std::collections::BTreeMap<u8, (u32, u32)> = std::collections::BTreeMap::new();
    let mut total_exits = 0u32;
    let mut total_visits = 0u32;
    for v in visits {
        let exited = u32::from(v.progress.outcome == Some(ClockDuckOutcome::Exited));
        total_exits += exited;
        total_visits += 1;
        let tier = v.case.pattern().curriculum_tier().unwrap_or(0);
        let entry = by_tier.entry(tier).or_insert((0, 0));
        entry.0 += exited;
        entry.1 += 1;
    }
    let tiers: Vec<TierReviewRetention> = by_tier
        .into_iter()
        .map(|(tier, (exits, visits))| {
            let min_exits = visits.div_ceil(2);
            TierReviewRetention {
                tier,
                exits,
                visits,
                min_exits,
                passed: exits >= min_exits,
            }
        })
        .collect();
    let min_exits = tiers.iter().map(|t| t.min_exits).sum();
    let passed = tiers.iter().all(|t| t.passed);
    ReviewRetention {
        exits: total_exits,
        visits: total_visits,
        min_exits,
        passed,
        tiers,
    }
}

fn swim_gen_seed(run_seed: u64, generation: u32) -> u64 {
    run_seed
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(u64::from(generation).wrapping_mul(0xBF58_476D_1CE4_E5B9))
        ^ 0x5357_494D_4745_4E38
}

pub(crate) fn min_live_dry_exits(benchmark_dry_exits: u32) -> u32 {
    (benchmark_dry_exits as usize * 3).div_ceil(4).max(1) as u32
}

fn live_dry_config(config: &TrainerConfig, active_tier: Option<u8>) -> TrainerConfig {
    let mut eval_cfg = config.clone();
    eval_cfg.case_mix = LiveChampionContext::from_config(config, active_tier).case_mix;
    if active_tier.is_some() {
        eval_cfg.curriculum_review = CurriculumReviewMode::PrimaryRobustRetention;
    }
    eval_cfg
}

fn live_champion_key(c: &LiveChampion) -> (bool, Fitness, u32, u32, DuckSwimPairFitness) {
    (
        c.swim_both_ways >= 3,
        c.dry_fitness,
        c.swim_both_ways,
        c.swim_completed,
        c.swim_median,
    )
}

#[allow(clippy::too_many_arguments)]
fn summarize_swim_generation(
    lesson_kind: DuckSwimKind,
    progress: &[DuckSwimProgress],
    pair_fitness: &[DuckSwimPairFitness],
    paired_bank_exit: Option<(&[DuckSwimProgress], &[DuckSwimPairFitness])>,
    nes_pairs: u32,
    nes_dry_ties: u32,
    nes_conflicts: u32,
    nes_wet_decided: u32,
    live_champion: Option<LiveChampion>,
) -> SwimSummary {
    let submerged_case = matches!(
        lesson_kind,
        DuckSwimKind::Submerged | DuckSwimKind::PoolDive
    );
    let visits = progress.len().max(1) as f32;
    let pairs = pair_fitness.len().max(1) as f32;
    let completed = progress.iter().filter(|p| p.completed).count() as f32;
    let both_ways = pair_fitness.iter().filter(|p| p.worse.completed).count() as f32;
    let underwater = progress.iter().filter(|p| p.underwater_reached).count() as f32;
    let surface = progress.iter().filter(|p| p.surface_reached).count() as f32;
    let far_bank = progress.iter().filter(|p| p.far_bank_landed).count() as f32;
    let far_bank_contacts = progress.iter().filter(|p| p.far_bank_contact).count() as f32;
    let max_streak_sum: f32 = progress.iter().map(|p| p.max_far_bank_streak as f32).sum();
    let mean_opt = |iter: &mut dyn Iterator<Item = f64>| -> Option<f32> {
        let (sum, count) = iter.fold((0.0_f64, 0usize), |(s, c), v| (s + v, c + 1));
        (count > 0).then(|| (sum / count as f64) as f32)
    };
    let mean_underwater_tick = mean_opt(
        &mut progress
            .iter()
            .filter_map(|p| p.underwater_tick.map(|t| t as f64)),
    );
    let mean_surface_tick = mean_opt(
        &mut progress
            .iter()
            .filter_map(|p| p.surface_tick.map(|t| t as f64)),
    );
    let mean_ascent_lateral_error_r = mean_opt(&mut progress.iter().filter_map(|p| {
        p.ascent_lateral_error_milli_r
            .map(|e| f64::from(e) / 1000.0)
    }));
    let mean_surface_remaining_ticks = mean_opt(
        &mut progress
            .iter()
            .filter_map(|p| p.surface_remaining_ticks.map(|t| t as f64)),
    );
    let stages_sum: f32 = progress.iter().map(|p| f32::from(p.stages_reached)).sum();
    let leg_sum: f32 = progress
        .iter()
        .map(|p| p.leg_progress_milli as f32 / 1000.0)
        .sum();
    let max_submerged_sum: f32 = progress
        .iter()
        .map(|p| p.max_submerged_milli as f32 / 1000.0)
        .sum();
    let dive_ticks_sum: f32 = progress.iter().map(|p| p.dive_ticks as f32).sum();
    let swim_strokes_sum: f32 = progress.iter().map(|p| p.swim_strokes as f32).sum();
    let suppressed_dive_sum: f32 = progress
        .iter()
        .map(|p| p.suppressed_dive_ticks as f32)
        .sum();
    let best_swim = pair_fitness.iter().copied().max().unwrap_or_default();
    let (
        paired_bank_exit_completion_fraction,
        paired_bank_exit_both_ways_fraction,
        paired_bank_exit_contact_fraction,
        paired_bank_exit_mean_max_streak,
    ) = if let Some((be_prog, be_pairs)) = paired_bank_exit {
        let be_visits = be_prog.len().max(1) as f32;
        let be_pair_count = be_pairs.len().max(1) as f32;
        let be_comp = be_prog.iter().filter(|p| p.completed).count() as f32;
        let be_2w = be_pairs.iter().filter(|p| p.worse.completed).count() as f32;
        let be_ct = be_prog.iter().filter(|p| p.far_bank_contact).count() as f32;
        let be_streak: f32 = be_prog.iter().map(|p| p.max_far_bank_streak as f32).sum();
        (
            Some(be_comp / be_visits),
            Some(be_2w / be_pair_count),
            Some(be_ct / be_visits),
            Some(be_streak / be_visits),
        )
    } else {
        (None, None, None, None)
    };
    SwimSummary {
        submerged_case,
        lesson_kind: Some(lesson_kind),
        completion_fraction: completed / visits,
        both_ways_fraction: both_ways / pairs,
        underwater_fraction: submerged_case.then_some(underwater / visits),
        surface_fraction: surface / visits,
        far_bank_fraction: far_bank / visits,
        far_bank_contact_fraction: Some(far_bank_contacts / visits),
        mean_max_far_bank_streak: Some(max_streak_sum / visits),
        mean_underwater_tick,
        mean_surface_tick,
        mean_ascent_lateral_error_r,
        mean_surface_remaining_ticks,
        mean_stages: stages_sum / visits,
        mean_leg_progress: leg_sum / visits,
        mean_max_submerged: max_submerged_sum / visits,
        mean_dive_ticks: dive_ticks_sum / visits,
        mean_swim_strokes: swim_strokes_sum / visits,
        mean_suppressed_dive_ticks: suppressed_dive_sum / visits,
        nes_pairs,
        nes_dry_ties,
        nes_conflicts,
        nes_wet_decided,
        best_swim,
        paired_bank_exit_completion_fraction,
        paired_bank_exit_both_ways_fraction,
        paired_bank_exit_contact_fraction,
        paired_bank_exit_mean_max_streak,
        live_champion,
    }
}

struct ChildOrigin {
    island: usize,
    parent_slot: usize,
    arm: MutationArm,
}

struct NesPair {
    island: usize,
    plus_child: usize,
    minus_child: usize,
    eps: Vec<f32>,
}

struct BreedPlan {
    population: Vec<Arc<C3Genome>>,
    first_child: usize,
    parent_ranges: Vec<std::ops::Range<usize>>,
    child_ranges: Vec<std::ops::Range<usize>>,
    children: Vec<ChildOrigin>,
    nes_pairs: Vec<NesPair>,
    nes_bases: Vec<Option<Arc<C3Genome>>>,
    nes_invalidated: Vec<bool>,
    effective_mutation: Mutation,
    arm_shares: [f64; MutationArm::COUNT],
}
