//! Matched dry-vs-flooded water-vision transfer, counterfactual map-masking,
//! held-out swimming, unseen Clock weather, and dry-retention evaluation harness.
//!
//! Records full candidate provenance (`genome_id`, `source_run_id`, selector,
//! `recorded_mask_water_map`, `evaluated_mask_water_map`, `intervention`, and
//! `seed`) so A/B water-vision comparisons remain reproducible and explicit.

use crate::{
    creature_brains::{self, CreatureBrainEntry},
    creature_task, duck_recipe,
    trainer::{LiveChampion, Trainer},
    training_workers::EpisodePool,
};
use engine_common::{
    ClockDuckCoursePattern, ClockDuckOutcome, CoursePattern, CreatureTask,
    brain_controls::{BodyProfile, CreatureControls},
};
use scenario_clock::{
    duck_swim::{DuckSwimCase, DuckSwimProgress},
    duck_training::DuckCase,
    duck_water_transfer::{
        ClockWeatherKind, DuckWeatherCase, DuckWeatherEpisode, DuckWeatherProgress, TwinBasinCase,
        TwinBasinEpisode, TwinBasinProgress, UnderpassCase, UnderpassEpisode, UnderpassProgress,
    },
};
use serde::{Deserialize, Serialize};
use spacewars_ai::c3::{C3Genome, C3State, CreatureObservation, DECISION_TICKS};
use std::{
    fmt::Write as _,
    path::{Path, PathBuf},
    sync::Arc,
};

const TWIN_SEED_MIX: u64 = 0x5457_494E_4556_414C;
const UNDERPASS_SEED_MIX: u64 = 0x554E_4445_5245_5641;
const SWIM_SEED_MIX: u64 = 0x5357_494D_4556_414C;
const WEATHER_SEED_MIX: u64 = 0x5745_4154_4845_5245;
const PRE_CONTACT_CAP_TICKS: u64 = 180;

/// Which genome to select from a saved training run directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaterEvalSelector {
    /// Latest dry curriculum benchmark champion.
    Champion,
    /// Dual-qualified live swimmer candidate (returns an explicit error if absent).
    LiveChampion,
    /// Explicit genome file path or ID stored inside the run.
    Genome(String),
}

impl WaterEvalSelector {
    pub fn label(&self) -> String {
        match self {
            Self::Champion => "champion".into(),
            Self::LiveChampion => "live_champion".into(),
            Self::Genome(id) => format!("genome:{}", &id[..12.min(id.len())]),
        }
    }
}

/// Which water-map masking mode(s) to evaluate for each target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaterInterventionMode {
    /// Evaluate under each candidate's recorded `mask_water_map`.
    Matched,
    /// Evaluate with `water_cells` masked (`NoWaterMap` / empty water plane).
    HideMap,
    /// Evaluate with `water_cells` visible (separately labeled intervention for masked models).
    ExposeMap,
    /// Evaluate both the candidate's matched setting and the opposite counterfactual.
    Both,
}

/// Input source resolved into an evaluated candidate with full provenance.
#[derive(Debug, Clone)]
pub enum WaterEvalInput {
    Run {
        dir: PathBuf,
        selector: WaterEvalSelector,
    },
    Brain {
        spec: String,
        library: Option<PathBuf>,
    },
}

/// Resolved candidate ready for matched and/or counterfactual water evaluation.
#[derive(Debug, Clone)]
pub struct ResolvedCandidate {
    pub label: String,
    pub source_run_id: Option<String>,
    pub selector: String,
    pub generation: Option<u32>,
    pub recorded_mask_water_map: bool,
    pub live_summary: Option<LiveChampion>,
    pub genome: Arc<C3Genome>,
}

/// Configuration for [`evaluate_water_transfer`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaterEvalConfig {
    /// Base seed for held-out suites (disjoint from training via suite domain mixes).
    pub seed: u64,
    /// Matched pairs for TwinBasin (`2 * pairs` visits), Underpass (`4 * pairs` visits),
    /// and held-out composite swim lessons (`2 * pairs` visits).
    pub pairs: usize,
    /// Mirrored pairs per weather condition (`2 * weather_pairs` visits per weather kind).
    pub weather_pairs: usize,
    /// Mirrored pairs per dry retention pattern (`2 * dry_pairs` visits per pattern).
    pub dry_pairs: usize,
    /// Held-out dry retention patterns (defaults to `[Steps, Overhangs, Forks]`).
    pub dry_patterns: Vec<ClockDuckCoursePattern>,
    /// Weather conditions to evaluate on held-out `Steps` courses.
    pub weathers: Vec<ClockWeatherKind>,
    /// Masking / counterfactual intervention mode.
    pub intervention: WaterInterventionMode,
}

impl Default for WaterEvalConfig {
    fn default() -> Self {
        Self {
            seed: 101,
            pairs: 8,
            weather_pairs: 4,
            dry_pairs: 8,
            dry_patterns: vec![
                ClockDuckCoursePattern::Steps,
                ClockDuckCoursePattern::Overhangs,
                ClockDuckCoursePattern::Forks,
            ],
            weathers: vec![
                ClockWeatherKind::MediumRain,
                ClockWeatherKind::HeavyRain,
                ClockWeatherKind::Aquarium,
            ],
            intervention: WaterInterventionMode::Both,
        }
    }
}

