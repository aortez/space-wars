//! Offline behavioral, sensory-pathway, weight-drift, and population-diversity
//! analysis for Clock duck C3 training runs.
//!
//! Every rollout uses the exact `DuckEpisode` physics and `duck_recipe` scoring
//! contract without modifying gameplay or acquiring training run locks.

use crate::{
    creature_task::{
        self, CreatureAction, CreatureCase, CreatureEpisode, CreatureTickSample, EpisodeDriver,
    },
    duck_recipe::{self, DuckControls, Fitness, Reference, Score, Visit},
    evolution::EvolutionError,
    trainer::{Champion, Phase, PopulationMember, RunSnapshot, Trainer},
    training_workers::EpisodePool,
};
use engine_common::{ClockDuckCoursePattern, ClockDuckOutcome, CoursePattern, CreatureTask};
use serde::{Deserialize, Serialize};
use spacewars_ai::{
    c3::{
        C3Genome, C3Lesion, C3State, CREATURE_OBJECT_WIDTH, CreatureObservation, DECISION_TICKS,
        RECURRENT_UNITS,
    },
    evolution_draws::EvolutionDraws,
};
use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub const ANALYSIS_CANCELLED: &str = "Analysis cancelled";

pub mod format;
#[cfg(test)]
mod tests;

const TICKS_PER_SECOND: f64 = 60.0;
const MOVE_ACTIVE_MILLI: i16 = 100;
const UNTRAINED_SEED_MIX: u64 = 0x9E37_79B9_7F4A_7C15;
const SURFACE_GRAVITY_M_S2: f32 = 18.0;
/// Minimum jump height shaved (in body lengths) by an early-release velocity cut
/// to count a takeoff as a purposeful partial jump (~0.95 m on Clock Duck,
/// ~0.32 m on Spaceling — roughly 15–18% of full jump height).
const PARTIAL_JUMP_SHAVED_BL: f32 = 0.35;

/// Course set selection for [`analyze_runs`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnalysisSuite {
    /// Follow the run's active course mix (or common union across runs),
    /// plus a full curriculum generalization ladder for tiered runs.
    Auto,
    /// Evaluate every 2D Clock duck curriculum tier (`steps..dense-2d`).
    Curriculum2d,
    /// Evaluate all five classic 1D Clock duck patterns (`platforms..parkour`).
    Classic1d,
    /// Evaluate all four Joust Clock Crow curriculum tiers (`crow-flight..crow-forage`).
    ClockCrow,
    /// Evaluate all six Clock Tank artillery curriculum tiers (`tank-patrol..tank-duel`).
    ClockTank,
    /// Evaluate all five unified Spaceling curriculum tiers (`spaceling-footing..spaceling-carry`).
    Spaceling,
    /// Evaluate all five Spacewars Ship curriculum tiers (`ship-flight..ship-dogfight`).
    SpacewarsShip,
    /// Evaluate all four bundled NES Falling curriculum tiers (`falling-survive..falling-turbo`).
    NesFalling,
    /// Evaluate all ten NES Super Mario Bros. curriculum tiers (`smb-1-1..smb-full-game`).
    NesSmb,
    /// Evaluate all three procedural NES Super Mario Bros. Gym tiers (`smb-gym-basics..smb-gym-real`).
    NesSmbGym,
    /// Evaluate all ten NES Contra curriculum tiers (`contra-1..contra-full-game`).
    NesContra,
    /// Evaluate all ten NES Super Mario Bros. 2 curriculum tiers (`smb2-1-1..smb2-full-game`).
    NesSmb2,
    /// Evaluate all ten NES Bubble Bobble curriculum tiers (`bb-r1..bb-full-run`).
    NesBubbleBobble,
    /// Evaluate all ten NES Super Mario Bros. 3 curriculum tiers (`smb3-1-1..smb3-full-game`).
    NesSmb3,
    /// Evaluate all nine NES Life Force curriculum tiers (`lf-1..lf-full-2p`).
    NesLifeForce,
    /// Restrict the suite to a single course pattern.
    Pattern(CoursePattern),
}

fn default_include_lesions() -> bool {
    true
}

/// Parameters controlling an offline analysis run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnalysisConfig {
    pub suite: AnalysisSuite,
    /// Qualification course seed (training-disjoint via `QUALIFICATION` domain bits).
    pub seed: u64,
    /// Mirrored course pairs per pattern (`2 * cases_per_pattern` visits per pattern).
    pub cases_per_pattern: usize,
    /// Number of kept population members to evaluate (`0` = all kept members).
    pub population_sample: usize,
    /// Number of historical archived champions to evaluate (`0` = skip archive).
    pub archive_points: usize,
    /// Number of independent untrained `C3Genome::random` baselines to pool.
    pub untrained_count: usize,
    /// Number of shared real probe observations for sensory ablation and phenotypic diversity.
    pub probe_observations: usize,
    /// Run closed-loop whole-episode champion lesion knockouts across the suite.
    #[serde(default = "default_include_lesions")]
    pub include_lesions: bool,
}

impl Default for AnalysisConfig {
    fn default() -> Self {
        Self {
            suite: AnalysisSuite::Auto,
            seed: 1,
            cases_per_pattern: 4,
            population_sample: 12,
            archive_points: 5,
            untrained_count: 5,
            probe_observations: 128,
            include_lesions: true,
        }
    }
}

impl AnalysisConfig {
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=64).contains(&self.cases_per_pattern) {
            return Err("Analysis cases per pattern must be 1–64 mirrored pairs".into());
        }
        if !(1..=32).contains(&self.untrained_count) {
            return Err("Untrained baseline count must be 1–32".into());
        }
        if !(2..=1024).contains(&self.probe_observations) {
            return Err("Probe observation count must be 2–1024".into());
        }
        Ok(())
    }
}

/// Raw per-visit behavioral accumulators collected alongside a standard [`Visit`].
#[derive(Debug, Clone, Default)]
pub struct VisitTelemetry {
    pub active_ticks: u64,
    pub airborne_ticks: u64,
    pub ledge_ticks: u64,
    pub wall_jumps: u64,
    pub wall_slide_ticks: u64,
    pub blast_knocks: u64,
    pub speed_x_bl_sum: f64,
    pub vel_goal_aligned_ticks: u64,
    pub goal_far_ticks: u64,
    pub horizontal_travel_bl: f64,
    pub vertical_travel_bl: f64,
    pub ground_jumps: u64,
    pub partial_jumps: u64,
    pub ceiling_bonks: u64,
    /// Pure-apex vertical rises (in body lengths) for uninterrupted jumps
    /// (excluding ceiling bonks, ledge grabs, and mid-ascent landings).
    pub pure_apex_rises_bl: Vec<f64>,
    pub controls: Option<ControlTelemetry>,
}

#[derive(Debug, Clone, Default)]
pub struct ControlTelemetry {
    pub decisions: u64,
    pub abs_move_sum: f64,
    pub signed_move_sum: f64,
    pub goal_far_decisions: u64,
    pub goal_push_decisions: u64,
    pub goal_oppose_decisions: u64,
    pub neutral_decisions: u64,
    pub direction_flips: u64,
    pub run_decisions: u64,
    pub jump_decisions: u64,
    pub dive_decisions: u64,
    pub left_move_decisions: u64,
    pub jump_presses: u64,
    pub grounded_jump_presses: u64,
}

/// Raw per-visit recurrent memory accumulators collected on champion rollouts.
#[derive(Debug, Clone)]
pub struct MemoryDynamicsAccum {
    pub ticks: u64,
    pub gate_sum: [f64; RECURRENT_UNITS],
    pub gate_min: [f64; RECURRENT_UNITS],
    pub gate_max: [f64; RECURRENT_UNITS],
    /// Sum of `ln(1 - z_t)` across active ticks so intermittent MGU latch
    /// openings report geometric direct-carry half-life `∏(1 - z_t)` accurately.
    pub log_keep_sum: [f64; RECURRENT_UNITS],
    pub act_sum: [f64; RECURRENT_UNITS],
    pub act_sq_sum: [f64; RECURRENT_UNITS],
    pub sign_flips: [u64; RECURRENT_UNITS],
}

impl Default for MemoryDynamicsAccum {
    fn default() -> Self {
        Self {
            ticks: 0,
            gate_sum: [0.0; RECURRENT_UNITS],
            gate_min: [1.0; RECURRENT_UNITS],
            gate_max: [0.0; RECURRENT_UNITS],
            log_keep_sum: [0.0; RECURRENT_UNITS],
            act_sum: [0.0; RECURRENT_UNITS],
            act_sq_sum: [0.0; RECURRENT_UNITS],
            sign_flips: [0; RECURRENT_UNITS],
        }
    }
}

/// One completed episode paired with its behavioral telemetry and optional
/// sampled observations (and carried recurrent states).
#[derive(Debug, Clone)]
pub struct ProfiledVisit {
    pub visit: Visit,
    pub telemetry: VisitTelemetry,
    pub observations: Vec<CreatureObservation>,
    pub probe_states: Vec<C3State>,
    pub memory: Option<MemoryDynamicsAccum>,
}

/// Control statistics for externally driven policies (neural brains and random play).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ControlProfile {
    pub mean_abs_move: f64,
    /// Mean signed horizontal command in world X (`+` right, `-` left).
    pub mean_signed_move: f64,
    pub left_door_signed_move: f64,
    pub right_door_signed_move: f64,
    /// Fraction of distant-goal ticks pushing horizontally toward `goal.x`.
    pub goal_push_fraction: f64,
    /// Fraction of distant-goal ticks pushing horizontally away from `goal.x`.
    pub goal_oppose_fraction: f64,
    pub neutral_move_fraction: f64,
    /// Non-neutral move sign reversals per active second.
    pub direction_flip_hz: f64,
    pub run_fraction: f64,
    pub jump_fraction: f64,
    pub dive_fraction: f64,
    /// Jump button rising edges per active second.
    pub jump_press_hz: f64,
    /// Share of jump rising edges initiated while grounded or hanging from a ledge.
    pub grounded_jump_fraction: f64,
    /// Mean jump rising edges per visit (all episodes).
    #[serde(default)]
    pub jumps_per_visit: f64,
    /// Mean jump rising edges per cleared/exited visit (`0.0` when no clears).
    #[serde(default)]
    pub jumps_per_clear: f64,
    /// Share of decision ticks commanding negative (leftward) movement (`move_milli <= -100`).
    #[serde(default)]
    pub left_move_fraction: f64,
}

/// Aggregated outcomes, symmetry, motion, and control behavior over a course suite.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BehaviorProfile {
    pub episodes: usize,
    pub pairs: usize,
    pub exits: usize,
    pub exit_rate: f64,
    pub left_door_exits: usize,
    pub left_door_episodes: usize,
    pub left_door_exit_rate: f64,
    pub right_door_exits: usize,
    pub right_door_episodes: usize,
    pub right_door_exit_rate: f64,
    pub both_doors_exited: usize,
    pub both_doors_rate: f64,
    pub falls: usize,
    pub fall_rate: f64,
    pub timeouts: usize,
    pub timeout_rate: f64,
    pub median_exit_seconds: Option<f64>,
    pub mean_crossings: f64,
    pub mean_gaps_cleared: f64,
    pub mean_landings: f64,
    /// Histogram of `progress.crossings` at termination for non-exited visits.
    pub failure_leg_counts: BTreeMap<u32, usize>,
    pub fitness: Fitness,
    pub airborne_fraction: f64,
    pub ledge_fraction: f64,
    #[serde(default)]
    pub wall_jumps: u64,
    #[serde(default)]
    pub wall_jumps_per_visit: f64,
    #[serde(default)]
    pub wall_slide_fraction: f64,
    #[serde(default)]
    pub blast_knocks: u64,
    #[serde(default)]
    pub blast_knocks_per_visit: f64,
    /// Mean horizontal speed in body lengths per second.
    pub mean_speed_x_bl_s: f64,
    /// Share of distant-goal ticks moving horizontally toward `goal.x`.
    pub vel_goal_aligned_fraction: f64,
    pub mean_horizontal_travel_bl: f64,
    pub mean_vertical_travel_bl: f64,
    /// Ground/coyote jump takeoffs observed across the evaluated visits.
    #[serde(default)]
    pub ground_jumps: u64,
    /// Share of ground jump takeoffs cut short via early release (`>= 0.35` body lengths shaved).
    #[serde(default)]
    pub partial_jump_fraction: f64,
    /// Share of ground jump takeoffs interrupted by an overhead ceiling bonk.
    #[serde(default)]
    pub ceiling_bonk_fraction: f64,
    /// 10th percentile pure-apex vertical rise (in body lengths) across uninterrupted jumps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub apex_rise_bl_p10: Option<f64>,
    /// Median pure-apex vertical rise (in body lengths) across uninterrupted jumps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub apex_rise_bl_p50: Option<f64>,
    /// 90th percentile pure-apex vertical rise (in body lengths) across uninterrupted jumps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub apex_rise_bl_p90: Option<f64>,
    pub controls: Option<ControlProfile>,
}

/// Sensory input groups of [`CreatureObservation`] tested by on-manifold permutation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SensoryPathway {
    /// `self_goal[0..2]`: local goal vector `(goal_com_x, goal_com_y)`.
    Goal,
    /// `self_goal[2..27]`: velocities, spin, gravity, timer, grounded, energy, body dimensions.
    BodyMotion,
    /// `self_goal[27..31]`: previous controls `(move, jump, run, dive)`.
    PrevControls,
    /// `geometry.cells`: 23x64 polar occupancy grid (`conv1 -> conv2 -> map_fc`).
    Cells,
    /// `geometry.rays`: 128 polar depth rays (`ray_conv1 -> ray_conv2 -> max-pool -> ray_fc`).
    Rays,
    /// `geometry.nearest`: 6 nearest-surface features.
    Nearest,
    /// `objects`: 32 masked object records (`object_fc1 -> object_fc2 -> query` attention).
    Objects,
    /// `state.h1` + `state.hidden`: carried leaky-recurrent working memory.
    Memory,
}

