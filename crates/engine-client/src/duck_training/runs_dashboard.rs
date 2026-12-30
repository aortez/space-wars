//! Multi-run dashboard state: cached run cards with inline sparklines,
//! off-thread history fetching for up to 4 overlaid race curves, and
//! two-click Run A vs Run B champion playback.

use super::plot::{self, CHAMP, COURSE, MEAN, RACE_COLORS, RED, RaceMetric, RaceSeries};
use crate::{DuckActiveChipRow, DuckQueueItemRow, DuckRaceLegendRow, MainWindow};
use engine_agent::{
    creature_task::CreatureCase,
    remote::{
        QueueJobSpec, QueueJobStatus, QueueScheduleMode, QueueSnapshot, QueueStopConditions,
        RemoteHandle, RemoteRunState, RunCardSummary, RunCatalog, continuous_progress_percent,
        format_share_percent, format_slice_duration,
    },
    trainer::{GenerationSummary, MAX_GENERATIONS, Trainer, TrainerConfig},
};
use engine_common::CreatureTask;
use slint::{Color, ComponentHandle, Image, ModelRc, VecModel};
use spacewars_ai::c3::C3Genome;
use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender, TryRecvError},
    },
    thread,
    time::{Duration, Instant},
};

const MAX_RACE_RUNS: usize = 4;
const LOCAL_SCAN_OPEN_INTERVAL: Duration = Duration::from_secs(2);
const LOCAL_SCAN_IDLE_INTERVAL: Duration = Duration::from_secs(5);

type HistoryMsg = (u64, String, u32, Result<Vec<GenerationSummary>, String>);

pub(super) struct LoadedRunPair {
    pub a_name: String,
    pub a_gen: u32,
    pub a_genome: Arc<C3Genome>,
    pub b_name: String,
    pub b_gen: u32,
    pub b_genome: Arc<C3Genome>,
    pub case: CreatureCase,
    pub rom_identity: Option<String>,
}

#[derive(Clone)]
pub(super) enum DashboardBackend {
    Remote(RemoteHandle),
    Local,
}

/// Live scoring telemetry mirrored from the active remote session into the
/// Queue tab's `LIVE` / `YIELDING` row without extra network round-trips.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct LiveQueueTelemetry {
    pub is_paused: bool,
    pub scoring_generation: Option<u32>,
    pub batch_percent: Option<u8>,
    pub eta_seconds: Option<u32>,
    pub active_workers: usize,
    pub allowed_workers: usize,
    pub episodes_per_second_tenths: u32,
}

const END_LIVE_ARM_DURATION: Duration = Duration::from_secs(4);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum RunsFilter {
    #[default]
    All,
    Active,
    Duck,
    Crow,
    Tank,
    Spaceling,
    Ship,
    Nes,
}

impl RunsFilter {
    pub const fn next(self) -> Self {
        match self {
            Self::All => Self::Active,
            Self::Active => Self::Duck,
            Self::Duck => Self::Crow,
            Self::Crow => Self::Tank,
            Self::Tank => Self::Spaceling,
            Self::Spaceling => Self::Ship,
            Self::Ship => Self::Nes,
            Self::Nes => Self::All,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Active => "Active",
            Self::Duck => "Duck",
            Self::Crow => "Crow",
            Self::Tank => "Tank",
            Self::Spaceling => "Spaceling",
            Self::Ship => "Ship",
            Self::Nes => "NES",
        }
    }
}

struct DisplayedManagerRow {
    queue_id: Option<u64>,
    run_name: Option<String>,
    label: Option<String>,
    completed: u32,
    target_generations: u32,
    stop: QueueStopConditions,
    auto_analyze: bool,
    curriculum_tier: Option<u8>,
    stopped_early: bool,
}

pub(super) struct RunsDashboardState {
    pub open: bool,
    epoch: u64,
    host_label: String,
    pub runs: Vec<RunCardSummary>,
    displayed_rows: Vec<DisplayedManagerRow>,
    pub runs_filter: RunsFilter,
    local_dirs: HashMap<String, PathBuf>,
    local_catalog: RunCatalog,
    last_local_scan: Option<Instant>,
    pub race_selected: Vec<String>,
    pub race_metric: RaceMetric,
    pub race_chart_open: bool,
    race_chart_user_toggled: bool,
    race_plot_size: Rc<Cell<(f32, f32)>>,
    last_plot_px: (u32, u32),
    histories: HashMap<String, (u32, Vec<GenerationSummary>)>,
    in_flight_histories: HashSet<String>,
    history_tx: Sender<HistoryMsg>,
    history_rx: Receiver<HistoryMsg>,
    pub compare_a: Option<String>,
    compare_loading: Option<(String, String)>,
    compare_rx: Option<Receiver<(u64, Result<LoadedRunPair, String>)>>,
    sparkline_cache: HashMap<(String, u32, u32, u32, i32), Image>,
    pub queue_available: bool,
    pub queue_can_edit: bool,
    pub queue: QueueSnapshot,
    live_telemetry: LiveQueueTelemetry,
    end_live_armed_until: Option<Instant>,
    draft_recipe_idx: usize,
    draft_gens_idx: usize,
    draft_budget_idx: usize,
    draft_analyze: bool,
    pub error: String,
    dirty_chart: bool,
    dirty_header: bool,
    dirty_queue: bool,
}

const QUEUE_DRAFT_TASKS: [CreatureTask; 13] = [
    CreatureTask::ClockTank,
    CreatureTask::ClockCrow,
    CreatureTask::ClockDuck,
    CreatureTask::Spaceling,
    CreatureTask::SpacewarsShip,
    CreatureTask::NesFalling,
    CreatureTask::NesSmb,
    CreatureTask::NesSmbGym,
    CreatureTask::NesContra,
    CreatureTask::NesSmb2,
    CreatureTask::NesBubbleBobble,
    CreatureTask::NesSmb3,
    CreatureTask::NesLifeForce,
];
const QUEUE_DRAFT_GENS: [u32; 6] = [500, 1_000, 2_000, 4_000, 8_000, 25_000];
const QUEUE_DRAFT_BUDGETS_MIN: [Option<u32>; 5] = [None, Some(60), Some(120), Some(240), Some(480)];

impl RunsDashboardState {
    pub fn new(race_plot_size: Rc<Cell<(f32, f32)>>) -> Self {
        let (history_tx, history_rx) = mpsc::channel();
        Self {
            open: false,
            epoch: 1,
            host_label: String::new(),
            runs: Vec::new(),
            displayed_rows: Vec::new(),
            runs_filter: RunsFilter::All,
            local_dirs: HashMap::new(),
            local_catalog: RunCatalog::new(),
            last_local_scan: None,
            race_selected: Vec::new(),
            race_metric: RaceMetric::Progress,
            race_chart_open: false,
            race_chart_user_toggled: false,
            race_plot_size,
            last_plot_px: (0, 0),
            histories: HashMap::new(),
            in_flight_histories: HashSet::new(),
            history_tx,
            history_rx,
            compare_a: None,
            compare_loading: None,
            compare_rx: None,
            sparkline_cache: HashMap::new(),
            queue_available: false,
            queue_can_edit: false,
            queue: QueueSnapshot::default(),
            live_telemetry: LiveQueueTelemetry::default(),
            end_live_armed_until: None,
            draft_recipe_idx: 0,
            draft_gens_idx: 2,
            draft_budget_idx: 0,
            draft_analyze: true,
            error: String::new(),
            dirty_chart: true,
            dirty_header: true,
            dirty_queue: true,
        }
    }

    pub fn reset_for_host(&mut self, host_label: String) {
        self.epoch = self.epoch.wrapping_add(1);
        self.open = false;
        self.host_label = host_label;
        self.runs.clear();
        self.displayed_rows.clear();
        self.runs_filter = RunsFilter::All;
        self.local_dirs.clear();
        self.last_local_scan = None;
        self.race_selected.clear();
        self.race_chart_open = false;
        self.race_chart_user_toggled = false;
        self.histories.clear();
        self.in_flight_histories.clear();
        self.compare_a = None;
        self.compare_loading = None;
        self.compare_rx = None;
        self.sparkline_cache.clear();
        self.queue_available = false;
        self.queue_can_edit = false;
        self.queue = QueueSnapshot::default();
        self.live_telemetry = LiveQueueTelemetry::default();
        self.end_live_armed_until = None;
        self.error.clear();
        self.dirty_chart = true;
        self.dirty_header = true;
        self.dirty_queue = true;
    }

    pub fn set_queue_capabilities(&mut self, available: bool, can_edit: bool) {
        if self.queue_available != available || self.queue_can_edit != can_edit {
            self.queue_available = available;
            self.queue_can_edit = can_edit;
            if !self.race_chart_user_toggled {
                self.race_chart_open = !available;
            }
            self.dirty_chart = true;
            self.dirty_queue = true;
            self.dirty_header = true;
        }
    }

    pub fn set_remote_queue(&mut self, queue: QueueSnapshot) {
        if self.queue != queue {
            if self.queue.running_id() != queue.running_id() {
                self.end_live_armed_until = None;
            }
            self.queue = queue;
            self.dirty_queue = true;
            self.dirty_header = true;
        }
    }

    pub fn cycle_runs_filter(&mut self) {
        self.runs_filter = self.runs_filter.next();
        self.dirty_queue = true;
        self.dirty_header = true;
    }

