//! Unified C3 creature training view host; navigation never starts/stops evaluation.

use engine_agent::training_workers::{WorkerConfig, available_workers};
use slint::{ComponentHandle, ModelRc, Timer, TimerMode};
use spacewars_control::{UiAction, UiControl};
use std::{cell::Cell, path::PathBuf, rc::Rc, time::Duration};

use crate::MainWindow;

/// Genomes a new Clock duck run keeps, whether Auto-start or a person starts it.
const DUCK_POPULATION: i32 = 50;
/// Genomes a new Super Mario Bros. full-game curriculum run keeps by default.
const SMB_POPULATION: i32 = 100;

pub(crate) struct Training {
    // Stop refreshing before joining the worker at application shutdown.
    _timer: Timer,
    _replay_timer: Timer,
    _duck: crate::duck_training::Job,
}

/// An idle training activity reopens the saved job before considering a new run.
pub(crate) fn autostart_clock(window: &MainWindow) {
    window.invoke_training_open();
    if window.get_training_has_job() {
        window.set_training_setup(false);
        if window.get_duck_job() && window.get_training_can_resume() {
            window.invoke_training_command("training.resume".into());
        }
        return;
    }
    window.set_training_recipe(crate::duck_training::RECIPE);
    window.set_training_population(DUCK_POPULATION);
    window.set_training_generations(25_000);
    publish_setup(window);
    window.invoke_training_command("training.start".into());
}

#[derive(Debug, Clone)]
pub(crate) struct RemoteStartup {
    pub address: String,
    pub read_only: bool,
}

#[cfg(test)]
pub(crate) fn install(
    window: &MainWindow,
    root: PathBuf,
) -> Result<Training, engine_agent::evolution::EvolutionError> {
    install_inner(window, root, None, None, None)
}

#[cfg(test)]
pub(crate) fn install_with_duck_cases(
    window: &MainWindow,
    root: PathBuf,
    cases_per_generation: usize,
) -> Result<Training, engine_agent::evolution::EvolutionError> {
    install_inner(window, root, None, None, Some(cases_per_generation))
}

#[cfg(test)]
pub(crate) fn install_with_remote(
    window: &MainWindow,
    root: PathBuf,
    remote: RemoteStartup,
) -> Result<Training, engine_agent::evolution::EvolutionError> {
    install_inner(window, root, None, Some(remote), None)
}

pub(crate) fn install_with_replay(
    window: &MainWindow,
    root: PathBuf,
    archive: Option<(
        PathBuf,
        engine_agent::trainer::Generation,
        Vec<engine_agent::trainer::GenerationSummary>,
    )>,
    remote: Option<RemoteStartup>,
) -> Result<Training, engine_agent::evolution::EvolutionError> {
    #[cfg(test)]
    {
        install_inner(window, root, archive, remote, None)
    }
    #[cfg(not(test))]
    {
        install_inner(window, root, archive, remote)
    }
}