impl SensoryPathway {
    pub const ALL: [Self; 8] = [
        Self::Goal,
        Self::BodyMotion,
        Self::PrevControls,
        Self::Cells,
        Self::Rays,
        Self::Nearest,
        Self::Objects,
        Self::Memory,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Goal => "goal",
            Self::BodyMotion => "body_motion",
            Self::PrevControls => "prev_ctrl",
            Self::Cells => "cells",
            Self::Rays => "rays",
            Self::Nearest => "nearest",
            Self::Objects => "objects",
            Self::Memory => "memory",
        }
    }

    fn substitute_for_senses(
        self,
        dst: &mut CreatureObservation,
        src: &CreatureObservation,
        senses: &str,
    ) {
        match self {
            Self::Goal => {
                dst.self_goal[..2].copy_from_slice(&src.self_goal[..2]);
                dst.crow_extras[4..10].copy_from_slice(&src.crow_extras[4..10]);
                dst.tank_extras[5] = src.tank_extras[5];
                dst.tank_extras[19..21].copy_from_slice(&src.tank_extras[19..21]);
                dst.tank_extras[10..12].copy_from_slice(&src.tank_extras[10..12]);
                dst.spaceling_extras[4..6].copy_from_slice(&src.spaceling_extras[4..6]);
                dst.spaceling_extras[9] = src.spaceling_extras[9];
                dst.ship_extras[..2].copy_from_slice(&src.ship_extras[..2]);
                dst.ship_extras[4] = src.ship_extras[4];
                dst.ship_extras[12..].copy_from_slice(&src.ship_extras[12..]);
                dst.contra_extras[10] = src.contra_extras[10];
                dst.smb2_extras[10..12].copy_from_slice(&src.smb2_extras[10..12]);
                dst.bb_extras[12] = src.bb_extras[12];
                dst.smb3_extras[14..16].copy_from_slice(&src.smb3_extras[14..16]);
                dst.lf_extras[13..15].copy_from_slice(&src.lf_extras[13..15]);
                if senses == engine_common::brain_controls::LIFE_FORCE_SENSES {
                    // Swap Life Force's synthetic boss weakpoint (`ClockExit`) rows while
                    // preserving independent physical hazards and pickups in `dst.objects`.
                    let exit_col =
                        engine_rapier::world::polar::policy::ObjectKind::ClockExit as usize;
                    for row in &mut dst.objects {
                        if row[0] > 0.5 && row[exit_col] > 0.5 {
                            *row = [0.0; CREATURE_OBJECT_WIDTH];
                        }
                    }
                    for src_row in &src.objects {
                        if src_row[0] > 0.5
                            && src_row[exit_col] > 0.5
                            && let Some(slot) = dst.objects.iter_mut().find(|r| r[0] < 0.5)
                        {
                            *slot = *src_row;
                        }
                    }
                }
            }
            Self::BodyMotion => {
                dst.self_goal[2..27].copy_from_slice(&src.self_goal[2..27]);
                dst.crow_extras[..4].copy_from_slice(&src.crow_extras[..4]);
                dst.tank_extras[..5].copy_from_slice(&src.tank_extras[..5]);
                dst.tank_extras[6..10].copy_from_slice(&src.tank_extras[6..10]);
                dst.tank_extras[12..19].copy_from_slice(&src.tank_extras[12..19]);
                dst.spaceling_extras[..4].copy_from_slice(&src.spaceling_extras[..4]);
                dst.spaceling_extras[6..9].copy_from_slice(&src.spaceling_extras[6..9]);
                dst.ship_extras[2..4].copy_from_slice(&src.ship_extras[2..4]);
                dst.ship_extras[5..9].copy_from_slice(&src.ship_extras[5..9]);
                dst.ship_extras[11] = src.ship_extras[11];
                dst.contra_extras[..10].copy_from_slice(&src.contra_extras[..10]);
                dst.contra_extras[11] = src.contra_extras[11];
                dst.smb2_extras[..10].copy_from_slice(&src.smb2_extras[..10]);
                dst.smb2_extras[12..14].copy_from_slice(&src.smb2_extras[12..14]);
                dst.bb_extras[..12].copy_from_slice(&src.bb_extras[..12]);
                dst.bb_extras[13..17].copy_from_slice(&src.bb_extras[13..17]);
                dst.smb3_extras[..14].copy_from_slice(&src.smb3_extras[..14]);
                dst.smb3_extras[16] = src.smb3_extras[16];
                dst.lf_extras[..13].copy_from_slice(&src.lf_extras[..13]);
                dst.lf_extras[15..18].copy_from_slice(&src.lf_extras[15..18]);
            }
            Self::PrevControls => {
                dst.self_goal[27..31].copy_from_slice(&src.self_goal[27..31]);
                dst.ship_extras[9..11].copy_from_slice(&src.ship_extras[9..11]);
            }
            Self::Cells => {
                dst.geometry.cells.clone_from(&src.geometry.cells);
                dst.geometry
                    .hazard_cells
                    .clone_from(&src.geometry.hazard_cells);
            }
            Self::Rays => dst.geometry.rays.clone_from(&src.geometry.rays),
            Self::Nearest => dst.geometry.nearest = src.geometry.nearest,
            Self::Objects => dst.objects = src.objects,
            Self::Memory => {}
        }
    }

    fn zero_for_senses(self, dst: &mut CreatureObservation, senses: &str) {
        match self {
            Self::Goal => {
                dst.self_goal[..2].fill(0.0);
                dst.crow_extras[4..10].fill(0.0);
                dst.tank_extras[5] = 0.0;
                dst.tank_extras[19..21].fill(0.);
                dst.tank_extras[10..12].fill(0.0);
                dst.spaceling_extras[4..6].fill(0.0);
                dst.spaceling_extras[9] = 0.0;
                dst.ship_extras[..2].fill(0.0);
                dst.ship_extras[4] = 0.0;
                dst.ship_extras[12..].fill(0.0);
                dst.contra_extras[10] = 0.0;
                dst.smb2_extras[10..12].fill(0.0);
                dst.bb_extras[12] = 0.0;
                dst.smb3_extras[14..16].fill(0.0);
                dst.lf_extras[13..15].fill(0.0);
                if senses == engine_common::brain_controls::LIFE_FORCE_SENSES {
                    let exit_col =
                        engine_rapier::world::polar::policy::ObjectKind::ClockExit as usize;
                    for row in &mut dst.objects {
                        if row[0] > 0.5 && row[exit_col] > 0.5 {
                            *row = [0.0; CREATURE_OBJECT_WIDTH];
                        }
                    }
                }
            }
            Self::BodyMotion => {
                dst.self_goal[2..27].fill(0.0);
                dst.crow_extras[..4].fill(0.0);
                dst.tank_extras[..5].fill(0.0);
                dst.tank_extras[6..10].fill(0.0);
                dst.tank_extras[12..19].fill(0.0);
                dst.spaceling_extras[..4].fill(0.0);
                dst.spaceling_extras[6..9].fill(0.0);
                dst.ship_extras[2..4].fill(0.0);
                dst.ship_extras[5..9].fill(0.0);
                dst.ship_extras[11] = 0.0;
                dst.contra_extras[..10].fill(0.0);
                dst.contra_extras[11] = 0.0;
                dst.smb2_extras[..10].fill(0.0);
                dst.smb2_extras[12..14].fill(0.0);
                dst.bb_extras[..12].fill(0.0);
                dst.bb_extras[13..17].fill(0.0);
                dst.smb3_extras[..14].fill(0.0);
                dst.smb3_extras[16] = 0.0;
                dst.lf_extras[..13].fill(0.0);
                dst.lf_extras[15..18].fill(0.0);
            }
            Self::PrevControls => {
                dst.self_goal[27..31].fill(0.0);
                dst.ship_extras[9..11].fill(0.0);
            }
            Self::Cells => {
                dst.geometry.cells.fill([0.0; 2]);
                dst.geometry.hazard_cells.clear();
            }
            Self::Rays => dst.geometry.rays.fill([0.0; 4]),
            Self::Nearest => dst.geometry.nearest = [0.0; 6],
            Self::Objects => dst.objects = [[0.0; CREATURE_OBJECT_WIDTH]; 32],
            Self::Memory => {}
        }
    }
}

/// Mean absolute action shift when a single sensory pathway is permuted across
/// the shared probe observations.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PathwaySensitivity {
    pub pathway: SensoryPathway,
    /// Mean `|Δaction|` averaged across all probe observations and active action heads.
    pub mean_l1: f64,
    /// Mean `|Δaction|` per action head (4 for ground/air/tank/NES, 6 for Ship).
    pub per_action: Vec<f64>,
}

/// Sensory sensitivity profile across all seven pathways.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SensoryProfile {
    pub pathways: Vec<PathwaySensitivity>,
}

impl SensoryProfile {
    pub fn get(&self, pathway: SensoryPathway) -> Option<&PathwaySensitivity> {
        self.pathways.iter().find(|p| p.pathway == pathway)
    }
}

/// Per-layer weight scale, evolutionary drift, and population spread.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayerMetrics {
    pub layer: String,
    pub untrained_rms: f64,
    pub champion_rms: Option<f64>,
    pub rms_ratio: Option<f64>,
    /// RMS weight difference between the latest champion and earliest archived champion.
    pub drift_from_earliest_archive: Option<f64>,
    /// Mean pairwise RMS weight difference among evaluated population members.
    pub population_spread: Option<f64>,
}

/// Five-number summary + mean for a scalar metric across a population.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ScalarSpread {
    pub min: f64,
    pub q1: f64,
    pub median: f64,
    pub q3: f64,
    pub max: f64,
    pub mean: f64,
}

/// Summary distribution across the evaluated breeding population.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PopulationSpread {
    pub total_population: usize,
    pub evaluated_count: usize,
    pub exiting_members: usize,
    pub both_doors_members: usize,
    pub exit_rate: ScalarSpread,
    pub both_doors_rate: ScalarSpread,
    pub fall_rate: ScalarSpread,
    pub mean_crossings: ScalarSpread,
    pub goal_push_fraction: ScalarSpread,
    pub run_fraction: ScalarSpread,
    pub jump_fraction: ScalarSpread,
    pub jump_press_hz: ScalarSpread,
    pub grounded_jump_fraction: ScalarSpread,
    #[serde(default)]
    pub jumps_per_visit: ScalarSpread,
    #[serde(default)]
    pub jumps_per_clear: ScalarSpread,
    #[serde(default)]
    pub left_move_fraction: ScalarSpread,
    #[serde(default)]
    pub partial_jump_fraction: ScalarSpread,
    #[serde(default)]
    pub ceiling_bonk_fraction: ScalarSpread,
    pub dive_fraction: ScalarSpread,
    pub airborne_fraction: ScalarSpread,
    pub ledge_fraction: ScalarSpread,
    #[serde(default)]
    pub wall_jumps_per_visit: ScalarSpread,
    #[serde(default)]
    pub wall_slide_fraction: ScalarSpread,
    #[serde(default)]
    pub blast_knocks_per_visit: ScalarSpread,
}

/// Pairwise genotypic (weight) and phenotypic (action) diversity within a population.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiversityMetrics {
    pub pairs_compared: usize,
    pub weight_distance: ScalarSpread,
    pub action_disagreement: ScalarSpread,
    /// Mean pairwise action disagreement per action head.
    pub action_disagreement_per_head: Vec<f64>,
    /// Pearson correlation between pairwise weight distance and phenotypic disagreement.
    pub geno_pheno_correlation: Option<f64>,
}

/// One notable genome surfaced from the population for replay inspection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArchetypeEntry {
    pub role: String,
    pub rank: usize,
    pub genome_id: String,
    pub behavior: BehaviorProfile,
}

/// Pair of successful population members with the largest phenotypic action disagreement.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DistinctPair {
    pub a_rank: usize,
    pub a_genome_id: String,
    pub a_exit_rate: f64,
    pub b_rank: usize,
    pub b_genome_id: String,
    pub b_exit_rate: f64,
    pub weight_distance: f64,
    pub action_disagreement: f64,
    pub action_disagreement_per_head: Vec<f64>,
}

/// Automatically discovered archetypes among successful (or top-quartile) members.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PopulationArchetypes {
    pub pool_label: String,
    pub pool_size: usize,
    pub entries: Vec<ArchetypeEntry>,
    pub most_distinct_pair: Option<DistinctPair>,
}

/// One historical promoted champion evaluated on the shared held-out suite.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArchivePoint {
    pub generation: u32,
    pub genome_id: String,
    pub training_worse_exits: u32,
    pub behavior: BehaviorProfile,
}

/// Individual evaluated member of the breeding population.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PopulationMemberReport {
    pub rank: usize,
    pub genome_id: String,
    pub training_worse_exits: Option<u32>,
    pub behavior: BehaviorProfile,
}

/// One tier row of the 2D curriculum generalization ladder.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TierLadderRow {
    pub pattern: CoursePattern,
    pub champion_exit_rate: f64,
    pub champion_both_doors_rate: f64,
    pub champion_fall_rate: f64,
    pub champion_median_exit_seconds: Option<f64>,
    pub untrained_exit_rate: f64,
    pub scripted_exit_rate: f64,
}

/// Aggregated outcomes for one mutation arm across all observed generations of a run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArmTelemetrySummary {
    pub arm: String,
    pub children: u64,
    pub beat_parent: u64,
    pub survived: u64,
    pub promotions: u64,
    pub beat_parent_rate: f64,
    pub survived_rate: f64,
    pub latest_share: f64,
}

/// Aggregated island, champion-pinning, and mutation-portfolio telemetry from a run's history.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MutationTelemetrySummary {
    pub islands: usize,
    pub generations_observed: u32,
    pub migrations: u32,
    pub champion_pins: u32,
    pub total_children: u64,
    pub beat_parent_rate: f64,
    pub survived_rate: f64,
    pub arms: Vec<ArmTelemetrySummary>,
}

/// Closed-loop whole-episode behavior of a champion under a single [`C3Lesion`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LesionReportRow {
    pub lesion: C3Lesion,
    pub behavior: BehaviorProfile,
}

/// Aggregated recurrent unit dynamics across a champion's held-out rollouts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryUnitDynamics {
    pub unit: usize,
    pub gate_bias: f32,
    pub mean_gate: f64,
    #[serde(default)]
    pub gate_min: f64,
    #[serde(default)]
    pub gate_max: f64,
    /// Geometric direct-carry retention half-life in seconds derived from
    /// mean `ln(1 - z_t)` across rollout ticks (equals `-ln(2) / (60 * ln(1 - α))`
    /// for constant leaky gates and tracks `∏(1 - z_t)` for intermittent MGU latches).
    pub effective_half_life_s: f64,
    pub activation_rms: f64,
    pub mean_activation: f64,
    /// Sign-crossing frequency across active ticks (`Hz`); distinguishes
    /// fast oscillators from steady multi-second latches.
    pub sign_flip_hz: f64,
    pub fusion2_weight_rms: f32,
}

/// Complete analysis for a single training run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunAnalysis {
    pub directory: String,
    pub label: String,
    pub run_id: String,
    pub completed: u32,
    pub curriculum_tier: Option<u8>,
    pub active_patterns: Vec<CoursePattern>,
    pub auto_curriculum: bool,
    pub phase: Phase,
    pub graduations: Vec<(u32, u8, u8)>,
    pub champion_generation: Option<u32>,
    pub champion_genome_id: Option<String>,
    pub champion: Option<BehaviorProfile>,
    pub champion_sensory: Option<SensoryProfile>,
    pub population_mean_sensory: Option<SensoryProfile>,
    pub layers: Vec<LayerMetrics>,
    pub archive_arc: Vec<ArchivePoint>,
    pub population_spread: PopulationSpread,
    pub diversity: Option<DiversityMetrics>,
    pub archetypes: Option<PopulationArchetypes>,
    pub population_members: Vec<PopulationMemberReport>,
    pub tier_ladder: Vec<TierLadderRow>,
    /// Zero-shot transfer evaluation on unmodified real SMB1 (`1-1`..`1-4`)
    /// populated automatically for `NesSmbGym` runs regardless of directory order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub real_smb_transfer: Vec<TierLadderRow>,
    /// Mirrored pairs per stage evaluated in [`Self::real_smb_transfer`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub real_smb_transfer_pairs: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mutation_telemetry: Option<MutationTelemetrySummary>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lesions: Vec<LesionReportRow>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub memory_units: Vec<MemoryUnitDynamics>,
}

/// Cross-population comparison between two analyzed runs on the same suite and probes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PairwiseRunComparison {
    pub a_label: String,
    pub b_label: String,
    pub champion_weight_distance: Option<f64>,
    pub champion_action_disagreement: Option<f64>,
    pub champion_action_disagreement_per_head: Option<Vec<f64>>,
    pub between_population_weight_distance: Option<f64>,
    pub between_population_action_disagreement: Option<f64>,
}

/// Top-level analysis report covering shared baselines, one or more runs, and
/// optional cross-run comparisons.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnalysisReport {
    pub recipe: String,
    pub scoring: String,
    pub decision_ticks: u32,
    pub seed: u64,
    pub suite_patterns: Vec<CoursePattern>,
    pub cases_per_pattern: usize,
    pub total_pairs: usize,
    pub probe_observations: usize,
    /// Number of shared probe observations collected from externally driven neural rollouts.
    pub probe_neural_observations: usize,
    /// Number of shared probe observations collected from the internal scripted duck.
    /// Scripted rollouts do not pass through external control encoding, so their
    /// `prev_ctrl` observation channels (`self_goal[27..31]`) are zero.
    pub probe_scripted_observations: usize,
    pub untrained_count: usize,
    pub untrained: BehaviorProfile,
    pub untrained_exit_rates: Vec<f64>,
    pub untrained_sensory: SensoryProfile,
    pub scripted: BehaviorProfile,
    pub random: BehaviorProfile,
    pub runs: Vec<RunAnalysis>,
    pub comparisons: Vec<PairwiseRunComparison>,
}

/// Complete analysis report paired with every evaluated genome retained in memory
/// so UI callers can launch replays from the exact analyzed snapshot without
/// reloading genomes that live retention may have pruned from disk.
#[derive(Debug, Clone)]
pub struct AnalyzedRunBundle {
    pub report: AnalysisReport,
    pub genomes: HashMap<String, Arc<C3Genome>>,
}

/// Runs one neural genome episode while collecting read-only behavioral telemetry
/// and optional subsampled observations. Produces bit-exact `Visit` results
/// identical to [`duck_recipe::run_model`].
pub fn run_profiled_model(
    case: impl Into<CreatureCase>,
    model: &C3Genome,
    capture_obs_stride: Option<u64>,
) -> Result<ProfiledVisit, EvolutionError> {
    run_profiled_model_with_options(
        case.into(),
        model,
        capture_obs_stride,
        C3Lesion::None,
        false,
        None,
    )
}

/// Runs one neural genome episode under a causal [`C3Lesion`] while collecting
/// read-only behavioral telemetry.
pub fn run_profiled_model_lesioned(
    case: impl Into<CreatureCase>,
    model: &C3Genome,
    lesion: C3Lesion,
) -> Result<ProfiledVisit, EvolutionError> {
    run_profiled_model_with_options(case.into(), model, None, lesion, false, None)
}

