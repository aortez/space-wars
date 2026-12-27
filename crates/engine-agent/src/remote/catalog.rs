//! Shared cached run catalog scanning Clock duck run directories (managed,
//! live background CLI jobs, and completed/saved runs) into compact dashboard
//! summaries (`RunCardSummary`) without re-reading unchanged history files.

use super::wire::{RemoteRunState, RunCardSummary};
use crate::trainer::{GenerationSummary, Phase, Trainer, WatchedRunState};
use engine_common::{
    ClockDuckCoursePattern, CoursePattern, CreatureTask, SpacelingCoursePattern,
    SpacewarsShipCoursePattern,
};
use std::{
    collections::{BTreeSet, HashMap},
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

const SPARKLINE_POINTS: usize = 36;
const RECENT_BEHAVIOR_WINDOW: usize = 5;

#[derive(Debug, Clone)]
pub struct CatalogEntry {
    pub name: String,
    pub dir: PathBuf,
    pub probe: WatchedRunState,
    pub is_managed: bool,
    pub mtime: SystemTime,
    pub card: RunCardSummary,
}

#[derive(Clone)]
struct CachedHistoryMetrics {
    run_id: String,
    completed: u32,
    phase: Option<Phase>,
    champion_generation: Option<u32>,
    champion_worse_exits: u32,
    champion_better_exits: u32,
    episodes_per_second: f64,
    curriculum_tier: Option<u8>,
    left_exit_rate: Option<f32>,
    right_exit_rate: Option<f32>,
    fall_rate: Option<f32>,
    run_rate: Option<f32>,
    progress_sparkline: Vec<u8>,
}

#[derive(Default)]
pub struct RunCatalog {
    cache: HashMap<PathBuf, CachedHistoryMetrics>,
}

impl RunCatalog {
    pub fn new() -> Self {
        Self::default()
    }

    /// Scans `managed_dir` (if any) plus all `paths` (each either a single run
    /// directory or a parent folder of run subdirectories).
    pub fn scan(
        &mut self,
        managed_dir: Option<&Path>,
        managed_state_override: Option<RemoteRunState>,
        paths: &[PathBuf],
    ) -> Vec<CatalogEntry> {
        let mut seen_dirs: BTreeSet<PathBuf> = BTreeSet::new();
        let mut candidates: Vec<(PathBuf, bool)> = Vec::new();
        let managed_canon = managed_dir.map(canonical_or_owned);

        if let Some(mdir) = managed_dir
            && mdir.join("checkpoint.json").is_file()
        {
            push_unique(mdir, true, &mut seen_dirs, &mut candidates);
        }
        for raw in paths {
            if raw.join("checkpoint.json").is_file() {
                let is_m = managed_canon
                    .as_ref()
                    .is_some_and(|mc| *mc == canonical_or_owned(raw));
                push_unique(raw, is_m, &mut seen_dirs, &mut candidates);
            } else if let Ok(entries) = fs::read_dir(raw) {
                for entry in entries.flatten() {
                    let child = entry.path();
                    if child.is_dir() && child.join("checkpoint.json").is_file() {
                        let is_m = managed_canon
                            .as_ref()
                            .is_some_and(|mc| *mc == canonical_or_owned(&child));
                        push_unique(&child, is_m, &mut seen_dirs, &mut candidates);
                    }
                }
            }
        }

        let mut active_keys = BTreeSet::new();
        let mut raw_entries: Vec<(
            PathBuf,
            bool,
            WatchedRunState,
            SystemTime,
            CachedHistoryMetrics,
        )> = Vec::new();

        for (dir, is_managed) in candidates {
            let Ok(probe) = Trainer::probe_run(&dir) else {
                continue;
            };
            let canon = canonical_or_owned(&dir);
            active_keys.insert(canon.clone());
            let mtime = fs::metadata(dir.join("checkpoint.json"))
                .and_then(|m| m.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            let metrics = self.cached_or_compute(&canon, &dir, &probe);
            raw_entries.push((dir, is_managed, probe, mtime, metrics));
        }

        // Drop cache entries for deleted directories.
        self.cache.retain(|k, _| active_keys.contains(k));

        // Sort: managed first, then live external runs, then newest checkpoint mtime.
        raw_entries.sort_by(|a, b| {
            b.1.cmp(&a.1)
                .then_with(|| b.2.is_live.cmp(&a.2.is_live))
                .then_with(|| b.3.cmp(&a.3))
                .then_with(|| a.0.file_name().cmp(&b.0.file_name()))
        });

        let mut used_names = BTreeSet::new();
        let mut out = Vec::with_capacity(raw_entries.len());
        for (dir, is_managed, probe, mtime, metrics) in raw_entries {
            let base_name = dir
                .file_name()
                .and_then(|s| s.to_str())
                .filter(|s| !s.is_empty())
                .unwrap_or("run")
                .to_string();
            let name = unique_name(base_name, &mut used_names);
            let state = if is_managed {
                managed_state_override.unwrap_or_else(|| classify_probe_state(&probe))
            } else {
                classify_probe_state(&probe)
            };
            let is_live = if is_managed {
                matches!(
                    state,
                    RemoteRunState::Running | RemoteRunState::Pausing | RemoteRunState::Stopping
                )
            } else {
                probe.is_live
            };
            let tier = metrics.curriculum_tier.or_else(|| {
                probe.config.auto_curriculum.then(|| {
                    probe
                        .config
                        .case_mix
                        .iter()
                        .filter_map(|p| p.curriculum_tier())
                        .max()
                        .unwrap_or(0)
                })
            });
            let effective_generations = probe
                .pending
                .as_ref()
                .map_or(probe.config.generations, |(cfg, _)| cfg.generations);
            let card = RunCardSummary {
                name: name.clone(),
                run_id: probe.run_id.clone(),
                task: probe.config.task,
                completed: probe.completed,
                generations: effective_generations,
                is_live,
                is_managed,
                selected: false,
                state,
                seed: probe.config.seed,
                population: probe.config.population,
                cases_per_generation: probe.config.cases_per_generation,
                islands: probe.config.effective_islands(),
                adaptive_mutation: probe.config.adaptive_mutation,
                auto_curriculum: probe.config.auto_curriculum,
                curriculum_tier: tier,
                mix_label: short_mix_label(
                    probe.config.task,
                    &probe.config.case_mix,
                    probe.config.auto_curriculum,
                    tier,
                ),
                phase: metrics.phase,
                champion_generation: metrics.champion_generation,
                champion_worse_exits: metrics.champion_worse_exits,
                champion_better_exits: metrics.champion_better_exits,
                episodes_per_second: metrics.episodes_per_second,
                left_exit_rate: metrics.left_exit_rate,
                right_exit_rate: metrics.right_exit_rate,
                fall_rate: metrics.fall_rate,
                run_rate: metrics.run_rate,
                progress_sparkline: metrics.progress_sparkline,
            };
            out.push(CatalogEntry {
                name,
                dir,
                probe,
                is_managed,
                mtime,
                card,
            });
        }
        out
    }

    fn cached_or_compute(
        &mut self,
        canon: &Path,
        dir: &Path,
        probe: &WatchedRunState,
    ) -> CachedHistoryMetrics {
        if let Some(hit) = self.cache.get(canon)
            && hit.run_id == probe.run_id
            && hit.completed == probe.completed
        {
            return hit.clone();
        }
        let history = Trainer::read_history(dir).unwrap_or_default();
        let computed = summarize_history(&probe.run_id, probe.completed, &history);
        self.cache.insert(canon.to_path_buf(), computed.clone());
        computed
    }
}

pub fn classify_probe_state(probe: &WatchedRunState) -> RemoteRunState {
    let effective_generations = probe
        .pending
        .as_ref()
        .map_or(probe.config.generations, |(cfg, _)| cfg.generations);
    if probe.is_live {
        RemoteRunState::Running
    } else if probe.completed >= effective_generations {
        RemoteRunState::Completed
    } else {
        RemoteRunState::Stopped
    }
}

fn summarize_history(
    run_id: &str,
    completed: u32,
    history: &[GenerationSummary],
) -> CachedHistoryMetrics {
    let last = history.last();
    let recent_start = history.len().saturating_sub(RECENT_BEHAVIOR_WINDOW);
    let recent_beh: Vec<_> = history[recent_start..]
        .iter()
        .filter_map(|g| g.behavior)
        .collect();
    let avg = |f: fn(&crate::trainer::GenerationBehavior) -> f32| -> Option<f32> {
        if recent_beh.is_empty() {
            None
        } else {
            Some(recent_beh.iter().map(f).sum::<f32>() / recent_beh.len() as f32)
        }
    };
    let sparkline = build_progress_sparkline(history, SPARKLINE_POINTS);
    let curriculum_tier = last.and_then(|g| {
        g.curriculum_graduation
            .as_ref()
            .map(|gr| gr.to_tier)
            .or(g.curriculum_tier)
    });
    CachedHistoryMetrics {
        run_id: run_id.to_string(),
        completed,
        phase: last.map(|g| g.phase),
        champion_generation: last.map(|g| g.champion.generation),
        champion_worse_exits: last.map_or(0, |g| g.champion.fitness.worse.exits),
        champion_better_exits: last.map_or(0, |g| g.champion.fitness.better.exits),
        episodes_per_second: last.map_or(0.0, |g| g.episodes_per_second),
        curriculum_tier,
        left_exit_rate: avg(|b| b.left_exit_fraction),
        right_exit_rate: avg(|b| b.right_exit_fraction),
        fall_rate: avg(|b| b.fall_fraction),
        run_rate: avg(|b| b.run_fraction),
        progress_sparkline: sparkline,
    }
}

/// Computes a continuous 0..=100 progress score per generation (matching the
/// Training UI Progress chart: exits + fractional crossing/geodesic progress)
/// and averages into at most `max_points` bins.
fn build_progress_sparkline(history: &[GenerationSummary], max_points: usize) -> Vec<u8> {
    if history.is_empty() || max_points == 0 {
        return Vec::new();
    }
    let raw: Vec<f32> = history.iter().map(continuous_progress_percent).collect();
    if raw.len() <= max_points {
        return raw
            .into_iter()
            .map(|v| v.round().clamp(0.0, 100.0) as u8)
            .collect();
    }
    let mut out = Vec::with_capacity(max_points);
    for i in 0..max_points {
        let start = i * raw.len() / max_points;
        let end = ((i + 1) * raw.len() / max_points)
            .max(start + 1)
            .min(raw.len());
        let mean = raw[start..end].iter().sum::<f32>() / (end - start) as f32;
        out.push(mean.round().clamp(0.0, 100.0) as u8);
    }
    out
}

/// Expected sub-exit legs/checkpoints per visit for continuous progress
/// charts across all creature tasks and curriculum tiers.
pub fn expected_legs_per_visit(
    task: CreatureTask,
    tier: Option<u8>,
    case_mix: &[CoursePattern],
    auto_curriculum: bool,
) -> f64 {
    expected_legs_per_visit_for_batch(task, 1, tier, case_mix, auto_curriculum)
}

fn expected_legs_per_visit_for_batch(
    task: CreatureTask,
    cases: usize,
    tier: Option<u8>,
    case_mix: &[CoursePattern],
    auto_curriculum: bool,
) -> f64 {
    match task {
        CreatureTask::Spaceling => 2.0,
        CreatureTask::ClockCrow => 3.0,
        CreatureTask::ClockTank => 4.0,
        CreatureTask::SpacewarsShip => 3.0,
        CreatureTask::NesFalling => {
            let pattern = tier
                .and_then(engine_common::NesFallingCoursePattern::from_tier)
                .or_else(|| {
                    case_mix.iter().find_map(|p| match p {
                        CoursePattern::NesFalling(f) => Some(*f),
                        _ => None,
                    })
                })
                .unwrap_or(engine_common::NesFallingCoursePattern::FallingSurvive);
            (pattern.visit_ticks() / 300).max(1) as f64
        }
        CreatureTask::NesSmb => {
            const SINGLE_STAGE_LEGS: f64 = 6.25;
            const WORLD1_EXTRA_LEGS: f64 = 18.75; // 25.0 - 6.25
            let cases = cases.max(1);
            if !auto_curriculum {
                let smb_patterns: Vec<engine_common::NesSmbCoursePattern> = case_mix
                    .iter()
                    .filter_map(|p| match p {
                        CoursePattern::NesSmb(s) => Some(*s),
                        _ => None,
                    })
                    .collect();
                if !smb_patterns.is_empty() {
                    let sum: f64 = smb_patterns
                        .iter()
                        .map(|p| {
                            if *p == engine_common::NesSmbCoursePattern::SmbWorld1 {
                                SINGLE_STAGE_LEGS + WORLD1_EXTRA_LEGS
                            } else {
                                SINGLE_STAGE_LEGS
                            }
                        })
                        .sum();
                    return sum / smb_patterns.len() as f64;
                }
            }
            let active_tier = tier.unwrap_or_else(|| {
                case_mix
                    .iter()
                    .filter_map(|p| match p {
                        CoursePattern::NesSmb(s) => Some(s.tier()),
                        _ => None,
                    })
                    .max()
                    .unwrap_or(0)
            });
            let review_slots = if !auto_curriculum || active_tier == 0 || cases < 2 {
                0
            } else if active_tier >= 2 && cases >= 6 {
                (cases / 3).max(2).min(cases - 2)
            } else {
                (cases / 4).max(1).min(cases - 1)
            };
            let primary_slots = cases - review_slots;
            let expected_world1_slots = match active_tier {
                4 => primary_slots as f64,
                5 if review_slots >= 2 => 1.0,
                5 if review_slots == 1 => 1.0 / 5.0,
                t if t >= 6 && review_slots >= 2 => (review_slots - 1) as f64 / f64::from(t - 1),
                t if t >= 6 && review_slots == 1 => 1.0 / f64::from(t),
                _ => 0.0,
            };
            SINGLE_STAGE_LEGS + (expected_world1_slots * WORLD1_EXTRA_LEGS) / cases as f64
        }
        CreatureTask::NesContra => {
            const LEGS_PER_STAGE: f64 = 7.0;
            let tier_legs = |t: u8| {
                let p = engine_common::NesContraCoursePattern::from_tier(t)
                    .unwrap_or(engine_common::NesContraCoursePattern::ContraFullGame);
                f64::from(p.stages_to_clear()) * LEGS_PER_STAGE
            };
            if !auto_curriculum {
                let contra_patterns: Vec<engine_common::NesContraCoursePattern> = case_mix
                    .iter()
                    .filter_map(|p| match p {
                        CoursePattern::NesContra(c) => Some(*c),
                        _ => None,
                    })
                    .collect();
                if !contra_patterns.is_empty() {
                    let sum: f64 = contra_patterns
                        .iter()
                        .map(|p| f64::from(p.stages_to_clear()) * LEGS_PER_STAGE)
                        .sum();
                    return sum / contra_patterns.len() as f64;
                }
                return tier.map_or(LEGS_PER_STAGE, tier_legs);
            }
            let active_tier = tier
                .or_else(|| {
                    case_mix
                        .iter()
                        .filter_map(|p| match p {
                            CoursePattern::NesContra(c) => Some(c.tier()),
                            _ => None,
                        })
                        .max()
                })
                .unwrap_or(0)
                .min((engine_common::NesContraCoursePattern::CURRICULUM.len() - 1) as u8);
            if active_tier == 0 || cases < 2 {
                return tier_legs(active_tier);
            }
            // Match `creature_task::curriculum_slot_tier` exactly so T8 Gauntlet
            // and T9 Full Game account for stratified review slots.
            let review_slots = if active_tier >= 2 && cases >= 6 {
                (cases / 3).max(2).min(cases - 2)
            } else {
                (cases / 4).max(1).min(cases - 1)
            };
            let primary_slots = cases - review_slots;
            let mut total_legs = primary_slots as f64 * tier_legs(active_tier);
            if active_tier == 1 {
                total_legs += review_slots as f64 * tier_legs(0);
            } else if review_slots >= 2 {
                total_legs += tier_legs(active_tier - 1);
                let mean_earlier: f64 =
                    (0..(active_tier - 1)).map(tier_legs).sum::<f64>() / f64::from(active_tier - 1);
                total_legs += (review_slots - 1) as f64 * mean_earlier;
            } else {
                let mean_earlier: f64 =
                    (0..active_tier).map(tier_legs).sum::<f64>() / f64::from(active_tier);
                total_legs += review_slots as f64 * mean_earlier;
            }
            total_legs / cases as f64
        }
        CreatureTask::NesSmb2 => {
            const LEGS_PER_STAGE: f64 = 7.0;
            let tier_legs = |t: u8| {
                let p = engine_common::NesSmb2CoursePattern::from_tier(t)
                    .unwrap_or(engine_common::NesSmb2CoursePattern::Smb2FullGame);
                f64::from(p.stages_to_clear()) * LEGS_PER_STAGE
            };
            if !auto_curriculum {
                let smb2_patterns: Vec<engine_common::NesSmb2CoursePattern> = case_mix
                    .iter()
                    .filter_map(|p| match p {
                        CoursePattern::NesSmb2(c) => Some(*c),
                        _ => None,
                    })
                    .collect();
                if !smb2_patterns.is_empty() {
                    let sum: f64 = smb2_patterns
                        .iter()
                        .map(|p| f64::from(p.stages_to_clear()) * LEGS_PER_STAGE)
                        .sum();
                    return sum / smb2_patterns.len() as f64;
                }
                return tier.map_or(LEGS_PER_STAGE, tier_legs);
            }
            let active_tier = tier
                .or_else(|| {
                    case_mix
                        .iter()
                        .filter_map(|p| match p {
                            CoursePattern::NesSmb2(c) => Some(c.tier()),
                            _ => None,
                        })
                        .max()
                })
                .unwrap_or(0)
                .min((engine_common::NesSmb2CoursePattern::CURRICULUM.len() - 1) as u8);
            if active_tier == 0 || cases < 2 {
                return tier_legs(active_tier);
            }
            // Match `creature_task::curriculum_slot_tier` exactly so T3 World 1
            // (3 stages) and T9 Full Game (20 stages) account for review slots.
            let review_slots = if active_tier >= 2 && cases >= 6 {
                (cases / 3).max(2).min(cases - 2)
            } else {
                (cases / 4).max(1).min(cases - 1)
            };
            let primary_slots = cases - review_slots;
            let mut total_legs = primary_slots as f64 * tier_legs(active_tier);
            if active_tier == 1 {
                total_legs += review_slots as f64 * tier_legs(0);
            } else if review_slots >= 2 {
                total_legs += tier_legs(active_tier - 1);
                let mean_earlier: f64 =
                    (0..(active_tier - 1)).map(tier_legs).sum::<f64>() / f64::from(active_tier - 1);
                total_legs += (review_slots - 1) as f64 * mean_earlier;
            } else {
                let mean_earlier: f64 =
                    (0..active_tier).map(tier_legs).sum::<f64>() / f64::from(active_tier);
                total_legs += review_slots as f64 * mean_earlier;
            }
            total_legs / cases as f64
        }
        CreatureTask::NesBubbleBobble => {
            const LEGS_PER_STAGE: f64 = 4.0;
            let tier_legs = |t: u8| {
                let p = engine_common::NesBubbleBobbleCoursePattern::from_tier(t)
                    .unwrap_or(engine_common::NesBubbleBobbleCoursePattern::BbFullRun);
                f64::from(p.stages_to_clear()) * LEGS_PER_STAGE
            };
            if !auto_curriculum {
                let bb_patterns: Vec<engine_common::NesBubbleBobbleCoursePattern> = case_mix
                    .iter()
                    .filter_map(|p| match p {
                        CoursePattern::NesBubbleBobble(c) => Some(*c),
                        _ => None,
                    })
                    .collect();
                if !bb_patterns.is_empty() {
                    let sum: f64 = bb_patterns
                        .iter()
                        .map(|p| f64::from(p.stages_to_clear()) * LEGS_PER_STAGE)
                        .sum();
                    return sum / bb_patterns.len() as f64;
                }
                return tier.map_or(LEGS_PER_STAGE, tier_legs);
            }
            let active_tier = tier
                .or_else(|| {
                    case_mix
                        .iter()
                        .filter_map(|p| match p {
                            CoursePattern::NesBubbleBobble(c) => Some(c.tier()),
                            _ => None,
                        })
                        .max()
                })
                .unwrap_or(0)
                .min((engine_common::NesBubbleBobbleCoursePattern::CURRICULUM.len() - 1) as u8);
            if active_tier == 0 || cases < 2 {
                return tier_legs(active_tier);
            }
            let review_slots = if active_tier >= 2 && cases >= 6 {
                (cases / 3).max(2).min(cases - 2)
            } else {
                (cases / 4).max(1).min(cases - 1)
            };
            let primary_slots = cases - review_slots;
            let mut total_legs = primary_slots as f64 * tier_legs(active_tier);
            if active_tier == 1 {
                total_legs += review_slots as f64 * tier_legs(0);
            } else if review_slots >= 2 {
                total_legs += tier_legs(active_tier - 1);
                let mean_earlier: f64 =
                    (0..(active_tier - 1)).map(tier_legs).sum::<f64>() / f64::from(active_tier - 1);
                total_legs += (review_slots - 1) as f64 * mean_earlier;
            } else {
                let mean_earlier: f64 =
                    (0..active_tier).map(tier_legs).sum::<f64>() / f64::from(active_tier);
                total_legs += review_slots as f64 * mean_earlier;
            }
            total_legs / cases as f64
        }
        CreatureTask::NesSmb3 => {
            const LEGS_PER_STAGE: f64 = 6.0;
            let tier_legs = |t: u8| {
                let p = engine_common::NesSmb3CoursePattern::from_tier(t)
                    .unwrap_or(engine_common::NesSmb3CoursePattern::Smb3FullGame);
                f64::from(p.stages_to_clear()) * LEGS_PER_STAGE
            };
            if !auto_curriculum {
                let smb3_patterns: Vec<engine_common::NesSmb3CoursePattern> = case_mix
                    .iter()
                    .filter_map(|p| match p {
                        CoursePattern::NesSmb3(c) => Some(*c),
                        _ => None,
                    })
                    .collect();
                if !smb3_patterns.is_empty() {
                    let sum: f64 = smb3_patterns
                        .iter()
                        .map(|p| f64::from(p.stages_to_clear()) * LEGS_PER_STAGE)
                        .sum();
                    return sum / smb3_patterns.len() as f64;
                }
                return tier.map_or(LEGS_PER_STAGE, tier_legs);
            }
            let active_tier = tier
                .or_else(|| {
                    case_mix
                        .iter()
                        .filter_map(|p| match p {
                            CoursePattern::NesSmb3(c) => Some(c.tier()),
                            _ => None,
                        })
                        .max()
                })
                .unwrap_or(0)
                .min((engine_common::NesSmb3CoursePattern::CURRICULUM.len() - 1) as u8);
            if active_tier == 0 || cases < 2 {
                return tier_legs(active_tier);
            }
            let review_slots = if active_tier >= 2 && cases >= 6 {
                (cases / 3).max(2).min(cases - 2)
            } else {
                (cases / 4).max(1).min(cases - 1)
            };
            let primary_slots = cases - review_slots;
            let mut total_legs = primary_slots as f64 * tier_legs(active_tier);
            if active_tier == 1 {
                total_legs += review_slots as f64 * tier_legs(0);
            } else if review_slots >= 2 {
                total_legs += tier_legs(active_tier - 1);
                let mean_earlier: f64 =
                    (0..(active_tier - 1)).map(tier_legs).sum::<f64>() / f64::from(active_tier - 1);
                total_legs += (review_slots - 1) as f64 * mean_earlier;
            } else {
                let mean_earlier: f64 =
                    (0..active_tier).map(tier_legs).sum::<f64>() / f64::from(active_tier);
                total_legs += review_slots as f64 * mean_earlier;
            }
            total_legs / cases as f64
        }
        CreatureTask::NesLifeForce => {
            const LEGS_PER_STAGE: f64 = 4.0;
            let tier_legs = |t: u8| {
                let p = engine_common::NesLifeForceCoursePattern::from_tier(t)
                    .unwrap_or(engine_common::NesLifeForceCoursePattern::LfFullCoop);
                f64::from(p.stages_to_clear()) * LEGS_PER_STAGE
            };
            if !auto_curriculum {
                let lf_patterns: Vec<engine_common::NesLifeForceCoursePattern> = case_mix
                    .iter()
                    .filter_map(|p| match p {
                        CoursePattern::NesLifeForce(c) => Some(*c),
                        _ => None,
                    })
                    .collect();
                if !lf_patterns.is_empty() {
                    let sum: f64 = lf_patterns
                        .iter()
                        .map(|p| f64::from(p.stages_to_clear()) * LEGS_PER_STAGE)
                        .sum();
                    return sum / lf_patterns.len() as f64;
                }
                return tier.map_or(LEGS_PER_STAGE, tier_legs);
            }
            let active_tier = tier
                .or_else(|| {
                    case_mix
                        .iter()
                        .filter_map(|p| match p {
                            CoursePattern::NesLifeForce(c) => Some(c.tier()),
                            _ => None,
                        })
                        .max()
                })
                .unwrap_or(0)
                .min((engine_common::NesLifeForceCoursePattern::CURRICULUM.len() - 1) as u8);
            if active_tier == 0 || cases < 2 {
                return tier_legs(active_tier);
            }
            let review_slots = if active_tier >= 2 && cases >= 6 {
                (cases / 3).max(2).min(cases - 2)
            } else {
                (cases / 4).max(1).min(cases - 1)
            };
            let primary_slots = cases - review_slots;
            let mut total_legs = primary_slots as f64 * tier_legs(active_tier);
            if active_tier == 1 {
                total_legs += review_slots as f64 * tier_legs(0);
            } else if review_slots >= 2 {
                total_legs += tier_legs(active_tier - 1);
                let mean_earlier: f64 =
                    (0..(active_tier - 1)).map(tier_legs).sum::<f64>() / f64::from(active_tier - 1);
                total_legs += (review_slots - 1) as f64 * mean_earlier;
            } else {
                let mean_earlier: f64 =
                    (0..active_tier).map(tier_legs).sum::<f64>() / f64::from(active_tier);
                total_legs += review_slots as f64 * mean_earlier;
            }
            total_legs / cases as f64
        }
        CreatureTask::ClockDuck => {
            let is_2d = auto_curriculum
                || (!case_mix.is_empty() && case_mix.iter().all(|p| p.curriculum_tier().is_some()));
            if is_2d { 4.0 } else { 3.0 }
        }
    }
}

/// Computes normalized `0..=100%` course progress from aggregate visit terms
/// (`[exits, crossings, gaps, gap_reached, progress_milli, ticks]`).
///
/// For `NesFalling`, surviving visits retain their survival stages and
/// `1000`-milli completion in `crossings` / `progress` for coin/life tie-breaks,
/// so those completed-visit contributions are subtracted before computing
/// fractional credit for the remaining non-exiting visits.
pub fn continuous_progress_percent_from_terms(
    task: CreatureTask,
    cases: usize,
    tier: Option<u8>,
    case_mix: &[CoursePattern],
    auto_curriculum: bool,
    terms: [f64; 6],
    partial_cap_fraction: f64,
) -> f64 {
    let cases_usize = cases.max(1);
    let cases = cases_usize as f64;
    let exits = terms[0].clamp(0.0, cases);
    let non_exit = (cases - exits).max(0.0);
    let legs_per_visit =
        expected_legs_per_visit_for_batch(task, cases_usize, tier, case_mix, auto_curriculum);
    let (crossings, progress_milli) = if task == CreatureTask::NesFalling {
        (
            (terms[1] - exits * legs_per_visit).max(0.0),
            (terms[4] - exits * 1000.0).max(0.0),
        )
    } else {
        (terms[1].max(0.0), terms[4].max(0.0))
    };
    let partial_legs = crossings + (progress_milli / 1000.0).clamp(0.0, non_exit);
    let partial = (partial_legs / legs_per_visit).min(non_exit * partial_cap_fraction);
    ((exits + partial) / cases * 100.0).clamp(0.0, 100.0)
}

pub fn continuous_progress_percent(g: &GenerationSummary) -> f32 {
    continuous_progress_percent_from_terms(
        g.config.task,
        g.config.cases_per_generation,
        g.curriculum_tier,
        &g.config.case_mix,
        g.config.auto_curriculum,
        g.best_terms,
        0.95,
    ) as f32
}

fn short_mix_label(
    task: CreatureTask,
    mix: &[CoursePattern],
    auto_curriculum: bool,
    tier_override: Option<u8>,
) -> String {
    if auto_curriculum {
        let tier = tier_override.unwrap_or_else(|| {
            mix.iter()
                .filter_map(|p| p.curriculum_tier())
                .max()
                .unwrap_or(0)
        });
        let name = match task {
            CreatureTask::ClockDuck => match tier {
                0 => "Steps",
                1 => "Overhangs",
                2 => "Forks",
                3 => "Parkour 2D",
                _ => "Dense 2D",
            },
            CreatureTask::ClockCrow => engine_common::ClockCrowCoursePattern::from_tier(tier)
                .unwrap_or(engine_common::ClockCrowCoursePattern::CrowForage)
                .label(),
            CreatureTask::ClockTank => engine_common::ClockTankCoursePattern::from_tier(tier)
                .unwrap_or(engine_common::ClockTankCoursePattern::TankDuel)
                .label(),
            CreatureTask::Spaceling => SpacelingCoursePattern::from_tier(tier)
                .unwrap_or(SpacelingCoursePattern::SpacelingCarry)
                .short_label(),
            CreatureTask::SpacewarsShip => SpacewarsShipCoursePattern::from_tier(tier)
                .unwrap_or(SpacewarsShipCoursePattern::ShipDogfight)
                .label(),
            CreatureTask::NesFalling => engine_common::NesFallingCoursePattern::from_tier(tier)
                .unwrap_or(engine_common::NesFallingCoursePattern::FallingTurbo)
                .short_label(),
            CreatureTask::NesSmb => engine_common::NesSmbCoursePattern::from_tier(tier)
                .unwrap_or(engine_common::NesSmbCoursePattern::SmbFullGame)
                .short_label(),
            CreatureTask::NesContra => engine_common::NesContraCoursePattern::from_tier(tier)
                .unwrap_or(engine_common::NesContraCoursePattern::ContraFullGame)
                .short_label(),
            CreatureTask::NesSmb2 => engine_common::NesSmb2CoursePattern::from_tier(tier)
                .unwrap_or(engine_common::NesSmb2CoursePattern::Smb2FullGame)
                .short_label(),
            CreatureTask::NesBubbleBobble => {
                engine_common::NesBubbleBobbleCoursePattern::from_tier(tier)
                    .unwrap_or(engine_common::NesBubbleBobbleCoursePattern::BbFullRun)
                    .short_label()
            }
            CreatureTask::NesSmb3 => engine_common::NesSmb3CoursePattern::from_tier(tier)
                .unwrap_or(engine_common::NesSmb3CoursePattern::Smb3FullGame)
                .short_label(),
            CreatureTask::NesLifeForce => engine_common::NesLifeForceCoursePattern::from_tier(tier)
                .unwrap_or(engine_common::NesLifeForceCoursePattern::LfFullCoop)
                .short_label(),
        };
        return match task {
            CreatureTask::ClockDuck => format!("T{tier} {name}"),
            CreatureTask::ClockCrow => format!("CR T{tier} {name}"),
            CreatureTask::ClockTank => format!("TK T{tier} {name}"),
            CreatureTask::Spaceling => format!("SL T{tier} {name}"),
            CreatureTask::SpacewarsShip => format!("SH T{tier} {name}"),
            CreatureTask::NesFalling => format!("NES T{tier} {name}"),
            CreatureTask::NesSmb => format!("SMB T{tier} {name}"),
            CreatureTask::NesContra => format!("CTR T{tier} {name}"),
            CreatureTask::NesSmb2 => format!("SMB2 T{tier} {name}"),
            CreatureTask::NesBubbleBobble => format!("BB T{tier} {name}"),
            CreatureTask::NesSmb3 => format!("SMB3 T{tier} {name}"),
            CreatureTask::NesLifeForce => format!("LF T{tier} {name}"),
        };
    }
    if mix.len() == 1 {
        return match mix[0] {
            CoursePattern::ClockDuck(ClockDuckCoursePattern::Platforms) => "Platforms",
            CoursePattern::ClockDuck(ClockDuckCoursePattern::Terraces) => "Terraces",
            CoursePattern::ClockDuck(ClockDuckCoursePattern::TwoJump) => "Two jump",
            CoursePattern::ClockDuck(ClockDuckCoursePattern::Shortcut) => "Shortcut",
            CoursePattern::ClockDuck(ClockDuckCoursePattern::Parkour) => "Parkour",
            CoursePattern::ClockDuck(ClockDuckCoursePattern::Steps) => "Steps",
            CoursePattern::ClockDuck(ClockDuckCoursePattern::Overhangs) => "Overhangs",
            CoursePattern::ClockDuck(ClockDuckCoursePattern::Forks) => "Forks",
            CoursePattern::ClockDuck(ClockDuckCoursePattern::Parkour2d) => "Parkour 2D",
            CoursePattern::ClockDuck(ClockDuckCoursePattern::Dense2d) => "Dense 2D",
            CoursePattern::ClockCrow(p) => p.label(),
            CoursePattern::ClockTank(p) => p.label(),
            CoursePattern::Spaceling(p) => p.short_label(),
            CoursePattern::SpacewarsShip(p) => p.label(),
            CoursePattern::NesFalling(p) => p.short_label(),
            CoursePattern::NesSmb(p) => p.short_label(),
            CoursePattern::NesContra(p) => p.short_label(),
            CoursePattern::NesSmb2(p) => p.short_label(),
            CoursePattern::NesBubbleBobble(p) => p.short_label(),
            CoursePattern::NesSmb3(p) => p.short_label(),
            CoursePattern::NesLifeForce(p) => p.short_label(),
        }
        .to_string();
    }
    format!("Mix ({})", mix.len())
}

fn canonical_or_owned(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn push_unique(
    path: &Path,
    is_managed: bool,
    seen: &mut BTreeSet<PathBuf>,
    out: &mut Vec<(PathBuf, bool)>,
) {
    let key = canonical_or_owned(path);
    if seen.insert(key) {
        out.push((path.to_path_buf(), is_managed));
    }
}

fn unique_name(base: String, used: &mut BTreeSet<String>) -> String {
    if used.insert(base.clone()) {
        return base;
    }
    for suffix in 2..=999 {
        let candidate = format!("{base}-{suffix}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
    }
    base
}
