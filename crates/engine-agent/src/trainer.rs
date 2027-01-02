//! The Clock trainer runs DirtSim's evolution on a deterministic population
//! and commits one scored generation at a time.
use crate::{
    creature_task::{self, CreatureCase},
    duck_recipe::{self, DuckControls, Fitness, FitnessOrder, Score, Visit},
    training_workers::{EpisodePool, WorkerConfig, WorkerControl},
};
use engine_common::{
    ClockDuckCoursePattern, ClockDuckOutcome, ClockTankCoursePattern, CoursePattern, CreatureTask,
    NesBubbleBobbleCoursePattern, NesContraCoursePattern, NesFallingCoursePattern,
    NesLifeForceCoursePattern, NesSmb2CoursePattern, NesSmb3CoursePattern, NesSmbCoursePattern,
    NesSmbGymCoursePattern, SpacelingCoursePattern, SpacewarsShipCoursePattern,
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

pub use selection::{
    ArmStats, MIGRATION_INTERVAL, MIN_ARM_SHARE, Mutation, MutationArm, MutationStats, Phase,
};
pub use store::Contract as TrainerContract;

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

/// Simulator backend for `nes-smb-gym` population evaluation.
///
/// Validation (`robust_check`, `graduation_exam`, `rebaseline_champion`),
/// per-island shortlist refereeing, displayed/archived replays, and offline
/// analysis always run on the authentic `Nes` emulator regardless of this setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SmbSimBackend {
    /// Authentic cycle-accurate NES emulator for every visit (default).
    #[default]
    Nes,
    /// Fast `Sketch` simulator for verified 1-screen dry Small-Mario SMB Gym
    /// rooms (`T0`, `T1`, and Small-Mario `T3` overhang switchbacks), with
    /// transparent real-NES fallback for unsupported cases, a per-island
    /// real-NES shortlist referee before promotion, and authentic real-NES replays.
    Sketch,
}

impl SmbSimBackend {
    pub const fn is_default(&self) -> bool {
        matches!(self, Self::Nes)
    }

    pub const fn slug(self) -> &'static str {
        match self {
            Self::Nes => "nes",
            Self::Sketch => "sketch",
        }
    }
}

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
    /// Advance through the task's curriculum after validation and a fresh exam.
    #[serde(default)]
    pub auto_curriculum: bool,
    /// Number of semi-isolated island demes that split the population for
    /// breeding and selection, with periodic rotating ring migration. Clamped
    /// at runtime so every island holds at least two genomes when possible.
    #[serde(default = "default_islands")]
    pub islands: usize,
    /// Optional path to an external NES ROM image for user-supplied cartridge
    /// tasks (e.g. `nes-smb`). Omitted for built-in tasks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rom_path: Option<PathBuf>,
    /// Canonical `CartridgeIdentity` fingerprint (`<bytes>:<fnv1a64>`) recorded
    /// for external NES ROM runs so resumes and remote UI heads verify they hold
    /// the exact same ROM revision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rom_identity: Option<String>,
    /// Simulator backend for `nes-smb-gym` population scoring (`nes` by default).
    #[serde(default, skip_serializing_if = "SmbSimBackend::is_default")]
    pub smb_sim: SmbSimBackend,
}

fn default_target_cpu_percent() -> u8 {
    75
}

fn default_islands() -> usize {
    2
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
            rom_path: None,
            rom_identity: None,
            smb_sim: SmbSimBackend::Nes,
        }
    }
}

impl TrainerConfig {
    /// Preset starting a progressive 2D curriculum run at Tier 0 (`Steps`),
    /// advancing automatically through Tier 4 (`Dense2d`) as exits reach 75%.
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

    /// Preset starting a Joust-flight Clock Crow curriculum run at Tier 0
    /// (`CrowFlight`), advancing automatically through Tier 3 (`CrowForage`)
    /// with 100 genomes across 4 islands to prevent premature convergence.
    pub fn clock_crow() -> Self {
        Self {
            task: CreatureTask::ClockCrow,
            population: 100,
            case_mix: vec![CoursePattern::ClockCrow(
                engine_common::ClockCrowCoursePattern::CrowFlight,
            )],
            cases_per_generation: 6,
            islands: 4,
            auto_curriculum: true,
            ..Self::default()
        }
    }

    /// Preset starting a Clock Tanks & Scorched Earth artillery curriculum run
    /// at Tier 0 (`TankPatrol`), advancing automatically through Tier 5
    /// (`TankDuel`) with 100 genomes across 4 islands for style diversity and
    /// cross-island self-play sparring.
    pub fn clock_tank() -> Self {
        Self {
            task: CreatureTask::ClockTank,
            population: 100,
            case_mix: vec![CoursePattern::ClockTank(ClockTankCoursePattern::TankPatrol)],
            cases_per_generation: 6,
            islands: 4,
            auto_curriculum: true,
            ..Self::default()
        }
    }

    /// Preset starting a unified flat + rotating-planet Spaceling curriculum run
    /// at Tier 0 (`SpacelingFooting`), advancing automatically through Tier 4
    /// (`SpacelingCarry`) with 100 genomes across 4 islands.
    pub fn spaceling() -> Self {
        Self {
            task: CreatureTask::Spaceling,
            population: 100,
            case_mix: vec![CoursePattern::Spaceling(
                SpacelingCoursePattern::SpacelingFooting,
            )],
            cases_per_generation: 6,
            islands: 4,
            auto_curriculum: true,
            ..Self::default()
        }
    }

    /// Preset starting a unified 6-output Spacewars Ship curriculum run at
    /// Tier 0 (`ShipFlight`), advancing automatically through Tier 4
    /// (`ShipDogfight`) with 100 genomes across 4 islands and T4 cross-island
    /// self-play sparring.
    pub fn spacewars_ship() -> Self {
        Self {
            task: CreatureTask::SpacewarsShip,
            population: 100,
            case_mix: vec![CoursePattern::SpacewarsShip(
                SpacewarsShipCoursePattern::ShipFlight,
            )],
            cases_per_generation: 6,
            islands: 4,
            auto_curriculum: true,
            ..Self::default()
        }
    }

    /// Preset starting a bundled `falling.nes` curriculum run at Tier 0 (`FallingSurvive`),
    /// advancing automatically through Tier 3 (`FallingTurbo`).
    pub fn nes_falling() -> Self {
        Self {
            task: CreatureTask::NesFalling,
            case_mix: vec![CoursePattern::NesFalling(
                NesFallingCoursePattern::FallingSurvive,
            )],
            cases_per_generation: 4,
            auto_curriculum: true,
            ..Self::default()
        }
    }

    /// Preset starting a Super Mario Bros. 1 curriculum run at Tier 0 (`Smb1_1`),
    /// advancing automatically across Worlds 1–8 using an external user-supplied
    /// ROM (`rom_path`, `SPACEWARS_NES_SMB_ROM`, or auto-discovered from the
    /// Space-Wars `roms/` directory).
    pub fn nes_smb(rom_path: Option<PathBuf>) -> Self {
        Self {
            task: CreatureTask::NesSmb,
            population: 100,
            islands: 4,
            case_mix: vec![CoursePattern::NesSmb(NesSmbCoursePattern::Smb1_1)],
            cases_per_generation: 6,
            auto_curriculum: true,
            rom_path,
            ..Self::default()
        }
    }

    /// Preset starting a procedural 5-tier SMB1 Gym curriculum run at Tier 0
    /// (`GymBasics`: 100% 1-screen mirrored bidirectional 1-waypoint sprint
    /// rooms with narrow/wide pits and standard/`h=5` pipes), advancing through
    /// `GymRooms` (T1), `GymScroll` (T2), `GymCombos` (T3), and `GymRealSlices`
    /// (T4) inside the authentic NTSC SMB1 engine with identical sensors and
    /// controls to unmodified `nes-smb`.
    pub fn nes_smb_gym(rom_path: Option<PathBuf>) -> Self {
        Self {
            task: CreatureTask::NesSmbGym,
            population: 100,
            islands: 4,
            case_mix: vec![CoursePattern::NesSmbGym(NesSmbGymCoursePattern::GymBasics)],
            cases_per_generation: 6,
            auto_curriculum: true,
            rom_path,
            ..Self::default()
        }
    }