fn install_inner(
    window: &MainWindow,
    root: PathBuf,
    archive: Option<(
        PathBuf,
        engine_agent::trainer::Generation,
        Vec<engine_agent::trainer::GenerationSummary>,
    )>,
    remote: Option<RemoteStartup>,
    #[cfg(test)] duck_cases: Option<usize>,
) -> Result<Training, engine_agent::evolution::EvolutionError> {
    let restore_local = archive.is_none() && remote.is_none();
    #[cfg(test)]
    let duck = {
        let mut duck = crate::duck_training::install(root, restore_local, false)
            .map_err(|e| engine_agent::evolution::EvolutionError(e.to_string()))?;
        if let Some(cases) = duck_cases {
            duck.client.set_cases_per_generation(cases);
        }
        duck
    };
    #[cfg(not(test))]
    let duck = crate::duck_training::install(root, restore_local, true)
        .map_err(|e| engine_agent::evolution::EvolutionError(e.to_string()))?;
    let setup_workers = Rc::new(Cell::new(WorkerConfig::default()));
    publish_idle(window, setup_workers.get());
    publish_setup(window);
    duck.client.sync_seed_label(window);

    let weak = window.as_weak();
    window.on_training_open(move || {
        let Some(window) = weak.upgrade() else { return };
        if !window.get_launcher_visible() || window.get_launcher_busy() {
            return;
        }
        window.set_launcher_focus_index(7);
        window.set_training_setup(!window.get_training_has_job());
        window.set_training_focus(0);
        window.set_training_visible(true);
    });
    let weak = window.as_weak();
    let duck_plot = duck.client.clone();
    window.on_duck_plot_resized(move |width, height| {
        if let Some(window) = weak.upgrade() {
            duck_plot.resize_plot(&window, width, height);
        }
    });
    let weak = window.as_weak();
    let duck_scrub = duck.client.clone();
    window.on_duck_scrub(move |fraction| {
        if let Some(window) = weak.upgrade() {
            duck_scrub.scrub(&window, fraction);
        }
    });
    let weak = window.as_weak();
    let duck_watch = duck.client.clone();
    window.on_duck_insights_watch(move |index| {
        if let Some(window) = weak.upgrade()
            && let Err(error) = duck_watch.watch_insight(&window, index)
        {
            window.set_training_error(error.into());
        }
    });
    let weak = window.as_weak();
    let duck_runs_plot = duck.client.clone();
    window.on_duck_runs_race_plot_resized(move |width, height| {
        if let Some(window) = weak.upgrade() {
            duck_runs_plot.resize_runs_plot(&window, width, height);
        }
    });
    let weak = window.as_weak();
    let duck_runs_open = duck.client.clone();
    window.on_duck_runs_open_index(move |index| {
        if let Some(window) = weak.upgrade()
            && let Err(error) = duck_runs_open.runs_open_index(&window, index)
        {
            window.set_training_error(error.into());
        }
    });
    let weak = window.as_weak();
    let duck_runs_race = duck.client.clone();
    window.on_duck_runs_toggle_race(move |index| {
        if let Some(window) = weak.upgrade() {
            duck_runs_race.runs_toggle_race(&window, index);
        }
    });
    let weak = window.as_weak();
    let duck_runs_cmp = duck.client.clone();
    window.on_duck_runs_pick_compare(move |index| {
        if let Some(window) = weak.upgrade() {
            duck_runs_cmp.runs_pick_compare(&window, index);
        }
    });
    let weak = window.as_weak();
    let duck_runs_pin_best = duck.client.clone();
    window.on_duck_runs_pin_best(move |index| {
        if let Some(window) = weak.upgrade() {
            duck_runs_pin_best.runs_pin_best(&window, index);
        }
    });
    let weak = window.as_weak();
    let duck_active_chip = duck.client.clone();
    window.on_duck_select_active_chip(move |index| {
        if let Some(window) = weak.upgrade()
            && let Err(error) = duck_active_chip.select_active_chip(&window, index)
        {
            window.set_training_error(error.into());
        }
    });
    let weak = window.as_weak();
    let duck_q_resume = duck.client.clone();
    window.on_duck_queue_resume_row(move |index| {
        if let Some(window) = weak.upgrade()
            && let Err(error) = duck_q_resume.queue_resume_row(&window, index)
        {
            window.set_training_error(error.into());
        }
    });
    let weak = window.as_weak();
    let duck_q_up = duck.client.clone();
    window.on_duck_queue_move_up(move |index| {
        if let Some(window) = weak.upgrade()
            && let Err(error) = duck_q_up.queue_move_row(&window, index, -1)
        {
            window.set_training_error(error.into());
        }
    });
    let weak = window.as_weak();
    let duck_q_down = duck.client.clone();
    window.on_duck_queue_move_down(move |index| {
        if let Some(window) = weak.upgrade()
            && let Err(error) = duck_q_down.queue_move_row(&window, index, 1)
        {
            window.set_training_error(error.into());
        }
    });
    let weak = window.as_weak();
    let duck_q_remove = duck.client.clone();
    window.on_duck_queue_remove(move |index| {
        if let Some(window) = weak.upgrade()
            && let Err(error) = duck_q_remove.queue_remove_row(&window, index)
        {
            window.set_training_error(error.into());
        }
    });
    let weak = window.as_weak();
    let duck_q_pause = duck.client.clone();
    window.on_duck_queue_toggle_pause(move |index| {
        if let Some(window) = weak.upgrade()
            && let Err(error) = duck_q_pause.queue_toggle_pause_row(&window, index)
        {
            window.set_training_error(error.into());
        }
    });

    let weak = window.as_weak();
    let duck_commands = duck.client.clone();
    let workers_state = Rc::clone(&setup_workers);
    window.on_training_command(move |id| {
        let Some(window) = weak.upgrade() else { return };
        if !window.get_training_visible() || !window.get_launcher_visible() {
            return;
        }
        if id.starts_with("host.training.") {
            if let Err(error) = duck_commands.host_command(&window, id.as_str()) {
                window.set_training_error(error.into());
            } else {
                window.set_training_error("".into());
            }
            return;
        }
        if !inventory(&window)
            .iter()
            .any(|c| c.id == id.as_str() && c.enabled)
        {
            return;
        }
        if matches!(id.as_str(), "training.host.next" | "training.host.previous") {
            let direction = if id.ends_with("previous") { -1 } else { 1 };
            if let Err(error) = duck_commands.cycle_host(&window, direction) {
                window.set_training_error(error.into());
            } else {
                publish_setup(&window);
            }
            return;
        }
        let is_manager_view = !window.get_training_setup();
        // Back from Steer, Insights, or Runs Dashboard returns to the replays, as the Back key does.
        let id = if is_manager_view && window.get_duck_steering() && id == "training.back" {
            "training.duck.steer".into()
        } else if is_manager_view && window.get_duck_insights() && id == "training.back" {
            "training.duck.insights".into()
        } else if is_manager_view && window.get_duck_runs_open() && id == "training.back" {
            "training.duck.runs".into()
        } else {
            id
        };
        if is_manager_view
            && (id.starts_with("training.duck.")
                || matches!(
                    id.as_str(),
                    "training.preview.current"
                        | "training.preview.best"
                        | "training.preview.split"
                        | "training.preview.speed"
                        | "training.preview.goals"
                        | "training.pause"
                        | "training.resume"
                        | "training.stop"
                ))
        {
            if let Err(error) = duck_commands.command(&window, id.as_str()) {
                window.set_training_error(error.into());
            }
            return;
        }
        match id.as_str() {
            "training.workers.previous" | "training.workers.next" => {
                let options = worker_options();
                let current = workers_state.get();
                let index = options.iter().position(|c| *c == current).unwrap_or(1) as i32;
                let delta = if id.ends_with("previous") { -1 } else { 1 };
                let next = options[(index + delta).rem_euclid(options.len() as i32) as usize];
                workers_state.set(next);
                let label = worker_label(next);
                window.set_training_worker_label(label.clone().into());
                if !window.get_training_has_job() {
                    window.set_training_worker_status(format!("Workers · {label}").into());
                }
                publish_setup(&window);
            }
            "training.preview.speed" => {
                let index = (window.get_training_preview_speed() + 1).rem_euclid(4);
                window.set_training_preview_speed(index);
                window.set_training_preview_speed_label(
                    ["1×", "2×", "4×", "Still"][index as usize].into(),
                );
            }
            "training.preview.follow" => {
                window.set_training_preview_follow(!window.get_training_preview_follow());
            }
            "training.preview.goals" => {
                window.set_training_preview_goals(!window.get_training_preview_goals());
            }
            "training.back" => {
                duck_commands.disarm_stop(&window);
                window.set_training_visible(false);
            }
            "training.new" => {
                duck_commands.disarm_stop(&window);
                duck_commands.close_runs_dash(&window);
                if duck_commands.is_remote() {
                    window.set_training_population(DUCK_POPULATION);
                    window.set_training_generations(2_000);
                }
                window.set_training_setup(true);
                window.set_training_focus(0);
                publish_setup(&window);
                duck_commands.sync_seed_label(&window);
            }
            "training.current" => {
                window.set_training_setup(false);
                window.set_training_focus(0);
            }
            "training.start" => {
                if let Err(error) = duck_commands.start(&window, workers_state.get()) {
                    window.set_training_error(error.into());
                }
            }
            "training.initial.reset" => {
                duck_commands.reset_seed(&window);
            }
            "training.initial.next" | "training.initial.previous" => {
                let direction = if id.ends_with("previous") { -1 } else { 1 };
                duck_commands.cycle_seed(&window, direction);
            }
            id => {
                adjust(&window, id);
                duck_commands.sync_seed_label(&window);
            }
        }
    });

    let timer = Timer::default();
    let weak = window.as_weak();
    let duck_view = duck.client.clone();
    timer.start(TimerMode::Repeated, Duration::from_millis(100), move || {
        if let Some(window) = weak.upgrade() {
            let _ = duck_view.poll(&window);
        }
    });
    let replay_timer = Timer::default();
    let replay_weak = window.as_weak();
    let duck_replay = duck.client.clone();
    replay_timer.start(TimerMode::Repeated, Duration::from_millis(16), move || {
        if let Some(window) = replay_weak.upgrade() {
            duck_replay.tick_replay(&window);
        }
    });
    if let Some((directory, record, history)) = archive {
        window.invoke_training_open();
        duck.client.watch(window, directory, record, history);
    } else if let Some(remote_cfg) = remote {
        window.invoke_training_open();
        duck.client
            .attach_remote(window, &remote_cfg.address, remote_cfg.read_only)
            .map_err(engine_agent::evolution::EvolutionError)?;
    } else {
        duck.client.sync_host_picker(window);
    }
    Ok(Training {
        _timer: timer,
        _replay_timer: replay_timer,
        _duck: duck,
    })
}

