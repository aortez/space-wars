//! Multi-run dashboard state: cached run cards with inline sparklines,
//! off-thread history fetching for up to 4 overlaid race curves, and
//! two-click Run A vs Run B champion playback.

use super::plot::{self, CHAMP, COURSE, MEAN, RACE_COLORS, RED, RaceMetric, RaceSeries};
use crate::{DuckRaceLegendRow, DuckRunCardRow, MainWindow};
use engine_agent::{
    creature_task::CreatureCase,
    remote::{
        RemoteHandle, RemoteRunState, RunCardSummary, RunCatalog, continuous_progress_percent,
    },
    trainer::{GenerationSummary, Trainer},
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

pub(super) struct RunsDashboardState {
    pub open: bool,
    epoch: u64,
    host_label: String,
    pub runs: Vec<RunCardSummary>,
    local_dirs: HashMap<String, PathBuf>,
    local_catalog: RunCatalog,
    last_local_scan: Option<Instant>,
    pub race_selected: Vec<String>,
    pub race_metric: RaceMetric,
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
    pub error: String,
    dirty_cards: bool,
    dirty_chart: bool,
    dirty_header: bool,
}

impl RunsDashboardState {
    pub fn new(race_plot_size: Rc<Cell<(f32, f32)>>) -> Self {
        let (history_tx, history_rx) = mpsc::channel();
        Self {
            open: false,
            epoch: 1,
            host_label: String::new(),
            runs: Vec::new(),
            local_dirs: HashMap::new(),
            local_catalog: RunCatalog::new(),
            last_local_scan: None,
            race_selected: Vec::new(),
            race_metric: RaceMetric::Progress,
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
            error: String::new(),
            dirty_cards: true,
            dirty_chart: true,
            dirty_header: true,
        }
    }

    pub fn reset_for_host(&mut self, host_label: String) {
        self.epoch = self.epoch.wrapping_add(1);
        self.open = false;
        self.host_label = host_label;
        self.runs.clear();
        self.local_dirs.clear();
        self.last_local_scan = None;
        self.race_selected.clear();
        self.histories.clear();
        self.in_flight_histories.clear();
        self.compare_a = None;
        self.compare_loading = None;
        self.compare_rx = None;
        self.sparkline_cache.clear();
        self.error.clear();
        self.dirty_cards = true;
        self.dirty_chart = true;
        self.dirty_header = true;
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
        self.dirty_cards = true;
        self.dirty_chart = true;
        self.dirty_header = true;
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
            self.dirty_cards = true;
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
        self.runs.get(index).map(|r| r.name.as_str())
    }

    pub fn set_open(&mut self, open: bool) {
        self.open = open;
        self.error.clear();
        if open && self.race_selected.is_empty() && !self.runs.is_empty() {
            self.auto_fill_race();
        }
        self.dirty_cards = true;
        self.dirty_chart = true;
        self.dirty_header = true;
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
        self.dirty_cards = true;
        self.dirty_chart = true;
    }

    pub fn toggle_race_at(&mut self, index: usize) {
        let Some(name) = self.runs.get(index).map(|r| r.name.clone()) else {
            return;
        };
        if let Some(pos) = self.race_selected.iter().position(|n| n == &name) {
            self.race_selected.remove(pos);
        } else {
            if self.race_selected.len() >= MAX_RACE_RUNS {
                self.race_selected.remove(0);
            }
            self.race_selected.push(name);
        }
        self.dirty_cards = true;
        self.dirty_chart = true;
    }

    pub fn clear_compare(&mut self) {
        self.compare_a = None;
        self.compare_loading = None;
        self.compare_rx = None;
        self.dirty_cards = true;
        self.dirty_header = true;
    }

    /// Handles clicking the `Cmp` / `A ✓` / `Vs A` button on card `index`.
    /// First click picks Run A; second click on another run starts loading both
    /// champions off-thread for side-by-side playback.
    pub fn pick_compare_at(&mut self, index: usize, backend: DashboardBackend) {
        let Some(card) = self.runs.get(index) else {
            return;
        };
        if card.completed == 0 {
            self.error = format!("'{}' has no completed champion yet", card.name);
            self.dirty_header = true;
            return;
        }
        let chosen = card.name.clone();
        self.error.clear();
        if self.compare_a.as_deref() == Some(chosen.as_str()) {
            self.compare_a = None;
            self.dirty_cards = true;
            self.dirty_header = true;
            return;
        }
        let Some(a_name) = self.compare_a.take() else {
            self.compare_a = Some(chosen);
            self.dirty_cards = true;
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
        self.dirty_cards = true;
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
                    self.dirty_cards = true;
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
                    self.dirty_cards = true;
                    self.dirty_header = true;
                }
            }
        }

        if self.open {
            self.kick_missing_histories(backend);
            let scale = w.window().scale_factor().max(1.0);
            let cur_px = self.resolved_plot_px(w, scale);
            if cur_px != self.last_plot_px {
                self.dirty_chart = true;
            }
            if self.dirty_cards || self.dirty_chart || self.dirty_header {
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
                "No Clock duck runs found".into()
            } else if live_count > 0 {
                format!(
                    "{} runs · {} LIVE · Open to watch, Race to overlay curves, Cmp to race champions",
                    self.runs.len(),
                    live_count
                )
            } else {
                format!(
                    "{} saved runs · Open to watch, Race to overlay curves, Cmp to race champions",
                    self.runs.len()
                )
            };
            w.set_duck_runs_summary(summary.into());
            w.set_duck_runs_race_metric(self.race_metric.label().into());
            self.dirty_header = false;
        }

        if self.dirty_cards {
            let spark_w = (84.0 * scale).round().max(16.0) as u32;
            let spark_h = (22.0 * scale).round().max(8.0) as u32;
            let mut rows = Vec::with_capacity(self.runs.len());
            for card in &self.runs {
                let (status_label, status_tone) = card_status(card);
                let spark_color = match status_tone {
                    0 => COURSE,
                    2 => CHAMP,
                    4 => RED,
                    _ => MEAN,
                };
                let cache_key = (
                    card.name.clone(),
                    card.completed,
                    spark_w,
                    spark_h,
                    status_tone,
                );
                let sparkline = self
                    .sparkline_cache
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
                let race_slot = self
                    .race_selected
                    .iter()
                    .position(|n| n == &card.name)
                    .map_or(-1, |i| i as i32);
                let race_color = if race_slot >= 0 {
                    rgb_color(RACE_COLORS[(race_slot as usize) % RACE_COLORS.len()])
                } else {
                    Color::from_rgb_u8(0x22, 0x35, 0x47)
                };
                let compare_role = match self.compare_a.as_deref() {
                    Some(a) if a == card.name => 1,
                    Some(_) => 2,
                    None => 0,
                };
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
                rows.push(DuckRunCardRow {
                    name: card.name.as_str().into(),
                    status_label: status_label.into(),
                    status_tone,
                    managed: card.is_managed,
                    progress_frac,
                    progress_label: progress_label.into(),
                    config_tags: format_config_tags(card).into(),
                    stats_line: format_stats_line(card).into(),
                    sparkline,
                    is_selected: card.selected,
                    race_slot,
                    race_color,
                    compare_role,
                    can_compare: card.completed > 0 && self.compare_loading.is_none(),
                });
            }
            w.set_duck_runs_cards(ModelRc::new(VecModel::from(rows)));
            self.dirty_cards = false;
        }

        if self.dirty_chart {
            self.publish_race_chart(w, scale);
            self.dirty_chart = false;
        }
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
    if case.task() == CreatureTask::NesSmb
        && let (Some(id_a), Some(id_b)) = (a_rom_id.as_deref(), b_rom_id.as_deref())
        && id_a != id_b
    {
        return Err(format!(
            "Cannot compare SMB runs trained on different ROM revisions ({id_a} vs {id_b})"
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
    match metric {
        RaceMetric::Progress => Some(f64::from(continuous_progress_percent(g))),
        RaceMetric::ChampExits => {
            let cases = g.config.cases_per_generation.max(1) as f64;
            Some((f64::from(g.champion.fitness.worse.exits) / cases * 100.0).clamp(0.0, 100.0))
        }
        RaceMetric::PopExits => {
            let cases = g.config.cases_per_generation.max(1) as f64;
            Some((g.mean_terms[0] / cases * 100.0).clamp(0.0, 100.0))
        }
        RaceMetric::Falls => g.behavior.map(|b| f64::from(b.fall_fraction) * 100.0),
        RaceMetric::Run => g.behavior.map(|b| f64::from(b.run_fraction) * 100.0),
    }
}

fn card_status(card: &RunCardSummary) -> (&'static str, i32) {
    if card.is_live {
        return ("LIVE", 0);
    }
    match card.state {
        RemoteRunState::Running => ("LIVE", 0),
        RemoteRunState::Paused | RemoteRunState::Pausing => ("PAUSED", 1),
        RemoteRunState::Completed => ("DONE", 2),
        RemoteRunState::Failed => ("FAILED", 4),
        RemoteRunState::Stopped | RemoteRunState::Stopping | RemoteRunState::Idle => ("SAVED", 3),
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

fn format_stats_line(card: &RunCardSummary) -> String {
    if card.completed == 0 {
        return "Awaiting G1".into();
    }
    let mut parts = vec![format!(
        "Champ {}/{}",
        card.champion_worse_exits, card.cases_per_generation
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

fn rgb_color([r, g, b]: [u8; 3]) -> Color {
    Color::from_rgb_u8(r, g, b)
}

fn same_path(a: &Path, b: &Path) -> bool {
    let ca = std::fs::canonicalize(a).unwrap_or_else(|_| a.to_path_buf());
    let cb = std::fs::canonicalize(b).unwrap_or_else(|_| b.to_path_buf());
    ca == cb
}