fn run_profiled_model_with_options(
    case: CreatureCase,
    model: &C3Genome,
    capture_obs_stride: Option<u64>,
    lesion: C3Lesion,
    track_memory: bool,
    external_rom: Option<Arc<engine_nes::CartridgeImage>>,
) -> Result<ProfiledVisit, EvolutionError> {
    let body = case.body_profile();
    model.binding().bind(&body).map_err(EvolutionError)?;
    let episode = CreatureEpisode::new_with_rom(case, EpisodeDriver::External, external_rom)
        .map_err(EvolutionError)?;
    let sensor = episode
        .shared_sensor()
        .map_err(|e| EvolutionError(e.into()))?;
    let mut observation = CreatureObservation::default();
    let mut state = C3State::default();
    let mut observations = Vec::new();
    let mut probe_states = Vec::new();
    let mut captured_ticks = 0_u64;
    let mut behavior = duck_recipe::VisitBehavior::default();
    let mut prev_jump = false;
    let mut mem_accum = track_memory.then(MemoryDynamicsAccum::default);
    let mut prev_sign = [0_i8; RECURRENT_UNITS];
    let (mut visit, telemetry) = if episode.supports_second_seat() {
        let mut episode = episode;
        let mut p2_observation = CreatureObservation::default();
        let mut p2_state = C3State::default();
        let mut p1_action = CreatureAction::neutral_for(case.task());
        let mut p2_action = CreatureAction::neutral_for(case.task());
        let mut invalid_decisions = 0_u32;
        let mut roll_state =
            RolloutAccumulator::for_task(case.task(), true, episode.is_spaceling_planet());
        let progress = loop {
            let active = episode.controls_active();
            let sample = if active { episode.tick_sample() } else { None };
            let is_decision_tick = episode
                .progress()
                .tick
                .is_multiple_of(u64::from(DECISION_TICKS));
            if is_decision_tick && active {
                episode
                    .observation_into(&sensor, &mut observation)
                    .map_err(|e| EvolutionError(e.into()))?;
                if let Some(stride) = capture_obs_stride {
                    if captured_ticks.is_multiple_of(stride.max(1)) {
                        observations.push(observation.clone());
                        probe_states.push(state);
                    }
                    captured_ticks += 1;
                }
                let (output, action_count) = if let Some(accum) = mem_accum.as_mut() {
                    let trace = model
                        .inspect_lesioned(&observation, &mut state, lesion)
                        .map_err(|e| EvolutionError(e.to_string()))?;
                    accum.ticks = accum.ticks.saturating_add(1);
                    for (u, prev) in prev_sign.iter_mut().enumerate() {
                        let h = trace.hidden[u];
                        let z = f64::from(trace.gate[u]);
                        accum.gate_sum[u] += z;
                        accum.gate_min[u] = accum.gate_min[u].min(z);
                        accum.gate_max[u] = accum.gate_max[u].max(z);
                        accum.log_keep_sum[u] += libm::log1p((-z).clamp(-0.999_999, 0.0));
                        accum.act_sum[u] += f64::from(h);
                        accum.act_sq_sum[u] += f64::from(h) * f64::from(h);
                        let sign = if h > 0.05 {
                            1
                        } else if h < -0.05 {
                            -1
                        } else {
                            0
                        };
                        if sign != 0 {
                            if *prev != 0 && *prev != sign {
                                accum.sign_flips[u] += 1;
                            }
                            *prev = sign;
                        }
                    }
                    (trace.outputs, trace.action_count)
                } else {
                    model
                        .infer_actions_lesioned(&observation, &mut state, lesion)
                        .map_err(|e| EvolutionError(e.to_string()))?
                };
                let (next_p1, inv_p1) = CreatureAction::decode(&output[..action_count], &body);
                p1_action = next_p1;
                invalid_decisions += u32::from(inv_p1);
                duck_recipe::record_visit_behavior(
                    case.task(),
                    &mut behavior,
                    &observation,
                    episode.secondary_posture(),
                    false,
                    episode.wall_slide_ticks(),
                    episode.wall_jumps(),
                    p1_action.as_telemetry_controls(),
                    &mut prev_jump,
                );

                episode
                    .enemy_observation_into(&sensor, &mut p2_observation)
                    .map_err(|e| EvolutionError(e.into()))?;
                let (p2_raw, p2_len) = model
                    .infer_actions_lesioned(&p2_observation, &mut p2_state, lesion)
                    .map_err(|e| EvolutionError(e.to_string()))?;
                let (next_p2, inv_p2) = CreatureAction::decode(&p2_raw[..p2_len], &body);
                p2_action = next_p2;
                invalid_decisions += u32::from(inv_p2);
            }
            if let Some(sample) = sample {
                roll_state.record(
                    sample,
                    is_decision_tick.then_some(p1_action.as_telemetry_controls()),
                );
            }
            let progress = episode
                .step_headless_action_pair(p1_action, p2_action)
                .map_err(|e| EvolutionError(e.into()))?;
            if progress.outcome.is_some() {
                roll_state.finalize_totals(
                    episode.wall_jumps(),
                    episode.wall_slide_ticks(),
                    episode.blast_knocks(),
                );
                break progress;
            }
        };
        (
            Visit {
                case,
                reference: None,
                progress,
                score: Score::of_for_case(progress, case),
                invalid_decisions,
                decision_ticks: DECISION_TICKS,
                controls: Vec::new(),
                crow_controls: Vec::new(),
                tank_controls: Vec::new(),
                enemy_tank_controls: Vec::new(),
                spaceling_controls: Vec::new(),
                ship_controls: Vec::new(),
                enemy_ship_controls: Vec::new(),
                contra_controls: Vec::new(),
                smb2_controls: Vec::new(),
                bb_controls: Vec::new(),
                bb_p2_controls: Vec::new(),
                smb3_controls: Vec::new(),
                lf_controls: Vec::new(),
                lf_p2_controls: Vec::new(),
                behavior: None,
            },
            roll_state.finish(),
        )
    } else {
        run_profiled(episode, case, None, |episode| {
            episode
                .observation_into(&sensor, &mut observation)
                .map_err(|e| EvolutionError(e.into()))?;
            if let Some(stride) = capture_obs_stride {
                if captured_ticks.is_multiple_of(stride.max(1)) {
                    observations.push(observation.clone());
                    probe_states.push(state);
                }
                captured_ticks += 1;
            }
            let (output, action_count) = if let Some(accum) = mem_accum.as_mut() {
                let trace = model
                    .inspect_lesioned(&observation, &mut state, lesion)
                    .map_err(|e| EvolutionError(e.to_string()))?;
                accum.ticks = accum.ticks.saturating_add(1);
                for (u, prev) in prev_sign.iter_mut().enumerate() {
                    let h = trace.hidden[u];
                    let z = f64::from(trace.gate[u]);
                    accum.gate_sum[u] += z;
                    accum.gate_min[u] = accum.gate_min[u].min(z);
                    accum.gate_max[u] = accum.gate_max[u].max(z);
                    accum.log_keep_sum[u] += libm::log1p((-z).clamp(-0.999_999, 0.0));
                    accum.act_sum[u] += f64::from(h);
                    accum.act_sq_sum[u] += f64::from(h) * f64::from(h);
                    let sign = if h > 0.05 {
                        1
                    } else if h < -0.05 {
                        -1
                    } else {
                        0
                    };
                    if sign != 0 {
                        if *prev != 0 && *prev != sign {
                            accum.sign_flips[u] += 1;
                        }
                        *prev = sign;
                    }
                }
                (trace.outputs, trace.action_count)
            } else {
                model
                    .infer_actions_lesioned(&observation, &mut state, lesion)
                    .map_err(|e| EvolutionError(e.to_string()))?
            };
            let (action, invalid) = CreatureAction::decode(&output[..action_count], &body);
            duck_recipe::record_visit_behavior(
                case.task(),
                &mut behavior,
                &observation,
                episode.secondary_posture(),
                case.task() == CreatureTask::ClockDuck,
                episode.wall_slide_ticks(),
                episode.wall_jumps(),
                action.as_telemetry_controls(),
                &mut prev_jump,
            );
            behavior.blast_knocks = behavior.blast_knocks.max(episode.blast_knocks());
            Ok((action, invalid))
        })?
    };
    behavior.wall_jumps = behavior
        .wall_jumps
        .max(telemetry.wall_jumps.min(u64::from(u32::MAX)) as u32);
    behavior.wall_slide_ticks = behavior
        .wall_slide_ticks
        .max(telemetry.wall_slide_ticks.min(u64::from(u32::MAX)) as u32);
    behavior.blast_knocks = behavior
        .blast_knocks
        .max(telemetry.blast_knocks.min(u64::from(u32::MAX)) as u32);
    if behavior.active_ticks > 0 {
        behavior.tank = visit.behavior.and_then(|b| b.tank);
        visit.behavior = Some(behavior);
    }
    Ok(ProfiledVisit {
        visit,
        telemetry,
        observations,
        probe_states,
        memory: mem_accum,
    })
}

/// Runs one scripted or random reference episode with behavioral telemetry and
/// optional observation capture (for shared probe-set construction).
pub fn run_profiled_reference(
    case: impl Into<CreatureCase>,
    policy: Reference,
    capture_obs_stride: Option<u64>,
) -> Result<ProfiledVisit, EvolutionError> {
    run_profiled_reference_with_rom(case.into(), policy, capture_obs_stride, None)
}

fn run_profiled_reference_with_rom(
    case: CreatureCase,
    policy: Reference,
    capture_obs_stride: Option<u64>,
    external_rom: Option<Arc<engine_nes::CartridgeImage>>,
) -> Result<ProfiledVisit, EvolutionError> {
    let driver = match policy {
        Reference::Scripted => EpisodeDriver::Scripted,
        Reference::Random => EpisodeDriver::External,
    };
    let episode =
        CreatureEpisode::new_with_rom(case, driver, external_rom).map_err(EvolutionError)?;
    let sensor = if capture_obs_stride.is_some() {
        Some(
            episode
                .shared_sensor()
                .map_err(|e| EvolutionError(e.into()))?,
        )
    } else {
        None
    };
    let mut observation = CreatureObservation::default();
    let mut observations = Vec::new();
    let mut captured_ticks = 0_u64;
    let mut draws = EvolutionDraws::new(
        case.seed(),
        0,
        usize::from(case.entrance_right()),
        b"clock_duck_random_controls_v1",
    );
    let body = case.body_profile();

    let mut action = CreatureAction::neutral_for(case.task());
    let mut p2_action = CreatureAction::neutral_for(case.task());
    let dual_random_nes = episode.supports_second_seat() && policy == Reference::Random;
    let mut invalid_decisions = 0_u32;
    let mut state = RolloutAccumulator::for_task(
        case.task(),
        policy != Reference::Scripted,
        episode.is_spaceling_planet(),
    );

    let mut episode = episode;
    let progress = loop {
        let active = episode.controls_active();
        let sample = if active { episode.tick_sample() } else { None };
        let is_decision_tick = episode
            .progress()
            .tick
            .is_multiple_of(u64::from(DECISION_TICKS));

        if active && let (Some(stride), Some(sensor)) = (capture_obs_stride, sensor.as_deref()) {
            if captured_ticks.is_multiple_of(stride.max(1))
                && episode.observation_into(sensor, &mut observation).is_ok()
            {
                observations.push(observation.clone());
            }
            captured_ticks += 1;
        }

        if is_decision_tick && policy != Reference::Scripted && active {
            let mut output = [0.0_f32; spacewars_ai::c3::MAX_ACTIONS];
            let n = body.action_width();
            for slot in &mut output[..n] {
                *slot = draws.signed();
            }
            let (next, invalid) = CreatureAction::decode(&output[..n], &body);
            action = next;
            invalid_decisions += u32::from(invalid);
            if dual_random_nes {
                let mut p2_out = [0.0_f32; spacewars_ai::c3::MAX_ACTIONS];
                for slot in &mut p2_out[..n] {
                    *slot = draws.signed();
                }
                let (next_p2, inv_p2) = CreatureAction::decode(&p2_out[..n], &body);
                p2_action = next_p2;
                invalid_decisions += u32::from(inv_p2);
            }
        }
        if let Some(sample) = sample {
            state.record(
                sample,
                (is_decision_tick && policy != Reference::Scripted)
                    .then_some(action.as_telemetry_controls()),
            );
        }
        let progress = if dual_random_nes {
            episode
                .step_headless_action_pair(action, p2_action)
                .map_err(|e| EvolutionError(e.into()))?
        } else {
            episode.step_action(action)
        };
        if progress.outcome.is_some() {
            state.finalize_totals(
                episode.wall_jumps(),
                episode.wall_slide_ticks(),
                episode.blast_knocks(),
            );
            break progress;
        }
    };
    Ok(ProfiledVisit {
        visit: Visit {
            case,
            reference: Some(policy),
            progress,
            score: Score::of_for_case(progress, case),
            invalid_decisions,
            decision_ticks: DECISION_TICKS,
            controls: Vec::new(),
            crow_controls: Vec::new(),
            tank_controls: Vec::new(),
            enemy_tank_controls: Vec::new(),
            spaceling_controls: Vec::new(),
            ship_controls: Vec::new(),
            enemy_ship_controls: Vec::new(),
            contra_controls: Vec::new(),
            smb2_controls: Vec::new(),
            bb_controls: Vec::new(),
            bb_p2_controls: Vec::new(),
            smb3_controls: Vec::new(),
            lf_controls: Vec::new(),
            lf_p2_controls: Vec::new(),
            behavior: None,
        },
        telemetry: state.finish(),
        probe_states: vec![C3State::default(); observations.len()],
        observations,
        memory: None,
    })
}

fn run_profiled(
    mut episode: CreatureEpisode,
    case: CreatureCase,
    reference: Option<Reference>,
    mut decide: impl FnMut(&CreatureEpisode) -> Result<(CreatureAction, bool), EvolutionError>,
) -> Result<(Visit, VisitTelemetry), EvolutionError> {
    let mut action = CreatureAction::neutral_for(case.task());
    let mut invalid_decisions = 0_u32;
    let mut state = RolloutAccumulator::for_task(
        case.task(),
        reference != Some(Reference::Scripted),
        episode.is_spaceling_planet(),
    );
    let progress = loop {
        let active = episode.controls_active();
        let sample = if active { episode.tick_sample() } else { None };
        let is_decision_tick = episode
            .progress()
            .tick
            .is_multiple_of(u64::from(DECISION_TICKS));
        if is_decision_tick && reference != Some(Reference::Scripted) && active {
            let (next, invalid) = decide(&episode)?;
            action = next;
            invalid_decisions += u32::from(invalid);
        }
        if let Some(sample) = sample {
            state.record(
                sample,
                (is_decision_tick && reference != Some(Reference::Scripted))
                    .then_some(action.as_telemetry_controls()),
            );
        }
        let progress = episode.step_action(action);
        if progress.outcome.is_some() {
            state.finalize_totals(
                episode.wall_jumps(),
                episode.wall_slide_ticks(),
                episode.blast_knocks(),
            );
            break progress;
        }
    };
    Ok((
        Visit {
            case,
            reference,
            progress,
            score: Score::of_for_case(progress, case),
            invalid_decisions,
            decision_ticks: DECISION_TICKS,
            controls: Vec::new(),
            crow_controls: Vec::new(),
            tank_controls: Vec::new(),
            enemy_tank_controls: Vec::new(),
            spaceling_controls: Vec::new(),
            ship_controls: Vec::new(),
            enemy_ship_controls: Vec::new(),
            contra_controls: Vec::new(),
            smb2_controls: Vec::new(),
            bb_controls: Vec::new(),
            bb_p2_controls: Vec::new(),
            smb3_controls: Vec::new(),
            lf_controls: Vec::new(),
            lf_p2_controls: Vec::new(),
            behavior: duck_recipe::VisitBehavior::default().finish(&episode),
        },
        state.finish(),
    ))
}

struct ActiveJump {
    takeoff_alt: f32,
    max_alt: f32,
    body_len: f32,
    cut_shaved_bl: f32,
    cut_applied: bool,
    ceiling_bonked: bool,
    ledge_caught: bool,
    wall_kicked: bool,
    blast_knocked: bool,
    reached_apex: bool,
}

struct RolloutAccumulator {
    task: CreatureTask,
    telemetry: VisitTelemetry,
    radial_up: bool,
    prev_sample: Option<CreatureTickSample>,
    prev_controls: Option<DuckControls>,
    active_jump: Option<ActiveJump>,
    last_move_sign: i8,
    prev_jump: bool,
}

impl RolloutAccumulator {
    #[cfg_attr(not(test), allow(dead_code))]
    fn new(track_controls: bool, radial_up: bool) -> Self {
        Self::for_task(CreatureTask::ClockDuck, track_controls, radial_up)
    }

