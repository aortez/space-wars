//! Training views observe a worker; navigation never starts/stops evaluation.

use engine_agent::training_job::{JobSnapshot, JobSpec, JobState, Recipe, TrainingManager};
use engine_agent::training_workers::{WorkerConfig, available_workers};
use slint::{ComponentHandle, Model, ModelRc, Timer, TimerMode, VecModel};
use spacewars_control::{UiAction, UiControl};
use std::{path::PathBuf, time::Duration};

use crate::{MainWindow, TrainingPoint};

/// Genomes a new Clock duck run keeps, whether Auto-start or a person starts it.
const DUCK_POPULATION: i32 = 50;
/// Genomes a new Super Mario Bros. full-game curriculum run keeps by default.
const SMB_POPULATION: i32 = 100;

pub(crate) struct Training {
    // Stop refreshing before joining the worker at application shutdown.
    _timer: Timer,
    _replay_timer: Timer,
    _preview: crate::training_preview::Preview,
    _history: crate::training_history::Browser,
    _manager: TrainingManager,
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
    let manager = TrainingManager::new(root.clone())?;
    let restore_local = archive.is_none() && remote.is_none();
    #[cfg(test)]
    let duck = {
        let mut duck = crate::duck_training::install(root.clone(), restore_local, false)
            .map_err(|e| engine_agent::evolution::EvolutionError(e.to_string()))?;
        if let Some(cases) = duck_cases {
            duck.client.set_cases_per_generation(cases);
        }
        duck
    };
    #[cfg(not(test))]
    let duck = crate::duck_training::install(root.clone(), restore_local, true)
        .map_err(|e| engine_agent::evolution::EvolutionError(e.to_string()))?;
    let history = crate::training_history::install(window, root)
        .map_err(|e| engine_agent::evolution::EvolutionError(e.to_string()))?;
    let control = manager.control();
    let preview = crate::training_preview::install(window, control.clone())
        .map_err(|e| engine_agent::evolution::EvolutionError(e.to_string()))?;
    publish(window, &control.snapshot());
    publish_setup(window);
    let weak = window.as_weak();
    window.on_training_open(move || {
        let Some(window) = weak.upgrade() else { return };
        if !window.get_launcher_visible() || window.get_launcher_busy() {
            return;
        }
        window.set_launcher_focus_index(7);
        window.set_training_setup(!window.get_training_has_job());
        window.set_training_focus(0);
        window.set_training_history(false);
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
    let commands = control.clone();
    let duck_commands = duck.client.clone();
    window.on_training_command(move |id| {
        let Some(window) = weak.upgrade() else { return };
        if !window.get_training_visible() || !window.get_launcher_visible() {
            return;
        }
        if !inventory(&window)
            .iter()
            .any(|c| c.id == id.as_str() && c.enabled)
        {
            return;
        }
        let is_duck_view =
            window.get_duck_job() && !window.get_training_setup() && !window.get_training_history();
        if matches!(id.as_str(), "training.host.next" | "training.host.previous") {
            let direction = if id.ends_with("previous") { -1 } else { 1 };
            if let Err(error) = duck_commands.cycle_host(&window, direction) {
                window.set_training_error(error.into());
            } else {
                publish_setup(&window);
            }
            return;
        }
        // Back from Steer, Insights, or Runs Dashboard returns to the replays, as the Back key does.
        let id = if is_duck_view && window.get_duck_steering() && id == "training.back" {
            "training.duck.steer".into()
        } else if is_duck_view && window.get_duck_insights() && id == "training.back" {
            "training.duck.insights".into()
        } else if is_duck_view && window.get_duck_runs_open() && id == "training.back" {
            "training.duck.runs".into()
        } else {
            id
        };
        if is_duck_view
            && (id.starts_with("training.duck.")
                || matches!(
                    id.as_str(),
                    "training.preview.current"
                        | "training.preview.best"
                        | "training.preview.split"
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
        let result = match id.as_str() {
            "training.workers.previous" | "training.workers.next" => {
                let options = worker_options();
                let current = commands.snapshot().workers.unwrap().config;
                let index = options.iter().position(|c| *c == current).unwrap_or(1) as i32;
                let delta = if id.ends_with("previous") { -1 } else { 1 };
                let next = options[(index + delta).rem_euclid(options.len() as i32) as usize];
                commands
                    .set_workers(next)
                    .map(|()| window.set_training_worker_label(worker_label(next).into()))
            }
            id if id.starts_with("training.history.") => {
                window.invoke_history_command(id.into());
                return;
            }
            id if id.starts_with("training.preview.") => {
                crate::training_preview::command(&window, id);
                return;
            }
            "training.back" => {
                duck_commands.disarm_stop(&window);
                window.set_training_visible(false);
                return;
            }
            "training.new" => {
                duck_commands.disarm_stop(&window);
                duck_commands.close_runs_dash(&window);
                if duck_commands.is_remote() {
                    if crate::duck_training::task_for_recipe(window.get_training_recipe()).is_none()
                    {
                        window.set_training_recipe(crate::duck_training::RECIPE);
                    }
                    window.set_training_population(DUCK_POPULATION);
                    window.set_training_generations(2_000);
                }
                window.set_training_setup(true);
                window.set_training_focus(0);
                publish_setup(&window);
                if crate::duck_training::task_for_recipe(window.get_training_recipe()).is_some() {
                    duck_commands.sync_seed_label(&window);
                }
                return;
            }
            "training.current" => {
                window.set_training_setup(false);
                window.set_training_focus(0);
                return;
            }
            "training.start"
                if crate::duck_training::task_for_recipe(window.get_training_recipe())
                    .is_some() =>
            {
                let worker_config = commands
                    .snapshot()
                    .workers
                    .map(|s| s.config)
                    .unwrap_or_default();
                if let Err(error) = duck_commands.start(&window, worker_config) {
                    window.set_training_error(error.into());
                }
                return;
            }
            "training.start" => {
                let result = setup_spec(&window).and_then(|spec| commands.start(spec));
                if result.is_ok() {
                    duck_commands.deselect(&window);
                    window.set_training_setup(false);
                    window.set_training_focus(0);
                }
                result
            }
            "training.initial.reset" => {
                if crate::duck_training::task_for_recipe(window.get_training_recipe()).is_some() {
                    duck_commands.reset_seed(&window);
                } else {
                    window.set_training_seed_genome("".into());
                    publish_setup(&window);
                }
                return;
            }
            "training.initial.next" | "training.initial.previous" => {
                if crate::duck_training::task_for_recipe(window.get_training_recipe()).is_some() {
                    let direction = if id.ends_with("previous") { -1 } else { 1 };
                    duck_commands.cycle_seed(&window, direction);
                } else {
                    window.set_training_seed_genome("".into());
                    publish_setup(&window);
                }
                return;
            }
            "training.pause" => commands.pause(),
            "training.resume" => commands.resume(),
            "training.stop" => commands.stop(),
            id => {
                adjust(&window, id);
                if crate::duck_training::task_for_recipe(window.get_training_recipe()).is_some() {
                    duck_commands.sync_seed_label(&window);
                }
                return;
            }
        };
        if !duck_commands.refresh(&window) {
            publish(&window, &commands.snapshot());
        }
        publish_setup(&window);
        if let Err(e) = result {
            window.set_training_error(e.to_string().into());
        }
    });
    let timer = Timer::default();
    let weak = window.as_weak();
    let duck_view = duck.client.clone();
    timer.start(TimerMode::Repeated, Duration::from_millis(100), move || {
        if let Some(window) = weak.upgrade()
            && !duck_view.poll(&window)
        {
            publish(&window, &control.snapshot());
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
        _preview: preview,
        _history: history,
        _manager: manager,
        _duck: duck,
    })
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

fn setup_spec(window: &MainWindow) -> Result<JobSpec, engine_agent::evolution::EvolutionError> {
    Ok(JobSpec {
        recipe: if window.get_training_recipe() == 0 {
            Recipe::StationaryArrival
        } else {
            Recipe::MixedArrival
        },
        seed: window.get_training_seed() as u64,
        population: window.get_training_population() as usize,
        generations: window.get_training_generations() as usize,
        initial_genomes: if window.get_training_seed_genome().is_empty() {
            None
        } else {
            Some(vec![
                serde_json::from_str(&window.get_training_seed_genome())
                    .map_err(|e| engine_agent::evolution::EvolutionError(e.to_string()))?,
            ])
        },
    })
}

pub(crate) fn publish_setup(window: &MainWindow) {
    if let Some(task) = crate::duck_training::task_for_recipe(window.get_training_recipe()) {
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
                    "Joust-flight Clock crow courses: perches, solid digits & forage pecking."
                        .into(),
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
                    "Bundled NES cartridge: dodge rising bars, preserve lives & collect coins."
                        .into(),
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
        }
        window.set_training_seed_label(
            format!("{} random C3 genomes", window.get_training_population()).into(),
        );
        window.set_training_time_cap_label(
            format_time_cap_label(window.get_training_time_cap_minutes()).into(),
        );
        return;
    }
    let spec = match setup_spec(window) {
        Ok(spec) => spec,
        Err(e) => {
            window.set_training_error(e.to_string().into());
            return;
        }
    };
    window.set_training_recipe_label(
        if spec.recipe == Recipe::StationaryArrival {
            "Stationary"
        } else {
            "Mixed arrivals"
        }
        .into(),
    );
    let cases = if spec.recipe == Recipe::StationaryArrival {
        "4 stationary arrivals"
    } else {
        "4 stationary + 4 moving + 4 inward arrivals"
    };
    let seeds = spec
        .initial_genomes
        .as_ref()
        .map_or(usize::from(spec.recipe == Recipe::MixedArrival), Vec::len);
    if let Some(genomes) = &spec.initial_genomes {
        let label = if let Some(genome) = genomes.first() {
            spacewars_ai::model::DenseModel::new(genome.clone())
                .map(|m| {
                    format!(
                        "{} + {} random",
                        &m.id()[..12],
                        spec.population.saturating_sub(seeds)
                    )
                })
                .unwrap_or_else(|_| "Invalid selected genome".into())
        } else {
            format!("{} random", spec.population)
        };
        window.set_training_seed_label(label.into());
    } else {
        window.set_training_seed_label(
            format!("{} saved + {} random", seeds, spec.population - seeds).into(),
        );
    }
    window
        .set_training_setup_detail(format!("{cases} · Guidance evolves; ship stays fixed.").into());
    window.set_training_budget(
        format!(
            "{} episode evaluations · Workers: {}",
            spec.population * spec.generations * spec.recipe.cases(),
            window.get_training_worker_label(),
        )
        .into(),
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
        let recipe = (window.get_training_recipe() + direction).rem_euclid(9);
        window.set_training_recipe(recipe);
        window.set_training_generations([48, 32, 8, 8, 8, 8, 8, 8, 8][recipe as usize]);
        match crate::duck_training::task_for_recipe(recipe) {
            Some(engine_common::CreatureTask::NesSmb) => {
                window.set_training_population(SMB_POPULATION);
            }
            Some(_) => {
                window.set_training_population(DUCK_POPULATION);
            }
            None => {
                if window.get_training_population() > 64 {
                    window.set_training_population(64);
                }
            }
        }
    } else if id.starts_with("training.population.") {
        let presets: &[i32] =
            if crate::duck_training::task_for_recipe(window.get_training_recipe()).is_some() {
                &[8, 16, 32, DUCK_POPULATION, 64, SMB_POPULATION, 128]
            } else {
                &[8, 16, 32, DUCK_POPULATION, 64]
            };
        window.set_training_population(cycle(window.get_training_population(), presets, direction));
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
        let presets =
            if crate::duck_training::task_for_recipe(window.get_training_recipe()).is_some() {
                PRESETS
            } else {
                &PRESETS[..PRESETS.partition_point(|&count| count <= 64)]
            };
        let current = window.get_training_generations();
        let next = if direction > 0 {
            presets
                .iter()
                .find(|&&n| n > current)
                .unwrap_or(&presets[0])
        } else {
            presets
                .iter()
                .rev()
                .find(|&&n| n < current)
                .unwrap_or(&presets[presets.len() - 1])
        };
        window.set_training_generations(*next);
    } else if id.starts_with("training.seed.") {
        window.set_training_seed((window.get_training_seed() - 1 + direction).rem_euclid(99) + 1);
    }
    publish_setup(window);
}

fn state_label(state: JobState) -> &'static str {
    match state {
        JobState::Loading => "Reading saved run…",
        JobState::Ready => "Ready",
        JobState::Starting => "Starting…",
        JobState::Running => "Training",
        JobState::Validating => "Checking fixed validation cases…",
        JobState::Saving => "Saving checkpoint…",
        JobState::PauseRequested => "Pausing after this candidate…",
        JobState::Paused => "Paused · checkpoint saved",
        JobState::ResumeRequested => "Resuming…",
        JobState::StopRequested => "Saving and stopping…",
        JobState::Stopped => "Stopped · checkpoint saved",
        JobState::Completed => "Completed · results saved",
        JobState::Failed => "Training needs attention",
        JobState::Unavailable => "Training unavailable",
    }
}

pub(crate) fn publish(window: &MainWindow, snapshot: &JobSnapshot) {
    if let Some(workers) = &snapshot.workers {
        window.set_training_worker_label(worker_label(workers.config).into());
        let cpu = workers
            .machine_cpu_percent
            .map_or_else(|| "CPU —".into(), |p| format!("CPU {p:.0}%"));
        window.set_training_worker_status(
            format!(
                "Workers {} / {} · {} · {} · {:.0} episodes/s",
                workers.active,
                workers.allowed,
                worker_label(workers.config),
                cpu,
                workers.episodes_per_second,
            )
            .into(),
        );
    }
    if snapshot.run_id.is_some() && !window.get_training_has_job() {
        window.set_training_setup(false);
    }
    window.set_training_has_job(snapshot.run_id.is_some());
    window.set_training_run_id(snapshot.run_id.as_deref().unwrap_or("").into());
    window.set_training_active(snapshot.state.busy());
    window.set_training_status(state_label(snapshot.state).into());
    window.set_training_status_code(
        serde_json::to_value(snapshot.state)
            .unwrap()
            .as_str()
            .unwrap()
            .into(),
    );
    window.set_training_snapshot(serde_json::to_string(snapshot).unwrap().into());
    window.set_training_error(snapshot.error.as_deref().unwrap_or("").into());
    window.set_training_validation(
        snapshot
            .validation
            .last()
            .map_or_else(
                || "Validation: waiting for a completed generation".into(),
                |v| {
                    format!(
                        "Validation · Gen {}: {} / {} arrivals · Outside selection",
                        v.generation,
                        v.arrivals(),
                        v.cases.len()
                    )
                },
            )
            .into(),
    );
    window
        .set_training_can_start(!snapshot.state.busy() && snapshot.state != JobState::Unavailable);
    window.set_training_can_pause(matches!(
        snapshot.state,
        JobState::Running | JobState::Validating | JobState::Saving
    ));
    window.set_training_can_resume(snapshot.can_resume);
    window.set_training_can_stop(
        snapshot.run_id.is_some()
            && matches!(
                snapshot.state,
                JobState::Running
                    | JobState::Validating
                    | JobState::Saving
                    | JobState::Paused
                    | JobState::Failed
            ),
    );
    window.set_training_launcher_label(
        if snapshot.state.busy() && snapshot.state != JobState::Loading {
            "Training · Active"
        } else if snapshot.can_resume {
            "Training · Saved run"
        } else {
            "Training"
        }
        .into(),
    );
    let Some(spec) = &snapshot.spec else {
        window.set_training_run_label("Ship guidance · This device".into());
        window.set_training_progress_label("Choose a curriculum to begin".into());
        window.set_training_progress(0.0);
        window.set_training_best("No completed generation yet".into());
        window.set_training_saved("".into());
        window.set_training_points(ModelRc::default());
        return;
    };
    let total = spec.population * spec.generations;
    let recipe = match spec.recipe {
        Recipe::StationaryArrival => "Stationary arrival",
        Recipe::MixedArrival => "Mixed arrivals",
        Recipe::DiagnosticLine => "Diagnostic line mover",
    };
    window.set_training_run_label(format!("{recipe} · Seed {} · This device", spec.seed).into());
    window.set_training_progress(snapshot.evaluated_candidates as f32 / total as f32);
    window.set_training_progress_label(
        format!(
            "Generations {} / {} · Candidates {} / {}",
            snapshot.completed_generations, spec.generations, snapshot.evaluated_candidates, total
        )
        .into(),
    );
    window.set_training_best(
        snapshot
            .history
            .last()
            .map_or_else(
                || "Evaluating the first generation…".into(),
                |h| {
                    format!(
                        "Selected best: {} / {} arrivals · Generation {}",
                        h.best_arrivals,
                        spec.recipe.cases(),
                        h.generation
                    )
                },
            )
            .into(),
    );
    let seconds = snapshot.evaluation_millis as f64 / 1000.0;
    window.set_training_saved(
        format!(
            "Saved {} candidates · {} episodes · {:.0}s evaluation",
            snapshot.saved_candidates, snapshot.evaluated_episodes, seconds
        )
        .into(),
    );
    let points: Vec<_> = snapshot
        .history
        .iter()
        .map(|h| TrainingPoint {
            best: h.best_arrivals as f32 / spec.recipe.cases() as f32,
            median: h.median_arrivals as f32 / spec.recipe.cases() as f32,
        })
        .collect();
    if !window
        .get_training_points()
        .iter()
        .eq(points.iter().cloned())
    {
        window.set_training_points(ModelRc::new(VecModel::from(points)));
    }
}

pub(crate) fn inventory(window: &MainWindow) -> Vec<UiControl> {
    if window.get_training_history() {
        return crate::training_history::inventory(window);
    }
    if window.get_duck_job() && !window.get_training_setup() {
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
    if window.get_training_setup() {
        for (field, label, value) in [
            (
                "recipe",
                "Curriculum",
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
        let is_creature =
            crate::duck_training::task_for_recipe(window.get_training_recipe()).is_some();
        if is_creature {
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
        }
        controls.push(
            UiControl::new(
                "training.initial.reset",
                "Use recipe initial population",
                window.get_training_can_start(),
            )
            .with_value(window.get_training_seed_label().to_string()),
        );
        if is_creature && window.get_duck_queue_can_edit() {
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
            if is_creature && window.get_duck_queue_can_edit() && window.get_duck_queue_has_active()
            {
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
    } else {
        for (id, label) in [
            ("progress", "Progress"),
            ("current", "Current replay"),
            ("best", "Best replay"),
            ("speed", "Replay speed"),
            ("follow", "Follow latest or pin replay"),
        ] {
            controls.push(UiControl::new(
                format!("training.preview.{id}"),
                label,
                window.get_training_has_job()
                    && (matches!(id, "progress" | "current" | "best")
                        || window.get_training_preview_mode() != 0),
            ));
        }
        controls.push(
            UiControl::new("training.preview.id", "Replay genome", false)
                .with_value(window.get_training_preview_id().to_string()),
        );
        controls.push(
            UiControl::new("training.preview.tick", "Replay tick", false)
                .with_value(window.get_training_preview_tick().to_string()),
        );
        controls.push(
            UiControl::new("training.preview.detail", "Replay details", false)
                .with_value(window.get_training_preview_detail().to_string()),
        );
        controls.push(UiControl::new(
            "training.pause",
            "Pause",
            window.get_training_can_pause(),
        ));
        controls.push(UiControl::new(
            "training.resume",
            "Resume",
            window.get_training_can_resume(),
        ));
        controls.push(UiControl::new(
            "training.stop",
            "Save and stop",
            window.get_training_can_stop(),
        ));
        controls.push(UiControl::new(
            "training.new",
            "New run",
            window.get_training_can_start(),
        ));
    }
    controls.push(UiControl::new("training.back", "Back", true));
    controls.push(UiControl::new(
        "training.history.open",
        "Saved history",
        true,
    ));
    controls
}

pub(crate) fn selected_id(window: &MainWindow) -> std::borrow::Cow<'static, str> {
    if window.get_training_history() {
        return std::borrow::Cow::Borrowed(crate::training_history::selected_id(window));
    }
    if window.get_duck_job() && !window.get_training_setup() {
        return crate::duck_training::selected_id(window);
    }
    let id = if window.get_training_setup() {
        match window.get_training_focus() {
            0 => "training.recipe.next",
            1 => "training.population.next",
            2 => "training.generations.next",
            3 => "training.seed.next",
            4 => {
                if crate::duck_training::task_for_recipe(window.get_training_recipe()).is_some() {
                    "training.initial.next"
                } else {
                    "training.initial.reset"
                }
            }
            5 => "training.start",
            7 => "training.current",
            8 => "training.history.open",
            9 => "training.workers.next",
            10 if window.get_training_host_picker_visible() => "training.host.next",
            11 if window.get_duck_queue_can_edit()
                && crate::duck_training::task_for_recipe(window.get_training_recipe())
                    .is_some() =>
            {
                "training.time_cap.next"
            }
            _ => "training.back",
        }
    } else {
        match window.get_training_focus() {
            0 if window.get_training_can_resume() => "training.resume",
            0 => "training.pause",
            1 => "training.stop",
            2 => "training.new",
            4 => "training.preview.progress",
            5 => "training.preview.current",
            6 => "training.preview.best",
            7 => "training.preview.speed",
            8 => "training.preview.follow",
            9 => "training.history.open",
            10 => "training.workers.next",
            11 if window.get_training_host_picker_visible() => "training.host.next",
            _ => "training.back",
        }
    };
    std::borrow::Cow::Borrowed(id)
}

pub(crate) fn handle_action(window: &MainWindow, action: UiAction) {
    if window.get_training_history() {
        crate::training_history::handle_action(window, action);
        return;
    }
    if window.get_duck_job() && !window.get_training_setup() {
        crate::duck_training::handle_action(window, action);
        return;
    }
    let setup = window.get_training_setup();
    let current = window.get_training_focus();
    let extra_host = i32::from(window.get_training_host_picker_visible());
    let has_time_cap = setup
        && window.get_duck_queue_can_edit()
        && crate::duck_training::task_for_recipe(window.get_training_recipe()).is_some();
    let host_focus = if setup { 10 } else { 11 };
    let move_focus = |delta: i32| {
        if setup {
            let mut order = vec![0, 1, 2, 3, 4];
            if has_time_cap {
                order.push(11);
            }
            order.push(5);
            order.push(6);
            if window.get_training_has_job() {
                order.push(7);
            }
            order.push(8);
            order.push(9);
            if window.get_training_host_picker_visible() {
                order.push(10);
            }
            let pos = order.iter().position(|&f| f == current).unwrap_or(0) as i32;
            let next_pos =
                crate::ui_navigation::moved_selection(pos, order.len() as i32, delta) as usize;
            window.set_training_focus(order[next_pos]);
        } else {
            let count = 11 + extra_host;
            let next = crate::ui_navigation::moved_selection(current, count, delta);
            window.set_training_focus(next);
        }
    };
    match action {
        UiAction::Up | UiAction::Down => move_focus(if action == UiAction::Up { -1 } else { 1 }),
        UiAction::Left | UiAction::Right if current == (if setup { 9 } else { 10 }) => {
            window.invoke_training_command(if action == UiAction::Left {
                "training.workers.previous".into()
            } else {
                "training.workers.next".into()
            });
        }
        UiAction::Left | UiAction::Right
            if window.get_training_host_picker_visible() && current == host_focus =>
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
        UiAction::Left | UiAction::Right if setup && current < 4 => {
            let field =
                ["recipe", "population", "generations", "seed"][current.clamp(0, 3) as usize];
            let direction = if action == UiAction::Left {
                "previous"
            } else {
                "next"
            };
            window.invoke_training_command(format!("training.{field}.{direction}").into());
        }
        UiAction::Left | UiAction::Right if setup && current == 4 => {
            if crate::duck_training::task_for_recipe(window.get_training_recipe()).is_some() {
                window.invoke_training_command(if action == UiAction::Left {
                    "training.initial.previous".into()
                } else {
                    "training.initial.next".into()
                });
            } else {
                window.invoke_training_command("training.initial.reset".into());
            }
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
