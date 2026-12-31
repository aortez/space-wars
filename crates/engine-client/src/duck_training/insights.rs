//! Background read-only population & brain analysis backing the in-app Insights panel.

use super::backend::RunSource;
use crate::{DuckInsightArchetypeRow, DuckInsightSenseRow, DuckInsightTierRow, MainWindow};
use engine_agent::{
    creature_task::{self, CreatureCase},
    duck_analysis::{
        ANALYSIS_CANCELLED, AnalysisConfig, AnalysisReport, AnalysisSuite, AnalyzedRunBundle,
        SensoryPathway,
    },
};
use engine_common::CreatureTask;
use slint::{ModelRc, VecModel};
use spacewars_ai::c3::C3Genome;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
    thread::{self, JoinHandle},
};

#[derive(Clone)]
pub(super) struct InsightSnapshotMeta {
    pub run_id: String,
    pub generation: u32,
    pub case: CreatureCase,
}

/// Resolved Watch target carrying the exact in-memory genomes from the analyzed
/// snapshot so live retention pruning can never break a Watch button.
#[derive(Clone)]
pub(super) enum InsightWatch {
    Single {
        role: String,
        rank: usize,
        genome: Arc<C3Genome>,
        champion: Option<(u32, Arc<C3Genome>)>,
        meta: InsightSnapshotMeta,
    },
    DistinctPair {
        a_rank: usize,
        a_genome: Arc<C3Genome>,
        b_rank: usize,
        b_genome: Arc<C3Genome>,
        meta: InsightSnapshotMeta,
    },
}

struct InsightsJobResult {
    request_id: u64,
    full_2d_suite: bool,
    viewing_generation: Option<u32>,
    outcome: Result<AnalyzedRunBundle, String>,
}

pub(super) struct InsightsState {
    pub open: bool,
    /// User-requested analysis scope (`false` = Active, `true` = 2D All).
    pub full_2d_suite: bool,
    /// Scope that produced `self.report` (kept separate so failed/pending scope
    /// changes never mislabel an older snapshot).
    pub analyzed_full_2d_suite: Option<bool>,
    pub loading: bool,
    pub report: Option<AnalysisReport>,
    pub analyzed_generation: Option<u32>,
    /// Historical replay generation currently being viewed (`State::Watching`),
    /// when different from the checkpoint analyzed on disk.
    pub viewing_generation: Option<u32>,
    pub error: Option<String>,
    request_id: u64,
    cancel: Option<Arc<AtomicBool>>,
    receiver: Option<Receiver<InsightsJobResult>>,
    worker: Option<JoinHandle<()>>,
    retired: Vec<JoinHandle<()>>,
    watch_targets: Vec<InsightWatch>,
    distinct_pair_target: Option<InsightWatch>,
}

impl Default for InsightsState {
    fn default() -> Self {
        Self {
            open: false,
            full_2d_suite: false,
            analyzed_full_2d_suite: None,
            loading: false,
            report: None,
            analyzed_generation: None,
            viewing_generation: None,
            error: None,
            request_id: 0,
            cancel: None,
            receiver: None,
            worker: None,
            retired: Vec::new(),
            watch_targets: Vec::new(),
            distinct_pair_target: None,
        }
    }
}

impl Drop for InsightsState {
    fn drop(&mut self) {
        self.cancel_in_flight();
        for handle in self.retired.drain(..) {
            let _ = handle.join();
        }
    }
}

impl InsightsState {
    fn reap_finished(&mut self) {
        let mut remaining = Vec::new();
        for handle in self.retired.drain(..) {
            if handle.is_finished() {
                let _ = handle.join();
            } else {
                remaining.push(handle);
            }
        }
        self.retired = remaining;
    }

    fn cancel_in_flight(&mut self) {
        if let Some(cancel) = self.cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.receiver = None;
        if let Some(handle) = self.worker.take() {
            if handle.is_finished() {
                let _ = handle.join();
            } else {
                self.retired.push(handle);
            }
        }
    }

    pub fn reset(&mut self) {
        self.cancel_in_flight();
        self.reap_finished();
        self.open = false;
        self.full_2d_suite = false;
        self.analyzed_full_2d_suite = None;
        self.loading = false;
        self.report = None;
        self.analyzed_generation = None;
        self.viewing_generation = None;
        self.error = None;
        self.watch_targets.clear();
        self.distinct_pair_target = None;
    }