pub(crate) fn publish_idle(window: &MainWindow, worker_config: WorkerConfig) {
    let label = worker_label(worker_config);
    window.set_training_worker_label(label.clone().into());
    window.set_training_worker_status(format!("Workers · {label}").into());
    window.set_training_has_job(false);
    window.set_training_run_id("".into());
    window.set_training_active(false);
    window.set_training_status("Ready".into());
    window.set_training_status_code("ready".into());
    window.set_training_snapshot("{\"state\":\"ready\"}".into());
    window.set_training_error("".into());
    window.set_training_can_start(true);
    window.set_training_can_pause(false);
    window.set_training_can_resume(false);
    window.set_training_can_stop(false);
    window.set_training_launcher_label("Training".into());
    window.set_training_run_label("Creature training · This device".into());
    window.set_training_progress_label("Choose a trainee to begin".into());
    window.set_training_progress(0.0);
    window.set_training_points(ModelRc::default());
}

pub(crate) fn worker_options() -> Vec<WorkerConfig> {
    worker_options_for(available_workers())
}

pub(crate) fn worker_options_for(capacity: usize) -> Vec<WorkerConfig> {
    let capacity = capacity.max(1);
    let mut options: Vec<_> = [50, 75, 90]
        .into_iter()
        .map(|target_cpu_percent| WorkerConfig::Auto {
            target_cpu_percent,
            max_workers: 0,
        })
        .collect();
    let mut counts: Vec<_> = [1, 2, 4, 8, 16, 32, 64]
        .into_iter()
        .filter(|n| *n <= capacity)
        .collect();
    if !counts.contains(&capacity) {
        counts.push(capacity);
    }
    options.extend(
        counts
            .into_iter()
            .map(|workers| WorkerConfig::Fixed { workers }),
    );
    options
}

