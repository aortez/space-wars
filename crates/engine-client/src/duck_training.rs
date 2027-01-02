//! The native Training view observes one headless Clock job (local or remote) and replays its scored controls.
mod backend;
mod best_showcase;
mod decision;
mod insights;
mod inspector;
mod navigation;
mod owner;
mod playback;
mod plot;
mod remote_session;
mod remotes;
mod runs_dashboard;

use crate::{
    DuckActiveChipRow, DuckLegendItem, DuckMixMarker, DuckScoreTerm, MainWindow, TrainingPoint,
};
use backend::RunSource;
use best_showcase::{BestShowcaseCache, BestSource};
use engine_agent::{
    creature_task::{self, CreatureCase},
    duck_recipe::{Fitness, PATTERNS},
    remote::{QueueSnapshot, RemoteEvent, RemoteRunState, RunCardSummary, RunSeedSource},
    trainer::{
        Champion, CurriculumThresholds, EditOutcome, GenerationBehavior, GenerationSummary,
        LatestVisit, MAX_GENERATIONS, Mutation, MutationArm, Phase, Replay, RunSeedMode, Trainer,
        TrainerConfig,
    },
    training_workers::{SystemMetrics, WorkerConfig, WorkerControl, WorkerSnapshot},
};
use engine_common::{
    ClockDuckCoursePattern as Pattern, CoursePattern, CreatureTask, NesBubbleBobbleCoursePattern,
    NesContraCoursePattern, NesFallingCoursePattern, NesLifeForceCoursePattern,
    NesSmb2CoursePattern, NesSmb3CoursePattern, NesSmbCoursePattern, NesSmbGymCoursePattern,
    SpacelingCoursePattern, SpacewarsShipCoursePattern,
};
pub(crate) use navigation::{handle_action, inventory, selected_id};
use owner::{Command, Event};
use playback::Playback;
use remote_session::{RemoteSession, field_to_edit_patch, map_remote_state};
use remotes::RemoteRegistry;
use runs_dashboard::{
    DashboardBackend, LiveQueueTelemetry, LoadedRunPair, RunsDashboardState, short_label,
};
use slint::{ModelRc, VecModel};
use spacewars_ai::c3::{C3Genome, C3Lesion};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub(super) const RECIPE: i32 = 0;
pub(super) const RECIPE_SPACELING: i32 = 1;
pub(super) const RECIPE_CLOCK_CROW: i32 = 2;
pub(super) const RECIPE_CLOCK_TANK: i32 = 3;
pub(super) const RECIPE_SPACEWARS_SHIP: i32 = 4;
pub(super) const RECIPE_NES_FALLING: i32 = 5;
pub(super) const RECIPE_NES_SMB: i32 = 6;
pub(super) const RECIPE_NES_SMB_GYM: i32 = 7;
pub(super) const RECIPE_NES_CONTRA: i32 = 8;
pub(super) const RECIPE_NES_SMB2: i32 = 9;
pub(super) const RECIPE_NES_BUBBLE_BOBBLE: i32 = 10;
pub(super) const RECIPE_NES_SMB3: i32 = 11;
pub(super) const RECIPE_NES_LIFE_FORCE: i32 = 12;
pub(super) const RECIPE_COUNT: i32 = 13;

pub(super) const fn task_for_recipe(recipe: i32) -> CreatureTask {
    match recipe {
        RECIPE_SPACELING => CreatureTask::Spaceling,
        RECIPE_CLOCK_CROW => CreatureTask::ClockCrow,
        RECIPE_CLOCK_TANK => CreatureTask::ClockTank,
        RECIPE_SPACEWARS_SHIP => CreatureTask::SpacewarsShip,
        RECIPE_NES_FALLING => CreatureTask::NesFalling,
        RECIPE_NES_SMB => CreatureTask::NesSmb,
        RECIPE_NES_SMB_GYM => CreatureTask::NesSmbGym,
        RECIPE_NES_CONTRA => CreatureTask::NesContra,
        RECIPE_NES_SMB2 => CreatureTask::NesSmb2,
        RECIPE_NES_BUBBLE_BOBBLE => CreatureTask::NesBubbleBobble,
        RECIPE_NES_SMB3 => CreatureTask::NesSmb3,
        RECIPE_NES_LIFE_FORCE => CreatureTask::NesLifeForce,
        _ => CreatureTask::ClockDuck,
    }
}

const TERM_COUNT: i32 = 6;
const FIELDS: [&str; 7] = [
    "population",
    "perturbations",
    "sigma",
    "tournament",
    "mix",
    "workers",
    "generations",
];
const STEER_GENERATION_PRESETS: &[u32] = &[
    100,
    250,
    500,
    1_000,
    2_500,
    5_000,
    7_500,
    10_000,
    15_000,
    25_000,
    50_000,
    MAX_GENERATIONS,
];
const STOP_CONFIRM_WINDOW: Duration = Duration::from_secs(3);
const SYSTEM_HISTORY_LEN: usize = 45;
const SYSTEM_SAMPLE_PERIOD: Duration = Duration::from_secs(2);