    /// Preset starting a Contra curriculum run at Tier 0 (`ContraStage1` — Jungle),
    /// advancing automatically across all 8 stages, 2-stage gauntlets, and full-game
    /// 1-credit clears using an external user-supplied US NTSC ROM (`rom_path`,
    /// `SPACEWARS_NES_CONTRA_ROM`, or auto-discovered from `<config-dir>/roms/`).
    pub fn nes_contra(rom_path: Option<PathBuf>) -> Self {
        Self {
            task: CreatureTask::NesContra,
            population: 100,
            islands: 4,
            case_mix: vec![CoursePattern::NesContra(
                NesContraCoursePattern::ContraStage1,
            )],
            cases_per_generation: 6,
            auto_curriculum: true,
            rom_path,
            ..Self::default()
        }
    }

    /// Preset starting a Super Mario Bros. 2 curriculum run at Tier 0 (`Smb2_1_1`),
    /// rotating deterministically across all 4 playable characters (Mario,
    /// Princess, Toad, Luigi) by seed and advancing automatically across all 20
    /// stages (`1-1` through `7-2`) using an external user-supplied US NTSC ROM
    /// (`rom_path`, `SPACEWARS_NES_SMB2_ROM`, or auto-discovered from
    /// `<config-dir>/roms/`).
    pub fn nes_smb2(rom_path: Option<PathBuf>) -> Self {
        Self {
            task: CreatureTask::NesSmb2,
            population: 100,
            islands: 4,
            case_mix: vec![CoursePattern::NesSmb2(NesSmb2CoursePattern::Smb2_1_1)],
            cases_per_generation: 6,
            auto_curriculum: true,
            rom_path,
            ..Self::default()
        }
    }

    /// Preset starting a Bubble Bobble curriculum run at Tier 0 (`BbRound1`),
    /// deterministically mixing 1P solo Bub and 2P Co-Op Bub+Bob (two
    /// instances of the same genome with independent recurrent states) across
    /// all 112 normal/secret rounds and forcing 2P Co-Op on Super Drunk and
    /// Full Run using an external user-supplied US NTSC ROM (`rom_path`,
    /// `SPACEWARS_NES_BUBBLE_BOBBLE_ROM`, or auto-discovered from
    /// `<config-dir>/roms/`).
    pub fn nes_bubble_bobble(rom_path: Option<PathBuf>) -> Self {
        Self {
            task: CreatureTask::NesBubbleBobble,
            population: 100,
            islands: 4,
            case_mix: vec![CoursePattern::NesBubbleBobble(
                NesBubbleBobbleCoursePattern::BbRound1,
            )],
            cases_per_generation: 6,
            auto_curriculum: true,
            rom_path,
            ..Self::default()
        }
    }

    /// Preset starting a Super Mario Bros. 3 curriculum run at Tier 0 (`Smb3_1_1`),
    /// advancing automatically across all 8 worlds (90 playable stages, Fortresses,
    /// Airships, Tanks, Navy, and Bowser's Castle) using an external user-supplied
    /// US NTSC ROM (`rom_path`, `SPACEWARS_NES_SMB3_ROM`, or auto-discovered from
    /// `<config-dir>/roms/`).
    pub fn nes_smb3(rom_path: Option<PathBuf>) -> Self {
        Self {
            task: CreatureTask::NesSmb3,
            population: 100,
            islands: 4,
            case_mix: vec![CoursePattern::NesSmb3(NesSmb3CoursePattern::Smb3_1_1)],
            cases_per_generation: 6,
            auto_curriculum: true,
            rom_path,
            ..Self::default()
        }
    }

    /// Preset starting a Life Force curriculum run at Tier 0 (`LfStage1`),
    /// deterministically mixing 1P solo Vic Viper and 2P Co-Op (Vic Viper +
    /// Lord British) across all 6 alternating horizontal/vertical stages,
    /// bosses, and the Stage 6 escape tunnel using an external user-supplied US
    /// NTSC ROM (`rom_path`, `SPACEWARS_NES_LIFE_FORCE_ROM`, or auto-discovered
    /// from `<config-dir>/roms/`).
    pub fn nes_life_force(rom_path: Option<PathBuf>) -> Self {
        Self {
            task: CreatureTask::NesLifeForce,
            population: 100,
            islands: 4,
            case_mix: vec![CoursePattern::NesLifeForce(
                NesLifeForceCoursePattern::LfStage1,
            )],
            cases_per_generation: 6,
            auto_curriculum: true,
            rom_path,
            ..Self::default()
        }
    }

    /// Effective island count for this population size (at least 1, and at most
    /// `population / 2` so every island can hold a local leader and challenger).
    pub fn effective_islands(&self) -> usize {
        self.islands.clamp(1, (self.population / 2).max(1))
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
        if self.smb_sim == SmbSimBackend::Sketch && self.task != CreatureTask::NesSmbGym {
            return Err("smb_sim=sketch is only supported for task nes-smb-gym".into());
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
    pub fn action_at(&self, tick: u64) -> creature_task::CreatureAction {
        self.visit.action_at(tick)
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

/// Counts kept outside fitness. A patrol can succeed without a shot, and
/// success clears the residual terms even when the last hit won a duel.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct TankTotals {
    pub patrols: u32,
    pub completed_patrols: u32,
    pub armed_visits: u32,
    pub kills: u32,
    pub rollovers: u32,
    pub self_kills: u32,
    pub damage_dealt: f64,
    pub self_damage: f64,
    pub shots: u64,
    pub unauthorized_shots: u64,
    pub hits: u64,
}

impl TankTotals {
    fn record(&mut self, stats: scenario_clock::tank_training::TankVisitStats, success: bool) {
        if stats.patrol {
            self.patrols += 1;
            self.completed_patrols += u32::from(success);
        } else {
            self.armed_visits += 1;
            self.kills += u32::from(success);
        }
        self.rollovers += u32::from(stats.rolled_over);
        self.self_kills += u32::from(stats.self_killed);
        self.damage_dealt += f64::from(stats.damage_dealt);
        self.self_damage += f64::from(stats.self_damage);
        self.shots += stats.shots;
        self.unauthorized_shots += u64::from(stats.unauthorized_shots);
        self.hits += u64::from(stats.hits);
    }
}

/// Population-wide behavioral telemetry summarized across every scored visit in a generation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GenerationBehavior {
    /// Scored tank visits from the left and right, including review drills.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tank: Option<[TankTotals; 2]>,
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
    #[serde(default)]
    pub blast_knocks_per_visit: f32,
    #[serde(default)]
    pub left_move_fraction: f32,
    #[serde(default)]
    pub jumps_per_visit: f32,
    #[serde(default)]
    pub jumps_per_clear: f32,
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
    /// Both sides of a sample matching the median score, including review drills.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tank: Option<[TankTotals; 2]>,
    pub genome: String,
    pub samples: Vec<Fitness>,
    /// The median sample.
    pub fitness: Fitness,
    /// The median beat the champion's, so the leader became champion.
    pub promoted: bool,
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
) -> Option<GenerationBehavior> {
    let mut tank = None;
    let mut total_visits = 0_u64;
    let mut falls = 0_u64;
    let mut left_exits = 0_u64;
    let mut left_total = 0_u64;
    let mut right_exits = 0_u64;
    let mut right_total = 0_u64;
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
    let mut blast_knocks = 0_u64;
    let mut left_move = 0_u64;
    let mut clear_presses = 0_u64;
    let mut clear_visits = 0_u64;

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
        falls += u64::from(visit.progress.outcome == Some(ClockDuckOutcome::Fell));
        if let Some(b) = visit.behavior {
            if let Some(stats) = b.tank {
                let sides = tank.get_or_insert_with(|| [TankTotals::default(); 2]);
                sides[usize::from(visit.case.entrance_right())].record(stats, exited);
            }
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
            blast_knocks += u64::from(b.blast_knocks);
            left_move += u64::from(b.left_move_ticks);
            if exited {
                clear_presses += u64::from(b.jump_presses);
                clear_visits += 1;
            }
        }
    }
    if active == 0 && tank.is_none() {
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
        tank,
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
        blast_knocks_per_visit: ratio(blast_knocks, total_visits),
        left_move_fraction: ratio(left_move, active),
        jumps_per_visit: ratio(presses, total_visits),
        jumps_per_clear: ratio(clear_presses, clear_visits),
    })
}

