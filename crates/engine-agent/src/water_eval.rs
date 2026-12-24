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
    duck_swim::{DuckSwimCase, DuckSwimEpisode, DuckSwimKind, DuckSwimProgress},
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
const BANK_EXIT_SEED_MIX: u64 = 0x4241_4E4B_4556_414C;
const GOAL_CONTRAST_SEED_MIX: u64 = 0x474F_414C_434F_4E54;
const WEATHER_SEED_MIX: u64 = 0x5745_4154_4845_5245;
const PRE_CONTACT_CAP_TICKS: u64 = 180;
const HIGH_BANK_THRESHOLD_R: f32 = 0.75;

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
            Self::Genome(id) => format!("genome:{}", id.chars().take(12).collect::<String>()),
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
    pub mask_provenance: String,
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
                ClockWeatherKind::LightRain,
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
    pub departed_flooded: usize,
    pub departed_both_sides_pairs: usize,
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
    pub flooded_completed_with_dive: usize,
    pub flooded_completed_without_dive: usize,
    pub both_fills_solved: usize,
    pub flooded_passed_baffle: usize,
    pub flooded_passed_baffle_with_dive: usize,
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
    #[serde(default)]
    pub submerged_near_surface_hits: usize,
    #[serde(default)]
    pub submerged_both_ways_pairs: usize,
    pub surface_visits: usize,
    pub surface_completed: usize,
    #[serde(default)]
    pub surface_both_ways_pairs: usize,
    pub both_ways_pairs: usize,
    pub surface_hits: usize,
    #[serde(default)]
    pub far_bank_contacts: usize,
    pub far_bank_landings: usize,
    #[serde(default)]
    pub mean_max_far_bank_streak: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mean_underwater_tick: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mean_surface_tick: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mean_ascent_lateral_error_r: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mean_surface_remaining_ticks: Option<f32>,
    pub mean_stages: f32,
    pub mean_max_submerged: f32,
    pub mean_dive_ticks: f32,
    pub mean_swim_strokes: f32,
    pub mean_suppressed_dive_ticks: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BankExitReport {
    pub pairs: usize,
    pub visits: usize,
    pub completed: usize,
    pub both_ways_pairs: usize,
    #[serde(default)]
    pub left_completed: usize,
    #[serde(default)]
    pub right_completed: usize,
    #[serde(default)]
    pub low_bank_visits: usize,
    #[serde(default)]
    pub low_bank_completed: usize,
    #[serde(default)]
    pub low_bank_both_ways_pairs: usize,
    #[serde(default)]
    pub high_bank_visits: usize,
    #[serde(default)]
    pub high_bank_completed: usize,
    #[serde(default)]
    pub high_bank_both_ways_pairs: usize,
    pub far_bank_contacts: usize,
    pub mean_max_far_bank_streak: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mean_completion_ticks: Option<f32>,
    pub mean_dive_ticks: f32,
    pub mean_swim_strokes: f32,
    pub mean_suppressed_dive_ticks: f32,
}