pub(crate) fn worker_label(config: WorkerConfig) -> String {
    match config {
        WorkerConfig::Auto {
            target_cpu_percent, ..
        } => format!("Auto {target_cpu_percent}%"),
        WorkerConfig::Fixed { workers } => format!("Fixed {workers}"),
    }
}

pub(crate) fn publish_setup(window: &MainWindow) {
    let task = crate::duck_training::task_for_recipe(window.get_training_recipe());
    match task {
        engine_common::CreatureTask::ClockDuck => {
            window.set_training_recipe_label("Clock duck · Parkour".into());
            window.set_training_setup_detail(
                "Cross the Clock course, clear its gaps and leave by the exit.".into(),
            );
            window.set_training_budget(
                format!(
                    "Shared polar senses · Creature controls · {}",
                    window.get_training_worker_label()
                )
                .into(),
            );
        }
        engine_common::CreatureTask::ClockCrow => {
            window.set_training_recipe_label("Clock crow · Joust Flight".into());
            window.set_training_setup_detail(
                "Joust-flight Clock crow courses: perches, solid digits & forage pecking.".into(),
            );
            window.set_training_budget(
                format!(
                    "Crow polar senses · Move, flap bias, flap & peck · {}",
                    window.get_training_worker_label()
                )
                .into(),
            );
        }
        engine_common::CreatureTask::ClockTank => {
            window.set_training_recipe_label("Clock tank · Artillery Duel".into());
            window.set_training_setup_detail(
                "Clock Tanks & Scorched Earth duels: hill range, destructible digits & dodging CPUs."
                    .into(),
            );
            window.set_training_budget(
                format!(
                    "Tank polar senses · Drive, aim, power & fire · {}",
                    window.get_training_worker_label()
                )
                .into(),
            );
        }
        engine_common::CreatureTask::Spaceling => {
            window.set_training_recipe_label("Spaceling · Parkour".into());
            window.set_training_setup_detail(
                "Unified flat & rotating-planet parkour: footing, dwell, gaps, jetpack, water & grip."
                    .into(),
            );
            window.set_training_budget(
                format!(
                    "Spaceling polar senses · Move, jump/jetpack & grip · {}",
                    window.get_training_worker_label()
                )
                .into(),
            );
        }
        engine_common::CreatureTask::SpacewarsShip => {
            window.set_training_recipe_label("Spacewars ship · Flight & Combat".into());
            window.set_training_setup_detail(
                "Unified 6-action Spacewars ship training: zero-g flight, planet terrain, landing, gunnery & 1v1 dogfight."
                    .into(),
            );
            window.set_training_budget(
                format!(
                    "Ship polar senses · Turn, thrust, brake, wings, cannon & laser · {}",
                    window.get_training_worker_label()
                )
                .into(),
            );
        }
        engine_common::CreatureTask::NesFalling => {
            window.set_training_recipe_label("NES · Falling".into());
            window.set_training_setup_detail(
                "Bundled NES cartridge: dodge rising bars, preserve lives & collect coins.".into(),
            );
            window.set_training_budget(
                format!(
                    "Shared polar senses · NES pad controls · {}",
                    window.get_training_worker_label()
                )
                .into(),
            );
        }
        engine_common::CreatureTask::NesSmb => {
            window.set_training_recipe_label("NES · Super Mario Bros.".into());
            window.set_training_setup_detail(
                "User-supplied NTSC SMB1 ROM (roms/ or SPACEWARS_NES_SMB_ROM): Worlds 1–8 curriculum."
                    .into(),
            );
            window.set_training_budget(
                format!(
                    "Full SMB1 polar senses (terrain, lifts, enemies, firebars, water) · 4 islands · {}",
                    window.get_training_worker_label()
                )
                .into(),
            );
        }
        engine_common::CreatureTask::NesSmbGym => {
            window.set_training_recipe_label("NES · SMB1 Gym".into());
            window.set_training_setup_detail(
                "Procedural 5-tier SMB1 Gym inside authentic NTSC SMB1 ROM: bidirectional sprint basics, multi-waypoint rooms, scrolling runs, obstacle combos, and perturbed real-stage slices."
                    .into(),
            );
            window.set_training_budget(
                format!(
                    "Same SMB1 polar senses (transferable to real SMB1) · 4 islands · {}",
                    window.get_training_worker_label()
                )
                .into(),
            );
        }
        engine_common::CreatureTask::NesContra => {
            window.set_training_recipe_label("NES · Contra".into());
            window.set_training_setup_detail(
                "User-supplied NTSC Contra ROM (roms/ or SPACEWARS_NES_CONTRA_ROM): 8-stage + full-game curriculum."
                    .into(),
            );
            window.set_training_budget(
                format!(
                    "Contra polar senses (8-way aim, terrain, enemies, bullets, bosses) · 4 islands · {}",
                    window.get_training_worker_label()
                )
                .into(),
            );
        }
        engine_common::CreatureTask::NesSmb2 => {
            window.set_training_recipe_label("NES · Super Mario Bros. 2".into());
            window.set_training_setup_detail(
                "User-supplied NTSC SMB2 ROM (roms/ or SPACEWARS_NES_SMB2_ROM): 4-character, 20-stage curriculum."
                    .into(),
            );
            window.set_training_budget(
                format!(
                    "SMB2 polar senses (tiles, doors, veggies, keys, bosses, 4 heroes) · 4 islands · {}",
                    window.get_training_worker_label()
                )
                .into(),
            );
        }
        engine_common::CreatureTask::NesBubbleBobble => {
            window.set_training_recipe_label("NES · Bubble Bobble".into());
            window.set_training_setup_detail(
                "User-supplied NTSC Bubble Bobble ROM (roms/ or SPACEWARS_NES_BUBBLE_BOBBLE_ROM): 1P/2P Co-Op, 112 rounds + Super Drunk."
                    .into(),
            );
            window.set_training_budget(
                format!(
                    "Bubble Bobble polar senses (24×32 tiles, airflow, bubbles, enemies, 2P partner) · 4 islands · {}",
                    window.get_training_worker_label()
                )
                .into(),
            );
        }
        engine_common::CreatureTask::NesSmb3 => {
            window.set_training_recipe_label("NES · Super Mario Bros. 3".into());
            window.set_training_setup_detail(
                "User-supplied NTSC SMB3 ROM (roms/ or SPACEWARS_NES_SMB3_ROM): 90 stages across Worlds 1–8, Fortresses, Airships, Bowser."
                    .into(),
            );
            window.set_training_budget(
                format!(
                    "SMB3 polar senses (live WRAM tiles, slopes, lifts, projectiles, P-meter, boss HP) · 4 islands · {}",
                    window.get_training_worker_label()
                )
                .into(),
            );
        }
        engine_common::CreatureTask::NesLifeForce => {
            window.set_training_recipe_label("NES · Life Force".into());
            window.set_training_setup_detail(
                "User-supplied NTSC Life Force ROM (roms/ or SPACEWARS_NES_LIFE_FORCE_ROM): 6 alternating H/V stages, 1P/2P Co-Op, Gradius power-ups, bosses."
                    .into(),
            );
            window.set_training_budget(
                format!(
                    "Life Force polar senses (live terrain bitmap, enemies, bullets, capsules, power bar, boss HP, 2P partner) · 4 islands · {}",
                    window.get_training_worker_label()
                )
                .into(),
            );
        }
    }
    window.set_training_seed_label(
        format!("{} random C3 genomes", window.get_training_population()).into(),
    );
    window.set_training_time_cap_label(
        format_time_cap_label(window.get_training_time_cap_minutes()).into(),
    );
}