    fn for_task(task: CreatureTask, track_controls: bool, radial_up: bool) -> Self {
        Self {
            task,
            telemetry: VisitTelemetry {
                controls: track_controls.then(ControlTelemetry::default),
                ..VisitTelemetry::default()
            },
            radial_up,
            prev_sample: None,
            prev_controls: None,
            active_jump: None,
            last_move_sign: 0,
            prev_jump: false,
        }
    }

    fn altitude_and_vy(&self, sample: CreatureTickSample) -> (f32, f32) {
        if self.radial_up {
            let r = sample.position.length();
            if r > 1e-4 {
                let up = sample.position / r;
                (r, sample.velocity.dot(up))
            } else {
                (0.0, sample.velocity.y)
            }
        } else {
            (sample.position.y, sample.velocity.y)
        }
    }

    fn flush_jump(&mut self) {
        let Some(jump) = self.active_jump.take() else {
            return;
        };
        let t = &mut self.telemetry;
        t.ground_jumps += 1;
        if jump.cut_shaved_bl >= PARTIAL_JUMP_SHAVED_BL {
            t.partial_jumps += 1;
        }
        if jump.ceiling_bonked {
            t.ceiling_bonks += 1;
        }
        if jump.reached_apex
            && !jump.ceiling_bonked
            && !jump.ledge_caught
            && !jump.wall_kicked
            && !jump.blast_knocked
        {
            let rise_bl = ((jump.max_alt - jump.takeoff_alt).max(0.0) / jump.body_len) as f64;
            t.pure_apex_rises_bl.push(rise_bl);
        }
    }

    fn finalize_totals(&mut self, wall_jumps: u32, wall_slide_ticks: u32, blast_knocks: u32) {
        self.telemetry.wall_jumps = self.telemetry.wall_jumps.max(u64::from(wall_jumps));
        self.telemetry.wall_slide_ticks = self
            .telemetry
            .wall_slide_ticks
            .max(u64::from(wall_slide_ticks));
        self.telemetry.blast_knocks = self.telemetry.blast_knocks.max(u64::from(blast_knocks));
    }

    fn record(&mut self, sample: CreatureTickSample, controls: Option<DuckControls>) {
        let body_len_f32 = (2.0 * sample.radius).max(1e-4);
        let body_len = f64::from(body_len_f32);
        let (cur_alt, cur_vy) = self.altitude_and_vy(sample);

        if let Some(prev) = self.prev_sample {
            let (prev_alt, prev_vy) = self.altitude_and_vy(prev);
            let wall_kicked_this_tick = sample.wall_jumps > prev.wall_jumps;
            let blast_knocked_this_tick = sample.blast_knocks > prev.blast_knocks;
            self.telemetry.horizontal_travel_bl +=
                f64::from((sample.position.x - prev.position.x).abs()) / body_len;
            self.telemetry.vertical_travel_bl +=
                f64::from((sample.position.y - prev.position.y).abs()) / body_len;

            if let Some(jump) = self.active_jump.as_mut() {
                if wall_kicked_this_tick || blast_knocked_this_tick {
                    if !jump.reached_apex {
                        jump.wall_kicked |= wall_kicked_this_tick;
                        jump.blast_knocked |= blast_knocked_this_tick;
                    }
                    self.flush_jump();
                } else {
                    jump.max_alt = jump.max_alt.max(cur_alt);
                    if sample.ledge_attached {
                        jump.ledge_caught = true;
                    } else if !sample.grounded && prev_vy > 2.2 && cur_vy <= 0.15 {
                        // Under 18 m/s² gravity, a 0.5 jump cut from >2.2 m/s leaves >=0.8 m/s,
                        // so a single-tick slam to <=0.15 m/s while airborne is an overhead bonk.
                        jump.ceiling_bonked = true;
                    } else if !jump.cut_applied
                        && !sample.grounded
                        && prev_vy > 1.2
                        && cur_vy > 0.15
                        && cur_vy < prev_vy * 0.65
                        && (prev_vy - cur_vy) > 0.75
                        && self.prev_controls.is_none_or(|c| !c.jump)
                    {
                        let shaved_m = 0.75 * prev_vy * prev_vy / (2.0 * SURFACE_GRAVITY_M_S2);
                        jump.cut_shaved_bl = shaved_m / jump.body_len;
                        jump.cut_applied = true;
                    }
                    if prev_vy > 0.0
                        && cur_vy <= 0.0
                        && !sample.grounded
                        && !sample.ledge_attached
                        && !jump.ceiling_bonked
                    {
                        jump.reached_apex = true;
                    }
                    if (sample.grounded && cur_vy <= 0.5) || sample.ledge_attached {
                        self.flush_jump();
                    }
                }
            }

            if self.active_jump.is_none()
                && !wall_kicked_this_tick
                && !blast_knocked_this_tick
                && !prev.ledge_attached
                && !sample.ledge_attached
                && cur_vy > 2.0 * body_len_f32
                && (cur_vy - prev_vy) > 2.0 * body_len_f32
            {
                self.active_jump = Some(ActiveJump {
                    takeoff_alt: prev_alt,
                    max_alt: prev_alt.max(cur_alt),
                    body_len: body_len_f32,
                    cut_shaved_bl: 0.0,
                    cut_applied: false,
                    ceiling_bonked: false,
                    ledge_caught: false,
                    wall_kicked: false,
                    blast_knocked: false,
                    reached_apex: false,
                });
            }
        }
        self.prev_sample = Some(sample);
        if let Some(ctrl) = controls {
            self.prev_controls = Some(ctrl);
        }

        let t = &mut self.telemetry;
        t.active_ticks += 1;
        if !sample.grounded {
            t.airborne_ticks += 1;
        }
        if sample.ledge_attached {
            t.ledge_ticks += 1;
        }
        t.wall_jumps = t.wall_jumps.max(u64::from(sample.wall_jumps));
        t.wall_slide_ticks = t.wall_slide_ticks.max(u64::from(sample.wall_slide_ticks));
        t.blast_knocks = t.blast_knocks.max(u64::from(sample.blast_knocks));
        t.speed_x_bl_sum += f64::from(sample.velocity.x.abs()) / body_len;
        let dx_goal = sample.goal.x - sample.position.x;
        let goal_far = dx_goal.abs() > sample.radius;
        if goal_far {
            t.goal_far_ticks += 1;
            if sample.velocity.x * dx_goal.signum() > sample.radius * 0.5 {
                t.vel_goal_aligned_ticks += 1;
            }
        }

        if let (Some(ctrl), Some(c)) = (controls, t.controls.as_mut()) {
            c.decisions += 1;
            let mv = f64::from(ctrl.move_milli) / 1000.0;
            c.abs_move_sum += mv.abs();
            c.signed_move_sum += mv;
            let sign = if ctrl.move_milli >= MOVE_ACTIVE_MILLI {
                1_i8
            } else if ctrl.move_milli <= -MOVE_ACTIVE_MILLI {
                -1_i8
            } else {
                0_i8
            };
            if creature_task::is_left_move_active(self.task, ctrl.move_milli) {
                c.left_move_decisions += 1;
            }
            if sign == 0 {
                c.neutral_decisions += 1;
            } else {
                if self.last_move_sign != 0 && self.last_move_sign != sign {
                    c.direction_flips += 1;
                }
                self.last_move_sign = sign;
            }
            if goal_far {
                c.goal_far_decisions += 1;
                if sign != 0 {
                    if f32::from(sign) * dx_goal > 0.0 {
                        c.goal_push_decisions += 1;
                    } else {
                        c.goal_oppose_decisions += 1;
                    }
                }
            }
            if ctrl.run {
                c.run_decisions += 1;
            }
            if ctrl.jump {
                c.jump_decisions += 1;
            }
            if ctrl.dive {
                c.dive_decisions += 1;
            }
            if ctrl.jump && !self.prev_jump {
                c.jump_presses += 1;
                if sample.grounded || sample.ledge_attached {
                    c.grounded_jump_presses += 1;
                }
            }
            self.prev_jump = ctrl.jump;
        }
    }

    fn finish(mut self) -> VisitTelemetry {
        self.flush_jump();
        self.telemetry
    }
}

/// Aggregates paired `[left_door, right_door]` visits into a [`BehaviorProfile`].
pub fn aggregate_behavior(pairs: &[[ProfiledVisit; 2]]) -> BehaviorProfile {
    let mut episodes = 0_usize;
    let mut exits = 0_usize;
    let mut left_exits = 0_usize;
    let mut left_total = 0_usize;
    let mut right_exits = 0_usize;
    let mut right_total = 0_usize;
    let mut both_doors_exited = 0_usize;
    let mut falls = 0_usize;
    let mut timeouts = 0_usize;
    let mut exit_seconds = Vec::new();
    let mut crossings_sum = 0_u64;
    let mut gaps_sum = 0_u64;
    let mut landings_sum = 0_u64;
    let mut failure_leg_counts = BTreeMap::new();

    let mut active_ticks = 0_u64;
    let mut airborne_ticks = 0_u64;
    let mut ledge_ticks = 0_u64;
    let mut wall_jumps = 0_u64;
    let mut wall_slide_ticks = 0_u64;
    let mut blast_knocks = 0_u64;
    let mut speed_x_bl_sum = 0.0_f64;
    let mut vel_goal_aligned = 0_u64;
    let mut goal_far_ticks = 0_u64;
    let mut horiz_travel_sum = 0.0_f64;
    let mut vert_travel_sum = 0.0_f64;
    let mut ground_jumps = 0_u64;
    let mut partial_jumps = 0_u64;
    let mut ceiling_bonks = 0_u64;
    let mut pure_apex_rises_bl = Vec::new();

    let mut any_controls = false;
    let mut decisions = 0_u64;
    let mut abs_move_sum = 0.0_f64;
    let mut signed_move_sum = 0.0_f64;
    let mut left_signed_sum = 0.0_f64;
    let mut left_decisions = 0_u64;
    let mut right_signed_sum = 0.0_f64;
    let mut right_decisions = 0_u64;
    let mut goal_far_decisions = 0_u64;
    let mut goal_push_decisions = 0_u64;
    let mut goal_oppose_decisions = 0_u64;
    let mut neutral_decisions = 0_u64;
    let mut direction_flips = 0_u64;
    let mut run_decisions = 0_u64;
    let mut jump_decisions = 0_u64;
    let mut dive_decisions = 0_u64;
    let mut left_move_decisions = 0_u64;
    let mut jump_presses = 0_u64;
    let mut clear_jump_presses = 0_u64;
    let mut clear_control_episodes = 0_u64;
    let mut grounded_jump_presses = 0_u64;

    for pair in pairs {
        if pair
            .iter()
            .all(|pv| pv.visit.progress.outcome == Some(ClockDuckOutcome::Exited))
        {
            both_doors_exited += 1;
        }
        for pv in pair {
            episodes += 1;
            let p = pv.visit.progress;
            let right = pv.visit.case.entrance_right();
            if right {
                right_total += 1;
            } else {
                left_total += 1;
            }
            match p.outcome {
                Some(ClockDuckOutcome::Exited) => {
                    exits += 1;
                    if right {
                        right_exits += 1;
                    } else {
                        left_exits += 1;
                    }
                    exit_seconds.push(p.tick as f64 / TICKS_PER_SECOND);
                }
                Some(ClockDuckOutcome::Fell) => {
                    falls += 1;
                    *failure_leg_counts.entry(p.crossings).or_insert(0) += 1;
                }
                Some(ClockDuckOutcome::TimedOut | ClockDuckOutcome::Dismissed) | None => {
                    timeouts += 1;
                    *failure_leg_counts.entry(p.crossings).or_insert(0) += 1;
                }
            }
            crossings_sum += u64::from(p.crossings);
            gaps_sum += u64::from(p.cleared);
            landings_sum += u64::from(p.landings);

            let t = &pv.telemetry;
            active_ticks += t.active_ticks;
            airborne_ticks += t.airborne_ticks;
            ledge_ticks += t.ledge_ticks;
            wall_jumps += t.wall_jumps;
            wall_slide_ticks += t.wall_slide_ticks;
            blast_knocks += t.blast_knocks;
            speed_x_bl_sum += t.speed_x_bl_sum;
            vel_goal_aligned += t.vel_goal_aligned_ticks;
            goal_far_ticks += t.goal_far_ticks;
            horiz_travel_sum += t.horizontal_travel_bl;
            vert_travel_sum += t.vertical_travel_bl;
            ground_jumps += t.ground_jumps;
            partial_jumps += t.partial_jumps;
            ceiling_bonks += t.ceiling_bonks;
            pure_apex_rises_bl.extend_from_slice(&t.pure_apex_rises_bl);

            if let Some(c) = &t.controls {
                any_controls = true;
                decisions += c.decisions;
                abs_move_sum += c.abs_move_sum;
                signed_move_sum += c.signed_move_sum;
                if right {
                    right_signed_sum += c.signed_move_sum;
                    right_decisions += c.decisions;
                } else {
                    left_signed_sum += c.signed_move_sum;
                    left_decisions += c.decisions;
                }
                goal_far_decisions += c.goal_far_decisions;
                goal_push_decisions += c.goal_push_decisions;
                goal_oppose_decisions += c.goal_oppose_decisions;
                neutral_decisions += c.neutral_decisions;
                direction_flips += c.direction_flips;
                run_decisions += c.run_decisions;
                jump_decisions += c.jump_decisions;
                dive_decisions += c.dive_decisions;
                left_move_decisions += c.left_move_decisions;
                jump_presses += c.jump_presses;
                if p.outcome == Some(ClockDuckOutcome::Exited) {
                    clear_jump_presses += c.jump_presses;
                    clear_control_episodes += 1;
                }
                grounded_jump_presses += c.grounded_jump_presses;
            }
        }
    }

    let ratio = |num: f64, den: f64| if den > 0.0 { num / den } else { 0.0 };
    let active_seconds = active_ticks as f64 / TICKS_PER_SECOND;
    let fitness = duck_recipe::merged(pairs.iter().map(|p| [p[0].visit.score, p[1].visit.score]));
    let controls = any_controls.then(|| ControlProfile {
        mean_abs_move: ratio(abs_move_sum, decisions as f64),
        mean_signed_move: ratio(signed_move_sum, decisions as f64),
        left_door_signed_move: ratio(left_signed_sum, left_decisions as f64),
        right_door_signed_move: ratio(right_signed_sum, right_decisions as f64),
        goal_push_fraction: ratio(goal_push_decisions as f64, goal_far_decisions as f64),
        goal_oppose_fraction: ratio(goal_oppose_decisions as f64, goal_far_decisions as f64),
        neutral_move_fraction: ratio(neutral_decisions as f64, decisions as f64),
        direction_flip_hz: ratio(direction_flips as f64, active_seconds),
        run_fraction: ratio(run_decisions as f64, decisions as f64),
        jump_fraction: ratio(jump_decisions as f64, decisions as f64),
        dive_fraction: ratio(dive_decisions as f64, decisions as f64),
        jump_press_hz: ratio(jump_presses as f64, active_seconds),
        grounded_jump_fraction: ratio(grounded_jump_presses as f64, jump_presses as f64),
        jumps_per_visit: ratio(jump_presses as f64, episodes as f64),
        jumps_per_clear: ratio(clear_jump_presses as f64, clear_control_episodes as f64),
        left_move_fraction: ratio(left_move_decisions as f64, decisions as f64),
    });

    let (apex_rise_bl_p10, apex_rise_bl_p50, apex_rise_bl_p90) = if pure_apex_rises_bl.is_empty() {
        (None, None, None)
    } else {
        pure_apex_rises_bl.sort_by(f64::total_cmp);
        (
            Some(percentile_sorted(&pure_apex_rises_bl, 0.10)),
            Some(percentile_sorted(&pure_apex_rises_bl, 0.50)),
            Some(percentile_sorted(&pure_apex_rises_bl, 0.90)),
        )
    };

    BehaviorProfile {
        episodes,
        pairs: pairs.len(),
        exits,
        exit_rate: ratio(exits as f64, episodes as f64),
        left_door_exits: left_exits,
        left_door_episodes: left_total,
        left_door_exit_rate: ratio(left_exits as f64, left_total as f64),
        right_door_exits: right_exits,
        right_door_episodes: right_total,
        right_door_exit_rate: ratio(right_exits as f64, right_total as f64),
        both_doors_exited,
        both_doors_rate: ratio(both_doors_exited as f64, pairs.len() as f64),
        falls,
        fall_rate: ratio(falls as f64, episodes as f64),
        timeouts,
        timeout_rate: ratio(timeouts as f64, episodes as f64),
        median_exit_seconds: median(&exit_seconds),
        mean_crossings: ratio(crossings_sum as f64, episodes as f64),
        mean_gaps_cleared: ratio(gaps_sum as f64, episodes as f64),
        mean_landings: ratio(landings_sum as f64, episodes as f64),
        failure_leg_counts,
        fitness,
        airborne_fraction: ratio(airborne_ticks as f64, active_ticks as f64),
        ledge_fraction: ratio(ledge_ticks as f64, active_ticks as f64),
        wall_jumps,
        wall_jumps_per_visit: ratio(wall_jumps as f64, episodes as f64),
        wall_slide_fraction: ratio(wall_slide_ticks as f64, active_ticks as f64),
        blast_knocks,
        blast_knocks_per_visit: ratio(blast_knocks as f64, episodes as f64),
        mean_speed_x_bl_s: ratio(speed_x_bl_sum, active_ticks as f64),
        vel_goal_aligned_fraction: ratio(vel_goal_aligned as f64, goal_far_ticks as f64),
        mean_horizontal_travel_bl: ratio(horiz_travel_sum, episodes as f64),
        mean_vertical_travel_bl: ratio(vert_travel_sum, episodes as f64),
        ground_jumps,
        partial_jump_fraction: ratio(partial_jumps as f64, ground_jumps as f64),
        ceiling_bonk_fraction: ratio(ceiling_bonks as f64, ground_jumps as f64),
        apex_rise_bl_p10,
        apex_rise_bl_p50,
        apex_rise_bl_p90,
        controls,
    }
}