    /// Builds up to 4 compact top-bar chips for jobs in the queue's active
    /// rotation window (`active_slots > 1`) so switching among active trainings
    /// is 1 click without blindly cycling through archived runs.
    pub fn active_rotation_chips(&self, selected_run: Option<&str>) -> Vec<DuckActiveChipRow> {
        let slots = self.queue.effective_active_slots();
        let window = self.queue.active_window_indices();
        if slots <= 1 || window.is_empty() {
            return Vec::new();
        }
        let slice_secs = self.queue.effective_slice_seconds();
        let has_peers = self.queue.has_runnable_queued_in_window();
        window
            .into_iter()
            .take(4)
            .map(|idx| {
                let item = &self.queue.items[idx];
                let is_live = item.status == QueueJobStatus::Running;
                let short = short_chip_label(&item.label);
                let label = if is_live && has_peers {
                    let rem = slice_secs.saturating_sub(self.queue.current_slice_elapsed_seconds);
                    format!("{short} · {}", format_slice_duration(rem))
                } else {
                    short
                };
                let run_name = item.run_dir_name.clone().unwrap_or_default();
                let is_selected =
                    !run_name.is_empty() && selected_run.is_some_and(|sel| sel == run_name);
                DuckActiveChipRow {
                    label: label.into(),
                    run_name: run_name.clone().into(),
                    is_live,
                    is_selected,
                    is_paused: item.paused,
                    can_select: !run_name.is_empty(),
                }
            })
            .collect()
    }

    pub fn set_live_telemetry(&mut self, telemetry: LiveQueueTelemetry) {
        if self.live_telemetry != telemetry {
            self.live_telemetry = telemetry;
            self.dirty_queue = true;
        }
    }

    /// Two-click confirmation guard for ending (`×` → `End?`) the active job.
    /// First call arms for 4 seconds and returns `false`; second call within
    /// the window disarms and returns `true`.
    pub fn arm_or_confirm_end_live(&mut self) -> bool {
        let now = Instant::now();
        if self.end_live_armed_until.is_some_and(|until| now < until) {
            self.end_live_armed_until = None;
            self.dirty_queue = true;
            true
        } else {
            self.end_live_armed_until = Some(now + END_LIVE_ARM_DURATION);
            self.dirty_queue = true;
            false
        }
    }

    pub fn clear_end_live_arm(&mut self) {
        if self.end_live_armed_until.take().is_some() {
            self.dirty_queue = true;
        }
    }

    pub fn toggle_race_chart(&mut self) {
        self.race_chart_open = !self.race_chart_open;
        self.race_chart_user_toggled = true;
        if self.race_chart_open && self.race_selected.is_empty() && !self.runs.is_empty() {
            self.auto_fill_race();
        }
        self.dirty_header = true;
        self.dirty_chart = true;
        self.dirty_queue = true;
    }

    pub fn draft_gens(&self) -> u32 {
        QUEUE_DRAFT_GENS[self.draft_gens_idx % QUEUE_DRAFT_GENS.len()]
    }

    pub fn cycle_draft_recipe(&mut self) {
        self.draft_recipe_idx = (self.draft_recipe_idx + 1) % QUEUE_DRAFT_TASKS.len();
        self.dirty_queue = true;
    }

    pub fn cycle_draft_gens(&mut self) {
        self.draft_gens_idx = (self.draft_gens_idx + 1) % QUEUE_DRAFT_GENS.len();
        self.dirty_queue = true;
    }

    pub fn cycle_draft_budget(&mut self) {
        self.draft_budget_idx = (self.draft_budget_idx + 1) % QUEUE_DRAFT_BUDGETS_MIN.len();
        self.dirty_queue = true;
    }

    pub fn toggle_draft_analyze(&mut self) {
        self.draft_analyze = !self.draft_analyze;
        self.dirty_queue = true;
    }

    pub fn build_draft_train_job(&self) -> (QueueJobSpec, QueueStopConditions, bool) {
        let task = QUEUE_DRAFT_TASKS[self.draft_recipe_idx % QUEUE_DRAFT_TASKS.len()];
        let mut config = match task {
            CreatureTask::ClockDuck => TrainerConfig::curriculum_2d(),
            CreatureTask::ClockCrow => TrainerConfig::clock_crow(),
            CreatureTask::ClockTank => TrainerConfig::clock_tank(),
            CreatureTask::Spaceling => TrainerConfig::spaceling(),
            CreatureTask::SpacewarsShip => TrainerConfig::spacewars_ship(),
            CreatureTask::NesFalling => TrainerConfig::nes_falling(),
            CreatureTask::NesSmb => TrainerConfig::nes_smb(None),
            CreatureTask::NesSmbGym => TrainerConfig::nes_smb_gym(None),
            CreatureTask::NesContra => TrainerConfig::nes_contra(None),
            CreatureTask::NesSmb2 => TrainerConfig::nes_smb2(None),
            CreatureTask::NesBubbleBobble => TrainerConfig::nes_bubble_bobble(None),
            CreatureTask::NesSmb3 => TrainerConfig::nes_smb3(None),
            CreatureTask::NesLifeForce => TrainerConfig::nes_life_force(None),
        };
        config.generations = self.draft_gens();
        let stop = QueueStopConditions {
            max_minutes: QUEUE_DRAFT_BUDGETS_MIN
                [self.draft_budget_idx % QUEUE_DRAFT_BUDGETS_MIN.len()],
            stagnation_limit: None,
            target_tier: None,
        };
        (
            QueueJobSpec::Train { config, seed: None },
            stop,
            self.draft_analyze,
        )
    }

    /// Builds a `QueueJobSpec::Resume` payload for row `index` in the unified
    /// Training Manager list. Runs with unfinished target generations finish
    /// their remaining generations; completed runs extend by `draft_gens()`.
    pub fn build_resume_job_at(
        &self,
        index: usize,
    ) -> Option<(Option<String>, QueueJobSpec, QueueStopConditions, bool)> {
        let row = self.displayed_rows.get(index)?;
        let run_name = row.run_name.clone()?;
        let mut stop = row.stop.clone();
        if let (Some(target_tier), Some(cur_tier)) = (stop.target_tier, row.curriculum_tier)
            && cur_tier >= target_tier
        {
            stop.target_tier = None;
        }
        if row.stopped_early {
            stop.stagnation_limit = None;
        }
        let (target_generations, add_generations) =
            match resume_action_for(row.completed, row.target_generations, self.draft_gens())? {
                ResumeAction::Continue(target) => (Some(target), None),
                ResumeAction::Extend(add) => (None, Some(add)),
            };
        Some((
            row.label.clone(),
            QueueJobSpec::Resume {
                run_name,
                target_generations,
                add_generations,
            },
            stop,
            row.auto_analyze,
        ))
    }

    pub fn queue_item_id_at(&self, index: usize) -> Option<u64> {
        self.displayed_rows.get(index).and_then(|row| row.queue_id)
    }

    pub fn next_slot_preset(&self) -> u8 {
        const PRESETS: [u8; 5] = [1, 2, 3, 4, 6];
        let current = self.queue.effective_active_slots() as u8;
        PRESETS
            .iter()
            .copied()
            .find(|&p| p > current)
            .unwrap_or(PRESETS[0])
    }

    pub fn next_schedule_mode(&self) -> QueueScheduleMode {
        self.queue.schedule_mode.toggle()
    }

    pub fn next_slice_preset_secs(&self) -> u32 {
        const PRESETS: [u32; 5] = [5 * 60, 10 * 60, 15 * 60, 30 * 60, 60 * 60];
        let current = self.queue.effective_slice_seconds() as u32;
        PRESETS
            .iter()
            .copied()
            .find(|&p| p > current)
            .unwrap_or(PRESETS[0])
    }

    pub fn set_remote_runs(&mut self, host_name: &str, runs: Vec<RunCardSummary>) {
        if self.host_label != host_name {
            self.host_label = host_name.to_string();
            self.dirty_header = true;
        }
        if self.runs == runs {
            return;
        }
        self.runs = runs;
        self.prune_missing_selections();
        if self.open && self.race_selected.is_empty() && !self.runs.is_empty() {
            self.auto_fill_race();
        }
        self.dirty_chart = true;
        self.dirty_header = true;
        self.dirty_queue = true;
    }

    pub fn scan_local_if_due(
        &mut self,
        root: &Path,
        active_dir: Option<&Path>,
        active_state: Option<RemoteRunState>,
        force: bool,
    ) -> bool {
        let interval = if self.open {
            LOCAL_SCAN_OPEN_INTERVAL
        } else {
            LOCAL_SCAN_IDLE_INTERVAL
        };
        if !force
            && self
                .last_local_scan
                .is_some_and(|last| last.elapsed() < interval)
        {
            return false;
        }
        self.last_local_scan = Some(Instant::now());
        let entries = self
            .local_catalog
            .scan(active_dir, active_state, &[root.to_path_buf()]);
        let mut next_dirs = HashMap::with_capacity(entries.len());
        let mut next_cards = Vec::with_capacity(entries.len());
        for entry in entries {
            let mut card = entry.card;
            card.selected = active_dir.is_some_and(|ad| same_path(ad, &entry.dir));
            next_dirs.insert(entry.name, entry.dir);
            next_cards.push(card);
        }
        self.local_dirs = next_dirs;
        if self.host_label != "Local" {
            self.host_label = "Local".into();
            self.dirty_header = true;
        }
        if self.runs != next_cards {
            self.runs = next_cards;
            self.prune_missing_selections();
            if self.open && self.race_selected.is_empty() && !self.runs.is_empty() {
                self.auto_fill_race();
            }
            self.dirty_queue = true;
            self.dirty_chart = true;
            self.dirty_header = true;
            return true;
        }
        false
    }

    pub fn local_dir_for(&self, run_name: &str) -> Option<&Path> {
        self.local_dirs.get(run_name).map(PathBuf::as_path)
    }

    pub fn run_name_at(&self, index: usize) -> Option<&str> {
        self.displayed_rows
            .get(index)
            .and_then(|row| row.run_name.as_deref())
    }

    pub fn set_open(&mut self, open: bool) {
        self.open = open;
        self.error.clear();
        if !open {
            self.end_live_armed_until = None;
        } else {
            if !self.race_chart_user_toggled {
                self.race_chart_open = !self.queue_available;
            }
            if self.race_selected.is_empty() && !self.runs.is_empty() {
                self.auto_fill_race();
            }
        }
        self.dirty_chart = true;
        self.dirty_header = true;
        self.dirty_queue = true;
    }