fn format_time_cap_label(minutes: i32) -> String {
    if minutes <= 0 {
        "No limit".into()
    } else if minutes >= 60 && minutes % 60 == 0 {
        format!("{}h cap", minutes / 60)
    } else {
        format!("{minutes}m cap")
    }
}

fn cycle(value: i32, values: &[i32], direction: i32) -> i32 {
    let index = values.iter().position(|v| *v == value).unwrap_or(0) as i32;
    values[(index + direction).rem_euclid(values.len() as i32) as usize]
}

fn adjust(window: &MainWindow, id: &str) {
    let direction = if id.ends_with("previous") { -1 } else { 1 };
    if id.starts_with("training.recipe.") {
        let recipe = (window.get_training_recipe() + direction)
            .rem_euclid(crate::duck_training::RECIPE_COUNT);
        window.set_training_recipe(recipe);
        window.set_training_generations(8);
        match crate::duck_training::task_for_recipe(recipe) {
            engine_common::CreatureTask::NesSmb
            | engine_common::CreatureTask::NesSmbGym
            | engine_common::CreatureTask::NesContra
            | engine_common::CreatureTask::NesSmb2
            | engine_common::CreatureTask::NesBubbleBobble
            | engine_common::CreatureTask::NesSmb3
            | engine_common::CreatureTask::NesLifeForce => {
                window.set_training_population(SMB_POPULATION);
            }
            _ => {
                window.set_training_population(DUCK_POPULATION);
            }
        }
    } else if id.starts_with("training.population.") {
        const PRESETS: &[i32] = &[8, 16, 32, DUCK_POPULATION, 64, SMB_POPULATION, 128];
        window.set_training_population(cycle(window.get_training_population(), PRESETS, direction));
    } else if id.starts_with("training.time_cap.") {
        let next = cycle(
            window.get_training_time_cap_minutes(),
            &[0, 60, 120, 240, 480],
            direction,
        );
        window.set_training_time_cap_minutes(next);
        window.set_training_time_cap_label(format_time_cap_label(next).into());
    } else if id.starts_with("training.generations.") {
        const PRESETS: &[i32] = &[
            1, 4, 8, 16, 32, 48, 64, 100, 250, 500, 1_000, 2_500, 5_000, 7_500, 10_000, 25_000,
            50_000, 100_000,
        ];
        let current = window.get_training_generations();
        let next = if direction > 0 {
            PRESETS
                .iter()
                .find(|&&n| n > current)
                .unwrap_or(&PRESETS[0])
        } else {
            PRESETS
                .iter()
                .rev()
                .find(|&&n| n < current)
                .unwrap_or(&PRESETS[PRESETS.len() - 1])
        };
        window.set_training_generations(*next);
    } else if id.starts_with("training.seed.") {
        window.set_training_seed((window.get_training_seed() - 1 + direction).rem_euclid(99) + 1);
    }
    publish_setup(window);
}