/// Computes raw actor outputs `[move, jump, run, dive]` on every probe observation
/// and on-manifold permutation sensitivity for each of the seven sensory pathways.
///
/// Note: observations captured from [`Reference::Scripted`] rollouts have neutral
/// (`0.0`) previous-control channels (`self_goal[27..31]`), so `PrevControls`
/// sensitivity depends on the neural share reported in
/// [`AnalysisReport::probe_neural_observations`].
pub fn analyze_sensory_sensitivity(
    genome: &C3Genome,
    probes: &[CreatureObservation],
) -> Result<(Vec<Vec<f32>>, SensoryProfile), String> {
    analyze_sensory_sensitivity_with_states(genome, probes, &[])
}

/// Computes raw actor outputs (4 for standard profiles, 6 for Ship) on every probe
/// `(observation, state)` pair and on-manifold permutation sensitivity across
/// all eight pathways (including carried leaky-recurrent [`SensoryPathway::Memory`]).
pub fn analyze_sensory_sensitivity_with_states(
    genome: &C3Genome,
    probes: &[CreatureObservation],
    probe_states: &[C3State],
) -> Result<(Vec<Vec<f32>>, SensoryProfile), String> {
    let neutral_state = C3State::default();
    let state_at = |i: usize| probe_states.get(i).unwrap_or(&neutral_state);
    let mut action_count = genome
        .action_count()
        .clamp(1, spacewars_ai::c3::MAX_ACTIONS);
    let raw: Vec<Vec<f32>> = probes
        .iter()
        .enumerate()
        .map(|(i, obs)| {
            genome
                .infer_actions_with_state(obs, state_at(i))
                .map(|(out, count)| {
                    action_count = count.clamp(1, spacewars_ai::c3::MAX_ACTIONS);
                    out[..action_count].to_vec()
                })
                .map_err(|e| e.to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;
    let m = probes.len();
    let shift = (m / 2).max(1);
    let mut pathways = Vec::with_capacity(SensoryPathway::ALL.len());
    let mut scratch = CreatureObservation::default();

    let senses = genome.binding().senses.as_str();
    for pathway in SensoryPathway::ALL {
        let mut head_sum = vec![0.0_f64; action_count];
        for (i, obs) in probes.iter().enumerate() {
            let (alt, _) = if pathway == SensoryPathway::Memory {
                let alt_state = if m >= 2 {
                    state_at((i + shift) % m)
                } else {
                    &neutral_state
                };
                genome
                    .infer_actions_with_state(obs, alt_state)
                    .map_err(|e| e.to_string())?
            } else {
                scratch.clone_from(obs);
                if m >= 2 {
                    pathway.substitute_for_senses(&mut scratch, &probes[(i + shift) % m], senses);
                } else {
                    pathway.zero_for_senses(&mut scratch, senses);
                }
                genome
                    .infer_actions_with_state(&scratch, state_at(i))
                    .map_err(|e| e.to_string())?
            };
            for a in 0..action_count {
                head_sum[a] += f64::from((raw[i][a] - alt[a]).abs());
            }
        }
        let denom = m.max(1) as f64;
        let per_action: Vec<f64> = head_sum.into_iter().map(|s| s / denom).collect();
        let mean_l1 = per_action.iter().sum::<f64>() / action_count as f64;
        pathways.push(PathwaySensitivity {
            pathway,
            mean_l1,
            per_action,
        });
    }

    Ok((raw, SensoryProfile { pathways }))
}

fn average_sensory_profiles(profiles: &[SensoryProfile]) -> SensoryProfile {
    let count = profiles.len().max(1) as f64;
    let width = profiles
        .first()
        .and_then(|p| p.pathways.first())
        .map_or(4, |pw| pw.per_action.len())
        .max(1);
    let pathways = SensoryPathway::ALL
        .into_iter()
        .enumerate()
        .map(|(idx, pathway)| {
            let mut per_action = vec![0.0_f64; width];
            for profile in profiles {
                for (dst, &val) in per_action.iter_mut().zip(&profile.pathways[idx].per_action) {
                    *dst += val;
                }
            }
            for slot in &mut per_action {
                *slot /= count;
            }
            let mean_l1 = per_action.iter().sum::<f64>() / width as f64;
            PathwaySensitivity {
                pathway,
                mean_l1,
                per_action,
            }
        })
        .collect();
    SensoryProfile { pathways }
}

fn check_cancelled(cancel: Option<&AtomicBool>) -> Result<(), String> {
    if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        Err(ANALYSIS_CANCELLED.into())
    } else {
        Ok(())
    }
}

fn summarize_memory_dynamics(
    genome: &C3Genome,
    pairs: &[[ProfiledVisit; 2]],
) -> Vec<MemoryUnitDynamics> {
    let mut total = MemoryDynamicsAccum::default();
    for pair in pairs {
        for pv in pair {
            if let Some(acc) = &pv.memory {
                total.ticks = total.ticks.saturating_add(acc.ticks);
                for u in 0..RECURRENT_UNITS {
                    total.gate_sum[u] += acc.gate_sum[u];
                    total.gate_min[u] = total.gate_min[u].min(acc.gate_min[u]);
                    total.gate_max[u] = total.gate_max[u].max(acc.gate_max[u]);
                    total.log_keep_sum[u] += acc.log_keep_sum[u];
                    total.act_sum[u] += acc.act_sum[u];
                    total.act_sq_sum[u] += acc.act_sq_sum[u];
                    total.sign_flips[u] = total.sign_flips[u].saturating_add(acc.sign_flips[u]);
                }
            }
        }
    }
    if total.ticks == 0 {
        return Vec::new();
    }
    let stats = genome.recurrent_unit_stats();
    let ticks_f = total.ticks as f64;
    let step_seconds = f64::from(DECISION_TICKS) / 60.0;
    let active_seconds = ticks_f * step_seconds;
    let ln2 = std::f64::consts::LN_2;
    (0..RECURRENT_UNITS)
        .map(|unit| {
            let (gate_bias, fusion2_weight_rms) = stats[unit];
            let mean_gate = total.gate_sum[unit] / ticks_f;
            let mean_log_keep = total.log_keep_sum[unit] / ticks_f;
            let full_open_log = libm::log1p(-0.999_999_f64);
            let effective_half_life_s = if mean_log_keep <= full_open_log + 1e-6 {
                0.0
            } else if mean_log_keep < -1e-6 {
                (-ln2 / mean_log_keep) * step_seconds
            } else {
                999.0
            };
            MemoryUnitDynamics {
                unit,
                gate_bias,
                mean_gate,
                gate_min: total.gate_min[unit],
                gate_max: total.gate_max[unit],
                effective_half_life_s,
                activation_rms: (total.act_sq_sum[unit] / ticks_f).sqrt(),
                mean_activation: total.act_sum[unit] / ticks_f,
                sign_flip_hz: if active_seconds > 0.0 {
                    total.sign_flips[unit] as f64 / active_seconds
                } else {
                    0.0
                },
                fusion2_weight_rms,
            }
        })
        .collect()
}

/// Evaluates one or more training runs side-by-side on identical training-disjoint
/// held-out courses and a shared set of probe observations.
pub fn analyze_runs(
    directories: &[PathBuf],
    config: &AnalysisConfig,
    pool: Option<&EpisodePool>,
) -> Result<AnalysisReport, String> {
    analyze_runs_cancellable(directories, config, pool, None).map(|bundle| bundle.report)
}

/// Like [`analyze_runs`], but supports cooperative cancellation between
/// evaluation batches and returns the evaluated genomes alongside the report.
pub fn analyze_runs_cancellable(
    directories: &[PathBuf],
    config: &AnalysisConfig,
    pool: Option<&EpisodePool>,
    cancel: Option<&AtomicBool>,
) -> Result<AnalyzedRunBundle, String> {
    if directories.is_empty() {
        return Err("Provide at least one training run directory to analyze".into());
    }
    config.validate()?;
    check_cancelled(cancel)?;
    let mut snapshots = Vec::with_capacity(directories.len());
    for dir in directories {
        check_cancelled(cancel)?;
        snapshots.push(Trainer::read_snapshot_cancellable(dir, cancel)?);
    }

    let suite_patterns = resolve_suite_patterns(&snapshots, config.suite);
    let suite_task = suite_patterns
        .first()
        .map_or(CreatureTask::ClockDuck, |p| p.task());
    let external_rom = resolve_external_rom_for_snapshots(suite_task, &snapshots)?;
    let gym_transfer_rom = if snapshots
        .iter()
        .any(|s| s.config.task == CreatureTask::NesSmbGym)
    {
        if suite_task == CreatureTask::NesSmbGym {
            external_rom.clone()
        } else {
            resolve_external_rom_for_snapshots(CreatureTask::NesSmbGym, &snapshots)?
        }
    } else {
        None
    };
    let cases_by_pattern: Vec<(CoursePattern, Vec<[CreatureCase; 2]>)> = suite_patterns
        .iter()
        .copied()
        .map(|pattern| {
            (
                pattern,
                creature_task::qualification_cases(
                    pattern.task(),
                    config.seed,
                    config.cases_per_pattern,
                    &[pattern],
                ),
            )
        })
        .collect();
    let all_cases: Vec<[CreatureCase; 2]> = cases_by_pattern
        .iter()
        .flat_map(|(_, pairs)| pairs.iter().copied())
        .collect();
    let obs_stride = choose_obs_stride(all_cases.len(), config.probe_observations);

    // 1. Reference baselines (scripted + random) on the exact suite.
    check_cancelled(cancel)?;
    let scripted_pairs = eval_reference_suite(
        &all_cases,
        Reference::Scripted,
        Some(obs_stride),
        external_rom.as_ref(),
        pool,
        cancel,
    )?;
    check_cancelled(cancel)?;
    let random_pairs = eval_reference_suite(
        &all_cases,
        Reference::Random,
        None,
        external_rom.as_ref(),
        pool,
        cancel,
    )?;
    let scripted = aggregate_behavior(&scripted_pairs);
    let random = aggregate_behavior(&random_pairs);

    // 2. Collect unique genomes needed across untrained baselines, champions,
    //    sampled archive checkpoints, and sampled breeding populations.
    check_cancelled(cancel)?;
    let untrained_binding = creature_task::binding_for_task(suite_task);
    let untrained_genomes: Vec<Arc<C3Genome>> = (0..config.untrained_count)
        .map(|slot| {
            Arc::new(C3Genome::random_for_binding(
                config.seed.wrapping_add(UNTRAINED_SEED_MIX),
                slot,
                untrained_binding.clone(),
            ))
        })
        .collect();

    struct RunPlan {
        label: String,
        snapshot: RunSnapshot,
        sampled_archive: Vec<(Champion, Arc<C3Genome>)>,
        sampled_population: Vec<PopulationMember>,
        champion_genome: Option<Arc<C3Genome>>,
    }

    let mut unique_genomes: BTreeMap<String, Arc<C3Genome>> = BTreeMap::new();
    let mut probe_genome_ids: Vec<String> = Vec::new();
    for genome in &untrained_genomes {
        unique_genomes
            .entry(genome.id().to_owned())
            .or_insert_with(|| Arc::clone(genome));
    }

    let labels = unique_run_labels(&snapshots);
    let mut plans = Vec::with_capacity(snapshots.len());
    for (snapshot, label) in snapshots.into_iter().zip(labels) {
        let champion_genome = snapshot.champion.as_ref().map(|(_, g)| Arc::clone(g));
        if let Some(champ) = &champion_genome {
            let id = champ.id().to_owned();
            unique_genomes
                .entry(id.clone())
                .or_insert_with(|| Arc::clone(champ));
            if !probe_genome_ids.contains(&id) {
                probe_genome_ids.push(id);
            }
        } else if let Some(first) = snapshot.population.first() {
            let id = first.genome.id().to_owned();
            if !probe_genome_ids.contains(&id) {
                probe_genome_ids.push(id);
            }
        }
        let sampled_archive = if config.archive_points == 0 {
            Vec::new()
        } else {
            sample_indices(snapshot.archive.len(), config.archive_points)
                .into_iter()
                .map(|i| snapshot.archive[i].clone())
                .collect()
        };
        for (_, g) in &sampled_archive {
            unique_genomes
                .entry(g.id().to_owned())
                .or_insert_with(|| Arc::clone(g));
        }
        let sampled_population: Vec<PopulationMember> =
            sample_indices(snapshot.population.len(), config.population_sample)
                .into_iter()
                .map(|i| snapshot.population[i].clone())
                .collect();
        for member in &sampled_population {
            unique_genomes
                .entry(member.genome.id().to_owned())
                .or_insert_with(|| Arc::clone(&member.genome));
        }
        plans.push(RunPlan {
            label,
            snapshot,
            sampled_archive,
            sampled_population,
            champion_genome,
        });
    }

    // 3. Batch-evaluate every unique genome across all suite cases in one pool pass.
    check_cancelled(cancel)?;
    let genome_list: Vec<(String, Arc<C3Genome>)> = unique_genomes.into_iter().collect();
    let probe_set_ids: std::collections::HashSet<&str> =
        probe_genome_ids.iter().map(String::as_str).collect();
    let champion_ids: std::collections::HashSet<&str> = plans
        .iter()
        .filter_map(|p| p.champion_genome.as_deref().map(C3Genome::id))
        .collect();
    let flat_cases: Vec<CreatureCase> = all_cases.iter().flatten().copied().collect();
    let cases_per_genome = flat_cases.len();

    let mut tasks: Vec<(usize, CreatureCase, Option<u64>, bool)> =
        Vec::with_capacity(genome_list.len() * cases_per_genome);
    for (g_idx, (id, _)) in genome_list.iter().enumerate() {
        let stride = probe_set_ids.contains(id.as_str()).then_some(obs_stride);
        let track_mem = champion_ids.contains(id.as_str());
        for &case in &flat_cases {
            tasks.push((g_idx, case, stride, track_mem));
        }
    }
    let eval_results: Vec<Result<ProfiledVisit, EvolutionError>> = match pool {
        Some(pool) => pool.map(&tasks, |&(g_idx, case, stride, track_mem)| {
            if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                return Err(EvolutionError(ANALYSIS_CANCELLED.into()));
            }
            run_profiled_model_with_options(
                case,
                &genome_list[g_idx].1,
                stride,
                C3Lesion::None,
                track_mem,
                external_rom.clone(),
            )
        }),
        None => tasks
            .iter()
            .map(|&(g_idx, case, stride, track_mem)| {
                if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                    return Err(EvolutionError(ANALYSIS_CANCELLED.into()));
                }
                run_profiled_model_with_options(
                    case,
                    &genome_list[g_idx].1,
                    stride,
                    C3Lesion::None,
                    track_mem,
                    external_rom.clone(),
                )
            })
            .collect(),
    };
    check_cancelled(cancel)?;
    let mut visit_iter = eval_results.into_iter();
    let mut pairs_by_genome: HashMap<String, Vec<[ProfiledVisit; 2]>> =
        HashMap::with_capacity(genome_list.len());
    let mut behavior_by_genome: HashMap<String, BehaviorProfile> =
        HashMap::with_capacity(genome_list.len());
    for (id, _) in &genome_list {
        let mut pairs = Vec::with_capacity(all_cases.len());
        for _ in 0..all_cases.len() {
            let left = visit_iter
                .next()
                .expect("left visit")
                .map_err(|e| e.to_string())?;
            let right = visit_iter
                .next()
                .expect("right visit")
                .map_err(|e| e.to_string())?;
            pairs.push([left, right]);
        }
        behavior_by_genome.insert(id.clone(), aggregate_behavior(&pairs));
        pairs_by_genome.insert(id.clone(), pairs);
    }

    // 4. Build one deterministic shared probe `(observation, state)` set from scripted + run champions.
    let mut candidate_probes: Vec<(bool, CreatureObservation, C3State)> = Vec::new();
    for pair in &scripted_pairs {
        for pv in pair {
            candidate_probes.extend(
                pv.observations
                    .iter()
                    .cloned()
                    .map(|obs| (false, obs, C3State::default())),
            );
        }
    }
    for id in &probe_genome_ids {
        if let Some(pairs) = pairs_by_genome.get(id) {
            for pair in pairs {
                for pv in pair {
                    for (idx, obs) in pv.observations.iter().enumerate() {
                        let st = pv.probe_states.get(idx).copied().unwrap_or_default();
                        candidate_probes.push((true, obs.clone(), st));
                    }
                }
            }
        }
    }
    let mut probe_neural_observations = 0_usize;
    let mut probe_scripted_observations = 0_usize;
    let mut probes = Vec::with_capacity(config.probe_observations);
    let mut probe_states = Vec::with_capacity(config.probe_observations);
    for i in sample_indices(candidate_probes.len(), config.probe_observations) {
        let (is_neural, obs, st) = &candidate_probes[i];
        if *is_neural {
            probe_neural_observations += 1;
        } else {
            probe_scripted_observations += 1;
        }
        probes.push(obs.clone());
        probe_states.push(*st);
    }

    // 5. Sensory sensitivity & raw probe actions for every unique genome needed.
    check_cancelled(cancel)?;
    type SensoryEval = Result<(Vec<Vec<f32>>, SensoryProfile), String>;
    let sensory_results: Vec<SensoryEval> = match pool {
        Some(pool) => pool.map(&genome_list, |(_, genome)| {
            check_cancelled(cancel)?;
            analyze_sensory_sensitivity_with_states(genome, &probes, &probe_states)
        }),
        None => genome_list
            .iter()
            .map(|(_, genome)| {
                check_cancelled(cancel)?;
                analyze_sensory_sensitivity_with_states(genome, &probes, &probe_states)
            })
            .collect(),
    };
    check_cancelled(cancel)?;
    let mut raw_actions_by_genome: HashMap<String, Vec<Vec<f32>>> =
        HashMap::with_capacity(genome_list.len());
    let mut sensory_by_genome: HashMap<String, SensoryProfile> =
        HashMap::with_capacity(genome_list.len());
    for ((id, _), res) in genome_list.iter().zip(sensory_results) {
        let (raw, sensory) = res?;
        raw_actions_by_genome.insert(id.clone(), raw);
        sensory_by_genome.insert(id.clone(), sensory);
    }

    // 6. Aggregate untrained baseline across the K random genomes.
    let mut pooled_untrained_pairs = Vec::with_capacity(untrained_genomes.len() * all_cases.len());
    let mut untrained_exit_rates = Vec::with_capacity(untrained_genomes.len());
    let mut untrained_sensory_list = Vec::with_capacity(untrained_genomes.len());
    for genome in &untrained_genomes {
        let id = genome.id();
        untrained_exit_rates.push(behavior_by_genome[id].exit_rate);
        untrained_sensory_list.push(sensory_by_genome[id].clone());
        pooled_untrained_pairs.extend(pairs_by_genome[id].iter().cloned());
    }
    let untrained = aggregate_behavior(&pooled_untrained_pairs);
    let untrained_sensory = average_sensory_profiles(&untrained_sensory_list);
    let untrained_layer_rms = mean_layer_rms(&untrained_genomes);

    // 7. Optional full curriculum generalization ladder when analyzing tiered runs under `--suite auto`.
    check_cancelled(cancel)?;
    let any_tiered_run = plans.iter().any(|p| is_tiered_run(&p.snapshot));
    let expected_tiers = suite_task.curriculum_tiers();
    let full_ladder_in_suite = expected_tiers.iter().all(|t| suite_patterns.contains(t));
    let ladder_data =
        if any_tiered_run && !full_ladder_in_suite && config.suite == AnalysisSuite::Auto {
            let champ_genomes: Vec<Arc<C3Genome>> = plans
                .iter()
                .filter_map(|p| p.champion_genome.clone())
                .collect();
            Some(evaluate_tier_ladder(
                suite_task,
                config.seed,
                config.cases_per_pattern,
                &untrained_genomes,
                &champ_genomes,
                external_rom.as_ref(),
                pool,
                cancel,
            )?)
        } else {
            None
        };

    // 7a. For any analyzed `NesSmbGym` run (independent of suite or directory order),
    // evaluate zero-shot transfer on unseen unmodified World 1 (`1-1..1-4`).
    // Default analysis (`cases_per_pattern >= 4`) tests all 8 pairs = all 16 distinct
    // SMB1 start delays (`0..15`) with zero collisions; smaller test configs scale down.
    check_cancelled(cancel)?;
    let gym_champs: Vec<Arc<C3Genome>> = plans
        .iter()
        .filter(|p| p.snapshot.config.task == CreatureTask::NesSmbGym)
        .filter_map(|p| p.champion_genome.clone())
        .collect();
    let transfer_pairs = if config.cases_per_pattern >= 4 {
        8
    } else {
        config.cases_per_pattern.clamp(1, 8)
    };
    let real_smb_transfer_data = if !gym_champs.is_empty() {
        use crate::nes_training::NesSmbCase;
        use engine_common::NesSmbCoursePattern;
        let real_patterns = [
            NesSmbCoursePattern::Smb1_1,
            NesSmbCoursePattern::Smb1_2,
            NesSmbCoursePattern::Smb1_3,
            NesSmbCoursePattern::Smb1_4,
        ];
        let real_stages: Vec<CoursePattern> = real_patterns
            .iter()
            .map(|&p| CoursePattern::NesSmb(p))
            .collect();
        let delay_seeds =
            crate::nes_training::smb::smb_delay_covering_seeds(config.seed, transfer_pairs);
        let tier_cases: Vec<Vec<[CreatureCase; 2]>> = real_patterns
            .iter()
            .map(|&p| {
                delay_seeds
                    .iter()
                    .map(|&s| {
                        [
                            CreatureCase::NesSmb(NesSmbCase::seeded(s, p, false)),
                            CreatureCase::NesSmb(NesSmbCase::seeded(s, p, true)),
                        ]
                    })
                    .collect()
            })
            .collect();
        Some(evaluate_tier_cases_ladder(
            real_stages,
            tier_cases,
            transfer_pairs,
            &untrained_genomes,
            &gym_champs,
            gym_transfer_rom.as_ref(),
            pool,
            cancel,
        )?)
    } else {
        None
    };

    // 7b. Optional closed-loop whole-episode champion lesion knockouts.
    check_cancelled(cancel)?;
    let lesions_by_genome: HashMap<String, Vec<LesionReportRow>> = if config.include_lesions {
        let mut unique_champs: BTreeMap<String, Arc<C3Genome>> = BTreeMap::new();
        for plan in &plans {
            if let Some(champ) = &plan.champion_genome {
                unique_champs
                    .entry(champ.id().to_owned())
                    .or_insert_with(|| Arc::clone(champ));
            }
        }
        let champ_list: Vec<(String, Arc<C3Genome>)> = unique_champs.into_iter().collect();
        let mut lesion_tasks: Vec<(usize, C3Lesion, CreatureCase)> =
            Vec::with_capacity(champ_list.len() * C3Lesion::KNOCKOUTS.len() * flat_cases.len());
        for (c_idx, _) in champ_list.iter().enumerate() {
            for lesion in C3Lesion::KNOCKOUTS {
                for &case in &flat_cases {
                    lesion_tasks.push((c_idx, lesion, case));
                }
            }
        }
        let lesion_results: Vec<Result<ProfiledVisit, EvolutionError>> = match pool {
            Some(pool) => pool.map(&lesion_tasks, |&(c_idx, lesion, case)| {
                if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                    return Err(EvolutionError(ANALYSIS_CANCELLED.into()));
                }
                run_profiled_model_with_options(
                    case,
                    &champ_list[c_idx].1,
                    None,
                    lesion,
                    false,
                    external_rom.clone(),
                )
            }),
            None => lesion_tasks
                .iter()
                .map(|&(c_idx, lesion, case)| {
                    if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                        return Err(EvolutionError(ANALYSIS_CANCELLED.into()));
                    }
                    run_profiled_model_with_options(
                        case,
                        &champ_list[c_idx].1,
                        None,
                        lesion,
                        false,
                        external_rom.clone(),
                    )
                })
                .collect(),
        };
        check_cancelled(cancel)?;
        let mut iter = lesion_results.into_iter();
        let mut out = HashMap::with_capacity(champ_list.len());
        for (id, _) in &champ_list {
            let mut rows = Vec::with_capacity(C3Lesion::KNOCKOUTS.len());
            for lesion in C3Lesion::KNOCKOUTS {
                let mut pairs = Vec::with_capacity(all_cases.len());
                for _ in 0..all_cases.len() {
                    let left = iter
                        .next()
                        .expect("left lesion")
                        .map_err(|e| e.to_string())?;
                    let right = iter
                        .next()
                        .expect("right lesion")
                        .map_err(|e| e.to_string())?;
                    pairs.push([left, right]);
                }
                rows.push(LesionReportRow {
                    lesion,
                    behavior: aggregate_behavior(&pairs),
                });
            }
            out.insert(id.clone(), rows);
        }
        out
    } else {
        HashMap::new()
    };

    // 8. Assemble each run's detailed analysis.
    check_cancelled(cancel)?;
    let mut runs = Vec::with_capacity(plans.len());
    for plan in &plans {
        let snap = &plan.snapshot;
        let graduations: Vec<(u32, u8, u8)> = snap
            .history
            .iter()
            .filter_map(|g| {
                g.curriculum_graduation
                    .as_ref()
                    .map(|grad| (g.generation, grad.from_tier, grad.to_tier))
            })
            .collect();
        let champion_generation = snap.champion.as_ref().map(|(c, _)| c.generation);
        let champion_genome_id = plan.champion_genome.as_ref().map(|g| g.id().to_owned());
        let champion = champion_genome_id
            .as_deref()
            .map(|id| behavior_by_genome[id].clone());
        let champion_sensory = champion_genome_id
            .as_deref()
            .map(|id| sensory_by_genome[id].clone());

        let pop_sensory_list: Vec<SensoryProfile> = plan
            .sampled_population
            .iter()
            .map(|m| sensory_by_genome[m.genome.id()].clone())
            .collect();
        let population_mean_sensory =
            (!pop_sensory_list.is_empty()).then(|| average_sensory_profiles(&pop_sensory_list));

        let pop_genomes: Vec<Arc<C3Genome>> = plan
            .sampled_population
            .iter()
            .map(|m| Arc::clone(&m.genome))
            .collect();
        let earliest_archive = snap.archive.first().map(|(_, g)| g.as_ref());
        let layers = build_layer_metrics(
            &untrained_layer_rms,
            plan.champion_genome.as_deref(),
            earliest_archive,
            &pop_genomes,
        );

        let archive_arc: Vec<ArchivePoint> = plan
            .sampled_archive
            .iter()
            .map(|(entry, genome)| ArchivePoint {
                generation: entry.generation,
                genome_id: entry.genome.clone(),
                training_worse_exits: entry.fitness.worse.exits,
                behavior: behavior_by_genome[genome.id()].clone(),
            })
            .collect();

        let population_members: Vec<PopulationMemberReport> = plan
            .sampled_population
            .iter()
            .map(|m| PopulationMemberReport {
                rank: m.rank,
                genome_id: m.genome.id().to_owned(),
                training_worse_exits: m.training_fitness.map(|f| f.worse.exits),
                behavior: behavior_by_genome[m.genome.id()].clone(),
            })
            .collect();

        let population_spread =
            summarize_population_spread(snap.population.len(), &population_members);
        let diversity = compute_diversity(&pop_genomes, &raw_actions_by_genome);
        let archetypes = discover_archetypes(
            &plan.sampled_population,
            &behavior_by_genome,
            &raw_actions_by_genome,
        );

        let tier_ladder = if full_ladder_in_suite {
            build_ladder_from_main_suite(
                &cases_by_pattern,
                plan.champion_genome.as_deref().map(C3Genome::id),
                &untrained_genomes,
                &pairs_by_genome,
                &scripted_pairs,
            )
        } else if is_tiered_run(snap)
            && let (Some(champ_id), Some(ladder)) = (champion_genome_id.as_deref(), &ladder_data)
        {
            ladder.rows_for(champ_id)
        } else {
            Vec::new()
        };

        let (real_smb_transfer, real_smb_transfer_pairs) = if snap.config.task
            == CreatureTask::NesSmbGym
            && let (Some(champ_id), Some(transfer)) =
                (champion_genome_id.as_deref(), &real_smb_transfer_data)
        {
            (transfer.rows_for(champ_id), Some(transfer_pairs))
        } else {
            (Vec::new(), None)
        };

        let mutation_telemetry = summarize_mutation_telemetry(&snap.history);
        let lesions = champion_genome_id
            .as_deref()
            .and_then(|id| lesions_by_genome.get(id))
            .cloned()
            .unwrap_or_default();
        let memory_units = plan
            .champion_genome
            .as_deref()
            .and_then(|champ| {
                pairs_by_genome
                    .get(champ.id())
                    .map(|pairs| summarize_memory_dynamics(champ, pairs))
            })
            .unwrap_or_default();

        runs.push(RunAnalysis {
            directory: snap.directory.display().to_string(),
            label: plan.label.clone(),
            run_id: snap.run_id.clone(),
            completed: snap.completed,
            curriculum_tier: snap.curriculum_tier,
            active_patterns: snap.effective_config.case_mix.clone(),
            auto_curriculum: snap.config.auto_curriculum,
            phase: snap.phase,
            graduations,
            champion_generation,
            champion_genome_id,
            champion,
            champion_sensory,
            population_mean_sensory,
            layers,
            archive_arc,
            population_spread,
            diversity,
            archetypes,
            population_members,
            tier_ladder,
            real_smb_transfer,
            real_smb_transfer_pairs,
            mutation_telemetry,
            lesions,
            memory_units,
        });
    }

    // 9. Cross-run pairwise comparisons when >= 2 runs are supplied.
    let mut comparisons = Vec::new();
    for i in 0..plans.len() {
        for j in (i + 1)..plans.len() {
            let a = &plans[i];
            let b = &plans[j];
            let (champ_w, champ_a, champ_heads) =
                match (a.champion_genome.as_deref(), b.champion_genome.as_deref()) {
                    (Some(ga), Some(gb)) => {
                        let (mean, heads) = action_disagreement(
                            &raw_actions_by_genome[ga.id()],
                            &raw_actions_by_genome[gb.id()],
                        );
                        (Some(ga.distance(gb)), Some(mean), Some(heads))
                    }
                    _ => (None, None, None),
                };
            let (between_w, between_a) = cross_population_distance(
                &a.sampled_population,
                &b.sampled_population,
                &raw_actions_by_genome,
            );
            comparisons.push(PairwiseRunComparison {
                a_label: a.label.clone(),
                b_label: b.label.clone(),
                champion_weight_distance: champ_w,
                champion_action_disagreement: champ_a,
                champion_action_disagreement_per_head: champ_heads,
                between_population_weight_distance: between_w,
                between_population_action_disagreement: between_a,
            });
        }
    }

    let report = AnalysisReport {
        recipe: creature_task::recipe_id(suite_task).into(),
        scoring: creature_task::score_id(suite_task).into(),
        decision_ticks: DECISION_TICKS,
        seed: config.seed,
        suite_patterns,
        cases_per_pattern: config.cases_per_pattern,
        total_pairs: all_cases.len(),
        probe_observations: probes.len(),
        probe_neural_observations,
        probe_scripted_observations,
        untrained_count: config.untrained_count,
        untrained,
        untrained_exit_rates,
        untrained_sensory,
        scripted,
        random,
        runs,
        comparisons,
    };
    let genomes: HashMap<String, Arc<C3Genome>> = genome_list.into_iter().collect();
    Ok(AnalyzedRunBundle { report, genomes })
}