/// Held-out paired goal-contrast suite: identical near-bank starts (`2.5..=6.5r`)
/// evaluated under both an inland far-bank target (`BankExit`) and a back-in-pool
/// waypoint followed by the same far-bank exit (`BankReturn`), checking event order
/// against first dry contact.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BankGoalContrastReport {
    pub pairs: usize,
    pub starts: usize,
    pub ordinary_completed: usize,
    pub ordinary_clean: usize,
    pub ordinary_incidental_pool_hits: usize,
    pub ordinary_both_ways_pairs: usize,
    pub return_pool_hits: usize,
    pub return_pool_hits_before_dry: usize,
    pub return_completed: usize,
    pub return_clean: usize,
    pub return_both_ways_pairs: usize,
    pub return_clean_both_ways_pairs: usize,
    pub both_routes_clean_starts: usize,
    pub both_routes_clean_both_ways_pairs: usize,
    pub low_bank_starts: usize,
    pub low_bank_return_clean: usize,
    pub low_bank_both_routes_clean: usize,
    pub high_bank_starts: usize,
    pub high_bank_return_clean: usize,
    pub high_bank_both_routes_clean: usize,
    pub mean_return_max_far_bank_streak: f32,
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
    pub saw_before_immersion_visits: usize,
    pub mean_first_water_map_tick: Option<f32>,
    pub mean_first_immersion_tick: Option<f32>,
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
    pub mask_provenance: String,
    pub evaluated_mask_water_map: bool,
    pub intervention: String,
    pub seed: u64,
    pub twin_basin: TwinBasinReport,
    pub underpass: UnderpassReport,
    pub swim: SwimReport,
    pub bank_exit: BankExitReport,
    #[serde(default)]
    pub bank_goal_contrast: BankGoalContrastReport,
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
            let snapshot = Trainer::read_snapshot(dir)?;
            let committed_mask = snapshot.config.mask_water_map;
            let run_name = dir
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("run")
                .to_owned();
            let (genome, generation, recorded_mask, mask_provenance, live_summary) = match selector
            {
                WaterEvalSelector::Champion => {
                    let (champ, g) = snapshot
                        .champion
                        .ok_or_else(|| "No generation has finished".to_owned())?;
                    (
                        g,
                        Some(champ.generation),
                        committed_mask,
                        "run_committed_config".to_owned(),
                        None,
                    )
                }
                WaterEvalSelector::LiveChampion => {
                    let (live, g) = Trainer::read_live_champion(dir)?;
                    let gen_num = Some(live.generation);
                    let mask = live.context.mask_water_map;
                    (
                        Arc::new(g),
                        gen_num,
                        mask,
                        "live_champion_context".to_owned(),
                        Some(live),
                    )
                }
                WaterEvalSelector::Genome(spec) => {
                    let path = Path::new(spec);
                    let g = if path.is_file() {
                        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
                        C3Genome::from_json(&bytes).map_err(|e| e.to_string())?
                    } else {
                        Trainer::read_genome(dir, spec)?
                    };
                    let live_match = Trainer::read_live_champion(dir)
                        .ok()
                        .filter(|(live, _)| live.genome == g.id());
                    let (gen_num, mask, provenance, live_sum) = if let Some((live, _)) = live_match
                    {
                        (
                            Some(live.generation),
                            live.context.mask_water_map,
                            "live_champion_context".to_owned(),
                            Some(live),
                        )
                    } else {
                        let gen_num = snapshot
                            .archive
                            .iter()
                            .find(|(c, _)| c.genome == g.id())
                            .map(|(c, _)| c.generation)
                            .or_else(|| {
                                snapshot
                                    .history
                                    .iter()
                                    .rev()
                                    .find(|h| h.champion.genome == g.id())
                                    .map(|h| h.generation)
                            });
                        (
                            gen_num,
                            committed_mask,
                            "run_committed_config_assumed".to_owned(),
                            None,
                        )
                    };
                    (Arc::new(g), gen_num, mask, provenance, live_sum)
                }
            };
            genome.binding().bind(&body)?;
            Ok(ResolvedCandidate {
                label: run_name.clone(),
                source_run_id: Some(run_name),
                selector: selector.label(),
                generation,
                recorded_mask_water_map: recorded_mask,
                mask_provenance,
                live_summary,
                genome,
            })
        }
        WaterEvalInput::Brain { spec, library } => {
            let lib_dir = match library {
                Some(d) => d.clone(),
                None => creature_brains::default_library_dir().map_err(|e| e.to_string())?,
            };
            let (entry, recorded): (CreatureBrainEntry, bool) =
                creature_brains::load_spec_with_provenance(&lib_dir, spec)
                    .map_err(|e| e.to_string())?;
            let genome = entry.bind_for(&body).map_err(|e| e.to_string())?;
            Ok(ResolvedCandidate {
                label: entry.slug.clone(),
                source_run_id: entry.origin.source_run_id.clone(),
                selector: format!("brain:{}", entry.slug),
                generation: entry.origin.generation,
                recorded_mask_water_map: entry.origin.mask_water_map,
                mask_provenance: if recorded {
                    "brain_library_entry".into()
                } else {
                    "raw_file_assumed_visible".into()
                },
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

    // A returning duck has already experienced leaving the bank or touching water.
    // Compare only the uninterrupted initial dry-bank approach across every tick.
    let mut comparing_approach = true;
    while !ep_l.done() || !ep_r.done() {
        let mut decided_l = false;
        let mut decided_r = false;
        comparing_approach = comparing_approach
            && !ep_l.done()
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
        if comparing_approach && decided_l && decided_r {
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

    // A returning duck has already experienced leaving the bank or touching water.
    // Compare only the uninterrupted initial dry-bank approach across every tick.
    let mut comparing_approach = true;
    while !ep_d.done() || !ep_w.done() {
        let mut decided_d = false;
        let mut decided_w = false;
        comparing_approach = comparing_approach
            && !ep_d.done()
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
        if comparing_approach && decided_d && decided_w {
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

fn run_bank_exit_visit(
    case: DuckSwimCase,
    genome: &C3Genome,
    mask_water_map: bool,
) -> Result<(DuckSwimProgress, bool), String> {
    let body = BodyProfile::duck();
    let mut ep = DuckSwimEpisode::new(case).map_err(str::to_owned)?;
    let is_high_bank = ep.far_bank_height_r() >= HIGH_BANK_THRESHOLD_R;
    let sensor = ep.shared_sensor().map_err(str::to_owned)?;
    let mut obs = CreatureObservation::default();
    let mut state = C3State::default();
    let mut ctrl = CreatureControls::default();
    while !ep.done() {
        if ep.progress().tick.is_multiple_of(u64::from(DECISION_TICKS)) {
            ep.observation_with_water_map_into(&sensor, !mask_water_map, &mut obs)
                .map_err(str::to_owned)?;
            let out = genome.infer(&obs, &mut state).map_err(|e| e.to_string())?;
            ctrl = CreatureControls::decode(&out, &body).controls;
        }
        ep.step(ctrl);
    }
    Ok((ep.progress(), is_high_bank))
}

struct BankGoalContrastStartResult {
    is_high_bank: bool,
    ordinary_completed: bool,
    ordinary_clean: bool,
    ordinary_incidental_pool_hit: bool,
    return_pool_hit: bool,
    return_pool_before_dry: bool,
    return_completed: bool,
    return_clean: bool,
    both_routes_clean: bool,
    return_max_far_bank_streak: u32,
}

fn run_bank_goal_contrast_start(
    seed: u64,
    entrance_right: bool,
    genome: &C3Genome,
    mask_water_map: bool,
) -> Result<BankGoalContrastStartResult, String> {
    let body = BodyProfile::duck();
    let exit_case = DuckSwimCase {
        seed,
        entrance_right,
        width: 800,
        height: 480,
        kind: DuckSwimKind::BankExit,
    };
    let return_case = DuckSwimCase {
        kind: DuckSwimKind::BankReturn,
        ..exit_case
    };

    // Ordinary BankExit from the exact near-bank start.
    let mut ep_exit = DuckSwimEpisode::new(exit_case).map_err(str::to_owned)?;
    let is_high_bank = ep_exit.far_bank_height_r() >= HIGH_BANK_THRESHOLD_R;
    let sensor = ep_exit.shared_sensor().map_err(str::to_owned)?;
    let mut obs = CreatureObservation::default();
    let mut state = C3State::default();
    let mut ctrl = CreatureControls::default();
    let mut ordinary_incidental_pool_hit = false;
    while !ep_exit.done() {
        if ep_exit
            .progress()
            .tick
            .is_multiple_of(u64::from(DECISION_TICKS))
        {
            ep_exit
                .observation_with_water_map_into(&sensor, !mask_water_map, &mut obs)
                .map_err(str::to_owned)?;
            let out = genome.infer(&obs, &mut state).map_err(|e| e.to_string())?;
            ctrl = CreatureControls::decode(&out, &body).controls;
        }
        ep_exit.step(ctrl);
        if ep_exit.progress().first_dry_contact_tick.is_none() && ep_exit.at_return_waypoint() {
            ordinary_incidental_pool_hit = true;
        }
    }
    let exit_prog = ep_exit.progress();
    let ordinary_completed = exit_prog.completed;
    let ordinary_clean = ordinary_completed && !ordinary_incidental_pool_hit;

    // Paired BankReturn from the bit-identical start with the initial target in the pool.
    let mut ep_ret = DuckSwimEpisode::new(return_case).map_err(str::to_owned)?;
    let mut state_ret = C3State::default();
    let mut ctrl_ret = CreatureControls::default();
    while !ep_ret.done() {
        if ep_ret
            .progress()
            .tick
            .is_multiple_of(u64::from(DECISION_TICKS))
        {
            ep_ret
                .observation_with_water_map_into(&sensor, !mask_water_map, &mut obs)
                .map_err(str::to_owned)?;
            let out = genome
                .infer(&obs, &mut state_ret)
                .map_err(|e| e.to_string())?;
            ctrl_ret = CreatureControls::decode(&out, &body).controls;
        }
        ep_ret.step(ctrl_ret);
    }
    let ret_prog = ep_ret.progress();
    let return_pool_hit = ret_prog.surface_reached;
    let return_pool_before_dry = ret_prog
        .surface_tick
        .is_some_and(|st| ret_prog.first_dry_contact_tick.is_none_or(|dt| st < dt));
    let return_completed = ret_prog.completed;
    let return_clean = return_completed && return_pool_before_dry;

    Ok(BankGoalContrastStartResult {
        is_high_bank,
        ordinary_completed,
        ordinary_clean,
        ordinary_incidental_pool_hit,
        return_pool_hit,
        return_pool_before_dry,
        return_completed,
        return_clean,
        both_routes_clean: ordinary_clean && return_clean,
        return_max_far_bank_streak: ret_prog.max_far_bank_streak,
    })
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
    let mut departed_flooded = 0usize;
    let mut departed_both_sides_pairs = 0usize;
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
        if l.departed_flooded_side && r.departed_flooded_side {
            departed_both_sides_pairs += 1;
        }
        if l.chose_flooded_basin && r.chose_flooded_basin {
            chose_both_sides_pairs += 1;
        }
        for p in [l, r] {
            if p.departed_flooded_side {
                departed_flooded += 1;
            }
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
        departed_flooded,
        departed_both_sides_pairs,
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
    let mut flooded_completed_with_dive = 0usize;
    let mut flooded_completed_without_dive = 0usize;
    let mut both_fills_solved = 0usize;
    let mut flooded_passed_baffle = 0usize;
    let mut flooded_passed_baffle_with_dive = 0usize;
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
            if w.dived_before_baffle {
                flooded_completed_with_dive += 1;
            } else {
                flooded_completed_without_dive += 1;
            }
        }
        if d.completed && w.completed {
            both_fills_solved += 1;
        }
        if w.passed_under_baffle {
            flooded_passed_baffle += 1;
            if w.dived_before_baffle {
                flooded_passed_baffle_with_dive += 1;
            }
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
        flooded_completed_with_dive,
        flooded_completed_without_dive,
        both_fills_solved,
        flooded_passed_baffle,
        flooded_passed_baffle_with_dive,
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
        let kind = if (i % 4) != 3 {
            DuckSwimKind::Submerged
        } else {
            DuckSwimKind::Surface
        };
        pair[0].kind = kind;
        pair[1].kind = kind;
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
    let mut submerged_near_surface_hits = 0usize;
    let mut submerged_both_ways_pairs = 0usize;
    let mut surface_visits = 0usize;
    let mut surface_completed = 0usize;
    let mut surface_both_ways_pairs = 0usize;
    let mut surface_hits = 0usize;
    let mut far_bank_contacts = 0usize;
    let mut far_bank_landings = 0usize;
    let mut both_ways_pairs = 0usize;
    let mut streak_sum = 0.0_f64;
    let mut uw_tick_sum = 0.0_f64;
    let mut uw_tick_count = 0usize;
    let mut surf_tick_sum = 0.0_f64;
    let mut surf_tick_count = 0usize;
    let mut lat_err_sum = 0.0_f64;
    let mut lat_err_count = 0usize;
    let mut surf_rem_sum = 0.0_f64;
    let mut surf_rem_count = 0usize;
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
            if c0.is_submerged() {
                submerged_both_ways_pairs += 1;
            } else {
                surface_both_ways_pairs += 1;
            }
        }
        for (c, p) in [(c0, p0), (c1, p1)] {
            if c.is_submerged() {
                submerged_visits += 1;
                if p.completed {
                    submerged_completed += 1;
                }
                if p.underwater_reached {
                    submerged_underwater_hits += 1;
                }
                if p.first_ascent_near_surface_tick.is_some() {
                    submerged_near_surface_hits += 1;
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
            if p.far_bank_contact {
                far_bank_contacts += 1;
            }
            if p.far_bank_landed {
                far_bank_landings += 1;
            }
            if let Some(t) = p.underwater_tick {
                uw_tick_sum += t as f64;
                uw_tick_count += 1;
            }
            if let Some(t) = p.surface_tick {
                surf_tick_sum += t as f64;
                surf_tick_count += 1;
            }
            if let Some(err) = p.ascent_lateral_error_milli_r {
                lat_err_sum += f64::from(err) / 1000.0;
                lat_err_count += 1;
            }
            if let Some(rem) = p.surface_remaining_ticks {
                surf_rem_sum += rem as f64;
                surf_rem_count += 1;
            }
            streak_sum += f64::from(p.max_far_bank_streak);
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
        submerged_near_surface_hits,
        submerged_both_ways_pairs,
        surface_visits,
        surface_completed,
        surface_both_ways_pairs,
        both_ways_pairs,
        surface_hits,
        far_bank_contacts,
        far_bank_landings,
        mean_max_far_bank_streak: (streak_sum / swim_denom) as f32,
        mean_underwater_tick: (uw_tick_count > 0)
            .then(|| (uw_tick_sum / uw_tick_count as f64) as f32),
        mean_surface_tick: (surf_tick_count > 0)
            .then(|| (surf_tick_sum / surf_tick_count as f64) as f32),
        mean_ascent_lateral_error_r: (lat_err_count > 0)
            .then(|| (lat_err_sum / lat_err_count as f64) as f32),
        mean_surface_remaining_ticks: (surf_rem_count > 0)
            .then(|| (surf_rem_sum / surf_rem_count as f64) as f32),
        mean_stages: (stages_sum / swim_denom) as f32,
        mean_max_submerged: (max_sub_sum / swim_denom) as f32,
        mean_dive_ticks: (dive_sum / swim_denom) as f32,
        mean_swim_strokes: (strokes_sum / swim_denom) as f32,
        mean_suppressed_dive_ticks: (supp_sum / swim_denom) as f32,
    };

    // 3b. Held-out mirrored in-water bank-exit lessons (split by bank height & entrance)
    let mut bank_exit_cases = Vec::with_capacity(config.pairs * 2);
    for i in 0..config.pairs {
        let s = mix_seed(config.seed, BANK_EXIT_SEED_MIX, i);
        let mut pair = DuckSwimCase::pair_for_seed(s);
        pair[0].kind = DuckSwimKind::BankExit;
        pair[1].kind = DuckSwimKind::BankExit;
        bank_exit_cases.extend(pair);
    }
    let bank_exit_runs: Vec<(DuckSwimProgress, bool)> = pool
        .map(&bank_exit_cases, |&case| {
            run_bank_exit_visit(case, &genome, evaluated_mask)
        })
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?;
    let mut be_completed = 0usize;
    let mut be_both_ways = 0usize;
    let mut be_left_completed = 0usize;
    let mut be_right_completed = 0usize;
    let mut be_low_visits = 0usize;
    let mut be_low_completed = 0usize;
    let mut be_low_both_ways = 0usize;
    let mut be_high_visits = 0usize;
    let mut be_high_completed = 0usize;
    let mut be_high_both_ways = 0usize;
    let mut be_contacts = 0usize;
    let mut be_streak_sum = 0.0_f64;
    let mut be_comp_tick_sum = 0.0_f64;
    let mut be_dive_sum = 0.0_f64;
    let mut be_strokes_sum = 0.0_f64;
    let mut be_supp_sum = 0.0_f64;
    for [(p0, hi0), (p1, _hi1)] in bank_exit_runs.as_chunks::<2>().0 {
        let is_high = *hi0;
        if is_high {
            be_high_visits += 2;
        } else {
            be_low_visits += 2;
        }
        if p0.completed {
            be_left_completed += 1;
        }
        if p1.completed {
            be_right_completed += 1;
        }
        if p0.completed && p1.completed {
            be_both_ways += 1;
            if is_high {
                be_high_both_ways += 1;
            } else {
                be_low_both_ways += 1;
            }
        }
        for p in [p0, p1] {
            if p.completed {
                be_completed += 1;
                if is_high {
                    be_high_completed += 1;
                } else {
                    be_low_completed += 1;
                }
                be_comp_tick_sum += p.tick as f64;
            }
            if p.far_bank_contact {
                be_contacts += 1;
            }
            be_streak_sum += f64::from(p.max_far_bank_streak);
            be_dive_sum += f64::from(p.dive_ticks);
            be_strokes_sum += f64::from(p.swim_strokes);
            be_supp_sum += f64::from(p.suppressed_dive_ticks);
        }
    }
    let be_visits = bank_exit_runs.len();
    let be_denom = be_visits.max(1) as f64;
    let bank_exit = BankExitReport {
        pairs: config.pairs,
        visits: be_visits,
        completed: be_completed,
        both_ways_pairs: be_both_ways,
        left_completed: be_left_completed,
        right_completed: be_right_completed,
        low_bank_visits: be_low_visits,
        low_bank_completed: be_low_completed,
        low_bank_both_ways_pairs: be_low_both_ways,
        high_bank_visits: be_high_visits,
        high_bank_completed: be_high_completed,
        high_bank_both_ways_pairs: be_high_both_ways,
        far_bank_contacts: be_contacts,
        mean_max_far_bank_streak: (be_streak_sum / be_denom) as f32,
        mean_completion_ticks: (be_completed > 0)
            .then(|| (be_comp_tick_sum / be_completed as f64) as f32),
        mean_dive_ticks: (be_dive_sum / be_denom) as f32,
        mean_swim_strokes: (be_strokes_sum / be_denom) as f32,
        mean_suppressed_dive_ticks: (be_supp_sum / be_denom) as f32,
    };

    // 3c. Held-out paired goal-contrast suite (identical near-bank starts:
    // ordinary BankExit vs BankReturn, both entrances)
    let mut contrast_tasks = Vec::with_capacity(config.pairs * 2);
    let mut contrast_idx = 0usize;
    while contrast_tasks.len() < config.pairs * 2 {
        let s = mix_seed(config.seed, GOAL_CONTRAST_SEED_MIX, contrast_idx);
        contrast_idx += 1;
        if DuckSwimCase::is_near_bank_start(s) {
            contrast_tasks.push((s, false));
            contrast_tasks.push((s, true));
        }
    }
    let contrast_runs: Vec<BankGoalContrastStartResult> = pool
        .map(&contrast_tasks, |&(seed, right)| {
            run_bank_goal_contrast_start(seed, right, &genome, evaluated_mask)
        })
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?;
    let mut gc = BankGoalContrastReport {
        pairs: config.pairs,
        starts: contrast_runs.len(),
        ..BankGoalContrastReport::default()
    };
    let mut gc_streak_sum = 0.0_f64;
    for [l, r] in contrast_runs.as_chunks::<2>().0 {
        if l.ordinary_completed && r.ordinary_completed {
            gc.ordinary_both_ways_pairs += 1;
        }
        if l.return_completed && r.return_completed {
            gc.return_both_ways_pairs += 1;
        }
        if l.return_clean && r.return_clean {
            gc.return_clean_both_ways_pairs += 1;
        }
        if l.both_routes_clean && r.both_routes_clean {
            gc.both_routes_clean_both_ways_pairs += 1;
        }
        for s in [l, r] {
            if s.is_high_bank {
                gc.high_bank_starts += 1;
                if s.return_clean {
                    gc.high_bank_return_clean += 1;
                }
                if s.both_routes_clean {
                    gc.high_bank_both_routes_clean += 1;
                }
            } else {
                gc.low_bank_starts += 1;
                if s.return_clean {
                    gc.low_bank_return_clean += 1;
                }
                if s.both_routes_clean {
                    gc.low_bank_both_routes_clean += 1;
                }
            }
            if s.ordinary_completed {
                gc.ordinary_completed += 1;
            }
            if s.ordinary_clean {
                gc.ordinary_clean += 1;
            }
            if s.ordinary_incidental_pool_hit {
                gc.ordinary_incidental_pool_hits += 1;
            }
            if s.return_pool_hit {
                gc.return_pool_hits += 1;
            }
            if s.return_pool_before_dry {
                gc.return_pool_hits_before_dry += 1;
            }
            if s.return_completed {
                gc.return_completed += 1;
            }
            if s.return_clean {
                gc.return_clean += 1;
            }
            if s.both_routes_clean {
                gc.both_routes_clean_starts += 1;
            }
            gc_streak_sum += f64::from(s.return_max_far_bank_streak);
        }
    }
    gc.mean_return_max_far_bank_streak = (gc_streak_sum / gc.starts.max(1) as f64) as f32;
    let bank_goal_contrast = gc;

    // 4. Held-out live Clock weather visits (shared Steps layout seeds across weather conditions)
    let mut weather_reports = Vec::with_capacity(config.weathers.len());
    for &weather in &config.weathers {
        let mut cases = Vec::with_capacity(config.weather_pairs * 2);
        for i in 0..config.weather_pairs {
            let s = mix_seed(config.seed, WEATHER_SEED_MIX, i);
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
        let mut saw_before_immersion = 0usize;
        let mut first_map_sum = 0.0_f64;
        let mut first_imm_sum = 0.0_f64;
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
                if let Some(t) = p.first_water_map_tick {
                    saw_map += 1;
                    first_map_sum += t as f64;
                    if p.first_immersion_tick.is_none_or(|imm_t| t < imm_t) {
                        saw_before_immersion += 1;
                    }
                }
                if let Some(t) = p.first_immersion_tick {
                    immersed += 1;
                    first_imm_sum += t as f64;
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
            saw_before_immersion_visits: saw_before_immersion,
            mean_first_water_map_tick: (saw_map > 0)
                .then(|| (first_map_sum / saw_map as f64) as f32),
            mean_first_immersion_tick: (immersed > 0)
                .then(|| (first_imm_sum / immersed as f64) as f32),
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
        mask_provenance: candidate.mask_provenance.clone(),
        evaluated_mask_water_map: evaluated_mask,
        intervention: intervention.to_owned(),
        seed: config.seed,
        twin_basin,
        underpass,
        swim,
        bank_exit,
        bank_goal_contrast,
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
        "## Provenance\n\n| Entry | Selector | Gen | Genome | Recorded Mask | Mask Source | Eval Mask | Intervention |"
    );
    let _ = writeln!(
        out,
        "| --- | --- | ---: | --- | :---: | --- | :---: | --- |"
    );
    for e in &report.entries {
        let _ = writeln!(
            out,
            "| {} | {} | {} | `{}` | {} | {} | {} | {} |",
            e.label,
            e.selector,
            e.generation.map_or_else(|| "-".into(), |g| format!("G{g}")),
            e.genome_id.chars().take(12).collect::<String>(),
            e.recorded_mask_water_map,
            e.mask_provenance,
            e.evaluated_mask_water_map,
            e.intervention,
        );
    }

    let _ = writeln!(
        out,
        "\n## 1. Matched TwinBasinChoice (Pre-Contact Vision)\n\n| Entry (Mode) | Depart Flooded (2w) | Basin Flooded (2w) | Crossed Bank | Reached Target | Dry Pit Trap | Pre-Contact Δmove | Pre-Contact Δbtn |"
    );
    let _ = writeln!(
        out,
        "| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |"
    );
    for e in &report.entries {
        let t = &e.twin_basin;
        let _ = writeln!(
            out,
            "| {} ({}) | {}/{} ({}/{}) | {}/{} ({}/{}) | {}/{} | {}/{} | {}/{} | {:.3} | {:.1}% |",
            e.label,
            e.intervention,
            t.departed_flooded,
            t.visits,
            t.departed_both_sides_pairs,
            t.pairs,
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
        "\n## 2. Matched UnderpassFillSwitch (Dry Walk+Jump vs Flooded Dive)\n\n| Entry (Mode) | Dry OK | Flooded OK (Dive / No-Dive) | Both Fills | Baffle (Dive) | Pre-Contact Δmove | Pre-Contact Δbtn | Wet Dive / Supp |"
    );
    let _ = writeln!(
        out,
        "| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |"
    );
    for e in &report.entries {
        let u = &e.underpass;
        let _ = writeln!(
            out,
            "| {} ({}) | {}/{} | {}/{} ({} / {}) | {}/{} | {}/{} ({}) | {:.3} | {:.1}% | {:.1} / {:.1} |",
            e.label,
            e.intervention,
            u.dry_completed,
            u.matched_pairs,
            u.flooded_completed,
            u.matched_pairs,
            u.flooded_completed_with_dive,
            u.flooded_completed_without_dive,
            u.both_fills_solved,
            u.matched_pairs,
            u.flooded_passed_baffle,
            u.matched_pairs,
            u.flooded_passed_baffle_with_dive,
            u.pre_contact_move_l1,
            u.pre_contact_button_diff_rate * 100.0,
            u.mean_flooded_dive_ticks,
            u.mean_flooded_suppressed_dive_ticks,
        );
    }

    let _ = writeln!(
        out,
        "\n## 3. Held-Out Composite Swim Lessons\n\n| Entry (Mode) | Sub Comp (2w) | Sub Hit / NearSurf | Ascent Δx (r) | Surf Comp (2w) | Bank Contact / Land | Mean Streak | Surf Rem Ticks | Dive / Supp |"
    );
    let _ = writeln!(
        out,
        "| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |"
    );
    for e in &report.entries {
        let s = &e.swim;
        let lat_err = s
            .mean_ascent_lateral_error_r
            .map_or_else(|| "-".into(), |v| format!("{v:.2}"));
        let surf_rem = s
            .mean_surface_remaining_ticks
            .map_or_else(|| "-".into(), |v| format!("{v:.0}"));
        let _ = writeln!(
            out,
            "| {} ({}) | {}/{} ({}/{}) | {} / {} | {} | {}/{} ({}/{}) | {} / {} | {:.1} | {} | {:.1} / {:.1} |",
            e.label,
            e.intervention,
            s.submerged_completed,
            s.submerged_visits,
            s.submerged_both_ways_pairs,
            s.submerged_visits / 2,
            s.submerged_underwater_hits,
            s.submerged_near_surface_hits,
            lat_err,
            s.surface_completed,
            s.surface_visits,
            s.surface_both_ways_pairs,
            s.surface_visits / 2,
            s.far_bank_contacts,
            s.far_bank_landings,
            s.mean_max_far_bank_streak,
            surf_rem,
            s.mean_dive_ticks,
            s.mean_suppressed_dive_ticks,
        );
    }

    let _ = writeln!(
        out,
        "\n## 3b. Held-Out Bank-Exit Lessons (In-Water Spawn)\n\n| Entry (Mode) | Completed (L / R) | Both Ways | Low <0.75r (2w) | High >=0.75r (2w) | Bank Contact | Mean Streak | Mean Comp Ticks | Dive / Supp |"
    );
    let _ = writeln!(
        out,
        "| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |"
    );
    for e in &report.entries {
        let b = &e.bank_exit;
        let comp_t = b
            .mean_completion_ticks
            .map_or_else(|| "-".into(), |v| format!("{v:.0}"));
        let _ = writeln!(
            out,
            "| {} ({}) | {}/{} ({} / {}) | {}/{} | {}/{} ({}/{}) | {}/{} ({}/{}) | {}/{} | {:.1} | {} | {:.1} / {:.1} |",
            e.label,
            e.intervention,
            b.completed,
            b.visits,
            b.left_completed,
            b.right_completed,
            b.both_ways_pairs,
            b.pairs,
            b.low_bank_completed,
            b.low_bank_visits,
            b.low_bank_both_ways_pairs,
            b.low_bank_visits / 2,
            b.high_bank_completed,
            b.high_bank_visits,
            b.high_bank_both_ways_pairs,
            b.high_bank_visits / 2,
            b.far_bank_contacts,
            b.visits,
            b.mean_max_far_bank_streak,
            comp_t,
            b.mean_dive_ticks,
            b.mean_suppressed_dive_ticks,
        );
    }

    let _ = writeln!(
        out,
        "\n## 3c. Held-Out Paired Goal Contrast (Same Near-Bank Start: Exit vs Return)\n\n| Entry (Mode) | Ord Clean / Comp (IncHit) | Ret Pool <Dry / Hit | Ret Clean / Comp (2w) | Both Routes Clean (2w) | High >=0.75r Ret / Both |"
    );
    let _ = writeln!(out, "| --- | ---: | ---: | ---: | ---: | ---: |");
    for e in &report.entries {
        let g = &e.bank_goal_contrast;
        let _ = writeln!(
            out,
            "| {} ({}) | {} / {} ({}) | {} / {} | {} / {} ({}/{}) | {}/{} ({}/{}) | {} / {} of {} |",
            e.label,
            e.intervention,
            g.ordinary_clean,
            g.ordinary_completed,
            g.ordinary_incidental_pool_hits,
            g.return_pool_hits_before_dry,
            g.return_pool_hits,
            g.return_clean,
            g.return_completed,
            g.return_clean_both_ways_pairs,
            g.pairs,
            g.both_routes_clean_starts,
            g.starts,
            g.both_routes_clean_both_ways_pairs,
            g.pairs,
            g.high_bank_return_clean,
            g.high_bank_both_routes_clean,
            g.high_bank_starts,
        );
    }

    if !report.config.weathers.is_empty() {
        let _ = writeln!(
            out,
            "\n## 4. Held-Out Clock Weather Visits (Steps)\n\n| Entry (Mode) | Weather | Exits | Both Ways | Falls | Timeouts | Max Sub | Sight < Wet | Map / Wet Tick | Dive / Supp |"
        );
        let _ = writeln!(
            out,
            "| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |"
        );
        for e in &report.entries {
            for w in &e.weather {
                let map_t = w
                    .mean_first_water_map_tick
                    .map_or_else(|| "-".into(), |t| format!("{t:.0}"));
                let wet_t = w
                    .mean_first_immersion_tick
                    .map_or_else(|| "-".into(), |t| format!("{t:.0}"));
                let _ = writeln!(
                    out,
                    "| {} ({}) | {} | {}/{} | {}/{} | {} | {} | {:.2} | {}/{} | {} / {} | {:.1} / {:.1} |",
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
                    w.saw_before_immersion_visits,
                    w.visits,
                    map_t,
                    wet_t,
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
    use crate::trainer::TrainerConfig;
    use crate::training_workers::WorkerConfig;

    #[test]
    fn unicode_file_selector_keeps_whole_characters() {
        let selector = WaterEvalSelector::Genome("12345678901é.json".to_owned());
        assert_eq!(selector.label(), "genome:12345678901é");
    }

    #[test]
    fn pre_contact_window_closes_permanently_after_leaving_bank_and_returning_from_water() {
        // Synthetic brain with zero water weights that runs off the Underpass start
        // bank, touches water on the flooded variant, and jumps back onto the bank
        // before tick 180. A reopening window would falsely measure post-wet divergence.
        let mut doc: serde_json::Value =
            serde_json::from_slice(&C3Genome::random(0, 0).to_json().unwrap()).unwrap();
        let weights = doc["weights"].as_object_mut().unwrap();
        for tensor in weights.values_mut() {
            for val in tensor["values"].as_array_mut().unwrap() {
                *val = serde_json::json!(0.0);
            }
        }
        // Fast-tracking recurrent leaks so hidden units respond directly to self_goal.
        for key in ["rec1.leak", "rec2.leak"] {
            for val in weights[key]["values"].as_array_mut().unwrap() {
                *val = serde_json::json!(8.0);
            }
        }
        // fusion1 reads ONLY self_goal[16] (remaining_seconds/TIME_SCALE) and
        // self_goal[4] (vx). Zero weights on all water map, immersion, reserve,
        // and recharge inputs. Four time-step units walk right off the start bank
        // into the flooded pool, wait until immersed, then reverse and jump back
        // onto the start bank well before PRE_CONTACT_CAP_TICKS (180).
        let f1_cols = weights["fusion1.weight"]["shape"][1].as_u64().unwrap() as usize;
        let phase_biases = [-6.326_667_f32, -6.273_333_5, -6.122_222_4, -6.024_444_6];
        let phase_ranges = [0..14usize, 14..22, 22..30, 30..40];
        {
            let f1 = weights["fusion1.weight"]["values"].as_array_mut().unwrap();
            for row in 0..40 {
                f1[row * f1_cols + 16] = serde_json::json!(8.0);
            }
            f1[40 * f1_cols + 4] = serde_json::json!(1.0);
        }
        {
            let f1b = weights["fusion1.bias"]["values"].as_array_mut().unwrap();
            for (range, &bias) in phase_ranges.iter().zip(&phase_biases) {
                for row in range.clone() {
                    f1b[row] = serde_json::json!(bias);
                }
            }
        }
        let f2_cols = weights["fusion2.weight"]["shape"][1].as_u64().unwrap() as usize;
        {
            let f2 = weights["fusion2.weight"]["values"].as_array_mut().unwrap();
            for (dst, range) in phase_ranges.iter().enumerate() {
                for src in range.clone() {
                    f2[dst * f2_cols + src] = serde_json::json!(8.0);
                }
            }
            f2[4 * f2_cols + 40] = serde_json::json!(1.0);
            for dst in 5..9 {
                for src in 0..14 {
                    f2[dst * f2_cols + src] = serde_json::json!(8.0);
                }
            }
            for dst in 9..13 {
                for src in 30..40 {
                    f2[dst * f2_cols + src] = serde_json::json!(8.0);
                }
            }
        }
        {
            let f2b = weights["fusion2.bias"]["values"].as_array_mut().unwrap();
            f2b[13] = serde_json::json!(6.0);
            f2b[14] = serde_json::json!(6.0);
        }
        let act_cols = weights["actor.weight"]["shape"][1].as_u64().unwrap() as usize;
        {
            let aw = weights["actor.weight"]["values"].as_array_mut().unwrap();
            aw[0] = serde_json::json!(8.0);
            aw[3] = serde_json::json!(-3.1);
            aw[4] = serde_json::json!(0.2);
            for col in 5..9 {
                aw[col] = serde_json::json!(8.0);
            }
            for col in 9..13 {
                aw[col] = serde_json::json!(-4.0);
            }
            aw[13] = serde_json::json!(8.0);
            aw[14] = serde_json::json!(8.0);
            aw[act_cols + 1] = serde_json::json!(-8.0);
            aw[act_cols + 2] = serde_json::json!(8.0);
            aw[3 * act_cols + 4] = serde_json::json!(-1.0);
        }
        {
            let ab = weights["actor.bias"]["values"].as_array_mut().unwrap();
            ab[0] = serde_json::json!(3.1);
            ab[1] = serde_json::json!(-7.98);
            ab[2] = serde_json::json!(1.0);
            ab[3] = serde_json::json!(-0.43);
        }
        let genome = C3Genome::from_json(&serde_json::to_vec(&doc).unwrap()).unwrap();

        // Confirm the probe actually leaves the bank, enters water, and returns to the bank
        // within PRE_CONTACT_CAP_TICKS (180), proving a reopening window would be contaminated.
        let body = BodyProfile::duck();
        let wet_case = UnderpassCase::matched_pair(1, false)[1];
        let mut probe_ep = UnderpassEpisode::new(wet_case).unwrap();
        let sensor = probe_ep.shared_sensor().unwrap();
        let mut obs = CreatureObservation::default();
        let mut state = C3State::default();
        let mut ctrl = CreatureControls::default();
        let mut left_bank = false;
        let mut touched_water = false;
        let mut returned_after_water = false;
        for _ in 0..PRE_CONTACT_CAP_TICKS {
            if probe_ep
                .progress()
                .tick
                .is_multiple_of(u64::from(DECISION_TICKS))
            {
                probe_ep
                    .observation_with_water_map_into(&sensor, false, &mut obs)
                    .unwrap();
                let out = genome.infer(&obs, &mut state).unwrap();
                ctrl = CreatureControls::decode(&out, &body).controls;
            }
            probe_ep.step(ctrl);
            let on_bank = probe_ep.on_start_dry_bank();
            if !on_bank {
                left_bank = true;
            }
            if probe_ep.progress().max_submerged_milli > 0 {
                touched_water = true;
            }
            if left_bank && touched_water && on_bank {
                returned_after_water = true;
                break;
            }
        }
        assert!(
            returned_after_water,
            "return-to-shore probe must leave bank, touch water, and return before tick 180"
        );

        let (dry, wet, diff_masked) = run_underpass_pair(1, false, &genome, true).unwrap();
        let (_, _, diff_exposed) = run_underpass_pair(1, false, &genome, false).unwrap();
        assert!(
            wet.max_submerged_milli > 0,
            "probe must actually touch water on flooded underpass: {wet:?}"
        );
        assert!(
            diff_masked.ticks > 0 && diff_masked.ticks < 80,
            "initial approach must close permanently when leaving bank, not reopen after return: ticks={}",
            diff_masked.ticks
        );
        assert_eq!(diff_masked.move_l1_sum, 0.0);
        assert_eq!(diff_masked.button_diffs, 0);
        assert_eq!(diff_exposed.move_l1_sum, 0.0);
        assert_eq!(diff_exposed.button_diffs, 0);
        let _ = dry;
    }

    #[test]
    fn resolve_input_uses_committed_checkpoint_mask_ignoring_queued_edits() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = TrainerConfig {
            population: 4,
            islands: 1,
            migration_interval: 0,
            cases_per_generation: 1,
            generations: 2,
            seed: 7,
            case_mix: vec![CoursePattern::ClockDuck(ClockDuckCoursePattern::Steps)],
            swim_lesson: true,
            mask_water_map: true,
            ..TrainerConfig::default()
        };
        let mut trainer = Trainer::new(cfg, dir.path().to_path_buf()).unwrap();
        trainer.run_generation().unwrap();

        // Queue an unmask edit that has NOT been scored yet.
        let mut edit = trainer.config().clone();
        edit.mask_water_map = false;
        trainer.queue_edit(edit).unwrap();

        let champ = resolve_input(&WaterEvalInput::Run {
            dir: dir.path().to_path_buf(),
            selector: WaterEvalSelector::Champion,
        })
        .unwrap();
        assert!(champ.recorded_mask_water_map);
        assert_eq!(champ.mask_provenance, "run_committed_config");

        let by_id = resolve_input(&WaterEvalInput::Run {
            dir: dir.path().to_path_buf(),
            selector: WaterEvalSelector::Genome(champ.genome.id().to_owned()),
        })
        .unwrap();
        assert!(by_id.recorded_mask_water_map);
        assert_eq!(by_id.mask_provenance, "run_committed_config_assumed");

        // Raw C3Genome JSON file has explicit assumed-visible provenance.
        let raw_path = dir.path().join("raw-brain.json");
        std::fs::write(&raw_path, champ.genome.to_json().unwrap()).unwrap();
        let raw = resolve_input(&WaterEvalInput::Brain {
            spec: raw_path.to_string_lossy().into_owned(),
            library: Some(dir.path().to_path_buf()),
        })
        .unwrap();
        assert!(!raw.recorded_mask_water_map);
        assert_eq!(raw.mask_provenance, "raw_file_assumed_visible");
    }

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
            mask_provenance: "run_committed_config".into(),
            live_summary: None,
            genome: Arc::clone(&genome),
        };
        let masked_cand = ResolvedCandidate {
            label: "masked-arm".into(),
            source_run_id: Some("v8-ab-masked".into()),
            selector: "champion".into(),
            generation: Some(10),
            recorded_mask_water_map: true,
            mask_provenance: "run_committed_config".into(),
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
        assert!(md.contains("Paired Goal Contrast"));
        assert!(md.contains("lesion_no_water_map"));
        assert!(md.contains("exposed_water_map"));
        assert_eq!(vis_matched.bank_goal_contrast.starts, cfg.pairs * 2);
        assert_eq!(
            vis_matched.bank_exit.low_bank_visits + vis_matched.bank_exit.high_bank_visits,
            vis_matched.bank_exit.visits
        );
        assert_eq!(
            vis_matched.bank_goal_contrast.low_bank_starts
                + vis_matched.bank_goal_contrast.high_bank_starts,
            vis_matched.bank_goal_contrast.starts
        );
    }
}