pub(crate) fn inventory(window: &MainWindow) -> Vec<UiControl> {
    if !window.get_training_setup() {
        return crate::duck_training::inventory(window);
    }
    let mut controls = vec![
        UiControl::new("training.status", "Run state", false)
            .with_value(window.get_training_status_code().to_string()),
        UiControl::new("training.snapshot", "Training job", false)
            .with_value(window.get_training_snapshot().to_string()),
    ];
    for direction in ["previous", "next"] {
        controls.push(
            UiControl::new(
                format!("training.workers.{direction}"),
                "Training workers",
                true,
            )
            .with_value(window.get_training_worker_label().to_string()),
        );
    }
    controls.push(
        UiControl::new("training.workers.status", "Worker usage", false)
            .with_value(window.get_training_worker_status().to_string()),
    );
    if window.get_training_host_picker_visible() {
        for direction in ["previous", "next"] {
            controls.push(
                UiControl::new(format!("training.host.{direction}"), "Training host", true)
                    .with_value(window.get_training_host_label().to_string()),
            );
        }
    }
    for (field, label, value) in [
        (
            "recipe",
            "Trainee / recipe",
            window.get_training_recipe_label().to_string(),
        ),
        (
            "population",
            "Population",
            window.get_training_population().to_string(),
        ),
        (
            "generations",
            "Generations",
            window.get_training_generations().to_string(),
        ),
        ("seed", "Run seed", window.get_training_seed().to_string()),
    ] {
        for direction in ["previous", "next"] {
            controls.push(
                UiControl::new(
                    format!("training.{field}.{direction}"),
                    label,
                    window.get_training_can_start(),
                )
                .with_value(value.clone()),
            );
        }
    }
    for direction in ["previous", "next"] {
        controls.push(
            UiControl::new(
                format!("training.initial.{direction}"),
                "Initial genomes",
                window.get_training_can_start(),
            )
            .with_value(window.get_training_seed_label().to_string()),
        );
    }
    controls.push(
        UiControl::new(
            "training.initial.reset",
            "Use recipe initial population",
            window.get_training_can_start(),
        )
        .with_value(window.get_training_seed_label().to_string()),
    );
    if window.get_duck_queue_can_edit() {
        for direction in ["previous", "next"] {
            controls.push(
                UiControl::new(
                    format!("training.time_cap.{direction}"),
                    "Time cap",
                    window.get_training_can_start(),
                )
                .with_value(window.get_training_time_cap_label().to_string()),
            );
        }
    }
    controls.push(UiControl::new(
        "training.start",
        if window.get_duck_queue_can_edit() && window.get_duck_queue_has_active() {
            "Add to queue"
        } else {
            "Start training"
        },
        window.get_training_can_start(),
    ));
    controls.push(UiControl::new(
        "training.current",
        "View saved run",
        window.get_training_has_job(),
    ));
    controls.push(UiControl::new("training.back", "Back", true));
    controls
}