    pub fn cycle_metric(&mut self) {
        self.race_metric = self.race_metric.next();
        self.dirty_chart = true;
        self.dirty_header = true;
    }

    pub fn toggle_or_fill_race(&mut self) {
        if self.race_selected.is_empty() {
            self.auto_fill_race();
        } else {
            self.race_selected.clear();
        }
        self.dirty_queue = true;
        self.dirty_chart = true;
    }

    pub fn toggle_race_at(&mut self, index: usize) {
        let Some(name) = self.run_name_at(index).map(str::to_owned) else {
            return;
        };
        if let Some(pos) = self.race_selected.iter().position(|n| n == &name) {
            self.race_selected.remove(pos);
        } else {
            if self.race_selected.len() >= MAX_RACE_RUNS {
                self.race_selected.remove(0);
            }
            self.race_selected.push(name);
            if !self.race_chart_open {
                self.race_chart_open = true;
                self.race_chart_user_toggled = true;
                self.dirty_header = true;
            }
        }
        self.dirty_queue = true;
        self.dirty_chart = true;
    }

    pub fn clear_compare(&mut self) {
        self.compare_a = None;
        self.compare_loading = None;
        self.compare_rx = None;
        self.dirty_queue = true;
        self.dirty_header = true;
    }

    /// Handles clicking the `Cmp` / `A ✓` / `Vs A` button on row `index`.
    /// First click picks Run A; second click on another run starts loading both
    /// champions off-thread for side-by-side playback.
    pub fn pick_compare_at(&mut self, index: usize, backend: DashboardBackend) {
        let Some(chosen) = self.run_name_at(index).map(str::to_owned) else {
            return;
        };
        let Some(card) = self.runs.iter().find(|r| r.name == chosen) else {
            return;
        };
        if card.completed == 0 {
            self.error = format!("'{}' has no completed champion yet", card.name);
            self.dirty_header = true;
            return;
        }
        self.error.clear();
        if self.compare_a.as_deref() == Some(chosen.as_str()) {
            self.compare_a = None;
            self.dirty_queue = true;
            self.dirty_header = true;
            return;
        }
        let Some(a_name) = self.compare_a.take() else {
            self.compare_a = Some(chosen);
            self.dirty_queue = true;
            self.dirty_header = true;
            return;
        };
        self.start_compare_fetch(a_name, chosen, backend);
    }

    fn start_compare_fetch(&mut self, a_name: String, b_name: String, backend: DashboardBackend) {
        let epoch = self.epoch;
        let (tx, rx) = mpsc::channel();
        self.compare_loading = Some((a_name.clone(), b_name.clone()));
        self.compare_rx = Some(rx);
        self.dirty_queue = true;
        self.dirty_header = true;

        let local_a = self.local_dirs.get(&a_name).cloned();
        let local_b = self.local_dirs.get(&b_name).cloned();
        let _ = thread::Builder::new()
            .name("duck-runs-compare".into())
            .spawn(move || {
                let res = load_champion_pair(&backend, &a_name, local_a, &b_name, local_b);
                let _ = tx.send((epoch, res));
            });
    }

    pub fn resize_race_plot(&mut self, w: &MainWindow, width: f32, height: f32) {
        self.race_plot_size.set((width, height));
        self.dirty_chart = true;
        if self.open {
            self.publish(w);
        }
    }

    pub fn poll(&mut self, w: &MainWindow, backend: DashboardBackend) -> Option<LoadedRunPair> {
        let mut loaded_pair = None;

        while let Ok((epoch, name, completed, res)) = self.history_rx.try_recv() {
            if epoch != self.epoch {
                continue;
            }
            self.in_flight_histories.remove(&name);
            match res {
                Ok(hist) => {
                    self.histories.insert(name, (completed, hist));
                    self.dirty_chart = true;
                }
                Err(err) => {
                    self.error = err;
                    self.dirty_header = true;
                }
            }
        }

        if let Some(rx) = &self.compare_rx {
            match rx.try_recv() {
                Ok((epoch, res)) => {
                    self.compare_rx = None;
                    self.compare_loading = None;
                    self.dirty_queue = true;
                    self.dirty_header = true;
                    if epoch == self.epoch {
                        match res {
                            Ok(pair) => loaded_pair = Some(pair),
                            Err(err) => {
                                self.error = err;
                                self.dirty_header = true;
                            }
                        }
                    }
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.compare_rx = None;
                    self.compare_loading = None;
                    self.dirty_queue = true;
                    self.dirty_header = true;
                }
            }
        }

        if self
            .end_live_armed_until
            .is_some_and(|until| Instant::now() >= until)
        {
            self.end_live_armed_until = None;
            self.dirty_queue = true;
        }

        if self.open {
            if self.race_chart_open {
                self.kick_missing_histories(backend);
                let scale = w.window().scale_factor().max(1.0);
                let cur_px = self.resolved_plot_px(w, scale);
                if cur_px != self.last_plot_px {
                    self.dirty_chart = true;
                }
            }
            if self.dirty_chart || self.dirty_header || self.dirty_queue {
                self.publish(w);
            }
        } else if self.dirty_header {
            self.publish_counts(w);
            self.dirty_header = false;
        }

        loaded_pair
    }

    fn kick_missing_histories(&mut self, backend: DashboardBackend) {
        let mut to_fetch: Vec<(String, u32, Option<PathBuf>)> = Vec::new();
        for name in &self.race_selected {
            let Some(card) = self.runs.iter().find(|r| &r.name == name) else {
                continue;
            };
            if card.completed == 0 || self.in_flight_histories.contains(name) {
                continue;
            }
            let stale = self
                .histories
                .get(name)
                .is_none_or(|(cached_gen, _)| *cached_gen < card.completed);
            if stale {
                to_fetch.push((
                    name.clone(),
                    card.completed,
                    self.local_dirs.get(name).cloned(),
                ));
            }
        }
        for (name, completed, local_dir) in to_fetch {
            self.in_flight_histories.insert(name.clone());
            let tx = self.history_tx.clone();
            let epoch = self.epoch;
            let backend = backend.clone();
            let _ = thread::Builder::new()
                .name("duck-runs-history".into())
                .spawn(move || {
                    let res = match backend {
                        DashboardBackend::Remote(handle) => handle.get_run_history(&name),
                        DashboardBackend::Local => match local_dir {
                            Some(dir) => Trainer::read_history(&dir),
                            None => Err(format!("Local run '{name}' directory unavailable")),
                        },
                    };
                    let _ = tx.send((epoch, name, completed, res));
                });
        }
    }

    fn auto_fill_race(&mut self) {
        self.race_selected = self
            .runs
            .iter()
            .filter(|r| r.completed > 0)
            .take(MAX_RACE_RUNS)
            .map(|r| r.name.clone())
            .collect();
        if self.race_selected.is_empty() {
            self.race_selected = self
                .runs
                .iter()
                .take(MAX_RACE_RUNS)
                .map(|r| r.name.clone())
                .collect();
        }
    }

    fn prune_missing_selections(&mut self) {
        let names: HashSet<&str> = self.runs.iter().map(|r| r.name.as_str()).collect();
        self.race_selected.retain(|n| names.contains(n.as_str()));
        if let Some(a) = &self.compare_a
            && !names.contains(a.as_str())
        {
            self.compare_a = None;
        }
    }

    pub fn publish_counts(&self, w: &MainWindow) {
        let count = self.runs.len() as i32;
        if w.get_duck_runs_count() != count {
            w.set_duck_runs_count(count);
        }
        if w.get_duck_runs_open() != self.open {
            w.set_duck_runs_open(self.open);
        }
        let q_count = self.queue.queued_count() as i32;
        if w.get_duck_queue_count() != q_count {
            w.set_duck_queue_count(q_count);
        }
        let history_count = self.queue.terminal_count() as i32;
        if w.get_duck_queue_history_count() != history_count {
            w.set_duck_queue_history_count(history_count);
        }
        let has_active = self.queue.running_id().is_some();
        if w.get_duck_queue_has_active() != has_active {
            w.set_duck_queue_has_active(has_active);
        }
        let yielding = self.queue.is_yielding();
        if w.get_duck_queue_yielding() != yielding {
            w.set_duck_queue_yielding(yielding);
        }
        if w.get_duck_queue_available() != self.queue_available {
            w.set_duck_queue_available(self.queue_available);
        }
        if w.get_duck_queue_can_edit() != self.queue_can_edit {
            w.set_duck_queue_can_edit(self.queue_can_edit);
        }
        if w.get_duck_runs_race_chart_open() != self.race_chart_open {
            w.set_duck_runs_race_chart_open(self.race_chart_open);
        }
    }

    pub fn publish(&mut self, w: &MainWindow) {
        self.publish_counts(w);
        if !self.open {
            self.dirty_header = false;
            return;
        }
        let scale = w.window().scale_factor().max(1.0);
        if self.dirty_header {
            w.set_duck_runs_host(self.host_label.as_str().into());
            w.set_duck_runs_error(self.error.as_str().into());
            let status = self
                .compare_loading
                .as_ref()
                .map(|(a, b)| format!("Loading champions: {a} vs {b}…"))
                .unwrap_or_default();
            w.set_duck_runs_status(status.into());
            w.set_duck_runs_compare_a(
                self.compare_a
                    .as_deref()
                    .map(short_label)
                    .unwrap_or_default()
                    .into(),
            );
            let live_count = self.runs.iter().filter(|r| r.is_live).count();
            let summary = if self.runs.is_empty() {
                "No training runs found".into()
            } else if live_count > 0 {
                format!(
                    "{} runs · {} LIVE · Watch, pin Best, Race curves, or Cmp champions",
                    self.runs.len(),
                    live_count
                )
            } else {
                format!(
                    "{} saved runs · Watch, pin Best, Race curves, or Cmp champions",
                    self.runs.len()
                )
            };
            w.set_duck_runs_summary(summary.into());
            w.set_duck_runs_filter_label(self.runs_filter.label().into());
            w.set_duck_runs_race_metric(self.race_metric.label().into());
            self.dirty_header = false;
        }

        if self.dirty_chart {
            self.publish_race_chart(w, scale);
            self.dirty_chart = false;
        }

        if self.dirty_queue {
            self.publish_queue(w, scale);
            self.dirty_queue = false;
        }
    }