fn is_tiered_run(snap: &RunSnapshot) -> bool {
    snap.config.auto_curriculum
        || snap
            .effective_config
            .case_mix
            .iter()
            .any(|p| p.curriculum_tier().is_some())
}

fn resolve_suite_patterns(snapshots: &[RunSnapshot], suite: AnalysisSuite) -> Vec<CoursePattern> {
    match suite {
        AnalysisSuite::Pattern(p) => vec![p],
        AnalysisSuite::Curriculum2d => CreatureTask::ClockDuck.curriculum_tiers(),
        AnalysisSuite::Classic1d => vec![
            CoursePattern::ClockDuck(ClockDuckCoursePattern::Platforms),
            CoursePattern::ClockDuck(ClockDuckCoursePattern::Terraces),
            CoursePattern::ClockDuck(ClockDuckCoursePattern::TwoJump),
            CoursePattern::ClockDuck(ClockDuckCoursePattern::Shortcut),
            CoursePattern::ClockDuck(ClockDuckCoursePattern::Parkour),
        ],
        AnalysisSuite::ClockCrow => CreatureTask::ClockCrow.curriculum_tiers(),
        AnalysisSuite::ClockTank => CreatureTask::ClockTank.curriculum_tiers(),
        AnalysisSuite::Spaceling => CreatureTask::Spaceling.curriculum_tiers(),
        AnalysisSuite::SpacewarsShip => CreatureTask::SpacewarsShip.curriculum_tiers(),
        AnalysisSuite::NesFalling => CreatureTask::NesFalling.curriculum_tiers(),
        AnalysisSuite::NesSmb => CreatureTask::NesSmb.curriculum_tiers(),
        AnalysisSuite::NesSmbGym => CreatureTask::NesSmbGym.curriculum_tiers(),
        AnalysisSuite::NesContra => CreatureTask::NesContra.curriculum_tiers(),
        AnalysisSuite::NesSmb2 => CreatureTask::NesSmb2.curriculum_tiers(),
        AnalysisSuite::NesBubbleBobble => CreatureTask::NesBubbleBobble.curriculum_tiers(),
        AnalysisSuite::NesSmb3 => CreatureTask::NesSmb3.curriculum_tiers(),
        AnalysisSuite::NesLifeForce => CreatureTask::NesLifeForce.curriculum_tiers(),
        AnalysisSuite::Auto => {
            let task = snapshots
                .first()
                .map_or(CreatureTask::ClockDuck, |s| s.config.task);
            let candidates: Vec<CoursePattern> = match task {
                CreatureTask::ClockDuck => ClockDuckCoursePattern::ALL
                    .into_iter()
                    .map(CoursePattern::ClockDuck)
                    .collect(),
                CreatureTask::ClockCrow
                | CreatureTask::ClockTank
                | CreatureTask::Spaceling
                | CreatureTask::SpacewarsShip
                | CreatureTask::NesFalling
                | CreatureTask::NesSmb
                | CreatureTask::NesSmbGym
                | CreatureTask::NesContra
                | CreatureTask::NesSmb2
                | CreatureTask::NesBubbleBobble
                | CreatureTask::NesSmb3
                | CreatureTask::NesLifeForce => task.curriculum_tiers(),
            };
            let mut present = Vec::new();
            for pattern in candidates {
                if snapshots
                    .iter()
                    .any(|s| s.effective_config.case_mix.contains(&pattern))
                {
                    present.push(pattern);
                }
            }
            if present.is_empty() {
                vec![task.default_pattern()]
            } else {
                present
            }
        }
    }
}