pub(crate) fn selected_id(window: &MainWindow) -> std::borrow::Cow<'static, str> {
    if !window.get_training_setup() {
        return crate::duck_training::selected_id(window);
    }
    let id = match window.get_training_focus() {
        0 => "training.recipe.next",
        1 => "training.population.next",
        2 => "training.generations.next",
        3 => "training.seed.next",
        4 => "training.initial.next",
        5 => "training.start",
        7 => "training.current",
        9 => "training.workers.next",
        10 if window.get_training_host_picker_visible() => "training.host.next",
        11 if window.get_duck_queue_can_edit() => "training.time_cap.next",
        _ => "training.back",
    };
    std::borrow::Cow::Borrowed(id)
}

pub(crate) fn handle_action(window: &MainWindow, action: UiAction) {
    if !window.get_training_setup() {
        crate::duck_training::handle_action(window, action);
        return;
    }
    let current = window.get_training_focus();
    let has_time_cap = window.get_duck_queue_can_edit();
    let move_focus = |delta: i32| {
        let mut order = vec![0, 1, 2, 3, 4];
        if has_time_cap {
            order.push(11);
        }
        order.push(5);
        order.push(6);
        if window.get_training_has_job() {
            order.push(7);
        }
        order.push(9);
        if window.get_training_host_picker_visible() {
            order.push(10);
        }
        let pos = order.iter().position(|&f| f == current).unwrap_or(0) as i32;
        let next_pos =
            crate::ui_navigation::moved_selection(pos, order.len() as i32, delta) as usize;
        window.set_training_focus(order[next_pos]);
    };
    match action {
        UiAction::Up | UiAction::Down => move_focus(if action == UiAction::Up { -1 } else { 1 }),
        UiAction::Left | UiAction::Right if current == 9 => {
            window.invoke_training_command(if action == UiAction::Left {
                "training.workers.previous".into()
            } else {
                "training.workers.next".into()
            });
        }
        UiAction::Left | UiAction::Right
            if window.get_training_host_picker_visible() && current == 10 =>
        {
            window.invoke_training_command(if action == UiAction::Left {
                "training.host.previous".into()
            } else {
                "training.host.next".into()
            });
        }
        UiAction::Left | UiAction::Right if has_time_cap && current == 11 => {
            window.invoke_training_command(if action == UiAction::Left {
                "training.time_cap.previous".into()
            } else {
                "training.time_cap.next".into()
            });
        }
        UiAction::Left | UiAction::Right if current < 4 => {
            let field =
                ["recipe", "population", "generations", "seed"][current.clamp(0, 3) as usize];
            let direction = if action == UiAction::Left {
                "previous"
            } else {
                "next"
            };
            window.invoke_training_command(format!("training.{field}.{direction}").into());
        }
        UiAction::Left | UiAction::Right if current == 4 => {
            window.invoke_training_command(if action == UiAction::Left {
                "training.initial.previous".into()
            } else {
                "training.initial.next".into()
            });
        }
        UiAction::Left | UiAction::Right => {
            move_focus(if action == UiAction::Left { -1 } else { 1 })
        }
        UiAction::Confirm => window.invoke_training_command(selected_id(window).as_ref().into()),
        UiAction::Back | UiAction::Controls => {
            window.invoke_training_command("training.back".into())
        }
        UiAction::Start => {} // Start must not accidentally launch a match or a training run.
    }
}