impl WaterEvalConfig {
    pub fn validate(&self) -> Result<(), String> {
        if self.pairs > 64 || self.weather_pairs > 32 || self.dry_pairs > 64 {
            return Err("water-eval pair counts must be <= 64 (weather <= 32)".into());
        }
        if self.pairs == 0 && self.weather_pairs == 0 && self.dry_pairs == 0 {
            return Err("at least one water-eval suite must have > 0 pairs".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TwinBasinReport {
    pub pairs: usize,
    pub visits: usize,
    pub chose_flooded: usize,
    pub chose_both_sides_pairs: usize,
    pub trapped_dry_pit: usize,
    pub crossed_flooded_bank: usize,
    pub reached_target: usize,
    pub fell: usize,
    pub pre_contact_ticks_compared: u64,
    pub pre_contact_move_l1: f32,
    pub pre_contact_move_sign_diff_rate: f32,
    pub pre_contact_button_diff_rate: f32,
    pub mean_dive_ticks: f32,
    pub mean_suppressed_dive_ticks: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UnderpassReport {
    pub matched_pairs: usize,
    pub dry_completed: usize,
    pub flooded_completed: usize,
    pub both_fills_solved: usize,
    pub flooded_passed_baffle: usize,
    pub pre_contact_ticks_compared: u64,
    pub pre_contact_move_l1: f32,
    pub pre_contact_button_diff_rate: f32,
    pub mean_dry_dive_ticks: f32,
    pub mean_flooded_dive_ticks: f32,
    pub mean_flooded_suppressed_dive_ticks: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SwimReport {
    pub pairs: usize,
    pub visits: usize,
    pub submerged_visits: usize,
    pub submerged_completed: usize,
    pub submerged_underwater_hits: usize,
    pub surface_visits: usize,
    pub surface_completed: usize,
    pub both_ways_pairs: usize,
    pub surface_hits: usize,
    pub far_bank_landings: usize,
    pub mean_stages: f32,
    pub mean_max_submerged: f32,
    pub mean_dive_ticks: f32,
    pub mean_swim_strokes: f32,
    pub mean_suppressed_dive_ticks: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeatherReport {
    pub weather: ClockWeatherKind,
    pub visits: usize,
    pub exits: usize,
    pub both_ways_pairs: usize,
    pub falls: usize,
    pub timeouts: usize,
    pub mean_waypoints: f32,
    pub mean_max_submerged: f32,
    pub mean_dive_ticks: f32,
    pub mean_suppressed_dive_ticks: f32,
    pub saw_water_map_visits: usize,
    pub immersed_visits: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DryRetentionReport {
    pub pattern: ClockDuckCoursePattern,
    pub visits: usize,
    pub exits: usize,
    pub left_exits: usize,
    pub right_exits: usize,
    pub both_ways_pairs: usize,
    pub falls: usize,
    pub timeouts: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CandidateWaterEval {
    pub label: String,
    pub source_run_id: Option<String>,
    pub genome_id: String,
    pub generation: Option<u32>,
    pub selector: String,
    pub recorded_mask_water_map: bool,
    pub evaluated_mask_water_map: bool,
    pub intervention: String,
    pub seed: u64,
    pub twin_basin: TwinBasinReport,
    pub underpass: UnderpassReport,
    pub swim: SwimReport,
    pub weather: Vec<WeatherReport>,
    pub dry_retention: Vec<DryRetentionReport>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WaterEvalReport {
    pub config: WaterEvalConfig,
    pub entries: Vec<CandidateWaterEval>,
}

/// Resolves a run directory or saved brain spec into a validated [`ResolvedCandidate`].
pub fn resolve_input(input: &WaterEvalInput) -> Result<ResolvedCandidate, String> {
    let body = BodyProfile::duck();
    match input {
        WaterEvalInput::Run { dir, selector } => {
            let config = Trainer::read_config(dir)?;
            let run_name = dir
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("run")
                .to_owned();
            let snapshot = Trainer::read_snapshot(dir).ok();
            let (genome, generation, recorded_mask, live_summary) = match selector {
                WaterEvalSelector::Champion => {
                    let g = Trainer::read_champion(dir)?;
                    let gen_num = snapshot
                        .as_ref()
                        .and_then(|s| s.history.last().map(|h| h.champion.generation));
                    (g, gen_num, config.mask_water_map, None)
                }
                WaterEvalSelector::LiveChampion => {
                    let (live, g) = Trainer::read_live_champion(dir)?;
                    let gen_num = Some(live.generation);
                    let mask = live.context.mask_water_map;
                    (g, gen_num, mask, Some(live))
                }
                WaterEvalSelector::Genome(spec) => {
                    let path = Path::new(spec);
                    let g = if path.is_file() {
                        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
                        C3Genome::from_json(&bytes).map_err(|e| e.to_string())?
                    } else {
                        Trainer::read_genome(dir, spec)?
                    };
                    (g, None, config.mask_water_map, None)
                }
            };
            genome.binding().bind(&body)?;
            Ok(ResolvedCandidate {
                label: run_name.clone(),
                source_run_id: Some(run_name),
                selector: selector.label(),
                generation,
                recorded_mask_water_map: recorded_mask,
                live_summary,
                genome: Arc::new(genome),
            })
        }
        WaterEvalInput::Brain { spec, library } => {
            let lib_dir = match library {
                Some(d) => d.clone(),
                None => creature_brains::default_library_dir().map_err(|e| e.to_string())?,
            };
            let entry: CreatureBrainEntry =
                creature_brains::load_spec(&lib_dir, spec).map_err(|e| e.to_string())?;
            let genome = entry.bind_for(&body).map_err(|e| e.to_string())?;
            Ok(ResolvedCandidate {
                label: entry.slug.clone(),
                source_run_id: entry.origin.source_run_id.clone(),
                selector: format!("brain:{}", entry.slug),
                generation: entry.origin.generation,
                recorded_mask_water_map: entry.origin.mask_water_map,
                live_summary: None,
                genome: Arc::new(genome),
            })
        }
    }
}

fn intervention_plans(
    recorded_mask: bool,
    mode: WaterInterventionMode,
) -> Vec<(bool, &'static str)> {
    let label_for = |eval_mask: bool| -> &'static str {
        if eval_mask == recorded_mask {
            "matched"
        } else if eval_mask {
            "lesion_no_water_map"
        } else {
            "exposed_water_map"
        }
    };
    match mode {
        WaterInterventionMode::Matched => vec![(recorded_mask, "matched")],
        WaterInterventionMode::HideMap => vec![(true, label_for(true))],
        WaterInterventionMode::ExposeMap => vec![(false, label_for(false))],
        WaterInterventionMode::Both => {
            let counter = !recorded_mask;
            vec![(recorded_mask, "matched"), (counter, label_for(counter))]
        }
    }
}

#[derive(Default)]
struct PreContactDiff {
    ticks: u64,
    move_l1_sum: f64,
    move_sign_diffs: u64,
    button_diffs: u64,
}

impl PreContactDiff {
    fn record(&mut self, a: CreatureControls, b: CreatureControls) {
        self.ticks += 1;
        self.move_l1_sum +=
            f64::from((i32::from(a.move_milli) - i32::from(b.move_milli)).abs()) / 1000.0;
        if a.move_milli.signum() != b.move_milli.signum() {
            self.move_sign_diffs += 1;
        }
        if a.jump != b.jump || a.run != b.run || a.dive != b.dive {
            self.button_diffs += 1;
        }
    }

    fn merge(&mut self, other: &Self) {
        self.ticks += other.ticks;
        self.move_l1_sum += other.move_l1_sum;
        self.move_sign_diffs += other.move_sign_diffs;
        self.button_diffs += other.button_diffs;
    }
}

fn run_twin_basin_pair(
    seed: u64,
    genome: &C3Genome,
    mask_water_map: bool,
) -> Result<([TwinBasinProgress; 2], PreContactDiff), String> {
    let body = BodyProfile::duck();
    let [left_case, right_case] = TwinBasinCase::pair_for_seed(seed);
    let mut ep_l = TwinBasinEpisode::new(left_case).map_err(str::to_owned)?;
    let mut ep_r = TwinBasinEpisode::new(right_case).map_err(str::to_owned)?;
    let sensor = ep_l.shared_sensor().map_err(str::to_owned)?;
    let mut obs_l = CreatureObservation::default();
    let mut obs_r = CreatureObservation::default();
    let mut state_l = C3State::default();
    let mut state_r = C3State::default();
    let mut ctrl_l = CreatureControls::default();
    let mut ctrl_r = CreatureControls::default();
    let mut pre_diff = PreContactDiff::default();

    while !ep_l.done() || !ep_r.done() {
        let mut decided_l = false;
        let mut decided_r = false;
        let both_dry_bank = !ep_l.done()
            && !ep_r.done()
            && ep_l.progress().tick == ep_r.progress().tick
            && ep_l.progress().tick < PRE_CONTACT_CAP_TICKS
            && ep_l.on_central_dry_bank()
            && ep_r.on_central_dry_bank();

        if !ep_l.done()
            && ep_l
                .progress()
                .tick
                .is_multiple_of(u64::from(DECISION_TICKS))
        {
            ep_l.observation_with_water_map_into(&sensor, !mask_water_map, &mut obs_l)
                .map_err(str::to_owned)?;
            let out = genome
                .infer(&obs_l, &mut state_l)
                .map_err(|e| e.to_string())?;
            ctrl_l = CreatureControls::decode(&out, &body).controls;
            decided_l = true;
        }
        if !ep_r.done()
            && ep_r
                .progress()
                .tick
                .is_multiple_of(u64::from(DECISION_TICKS))
        {
            ep_r.observation_with_water_map_into(&sensor, !mask_water_map, &mut obs_r)
                .map_err(str::to_owned)?;
            let out = genome
                .infer(&obs_r, &mut state_r)
                .map_err(|e| e.to_string())?;
            ctrl_r = CreatureControls::decode(&out, &body).controls;
            decided_r = true;
        }
        if both_dry_bank && decided_l && decided_r {
            pre_diff.record(ctrl_l, ctrl_r);
        }
        if !ep_l.done() {
            ep_l.step(ctrl_l);
        }
        if !ep_r.done() {
            ep_r.step(ctrl_r);
        }
    }
    Ok(([ep_l.progress(), ep_r.progress()], pre_diff))
}

fn run_underpass_pair(
    seed: u64,
    entrance_right: bool,
    genome: &C3Genome,
    mask_water_map: bool,
) -> Result<(UnderpassProgress, UnderpassProgress, PreContactDiff), String> {
    let body = BodyProfile::duck();
    let [dry_case, wet_case] = UnderpassCase::matched_pair(seed, entrance_right);
    let mut ep_d = UnderpassEpisode::new(dry_case).map_err(str::to_owned)?;
    let mut ep_w = UnderpassEpisode::new(wet_case).map_err(str::to_owned)?;
    let sensor = ep_d.shared_sensor().map_err(str::to_owned)?;
    let mut obs_d = CreatureObservation::default();
    let mut obs_w = CreatureObservation::default();
    let mut state_d = C3State::default();
    let mut state_w = C3State::default();
    let mut ctrl_d = CreatureControls::default();
    let mut ctrl_w = CreatureControls::default();
    let mut pre_diff = PreContactDiff::default();

    while !ep_d.done() || !ep_w.done() {
        let mut decided_d = false;
        let mut decided_w = false;
        let both_dry_bank = !ep_d.done()
            && !ep_w.done()
            && ep_d.progress().tick == ep_w.progress().tick
            && ep_d.progress().tick < PRE_CONTACT_CAP_TICKS
            && ep_d.on_start_dry_bank()
            && ep_w.on_start_dry_bank();

        if !ep_d.done()
            && ep_d
                .progress()
                .tick
                .is_multiple_of(u64::from(DECISION_TICKS))
        {
            ep_d.observation_with_water_map_into(&sensor, !mask_water_map, &mut obs_d)
                .map_err(str::to_owned)?;
            let out = genome
                .infer(&obs_d, &mut state_d)
                .map_err(|e| e.to_string())?;
            ctrl_d = CreatureControls::decode(&out, &body).controls;
            decided_d = true;
        }
        if !ep_w.done()
            && ep_w
                .progress()
                .tick
                .is_multiple_of(u64::from(DECISION_TICKS))
        {
            ep_w.observation_with_water_map_into(&sensor, !mask_water_map, &mut obs_w)
                .map_err(str::to_owned)?;
            let out = genome
                .infer(&obs_w, &mut state_w)
                .map_err(|e| e.to_string())?;
            ctrl_w = CreatureControls::decode(&out, &body).controls;
            decided_w = true;
        }
        if both_dry_bank && decided_d && decided_w {
            pre_diff.record(ctrl_d, ctrl_w);
        }
        if !ep_d.done() {
            ep_d.step(ctrl_d);
        }
        if !ep_w.done() {
            ep_w.step(ctrl_w);
        }
    }
    Ok((ep_d.progress(), ep_w.progress(), pre_diff))
}

fn run_weather_visit(
    case: DuckWeatherCase,
    genome: &C3Genome,
    mask_water_map: bool,
) -> Result<DuckWeatherProgress, String> {
    let body = BodyProfile::duck();
    let mut ep = DuckWeatherEpisode::new(case).map_err(str::to_owned)?;
    let sensor = ep.shared_sensor().map_err(str::to_owned)?;
    let mut obs = CreatureObservation::default();
    let mut state = C3State::default();
    let mut ctrl = CreatureControls::default();
    while !ep.done() {
        if ep.controls_active() && ep.progress().tick.is_multiple_of(u64::from(DECISION_TICKS)) {
            ep.observation_with_water_map_into(&sensor, !mask_water_map, &mut obs)
                .map_err(str::to_owned)?;
            let out = genome.infer(&obs, &mut state).map_err(|e| e.to_string())?;
            ctrl = CreatureControls::decode(&out, &body).controls;
        }
        ep.step(ctrl);
    }
    Ok(ep.progress())
}

fn mix_seed(base: u64, domain: u64, index: usize) -> u64 {
    base.wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add((index as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9))
        ^ domain
}

fn evaluate_single(
    candidate: &ResolvedCandidate,
    evaluated_mask: bool,
    intervention: &str,
    config: &WaterEvalConfig,
    pool: &EpisodePool,
) -> Result<CandidateWaterEval, String> {
    let genome = Arc::clone(&candidate.genome);

    // 1. TwinBasinChoice matched pairs
    let twin_seeds: Vec<u64> = (0..config.pairs)
        .map(|i| mix_seed(config.seed, TWIN_SEED_MIX, i))
        .collect();
    let twin_results: Vec<([TwinBasinProgress; 2], PreContactDiff)> = pool
        .map(&twin_seeds, |&seed| {
            run_twin_basin_pair(seed, &genome, evaluated_mask)
        })
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?;
    let mut twin_pre = PreContactDiff::default();
    let mut chose_flooded = 0usize;
    let mut chose_both_sides_pairs = 0usize;
    let mut trapped_dry_pit = 0usize;
    let mut crossed_flooded_bank = 0usize;
    let mut reached_target = 0usize;
    let mut twin_fell = 0usize;
    let mut twin_dive_sum = 0.0_f64;
    let mut twin_supp_sum = 0.0_f64;
    for ([l, r], diff) in &twin_results {
        twin_pre.merge(diff);
        if l.chose_flooded_basin && r.chose_flooded_basin {
            chose_both_sides_pairs += 1;
        }
        for p in [l, r] {
            if p.chose_flooded_basin {
                chose_flooded += 1;
            }
            if p.trapped_dry_pit {
                trapped_dry_pit += 1;
            }
            if p.crossed_flooded_bank {
                crossed_flooded_bank += 1;
            }
            if p.reached_target {
                reached_target += 1;
            }
            if p.fell {
                twin_fell += 1;
            }
            twin_dive_sum += f64::from(p.dive_ticks);
            twin_supp_sum += f64::from(p.suppressed_dive_ticks);
        }
    }
    let twin_visits = config.pairs * 2;
    let twin_denom = twin_visits.max(1) as f64;
    let twin_pre_denom = twin_pre.ticks.max(1) as f64;
    let twin_basin = TwinBasinReport {
        pairs: config.pairs,
        visits: twin_visits,
        chose_flooded,
        chose_both_sides_pairs,
        trapped_dry_pit,
        crossed_flooded_bank,
        reached_target,
        fell: twin_fell,
        pre_contact_ticks_compared: twin_pre.ticks,
        pre_contact_move_l1: (twin_pre.move_l1_sum / twin_pre_denom) as f32,
        pre_contact_move_sign_diff_rate: (twin_pre.move_sign_diffs as f64 / twin_pre_denom) as f32,
        pre_contact_button_diff_rate: (twin_pre.button_diffs as f64 / twin_pre_denom) as f32,
        mean_dive_ticks: (twin_dive_sum / twin_denom) as f32,
        mean_suppressed_dive_ticks: (twin_supp_sum / twin_denom) as f32,
    };

    // 2. UnderpassFillSwitch matched pairs (both entrances)
    let underpass_tasks: Vec<(u64, bool)> = (0..config.pairs)
        .flat_map(|i| {
            let s = mix_seed(config.seed, UNDERPASS_SEED_MIX, i);
            [(s, false), (s, true)]
        })
        .collect();
    let underpass_results: Vec<(UnderpassProgress, UnderpassProgress, PreContactDiff)> = pool
        .map(&underpass_tasks, |&(seed, right)| {
            run_underpass_pair(seed, right, &genome, evaluated_mask)
        })
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?;
    let mut up_pre = PreContactDiff::default();
    let mut dry_completed = 0usize;
    let mut flooded_completed = 0usize;
    let mut both_fills_solved = 0usize;
    let mut flooded_passed_baffle = 0usize;
    let mut dry_dive_sum = 0.0_f64;
    let mut wet_dive_sum = 0.0_f64;
    let mut wet_supp_sum = 0.0_f64;
    for (d, w, diff) in &underpass_results {
        up_pre.merge(diff);
        if d.completed {
            dry_completed += 1;
        }
        if w.completed {
            flooded_completed += 1;
        }
        if d.completed && w.completed {
            both_fills_solved += 1;
        }
        if w.passed_under_baffle {
            flooded_passed_baffle += 1;
        }
        dry_dive_sum += f64::from(d.dive_ticks);
        wet_dive_sum += f64::from(w.dive_ticks);
        wet_supp_sum += f64::from(w.suppressed_dive_ticks);
    }
    let up_pairs = underpass_tasks.len();
    let up_denom = up_pairs.max(1) as f64;
    let up_pre_denom = up_pre.ticks.max(1) as f64;
    let underpass = UnderpassReport {
        matched_pairs: up_pairs,
        dry_completed,
        flooded_completed,
        both_fills_solved,
        flooded_passed_baffle,
        pre_contact_ticks_compared: up_pre.ticks,
        pre_contact_move_l1: (up_pre.move_l1_sum / up_pre_denom) as f32,
        pre_contact_button_diff_rate: (up_pre.button_diffs as f64 / up_pre_denom) as f32,
        mean_dry_dive_ticks: (dry_dive_sum / up_denom) as f32,
        mean_flooded_dive_ticks: (wet_dive_sum / up_denom) as f32,
        mean_flooded_suppressed_dive_ticks: (wet_supp_sum / up_denom) as f32,
    };

    // 3. Held-out composite swim lessons (3:1 submerged:surface, mirrored pairs)
    let mut swim_cases = Vec::with_capacity(config.pairs * 2);
    for i in 0..config.pairs {
        let s = mix_seed(config.seed, SWIM_SEED_MIX, i);
        let mut pair = DuckSwimCase::pair_for_seed(s);
        let submerged = (i % 4) != 3;
        pair[0].submerged_target = submerged;
        pair[1].submerged_target = submerged;
        swim_cases.extend(pair);
    }
    let swim_prog: Vec<DuckSwimProgress> = pool
        .map(&swim_cases, |&case| {
            duck_recipe::run_swim_model(case, &genome, evaluated_mask).map_err(|e| e.to_string())
        })
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?;
    let mut submerged_visits = 0usize;
    let mut submerged_completed = 0usize;
    let mut submerged_underwater_hits = 0usize;
    let mut surface_visits = 0usize;
    let mut surface_completed = 0usize;
    let mut surface_hits = 0usize;
    let mut far_bank_landings = 0usize;
    let mut both_ways_pairs = 0usize;
    let mut stages_sum = 0.0_f64;
    let mut max_sub_sum = 0.0_f64;
    let mut dive_sum = 0.0_f64;
    let mut strokes_sum = 0.0_f64;
    let mut supp_sum = 0.0_f64;
    for pair in swim_cases.chunks_exact(2).zip(swim_prog.chunks_exact(2)) {
        let ([c0, c1], [p0, p1]) = (pair.0, pair.1) else {
            continue;
        };
        if p0.completed && p1.completed {
            both_ways_pairs += 1;
        }
        for (c, p) in [(c0, p0), (c1, p1)] {
            if c.submerged_target {
                submerged_visits += 1;
                if p.completed {
                    submerged_completed += 1;
                }
                if p.underwater_reached {
                    submerged_underwater_hits += 1;
                }
            } else {
                surface_visits += 1;
                if p.completed {
                    surface_completed += 1;
                }
            }
            if p.surface_reached {
                surface_hits += 1;
            }
            if p.far_bank_landed {
                far_bank_landings += 1;
            }
            stages_sum += f64::from(p.stages_reached);
            max_sub_sum += f64::from(p.max_submerged_milli) / 1000.0;
            dive_sum += f64::from(p.dive_ticks);
            strokes_sum += f64::from(p.swim_strokes);
            supp_sum += f64::from(p.suppressed_dive_ticks);
        }
    }
    let swim_visits = swim_prog.len();
    let swim_denom = swim_visits.max(1) as f64;
    let swim = SwimReport {
        pairs: config.pairs,
        visits: swim_visits,
        submerged_visits,
        submerged_completed,
        submerged_underwater_hits,
        surface_visits,
        surface_completed,
        both_ways_pairs,
        surface_hits,
        far_bank_landings,
        mean_stages: (stages_sum / swim_denom) as f32,
        mean_max_submerged: (max_sub_sum / swim_denom) as f32,
        mean_dive_ticks: (dive_sum / swim_denom) as f32,
        mean_swim_strokes: (strokes_sum / swim_denom) as f32,
        mean_suppressed_dive_ticks: (supp_sum / swim_denom) as f32,
    };

    // 4. Held-out live Clock weather visits (Steps, mirrored entrances)
    let mut weather_reports = Vec::with_capacity(config.weathers.len());
    for &weather in &config.weathers {
        let mut cases = Vec::with_capacity(config.weather_pairs * 2);
        for i in 0..config.weather_pairs {
            let s = mix_seed(config.seed, WEATHER_SEED_MIX ^ (weather as u64 + 1), i);
            for entrance_right in [false, true] {
                cases.push(DuckWeatherCase::new(
                    DuckCase {
                        seed: s,
                        pattern: ClockDuckCoursePattern::Steps,
                        entrance_right,
                        clock_second: 11 * 3600 + 39 * 60 + 31,
                        width: 800,
                        height: 480,
                    },
                    weather,
                ));
            }
        }
        let progs: Vec<DuckWeatherProgress> = pool
            .map(&cases, |&c| run_weather_visit(c, &genome, evaluated_mask))
            .into_iter()
            .collect::<Result<Vec<_>, _>>()?;
        let mut exits = 0usize;
        let mut both_ways = 0usize;
        let mut falls = 0usize;
        let mut timeouts = 0usize;
        let mut wp_sum = 0.0_f64;
        let mut sub_sum = 0.0_f64;
        let mut w_dive_sum = 0.0_f64;
        let mut w_supp_sum = 0.0_f64;
        let mut saw_map = 0usize;
        let mut immersed = 0usize;
        for pair in progs.chunks_exact(2) {
            if pair[0].outcome == Some(ClockDuckOutcome::Exited)
                && pair[1].outcome == Some(ClockDuckOutcome::Exited)
            {
                both_ways += 1;
            }
            for p in pair {
                match p.outcome {
                    Some(ClockDuckOutcome::Exited) => exits += 1,
                    Some(ClockDuckOutcome::Fell) => falls += 1,
                    _ => timeouts += 1,
                }
                wp_sum += f64::from(p.waypoints);
                sub_sum += f64::from(p.max_submerged_milli) / 1000.0;
                w_dive_sum += f64::from(p.dive_ticks);
                w_supp_sum += f64::from(p.suppressed_dive_ticks);
                if p.first_water_map_tick.is_some() {
                    saw_map += 1;
                }
                if p.first_immersion_tick.is_some() {
                    immersed += 1;
                }
            }
        }
        let n = progs.len().max(1) as f64;
        weather_reports.push(WeatherReport {
            weather,
            visits: progs.len(),
            exits,
            both_ways_pairs: both_ways,
            falls,
            timeouts,
            mean_waypoints: (wp_sum / n) as f32,
            mean_max_submerged: (sub_sum / n) as f32,
            mean_dive_ticks: (w_dive_sum / n) as f32,
            mean_suppressed_dive_ticks: (w_supp_sum / n) as f32,
            saw_water_map_visits: saw_map,
            immersed_visits: immersed,
        });
    }

    // 5. Held-out dry retention on qualification courses
    let mut dry_retention = Vec::with_capacity(config.dry_patterns.len());
    for &pat in &config.dry_patterns {
        let cases: Vec<_> = if config.dry_pairs == 0 {
            Vec::new()
        } else {
            creature_task::qualification_cases(
                CreatureTask::ClockDuck,
                config.seed,
                config.dry_pairs,
                &[CoursePattern::ClockDuck(pat)],
            )
            .into_iter()
            .flatten()
            .collect()
        };
        let visits: Vec<_> = pool
            .map(&cases, |&c| {
                duck_recipe::run_model_masked(c, &genome, false, evaluated_mask)
                    .map_err(|e| e.to_string())
            })
            .into_iter()
            .collect::<Result<Vec<_>, _>>()?;
        let mut exits = 0usize;
        let mut left_exits = 0usize;
        let mut right_exits = 0usize;
        let mut both_ways = 0usize;
        let mut falls = 0usize;
        let mut timeouts = 0usize;
        for pair in visits.chunks_exact(2) {
            let l_ok = pair[0].progress.outcome == Some(ClockDuckOutcome::Exited);
            let r_ok = pair[1].progress.outcome == Some(ClockDuckOutcome::Exited);
            if l_ok {
                left_exits += 1;
            }
            if r_ok {
                right_exits += 1;
            }
            if l_ok && r_ok {
                both_ways += 1;
            }
            for v in pair {
                match v.progress.outcome {
                    Some(ClockDuckOutcome::Exited) => exits += 1,
                    Some(ClockDuckOutcome::Fell) => falls += 1,
                    _ => timeouts += 1,
                }
            }
        }
        dry_retention.push(DryRetentionReport {
            pattern: pat,
            visits: visits.len(),
            exits,
            left_exits,
            right_exits,
            both_ways_pairs: both_ways,
            falls,
            timeouts,
        });
    }

    Ok(CandidateWaterEval {
        label: candidate.label.clone(),
        source_run_id: candidate.source_run_id.clone(),
        genome_id: candidate.genome.id().to_owned(),
        generation: candidate.generation,
        selector: candidate.selector.clone(),
        recorded_mask_water_map: candidate.recorded_mask_water_map,
        evaluated_mask_water_map: evaluated_mask,
        intervention: intervention.to_owned(),
        seed: config.seed,
        twin_basin,
        underpass,
        swim,
        weather: weather_reports,
        dry_retention,
    })
}

/// Evaluates one or more resolved candidates across all matched water transfer,
/// counterfactual masking, held-out swimming, unseen weather, and dry-retention suites.
pub fn evaluate_water_transfer(
    candidates: &[ResolvedCandidate],
    config: &WaterEvalConfig,
    pool: &EpisodePool,
) -> Result<WaterEvalReport, String> {
    config.validate()?;
    let mut entries = Vec::new();
    for cand in candidates {
        for (eval_mask, intervention) in
            intervention_plans(cand.recorded_mask_water_map, config.intervention)
        {
            entries.push(evaluate_single(
                cand,
                eval_mask,
                intervention,
                config,
                pool,
            )?);
        }
    }
    Ok(WaterEvalReport {
        config: config.clone(),
        entries,
    })
}

/// Renders a side-by-side Markdown summary of a [`WaterEvalReport`].
pub fn render_markdown(report: &WaterEvalReport) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "# Clock Duck v8 Water-Vision & Transfer Evaluation (seed={})\n",
        report.config.seed
    );
    let _ = writeln!(
        out,
        "## Provenance\n\n| Entry | Selector | Gen | Genome | Recorded Mask | Eval Mask | Intervention |"
    );
    let _ = writeln!(out, "| --- | --- | ---: | --- | :---: | :---: | --- |");
    for e in &report.entries {
        let _ = writeln!(
            out,
            "| {} | {} | {} | `{}` | {} | {} | {} |",
            e.label,
            e.selector,
            e.generation.map_or_else(|| "-".into(), |g| format!("G{g}")),
            &e.genome_id[..12.min(e.genome_id.len())],
            e.recorded_mask_water_map,
            e.evaluated_mask_water_map,
            e.intervention,
        );
    }

    let _ = writeln!(
        out,
        "\n## 1. Matched TwinBasinChoice (Pre-Contact Vision)\n\n| Entry (Mode) | Chose Flooded | Both Sides | Crossed Bank | Reached Target | Dry Pit Trap | Pre-Contact Δmove | Pre-Contact Δbtn |"
    );
    let _ = writeln!(
        out,
        "| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |"
    );
    for e in &report.entries {
        let t = &e.twin_basin;
        let _ = writeln!(
            out,
            "| {} ({}) | {}/{} | {}/{} | {}/{} | {}/{} | {}/{} | {:.3} | {:.1}% |",
            e.label,
            e.intervention,
            t.chose_flooded,
            t.visits,
            t.chose_both_sides_pairs,
            t.pairs,
            t.crossed_flooded_bank,
            t.visits,
            t.reached_target,
            t.visits,
            t.trapped_dry_pit,
            t.visits,
            t.pre_contact_move_l1,
            t.pre_contact_button_diff_rate * 100.0,
        );
    }

    let _ = writeln!(
        out,
        "\n## 2. Matched UnderpassFillSwitch (Dry Walk+Jump vs Flooded Dive)\n\n| Entry (Mode) | Dry OK | Flooded OK | Both Fills | Flooded Baffle | Pre-Contact Δmove | Pre-Contact Δbtn | Wet Dive / Supp |"
    );
    let _ = writeln!(
        out,
        "| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |"
    );
    for e in &report.entries {
        let u = &e.underpass;
        let _ = writeln!(
            out,
            "| {} ({}) | {}/{} | {}/{} | {}/{} | {}/{} | {:.3} | {:.1}% | {:.1} / {:.1} |",
            e.label,
            e.intervention,
            u.dry_completed,
            u.matched_pairs,
            u.flooded_completed,
            u.matched_pairs,
            u.both_fills_solved,
            u.matched_pairs,
            u.flooded_passed_baffle,
            u.matched_pairs,
            u.pre_contact_move_l1,
            u.pre_contact_button_diff_rate * 100.0,
            u.mean_flooded_dive_ticks,
            u.mean_flooded_suppressed_dive_ticks,
        );
    }

    let _ = writeln!(
        out,
        "\n## 3. Held-Out Composite Swim Lessons\n\n| Entry (Mode) | Sub Comp | Sub Hit | Surf Comp | Both Ways | Far Bank | Mean Stages | Dive / Supp |"
    );
    let _ = writeln!(
        out,
        "| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |"
    );
    for e in &report.entries {
        let s = &e.swim;
        let _ = writeln!(
            out,
            "| {} ({}) | {}/{} | {}/{} | {}/{} | {}/{} | {}/{} | {:.2} | {:.1} / {:.1} |",
            e.label,
            e.intervention,
            s.submerged_completed,
            s.submerged_visits,
            s.submerged_underwater_hits,
            s.submerged_visits,
            s.surface_completed,
            s.surface_visits,
            s.both_ways_pairs,
            s.pairs,
            s.far_bank_landings,
            s.visits,
            s.mean_stages,
            s.mean_dive_ticks,
            s.mean_suppressed_dive_ticks,
        );
    }

    if !report.config.weathers.is_empty() {
        let _ = writeln!(
            out,
            "\n## 4. Held-Out Clock Weather Visits (Steps)\n\n| Entry (Mode) | Weather | Exits | Both Ways | Falls | Timeouts | Max Sub | Dive / Supp |"
        );
        let _ = writeln!(
            out,
            "| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |"
        );
        for e in &report.entries {
            for w in &e.weather {
                let _ = writeln!(
                    out,
                    "| {} ({}) | {} | {}/{} | {}/{} | {} | {} | {:.2} | {:.1} / {:.1} |",
                    e.label,
                    e.intervention,
                    w.weather.slug(),
                    w.exits,
                    w.visits,
                    w.both_ways_pairs,
                    w.visits / 2,
                    w.falls,
                    w.timeouts,
                    w.mean_max_submerged,
                    w.mean_dive_ticks,
                    w.mean_suppressed_dive_ticks,
                );
            }
        }
    }

    if !report.config.dry_patterns.is_empty() && report.config.dry_pairs > 0 {
        let _ = writeln!(
            out,
            "\n## 5. Held-Out Dry Retention\n\n| Entry (Mode) | Pattern | Exits | L / R | Both Ways | Falls | Timeouts |"
        );
        let _ = writeln!(out, "| --- | --- | ---: | ---: | ---: | ---: | ---: |");
        for e in &report.entries {
            for d in &e.dry_retention {
                let _ = writeln!(
                    out,
                    "| {} ({}) | {} | {}/{} | {}/{} | {}/{} | {} | {} |",
                    e.label,
                    e.intervention,
                    d.pattern.slug(),
                    d.exits,
                    d.visits,
                    d.left_exits,
                    d.right_exits,
                    d.both_ways_pairs,
                    d.visits / 2,
                    d.falls,
                    d.timeouts,
                );
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::training_workers::WorkerConfig;

    #[test]
    fn water_eval_proves_zero_pre_contact_divergence_when_masked_and_nonzero_when_vision_exposed() {
        let pool = EpisodePool::new(WorkerConfig::Fixed { workers: 2 }).unwrap();
        // Genome seed 42, idx 22 is verified to react immediately to water_cells from the dry bank.
        let genome = Arc::new(C3Genome::random(42, 22));
        let vision_cand = ResolvedCandidate {
            label: "vision-arm".into(),
            source_run_id: Some("v8-ab-vision".into()),
            selector: "champion".into(),
            generation: Some(10),
            recorded_mask_water_map: false,
            live_summary: None,
            genome: Arc::clone(&genome),
        };
        let masked_cand = ResolvedCandidate {
            label: "masked-arm".into(),
            source_run_id: Some("v8-ab-masked".into()),
            selector: "champion".into(),
            generation: Some(10),
            recorded_mask_water_map: true,
            live_summary: None,
            genome,
        };
        let cfg = WaterEvalConfig {
            seed: 42,
            pairs: 2,
            weather_pairs: 1,
            dry_pairs: 1,
            dry_patterns: vec![ClockDuckCoursePattern::Steps],
            weathers: vec![ClockWeatherKind::Aquarium],
            intervention: WaterInterventionMode::Both,
        };
        let report = evaluate_water_transfer(&[vision_cand, masked_cand], &cfg, &pool).unwrap();
        assert_eq!(report.entries.len(), 4);

        let vis_matched = &report.entries[0];
        let vis_lesion = &report.entries[1];
        let mask_matched = &report.entries[2];
        let mask_exposed = &report.entries[3];

        assert_eq!(vis_matched.intervention, "matched");
        assert!(!vis_matched.evaluated_mask_water_map);
        assert_eq!(vis_lesion.intervention, "lesion_no_water_map");
        assert!(vis_lesion.evaluated_mask_water_map);
        assert_eq!(mask_matched.intervention, "matched");
        assert!(mask_matched.evaluated_mask_water_map);
        assert_eq!(mask_exposed.intervention, "exposed_water_map");
        assert!(!mask_exposed.evaluated_mask_water_map);

        // When water_cells is masked, matched pairs have bit-identical dry-bank observations,
        // so pre-contact action divergence MUST be strictly 0.0 on both TwinBasin and Underpass.
        for masked in [vis_lesion, mask_matched] {
            assert!(masked.twin_basin.pre_contact_ticks_compared > 0);
            assert_eq!(masked.twin_basin.pre_contact_move_l1, 0.0);
            assert_eq!(masked.twin_basin.pre_contact_move_sign_diff_rate, 0.0);
            assert_eq!(masked.twin_basin.pre_contact_button_diff_rate, 0.0);
            assert!(masked.underpass.pre_contact_ticks_compared > 0);
            assert_eq!(masked.underpass.pre_contact_move_l1, 0.0);
            assert_eq!(masked.underpass.pre_contact_button_diff_rate, 0.0);
        }

        // When water_cells is visible to this map-sensitive genome, pre-contact actions diverge
        // on the dry start bank before any water contact occurs.
        for visible in [vis_matched, mask_exposed] {
            assert!(
                visible.twin_basin.pre_contact_move_l1 > 0.0
                    || visible.twin_basin.pre_contact_button_diff_rate > 0.0,
                "expected visible water_cells to induce pre-contact divergence on TwinBasin"
            );
            assert!(
                visible.underpass.pre_contact_move_l1 > 0.0
                    || visible.underpass.pre_contact_button_diff_rate > 0.0,
                "expected visible water_cells to induce pre-contact divergence on Underpass"
            );
        }

        // Identical genome under identical evaluation mask produces bit-identical metrics.
        assert_eq!(vis_matched.twin_basin, mask_exposed.twin_basin);
        assert_eq!(vis_lesion.twin_basin, mask_matched.twin_basin);
        assert_eq!(vis_matched.underpass, mask_exposed.underpass);
        assert_eq!(vis_lesion.underpass, mask_matched.underpass);

        let md = render_markdown(&report);
        assert!(md.contains("TwinBasinChoice"));
        assert!(md.contains("UnderpassFillSwitch"));
        assert!(md.contains("lesion_no_water_map"));
        assert!(md.contains("exposed_water_map"));
    }
}