/// A genome's fitness on courses whose visits come in pairs, left door first.
fn merged<'a>(visits: impl IntoIterator<Item = &'a Visit>) -> Fitness {
    let scores: Vec<Score> = visits.into_iter().map(|visit| visit.score).collect();
    duck_recipe::merged(scores.chunks(2).map(|pair| [pair[0], pair[1]]))
}

/// Splits paired curriculum visits into primary-tier fitness (`worse`/`better`)
/// and optional earlier-tier review retention (`review`) when `active_tier` is
/// above Tier 0 and reserves review slots.
fn merged_for_tier<'a>(
    visits: impl IntoIterator<Item = &'a Visit>,
    task: CreatureTask,
    active_tier: Option<u8>,
    cases_per_generation: usize,
) -> Fitness {
    let scores: Vec<Score> = visits.into_iter().map(|visit| visit.score).collect();
    if let Some(tier) = active_tier {
        let eff_cases = creature_task::effective_curriculum_cases(task, tier, cases_per_generation);
        let primary_slots = creature_task::curriculum_primary_slots(tier, eff_cases);
        let review_slots = eff_cases.saturating_sub(primary_slots);
        if review_slots > 0 && scores.len() == eff_cases * 2 {
            let split = primary_slots * 2;
            return duck_recipe::merged_with_review(
                scores[..split].chunks(2).map(|pair| [pair[0], pair[1]]),
                scores[split..].chunks(2).map(|pair| [pair[0], pair[1]]),
            );
        }
    }
    duck_recipe::merged(scores.chunks(2).map(|pair| [pair[0], pair[1]]))
}

/// Paired visits and required clears on each side before the separate
/// graduation exam. The trainer and training display use the same counts.
#[derive(Debug, Clone, Copy)]
pub struct CurriculumThresholds {
    pub primary_slots: usize,
    pub review_slots: usize,
    pub primary_needed: u32,
    pub review_needed: u32,
}

impl CurriculumThresholds {
    pub fn new(task: CreatureTask, tier: u8, cases_per_generation: usize) -> Self {
        let cases = creature_task::effective_curriculum_cases(task, tier, cases_per_generation);
        let primary_slots = creature_task::curriculum_primary_slots(tier, cases);
        let review_slots = cases.saturating_sub(primary_slots);
        Self {
            primary_slots,
            review_slots,
            primary_needed: (primary_slots * 3).div_ceil(4) as u32,
            review_needed: review_slots.div_ceil(2) as u32,
        }
    }

    pub fn primary_met(self, fitness: &Fitness) -> bool {
        fitness.worse.exits >= self.primary_needed
    }

    pub fn review_met(self, fitness: &Fitness) -> bool {
        self.review_slots == 0
            || fitness
                .review
                .is_some_and(|review| review.worse.exits >= self.review_needed)
    }

    /// Selection and validation ordering matching these graduation thresholds.
    pub fn fitness_order(self) -> FitnessOrder {
        if self.review_slots == 0 {
            FitnessOrder::plain()
        } else {
            FitnessOrder::curriculum(self.primary_needed, self.review_needed)
        }
    }
}

fn fitness_order(
    task: CreatureTask,
    active_tier: Option<u8>,
    cases_per_generation: usize,
) -> FitnessOrder {
    active_tier.map_or_else(FitnessOrder::plain, |tier| {
        CurriculumThresholds::new(task, tier, cases_per_generation).fitness_order()
    })
}

/// True when `fitness` meets both the active primary-tier exit threshold
/// (>= 75% worse-door primary exits) and earlier-tier review retention
/// (>= 50% worse-door review exits when review slots are present).
fn meets_curriculum_grad_threshold(
    fitness: Fitness,
    task: CreatureTask,
    tier: u8,
    cases_per_generation: usize,
) -> bool {
    let thresholds = CurriculumThresholds::new(task, tier, cases_per_generation);
    thresholds.primary_met(&fitness) && thresholds.review_met(&fitness)
}

/// Enforces per-category skill coverage during `NesSmbGym` graduation exams so
/// an aggregate 75% score cannot graduate while failing any sprint-basic room
/// (T0: narrow pit, wide sprint pit, pipe, tall `h=5` pipe), precision room
/// (T1: low-ceiling pit, switchback, Zig-Zag, Dual-Wing), or combo variant
/// (T3: underground `$1F` pipe, staircases, islands + lift, tight combos, overhang).
/// Requires at least one full paired clear (both mirrored sides/phases `Exited`)
/// in every obstacle category present in the exam; returns `true` for other tasks.
pub(crate) fn graduation_exam_categories_met(task: CreatureTask, visits: &[Visit]) -> bool {
    let (pairs, _) = visits.as_chunks::<2>();
    graduation_exam_pair_outcomes_met(
        task,
        pairs
            .iter()
            .map(|[a, b]| (a.case, a.progress.outcome, b.progress.outcome)),
    )
}

pub(crate) fn graduation_exam_pair_outcomes_met(
    task: CreatureTask,
    pairs: impl IntoIterator<
        Item = (
            CreatureCase,
            Option<ClockDuckOutcome>,
            Option<ClockDuckOutcome>,
        ),
    >,
) -> bool {
    if task != CreatureTask::NesSmbGym {
        return true;
    }
    let mut present = 0_u32;
    let mut cleared = 0_u32;
    for (case, out_a, out_b) in pairs {
        if let Some(cat) = creature_task::smb_gym_exam_category(case) {
            let bit = 1_u32 << u32::from(cat);
            present |= bit;
            if out_a == Some(ClockDuckOutcome::Exited) && out_b == Some(ClockDuckOutcome::Exited) {
                cleared |= bit;
            }
        }
    }
    (present & !cleared) == 0
}