fn unique_run_labels(snapshots: &[RunSnapshot]) -> Vec<String> {
    let base: Vec<String> = snapshots
        .iter()
        .map(|s| {
            s.directory
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|n| !n.is_empty())
                .unwrap_or(&s.run_id[..8])
                .to_owned()
        })
        .collect();
    let mut counts: HashMap<String, usize> = HashMap::new();
    for label in &base {
        *counts.entry(label.clone()).or_insert(0) += 1;
    }
    base.into_iter()
        .enumerate()
        .map(|(idx, label)| {
            if counts.get(&label).copied().unwrap_or(0) > 1 {
                format!("{label}#{}", idx + 1)
            } else {
                label
            }
        })
        .collect()
}

fn choose_obs_stride(total_pairs: usize, target_probes: usize) -> u64 {
    let total_visits = (total_pairs * 2).max(1) as u64;
    // Aim for ~4x headroom across episodes before even subsampling to `target_probes`.
    let per_visit_target = ((target_probes as u64) * 4).div_ceil(total_visits).max(4);
    (600 / per_visit_target).clamp(5, 30)
}

fn sample_indices(len: usize, sample: usize) -> Vec<usize> {
    if len == 0 {
        return Vec::new();
    }
    if sample == 0 || sample >= len {
        return (0..len).collect();
    }
    if sample == 1 {
        return vec![0];
    }
    let mut out = Vec::with_capacity(sample);
    for i in 0..sample {
        let idx = i * (len - 1) / (sample - 1);
        if out.last().copied() != Some(idx) {
            out.push(idx);
        }
    }
    out
}

/// Resolves and verifies the external NES cartridge image for `NesSmb` /
/// `NesContra` / `NesSmb2` / `NesBubbleBobble` analysis runs directly from the
/// snapshots' recorded `rom_path` and `rom_identity` so library callers (remote
/// Insights, auto-analyze, local UI) never bypass ROM identity verification or
/// fall back to an incompatible revision.
fn resolve_external_rom_for_snapshots(
    suite_task: CreatureTask,
    snapshots: &[RunSnapshot],
) -> Result<Option<Arc<engine_nes::CartridgeImage>>, String> {
    if !matches!(
        suite_task,
        CreatureTask::NesSmb
            | CreatureTask::NesSmbGym
            | CreatureTask::NesContra
            | CreatureTask::NesSmb2
            | CreatureTask::NesBubbleBobble
            | CreatureTask::NesSmb3
            | CreatureTask::NesLifeForce
    ) {
        return Ok(None);
    }
    let mut expected_identity: Option<&str> = None;
    let mut saved_rom_path: Option<&std::path::Path> = None;
    let rom_matches_suite = |task: CreatureTask| {
        task == suite_task
            || (matches!(suite_task, CreatureTask::NesSmb | CreatureTask::NesSmbGym)
                && matches!(task, CreatureTask::NesSmb | CreatureTask::NesSmbGym))
    };
    for snap in snapshots {
        if !rom_matches_suite(snap.config.task) {
            continue;
        }
        if let Some(id) = snap.config.rom_identity.as_deref() {
            if let Some(prev) = expected_identity
                && prev != id
            {
                return Err(format!(
                    "Cannot analyze {} runs with differing recorded ROM identities ({prev} vs {id})",
                    suite_task.label()
                ));
            }
            expected_identity = Some(id);
        }
        if saved_rom_path.is_none()
            && let Some(path) = snap.config.rom_path.as_deref()
        {
            saved_rom_path = Some(path);
        }
    }
    let rom = match suite_task {
        CreatureTask::NesSmb => {
            crate::nes_training::smb::resolve_rom_for_run(None, saved_rom_path, expected_identity)?
        }
        CreatureTask::NesSmbGym => crate::nes_training::smb::resolve_gym_rom_for_run(
            None,
            saved_rom_path,
            expected_identity,
        )?,
        CreatureTask::NesContra => crate::nes_training::contra::resolve_rom_for_run(
            None,
            saved_rom_path,
            expected_identity,
        )?,
        CreatureTask::NesSmb2 => {
            crate::nes_training::smb2::resolve_rom_for_run(None, saved_rom_path, expected_identity)?
        }
        CreatureTask::NesBubbleBobble => crate::nes_training::bubble_bobble::resolve_rom_for_run(
            None,
            saved_rom_path,
            expected_identity,
        )?,
        CreatureTask::NesSmb3 => {
            crate::nes_training::smb3::resolve_rom_for_run(None, saved_rom_path, expected_identity)?
        }
        CreatureTask::NesLifeForce => crate::nes_training::life_force::resolve_rom_for_run(
            None,
            saved_rom_path,
            expected_identity,
        )?,
        _ => unreachable!(),
    };
    Ok(Some(rom))
}

fn eval_reference_suite(
    cases: &[[CreatureCase; 2]],
    policy: Reference,
    capture_obs_stride: Option<u64>,
    external_rom: Option<&Arc<engine_nes::CartridgeImage>>,
    pool: Option<&EpisodePool>,
    cancel: Option<&AtomicBool>,
) -> Result<Vec<[ProfiledVisit; 2]>, String> {
    check_cancelled(cancel)?;
    let flat: Vec<CreatureCase> = cases.iter().flatten().copied().collect();
    let visits: Vec<Result<ProfiledVisit, EvolutionError>> = match pool {
        Some(pool) => pool.map(&flat, |&case| {
            if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                return Err(EvolutionError(ANALYSIS_CANCELLED.into()));
            }
            run_profiled_reference_with_rom(case, policy, capture_obs_stride, external_rom.cloned())
        }),
        None => flat
            .into_iter()
            .map(|case| {
                if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                    return Err(EvolutionError(ANALYSIS_CANCELLED.into()));
                }
                run_profiled_reference_with_rom(
                    case,
                    policy,
                    capture_obs_stride,
                    external_rom.cloned(),
                )
            })
            .collect(),
    };
    check_cancelled(cancel)?;
    let mut iter = visits.into_iter();
    let mut pairs = Vec::with_capacity(cases.len());
    while let Some(left) = iter.next() {
        let right = iter.next().expect("paired visits");
        pairs.push([
            left.map_err(|e| e.to_string())?,
            right.map_err(|e| e.to_string())?,
        ]);
    }
    Ok(pairs)
}

struct LadderData {
    tiers: Vec<CoursePattern>,
    untrained_exit_rate: Vec<f64>,
    scripted_exit_rate: Vec<f64>,
    champion_profiles: HashMap<String, Vec<BehaviorProfile>>,
}

impl LadderData {
    fn rows_for(&self, champ_id: &str) -> Vec<TierLadderRow> {
        let Some(profiles) = self.champion_profiles.get(champ_id) else {
            return Vec::new();
        };
        self.tiers
            .iter()
            .enumerate()
            .map(|(i, &pattern)| {
                let p = &profiles[i];
                TierLadderRow {
                    pattern,
                    champion_exit_rate: p.exit_rate,
                    champion_both_doors_rate: p.both_doors_rate,
                    champion_fall_rate: p.fall_rate,
                    champion_median_exit_seconds: p.median_exit_seconds,
                    untrained_exit_rate: self.untrained_exit_rate[i],
                    scripted_exit_rate: self.scripted_exit_rate[i],
                }
            })
            .collect()
    }
}

#[allow(clippy::too_many_arguments)]
fn evaluate_tier_ladder(
    task: CreatureTask,
    seed: u64,
    cases_per_pattern: usize,
    untrained: &[Arc<C3Genome>],
    champions: &[Arc<C3Genome>],
    external_rom: Option<&Arc<engine_nes::CartridgeImage>>,
    pool: Option<&EpisodePool>,
    cancel: Option<&AtomicBool>,
) -> Result<LadderData, String> {
    evaluate_pattern_ladder(
        task,
        task.curriculum_tiers(),
        seed,
        cases_per_pattern,
        untrained,
        champions,
        external_rom,
        pool,
        cancel,
    )
}

#[allow(clippy::too_many_arguments)]
fn evaluate_pattern_ladder(
    task: CreatureTask,
    tiers: Vec<CoursePattern>,
    seed: u64,
    cases_per_pattern: usize,
    untrained: &[Arc<C3Genome>],
    champions: &[Arc<C3Genome>],
    external_rom: Option<&Arc<engine_nes::CartridgeImage>>,
    pool: Option<&EpisodePool>,
    cancel: Option<&AtomicBool>,
) -> Result<LadderData, String> {
    let tier_cases: Vec<Vec<[CreatureCase; 2]>> = tiers
        .iter()
        .map(|&p| creature_task::qualification_cases(task, seed, cases_per_pattern, &[p]))
        .collect();
    evaluate_tier_cases_ladder(
        tiers,
        tier_cases,
        cases_per_pattern,
        untrained,
        champions,
        external_rom,
        pool,
        cancel,
    )
}

#[allow(clippy::too_many_arguments)]
fn evaluate_tier_cases_ladder(
    tiers: Vec<CoursePattern>,
    tier_cases: Vec<Vec<[CreatureCase; 2]>>,
    pairs_per_tier: usize,
    untrained: &[Arc<C3Genome>],
    champions: &[Arc<C3Genome>],
    external_rom: Option<&Arc<engine_nes::CartridgeImage>>,
    pool: Option<&EpisodePool>,
    cancel: Option<&AtomicBool>,
) -> Result<LadderData, String> {
    check_cancelled(cancel)?;
    let all_flat: Vec<CreatureCase> = tier_cases
        .iter()
        .flat_map(|pairs| pairs.iter().flatten().copied())
        .collect();

    let mut unique: BTreeMap<String, Arc<C3Genome>> = BTreeMap::new();
    for g in untrained.iter().chain(champions.iter()) {
        unique
            .entry(g.id().to_owned())
            .or_insert_with(|| Arc::clone(g));
    }
    let genomes: Vec<(String, Arc<C3Genome>)> = unique.into_iter().collect();

    let scripted_all = eval_reference_suite(
        &tier_cases.iter().flatten().copied().collect::<Vec<_>>(),
        Reference::Scripted,
        None,
        external_rom,
        pool,
        cancel,
    )?;
    let scripted_exit_rate: Vec<f64> = scripted_all
        .chunks_exact(pairs_per_tier)
        .map(|chunk| aggregate_behavior(chunk).exit_rate)
        .collect();

    check_cancelled(cancel)?;
    let mut tasks: Vec<(usize, CreatureCase)> = Vec::with_capacity(genomes.len() * all_flat.len());
    for g_idx in 0..genomes.len() {
        for &case in &all_flat {
            tasks.push((g_idx, case));
        }
    }
    let results: Vec<Result<ProfiledVisit, EvolutionError>> = match pool {
        Some(pool) => pool.map(&tasks, |&(g_idx, case)| {
            if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                return Err(EvolutionError(ANALYSIS_CANCELLED.into()));
            }
            run_profiled_model_with_options(
                case,
                &genomes[g_idx].1,
                None,
                C3Lesion::None,
                false,
                external_rom.cloned(),
            )
        }),
        None => tasks
            .iter()
            .map(|&(g_idx, case)| {
                if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                    return Err(EvolutionError(ANALYSIS_CANCELLED.into()));
                }
                run_profiled_model_with_options(
                    case,
                    &genomes[g_idx].1,
                    None,
                    C3Lesion::None,
                    false,
                    external_rom.cloned(),
                )
            })
            .collect(),
    };
    check_cancelled(cancel)?;
    let mut iter = results.into_iter();
    let mut by_genome: HashMap<String, Vec<BehaviorProfile>> = HashMap::new();
    for (id, _) in &genomes {
        let mut per_tier = Vec::with_capacity(tiers.len());
        for _ in 0..tiers.len() {
            let mut pairs = Vec::with_capacity(pairs_per_tier);
            for _ in 0..pairs_per_tier {
                let left = iter.next().expect("left").map_err(|e| e.to_string())?;
                let right = iter.next().expect("right").map_err(|e| e.to_string())?;
                pairs.push([left, right]);
            }
            per_tier.push(aggregate_behavior(&pairs));
        }
        by_genome.insert(id.clone(), per_tier);
    }

    let untrained_exit_rate: Vec<f64> = (0..tiers.len())
        .map(|t| {
            let sum: f64 = untrained
                .iter()
                .map(|g| by_genome[g.id()][t].exit_rate)
                .sum();
            sum / untrained.len().max(1) as f64
        })
        .collect();

    Ok(LadderData {
        tiers,
        untrained_exit_rate,
        scripted_exit_rate,
        champion_profiles: by_genome,
    })
}

fn build_ladder_from_main_suite(
    cases_by_pattern: &[(CoursePattern, Vec<[CreatureCase; 2]>)],
    champion_id: Option<&str>,
    untrained: &[Arc<C3Genome>],
    pairs_by_genome: &HashMap<String, Vec<[ProfiledVisit; 2]>>,
    scripted_pairs: &[[ProfiledVisit; 2]],
) -> Vec<TierLadderRow> {
    let Some(champ_id) = champion_id else {
        return Vec::new();
    };
    let Some(champ_all) = pairs_by_genome.get(champ_id) else {
        return Vec::new();
    };
    let mut offset = 0_usize;
    let mut rows = Vec::new();
    for (pattern, cases) in cases_by_pattern {
        let len = cases.len();
        if pattern.curriculum_tier().is_some() {
            let champ = aggregate_behavior(&champ_all[offset..offset + len]);
            let scripted = aggregate_behavior(&scripted_pairs[offset..offset + len]);
            let untrained_rate = untrained
                .iter()
                .map(|g| {
                    aggregate_behavior(&pairs_by_genome[g.id()][offset..offset + len]).exit_rate
                })
                .sum::<f64>()
                / untrained.len().max(1) as f64;
            rows.push(TierLadderRow {
                pattern: *pattern,
                champion_exit_rate: champ.exit_rate,
                champion_both_doors_rate: champ.both_doors_rate,
                champion_fall_rate: champ.fall_rate,
                champion_median_exit_seconds: champ.median_exit_seconds,
                untrained_exit_rate: untrained_rate,
                scripted_exit_rate: scripted.exit_rate,
            });
        }
        offset += len;
    }
    rows
}