    fn publish_queue(&mut self, w: &MainWindow, scale: f32) {
        let has_active = self.queue.running_id().is_some();
        let yielding = self.queue.is_yielding();
        let slots = self.queue.effective_active_slots();
        let slice_secs = self.queue.effective_slice_seconds();
        let slice_label = format_slice_duration(slice_secs);
        let mode_label = self.queue.schedule_mode.label();
        let slots_label = if slots <= 1 {
            "FIFO (1)".to_string()
        } else {
            format!("Top {slots}")
        };
        w.set_duck_queue_has_active(has_active);
        w.set_duck_queue_yielding(yielding);
        w.set_duck_queue_pause_after(self.queue.pause_after_current);
        w.set_duck_queue_active_slots(slots as i32);
        w.set_duck_queue_slots_label(slots_label.into());
        w.set_duck_queue_mode_label(mode_label.into());
        w.set_duck_queue_slice_label(slice_label.clone().into());
        let task = QUEUE_DRAFT_TASKS[self.draft_recipe_idx % QUEUE_DRAFT_TASKS.len()];
        w.set_duck_queue_draft_recipe(task.label().into());
        w.set_duck_queue_draft_recipe_short(task.short_label().into());
        let gens = QUEUE_DRAFT_GENS[self.draft_gens_idx % QUEUE_DRAFT_GENS.len()];
        w.set_duck_queue_draft_gens(format_gens_compact(gens).into());
        let budget = QUEUE_DRAFT_BUDGETS_MIN[self.draft_budget_idx % QUEUE_DRAFT_BUDGETS_MIN.len()];
        w.set_duck_queue_draft_budget(match budget {
            None => "No limit".into(),
            Some(m) if m >= 60 && m % 60 == 0 => format!("{}h cap", m / 60).into(),
            Some(m) => format!("{m}m cap").into(),
        });
        w.set_duck_queue_draft_analyze(self.draft_analyze);

        let running_item = self
            .queue
            .running_id()
            .and_then(|id| self.queue.item(id))
            .cloned();
        let next_target_id = self.queue.next_rotation_target_id();
        let next_label = next_target_id
            .and_then(|id| self.queue.item(id))
            .map(|i| i.label.clone());
        let queued_n = self.queue.queued_count();
        let active_indices = self.queue.active_and_queued_indices();
        let active_total = active_indices.len();
        let window_len = slots.min(active_total);
        let runnable_in_window = self.queue.runnable_in_window_count();
        let has_runnable_peers = self.queue.has_runnable_queued_in_window();
        let backlog_count = active_total.saturating_sub(window_len);
        let active_paused = self.live_telemetry.is_paused && !yielding;
        let summary = if yielding {
            let live_name = running_item
                .as_ref()
                .map_or("live job", |i| i.label.as_str());
            if let Some(next) = next_label.as_deref() {
                format!(
                    "Switching to {next} after {live_name} finishes current gen · Use Switch now to abort gen early"
                )
            } else {
                format!(
                    "Pausing queue after {live_name} finishes current gen · Use Switch now to pause immediately"
                )
            }
        } else if slots > 1 {
            match running_item.as_ref().map(|i| i.label.as_str()) {
                Some(name) if active_paused => format!(
                    "Paused: {name} · Top {slots} ({runnable_in_window}/{window_len} runnable) · {backlog_count} waiting"
                ),
                Some(name) if has_runnable_peers => {
                    let slice_now = format_slice_duration(self.queue.current_slice_elapsed_seconds);
                    let active_budget = running_item
                        .as_ref()
                        .map_or(slice_secs, |i| self.queue.slice_budget_seconds_for(i.id));
                    let active_budget_label = format_slice_duration(active_budget);
                    let share_str = running_item
                        .as_ref()
                        .and_then(|i| self.queue.share_percent_for(i.id))
                        .map(|pct| format!(" · {}", format_share_percent(pct)))
                        .unwrap_or_default();
                    let next_str = next_label
                        .as_deref()
                        .map(|n| format!(" · next: {n}"))
                        .unwrap_or_default();
                    format!(
                        "Active: {name} (slice {slice_now}/{active_budget_label}{share_str}) · Top {slots} {mode_label} ({runnable_in_window}/{window_len} runnable){next_str}"
                    )
                }
                Some(name) => format!(
                    "Active: {name} (solo in Top {slots} · 100% CPU) · {backlog_count} waiting"
                ),
                None if active_total == 0 && self.queue_available => {
                    format!(
                        "Idle · Top {slots} · {slice_label} slices · Enqueue runs above or click Resume / Extend on a saved run"
                    )
                }
                None if active_total == 0 => "Queue requires a managed remote trainer".into(),
                None if !has_runnable_peers => format!(
                    "Paused · All jobs in Top {slots} are paused or waiting · Resume a job or raise Slots"
                ),
                None => format!(
                    "Idle · {runnable_in_window}/{window_len} runnable in Top {slots} · Click Start queue"
                ),
            }
        } else {
            match (
                running_item.as_ref().map(|i| i.label.as_str()),
                queued_n,
                self.queue.pause_after_current,
            ) {
                (Some(name), q, true) if active_paused => {
                    format!("Paused: {name} · {q} queued · Auto-next OFF (holding after current)")
                }
                (Some(name), q, false) if active_paused => {
                    format!("Paused: {name} · {q} queued · Auto-next ON")
                }
                (Some(name), q, true) => {
                    format!("Active: {name} · {q} queued · Auto-next OFF (holding after current)")
                }
                (Some(name), q, false) => format!("Active: {name} · {q} queued · Auto-next ON"),
                (None, 0, _) if self.queue_available => {
                    "Idle · Enqueue fresh runs above or click Resume / Extend on any saved run"
                        .into()
                }
                (None, 0, _) => "Queue requires a managed remote trainer".into(),
                (None, _, _) if !has_runnable_peers => {
                    "Paused · Slot #1 is paused · Resume it or move another job up".into()
                }
                (None, q, _) => {
                    format!("Idle · {q} queued · Click Start queue to begin from #1")
                }
            }
        };
        w.set_duck_queue_summary(summary.into());

        // Unified deduplicated list: Active Rotation & Waiting Backlog first,
        // followed by Completed Queue History (newest-first) and standalone
        // saved/archive runs not already represented by a queue item.
        let end_armed_now = self
            .end_live_armed_until
            .is_some_and(|until| Instant::now() < until);
        let spark_w = (78.0 * scale).round().max(16.0) as u32;
        let spark_h = (22.0 * scale).round().max(8.0) as u32;
        let draft_gens = self.draft_gens();
        let can_reorder_in_filter =
            matches!(self.runs_filter, RunsFilter::All | RunsFilter::Active);

        let mut active_run_names: HashSet<String> = HashSet::new();
        for &idx in &active_indices {
            let item = &self.queue.items[idx];
            if let Some(dir) = &item.run_dir_name {
                active_run_names.insert(dir.clone());
            } else if let QueueJobSpec::Resume { run_name, .. } = &item.spec {
                active_run_names.insert(run_name.clone());
            }
        }
        for card in &self.runs {
            if card.is_live || card.state == RemoteRunState::Running {
                active_run_names.insert(card.name.clone());
            }
        }

        let mut seen_run_names: HashSet<String> = HashSet::new();
        let mut displayed_rows: Vec<DisplayedManagerRow> = Vec::new();
        let mut rows: Vec<DuckQueueItemRow> = Vec::new();
        let mut shown_active_header = false;
        let mut shown_backlog_header = false;
        let mut shown_archive_header = false;

        let mut queued_rank = 0usize;
        // 1) Active Rotation & Waiting Backlog
        for (pos, &item_idx) in active_indices.iter().enumerate() {
            let item = &self.queue.items[item_idx];
            let is_active = item.status == QueueJobStatus::Running;
            let is_queued = item.status == QueueJobStatus::Queued;
            let in_active_window = pos < slots;
            let is_yielding_row = is_active && yielding;
            let is_next_row = is_queued
                && !item.paused
                && Some(item.id) == next_target_id
                && (yielding || (slots > 1 && in_active_window));
            let blocking_dep = if is_queued {
                self.queue.blocking_dependency(item)
            } else {
                None
            };
            if is_queued && !item.paused && !is_next_row && !(slots > 1 && in_active_window) {
                queued_rank += 1;
            }

            let item_run_name = item.run_dir_name.as_deref().or_else(|| match &item.spec {
                QueueJobSpec::Resume { run_name, .. } => Some(run_name.as_str()),
                QueueJobSpec::Train { .. } => None,
            });
            let matched_card = item_run_name
                .and_then(|dir| self.runs.iter().find(|r| r.name == dir))
                .or_else(|| {
                    if is_active {
                        self.runs.iter().find(|r| r.is_live && r.is_managed)
                    } else {
                        None
                    }
                })
                .cloned();
            let resolved_run_name = matched_card
                .as_ref()
                .map(|c| c.name.clone())
                .or_else(|| item_run_name.map(str::to_owned));
            if let Some(rn) = &resolved_run_name {
                seen_run_names.insert(rn.clone());
            }

            let item_task = item
                .task
                .or_else(|| matched_card.as_ref().map(|c| c.task))
                .or_else(|| match &item.spec {
                    QueueJobSpec::Train { config, .. } => Some(config.task),
                    QueueJobSpec::Resume { .. } => None,
                });
            if !matches_runs_filter(self.runs_filter, item_task, true) {
                continue;
            }

            let section_header = if slots > 1 {
                if in_active_window && !shown_active_header {
                    shown_active_header = true;
                    format!(
                        "ACTIVE ROTATION · TOP {slots} {mode_label} ({runnable_in_window}/{window_len} runnable · {slice_label} avg slice)"
                    )
                } else if !in_active_window && !shown_backlog_header {
                    shown_backlog_header = true;
                    "WAITING BACKLOG".to_string()
                } else {
                    String::new()
                }
            } else if !shown_active_header {
                shown_active_header = true;
                format!("ACTIVE & QUEUED ({active_total})")
            } else {
                String::new()
            };

            let (status_label, status_tone) = match item.status {
                QueueJobStatus::Running if is_yielding_row => ("YIELDING".to_string(), 3),
                QueueJobStatus::Running if active_paused => ("PAUSED".to_string(), 3),
                QueueJobStatus::Running => ("LIVE".to_string(), 0),
                QueueJobStatus::Queued if item.paused => ("PAUSED".to_string(), 3),
                QueueJobStatus::Queued if is_next_row => ("NEXT".to_string(), 6),
                QueueJobStatus::Queued if slots > 1 && in_active_window => {
                    ("ACTIVE".to_string(), 1)
                }
                QueueJobStatus::Queued => {
                    (format!("#{queued_rank}"), if slots > 1 { 4 } else { 1 })
                }
                _ => ("QUEUED".to_string(), 1),
            };
            let can_up = can_reorder_in_filter && pos > 0;
            let can_down = can_reorder_in_filter && pos + 1 < active_total;
            let is_selected = matched_card.as_ref().is_some_and(|c| c.selected);
            let can_open = matched_card.as_ref().is_some_and(|c| !c.selected);
            let can_pin_best = matched_card.as_ref().is_some_and(|c| c.completed > 0);
            let can_race = matched_card.is_some();
            let can_compare = matched_card
                .as_ref()
                .is_some_and(|c| c.completed > 0 && self.compare_loading.is_none());
            let (race_slot, race_color, compare_role) = race_and_compare_meta(
                resolved_run_name.as_deref(),
                &self.race_selected,
                self.compare_a.as_deref(),
            );

            let task_label = item_task
                .map(|t| t.label().to_string())
                .unwrap_or_else(|| "Resume".to_string());
            let tier_label = matched_card
                .as_ref()
                .map(|c| c.mix_label.clone())
                .or_else(|| item.curriculum_tier.map(|t| format!("T{t}")))
                .unwrap_or_default();

            let completed = matched_card
                .as_ref()
                .map_or(item.completed_generations, |c| {
                    c.completed.max(item.completed_generations)
                });
            let target = if item.target_generations > 0 {
                item.target_generations
            } else {
                matched_card.as_ref().map_or(0, |c| c.generations)
            };
            let has_progress = is_active || (is_queued && completed > 0 && target > 0);
            let progress_frac = if target > 0 {
                (completed as f32 / target as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };

            let progress_label = format_queue_progress(
                completed,
                target,
                item.elapsed_seconds,
                item.stop.max_minutes,
                &item.spec,
                matched_card.as_ref(),
                is_active,
                &self.live_telemetry,
            );

            let stats_line = if is_yielding_row {
                format_yielding_line(completed, &self.live_telemetry, matched_card.as_ref())
            } else if is_active || (is_queued && matched_card.is_some() && completed > 0) {
                format_queue_telemetry_line(
                    completed,
                    is_active,
                    matched_card.as_ref(),
                    &self.live_telemetry,
                )
            } else {
                String::new()
            };

            let mut details = Vec::new();
            if slots > 1
                && in_active_window
                && let Some(pct) = self.queue.share_percent_for(item.id)
            {
                let job_budget =
                    format_slice_duration(self.queue.slice_budget_seconds_for(item.id));
                if is_active && has_runnable_peers && !is_yielding_row {
                    details.push(format!(
                        "Slice {}/{} ({})",
                        format_slice_duration(self.queue.current_slice_elapsed_seconds),
                        job_budget,
                        format_share_percent(pct),
                    ));
                } else if runnable_in_window > 1 {
                    details.push(format!(
                        "{} · {} turn",
                        format_share_percent(pct),
                        job_budget
                    ));
                }
            } else if is_active && slots > 1 && has_runnable_peers && !is_yielding_row {
                details.push(format!(
                    "Slice {}/{}",
                    format_slice_duration(self.queue.current_slice_elapsed_seconds),
                    slice_label,
                ));
            }
            if is_next_row {
                let live_name = running_item
                    .as_ref()
                    .map_or("live job", |i| i.label.as_str());
                if yielding {
                    details.push(format!("Starts after {live_name} finishes current gen"));
                } else {
                    details.push(format!("Next slice after {live_name}"));
                }
            }
            if is_queued && item.paused {
                details.push("Paused in slot".into());
            }
            if let Some(dep) = blocking_dep {
                details.push(format!("Waiting on {dep}"));
            }
            let stop_str = item.stop.summary();
            if !stop_str.is_empty() {
                details.push(stop_str);
            }
            if item.auto_analyze {
                details.push("auto-analyze".into());
            }
            if let Some(dir) = &item.run_dir_name {
                if is_queued && completed > 0 {
                    details.push(format!("resumes {dir}"));
                } else {
                    details.push(dir.clone());
                }
            } else if let QueueJobSpec::Resume { run_name, .. } = &item.spec {
                details.push(format!("resume {run_name}"));
            }

            let (sparkline, has_sparkline) = cached_card_sparkline(
                &mut self.sparkline_cache,
                matched_card.as_ref(),
                status_tone,
                spark_w,
                spark_h,
                scale,
                false,
            );

            displayed_rows.push(DisplayedManagerRow {
                queue_id: Some(item.id),
                run_name: resolved_run_name.clone(),
                label: Some(item.label.clone()),
                completed,
                target_generations: target,
                stop: item.stop.clone(),
                auto_analyze: item.auto_analyze,
                curriculum_tier: item.curriculum_tier,
                stopped_early: false,
            });
            rows.push(DuckQueueItemRow {
                id: item.id.min(i32::MAX as u64) as i32,
                run_name: resolved_run_name.unwrap_or_default().into(),
                label: item.label.as_str().into(),
                task_label: task_label.into(),
                tier_label: tier_label.into(),
                status_label: status_label.into(),
                status_tone,
                managed: true,
                progress_label: progress_label.into(),
                progress_frac,
                has_progress,
                stats_line: stats_line.into(),
                detail_line: details.join(" · ").into(),
                sparkline,
                has_sparkline,
                is_active,
                is_yielding: is_yielding_row,
                is_next: is_next_row,
                is_queued,
                is_paused: item.paused,
                is_selected,
                in_active_window,
                section_header: section_header.into(),
                can_pause_toggle: true,
                can_move_up: can_up,
                can_move_down: can_down,
                can_remove: true,
                can_open,
                can_pin_best,
                can_race,
                race_slot,
                race_color,
                compare_role,
                can_compare,
                can_resume: false,
                resume_label: "".into(),
                compact_resume_label: "".into(),
                end_armed: is_active && end_armed_now,
            });
        }

        // 2) Terminal Queue History (newest-first, deduplicated against active
        // and earlier history entries for the same run directory).
        for item in self
            .queue
            .items
            .iter()
            .rev()
            .filter(|i| i.status.is_terminal())
        {
            let item_run_name = item.run_dir_name.as_deref().or_else(|| match &item.spec {
                QueueJobSpec::Resume { run_name, .. } => Some(run_name.as_str()),
                QueueJobSpec::Train { .. } => None,
            });
            if let Some(rn) = item_run_name
                && seen_run_names.contains(rn)
            {
                continue;
            }
            let matched_card = item_run_name
                .and_then(|dir| self.runs.iter().find(|r| r.name == dir))
                .cloned();
            let resolved_run_name = matched_card
                .as_ref()
                .map(|c| c.name.clone())
                .or_else(|| item_run_name.map(str::to_owned));
            let item_task = item
                .task
                .or_else(|| matched_card.as_ref().map(|c| c.task))
                .or_else(|| match &item.spec {
                    QueueJobSpec::Train { config, .. } => Some(config.task),
                    QueueJobSpec::Resume { .. } => None,
                });
            if let Some(rn) = &resolved_run_name {
                seen_run_names.insert(rn.clone());
            }
            if !matches_runs_filter(self.runs_filter, item_task, false) {
                continue;
            }

            let section_header = if !shown_archive_header && self.queue_available {
                shown_archive_header = true;
                "COMPLETED & ARCHIVE".to_string()
            } else {
                String::new()
            };

            let (status_label, status_tone) = match item.status {
                QueueJobStatus::Completed => ("DONE".to_string(), 2),
                QueueJobStatus::StoppedEarly => ("EARLY".to_string(), 3),
                QueueJobStatus::Skipped => ("ENDED".to_string(), 4),
                QueueJobStatus::Cancelled => ("STOPPED".to_string(), 4),
                QueueJobStatus::Failed => ("FAILED".to_string(), 5),
                _ => ("DONE".to_string(), 2),
            };
            let completed = matched_card
                .as_ref()
                .map_or(item.completed_generations, |c| {
                    c.completed.max(item.completed_generations)
                });
            let target = if item.target_generations > 0 {
                item.target_generations
            } else {
                matched_card.as_ref().map_or(0, |c| c.generations)
            };
            let is_selected = matched_card.as_ref().is_some_and(|c| c.selected);
            let can_open = matched_card.as_ref().is_some_and(|c| !c.selected);
            let can_pin_best = matched_card.as_ref().is_some_and(|c| c.completed > 0);
            let can_race = matched_card.is_some();
            let can_compare = matched_card
                .as_ref()
                .is_some_and(|c| c.completed > 0 && self.compare_loading.is_none());
            let resume_eligible = self.queue_can_edit
                && matched_card
                    .as_ref()
                    .is_some_and(|c| !active_run_names.contains(&c.name));
            let resume_action = resume_eligible
                .then(|| resume_action_for(completed, target, draft_gens))
                .flatten();
            let can_resume = resume_action.is_some();
            let (resume_label, compact_resume_label) = resume_labels_for(resume_action.as_ref());
            let (race_slot, race_color, compare_role) = race_and_compare_meta(
                resolved_run_name.as_deref(),
                &self.race_selected,
                self.compare_a.as_deref(),
            );

            let task_label = item_task
                .map(|t| t.label().to_string())
                .unwrap_or_else(|| "Run".to_string());
            let tier_label = matched_card
                .as_ref()
                .map(|c| c.mix_label.clone())
                .or_else(|| item.curriculum_tier.map(|t| format!("T{t}")))
                .unwrap_or_default();
            let progress_label = format_queue_progress(
                completed,
                target,
                item.elapsed_seconds,
                item.stop.max_minutes,
                &item.spec,
                matched_card.as_ref(),
                false,
                &self.live_telemetry,
            );
            let stats_line = matched_card
                .as_ref()
                .map(format_stats_line)
                .unwrap_or_default();

            let detail_line = format_terminal_details(
                &item.stop.summary(),
                item.reason.as_deref(),
                item.run_dir_name.as_deref(),
                matched_card.is_some(),
                item.report_path.as_deref(),
            );

            let (sparkline, has_sparkline) = cached_card_sparkline(
                &mut self.sparkline_cache,
                matched_card.as_ref(),
                status_tone,
                spark_w,
                spark_h,
                scale,
                false,
            );

            displayed_rows.push(DisplayedManagerRow {
                queue_id: Some(item.id),
                run_name: matched_card.as_ref().map(|c| c.name.clone()),
                label: Some(item.label.clone()),
                completed,
                target_generations: target,
                stop: item.stop.clone(),
                auto_analyze: item.auto_analyze,
                curriculum_tier: item.curriculum_tier,
                stopped_early: item.status == QueueJobStatus::StoppedEarly,
            });
            rows.push(DuckQueueItemRow {
                id: item.id.min(i32::MAX as u64) as i32,
                run_name: resolved_run_name.unwrap_or_default().into(),
                label: item.label.as_str().into(),
                task_label: task_label.into(),
                tier_label: tier_label.into(),
                status_label: status_label.into(),
                status_tone,
                managed: true,
                progress_label: progress_label.into(),
                progress_frac: if target > 0 {
                    (completed as f32 / target as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                },
                has_progress: false,
                stats_line: stats_line.into(),
                detail_line: detail_line.into(),
                sparkline,
                has_sparkline,
                is_active: false,
                is_yielding: false,
                is_next: false,
                is_queued: false,
                is_paused: false,
                is_selected,
                in_active_window: false,
                section_header: section_header.into(),
                can_pause_toggle: false,
                can_move_up: false,
                can_move_down: false,
                can_remove: false,
                can_open,
                can_pin_best,
                can_race,
                race_slot,
                race_color,
                compare_role,
                can_compare,
                can_resume,
                resume_label: resume_label.into(),
                compact_resume_label: compact_resume_label.into(),
                end_armed: false,
            });
        }

        // 3) Standalone saved/archive runs not already represented by a queue job
        let mut standalone: Vec<RunCardSummary> = self
            .runs
            .iter()
            .filter(|card| !seen_run_names.contains(&card.name))
            .filter(|card| {
                let active_like = card.is_live
                    || card.state == RemoteRunState::Running
                    || active_run_names.contains(&card.name)
                    || card.is_managed;
                matches_runs_filter(self.runs_filter, Some(card.task), active_like)
            })
            .cloned()
            .collect();
        standalone.sort_by_key(|card| {
            if card.is_live {
                0u8
            } else if card.is_managed {
                1u8
            } else {
                2u8
            }
        });

        for card in standalone {
            let section_header = if !shown_archive_header && self.queue_available {
                shown_archive_header = true;
                "COMPLETED & ARCHIVE".to_string()
            } else {
                String::new()
            };
            let (status_label, status_tone) = card_status(&card);
            let (race_slot, race_color, compare_role) = race_and_compare_meta(
                Some(card.name.as_str()),
                &self.race_selected,
                self.compare_a.as_deref(),
            );
            let resume_eligible = self.queue_can_edit && !active_run_names.contains(&card.name);
            let resume_action = resume_eligible
                .then(|| resume_action_for(card.completed, card.generations, draft_gens))
                .flatten();
            let can_resume = resume_action.is_some();
            let (resume_label, compact_resume_label) = resume_labels_for(resume_action.as_ref());
            let progress_frac = if card.generations > 0 {
                (card.completed as f32 / card.generations as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let progress_label = if card.is_live && card.episodes_per_second >= 0.5 {
                format!(
                    "G{}/{} · {:.0} ep/s",
                    card.completed, card.generations, card.episodes_per_second
                )
            } else {
                format!("G{}/{}", card.completed, card.generations)
            };
            let (sparkline, has_sparkline) = cached_card_sparkline(
                &mut self.sparkline_cache,
                Some(&card),
                status_tone,
                spark_w,
                spark_h,
                scale,
                true,
            );
            displayed_rows.push(DisplayedManagerRow {
                queue_id: None,
                run_name: Some(card.name.clone()),
                label: Some(card.name.clone()),
                completed: card.completed,
                target_generations: card.generations,
                stop: QueueStopConditions::default(),
                auto_analyze: true,
                curriculum_tier: None,
                stopped_early: false,
            });
            rows.push(DuckQueueItemRow {
                id: 0,
                run_name: card.name.as_str().into(),
                label: card.name.as_str().into(),
                task_label: card.task.label().into(),
                tier_label: card.mix_label.as_str().into(),
                status_label: status_label.into(),
                status_tone,
                managed: card.is_managed,
                progress_label: progress_label.into(),
                progress_frac,
                has_progress: card.generations > 0,
                stats_line: format_stats_line(&card).into(),
                detail_line: format_config_tags(&card).into(),
                sparkline,
                has_sparkline,
                is_active: false,
                is_yielding: false,
                is_next: false,
                is_queued: false,
                is_paused: false,
                is_selected: card.selected,
                in_active_window: false,
                section_header: section_header.into(),
                can_pause_toggle: false,
                can_move_up: false,
                can_move_down: false,
                can_remove: false,
                can_open: !card.selected,
                can_pin_best: card.completed > 0,
                can_race: true,
                race_slot,
                race_color,
                compare_role,
                can_compare: card.completed > 0 && self.compare_loading.is_none(),
                can_resume,
                resume_label: resume_label.into(),
                compact_resume_label: compact_resume_label.into(),
                end_armed: false,
            });
        }

        self.displayed_rows = displayed_rows;
        w.set_duck_queue_items(ModelRc::new(VecModel::from(rows)));
    }

    fn resolved_plot_px(&self, w: &MainWindow, scale: f32) -> (u32, u32) {
        let (log_w, log_h) = self.race_plot_size.get();
        let px_w = (log_w * scale).round() as u32;
        let px_h = (log_h * scale).round() as u32;
        if px_w >= 8 && px_h >= 8 {
            return (px_w, px_h);
        }
        // Fallback before Slint's first layout pass delivers exact geometry.
        let win = w.window().size();
        let est_w = (win.width.saturating_sub(260)).max(240);
        let est_h = ((win.height as f32 * 0.22).round() as u32).clamp(88, 220);
        (est_w, est_h)
    }

    fn publish_race_chart(&mut self, w: &MainWindow, scale: f32) {
        w.set_duck_runs_race_metric(self.race_metric.label().into());
        if self.race_selected.is_empty() {
            self.last_plot_px = (0, 0);
            w.set_duck_runs_race_plot(Image::default());
            w.set_duck_runs_race_legend(ModelRc::default());
            w.set_duck_runs_race_range("".into());
            w.set_duck_runs_race_y_top("100%".into());
            w.set_duck_runs_race_empty(
                "Toggle Race on up to 4 runs below to compare curves".into(),
            );
            return;
        }

        let mut series = Vec::new();
        let mut legend = Vec::new();
        let mut any_loading = false;
        for (slot, name) in self.race_selected.iter().enumerate() {
            let color = RACE_COLORS[slot % RACE_COLORS.len()];
            let mut latest_val = String::new();
            if let Some((_, hist)) = self.histories.get(name) {
                let points: Vec<(u32, f64)> = hist
                    .iter()
                    .filter_map(|g| metric_value(g, self.race_metric).map(|v| (g.generation, v)))
                    .collect();
                let graduations: Vec<u32> = hist
                    .iter()
                    .filter(|g| g.curriculum_graduation.is_some())
                    .map(|g| g.generation)
                    .collect();
                if let Some(&(_, v)) = points.last() {
                    latest_val = if v > 0.0 && v < 1.0 {
                        format!("{v:.1}%")
                    } else {
                        format!("{v:.0}%")
                    };
                }
                if !points.is_empty() {
                    series.push(RaceSeries {
                        color,
                        step: self.race_metric.is_step(),
                        points,
                        graduations,
                    });
                }
            } else if self.in_flight_histories.contains(name) {
                any_loading = true;
                latest_val = "…".into();
            }
            legend.push(DuckRaceLegendRow {
                label: short_label(name).into(),
                value: latest_val.into(),
                color: rgb_color(color),
            });
        }
        w.set_duck_runs_race_legend(ModelRc::new(VecModel::from(legend)));

        if !self.race_chart_open {
            return;
        }

        if series.is_empty() {
            self.last_plot_px = (0, 0);
            w.set_duck_runs_race_plot(Image::default());
            w.set_duck_runs_race_range("".into());
            w.set_duck_runs_race_empty(
                if any_loading {
                    "Loading generation histories…"
                } else {
                    "No data yet for selected metric"
                }
                .into(),
            );
            return;
        }

        let (px_w, px_h) = self.resolved_plot_px(w, scale);
        self.last_plot_px = (px_w, px_h);
        let (pixels, max_y, max_gen) = plot::render_race_chart(
            &series,
            self.race_metric.show_grad_guide(),
            px_w,
            px_h,
            scale,
        );
        w.set_duck_runs_race_plot(Image::from_rgba8(pixels));
        w.set_duck_runs_race_y_top(plot::percent_scale_label(max_y).into());
        w.set_duck_runs_race_range(
            if max_gen > 0 {
                format!("G1–G{max_gen}")
            } else {
                String::new()
            }
            .into(),
        );
        w.set_duck_runs_race_empty("".into());
    }
}

fn load_champion_pair(
    backend: &DashboardBackend,
    a_name: &str,
    local_a: Option<PathBuf>,
    b_name: &str,
    local_b: Option<PathBuf>,
) -> Result<LoadedRunPair, String> {
    let (a_gen, a_genome, a_case, a_rom_id) = match backend {
        DashboardBackend::Remote(handle) => handle.get_run_champion_with_rom(a_name)?,
        DashboardBackend::Local => {
            let dir = local_a.ok_or_else(|| format!("Local run '{a_name}' directory not found"))?;
            let (gen_num, genome, case) = Trainer::read_champion_with_case(&dir)?;
            let rom_id = Trainer::read_config(&dir)
                .ok()
                .and_then(|cfg| cfg.rom_identity);
            (gen_num, Arc::new(genome), case, rom_id)
        }
    };
    let (b_gen, b_genome, b_case, b_rom_id) = match backend {
        DashboardBackend::Remote(handle) => handle.get_run_champion_with_rom(b_name)?,
        DashboardBackend::Local => {
            let dir = local_b.ok_or_else(|| format!("Local run '{b_name}' directory not found"))?;
            let (gen_num, genome, case) = Trainer::read_champion_with_case(&dir)?;
            let rom_id = Trainer::read_config(&dir)
                .ok()
                .and_then(|cfg| cfg.rom_identity);
            (gen_num, Arc::new(genome), case, rom_id)
        }
    };
    if let (Some(ac), Some(bc)) = (a_case, b_case)
        && ac.task() != bc.task()
    {
        return Err(format!(
            "Cannot compare runs from different tasks ({} vs {})",
            ac.task().slug(),
            bc.task().slug()
        ));
    }
    let case = a_case
        .or(b_case)
        .unwrap_or_else(|| CreatureCase::default_for_task(CreatureTask::ClockDuck, 1));
    if matches!(
        case.task(),
        CreatureTask::NesSmb
            | CreatureTask::NesSmbGym
            | CreatureTask::NesContra
            | CreatureTask::NesSmb2
            | CreatureTask::NesBubbleBobble
            | CreatureTask::NesSmb3
            | CreatureTask::NesLifeForce
    ) && let (Some(id_a), Some(id_b)) = (a_rom_id.as_deref(), b_rom_id.as_deref())
        && id_a != id_b
    {
        return Err(format!(
            "Cannot compare {} runs trained on different ROM revisions ({id_a} vs {id_b})",
            case.task().short_label()
        ));
    }
    Ok(LoadedRunPair {
        a_name: a_name.to_string(),
        a_gen,
        a_genome,
        b_name: b_name.to_string(),
        b_gen,
        b_genome,
        case,
        rom_identity: a_rom_id.or(b_rom_id),
    })
}

fn metric_value(g: &GenerationSummary, metric: RaceMetric) -> Option<f64> {
    let scored_cases = || {
        engine_agent::creature_task::scored_case_count(
            g.config.task,
            g.config.cases_per_generation,
            g.curriculum_tier,
            g.config.auto_curriculum,
        )
        .max(1) as f64
    };
    match metric {
        RaceMetric::Progress => Some(f64::from(continuous_progress_percent(g))),
        RaceMetric::ChampExits => Some(
            (f64::from(g.champion.fitness.worse.exits) / scored_cases() * 100.0).clamp(0.0, 100.0),
        ),
        RaceMetric::PopExits => Some((g.mean_terms[0] / scored_cases() * 100.0).clamp(0.0, 100.0)),
        RaceMetric::Falls => g.behavior.map(|b| f64::from(b.fall_fraction) * 100.0),
        RaceMetric::Run => g.behavior.map(|b| f64::from(b.run_fraction) * 100.0),
    }
}

fn matches_runs_filter(
    filter: RunsFilter,
    task: Option<CreatureTask>,
    is_active_or_managed: bool,
) -> bool {
    match filter {
        RunsFilter::All => true,
        RunsFilter::Active => is_active_or_managed,
        RunsFilter::Duck => task == Some(CreatureTask::ClockDuck),
        RunsFilter::Crow => task == Some(CreatureTask::ClockCrow),
        RunsFilter::Tank => task == Some(CreatureTask::ClockTank),
        RunsFilter::Spaceling => task == Some(CreatureTask::Spaceling),
        RunsFilter::Ship => task == Some(CreatureTask::SpacewarsShip),
        RunsFilter::Nes => task.is_some_and(CreatureTask::is_nes),
    }
}

fn race_and_compare_meta(
    run_name: Option<&str>,
    race_selected: &[String],
    compare_a: Option<&str>,
) -> (i32, Color, i32) {
    let Some(name) = run_name else {
        return (-1, Color::from_rgb_u8(0x22, 0x35, 0x47), 0);
    };
    let race_slot = race_selected
        .iter()
        .position(|n| n == name)
        .map_or(-1, |i| i as i32);
    let race_color = if race_slot >= 0 {
        rgb_color(RACE_COLORS[(race_slot as usize) % RACE_COLORS.len()])
    } else {
        Color::from_rgb_u8(0x22, 0x35, 0x47)
    };
    let compare_role = match compare_a {
        Some(a) if a == name => 1,
        Some(_) => 2,
        None => 0,
    };
    (race_slot, race_color, compare_role)
}

fn card_status(card: &RunCardSummary) -> (&'static str, i32) {
    if card.is_live {
        return ("LIVE", 0);
    }
    match card.state {
        RemoteRunState::Running => ("LIVE", 0),
        RemoteRunState::Paused | RemoteRunState::Pausing => ("PAUSED", 3),
        RemoteRunState::Completed => ("DONE", 2),
        RemoteRunState::Failed => ("FAILED", 5),
        RemoteRunState::Stopped | RemoteRunState::Stopping | RemoteRunState::Idle => ("SAVED", 4),
    }
}

fn format_config_tags(card: &RunCardSummary) -> String {
    let mut parts = Vec::with_capacity(6);
    if card.task != CreatureTask::ClockDuck {
        parts.push(card.task.label().to_string());
    }
    parts.push(card.mix_label.clone());
    parts.push(format!("P{}", card.population));
    if card.islands > 1 {
        parts.push(format!("I{}", card.islands));
    }
    parts.push(if card.adaptive_mutation {
        "Port".into()
    } else {
        "Pin".into()
    });
    parts.push(format!("S{}", card.seed));
    parts.join(" · ")
}

fn card_scored_cases(card: &RunCardSummary) -> usize {
    engine_agent::creature_task::scored_case_count(
        card.task,
        card.cases_per_generation,
        card.curriculum_tier,
        card.auto_curriculum,
    )
    .max(1)
}

fn format_stats_line(card: &RunCardSummary) -> String {
    if card.completed == 0 {
        return "Awaiting G1".into();
    }
    let mut parts = vec![format!(
        "Champ {}/{}",
        card.champion_worse_exits,
        card_scored_cases(card)
    )];
    if let (Some(l), Some(r)) = (card.left_exit_rate, card.right_exit_rate) {
        parts.push(format!("L {:.0}% R {:.0}%", l * 100.0, r * 100.0));
    }
    if let Some(fall) = card.fall_rate {
        parts.push(format!("Fall {:.0}%", fall * 100.0));
    }
    if let Some(run) = card.run_rate {
        parts.push(format!("Run {:.0}%", run * 100.0));
    }
    parts.join(" · ")
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ResumeAction {
    Continue(u32),
    Extend(u32),
}

fn resume_action_for(completed: u32, target: u32, draft_gens: u32) -> Option<ResumeAction> {
    if target > 0 && completed < target {
        Some(ResumeAction::Continue(target.min(MAX_GENERATIONS)))
    } else {
        let add = draft_gens.min(MAX_GENERATIONS.saturating_sub(completed));
        (add > 0).then_some(ResumeAction::Extend(add))
    }
}

fn resume_labels_for(action: Option<&ResumeAction>) -> (String, String) {
    match action {
        None => (String::new(), String::new()),
        Some(ResumeAction::Continue(_)) => ("Resume".to_string(), "Resume".to_string()),
        Some(ResumeAction::Extend(add)) => {
            let compact = format_gens_compact(*add);
            (format!("Extend +{compact}"), format!("+{compact}"))
        }
    }
}

fn format_terminal_details(
    stop_summary: &str,
    reason: Option<&str>,
    run_dir_name: Option<&str>,
    has_checkpoint: bool,
    report_path: Option<&str>,
) -> String {
    let mut details = Vec::new();
    if !stop_summary.is_empty() {
        details.push(stop_summary.to_string());
    }
    if let Some(reason) = reason {
        details.push(reason.to_string());
    }
    if !has_checkpoint {
        if let Some(dir) = run_dir_name {
            details.push(format!("{dir} (checkpoint unavailable)"));
        } else if reason.is_none() {
            details.push("checkpoint unavailable".to_string());
        }
    } else if reason.is_none()
        && let Some(dir) = run_dir_name
    {
        details.push(dir.to_string());
    }
    if let Some(report) = report_path {
        details.push(report.to_string());
    }
    details.join(" · ")
}

fn format_gens_compact(g: u32) -> String {
    if g >= 1_000 && g.is_multiple_of(1_000) {
        format!("{}k g", g / 1_000)
    } else {
        format!("{g} g")
    }
}

fn format_duration_compact(secs: u64) -> String {
    let mins = secs / 60;
    if mins >= 60 {
        let h = mins / 60;
        let m = mins % 60;
        if m == 0 {
            format!("{h}h")
        } else {
            format!("{h}h{m:02}m")
        }
    } else if mins > 0 {
        format!("{mins}m")
    } else {
        format!("{secs}s")
    }
}

#[allow(clippy::too_many_arguments)]
fn format_queue_progress(
    completed: u32,
    target: u32,
    elapsed_seconds: u64,
    max_minutes: Option<u32>,
    spec: &QueueJobSpec,
    card: Option<&RunCardSummary>,
    is_active: bool,
    live: &LiveQueueTelemetry,
) -> String {
    let base = if target > 0 {
        format!("G{completed}/{target}")
    } else {
        match spec {
            QueueJobSpec::Resume {
                add_generations: Some(add),
                ..
            } => format!("+{add}g"),
            _ => format!("G{completed}"),
        }
    };
    let mut parts = vec![base];
    if let Some(cap_min) = max_minutes {
        let cap_secs = u64::from(cap_min) * 60;
        if elapsed_seconds > 0 {
            let rem = cap_secs.saturating_sub(elapsed_seconds);
            parts.push(format!(
                "{}/{} ({} left)",
                format_duration_compact(elapsed_seconds),
                format_duration_compact(cap_secs),
                format_duration_compact(rem)
            ));
        }
    } else if elapsed_seconds >= 60 {
        parts.push(format_duration_compact(elapsed_seconds));
    }
    let eps = if is_active && live.episodes_per_second_tenths > 0 {
        f64::from(live.episodes_per_second_tenths) / 10.0
    } else {
        card.map_or(0.0, |c| c.episodes_per_second)
    };
    if is_active && eps >= 0.5 {
        parts.push(format!("{eps:.0} ep/s"));
    }
    parts.join(" · ")
}

fn format_yielding_line(
    completed: u32,
    live: &LiveQueueTelemetry,
    card: Option<&RunCardSummary>,
) -> String {
    let gen_num = live.scoring_generation.unwrap_or(completed + 1);
    let mut parts = Vec::new();
    match (live.batch_percent, live.eta_seconds) {
        (Some(pct), Some(eta)) => {
            parts.push(format!("Finishing G{gen_num} ({pct}%, ~{eta}s)"));
        }
        (Some(pct), None) => {
            parts.push(format!("Finishing G{gen_num} ({pct}%)"));
        }
        _ => {
            parts.push(format!("Finishing G{gen_num}"));
        }
    }
    parts.push("will pause & resume here later".into());
    if let Some(c) = card
        && c.completed > 0
    {
        parts.push(format!(
            "Best {}/{}",
            c.champion_worse_exits,
            card_scored_cases(c)
        ));
    }
    parts.join(" · ")
}

fn format_queue_telemetry_line(
    completed: u32,
    is_active: bool,
    card: Option<&RunCardSummary>,
    live: &LiveQueueTelemetry,
) -> String {
    let mut parts = Vec::new();
    if let Some(c) = card {
        if c.completed > 0 {
            parts.push(format!(
                "Best {}/{}",
                c.champion_worse_exits,
                card_scored_cases(c)
            ));
            if let Some(champ_gen) = c.champion_generation {
                let stale = completed.saturating_sub(champ_gen);
                if stale == 0 {
                    parts.push(format!("champ G{champ_gen} (new)"));
                } else {
                    parts.push(format!("champ G{champ_gen} ({stale}g ago)"));
                }
            }
        } else {
            parts.push("Awaiting G1".into());
        }
    }
    if is_active {
        if let Some(gen_num) = live.scoring_generation {
            match (live.batch_percent, live.eta_seconds) {
                (Some(pct), Some(eta)) => {
                    parts.push(format!("scoring G{gen_num} ({pct}%, ~{eta}s)"));
                }
                (Some(pct), None) => {
                    parts.push(format!("scoring G{gen_num} ({pct}%)"));
                }
                _ => {
                    parts.push(format!("scoring G{gen_num}"));
                }
            }
        }
        if live.allowed_workers > 0 {
            parts.push(format!("{}w", live.allowed_workers));
        }
    }
    parts.join(" · ")
}

/// Shortens default generated run suffixes (`-g2000-s1`) for compact header
/// rotation chips while preserving custom job labels like `crow-v2`.
pub(super) fn short_chip_label(name: &str) -> String {
    let mut s = name.trim();
    if let Some((head, tail)) = s.rsplit_once("-s")
        && !head.is_empty()
        && !tail.is_empty()
        && tail.bytes().all(|b| b.is_ascii_digit())
    {
        s = head;
    }
    if let Some((head, tail)) = s.rsplit_once("-g")
        && !head.is_empty()
        && !tail.is_empty()
        && tail.bytes().all(|b| b.is_ascii_digit())
    {
        s = head;
    }
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= 14 {
        s.to_string()
    } else {
        let mut out: String = chars[..13].iter().collect();
        out.push('…');
        out
    }
}

pub(super) fn short_label(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    if chars.len() <= 18 {
        name.to_string()
    } else {
        let mut s: String = chars[..17].iter().collect();
        s.push('…');
        s
    }
}

fn cached_card_sparkline(
    cache: &mut HashMap<(String, u32, u32, u32, i32), Image>,
    card: Option<&RunCardSummary>,
    status_tone: i32,
    spark_w: u32,
    spark_h: u32,
    scale: f32,
    always_render: bool,
) -> (Image, bool) {
    let Some(card) = card else {
        return (Image::default(), false);
    };
    if !always_render && card.progress_sparkline.len() < 2 {
        return (Image::default(), false);
    }
    let spark_color = match status_tone {
        0 => COURSE,
        2 | 3 => CHAMP,
        5 => RED,
        _ => MEAN,
    };
    let cache_key = (
        card.name.clone(),
        card.completed,
        spark_w,
        spark_h,
        status_tone,
    );
    let img = cache
        .entry(cache_key)
        .or_insert_with(|| {
            Image::from_rgba8(plot::card_sparkline(
                &card.progress_sparkline,
                spark_color,
                spark_w,
                spark_h,
                scale,
            ))
        })
        .clone();
    (img, true)
}

fn rgb_color([r, g, b]: [u8; 3]) -> Color {
    Color::from_rgb_u8(r, g, b)
}

fn same_path(a: &Path, b: &Path) -> bool {
    let ca = std::fs::canonicalize(a).unwrap_or_else(|_| a.to_path_buf());
    let cb = std::fs::canonicalize(b).unwrap_or_else(|_| b.to_path_buf());
    ca == cb
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_chip_label_strips_generated_suffixes_and_keeps_custom_names() {
        assert_eq!(short_chip_label("spaceling-g2000-s1"), "spaceling");
        assert_eq!(short_chip_label("clock-duck-g4000-s12"), "clock-duck");
        assert_eq!(short_chip_label("crow-v2"), "crow-v2");
        assert_eq!(short_chip_label("tank-v1"), "tank-v1");
        assert_eq!(
            short_chip_label("very-long-custom-experiment"),
            "very-long-cus…"
        );
    }

    #[test]
    fn terminal_details_report_unavailable_checkpoint_even_when_reason_is_set() {
        let missing = format_terminal_details(
            "",
            Some("Reached 6000 generations"),
            Some("run-ship-v6-1798509518"),
            false,
            Some("reports/ship-v6-q36.md"),
        );
        assert_eq!(
            missing,
            "Reached 6000 generations · run-ship-v6-1798509518 (checkpoint unavailable) · reports/ship-v6-q36.md"
        );

        let external = format_terminal_details(
            "",
            Some("Reached 1 generations"),
            Some("external-run"),
            false,
            None,
        );
        assert_eq!(
            external,
            "Reached 1 generations · external-run (checkpoint unavailable)"
        );

        let present = format_terminal_details(
            "",
            Some("Reached 6000 generations"),
            Some("run-ship-v6-1798509518"),
            true,
            Some("reports/ship-v6-q36.md"),
        );
        assert_eq!(present, "Reached 6000 generations · reports/ship-v6-q36.md");
    }

    #[test]
    fn resume_action_and_labels_respect_max_generations_cap() {
        let unfinished = resume_action_for(1_200, 6_000, 2_000);
        assert_eq!(unfinished, Some(ResumeAction::Continue(6_000)));
        assert_eq!(
            resume_labels_for(unfinished.as_ref()),
            ("Resume".to_string(), "Resume".to_string())
        );

        let normal_extend = resume_action_for(25_000, 25_000, 2_000);
        assert_eq!(normal_extend, Some(ResumeAction::Extend(2_000)));
        assert_eq!(
            resume_labels_for(normal_extend.as_ref()),
            ("Extend +2k g".to_string(), "+2k g".to_string())
        );

        let capped_extend =
            resume_action_for(MAX_GENERATIONS - 1_000, MAX_GENERATIONS - 1_000, 2_000);
        assert_eq!(capped_extend, Some(ResumeAction::Extend(1_000)));
        assert_eq!(
            resume_labels_for(capped_extend.as_ref()),
            ("Extend +1k g".to_string(), "+1k g".to_string())
        );

        let at_cap = resume_action_for(MAX_GENERATIONS, MAX_GENERATIONS, 2_000);
        assert_eq!(at_cap, None);
        assert_eq!(
            resume_labels_for(at_cap.as_ref()),
            (String::new(), String::new())
        );
    }
}