pub(super) struct Job {
    pub client: Client,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Job {
    fn drop(&mut self) {
        let _ = self.client.sender.send(Command::Shutdown);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[derive(Clone)]
pub(super) struct Client {
    sender: Sender<Command>,
    view: Rc<RefCell<View>>,
    /// The plot's logical size. A resize can arrive while the view is busy.
    plot_size: Rc<Cell<(f32, f32)>>,
    race_plot_size: Rc<Cell<(f32, f32)>>,
    #[cfg(test)]
    cases_per_generation: Option<usize>,
}

pub(super) fn install(root: PathBuf, restore: bool, browse_lan: bool) -> std::io::Result<Job> {
    let (sender, commands) = mpsc::channel();
    let (events, receiver) = mpsc::channel();
    let owner_root = root.join("duck-clock");
    let local_root = owner_root.clone();
    let thread = thread::Builder::new()
        .name("clock-training".into())
        .stack_size(16 * 1024 * 1024)
        .spawn(move || owner::serve(owner_root, commands, events, restore))?;
    let plot_size = Rc::new(Cell::new((0., 0.)));
    let race_plot_size = Rc::new(Cell::new((0., 0.)));
    let client = Client {
        sender,
        view: Rc::new(RefCell::new(View::new(
            receiver,
            plot_size.clone(),
            race_plot_size.clone(),
            local_root,
            RemoteRegistry::load(&root, browse_lan),
        ))),
        plot_size,
        race_plot_size,
        #[cfg(test)]
        cases_per_generation: None,
    };
    Ok(Job {
        client,
        thread: Some(thread),
    })
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    Connecting,
    Reconnecting,
    RemoteIdle,
    Starting,
    Running,
    Pausing,
    Paused,
    Stopping,
    Stopped,
    Completed,
    Watching,
    Failed,
}

impl State {
    fn code(self) -> &'static str {
        match self {
            Self::Connecting => "connecting",
            Self::Reconnecting => "reconnecting",
            Self::RemoteIdle => "idle",
            Self::Starting => "starting",
            Self::Running => "running",
            Self::Pausing => "pause_requested",
            Self::Paused => "paused",
            Self::Stopping => "stop_requested",
            Self::Stopped => "stopped",
            Self::Completed => "completed",
            Self::Watching => "watching",
            Self::Failed => "failed",
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Connecting => "Connecting…",
            Self::Reconnecting => "Reconnecting…",
            Self::RemoteIdle => "Remote idle",
            Self::Starting => "Starting",
            Self::Running => "Running",
            Self::Pausing => "Pausing after this generation",
            Self::Paused => "Paused",
            Self::Stopping => "Saving after this generation",
            Self::Stopped => "Saved and stopped",
            Self::Completed => "Completed",
            Self::Watching => "Saved replay",
            Self::Failed => "Training needs attention",
        }
    }
}

struct Trend {
    task: CreatureTask,
    generation: u32,
    best: [f64; 6],
    mean: [f64; 6],
    spread: [f64; 6],
    cases: usize,
    mix: Vec<CoursePattern>,
    tier: Option<u8>,
    graduated_to: Option<u8>,
    auto_curriculum: bool,
    champion: Fitness,
    /// A robust check made the generation's leader champion.
    promoted: bool,
    behavior: Option<GenerationBehavior>,
    /// Share of [`MutationArm::ALL`] (`[Micro, Fine, Base, Explore, Layer, Head, Unit, Nes]`) from
    /// `mutation_stats` when available.
    mutation_arms: Option<[f32; MutationArm::ALL.len()]>,
    migrated: bool,
    champion_pinned: bool,
}

impl Trend {
    fn new(r: &GenerationSummary) -> Self {
        let mutation_arms = r.mutation_stats.as_ref().and_then(|ms| {
            if ms.arms.is_empty() {
                return None;
            }
            let mut shares = [0.0_f32; MutationArm::ALL.len()];
            for a in &ms.arms {
                if let Some(slot) = shares.get_mut(a.arm.index()) {
                    *slot = a.share;
                }
            }
            if ms.arms.len() == 1 && ms.arms[0].arm == MutationArm::Base {
                shares = [0.0; MutationArm::ALL.len()];
                shares[MutationArm::Base.index()] = ms.arms[0].share;
            }
            Some(shares)
        });
        Self {
            task: r.config.task,
            generation: r.generation,
            best: r.best_terms,
            mean: r.mean_terms,
            spread: r.spread_terms,
            cases: r.config.cases_per_generation,
            mix: r.config.case_mix.clone(),
            tier: r.curriculum_tier,
            graduated_to: r.curriculum_graduation.as_ref().map(|g| g.to_tier),
            auto_curriculum: r.config.auto_curriculum,
            champion: r.champion.fitness,
            promoted: r.robust.as_ref().is_some_and(|check| check.promoted),
            behavior: r.behavior,
            mutation_arms,
            migrated: r.mutation_stats.as_ref().is_some_and(|ms| ms.migrated),
            champion_pinned: r
                .mutation_stats
                .as_ref()
                .is_some_and(|ms| ms.champion_pinned),
        }
    }
}

enum CompareMode {
    BothDoors {
        champion: Arc<Replay>,
        return_mode: i32,
        original: [Option<Playback>; 2],
    },
    VsScripted {
        label: String,
        generation: u32,
        genome: Arc<C3Genome>,
        case: CreatureCase,
        return_mode: i32,
        original: [Option<Playback>; 2],
    },
    Archive {
        entries: Vec<Champion>,
        index: usize,
        current_gen: u32,
        current_champ: Arc<C3Genome>,
        case: CreatureCase,
        return_mode: i32,
        original: [Option<Playback>; 2],
    },
    ArchetypePair {
        left_heading: String,
        left_label: String,
        left_gen: u32,
        left_genome: Arc<C3Genome>,
        right_heading: String,
        right_label: String,
        right_gen: u32,
        right_genome: Arc<C3Genome>,
        case: CreatureCase,
        rom_identity: Option<String>,
        return_mode: i32,
        original: [Option<Playback>; 2],
    },
}

impl CompareMode {
    fn into_restore(self) -> (i32, [Option<Playback>; 2]) {
        match self {
            Self::BothDoors {
                return_mode,
                original,
                ..
            }
            | Self::VsScripted {
                return_mode,
                original,
                ..
            }
            | Self::Archive {
                return_mode,
                original,
                ..
            }
            | Self::ArchetypePair {
                return_mode,
                original,
                ..
            } => (return_mode, original),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum SeedChoice {
    Fresh,
    LocalRun {
        dir: PathBuf,
        label: String,
        mode: RunSeedMode,
    },
    RemoteRun {
        run_name: String,
        label: String,
        mode: RunSeedMode,
    },
}

impl SeedChoice {
    fn format_label(&self, population: i32) -> String {
        match self {
            Self::Fresh => format!("{population} random C3 genomes"),
            Self::LocalRun { label, mode, .. } | Self::RemoteRun { label, mode, .. } => {
                match mode {
                    RunSeedMode::Population => format!("{label} · population ({population})"),
                    RunSeedMode::Champion => {
                        let extra = (population - 1).max(0);
                        format!("{label} · champion + {extra} random")
                    }
                }
            }
        }
    }
}

struct View {
    events: Receiver<Event>,
    local_root: PathBuf,
    remotes: RemoteRegistry,
    remote: Option<RemoteSession>,
    seed_choice: SeedChoice,
    runs_dash: RunsDashboardState,
    selected: bool,
    id: String,
    source: Option<RunSource>,
    state: State,
    config: TrainerConfig,
    /// Configuration of the last completed generation, which owns `best_terms`,
    /// `last_mutation`, and `last_phase` until the next generation finishes.
    scored_config: Option<TrainerConfig>,
    pending: Option<(TrainerConfig, u32)>,
    /// Live worker target applied to the pool until `effective_generation`
    /// starts (`u32::MAX` for a live-only adjustment on the final generation).
    live_workers_override: Option<(WorkerConfig, u32)>,
    generation: u32,
    completed: u32,
    history: Vec<Trend>,
    best_terms: Option<[f64; 6]>,
    rate: f64,
    latest: [Option<Arc<Replay>>; 2],
    live_visits: Option<LatestVisit>,
    playing: [Option<Playback>; 2],
    /// Cached external NES ROM resolution result keyed by `(task, local_saved_path, rom_identity)`
    /// so the 60 Hz replay timer does not repeatedly scan disk on missing/mismatched ROMs.
    smb_rom_cache: Option<(
        (CreatureTask, Option<PathBuf>, Option<String>),
        Result<Arc<engine_nes::CartridgeImage>, String>,
    )>,
    pinned: [Option<Arc<Replay>>; 2],
    pinned_live_best: Option<(playback::PlaybackTarget, bool)>,
    compare: Option<CompareMode>,
    paired_nav: Option<inspector::PairedNav>,
    inspect_active: Arc<AtomicBool>,
    brain_lesion: C3Lesion,
    brain_save_notice: Option<String>,
    polar_log_scale: bool,
    shown_drivers_key: Option<(u64, C3Lesion, usize)>,
    best_lens: inspector::BestLens,
    best_source: BestSource,
    best_showcase: BestShowcaseCache,
    best_rotation_idx: usize,
    split_view: bool,
    user_set_view_layout: bool,
    last_active_chips: Vec<DuckActiveChipRow>,
    random_course: Option<CreatureCase>,
    random_seq: u64,
    random_salt: u64,
    pending_challenge_adopt: bool,
    last_follow: bool,
    challenge: inspector::ChallengeState,
    insights: insights::InsightsState,
    fraction: f64,
    pending_step: bool,
    resume_speed: i32,
    follow_after_inspection: bool,
    workers: Option<WorkerControl>,
    last_progress: String,
    last_phase: Option<Phase>,
    last_champion_gen: Option<u32>,
    last_elapsed_seconds: f64,
    last_mutation: Option<Mutation>,
    last_curriculum_tier: Option<u8>,
    /// `(tier, cases_per_generation, fitness)` for the champion's valid
    /// tier baseline (including automatic graduation re-baselining).
    champ_tier_baseline: Option<(u8, usize, Fitness)>,
    last_behavior: Option<GenerationBehavior>,
    chart_view: plot::ChartView,
    behavior_group: plot::BehaviorGroup,
    chart_scope: plot::ChartScope,
    stop_armed_until: Option<Instant>,
    system_history: VecDeque<(Option<f32>, f32)>,
    last_system_sample: Option<Instant>,
    last_system_key: String,
    last_sparkline_key: (u32, u32, Option<u8>),
    previous: Instant,
    error: String,
    plot_size: Rc<Cell<(f32, f32)>>,
}

impl Client {
    /// Redraws the plot at its new size, or on the view's next update.
    pub(super) fn resize_plot(&self, w: &MainWindow, width: f32, height: f32) {
        self.plot_size.set((width, height));
        if let Ok(view) = self.view.try_borrow() {
            view.chart(w);
        }
    }

    pub(super) fn resize_runs_plot(&self, w: &MainWindow, width: f32, height: f32) {
        self.race_plot_size.set((width, height));
        if let Ok(mut view) = self.view.try_borrow_mut() {
            view.runs_dash.resize_race_plot(w, width, height);
        }
    }

    pub(super) fn runs_open_index(&self, w: &MainWindow, index: i32) -> Result<(), String> {
        if index < 0 {
            return Ok(());
        }
        let mut view = self.view.borrow_mut();
        view.open_run_at(w, index as usize)?;
        view.publish(w);
        Ok(())
    }

    pub(super) fn runs_toggle_race(&self, w: &MainWindow, index: i32) {
        if index < 0 {
            return;
        }
        let mut view = self.view.borrow_mut();
        view.runs_dash.toggle_race_at(index as usize);
        let backend = view.dashboard_backend();
        let _ = view.runs_dash.poll(w, backend);
    }

    pub(super) fn runs_pick_compare(&self, w: &MainWindow, index: i32) {
        if index < 0 {
            return;
        }
        let mut view = self.view.borrow_mut();
        let backend = view.dashboard_backend();
        view.runs_dash.pick_compare_at(index as usize, backend);
        view.runs_dash.publish(w);
    }

    pub(super) fn runs_pin_best(&self, w: &MainWindow, index: i32) {
        if index < 0 {
            return;
        }
        let mut view = self.view.borrow_mut();
        let Some(run_name) = view
            .runs_dash
            .run_name_at(index as usize)
            .map(str::to_owned)
        else {
            return;
        };
        view.pin_run_to_best(w, run_name);
    }

    pub(super) fn select_active_chip(&self, w: &MainWindow, index: i32) -> Result<(), String> {
        if index < 0 {
            return Ok(());
        }
        let mut view = self.view.borrow_mut();
        let Some(chip) = view.last_active_chips.get(index as usize).cloned() else {
            return Ok(());
        };
        if chip.can_select && !chip.run_name.is_empty() {
            let run_name = chip.run_name.to_string();
            if let Some(remote) = &view.remote {
                remote.handle.select_run(run_name)?;
                view.error.clear();
                view.close_runs_dash(w);
                w.set_duck_steering(false);
                if view.insights.open {
                    view.insights.open = false;
                    view.insights.publish(w);
                }
                view.resume_playback(w);
                view.play(w);
            }
        } else {
            // Unstarted active-window job: open the Training Manager directly
            // so the user can inspect, reorder, or switch to it immediately.
            view.close_inspector(w);
            w.set_duck_steering(false);
            if view.insights.open {
                view.insights.open = false;
                view.insights.publish(w);
            }
            w.set_duck_hover_tip("".into());
            view.runs_dash.set_open(true);
            let backend = view.dashboard_backend();
            let _ = view.runs_dash.poll(w, backend);
            w.set_training_focus(43);
            navigation::sync_focus_tip(w);
        }
        Ok(())
    }

    pub(super) fn queue_resume_row(&self, w: &MainWindow, index: i32) -> Result<(), String> {
        if index < 0 {
            return Ok(());
        }
        let mut view = self.view.borrow_mut();
        let Some((label, spec, stop, auto_analyze)) =
            view.runs_dash.build_resume_job_at(index as usize)
        else {
            return Ok(());
        };
        let Some(handle) = view.remote.as_ref().map(|r| r.handle.clone()) else {
            return Err("Connect to a managed remote trainer to queue jobs".into());
        };
        view.runs_dash.clear_end_live_arm();
        let snap = handle.queue_enqueue(label, spec, stop, auto_analyze)?;
        view.runs_dash.set_remote_queue(snap);
        view.runs_dash.publish(w);
        Ok(())
    }

    pub(super) fn queue_move_row(
        &self,
        w: &MainWindow,
        index: i32,
        delta: i32,
    ) -> Result<(), String> {
        if index < 0 {
            return Ok(());
        }
        let mut view = self.view.borrow_mut();
        let Some(id) = view.runs_dash.queue_item_id_at(index as usize) else {
            return Ok(());
        };
        let Some(handle) = view.remote.as_ref().map(|r| r.handle.clone()) else {
            return Err("Not connected to remote trainer".into());
        };
        view.runs_dash.clear_end_live_arm();
        let snap = handle.queue_move(id, delta)?;
        view.runs_dash.set_remote_queue(snap);
        view.runs_dash.publish(w);
        Ok(())
    }

    pub(super) fn queue_remove_row(&self, w: &MainWindow, index: i32) -> Result<(), String> {
        if index < 0 {
            return Ok(());
        }
        let mut view = self.view.borrow_mut();
        let Some(id) = view.runs_dash.queue_item_id_at(index as usize) else {
            return Ok(());
        };
        let is_active = view.runs_dash.queue.running_id() == Some(id);
        let Some(handle) = view.remote.as_ref().map(|r| r.handle.clone()) else {
            return Err("Not connected to remote trainer".into());
        };
        if is_active {
            if !view.runs_dash.arm_or_confirm_end_live() {
                view.runs_dash.publish(w);
                return Ok(());
            }
            let snap = handle.queue_skip_active()?;
            view.runs_dash.set_remote_queue(snap);
            view.runs_dash.publish(w);
            return Ok(());
        }
        view.runs_dash.clear_end_live_arm();
        let snap = handle.queue_remove(id)?;
        view.runs_dash.set_remote_queue(snap);
        view.runs_dash.publish(w);
        Ok(())
    }

    pub(super) fn queue_toggle_pause_row(&self, w: &MainWindow, index: i32) -> Result<(), String> {
        if index < 0 {
            return Ok(());
        }
        let mut view = self.view.borrow_mut();
        let Some(id) = view.runs_dash.queue_item_id_at(index as usize) else {
            return Ok(());
        };
        let currently_paused = view
            .runs_dash
            .queue
            .item(id)
            .is_some_and(|item| item.paused);
        let Some(handle) = view.remote.as_ref().map(|r| r.handle.clone()) else {
            return Err("Not connected to remote trainer".into());
        };
        view.runs_dash.clear_end_live_arm();
        let snap = handle.queue_set_job_paused(id, !currently_paused)?;
        view.runs_dash.set_remote_queue(snap);
        view.runs_dash.publish(w);
        Ok(())
    }

    pub(super) fn close_runs_dash(&self, w: &MainWindow) {
        self.view.borrow_mut().close_runs_dash(w);
    }

    pub(super) fn scrub(&self, w: &MainWindow, fraction: f32) {
        if let Ok(mut view) = self.view.try_borrow_mut() {
            view.scrub(w, fraction);
        }
    }

    pub(super) fn watch_insight(&self, w: &MainWindow, index: i32) -> Result<(), String> {
        let mut view = self.view.borrow_mut();
        let target = view
            .insights
            .watch_target(index)
            .ok_or("Selected archetype is unavailable")?;
        view.watch_insight_target(w, target)
    }

    pub(super) fn watch(
        &self,
        w: &MainWindow,
        directory: PathBuf,
        record: engine_agent::trainer::Generation,
        history: Vec<GenerationSummary>,
    ) {
        let mut view = self.view.borrow_mut();
        view.remote = None;
        view.reset(w, record.config.clone());
        view.source = Some(RunSource::Local(directory));
        view.set_history(history);
        view.event(w, Event::Finished(Box::new(record)));
        view.state = State::Watching;
        w.set_training_preview_mode(2);
        w.set_training_visible(true);
        w.set_training_setup(false);
        w.set_training_focus(5);
        view.publish(w);
    }

    pub(super) fn attach_remote(
        &self,
        w: &MainWindow,
        raw_addr: &str,
        read_only: bool,
    ) -> Result<(), String> {
        let mut view = self.view.borrow_mut();
        let saved = view.remotes.remember("", raw_addr)?;
        let session = RemoteSession::connect(saved.address.clone(), saved.name.clone(), read_only);
        let handle = session.handle.clone();
        view.reset(w, TrainerConfig::curriculum_2d());
        view.runs_dash.reset_for_host(saved.name.clone());
        view.best_showcase.clear();
        view.best_source = BestSource::FollowSelected;
        view.best_rotation_idx = 0;
        view.split_view = false;
        view.user_set_view_layout = false;
        view.last_active_chips.clear();
        w.set_duck_split_view(false);
        w.set_duck_active_chips(ModelRc::default());
        view.runs_dash.publish_counts(w);
        view.source = Some(RunSource::Remote(handle));
        view.remote = Some(session);
        view.state = State::Connecting;
        w.set_training_visible(true);
        w.set_training_setup(false);
        w.set_training_recipe(RECIPE);
        w.set_training_focus(4);
        view.publish(w);
        Ok(())
    }

    pub(super) fn detach_to_local(&self, w: &MainWindow) {
        let mut view = self.view.borrow_mut();
        if view.remote.take().is_none() {
            return;
        }
        view.selected = false;
        view.source = None;
        view.runs_dash.reset_for_host("Local".into());
        view.best_showcase.clear();
        view.best_source = BestSource::FollowSelected;
        view.best_rotation_idx = 0;
        view.split_view = false;
        view.user_set_view_layout = false;
        view.last_active_chips.clear();
        w.set_duck_split_view(false);
        w.set_duck_active_chips(ModelRc::default());
        view.runs_dash.publish_counts(w);
        view.stop_armed_until = None;
        w.set_duck_stop_armed(false);
        w.set_duck_job(false);
        w.set_duck_remote_active(false);
        w.set_duck_remote_host("".into());
        w.set_duck_remote_read_only(false);
        w.set_duck_remote_server_locked(false);
        w.set_training_setup(true);
        crate::training_controls::publish_idle(w, WorkerConfig::default());
        view.sync_host_ui(w);
        let _ = self.sender.send(Command::Reopen);
    }

    pub(super) fn cycle_host(&self, w: &MainWindow, direction: i32) -> Result<(), String> {
        let (targets, current_addr, read_only) = {
            let view = self.view.borrow();
            let targets = view.remotes.targets();
            let current = view.remote.as_ref().map(|r| r.address.clone());
            let ro = view.remote.as_ref().is_some_and(|r| r.requested_read_only);
            (targets, current, ro)
        };
        if targets.len() <= 1 {
            return Ok(());
        }
        let idx = current_addr
            .as_deref()
            .and_then(|addr| {
                targets
                    .iter()
                    .position(|t| t.address.as_deref() == Some(addr))
            })
            .unwrap_or(0) as i32;
        let next = &targets[(idx + direction).rem_euclid(targets.len() as i32) as usize];
        match &next.address {
            None => {
                self.detach_to_local(w);
                Ok(())
            }
            Some(addr) => self.attach_remote(w, addr, read_only),
        }
    }

    pub(super) fn is_remote(&self) -> bool {
        self.view.borrow().remote.is_some()
    }

    pub(super) fn sync_host_picker(&self, w: &MainWindow) {
        self.view.borrow_mut().sync_host_ui(w);
    }

    pub(super) fn poll(&self, w: &MainWindow) -> bool {
        let mut view = self.view.borrow_mut();
        let mut changed = false;
        if view.remote.is_some() {
            // Drain local owner events without overwriting the remote view.
            while view.events.try_recv().is_ok() {}
            let mut remote_events = Vec::new();
            if let Some(remote) = &view.remote {
                while let Ok(ev) = remote.client.events().try_recv() {
                    remote_events.push(ev);
                }
            }
            for ev in remote_events {
                view.handle_remote_event(w, ev);
                changed = true;
            }
        } else {
            while let Ok(event) = view.events.try_recv() {
                view.event(w, event);
                changed = true;
            }
        }
        if changed && view.selected {
            view.publish(w);
        }
        view.sync_host_ui(w);
        if view.selected {
            if (!w.get_training_visible()
                || view
                    .stop_armed_until
                    .is_some_and(|until| Instant::now() >= until))
                && view.stop_armed_until.take().is_some()
            {
                w.set_duck_stop_armed(false);
            }
            if let Some(replay) = view.live_visits.as_ref().and_then(LatestVisit::take) {
                view.latest[0] = Some(replay);
            }
            if view.insights.poll() {
                view.insights.publish(w);
            }
            if view.remote.is_none() {
                let active_dir = view
                    .source
                    .as_ref()
                    .and_then(RunSource::local_dir)
                    .map(PathBuf::from);
                let local_state = local_state_to_remote(view.state);
                let root = view.local_root.clone();
                view.runs_dash.scan_local_if_due(
                    &root,
                    active_dir.as_deref(),
                    Some(local_state),
                    false,
                );
            }
            if view.runs_dash.open && view.runs_dash.queue_available {
                let telemetry = view.live_queue_telemetry();
                view.runs_dash.set_live_telemetry(telemetry);
            }
            let dash_backend = view.dashboard_backend();
            if let Some(pair) = view.runs_dash.poll(w, dash_backend) {
                view.launch_run_pair_compare(w, pair);
            }
            if view.best_showcase.poll() {
                view.sync_compare_properties(w);
            }
            let _ = view.poll_challenge_case();
            view.worker_status(w);
            view.play(w);
        }
        view.selected
    }

    /// Advances visible training replays at display cadence (~60 Hz) without
    /// duplicating the 100 ms event, dashboard, and worker polling work.
    pub(super) fn tick_replay(&self, w: &MainWindow) {
        let mut view = self.view.borrow_mut();
        if !view.selected
            || !w.get_training_visible()
            || w.get_training_setup()
            || w.get_duck_steering()
            || view.insights.open
            || w.get_duck_runs_open()
        {
            return;
        }
        view.play(w);
    }

    #[cfg(test)]
    pub(super) fn set_cases_per_generation(&mut self, cases: usize) {
        self.cases_per_generation = Some(cases);
    }

    pub(super) fn cycle_seed(&self, w: &MainWindow, direction: i32) {
        let mut view = self.view.borrow_mut();
        let target_task = task_for_recipe(w.get_training_recipe());
        let choices = view.seed_choices(target_task);
        let idx = choices
            .iter()
            .position(|c| c == &view.seed_choice)
            .unwrap_or(0) as i32;
        let next = (idx + direction).rem_euclid(choices.len() as i32) as usize;
        view.seed_choice = choices[next].clone();
        w.set_training_seed_label(
            view.seed_choice
                .format_label(w.get_training_population())
                .into(),
        );
    }

    pub(super) fn reset_seed(&self, w: &MainWindow) {
        let mut view = self.view.borrow_mut();
        view.seed_choice = SeedChoice::Fresh;
        w.set_training_seed_label(
            view.seed_choice
                .format_label(w.get_training_population())
                .into(),
        );
    }

    pub(super) fn sync_seed_label(&self, w: &MainWindow) {
        let mut view = self.view.borrow_mut();
        let target_task = task_for_recipe(w.get_training_recipe());
        let choices = view.seed_choices(target_task);
        if !choices.contains(&view.seed_choice) {
            view.seed_choice = SeedChoice::Fresh;
        }
        w.set_training_seed_label(
            view.seed_choice
                .format_label(w.get_training_population())
                .into(),
        );
    }

    pub(super) fn start(&self, w: &MainWindow, worker_config: WorkerConfig) -> Result<(), String> {
        let task = task_for_recipe(w.get_training_recipe());
        let base = match task {
            CreatureTask::ClockDuck => TrainerConfig::default(),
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
        #[cfg(test)]
        let cases_per_generation = self
            .cases_per_generation
            .unwrap_or(base.cases_per_generation);
        let (workers, target_cpu_percent) = match worker_config {
            WorkerConfig::Fixed { workers } => (workers, base.target_cpu_percent),
            WorkerConfig::Auto {
                target_cpu_percent, ..
            } => (0, target_cpu_percent),
        };
        let mut config = TrainerConfig {
            seed: w.get_training_seed() as u64,
            generations: w.get_training_generations() as u32,
            population: w.get_training_population() as usize,
            workers,
            target_cpu_percent,
            #[cfg(test)]
            cases_per_generation,
            ..base
        };
        let (remote_handle, seed_choice, queue_can_edit, enqueue_instead) = {
            let view = self.view.borrow();
            let busy = matches!(
                view.state,
                State::Starting | State::Running | State::Pausing | State::Stopping
            );
            (
                view.remote.as_ref().map(|r| r.handle.clone()),
                view.seed_choice.clone(),
                view.runs_dash.queue_can_edit,
                view.runs_dash.queue_can_edit
                    && (busy || view.runs_dash.queue.running_id().is_some()),
            )
        };
        if let Some(handle) = remote_handle {
            // Let a managed remote host apply its configured `--workers` default
            // rather than overriding it with this workstation's local worker cap.
            if queue_can_edit {
                config.workers = 0;
            }
            let seed = match seed_choice {
                SeedChoice::RemoteRun { run_name, mode, .. } => {
                    Some(RunSeedSource::Run { run_name, mode })
                }
                _ => None,
            };
            let cap_mins = w.get_training_time_cap_minutes();
            let stop = engine_agent::remote::QueueStopConditions {
                max_minutes: (cap_mins > 0).then_some(cap_mins as u32),
                ..Default::default()
            };
            if enqueue_instead {
                let snap = handle.queue_enqueue(
                    None,
                    engine_agent::remote::QueueJobSpec::Train { config, seed },
                    stop,
                    true,
                )?;
                let mut view = self.view.borrow_mut();
                view.seed_choice = SeedChoice::Fresh;
                view.runs_dash.set_remote_queue(snap);
                view.runs_dash.set_open(true);
                w.set_training_setup(false);
                w.set_duck_hover_tip("".into());
                w.set_training_focus(71);
                navigation::sync_focus_tip(w);
                view.runs_dash.publish(w);
                view.publish(w);
                return Ok(());
            }
            handle.start_seeded_with_options(config.clone(), seed, stop, queue_can_edit)?;
            let mut view = self.view.borrow_mut();
            let keep_source = Some(RunSource::Remote(handle));
            view.seed_choice = SeedChoice::Fresh;
            view.reset(w, config);
            view.source = keep_source;
            w.set_training_setup(false);
            w.set_training_focus(4);
            view.publish(w);
            return Ok(());
        }
        let seeds = match seed_choice {
            SeedChoice::LocalRun { dir, mode, .. } => {
                let data = Trainer::load_seed_from_run(&dir, mode, config.population)?;
                Trainer::apply_run_seed_tier(&mut config, &data, mode);
                data.genomes
            }
            _ => Vec::new(),
        };
        self.sender
            .send(Command::Start(config.clone(), seeds))
            .map_err(|e| e.to_string())?;
        let mut view = self.view.borrow_mut();
        view.seed_choice = SeedChoice::Fresh;
        view.reset(w, config);
        w.set_training_setup(false);
        w.set_training_focus(4);
        view.publish(w);
        Ok(())
    }

    pub(super) fn disarm_stop(&self, w: &MainWindow) {
        if self.view.borrow_mut().stop_armed_until.take().is_some() {
            w.set_duck_stop_armed(false);
        }
    }

    /// Idempotent direct viewer control invoked by `spacewars-cli host training`.
    /// Unlike interactive toggle buttons (`training.preview.split`, `training.duck.insights`, etc.),
    /// these commands always transition to the exact requested run, replay layout, or panel.
    pub(super) fn host_command(&self, w: &MainWindow, id: &str) -> Result<(), String> {
        let mut view = self.view.borrow_mut();
        if let Some(query) = id.strip_prefix("host.training.run:") {
            let q = query.trim();
            if q.is_empty() {
                return Err("Run selector cannot be empty".into());
            }
            if let Some(remote) = &view.remote {
                let target_name =
                    if q.eq_ignore_ascii_case("live") || q.eq_ignore_ascii_case("active") {
                        remote
                            .available_runs
                            .iter()
                            .find(|r| r.is_live)
                            .map(|r| r.name.clone())
                            .ok_or_else(|| {
                                "No live training run is currently active on the remote trainer"
                                    .to_owned()
                            })?
                    } else {
                        resolve_viewer_run_query(q, &remote.available_runs, &view.runs_dash.queue)?
                    };
                let already_selected = remote
                    .available_runs
                    .iter()
                    .any(|r| r.name == target_name && r.selected);
                if !already_selected {
                    remote.handle.select_run(target_name)?;
                }
                view.close_runs_dash(w);
                view.error.clear();
                view.resume_playback(w);
                view.play(w);
                return Ok(());
            }
            let active_dir = view
                .source
                .as_ref()
                .and_then(RunSource::local_dir)
                .map(PathBuf::from);
            let root = view.local_root.clone();
            let local_state = local_state_to_remote(view.state);
            view.runs_dash
                .scan_local_if_due(&root, active_dir.as_deref(), Some(local_state), true);
            if q.eq_ignore_ascii_case("live") || q.eq_ignore_ascii_case("active") {
                if let Some(live) = view
                    .runs_dash
                    .runs
                    .iter()
                    .find(|r| r.is_live)
                    .map(|r| r.name.clone())
                {
                    return view.open_run_by_name(w, live);
                }
                return Ok(());
            }
            let target_name =
                resolve_viewer_run_query(q, &view.runs_dash.runs, &view.runs_dash.queue)?;
            return view.open_run_by_name(w, target_name);
        }

        if let Some(mode) = id.strip_prefix("host.training.view:") {
            w.set_training_setup(false);
            view.close_inspector(w);
            w.set_duck_steering(false);
            if view.insights.open {
                view.insights.open = false;
                view.insights.publish(w);
            }
            view.close_runs_dash(w);
            match mode {
                "current" | "best" => {
                    if view.compare.is_none() {
                        view.split_view = false;
                        view.user_set_view_layout = true;
                        w.set_duck_split_view(false);
                    }
                    let index = usize::from(mode == "best");
                    if view.compare.is_none()
                        && w.get_training_preview_mode() != index as i32 + 1
                        && w.get_training_preview_follow()
                        && let (Some(shown), Some(newest)) =
                            (&view.playing[index], &view.latest[index])
                        && !shown.matches(newest)
                    {
                        view.playing[index] = None;
                    }
                    w.set_training_preview_mode(index as i32 + 1);
                    w.set_training_focus(4 + index as i32);
                    view.resume_playback(w);
                    view.sync_compare_properties(w);
                    view.play(w);
                    return Ok(());
                }
                "split" => {
                    if !w.get_duck_wide() {
                        return Err("Split view requires a wide window".into());
                    }
                    view.split_view = true;
                    view.user_set_view_layout = true;
                    w.set_duck_split_view(true);
                    w.set_training_focus(114);
                    view.resume_playback(w);
                    view.sync_compare_properties(w);
                    view.play(w);
                    return Ok(());
                }
                other => return Err(format!("Unknown training view mode '{other}'")),
            }
        }

        if let Some(panel) = id.strip_prefix("host.training.panel:") {
            w.set_training_setup(false);
            match panel {
                "replay" => {
                    view.close_inspector(w);
                    w.set_duck_steering(false);
                    if view.insights.open {
                        view.insights.open = false;
                        view.insights.publish(w);
                    }
                    view.close_runs_dash(w);
                    view.resume_playback(w);
                    view.play(w);
                    return Ok(());
                }
                "brain-current" | "brain-best" => {
                    let target_slot = i32::from(panel == "brain-best");
                    w.set_duck_steering(false);
                    if view.insights.open {
                        view.insights.open = false;
                        view.insights.publish(w);
                    }
                    view.close_runs_dash(w);
                    if w.get_duck_inspect() != target_slot {
                        if w.get_duck_inspect() >= 0 {
                            view.close_inspector(w);
                        }
                        let cmd = if target_slot == 1 {
                            "training.duck.brain.best"
                        } else {
                            "training.duck.brain.current"
                        };
                        view.brain_command(w, cmd)?;
                    }
                    view.play(w);
                    return Ok(());
                }
                "insights" => {
                    view.close_inspector(w);
                    view.close_runs_dash(w);
                    w.set_duck_steering(false);
                    if !view.insights.open {
                        view.insights.open = true;
                        let completed = view.completed;
                        let viewing_gen =
                            (view.state == State::Watching).then_some(view.generation);
                        if (view.insights.analyzed_generation != Some(completed)
                            || view.insights.viewing_generation != viewing_gen
                            || view.insights.is_stale())
                            && let Some(source) = view.source.clone()
                        {
                            let task = view.config.task;
                            view.insights.start_refresh(source, task, viewing_gen);
                        }
                        w.set_training_focus(26);
                        view.insights.publish(w);
                    }
                    return Ok(());
                }
                "runs" => {
                    view.close_inspector(w);
                    w.set_duck_steering(false);
                    if view.insights.open {
                        view.insights.open = false;
                        view.insights.publish(w);
                    }
                    if !view.runs_dash.open {
                        if view.remote.is_none() {
                            let active_dir = view
                                .source
                                .as_ref()
                                .and_then(RunSource::local_dir)
                                .map(PathBuf::from);
                            let root = view.local_root.clone();
                            let local_state = local_state_to_remote(view.state);
                            view.runs_dash.scan_local_if_due(
                                &root,
                                active_dir.as_deref(),
                                Some(local_state),
                                true,
                            );
                        }
                        w.set_duck_hover_tip("".into());
                        view.runs_dash.set_open(true);
                        let backend = view.dashboard_backend();
                        let _ = view.runs_dash.poll(w, backend);
                        w.set_training_focus(43);
                        navigation::sync_focus_tip(w);
                    }
                    return Ok(());
                }
                "steer" => {
                    view.close_inspector(w);
                    view.close_runs_dash(w);
                    if view.insights.open {
                        view.insights.open = false;
                        view.insights.publish(w);
                    }
                    w.set_duck_steering(true);
                    w.set_training_focus(
                        match (
                            w.get_duck_can_edit(),
                            w.get_duck_can_edit_workers(),
                            w.get_duck_can_edit_generations(),
                        ) {
                            (true, _, _) => navigation::SETTINGS_FOCUS,
                            (false, true, _) => navigation::SETTINGS_FOCUS + 5,
                            (false, false, true) => navigation::GENERATIONS_FOCUS,
                            (false, false, false) => 7,
                        },
                    );
                    return Ok(());
                }
                other => return Err(format!("Unknown training panel '{other}'")),
            }
        }
        Err(format!("Unknown host training command '{id}'"))
    }

    pub(super) fn command(&self, w: &MainWindow, id: &str) -> Result<(), String> {
        let mut view = self.view.borrow_mut();
        if id != "training.duck.stop_button" && view.stop_armed_until.take().is_some() {
            w.set_duck_stop_armed(false);
        }
        if matches!(id, "training.preview.current" | "training.preview.best")
            && w.get_duck_inspect() < 0
        {
            // Latest/Best close Steer and Insights; during active comparison
            // they switch which compared duck is visible on narrow screens
            // without terminating the comparison (use End compare to exit).
            w.set_duck_steering(false);
            if view.insights.open {
                view.insights.open = false;
                view.insights.publish(w);
            }
            view.close_runs_dash(w);
            if view.compare.is_none() {
                view.split_view = false;
                view.user_set_view_layout = true;
                w.set_duck_split_view(false);
            }
            let index = usize::from(id.ends_with(".best"));
            if view.compare.is_none()
                && w.get_training_preview_mode() != index as i32 + 1
                && w.get_training_preview_follow()
                && let (Some(shown), Some(newest)) = (&view.playing[index], &view.latest[index])
                && !shown.matches(newest)
            {
                view.playing[index] = None;
            }
            w.set_training_preview_mode(index as i32 + 1);
            w.set_training_focus(4 + index as i32);
            view.resume_playback(w);
            view.sync_compare_properties(w);
            view.play(w);
            return Ok(());
        }
        if id == "training.preview.split" && w.get_duck_inspect() < 0 {
            w.set_duck_steering(false);
            if view.insights.open {
                view.insights.open = false;
                view.insights.publish(w);
            }
            view.close_runs_dash(w);
            if view.compare.is_none() && w.get_duck_wide() {
                view.split_view = !view.split_view;
                view.user_set_view_layout = true;
                w.set_duck_split_view(view.split_view);
                w.set_training_focus(if view.split_view {
                    114
                } else if w.get_training_preview_mode() == 2 {
                    5
                } else {
                    4
                });
                view.resume_playback(w);
                view.sync_compare_properties(w);
                view.play(w);
            }
            return Ok(());
        }
        if id == "training.preview.goals" {
            w.set_training_preview_goals(!w.get_training_preview_goals());
            view.play(w);
            return Ok(());
        }
        if id == "training.preview.speed" {
            let cur = w.get_training_preview_speed();
            let next = (cur + 1).rem_euclid(4);
            if next == 3 {
                view.pause_playback(w);
            } else {
                view.resume_speed = next;
                inspector::set_speed(w, next);
                if cur == 3 {
                    view.resume_playback(w);
                }
            }
            view.play(w);
            return Ok(());
        }
        if id.starts_with("training.duck.brain.")
            || id == "training.duck.replay.toggle"
            || matches!(id, "training.preview.current" | "training.preview.best")
        {
            if view.insights.open {
                view.insights.open = false;
                view.insights.publish(w);
            }
            view.close_runs_dash(w);
            view.brain_command(w, id)?;
            view.play(w);
            return Ok(());
        }
        match id {
            "training.duck.chart_view" => {
                view.chart_view = view.chart_view.next();
            }
            "training.duck.term" => {
                if view.chart_view == plot::ChartView::Behavior {
                    view.behavior_group = view.behavior_group.next();
                } else {
                    view.chart_view = plot::ChartView::Terms;
                    w.set_duck_term((w.get_duck_term() + 1) % TERM_COUNT);
                }
            }
            id if id.starts_with("training.duck.term.") => {
                if let Some(idx) = id
                    .strip_prefix("training.duck.term.")
                    .and_then(|s| s.parse::<i32>().ok())
                    && (0..TERM_COUNT).contains(&idx)
                {
                    view.chart_view = plot::ChartView::Terms;
                    w.set_duck_term(idx);
                }
            }
            "training.duck.chart_scope" => {
                view.chart_scope = view.chart_scope.next();
            }
            "training.duck.lens" => {
                view.best_lens = view.best_lens.next();
                view.pending_challenge_adopt = view.best_lens == inspector::BestLens::Challenge;
                view.pinned_live_best = None;
                match view.best_lens {
                    inspector::BestLens::Challenge => view.refresh_challenge_case(),
                    inspector::BestLens::Random => {
                        let target_pat = view.best_pane_pattern();
                        if view.random_course.is_none_or(|c| c.pattern() != target_pat) {
                            view.roll_random_course();
                        }
                    }
                    inspector::BestLens::Best => {}
                }
                if view.compare.is_none() {
                    view.playing[1] = None;
                }
                view.resume_playback(w);
                view.sync_compare_properties(w);
                view.play(w);
            }
            "training.duck.best_source" => {
                view.cycle_best_source(w);
            }
            "training.duck.random_next" => {
                view.advance_random_course(w);
                view.play(w);
            }
            "training.duck.insights.watch_pair" => {
                let target = view
                    .insights
                    .watch_target(-1)
                    .ok_or("Distinct pair comparison is unavailable")?;
                view.watch_insight_target(w, target)?;
            }
            id if id.starts_with("training.duck.insights.watch.") => {
                let idx: i32 = id
                    .rsplit('.')
                    .next()
                    .and_then(|s| s.parse().ok())
                    .ok_or("Selected archetype is unavailable")?;
                let target = view
                    .insights
                    .watch_target(idx)
                    .ok_or("Selected archetype is unavailable")?;
                view.watch_insight_target(w, target)?;
            }
            "training.duck.insights" => {
                view.close_inspector(w);
                view.close_runs_dash(w);
                w.set_duck_steering(false);
                view.insights.open = !view.insights.open;
                if view.insights.open {
                    let completed = view.completed;
                    let viewing_gen = (view.state == State::Watching).then_some(view.generation);
                    if (view.insights.analyzed_generation != Some(completed)
                        || view.insights.viewing_generation != viewing_gen
                        || view.insights.is_stale())
                        && let Some(source) = view.source.clone()
                    {
                        let task = view.config.task;
                        view.insights.start_refresh(source, task, viewing_gen);
                    }
                    w.set_training_focus(26);
                } else {
                    w.set_training_focus(if w.get_training_preview_mode() == 2 {
                        5
                    } else {
                        4
                    });
                }
                view.insights.publish(w);
            }
            "training.duck.insights.refresh" => {
                if let Some(source) = view.source.clone() {
                    let viewing_gen = (view.state == State::Watching).then_some(view.generation);
                    let task = view.config.task;
                    view.insights.start_refresh(source, task, viewing_gen);
                    view.insights.publish(w);
                }
            }
            "training.duck.insights.scope" => {
                view.insights.full_2d_suite = !view.insights.full_2d_suite;
                if let Some(source) = view.source.clone() {
                    let viewing_gen = (view.state == State::Watching).then_some(view.generation);
                    let task = view.config.task;
                    view.insights.start_refresh(source, task, viewing_gen);
                }
                view.insights.publish(w);
            }
            "training.duck.remote_read_only" => {
                if let Some(remote) = &mut view.remote {
                    if remote.server_locked_read_only {
                        return Err("Remote trainer server is locked to read-only".into());
                    }
                    let next = !remote.requested_read_only;
                    remote.requested_read_only = next;
                    remote.effective_read_only = next;
                    let can_queue = remote.capabilities.can_queue;
                    remote.handle.set_read_only(next)?;
                    view.runs_dash
                        .set_queue_capabilities(can_queue, can_queue && !next);
                    view.runs_dash.publish_counts(w);
                    view.error.clear();
                }
            }
            "training.duck.remote_run.next" | "training.duck.remote_run.previous" => {
                let direction: i32 = if id.ends_with("previous") { -1 } else { 1 };
                if let Some(remote) = &view.remote
                    && remote.available_runs.len() > 1
                {
                    let idx = remote
                        .available_runs
                        .iter()
                        .position(|r| r.selected)
                        .unwrap_or(0) as i32;
                    let len = remote.available_runs.len() as i32;
                    let next_name = remote.available_runs
                        [(idx + direction).rem_euclid(len) as usize]
                        .name
                        .clone();
                    remote.handle.select_run(next_name)?;
                    view.error.clear();
                    view.resume_playback(w);
                    view.play(w);
                }
            }
            "training.duck.runs" => {
                view.close_inspector(w);
                w.set_duck_steering(false);
                if view.insights.open {
                    view.insights.open = false;
                    view.insights.publish(w);
                }
                let next_open = !view.runs_dash.open;
                if next_open && view.remote.is_none() {
                    let active_dir = view
                        .source
                        .as_ref()
                        .and_then(RunSource::local_dir)
                        .map(PathBuf::from);
                    let root = view.local_root.clone();
                    let local_state = local_state_to_remote(view.state);
                    view.runs_dash.scan_local_if_due(
                        &root,
                        active_dir.as_deref(),
                        Some(local_state),
                        true,
                    );
                }
                w.set_duck_hover_tip("".into());
                view.runs_dash.set_open(next_open);
                if next_open {
                    let backend = view.dashboard_backend();
                    let _ = view.runs_dash.poll(w, backend);
                    w.set_training_focus(43);
                } else {
                    view.runs_dash.publish_counts(w);
                    w.set_training_focus(if w.get_training_preview_mode() == 2 {
                        5
                    } else {
                        4
                    });
                }
                navigation::sync_focus_tip(w);
            }
            "training.duck.runs.metric" => {
                view.runs_dash.cycle_metric();
                view.runs_dash.publish(w);
            }
            "training.duck.runs.filter" => {
                view.runs_dash.cycle_runs_filter();
                view.runs_dash.publish(w);
            }
            "training.duck.runs.race_reset" => {
                view.runs_dash.toggle_or_fill_race();
                let backend = view.dashboard_backend();
                let _ = view.runs_dash.poll(w, backend);
            }
            "training.duck.runs.clear_compare" => {
                view.runs_dash.clear_compare();
                view.runs_dash.publish(w);
            }
            "training.duck.runs.race_chart" | "training.duck.runs.tab" => {
                view.runs_dash.toggle_race_chart();
                let backend = view.dashboard_backend();
                let _ = view.runs_dash.poll(w, backend);
            }
            "training.duck.queue.recipe" => {
                view.runs_dash.cycle_draft_recipe();
                view.runs_dash.publish(w);
            }
            "training.duck.queue.gens" => {
                view.runs_dash.cycle_draft_gens();
                view.runs_dash.publish(w);
            }
            "training.duck.queue.budget" => {
                view.runs_dash.cycle_draft_budget();
                view.runs_dash.publish(w);
            }
            "training.duck.queue.analyze" => {
                view.runs_dash.toggle_draft_analyze();
                view.runs_dash.publish(w);
            }
            "training.duck.queue.add" => {
                let Some(handle) = view.remote.as_ref().map(|r| r.handle.clone()) else {
                    return Err("Connect to a managed remote trainer to enqueue jobs".into());
                };
                let (spec, stop, auto_analyze) = view.runs_dash.build_draft_train_job();
                let snap = handle.queue_enqueue(None, spec, stop, auto_analyze)?;
                view.runs_dash.set_remote_queue(snap);
                view.runs_dash.publish(w);
            }
            "training.duck.queue.skip" => {
                let Some(handle) = view.remote.as_ref().map(|r| r.handle.clone()) else {
                    return Err("Not connected to remote trainer".into());
                };
                view.runs_dash.clear_end_live_arm();
                let snap = handle.queue_skip_active()?;
                view.runs_dash.set_remote_queue(snap);
                view.runs_dash.publish(w);
            }
            "training.duck.queue.cancel_yield" => {
                let Some(handle) = view.remote.as_ref().map(|r| r.handle.clone()) else {
                    return Err("Not connected to remote trainer".into());
                };
                view.runs_dash.clear_end_live_arm();
                let snap = handle.queue_cancel_yield()?;
                view.runs_dash.set_remote_queue(snap);
                view.runs_dash.publish(w);
            }
            "training.duck.queue.switch_now" => {
                let Some(handle) = view.remote.as_ref().map(|r| r.handle.clone()) else {
                    return Err("Not connected to remote trainer".into());
                };
                view.runs_dash.clear_end_live_arm();
                let snap = handle.queue_switch_now()?;
                view.runs_dash.set_remote_queue(snap);
                view.runs_dash.publish(w);
            }
            "training.duck.queue.pause_after" => {
                let Some(handle) = view.remote.as_ref().map(|r| r.handle.clone()) else {
                    return Err("Not connected to remote trainer".into());
                };
                let idle_with_queued = view.runs_dash.queue.running_id().is_none()
                    && view.runs_dash.queue.queued_count() > 0;
                let next = if idle_with_queued {
                    false
                } else {
                    !view.runs_dash.queue.pause_after_current
                };
                let snap = handle.queue_set_pause_after_current(next)?;
                view.runs_dash.set_remote_queue(snap);
                view.runs_dash.publish(w);
            }
            "training.duck.queue.slots" => {
                let Some(handle) = view.remote.as_ref().map(|r| r.handle.clone()) else {
                    return Err("Not connected to remote trainer".into());
                };
                let next_slots = view.runs_dash.next_slot_preset();
                let snap = handle.queue_set_schedule(Some(next_slots), None, None)?;
                view.runs_dash.set_remote_queue(snap);
                view.runs_dash.publish(w);
            }
            "training.duck.queue.mode" => {
                let Some(handle) = view.remote.as_ref().map(|r| r.handle.clone()) else {
                    return Err("Not connected to remote trainer".into());
                };
                let next_mode = view.runs_dash.next_schedule_mode();
                let snap = handle.queue_set_schedule(None, None, Some(next_mode))?;
                view.runs_dash.set_remote_queue(snap);
                view.runs_dash.publish(w);
            }
            "training.duck.queue.slice" => {
                let Some(handle) = view.remote.as_ref().map(|r| r.handle.clone()) else {
                    return Err("Not connected to remote trainer".into());
                };
                let next_slice = view.runs_dash.next_slice_preset_secs();
                let snap = handle.queue_set_schedule(None, Some(next_slice), None)?;
                view.runs_dash.set_remote_queue(snap);
                view.runs_dash.publish(w);
            }
            "training.duck.queue.clear" => {
                let Some(handle) = view.remote.as_ref().map(|r| r.handle.clone()) else {
                    return Err("Not connected to remote trainer".into());
                };
                view.runs_dash.clear_end_live_arm();
                let snap = handle.queue_clear()?;
                view.runs_dash.set_remote_queue(snap);
                view.runs_dash.publish(w);
            }
            "training.duck.queue.prune" => {
                let Some(handle) = view.remote.as_ref().map(|r| r.handle.clone()) else {
                    return Err("Not connected to remote trainer".into());
                };
                view.runs_dash.clear_end_live_arm();
                let snap = handle.queue_prune()?;
                view.runs_dash.set_remote_queue(snap);
                view.runs_dash.publish(w);
            }
            id if id.starts_with("training.duck.queue.up.") => {
                if let Some(idx) = id
                    .strip_prefix("training.duck.queue.up.")
                    .and_then(|s| s.parse::<usize>().ok())
                {
                    drop(view);
                    self.queue_move_row(w, idx as i32, -1)?;
                    return Ok(());
                }
            }
            id if id.starts_with("training.duck.queue.down.") => {
                if let Some(idx) = id
                    .strip_prefix("training.duck.queue.down.")
                    .and_then(|s| s.parse::<usize>().ok())
                {
                    drop(view);
                    self.queue_move_row(w, idx as i32, 1)?;
                    return Ok(());
                }
            }
            id if id.starts_with("training.duck.queue.remove.") => {
                if let Some(idx) = id
                    .strip_prefix("training.duck.queue.remove.")
                    .and_then(|s| s.parse::<usize>().ok())
                {
                    drop(view);
                    self.queue_remove_row(w, idx as i32)?;
                    return Ok(());
                }
            }
            id if id.starts_with("training.duck.queue.resume.") => {
                if let Some(idx) = id
                    .strip_prefix("training.duck.queue.resume.")
                    .and_then(|s| s.parse::<usize>().ok())
                {
                    drop(view);
                    self.queue_resume_row(w, idx as i32)?;
                    return Ok(());
                }
            }
            id if id.starts_with("training.duck.queue.open.") => {
                if let Some(idx) = id
                    .strip_prefix("training.duck.queue.open.")
                    .and_then(|s| s.parse::<usize>().ok())
                {
                    view.open_run_at(w, idx)?;
                }
            }
            id if id.starts_with("training.duck.queue.pause.") => {
                if let Some(idx) = id
                    .strip_prefix("training.duck.queue.pause.")
                    .and_then(|s| s.parse::<usize>().ok())
                {
                    drop(view);
                    self.queue_toggle_pause_row(w, idx as i32)?;
                    return Ok(());
                }
            }
            id if id.starts_with("training.duck.active_chip.") => {
                if let Some(idx) = id
                    .strip_prefix("training.duck.active_chip.")
                    .and_then(|s| s.parse::<i32>().ok())
                {
                    drop(view);
                    self.select_active_chip(w, idx)?;
                    return Ok(());
                }
            }
            id if id.starts_with("training.duck.runs.pin_best.") => {
                if let Some(idx) = id
                    .strip_prefix("training.duck.runs.pin_best.")
                    .and_then(|s| s.parse::<i32>().ok())
                {
                    drop(view);
                    self.runs_pin_best(w, idx);
                    return Ok(());
                }
            }
            id if id.starts_with("training.duck.runs.open.") => {
                if let Some(idx) = id
                    .strip_prefix("training.duck.runs.open.")
                    .and_then(|s| s.parse::<usize>().ok())
                {
                    view.open_run_at(w, idx)?;
                }
            }
            id if id.starts_with("training.duck.runs.race.") => {
                if let Some(idx) = id
                    .strip_prefix("training.duck.runs.race.")
                    .and_then(|s| s.parse::<usize>().ok())
                {
                    view.runs_dash.toggle_race_at(idx);
                    let backend = view.dashboard_backend();
                    let _ = view.runs_dash.poll(w, backend);
                }
            }
            id if id.starts_with("training.duck.runs.compare.") => {
                if let Some(idx) = id
                    .strip_prefix("training.duck.runs.compare.")
                    .and_then(|s| s.parse::<usize>().ok())
                {
                    let backend = view.dashboard_backend();
                    view.runs_dash.pick_compare_at(idx, backend);
                    view.runs_dash.publish(w);
                }
            }
            "training.duck.steer" => {
                view.close_inspector(w);
                view.close_runs_dash(w);
                if view.insights.open {
                    view.insights.open = false;
                    view.insights.publish(w);
                }
                w.set_duck_steering(!w.get_duck_steering());
                w.set_training_focus(
                    match (
                        w.get_duck_steering(),
                        w.get_duck_can_edit(),
                        w.get_duck_can_edit_workers(),
                        w.get_duck_can_edit_generations(),
                    ) {
                        (true, true, _, _) => navigation::SETTINGS_FOCUS,
                        (true, false, true, _) => navigation::SETTINGS_FOCUS + 5,
                        (true, false, false, true) => navigation::GENERATIONS_FOCUS,
                        (true, false, false, false) => 7,
                        // Focus goes back to the replay on show, so Steer
                        // doesn't stay lit once its settings close.
                        (false, _, _, _) if w.get_training_preview_mode() == 2 => 5,
                        (false, _, _, _) => 4,
                    },
                );
            }
            "training.duck.stop_button" => {
                if !matches!(view.state, State::Running | State::Paused) {
                    view.stop_armed_until = None;
                } else if view
                    .stop_armed_until
                    .is_some_and(|until| Instant::now() < until)
                {
                    view.stop_armed_until = None;
                    if let Some(remote) = &view.remote {
                        remote.handle.stop()?;
                    } else {
                        self.sender.send(Command::Stop).map_err(|e| e.to_string())?;
                    }
                    view.state = State::Stopping;
                } else {
                    view.stop_armed_until = Some(Instant::now() + STOP_CONFIRM_WINDOW);
                }
            }
            "training.pause" => {
                if let Some(remote) = &view.remote {
                    remote.handle.pause()?;
                } else {
                    self.sender
                        .send(Command::Pause)
                        .map_err(|e| e.to_string())?;
                }
                view.state = State::Pausing;
            }
            "training.stop" => {
                view.stop_armed_until = None;
                if let Some(remote) = &view.remote {
                    remote.handle.stop()?;
                } else {
                    self.sender.send(Command::Stop).map_err(|e| e.to_string())?;
                }
                view.state = State::Stopping;
            }
            "training.resume" => {
                if let Some(remote) = &view.remote {
                    remote.handle.resume()?;
                } else {
                    self.sender
                        .send(Command::Resume)
                        .map_err(|e| e.to_string())?;
                }
                view.state = State::Starting;
                view.resume_playback(w);
            }
            _ => {
                let Some(field) = FIELDS
                    .iter()
                    .position(|field| id.starts_with(&format!("training.duck.{field}.")))
                else {
                    return Err(format!("Unknown training control {id}"));
                };
                let direction = if id.ends_with("previous") { -1 } else { 1 };
                if field == 5 {
                    view.adjust_workers(w, direction)?;
                } else {
                    let min_generations = view.completed.max(1);
                    let source = view.source.clone().ok_or("The run is still opening")?;
                    match source {
                        RunSource::Local(directory) => {
                            let mut accepted = None;
                            let generation = Trainer::modify_edit(&directory, |config| {
                                adjust(config, field, direction, min_generations);
                                accepted = Some(config.clone());
                                Ok(())
                            })?;
                            if let Some(cfg) = accepted {
                                if view.state == State::Completed
                                    && cfg.generations > view.completed
                                {
                                    view.state = State::Stopped;
                                }
                                view.pending = Some((cfg, generation));
                            }
                        }
                        RunSource::Remote(handle) => {
                            let mut next = view
                                .pending
                                .as_ref()
                                .map(|(cfg, _)| cfg.clone())
                                .unwrap_or_else(|| view.config.clone());
                            adjust(&mut next, field, direction, min_generations);
                            let patch = field_to_edit_patch(field, &next);
                            let (outcome, pending) = handle.modify_edit(patch)?;
                            match outcome {
                                EditOutcome::Scheduled(generation) => {
                                    let next_pending = pending.or(Some((next, generation)));
                                    if view.state == State::Completed
                                        && next_pending.as_ref().is_some_and(|(cfg, _)| {
                                            cfg.generations > view.completed
                                        })
                                    {
                                        view.state = State::Stopped;
                                    }
                                    view.pending = next_pending;
                                }
                                EditOutcome::NoFutureGeneration => {
                                    return Err("Completed run cannot accept edits".into());
                                }
                            }
                        }
                    }
                    view.error.clear();
                }
            }
        }
        view.publish(w);
        Ok(())
    }
}

impl View {
    fn new(
        events: Receiver<Event>,
        plot_size: Rc<Cell<(f32, f32)>>,
        race_plot_size: Rc<Cell<(f32, f32)>>,
        local_root: PathBuf,
        remotes: RemoteRegistry,
    ) -> Self {
        Self {
            plot_size,
            events,
            local_root,
            remotes,
            remote: None,
            seed_choice: SeedChoice::Fresh,
            runs_dash: RunsDashboardState::new(race_plot_size),
            selected: false,
            id: String::new(),
            source: None,
            state: State::Starting,
            config: TrainerConfig::default(),
            scored_config: None,
            pending: None,
            live_workers_override: None,
            generation: 0,
            completed: 0,
            history: vec![],
            best_terms: None,
            rate: 0.0,
            latest: Default::default(),
            live_visits: None,
            playing: Default::default(),
            smb_rom_cache: None,
            pinned: Default::default(),
            pinned_live_best: None,
            compare: None,
            paired_nav: None,
            inspect_active: Arc::new(AtomicBool::new(false)),
            brain_lesion: C3Lesion::None,
            brain_save_notice: None,
            polar_log_scale: true,
            shown_drivers_key: None,
            best_lens: inspector::BestLens::Best,
            best_source: BestSource::FollowSelected,
            best_showcase: BestShowcaseCache::default(),
            best_rotation_idx: 0,
            split_view: false,
            user_set_view_layout: false,
            last_active_chips: Vec::new(),
            random_course: None,
            random_seq: 0,
            random_salt: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(1, |d| d.as_nanos() as u64)
                | 1,
            pending_challenge_adopt: false,
            last_follow: true,
            challenge: inspector::ChallengeState::default(),
            insights: insights::InsightsState::default(),
            fraction: 0.,
            pending_step: false,
            resume_speed: 0,
            follow_after_inspection: true,
            workers: None,
            last_progress: String::new(),
            last_phase: None,
            last_champion_gen: None,
            last_elapsed_seconds: 0.0,
            last_mutation: None,
            last_curriculum_tier: None,
            champ_tier_baseline: None,
            last_behavior: None,
            chart_view: plot::ChartView::Progress,
            behavior_group: plot::BehaviorGroup::Skills,
            chart_scope: plot::ChartScope::All,
            stop_armed_until: None,
            system_history: VecDeque::with_capacity(SYSTEM_HISTORY_LEN),
            last_system_sample: None,
            last_system_key: String::new(),
            last_sparkline_key: (0, 0, None),
            previous: Instant::now(),
            error: String::new(),
        }
    }
    fn seed_choices(&self, target_task: CreatureTask) -> Vec<SeedChoice> {
        let target_body = target_task.body_profile();
        let compatible = |task: CreatureTask| {
            engine_agent::creature_task::binding_for_task(task)
                .bind(&target_body)
                .is_ok()
        };
        let mut choices = vec![SeedChoice::Fresh];
        if let Some(remote) = &self.remote {
            for run in remote
                .available_runs
                .iter()
                .filter(|run| compatible(run.task))
                .take(6)
            {
                let label = short_label(&run.name);
                choices.push(SeedChoice::RemoteRun {
                    run_name: run.name.clone(),
                    label: label.clone(),
                    mode: RunSeedMode::Population,
                });
                if run.completed > 0 {
                    choices.push(SeedChoice::RemoteRun {
                        run_name: run.name.clone(),
                        label,
                        mode: RunSeedMode::Champion,
                    });
                }
            }
            return choices;
        }
        // Local runs: prefer the active run (if any), followed by compatible saved runs in `local_root`.
        let mut dirs: Vec<(PathBuf, u32)> = Vec::new();
        if let Some(active_dir) = self.source.as_ref().and_then(RunSource::local_dir)
            && let Ok(probe) = Trainer::probe_run(active_dir)
            && compatible(probe.config.task)
        {
            dirs.push((active_dir.to_path_buf(), probe.completed));
        }
        if let Ok(entries) = std::fs::read_dir(&self.local_root) {
            let mut extra: Vec<(std::time::SystemTime, PathBuf, u32)> = entries
                .flatten()
                .filter_map(|entry| {
                    let path = entry.path();
                    if !path.is_dir() || dirs.iter().any(|(d, _)| d == &path) {
                        return None;
                    }
                    let probe = Trainer::probe_run(&path).ok()?;
                    if !compatible(probe.config.task) {
                        return None;
                    }
                    let mtime = std::fs::metadata(path.join("checkpoint.json"))
                        .and_then(|m| m.modified())
                        .unwrap_or(std::time::UNIX_EPOCH);
                    Some((mtime, path, probe.completed))
                })
                .collect();
            extra.sort_by(|a, b| b.0.cmp(&a.0));
            for (_, path, completed) in extra.into_iter().take(5) {
                dirs.push((path, completed));
            }
        }
        for (dir, completed) in dirs {
            let raw = dir.file_name().and_then(|s| s.to_str()).unwrap_or("saved");
            let label = short_label(raw);
            choices.push(SeedChoice::LocalRun {
                dir: dir.clone(),
                label: label.clone(),
                mode: RunSeedMode::Population,
            });
            if completed > 0 {
                choices.push(SeedChoice::LocalRun {
                    dir,
                    label,
                    mode: RunSeedMode::Champion,
                });
            }
        }
        choices
    }

    fn reset(&mut self, w: &MainWindow, config: TrainerConfig) {
        self.selected = true;
        self.id.clear();
        self.source = None;
        self.state = State::Starting;
        self.config = config;
        self.scored_config = None;
        self.pending = None;
        self.live_workers_override = None;
        self.generation = 0;
        self.completed = 0;
        self.history.clear();
        self.rate = 0.0;
        self.best_terms = None;
        self.error.clear();
        let keep_external_best = self.best_source != BestSource::FollowSelected;
        self.latest = Default::default();
        self.live_visits = None;
        self.smb_rom_cache = None;
        if keep_external_best {
            self.playing[0] = None;
            self.pinned[0] = None;
        } else {
            self.playing = Default::default();
            self.pinned = Default::default();
            self.pinned_live_best = None;
            self.best_lens = inspector::BestLens::Best;
            self.random_course = None;
            self.pending_challenge_adopt = false;
            self.challenge.reset();
        }
        self.compare = None;
        self.paired_nav = None;
        self.inspect_active.store(false, Ordering::Relaxed);
        self.brain_lesion = C3Lesion::None;
        self.brain_save_notice = None;
        self.shown_drivers_key = None;
        self.last_follow = true;
        self.insights.reset();
        self.insights.publish(w);
        self.sync_compare_properties(w);
        w.set_duck_drivers(Default::default());
        w.set_duck_memory_units(Default::default());
        w.set_duck_memory_summary(format!("{} memory", spacewars_ai::c3::RECURRENT_UNITS).into());
        w.set_duck_timeline_fraction(0.0);
        w.set_duck_timeline_label("".into());
        w.set_duck_timeline_pins(Default::default());
        self.pending_step = false;
        self.fraction = 0.;
        self.workers = None;
        self.last_progress.clear();
        self.last_phase = None;
        self.last_champion_gen = None;
        self.last_elapsed_seconds = 0.0;
        self.last_mutation = None;
        self.last_curriculum_tier = None;
        self.champ_tier_baseline = None;
        self.last_behavior = None;
        self.chart_view = plot::ChartView::Progress;
        self.behavior_group = plot::BehaviorGroup::Skills;
        self.chart_scope = plot::ChartScope::All;
        self.stop_armed_until = None;
        w.set_duck_chart_view_label(self.chart_view.label().into());
        w.set_duck_chart_status(Default::default());
        w.set_duck_chart_sub_label("".into());
        w.set_duck_chart_terms_active(false);
        w.set_duck_chart_scope_label(self.chart_scope.label().into());
        w.set_duck_behavior_summary("".into());
        w.set_duck_behavior_alert("".into());
        w.set_duck_behavior_alert_tone(0);
        self.system_history.clear();
        self.last_system_sample = None;
        self.last_system_key.clear();
        self.last_sparkline_key = (0, 0, None);
        w.set_duck_can_edit_workers(false);
        w.set_duck_can_edit_generations(false);
        w.set_duck_is_2d(active_is_2d(&self.config, self.last_curriculum_tier));
        w.set_duck_stop_armed(false);
        w.set_duck_phase_badge("".into());
        w.set_duck_phase_tone(0);
        w.set_duck_curriculum_badge("".into());
        w.set_duck_system_visible(false);
        w.set_duck_system_cpu(0.0);
        w.set_duck_system_target(-1.0);
        w.set_duck_system_tone(0);
        w.set_duck_system_cpu_label("".into());
        w.set_duck_system_workers_label("".into());
        w.set_duck_system_health_label("".into());
        w.set_duck_system_badge("".into());
        w.set_duck_system_sparkline(Default::default());
        self.resume_playback(w);
        w.set_duck_compare(false);
        w.set_duck_inspect(-1);
        w.set_duck_action(1);
        w.set_duck_current_outputs(Default::default());
        if !keep_external_best {
            w.set_duck_best_outputs(Default::default());
        }
        w.set_duck_door_exits("Awaiting a scored generation".into());
        w.set_duck_job(true);
        w.set_duck_steering(false);
        w.set_training_preview_mode(1);
        w.set_training_preview_follow(true);
        w.set_duck_current_frame(Default::default());
        w.set_duck_current_id("Awaiting first visit".into());
        w.set_duck_current_details("First scored case pending".into());
        if !keep_external_best {
            w.set_duck_best_frame(Default::default());
            w.set_duck_best_id("Awaiting champion".into());
            w.set_duck_best_details("First completed generation pending".into());
        }
    }

    fn set_history(&mut self, history: Vec<GenerationSummary>) {
        self.history = history.iter().map(Trend::new).collect();
    }

    fn displayed_worker_config(&self) -> WorkerConfig {
        if let Some((wc, _)) = self.live_workers_override {
            wc
        } else if let Some((pending, _)) = &self.pending {
            pending.worker_config()
        } else {
            self.config.worker_config()
        }
    }

    fn adjust_workers(&mut self, w: &MainWindow, direction: i32) -> Result<(), String> {
        let capacity = self
            .remote
            .as_ref()
            .map_or_else(engine_agent::training_workers::available_workers, |r| {
                r.available_workers
            });
        let next_wc = step_worker_config_for(self.displayed_worker_config(), direction, capacity);
        let live_running = matches!(
            self.state,
            State::Starting | State::Running | State::Pausing | State::Stopping
        );
        let can_persist = matches!(self.state, State::Running | State::Pausing | State::Paused)
            && self.generation < self.config.generations;
        if let Some(remote) = &mut self.remote {
            let has_live_pool = remote.last_worker_snapshot.is_some();
            if !(can_persist || live_running && has_live_pool) {
                return Err("Workers cannot be changed while this run is inactive".into());
            }
            let (outcome, pending) = remote.handle.configure_workers(next_wc, can_persist)?;
            match outcome {
                EditOutcome::Scheduled(generation) => {
                    if let Some(p) = pending {
                        self.pending = Some(p);
                    }
                    self.live_workers_override = live_running.then_some((next_wc, generation));
                }
                EditOutcome::NoFutureGeneration if live_running && has_live_pool => {
                    self.live_workers_override = Some((next_wc, u32::MAX));
                }
                EditOutcome::NoFutureGeneration if can_persist => {
                    return Err("Completed run cannot accept edits".into());
                }
                EditOutcome::NoFutureGeneration => {
                    self.live_workers_override = Some((next_wc, u32::MAX));
                }
            }
            if let Some(ref mut snap) = remote.last_worker_snapshot {
                snap.config = next_wc;
            }
            self.last_system_key.clear();
            self.worker_status(w);
            self.error.clear();
            return Ok(());
        }
        if can_persist {
            let directory = self
                .source
                .as_ref()
                .and_then(RunSource::local_dir)
                .ok_or("The run is still opening")?;
            let mut accepted = None;
            match Trainer::try_modify_edit(directory, |config| {
                apply_worker_config(config, next_wc);
                accepted = Some(config.clone());
                Ok(())
            })? {
                EditOutcome::Scheduled(generation) => {
                    self.pending = accepted.map(|config| (config, generation));
                    self.live_workers_override = live_running.then_some((next_wc, generation));
                }
                EditOutcome::NoFutureGeneration if live_running && self.workers.is_some() => {
                    // The final generation was already reserved in `active-generation.json`;
                    // still apply the throttle live without writing a future edit.
                    self.live_workers_override = Some((next_wc, u32::MAX));
                }
                EditOutcome::NoFutureGeneration => {
                    return Err("Completed run cannot accept edits".into());
                }
            }
        } else if live_running && self.workers.is_some() {
            self.live_workers_override = Some((next_wc, u32::MAX));
        } else {
            return Err("Workers cannot be changed while this run is inactive".into());
        }
        if let Some(workers) = self.workers.clone() {
            workers.configure(next_wc).map_err(|e| e.to_string())?;
            self.last_system_key.clear();
            self.worker_status(w);
        }
        self.error.clear();
        Ok(())
    }

    fn apply_summary(&mut self, record: &GenerationSummary) {
        self.scored_config = Some(record.config.clone());
        self.last_phase = Some(record.phase);
        self.last_champion_gen = Some(record.champion.generation);
        self.last_elapsed_seconds = record.elapsed_seconds;
        self.last_mutation = Some(record.mutation);
        self.last_behavior = record.behavior;
        if let Some(grad) = &record.curriculum_graduation {
            self.last_curriculum_tier = Some(grad.to_tier);
            self.champ_tier_baseline = Some((
                grad.to_tier,
                record.config.cases_per_generation,
                grad.rebaselined,
            ));
        } else if let Some(tier) = record.curriculum_tier {
            self.last_curriculum_tier = Some(tier);
            self.champ_tier_baseline = Some((
                tier,
                record.config.cases_per_generation,
                record.champion.fitness,
            ));
        } else {
            self.last_curriculum_tier = None;
            self.champ_tier_baseline = None;
        }
    }

    fn event(&mut self, w: &MainWindow, event: Event) {
        match event {
            Event::Opened {
                path,
                config,
                pending,
                completed,
                history,
            } => {
                if !w.get_training_has_job() && w.get_training_visible() {
                    w.set_training_setup(false);
                }
                self.reset(w, config);
                self.source = Some(RunSource::Local(path));
                self.completed = completed;
                self.generation = completed;
                self.pending = pending;
                if let Some(last) = history.last() {
                    self.id = last.run_id.clone();
                    self.rate = last.episodes_per_second;
                    self.best_terms = Some(last.best_terms);
                    self.apply_summary(last);
                    w.set_duck_door_exits(door_caption(last).into());
                }
                self.set_history(history);
            }
            Event::Scoring(generation, config, workers, visits) => {
                self.live_visits = Some(visits);
                if let Some((override_wc, effective_gen)) = self.live_workers_override {
                    if generation < effective_gen {
                        let _ = workers.configure(override_wc);
                    } else {
                        self.live_workers_override = None;
                    }
                }
                self.workers = Some(workers);
                self.last_progress.clear();
                self.last_system_key.clear();
                if !matches!(self.state, State::Pausing | State::Stopping) {
                    self.state = State::Running;
                }
                self.generation = generation;
                if self.pending.as_ref().is_some_and(|p| p.1 <= generation) {
                    self.pending = None;
                }
                self.last_curriculum_tier = if config.auto_curriculum {
                    config
                        .case_mix
                        .first()
                        .and_then(|p| p.curriculum_tier())
                        .or(self.last_curriculum_tier)
                } else {
                    None
                };
                self.config = config;
                if self.best_lens == inspector::BestLens::Challenge {
                    self.refresh_challenge_case();
                }
            }
            Event::Finished(generation) => {
                let record = generation.summary();
                // Retain `self.workers` across consecutive generations so live
                // Workers edits between Finished and the next Scoring still
                // reach the pool immediately.
                self.live_visits = None;
                w.set_duck_door_exits(door_caption(record).into());
                self.id = record.run_id.clone();
                self.completed = record.generation;
                self.generation = record.generation;
                self.rate = record.episodes_per_second;
                self.apply_summary(record);
                if self
                    .history
                    .last()
                    .is_none_or(|g| g.generation < record.generation)
                {
                    self.history.push(Trend::new(record));
                }
                self.config = record.config.clone();
                self.best_terms = Some(record.best_terms);
                self.latest = [
                    Some(Arc::new(generation.last_finished)),
                    Some(Arc::new(generation.best)),
                ];
                if self.best_lens == inspector::BestLens::Challenge {
                    self.refresh_challenge_case();
                }
            }
            Event::RecoveryFailed(id, error) => {
                self.reset(w, TrainerConfig::default());
                self.id = id;
                self.state = State::Failed;
                self.error = error;
            }
            Event::Paused => {
                self.state = State::Paused;
                self.workers = None;
                self.live_workers_override = None;
            }
            Event::Stopped | Event::Complete => {
                self.state = if matches!(event, Event::Complete) {
                    State::Completed
                } else {
                    State::Stopped
                };
                self.workers = None;
                self.live_workers_override = None;
                self.stop_armed_until = None;
                self.pending_step = false;
            }
            Event::Failed(error) => {
                self.state = State::Failed;
                self.workers = None;
                self.live_workers_override = None;
                self.stop_armed_until = None;
                self.error = error;
            }
        }
    }

    fn handle_remote_event(&mut self, w: &MainWindow, event: RemoteEvent) {
        match event {
            RemoteEvent::Connecting {
                attempt,
                last_error,
                ..
            } => {
                if let Some(remote) = &mut self.remote {
                    remote.connected = false;
                }
                self.state = if attempt <= 1 && self.history.is_empty() {
                    State::Connecting
                } else {
                    State::Reconnecting
                };
                if let Some(err) = last_error {
                    self.error = err;
                }
            }
            RemoteEvent::Welcome(welcome) => {
                let addr_to_remember = if let Some(remote) = &mut self.remote {
                    remote.connected = true;
                    remote.host_name = welcome.host_name.clone();
                    remote.contract_match = welcome.contract_match;
                    remote.capabilities = welcome.capabilities;
                    remote.effective_read_only = welcome.effective_read_only;
                    remote.server_locked_read_only =
                        welcome.effective_read_only && !remote.requested_read_only;
                    remote.available_workers = welcome.available_workers.max(1);
                    Some((welcome.host_name.clone(), remote.address.clone()))
                } else {
                    None
                };
                self.runs_dash.set_queue_capabilities(
                    welcome.capabilities.can_queue,
                    welcome.capabilities.can_queue && !welcome.effective_read_only,
                );
                self.runs_dash.publish_counts(w);
                if let Some((name, addr)) = addr_to_remember {
                    let _ = self.remotes.remember(&name, &addr);
                }
                if !welcome.contract_match {
                    self.error = format!(
                        "Remote contract ({}) differs from this build — live telemetry works; local replay verification may reject mismatched physics",
                        welcome.server_contract.recipe
                    );
                } else {
                    self.error.clear();
                }
            }
            RemoteEvent::Snapshot(snap) => {
                let keep_source = self.source.clone();
                if snap.history_from == 0 {
                    let cfg = snap
                        .config
                        .clone()
                        .unwrap_or_else(TrainerConfig::curriculum_2d);
                    self.reset(w, cfg);
                    self.source = keep_source;
                    self.set_history(snap.history);
                } else {
                    for rec in &snap.history {
                        if self
                            .history
                            .last()
                            .is_none_or(|g| g.generation < rec.generation)
                        {
                            self.history.push(Trend::new(rec));
                        }
                    }
                    if let Some(cfg) = snap.config {
                        self.config = cfg;
                    }
                }
                self.state = map_remote_state(snap.state);
                self.completed = snap.completed;
                self.generation = snap.scoring_generation.unwrap_or(snap.completed);
                self.pending = snap.pending;
                if let Some(run_id) = snap.run_id {
                    self.id = run_id;
                }
                if let Some(err) = snap.error {
                    self.error = err;
                } else if self.remote.as_ref().is_none_or(|r| r.contract_match) {
                    self.error.clear();
                }
                if let Some(gen_rec) = snap.latest_generation {
                    let record = gen_rec.summary();
                    self.id = record.run_id.clone();
                    self.rate = record.episodes_per_second;
                    self.best_terms = Some(record.best_terms);
                    self.apply_summary(record);
                    w.set_duck_door_exits(door_caption(record).into());
                    self.latest = [
                        Some(Arc::new(gen_rec.last_finished)),
                        Some(Arc::new(gen_rec.best)),
                    ];
                } else if let Some(last) = self.history.last() {
                    self.best_terms = Some(last.best);
                }
                if let Some(live) = snap.latest_visit {
                    self.latest[0] = Some(Arc::new(*live));
                }
                if let Some(remote) = &mut self.remote {
                    remote.last_worker_snapshot = snap.worker_snapshot;
                    remote.last_host_cpu = snap.host_cpu_percent;
                    remote.last_host_system = snap.host_system;
                }
                if self.best_lens == inspector::BestLens::Challenge {
                    self.refresh_challenge_case();
                }
            }
            RemoteEvent::StateChanged { state, error } => {
                self.state = map_remote_state(state);
                if let Some(err) = error {
                    self.error = err;
                }
                if matches!(
                    state,
                    RemoteRunState::Paused
                        | RemoteRunState::Stopped
                        | RemoteRunState::Completed
                        | RemoteRunState::Failed
                        | RemoteRunState::Idle
                ) {
                    if let Some(remote) = &mut self.remote {
                        remote.last_worker_snapshot = None;
                    }
                    self.live_workers_override = None;
                    self.stop_armed_until = None;
                    if matches!(state, RemoteRunState::Stopped | RemoteRunState::Completed) {
                        self.pending_step = false;
                    }
                }
            }
            RemoteEvent::Scoring {
                generation,
                config,
                worker_snapshot,
            } => {
                if let Some(remote) = &mut self.remote {
                    remote.last_worker_snapshot = Some(worker_snapshot);
                }
                if let Some((_, effective_gen)) = self.live_workers_override
                    && generation >= effective_gen
                {
                    self.live_workers_override = None;
                }
                self.last_progress.clear();
                self.last_system_key.clear();
                if !matches!(self.state, State::Pausing | State::Stopping) {
                    self.state = State::Running;
                }
                self.generation = generation;
                if self.pending.as_ref().is_some_and(|p| p.1 <= generation) {
                    self.pending = None;
                }
                self.last_curriculum_tier = if config.auto_curriculum {
                    config
                        .case_mix
                        .first()
                        .and_then(|p| p.curriculum_tier())
                        .or(self.last_curriculum_tier)
                } else {
                    None
                };
                self.config = config;
                if self.best_lens == inspector::BestLens::Challenge {
                    self.refresh_challenge_case();
                }
            }
            RemoteEvent::Status {
                worker_snapshot,
                host_cpu_percent,
                host_system,
                latest_visit,
            } => {
                if let Some(remote) = &mut self.remote {
                    if let Some(ws) = worker_snapshot {
                        remote.last_worker_snapshot = Some(ws);
                    }
                    remote.last_host_cpu = host_cpu_percent;
                    remote.last_host_system = host_system;
                }
                if let Some(replay) = latest_visit {
                    self.latest[0] = Some(Arc::new(*replay));
                }
            }
            RemoteEvent::GenerationFinished(generation) => {
                self.event(w, Event::Finished(generation));
                self.sync_compare_properties(w);
            }
            RemoteEvent::PendingChanged(pending) => {
                self.pending = pending;
            }
            RemoteEvent::Runs(runs) => {
                if let Some(remote) = &mut self.remote {
                    let host = remote.host_name.clone();
                    remote.available_runs = runs.clone();
                    self.runs_dash.set_remote_runs(&host, runs);
                    self.runs_dash.publish_counts(w);
                    self.sync_compare_properties(w);
                }
            }
            RemoteEvent::Queue(queue) => {
                let multi_active =
                    queue.effective_active_slots() > 1 && queue.active_window_indices().len() >= 2;
                self.runs_dash.set_remote_queue(queue);
                self.runs_dash.publish_counts(w);
                // When attaching to a multi-training time-slicing host on a wide
                // display (e.g. garden.local), default to side-by-side Split view
                // with Best rotating across all active trainings until the user
                // manually picks a layout.
                if multi_active && !self.user_set_view_layout && w.get_duck_wide() {
                    self.split_view = true;
                    if self.best_source == BestSource::FollowSelected {
                        self.best_source = BestSource::AllActive;
                    }
                    w.set_duck_split_view(true);
                }
                self.sync_compare_properties(w);
                if self.runs_dash.open {
                    self.runs_dash.publish(w);
                }
            }
            RemoteEvent::Disconnected(reason) => {
                if let Some(remote) = &mut self.remote {
                    remote.connected = false;
                }
                self.state = State::Reconnecting;
                self.error = format!("Disconnected ({reason}) · reconnecting…");
            }
        }
    }

    fn sync_host_ui(&mut self, w: &MainWindow) {
        let targets = self.remotes.targets();
        let has_remotes = targets.len() > 1;
        let is_remote = self.remote.is_some();
        let host_label = match &self.remote {
            Some(r) => format!("Host: {}", r.host_name),
            None => "Host: Local".into(),
        };
        if w.get_training_host_label().as_str() != host_label {
            w.set_training_host_label(host_label.into());
        }
        let picker_visible = is_remote || has_remotes;
        if w.get_training_host_picker_visible() != picker_visible {
            w.set_training_host_picker_visible(picker_visible);
        }
        if w.get_duck_remote_available() != has_remotes {
            w.set_duck_remote_available(has_remotes);
        }
        if let Some(remote) = &self.remote {
            if !w.get_duck_remote_active() {
                w.set_duck_remote_active(true);
            }
            if w.get_duck_remote_host().as_str() != remote.host_name {
                w.set_duck_remote_host(remote.host_name.as_str().into());
            }
            if w.get_duck_remote_read_only() != remote.effective_read_only {
                w.set_duck_remote_read_only(remote.effective_read_only);
            }
            if w.get_duck_remote_server_locked() != remote.server_locked_read_only {
                w.set_duck_remote_server_locked(remote.server_locked_read_only);
            }
            let has_multi_runs = remote.available_runs.len() > 1;
            if w.get_duck_remote_has_runs() != has_multi_runs {
                w.set_duck_remote_has_runs(has_multi_runs);
            }
            let selected_name = remote.active_run().map(|r| r.name.as_str());
            let chips = self.runs_dash.active_rotation_chips(selected_name);
            let chip_matches_selected = chips.iter().any(|c| c.is_selected);
            let show_run_picker = has_multi_runs && (chips.is_empty() || !chip_matches_selected);
            if w.get_duck_show_run_picker() != show_run_picker {
                w.set_duck_show_run_picker(show_run_picker);
            }
            if self.last_active_chips != chips {
                self.last_active_chips = chips.clone();
                w.set_duck_active_chips(ModelRc::new(VecModel::from(chips)));
            }
            let run_label = if let Some(active) = remote.active_run() {
                if active.is_live {
                    format!("{} · LIVE ▾", active.name)
                } else {
                    format!("{} ▾", active.name)
                }
            } else {
                String::new()
            };
            if w.get_duck_remote_run_label().as_str() != run_label {
                w.set_duck_remote_run_label(run_label.into());
            }
        } else {
            if w.get_duck_remote_active() {
                w.set_duck_remote_active(false);
            }
            if w.get_duck_show_run_picker() {
                w.set_duck_show_run_picker(false);
            }
            if !self.last_active_chips.is_empty() {
                self.last_active_chips.clear();
                w.set_duck_active_chips(ModelRc::default());
            }
            if !w.get_duck_remote_host().is_empty() {
                w.set_duck_remote_host("".into());
            }
            if w.get_duck_remote_read_only() {
                w.set_duck_remote_read_only(false);
            }
            if w.get_duck_remote_server_locked() {
                w.set_duck_remote_server_locked(false);
            }
            if w.get_duck_remote_has_runs() {
                w.set_duck_remote_has_runs(false);
            }
            if !w.get_duck_remote_run_label().is_empty() {
                w.set_duck_remote_run_label("".into());
            }
        }
    }

    fn publish(&mut self, w: &MainWindow) {
        self.sync_host_ui(w);
        w.set_training_has_job(true);
        w.set_training_run_id(self.id.as_str().into());
        let busy = matches!(
            self.state,
            State::Connecting
                | State::Reconnecting
                | State::Starting
                | State::Running
                | State::Pausing
                | State::Stopping
        );
        let remote_can_control = self.remote.as_ref().is_none_or(RemoteSession::can_control);
        let remote_can_edit = self.remote.as_ref().is_none_or(RemoteSession::can_edit);
        let remote_can_start = self.remote.as_ref().is_none_or(RemoteSession::can_start);
        let has_active_pool = self.workers.is_some()
            || self
                .remote
                .as_ref()
                .is_some_and(|r| r.last_worker_snapshot.is_some());
        w.set_training_active(busy);
        let status_label = if self.state == State::Stopped
            && self.runs_dash.queue.pause_after_current
            && self.runs_dash.queue.queued_count() > 0
        {
            "Stopped · Queue held (Auto-next OFF)"
        } else {
            self.state.label()
        };
        let remote_can_queue_edit = self
            .remote
            .as_ref()
            .is_some_and(|r| r.connected && !r.effective_read_only && r.capabilities.can_queue);
        w.set_training_status(status_label.into());
        w.set_training_status_code(self.state.code().into());
        w.set_training_can_start((!busy && remote_can_start) || remote_can_queue_edit);
        w.set_training_can_pause(self.state == State::Running && remote_can_control);
        let effective_generations = self
            .pending
            .as_ref()
            .map_or(self.config.generations, |(cfg, _)| cfg.generations);
        let can_edit = matches!(self.state, State::Running | State::Paused)
            && self.generation < effective_generations
            && remote_can_edit;
        w.set_duck_can_edit(can_edit);
        w.set_duck_can_edit_workers(
            remote_can_edit
                && (can_edit
                    || (matches!(self.state, State::Running | State::Pausing) && has_active_pool)),
        );
        w.set_duck_can_edit_generations(
            matches!(
                self.state,
                State::Running | State::Paused | State::Stopped | State::Completed
            ) && self.source.is_some()
                && remote_can_edit,
        );
        w.set_training_can_resume(
            remote_can_control
                && ((matches!(
                    self.state,
                    State::Paused | State::Stopped | State::Completed
                ) && self.completed < effective_generations)
                    || (self.runs_dash.queue_can_edit
                        && self.runs_dash.queue.queued_count() > 0
                        && matches!(
                            self.state,
                            State::Paused | State::Stopped | State::Completed | State::RemoteIdle
                        ))),
        );
        let can_stop = matches!(self.state, State::Running | State::Paused) && remote_can_control;
        w.set_training_can_stop(can_stop);
        w.set_duck_stop_armed(
            can_stop
                && self
                    .stop_armed_until
                    .is_some_and(|until| Instant::now() < until),
        );
        let score_cfg = self.scored_config.as_ref().unwrap_or(&self.config);
        w.set_duck_is_2d(active_is_2d(score_cfg, self.last_curriculum_tier));
        self.sync_pane_tasks(w);
        w.set_duck_task_label(self.config.task.label().into());
        w.set_duck_has_pending_edit(self.pending.is_some());
        w.set_training_error(self.error.as_str().into());
        w.set_training_launcher_label(
            if let Some(remote) = &self.remote {
                format!("Training · {}", remote.host_name)
            } else if busy {
                "Training · Active".into()
            } else {
                "Training · Saved run".into()
            }
            .into(),
        );
        w.set_training_progress(self.completed as f32 / effective_generations.max(1) as f32);
        w.set_training_progress_label(
            if self.state == State::RemoteIdle {
                format!(
                    "Connected to {} · Ready for a new run",
                    self.remote
                        .as_ref()
                        .map_or("remote", |r| r.host_name.as_str())
                )
            } else if matches!(self.state, State::Connecting | State::Reconnecting) {
                format!(
                    "Remote host {}",
                    self.remote.as_ref().map_or("", |r| r.address.as_str())
                )
            } else {
                format!(
                    "Generation {} / {} · Pop {} · Seed {}",
                    self.generation,
                    effective_generations,
                    self.config.population,
                    self.config.seed
                )
            }
            .into(),
        );
        let pop_trend = rolling_pop_exit_trend(&self.history);
        let (phase_label, phase_tone) = phase_badge(
            self.last_phase,
            self.completed,
            self.last_champion_gen,
            self.last_elapsed_seconds,
            self.last_mutation,
            score_cfg,
            pop_trend,
        );
        w.set_duck_phase_badge(phase_label.into());
        w.set_duck_phase_tone(phase_tone);
        let (beh_summary, beh_alert, beh_tone) =
            behavior_summary_and_alert(score_cfg.task, self.last_behavior);
        w.set_duck_behavior_summary(beh_summary.into());
        w.set_duck_behavior_alert(beh_alert.into());
        w.set_duck_behavior_alert_tone(beh_tone);
        w.set_duck_curriculum_badge(
            curriculum_badge(
                &self.config,
                self.last_curriculum_tier,
                self.champ_tier_baseline,
            )
            .into(),
        );
        let displayed_wc = self.displayed_worker_config();
        if !has_active_pool {
            w.set_training_worker_status(
                if self.state == State::Connecting {
                    "Connecting to remote trainer…".into()
                } else if self.state == State::Reconnecting {
                    "Reconnecting to remote trainer…".into()
                } else if self.state == State::RemoteIdle {
                    "0 active workers · Idle".into()
                } else if matches!(
                    self.state,
                    State::Completed | State::Stopped | State::Paused
                ) {
                    format!(
                        "0 active workers · Last generation {:.1} visits/s",
                        self.rate
                    )
                } else if self.rate > 0.0 {
                    format!("{:.1} episodes/s", self.rate)
                } else {
                    "Evaluating cases".into()
                }
                .into(),
            );
            if !busy {
                if let Some(remote) = &self.remote
                    && remote.connected
                    && (remote.last_host_cpu.is_some()
                        || remote.last_host_system != SystemMetrics::default())
                {
                    let idle_snap = WorkerSnapshot {
                        config: displayed_wc,
                        capacity: remote.available_workers.max(1),
                        allowed: 0,
                        active: 0,
                        queued: 0,
                        machine_cpu_percent: remote.last_host_cpu,
                        system: remote.last_host_system,
                        completed_episodes: 0,
                        batch_completed: 0,
                        batch_size: 0,
                        episodes_per_second: self.rate,
                    };
                    self.publish_system(w, &idle_snap);
                } else if matches!(
                    self.state,
                    State::Watching | State::Failed | State::RemoteIdle
                ) || self.system_history.is_empty()
                {
                    w.set_duck_system_visible(false);
                    w.set_duck_system_badge("".into());
                } else {
                    let target_pct = match displayed_wc {
                        WorkerConfig::Auto {
                            target_cpu_percent, ..
                        } => Some(target_cpu_percent),
                        WorkerConfig::Fixed { .. } => None,
                    };
                    w.set_duck_system_visible(true);
                    w.set_duck_system_cpu(0.0);
                    w.set_duck_system_target(target_pct.map_or(-1.0, |p| f32::from(p) / 100.0));
                    w.set_duck_system_tone(0);
                    w.set_duck_system_cpu_label("Workers idle".into());
                    w.set_duck_system_workers_label(
                        format!(
                            "Idle · {}",
                            crate::training_controls::worker_label(displayed_wc)
                        )
                        .into(),
                    );
                    w.set_duck_system_health_label("".into());
                    self.render_sparkline(w, target_pct, false);
                    w.set_duck_system_badge("".into());
                }
            }
        }
        let config = self.pending.as_ref().map(|p| &p.0).unwrap_or(&self.config);
        w.set_duck_edit_status(
            match &self.pending {
                Some((cfg, _))
                    if matches!(self.state, State::Stopped | State::Completed)
                        && cfg.generations > self.completed =>
                {
                    format!("Generations -> {} · Resume to continue", cfg.generations)
                }
                Some((_, g)) => format!("Settings accepted for generation {g}"),
                None if self.remote.as_ref().is_some_and(|r| r.effective_read_only) => {
                    "View-only mode · Switch to Control in header to steer".into()
                }
                None if self.state == State::Watching => {
                    format!("Recorded settings · Generation {}", self.generation)
                }
                None if self.state == State::RemoteIdle => {
                    "No active run · Start a new run from New run".into()
                }
                None if self.completed >= effective_generations => {
                    "Run complete · Raise Generations to continue".into()
                }
                None if self.generation >= effective_generations => {
                    "Scoring the final generation · Raise Generations to extend".into()
                }
                None if self.state == State::Stopped => {
                    "Checkpoint saved · Raise Generations or Resume to edit".into()
                }
                None => format!(
                    "Edits take effect in generation {}",
                    self.generation.max(self.completed) + 1
                ),
            }
            .into(),
        );
        w.set_duck_settings(ModelRc::new(VecModel::from(vec![
            config.population.to_string().into(),
            config.perturbations.to_string().into(),
            format!("{:.3}", config.sigma).into(),
            config.tournament.to_string().into(),
            mix_label(config).into(),
            crate::training_controls::worker_label(displayed_wc).into(),
            config.generations.to_string().into(),
        ])));
        let run_dir = self.source.as_ref().and_then(RunSource::local_dir);
        let remote_addr = self.remote.as_ref().map(|r| r.address.as_str());
        w.set_training_snapshot(serde_json::json!({
            "state": self.state.code(), "run_id": self.id, "run_dir": run_dir, "remote": remote_addr, "generation": self.generation,
            "completed_generations": self.completed, "settings": self.config, "pending": self.pending,
            "best_terms": self.best_terms, "episodes_per_second": self.rate,
        }).to_string().into());
        self.chart(w);
    }

    fn chart(&self, w: &MainWindow) {
        let score_cfg = self.scored_config.as_ref().unwrap_or(&self.config);
        let names = creature_task::term_names(
            score_cfg.task,
            active_is_2d(score_cfg, self.last_curriculum_tier),
        );
        let index = w.get_duck_term().clamp(0, names.len() as i32 - 1) as usize;
        let scoped = self.chart_scope.slice(&self.history);
        let (width, height) = self.plot_size.get();
        let mut plot = plot::build_view(scoped, self.chart_view, index, self.behavior_group, width);
        let tank = score_cfg.task == CreatureTask::ClockTank;
        if tank && self.chart_view == plot::ChartView::Behavior {
            let labels = match self.behavior_group {
                plot::BehaviorGroup::Skills => ["Goal", "Ready", "Power", "Loss"],
                plot::BehaviorGroup::Motor => ["Aim", "Fire", "Grnd", "Air"],
            };
            for (item, label) in plot.legend.iter_mut().zip(labels) {
                item.label = label;
            }
        }
        let sub_label = match self.chart_view {
            plot::ChartView::Behavior => self.behavior_group.label(),
            plot::ChartView::Terms => names[index],
            _ => "",
        };
        let wide = w.get_duck_wide();
        let title = match (tank, self.chart_view, wide) {
            (true, plot::ChartView::Doors, true) => "Success from each side",
            (true, plot::ChartView::Doors, false) => "Sides",
            (true, plot::ChartView::Terms, true) => "Worse side by generation",
            _ => self.chart_view.title(wide),
        };
        let label = if tank && self.chart_view == plot::ChartView::Doors {
            "Sides"
        } else {
            self.chart_view.label()
        };
        w.set_duck_chart_title(title.into());
        w.set_duck_chart_status(
            scoped
                .last()
                .filter(|_| self.chart_view == plot::ChartView::Progress)
                .and_then(plot::progress_status)
                .unwrap_or_default(),
        );
        w.set_duck_chart_view_label(label.into());
        w.set_duck_chart_sub_label(sub_label.into());
        w.set_duck_chart_terms_active(self.chart_view == plot::ChartView::Terms);
        w.set_duck_chart_scope_label(self.chart_scope.label().into());
        let legend: Vec<DuckLegendItem> = plot
            .legend
            .iter()
            .map(|item| DuckLegendItem {
                label: item.label.into(),
                color: slint::Color::from_rgb_u8(item.color[0], item.color[1], item.color[2]),
                dot: item.dot,
            })
            .collect();
        w.set_duck_chart_legend(ModelRc::new(VecModel::from(legend)));
        let fraction = |v: f64| {
            if plot.maximum > 0. {
                (v / plot.maximum) as f32
            } else {
                0.
            }
        };
        let points: Vec<_> = plot
            .summary_points
            .iter()
            .map(|&[best, mean]| TrainingPoint {
                best: fraction(best),
                median: fraction(mean),
            })
            .collect();
        w.set_training_points(ModelRc::new(VecModel::from(points)));
        let scale = slint::ComponentHandle::window(w).scale_factor();
        let (width, height) = ((width * scale).round(), (height * scale).round());
        w.set_duck_plot(if width >= 1. && height >= 1. {
            slint::Image::from_rgba8(plot.image(width as u32, height as u32, scale))
        } else {
            slint::Image::default()
        });
        let mix_markers: Vec<DuckMixMarker> = if plot.maximum > 0. {
            plot.mix_changes
                .iter()
                .map(|(fraction, label)| DuckMixMarker {
                    fraction: *fraction,
                    label: label.as_str().into(),
                })
                .collect()
        } else {
            Vec::new()
        };
        w.set_duck_mix_markers(ModelRc::new(VecModel::from(mix_markers)));
        let zero = !plot.summary_points.is_empty() && plot.maximum <= 0.;
        w.set_duck_chart_zero(zero);
        w.set_duck_chart_empty_text(plot.empty_message.into());
        w.set_duck_plot_top(
            if plot.as_percent {
                plot::percent_scale_label(plot.maximum)
            } else {
                plot::scale_label(plot.maximum)
            }
            .into(),
        );
        w.set_duck_chart_range(
            scoped
                .first()
                .zip(scoped.last())
                .map_or(String::new(), |(first, last)| {
                    format!("G{}–{}", first.generation, last.generation)
                })
                .into(),
        );
        let scored_cases = self.history.last().map_or_else(
            || {
                engine_agent::creature_task::scored_case_count(
                    self.config.task,
                    self.config.cases_per_generation,
                    self.last_curriculum_tier,
                    self.config.auto_curriculum,
                )
                .max(1)
            },
            plot::scored_cases,
        );
        w.set_duck_score_label(
            format!(
                "Leader's worse door · {scored_cases} {}",
                if scored_cases == 1 {
                    "course"
                } else {
                    "courses"
                }
            )
            .into(),
        );
        let terms: Vec<_> = names
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let maximum = self
                    .history
                    .iter()
                    .map(|g| g.best[i].max(g.mean[i]))
                    .fold(1., f64::max);
                DuckScoreTerm {
                    name: (*name).into(),
                    value: self
                        .best_terms
                        .map_or_else(|| "—".into(), |b| number(b[i]))
                        .into(),
                    fraction: self
                        .best_terms
                        .map_or(0., |b| (b[i] / maximum).clamp(0., 1.) as f32),
                }
            })
            .collect();
        w.set_duck_terms(ModelRc::new(VecModel::from(terms)));
    }

    fn worker_status(&mut self, w: &MainWindow) {
        let snapshot = if let Some(workers) = self.workers.clone() {
            workers.snapshot()
        } else if let Some(remote) = &self.remote {
            let Some(ws) = remote.last_worker_snapshot.clone() else {
                return;
            };
            ws
        } else {
            return;
        };
        // A generation runs its training visits, then any robust check.
        let progress = if snapshot.batch_size > 0 {
            format!(
                "{}/{} visits · {} active workers · {:.1} episodes/s",
                snapshot.batch_completed,
                snapshot.batch_size,
                snapshot.active,
                snapshot.episodes_per_second
            )
        } else {
            format!(
                "{} active workers · {:.1} episodes/s",
                snapshot.active, snapshot.episodes_per_second
            )
        };
        if self.last_progress != progress {
            w.set_training_worker_status(progress.as_str().into());
            self.last_progress = progress;
        }
        self.publish_system(w, &snapshot);
    }

    fn render_sparkline(&mut self, w: &MainWindow, target_pct: Option<u8>, force: bool) {
        let scale = slint::ComponentHandle::window(w).scale_factor();
        let (log_w, log_h) = if w.get_duck_xl() {
            (148.0, 34.0)
        } else {
            (114.0, 28.0)
        };
        let spark_w = (log_w * scale).round().max(4.0) as u32;
        let spark_h = (log_h * scale).round().max(4.0) as u32;
        let spark_key = (spark_w, spark_h, target_pct);
        if force || self.last_sparkline_key != spark_key {
            self.last_sparkline_key = spark_key;
            let samples: Vec<_> = self.system_history.iter().copied().collect();
            let target_frac = target_pct.map(|p| f32::from(p) / 100.0);
            w.set_duck_system_sparkline(slint::Image::from_rgba8(plot::system_sparkline(
                &samples,
                target_frac,
                spark_w,
                spark_h,
                scale,
            )));
        }
    }

    fn dashboard_backend(&self) -> DashboardBackend {
        match &self.remote {
            Some(remote) => DashboardBackend::Remote(remote.handle.clone()),
            None => DashboardBackend::Local,
        }
    }

    fn live_queue_telemetry(&self) -> LiveQueueTelemetry {
        let Some(remote) = &self.remote else {
            return LiveQueueTelemetry::default();
        };
        let watching_managed = remote
            .active_run()
            .is_none_or(|r| r.is_managed || r.is_live);
        if !watching_managed {
            return LiveQueueTelemetry::default();
        }
        let is_paused = matches!(self.state, State::Paused | State::Pausing);
        let scoring_generation = matches!(
            self.state,
            State::Running | State::Pausing | State::Stopping
        )
        .then_some(self.generation)
        .filter(|&g| g > 0);
        let Some(ws) = &remote.last_worker_snapshot else {
            return LiveQueueTelemetry {
                is_paused,
                scoring_generation,
                ..Default::default()
            };
        };
        let batch_percent = (ws.batch_size > 0).then(|| {
            ((ws.batch_completed.min(ws.batch_size) * 100) / ws.batch_size).min(100) as u8
        });
        let remaining = ws.batch_size.saturating_sub(ws.batch_completed);
        let eta_seconds = (remaining > 0 && ws.episodes_per_second >= 0.25)
            .then(|| ((remaining as f64 / ws.episodes_per_second).ceil() as u32).max(1));
        LiveQueueTelemetry {
            is_paused,
            scoring_generation,
            batch_percent,
            eta_seconds,
            active_workers: ws.active,
            allowed_workers: ws.allowed,
            episodes_per_second_tenths: (ws.episodes_per_second.max(0.0) * 10.0).round() as u32,
        }
    }

    fn close_runs_dash(&mut self, w: &MainWindow) {
        if self.runs_dash.open {
            self.runs_dash.set_open(false);
            self.runs_dash.publish_counts(w);
            w.set_duck_hover_tip("".into());
        }
    }

    fn open_run_at(&mut self, w: &MainWindow, index: usize) -> Result<(), String> {
        let Some(name) = self.runs_dash.run_name_at(index).map(str::to_string) else {
            return Ok(());
        };
        self.open_run_by_name(w, name)
    }

    fn open_run_by_name(&mut self, w: &MainWindow, name: String) -> Result<(), String> {
        if let Some(remote) = &self.remote {
            remote.handle.select_run(name)?;
            self.close_runs_dash(w);
            w.set_training_focus(if w.get_training_preview_mode() == 2 {
                5
            } else {
                4
            });
            self.error.clear();
            self.resume_playback(w);
            self.play(w);
            return Ok(());
        }
        let Some(dir) = self.runs_dash.local_dir_for(&name).map(PathBuf::from) else {
            return Err(format!("Local run '{name}' directory not found"));
        };
        let already_active = self
            .source
            .as_ref()
            .and_then(RunSource::local_dir)
            .is_some_and(|cur| {
                let ca = std::fs::canonicalize(cur).unwrap_or_else(|_| cur.to_path_buf());
                let cb = std::fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
                ca == cb
            });
        if already_active {
            self.close_runs_dash(w);
            w.set_training_focus(if w.get_training_preview_mode() == 2 {
                5
            } else {
                4
            });
            self.resume_playback(w);
            self.play(w);
            return Ok(());
        }
        let (record, history) = Trainer::read_replay(&dir, None)?;
        self.close_runs_dash(w);
        self.reset(w, record.config.clone());
        self.source = Some(RunSource::Local(dir));
        self.set_history(history);
        self.event(w, Event::Finished(Box::new(record)));
        self.state = State::Watching;
        w.set_training_preview_mode(2);
        w.set_training_focus(5);
        Ok(())
    }

    fn launch_run_pair_compare(&mut self, w: &MainWindow, pair: LoadedRunPair) {
        self.close_runs_dash(w);
        if self.insights.open {
            self.insights.open = false;
            self.insights.publish(w);
        }
        w.set_duck_steering(false);
        if let Some(existing) = self.compare.take() {
            let (return_mode, original) = existing.into_restore();
            w.set_training_preview_mode(return_mode);
            self.playing = original;
        }
        let return_mode = w.get_training_preview_mode();
        let left_short = short_label(&pair.a_name);
        let right_short = short_label(&pair.b_name);
        self.smb_rom_cache = None;
        self.compare = Some(CompareMode::ArchetypePair {
            left_heading: format!("{left_short} G{}", pair.a_gen),
            left_label: pair.a_name,
            left_gen: pair.a_gen,
            left_genome: pair.a_genome,
            right_heading: format!("{right_short} G{}", pair.b_gen),
            right_label: pair.b_name,
            right_gen: pair.b_gen,
            right_genome: pair.b_genome,
            case: pair.case,
            rom_identity: pair.rom_identity,
            return_mode,
            original: std::mem::take(&mut self.playing),
        });
        self.paired_nav = None;
        w.set_training_preview_mode(1);
        w.set_training_focus(4);
        self.resume_playback(w);
        self.sync_compare_properties(w);
        self.play(w);
        self.publish(w);
    }

    fn publish_system(&mut self, w: &MainWindow, s: &WorkerSnapshot) {
        let target_pct = match s.config {
            WorkerConfig::Auto {
                target_cpu_percent, ..
            } => Some(target_cpu_percent),
            WorkerConfig::Fixed { .. } => None,
        };
        let cpu_frac = s
            .machine_cpu_percent
            .map(|p| (p as f32 / 100.0).clamp(0.0, 1.0));
        let worker_frac = (s.active as f32 / s.capacity.max(1) as f32).clamp(0.0, 1.0);
        let sampled_new = self
            .last_system_sample
            .is_none_or(|last| last.elapsed() >= SYSTEM_SAMPLE_PERIOD);
        if sampled_new {
            if self.system_history.len() >= SYSTEM_HISTORY_LEN {
                self.system_history.pop_front();
            }
            self.system_history.push_back((cpu_frac, worker_frac));
            self.last_system_sample = Some(Instant::now());
        }
        self.render_sparkline(w, target_pct, sampled_new);
        let tone = match s.machine_cpu_percent {
            Some(p) if p >= 90.0 => 2,
            Some(p) if p >= 75.0 => 1,
            _ => 0,
        };
        let cpu_bar = (cpu_frac.unwrap_or(0.0) * 100.0).round() as u8;
        let cpu_label = match s.machine_cpu_percent {
            Some(p) => format!("CPU {p:.0}%"),
            None => "CPU —".into(),
        };
        let workers_label = format!(
            "W {}/{} · {}",
            s.active,
            s.capacity,
            crate::training_controls::worker_label(s.config)
        );
        let health_label = format_system_health(s.system);
        let badge = format_system_badge(s);
        let key = format!(
            "{cpu_bar}|{tone}|{target_pct:?}|{cpu_label}|{workers_label}|{health_label}|{badge}"
        );
        if self.last_system_key != key {
            self.last_system_key = key;
            w.set_duck_system_visible(true);
            w.set_duck_system_cpu(cpu_frac.unwrap_or(0.0));
            w.set_duck_system_target(target_pct.map_or(-1.0, |p| f32::from(p) / 100.0));
            w.set_duck_system_tone(tone);
            w.set_duck_system_cpu_label(cpu_label.into());
            w.set_duck_system_workers_label(workers_label.into());
            w.set_duck_system_health_label(health_label.into());
            w.set_duck_system_badge(badge.into());
        }
    }
}

fn local_state_to_remote(state: State) -> RemoteRunState {
    match state {
        State::Starting | State::Running => RemoteRunState::Running,
        State::Pausing => RemoteRunState::Pausing,
        State::Paused => RemoteRunState::Paused,
        State::Stopping => RemoteRunState::Stopping,
        State::Stopped | State::Watching => RemoteRunState::Stopped,
        State::Completed => RemoteRunState::Completed,
        State::Failed => RemoteRunState::Failed,
        State::Connecting | State::Reconnecting | State::RemoteIdle => RemoteRunState::Idle,
    }
}

fn active_is_2d(config: &TrainerConfig, active_tier: Option<u8>) -> bool {
    if config.task != CreatureTask::ClockDuck {
        return false;
    }
    if config.auto_curriculum {
        let tier = active_tier
            .or_else(|| config.case_mix.first().and_then(|p| p.curriculum_tier()))
            .unwrap_or(0);
        Pattern::from_tier(tier).is_some_and(Pattern::is_2d)
    } else {
        !config.case_mix.is_empty() && config.case_mix.iter().all(|p| p.is_2d())
    }
}

fn is_tiered_duck_config(config: &TrainerConfig) -> bool {
    config.task == CreatureTask::ClockDuck
        && (config.auto_curriculum
            || (!config.case_mix.is_empty()
                && config
                    .case_mix
                    .iter()
                    .all(|p| p.curriculum_tier().is_some())))
}

fn short_tier_name(task: CreatureTask, tier: u8) -> &'static str {
    match task {
        CreatureTask::ClockDuck => match tier {
            0 => "Steps",
            1 => "Overhangs",
            2 => "Forks",
            3 => "Parkour 2D",
            4 => "Dense 2D",
            _ => "Tanks",
        },
        CreatureTask::ClockCrow => match tier {
            0 => "Flight",
            1 => "Perches",
            2 => "Digits",
            _ => "Forage",
        },
        CreatureTask::ClockTank => engine_common::ClockTankCoursePattern::from_tier(tier)
            .map_or("Tank", |pattern| pattern.label()),
        CreatureTask::Spaceling => match tier {
            0 => "Footing",
            1 => "Gaps",
            2 => "Jetpack",
            3 => "Recovery",
            _ => "Carry",
        },
        CreatureTask::SpacewarsShip => match tier {
            0 => "Flight",
            1 => "Terrain",
            2 => "Landing",
            3 => "Gunnery",
            _ => "Dogfight",
        },
        CreatureTask::NesFalling => match tier {
            0 => "30s",
            1 => "45s",
            2 => "Night",
            _ => "60s",
        },
        CreatureTask::NesSmb => NesSmbCoursePattern::from_tier(tier)
            .unwrap_or(NesSmbCoursePattern::SmbFullGame)
            .short_label(),
        CreatureTask::NesSmbGym => NesSmbGymCoursePattern::from_tier(tier)
            .unwrap_or(NesSmbGymCoursePattern::GymRealSlices)
            .short_label(),
        CreatureTask::NesContra => NesContraCoursePattern::from_tier(tier)
            .unwrap_or(NesContraCoursePattern::ContraFullGame)
            .short_label(),
        CreatureTask::NesSmb2 => NesSmb2CoursePattern::from_tier(tier)
            .unwrap_or(NesSmb2CoursePattern::Smb2FullGame)
            .short_label(),
        CreatureTask::NesBubbleBobble => NesBubbleBobbleCoursePattern::from_tier(tier)
            .unwrap_or(NesBubbleBobbleCoursePattern::BbFullRun)
            .short_label(),
        CreatureTask::NesSmb3 => NesSmb3CoursePattern::from_tier(tier)
            .unwrap_or(NesSmb3CoursePattern::Smb3FullGame)
            .short_label(),
        CreatureTask::NesLifeForce => NesLifeForceCoursePattern::from_tier(tier)
            .unwrap_or(NesLifeForceCoursePattern::LfFullCoop)
            .short_label(),
    }
}

fn format_gen_pace(seconds: f64) -> String {
    if !seconds.is_finite() || seconds <= 0.0 {
        return String::new();
    }
    if seconds < 10.0 {
        format!("{seconds:.1}s/gen")
    } else if seconds < 120.0 {
        format!("{seconds:.0}s/gen")
    } else {
        let total = seconds.round() as u64;
        format!("{}m{:02}s/gen", total / 60, total % 60)
    }
}

/// Signed change in population worse-door exit percentage between the recent
/// half and preceding half of the current curriculum tier (up to 25 gens each).
fn rolling_pop_exit_trend(history: &[Trend]) -> Option<f64> {
    let segment = plot::ChartScope::CurrentTier.slice(history);
    if segment.len() < 10 {
        return None;
    }
    let half = (segment.len() / 2).min(25);
    let recent = &segment[segment.len() - half..];
    let prior = &segment[segment.len() - 2 * half..segment.len() - half];
    let rate = |slice: &[Trend]| {
        slice
            .iter()
            .map(|g| g.mean[0] / plot::scored_cases(g) as f64 * 100.0)
            .sum::<f64>()
            / slice.len() as f64
    };
    Some(rate(recent) - rate(prior))
}

fn behavior_summary_and_alert(
    task: CreatureTask,
    behavior: Option<GenerationBehavior>,
) -> (String, String, i32) {
    let Some(b) = behavior else {
        return (String::new(), String::new(), 0);
    };
    let summary = match task {
        CreatureTask::ClockDuck => {
            let wj = if b.wall_jumps_per_visit >= 0.05 {
                format!(" · WJ {:.1}", b.wall_jumps_per_visit)
            } else {
                String::new()
            };
            let ws = if b.wall_slide_fraction >= 0.005 {
                format!(" · WS {:.0}%", b.wall_slide_fraction * 100.0)
            } else {
                String::new()
            };
            let bk = if b.blast_knocks_per_visit >= 0.05 {
                format!(" · BK {:.1}", b.blast_knocks_per_visit)
            } else {
                String::new()
            };
            format!(
                "Pop · Run {:.0}% · Jmp {:.1}/s ({:.0}%g) · Ledge {:.0}%{wj}{ws}{bk} · Goal {:.0}% · Fall {:.0}%",
                b.run_fraction * 100.0,
                b.jump_press_hz,
                b.grounded_jump_fraction * 100.0,
                b.ledge_fraction * 100.0,
                b.goal_push_fraction * 100.0,
                b.fall_fraction * 100.0,
            )
        }
        CreatureTask::ClockCrow => format!(
            "Pop · Flap {:.1}/s ({:.0}%g) · Flight {:.0}% · Peck {:.0}% · Goal {:.0}%",
            b.jump_press_hz,
            b.grounded_jump_fraction * 100.0,
            b.ledge_fraction * 100.0,
            b.dive_fraction * 100.0,
            b.goal_push_fraction * 100.0,
        ),
        CreatureTask::ClockTank if let Some([l, r]) = b.tank => {
            let patrols = l.patrols + r.patrols;
            let armed = l.armed_visits + r.armed_visits;
            let mut text = "Pop".to_owned();
            if patrols > 0 {
                text += &format!(
                    " · Patrols {}/{patrols}",
                    l.completed_patrols + r.completed_patrols
                );
            }
            if armed > 0 {
                text += &format!(" · Kills {}/{armed}", l.kills + r.kills);
            }
            format!(
                "{text} · Self {:.1} HP/visit · Rolls {}",
                (l.self_damage + r.self_damage) / f64::from((patrols + armed).max(1)),
                l.rollovers + r.rollovers
            )
        }
        CreatureTask::ClockTank => format!(
            "Pop · Fire {:.1}/s · Aim {:.0}% · Pwr {:.0}% · Ready {:.0}% · KO {:.0}%",
            b.jump_press_hz,
            b.run_fraction * 100.0,
            b.dive_fraction * 100.0,
            b.ledge_fraction * 100.0,
            b.fall_fraction * 100.0,
        ),
        CreatureTask::Spaceling => format!(
            "Pop · Jmp {:.1}/s ({:.0}%g) · Air {:.0}% · Knock {:.0}% · Goal {:.0}% · Fall {:.0}%",
            b.jump_press_hz,
            b.grounded_jump_fraction * 100.0,
            b.airborne_fraction * 100.0,
            b.ledge_fraction * 100.0,
            b.goal_push_fraction * 100.0,
            b.fall_fraction * 100.0,
        ),
        CreatureTask::SpacewarsShip => format!(
            "Pop · Thr {:.0}% · Brk {:.0}% · Fire {:.0}% · Swp {:.0}% · Goal {:.0}% · Loss {:.0}%",
            b.jump_fraction * 100.0,
            b.run_fraction * 100.0,
            b.dive_fraction * 100.0,
            b.ledge_fraction * 100.0,
            b.goal_push_fraction * 100.0,
            b.fall_fraction * 100.0,
        ),
        CreatureTask::NesFalling => format!(
            "Pop · Steer {:.0}% · Invuln {:.0}% · Deaths {:.0}%",
            b.goal_push_fraction * 100.0,
            b.ledge_fraction * 100.0,
            b.fall_fraction * 100.0,
        ),
        CreatureTask::NesSmb => format!(
            "Pop · Run {:.0}% · Jmp {:.1}/s ({:.1}/v, {:.0}%g) · L {:.0}% · Air {:.0}% · Deaths {:.0}%",
            b.run_fraction * 100.0,
            b.jump_press_hz,
            b.jumps_per_visit,
            b.grounded_jump_fraction * 100.0,
            b.left_move_fraction * 100.0,
            b.airborne_fraction * 100.0,
            b.fall_fraction * 100.0,
        ),
        CreatureTask::NesSmbGym => format!(
            "Pop · Run {:.0}% · Jmp {:.1}/s ({:.1}/v, {:.0}%g) · L {:.0}% · Goal {:.0}% · Deaths {:.0}%",
            b.run_fraction * 100.0,
            b.jump_press_hz,
            b.jumps_per_visit,
            b.grounded_jump_fraction * 100.0,
            b.left_move_fraction * 100.0,
            b.goal_push_fraction * 100.0,
            b.fall_fraction * 100.0,
        ),
        CreatureTask::NesContra => format!(
            "Pop · Fire {:.0}% · Aim {:.0}% · Jmp {:.1}/s · Wpn {:.0}% · Goal {:.0}% · Deaths {:.0}%",
            b.run_fraction * 100.0,
            b.dive_fraction * 100.0,
            b.jump_press_hz,
            b.ledge_fraction * 100.0,
            b.goal_push_fraction * 100.0,
            b.fall_fraction * 100.0,
        ),
        CreatureTask::NesSmb2 => format!(
            "Pop · Act {:.0}% · Jmp {:.1}/s ({:.0}%g) · Carry {:.0}% · Goal {:.0}% · Deaths {:.0}%",
            b.run_fraction * 100.0,
            b.jump_press_hz,
            b.grounded_jump_fraction * 100.0,
            b.ledge_fraction * 100.0,
            b.goal_push_fraction * 100.0,
            b.fall_fraction * 100.0,
        ),
        CreatureTask::NesBubbleBobble => format!(
            "Pop · Blow {:.0}% · Jmp {:.1}/s ({:.0}%g) · Bub {:.0}% · Goal {:.0}% · Deaths {:.0}%",
            b.run_fraction * 100.0,
            b.jump_press_hz,
            b.grounded_jump_fraction * 100.0,
            b.ledge_fraction * 100.0,
            b.goal_push_fraction * 100.0,
            b.fall_fraction * 100.0,
        ),
        CreatureTask::NesSmb3 => format!(
            "Pop · Run/B {:.0}% · Jmp {:.1}/s ({:.0}%g) · Suit {:.0}% · Goal {:.0}% · Deaths {:.0}%",
            b.run_fraction * 100.0,
            b.jump_press_hz,
            b.grounded_jump_fraction * 100.0,
            b.ledge_fraction * 100.0,
            b.goal_push_fraction * 100.0,
            b.fall_fraction * 100.0,
        ),
        CreatureTask::NesLifeForce => format!(
            "Pop · Fire {:.0}% · Pwr {:.0}% · Armed {:.0}% · Goal {:.0}% · Deaths {:.0}%",
            b.jump_fraction * 100.0,
            b.run_fraction * 100.0,
            b.ledge_fraction * 100.0,
            b.goal_push_fraction * 100.0,
            b.fall_fraction * 100.0,
        ),
    };
    let (alert, tone) = if task == CreatureTask::ClockDuck && b.dive_fraction >= 0.95 {
        (format!("Dive {:.0}% latched", b.dive_fraction * 100.0), 2)
    } else if task == CreatureTask::ClockTank && b.jump_fraction >= 0.90 {
        (format!("Fire {:.0}% held", b.jump_fraction * 100.0), 1)
    } else if !matches!(
        task,
        CreatureTask::SpacewarsShip | CreatureTask::NesLifeForce
    ) && b.jump_fraction >= 0.90
    {
        (format!("Jump {:.0}% held", b.jump_fraction * 100.0), 1)
    } else if b.fall_fraction >= 0.50 {
        let label = if matches!(task, CreatureTask::SpacewarsShip | CreatureTask::ClockTank) {
            "Losses"
        } else {
            "Falls"
        };
        (format!("{label} {:.0}%", b.fall_fraction * 100.0), 1)
    } else {
        (String::new(), 0)
    };
    (summary, alert, tone)
}

fn phase_badge(
    phase: Option<Phase>,
    completed: u32,
    champion_gen: Option<u32>,
    elapsed_seconds: f64,
    mutation: Option<Mutation>,
    config: &TrainerConfig,
    pop_trend: Option<f64>,
) -> (String, i32) {
    let (Some(phase), true) = (phase, completed > 0) else {
        return (String::new(), 0);
    };
    let stale = completed.saturating_sub(champion_gen.unwrap_or(completed));
    let pace = format_gen_pace(elapsed_seconds);
    let raised_mut = mutation.filter(|m| m.perturbations > config.perturbations);
    let mut parts = Vec::with_capacity(4);
    let tone = match phase {
        Phase::Normal => {
            if stale == 0 {
                parts.push("New champ".into());
            } else {
                parts.push(format!("Normal · +{stale}g"));
            }
            0
        }
        Phase::Plateau => {
            parts.push(format!("Plateau {stale}g"));
            if let Some(delta) = pop_trend.filter(|d| d.abs() >= 1.0) {
                parts.push(format!("Pop {delta:+.0}%"));
            }
            if let Some(m) = raised_mut {
                parts.push(format!("mut {}", m.perturbations));
            }
            1
        }
        Phase::Stuck => {
            parts.push(format!("Stuck {stale}g"));
            if let Some(delta) = pop_trend.filter(|d| d.abs() >= 1.0) {
                parts.push(format!("Pop {delta:+.0}%"));
            }
            if let Some(m) = raised_mut {
                parts.push(format!("mut {}", m.perturbations));
            }
            2
        }
        Phase::Recovery => {
            parts.push("Recovery".into());
            3
        }
    };
    if !pace.is_empty() {
        parts.push(pace);
    }
    (parts.join(" · "), tone)
}

fn curriculum_badge(
    config: &TrainerConfig,
    active_tier: Option<u8>,
    baseline: Option<(u8, usize, Fitness)>,
) -> String {
    let task = config.task;
    let prefix = match task {
        CreatureTask::ClockDuck if active_is_2d(config, active_tier) => "2D",
        CreatureTask::ClockDuck => "Duck",
        CreatureTask::ClockCrow => "Crow",
        CreatureTask::ClockTank => "Tank",
        CreatureTask::Spaceling => "Spaceling",
        CreatureTask::SpacewarsShip => "Ship",
        CreatureTask::NesFalling => "Falling",
        CreatureTask::NesSmb => "SMB",
        CreatureTask::NesSmbGym => "SMB Gym",
        CreatureTask::NesContra => "Contra",
        CreatureTask::NesSmb2 => "SMB2",
        CreatureTask::NesBubbleBobble => "BubBob",
        CreatureTask::NesSmb3 => "SMB3",
        CreatureTask::NesLifeForce => "LF",
    };
    let max_tier = (task.tier_count() - 1) as u8;
    if config.auto_curriculum {
        let tier = active_tier
            .or_else(|| config.case_mix.first().and_then(|p| p.curriculum_tier()))
            .unwrap_or(0)
            .min(max_tier);
        let name = short_tier_name(task, tier);
        if tier >= max_tier {
            return format!("{prefix} Auto · T{tier} {name} (max)");
        }
        if let Some((base_tier, base_cases, fitness)) = baseline
            && base_tier == tier
            && base_cases == config.cases_per_generation
        {
            let gate = CurriculumThresholds::new(task, tier, base_cases);
            let next = tier + 1;
            let remaining = if !gate.primary_met(&fitness) {
                format!(
                    "{}/{} for T{next}",
                    fitness.worse.exits, gate.primary_needed
                )
            } else if !gate.review_met(&fitness) {
                format!("review blocks T{next}")
            } else {
                format!("T{next} exam required")
            };
            return format!("{prefix} Auto · T{tier} {name} ({remaining})");
        }
        return format!("{prefix} Auto · T{tier} {name}");
    }
    if matches!(
        task,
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
            | CreatureTask::NesLifeForce
    ) || is_tiered_duck_config(config)
    {
        if config.case_mix.len() == 1
            && let Some(tier) = config.case_mix[0].curriculum_tier()
        {
            return format!("{prefix} · T{tier} {}", short_tier_name(task, tier));
        }
        return format!("{prefix} · Custom");
    }
    String::new()
}

fn format_system_health(sys: SystemMetrics) -> String {
    let mut parts = Vec::with_capacity(3);
    if let Some(load) = sys.load_1m {
        parts.push(format!("L {load:.1}"));
    }
    if let Some(used_mib) = sys.mem_used_mib {
        if used_mib >= 1024 {
            parts.push(format!("{:.1}G", used_mib as f64 / 1024.0));
        } else {
            parts.push(format!("{used_mib}M"));
        }
    }
    if let Some(temp) = sys.temp_celsius {
        parts.push(format!("{temp:.0}°C"));
    }
    parts.join(" · ")
}

fn format_system_badge(s: &WorkerSnapshot) -> String {
    match (s.machine_cpu_percent, s.system.temp_celsius) {
        (Some(cpu), Some(temp)) => {
            format!(
                "CPU {cpu:.0}% · W {}/{} · {temp:.0}°C",
                s.active, s.capacity
            )
        }
        (Some(cpu), None) => format!("CPU {cpu:.0}% · W {}/{}", s.active, s.capacity),
        (None, _) => format!("W {}/{}", s.active, s.capacity),
    }
}

/// The generation leader's exits by door, and the worse door of the
/// champion's robust check.
fn door_caption(record: &GenerationSummary) -> String {
    let [left, right] = record.door_exits;
    let worse = record.champion.fitness.worse;
    let is_2d = active_is_2d(&record.config, record.curriculum_tier);
    let expected_exits = left[1]
        .max(right[1])
        .max(1)
        .min(record.config.cases_per_generation.max(1) as u32);
    let complete_batch = worse.exits > 0
        && worse.exits >= expected_exits
        && (worse.crossings == 0 || worse.crossings == worse.exits * 3)
        && worse.gaps == 0
        && worse.gap_reached == 0
        && worse.progress == 0;
    let (cross_word, gap_word) = match record.config.task {
        CreatureTask::ClockCrow => ("stops", "milestones"),
        CreatureTask::ClockTank => {
            return format!(
                "Success L {}/{} · R {}/{} · Champ G{} · Success {} · Milestones {}",
                left[0],
                left[1],
                right[0],
                right[1],
                record.champion.generation,
                worse.exits,
                worse.crossings
            );
        }
        CreatureTask::Spaceling => ("legs", "obstacles"),
        CreatureTask::SpacewarsShip => ("goals", "legs"),
        CreatureTask::NesFalling => ("stages", "coins"),
        CreatureTask::NesSmb => ("zones", "segments"),
        CreatureTask::NesSmbGym => ("zones", "segments"),
        CreatureTask::NesContra => ("zones", "segments"),
        CreatureTask::NesSmb2 => ("zones", "segments"),
        CreatureTask::NesBubbleBobble => ("zones", "clears"),
        CreatureTask::NesSmb3 => ("zones", "segments"),
        CreatureTask::NesLifeForce => ("zones", "segments"),
        CreatureTask::ClockDuck if is_2d => ("waypoints", "hops"),
        CreatureTask::ClockDuck => ("crossings", "gaps"),
    };
    let score = if complete_batch {
        format!("{} exits, {} tick score", worse.exits, worse.ticks)
    } else if worse.crossings == 0 {
        if record.config.task == CreatureTask::NesSmbGym && worse.gaps == 0 && worse.progress > 0 {
            let unfinished = expected_exits.saturating_sub(worse.exits).max(1);
            let pct = (f64::from(worse.progress) / (f64::from(unfinished) * 10.0)).min(99.9);
            format!("{} exits, {pct:.0}% leg", worse.exits)
        } else {
            format!("{} exits, {} {gap_word}", worse.exits, worse.gaps)
        }
    } else {
        format!("{} exits, {} {cross_word}", worse.exits, worse.crossings)
    };
    format!(
        "Exits L {}/{} · R {}/{} · Champ G{}: {score}",
        left[0], left[1], right[0], right[1], record.champion.generation
    )
}

fn number(x: f64) -> String {
    if x.abs() >= 100. || (x - x.round()).abs() < 0.005 {
        format!("{x:.0}")
    } else {
        format!("{x:.2}")
    }
}

fn mix_label(config: &TrainerConfig) -> String {
    if config.auto_curriculum {
        let fallback = match config.task {
            CreatureTask::ClockDuck => "Steps (2D T0)",
            CreatureTask::ClockCrow => "Flight (T0)",
            CreatureTask::ClockTank => "Patrol (T0)",
            CreatureTask::Spaceling => "Footing (T0)",
            CreatureTask::SpacewarsShip => "Flight (T0)",
            CreatureTask::NesFalling => "Falling 30s (T0)",
            CreatureTask::NesSmb => "SMB 1-1 (T0)",
            CreatureTask::NesSmbGym => "SMB Gym Basics (T0)",
            CreatureTask::NesContra => "Jungle (T0)",
            CreatureTask::NesSmb2 => "SMB2 1-1 (T0)",
            CreatureTask::NesBubbleBobble => "Round 1 (T0)",
            CreatureTask::NesSmb3 => "SMB3 1-1 (T0)",
            CreatureTask::NesLifeForce => "Stage 1 (T0)",
        };
        let prefix = match config.task {
            CreatureTask::ClockDuck => "2D Auto",
            CreatureTask::ClockCrow => "Crow Auto",
            CreatureTask::ClockTank => "Tank Auto",
            CreatureTask::Spaceling => "Spaceling Auto",
            CreatureTask::SpacewarsShip => "Ship Auto",
            CreatureTask::NesFalling => "Falling Auto",
            CreatureTask::NesSmb => "SMB Auto",
            CreatureTask::NesSmbGym => "Gym Auto",
            CreatureTask::NesContra => "Contra Auto",
            CreatureTask::NesSmb2 => "SMB2 Auto",
            CreatureTask::NesBubbleBobble => "BubBob Auto",
            CreatureTask::NesSmb3 => "SMB3 Auto",
            CreatureTask::NesLifeForce => "LF Auto",
        };
        let tier = config.case_mix.first().map_or(fallback, |p| p.label());
        return format!("{prefix} · {tier}");
    }
    let patterns = &config.case_mix;
    if config.task == CreatureTask::ClockCrow {
        if patterns.len() == engine_common::ClockCrowCoursePattern::ALL.len() {
            return "All Crow courses".into();
        }
        return patterns
            .iter()
            .map(|p| p.label())
            .collect::<Vec<_>>()
            .join(" + ");
    }
    if config.task == CreatureTask::ClockTank {
        if patterns.len() == engine_common::ClockTankCoursePattern::ALL.len() {
            return "All Tank courses".into();
        }
        return patterns
            .iter()
            .map(|p| p.label())
            .collect::<Vec<_>>()
            .join(" + ");
    }
    if config.task == CreatureTask::Spaceling {
        if patterns.len() == SpacelingCoursePattern::ALL.len() {
            return "All Spaceling courses".into();
        }
        return patterns
            .iter()
            .map(|p| p.label())
            .collect::<Vec<_>>()
            .join(" + ");
    }
    if config.task == CreatureTask::SpacewarsShip {
        if patterns.len() == SpacewarsShipCoursePattern::ALL.len() {
            return "All Ship courses".into();
        }
        return patterns
            .iter()
            .map(|p| p.label())
            .collect::<Vec<_>>()
            .join(" + ");
    }
    if config.task == CreatureTask::NesFalling {
        if patterns.len() == NesFallingCoursePattern::ALL.len() {
            return "All Falling modes".into();
        }
        return patterns
            .iter()
            .map(|p| p.label())
            .collect::<Vec<_>>()
            .join(" + ");
    }
    if config.task == CreatureTask::NesSmb {
        if patterns.len() == NesSmbCoursePattern::ALL.len() {
            return "All SMB stages".into();
        }
        return patterns
            .iter()
            .map(|p| p.label())
            .collect::<Vec<_>>()
            .join(" + ");
    }
    if config.task == CreatureTask::NesSmbGym {
        if patterns.len() == NesSmbGymCoursePattern::ALL.len() {
            return "All SMB Gym tiers".into();
        }
        return patterns
            .iter()
            .map(|p| p.label())
            .collect::<Vec<_>>()
            .join(" + ");
    }
    if config.task == CreatureTask::NesContra {
        if patterns.len() == NesContraCoursePattern::ALL.len() {
            return "All Contra stages".into();
        }
        return patterns
            .iter()
            .map(|p| p.label())
            .collect::<Vec<_>>()
            .join(" + ");
    }
    if config.task == CreatureTask::NesSmb2 {
        if patterns.len() == NesSmb2CoursePattern::ALL.len() {
            return "All SMB2 stages".into();
        }
        return patterns
            .iter()
            .map(|p| p.label())
            .collect::<Vec<_>>()
            .join(" + ");
    }
    if config.task == CreatureTask::NesBubbleBobble {
        if patterns.len() == NesBubbleBobbleCoursePattern::ALL.len() {
            return "All Bubble Bobble rounds".into();
        }
        return patterns
            .iter()
            .map(|p| p.label())
            .collect::<Vec<_>>()
            .join(" + ");
    }
    if config.task == CreatureTask::NesSmb3 {
        if patterns.len() == NesSmb3CoursePattern::ALL.len() {
            return "All SMB3 worlds".into();
        }
        return patterns
            .iter()
            .map(|p| p.label())
            .collect::<Vec<_>>()
            .join(" + ");
    }
    if config.task == CreatureTask::NesLifeForce {
        if patterns.len() == NesLifeForceCoursePattern::ALL.len() {
            return "All Life Force stages".into();
        }
        return patterns
            .iter()
            .map(|p| p.label())
            .collect::<Vec<_>>()
            .join(" + ");
    }
    let legacy: Vec<CoursePattern> = Pattern::LEGACY
        .iter()
        .copied()
        .map(CoursePattern::ClockDuck)
        .collect();
    if patterns.len() == PATTERNS.len() {
        "All courses".into()
    } else if patterns.as_slice() == legacy.as_slice() {
        "All 1D courses".into()
    } else {
        patterns
            .iter()
            .map(|p| p.label())
            .collect::<Vec<_>>()
            .join(" + ")
    }
}

fn adjust(config: &mut TrainerConfig, field: usize, direction: i32, min_generations: u32) {
    fn next<T: Copy + PartialOrd>(old: T, choices: &[T], dir: i32) -> T {
        if dir > 0 {
            *choices.iter().find(|v| **v > old).unwrap_or(&choices[0])
        } else {
            *choices
                .iter()
                .rev()
                .find(|v| **v < old)
                .unwrap_or(choices.last().unwrap())
        }
    }
    match field {
        0 => {
            config.population = next(
                config.population,
                &[4, 8, 16, 24, 32, 50, 64, 100, 128],
                direction,
            )
        }
        1 => {
            config.perturbations = next(
                config.perturbations,
                &[25, 50, 100, 200, 300, 500, 1000, 2000],
                direction,
            )
        }
        2 => {
            config.sigma = next(
                config.sigma,
                &[0.01, 0.02, 0.05, 0.08, 0.1, 0.2, 0.5],
                direction,
            )
        }
        3 => config.tournament = next(config.tournament, &[1, 2, 3, 4, 6, 8], direction),
        4 => match config.task {
            CreatureTask::ClockDuck => {
                // Choices: 0 = All 1D, 1..=PATTERNS.len() = single pattern, last = 2D Auto Curriculum.
                let auto_index = PATTERNS.len() as i32 + 1;
                let total = auto_index + 1;
                let i = if config.auto_curriculum {
                    auto_index
                } else if config.case_mix.len() == 1 {
                    1 + PATTERNS
                        .iter()
                        .position(|p| {
                            Some(&CoursePattern::ClockDuck(*p)) == config.case_mix.first()
                        })
                        .unwrap_or(0) as i32
                } else {
                    0
                };
                let new = (i + direction).rem_euclid(total);
                if new == auto_index {
                    config.auto_curriculum = true;
                    config.case_mix = vec![CoursePattern::ClockDuck(Pattern::Steps)];
                } else {
                    config.auto_curriculum = false;
                    config.case_mix = if new == 0 {
                        Pattern::LEGACY
                            .iter()
                            .copied()
                            .map(CoursePattern::ClockDuck)
                            .collect()
                    } else {
                        vec![CoursePattern::ClockDuck(PATTERNS[(new - 1) as usize])]
                    };
                }
            }
            CreatureTask::ClockCrow => {
                let all = engine_common::ClockCrowCoursePattern::ALL;
                let auto_index = all.len() as i32 + 1;
                let total = auto_index + 1;
                let i = if config.auto_curriculum {
                    auto_index
                } else if config.case_mix.len() == 1 {
                    1 + all
                        .iter()
                        .position(|p| {
                            Some(&CoursePattern::ClockCrow(*p)) == config.case_mix.first()
                        })
                        .unwrap_or(0) as i32
                } else {
                    0
                };
                let new = (i + direction).rem_euclid(total);
                if new == auto_index {
                    config.auto_curriculum = true;
                    config.case_mix = vec![CoursePattern::ClockCrow(
                        engine_common::ClockCrowCoursePattern::CrowFlight,
                    )];
                } else {
                    config.auto_curriculum = false;
                    config.case_mix = if new == 0 {
                        all.iter().copied().map(CoursePattern::ClockCrow).collect()
                    } else {
                        vec![CoursePattern::ClockCrow(all[(new - 1) as usize])]
                    };
                }
            }
            CreatureTask::ClockTank => {
                let all = engine_common::ClockTankCoursePattern::ALL;
                let auto_index = all.len() as i32 + 1;
                let total = auto_index + 1;
                let i = if config.auto_curriculum {
                    auto_index
                } else if config.case_mix.len() == 1 {
                    1 + all
                        .iter()
                        .position(|p| {
                            Some(&CoursePattern::ClockTank(*p)) == config.case_mix.first()
                        })
                        .unwrap_or(0) as i32
                } else {
                    0
                };
                let new = (i + direction).rem_euclid(total);
                if new == auto_index {
                    config.auto_curriculum = true;
                    config.case_mix = vec![CoursePattern::ClockTank(
                        engine_common::ClockTankCoursePattern::TankPatrol,
                    )];
                } else {
                    config.auto_curriculum = false;
                    config.case_mix = if new == 0 {
                        all.iter().copied().map(CoursePattern::ClockTank).collect()
                    } else {
                        vec![CoursePattern::ClockTank(all[(new - 1) as usize])]
                    };
                }
            }
            CreatureTask::Spaceling => {
                // Choices: 0 = All Spaceling, 1..=ALL.len() = single tier, last = Auto Curriculum.
                let all = SpacelingCoursePattern::ALL;
                let auto_index = all.len() as i32 + 1;
                let total = auto_index + 1;
                let i = if config.auto_curriculum {
                    auto_index
                } else if config.case_mix.len() == 1 {
                    1 + all
                        .iter()
                        .position(|p| {
                            Some(&CoursePattern::Spaceling(*p)) == config.case_mix.first()
                        })
                        .unwrap_or(0) as i32
                } else {
                    0
                };
                let new = (i + direction).rem_euclid(total);
                if new == auto_index {
                    config.auto_curriculum = true;
                    config.case_mix = vec![CoursePattern::Spaceling(
                        SpacelingCoursePattern::SpacelingFooting,
                    )];
                } else {
                    config.auto_curriculum = false;
                    config.case_mix = if new == 0 {
                        all.iter().copied().map(CoursePattern::Spaceling).collect()
                    } else {
                        vec![CoursePattern::Spaceling(all[(new - 1) as usize])]
                    };
                }
            }
            CreatureTask::SpacewarsShip => {
                // Choices: 0 = All Ship, 1..=ALL.len() = single tier, last = Auto Curriculum.
                let all = SpacewarsShipCoursePattern::ALL;
                let auto_index = all.len() as i32 + 1;
                let total = auto_index + 1;
                let i = if config.auto_curriculum {
                    auto_index
                } else if config.case_mix.len() == 1 {
                    1 + all
                        .iter()
                        .position(|p| {
                            Some(&CoursePattern::SpacewarsShip(*p)) == config.case_mix.first()
                        })
                        .unwrap_or(0) as i32
                } else {
                    0
                };
                let new = (i + direction).rem_euclid(total);
                if new == auto_index {
                    config.auto_curriculum = true;
                    config.case_mix = vec![CoursePattern::SpacewarsShip(
                        SpacewarsShipCoursePattern::ShipFlight,
                    )];
                } else {
                    config.auto_curriculum = false;
                    config.case_mix = if new == 0 {
                        all.iter()
                            .copied()
                            .map(CoursePattern::SpacewarsShip)
                            .collect()
                    } else {
                        vec![CoursePattern::SpacewarsShip(all[(new - 1) as usize])]
                    };
                }
            }
            CreatureTask::NesFalling => {
                let all = NesFallingCoursePattern::ALL;
                let auto_index = all.len() as i32 + 1;
                let total = auto_index + 1;
                let i = if config.auto_curriculum {
                    auto_index
                } else if config.case_mix.len() == 1 {
                    1 + all
                        .iter()
                        .position(|p| {
                            Some(&CoursePattern::NesFalling(*p)) == config.case_mix.first()
                        })
                        .unwrap_or(0) as i32
                } else {
                    0
                };
                let new = (i + direction).rem_euclid(total);
                if new == auto_index {
                    config.auto_curriculum = true;
                    config.case_mix = vec![CoursePattern::NesFalling(
                        NesFallingCoursePattern::FallingSurvive,
                    )];
                } else {
                    config.auto_curriculum = false;
                    config.case_mix = if new == 0 {
                        all.iter().copied().map(CoursePattern::NesFalling).collect()
                    } else {
                        vec![CoursePattern::NesFalling(all[(new - 1) as usize])]
                    };
                }
            }
            CreatureTask::NesSmb => {
                let all = NesSmbCoursePattern::ALL;
                let auto_index = all.len() as i32 + 1;
                let total = auto_index + 1;
                let i = if config.auto_curriculum {
                    auto_index
                } else if config.case_mix.len() == 1 {
                    1 + all
                        .iter()
                        .position(|p| Some(&CoursePattern::NesSmb(*p)) == config.case_mix.first())
                        .unwrap_or(0) as i32
                } else {
                    0
                };
                let new = (i + direction).rem_euclid(total);
                if new == auto_index {
                    config.auto_curriculum = true;
                    config.case_mix = vec![CoursePattern::NesSmb(NesSmbCoursePattern::Smb1_1)];
                } else {
                    config.auto_curriculum = false;
                    config.case_mix = if new == 0 {
                        all.iter().copied().map(CoursePattern::NesSmb).collect()
                    } else {
                        vec![CoursePattern::NesSmb(all[(new - 1) as usize])]
                    };
                }
            }
            CreatureTask::NesSmbGym => {
                let all = NesSmbGymCoursePattern::ALL;
                let auto_index = all.len() as i32 + 1;
                let total = auto_index + 1;
                let i = if config.auto_curriculum {
                    auto_index
                } else if config.case_mix.len() == 1 {
                    1 + all
                        .iter()
                        .position(|p| {
                            Some(&CoursePattern::NesSmbGym(*p)) == config.case_mix.first()
                        })
                        .unwrap_or(0) as i32
                } else {
                    0
                };
                let new = (i + direction).rem_euclid(total);
                if new == auto_index {
                    config.auto_curriculum = true;
                    config.case_mix =
                        vec![CoursePattern::NesSmbGym(NesSmbGymCoursePattern::GymBasics)];
                } else {
                    config.auto_curriculum = false;
                    config.case_mix = if new == 0 {
                        all.iter().copied().map(CoursePattern::NesSmbGym).collect()
                    } else {
                        vec![CoursePattern::NesSmbGym(all[(new - 1) as usize])]
                    };
                }
            }
            CreatureTask::NesContra => {
                let all = NesContraCoursePattern::ALL;
                let auto_index = all.len() as i32 + 1;
                let total = auto_index + 1;
                let i = if config.auto_curriculum {
                    auto_index
                } else if config.case_mix.len() == 1 {
                    1 + all
                        .iter()
                        .position(|p| {
                            Some(&CoursePattern::NesContra(*p)) == config.case_mix.first()
                        })
                        .unwrap_or(0) as i32
                } else {
                    0
                };
                let new = (i + direction).rem_euclid(total);
                if new == auto_index {
                    config.auto_curriculum = true;
                    config.case_mix = vec![CoursePattern::NesContra(
                        NesContraCoursePattern::ContraStage1,
                    )];
                } else {
                    config.auto_curriculum = false;
                    config.case_mix = if new == 0 {
                        all.iter().copied().map(CoursePattern::NesContra).collect()
                    } else {
                        vec![CoursePattern::NesContra(all[(new - 1) as usize])]
                    };
                }
            }
            CreatureTask::NesSmb2 => {
                let all = NesSmb2CoursePattern::ALL;
                let auto_index = all.len() as i32 + 1;
                let total = auto_index + 1;
                let i = if config.auto_curriculum {
                    auto_index
                } else if config.case_mix.len() == 1 {
                    1 + all
                        .iter()
                        .position(|p| Some(&CoursePattern::NesSmb2(*p)) == config.case_mix.first())
                        .unwrap_or(0) as i32
                } else {
                    0
                };
                let new = (i + direction).rem_euclid(total);
                if new == auto_index {
                    config.auto_curriculum = true;
                    config.case_mix = vec![CoursePattern::NesSmb2(NesSmb2CoursePattern::Smb2_1_1)];
                } else {
                    config.auto_curriculum = false;
                    config.case_mix = if new == 0 {
                        all.iter().copied().map(CoursePattern::NesSmb2).collect()
                    } else {
                        vec![CoursePattern::NesSmb2(all[(new - 1) as usize])]
                    };
                }
            }
            CreatureTask::NesBubbleBobble => {
                let all = NesBubbleBobbleCoursePattern::ALL;
                let auto_index = all.len() as i32 + 1;
                let total = auto_index + 1;
                let i = if config.auto_curriculum {
                    auto_index
                } else if config.case_mix.len() == 1 {
                    1 + all
                        .iter()
                        .position(|p| {
                            Some(&CoursePattern::NesBubbleBobble(*p)) == config.case_mix.first()
                        })
                        .unwrap_or(0) as i32
                } else {
                    0
                };
                let new = (i + direction).rem_euclid(total);
                if new == auto_index {
                    config.auto_curriculum = true;
                    config.case_mix = vec![CoursePattern::NesBubbleBobble(
                        NesBubbleBobbleCoursePattern::BbRound1,
                    )];
                } else {
                    config.auto_curriculum = false;
                    config.case_mix = if new == 0 {
                        all.iter()
                            .copied()
                            .map(CoursePattern::NesBubbleBobble)
                            .collect()
                    } else {
                        vec![CoursePattern::NesBubbleBobble(all[(new - 1) as usize])]
                    };
                }
            }
            CreatureTask::NesSmb3 => {
                let all = NesSmb3CoursePattern::ALL;
                let auto_index = all.len() as i32 + 1;
                let total = auto_index + 1;
                let i = if config.auto_curriculum {
                    auto_index
                } else if config.case_mix.len() == 1 {
                    1 + all
                        .iter()
                        .position(|p| Some(&CoursePattern::NesSmb3(*p)) == config.case_mix.first())
                        .unwrap_or(0) as i32
                } else {
                    0
                };
                let new = (i + direction).rem_euclid(total);
                if new == auto_index {
                    config.auto_curriculum = true;
                    config.case_mix = vec![CoursePattern::NesSmb3(NesSmb3CoursePattern::Smb3_1_1)];
                } else {
                    config.auto_curriculum = false;
                    config.case_mix = if new == 0 {
                        all.iter().copied().map(CoursePattern::NesSmb3).collect()
                    } else {
                        vec![CoursePattern::NesSmb3(all[(new - 1) as usize])]
                    };
                }
            }
            CreatureTask::NesLifeForce => {
                let all = NesLifeForceCoursePattern::ALL;
                let auto_index = all.len() as i32 + 1;
                let total = auto_index + 1;
                let i = if config.auto_curriculum {
                    auto_index
                } else if config.case_mix.len() == 1 {
                    1 + all
                        .iter()
                        .position(|p| {
                            Some(&CoursePattern::NesLifeForce(*p)) == config.case_mix.first()
                        })
                        .unwrap_or(0) as i32
                } else {
                    0
                };
                let new = (i + direction).rem_euclid(total);
                if new == auto_index {
                    config.auto_curriculum = true;
                    config.case_mix = vec![CoursePattern::NesLifeForce(
                        NesLifeForceCoursePattern::LfStage1,
                    )];
                } else {
                    config.auto_curriculum = false;
                    config.case_mix = if new == 0 {
                        all.iter()
                            .copied()
                            .map(CoursePattern::NesLifeForce)
                            .collect()
                    } else {
                        vec![CoursePattern::NesLifeForce(all[(new - 1) as usize])]
                    };
                }
            }
        },
        5 => {
            let next_wc = step_worker_config(config.worker_config(), direction);
            apply_worker_config(config, next_wc);
        }
        _ => {
            let floor = min_generations.clamp(1, MAX_GENERATIONS);
            let mut choices: Vec<u32> = STEER_GENERATION_PRESETS
                .iter()
                .copied()
                .filter(|&n| n >= floor)
                .collect();
            if choices.first().copied() != Some(floor) {
                choices.insert(0, floor);
            }
            config.generations = next(config.generations, &choices, direction);
        }
    }
}

fn worker_order(config: WorkerConfig) -> (u8, usize) {
    match config {
        WorkerConfig::Auto {
            target_cpu_percent, ..
        } => (0, usize::from(target_cpu_percent)),
        WorkerConfig::Fixed { workers } => (1, workers),
    }
}

fn step_worker_config(current: WorkerConfig, direction: i32) -> WorkerConfig {
    step_worker_config_for(
        current,
        direction,
        engine_agent::training_workers::available_workers(),
    )
}

fn step_worker_config_for(current: WorkerConfig, direction: i32, capacity: usize) -> WorkerConfig {
    let options = crate::training_controls::worker_options_for(capacity);
    let key = worker_order(current);
    if direction > 0 {
        *options
            .iter()
            .find(|c| worker_order(**c) > key)
            .unwrap_or(&options[0])
    } else {
        *options
            .iter()
            .rev()
            .find(|c| worker_order(**c) < key)
            .unwrap_or(options.last().unwrap())
    }
}

fn resolve_viewer_run_query(
    query: &str,
    runs: &[RunCardSummary],
    queue: &QueueSnapshot,
) -> Result<String, String> {
    let q = query.trim();
    if let Some(found) = runs.iter().find(|r| r.name == q) {
        return Ok(found.name.clone());
    }
    let basename = std::path::Path::new(q)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(q);
    if let Some(found) = runs
        .iter()
        .find(|r| r.name == basename || r.name.ends_with(&format!("/{basename}")))
    {
        return Ok(found.name.clone());
    }
    let numeric_id = q.trim_start_matches('#').parse::<u64>().ok();
    if let Some(item) = queue.items.iter().find(|item| {
        item.label == q
            || numeric_id.is_some_and(|id| item.id == id)
            || item.run_dir_name.as_deref() == Some(q)
            || item.run_dir_name.as_deref() == Some(basename)
            || item.run_dir_path.as_deref() == Some(q)
    }) {
        if let Some(found) = runs.iter().find(|r| {
            let leaf = r.name.rsplit('/').next().unwrap_or(&r.name);
            item.run_dir_name.as_deref() == Some(leaf)
                || item
                    .run_id
                    .as_deref()
                    .is_some_and(|id| !id.is_empty() && id == r.run_id)
        }) {
            return Ok(found.name.clone());
        }
        return Err(format!(
            "Queue job #{} ({}) has no started run in the viewer catalog yet",
            item.id, item.label
        ));
    }
    let q_lower = q.to_ascii_lowercase();
    let run_prefix = format!("run-{q_lower}-");
    let matches: Vec<&RunCardSummary> = runs
        .iter()
        .filter(|r| {
            let r_lower = r.name.to_ascii_lowercase();
            let leaf = r_lower.rsplit('/').next().unwrap_or(&r_lower);
            leaf == q_lower || leaf.starts_with(&run_prefix)
        })
        .collect();
    if matches.len() == 1 {
        return Ok(matches[0].name.clone());
    }
    let available: Vec<String> = runs
        .iter()
        .take(10)
        .map(|r| {
            let leaf = r.name.rsplit('/').next().unwrap_or(&r.name);
            let label = queue
                .items
                .iter()
                .find(|item| item.run_dir_name.as_deref() == Some(leaf))
                .map(|i| i.label.as_str())
                .filter(|s| !s.is_empty());
            match label {
                Some(l) => format!("{l} ({})", r.name),
                None => r.name.clone(),
            }
        })
        .collect();
    Err(format!(
        "Run '{q}' not found in Training Viewer catalog. Available: {}",
        if available.is_empty() {
            "(none)".into()
        } else {
            available.join(", ")
        }
    ))
}

fn apply_worker_config(config: &mut TrainerConfig, wc: WorkerConfig) {
    match wc {
        WorkerConfig::Auto {
            target_cpu_percent, ..
        } => {
            config.workers = 0;
            config.target_cpu_percent = target_cpu_percent;
        }
        WorkerConfig::Fixed { workers } => {
            config.workers = workers;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_agent::{
        duck_recipe::Score,
        trainer::{ArmStats, Champion, MutationStats, Phase},
    };
    use slint::{ComponentHandle, Model};

    #[test]
    fn trend_captures_all_mutation_arms_including_head() {
        let mut summary = summary_with_worse(Score::default(), [[0, 4], [0, 4]]);
        summary.mutation_stats = Some(MutationStats {
            islands: 2,
            migrated: true,
            champion_pinned: true,
            child_beat_parent_fraction: 0.4,
            child_survived_fraction: 0.5,
            leader_arm: Some(MutationArm::Head),
            arms: MutationArm::ALL
                .into_iter()
                .enumerate()
                .map(|(i, arm)| ArmStats {
                    arm,
                    children: 10,
                    beat_parent: 2,
                    survived: 3,
                    share: (i as f32 + 1.0) * 0.05,
                })
                .collect(),
        });
        let trend = Trend::new(&summary);
        let shares = trend.mutation_arms.expect("all arm shares captured");
        assert!((shares[MutationArm::Micro.index()] - 0.05).abs() < 1e-6);
        assert!((shares[MutationArm::Fine.index()] - 0.10).abs() < 1e-6);
        assert!((shares[MutationArm::Head.index()] - 0.30).abs() < 1e-6);
        assert!((shares[MutationArm::Unit.index()] - 0.35).abs() < 1e-6);
        assert!((shares[MutationArm::Nes.index()] - 0.40).abs() < 1e-6);
        assert!(trend.migrated);
        assert!(trend.champion_pinned);
    }

    fn summary_with_worse(worse: Score, door_exits: [[u32; 2]; 2]) -> GenerationSummary {
        let config = TrainerConfig::default();
        GenerationSummary {
            run_id: "0".repeat(64),
            generation: 10,
            mutation: config.mutation(),
            config,
            best_terms: worse.terms(),
            door_exits,
            robust: None,
            champion: Champion {
                genome: "1".repeat(64),
                generation: 7,
                fitness: Fitness {
                    worse,
                    better: worse,
                    review: None,
                },
            },
            phase: Phase::Normal,
            mean_terms: [0.; 6],
            spread_terms: [0.; 6],
            elapsed_seconds: 1.,
            episodes_per_second: 1.,
            curriculum_tier: None,
            curriculum_graduation: None,
            behavior: None,
            mutation_stats: None,
        }
    }

    #[test]
    fn tank_summary_distinguishes_patrols_and_kills_and_names_the_fire_control() {
        use engine_agent::trainer::TankTotals;
        let left = TankTotals {
            patrols: 4,
            completed_patrols: 2,
            armed_visits: 2,
            self_damage: 6.,
            rollovers: 1,
            ..Default::default()
        };
        let right = TankTotals {
            patrols: 1,
            completed_patrols: 1,
            armed_visits: 3,
            kills: 1,
            self_damage: 9.,
            rollovers: 2,
            ..Default::default()
        };
        let b = GenerationBehavior {
            tank: Some([left, right]),
            jump_fraction: 1.,
            ..Default::default()
        };
        let (summary, alert, _) = behavior_summary_and_alert(CreatureTask::ClockTank, Some(b));
        assert_eq!(
            summary,
            "Pop · Patrols 3/5 · Kills 1/5 · Self 1.5 HP/visit · Rolls 3"
        );
        assert_eq!(alert, "Fire 100% held");
        let duel = TankTotals {
            armed_visits: 2,
            kills: 1,
            ..Default::default()
        };
        let combat = GenerationBehavior {
            tank: Some([duel; 2]),
            ..b
        };
        let (summary, _, _) = behavior_summary_and_alert(CreatureTask::ClockTank, Some(combat));
        assert!(summary.starts_with("Pop · Kills 2/4"));
        let mut record = summary_with_worse(Score::default(), [[1, 2], [0, 2]]);
        record.config = TrainerConfig::clock_tank();
        assert!(door_caption(&record).starts_with("Success L 1/2 · R 0/2"));
    }

    #[test]
    fn door_caption_formats_gaps_crossings_and_tick_score_for_complete_and_mixed_batches() {
        let early = summary_with_worse(
            Score {
                gaps: 5,
                ticks: 900,
                ..Default::default()
            },
            [[0, 4], [0, 4]],
        );
        assert_eq!(
            door_caption(&early),
            "Exits L 0/4 · R 0/4 · Champ G7: 0 exits, 5 gaps"
        );

        // Three exits plus a timeout after the third crossing leaves all
        // remaining progress terms at zero, but crossings (12) exceeds 3 * exits.
        let mixed = summary_with_worse(
            Score {
                exits: 3,
                crossings: 12,
                ticks: 22_000,
                ..Default::default()
            },
            [[3, 4], [4, 4]],
        );
        assert_eq!(
            door_caption(&mixed),
            "Exits L 3/4 · R 4/4 · Champ G7: 3 exits, 12 crossings"
        );

        let complete = summary_with_worse(
            Score {
                exits: 4,
                crossings: 12,
                ticks: 25_200,
                ..Default::default()
            },
            [[4, 4], [4, 4]],
        );
        assert_eq!(
            door_caption(&complete),
            "Exits L 4/4 · R 4/4 · Champ G7: 4 exits, 25200 tick score"
        );

        let complete_2d = summary_with_worse(
            Score {
                exits: 4,
                crossings: 0,
                ticks: 26_100,
                ..Default::default()
            },
            [[4, 4], [4, 4]],
        );
        assert_eq!(
            door_caption(&complete_2d),
            "Exits L 4/4 · R 4/4 · Champ G7: 4 exits, 26100 tick score"
        );

        let partial_2d = summary_with_worse(
            Score {
                exits: 3,
                crossings: 0,
                gaps: 1,
                ticks: 22_000,
                ..Default::default()
            },
            [[3, 4], [4, 4]],
        );
        assert_eq!(
            door_caption(&partial_2d),
            "Exits L 3/4 · R 4/4 · Champ G7: 3 exits, 1 gaps"
        );

        let mut summary_2d_hops = summary_with_worse(
            Score {
                exits: 2,
                crossings: 0,
                gaps: 4,
                ticks: 18_000,
                ..Default::default()
            },
            [[2, 4], [3, 4]],
        );
        summary_2d_hops.config = TrainerConfig::curriculum_2d();
        assert_eq!(
            door_caption(&summary_2d_hops),
            "Exits L 2/4 · R 3/4 · Champ G7: 2 exits, 4 hops"
        );

        let mut summary_2d_waypoints = summary_with_worse(
            Score {
                exits: 2,
                crossings: 6,
                gaps: 2,
                ticks: 18_000,
                ..Default::default()
            },
            [[2, 4], [3, 4]],
        );
        summary_2d_waypoints.config = TrainerConfig::curriculum_2d();
        assert_eq!(
            door_caption(&summary_2d_waypoints),
            "Exits L 2/4 · R 3/4 · Champ G7: 2 exits, 6 waypoints"
        );

        let mut gym_partial = summary_with_worse(
            Score {
                exits: 4,
                crossings: 0,
                gaps: 0,
                gap_reached: 1,
                progress: 753,
                ticks: 8_294,
            },
            [[4, 5], [4, 5]],
        );
        gym_partial.config = TrainerConfig::nes_smb_gym(None);
        assert_eq!(
            door_caption(&gym_partial),
            "Exits L 4/5 · R 4/5 · Champ G7: 4 exits, 75% leg"
        );
    }

    #[test]
    fn phase_and_curriculum_badges_reflect_training_progress_and_pace() {
        let cfg = TrainerConfig::default();
        assert_eq!(
            phase_badge(Some(Phase::Normal), 10, Some(10), 4.25, None, &cfg, None),
            ("New champ · 4.2s/gen".into(), 0)
        );
        assert_eq!(
            phase_badge(Some(Phase::Normal), 13, Some(10), 18.4, None, &cfg, None),
            ("Normal · +3g · 18s/gen".into(), 0)
        );
        let raised = Mutation {
            perturbations: 500,
            resets: 2,
            sigma: 0.08,
        };
        assert_eq!(
            phase_badge(
                Some(Phase::Stuck),
                33,
                Some(10),
                125.0,
                Some(raised),
                &cfg,
                None
            ),
            ("Stuck 23g · mut 500 · 2m05s/gen".into(), 2)
        );
        assert_eq!(
            phase_badge(
                Some(Phase::Stuck),
                33,
                Some(10),
                125.0,
                Some(raised),
                &cfg,
                Some(4.4)
            ),
            ("Stuck 23g · Pop +4% · mut 500 · 2m05s/gen".into(), 2)
        );
        assert_eq!(
            phase_badge(Some(Phase::Recovery), 34, Some(34), 17.0, None, &cfg, None),
            ("Recovery · 17s/gen".into(), 3)
        );
        // Latched Dive alert triggers red tone >= 95% and highlights population behavior.
        let (summary, alert, tone) = behavior_summary_and_alert(
            CreatureTask::ClockDuck,
            Some(GenerationBehavior {
                tank: None,
                run_fraction: 0.99,
                jump_fraction: 0.25,
                jump_press_hz: 0.8,
                grounded_jump_fraction: 0.82,
                dive_fraction: 0.999,
                ledge_fraction: 0.0,
                airborne_fraction: 0.5,
                fall_fraction: 0.0,
                goal_push_fraction: 0.5,
                left_exit_fraction: 0.2,
                right_exit_fraction: 0.2,
                wall_jumps_per_visit: 0.0,
                wall_slide_fraction: 0.0,
                blast_knocks_per_visit: 0.0,
                ..Default::default()
            }),
        );
        assert!(summary.contains("Run 99%"));
        assert!(summary.contains("Ledge 0%"));
        assert!(!summary.contains("WJ "));
        assert!(!summary.contains("WS "));
        assert!(!summary.contains("BK "));
        assert_eq!(alert, "Dive 100% latched");
        assert_eq!(tone, 2);

        // Nonzero wall-jump and wall-slide telemetry surface in the live Clock summary.
        let (wall_summary, wall_alert, wall_tone) = behavior_summary_and_alert(
            CreatureTask::ClockDuck,
            Some(GenerationBehavior {
                tank: None,
                run_fraction: 0.35,
                jump_fraction: 0.20,
                jump_press_hz: 0.9,
                grounded_jump_fraction: 0.70,
                dive_fraction: 0.05,
                ledge_fraction: 0.04,
                airborne_fraction: 0.30,
                fall_fraction: 0.0,
                goal_push_fraction: 0.80,
                left_exit_fraction: 0.5,
                right_exit_fraction: 0.5,
                wall_jumps_per_visit: 1.4,
                wall_slide_fraction: 0.04,
                blast_knocks_per_visit: 0.6,
                ..Default::default()
            }),
        );
        assert!(
            wall_summary.contains("· WJ 1.4 · WS 4% · BK 0.6"),
            "expected WJ, WS, and BK tokens in summary: {wall_summary}"
        );
        assert_eq!(wall_alert, "");
        assert_eq!(wall_tone, 0);
        assert_eq!(curriculum_badge(&cfg, None, None), "");

        let auto_2d = TrainerConfig::curriculum_2d();
        let baseline = Fitness {
            worse: Score {
                exits: 2,
                ..Score::default()
            },
            ..Fitness::default()
        };
        assert_eq!(
            curriculum_badge(&auto_2d, Some(0), None),
            "2D Auto · T0 Steps"
        );
        assert_eq!(
            curriculum_badge(&auto_2d, Some(0), Some((0, 6, baseline))),
            "2D Auto · T0 Steps (2/5 for T1)"
        );
        // Mismatched tier or case count suppresses stale exit progress.
        assert_eq!(
            curriculum_badge(&auto_2d, Some(1), Some((0, 6, baseline))),
            "2D Auto · T1 Overhangs"
        );
        assert_eq!(
            curriculum_badge(&auto_2d, Some(0), Some((0, 4, baseline))),
            "2D Auto · T0 Steps"
        );
        assert_eq!(
            curriculum_badge(&auto_2d, Some(4), Some((4, 6, baseline))),
            "2D Auto · T4 Dense 2D (2/3 for T5)"
        );
        assert_eq!(
            curriculum_badge(&auto_2d, Some(5), Some((5, 6, baseline))),
            "Duck Auto · T5 Tanks (max)"
        );
        let mut tanks_t5_summary = summary_with_worse(
            Score {
                exits: 1,
                crossings: 2,
                gaps: 1,
                ticks: 12_000,
                ..Default::default()
            },
            [[1, 4], [2, 4]],
        );
        tanks_t5_summary.config = auto_2d;
        tanks_t5_summary.curriculum_tier = Some(5);
        assert_eq!(
            door_caption(&tanks_t5_summary),
            "Exits L 1/4 · R 2/4 · Champ G7: 1 exits, 2 crossings"
        );
    }

    #[test]
    fn custom_worker_targets_step_to_nearest_preset_in_both_directions() {
        let auto = |p| WorkerConfig::Auto {
            target_cpu_percent: p,
            max_workers: 0,
        };
        let fixed = |w| WorkerConfig::Fixed { workers: w };
        let max_fixed = *crate::training_controls::worker_options().last().unwrap();

        assert_eq!(step_worker_config(auto(49), 1), auto(50));
        assert_eq!(step_worker_config(auto(49), -1), max_fixed);
        assert_eq!(step_worker_config(auto(60), 1), auto(75));
        assert_eq!(step_worker_config(auto(60), -1), auto(50));
        assert_eq!(step_worker_config(auto(80), 1), auto(90));
        assert_eq!(step_worker_config(auto(80), -1), auto(75));
        assert_eq!(step_worker_config(auto(95), 1), fixed(1));
        assert_eq!(step_worker_config(auto(95), -1), auto(90));
        assert_eq!(step_worker_config(fixed(1), -1), auto(90));
        assert_eq!(step_worker_config(max_fixed, 1), auto(50));
        if engine_agent::training_workers::available_workers() >= 4 {
            assert_eq!(step_worker_config(fixed(3), 1), fixed(4));
            assert_eq!(step_worker_config(fixed(3), -1), fixed(2));
        }
    }

    #[test]
    fn system_health_and_workers_steer_cycling_format_cleanly() {
        assert_eq!(
            format_system_health(SystemMetrics {
                load_1m: Some(12.14),
                mem_used_mib: Some(1740),
                mem_total_mib: Some(32768),
                temp_celsius: Some(77.2),
            }),
            "L 12.1 · 1.7G · 77°C"
        );
        assert_eq!(format_system_health(SystemMetrics::default()), "");

        let mut cfg = TrainerConfig::default();
        assert_eq!(
            cfg.worker_config(),
            WorkerConfig::Auto {
                target_cpu_percent: 75,
                max_workers: 0,
            }
        );
        adjust(&mut cfg, 5, 1, 1);
        assert_eq!(cfg.workers, 0);
        assert_eq!(cfg.target_cpu_percent, 90);
        adjust(&mut cfg, 5, 1, 1);
        assert_eq!(cfg.workers, 1);
        adjust(&mut cfg, 5, -1, 1);
        assert_eq!(cfg.workers, 0);
        assert_eq!(cfg.target_cpu_percent, 90);
        adjust(&mut cfg, 5, -1, 1);
        assert_eq!(cfg.workers, 0);
        assert_eq!(cfg.target_cpu_percent, 75);
        adjust(&mut cfg, 5, -1, 1);
        assert_eq!(cfg.workers, 0);
        assert_eq!(cfg.target_cpu_percent, 50);

        // Generations field steps above `min_generations` without dropping below completed.
        cfg.generations = 9_999;
        adjust(&mut cfg, 6, 1, 8_200);
        assert_eq!(cfg.generations, 10_000);
        adjust(&mut cfg, 6, 1, 8_200);
        assert_eq!(cfg.generations, 15_000);
        adjust(&mut cfg, 6, 1, 8_200);
        assert_eq!(cfg.generations, 25_000);
        adjust(&mut cfg, 6, -1, 8_200);
        assert_eq!(cfg.generations, 15_000);
        adjust(&mut cfg, 6, -1, 8_200);
        assert_eq!(cfg.generations, 10_000);
        adjust(&mut cfg, 6, -1, 8_200);
        assert_eq!(cfg.generations, 8_200);
    }

    struct HeadlessPlatform;
    impl slint::platform::Platform for HeadlessPlatform {
        fn create_window_adapter(
            &self,
        ) -> Result<Rc<dyn slint::platform::WindowAdapter>, slint::PlatformError> {
            Ok(
                slint::platform::software_renderer::MinimalSoftwareWindow::new(
                    slint::platform::software_renderer::RepaintBufferType::ReusedBuffer,
                ),
            )
        }
    }

    fn make_test_view() -> (MainWindow, View) {
        let _ = slint::platform::set_platform(Box::new(HeadlessPlatform));
        let w = MainWindow::new().unwrap();
        let (_tx, rx) = mpsc::channel();
        let view = View::new(
            rx,
            Rc::new(Cell::new((0., 0.))),
            Rc::new(Cell::new((0., 0.))),
            PathBuf::from("/nonexistent-test-dir/duck-clock"),
            RemoteRegistry::load(std::path::Path::new("/nonexistent-test-dir"), false),
        );
        (w, view)
    }

    #[test]
    fn saved_champion_drives_review_badge_and_only_the_progress_view() {
        let (w, mut view) = make_test_view();
        let mut summary = summary_with_worse(Score::default(), [[0, 2], [0, 2]]);
        summary.config = TrainerConfig::nes_smb(None);
        summary.curriculum_tier = Some(1);
        let score = Score {
            exits: 2,
            ..Score::default()
        };
        summary.champion.fitness = Fitness {
            worse: score,
            better: score,
            review: Some(engine_agent::duck_recipe::ScorePair::default()),
        };
        view.reset(&w, summary.config.clone());
        view.apply_summary(&summary);
        view.set_history(vec![summary]);
        view.publish(&w);
        assert_eq!(
            w.get_duck_curriculum_badge(),
            "SMB Auto · T1 1-2 (review blocks T2)"
        );
        assert_eq!(w.get_duck_chart_status().status, "Blocked by review");
        assert_eq!(
            w.get_duck_chart_legend().row_data(1).unwrap().label,
            "Review"
        );
        view.chart_view = plot::ChartView::Doors;
        view.chart(&w);
        assert!(w.get_duck_chart_status().status.is_empty());
        assert!(
            w.get_duck_chart_legend()
                .iter()
                .all(|l| l.label != "Review")
        );
    }

    #[test]
    fn live_workers_edit_reconciles_across_finished_to_scoring_and_on_final_generation() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("run-live-workers");
        let cfg = TrainerConfig {
            population: 2,
            tournament: 2,
            generations: 3,
            cases_per_generation: 1,
            workers: 0,
            target_cpu_percent: 75,
            ..TrainerConfig::default()
        };
        let mut trainer = Trainer::new(cfg.clone(), dir.clone()).unwrap();
        let gen1 = trainer.run_generation().unwrap();
        let pool = trainer.worker_control();
        let (w, mut view) = make_test_view();
        view.event(
            &w,
            Event::Opened {
                path: dir.clone(),
                config: cfg.clone(),
                pending: None,
                completed: 0,
                history: vec![],
            },
        );
        view.event(
            &w,
            Event::Scoring(1, cfg.clone(), pool.clone(), LatestVisit::default()),
        );
        view.event(&w, Event::Finished(Box::new(gen1)));
        view.publish(&w);
        assert!(view.workers.is_some(), "pool control retained across gens");

        // Simulate trainer already reserving Gen 2 (with Auto 75%) before the UI
        // processes Gen 2's Scoring event.
        let mut gen2_started = false;
        let gen2 = trainer
            .run_generation_observed(
                |g, _| {
                    assert_eq!(g, 2);
                    gen2_started = true;
                    // User clicks Workers -> Auto 90% between Finished(1) and Scoring(2).
                    view.adjust_workers(&w, 1).unwrap();
                    assert_eq!(
                        pool.snapshot().config,
                        WorkerConfig::Auto {
                            target_cpu_percent: 90,
                            max_workers: 0,
                        }
                    );
                },
                |_| {},
            )
            .unwrap();
        assert!(gen2_started);
        assert_eq!(Trainer::read_config(&dir).unwrap().target_cpu_percent, 90);

        // Even if Scoring(2) arrives with Gen 2's pre-edit Auto 75% config,
        // reconciling re-applies Auto 90% immediately to the active pool.
        pool.configure(cfg.worker_config()).unwrap();
        view.event(
            &w,
            Event::Scoring(2, cfg.clone(), pool.clone(), LatestVisit::default()),
        );
        assert_eq!(
            pool.snapshot().config,
            WorkerConfig::Auto {
                target_cpu_percent: 90,
                max_workers: 0,
            }
        );

        // Once Gen 3 (effective_generation) starts with Auto 90%, override clears.
        let mut cfg90 = cfg.clone();
        cfg90.target_cpu_percent = 90;
        view.event(&w, Event::Finished(Box::new(gen2)));
        view.event(
            &w,
            Event::Scoring(3, cfg90, pool.clone(), LatestVisit::default()),
        );
        view.publish(&w);
        assert!(view.live_workers_override.is_none());
        // On the final generation, general edits disable but Workers stays live-editable.
        assert!(!w.get_duck_can_edit());
        assert!(w.get_duck_can_edit_workers());
        view.adjust_workers(&w, 1).unwrap();
        view.publish(&w);
        assert_eq!(pool.snapshot().config, WorkerConfig::Fixed { workers: 1 });
        assert_eq!(w.get_duck_settings().row_data(5).unwrap(), "Fixed 1");
    }

    #[test]
    fn curriculum_switch_keeps_completed_score_labels_and_suppresses_stale_exits() {
        use engine_agent::trainer::CurriculumGraduation;
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("run-b2");
        let cfg_1d = TrainerConfig {
            population: 2,
            tournament: 2,
            generations: 4,
            cases_per_generation: 4,
            workers: 1,
            ..TrainerConfig::default()
        };
        let mut trainer = Trainer::new(cfg_1d.clone(), dir.clone()).unwrap();
        let mut gen1 = trainer.run_generation().unwrap();
        // Pretend Gen 1 on 1D Parkour scored 3 worse exits & 2 crossings.
        let mut gen1_val = serde_json::to_value(&gen1).unwrap();
        gen1_val["champion"]["fitness"]["worse"]["exits"] = 3.into();
        gen1_val["champion"]["fitness"]["worse"]["crossings"] = 2.into();
        gen1 = serde_json::from_value(gen1_val).unwrap();
        let pool = trainer.worker_control();

        let (w, mut view) = make_test_view();
        view.reset(&w, cfg_1d.clone());
        view.event(&w, Event::Finished(Box::new(gen1)));
        view.publish(&w);
        assert!(!w.get_duck_is_2d());
        assert_eq!(w.get_duck_terms().row_data(1).unwrap().name, "Crossings");
        assert!(w.get_duck_door_exits().contains("3 exits, 2 crossings"));

        // Switch to 2D Auto on Gen 2 Scoring before any 2D generation completes.
        let cfg_2d = TrainerConfig {
            population: 2,
            tournament: 2,
            generations: 4,
            cases_per_generation: 4,
            workers: 1,
            ..TrainerConfig::curriculum_2d()
        };
        view.event(
            &w,
            Event::Scoring(2, cfg_2d.clone(), pool.clone(), LatestVisit::default()),
        );
        view.publish(&w);
        assert_eq!(w.get_duck_curriculum_badge(), "2D Auto · T0 Steps");
        assert!(!w.get_duck_is_2d());
        assert_eq!(w.get_duck_terms().row_data(1).unwrap().name, "Crossings");

        // Completing a 2D generation flips labels and shows 2D exit progress.
        let mut gen2_summary = summary_with_worse(
            Score {
                exits: 1,
                crossings: 2,
                ..Default::default()
            },
            [[1, 4], [2, 4]],
        );
        gen2_summary.generation = 2;
        gen2_summary.config = cfg_2d.clone();
        gen2_summary.curriculum_tier = Some(0);
        view.apply_summary(&gen2_summary);
        view.completed = 2;
        view.config = cfg_2d.clone();
        view.publish(&w);
        assert!(w.get_duck_is_2d());
        assert_eq!(w.get_duck_terms().row_data(1).unwrap().name, "Waypoints");
        assert_eq!(
            w.get_duck_curriculum_badge(),
            "2D Auto · T0 Steps (1/3 for T1)"
        );

        // Automatic graduation preserves the rebaselined exit count on T1.
        let mut grad_summary = gen2_summary.clone();
        grad_summary.generation = 3;
        grad_summary.curriculum_graduation = Some(CurriculumGraduation {
            from_tier: 0,
            to_tier: 1,
            rebaselined: Fitness {
                worse: Score {
                    exits: 2,
                    ..Default::default()
                },
                better: Score {
                    exits: 3,
                    ..Default::default()
                },
                review: None,
            },
        });
        view.apply_summary(&grad_summary);
        view.completed = 3;
        view.publish(&w);
        assert_eq!(
            w.get_duck_curriculum_badge(),
            "2D Auto · T1 Overhangs (2/3 for T2)"
        );
    }

    #[test]
    fn system_monitor_tracks_tone_threshold_paused_target_and_stop_expiry() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("run-sys");
        let cfg = TrainerConfig {
            population: 2,
            tournament: 2,
            generations: 4,
            cases_per_generation: 1,
            workers: 0,
            target_cpu_percent: 75,
            ..TrainerConfig::default()
        };
        let _trainer = Trainer::new(cfg.clone(), dir.clone()).unwrap();
        let (w, mut view) = make_test_view();
        view.reset(&w, cfg.clone());
        view.source = Some(RunSource::Local(dir));
        view.state = State::Running;

        let mut snap = WorkerSnapshot {
            config: cfg.worker_config(),
            capacity: 16,
            allowed: 12,
            active: 12,
            queued: 10,
            machine_cpu_percent: Some(89.9),
            system: SystemMetrics {
                load_1m: Some(11.0),
                mem_used_mib: Some(2048),
                mem_total_mib: Some(32768),
                temp_celsius: Some(74.0),
            },
            completed_episodes: 10,
            batch_completed: 10,
            batch_size: 20,
            episodes_per_second: 40.0,
        };
        view.publish_system(&w, &snap);
        assert_eq!(w.get_duck_system_cpu_label(), "CPU 90%");
        assert_eq!(w.get_duck_system_tone(), 1);
        assert!((w.get_duck_system_target() - 0.75).abs() < 1e-4);

        // Crossing 90.0% must update tone from amber (1) to coral (2) even though
        // the rounded display label stays "CPU 90%".
        snap.machine_cpu_percent = Some(90.2);
        view.publish_system(&w, &snap);
        assert_eq!(w.get_duck_system_cpu_label(), "CPU 90%");
        assert_eq!(w.get_duck_system_tone(), 2);

        // Pausing clears stale host health, labels workers idle, and tracks
        // Workers edits on the target guide.
        view.event(&w, Event::Paused);
        view.publish(&w);
        assert_eq!(w.get_duck_system_cpu_label(), "Workers idle");
        assert_eq!(w.get_duck_system_health_label(), "");
        assert!((w.get_duck_system_target() - 0.75).abs() < 1e-4);
        // Step Auto 75% -> Auto 90% -> Fixed 1 while paused.
        view.adjust_workers(&w, 1).unwrap();
        view.adjust_workers(&w, 1).unwrap();
        view.publish(&w);
        assert_eq!(w.get_duck_system_target(), -1.0);
        assert_eq!(w.get_duck_system_workers_label(), "Idle · Fixed 1");

        // Stop confirmation expires cleanly once its deadline passes.
        view.stop_armed_until = Some(Instant::now() + Duration::from_secs(3));
        view.publish(&w);
        assert!(w.get_duck_stop_armed());
        view.stop_armed_until = Some(Instant::now() - Duration::from_millis(1));
        view.publish(&w);
        assert!(!w.get_duck_stop_armed());
    }

    #[test]
    fn failed_workers_save_returns_error_and_does_not_override_later_edits() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("run-lock-fail");
        let cfg = TrainerConfig {
            population: 2,
            tournament: 2,
            generations: 5,
            cases_per_generation: 1,
            workers: 0,
            target_cpu_percent: 75,
            ..TrainerConfig::default()
        };
        let trainer = Trainer::new(cfg.clone(), dir.clone()).unwrap();
        let pool = trainer.worker_control();
        let (w, mut view) = make_test_view();
        view.event(
            &w,
            Event::Opened {
                path: dir.clone(),
                config: cfg.clone(),
                pending: None,
                completed: 0,
                history: vec![],
            },
        );
        view.event(
            &w,
            Event::Scoring(1, cfg.clone(), pool.clone(), LatestVisit::default()),
        );
        view.publish(&w);

        // Sabotage `edit.lock` with a directory so persistence fails with an I/O error.
        let lock_path = dir.join("edit.lock");
        let _ = std::fs::remove_file(&lock_path);
        std::fs::create_dir(&lock_path).unwrap();
        assert!(view.adjust_workers(&w, 1).is_err());
        assert!(view.live_workers_override.is_none());
        assert_eq!(pool.snapshot().config, cfg.worker_config());
        assert_eq!(Trainer::read_config(&dir).unwrap().target_cpu_percent, 75);

        // Restore `edit.lock`, persist an external 60% target, and verify
        // Scoring(2) uses 60% rather than being clobbered by the failed 90% edit.
        std::fs::remove_dir(&lock_path).unwrap();
        Trainer::modify_edit(&dir, |c| {
            c.target_cpu_percent = 60;
            Ok(())
        })
        .unwrap();
        let mut cfg60 = cfg.clone();
        cfg60.target_cpu_percent = 60;
        pool.configure(cfg60.worker_config()).unwrap();
        view.event(
            &w,
            Event::Scoring(2, cfg60.clone(), pool.clone(), LatestVisit::default()),
        );
        assert_eq!(pool.snapshot().config, cfg60.worker_config());
    }

    #[test]
    fn workers_edit_during_pausing_persists_across_pause_and_resume() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("run-pausing-workers");
        let cfg = TrainerConfig {
            population: 2,
            tournament: 2,
            generations: 5,
            cases_per_generation: 1,
            workers: 0,
            target_cpu_percent: 75,
            ..TrainerConfig::default()
        };
        let mut trainer = Trainer::new(cfg.clone(), dir.clone()).unwrap();
        let pool = trainer.worker_control();
        let (w, mut view) = make_test_view();
        view.event(
            &w,
            Event::Opened {
                path: dir.clone(),
                config: cfg.clone(),
                pending: None,
                completed: 0,
                history: vec![],
            },
        );
        // Reserve and run generation 1 while pausing, editing Workers mid-gen.
        let gen1 = trainer
            .run_generation_observed(
                |g, active_cfg| {
                    assert_eq!(g, 1);
                    view.event(
                        &w,
                        Event::Scoring(g, active_cfg.clone(), pool.clone(), LatestVisit::default()),
                    );
                    view.state = State::Pausing;
                    view.publish(&w);
                    assert!(!w.get_duck_can_edit());
                    assert!(w.get_duck_can_edit_workers());
                    view.adjust_workers(&w, 1).unwrap();
                    assert_eq!(
                        pool.snapshot().config,
                        WorkerConfig::Auto {
                            target_cpu_percent: 90,
                            max_workers: 0,
                        }
                    );
                },
                |_| {},
            )
            .unwrap();
        assert_eq!(Trainer::read_config(&dir).unwrap().target_cpu_percent, 90);
        view.event(&w, Event::Finished(Box::new(gen1)));
        view.event(&w, Event::Paused);
        view.publish(&w);
        assert_eq!(w.get_duck_settings().row_data(5).unwrap(), "Auto 90%");
        drop(trainer);

        // Resuming applies the persisted 90% target to generation 2 and clears pending.
        let mut resumed = Trainer::resume(dir.clone()).unwrap();
        let resumed_pool = resumed.worker_control();
        let mut gen2_cfg = None;
        let gen2 = resumed
            .run_generation_observed(
                |g, active_cfg| {
                    assert_eq!(g, 2);
                    gen2_cfg = Some(active_cfg.clone());
                    assert_eq!(
                        resumed_pool.snapshot().config,
                        WorkerConfig::Auto {
                            target_cpu_percent: 90,
                            max_workers: 0,
                        }
                    );
                    view.event(
                        &w,
                        Event::Scoring(
                            g,
                            active_cfg.clone(),
                            resumed_pool.clone(),
                            LatestVisit::default(),
                        ),
                    );
                },
                |_| {},
            )
            .unwrap();
        assert_eq!(gen2.config.target_cpu_percent, 90);
        assert_eq!(gen2_cfg.unwrap().target_cpu_percent, 90);
        assert!(view.pending.is_none());
        assert!(view.live_workers_override.is_none());
    }

    #[test]
    fn crowded_header_badges_keep_run_status_visible_at_short_wide_viewports() {
        let (w, _view) = make_test_view();
        w.set_launcher_visible(true);
        w.set_training_visible(true);
        w.set_training_setup(false);
        w.set_duck_job(true);
        w.set_training_status_code("pause_requested".into());
        w.set_training_status("Pausing after this generation".into());
        w.set_duck_curriculum_badge("2D Auto · T1 Overhangs (2/3 for T2)".into());
        w.set_duck_phase_badge("Stuck 23g · mut 500 · 17s/gen".into());
        w.set_duck_phase_tone(2);
        w.set_duck_system_visible(true);
        w.set_duck_system_health_label("L 12.1 · 1.7G · 77°C".into());
        w.set_duck_system_badge("CPU 76% · W 12/16 · 77°C".into());
        w.show().unwrap();

        for (width, height) in [(920u32, 600u32), (1024, 600), (1024, 768), (1440, 900)] {
            w.window()
                .set_size(slint::LogicalSize::new(width as f32, height as f32));
            let snap = slint::ComponentHandle::window(&w).take_snapshot().unwrap();
            let pad = if width >= 1440 { 22 } else { 18 };
            // The right-aligned status pill ("Pausing after this generation")
            // sits at the far right of the header; count warm amber text pixels
            // across its ~220 px label span to ensure it was not crushed to "...".
            let x0 = width.saturating_sub(pad + 225);
            let x1 = width.saturating_sub(pad + 10);
            let mut amber = 0usize;
            let slice = snap.as_slice();
            for y in 12..52 {
                for x in x0..x1 {
                    let p = slice[(y * width + x) as usize];
                    if p.r > 210 && p.g > 180 && p.b > 120 {
                        amber += 1;
                    }
                }
            }
            assert!(
                amber > 450,
                "Run status text should render untruncated at {width}×{height} (found {amber} bright amber pixels)"
            );
        }

        // A restored/saved view without system metrics still shows both
        // curriculum and phase badges at 1024×768.
        w.set_training_status_code("paused".into());
        w.set_training_status("Paused".into());
        w.set_duck_system_visible(false);
        w.set_duck_system_badge("".into());
        w.window().set_size(slint::LogicalSize::new(1024., 768.));
        let restored = slint::ComponentHandle::window(&w).take_snapshot().unwrap();
        let slice = restored.as_slice();
        // Curriculum text (#c7ecff sky) and stuck phase text (#ffd2ca coral)
        // sit on the subtitle row below the header title so the top-right bar
        // stays dedicated to active rotation chips and run status.
        let mut sky = 0usize;
        let mut coral = 0usize;
        for y in 44..76 {
            for x in 18..980 {
                let p = slice[(y * 1024 + x) as usize];
                if p.b > 220 && p.g > 200 && p.r > 160 && p.b > p.r.saturating_add(25) {
                    sky += 1;
                }
                if p.r > 220 && p.g > 170 && p.b > 170 && p.r > p.b.saturating_add(20) {
                    coral += 1;
                }
            }
        }
        assert!(
            sky > 120 && coral > 120,
            "Restored 1024×768 subtitle should show curriculum ({sky} sky px) and phase ({coral} coral px) info"
        );
    }

    #[test]
    fn vs_scripted_step_is_bounded_to_one_tick_when_champion_terminates_first() {
        let (w, mut view) = make_test_view();
        w.set_launcher_visible(true);
        w.set_training_visible(true);
        w.set_training_setup(false);
        w.set_duck_job(true);
        w.set_training_preview_speed(3);
        w.set_duck_inspect(0);
        w.set_training_preview_mode(1);
        view.source = Some(RunSource::Local(PathBuf::from(".")));

        // Find a deterministic case where the untrained duck terminates strictly
        // earlier than the scripted reference (e.g. falls into a gap early).
        let genome = Arc::new(C3Genome::random(7, 0));
        let (case, champ_ticks) = (1_u64..40)
            .flat_map(|seed| {
                engine_agent::creature_task::qualification_cases(
                    CreatureTask::ClockDuck,
                    seed,
                    1,
                    &[
                        CoursePattern::ClockDuck(Pattern::Parkour),
                        CoursePattern::ClockDuck(Pattern::Overhangs),
                    ],
                )
                .into_iter()
                .flatten()
            })
            .find_map(|c| {
                let m = engine_agent::duck_recipe::run_model(c, &genome, false).ok()?;
                let s = engine_agent::duck_recipe::run_reference(
                    c,
                    engine_agent::duck_recipe::Reference::Scripted,
                    false,
                )
                .ok()?;
                (m.progress.tick + 20 < s.progress.tick).then_some((c, m.progress.tick))
            })
            .expect("expected a seeded case where champion terminates before scripted");

        view.compare = Some(CompareMode::VsScripted {
            label: "Champion".into(),
            generation: 1,
            genome,
            case,
            return_mode: 2,
            original: Default::default(),
        });
        view.sync_compare_properties(&w);
        // Initialize both playback slots.
        view.play(&w);
        assert!(view.playing[0].is_some() && view.playing[1].is_some());

        // Seek both panes to the champion's terminal tick so Champion is finished
        // while Scripted still has >= 20 ticks remaining.
        for p in view.playing.iter_mut().flatten() {
            p.request_seek(champ_ticks);
        }
        let deadline = Instant::now() + Duration::from_secs(15);
        while view
            .playing
            .iter()
            .any(|p| p.as_ref().is_some_and(Playback::has_pending_navigation))
        {
            assert!(Instant::now() < deadline, "timed out seeking to terminal");
            view.play(&w);
            thread::sleep(Duration::from_millis(1));
        }
        assert!(view.playing[0].as_ref().unwrap().terminal());
        assert!(!view.playing[1].as_ref().unwrap().terminal());
        let scripted_before = view.playing[1].as_ref().unwrap().current_tick();
        assert_eq!(scripted_before, champ_ticks);

        // One Step must advance Scripted by exactly 1 physics tick and clear
        // `pending_step`, never running away across subsequent paused polls.
        view.brain_command(&w, "training.duck.brain.step").unwrap();
        for _ in 0..5 {
            view.play(&w);
        }
        assert!(
            !view.pending_step,
            "pending_step must clear after 1 scripted tick"
        );
        assert_eq!(
            view.playing[1].as_ref().unwrap().current_tick(),
            scripted_before + 1,
            "Step on remaining Scripted side must advance exactly 1 physics tick"
        );
        assert_eq!(
            view.playing[0].as_ref().unwrap().current_tick(),
            champ_ticks,
            "terminated Champion should remain at its terminal tick"
        );
    }

    #[test]
    fn challenge_state_discards_superseded_results_and_coalesces_duplicates() {
        let mut state = inspector::ChallengeState::default();
        let g1 = Arc::new(C3Genome::random(101, 0));
        let g2 = Arc::new(C3Genome::random(102, 0));
        let key1 = inspector::ChallengeKey {
            run_id: "run-a".into(),
            champion_id: g1.id().to_owned(),
            pattern: CoursePattern::ClockDuck(Pattern::Steps),
        };
        let key2 = inspector::ChallengeKey {
            run_id: "run-a".into(),
            champion_id: g2.id().to_owned(),
            pattern: CoursePattern::ClockDuck(Pattern::Steps),
        };

        state.request(key1.clone(), Arc::clone(&g1));
        assert!(state.is_in_flight());
        // Requesting the exact same key while in flight coalesces cleanly.
        state.request(key1.clone(), Arc::clone(&g1));
        // Poll with a different expected champion key: when key1 finishes, its
        // stale result must be discarded and must never populate cache.
        let deadline = Instant::now() + Duration::from_secs(60);
        while state.is_in_flight() {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for challenge worker"
            );
            assert!(
                !state.poll(Some(&key2)),
                "stale Challenge result for key1 must be discarded when expecting key2"
            );
            thread::sleep(Duration::from_millis(5));
        }
        assert!(state.cached(&key1).is_none());
        assert!(state.cached(&key2).is_none());

        // Requesting key2 and polling with key2 populates only key2's cache.
        state.request(key2.clone(), Arc::clone(&g2));
        let mut updated = false;
        while state.is_in_flight() {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for key2 challenge"
            );
            if state.poll(Some(&key2)) {
                updated = true;
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert!(updated);
        assert!(state.cached(&key2).is_some());
        assert!(state.cached(&key1).is_none());
    }

    #[test]
    fn paired_event_search_stays_synchronized_across_focus_switch_resume_step_and_unequal_lengths()
    {
        let (w, mut view) = make_test_view();
        w.set_launcher_visible(true);
        w.set_training_visible(true);
        w.set_training_setup(false);
        w.set_duck_job(true);
        w.set_training_preview_speed(3);
        w.set_duck_inspect(1);
        w.set_training_preview_mode(2);
        view.source = Some(RunSource::Local(PathBuf::from(".")));

        // Pick two genomes on a Steps case where pane 1 has a future event >240
        // ticks ahead so Next Event spans multiple asynchronous polls.
        let left_genome = Arc::new(C3Genome::random(51, 0));
        let case = engine_agent::creature_task::qualification_cases(
            CreatureTask::ClockDuck,
            1,
            1,
            &[CoursePattern::ClockDuck(Pattern::Steps)],
        )[0][0];

        let wait_nav = |view: &mut View, w: &MainWindow| {
            let deadline = Instant::now() + Duration::from_secs(20);
            while view.paired_nav.is_some()
                || view
                    .playing
                    .iter()
                    .any(|p| p.as_ref().is_some_and(Playback::has_pending_navigation))
            {
                assert!(
                    Instant::now() < deadline,
                    "timed out waiting for paired nav"
                );
                view.play(w);
                thread::sleep(Duration::from_millis(1));
            }
        };
        let try_sync_both_to = |view: &mut View, w: &MainWindow, tick: u64| -> bool {
            view.paired_nav = Some(inspector::PairedNav::Seek { target: tick });
            for p in view.playing.iter_mut().flatten() {
                p.request_seek(tick);
            }
            wait_nav(view, w);
            view.playing[0].as_ref().unwrap().current_tick() == tick
                && view.playing[1].as_ref().unwrap().current_tick() == tick
        };
        let sync_both_to = |view: &mut View, w: &MainWindow, tick: u64| {
            assert!(
                try_sync_both_to(view, w, tick),
                "expected both panes to reach tick {tick}"
            );
        };
        let load_pair_at =
            |view: &mut View, w: &MainWindow, right: &Arc<C3Genome>, tick: u64| -> bool {
                view.playing = Default::default();
                view.paired_nav = None;
                view.pending_step = false;
                w.set_training_preview_speed(3);
                w.set_duck_inspect(1);
                w.set_training_preview_mode(2);
                view.compare = Some(CompareMode::ArchetypePair {
                    left_heading: "Archive G1".into(),
                    left_label: "Archive".into(),
                    left_gen: 1,
                    left_genome: Arc::clone(&left_genome),
                    right_heading: "Current G1".into(),
                    right_label: "Current".into(),
                    right_gen: 1,
                    right_genome: Arc::clone(right),
                    case,
                    rom_identity: None,
                    return_mode: 2,
                    original: Default::default(),
                });
                view.sync_compare_properties(w);
                view.play(w);
                try_sync_both_to(view, w, tick)
            };

        // Find a pane-1 genome and origin tick whose actual resolved next event
        // sits more than 2 * SEEK_TICKS_PER_POLL (240 ticks) ahead while both
        // panes stay alive to the destination, so Next Event always spans
        // multiple asynchronous polls regardless of worker scheduling speed.
        let (right_genome, origin_tick) = (52_u64..100)
            .find_map(|seed| {
                let candidate = Arc::new(C3Genome::random(seed, 0));
                [441_u64, 520, 620, 720, 820, 920, 120, 240]
                    .into_iter()
                    .find_map(|t| {
                        if !load_pair_at(&mut view, &w, &candidate, t) {
                            return None;
                        }
                        view.brain_command(&w, "training.duck.brain.next_event")
                            .unwrap();
                        wait_nav(&mut view, &w);
                        let t0 = view.playing[0].as_ref().unwrap().current_tick();
                        let t1 = view.playing[1].as_ref().unwrap().current_tick();
                        (t0 == t1 && t1.saturating_sub(t) > 240)
                            .then(|| (Arc::clone(&candidate), t))
                    })
            })
            .expect("expected a pane-1 genome with a tick whose Next Event is >240 ticks ahead");

        let fresh_pair_at = |view: &mut View, w: &MainWindow, tick: u64| {
            assert!(
                load_pair_at(view, w, &right_genome, tick),
                "expected both panes to reach tick {tick}"
            );
        };

        // 1. Switch focus while a fresh Next Event EventSearch is in flight on pane 1.
        fresh_pair_at(&mut view, &w, origin_tick);
        view.brain_command(&w, "training.duck.brain.next_event")
            .unwrap();
        assert_eq!(
            view.paired_nav,
            Some(inspector::PairedNav::EventSearch {
                owner: 1,
                origin_tick,
            }),
            "fresh pair at {origin_tick} must enter EventSearch before interrupting"
        );
        view.play(&w);
        view.brain_command(&w, "training.duck.brain.current")
            .unwrap();
        assert_eq!(w.get_duck_inspect(), 0);
        wait_nav(&mut view, &w);
        let t0 = view.playing[0].as_ref().unwrap().current_tick();
        let t1 = view.playing[1].as_ref().unwrap().current_tick();
        assert!(
            t0 == t1 && t0 > origin_tick,
            "switching focus mid-EventSearch must land both panes on the future event ({t0} vs {t1})"
        );

        // 2. Resume then Pause while a fresh EventSearch is in flight reconciles to origin.
        fresh_pair_at(&mut view, &w, origin_tick);
        view.brain_command(&w, "training.duck.brain.next_event")
            .unwrap();
        assert_eq!(
            view.paired_nav,
            Some(inspector::PairedNav::EventSearch {
                owner: 1,
                origin_tick,
            })
        );
        view.play(&w);
        view.brain_command(&w, "training.duck.brain.pause").unwrap();
        wait_nav(&mut view, &w);
        view.previous = Instant::now() - Duration::from_millis(50);
        view.play(&w);
        view.brain_command(&w, "training.duck.brain.pause").unwrap();
        wait_nav(&mut view, &w);
        let r0 = view.playing[0].as_ref().unwrap().current_tick();
        let r1 = view.playing[1].as_ref().unwrap().current_tick();
        assert!(
            r0 == r1 && r0 >= origin_tick && r0 < t0,
            "resuming during EventSearch must reconcile back to {origin_tick} and advance cleanly ({r0} vs {r1})"
        );

        // 3. Step while a fresh EventSearch is in flight reconciles to origin and steps +1 on both.
        fresh_pair_at(&mut view, &w, origin_tick);
        view.brain_command(&w, "training.duck.brain.next_event")
            .unwrap();
        assert_eq!(
            view.paired_nav,
            Some(inspector::PairedNav::EventSearch {
                owner: 1,
                origin_tick,
            })
        );
        view.play(&w);
        view.brain_command(&w, "training.duck.brain.step").unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        while view.paired_nav.is_some() || view.pending_step {
            assert!(
                Instant::now() < deadline,
                "timed out stepping after event search"
            );
            view.play(&w);
            thread::sleep(Duration::from_millis(1));
        }
        let s0 = view.playing[0].as_ref().unwrap().current_tick();
        let s1 = view.playing[1].as_ref().unwrap().current_tick();
        assert_eq!(
            (s0, s1),
            (origin_tick + 1, origin_tick + 1),
            "stepping during EventSearch must reconcile to {origin_tick} and advance +1"
        );

        // 4. Unequal terminal lengths: seeking past the shorter episode stops it at its
        //    terminal tick, and rewinding earlier brings both back in lockstep.
        let (unequal_case, short_genome, long_genome, short_ticks) = (1_u64..40)
            .flat_map(|seed| {
                engine_agent::creature_task::qualification_cases(
                    CreatureTask::ClockDuck,
                    seed,
                    1,
                    &[
                        CoursePattern::ClockDuck(Pattern::Parkour),
                        CoursePattern::ClockDuck(Pattern::Overhangs),
                    ],
                )
                .into_iter()
                .flatten()
            })
            .find_map(|c| {
                let a = engine_agent::duck_recipe::run_model(c, &left_genome, false).ok()?;
                let b = engine_agent::duck_recipe::run_model(c, &right_genome, false).ok()?;
                if a.progress.tick > 60 && a.progress.tick + 40 < b.progress.tick {
                    Some((
                        c,
                        Arc::clone(&left_genome),
                        Arc::clone(&right_genome),
                        a.progress.tick,
                    ))
                } else if b.progress.tick > 60 && b.progress.tick + 40 < a.progress.tick {
                    Some((
                        c,
                        Arc::clone(&right_genome),
                        Arc::clone(&left_genome),
                        b.progress.tick,
                    ))
                } else {
                    None
                }
            })
            .expect("expected case with unequal terminal lengths");
        view.playing = Default::default();
        view.compare = Some(CompareMode::ArchetypePair {
            left_heading: "Short".into(),
            left_label: "Short".into(),
            left_gen: 1,
            left_genome: short_genome,
            right_heading: "Long".into(),
            right_label: "Long".into(),
            right_gen: 1,
            right_genome: long_genome,
            case: unequal_case,
            rom_identity: None,
            return_mode: 2,
            original: Default::default(),
        });
        view.paired_nav = None;
        view.play(&w);
        let past_short = short_ticks + 20;
        view.paired_nav = Some(inspector::PairedNav::Seek { target: past_short });
        for p in view.playing.iter_mut().flatten() {
            p.request_seek(past_short);
        }
        wait_nav(&mut view, &w);
        assert!(view.playing[0].as_ref().unwrap().terminal());
        assert_eq!(
            view.playing[0].as_ref().unwrap().current_tick(),
            short_ticks
        );
        assert_eq!(view.playing[1].as_ref().unwrap().current_tick(), past_short);
        // Rewinding before `short_ticks` brings both back onto the exact same tick.
        let before_short = short_ticks - 20;
        sync_both_to(&mut view, &w, before_short);
        assert!(!view.playing[0].as_ref().unwrap().terminal());
    }

    #[test]
    fn challenge_preserves_pinned_visit_on_scoring_pattern_change_and_refreshes_on_follow() {
        let dir = tempfile::tempdir().unwrap();
        let mut trainer = Trainer::new(
            TrainerConfig {
                population: 4,
                tournament: 2,
                cases_per_generation: 1,
                generations: 4,
                workers: 2,
                case_mix: vec![CoursePattern::ClockDuck(Pattern::Steps)],
                auto_curriculum: true,
                ..Default::default()
            },
            dir.path().to_path_buf(),
        )
        .unwrap();
        let g1 = trainer.run_generation().unwrap();
        let workers = trainer.worker_control();

        let (w, mut view) = make_test_view();
        w.set_launcher_visible(true);
        w.set_training_visible(true);
        w.set_training_setup(false);
        w.set_duck_job(true);
        w.set_training_preview_mode(2);
        w.set_training_preview_speed(3);
        w.set_training_preview_follow(true);
        view.source = Some(RunSource::Local(dir.path().to_path_buf()));
        view.event(&w, Event::Finished(Box::new(g1)));

        // Enable Challenge lens on Steps and wait for its Steps challenge course to load.
        view.best_lens = inspector::BestLens::Challenge;
        view.pending_challenge_adopt = true;
        view.refresh_challenge_case();
        let deadline = Instant::now() + Duration::from_secs(60);
        while !w.get_duck_best_id().starts_with("Challenge") {
            assert!(
                Instant::now() < deadline,
                "timed out loading Steps challenge"
            );
            let _ = view.poll_challenge_case();
            view.play(&w);
            thread::sleep(Duration::from_millis(5));
        }
        // Seek to tick 62, pin playback (`follow = false`), and capture exact replay identity.
        view.playing[1].as_mut().unwrap().request_seek(62);
        while view.playing[1].as_ref().unwrap().has_pending_navigation() {
            assert!(Instant::now() < deadline);
            view.play(&w);
            thread::sleep(Duration::from_millis(1));
        }
        w.set_training_preview_follow(false);
        view.play(&w);
        let pinned_details = w.get_duck_best_details().to_string();
        assert!(pinned_details.starts_with("Steps ·"), "{pinned_details}");
        assert!(pinned_details.contains("Tick 62"), "{pinned_details}");

        // Transition to Overhangs via Event::Scoring while pinned.
        let mut overhangs_cfg = view.config.clone();
        overhangs_cfg.case_mix = vec![CoursePattern::ClockDuck(Pattern::Overhangs)];
        view.event(
            &w,
            Event::Scoring(2, overhangs_cfg, workers.clone(), LatestVisit::default()),
        );
        // Wait for the Overhangs Challenge search kicked off by Event::Scoring to complete.
        while view.challenge.is_in_flight() {
            assert!(
                Instant::now() < deadline,
                "timed out searching Overhangs challenge"
            );
            let _ = view.poll_challenge_case();
            view.play(&w);
            thread::sleep(Duration::from_millis(5));
        }
        let _ = view.poll_challenge_case();
        view.play(&w);
        assert_eq!(
            w.get_duck_best_details().as_str(),
            pinned_details,
            "pinned Challenge replay must not change on Scoring transition or cached refresh"
        );

        // B2 reverse sequence: opening Brain Inspector AFTER a manually pinned pattern change
        // must preserve the pinned Steps Challenge instead of substituting cached Overhangs.
        view.brain_command(&w, "training.duck.brain.best").unwrap();
        view.play(&w);
        assert_eq!(
            w.get_duck_best_details().as_str(),
            pinned_details,
            "opening Brain on a manually pinned Challenge must keep Steps at tick 62"
        );
        view.close_inspector(&w);
        view.play(&w);
        assert_eq!(w.get_duck_best_details().as_str(), pinned_details);

        // Re-enabling Follow switches immediately to the Overhangs Challenge course.
        w.set_training_preview_follow(true);
        view.play(&w);
        let after_follow = w.get_duck_best_details().to_string();
        assert!(
            after_follow.starts_with("Overhangs ·"),
            "re-enabling Follow should adopt Overhangs challenge, got: {after_follow}"
        );

        // B2 forward sequence: opening Brain Inspector BEFORE a pattern transition must
        // preserve the inspected Overhangs visit across Event::Scoring(Steps) and refresh.
        view.playing[1].as_mut().unwrap().request_seek(90);
        while view.playing[1].as_ref().unwrap().has_pending_navigation() {
            assert!(Instant::now() < deadline);
            view.play(&w);
            thread::sleep(Duration::from_millis(1));
        }
        view.brain_command(&w, "training.duck.brain.best").unwrap();
        view.play(&w);
        let inspected_overhangs = w.get_duck_best_details().to_string();
        assert!(
            inspected_overhangs.starts_with("Overhangs ·")
                && inspected_overhangs.contains("Tick 90"),
            "{inspected_overhangs}"
        );
        let mut steps_cfg = view.config.clone();
        steps_cfg.case_mix = vec![CoursePattern::ClockDuck(Pattern::Steps)];
        view.event(
            &w,
            Event::Scoring(3, steps_cfg, workers, LatestVisit::default()),
        );
        while view.challenge.is_in_flight() {
            assert!(Instant::now() < deadline);
            let _ = view.poll_challenge_case();
            view.play(&w);
            thread::sleep(Duration::from_millis(5));
        }
        let _ = view.poll_challenge_case();
        view.play(&w);
        assert_eq!(
            w.get_duck_best_details().as_str(),
            inspected_overhangs,
            "Scoring transition while inspecting Challenge must preserve Overhangs at tick 90"
        );
        // Closing Brain restores Follow=true and adopts the new Steps Challenge.
        view.close_inspector(&w);
        view.play(&w);
        assert!(
            w.get_duck_best_details().starts_with("Steps ·"),
            "closing Brain with Follow=true should adopt Steps, got {}",
            w.get_duck_best_details()
        );

        // N7: Play replay on a paused terminal Challenge restarts it from tick 0.
        w.set_training_status_code("completed".into());
        view.pause_playback(&w);
        let terminal_target = view.playing[1].as_ref().unwrap().total_ticks();
        view.playing[1]
            .as_mut()
            .unwrap()
            .request_seek(terminal_target);
        while view.playing[1].as_ref().unwrap().has_pending_navigation() {
            assert!(Instant::now() < deadline);
            view.play(&w);
            thread::sleep(Duration::from_millis(1));
        }
        assert!(view.playing[1].as_ref().unwrap().terminal());
        let end_tick = view.playing[1].as_ref().unwrap().current_tick();
        view.brain_command(&w, "training.duck.replay.toggle")
            .unwrap();
        assert!(
            !w.get_duck_replay_paused(),
            "Play replay must unpause a terminal Challenge"
        );
        assert!(
            view.playing[1].as_ref().unwrap().current_tick() < end_tick,
            "Play replay must restart terminal Challenge from tick 0"
        );
    }

    #[test]
    fn gen_zero_insights_disables_single_archetype_watch_and_keeps_distinct_pair_enabled() {
        let dir = tempfile::tempdir().unwrap();
        let _trainer = Trainer::new(
            TrainerConfig {
                population: 4,
                seed: 19,
                generations: 2,
                case_mix: vec![CoursePattern::ClockDuck(Pattern::Steps)],
                cases_per_generation: 1,
                workers: 1,
                auto_curriculum: true,
                ..Default::default()
            },
            dir.path().to_path_buf(),
        )
        .unwrap();
        let (w, mut view) = make_test_view();
        w.set_launcher_visible(true);
        w.set_training_visible(true);
        w.set_training_setup(false);
        w.set_duck_job(true);
        w.set_training_preview_mode(2);
        view.source = Some(RunSource::Local(dir.path().to_path_buf()));
        view.insights.open = true;
        view.insights.start_refresh(
            RunSource::Local(dir.path().to_path_buf()),
            CreatureTask::ClockDuck,
            None,
        );
        let deadline = Instant::now() + Duration::from_secs(60);
        while view.insights.loading {
            assert!(Instant::now() < deadline, "timed out on gen-0 insights");
            let _ = view.insights.poll();
            thread::sleep(Duration::from_millis(5));
        }
        view.insights.publish(&w);
        assert_eq!(w.get_duck_insights_error(), "");
        assert!(
            !w.get_duck_insights_watch_enabled(),
            "single archetype watch must be disabled at gen 0 (no champion yet)"
        );
        let rows = w.get_duck_insights_archetypes();
        assert!(rows.row_count() >= 1);
        for i in 0..rows.row_count() {
            assert!(!rows.row_data(i).unwrap().watch_enabled);
        }
        assert!(view.insights.watch_target(0).is_none());
        if w.get_duck_insights_has_distinct() {
            assert!(
                w.get_duck_insights_distinct_watch_enabled(),
                "distinct pair should stay watchable at gen 0 when both genomes exist"
            );
            let pair = view.insights.watch_target(-1).expect("distinct pair");
            // Launch Watch pair, open Brain Inspector & scrub, then exit from focus 18
            // (End compare) and verify N1 + N8 clear BOTH empty panes and inspector timeline!
            view.watch_insight_target(&w, pair).unwrap();
            assert_eq!(w.get_training_preview_mode(), 1);
            assert_eq!(w.get_training_focus(), 4);
            assert!(w.get_duck_current_id().contains("Member"));
            view.brain_command(&w, "training.duck.brain.current")
                .unwrap();
            view.scrub(&w, 0.1);
            while view.paired_nav.is_some()
                || view
                    .playing
                    .iter()
                    .any(|p| p.as_ref().is_some_and(Playback::has_pending_navigation))
            {
                assert!(Instant::now() < deadline);
                view.play(&w);
                thread::sleep(Duration::from_millis(1));
            }
            assert!(!w.get_duck_timeline_label().is_empty());
            w.set_training_focus(18);
            view.end_comparison(&w);
            view.play(&w);
            assert!(!w.get_duck_compare());
            assert_ne!(w.get_training_focus(), 18);
            assert_eq!(w.get_duck_timeline_label(), "");
            assert_eq!(w.get_duck_timeline_fraction(), 0.0);
            assert_eq!(w.get_duck_current_id(), "Awaiting first visit");
            assert_eq!(w.get_duck_current_frame().size().width, 0);
            assert!(
                w.get_duck_current_outputs()
                    .iter()
                    .all(|row| !row.available),
                "cleared left pane should contain only unavailable placeholder outputs"
            );
            assert_eq!(w.get_duck_best_id(), "Awaiting champion");
            assert_eq!(w.get_duck_best_frame().size().width, 0);
            assert!(
                w.get_duck_best_outputs().iter().all(|row| !row.available),
                "cleared right pane should contain only unavailable placeholder outputs"
            );
            view.close_inspector(&w);
            assert_eq!(w.get_training_preview_mode(), 2);
        }
    }

    #[test]
    fn brain_inspector_save_exports_champion_to_creature_brain_library() {
        let root = tempfile::tempdir().unwrap();
        let run_dir = root.path().join("duck-clock").join("run-save-test");
        let mut config = TrainerConfig::spaceling();
        config.population = 4;
        config.cases_per_generation = 1;
        config.generations = 1;
        config.seed = 13;
        let mut trainer = Trainer::new(config.clone(), run_dir.clone()).unwrap();
        trainer.run_generation().unwrap();
        let expected_id = Trainer::read_champion(&run_dir).unwrap().id().to_owned();

        let (w, mut view) = make_test_view();
        view.local_root = root.path().join("duck-clock");
        view.config = config;
        view.id = "run-save-test".into();
        view.completed = 1;
        view.last_champion_gen = Some(1);
        view.source = Some(RunSource::Local(run_dir));
        w.set_launcher_visible(true);
        w.set_training_visible(true);
        w.set_training_setup(false);
        w.set_duck_job(true);
        w.set_duck_inspect(1);

        view.brain_command(&w, "training.duck.brain.save").unwrap();
        let lib_dir = engine_agent::creature_brains::library_dir(root.path());
        let catalog = engine_agent::creature_brains::list(&lib_dir);
        assert!(catalog.warnings.is_empty());
        assert_eq!(catalog.entries.len(), 1);
        assert_eq!(catalog.entries[0].genome_id, expected_id);
        assert_eq!(catalog.entries[0].origin.task, CreatureTask::Spaceling);
        assert_eq!(catalog.entries[0].origin.generation, Some(1));
        assert!(
            view.brain_save_notice
                .as_deref()
                .is_some_and(|s| s.contains(&catalog.entries[0].slug))
        );
    }

    #[test]
    fn random_course_lens_auto_advances_respects_pin_and_brain_button_toggles_closed() {
        let dir = tempfile::tempdir().unwrap();
        let mut trainer = Trainer::new(
            TrainerConfig {
                population: 4,
                cases_per_generation: 1,
                generations: 2,
                seed: 19,
                case_mix: vec![CoursePattern::ClockDuck(Pattern::Steps)],
                auto_curriculum: true,
                ..Default::default()
            },
            dir.path().to_path_buf(),
        )
        .unwrap();
        let g1 = trainer.run_generation().unwrap();

        let (w, mut view) = make_test_view();
        w.set_launcher_visible(true);
        w.set_training_visible(true);
        w.set_training_setup(false);
        w.set_duck_job(true);
        w.set_training_preview_mode(2);
        w.set_training_preview_speed(0);
        w.set_training_preview_follow(true);
        view.source = Some(RunSource::Local(dir.path().to_path_buf()));
        view.event(&w, Event::Finished(Box::new(g1)));
        view.state = State::Running;
        view.publish(&w);

        // Switching into Random rolls a fresh course on the active tier.
        view.best_lens = inspector::BestLens::Random;
        view.roll_random_course();
        view.sync_compare_properties(&w);
        view.play(&w);
        assert_eq!(w.get_duck_best_lens_label(), "Random");
        assert_eq!(w.get_duck_right_heading(), "Random course");
        let first_case = view.random_course.expect("first random course");
        assert_eq!(
            first_case.pattern(),
            CoursePattern::ClockDuck(Pattern::Steps)
        );

        // Drive playback until terminal and trigger 2s post-visit dwell -> rolls a new course.
        let deadline = Instant::now() + Duration::from_secs(60);
        while !view.playing[1].as_ref().is_some_and(Playback::terminal) {
            assert!(
                Instant::now() < deadline,
                "timed out finishing random course"
            );
            let player = view.playing[1].as_mut().unwrap();
            if player.ready() {
                player.step();
            } else {
                thread::sleep(Duration::from_millis(1));
            }
        }
        view.playing[1].as_mut().unwrap().terminal_time = Duration::from_secs(3);
        view.play(&w);
        let second_case = view.random_course.expect("auto-advanced random course");
        assert_ne!(first_case.seed(), second_case.seed());
        assert_ne!(first_case.entrance_right(), second_case.entrance_right());

        // When pinned (`follow = false`), finishing loops instead of rolling a new course.
        w.set_training_preview_follow(false);
        while !view.playing[1].as_ref().is_some_and(Playback::terminal) {
            assert!(
                Instant::now() < deadline,
                "timed out finishing pinned random course"
            );
            let player = view.playing[1].as_mut().unwrap();
            if player.ready() {
                player.step();
            } else {
                thread::sleep(Duration::from_millis(1));
            }
        }
        view.playing[1].as_mut().unwrap().terminal_time = Duration::from_secs(3);
        view.play(&w);
        assert_eq!(view.random_course, Some(second_case));

        // Clicking Brain opens Brain Inspector; clicking Brain again on the same pane closes it,
        // whereas clicking the Best rail tab keeps Brain Inspector open.
        view.brain_command(&w, "training.duck.brain.best").unwrap();
        assert_eq!(w.get_duck_inspect(), 1);
        view.brain_command(&w, "training.preview.best").unwrap();
        assert_eq!(w.get_duck_inspect(), 1);
        view.brain_command(&w, "training.duck.brain.best").unwrap();
        assert_eq!(w.get_duck_inspect(), -1);
    }

    #[test]
    fn ship_brain_inspector_exposes_six_channels_and_saves_ship_brain() {
        let root = tempfile::tempdir().unwrap();
        let run_dir = root.path().join("duck-clock").join("run-ship-inspect");
        let mut config = TrainerConfig::spacewars_ship();
        config.population = 4;
        config.islands = 2;
        config.cases_per_generation = 1;
        config.generations = 1;
        config.seed = 23;
        let mut trainer = Trainer::new(config.clone(), run_dir.clone()).unwrap();
        let g1 = trainer.run_generation().unwrap();

        let (w, mut view) = make_test_view();
        view.local_root = root.path().join("duck-clock");
        view.id = "run-ship-inspect".into();
        view.source = Some(RunSource::Local(run_dir));
        w.set_launcher_visible(true);
        w.set_training_visible(true);
        w.set_training_setup(false);
        w.set_duck_job(true);
        w.set_training_preview_mode(1);
        w.set_training_preview_speed(0);
        view.event(&w, Event::Finished(Box::new(g1)));
        view.state = State::Running;
        view.publish(&w);

        view.brain_command(&w, "training.duck.brain.current")
            .unwrap();
        assert_eq!(w.get_duck_inspect(), 0);
        let action_labels: Vec<String> = w
            .get_duck_action_labels()
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(
            action_labels,
            vec!["Turn", "Thrust", "Brake", "Wings", "Cannon", "Laser"]
        );
        assert_eq!(w.get_duck_current_outputs().row_count(), 6);
        assert_eq!(
            w.get_duck_current_outputs().row_data(0).unwrap().name,
            "Turn"
        );

        view.brain_command(&w, "training.duck.brain.step").unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        while w.get_duck_current_outputs().row_count() < 6 || w.get_duck_drivers().row_count() < 8 {
            assert!(Instant::now() < deadline, "timed out inspecting ship brain");
            view.play(&w);
            thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(w.get_duck_current_outputs().row_count(), 6);
        assert_eq!(w.get_duck_drivers().row_count(), 8);

        view.brain_command(&w, "training.duck.brain.cannon")
            .unwrap();
        assert_eq!(w.get_duck_action(), 4);
        assert_eq!(w.get_training_focus(), 127);
        view.play(&w);
        assert!(w.get_duck_inspect_status().starts_with("Decision "));

        view.brain_command(&w, "training.duck.brain.laser").unwrap();
        assert_eq!(w.get_duck_action(), 5);
        assert_eq!(w.get_training_focus(), 128);
        view.play(&w);
        assert!(w.get_duck_inspect_status().starts_with("Decision "));

        view.brain_command(&w, "training.duck.brain.save").unwrap();
        let lib_dir = engine_agent::creature_brains::library_dir(root.path());
        let catalog = engine_agent::creature_brains::list(&lib_dir);
        assert!(catalog.warnings.is_empty());
        assert_eq!(catalog.entries.len(), 1);
        assert_eq!(catalog.entries[0].origin.task, CreatureTask::SpacewarsShip);
        view.brain_command(&w, "training.duck.brain.close").unwrap();
        assert_eq!(w.get_duck_inspect(), -1);
    }

    #[test]
    fn mode_and_run_switches_auto_play_while_explicit_pause_holds() {
        let dir = tempfile::tempdir().unwrap();
        let mut trainer = Trainer::new(
            TrainerConfig {
                population: 4,
                cases_per_generation: 1,
                generations: 1,
                seed: 29,
                case_mix: vec![CoursePattern::ClockDuck(Pattern::Steps)],
                auto_curriculum: true,
                ..Default::default()
            },
            dir.path().to_path_buf(),
        )
        .unwrap();
        let g1 = trainer.run_generation().unwrap();

        let (w, mut view) = make_test_view();
        w.set_launcher_visible(true);
        w.set_training_visible(true);
        w.set_training_setup(false);
        w.set_duck_job(true);
        slint::ComponentHandle::window(&w).set_size(slint::LogicalSize::new(1024., 768.));
        w.set_training_preview_mode(2);
        inspector::set_speed(&w, 1); // 2x
        view.resume_speed = 1;
        view.source = Some(RunSource::Local(dir.path().to_path_buf()));
        view.event(&w, Event::Finished(Box::new(g1)));

        // Completing or stopping a run keeps playback unpaused.
        view.event(&w, Event::Complete);
        view.publish(&w);
        assert!(w.get_duck_result());
        assert!(!w.get_duck_replay_paused());
        assert_eq!(w.get_training_preview_speed(), 1);
        view.play(&w);

        // On a completed/stopped run, finishing a visit loops after the 2s dwell on both panes.
        let deadline = Instant::now() + Duration::from_secs(30);
        while !view.playing[1].as_ref().is_some_and(Playback::terminal) {
            assert!(Instant::now() < deadline, "timed out finishing best replay");
            let p = view.playing[1].as_mut().unwrap();
            if p.ready() {
                p.step();
            } else {
                thread::sleep(Duration::from_millis(1));
            }
        }
        let end_tick = view.playing[1].as_ref().unwrap().current_tick();
        view.playing[1].as_mut().unwrap().terminal_time = Duration::from_secs(3);
        view.play(&w);
        assert!(!w.get_duck_replay_paused());
        assert!(
            view.playing[1].as_ref().unwrap().current_tick() < end_tick,
            "completed run Best replay should loop smoothly instead of freezing"
        );

        // Pane 0 (Latest) also loops on a stopped/completed run instead of waiting forever for a visit.
        w.set_training_preview_mode(1);
        view.play(&w);
        while !view.playing[0].as_ref().is_some_and(Playback::terminal) {
            assert!(
                Instant::now() < deadline,
                "timed out finishing latest replay"
            );
            let p = view.playing[0].as_mut().unwrap();
            if p.ready() {
                p.step();
            } else {
                thread::sleep(Duration::from_millis(1));
            }
        }
        let latest_end = view.playing[0].as_ref().unwrap().current_tick();
        view.playing[0].as_mut().unwrap().terminal_time = Duration::from_secs(3);
        view.play(&w);
        assert!(
            view.playing[0].as_ref().unwrap().current_tick() < latest_end,
            "stopped/completed Latest replay should loop smoothly instead of waiting for live visits"
        );

        // Explicit pause holds still; opening Brain Inspector while paused preserves the pause.
        view.pause_playback(&w);
        assert!(w.get_duck_replay_paused());
        assert_eq!(w.get_training_preview_speed(), 3);
        view.brain_command(&w, "training.duck.brain.best").unwrap();
        assert_eq!(w.get_duck_inspect(), 1);
        assert!(
            w.get_duck_replay_paused(),
            "opening Brain while paused should keep the paused frame for inspection"
        );

        // Closing Brain Inspector, entering Compare / Vs Scripted / Lesion, or resetting a run all auto-play at resume_speed (2x).
        view.brain_command(&w, "training.duck.brain.close").unwrap();
        assert!(!w.get_duck_replay_paused());
        assert_eq!(w.get_training_preview_speed(), 1);

        for cmd in [
            "training.duck.brain.compare",
            "training.duck.brain.vs_scripted",
            "training.duck.brain.lesion",
        ] {
            view.pause_playback(&w);
            assert!(w.get_duck_replay_paused());
            view.brain_command(&w, cmd).unwrap();
            assert!(
                !w.get_duck_replay_paused(),
                "{cmd} must auto-play instead of starting paused"
            );
            assert_eq!(w.get_training_preview_speed(), 1);
        }

        // Switching to a new run via reset() also auto-plays instead of staying paused.
        view.pause_playback(&w);
        assert!(w.get_duck_replay_paused());
        view.reset(&w, TrainerConfig::default());
        assert!(!w.get_duck_replay_paused());
        assert_eq!(w.get_training_preview_speed(), 1);
    }

    #[test]
    fn resolve_viewer_run_query_matches_label_id_prefix_and_exact_name() {
        let runs = vec![RunCardSummary {
            name: "managed/run-smb-v3-1798398752".into(),
            run_id: "rid-smb3".into(),
            task: CreatureTask::NesSmb,
            completed: 185,
            generations: 8000,
            is_live: true,
            is_managed: true,
            selected: false,
            state: RemoteRunState::Running,
            seed: 1,
            population: 100,
            cases_per_generation: 6,
            islands: 4,
            adaptive_mutation: true,
            auto_curriculum: true,
            curriculum_tier: Some(1),
            mix_label: "SMB T1 1-2".into(),
            phase: Some(Phase::Normal),
            champion_generation: Some(185),
            champion_worse_exits: 1,
            champion_better_exits: 1,
            episodes_per_second: 46.0,
            left_exit_rate: None,
            right_exit_rate: None,
            fall_rate: None,
            run_rate: None,
            progress_sparkline: vec![],
        }];
        let queue = QueueSnapshot {
            items: vec![engine_agent::remote::QueueItem {
                id: 28,
                label: "smb-v3".into(),
                spec: engine_agent::remote::QueueJobSpec::Train {
                    config: TrainerConfig::nes_smb(None),
                    seed: None,
                },
                stop: engine_agent::remote::QueueStopConditions::default(),
                auto_analyze: true,
                status: engine_agent::remote::QueueJobStatus::Running,
                paused: false,
                task: Some(CreatureTask::NesSmb),
                run_dir_name: Some("run-smb-v3-1798398752".into()),
                run_dir_path: Some(
                    "/var/lib/spacewars-trainer/managed/run-smb-v3-1798398752".into(),
                ),
                run_id: Some("rid-smb3".into()),
                started_at_unix: Some(1),
                finished_at_unix: None,
                elapsed_seconds: 100,
                elapsed_ms: 100_000,
                completed_generations: 185,
                target_generations: 8000,
                curriculum_tier: Some(1),
                reason: None,
                report_path: None,
            }],
            ..QueueSnapshot::default()
        };
        for query in [
            "managed/run-smb-v3-1798398752",
            "run-smb-v3-1798398752",
            "smb-v3",
            "28",
            "#28",
        ] {
            assert_eq!(
                resolve_viewer_run_query(query, &runs, &queue).unwrap(),
                "managed/run-smb-v3-1798398752",
                "query={query}"
            );
        }
        assert!(resolve_viewer_run_query("missing-run", &runs, &queue).is_err());
    }

    #[test]
    fn switching_between_identical_replay_instances_does_not_retain_other_pane_drivers() {
        let (w, _view) = make_test_view();
        w.set_duck_action(1);
        let case = CreatureCase::ClockDuck(scenario_clock::duck_training::DuckCase {
            pattern: engine_common::ClockDuckCoursePattern::Steps,
            entrance_right: false,
            ..scenario_clock::duck_training::DuckCase::seeded(7)
        });
        let genome = Arc::new(spacewars_ai::c3::C3Genome::random(42, 0));

        // Two distinct playback instances of the exact same visit, paused at
        // different ticks: pane A already has attribution, pane B does not yet.
        let mut pane_a = Playback::new_live(
            "Same".into(),
            1,
            Arc::clone(&genome),
            case,
            C3Lesion::None,
            Arc::new(AtomicBool::new(true)),
        )
        .unwrap();
        let mut pane_b = Playback::new_live(
            "Same".into(),
            1,
            Arc::clone(&genome),
            case,
            C3Lesion::None,
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap();

        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while pane_a.decision().is_none() || pane_b.decision().is_none() {
            assert!(std::time::Instant::now() < deadline);
            if pane_a.available_steps() > 0 && pane_a.decision().is_none() {
                pane_a.step();
            }
            if pane_b.available_steps() > 0 && pane_b.decision().is_none() {
                pane_b.step();
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        // Advance pane B to a later tick without attribution so its pending
        // attribution job takes non-zero time and its tick differs from pane A.
        for _ in 0..25 {
            while pane_b.available_steps() == 0 {
                assert!(std::time::Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(2));
            }
            pane_b.step();
        }
        assert!(pane_a.decision().unwrap().attribution.is_some());
        assert!(pane_b.decision().unwrap().attribution.is_none());
        assert_ne!(
            pane_a.drivers_identity(1),
            pane_b.drivers_identity(1),
            "distinct playback instances of the same visit must have distinct driver identities"
        );

        let mut shown_drivers_key = None;
        inspector::publish_decision(&w, &mut pane_a, None, true, &mut shown_drivers_key);
        assert_eq!(w.get_duck_drivers().row_count(), 8);
        assert_eq!(shown_drivers_key, Some(pane_a.drivers_identity(1)));
        let log_img = w.get_duck_polar().to_rgb8().expect("log polar image");

        // Toggling Log -> Linear on the same paused decision immediately re-renders.
        inspector::publish_decision(&w, &mut pane_a, None, false, &mut shown_drivers_key);
        let lin_img = w.get_duck_polar().to_rgb8().expect("linear polar image");
        assert_ne!(
            log_img.as_slice(),
            lin_img.as_slice(),
            "toggling polar_log_scale must re-render the polar radar even while paused"
        );

        // Switching to pane B while its attribution is pending must clear pane A's
        // bars rather than displaying pane A's drivers under pane B's tick.
        inspector::publish_decision(&w, &mut pane_b, None, true, &mut shown_drivers_key);
        assert_eq!(
            w.get_duck_drivers().row_count(),
            0,
            "switching to another playback instance with pending attribution must not retain the previous pane's bars"
        );
        assert_eq!(shown_drivers_key, None);
    }
}