    pub fn scope_label(&self) -> &'static str {
        scope_name(self.full_2d_suite)
    }

    pub fn is_stale(&self) -> bool {
        self.error.is_some()
            || self
                .analyzed_full_2d_suite
                .is_some_and(|analyzed| analyzed != self.full_2d_suite)
    }

    pub fn start_refresh(
        &mut self,
        source: RunSource,
        task: CreatureTask,
        viewing_generation: Option<u32>,
    ) {
        self.cancel_in_flight();
        self.reap_finished();

        let full_2d_suite = self.full_2d_suite;
        let suite = if full_2d_suite {
            match task {
                CreatureTask::ClockDuck => AnalysisSuite::Curriculum2d,
                CreatureTask::ClockCrow => AnalysisSuite::ClockCrow,
                CreatureTask::ClockTank => AnalysisSuite::ClockTank,
                CreatureTask::Spaceling => AnalysisSuite::Spaceling,
                CreatureTask::SpacewarsShip => AnalysisSuite::SpacewarsShip,
                CreatureTask::NesFalling => AnalysisSuite::NesFalling,
                CreatureTask::NesSmb => AnalysisSuite::NesSmb,
                CreatureTask::NesSmbGym => AnalysisSuite::NesSmbGym,
                CreatureTask::NesContra => AnalysisSuite::NesContra,
                CreatureTask::NesSmb2 => AnalysisSuite::NesSmb2,
                CreatureTask::NesBubbleBobble => AnalysisSuite::NesBubbleBobble,
                CreatureTask::NesSmb3 => AnalysisSuite::NesSmb3,
                CreatureTask::NesLifeForce => AnalysisSuite::NesLifeForce,
            }
        } else {
            AnalysisSuite::Auto
        };
        let config = analysis_config(suite);
        self.request_id = self.request_id.wrapping_add(1);
        let request_id = self.request_id;
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let (tx, rx) = mpsc::channel();
        self.loading = true;
        self.error = None;
        self.viewing_generation = viewing_generation;
        self.cancel = Some(cancel);
        self.receiver = Some(rx);
        match thread::Builder::new()
            .name("duck-insights".into())
            .spawn(move || {
                let outcome = source.run_insights_cancellable(&config, &worker_cancel);
                let _ = tx.send(InsightsJobResult {
                    request_id,
                    full_2d_suite,
                    viewing_generation,
                    outcome,
                });
            }) {
            Ok(handle) => {
                self.worker = Some(handle);
            }
            Err(err) => {
                self.loading = false;
                self.receiver = None;
                self.cancel = None;
                self.error = Some(format!("Failed to start analysis worker: {err}"));
            }
        }
    }

    /// Polls for background completion; returns `true` if UI properties should republish.
    pub fn poll(&mut self) -> bool {
        self.reap_finished();
        let Some(rx) = &self.receiver else {
            return false;
        };
        match rx.try_recv() {
            Ok(msg) => {
                if msg.request_id != self.request_id {
                    return false;
                }
                self.loading = false;
                self.receiver = None;
                self.cancel = None;
                if let Some(handle) = self.worker.take() {
                    if handle.is_finished() {
                        let _ = handle.join();
                    } else {
                        self.retired.push(handle);
                    }
                }
                match msg.outcome {
                    Ok(bundle) => {
                        let gen_at = bundle.report.runs.first().map(|r| r.completed);
                        self.error = None;
                        self.analyzed_generation = gen_at;
                        self.analyzed_full_2d_suite = Some(msg.full_2d_suite);
                        self.viewing_generation = msg.viewing_generation;
                        self.rebuild_watch_targets(&bundle);
                        self.report = Some(bundle.report);
                    }
                    Err(err) if err == ANALYSIS_CANCELLED => {}
                    Err(err) => {
                        self.error = Some(err);
                    }
                }
                true
            }
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => {
                self.loading = false;
                self.receiver = None;
                self.cancel = None;
                if let Some(handle) = self.worker.take() {
                    if handle.is_finished() {
                        let _ = handle.join();
                    } else {
                        self.retired.push(handle);
                    }
                }
                self.error = Some("Analysis worker exited unexpectedly".into());
                true
            }
        }
    }

    pub fn watch_target(&self, index: i32) -> Option<InsightWatch> {
        if self.is_stale() {
            return None;
        }
        if index < 0 {
            self.distinct_pair_target.clone()
        } else {
            self.watch_targets
                .get(index as usize)
                .filter(|target| match target {
                    InsightWatch::Single { champion, .. } => champion.is_some(),
                    InsightWatch::DistinctPair { .. } => true,
                })
                .cloned()
        }
    }

    fn rebuild_watch_targets(&mut self, bundle: &AnalyzedRunBundle) {
        self.watch_targets.clear();
        self.distinct_pair_target = None;
        let report = &bundle.report;
        let Some(run) = report.runs.first() else {
            return;
        };
        let Some(arch) = &run.archetypes else {
            return;
        };
        let task = report
            .suite_patterns
            .first()
            .map_or(CreatureTask::ClockDuck, |p| p.task());
        let case = creature_task::qualification_cases(task, report.seed, 1, &report.suite_patterns)
            .into_iter()
            .next()
            .map(|pair| pair[0])
            .unwrap_or_else(|| CreatureCase::default_for_task(task, report.seed));
        let meta = InsightSnapshotMeta {
            run_id: run.run_id.clone(),
            generation: run.completed,
            case,
        };
        let champion = run.champion_generation.zip(
            run.champion_genome_id
                .as_deref()
                .and_then(|id| bundle.genomes.get(id).cloned()),
        );
        for entry in &arch.entries {
            if let Some(genome) = bundle.genomes.get(&entry.genome_id).cloned() {
                self.watch_targets.push(InsightWatch::Single {
                    role: short_role(&entry.role).into(),
                    rank: entry.rank,
                    genome,
                    champion: champion.clone(),
                    meta: meta.clone(),
                });
            }
        }
        if let Some(pair) = &arch.most_distinct_pair
            && let (Some(a_genome), Some(b_genome)) = (
                bundle.genomes.get(&pair.a_genome_id).cloned(),
                bundle.genomes.get(&pair.b_genome_id).cloned(),
            )
        {
            self.distinct_pair_target = Some(InsightWatch::DistinctPair {
                a_rank: pair.a_rank,
                a_genome,
                b_rank: pair.b_rank,
                b_genome,
                meta,
            });
        }
    }

    pub fn publish(&self, w: &MainWindow) {
        w.set_duck_insights(self.open);
        w.set_duck_insights_loading(self.loading);
        w.set_duck_insights_scope(self.scope_label().into());

        let stale = self.is_stale();
        let watch_ready = !self.loading && !stale && self.report.is_some();
        let has_champion_watch = watch_ready
            && self.watch_targets.iter().any(|t| {
                matches!(
                    t,
                    InsightWatch::Single {
                        champion: Some(_),
                        ..
                    }
                )
            });
        let distinct_watch_enabled = watch_ready && self.distinct_pair_target.is_some();
        w.set_duck_insights_watch_enabled(has_champion_watch);
        w.set_duck_insights_distinct_watch_enabled(distinct_watch_enabled);

        if let Some(err) = &self.error {
            let prefix = match (self.analyzed_full_2d_suite, self.analyzed_generation) {
                (Some(prev_full), Some(gen_at)) => format!(
                    "Showing {} G{gen_at} (Watch off) · Refresh failed: ",
                    scope_name(prev_full)
                ),
                (Some(prev_full), None) => format!(
                    "Showing {} (Watch off) · Refresh failed: ",
                    scope_name(prev_full)
                ),
                (None, _) => "Analysis error: ".into(),
            };
            let msg = format!("{prefix}{err}");
            w.set_duck_insights_error(msg.clone().into());
            w.set_duck_insights_status(msg.into());
        } else {
            w.set_duck_insights_error("".into());
            if self.loading {
                w.set_duck_insights_status(
                    format!(
                        "Analyzing saved checkpoint on {} suite (2 workers)…",
                        self.scope_label()
                    )
                    .into(),
                );
            } else if let Some(gen_at) = self.analyzed_generation {
                let status = match self.viewing_generation {
                    Some(view_gen) if view_gen != gen_at => {
                        format!("Live checkpoint at gen {gen_at} (replay shows gen {view_gen})")
                    }
                    _ => format!("Snapshot at generation {gen_at}"),
                };
                w.set_duck_insights_status(status.into());
            } else {
                w.set_duck_insights_status(
                    "Click Refresh to analyze the current run snapshot".into(),
                );
            }
        }

        let Some(report) = &self.report else {
            w.set_duck_insights_overview("".into());
            w.set_duck_insights_pop("".into());
            w.set_duck_insights_arc("".into());
            w.set_duck_insights_diversity("".into());
            w.set_duck_insights_alert("".into());
            w.set_duck_insights_alert_tone(0);
            w.set_duck_insights_tiers(Default::default());
            w.set_duck_insights_senses(Default::default());
            w.set_duck_insights_archetypes(Default::default());
            w.set_duck_insights_distinct("".into());
            w.set_duck_insights_has_distinct(false);
            return;
        };
        let Some(run) = report.runs.first() else {
            return;
        };

        let suite_str = report
            .suite_patterns
            .iter()
            .map(|p| p.slug())
            .collect::<Vec<_>>()
            .join(", ");
        let analyzed_scope = self.analyzed_full_2d_suite.map_or("Active", scope_name);
        let gen_prefix = match self.viewing_generation {
            Some(view_gen) if view_gen != run.completed => {
                format!("Checkpoint Gen {} (replay Gen {view_gen})", run.completed)
            }
            _ => format!("Gen {}", run.completed),
        };
        let champ_exit = run
            .champion
            .as_ref()
            .map_or("—".into(), |c| format!("{:.0}%", c.exit_rate * 100.0));
        w.set_duck_insights_overview(
            format!(
                "{gen_prefix} · {analyzed_scope} `{suite_str}` ({} visits) · Champ {champ_exit} vs Untrained {:.0}% / Scripted {:.0}% · {} probes",
                report.total_pairs * 2,
                report.untrained.exit_rate * 100.0,
                report.scripted.exit_rate * 100.0,
                report.probe_observations,
            )
            .into(),
        );

        // Tier rows (2D ladder when present, else active suite summary row).
        let tier_rows: Vec<DuckInsightTierRow> = if !run.tier_ladder.is_empty() {
            run.tier_ladder
                .iter()
                .map(|row| DuckInsightTierRow {
                    tier: row
                        .pattern
                        .curriculum_tier()
                        .map_or_else(|| "—".into(), |t| format!("T{t}"))
                        .into(),
                    pattern: row.pattern.slug().into(),
                    champ_exit: row.champion_exit_rate as f32,
                    champ_label: format!("{:.0}%", row.champion_exit_rate * 100.0).into(),
                    untrained_label: format!("{:.0}%", row.untrained_exit_rate * 100.0).into(),
                    scripted_label: format!("{:.0}%", row.scripted_exit_rate * 100.0).into(),
                    median_time: row
                        .champion_median_exit_seconds
                        .map_or_else(|| "—".into(), |s| format!("{s:.1}s"))
                        .into(),
                })
                .collect()
        } else if let Some(champ) = &run.champion {
            vec![DuckInsightTierRow {
                tier: "Active".into(),
                pattern: suite_str.into(),
                champ_exit: champ.exit_rate as f32,
                champ_label: format!("{:.0}%", champ.exit_rate * 100.0).into(),
                untrained_label: format!("{:.0}%", report.untrained.exit_rate * 100.0).into(),
                scripted_label: format!("{:.0}%", report.scripted.exit_rate * 100.0).into(),
                median_time: champ
                    .median_exit_seconds
                    .map_or_else(|| "—".into(), |s| format!("{s:.1}s"))
                    .into(),
            }]
        } else {
            Vec::new()
        };
        w.set_duck_insights_tiers(ModelRc::new(VecModel::from(tier_rows)));

        // Sensory pathway reliance bars (Champion vs Untrained).
        let sense_rows: Vec<DuckInsightSenseRow> = if let Some(champ_s) = &run.champion_sensory {
            let mut order: Vec<SensoryPathway> = SensoryPathway::ALL.to_vec();
            order.sort_by(|a, b| {
                let va = champ_s.get(*a).map_or(0.0, |p| p.mean_l1);
                let vb = champ_s.get(*b).map_or(0.0, |p| p.mean_l1);
                vb.total_cmp(&va)
            });
            let max_val = order
                .iter()
                .map(|p| {
                    let c = champ_s.get(*p).map_or(0.0, |s| s.mean_l1);
                    let u = report.untrained_sensory.get(*p).map_or(0.0, |s| s.mean_l1);
                    c.max(u)
                })
                .fold(0.01_f64, f64::max);
            order
                .into_iter()
                .filter_map(|pathway| {
                    let c = champ_s.get(pathway)?;
                    let u = report
                        .untrained_sensory
                        .get(pathway)
                        .map_or(0.0, |s| s.mean_l1);
                    let ratio_label = if u > 1e-6 {
                        format!("{:.2}×", c.mean_l1 / u)
                    } else {
                        format!("{:.3}", c.mean_l1)
                    };
                    let suite_task = report
                        .suite_patterns
                        .first()
                        .map_or(CreatureTask::ClockDuck, |p| p.task());
                    let head_names: &[&str] = if c.per_action.len() == 6 {
                        &["Turn", "Thrust", "Brake", "Wings", "Cannon", "Laser"]
                    } else {
                        match suite_task {
                            CreatureTask::ClockCrow => &["Move X", "Flap Y", "Flap", "Peck"],
                            CreatureTask::ClockTank => &["Drive", "Aim", "Power", "Fire"],
                            CreatureTask::Spaceling => &["Move", "Jump", "Grip", "Tool"],
                            CreatureTask::SpacewarsShip => &["Turn", "Thrust", "Brake", "Wings"],
                            CreatureTask::NesContra => &["Move X", "Aim Y", "Jump", "Fire"],
                            CreatureTask::NesSmb2 => &["Move X", "Move Y", "Jump", "Grab/B"],
                            CreatureTask::NesBubbleBobble => &["Move", "Jump", "Bubble"],
                            CreatureTask::NesSmb3 => &["Move X", "Move Y", "Jump", "Run/B"],
                            CreatureTask::NesLifeForce => &["Move X", "Move Y", "Fire", "Power"],
                            CreatureTask::ClockDuck
                            | CreatureTask::NesFalling
                            | CreatureTask::NesSmb
                            | CreatureTask::NesSmbGym => &["Move", "Jump", "Run", "Dive"],
                        }
                    };
                    let top_idx = c
                        .per_action
                        .iter()
                        .enumerate()
                        .max_by(|(_, a), (_, b)| a.total_cmp(b))
                        .map_or(0, |(i, _)| i);
                    let top_name = head_names.get(top_idx).copied().unwrap_or("Act");
                    Some(DuckInsightSenseRow {
                        pathway: pathway.label().into(),
                        champ_frac: (c.mean_l1 / max_val) as f32,
                        untrained_frac: (u / max_val) as f32,
                        ratio_label: ratio_label.into(),
                        top_head: format!("({top_name})").into(),
                    })
                })
                .collect()
        } else {
            Vec::new()
        };
        w.set_duck_insights_senses(ModelRc::new(VecModel::from(sense_rows)));

        // Population health, spread, diversity & saturation alert.
        let suite_task = report
            .suite_patterns
            .first()
            .map_or(CreatureTask::ClockDuck, |p| p.task());
        let ps = &run.population_spread;
        if suite_task == CreatureTask::NesLifeForce {
            w.set_duck_insights_pop(
                format!(
                    "Kept pool ({}/{} evaluated): {} clearing, {} both phases\nClears Q1 {:.0}% · Med {:.0}% · Q3 {:.0}% · Max {:.0}%\nFire {:.0}% ({:.2}/s) · Power {:.0}% · Armed {:.1}% · Deaths {:.0}% · Goal {:.0}%",
                    ps.evaluated_count,
                    ps.total_population,
                    ps.exiting_members,
                    ps.both_doors_members,
                    ps.exit_rate.q1 * 100.0,
                    ps.exit_rate.median * 100.0,
                    ps.exit_rate.q3 * 100.0,
                    ps.exit_rate.max * 100.0,
                    ps.jump_fraction.median * 100.0,
                    ps.jump_press_hz.median,
                    ps.run_fraction.median * 100.0,
                    ps.ledge_fraction.median * 100.0,
                    ps.fall_rate.median * 100.0,
                    ps.goal_push_fraction.median * 100.0,
                )
                .into(),
            );
        } else {
            let jump_precision = run.champion.as_ref().map_or_else(String::new, |c| {
                if c.ground_jumps == 0 {
                    "\nChamp jumps: none".into()
                } else {
                    let rise = match (c.apex_rise_bl_p10, c.apex_rise_bl_p50, c.apex_rise_bl_p90) {
                        (Some(p10), Some(p50), Some(p90)) => {
                            format!(" · Rise {p10:.1}/{p50:.1}/{p90:.1} bl")
                        }
                        _ => String::new(),
                    };
                    format!(
                        "\nChamp jumps ({}): {:.0}% partial · {:.0}% bonk{rise} (pool med {:.0}% / {:.0}%)",
                        c.ground_jumps,
                        c.partial_jump_fraction * 100.0,
                        c.ceiling_bonk_fraction * 100.0,
                        ps.partial_jump_fraction.median * 100.0,
                        ps.ceiling_bonk_fraction.median * 100.0,
                    )
                }
            });
            w.set_duck_insights_pop(
                format!(
                    "Kept pool ({}/{} evaluated): {} exiting, {} both doors\nExits Q1 {:.0}% · Med {:.0}% · Q3 {:.0}% · Max {:.0}%\nRun {:.0}% · Jump {:.2}/s ({:.0}% grnd) · Dive {:.0}% · Ledge {:.1}% · Goal {:.0}%{jump_precision}",
                    ps.evaluated_count,
                    ps.total_population,
                    ps.exiting_members,
                    ps.both_doors_members,
                    ps.exit_rate.q1 * 100.0,
                    ps.exit_rate.median * 100.0,
                    ps.exit_rate.q3 * 100.0,
                    ps.exit_rate.max * 100.0,
                    ps.run_fraction.median * 100.0,
                    ps.jump_press_hz.median,
                    ps.grounded_jump_fraction.median * 100.0,
                    ps.dive_fraction.median * 100.0,
                    ps.ledge_fraction.median * 100.0,
                    ps.goal_push_fraction.median * 100.0,
                )
                .into(),
            );
        }
        let arc_line = if !run.archive_arc.is_empty() {
            let pts = run
                .archive_arc
                .iter()
                .map(|p| {
                    let dive = p.behavior.controls.as_ref().map_or(String::new(), |c| {
                        format!(" D{:.0}%", c.dive_fraction * 100.0)
                    });
                    format!(
                        "G{} {:.0}%{dive}",
                        p.generation,
                        p.behavior.exit_rate * 100.0
                    )
                })
                .collect::<Vec<_>>()
                .join(" > ");
            format!("Held-out arc: {pts}")
        } else {
            String::new()
        };
        w.set_duck_insights_arc(arc_line.into());
        let div_line = match &run.diversity {
            Some(d) => format!(
                "Diversity ({} pairs): Weight RMS {:.4} ({:.4}–{:.4}) · Action Δ {:.3} ({:.3}–{:.3}) · r={}",
                d.pairs_compared,
                d.weight_distance.mean,
                d.weight_distance.min,
                d.weight_distance.max,
                d.action_disagreement.mean,
                d.action_disagreement.min,
                d.action_disagreement.max,
                d.geno_pheno_correlation
                    .map_or_else(|| "n/a".into(), |r| format!("{r:+.2}")),
            ),
            None => "Diversity: need ≥2 evaluated genomes".into(),
        };
        w.set_duck_insights_diversity(div_line.into());

        let (alert, tone) = if ps.dive_fraction.median >= 0.95 {
            (
                format!(
                    "Dive {:.0}% latched (ledge {:.1}%)",
                    ps.dive_fraction.median * 100.0,
                    ps.ledge_fraction.median * 100.0
                ),
                2,
            )
        } else if ps.jump_fraction.median >= 0.90 {
            (
                format!(
                    "Jump {:.0}% held across pool",
                    ps.jump_fraction.median * 100.0
                ),
                1,
            )
        } else if ps.fall_rate.median >= 0.50 {
            (
                format!("High falls ({:.0}% median)", ps.fall_rate.median * 100.0),
                1,
            )
        } else if ps.ceiling_bonk_fraction.median >= 0.40 {
            (
                format!(
                    "High ceiling bonks ({:.0}% median)",
                    ps.ceiling_bonk_fraction.median * 100.0
                ),
                1,
            )
        } else {
            (String::new(), 0)
        };
        w.set_duck_insights_alert(alert.into());
        w.set_duck_insights_alert_tone(tone);

        // Behavioral Archetypes.
        let mut arch_rows = Vec::new();
        let mut distinct_label = String::new();
        let mut has_distinct = false;
        if let Some(arch) = &run.archetypes {
            for (idx, e) in arch.entries.iter().enumerate() {
                if idx >= self.watch_targets.len() {
                    break;
                }
                let b = &e.behavior;
                let (jmp, run_f, dive_f) = match &b.controls {
                    Some(c) => {
                        let partial = if b.ground_jumps > 0 {
                            format!(", {:.0}%p", b.partial_jump_fraction * 100.0)
                        } else {
                            String::new()
                        };
                        (
                            format!(
                                "{:.1}/s ({:.0}%g{partial})",
                                c.jump_press_hz,
                                c.grounded_jump_fraction * 100.0
                            ),
                            format!("{:.0}%", c.run_fraction * 100.0),
                            format!("{:.0}%", c.dive_fraction * 100.0),
                        )
                    }
                    None => ("—".into(), "—".into(), "—".into()),
                };
                let row_can_watch = watch_ready
                    && matches!(
                        self.watch_targets.get(idx),
                        Some(InsightWatch::Single {
                            champion: Some(_),
                            ..
                        })
                    );
                arch_rows.push(DuckInsightArchetypeRow {
                    role: short_role(&e.role).into(),
                    rank_label: format!("#{}", e.rank).into(),
                    genome_short: e.genome_id.chars().take(8).collect::<String>().into(),
                    summary: format!(
                        "{:.0}% exit · {} · Jmp {jmp} · Run {run_f} · Dive {dive_f}",
                        b.exit_rate * 100.0,
                        b.median_exit_seconds
                            .map_or_else(|| "—".into(), |s| format!("{s:.1}s")),
                    )
                    .into(),
                    watch_index: idx as i32,
                    watch_enabled: row_can_watch,
                });
            }
            if let Some(pair) = &arch.most_distinct_pair
                && self.distinct_pair_target.is_some()
            {
                has_distinct = true;
                distinct_label = format!(
                    "Most distinct: #{} ({:.0}%) vs #{} ({:.0}%) · Δaction {:.3} · wRMS {:.4}",
                    pair.a_rank,
                    pair.a_exit_rate * 100.0,
                    pair.b_rank,
                    pair.b_exit_rate * 100.0,
                    pair.action_disagreement,
                    pair.weight_distance,
                );
            }
        }
        w.set_duck_insights_archetypes(ModelRc::new(VecModel::from(arch_rows)));
        w.set_duck_insights_distinct(distinct_label.into());
        w.set_duck_insights_has_distinct(has_distinct);
    }
}

fn analysis_config(suite: AnalysisSuite) -> AnalysisConfig {
    #[cfg(not(test))]
    {
        AnalysisConfig {
            suite,
            seed: 1,
            cases_per_pattern: if suite == AnalysisSuite::NesSmbGym {
                8
            } else {
                4
            },
            population_sample: 12,
            archive_points: 5,
            untrained_count: 4,
            probe_observations: 96,
            include_lesions: false,
        }
    }
    #[cfg(test)]
    {
        // Keep UI unit tests fast under CI debug-assertion contention while
        // still exercising the full analysis pipeline, 2D ladder, and probes.
        AnalysisConfig {
            suite,
            seed: 1,
            cases_per_pattern: 1,
            population_sample: 4,
            archive_points: 3,
            untrained_count: 1,
            probe_observations: 16,
            include_lesions: false,
        }
    }
}

fn scope_name(full_2d_suite: bool) -> &'static str {
    if full_2d_suite { "2D All" } else { "Active" }
}

fn short_role(role: &str) -> &'static str {
    match role {
        "best_overall" => "Best",
        "fastest_exiter" => "Fastest",
        "highest_jump_tempo" => "Jumpiest",
        "most_cautious" => "Cautious",
        _ => "Member",
    }
}