fn mean_layer_rms(genomes: &[Arc<C3Genome>]) -> Vec<(String, f64)> {
    let Some(first) = genomes.first() else {
        return Vec::new();
    };
    let mut sums: Vec<(String, f64)> = first.layer_rms();
    for g in &genomes[1..] {
        for (dst, (_, rms)) in sums.iter_mut().zip(g.layer_rms()) {
            dst.1 += rms;
        }
    }
    let n = genomes.len() as f64;
    for (_, sum) in &mut sums {
        *sum /= n;
    }
    sums
}

fn build_layer_metrics(
    untrained_rms: &[(String, f64)],
    champion: Option<&C3Genome>,
    earliest_archive: Option<&C3Genome>,
    population: &[Arc<C3Genome>],
) -> Vec<LayerMetrics> {
    if untrained_rms.is_empty() {
        return Vec::new();
    }
    let champ_rms = champion.map(C3Genome::layer_rms);
    let drift = champion
        .zip(earliest_archive)
        .map(|(c, arch)| c.layer_distance(arch));
    let pop_spread: Option<Vec<f64>> = if population.len() >= 2 {
        let mut sums = vec![0.0_f64; untrained_rms.len()];
        let mut pairs = 0_usize;
        for i in 0..population.len() {
            for j in (i + 1)..population.len() {
                for (dst, (_, d)) in sums
                    .iter_mut()
                    .zip(population[i].layer_distance(&population[j]))
                {
                    *dst += d;
                }
                pairs += 1;
            }
        }
        for s in &mut sums {
            *s /= pairs as f64;
        }
        Some(sums)
    } else {
        None
    };

    untrained_rms
        .iter()
        .enumerate()
        .map(|(idx, (layer, u_rms))| {
            let champion_rms = champ_rms.as_ref().map(|v| v[idx].1);
            let rms_ratio =
                champion_rms.map(|c_rms| if *u_rms > 1e-12 { c_rms / *u_rms } else { 0.0 });
            LayerMetrics {
                layer: layer.clone(),
                untrained_rms: *u_rms,
                champion_rms,
                rms_ratio,
                drift_from_earliest_archive: drift.as_ref().map(|d| d[idx].1),
                population_spread: pop_spread.as_ref().map(|s| s[idx]),
            }
        })
        .collect()
}

fn summarize_mutation_telemetry(
    history: &[crate::trainer::GenerationSummary],
) -> Option<MutationTelemetrySummary> {
    let mut generations_observed = 0u32;
    let mut islands = 1usize;
    let mut migrations = 0u32;
    let mut champion_pins = 0u32;
    let mut total_children = 0u64;
    let mut total_beat = 0u64;
    let mut total_survived = 0u64;
    let mut arm_order: Vec<&'static str> = Vec::new();
    let mut by_arm: BTreeMap<&'static str, (u64, u64, u64, u64, f64)> = BTreeMap::new();

    for summary in history {
        let Some(ms) = &summary.mutation_stats else {
            continue;
        };
        generations_observed += 1;
        islands = ms.islands;
        if ms.migrated {
            migrations += 1;
        }
        if ms.champion_pinned {
            champion_pins += 1;
        }
        let promoted_arm = summary
            .robust
            .as_ref()
            .filter(|r| r.promoted)
            .and(ms.leader_arm)
            .map(|a| a.label());
        for a in &ms.arms {
            let label = a.arm.label();
            if !by_arm.contains_key(label) {
                arm_order.push(label);
            }
            let entry = by_arm.entry(label).or_insert((0, 0, 0, 0, 0.0));
            entry.0 += u64::from(a.children);
            entry.1 += u64::from(a.beat_parent);
            entry.2 += u64::from(a.survived);
            if promoted_arm == Some(label) {
                entry.3 += 1;
            }
            entry.4 = f64::from(a.share);
            total_children += u64::from(a.children);
            total_beat += u64::from(a.beat_parent);
            total_survived += u64::from(a.survived);
        }
    }
    if generations_observed == 0 {
        return None;
    }
    let arms = arm_order
        .into_iter()
        .map(|label| {
            let (children, beat_parent, survived, promotions, latest_share) = by_arm[label];
            let denom = children.max(1) as f64;
            ArmTelemetrySummary {
                arm: label.to_owned(),
                children,
                beat_parent,
                survived,
                promotions,
                beat_parent_rate: if children > 0 {
                    beat_parent as f64 / denom
                } else {
                    0.0
                },
                survived_rate: if children > 0 {
                    survived as f64 / denom
                } else {
                    0.0
                },
                latest_share,
            }
        })
        .collect();
    let denom = total_children.max(1) as f64;
    Some(MutationTelemetrySummary {
        islands,
        generations_observed,
        migrations,
        champion_pins,
        total_children,
        beat_parent_rate: if total_children > 0 {
            total_beat as f64 / denom
        } else {
            0.0
        },
        survived_rate: if total_children > 0 {
            total_survived as f64 / denom
        } else {
            0.0
        },
        arms,
    })
}

fn summarize_population_spread(
    total_population: usize,
    members: &[PopulationMemberReport],
) -> PopulationSpread {
    let extract = |f: fn(&BehaviorProfile) -> f64| -> ScalarSpread {
        let vals: Vec<f64> = members.iter().map(|m| f(&m.behavior)).collect();
        scalar_spread(&vals)
    };
    let ctrl_or_zero = |f: fn(&ControlProfile) -> f64| -> ScalarSpread {
        let vals: Vec<f64> = members
            .iter()
            .map(|m| m.behavior.controls.as_ref().map_or(0.0, f))
            .collect();
        scalar_spread(&vals)
    };
    PopulationSpread {
        total_population,
        evaluated_count: members.len(),
        exiting_members: members.iter().filter(|m| m.behavior.exits > 0).count(),
        both_doors_members: members
            .iter()
            .filter(|m| m.behavior.both_doors_exited > 0)
            .count(),
        exit_rate: extract(|b| b.exit_rate),
        both_doors_rate: extract(|b| b.both_doors_rate),
        fall_rate: extract(|b| b.fall_rate),
        mean_crossings: extract(|b| b.mean_crossings),
        goal_push_fraction: ctrl_or_zero(|c| c.goal_push_fraction),
        run_fraction: ctrl_or_zero(|c| c.run_fraction),
        jump_fraction: ctrl_or_zero(|c| c.jump_fraction),
        jump_press_hz: ctrl_or_zero(|c| c.jump_press_hz),
        grounded_jump_fraction: ctrl_or_zero(|c| c.grounded_jump_fraction),
        jumps_per_visit: ctrl_or_zero(|c| c.jumps_per_visit),
        jumps_per_clear: ctrl_or_zero(|c| c.jumps_per_clear),
        left_move_fraction: ctrl_or_zero(|c| c.left_move_fraction),
        partial_jump_fraction: extract(|b| b.partial_jump_fraction),
        ceiling_bonk_fraction: extract(|b| b.ceiling_bonk_fraction),
        dive_fraction: ctrl_or_zero(|c| c.dive_fraction),
        airborne_fraction: extract(|b| b.airborne_fraction),
        ledge_fraction: extract(|b| b.ledge_fraction),
        wall_jumps_per_visit: extract(|b| b.wall_jumps_per_visit),
        wall_slide_fraction: extract(|b| b.wall_slide_fraction),
        blast_knocks_per_visit: extract(|b| b.blast_knocks_per_visit),
    }
}

fn action_disagreement(a: &[Vec<f32>], b: &[Vec<f32>]) -> (f64, Vec<f64>) {
    let n = a.len().min(b.len());
    let width = a
        .first()
        .zip(b.first())
        .map_or(0, |(va, vb)| va.len().min(vb.len()));
    if n == 0 || width == 0 {
        return (0.0, vec![0.0; width.max(4)]);
    }
    let mut head_sum = vec![0.0_f64; width];
    for (va, vb) in a.iter().zip(b.iter()) {
        for h in 0..width {
            head_sum[h] += f64::from((va[h] - vb[h]).abs());
        }
    }
    let heads: Vec<f64> = head_sum.into_iter().map(|s| s / n as f64).collect();
    let mean = heads.iter().sum::<f64>() / width as f64;
    (mean, heads)
}

fn compute_diversity(
    genomes: &[Arc<C3Genome>],
    raw_actions: &HashMap<String, Vec<Vec<f32>>>,
) -> Option<DiversityMetrics> {
    if genomes.len() < 2 {
        return None;
    }
    let mut weights = Vec::new();
    let mut actions = Vec::new();
    let width = raw_actions
        .get(genomes[0].id())
        .and_then(|v| v.first())
        .map_or(4, Vec::len)
        .max(1);
    let mut head_sums = vec![0.0_f64; width];
    for i in 0..genomes.len() {
        for j in (i + 1)..genomes.len() {
            let w = genomes[i].distance(&genomes[j]);
            let (a, heads) =
                action_disagreement(&raw_actions[genomes[i].id()], &raw_actions[genomes[j].id()]);
            weights.push(w);
            actions.push(a);
            for (dst, &val) in head_sums.iter_mut().zip(&heads) {
                *dst += val;
            }
        }
    }
    let pairs = weights.len();
    let per_head: Vec<f64> = head_sums.into_iter().map(|s| s / pairs as f64).collect();
    Some(DiversityMetrics {
        pairs_compared: pairs,
        weight_distance: scalar_spread(&weights),
        action_disagreement: scalar_spread(&actions),
        action_disagreement_per_head: per_head,
        geno_pheno_correlation: pearson_r(&weights, &actions),
    })
}

fn cross_population_distance(
    a: &[PopulationMember],
    b: &[PopulationMember],
    raw_actions: &HashMap<String, Vec<Vec<f32>>>,
) -> (Option<f64>, Option<f64>) {
    if a.is_empty() || b.is_empty() {
        return (None, None);
    }
    let mut w_sum = 0.0_f64;
    let mut a_sum = 0.0_f64;
    let mut count = 0_usize;
    for ma in a {
        for mb in b {
            w_sum += ma.genome.distance(&mb.genome);
            a_sum +=
                action_disagreement(&raw_actions[ma.genome.id()], &raw_actions[mb.genome.id()]).0;
            count += 1;
        }
    }
    (Some(w_sum / count as f64), Some(a_sum / count as f64))
}

fn discover_archetypes(
    members: &[PopulationMember],
    behaviors: &HashMap<String, BehaviorProfile>,
    raw_actions: &HashMap<String, Vec<Vec<f32>>>,
) -> Option<PopulationArchetypes> {
    if members.is_empty() {
        return None;
    }
    let mut exiting: Vec<&PopulationMember> = members
        .iter()
        .filter(|m| behaviors[m.genome.id()].exits > 0)
        .collect();
    let (pool_label, pool): (String, Vec<&PopulationMember>) = if !exiting.is_empty() {
        exiting.sort_by(|a, b| {
            behaviors[b.genome.id()]
                .fitness
                .cmp(&behaviors[a.genome.id()].fitness)
                .then_with(|| a.rank.cmp(&b.rank))
        });
        ("exiting members".into(), exiting)
    } else {
        let mut ranked: Vec<&PopulationMember> = members.iter().collect();
        ranked.sort_by(|a, b| {
            behaviors[b.genome.id()]
                .fitness
                .cmp(&behaviors[a.genome.id()].fitness)
                .then_with(|| a.rank.cmp(&b.rank))
        });
        let top = ranked.len().div_ceil(4).max(2).min(ranked.len());
        ranked.truncate(top);
        ("top quartile (no exits yet)".into(), ranked)
    };

    let make_entry = |role: &str, m: &PopulationMember| ArchetypeEntry {
        role: role.into(),
        rank: m.rank,
        genome_id: m.genome.id().to_owned(),
        behavior: behaviors[m.genome.id()].clone(),
    };

    let mut entries = Vec::new();
    entries.push(make_entry("best_overall", pool[0]));

    if let Some(&fastest) = pool
        .iter()
        .filter(|m| behaviors[m.genome.id()].median_exit_seconds.is_some())
        .min_by(|a, b| {
            behaviors[a.genome.id()]
                .median_exit_seconds
                .unwrap()
                .total_cmp(&behaviors[b.genome.id()].median_exit_seconds.unwrap())
                .then_with(|| a.rank.cmp(&b.rank))
        })
    {
        entries.push(make_entry("fastest_exiter", fastest));
    }

    if let Some(&jumpiest) = pool.iter().max_by(|a, b| {
        let ja = behaviors[a.genome.id()]
            .controls
            .as_ref()
            .map_or(0.0, |c| c.jump_press_hz);
        let jb = behaviors[b.genome.id()]
            .controls
            .as_ref()
            .map_or(0.0, |c| c.jump_press_hz);
        ja.total_cmp(&jb).then_with(|| b.rank.cmp(&a.rank))
    }) {
        entries.push(make_entry("highest_jump_tempo", jumpiest));
    }

    if let Some(&cautious) = pool.iter().min_by(|a, b| {
        let ba = &behaviors[a.genome.id()];
        let bb = &behaviors[b.genome.id()];
        let ra = ba.controls.as_ref().map_or(1.0, |c| c.run_fraction);
        let rb = bb.controls.as_ref().map_or(1.0, |c| c.run_fraction);
        ba.fall_rate
            .total_cmp(&bb.fall_rate)
            .then_with(|| ra.total_cmp(&rb))
            .then_with(|| a.rank.cmp(&b.rank))
    }) {
        entries.push(make_entry("most_cautious", cautious));
    }

    let mut most_distinct: Option<DistinctPair> = None;
    for i in 0..pool.len() {
        for j in (i + 1)..pool.len() {
            let ma = pool[i];
            let mb = pool[j];
            if ma.genome.id() == mb.genome.id() {
                continue;
            }
            let (disagreement, heads) =
                action_disagreement(&raw_actions[ma.genome.id()], &raw_actions[mb.genome.id()]);
            let better = most_distinct
                .as_ref()
                .is_none_or(|cur| disagreement > cur.action_disagreement);
            if better {
                most_distinct = Some(DistinctPair {
                    a_rank: ma.rank,
                    a_genome_id: ma.genome.id().to_owned(),
                    a_exit_rate: behaviors[ma.genome.id()].exit_rate,
                    b_rank: mb.rank,
                    b_genome_id: mb.genome.id().to_owned(),
                    b_exit_rate: behaviors[mb.genome.id()].exit_rate,
                    weight_distance: ma.genome.distance(&mb.genome),
                    action_disagreement: disagreement,
                    action_disagreement_per_head: heads,
                });
            }
        }
    }

    Some(PopulationArchetypes {
        pool_label,
        pool_size: pool.len(),
        entries,
        most_distinct_pair: most_distinct,
    })
}

fn scalar_spread(values: &[f64]) -> ScalarSpread {
    if values.is_empty() {
        return ScalarSpread {
            min: 0.0,
            q1: 0.0,
            median: 0.0,
            q3: 0.0,
            max: 0.0,
            mean: 0.0,
        };
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let mean = sorted.iter().sum::<f64>() / sorted.len() as f64;
    ScalarSpread {
        min: sorted[0],
        q1: percentile_sorted(&sorted, 0.25),
        median: percentile_sorted(&sorted, 0.50),
        q3: percentile_sorted(&sorted, 0.75),
        max: *sorted.last().unwrap(),
        mean,
    }
}

fn median(values: &[f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    Some(percentile_sorted(&sorted, 0.50))
}

fn percentile_sorted(sorted: &[f64], p: f64) -> f64 {
    if sorted.len() == 1 {
        return sorted[0];
    }
    let pos = p.clamp(0.0, 1.0) * (sorted.len() - 1) as f64;
    let lo = pos.floor() as usize;
    let hi = pos.ceil() as usize;
    if lo == hi {
        sorted[lo]
    } else {
        let t = pos - lo as f64;
        sorted[lo] * (1.0 - t) + sorted[hi] * t
    }
}

fn pearson_r(xs: &[f64], ys: &[f64]) -> Option<f64> {
    if xs.len() < 2 || xs.len() != ys.len() {
        return None;
    }
    let n = xs.len() as f64;
    let mx = xs.iter().sum::<f64>() / n;
    let my = ys.iter().sum::<f64>() / n;
    let mut cov = 0.0_f64;
    let mut vx = 0.0_f64;
    let mut vy = 0.0_f64;
    for (&x, &y) in xs.iter().zip(ys.iter()) {
        let dx = x - mx;
        let dy = y - my;
        cov += dx * dy;
        vx += dx * dx;
        vy += dy * dy;
    }
    let denom = (vx * vy).sqrt();
    (denom > 1e-12).then_some((cov / denom).clamp(-1.0, 1.0))
}