/// Index of the protected exploratory ("wild") island when running multiple
/// islands. Never overwritten by champion pins or stagnant migrations.
const fn wild_island(num_islands: usize) -> Option<usize> {
    if num_islands >= 2 {
        Some(num_islands - 1)
    } else {
        None
    }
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
    pending: Option<store::Edit>,
    pool: EpisodePool,
    /// Immutable verified SMB cartridge pinned for this run so background
    /// catalog scans or other runs can never swap the ROM out from under it.
    smb_rom: Option<Arc<engine_nes::CartridgeImage>>,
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
        mut config: TrainerConfig,
        dir: PathBuf,
        mut seeds: Vec<C3Genome>,
    ) -> Result<Self, String> {
        config.validate()?;
        let smb_rom = match config.task {
            CreatureTask::NesSmb => {
                let image = crate::nes_training::smb::resolve_rom_for_run(
                    config.rom_path.as_deref(),
                    None,
                    config.rom_identity.as_deref(),
                )?;
                if config.rom_identity.is_none() {
                    config.rom_identity = Some(crate::nes_training::smb::format_rom_identity(
                        image.identity(),
                    ));
                }
                Some(image)
            }
            CreatureTask::NesSmbGym => {
                let image = crate::nes_training::smb::resolve_gym_rom_for_run(
                    config.rom_path.as_deref(),
                    None,
                    config.rom_identity.as_deref(),
                )?;
                if config.rom_identity.is_none() {
                    config.rom_identity = Some(crate::nes_training::smb::format_rom_identity(
                        image.identity(),
                    ));
                }
                Some(image)
            }
            CreatureTask::NesContra => {
                let image = crate::nes_training::contra::resolve_rom_for_run(
                    config.rom_path.as_deref(),
                    None,
                    config.rom_identity.as_deref(),
                )?;
                if config.rom_identity.is_none() {
                    config.rom_identity = Some(crate::nes_training::contra::format_rom_identity(
                        image.identity(),
                    ));
                }
                Some(image)
            }
            CreatureTask::NesSmb2 => {
                let image = crate::nes_training::smb2::resolve_rom_for_run(
                    config.rom_path.as_deref(),
                    None,
                    config.rom_identity.as_deref(),
                )?;
                if config.rom_identity.is_none() {
                    config.rom_identity = Some(crate::nes_training::smb2::format_rom_identity(
                        image.identity(),
                    ));
                }
                Some(image)
            }
            CreatureTask::NesBubbleBobble => {
                let image = crate::nes_training::bubble_bobble::resolve_rom_for_run(
                    config.rom_path.as_deref(),
                    None,
                    config.rom_identity.as_deref(),
                )?;
                if config.rom_identity.is_none() {
                    config.rom_identity = Some(
                        crate::nes_training::bubble_bobble::format_rom_identity(image.identity()),
                    );
                }
                Some(image)
            }
            CreatureTask::NesSmb3 => {
                let image = crate::nes_training::smb3::resolve_rom_for_run(
                    config.rom_path.as_deref(),
                    None,
                    config.rom_identity.as_deref(),
                )?;
                if config.rom_identity.is_none() {
                    config.rom_identity = Some(crate::nes_training::smb3::format_rom_identity(
                        image.identity(),
                    ));
                }
                Some(image)
            }
            CreatureTask::NesLifeForce => {
                let image = crate::nes_training::life_force::resolve_rom_for_run(
                    config.rom_path.as_deref(),
                    None,
                    config.rom_identity.as_deref(),
                )?;
                if config.rom_identity.is_none() {
                    config.rom_identity = Some(
                        crate::nes_training::life_force::format_rom_identity(image.identity()),
                    );
                }
                Some(image)
            }
            _ => None,
        };
        if seeds.len() > config.population {
            return Err("More starting genomes than population slots".into());
        }
        let body = config.task.body_profile();
        for (slot, seed) in seeds.iter().enumerate() {
            seed.binding().bind(&body).map_err(|err| {
                format!(
                    "Seed genome #{slot} ('{}') is incompatible with task '{}': {err}",
                    seed.id(),
                    config.task.slug(),
                )
            })?;
        }
        let owner = store::lock_run(&dir)?;
        if dir.join(store::MANIFEST).exists() {
            return Err("Run already exists; resume it or choose a new directory".into());
        }
        let pool = EpisodePool::new(config.worker_config()).map_err(reason)?;
        store::prepare(&dir)?;
        let binding = creature_task::binding_for_task(config.task);
        seeds.extend(
            (seeds.len()..config.population)
                .map(|slot| C3Genome::random_for_binding(config.seed, slot, binding.clone())),
        );
        let population: Vec<_> = seeds.into_iter().map(Arc::new).collect();
        let state = store::Checkpoint::new(config, &population)?;
        store::save_population(&dir, &population)?;
        state.save(&dir)?;
        Ok(Self {
            dir,
            state,
            nes: selection::NesState::default(),
            pending: None,
            pool,
            smb_rom,
            population,
            latest: None,
            _owner: owner,
        })
    }

    pub fn resume(dir: PathBuf) -> Result<Self, String> {
        Self::resume_with_rom(dir, None)
    }

    pub fn resume_with_rom(dir: PathBuf, rom_override: Option<PathBuf>) -> Result<Self, String> {
        let owner = store::lock_run(&dir)?;
        let state = store::Checkpoint::load(&dir)?;
        if state.runtime != store::compatibility_stamp(state.config.task) {
            return Err(
                "Saved run belongs to an incompatible training contract or format version".into(),
            );
        }
        let smb_rom = match state.config.task {
            CreatureTask::NesSmb => {
                let image = crate::nes_training::smb::resolve_rom_for_run(
                    rom_override.as_deref(),
                    state.config.rom_path.as_deref(),
                    state.config.rom_identity.as_deref(),
                )?;
                Some(image)
            }
            CreatureTask::NesSmbGym => {
                let image = crate::nes_training::smb::resolve_gym_rom_for_run(
                    rom_override.as_deref(),
                    state.config.rom_path.as_deref(),
                    state.config.rom_identity.as_deref(),
                )?;
                Some(image)
            }
            CreatureTask::NesContra => {
                let image = crate::nes_training::contra::resolve_rom_for_run(
                    rom_override.as_deref(),
                    state.config.rom_path.as_deref(),
                    state.config.rom_identity.as_deref(),
                )?;
                Some(image)
            }
            CreatureTask::NesSmb2 => {
                let image = crate::nes_training::smb2::resolve_rom_for_run(
                    rom_override.as_deref(),
                    state.config.rom_path.as_deref(),
                    state.config.rom_identity.as_deref(),
                )?;
                Some(image)
            }
            CreatureTask::NesBubbleBobble => {
                let image = crate::nes_training::bubble_bobble::resolve_rom_for_run(
                    rom_override.as_deref(),
                    state.config.rom_path.as_deref(),
                    state.config.rom_identity.as_deref(),
                )?;
                Some(image)
            }
            CreatureTask::NesSmb3 => {
                let image = crate::nes_training::smb3::resolve_rom_for_run(
                    rom_override.as_deref(),
                    state.config.rom_path.as_deref(),
                    state.config.rom_identity.as_deref(),
                )?;
                Some(image)
            }
            CreatureTask::NesLifeForce => {
                let image = crate::nes_training::life_force::resolve_rom_for_run(
                    rom_override.as_deref(),
                    state.config.rom_path.as_deref(),
                    state.config.rom_identity.as_deref(),
                )?;
                Some(image)
            }
            _ => None,
        };
        let population = state
            .population
            .iter()
            .map(|id| store::load_genome(&dir, id).map(Arc::new))
            .collect::<Result<Vec<_>, _>>()?;
        let expected_dim = population
            .first()
            .map_or(0, |genome| genome.parameter_count());
        let nes = state.load_nes(&dir, expected_dim)?;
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
            pending,
            pool,
            smb_rom,
            population,
            latest,
            _owner: owner,
        })
    }

    /// Training rolls forward across incompatible contracts or checkpoint
    /// formats: a run written under another contract/format version is deleted
    /// with its genomes rather than migrated. Runs matching the current
    /// contract/format survive daemon/UI/CLI rebuilds. A run that another
    /// process holds stays. Returns whether `dir` was deleted.
    pub fn delete_if_stale(dir: &Path) -> Result<bool, String> {
        Self::delete_if_stale_with_reason(dir).map(|reason| reason.is_some())
    }

    /// Same as [`Self::delete_if_stale`], returning the diagnostic reason when
    /// `dir` was deleted so callers can log roll-forward removals.
    pub fn delete_if_stale_with_reason(dir: &Path) -> Result<Option<String>, String> {
        let _owner = store::lock_run(dir)?;
        let Some(why) = store::incompatibility_reason(dir) else {
            return Ok(None);
        };
        fs::remove_dir_all(dir).map_err(reason)?;
        Ok(Some(why))
    }

    /// Deterministic compatibility stamp for `task` (derived from the task's
    /// contract and checkpoint format version, independent of daemon binary hash).
    pub fn compatibility_stamp(task: CreatureTask) -> String {
        store::compatibility_stamp(task)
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

    /// The run's latest champion.
    pub fn read_champion(dir: &Path) -> Result<C3Genome, String> {
        let state = store::Checkpoint::load(dir)?;
        let latest = state.latest(dir)?.ok_or("No generation has finished")?;
        Self::read_genome(dir, &latest.champion.genome)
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
        self.score_generation(false, None, |_, _, _| {}, None)?
            .ok_or_else(|| "Generation aborted unexpectedly".into())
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
        self.score_generation(
            false,
            None,
            |n, config, _| on_start(n, config),
            Some(&on_sample),
        )?
        .ok_or_else(|| "Generation aborted unexpectedly".into())
    }

    /// Opens a fresh, bounded live feed before dispatching this generation's visits.
    pub fn run_generation_live(
        &mut self,
        on_start: impl FnOnce(u32, &TrainerConfig, LatestVisit),
    ) -> Result<Generation, String> {
        self.score_generation(true, None, on_start, None)?
            .ok_or_else(|| "Generation aborted unexpectedly".into())
    }

    /// Like [`Self::run_generation_live`], but aborts cleanly between worker
    /// episodes if `cancel` becomes `true`, returning `Ok(None)` without
    /// modifying checkpoint state on disk.
    pub fn run_generation_live_cancellable(
        &mut self,
        cancel: &AtomicBool,
        on_start: impl FnOnce(u32, &TrainerConfig, LatestVisit),
    ) -> Result<Option<Generation>, String> {
        self.score_generation(true, Some(cancel), on_start, None)
    }

    fn score_generation(
        &mut self,
        live: bool,
        cancel: Option<&AtomicBool>,
        on_start: impl FnOnce(u32, &TrainerConfig, LatestVisit),
        on_sample: Option<&(dyn Fn(&Replay) + Sync)>,
    ) -> Result<Option<Generation>, String> {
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
        let eval_changed = self.latest.is_some()
            && (config.cases_per_generation != prev_effective.cases_per_generation
                || config.auto_curriculum != prev_effective.auto_curriculum
                || active_tier != self.state.curriculum_tier
                || config.case_mix != prev_effective.case_mix);
        let islands_changed = self.latest.is_some() && {
            let parent_count = self.population.len();
            let prev_n = prev_effective
                .effective_islands()
                .min((parent_count / 2).max(1));
            let next_n = config.effective_islands().min((parent_count / 2).max(1));
            prev_n != next_n || (!self.nes.islands.is_empty() && self.nes.islands.len() != next_n)
        };
        let reset_nes_before_breed = eval_changed || islands_changed || !config.adaptive_mutation;
        let empty_nes = selection::NesState::default();
        let breed_nes = if reset_nes_before_breed {
            &empty_nes
        } else {
            &self.nes
        };
        let plan = self.breed(&config, generation, breed_nes)?;
        let population = plan.population;
        let first_child = plan.first_child;
        let mutation = plan.effective_mutation;
        // Each course's two visits sit next to each other, left door first.
        let cases: Vec<CreatureCase> = if let Some(tier) = active_tier {
            creature_task::curriculum_training_cases(
                config.task,
                config.seed,
                u64::from(generation),
                tier,
                config.cases_per_generation,
            )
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
        let tank_league = self.build_tank_league(&config, &cases, &population, &plan.parent_ranges);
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
        let smb_rom = self.smb_rom.clone();
        let use_sketch = config.smb_sim == SmbSimBackend::Sketch
            && config.task == CreatureTask::NesSmbGym
            && cases.iter().any(|c| {
                matches!(
                    c,
                    CreatureCase::NesSmbGym(g)
                        if matches!(
                            g.pattern,
                            NesSmbGymCoursePattern::GymBasics
                                | NesSmbGymCoursePattern::GymRooms
                                | NesSmbGymCoursePattern::GymCombos
                        )
                )
            });
        // Rate-limits opportunistic real-NES live previews during Sketch
        // population scoring so attached viewers keep receiving authentic
        // replays without stalling Sketch workers.
        let live_preview_gate: Mutex<Option<Instant>> = Mutex::new(None);
        let live_preview_interval = std::time::Duration::from_millis(750);
        let Some(raw_results) = self.pool.map_with_start_cancellable(
            &tasks,
            cancel,
            || on_start(generation, &config, latest.clone()),
            |&(slot, case)| {
                let cand_island = if slot < first_child {
                    selection::island_of(&plan.parent_ranges, slot)
                } else {
                    plan.children[slot - first_child].island
                };
                let visit = if use_sketch {
                    duck_recipe::run_model_with_rom_and_smb_sim(
                        cases[case],
                        &population[slot],
                        false,
                        smb_rom.clone(),
                        true,
                    )
                    .map_err(reason)?
                } else if let Some(opponent) = tank_league
                    .as_ref()
                    .and_then(|league| league.opponent_for(cand_island, case, generation))
                {
                    match config.task {
                        CreatureTask::ClockTank => duck_recipe::run_model_against_tank(
                            cases[case],
                            &population[slot],
                            opponent,
                            true,
                        ),
                        CreatureTask::SpacewarsShip => duck_recipe::run_model_against_ship(
                            cases[case],
                            &population[slot],
                            opponent,
                            true,
                        ),
                        _ => duck_recipe::run_model_with_rom(
                            cases[case],
                            &population[slot],
                            true,
                            smb_rom.clone(),
                        ),
                    }
                    .map_err(reason)?
                } else {
                    duck_recipe::run_model_with_rom(
                        cases[case],
                        &population[slot],
                        true,
                        smb_rom.clone(),
                    )
                    .map_err(reason)?
                };
                let replay = Arc::new(Replay {
                    generation,
                    genome_id: population[slot].id().into(),
                    live_genome: (!use_sketch && live).then(|| population[slot].clone()),
                    visit,
                });
                let flat_index = slot * cases.len() + case;
                if use_sketch {
                    // Always record the true completion identity so
                    // `last_finished` recaptures the exact final visit on real
                    // NES after the batch ends.
                    latest.0.lock().unwrap().index = flat_index;
                    if live
                        && let Ok(mut gate) = live_preview_gate.try_lock()
                        && gate.is_none_or(|t| t.elapsed() >= live_preview_interval)
                        && latest.0.lock().unwrap().pending.is_none()
                    {
                        let preview_visit = duck_recipe::run_model_with_rom(
                            cases[case],
                            &population[slot],
                            true,
                            smb_rom.clone(),
                        )
                        .map_err(reason)?;
                        let preview_replay = Arc::new(Replay {
                            generation,
                            genome_id: population[slot].id().into(),
                            live_genome: Some(population[slot].clone()),
                            visit: preview_visit,
                        });
                        latest.0.lock().unwrap().pending = Some(preview_replay);
                        *gate = Some(Instant::now());
                    }
                } else {
                    // Publish and select the archival replay at the same completion point.
                    *latest.0.lock().unwrap() = Completion {
                        index: flat_index,
                        pending: live.then(|| replay.clone()),
                    };
                    if slot == sample_slot
                        && case == 0
                        && let Some(on_sample) = on_sample
                    {
                        store::save_genome(&self.dir, &population[slot])?;
                        on_sample(&replay);
                    }
                }
                Ok::<_, String>(replay)
            },
        ) else {
            return Ok(None);
        };
        let results = raw_results.into_iter().collect::<Result<Vec<_>, _>>()?;
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            return Ok(None);
        }
        let mut fitness: Vec<Fitness> = results
            .chunks(cases.len())
            .map(|visits| {
                merged_for_tier(
                    visits.iter().map(|replay| &replay.visit),
                    config.task,
                    active_tier,
                    config.cases_per_generation,
                )
            })
            .collect();
        let active_order = fitness_order(config.task, active_tier, config.cases_per_generation);
        let ranked = selection::rank(&fitness, first_child, active_order);
        let mut checked = 0usize;

        // When population scoring used `Sketch`, re-evaluate a per-island
        // shortlist on the authentic real NES emulator on the exact same
        // generation `cases` before `robust_check`, and recapture authentic
        // real-NES traces for `current` (`sample_slot`, case 0) and the actual
        // final completion (`last_finished`, `latest`).
        let (leader, leader_replays_owned, sketch_current, sketch_last_finished) = if use_sketch {
            let slot_island = |slot: usize| {
                if slot < first_child {
                    selection::island_of(&plan.parent_ranges, slot)
                } else {
                    plan.children[slot - first_child].island
                }
            };
            let mut shortlist: Vec<usize> = Vec::new();
            shortlist.push(ranked[0]);
            for island_idx in 0..plan.parent_ranges.len() {
                if let Some(&slot) = ranked.iter().find(|&&slot| slot_island(slot) == island_idx)
                    && !shortlist.contains(&slot)
                {
                    shortlist.push(slot);
                }
            }
            let min_shortlist = 4.min(ranked.len());
            for &slot in &ranked {
                if shortlist.len() >= min_shortlist {
                    break;
                }
                if !shortlist.contains(&slot) {
                    shortlist.push(slot);
                }
            }
            let mut nes_tasks: Vec<(usize, usize)> = shortlist
                .iter()
                .flat_map(|&slot| (0..cases.len()).map(move |case| (slot, case)))
                .collect();
            let sample_task_idx =
                if let Some(pos) = nes_tasks.iter().position(|&t| t == (sample_slot, 0)) {
                    pos
                } else {
                    let pos = nes_tasks.len();
                    nes_tasks.push((sample_slot, 0));
                    pos
                };
            let last_index = latest.0.lock().unwrap().index;
            let last_pair = (last_index / cases.len(), last_index % cases.len());
            let last_task_idx = if let Some(pos) = nes_tasks.iter().position(|&t| t == last_pair) {
                pos
            } else {
                let pos = nes_tasks.len();
                nes_tasks.push(last_pair);
                pos
            };
            let Some(nes_raw) = self.pool.map_with_start_cancellable(
                &nes_tasks,
                cancel,
                || {},
                |&(slot, case)| {
                    let visit = duck_recipe::run_model_with_rom(
                        cases[case],
                        &population[slot],
                        true,
                        smb_rom.clone(),
                    )
                    .map_err(reason)?;
                    Ok::<_, String>(Arc::new(Replay {
                        generation,
                        genome_id: population[slot].id().into(),
                        live_genome: live.then(|| population[slot].clone()),
                        visit,
                    }))
                },
            ) else {
                return Ok(None);
            };
            let nes_replays = nes_raw.into_iter().collect::<Result<Vec<_>, _>>()?;
            if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                return Ok(None);
            }
            checked += nes_replays.len();
            for (idx, &slot) in shortlist.iter().enumerate() {
                let slice = &nes_replays[idx * cases.len()..][..cases.len()];
                fitness[slot] = merged_for_tier(
                    slice.iter().map(|replay| &replay.visit),
                    config.task,
                    active_tier,
                    config.cases_per_generation,
                );
            }
            let nes_leader =
                selection::rank_subset(&shortlist, &fitness, first_child, active_order)[0];
            let leader_pos = shortlist
                .iter()
                .position(|&s| s == nes_leader)
                .expect("shortlist winner present in shortlist");
            let leader_slice = nes_replays[leader_pos * cases.len()..][..cases.len()].to_vec();
            let sample_replay = nes_replays[sample_task_idx].as_ref().clone();
            if let Some(on_sample) = on_sample {
                store::save_genome(&self.dir, &population[sample_slot])?;
                on_sample(&sample_replay);
            }
            let last_replay = nes_replays[last_task_idx].as_ref().clone();
            *latest.0.lock().unwrap() = Completion {
                index: last_index,
                pending: live.then(|| Arc::new(last_replay.clone())),
            };
            (
                nes_leader,
                Some(leader_slice),
                Some(sample_replay),
                Some(last_replay),
            )
        } else {
            (ranked[0], None, None, None)
        };
        let (leader_island, leader_arm) = if leader < first_child {
            (selection::island_of(&plan.parent_ranges, leader), None)
        } else {
            let meta = &plan.children[leader - first_child];
            (meta.island, Some(meta.arm))
        };
        let mut phase = self.state.phase.clone();
        let mut effective_override = self.state.champion_override;
        let mut rebaselined_best = None;
        if eval_changed && let Some(last) = self.latest.as_ref() {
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
        phase.update(robust.as_ref().map(|check| check.fitness), active_order);
        let leader_visits = leader_replays_owned
            .as_deref()
            .unwrap_or(&results[leader * cases.len()..][..cases.len()]);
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
        // Check automatic curriculum graduation: when any robust-checked
        // leader (even one blocked from ordinary promotion by an older draw's
        // tiebreaker) or newly re-baselined champion meets both >= 75% primary
        // exits and earlier-tier review retention, confirm >= 75% (6/8)
        // worse-door exits on a pure primary-tier exam before advancing.
        let max_tier = (config.task.tier_count() - 1) as u8;
        let exam_threshold = (GRADUATION_EXAM_CASES * 3).div_ceil(4) as u32;
        let exam_candidate = if let Some(tier) = active_tier {
            if let Some(check) = &robust
                && meets_curriculum_grad_threshold(
                    check.fitness,
                    config.task,
                    tier,
                    config.cases_per_generation,
                )
            {
                Some((
                    population[leader].clone(),
                    check.genome.clone(),
                    check.fitness,
                    generation,
                ))
            } else if eval_changed
                && meets_curriculum_grad_threshold(
                    champion.fitness,
                    config.task,
                    tier,
                    config.cases_per_generation,
                )
            {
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
            }
        } else {
            None
        };
        let mut promoted_on_graduation = false;
        let (next_tier, next_override, curriculum_graduation) = if let Some(tier) = active_tier
            && tier < max_tier
            && let Some((cand_genome, cand_id, cand_fitness, cand_gen)) = exam_candidate
        {
            let (exam_fitness, exam_categories_ok, exam_visits) =
                self.graduation_exam(&config, generation, tier, &cand_genome)?;
            checked += exam_visits;
            if exam_fitness.worse.exits >= exam_threshold && exam_categories_ok {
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
        let last_index = latest.0.lock().unwrap().index;
        let current =
            sketch_current.unwrap_or_else(|| results[sample_slot * cases.len()].as_ref().clone());
        let last_finished =
            sketch_last_finished.unwrap_or_else(|| results[last_index].as_ref().clone());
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
        let num_islands = plan.parent_ranges.len();
        let mut survived_mask = vec![false; population.len()];
        let mut island_survivors: Vec<Vec<(Arc<C3Genome>, Fitness)>> =
            Vec::with_capacity(num_islands);
        for island_idx in 0..num_islands {
            let mut candidates: Vec<usize> = plan.parent_ranges[island_idx].clone().collect();
            if let Some(c_range) = plan.child_ranges.get(island_idx) {
                candidates.extend((first_child + c_range.start)..(first_child + c_range.end));
            }
            let target_len = plan
                .child_ranges
                .get(island_idx)
                .map_or_else(|| plan.parent_ranges[island_idx].len(), |r| r.len());
            let kept_idx = selection::keep_subset(
                &candidates,
                &fitness,
                &population,
                first_child,
                target_len,
                active_order,
            );
            for &idx in &kept_idx {
                survived_mask[idx] = true;
            }
            island_survivors.push(
                kept_idx
                    .into_iter()
                    .map(|idx| (population[idx].clone(), fitness[idx]))
                    .collect(),
            );
        }

        // Pin the validated robust champion inside its home island so noisy
        // single-generation draws never evict the best known policy, while
        // keeping the exploratory wild island (last island when >= 2) un-pinned.
        let pin_limit = if num_islands >= 2 {
            num_islands - 1
        } else {
            num_islands
        };
        let target_champion_island =
            if robust.as_ref().is_some_and(|check| check.promoted) || promoted_on_graduation {
                leader_island.min(pin_limit - 1)
            } else {
                self.state.champion_island.min(pin_limit - 1)
            };
        let (champion_island, champion_pinned) = if let Some(isl) = island_survivors
            .iter()
            .position(|isl| isl.iter().any(|(g, _)| g.id() == champion.genome))
        {
            (isl, false)
        } else {
            let (champ_genome, champ_fitness) =
                if let Some(idx) = population.iter().position(|g| g.id() == champion.genome) {
                    (population[idx].clone(), fitness[idx])
                } else {
                    (
                        Arc::new(store::load_genome(&self.dir, &champion.genome)?),
                        champion.fitness,
                    )
                };
            if let Some(slot) = island_survivors[target_champion_island].last_mut() {
                *slot = (champ_genome, champ_fitness);
            }
            (target_champion_island, true)
        };

        // Periodic rotating ring migration shares island leaders without
        // overwriting any island's local leader, the pinned champion, or
        // the exploratory wild island while stagnating.
        let protect_wild = if phase.phase() == Phase::Normal {
            None
        } else {
            wild_island(num_islands)
        };
        let migrated = selection::migrate_ring(
            &mut island_survivors,
            generation,
            &champion.genome,
            protect_wild,
        );

        let mut survivors = Vec::with_capacity(config.population);
        let mut survivor_fitness = Vec::with_capacity(config.population);
        for island in island_survivors {
            for (genome, fit) in island {
                survivors.push(genome);
                survivor_fitness.push(fit);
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
            if active_order.gt(&fitness[slot], &fitness[meta.parent_slot]) {
                entry.beat_parent += 1;
                total_beat_parent += 1;
            }
            if survived_mask[slot] {
                entry.survived += 1;
                total_survived += 1;
            }
        }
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
        if eval_changed || curriculum_graduation.is_some() {
            next_portfolio.reset();
        }
        if curriculum_graduation.is_some() || !config.adaptive_mutation {
            next_nes.reset();
        } else if !plan.children.is_empty() {
            if !eval_changed {
                next_portfolio.observe(&arm_stats, leader_arm);
            }
            if next_nes.islands.len() > num_islands {
                next_nes.islands.truncate(num_islands);
            }
            for island_idx in 0..num_islands {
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
                let grad = selection::rank_nes_gradient(&pairs, active_order);
                next_nes.update_island(island_idx, grad);
            }
        }

        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            return Ok(None);
        }

        // The kept genomes, and the children that the record replays.
        let last_finished_slot = last_index / cases.len();
        let replayed = [sample_slot, last_finished_slot, leader].map(|i| population[i].clone());
        store::save_population(&self.dir, &[survivors.as_slice(), &replayed].concat())?;
        let behavior = summarize_generation_behavior(results.iter().map(|r| &r.visit));
        let elapsed_seconds = start.elapsed().as_secs_f64();
        let door_exit_visits = if let Some(tier) = active_tier {
            let primary_slots = creature_task::curriculum_primary_slots_for_task(
                config.task,
                tier,
                config.cases_per_generation,
            );
            let split = (primary_slots * 2).min(leader_visits.len());
            &leader_visits[..split]
        } else {
            leader_visits
        };
        let record = Generation {
            report: GenerationSummary {
                run_id: self.state.run_id.clone(),
                generation,
                config: config.clone(),
                best_terms: fitness[leader].worse.terms(),
                door_exits: exits_by_entrance(door_exit_visits.iter().map(|r| &r.visit)),
                robust,
                champion,
                mutation,
                phase: phase.phase(),
                mean_terms,
                spread_terms,
                elapsed_seconds,
                episodes_per_second: (tasks.len() + checked) as f64 / elapsed_seconds,
                curriculum_tier: active_tier,
                curriculum_graduation,
                behavior,
                mutation_stats,
            },
            current,
            best,
            last_finished,
        };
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
        )?;
        self.population = survivors;
        self.state = next;
        self.nes = next_nes;
        self.latest = Some(record.clone());
        self.pending = self.state.edit(&self.dir)?;
        self.state.prune(&self.dir)?;
        Ok(Some(record))
    }

    /// Builds a frozen per-generation sparring league for T5 `TankDuel`
    /// head-to-head self-play (cross-island leaders + evenly sampled
    /// Hall-of-Fame archived champions), keeping the last `TankDuel` slot as a
    /// stationary CPU anchor so fitness never cycles passively.
    fn build_tank_league(
        &self,
        config: &TrainerConfig,
        cases: &[CreatureCase],
        population: &[Arc<C3Genome>],
        parent_ranges: &[std::ops::Range<usize>],
    ) -> Option<TankLeague> {
        let duel_pattern = match config.task {
            CreatureTask::ClockTank => CoursePattern::ClockTank(ClockTankCoursePattern::TankDuel),
            CreatureTask::SpacewarsShip => {
                CoursePattern::SpacewarsShip(SpacewarsShipCoursePattern::ShipDogfight)
            }
            _ => return None,
        };
        let pair_count = cases.len() / 2;
        let duel_pairs: Vec<usize> = (0..pair_count)
            .filter(|&pair| cases[pair * 2].pattern() == duel_pattern)
            .collect();
        if duel_pairs.len() < 2 {
            return None;
        }
        // Reserve the final TankDuel pair as a stationary CPU anchor.
        let mut duel_slot_rank = vec![None; pair_count];
        for (rank, &pair) in duel_pairs[..duel_pairs.len() - 1].iter().enumerate() {
            duel_slot_rank[pair] = Some(rank);
        }
        let island_leaders: Vec<Arc<C3Genome>> = parent_ranges
            .iter()
            .filter_map(|range| population.get(range.start).cloned())
            .collect();
        let mut hof_ids: Vec<String> = Vec::new();
        for entry in self.state.archive() {
            if !hof_ids.contains(&entry.genome) {
                hof_ids.push(entry.genome.clone());
            }
        }
        // Sample up to 6 evenly spaced archived champions (always keeping newest).
        const MAX_HOF: usize = 6;
        let sampled_ids: Vec<&String> = if hof_ids.len() <= MAX_HOF {
            hof_ids.iter().collect()
        } else {
            let last = hof_ids.len() - 1;
            (0..MAX_HOF)
                .map(|i| &hof_ids[(i * last) / (MAX_HOF - 1)])
                .collect()
        };
        let hall_of_fame: Vec<Arc<C3Genome>> = sampled_ids
            .into_iter()
            .filter_map(|id| store::load_genome(&self.dir, id).ok().map(Arc::new))
            .collect();
        if island_leaders.len() < 2 && hall_of_fame.is_empty() {
            return None;
        }
        Some(TankLeague {
            duel_slot_rank,
            island_leaders,
            hall_of_fame,
        })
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
        // When a distinct leader meets both primary and review graduation
        // thresholds on a non-final tier, let it run a robust check and exam
        // even if a lucky tiebreaker (or an older review-failing benchmark)
        // would otherwise tie or block ordinary promotion.
        let max_tier = (config.task.tier_count() - 1) as u8;
        let grad_retry_eligible = active_tier.is_some_and(|t| {
            t < max_tier
                && benchmark.is_some()
                && meets_curriculum_grad_threshold(
                    fitness,
                    config.task,
                    t,
                    config.cases_per_generation,
                )
        });
        let order = fitness_order(config.task, active_tier, config.cases_per_generation);
        if benchmark.is_some_and(|best| order.le(&fitness, &best)) && !grad_retry_eligible {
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
                    creature_task::curriculum_robust_cases(
                        config.task,
                        config.seed,
                        u64::from(generation),
                        sample,
                        tier,
                        config.cases_per_generation,
                    )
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
        let smb_rom = self.smb_rom.clone();
        let visits = self
            .pool
            .map(&cases, |&case| {
                duck_recipe::run_model_with_rom(case, leader, false, smb_rom.clone())
                    .map_err(reason)
            })
            .into_iter()
            .collect::<Result<Vec<_>, _>>()?;
        let samples: Vec<Fitness> = visits
            .chunks(cases.len() / ROBUST_SAMPLES)
            .map(|chunk| {
                merged_for_tier(chunk, config.task, active_tier, config.cases_per_generation)
            })
            .collect();
        let median = selection::median(&samples, order);
        let tank = if config.task == CreatureTask::ClockTank {
            samples
                .iter()
                .zip(visits.chunks(cases.len() / ROBUST_SAMPLES))
                .find(|(score, _)| **score == median)
                .and_then(|(_, sample)| summarize_generation_behavior(sample)?.tank)
        } else {
            None
        };
        let promoted = benchmark.is_none_or(|best| order.gt(&median, &best));
        Ok((
            Some(RobustCheck {
                tank,
                genome: leader.id().into(),
                samples,
                fitness: median,
                promoted,
            }),
            visits.len(),
        ))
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
                    creature_task::curriculum_robust_cases(
                        config.task,
                        config.seed,
                        u64::from(generation),
                        sample,
                        tier,
                        config.cases_per_generation,
                    )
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
        let smb_rom = self.smb_rom.clone();
        let visits = self
            .pool
            .map(&cases, |&case| {
                duck_recipe::run_model_with_rom(case, champion, false, smb_rom.clone())
                    .map_err(reason)
            })
            .into_iter()
            .collect::<Result<Vec<_>, _>>()?;
        let samples: Vec<Fitness> = visits
            .chunks(cases.len() / ROBUST_SAMPLES)
            .map(|chunk| {
                merged_for_tier(chunk, config.task, target_tier, config.cases_per_generation)
            })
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
            duck_recipe::run_model_with_rom(best_case, champion, true, smb_rom).map_err(reason)?;
        let replay = Replay {
            generation: champion_generation,
            genome_id: champion.id().into(),
            live_genome: live.then(|| champion.clone()),
            visit: recorded,
        };
        let target_order = fitness_order(config.task, target_tier, config.cases_per_generation);
        Ok((
            selection::median(&samples, target_order),
            replay,
            visits.len() + 1,
        ))
    }

    /// Scores `champion` on `GRADUATION_EXAM_CASES` pure primary-tier pairs
    /// (zero easier review courses) before advancing `curriculum_tier`.
    /// For `NesSmbGym`, also enforces at least one full paired clear (both
    /// sides/phases exited) in every major obstacle category present in the exam.
    fn graduation_exam(
        &self,
        config: &TrainerConfig,
        generation: u32,
        tier: u8,
        champion: &Arc<C3Genome>,
    ) -> Result<(Fitness, bool, usize), String> {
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
        let smb_rom = self.smb_rom.clone();
        let visits = self
            .pool
            .map(&cases, |&case| {
                duck_recipe::run_model_with_rom(case, champion, false, smb_rom.clone())
                    .map_err(reason)
            })
            .into_iter()
            .collect::<Result<Vec<_>, _>>()?;
        let categories_ok = graduation_exam_categories_met(config.task, &visits);
        Ok((merged(&visits), categories_ok, visits.len()))
    }

    /// The genomes a generation scores: the kept ones laid out by island, then
    /// as many children as `config.population`, each bred inside its own island
    /// from a tournament winner and mutated according to the active arm.
    fn breed(
        &self,
        config: &TrainerConfig,
        generation: u32,
        nes_state: &selection::NesState,
    ) -> Result<BreedPlan, String> {
        let baseline = config.mutation();
        if self.completed() == 0 {
            let mut result = self
                .population
                .iter()
                .take(config.population)
                .cloned()
                .collect::<Vec<_>>();
            let binding = creature_task::binding_for_task(config.task);
            result.extend((result.len()..config.population).map(|i| {
                Arc::new(C3Genome::random_for_binding(
                    config.seed,
                    i,
                    binding.clone(),
                ))
            }));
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
        let prev_order = self.latest.as_ref().map_or_else(
            || {
                fitness_order(
                    self.state.config.task,
                    self.state.curriculum_tier,
                    self.state.config.cases_per_generation,
                )
            },
            |last| {
                fitness_order(
                    last.config.task,
                    last.curriculum_tier,
                    last.config.cases_per_generation,
                )
            },
        );
        let mut result = self.population.clone();
        let mut children = Vec::with_capacity(child_count);
        let mut nes_pairs = Vec::new();
        for (island_idx, (p_range, c_range)) in parent_ranges.iter().zip(&child_ranges).enumerate()
        {
            let p_fit = &self.state.fitness[p_range.clone()];
            let leader_slot = p_range
                .clone()
                .max_by(|&a, &b| {
                    prev_order
                        .cmp(&self.state.fitness[a], &self.state.fitness[b])
                        .then(b.cmp(&a))
                })
                .unwrap_or(p_range.start);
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
                        nes_bred.push((slot, Arc::clone(&self.population[leader_slot])));
                    }
                } else {
                    let base_leader = if apply_decay {
                        self.population[leader_slot].with_soft_weight_decay()
                    } else {
                        (*self.population[leader_slot]).clone()
                    };
                    let isl_state = nes_state.island(island_idx);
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
            let is_wild_stuck = config.adaptive_mutation
                && phase_now == Phase::Stuck
                && wild_island(num_islands) == Some(island_idx);
            for child_idx in c_range.clone() {
                let mut arm = arm_plan[child_idx];
                if is_wild_stuck && matches!(arm, MutationArm::Fine | MutationArm::Micro) {
                    const WILD_ESCAPE_ARMS: [MutationArm; 4] = [
                        MutationArm::Explore,
                        MutationArm::Layer,
                        MutationArm::Unit,
                        MutationArm::Head,
                    ];
                    arm = WILD_ESCAPE_ARMS
                        [(generation as usize + child_idx) % WILD_ESCAPE_ARMS.len()];
                }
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
                let local_parent =
                    selection::tournament(p_fit, config.tournament, &mut draws, prev_order);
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
                let parent_genome = if apply_decay && arm != MutationArm::Micro {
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
            effective_mutation,
            arm_shares,
        })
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
    effective_mutation: Mutation,
    arm_shares: [f64; MutationArm::COUNT],
}

/// Frozen per-generation opponent pool for T5 `TankDuel` neural-vs-neural
/// self-play. Within each island, every candidate fights the exact same frozen
/// opponents from both mirrored hills, while the final `TankDuel` slot stays a
/// stationary CPU anchor.
struct TankLeague {
    duel_slot_rank: Vec<Option<usize>>,
    island_leaders: Vec<Arc<C3Genome>>,
    hall_of_fame: Vec<Arc<C3Genome>>,
}

impl TankLeague {
    fn opponent_for(
        &self,
        cand_island: usize,
        case_index: usize,
        generation: u32,
    ) -> Option<&Arc<C3Genome>> {
        let rank = self.duel_slot_rank.get(case_index / 2).copied().flatten()?;
        let gen_idx = generation as usize;
        if rank == 0 {
            if self.island_leaders.len() >= 2 {
                let n = self.island_leaders.len();
                let offset = 1 + (gen_idx % (n - 1));
                return Some(&self.island_leaders[(cand_island + offset) % n]);
            }
            if !self.hall_of_fame.is_empty() {
                return Some(&self.hall_of_fame[gen_idx % self.hall_of_fame.len()]);
            }
            return None;
        }
        if !self.hall_of_fame.is_empty() {
            return Some(&self.hall_of_fame[(gen_idx + rank - 1) % self.hall_of_fame.len()]);
        }
        if self.island_leaders.len() >= 3 {
            let n = self.island_leaders.len();
            let offset = 1 + ((gen_idx + rank) % (n - 1));
            return Some(&self.island_leaders[(cand_island + offset) % n]);
        }
        if self.island_leaders.len() == 2 {
            return Some(&self.island_leaders[1 - cand_island.min(1)]);
        }
        None
    }
}
