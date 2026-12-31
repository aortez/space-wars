//! Scenario client: Slint UI, input, rendering, settings, and scenario host.
//!
//! The compile-time registry hosts Clock, Falling, NES Library, Pizza, Rover
//! Lab, Spaceling Lab, Terrain Lab, and Spacewars, with Null retained as a hidden test
//! scenario.

#[cfg(test)]
mod aquarium_visual_tests;
mod autostart;
mod bedtime_backlight;
mod bluetooth;
mod camera_probe;
#[cfg(test)]
mod chess_board_visual_tests;
mod client_scenarios;
mod clock_art;
mod clock_controls;
mod clock_fonts;
mod clock_menu;
mod clock_settings_table;
mod controller_assignments;
mod controller_controls;
mod controller_profile;
mod creature_brain_host;
#[cfg(test)]
mod crow_visual_tests;
mod device_info;
mod director;
mod duck_training;
mod film;
mod frame_trace;
mod gamepad;
mod gpu_scene;
mod gpu_text;
mod host;
mod input;
mod ipc;
#[cfg(test)]
mod keyboard_tests;
mod launcher;
mod launcher_catalog;
#[cfg(test)]
mod lighting_presentation_contract;
mod match_world;
mod native_video;
mod nes_audio;
mod nes_realtime;
mod nes_roms;
mod network;
mod network_controls;
mod pizza_lab;
#[cfg(test)]
mod planetary_grass_visual_tests;
#[cfg(test)]
mod planetary_moss_visual_tests;
mod power_controls;
mod presentation_probe;
mod raster;
mod render;
mod renderer_policy;
mod scoreboard;
mod settings;
mod settings_writer;
mod sound_controls;
#[cfg(test)]
mod spider_visual_tests;
mod station_controls;
mod systemd_watchdog;
mod timezone_controls;
use engine_client::stations;
#[cfg(test)]
mod thruster_visual_tests;
mod training_controls;
mod ui_activation;
mod ui_inventory;
mod ui_navigation;
#[cfg(test)]
mod ui_render_tests;
mod updates;
#[cfg(test)]
mod water_visual_tests;

use std::cell::RefCell;
use std::env;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, RwLock};

use clap::{Parser, ValueEnum};
use engine_common::{
    ClockEventProfile, ClockSettings, ClockTimeFormat, CrashBehavior, MAX_PIZZA_BALL_SPAWN_RATE,
    MAX_PIZZA_DESIRED_BALLS, MAX_SPACEWARS_ASTEROID_PROBABILITY_PER_SEC,
    MAX_SPACEWARS_PLAYER_HEALTH_PERCENT, MAX_SPACEWARS_PLAYER_VIEW_HEIGHT,
    MAX_SPACEWARS_UNIVERSE_RADIUS, MIN_PIZZA_BALL_SPAWN_RATE,
    MIN_SPACEWARS_ASTEROID_PROBABILITY_PER_SEC, MIN_SPACEWARS_PLAYER_HEALTH_PERCENT,
    MIN_SPACEWARS_PLAYER_VIEW_HEIGHT, MIN_SPACEWARS_UNIVERSE_RADIUS, PizzaSettings, Settings,
    SpacewarsController, SpacewarsSettings,
};
#[cfg(test)]
use engine_core::SpacewarsConfig;
use scenario_pizza::{
    MAX_BENCHMARK_BALLS, PizzaBenchmarkConfig, PizzaBenchmarkWorkload, PizzaGravityModel,
    PizzaPhysicsBackend,
};
use settings::LoadStatus;
use slint::{ComponentHandle, Model, ModelRc, SharedString, Timer, VecModel};
use spacewars_control::{NO_ACTIVE_SCENARIO_DIAGNOSTICS, UiAction};
use tracing_subscriber::EnvFilter;

slint::include_modules!();

const PRESET_CUSTOM: &str = "Custom";
const PRESET_ORIGINAL: &str = "Original";
const PRESET_SMALL_DUEL: &str = "Small Duel";
const PRESET_DENSE_ASTEROIDS: &str = "Dense Asteroids";
const PRESET_LONG_GAME: &str = "Long Game";

type SharedNesRomCatalog = Rc<RefCell<nes_roms::NesRomCatalog>>;

#[derive(Parser, Debug)]
#[command(name = "engine-client", about = "Spacewars scenario host")]
struct Args {
    /// Open Art Studio and watch editable Clock PNGs in this folder.
    #[arg(long, value_name = "FOLDER", exclusive = true)]
    clock_art: Option<PathBuf>,

    /// Export missing Clock creature PNGs without opening a window.
    #[arg(long, value_name = "FOLDER", exclusive = true)]
    export_clock_art: Option<PathBuf>,

    #[command(flatten)]
    pizza_lab: pizza_lab::Options,
    #[command(flatten)]
    presentation: presentation_probe::Options,
    #[command(flatten)]
    film: film::Options,

    /// Ignore physical controllers for isolated automation; public API input stays active.
    #[arg(long)]
    ignore_physical_controllers: bool,

    /// Scenario to load.
    #[arg(long)]
    scenario: Option<String>,

    /// Launch a user-supplied iNES cartridge directly.
    #[arg(long, value_name = "PATH", conflicts_with = "scenario")]
    rom: Option<PathBuf>,

    /// Scenario seed.
    #[arg(long)]
    seed: Option<u64>,

    /// Force CrashBehavior::Freeze for this run without writing settings.
    #[arg(long)]
    dev: bool,

    /// Render an internal moving debug frame instead of an empty window.
    #[arg(long)]
    debug_render: bool,

    /// Add this many triangles to the debug render frame for renderer stress checks.
    #[arg(long, default_value_t = 0)]
    debug_triangles: usize,

    /// Start the selected scenario's visual benchmark workload in the UI.
    #[arg(long, conflicts_with = "benchmark_headless")]
    benchmark: bool,

    /// Run the selected scenario's benchmark without a window and print CSV rows.
    #[arg(long)]
    benchmark_headless: bool,

    /// Simulated seconds for --benchmark-headless (60 steps/frames per row).
    #[arg(long, default_value_t = 30, value_parser = clap::value_parser!(u64).range(1..=3600))]
    benchmark_seconds: u64,

    /// Warm the headless pipeline, then reset the seeded workload before measuring.
    #[arg(long, default_value_t = 2, value_parser = clap::value_parser!(u64).range(0..=120))]
    benchmark_warmup_seconds: u64,

    /// Logical headless viewport width, before raster scaling.
    #[arg(long, default_value_t = 1280, value_parser = clap::value_parser!(u32).range(64..=4096))]
    benchmark_width: u32,

    /// Logical headless viewport height, before raster scaling.
    #[arg(long, default_value_t = 720, value_parser = clap::value_parser!(u32).range(64..=4096))]
    benchmark_height: u32,

    /// Deterministic Clock fixture. Only used by headless Clock benchmarks.
    #[arg(long, value_enum, default_value = "idle")]
    clock_benchmark_case: client_scenarios::ClockBenchmarkCase,

    /// Fixed Marquee recipe for the Clock fixture, independent of saved settings.
    #[arg(long, default_value = "clock-wave", value_parser = parse_clock_benchmark_recipe)]
    clock_benchmark_recipe: engine_common::ClockMarqueePreset,

    /// The Clock fixture's theme, independent of saved settings: normal,
    /// christmas, or turning between them, fading on every frame.
    #[arg(long, value_enum, default_value = "normal")]
    clock_benchmark_theme: client_scenarios::ClockBenchmarkTheme,

    /// Deterministic Spacewars fixture for --benchmark and --benchmark-headless.
    #[arg(long, value_enum, default_value = "standard")]
    spacewars_benchmark_case: client_scenarios::SpacewarsBenchmarkCase,

    /// Optional CSV file path for --benchmark-headless output.
    #[arg(long)]
    benchmark_report: Option<PathBuf>,

    /// Pizza benchmark population. The visual default is intentionally inspectable.
    #[arg(long, default_value_t = scenario_pizza::DEFAULT_BENCHMARK_BALLS)]
    pizza_benchmark_balls: usize,

    /// Pizza benchmark physics implementation.
    #[arg(long, value_enum, default_value = "rapier")]
    pizza_benchmark_backend: PizzaBenchmarkBackendArg,

    /// Pizza benchmark gravity implementation/accuracy.
    #[arg(long, value_enum, default_value = "fast")]
    pizza_benchmark_gravity: PizzaBenchmarkGravityArg,

    /// Pizza benchmark workload shape.
    #[arg(long, value_enum, default_value = "dense")]
    pizza_benchmark_workload: PizzaBenchmarkWorkloadArg,

    /// Settings directory override. Useful for Pi/systemd services.
    #[arg(long)]
    config_dir: Option<PathBuf>,

    /// Watch a scored Clock training run from this directory in the native Training view.
    #[arg(long, conflicts_with = "scenario")]
    training_replay: Option<PathBuf>,

    /// Play a specific completed generation. Omit to play the latest winner.
    #[arg(long, requires = "training_replay")]
    training_generation: Option<u32>,

    /// Attach the native Training view to a remote `engine-agent serve` host (`host[:port]`).
    #[arg(long, conflicts_with_all = ["scenario", "training_replay"])]
    training_remote: Option<String>,

    /// Attach to `--training-remote` in view-only mode (disables pause/stop/steer edits).
    #[arg(long, requires = "training_remote")]
    training_read_only: bool,

    /// Legacy compatibility flag; only `raster` is supported.
    #[arg(long, hide = true, value_parser = parse_legacy_renderer)]
    renderer: Option<()>,

    /// Legacy compatibility flag; only `1.0` scale is supported.
    #[arg(long, hide = true, value_parser = parse_legacy_raster_scale)]
    raster_scale: Option<()>,

    /// Request fullscreen presentation for this run.
    #[arg(long, conflicts_with = "windowed")]
    fullscreen: bool,

    /// Force windowed presentation even if settings request fullscreen.
    #[arg(long)]
    windowed: bool,

    /// Pi/kiosk launch mode: fullscreen, direct launch, and no forced desktop backend.
    #[arg(long, conflicts_with = "windowed")]
    kiosk: bool,

    /// Open the on-screen touchscreen orientation diagnostic over the launcher.
    #[arg(long)]
    touch_test: bool,
}

fn parse_legacy_renderer(value: &str) -> Result<(), String> {
    match value.trim().to_ascii_lowercase().as_str() {
        "raster" => Ok(()),
        "vector" => Err(
            "vector renderer has been removed; engine-client always uses raster/GPU presentation"
                .into(),
        ),
        _ => Err(format!(
            "Unknown renderer {value:?}; engine-client always uses raster/GPU presentation"
        )),
    }
}

fn parse_legacy_raster_scale(value: &str) -> Result<(), String> {
    let parsed = value
        .trim()
        .parse::<f32>()
        .map_err(|_| format!("Invalid raster scale {value:?}"))?;
    if parsed.is_finite() && (parsed - 1.0).abs() <= 1.0e-4 {
        Ok(())
    } else {
        Err("--raster-scale has been removed; scenes always render at native 1x resolution".into())
    }
}

#[derive(Debug, Clone, Copy, Default, ValueEnum)]
enum PizzaBenchmarkBackendArg {
    Classic,
    #[default]
    Rapier,
}

impl From<PizzaBenchmarkBackendArg> for PizzaPhysicsBackend {
    fn from(value: PizzaBenchmarkBackendArg) -> Self {
        match value {
            PizzaBenchmarkBackendArg::Classic => Self::Classic,
            PizzaBenchmarkBackendArg::Rapier => Self::Rapier,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, ValueEnum)]
enum PizzaBenchmarkGravityArg {
    Exact,
    Full,
    #[default]
    Fast,
}

impl From<PizzaBenchmarkGravityArg> for PizzaGravityModel {
    fn from(value: PizzaBenchmarkGravityArg) -> Self {
        match value {
            PizzaBenchmarkGravityArg::Exact => Self::Exact,
            PizzaBenchmarkGravityArg::Full => Self::Full,
            PizzaBenchmarkGravityArg::Fast => Self::Fast,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, ValueEnum)]
enum PizzaBenchmarkWorkloadArg {
    Sparse,
    #[default]
    Dense,
    Churn,
}

impl From<PizzaBenchmarkWorkloadArg> for PizzaBenchmarkWorkload {
    fn from(value: PizzaBenchmarkWorkloadArg) -> Self {
        match value {
            PizzaBenchmarkWorkloadArg::Sparse => Self::Sparse,
            PizzaBenchmarkWorkloadArg::Dense => Self::Dense,
            PizzaBenchmarkWorkloadArg::Churn => Self::Churn,
        }
    }
}

impl Args {
    fn uses_debug_render(&self) -> bool {
        self.debug_render || self.debug_triangles != 0
    }

    fn uses_benchmark(&self) -> bool {
        self.benchmark || self.benchmark_headless
    }

    fn requests_direct_launch(&self) -> bool {
        self.scenario.is_some() || self.rom.is_some() || self.kiosk
    }

    fn benchmark_configuration(&self) -> host::BenchmarkConfiguration {
        host::BenchmarkConfiguration {
            pizza: PizzaBenchmarkConfig {
                backend: self.pizza_benchmark_backend.into(),
                gravity: self.pizza_benchmark_gravity.into(),
                workload: self.pizza_benchmark_workload.into(),
                ball_count: self.pizza_benchmark_balls.min(MAX_BENCHMARK_BALLS),
            },
            clock: client_scenarios::ClockBenchmarkConfig {
                case: self.clock_benchmark_case,
                marquee_preset: self.clock_benchmark_recipe,
                theme: self.clock_benchmark_theme,
            },
            spacewars: self.spacewars_benchmark_case,
        }
    }
}

fn parse_clock_benchmark_recipe(value: &str) -> Result<engine_common::ClockMarqueePreset, String> {
    engine_common::ClockMarqueePreset::CONCRETE
        .into_iter()
        .find(|preset| preset.as_str() == value)
        .ok_or_else(|| {
            format!(
                "Unknown Clock recipe {value:?}; choose {}",
                engine_common::ClockMarqueePreset::CONCRETE
                    .map(|p| p.as_str())
                    .join(", ")
            )
        })
}

#[derive(Debug, Clone, PartialEq)]
struct EffectiveLaunch {
    scenario: String,
    seed: u64,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = Args::parse();
    // Exporting does not require a display or a running game.
    if let Some(folder) = args.export_clock_art {
        return clock_art::export(&folder);
    }
    let pizza_lab = args.pizza_lab.config(
        args.scenario.as_deref(),
        args.uses_benchmark(),
        args.config_dir.is_some(),
    )?;

    // Offline stage-play filming runs entirely headlessly without touching user
    // settings, sockets, audio devices, or desktop/KMS displays.
    if args.film.is_active() {
        return film::run(&args.film);
    }

    // This experiment must not load/write settings, open a control socket,
    // initialize audio/input, or create a desktop/KMS display connection. The
    // explicit upload probe only opens a GPU render node for offscreen work.
    if args.presentation.benchmark_presentation {
        return presentation_probe::run(
            &args.presentation,
            args.benchmark_width,
            args.benchmark_height,
        );
    }

    let settings_path = settings_path_from_args(&args)?;
    let loaded_settings = settings::load_settings(&settings_path)?;
    let mut loaded = loaded_settings.settings;
    let mut needs_writeback = loaded_settings.status.needs_writeback();
    needs_writeback |= normalize_log_level(&mut loaded);

    init_tracing(&loaded);
    log_settings_load_status(&settings_path, &loaded_settings.status);
    // The bots' ground surveys give the same maps on any number of threads.
    // Leave a core for the thread that draws; past three threads, a survey
    // costs more CPU for less and less time saved.
    let survey_threads = std::thread::available_parallelism()
        .map_or(1, |cores| cores.get() - 1)
        .min(3);
    if let Err(error) =
        scenario_spacewars::surface_sortie::ground_navigation::use_survey_threads(survey_threads)
    {
        tracing::warn!(%error, "ground surveys stay on one thread.");
    }
    needs_writeback |= normalize_launch_settings(&mut loaded);
    needs_writeback |= normalize_spacewars_settings(&mut loaded);
    needs_writeback |= normalize_pizza_settings(&mut loaded);
    let effective_launch = effective_launch_options(&args, &loaded);
    let config_directory = settings_path
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    creature_brain_host::init_library(config_directory);
    let rom_catalog = Rc::new(RefCell::new(nes_roms::NesRomCatalog::new(config_directory)));
    {
        let mut catalog = rom_catalog.borrow_mut();
        if let Err(error) = catalog.refresh() {
            tracing::warn!(
                directory = %catalog.directory().display(),
                %error,
                "could not scan the NES ROM library."
            );
        }
    }

    if !args.uses_debug_render() {
        host::validate_scenario(effective_launch.scenario.as_str())?;
    }
    if args.uses_benchmark()
        && !host::scenario_registration(effective_launch.scenario.as_str()).is_some_and(
            |registration| {
                if args.benchmark_headless {
                    registration.capabilities.headless_benchmark
                } else {
                    registration.capabilities.benchmark
                }
            },
        )
    {
        return Err(format!(
            "scenario {:?} does not support benchmark mode",
            effective_launch.scenario
        )
        .into());
    }
    tracing::info!(
        path = %settings_path.display(),
        last_scenario = ?loaded.last_scenario,
        launch_scenario = %loaded.launch.scenario,
        launch_seed = loaded.launch.seed,
        crash_behavior = ?loaded.runtime.crash_behavior,
        "loaded settings."
    );

    let effective_crash_behavior = if args.dev {
        CrashBehavior::Freeze
    } else {
        loaded.runtime.crash_behavior
    };
    tracing::info!(
        scenario = %effective_launch.scenario,
        seed = effective_launch.seed,
        dev = args.dev,
        crash_behavior = ?effective_crash_behavior,
        "engine-client starting."
    );

    if args.benchmark_headless {
        host::run_benchmark(host::BenchmarkOptions {
            scenario: effective_launch.scenario.clone(),
            seed: effective_launch.seed,
            seconds: args.benchmark_seconds,
            warmup_seconds: args.benchmark_warmup_seconds,
            viewport: render::Viewport::new(
                args.benchmark_width as f32,
                args.benchmark_height as f32,
            ),
            report_path: args.benchmark_report.clone(),
            configuration: args.benchmark_configuration(),
            settings: loaded.clone(),
        })?;
        return Ok(());
    }

    let launch_directly = should_launch_directly(&args);
    // Select an explicit presentation renderer and successfully create its
    // window before saving startup settings.
    // Headless conversion returned above and never opens a graphics device.
    select_slint_backend(&args)?;
    let window = MainWindow::new()?;
    window.set_launcher_quit_available(launcher_quit_available());
    let startup_required = updates::startup_required();
    window.set_install_fenced(startup_required);
    if startup_required {
        window.set_launcher_visible(true);
    }
    renderer_policy::initialize(&window)?;
    let settings = Arc::new(RwLock::new(loaded));
    if !startup_required {
        save_startup_settings_if_needed(&settings, &settings_path, needs_writeback)?;
    }

    let settings_writer = settings_writer::SettingsWriter::new(settings_path.clone())?;
    let _settings_status = settings_writer::install_status(&window, settings_writer.clone());
    let scenario_controls = host::new_scenario_controls();
    {
        let chess_settings = Arc::clone(&settings);
        let chess_writer = settings_writer.clone();
        scenario_controls
            .borrow_mut()
            .set_chess_settings_sink(move |updated| {
                let snapshot = {
                    let mut current = chess_settings.write().unwrap();
                    current.chess = updated.normalized();
                    current.clone()
                };
                chess_writer.save(snapshot);
            });
    }
    let (input, gamepad_input) = input::new_shared_input();
    let _control_server = ipc::start_control_server(
        &window,
        ipc::control_socket_path(),
        Rc::clone(&scenario_controls),
        Rc::clone(&input),
        Rc::clone(&gamepad_input),
    );
    input::install_window_input(&window, Rc::clone(&input));
    let render_timer = Rc::new(RefCell::new(None));
    let launcher = install_launcher_callbacks(
        &window,
        Rc::clone(&render_timer),
        Rc::clone(&scenario_controls),
        Rc::clone(&input),
        Arc::clone(&settings),
        Rc::clone(&rom_catalog),
        settings_writer.clone(),
    );
    install_ingame_menu_callbacks(
        &window,
        Rc::clone(&render_timer),
        Rc::clone(&scenario_controls),
        Rc::clone(&input),
        Arc::clone(&settings),
        settings_writer.clone(),
        Rc::clone(&rom_catalog),
    );
    install_ui_navigation(&window);
    install_keyboard_navigation(&window, Rc::clone(&input));
    clock_controls::install(
        &window,
        Rc::clone(&scenario_controls),
        Arc::clone(&settings),
        settings_writer.clone(),
    );
    sound_controls::install(
        &window,
        Rc::clone(&scenario_controls),
        Arc::clone(&settings),
        settings_writer.clone(),
    );
    network_controls::install(&window);
    station_controls::install(
        &window,
        config_directory.to_owned(),
        scenario_controls.borrow().stations.clone(),
        Rc::clone(&rom_catalog),
    );
    {
        let lobby_launcher = Rc::clone(&launcher);
        let render_timer = Rc::clone(&render_timer);
        let controls = Rc::clone(&scenario_controls);
        let input = Rc::clone(&input);
        let weak = window.as_weak();
        window.on_stations_lobby_start(move || {
            let Some(w) = weak.upgrade() else { return };
            if w.get_install_fenced() || w.get_launcher_busy() {
                return;
            }
            let Some(request) = controls.borrow().stations.take_lobby_launch() else {
                return;
            };
            // If launched from Pause → Multiplayer, stop the active scenario cleanly first.
            if !w.get_launcher_visible() {
                if let Some(old_timer) = render_timer.borrow_mut().take() {
                    old_timer.stop();
                }
                w.set_remote_guest_active(false);
                controls.borrow_mut().clear();
                controls.borrow().wake_bedtime_full(&w);
                input.borrow_mut().clear();
                input.borrow_mut().clear_remote_seats();
                w.set_ingame_menu_visible(false);
                w.set_launcher_visible(true);
            }
            lobby_launcher.start_from_lobby(request);
        });
    }
    {
        let weak = window.as_weak();
        let render_timer = Rc::clone(&render_timer);
        let controls = Rc::clone(&scenario_controls);
        let input = Rc::clone(&input);
        let settings = Arc::clone(&settings);
        window.on_stations_watch_remote(move || {
            let Some(w) = weak.upgrade() else { return };
            if w.get_install_fenced() || w.get_launcher_busy() {
                return;
            }
            let offer_and_name =
                controls
                    .borrow()
                    .stations
                    .0
                    .borrow()
                    .as_ref()
                    .and_then(|worker| {
                        let view = worker.snapshot();
                        (!view.is_host)
                            .then(|| view.remote_offer.map(|offer| (offer, view.name)))?
                    });
            let Some((offer, local_station)) = offer_and_name else {
                return;
            };
            let current_settings = settings.read().unwrap().clone();
            let mut launch = launch_from_settings(&current_settings);
            launch.scenario = "remote".into();
            if let Some(old_timer) = render_timer.borrow_mut().take() {
                old_timer.stop();
            }
            let auto_join_lobby = offer.auto_join;
            controls
                .borrow()
                .stations
                .set_active_remote_session(offer.session_id);
            w.set_lobby_return_active(auto_join_lobby);
            w.set_stations_visible(false);
            hide_launcher_surfaces(&w);
            w.set_launcher_error_text("".into());
            match start_scenario_from_launch(
                &w,
                &launch,
                false,
                host::BenchmarkConfiguration::default(),
                Rc::clone(&controls),
                Rc::clone(&input),
                current_settings,
                client_scenarios::ScenarioAsset::Remote {
                    offer,
                    local_station,
                },
                std::array::from_fn(|_| None),
                false,
            ) {
                Ok(timer) => *render_timer.borrow_mut() = Some(timer),
                Err(error) => {
                    w.set_launcher_visible(true);
                    w.set_launcher_error_text(SharedString::from(error.to_string()));
                }
            }
        });
    }
    let _updates = updates::install(
        &window,
        Arc::clone(&settings),
        settings_writer.clone(),
        Rc::clone(&input),
    );
    let archive = args
        .training_replay
        .as_ref()
        .map(|dir| {
            engine_agent::trainer::Trainer::read_replay(dir, args.training_generation)
                .map(|(record, history)| (dir.clone(), record, history))
        })
        .transpose()
        .map_err(std::io::Error::other)?;
    let remote_startup =
        args.training_remote
            .as_ref()
            .map(|addr| training_controls::RemoteStartup {
                address: addr.clone(),
                read_only: args.training_read_only,
            });
    let _training = training_controls::install_with_replay(
        &window,
        config_directory.join("training"),
        archive,
        remote_startup,
    )?;
    device_info::install(
        &window,
        settings_path
            .parent()
            .unwrap_or(Path::new("."))
            .to_path_buf(),
    )?;
    timezone_controls::install(&window, Arc::clone(&settings))?;
    power_controls::install(&window)?;
    let _systemd_watchdog = systemd_watchdog::install(&window);
    clock_art::install(
        &window,
        clock_art::folder(args.clock_art.as_deref(), config_directory),
        Rc::clone(&launcher),
        Rc::clone(&scenario_controls),
        Arc::clone(&settings),
        settings_writer.clone(),
    );
    let _autostart = autostart::install(
        &window,
        launcher,
        Arc::clone(&settings),
        settings_writer.clone(),
        Rc::clone(&rom_catalog),
        !launch_directly
            && args.clock_art.is_none()
            && args.training_replay.is_none()
            && args.training_remote.is_none()
            && !args.uses_debug_render()
            && !args.uses_benchmark()
            && !args.touch_test,
    );
    if args.clock_art.is_some() {
        window.set_initial_width(920.0);
        window.set_initial_height(610.0);
        window
            .window()
            .set_size(slint::LogicalSize::new(920.0, 610.0));
    } else {
        apply_video_settings(&window, &args, &settings.read().unwrap());
    }
    let controllers = controller_controls::install(
        &window,
        Arc::clone(&settings),
        settings_writer.clone(),
        Rc::clone(&gamepad_input),
    );
    let _gamepad_timer = gamepad::start_gamepad_pump(
        &window,
        Rc::clone(&input),
        gamepad_input,
        controllers,
        args.ignore_physical_controllers,
    );

    let startup_error = Rc::new(RefCell::new(None::<String>));
    let _initial_launch = {
        let settings = Arc::clone(&settings);
        let settings_writer = settings_writer.clone();
        let render_timer = Rc::clone(&render_timer);
        let scenario_controls = Rc::clone(&scenario_controls);
        let input = Rc::clone(&input);
        let rom_catalog = Rc::clone(&rom_catalog);
        let startup_error = startup_error.clone();
        updates::after_startup(&window, move |window| {
            if startup_required
                && let Err(error) =
                    save_startup_settings_if_needed(&settings, &settings_path, needs_writeback)
            {
                *startup_error.borrow_mut() = Some(error.to_string());
                let _ = slint::quit_event_loop();
                return;
            }
            if args.touch_test {
                show_launcher(
                    window,
                    &effective_launch,
                    &settings,
                    &settings_writer,
                    &rom_catalog,
                );
                window.set_touch_test_visible(true);
            } else if args.uses_debug_render() {
                *render_timer.borrow_mut() =
                    Some(host::start_debug_render_loop(window, args.debug_triangles));
            } else if launch_directly {
                let scenario_settings = settings.read().unwrap().clone();
                let launch_result = resolve_launch_asset(
                    &effective_launch,
                    args.rom.as_deref(),
                    &scenario_settings,
                    &rom_catalog.borrow(),
                    settings_path.parent(),
                )
                .and_then(|asset| {
                    let asset = pizza_lab
                        .clone()
                        .map(client_scenarios::ScenarioAsset::PizzaLab)
                        .unwrap_or(asset);
                    start_scenario_from_launch(
                        window,
                        &effective_launch,
                        args.benchmark,
                        args.benchmark_configuration(),
                        Rc::clone(&scenario_controls),
                        Rc::clone(&input),
                        scenario_settings.clone(),
                        asset,
                        std::array::from_fn(|_| None),
                        false,
                    )
                    .map_err(|error| error.to_string())
                });
                match launch_result {
                    Ok(timer) => *render_timer.borrow_mut() = Some(timer),
                    Err(error) => {
                        tracing::error!(%error, "direct scenario launch failed; showing launcher.");
                        scenario_controls.borrow().wake_bedtime_full(window);
                        show_launcher(
                            window,
                            &effective_launch,
                            &settings,
                            &settings_writer,
                            &rom_catalog,
                        );
                        window.set_launcher_error_text(SharedString::from(error));
                    }
                }
            } else {
                show_launcher(
                    window,
                    &effective_launch,
                    &settings,
                    &settings_writer,
                    &rom_catalog,
                );
                if args.clock_art.is_some() {
                    window.invoke_art_open();
                }
            }
        })
    };

    window.run()?;
    if let Some(error) = startup_error.borrow_mut().take() {
        return Err(error.into());
    }
    // The window is closed: finish queued preference changes before a normal
    // application exit, without making the visible UI wait on storage.
    if settings_writer.status().pending {
        let snapshot = settings.read().unwrap().clone();
        settings_writer.save_blocking(snapshot)?;
    }
    Ok(())
}

fn effective_launch_options(args: &Args, settings: &Settings) -> EffectiveLaunch {
    let scenario = if args.rom.is_some() {
        "nes".into()
    } else if args.uses_benchmark() && args.scenario.is_none() {
        "spacewars-classic".into()
    } else {
        args.scenario
            .clone()
            .unwrap_or_else(|| settings.launch.scenario.clone())
    };

    EffectiveLaunch {
        scenario,
        seed: args.seed.unwrap_or(settings.launch.seed),
    }
}

fn normalize_launch_settings(settings: &mut Settings) -> bool {
    let mut changed = false;

    // Preserve selections saved while Spaceling Lab had its working name.
    if settings.launch.scenario == "human-lab" {
        settings.launch.scenario = "spaceling-lab".into();
        changed = true;
    }
    if settings.last_scenario.as_deref() == Some("human-lab") {
        settings.last_scenario = Some("spaceling-lab".into());
        changed = true;
    }

    let saved_scenario_is_launchable = host::scenario_registration(
        settings.launch.scenario.as_str(),
    )
    .is_some_and(|registration| {
        registration.launcher_category != client_scenarios::LauncherCategory::Hidden
    });
    if settings.launch.scenario.trim().is_empty() || !saved_scenario_is_launchable {
        tracing::warn!(
            scenario = %settings.launch.scenario,
            "invalid saved launch scenario; falling back to spacewars."
        );
        settings.launch.scenario = "spacewars".into();
        changed = true;
    }

    changed
}

fn normalize_spacewars_settings(settings: &mut Settings) -> bool {
    let normalized = settings.spacewars.normalized();
    if normalized == settings.spacewars {
        return false;
    }

    tracing::warn!(
        universe_radius = settings.spacewars.universe_radius,
        normalized_universe_radius = normalized.universe_radius,
        asteroid_probability_per_sec = settings.spacewars.asteroid_probability_per_sec,
        normalized_asteroid_probability_per_sec = normalized.asteroid_probability_per_sec,
        player_health_percent = settings.spacewars.player_health_percent,
        normalized_player_health_percent = normalized.player_health_percent,
        player_1_view_height = settings.spacewars.player_1_view_height,
        normalized_player_1_view_height = normalized.player_1_view_height,
        player_2_view_height = settings.spacewars.player_2_view_height,
        normalized_player_2_view_height = normalized.player_2_view_height,
        "invalid saved Spacewars setup; using normalized values."
    );
    settings.spacewars = normalized;
    true
}

fn normalize_pizza_settings(settings: &mut Settings) -> bool {
    let normalized = settings.pizza.normalized();
    if normalized == settings.pizza {
        return false;
    }
    tracing::warn!(
        desired_balls = settings.pizza.desired_balls,
        normalized_desired_balls = normalized.desired_balls,
        ball_spawn_rate = settings.pizza.ball_spawn_rate,
        normalized_ball_spawn_rate = normalized.ball_spawn_rate,
        "invalid Pizza setup; using normalized values."
    );
    settings.pizza = normalized;
    true
}

fn should_launch_directly(args: &Args) -> bool {
    args.uses_debug_render() || args.uses_benchmark() || args.requests_direct_launch()
}

fn show_launcher(
    window: &MainWindow,
    launch: &EffectiveLaunch,
    shared_settings: &Arc<RwLock<Settings>>,
    settings_writer: &settings_writer::SettingsWriter,
    rom_catalog: &SharedNesRomCatalog,
) {
    window.invoke_art_end_trial();
    launcher_catalog::restore(window, &launch.scenario, shared_settings, settings_writer);
    let settings = shared_settings.read().unwrap().clone();
    window.set_sound_visible(false);
    // Release any scenario-specific native-video presenter retained by the
    // generated callback before exposing the launcher again.
    window.on_native_video_ready(|| {});
    window.set_primitives(ModelRc::new(VecModel::from(Vec::<ScenePrimitive>::new())));
    window.set_raster_visible(false);
    window.set_native_video_visible(false);
    window.set_spacewars_ui_visible(false);
    window.set_scenario_pointer_enabled(false);
    window.set_ingame_menu_visible(false);
    window.set_ingame_controls_visible(false);
    window.set_ingame_clock_visible(false);
    window.set_clock_controls_pending(false);
    window.set_clock_activity_refusal(SharedString::from(""));
    window.set_game_over_visible(false);
    window.set_scoreboard_visible(false);
    window.set_scenario_error_text(SharedString::from(""));
    clear_runtime_diagnostics(window);
    window.set_launcher_seed_text(SharedString::from(launch.seed.to_string()));
    tracing::info!(scenario = launch.scenario, "showing launcher.");
    window.set_launcher_expedition_players(SharedString::from(
        settings.surface_expedition.players.count().to_string(),
    ));
    window.set_launcher_combat_mission(SharedString::from(
        match settings.material_combat.mission {
            engine_common::MaterialCombatMission::Dogfight => "Dogfight",
            engine_common::MaterialCombatMission::Capture => "Capture",
        },
    ));
    window.set_launcher_loose_dirt(settings.material_combat.loose_dirt);
    window.set_launcher_dirt_mode(settings.material_combat.dirt_mode.label().into());
    window.set_launcher_match_water(settings.material_combat.water);
    window.set_launcher_match_atmospheres(settings.spacewars_match.atmospheres);
    window.set_launcher_match_wind(settings.spacewars_match.wind);
    window.set_launcher_match_storms(settings.spacewars_match.storms);
    window.set_launcher_match_plants(settings.spacewars_match.plants);
    window.set_launcher_match_wildlife(settings.spacewars_match.wildlife);
    window.set_launcher_match_climate(settings.spacewars_match.climate.label().into());
    window.set_launcher_match_start(settings.spacewars_match.start.label().into());
    let asteroids = settings.material_combat.asteroids.normalized();
    window.set_launcher_combat_asteroid_interval(SharedString::from(
        if asteroids.interval_seconds == 0 {
            "Off".to_owned()
        } else {
            asteroids.interval_seconds.to_string()
        },
    ));
    window.set_launcher_combat_asteroid_strength(SharedString::from(match asteroids.severity {
        engine_common::MaterialAsteroidSeverity::Light => "Light",
        engine_common::MaterialAsteroidSeverity::Mixed => "Mixed",
        engine_common::MaterialAsteroidSeverity::Heavy => "Heavy",
    }));
    let breaks = settings.combat_breaks.normalized();
    window.set_launcher_combat_break_interval(SharedString::from(
        if breaks.interval_seconds == 0 {
            "Off".to_owned()
        } else {
            breaks.interval_seconds.to_string()
        },
    ));
    window.set_launcher_combat_break_duration(SharedString::from(
        breaks.duration_seconds.to_string(),
    ));
    window.set_launcher_match_length(
        match_world::length_label(settings.spacewars_match.normalized().time_limit_seconds).into(),
    );
    window.set_launcher_match_starfield(settings.spacewars_match.starfield.label().into());
    let setup = settings.spacewars.normalized();
    window.set_launcher_spacewars_preset(SharedString::from(preset_label_for_setup(&setup)));
    window.set_launcher_universe_radius_text(SharedString::from(setup.universe_radius.to_string()));
    window.set_launcher_use_planets(SharedString::from(bool_label(setup.use_planets)));
    window.set_launcher_asteroids_enabled(SharedString::from(bool_label(setup.asteroids_enabled)));
    window.set_launcher_asteroid_probability_text(SharedString::from(format_float_setting(
        setup.asteroid_probability_per_sec,
    )));
    window.set_launcher_player_health_text(SharedString::from(
        setup.player_health_percent.to_string(),
    ));
    window.set_launcher_p1_controller(SharedString::from(spacewars_controller_label(
        setup.player_1_controller,
    )));
    window.set_launcher_p2_controller(SharedString::from(spacewars_controller_label(
        setup.player_2_controller,
    )));
    window.set_launcher_p3_controller(SharedString::from(spacewars_controller_label(
        setup.player_3_controller.automatic_bot(),
    )));
    window.set_launcher_p4_controller(SharedString::from(spacewars_controller_label(
        setup.player_4_controller.automatic_bot(),
    )));
    window.set_launcher_match_seat_count(i32::from(setup.seat_count));
    window.set_launcher_match_mode(SharedString::from(setup.match_mode_label()));
    window.set_launcher_p1_side(SharedString::from(side_label(setup.side(0))));
    window.set_launcher_p2_side(SharedString::from(side_label(setup.side(1))));
    window.set_launcher_p3_side(SharedString::from(side_label(setup.side(2))));
    window.set_launcher_p4_side(SharedString::from(side_label(setup.side(3))));
    let pizza = settings.pizza.normalized();
    window.set_launcher_pizza_automatic_events(pizza.automatic_events);
    window.set_launcher_pizza_live_ball_limit_text(pizza.live_ball_limit.to_string().into());
    window
        .set_launcher_pizza_desired_balls_text(SharedString::from(pizza.desired_balls.to_string()));
    window.set_launcher_pizza_spawn_rate_text(SharedString::from(format_float_setting(
        pizza.ball_spawn_rate,
    )));
    clock_controls::publish_settings(window, settings.clock);
    refresh_nes_rom_library(window, &settings, rom_catalog);
    window.set_launcher_error_text(SharedString::from(""));
    window.set_launcher_focus_index(0);
    clock_menu::reset(window, clock_menu::Menu::Launcher);
    window.set_launcher_settings_visible(false);
    window.set_launcher_controls_visible(false);
    window.set_touch_test_visible(false);
    window.set_launcher_visible(true);
}

fn refresh_nes_rom_library(
    window: &MainWindow,
    settings: &Settings,
    rom_catalog: &SharedNesRomCatalog,
) {
    let mut catalog = rom_catalog.borrow_mut();
    window.set_launcher_nes_rom_directory(SharedString::from(
        catalog.directory().to_string_lossy().into_owned(),
    ));
    if let Err(error) = catalog.refresh() {
        set_launcher_nes_rom_entry(window, None);
        window.set_launcher_nes_rom_status(SharedString::from(format!(
            "Could not scan the ROM library: {error}"
        )));
        return;
    }

    let selected_id = settings
        .nes
        .selected_rom_id
        .as_deref()
        .filter(|id| catalog.entry(id).is_some())
        .or_else(|| catalog.first_supported_id())
        .or_else(|| catalog.entries().first().map(|entry| entry.id.as_str()));
    let entry = selected_id.and_then(|id| catalog.entry(id));
    set_launcher_nes_rom_entry(window, entry);
}

fn set_launcher_nes_rom_entry(window: &MainWindow, entry: Option<&nes_roms::NesRomCatalogEntry>) {
    let Some(entry) = entry else {
        window.set_launcher_nes_rom_id(SharedString::from(""));
        window.set_launcher_nes_rom_name(SharedString::from("No cartridges found"));
        window.set_launcher_nes_rom_status(SharedString::from(
            "Copy a .nes file into the ROM library, then return to the launcher.",
        ));
        window.set_launcher_nes_rom_supported(false);
        return;
    };

    window.set_launcher_nes_rom_id(SharedString::from(entry.id.clone()));
    window.set_launcher_nes_rom_name(SharedString::from(entry.display_name.clone()));
    window.set_launcher_nes_rom_status(SharedString::from(entry.compatibility.summary()));
    window.set_launcher_nes_rom_supported(entry.is_supported());
}

fn cycle_launcher_nes_rom(window: &MainWindow, catalog: &nes_roms::NesRomCatalog, delta: i32) {
    let entries = catalog.entries();
    if entries.is_empty() {
        set_launcher_nes_rom_entry(window, None);
        return;
    }
    let selected_id = window.get_launcher_nes_rom_id();
    let current = entries
        .iter()
        .position(|entry| entry.id == selected_id.as_str())
        .unwrap_or(0) as i32;
    let index = ui_navigation::moved_selection(current, entries.len() as i32, delta);
    set_launcher_nes_rom_entry(window, entries.get(index as usize));
    window.set_launcher_error_text(SharedString::from(""));
}

fn resolve_launch_asset(
    launch: &EffectiveLaunch,
    explicit_rom: Option<&Path>,
    settings: &Settings,
    catalog: &nes_roms::NesRomCatalog,
    config_directory: Option<&Path>,
) -> Result<client_scenarios::ScenarioAsset, String> {
    if launch.scenario == "material-lab" {
        let directory = config_directory.ok_or("Material Lab save directory is unavailable")?;
        return Ok(client_scenarios::ScenarioAsset::MaterialLab(
            directory.join("material-lab.bin"),
        ));
    }
    if launch.scenario == "chess" {
        // Chess keeps its game beside the settings, and plays on without
        // keeping it where there is nowhere to.
        return Ok(
            config_directory.map_or(client_scenarios::ScenarioAsset::None, |directory| {
                client_scenarios::ScenarioAsset::Chess(directory.to_path_buf())
            }),
        );
    }
    if launch.scenario != "nes" {
        return Ok(client_scenarios::ScenarioAsset::None);
    }

    let asset = if let Some(path) = explicit_rom {
        nes_roms::load_path(path)
    } else {
        let id = settings
            .nes
            .selected_rom_id
            .as_deref()
            .or_else(|| catalog.first_supported_id())
            .ok_or_else(|| {
                format!(
                    "No NES cartridge is selected. Copy a .nes file into {}.",
                    catalog.directory().display()
                )
            })?;
        catalog.load(id)
    }
    .map_err(|error| error.to_string())?;
    Ok(client_scenarios::ScenarioAsset::NesRom(asset))
}

fn apply_scenario_metadata(window: &MainWindow, scenario: &str) {
    window.set_launcher_scenario_title(scenario.into());
    let Some(registration) = host::scenario_registration(scenario) else {
        window.set_scenario_benchmark_available(false);
        window.set_scenario_player_zoom_available(false);
        window.set_scenario_captures_gamepad_start(false);
        window.set_scenario_captures_gamepad_select(false);
        window.set_scenario_controls_help(SharedString::from(""));
        return;
    };
    window.set_launcher_scenario_title(registration.display_name().into());
    window.set_scenario_benchmark_available(registration.capabilities.benchmark);
    window.set_scenario_player_zoom_available(registration.capabilities.player_zoom);
    window.set_scenario_captures_gamepad_start(registration.capabilities.captures_gamepad_start);
    window.set_scenario_captures_gamepad_select(registration.capabilities.captures_gamepad_select);
    window.set_scenario_controls_help(SharedString::from(registration.controls_help));
}

fn save_startup_settings_if_needed(
    settings: &Arc<RwLock<Settings>>,
    settings_path: &Path,
    needs_writeback: bool,
) -> Result<bool, settings::SettingsError> {
    if !needs_writeback {
        return Ok(false);
    }

    let settings = settings.read().unwrap();
    settings::save_settings(&settings, settings_path)?;
    tracing::info!(path = %settings_path.display(), "saved settings.");
    Ok(true)
}

fn settings_path_from_args(args: &Args) -> Result<PathBuf, settings::SettingsError> {
    if let Some(config_dir) = &args.config_dir {
        Ok(config_dir.join(settings::SETTINGS_FILENAME))
    } else {
        settings::settings_path()
    }
}

fn apply_video_settings(window: &MainWindow, args: &Args, settings: &Settings) {
    let fullscreen = effective_fullscreen(args, settings);
    window.set_app_full_screen(fullscreen);
    if !fullscreen && settings.video.width > 0 && settings.video.height > 0 {
        window.set_initial_width(settings.video.width as f32);
        window.set_initial_height(settings.video.height as f32);
        window.window().set_size(slint::LogicalSize::new(
            settings.video.width as f32,
            settings.video.height as f32,
        ));
    }
}

fn effective_fullscreen(args: &Args, settings: &Settings) -> bool {
    if args.windowed {
        false
    } else {
        args.kiosk || args.fullscreen || settings.video.fullscreen
    }
}

fn install_launcher_callbacks(
    window: &MainWindow,
    render_timer: Rc<RefCell<Option<Timer>>>,
    scenario_controls: host::SharedScenarioControls,
    input: input::SharedInput,
    settings: Arc<RwLock<Settings>>,
    rom_catalog: SharedNesRomCatalog,
    settings_writer: settings_writer::SettingsWriter,
) -> Rc<launcher::Launcher> {
    launcher_catalog::install(window, Arc::clone(&settings), settings_writer.clone());
    let launcher = launcher::Launcher::new(
        window,
        render_timer,
        scenario_controls,
        input,
        settings,
        Rc::clone(&rom_catalog),
        settings_writer,
    );
    let game_launcher = Rc::clone(&launcher);
    window.on_launcher_start_game(move || {
        game_launcher.start(launcher::StartMode::SelectedWorld);
    });

    let new_world_launcher = Rc::clone(&launcher);
    window.on_launcher_new_match(move || {
        new_world_launcher.start(launcher::StartMode::NewMatch);
    });

    let benchmark_launcher = Rc::clone(&launcher);
    window.on_launcher_start_benchmark(move || {
        benchmark_launcher.start(launcher::StartMode::Benchmark);
    });

    let weak = window.as_weak();
    window.on_launcher_scenario_selected(move |scenario| {
        let Some(window) = weak.upgrade() else {
            return;
        };
        apply_scenario_metadata(&window, scenario.as_str());
    });

    let weak = window.as_weak();
    window.on_launcher_nes_rom_cycle(move |delta| {
        let Some(window) = weak.upgrade() else {
            return;
        };
        cycle_launcher_nes_rom(&window, &rom_catalog.borrow(), delta);
    });

    let weak = window.as_weak();
    window.on_launcher_apply_preset(move || {
        handle_launcher_apply_preset(&weak);
    });

    let weak = window.as_weak();
    window.on_launcher_p1_zoom_in(move || {
        handle_launcher_zoom(&weak, 0, true);
    });

    let weak = window.as_weak();
    window.on_launcher_p1_zoom_out(move || {
        handle_launcher_zoom(&weak, 0, false);
    });

    let weak = window.as_weak();
    window.on_launcher_p2_zoom_in(move || {
        handle_launcher_zoom(&weak, 1, true);
    });

    let weak = window.as_weak();
    window.on_launcher_p2_zoom_out(move || {
        handle_launcher_zoom(&weak, 1, false);
    });

    let weak = window.as_weak();
    window.on_launcher_quit(move || {
        if weak
            .upgrade()
            .is_some_and(|w| !w.get_launcher_quit_available())
        {
            return;
        }
        if let Err(err) = slint::quit_event_loop() {
            tracing::error!(error = %err, "failed to quit event loop.");
        }
    });
    launcher
}

fn install_ingame_menu_callbacks(
    window: &MainWindow,
    render_timer: Rc<RefCell<Option<Timer>>>,
    scenario_controls: host::SharedScenarioControls,
    input: input::SharedInput,
    settings: Arc<RwLock<Settings>>,
    settings_writer: settings_writer::SettingsWriter,
    rom_catalog: SharedNesRomCatalog,
) {
    let controls = Rc::clone(&scenario_controls);
    let guard = window.as_weak();
    window.on_ingame_pizza_gravity(move || {
        if guard.upgrade().is_none_or(|w| w.get_install_fenced()) {
            return;
        }
        controls.borrow_mut().request_pizza_gravity();
    });

    let controls = Rc::clone(&scenario_controls);
    let guard = window.as_weak();
    window.on_ingame_resume(move || {
        if guard.upgrade().is_none_or(|w| w.get_install_fenced()) {
            return;
        }
        controls.borrow_mut().request_resume();
    });

    let controls = Rc::clone(&scenario_controls);
    let guard = window.as_weak();
    window.on_ingame_restart(move || {
        if guard.upgrade().is_none_or(|w| w.get_install_fenced()) {
            return;
        }
        controls.borrow_mut().request_restart();
    });

    let controls = Rc::clone(&scenario_controls);
    let guard = window.as_weak();
    window.on_ingame_new_match(move || {
        if guard.upgrade().is_none_or(|w| w.get_install_fenced()) {
            return;
        }
        controls.borrow_mut().request_new_match();
    });

    let weak = window.as_weak();
    let world_settings = Arc::clone(&settings);
    let world_writer = settings_writer.clone();
    window.on_match_world_changed(move || {
        let Some(window) = weak.upgrade() else {
            return;
        };
        if window.get_autostart_running() {
            return;
        }
        let mut settings = world_settings.write().unwrap();
        settings.launch.scenario = "spacewars".into();
        settings.last_scenario = Some("spacewars".into());
        settings.launch.seed = window.get_launcher_seed_text().parse().unwrap();
        let snapshot = settings.clone();
        drop(settings);
        let _ = world_writer.save(snapshot);
    });

    let controls = Rc::clone(&scenario_controls);
    let guard = window.as_weak();
    window.on_ingame_start_benchmark(move || {
        if guard.upgrade().is_none_or(|w| w.get_install_fenced()) {
            return;
        }
        controls.borrow_mut().request_benchmark();
    });

    let controls = Rc::clone(&scenario_controls);
    let guard = window.as_weak();
    window.on_ingame_p1_zoom_in(move || {
        if guard.upgrade().is_none_or(|w| w.get_install_fenced()) {
            return;
        }
        controls.borrow_mut().request_zoom_in(0);
    });

    let controls = Rc::clone(&scenario_controls);
    let guard = window.as_weak();
    window.on_ingame_p1_zoom_out(move || {
        if guard.upgrade().is_none_or(|w| w.get_install_fenced()) {
            return;
        }
        controls.borrow_mut().request_zoom_out(0);
    });

    let controls = Rc::clone(&scenario_controls);
    let guard = window.as_weak();
    window.on_ingame_p2_zoom_in(move || {
        if guard.upgrade().is_none_or(|w| w.get_install_fenced()) {
            return;
        }
        controls.borrow_mut().request_zoom_in(1);
    });

    let controls = Rc::clone(&scenario_controls);
    let guard = window.as_weak();
    window.on_ingame_p2_zoom_out(move || {
        if guard.upgrade().is_none_or(|w| w.get_install_fenced()) {
            return;
        }
        controls.borrow_mut().request_zoom_out(1);
    });

    let weak = window.as_weak();
    window.on_ingame_return_launcher(move || {
        handle_return_to_launcher(
            &weak,
            &render_timer,
            &scenario_controls,
            &input,
            &settings,
            &settings_writer,
            &rom_catalog,
        );
    });
}

/// Whether a held input may repeat the action with this code. Repeat may move
/// the selection, but must never repeatedly toggle a setting, restart, or
/// pause/resume as the user holds it across a transition. On a settings page
/// Left and Right change the selected setting, so they don't repeat there
/// either. The keyboard and the gamepad both ask.
pub(crate) fn may_repeat(window: &MainWindow, code: i32) -> bool {
    // Arrow keys move through Studio even when a settings page is underneath.
    if window.get_art_visible() {
        return matches!(code, 0..=3);
    }
    let adjusts_setting = matches!(code, 2 | 3)
        && (window.get_launcher_settings_visible()
            || window.get_stations_visible()
            || (window.get_ingame_clock_visible() && !window.get_clock_fonts_visible()));
    matches!(code, 0..=3) && !adjusts_setting
}

fn install_ui_navigation(window: &MainWindow) {
    let weak = window.as_weak();
    window.on_ui_action(move |code| {
        let Some(window) = weak.upgrade() else {
            return;
        };
        let Some(action) = UiAction::from_code(code) else {
            return;
        };
        handle_ui_action(&window, action);
    });
}

fn install_keyboard_navigation(window: &MainWindow, input: input::SharedInput) {
    let clock_input = Rc::clone(&input);
    let input_window = window.as_weak();
    window.on_clock_input_key(move |code, pressed| {
        if input_window
            .upgrade()
            .is_none_or(|w| w.get_install_fenced() || w.get_updates_visible())
        {
            return;
        }
        let key = match code {
            0 => input::GameKey::NesLeft,
            1 => input::GameKey::NesRight,
            2 => input::GameKey::P1Laser,
            3 => input::GameKey::NesA,
            4 => input::GameKey::ClockRunLeft,
            5 => input::GameKey::ClockRunRight,
            6 => input::GameKey::NesDown,
            7 => input::GameKey::NesUp,
            8 => input::GameKey::ClockCrowPeck,
            _ => return,
        };
        if pressed {
            clock_input.borrow_mut().press(key);
        } else {
            clock_input.borrow_mut().release(key);
        }
    });
    let weak = window.as_weak();
    window.on_keyboard_action(move |code, repeat| {
        let Some(window) = weak.upgrade() else { return };
        if window.get_updates_visible() || window.get_install_fenced() {
            if !repeat && let Some(action) = UiAction::from_code(code) {
                updates::handle_action(&window, action);
            }
            return;
        }
        if window.get_launcher_busy() {
            return;
        }
        if (repeat && !may_repeat(&window, code)) || window.get_clock_controls_pending() {
            return;
        }
        if window.get_art_visible() {
            if let Some(action) = UiAction::from_code(code) {
                handle_ui_action(&window, action);
            }
            return;
        }
        let menu = window.get_launcher_visible()
            || window.get_ingame_menu_visible()
            || window.get_game_over_visible()
            || window.get_touch_test_visible();
        if code == 12 || code == 13 || code == 14 {
            if !menu && window.get_launcher_scenario() == "clock" {
                if code == 12 {
                    input.borrow_mut().request_clock_next_event();
                } else if code == 13 {
                    input.borrow_mut().request_clock_player_duck(1);
                } else {
                    input.borrow_mut().request_clock_player_crow(1);
                }
            }
            return;
        }
        if menu && let Some(action) = UiAction::from_code(code) {
            handle_ui_action(&window, action);
            return;
        }
        if window.get_launcher_visible() {
            if code == 10 && !repeat {
                window.invoke_launcher_start_benchmark();
            }
            return;
        }
        let key = match code {
            5 => input::GameKey::Back,
            7 => input::GameKey::Controls,
            8 => input::GameKey::Pause,
            9 => input::GameKey::Reset,
            10 => input::GameKey::Benchmark,
            11 => input::GameKey::ReturnLauncher,
            _ => return,
        };
        input.borrow_mut().press(key);
    });
}

fn handle_ui_action(window: &MainWindow, action: UiAction) {
    if window.get_updates_visible() || window.get_install_fenced() {
        updates::handle_action(window, action);
        return;
    }
    if window.global::<UserActivity>().invoke_notify() {
        return;
    }
    if window.get_launcher_busy() {
        return;
    }
    if window.get_art_visible() {
        clock_art::handle_action(window, action);
    } else if window.get_training_visible() && window.get_launcher_visible() {
        training_controls::handle_action(window, action);
    } else if window.get_clock_fonts_visible() {
        clock_fonts::handle_action(window, action);
    } else if window.get_stations_visible() {
        station_controls::handle_action(window, action);
    } else if window.get_network_visible() && window.get_sound_visible() {
        network_controls::handle_action(window, action);
    } else if window.get_controllers_visible() && window.get_sound_visible() {
        controller_controls::handle_action(window, action);
    } else if window.get_timezone_visible() && window.get_sound_visible() {
        timezone_controls::handle_action(window, action);
    } else if window.get_power_visible() && window.get_sound_visible() {
        power_controls::handle_action(window, action);
    } else if window.get_autostart_settings_visible() && window.get_sound_visible() {
        autostart::handle_action(window, action);
    } else if window.get_device_info_visible() && window.get_sound_visible() {
        device_info::handle_action(window, action);
    } else if window.get_sound_visible() {
        sound_controls::handle_action(window, action);
    } else if window.get_touch_test_visible() {
        if matches!(action, UiAction::Back | UiAction::Controls) {
            window.set_touch_test_visible(false);
        }
    } else if window.get_launcher_visible() {
        handle_launcher_ui_action(window, action);
    } else if window.get_game_over_visible() {
        handle_game_over_ui_action(window, action);
    } else if window.get_ingame_menu_visible() {
        handle_ingame_menu_ui_action(window, action);
    } else if window.get_launcher_scenario() == "clock" && action == UiAction::Controls {
        window.invoke_ingame_clock_open();
    }
}

fn handle_launcher_ui_action(window: &MainWindow, action: UiAction) {
    if window.get_launcher_controls_visible() {
        match action {
            UiAction::Up | UiAction::Down | UiAction::Left | UiAction::Right => {
                window.set_launcher_controls_focus_index(
                    ui_navigation::moved_launcher_controls_selection(
                        window.get_launcher_controls_focus_index(),
                        action,
                    ),
                );
            }
            UiAction::Confirm => match window.get_launcher_controls_focus_index() {
                0 => window.set_launcher_controls_visible(false),
                1 => window.set_touch_test_visible(true),
                2 => window.invoke_launcher_start_game(),
                _ => {}
            },
            UiAction::Back | UiAction::Controls => {
                window.set_launcher_controls_visible(false);
            }
            UiAction::Start => window.invoke_launcher_start_game(),
        }
        return;
    }

    if window.get_launcher_settings_visible() && window.get_launcher_scenario() == "clock" {
        clock_controls::handle_action(window, clock_menu::Menu::Launcher, action);
        return;
    }
    if window.get_launcher_settings_visible() {
        let item_count = launcher_settings_item_count(window);
        match action {
            UiAction::Up => {
                window.set_launcher_settings_focus_index(ui_navigation::moved_selection(
                    window.get_launcher_settings_focus_index(),
                    item_count,
                    -1,
                ))
            }
            UiAction::Down => {
                window.set_launcher_settings_focus_index(ui_navigation::moved_selection(
                    window.get_launcher_settings_focus_index(),
                    item_count,
                    1,
                ))
            }
            UiAction::Left => adjust_launcher_setting(window, -1),
            UiAction::Right => adjust_launcher_setting(window, 1),
            UiAction::Confirm => {
                if window.get_launcher_settings_focus_index() == item_count - 1 {
                    window.set_launcher_settings_visible(false);
                } else {
                    adjust_launcher_setting(window, 1);
                }
            }
            UiAction::Back => window.set_launcher_settings_visible(false),
            UiAction::Start => window.invoke_launcher_start_game(),
            UiAction::Controls => {
                window.set_launcher_settings_visible(false);
                window.set_launcher_controls_visible(true);
            }
        }
        return;
    }

    let quit_available = window.get_launcher_quit_available();
    let move_selection = if window.get_launcher_scenario() == "spacewars" {
        ui_navigation::moved_match_launcher_selection_with_quit
    } else {
        ui_navigation::moved_launcher_selection_with_quit
    };
    match action {
        UiAction::Up | UiAction::Down => window.set_launcher_focus_index(move_selection(
            window.get_launcher_focus_index(),
            action,
            quit_available,
        )),
        UiAction::Left => {
            if window.get_launcher_focus_index() == 0 {
                cycle_launcher_scenario(window, -1);
            } else {
                window.set_launcher_focus_index(move_selection(
                    window.get_launcher_focus_index(),
                    action,
                    quit_available,
                ));
            }
        }
        UiAction::Right => {
            if window.get_launcher_focus_index() == 0 {
                cycle_launcher_scenario(window, 1);
            } else {
                window.set_launcher_focus_index(move_selection(
                    window.get_launcher_focus_index(),
                    action,
                    quit_available,
                ));
            }
        }
        UiAction::Confirm => match window.get_launcher_focus_index() {
            0 => window.set_launcher_focus_index(1),
            1 => window.invoke_launcher_start_game(),
            2 => window.set_launcher_settings_visible(true),
            3 => window.set_launcher_controls_visible(true),
            4 if quit_available => window.invoke_launcher_quit(),
            5 => window.invoke_sound_open(),
            7 => window.invoke_training_open(),
            9 => window.invoke_launcher_toggle_show_all(),
            10 => window.invoke_stations_open_from_launcher(),
            11 => window.invoke_art_open(),
            6 if window.get_launcher_scenario() == "spacewars" => {
                window.invoke_launcher_new_match()
            }
            _ => {}
        },
        // Back never exits the root kiosk screen. Quit is an explicit menu item.
        UiAction::Back => {}
        UiAction::Start => window.invoke_launcher_start_game(),
        UiAction::Controls => window.set_launcher_controls_visible(true),
    }
}

fn handle_game_over_ui_action(window: &MainWindow, action: UiAction) {
    if window.get_remote_guest_active() {
        match action {
            UiAction::Confirm | UiAction::Back => window.invoke_ingame_return_launcher(),
            _ => {}
        }
        return;
    }
    let material_match = window.get_launcher_scenario() == "spacewars";
    let item_count = if material_match { 3 } else { 2 };
    match action {
        UiAction::Up | UiAction::Left => window.set_game_over_focus_index(
            ui_navigation::moved_selection(window.get_game_over_focus_index(), item_count, -1),
        ),
        UiAction::Down | UiAction::Right => window.set_game_over_focus_index(
            ui_navigation::moved_selection(window.get_game_over_focus_index(), item_count, 1),
        ),
        UiAction::Confirm => {
            if window.get_game_over_focus_index() == 0 {
                window.invoke_ingame_restart();
            } else if material_match && window.get_game_over_focus_index() == 1 {
                window.invoke_ingame_new_match();
            } else {
                window.invoke_ingame_return_launcher();
            }
        }
        UiAction::Start => window.invoke_ingame_restart(),
        UiAction::Back => window.invoke_ingame_return_launcher(),
        UiAction::Controls => {}
    }
}

fn handle_ingame_menu_ui_action(window: &MainWindow, action: UiAction) {
    // The help covers the pause menu, the Clock's pages included, and closes
    // back to it.
    if window.get_ingame_controls_visible() {
        match action {
            UiAction::Back | UiAction::Confirm | UiAction::Controls => {
                window.set_ingame_controls_visible(false);
            }
            UiAction::Start => window.invoke_ingame_resume(),
            _ => {}
        }
        return;
    }
    if window.get_ingame_clock_visible() {
        clock_controls::handle_action(window, clock_menu::Menu::Pause, action);
        return;
    }
    if window.get_remote_guest_active() {
        match action {
            UiAction::Up | UiAction::Left => window.set_ingame_menu_focus_index(
                ui_navigation::moved_selection(window.get_ingame_menu_focus_index(), 3, -1),
            ),
            UiAction::Down | UiAction::Right => window.set_ingame_menu_focus_index(
                ui_navigation::moved_selection(window.get_ingame_menu_focus_index(), 3, 1),
            ),
            UiAction::Confirm => match window.get_ingame_menu_focus_index() {
                0 => window.invoke_ingame_resume(),
                1 => window.invoke_ingame_return_launcher(),
                2 => window.invoke_sound_open(),
                _ => {}
            },
            UiAction::Back | UiAction::Start => window.invoke_ingame_resume(),
            UiAction::Controls => {}
        }
        return;
    }

    let benchmark_offset = i32::from(window.get_scenario_benchmark_available());
    match action {
        UiAction::Up | UiAction::Down | UiAction::Left | UiAction::Right => {
            if window.get_pizza_event_available() {
                window.set_ingame_menu_focus_index(ui_navigation::moved_pizza_selection(
                    window.get_ingame_menu_focus_index(),
                    action,
                ));
                return;
            }
            window.set_ingame_menu_focus_index(ui_navigation::moved_ingame_selection(
                window.get_ingame_menu_focus_index(),
                benchmark_offset == 1 || window.get_launcher_scenario() == "spacewars",
                action,
            ));
        }
        UiAction::Confirm => {
            let selected = window.get_ingame_menu_focus_index();
            if selected == 6 && window.get_pizza_event_available() {
                if window.get_pizza_event_can_trigger() {
                    window.invoke_ingame_pizza_gravity();
                }
            } else if selected == 0 {
                window.invoke_ingame_resume();
            } else if selected == 1 {
                window.invoke_ingame_restart();
            } else if benchmark_offset == 1 && selected == 2 {
                window.invoke_ingame_start_benchmark();
            } else if selected == 2 + benchmark_offset {
                window.set_ingame_controls_visible(true);
            } else if selected == 3 + benchmark_offset {
                window.invoke_ingame_return_launcher();
            } else if selected == 4 && window.get_launcher_scenario() == "spacewars" {
                window.invoke_ingame_new_match();
            } else if selected
                == 4 + i32::from(
                    benchmark_offset == 1 || window.get_launcher_scenario() == "spacewars",
                )
            {
                window.invoke_sound_open();
            }
        }
        UiAction::Back | UiAction::Start => window.invoke_ingame_resume(),
        UiAction::Controls => window.set_ingame_controls_visible(true),
    }
}

fn cycle_launcher_scenario(window: &MainWindow, delta: i32) {
    let scenarios = window.get_launcher_scenarios();
    let count = scenarios.row_count() as i32;
    if count <= 0 {
        return;
    }
    let current = (0..count as usize)
        .find(|&index| {
            scenarios
                .row_data(index)
                .is_some_and(|scenario| scenario == window.get_launcher_scenario())
        })
        .unwrap_or(0) as i32;
    let index = ui_navigation::moved_selection(current, count, delta);
    let Some(scenario) = scenarios.row_data(index as usize) else {
        return;
    };
    window.set_launcher_scenario(scenario.clone());
    window.invoke_launcher_scenario_selected(scenario);
    // The new scenario's settings open on their first row, and the Clock's on
    // its top page.
    clock_menu::reset(window, clock_menu::Menu::Launcher);
}

fn launcher_settings_item_count(window: &MainWindow) -> i32 {
    let scenario = window.get_launcher_scenario();
    if scenario.as_str() == "spacewars" {
        return ui_inventory::material_match_setting_ids(
            window.get_launcher_match_seat_count().clamp(2, 4) as usize,
        )
        .len() as i32;
    }
    launcher_settings_item_count_for(scenario.as_str())
}

/// Confirm leaves the settings page on the final index, so this count decides
/// where Back sits. The focus order in `ui_inventory` has to agree with it.
pub(crate) fn launcher_settings_item_count_for(scenario: &str) -> i32 {
    match scenario {
        "spacewars" => ui_inventory::material_match_setting_ids(2).len() as i32,
        "spacewars-classic" => 6,
        "pizza" => 5,
        "spacewars-terrain-combat" | "spacewars-terrain-duel" => 7,
        "spacewars-terrain-travel"
        | "spacewars-terrain-travel-duel"
        | "spacewars-terrain-arena"
        | "spacewars-terrain-arena-duel" => 4,
        "falling" => 1,
        "nes" => 3,
        "surface-expedition"
        | "spacewars-terrain"
        | "spacewars-surface-blocks"
        | "spacewars-surface-contour"
        | "spacewars-surface-round" => 2,
        _ => 1,
    }
}

fn adjust_launcher_setting(window: &MainWindow, delta: i32) {
    if window.get_launcher_scenario() == "falling" {
        return;
    }
    let focus = window.get_launcher_settings_focus_index();
    if window.get_launcher_scenario() == "nes" {
        if focus == 0 {
            window.invoke_launcher_nes_rom_cycle(delta);
        } else if focus == 1 && !window.get_nes_peer().is_empty() {
            window.set_nes_linked(!window.get_nes_linked());
        }
        return;
    }

    let loose_focus = match window.get_launcher_scenario().as_str() {
        "spacewars-terrain-combat" | "spacewars-terrain-duel" => Some(5),
        "spacewars-terrain-travel"
        | "spacewars-terrain-travel-duel"
        | "spacewars-terrain-arena"
        | "spacewars-terrain-arena-duel" => Some(2),
        _ => None,
    };
    if loose_focus == Some(focus) {
        let current = if window.get_launcher_loose_dirt() {
            window.get_launcher_dirt_mode()
        } else {
            "Off".into()
        };
        let labels: Vec<_> = std::iter::once("Off")
            .chain(engine_common::DirtMode::ALL.map(|mode| mode.label()))
            .collect();
        let next = cycle_label(current.as_str(), &labels, delta);
        window.set_launcher_loose_dirt(next != "Off");
        if next != "Off" {
            window.set_launcher_dirt_mode(next.into());
        }
        return;
    }
    match window.get_launcher_scenario().as_str() {
        "surface-expedition"
        | "spacewars-terrain"
        | "spacewars-surface-blocks"
        | "spacewars-surface-contour"
        | "spacewars-surface-round"
            if focus == 0 =>
        {
            let next = cycle_label(
                window.get_launcher_expedition_players().as_str(),
                &["1", "2"],
                delta,
            );
            window.set_launcher_expedition_players(SharedString::from(next));
        }
        "spacewars-terrain-combat" | "spacewars-terrain-duel" => match focus {
            0 => window.set_launcher_combat_break_interval(SharedString::from(cycle_label(
                window.get_launcher_combat_break_interval().as_str(),
                &["Off", "8", "15", "30"],
                delta,
            ))),
            1 => window.set_launcher_combat_break_duration(SharedString::from(cycle_label(
                window.get_launcher_combat_break_duration().as_str(),
                &["2", "4", "6", "8"],
                delta,
            ))),
            2 => window.set_launcher_combat_mission(SharedString::from(cycle_label(
                window.get_launcher_combat_mission().as_str(),
                &["Dogfight", "Capture"],
                delta,
            ))),
            3 => window.set_launcher_combat_asteroid_interval(SharedString::from(cycle_label(
                window.get_launcher_combat_asteroid_interval().as_str(),
                &["Off", "8", "3", "1"],
                delta,
            ))),
            4 => window.set_launcher_combat_asteroid_strength(SharedString::from(cycle_label(
                window.get_launcher_combat_asteroid_strength().as_str(),
                &["Light", "Mixed", "Heavy"],
                delta,
            ))),
            _ => {}
        },
        "spacewars-terrain-travel"
        | "spacewars-terrain-travel-duel"
        | "spacewars-terrain-arena"
        | "spacewars-terrain-arena-duel" => match focus {
            0 => window.set_launcher_combat_asteroid_interval(SharedString::from(cycle_label(
                window.get_launcher_combat_asteroid_interval().as_str(),
                &["Off", "8", "3", "1"],
                delta,
            ))),
            1 => window.set_launcher_combat_asteroid_strength(SharedString::from(cycle_label(
                window.get_launcher_combat_asteroid_strength().as_str(),
                &["Light", "Mixed", "Heavy"],
                delta,
            ))),
            _ => {}
        },
        "spacewars" => adjust_material_match_launcher_setting(window, focus, delta),
        "spacewars-classic" => adjust_spacewars_launcher_setting(window, focus, delta),
        "pizza" => adjust_pizza_launcher_setting(window, focus, delta),
        _ => {}
    }
}

fn seat_controller_choices(
    window: &MainWindow,
    base: &[&str],
    seat: usize,
    seat_count: usize,
) -> Vec<String> {
    let other_selected: Vec<String> = [
        window.get_launcher_p1_controller().to_string(),
        window.get_launcher_p2_controller().to_string(),
        window.get_launcher_p3_controller().to_string(),
        window.get_launcher_p4_controller().to_string(),
    ]
    .into_iter()
    .enumerate()
    .filter(|(idx, label)| *idx < seat_count && *idx != seat && label.contains(" · P"))
    .map(|(_, label)| label)
    .collect();
    let mut choices = Vec::with_capacity(base.len() + 4);
    if let Some((first, rest)) = base.split_first() {
        choices.push((*first).to_owned());
        for guest in window.get_stations_remote_guests().iter() {
            let name = guest.as_str();
            if !name.is_empty() {
                for slot in 1..=2 {
                    let label = format!("{name} · P{slot}");
                    if !other_selected.iter().any(|used| used == &label) {
                        choices.push(label);
                    }
                }
            }
        }
        for label in rest {
            choices.push((*label).to_owned());
        }
    }
    choices
}

fn cycle_owned_label(current: &str, values: &[String], delta: i32) -> String {
    let index = values.iter().position(|v| v == current).unwrap_or(0) as i32;
    values[ui_navigation::moved_selection(index, values.len() as i32, delta) as usize].clone()
}

fn parse_remote_seat_label(label: &str) -> Option<host::RemoteSeatSpec> {
    let (station, detail) = label.trim().split_once(" · ")?;
    if station.is_empty() {
        return None;
    }
    if let Some(controller_num) = detail.strip_prefix('P') {
        let controller = controller_num.parse::<u8>().ok()?.checked_sub(1)?;
        if controller > 1 {
            return None;
        }
        return Some(host::RemoteSeatSpec {
            station: station.to_owned(),
            controller,
            bot: None,
        });
    }
    let bot = spacewars_controller_from_label(&detail.to_ascii_lowercase()).ok()?;
    if bot == SpacewarsController::Human {
        return None;
    }
    Some(host::RemoteSeatSpec {
        station: station.to_owned(),
        controller: 0,
        bot: Some(bot),
    })
}

fn side_label(side: u8) -> &'static str {
    match side {
        1 => "Side 1",
        2 => "Side 2",
        3 => "Side 3",
        _ => "Side 4",
    }
}

fn parse_side_label(label: &str) -> u8 {
    match label.trim() {
        "Side 1" => 1,
        "Side 2" => 2,
        "Side 3" => 3,
        "Side 4" => 4,
        _ => 1,
    }
}

fn sync_match_mode_from_sides(window: &MainWindow) {
    let mut probe = SpacewarsSettings {
        seat_count: window.get_launcher_match_seat_count().clamp(2, 4) as u8,
        seat_sides: [
            parse_side_label(window.get_launcher_p1_side().as_str()),
            parse_side_label(window.get_launcher_p2_side().as_str()),
            parse_side_label(window.get_launcher_p3_side().as_str()),
            parse_side_label(window.get_launcher_p4_side().as_str()),
        ],
        ..SpacewarsSettings::default()
    };
    probe = probe.normalized();
    window.set_launcher_p1_side(SharedString::from(side_label(probe.side(0))));
    window.set_launcher_p2_side(SharedString::from(side_label(probe.side(1))));
    window.set_launcher_p3_side(SharedString::from(side_label(probe.side(2))));
    window.set_launcher_p4_side(SharedString::from(side_label(probe.side(3))));
    window.set_launcher_match_mode(SharedString::from(probe.match_mode_label()));
}

fn adjust_material_match_launcher_setting(window: &MainWindow, focus: i32, delta: i32) {
    let base = [
        "human",
        "legacy bot",
        "planner bot",
        "mission v12",
        "value v13",
        "recovery v1",
        "learned flight v1",
        "c3 ship",
    ];
    let bot_only = [
        "legacy bot",
        "planner bot",
        "mission v12",
        "value v13",
        "recovery v1",
        "learned flight v1",
        "c3 ship",
    ];
    let seat_count = window.get_launcher_match_seat_count().clamp(2, 4) as usize;
    let Some(&control_id) =
        ui_inventory::material_match_setting_ids(seat_count).get(focus as usize)
    else {
        return;
    };
    match control_id {
        "launcher.settings.match.mode" => {
            let modes: [&str; 4] = engine_common::SpacewarsMatchMode::ALL.map(|m| m.label());
            let next_label = cycle_label(window.get_launcher_match_mode().as_str(), &modes, delta);
            let mode = engine_common::SpacewarsMatchMode::from_label(next_label)
                .unwrap_or(engine_common::SpacewarsMatchMode::OneVsOne);
            let mut probe = SpacewarsSettings::default();
            probe.apply_match_mode(mode);
            window.set_launcher_match_seat_count(i32::from(probe.seat_count));
            window.set_launcher_match_mode(SharedString::from(probe.match_mode_label()));
            window.set_launcher_p1_side(SharedString::from(side_label(probe.side(0))));
            window.set_launcher_p2_side(SharedString::from(side_label(probe.side(1))));
            window.set_launcher_p3_side(SharedString::from(side_label(probe.side(2))));
            window.set_launcher_p4_side(SharedString::from(side_label(probe.side(3))));
            // Keep explicit custom lengths (Unlimited), while updating
            // mode-default clocks for Ships vs. Planetary Start.
            let current_len = window.get_launcher_match_length();
            if matches!(
                current_len.as_str(),
                "5 min" | "6 min" | "10 min" | "15 min"
            ) {
                let planetary = window.get_launcher_match_start().as_str()
                    == engine_common::MatchStart::Planetary.label();
                let default_len = match (planetary, probe.seat_count) {
                    (true, 2) => "15 min",
                    (true, _) => "10 min",
                    (false, 2) => "10 min",
                    (false, 3) => "6 min",
                    (false, _) => "5 min",
                };
                window.set_launcher_match_length(SharedString::from(default_len));
            }
        }
        "launcher.settings.match.player-1" => {
            let choices = seat_controller_choices(window, &base, 0, seat_count);
            window.set_launcher_p1_controller(SharedString::from(cycle_owned_label(
                window.get_launcher_p1_controller().as_str(),
                &choices,
                delta,
            )));
        }
        "launcher.settings.match.player-2" => {
            let choices = seat_controller_choices(window, &base, 1, seat_count);
            window.set_launcher_p2_controller(SharedString::from(cycle_owned_label(
                window.get_launcher_p2_controller().as_str(),
                &choices,
                delta,
            )));
        }
        "launcher.settings.match.player-3" => {
            let choices = seat_controller_choices(window, &bot_only, 2, seat_count);
            window.set_launcher_p3_controller(SharedString::from(cycle_owned_label(
                window.get_launcher_p3_controller().as_str(),
                &choices,
                delta,
            )));
        }
        "launcher.settings.match.player-4" => {
            let choices = seat_controller_choices(window, &bot_only, 3, seat_count);
            window.set_launcher_p4_controller(SharedString::from(cycle_owned_label(
                window.get_launcher_p4_controller().as_str(),
                &choices,
                delta,
            )));
        }
        "launcher.settings.match.side-1"
        | "launcher.settings.match.side-2"
        | "launcher.settings.match.side-3"
        | "launcher.settings.match.side-4" => {
            let seat = match control_id {
                "launcher.settings.match.side-1" => 0,
                "launcher.settings.match.side-2" => 1,
                "launcher.settings.match.side-3" => 2,
                _ => 3,
            };
            let mut sides = [
                parse_side_label(window.get_launcher_p1_side().as_str()),
                parse_side_label(window.get_launcher_p2_side().as_str()),
                parse_side_label(window.get_launcher_p3_side().as_str()),
                parse_side_label(window.get_launcher_p4_side().as_str()),
            ];
            let labels = ["Side 1", "Side 2", "Side 3", "Side 4"];
            let mut next = parse_side_label(cycle_label(side_label(sides[seat]), &labels, delta));
            sides[seat] = next;
            if sides[..seat_count].iter().all(|&s| s == next) {
                next = parse_side_label(cycle_label(side_label(next), &labels, delta));
                sides[seat] = next;
            }
            match seat {
                0 => window.set_launcher_p1_side(SharedString::from(side_label(next))),
                1 => window.set_launcher_p2_side(SharedString::from(side_label(next))),
                2 => window.set_launcher_p3_side(SharedString::from(side_label(next))),
                _ => window.set_launcher_p4_side(SharedString::from(side_label(next))),
            }
            sync_match_mode_from_sides(window);
        }
        "launcher.settings.match.break-interval" => {
            window.set_launcher_combat_break_interval(SharedString::from(cycle_label(
                window.get_launcher_combat_break_interval().as_str(),
                &["Off", "8", "15", "30"],
                delta,
            )))
        }
        "launcher.settings.match.break-duration" => {
            window.set_launcher_combat_break_duration(SharedString::from(cycle_label(
                window.get_launcher_combat_break_duration().as_str(),
                &["2", "4", "6", "8"],
                delta,
            )))
        }
        "launcher.settings.match.asteroid-interval" => window
            .set_launcher_combat_asteroid_interval(SharedString::from(cycle_label(
                window.get_launcher_combat_asteroid_interval().as_str(),
                &["Off", "8", "3", "1"],
                delta,
            ))),
        "launcher.settings.match.asteroid-strength" => window
            .set_launcher_combat_asteroid_strength(SharedString::from(cycle_label(
                window.get_launcher_combat_asteroid_strength().as_str(),
                &["Light", "Mixed", "Heavy"],
                delta,
            ))),
        "launcher.settings.match.length" => window.set_launcher_match_length(
            cycle_label(
                window.get_launcher_match_length().as_str(),
                &["5 min", "6 min", "10 min", "15 min", "Unlimited"],
                delta,
            )
            .into(),
        ),
        "launcher.settings.match.starfield" => window.set_launcher_match_starfield(
            cycle_label(
                window.get_launcher_match_starfield().as_str(),
                &engine_common::Starfield::CHOICES.map(engine_common::Starfield::label),
                delta,
            )
            .into(),
        ),
        "launcher.settings.match.atmospheres" => {
            window.set_launcher_match_atmospheres(!window.get_launcher_match_atmospheres());
        }
        "launcher.settings.match.wind" => {
            window.set_launcher_match_wind(!window.get_launcher_match_wind());
        }
        "launcher.settings.match.storms" => {
            window.set_launcher_match_storms(!window.get_launcher_match_storms());
        }
        "launcher.settings.match.plants" => {
            window.set_launcher_match_plants(!window.get_launcher_match_plants());
        }
        "launcher.settings.match.wildlife" => {
            window.set_launcher_match_wildlife(!window.get_launcher_match_wildlife());
        }
        "launcher.settings.match.climate" => window.set_launcher_match_climate(
            cycle_label(
                window.get_launcher_match_climate().as_str(),
                &engine_common::MatchClimate::CHOICES.map(engine_common::MatchClimate::label),
                delta,
            )
            .into(),
        ),
        "launcher.settings.match.start" => {
            let choices = engine_common::MatchStart::CHOICES.map(engine_common::MatchStart::label);
            let next = cycle_label(window.get_launcher_match_start().as_str(), &choices, delta);
            window.set_launcher_match_start(next.into());
            let current_len = window.get_launcher_match_length();
            if matches!(
                current_len.as_str(),
                "5 min" | "6 min" | "10 min" | "15 min"
            ) {
                let planetary = next == engine_common::MatchStart::Planetary.label();
                let default_len = match (planetary, seat_count) {
                    (true, 2) => "15 min",
                    (true, _) => "10 min",
                    (false, 2) => "10 min",
                    (false, 3) => "6 min",
                    (false, _) => "5 min",
                };
                window.set_launcher_match_length(SharedString::from(default_len));
            }
        }
        "launcher.settings.match.water" => {
            window.set_launcher_match_water(!window.get_launcher_match_water());
        }
        "launcher.settings.match.loose-dirt" => {
            let current = if window.get_launcher_loose_dirt() {
                window.get_launcher_dirt_mode()
            } else {
                "Off".into()
            };
            let labels: Vec<_> = std::iter::once("Off")
                .chain(engine_common::DirtMode::ALL.map(|mode| mode.label()))
                .collect();
            let next = cycle_label(current.as_str(), &labels, delta);
            window.set_launcher_loose_dirt(next != "Off");
            if next != "Off" {
                window.set_launcher_dirt_mode(next.into());
            }
        }
        _ => {}
    }
}

fn adjust_spacewars_launcher_setting(window: &MainWindow, focus: i32, delta: i32) {
    match focus {
        0 => {
            let next = cycle_label(
                window.get_launcher_spacewars_preset().as_str(),
                &[
                    PRESET_ORIGINAL,
                    PRESET_SMALL_DUEL,
                    PRESET_DENSE_ASTEROIDS,
                    PRESET_LONG_GAME,
                ],
                delta,
            );
            window.set_launcher_spacewars_preset(SharedString::from(next));
            window.invoke_launcher_apply_preset();
        }
        1 => {
            let next = cycle_label(
                window.get_launcher_use_planets().as_str(),
                &["on", "off"],
                delta,
            );
            window.set_launcher_use_planets(SharedString::from(next));
            window.set_launcher_spacewars_preset(SharedString::from(PRESET_CUSTOM));
        }
        2 => {
            let next = cycle_label(
                window.get_launcher_asteroids_enabled().as_str(),
                &["on", "off"],
                delta,
            );
            window.set_launcher_asteroids_enabled(SharedString::from(next));
            window.set_launcher_spacewars_preset(SharedString::from(PRESET_CUSTOM));
        }
        3 => {
            let current = window
                .get_launcher_player_health_text()
                .parse::<i32>()
                .unwrap_or(100);
            let next = (current + delta.signum() * 25).clamp(
                MIN_SPACEWARS_PLAYER_HEALTH_PERCENT as i32,
                MAX_SPACEWARS_PLAYER_HEALTH_PERCENT as i32,
            );
            window.set_launcher_player_health_text(SharedString::from(next.to_string()));
            window.set_launcher_spacewars_preset(SharedString::from(PRESET_CUSTOM));
        }
        4 => {
            let choices = seat_controller_choices(window, &["human", "legacy bot"], 1, 2);
            let next = cycle_owned_label(
                window.get_launcher_p2_controller().as_str(),
                &choices,
                delta,
            );
            window.set_launcher_p2_controller(SharedString::from(next));
        }
        _ => {}
    }
}

fn pizza_limit_from_window(window: &MainWindow) -> u32 {
    window
        .get_launcher_pizza_live_ball_limit_text()
        .parse::<u32>()
        .unwrap_or(engine_common::DEFAULT_PIZZA_LIVE_BALL_LIMIT)
        .clamp(1, engine_common::MAX_PIZZA_LIVE_BALLS)
}

fn adjust_pizza_launcher_setting(window: &MainWindow, focus: i32, delta: i32) {
    match focus {
        3 => {
            let current = pizza_limit_from_window(window);
            let choices = [100, 250, 500, 1_000, 2_500, 5_000];
            let next = if delta > 0 {
                choices
                    .into_iter()
                    .find(|value| *value > current)
                    .unwrap_or(current)
            } else {
                choices
                    .into_iter()
                    .rev()
                    .find(|value| *value < current)
                    .unwrap_or(current)
            };
            window.set_launcher_pizza_live_ball_limit_text(next.to_string().into());
            let desired = window
                .get_launcher_pizza_desired_balls_text()
                .parse::<u32>()
                .unwrap_or(24);
            window.set_launcher_pizza_desired_balls_text(desired.min(next).to_string().into());
        }
        2 => window
            .set_launcher_pizza_automatic_events(!window.get_launcher_pizza_automatic_events()),
        0 => {
            let current = window
                .get_launcher_pizza_desired_balls_text()
                .parse::<i32>()
                .unwrap_or(24);
            let next =
                (current + delta.signum() * 25).clamp(0, pizza_limit_from_window(window) as i32);
            window.set_launcher_pizza_desired_balls_text(SharedString::from(next.to_string()));
        }
        1 => {
            let current = window
                .get_launcher_pizza_spawn_rate_text()
                .parse::<f32>()
                .unwrap_or(0.1);
            let next = (current + delta.signum() as f32 * 0.05)
                .clamp(MIN_PIZZA_BALL_SPAWN_RATE, MAX_PIZZA_BALL_SPAWN_RATE);
            window
                .set_launcher_pizza_spawn_rate_text(SharedString::from(format_float_setting(next)));
        }
        _ => {}
    }
}

fn cycle_label<'a>(current: &str, values: &'a [&'a str], delta: i32) -> &'a str {
    let current = values
        .iter()
        .position(|value| *value == current)
        .unwrap_or(0) as i32;
    values[ui_navigation::moved_selection(current, values.len() as i32, delta) as usize]
}

fn handle_return_to_launcher(
    weak_window: &slint::Weak<MainWindow>,
    render_timer: &Rc<RefCell<Option<Timer>>>,
    scenario_controls: &host::SharedScenarioControls,
    input: &input::SharedInput,
    settings: &Arc<RwLock<Settings>>,
    settings_writer: &settings_writer::SettingsWriter,
    rom_catalog: &SharedNesRomCatalog,
) {
    let Some(window) = weak_window.upgrade() else {
        return;
    };

    if window.get_install_fenced() {
        return;
    }
    if window.get_autostart_running() {
        window.invoke_autostart_return();
        return;
    }
    if let Some(timer) = render_timer.borrow_mut().take() {
        timer.stop();
    }
    let return_to_lobby =
        window.get_lobby_return_active() && scenario_controls.borrow().stations.is_connected();
    if window.get_remote_guest_active() {
        scenario_controls
            .borrow()
            .stations
            .dismiss_active_remote_session();
    }
    window.set_remote_guest_active(false);
    window.set_lobby_return_active(false);
    scenario_controls.borrow_mut().clear();
    scenario_controls.borrow().wake_bedtime_full(&window);
    input.borrow_mut().clear();
    input.borrow_mut().clear_remote_seats();
    input.borrow_mut().reset_spacewars_controls();
    let mut launch = launch_from_settings(&settings.read().unwrap());
    // Direct launches may differ from the saved scenario. Return to the exact
    // running selection; the catalog resolves hidden scenarios to Space-Wars.
    launch.scenario = window.get_launcher_scenario().to_string();
    launch.seed = window.get_launcher_seed_text().parse().unwrap();
    show_launcher(&window, &launch, settings, settings_writer, rom_catalog);
    if return_to_lobby {
        window.set_stations_visible(true);
    }
}

fn handle_launcher_apply_preset(weak_window: &slint::Weak<MainWindow>) {
    let Some(window) = weak_window.upgrade() else {
        return;
    };
    window.set_launcher_error_text(SharedString::from(""));

    let preset = window.get_launcher_spacewars_preset();
    match spacewars_preset_from_label(preset.as_str()) {
        Ok(Some(mut setup)) => {
            let p1_label = window.get_launcher_p1_controller();
            let p2_label = window.get_launcher_p2_controller();
            let p1_remote = parse_remote_seat_label(p1_label.as_str()).is_some();
            let p2_remote = parse_remote_seat_label(p2_label.as_str()).is_some();
            setup.player_1_controller = if p1_remote {
                SpacewarsController::Human
            } else {
                match spacewars_controller_from_label(p1_label.as_str()) {
                    Ok(controller) => controller,
                    Err(message) => {
                        window.set_launcher_error_text(SharedString::from(message));
                        return;
                    }
                }
            };
            setup.player_2_controller = if p2_remote {
                SpacewarsController::Human
            } else {
                match spacewars_controller_from_label(p2_label.as_str()) {
                    Ok(controller) => controller,
                    Err(message) => {
                        window.set_launcher_error_text(SharedString::from(message));
                        return;
                    }
                }
            };
            set_spacewars_setup_fields(&window, &setup);
            if p1_remote {
                window.set_launcher_p1_controller(p1_label);
            }
            if p2_remote {
                window.set_launcher_p2_controller(p2_label);
            }
        }
        Ok(None) => {}
        Err(message) => window.set_launcher_error_text(SharedString::from(message)),
    }
}

fn handle_launcher_zoom(weak_window: &slint::Weak<MainWindow>, player: usize, zoom_in: bool) {
    let Some(window) = weak_window.upgrade() else {
        return;
    };

    let universe_radius = match parse_u32_setting(
        window.get_launcher_universe_radius_text().as_str(),
        "World radius",
        MIN_SPACEWARS_UNIVERSE_RADIUS,
        MAX_SPACEWARS_UNIVERSE_RADIUS,
    ) {
        Ok(value) => value,
        Err(message) => {
            window.set_launcher_error_text(SharedString::from(message));
            return;
        }
    };

    let current_text = match player {
        0 => window.get_launcher_p1_zoom_text(),
        1 => window.get_launcher_p2_zoom_text(),
        _ => return,
    };
    let current = match parse_f32_setting(
        current_text.as_str(),
        "Zoom",
        MIN_SPACEWARS_PLAYER_VIEW_HEIGHT,
        MAX_SPACEWARS_PLAYER_VIEW_HEIGHT,
    ) {
        Ok(value) => value,
        Err(message) => {
            window.set_launcher_error_text(SharedString::from(message));
            return;
        }
    };

    let adjusted = adjust_player_view_height(current, universe_radius, zoom_in);
    let adjusted = SharedString::from(format_float_setting(adjusted));
    match player {
        0 => window.set_launcher_p1_zoom_text(adjusted),
        1 => window.set_launcher_p2_zoom_text(adjusted),
        _ => {}
    }
    window.set_launcher_spacewars_preset(SharedString::from(PRESET_CUSTOM));
    window.set_launcher_error_text(SharedString::from(""));
}

fn clear_runtime_diagnostics(window: &MainWindow) {
    window.set_pizza_event_available(false);
    window.set_pizza_event_can_trigger(false);
    camera_probe::end_session();
    gpu_scene::end_session();
    window.set_runtime_diagnostics(SharedString::from(NO_ACTIVE_SCENARIO_DIAGNOSTICS));
    window.set_performance_overlay_text("".into());
    window.set_performance_overlay_details("".into());
}

fn launcher_quit_available() -> bool {
    !cfg!(feature = "pi-kiosk")
        && !std::env::var_os("SPACEWARS_KIOSK_MODE").is_some_and(|v| v == "1")
}

fn hide_launcher_surfaces(window: &MainWindow) {
    window.set_art_visible(false);
    window.set_autostart_settings_visible(false);
    window.set_timezone_visible(false);
    window.set_power_visible(false);
    window.set_sound_visible(false);
    window.set_stations_visible(false);
    window.set_launcher_visible(false);
    window.set_launcher_settings_visible(false);
    window.set_launcher_controls_visible(false);
    window.set_touch_test_visible(false);
    window.set_ingame_menu_visible(false);
    window.set_ingame_controls_visible(false);
    window.set_ingame_clock_visible(false);
    window.set_game_over_visible(false);
}

#[derive(Debug, Clone, PartialEq)]
struct LauncherSelections {
    spacewars_match: engine_common::MatchSettings,
    launch: EffectiveLaunch,
    nes_rom_id: Option<String>,
    clock: ClockSettings,
    spacewars: SpacewarsSettings,
    remote_seats: [Option<host::RemoteSeatSpec>; scenario_spacewars::MAX_SPACEWARS_SEATS],
    pizza: PizzaSettings,
    surface_expedition: engine_common::SurfaceExpeditionSettings,
    combat_breaks: engine_common::CombatBreakSettings,
    material_combat: engine_common::MaterialCombatSettings,
}

fn apply_launcher_selections(settings: &mut Settings, selections: &LauncherSelections) -> bool {
    let launch = &selections.launch;
    let spacewars = selections.spacewars.normalized();
    let pizza = selections.pizza.normalized();
    let clock = selections.clock;
    let nes_rom_id = selections.nes_rom_id.clone();
    let mut changed = false;
    if settings.spacewars_match != selections.spacewars_match {
        settings.spacewars_match = selections.spacewars_match;
        changed = true;
    }

    if settings.launch.scenario != launch.scenario {
        settings.launch.scenario = launch.scenario.clone();
        changed = true;
    }
    if settings.launch.seed != launch.seed {
        settings.launch.seed = launch.seed;
        changed = true;
    }
    if settings.last_scenario.as_deref() != Some(launch.scenario.as_str()) {
        settings.last_scenario = Some(launch.scenario.clone());
        changed = true;
    }
    if settings.nes.selected_rom_id != nes_rom_id {
        settings.nes.selected_rom_id = nes_rom_id;
        changed = true;
    }
    if settings.clock != clock {
        clock_controls::log_settings_change(settings.clock, clock, "launcher");
        settings.clock = clock;
        changed = true;
    }
    if settings.spacewars != spacewars {
        settings.spacewars = spacewars;
        changed = true;
    }
    if settings.surface_expedition != selections.surface_expedition {
        settings.surface_expedition = selections.surface_expedition;
        changed = true;
    }
    if settings.material_combat != selections.material_combat {
        settings.material_combat = selections.material_combat;
        changed = true;
    }
    if settings.combat_breaks != selections.combat_breaks.normalized() {
        settings.combat_breaks = selections.combat_breaks.normalized();
        changed = true;
    }
    if settings.pizza != pizza {
        settings.pizza = pizza;
        changed = true;
    }

    changed
}

fn launch_from_settings(settings: &Settings) -> EffectiveLaunch {
    EffectiveLaunch {
        scenario: settings.launch.scenario.clone(),
        seed: settings.launch.seed,
    }
}

#[cfg(test)]
fn spacewars_config_from_settings(settings: &Settings) -> SpacewarsConfig {
    spacewars_config_from_setup(&settings.spacewars.normalized())
}

#[cfg(test)]
fn spacewars_config_from_setup(setup: &SpacewarsSettings) -> SpacewarsConfig {
    let mut config = SpacewarsConfig {
        universe_radius: setup.universe_radius,
        use_planets: setup.use_planets,
        asteroid_probability_per_sec: if setup.asteroids_enabled {
            setup.asteroid_probability_per_sec
        } else {
            0.0
        },
        player_view_heights: [setup.player_1_view_height, setup.player_2_view_height],
        ..SpacewarsConfig::default()
    };

    for player in &mut config.players {
        player.health_percent = setup.player_health_percent;
    }

    config
}

fn set_spacewars_setup_fields(window: &MainWindow, setup: &SpacewarsSettings) {
    let setup = setup.normalized();
    window.set_launcher_spacewars_preset(SharedString::from(preset_label_for_setup(&setup)));
    window.set_launcher_universe_radius_text(SharedString::from(setup.universe_radius.to_string()));
    window.set_launcher_use_planets(SharedString::from(bool_label(setup.use_planets)));
    window.set_launcher_asteroids_enabled(SharedString::from(bool_label(setup.asteroids_enabled)));
    window.set_launcher_asteroid_probability_text(SharedString::from(format_float_setting(
        setup.asteroid_probability_per_sec,
    )));
    window.set_launcher_player_health_text(SharedString::from(
        setup.player_health_percent.to_string(),
    ));
    window.set_launcher_p1_controller(SharedString::from(spacewars_controller_label(
        setup.player_1_controller,
    )));
    window.set_launcher_p2_controller(SharedString::from(spacewars_controller_label(
        setup.player_2_controller,
    )));
    window.set_launcher_p3_controller(SharedString::from(spacewars_controller_label(
        setup.player_3_controller.automatic_bot(),
    )));
    window.set_launcher_p4_controller(SharedString::from(spacewars_controller_label(
        setup.player_4_controller.automatic_bot(),
    )));
    window.set_launcher_match_seat_count(i32::from(setup.seat_count));
    window.set_launcher_match_mode(SharedString::from(setup.match_mode_label()));
    window.set_launcher_p1_side(SharedString::from(side_label(setup.side(0))));
    window.set_launcher_p2_side(SharedString::from(side_label(setup.side(1))));
    window.set_launcher_p3_side(SharedString::from(side_label(setup.side(2))));
    window.set_launcher_p4_side(SharedString::from(side_label(setup.side(3))));
    window.set_launcher_p1_zoom_text(SharedString::from(format_float_setting(
        setup.player_1_view_height,
    )));
    window.set_launcher_p2_zoom_text(SharedString::from(format_float_setting(
        setup.player_2_view_height,
    )));
}

fn spacewars_preset_from_label(label: &str) -> Result<Option<SpacewarsSettings>, String> {
    match label.trim() {
        PRESET_CUSTOM => Ok(None),
        PRESET_ORIGINAL => Ok(Some(original_spacewars_preset())),
        PRESET_SMALL_DUEL => Ok(Some(small_duel_spacewars_preset())),
        PRESET_DENSE_ASTEROIDS => Ok(Some(dense_asteroids_spacewars_preset())),
        PRESET_LONG_GAME => Ok(Some(long_game_spacewars_preset())),
        other => Err(format!("Unknown preset {other:?}.")),
    }
}

fn preset_label_for_setup(setup: &SpacewarsSettings) -> &'static str {
    let mut setup = setup.normalized();
    // Controller and multi-seat match selection are orthogonal to classic presets.
    let defaults = SpacewarsSettings::default();
    setup.player_1_controller = defaults.player_1_controller;
    setup.player_2_controller = defaults.player_2_controller;
    setup.player_3_controller = defaults.player_3_controller;
    setup.player_4_controller = defaults.player_4_controller;
    setup.seat_count = defaults.seat_count;
    setup.seat_sides = defaults.seat_sides;
    if setup == original_spacewars_preset() {
        PRESET_ORIGINAL
    } else if setup == small_duel_spacewars_preset() {
        PRESET_SMALL_DUEL
    } else if setup == dense_asteroids_spacewars_preset() {
        PRESET_DENSE_ASTEROIDS
    } else if setup == long_game_spacewars_preset() {
        PRESET_LONG_GAME
    } else {
        PRESET_CUSTOM
    }
}

fn original_spacewars_preset() -> SpacewarsSettings {
    SpacewarsSettings::default()
}

fn small_duel_spacewars_preset() -> SpacewarsSettings {
    SpacewarsSettings {
        universe_radius: 600,
        use_planets: false,
        asteroids_enabled: false,
        asteroid_probability_per_sec: 0.0,
        player_health_percent: 100,
        ..SpacewarsSettings::default()
    }
}

fn dense_asteroids_spacewars_preset() -> SpacewarsSettings {
    SpacewarsSettings {
        universe_radius: 1200,
        use_planets: true,
        asteroids_enabled: true,
        asteroid_probability_per_sec: 80.0,
        player_health_percent: 100,
        ..SpacewarsSettings::default()
    }
}

fn long_game_spacewars_preset() -> SpacewarsSettings {
    SpacewarsSettings {
        universe_radius: 2400,
        use_planets: true,
        asteroids_enabled: true,
        asteroid_probability_per_sec: 10.0,
        player_health_percent: 250,
        ..SpacewarsSettings::default()
    }
}

fn launcher_selections_from_window(
    window: &MainWindow,
    current_settings: &Settings,
) -> Result<LauncherSelections, String> {
    let launch = launch_options_from_window(window)?;
    let (clock, spacewars, remote_seats, pizza) = match launch.scenario.as_str() {
        "spacewars-classic" => {
            let p2_label = window.get_launcher_p2_controller();
            let remote_p2 = parse_remote_seat_label(p2_label.as_str());
            (
                current_settings.clock,
                spacewars_setup_from_window(window)?,
                [None, remote_p2, None, None],
                current_settings.pizza.clone(),
            )
        }
        "spacewars" => {
            let mut setup = current_settings.spacewars.clone();
            let p1_label = window.get_launcher_p1_controller();
            let p2_label = window.get_launcher_p2_controller();
            let p3_label = window.get_launcher_p3_controller();
            let p4_label = window.get_launcher_p4_controller();
            let remote_p1 = parse_remote_seat_label(p1_label.as_str());
            let remote_p2 = parse_remote_seat_label(p2_label.as_str());
            let remote_p3 = parse_remote_seat_label(p3_label.as_str());
            let remote_p4 = parse_remote_seat_label(p4_label.as_str());
            setup.player_1_controller = if remote_p1.is_some() {
                SpacewarsController::Human
            } else {
                spacewars_controller_from_label(p1_label.as_str())?
            };
            setup.player_2_controller = if remote_p2.is_some() {
                SpacewarsController::Human
            } else {
                spacewars_controller_from_label(p2_label.as_str())?
            };
            // Keep persisted P3/P4 as bots when a remote station borrows the seat;
            // `host::start_scenario_loop` marks active remote seats human for the match.
            setup.player_3_controller = if remote_p3.is_some() {
                current_settings
                    .spacewars
                    .player_3_controller
                    .automatic_bot()
            } else {
                spacewars_controller_from_label(p3_label.as_str())?
            };
            setup.player_4_controller = if remote_p4.is_some() {
                current_settings
                    .spacewars
                    .player_4_controller
                    .automatic_bot()
            } else {
                spacewars_controller_from_label(p4_label.as_str())?
            };
            setup.seat_count = window.get_launcher_match_seat_count().clamp(2, 4) as u8;
            setup.seat_sides = [
                parse_side_label(window.get_launcher_p1_side().as_str()),
                parse_side_label(window.get_launcher_p2_side().as_str()),
                parse_side_label(window.get_launcher_p3_side().as_str()),
                parse_side_label(window.get_launcher_p4_side().as_str()),
            ];
            setup = setup.normalized();
            let active = setup.active_seat_count();
            let remote_seats = [
                remote_p1,
                remote_p2,
                if active >= 3 { remote_p3 } else { None },
                if active >= 4 { remote_p4 } else { None },
            ];
            (
                current_settings.clock,
                setup,
                remote_seats,
                current_settings.pizza.clone(),
            )
        }
        "pizza" => (
            current_settings.clock,
            current_settings.spacewars.clone(),
            std::array::from_fn(|_| None),
            pizza_setup_from_window(window)?,
        ),
        // The Clock's pages hold its settings, the saved ones until changed.
        "clock" => (
            clock_menu::settings(window).unwrap_or(current_settings.clock),
            current_settings.spacewars.clone(),
            std::array::from_fn(|_| None),
            current_settings.pizza.clone(),
        ),
        _ => (
            current_settings.clock,
            current_settings.spacewars.clone(),
            std::array::from_fn(|_| None),
            current_settings.pizza.clone(),
        ),
    };
    let nes_rom_id = if launch.scenario == "nes" {
        let id = window.get_launcher_nes_rom_id();
        (!id.trim().is_empty()).then(|| id.to_string())
    } else {
        current_settings.nes.selected_rom_id.clone()
    };
    let surface_expedition = if matches!(
        launch.scenario.as_str(),
        "surface-expedition"
            | "spacewars-terrain"
            | "spacewars-surface-blocks"
            | "spacewars-surface-contour"
            | "spacewars-surface-round"
    ) {
        engine_common::SurfaceExpeditionSettings {
            players: match window.get_launcher_expedition_players().as_str() {
                "1" => engine_common::SurfaceExpeditionPlayers::One,
                "2" => engine_common::SurfaceExpeditionPlayers::Two,
                _ => return Err("Expedition needs one or two players.".to_owned()),
            },
        }
    } else {
        current_settings.surface_expedition
    };
    let combat_breaks = if matches!(
        launch.scenario.as_str(),
        "spacewars" | "spacewars-terrain-combat" | "spacewars-terrain-duel"
    ) {
        engine_common::CombatBreakSettings {
            interval_seconds: match window.get_launcher_combat_break_interval().as_str() {
                "Off" => 0,
                value => value
                    .parse()
                    .map_err(|_| "Combat break interval must be seconds or Off.".to_owned())?,
            },
            duration_seconds: window
                .get_launcher_combat_break_duration()
                .parse()
                .map_err(|_| "Combat break duration must be seconds.".to_owned())?,
        }
        .normalized()
    } else {
        current_settings.combat_breaks
    };
    let material_combat = if matches!(
        launch.scenario.as_str(),
        "spacewars"
            | "spacewars-terrain-combat"
            | "spacewars-terrain-duel"
            | "spacewars-terrain-travel"
            | "spacewars-terrain-travel-duel"
            | "spacewars-terrain-arena"
            | "spacewars-terrain-arena-duel"
    ) {
        engine_common::MaterialCombatSettings {
            loose_dirt: window.get_launcher_loose_dirt(),
            dirt_mode: engine_common::DirtMode::ALL
                .into_iter()
                .find(|mode| mode.label() == window.get_launcher_dirt_mode().as_str())
                .ok_or_else(|| "Unknown dirt mode.".to_owned())?,
            water: window.get_launcher_match_water(),
            asteroids: engine_common::MaterialAsteroidSettings {
                interval_seconds: match window.get_launcher_combat_asteroid_interval().as_str() {
                    "Off" => 0,
                    value => value
                        .parse()
                        .map_err(|_| "Asteroid interval must be seconds or Off.".to_owned())?,
                },
                severity: match window.get_launcher_combat_asteroid_strength().as_str() {
                    "Light" => engine_common::MaterialAsteroidSeverity::Light,
                    "Mixed" => engine_common::MaterialAsteroidSeverity::Mixed,
                    "Heavy" => engine_common::MaterialAsteroidSeverity::Heavy,
                    _ => return Err("Unknown asteroid strength.".to_owned()),
                },
            }
            .normalized(),
            mission: match window.get_launcher_combat_mission().as_str() {
                "Dogfight" => engine_common::MaterialCombatMission::Dogfight,
                "Capture" => engine_common::MaterialCombatMission::Capture,
                _ => return Err("Unknown combat mission.".to_owned()),
            },
        }
    } else {
        current_settings.material_combat
    };
    let spacewars_match = if launch.scenario == "spacewars" {
        engine_common::MatchSettings {
            time_limit_seconds: match_world::parse_length(
                window.get_launcher_match_length().as_str(),
            )?,
            atmospheres: window.get_launcher_match_atmospheres(),
            wind: window.get_launcher_match_wind(),
            storms: window.get_launcher_match_storms(),
            plants: window.get_launcher_match_plants(),
            wildlife: window.get_launcher_match_wildlife(),
            climate: engine_common::MatchClimate::CHOICES
                .into_iter()
                .find(|choice| choice.label() == window.get_launcher_match_climate().as_str())
                .unwrap_or_default(),
            start: engine_common::MatchStart::CHOICES
                .into_iter()
                .find(|choice| choice.label() == window.get_launcher_match_start().as_str())
                .unwrap_or_default(),
            starfield: engine_common::Starfield::CHOICES
                .into_iter()
                .find(|choice| choice.label() == window.get_launcher_match_starfield().as_str())
                .unwrap_or_default(),
        }
    } else {
        current_settings.spacewars_match
    };
    Ok(LauncherSelections {
        spacewars_match,
        material_combat,
        combat_breaks,
        surface_expedition,
        launch,
        nes_rom_id,
        clock,
        spacewars,
        remote_seats,
        pizza,
    })
}

fn launch_options_from_window(window: &MainWindow) -> Result<EffectiveLaunch, String> {
    launch_options_from_values(
        window.get_launcher_scenario().as_str(),
        window.get_launcher_seed_text().as_str(),
    )
}

fn spacewars_setup_from_window(window: &MainWindow) -> Result<SpacewarsSettings, String> {
    let mut setup = spacewars_setup_from_values(
        window.get_launcher_universe_radius_text().as_str(),
        window.get_launcher_use_planets().as_str(),
        window.get_launcher_asteroids_enabled().as_str(),
        window.get_launcher_asteroid_probability_text().as_str(),
        window.get_launcher_player_health_text().as_str(),
        window.get_launcher_p1_zoom_text().as_str(),
        window.get_launcher_p2_zoom_text().as_str(),
    )?;
    let p1_label = window.get_launcher_p1_controller();
    let p2_label = window.get_launcher_p2_controller();
    setup.player_1_controller = if parse_remote_seat_label(p1_label.as_str()).is_some() {
        SpacewarsController::Human
    } else {
        spacewars_controller_from_label(p1_label.as_str())?
    };
    setup.player_2_controller = if parse_remote_seat_label(p2_label.as_str()).is_some() {
        SpacewarsController::Human
    } else {
        spacewars_controller_from_label(p2_label.as_str())?
    };
    Ok(setup.normalized())
}

fn pizza_setup_from_window(window: &MainWindow) -> Result<PizzaSettings, String> {
    pizza_setup_from_values(
        window.get_launcher_pizza_desired_balls_text().as_str(),
        window.get_launcher_pizza_spawn_rate_text().as_str(),
        window.get_launcher_pizza_automatic_events(),
        window.get_launcher_pizza_live_ball_limit_text().as_str(),
    )
}

fn launch_options_from_values(scenario: &str, seed: &str) -> Result<EffectiveLaunch, String> {
    let scenario = scenario.trim();
    if !host::is_known_scenario(scenario) {
        return Err(format!("Unknown scenario {scenario:?}."));
    }

    let seed = seed
        .trim()
        .parse::<u64>()
        .map_err(|_| "Seed must be a non-negative integer.".to_string())?;

    Ok(EffectiveLaunch {
        scenario: scenario.into(),
        seed,
    })
}

fn spacewars_setup_from_values(
    universe_radius: &str,
    use_planets: &str,
    asteroids_enabled: &str,
    asteroid_probability_per_sec: &str,
    player_health_percent: &str,
    player_1_view_height: &str,
    player_2_view_height: &str,
) -> Result<SpacewarsSettings, String> {
    let setup = SpacewarsSettings {
        universe_radius: parse_u32_setting(
            universe_radius,
            "World radius",
            MIN_SPACEWARS_UNIVERSE_RADIUS,
            MAX_SPACEWARS_UNIVERSE_RADIUS,
        )?,
        use_planets: bool_from_label(use_planets)?,
        asteroids_enabled: bool_from_label(asteroids_enabled)?,
        asteroid_probability_per_sec: parse_f32_setting(
            asteroid_probability_per_sec,
            "Asteroid rate",
            MIN_SPACEWARS_ASTEROID_PROBABILITY_PER_SEC,
            MAX_SPACEWARS_ASTEROID_PROBABILITY_PER_SEC,
        )?,
        player_health_percent: parse_u32_setting(
            player_health_percent,
            "Player health",
            MIN_SPACEWARS_PLAYER_HEALTH_PERCENT,
            MAX_SPACEWARS_PLAYER_HEALTH_PERCENT,
        )?,
        player_1_view_height: parse_f32_setting(
            player_1_view_height,
            "Player 1 zoom",
            MIN_SPACEWARS_PLAYER_VIEW_HEIGHT,
            MAX_SPACEWARS_PLAYER_VIEW_HEIGHT,
        )?,
        player_2_view_height: parse_f32_setting(
            player_2_view_height,
            "Player 2 zoom",
            MIN_SPACEWARS_PLAYER_VIEW_HEIGHT,
            MAX_SPACEWARS_PLAYER_VIEW_HEIGHT,
        )?,
        player_1_controller: SpacewarsController::Human,
        player_2_controller: SpacewarsController::Human,
        ..SpacewarsSettings::default()
    };

    Ok(setup.normalized())
}

fn spacewars_controller_label(controller: SpacewarsController) -> &'static str {
    match controller {
        SpacewarsController::Human => "human",
        SpacewarsController::RuleBot => "legacy bot",
        SpacewarsController::PlannerBot => "planner bot",
        SpacewarsController::DestinationBot => "mission v12",
        SpacewarsController::ValueBot => "value v13",
        SpacewarsController::RecoveryBot => "recovery v1",
        SpacewarsController::LearnedFlightBot => "learned flight v1",
        SpacewarsController::C3ShipBot => "c3 ship",
    }
}

fn spacewars_controller_from_label(label: &str) -> Result<SpacewarsController, String> {
    match label.trim() {
        "human" => Ok(SpacewarsController::Human),
        "rule bot" | "legacy bot" => Ok(SpacewarsController::RuleBot),
        "planner bot" => Ok(SpacewarsController::PlannerBot),
        "mission v12" | "destination bot v12" => Ok(SpacewarsController::DestinationBot),
        "value v13" => Ok(SpacewarsController::ValueBot),
        "recovery v1" => Ok(SpacewarsController::RecoveryBot),
        "learned flight v1" => Ok(SpacewarsController::LearnedFlightBot),
        "c3 ship" | "c3 ship bot" => Ok(SpacewarsController::C3ShipBot),
        other => Err(format!("Unknown Spacewars controller {other:?}.")),
    }
}

fn clock_event_profile_label(profile: ClockEventProfile) -> &'static str {
    match profile {
        ClockEventProfile::Off => "Off",
        ClockEventProfile::Calm => "Calm",
        ClockEventProfile::Demo => "Demo",
    }
}

fn clock_time_format_label(format: ClockTimeFormat) -> &'static str {
    match format {
        ClockTimeFormat::TwelveHour => "12-hour",
        ClockTimeFormat::TwentyFourHour => "24-hour",
    }
}

fn pizza_setup_from_values(
    desired_balls: &str,
    ball_spawn_rate: &str,
    automatic_events: bool,
    live_ball_limit: &str,
) -> Result<PizzaSettings, String> {
    Ok(PizzaSettings {
        live_ball_limit: parse_u32_setting(
            live_ball_limit,
            "Live ball limit",
            1,
            engine_common::MAX_PIZZA_LIVE_BALLS,
        )?,
        automatic_events,
        desired_balls: parse_u32_setting(
            desired_balls,
            "Desired balls",
            0,
            MAX_PIZZA_DESIRED_BALLS,
        )?,
        ball_spawn_rate: parse_f32_setting(
            ball_spawn_rate,
            "Spawn rate",
            MIN_PIZZA_BALL_SPAWN_RATE,
            MAX_PIZZA_BALL_SPAWN_RATE,
        )?,
    }
    .normalized())
}

fn parse_u32_setting(value: &str, label: &str, min: u32, max: u32) -> Result<u32, String> {
    value
        .trim()
        .parse::<u32>()
        .map(|value| value.clamp(min, max))
        .map_err(|_| format!("{label} must be an integer from {min} to {max}."))
}

fn parse_f32_setting(value: &str, label: &str, min: f32, max: f32) -> Result<f32, String> {
    value
        .trim()
        .parse::<f32>()
        .map(|value| {
            if value.is_finite() {
                value.clamp(min, max)
            } else {
                min
            }
        })
        .map_err(|_| format!("{label} must be a number from {min:.0} to {max:.0}."))
}

fn adjust_player_view_height(current: f32, universe_radius: u32, zoom_in: bool) -> f32 {
    let step = player_zoom_step(universe_radius);
    let next = if zoom_in {
        current - step
    } else {
        current + step
    };
    let max = player_zoom_max(universe_radius);
    next.clamp(MIN_SPACEWARS_PLAYER_VIEW_HEIGHT, max)
}

fn player_zoom_step(universe_radius: u32) -> f32 {
    (player_zoom_max(universe_radius) / 100.0).max(1.0)
}

fn player_zoom_max(universe_radius: u32) -> f32 {
    let diameter = universe_radius.saturating_mul(2) as f32;
    diameter
        .hypot(diameter)
        .min(MAX_SPACEWARS_PLAYER_VIEW_HEIGHT)
        .max(MIN_SPACEWARS_PLAYER_VIEW_HEIGHT)
}

#[allow(clippy::too_many_arguments)]
fn start_scenario_from_launch(
    window: &MainWindow,
    launch: &EffectiveLaunch,
    start_benchmark: bool,
    benchmark_configuration: host::BenchmarkConfiguration,
    controls: host::SharedScenarioControls,
    input: input::SharedInput,
    settings: Settings,
    asset: client_scenarios::ScenarioAsset,
    remote_seats: [Option<host::RemoteSeatSpec>; scenario_spacewars::MAX_SPACEWARS_SEATS],
    remote_auto_join: bool,
) -> Result<Timer, host::HostError> {
    controls.borrow_mut().clear();
    window.set_launcher_scenario(SharedString::from(launch.scenario.clone()));
    apply_scenario_metadata(window, launch.scenario.as_str());
    let timer = host::start_scenario_loop(
        window,
        launch.scenario.as_str(),
        launch.seed,
        host::ScenarioLoopOptions {
            start_benchmark,
            benchmark_configuration,
            controls: Some(controls),
            input: Some(input),
            settings,
            asset,
            remote_seats,
            remote_auto_join,
        },
    )?;
    window.set_launcher_seed_text(SharedString::from(launch.seed.to_string()));
    tracing::info!(
        scenario = launch.scenario,
        seed = launch.seed,
        benchmark = start_benchmark,
        "scenario started."
    );
    Ok(timer)
}

fn format_float_setting(value: f32) -> String {
    if value.fract() == 0.0 {
        format!("{value:.1}")
    } else {
        format!("{value:.2}")
    }
}

fn bool_label(value: bool) -> &'static str {
    if value { "on" } else { "off" }
}

fn bool_from_label(label: &str) -> Result<bool, String> {
    match label.trim().to_ascii_lowercase().as_str() {
        "on" | "true" | "yes" | "1" => Ok(true),
        "off" | "false" | "no" | "0" => Ok(false),
        _ => Err(format!("Expected on or off, got {label:?}.")),
    }
}

fn select_slint_backend(_args: &Args) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(feature = "pi-kiosk")]
    {
        let backend = env::var("SLINT_BACKEND");
        let backend = match &backend {
            Ok(value) => Some(value.as_str()),
            Err(env::VarError::NotPresent) => None,
            Err(error) => return Err(error.to_string().into()),
        };
        let selected =
            renderer_policy::KioskRenderer::select(backend, cfg!(feature = "pi-kiosk-gpu"))?;
        slint::BackendSelector::new()
            .backend_name("linuxkms".into())
            .renderer_name(selected.name().into())
            .select()?;
        tracing::info!(
            presentation = selected.name(),
            "selected kiosk presentation renderer."
        );
        Ok(())
    }
    #[cfg(not(feature = "pi-kiosk"))]
    {
        let selector = slint::BackendSelector::new();
        let selector = if let Some(backend_name) = forced_slint_backend(_args) {
            selector.backend_name(backend_name.into())
        } else {
            selector
        };
        selector.select()?;
        Ok(())
    }
}

#[cfg(not(feature = "pi-kiosk"))]
fn forced_slint_backend(args: &Args) -> Option<&'static str> {
    forced_slint_backend_for_env(args, env::var_os("SLINT_BACKEND").is_some())
}

#[cfg(any(not(feature = "pi-kiosk"), test))]
fn forced_slint_backend_for_env(args: &Args, slint_backend_is_set: bool) -> Option<&'static str> {
    if slint_backend_is_set || args.kiosk {
        None
    } else {
        Some("winit")
    }
}

fn normalize_log_level(settings: &mut Settings) -> bool {
    if EnvFilter::try_new(settings.runtime.log_level.as_str()).is_ok() {
        return false;
    }

    eprintln!(
        "invalid runtime.log_level {:?}; falling back to \"info\"",
        settings.runtime.log_level
    );
    settings.runtime.log_level = "info".into();
    true
}

fn init_tracing(settings: &Settings) {
    let filter = match env::var("RUST_LOG") {
        Ok(rust_log) => EnvFilter::try_new(&rust_log).unwrap_or_else(|e| {
            eprintln!(
                "invalid RUST_LOG {:?}: {e}; falling back to settings runtime.log_level {:?}",
                rust_log, settings.runtime.log_level
            );
            EnvFilter::try_new(settings.runtime.log_level.as_str())
                .expect("runtime.log_level was normalized before tracing init")
        }),
        Err(_) => EnvFilter::try_new(settings.runtime.log_level.as_str())
            .expect("runtime.log_level was normalized before tracing init"),
    };

    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(filter)
        .init();
}

fn log_settings_load_status(path: &Path, status: &LoadStatus) {
    match status {
        LoadStatus::Existing => {}
        LoadStatus::Missing => tracing::info!(
            path = %path.display(),
            "settings file missing; using defaults."
        ),
        LoadStatus::Migrated => tracing::info!(
            path = %path.display(),
            "loaded settings; normalized writeback required."
        ),
        LoadStatus::RecoveredFields {
            backup_path,
            fields,
        } => {
            for field in fields {
                tracing::warn!(
                    path = %path.display(),
                    backup_path = %backup_path.display(),
                    field,
                    "invalid setting defaulted (or invalid collection record skipped); other preferences preserved."
                );
            }
        }
        LoadStatus::RecoveredMalformed {
            backup_path,
            reason,
        } => tracing::warn!(
            path = %path.display(),
            backup_path = %backup_path.display(),
            reason = %reason,
            "settings file was malformed; using defaults."
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_common::DEFAULT_SPACEWARS_PLAYER_VIEW_HEIGHT;

    #[test]
    fn source_profile_requires_geometry_and_excludes_plan_experiment() {
        let base = [
            "engine-client",
            "--benchmark-presentation",
            "--presentation-geometry",
            "--geometry-source-profile",
        ];
        assert!(Args::try_parse_from(base).is_ok());
        assert!(Args::try_parse_from(["engine-client", "--geometry-source-profile"]).is_err());
        for option in [
            "--geometry-plan-profile",
            "--geometry-live-retained",
            "--geometry-stream-history",
            "--geometry-in-flight=1",
            "--scenario=clock",
        ] {
            assert!(Args::try_parse_from(base.into_iter().chain([option])).is_err());
        }
    }

    #[test]
    fn admission_image_check_is_explicit_and_excludes_timing_experiments() {
        let base = [
            "engine-client",
            "--benchmark-presentation",
            "--presentation-geometry",
            "--geometry-admission-check",
        ];
        assert!(Args::try_parse_from(base).is_ok());
        assert!(Args::try_parse_from(["engine-client", "--geometry-admission-check"]).is_err());
        for option in [
            "--geometry-stroke-profile",
            "--geometry-stream-history",
            "--geometry-live-retained",
            "--geometry-cases=clock-idle",
            "--geometry-in-flight=1",
            "--presentation-frames=1",
            "--presentation-repeats=1",
            "--scenario=clock",
        ] {
            assert!(
                Args::try_parse_from(base.into_iter().chain([option])).is_err(),
                "{option}"
            );
        }
    }

    #[test]
    fn plan_profile_is_explicit_and_excludes_other_experiments() {
        let base = [
            "engine-client",
            "--benchmark-presentation",
            "--presentation-geometry",
            "--geometry-plan-profile",
        ];
        assert!(Args::try_parse_from(base).is_ok());
        assert!(Args::try_parse_from(["engine-client", "--geometry-plan-profile"]).is_err());
        for option in [
            "--geometry-stream-history",
            "--geometry-submit-profile",
            "--geometry-encode-profile",
            "--geometry-build-profile",
            "--geometry-churn",
            "--geometry-live-retained",
            "--geometry-terrain",
            "--geometry-layouts",
            "--geometry-cases=clock-idle",
            "--geometry-modes=triangles",
            "--geometry-in-flight=1",
            "--geometry-no-gpu-timing",
            "--scenario=clock",
        ] {
            assert!(
                Args::try_parse_from(base.into_iter().chain([option])).is_err(),
                "{option}"
            );
        }
    }

    #[test]
    fn stream_history_probe_has_explicit_selection_and_bounded_queue() {
        let base = [
            "engine-client",
            "--benchmark-presentation",
            "--presentation-geometry",
            "--geometry-stream-history",
        ];
        assert!(Args::try_parse_from(base).is_ok());
        assert!(Args::try_parse_from(["engine-client", "--geometry-stream-history"]).is_err());
        assert!(
            Args::try_parse_from(base.into_iter().chain([
                "--geometry-in-flight=8",
                "--geometry-stream-cases=close-up-zoom,terrain-edit-replace"
            ]))
            .is_ok()
        );
        for option in [
            "--geometry-in-flight=0",
            "--geometry-in-flight=9",
            "--geometry-stream-cases=unknown",
            "--geometry-submit-profile",
            "--geometry-churn",
            "--geometry-live-retained",
            "--geometry-layouts",
            "--geometry-terrain",
            "--geometry-encode-profile",
            "--geometry-build-profile",
            "--geometry-no-gpu-timing",
            "--scenario=clock",
        ] {
            assert!(
                Args::try_parse_from(base.into_iter().chain([option])).is_err(),
                "{option}"
            );
        }
        assert!(
            Args::try_parse_from([
                "engine-client",
                "--benchmark-presentation",
                "--presentation-geometry",
                "--geometry-stream-cases=close-up-zoom"
            ])
            .is_err()
        );
    }

    #[test]
    fn submission_probe_is_explicit_and_excludes_unrelated_probes() {
        let base = [
            "engine-client",
            "--benchmark-presentation",
            "--presentation-geometry",
            "--geometry-submit-profile",
        ];
        assert!(Args::try_parse_from(base).is_ok());
        assert!(Args::try_parse_from(base.into_iter().chain(["--geometry-submit-passes"])).is_ok());
        assert!(Args::try_parse_from(["engine-client", "--geometry-submit-passes"]).is_err());
        assert!(
            Args::try_parse_from(base.into_iter().chain(["--geometry-submit-capacity"])).is_ok()
        );
        assert!(Args::try_parse_from(["engine-client", "--geometry-submit-capacity"]).is_err());
        assert!(
            Args::try_parse_from(
                base.into_iter()
                    .chain(["--geometry-submit-passes", "--geometry-submit-capacity"])
            )
            .is_err()
        );
        for option in ["--geometry-submit-api", "--geometry-submit-plain-only"] {
            assert!(Args::try_parse_from(base.into_iter().chain([option])).is_ok());
            assert!(Args::try_parse_from(["engine-client", option]).is_err());
        }
        assert!(
            Args::try_parse_from(
                base.into_iter()
                    .chain(["--geometry-submit-api", "--geometry-submit-plain-only"])
            )
            .is_ok()
        );
        for option in ["--geometry-submit-passes", "--geometry-submit-capacity"] {
            assert!(
                Args::try_parse_from(base.into_iter().chain(["--geometry-submit-api", option]))
                    .is_err()
            );
        }
        for option in [
            "--geometry-live-retained",
            "--geometry-encode-profile",
            "--geometry-churn",
            "--geometry-layouts",
            "--scenario=clock",
        ] {
            assert!(
                Args::try_parse_from(base.into_iter().chain([option])).is_err(),
                "{option}"
            );
        }
    }

    #[test]
    fn clock_art_has_a_dedicated_launch_path() {
        for flag in ["--clock-art", "--export-clock-art"] {
            assert!(Args::try_parse_from(["engine-client", flag, "My drawings"]).is_ok());
            assert!(
                Args::try_parse_from(["engine-client", flag, "My drawings", "--scenario", "clock"])
                    .is_err()
            );
        }
    }

    #[test]
    fn cli_args_pass_clap_debug_assert() {
        use clap::CommandFactory;
        Args::command().debug_assert();
    }

    fn base_args() -> Args {
        Args {
            clock_art: None,
            export_clock_art: None,
            pizza_lab: pizza_lab::Options::default(),
            ignore_physical_controllers: false,
            presentation: presentation_probe::Options::default(),
            film: film::Options::default(),
            scenario: None,
            rom: None,
            seed: None,
            dev: false,
            debug_render: false,
            debug_triangles: 0,
            benchmark: false,
            benchmark_headless: false,
            benchmark_seconds: 30,
            benchmark_warmup_seconds: 2,
            benchmark_width: 1280,
            benchmark_height: 720,
            clock_benchmark_case: client_scenarios::ClockBenchmarkCase::Idle,
            clock_benchmark_recipe: engine_common::ClockMarqueePreset::ClockWave,
            clock_benchmark_theme: client_scenarios::ClockBenchmarkTheme::Normal,
            spacewars_benchmark_case: client_scenarios::SpacewarsBenchmarkCase::Standard,
            benchmark_report: None,
            pizza_benchmark_balls: scenario_pizza::DEFAULT_BENCHMARK_BALLS,
            pizza_benchmark_backend: PizzaBenchmarkBackendArg::Rapier,
            pizza_benchmark_gravity: PizzaBenchmarkGravityArg::Fast,
            pizza_benchmark_workload: PizzaBenchmarkWorkloadArg::Dense,
            config_dir: None,
            training_replay: None,
            training_generation: None,
            training_remote: None,
            training_read_only: false,
            renderer: None,
            raster_scale: None,
            fullscreen: false,
            windowed: false,
            kiosk: false,
            touch_test: false,
        }
    }

    #[test]
    fn effective_launch_uses_saved_settings_when_cli_is_absent() {
        let mut settings = Settings::default();
        settings.launch.scenario = "null".into();
        settings.launch.seed = 77;

        let launch = effective_launch_options(&base_args(), &settings);

        assert_eq!(launch.scenario, "null");
        assert_eq!(launch.seed, 77);
    }

    #[test]
    fn effective_launch_cli_args_override_saved_settings() {
        let mut settings = Settings::default();
        settings.launch.scenario = "null".into();
        settings.launch.seed = 77;
        let mut args = base_args();
        args.scenario = Some("spacewars".into());
        args.seed = Some(99);

        let launch = effective_launch_options(&args, &settings);

        assert_eq!(launch.scenario, "spacewars");
        assert_eq!(launch.seed, 99);
    }

    #[test]
    fn legacy_renderer_and_raster_scale_flags_keep_compat_for_raster_1x_only() {
        assert!(Args::try_parse_from(["engine-client", "--renderer", "raster"]).is_ok());
        assert!(Args::try_parse_from(["engine-client", "--raster-scale", "1.0"]).is_ok());
        assert!(Args::try_parse_from(["engine-client", "--raster-scale", "1"]).is_ok());
        assert!(Args::try_parse_from(["engine-client", "--renderer", "vector"]).is_err());
        assert!(Args::try_parse_from(["engine-client", "--raster-scale", "2.0"]).is_err());
    }

    #[test]
    fn rom_path_selects_the_generic_nes_scenario() {
        let mut args = base_args();
        args.rom = Some(PathBuf::from("game.nes"));

        let launch = effective_launch_options(&args, &Settings::default());

        assert_eq!(launch.scenario, "nes");
        assert!(should_launch_directly(&args));
    }

    #[test]
    fn rom_path_and_named_scenario_are_mutually_exclusive() {
        assert!(
            Args::try_parse_from([
                "engine-client",
                "--rom",
                "game.nes",
                "--scenario",
                "falling",
            ])
            .is_err()
        );
    }

    #[test]
    fn round_join_probe_requires_profile_and_rejects_other_stroke_experiments() {
        let args = [
            "engine-client",
            "--benchmark-presentation",
            "--presentation-geometry",
            "--geometry-stroke-profile",
            "--geometry-round-joins",
        ];
        Args::try_parse_from(args).unwrap();
        assert!(Args::try_parse_from(["engine-client", "--geometry-round-joins"]).is_err());
        for conflicting in [
            "--geometry-small-strokes",
            "--geometry-stroke-rejection",
            "--geometry-build-profile",
        ] {
            assert!(Args::try_parse_from(args.into_iter().chain([conflicting])).is_err());
        }
    }

    #[test]
    fn small_strokes_probe_requires_explicit_profile_and_is_not_rejection_mode() {
        let args = [
            "engine-client",
            "--benchmark-presentation",
            "--presentation-geometry",
            "--geometry-stroke-profile",
        ];
        Args::try_parse_from(args.into_iter().chain(["--geometry-small-strokes"])).unwrap();
        assert!(Args::try_parse_from(["engine-client", "--geometry-small-strokes"]).is_err());
        assert!(
            Args::try_parse_from([
                "engine-client",
                "--benchmark-presentation",
                "--presentation-geometry",
                "--geometry-small-strokes"
            ])
            .is_err()
        );
        assert!(
            Args::try_parse_from(
                args.into_iter()
                    .chain(["--geometry-small-strokes", "--geometry-stroke-rejection"])
            )
            .is_err()
        );
    }

    #[test]
    fn gpu_ui_probe_requires_explicit_opt_in_and_rejects_unused_options() {
        let args = [
            "engine-client",
            "--benchmark-presentation",
            "--presentation-gpu-ui",
        ];
        Args::try_parse_from(args).unwrap();
        Args::try_parse_from(args.into_iter().chain([
            "--gpu-ui-device",
            "/dev/dri/renderD128",
            "--gpu-ui-output",
            "unused",
        ]))
        .unwrap();
        assert!(Args::try_parse_from(["engine-client", "--presentation-gpu-ui"]).is_err());
        assert!(Args::try_parse_from(["engine-client", "--gpu-ui-output", "unused"]).is_err());
        assert!(Args::try_parse_from(["engine-client", "--gpu-ui-device", "unused"]).is_err());
        for conflicting in [
            vec!["--presentation-gpu-text"],
            vec!["--presentation-text"],
            vec!["--presentation-geometry"],
            vec!["--presentation-upload"],
            vec!["--presentation-memory"],
            vec!["--presentation-raster"],
            vec!["--presentation-republish"],
            vec!["--presentation-detail"],
            vec!["--presentation-frames", "1"],
            vec!["--presentation-repeats", "1"],
        ] {
            assert!(Args::try_parse_from(args.into_iter().chain(conflicting)).is_err());
        }
    }

    #[test]
    fn gpu_text_probe_is_opt_in_and_does_not_ignore_other_experiments() {
        let args = [
            "engine-client",
            "--benchmark-presentation",
            "--presentation-gpu-text",
        ];
        Args::try_parse_from(args).unwrap();
        assert!(Args::try_parse_from(["engine-client", "--presentation-gpu-text"]).is_err());
        assert!(Args::try_parse_from(["engine-client", "--gpu-text-output", "unused"]).is_err());
        for conflicting in [
            vec!["--presentation-text"],
            vec!["--presentation-geometry"],
            vec!["--presentation-upload"],
            vec!["--presentation-memory"],
            vec!["--presentation-raster"],
            vec!["--presentation-republish"],
            vec!["--presentation-detail"],
            vec!["--presentation-frames", "1"],
        ] {
            assert!(Args::try_parse_from(args.into_iter().chain(conflicting)).is_err());
        }
    }

    #[test]
    fn live_text_probe_policy_requires_its_probe_and_excludes_standalone_masks() {
        let args = [
            "engine-client",
            "--benchmark-presentation",
            "--presentation-gpu-text",
        ];
        for policy in ["vector", "cpu", "cpu-run-faces", "cpu-shape-faces"] {
            Args::try_parse_from(args.into_iter().chain(["--gpu-text-policy", policy])).unwrap();
        }
        assert!(Args::try_parse_from(["engine-client", "--gpu-text-policy", "cpu"]).is_err());
        assert!(
            Args::try_parse_from(args.into_iter().chain(["--gpu-text-policy", "auto"])).is_err()
        );
        assert!(
            Args::try_parse_from(args.into_iter().chain([
                "--gpu-text-policy",
                "cpu",
                "--gpu-text-masks",
                "--gpu-text-font-regular",
                "r.ttf",
                "--gpu-text-font-bold",
                "b.ttf"
            ]))
            .is_err()
        );
    }

    #[test]
    fn text_detail_clocks_require_the_live_text_probe() {
        let args = [
            "engine-client",
            "--benchmark-presentation",
            "--presentation-gpu-text",
            "--gpu-text-detail",
        ];
        Args::try_parse_from(args).unwrap();
        assert!(Args::try_parse_from(["engine-client", "--gpu-text-detail"]).is_err());
        assert!(
            Args::try_parse_from(args.into_iter().chain([
                "--gpu-text-masks",
                "--gpu-text-font-regular",
                "r.ttf",
                "--gpu-text-font-bold",
                "b.ttf",
            ]))
            .is_err()
        );
    }

    #[test]
    fn cpu_mask_probe_requires_both_explicit_fonts_and_text_opt_in() {
        let args = [
            "engine-client",
            "--benchmark-presentation",
            "--presentation-gpu-text",
            "--gpu-text-masks",
            "--gpu-text-font-regular",
            "regular.ttf",
            "--gpu-text-font-bold",
            "bold.ttf",
        ];
        Args::try_parse_from(args).unwrap();
        assert!(Args::try_parse_from(&args[..4]).is_err());
        assert!(Args::try_parse_from(&args[..6]).is_err());
        assert!(Args::try_parse_from(["engine-client", "--gpu-text-masks"]).is_err());
        assert!(
            Args::try_parse_from(["engine-client", "--gpu-text-font-regular", "font.ttf"]).is_err()
        );
    }

    #[test]
    fn shaping_probe_requires_fonts_and_rejects_gpu_only_options() {
        let args = [
            "engine-client",
            "--benchmark-presentation",
            "--presentation-gpu-text",
            "--gpu-text-shaping",
            "--gpu-text-font-regular",
            "regular.ttf",
            "--gpu-text-font-bold",
            "bold.ttf",
        ];
        Args::try_parse_from(args).unwrap();
        Args::try_parse_from(args.into_iter().chain(["--gpu-text-detail"])).unwrap();
        for policy in ["vector", "cpu", "cpu-run-faces", "cpu-shape-faces"] {
            Args::try_parse_from(args.into_iter().chain(["--gpu-text-policy", policy])).unwrap();
        }
        assert!(Args::try_parse_from(&args[..4]).is_err());
        assert!(Args::try_parse_from(&args[..6]).is_err());
        assert!(Args::try_parse_from(["engine-client", "--gpu-text-shaping"]).is_err());
        for conflicting in [
            vec!["--gpu-text-masks"],
            vec!["--gpu-text-output", "unused"],
            vec!["--gpu-text-device", "/dev/dri/renderD128"],
        ] {
            assert!(Args::try_parse_from(args.into_iter().chain(conflicting)).is_err());
        }
    }

    #[test]
    fn upload_probe_requires_opt_in_and_rejects_mixed_experiments() {
        Args::try_parse_from(["engine-client"]).unwrap();
        Args::try_parse_from([
            "engine-client",
            "--benchmark-presentation",
            "--presentation-upload",
        ])
        .unwrap();
        assert!(Args::try_parse_from(["engine-client", "--presentation-upload"]).is_err());
        assert!(Args::try_parse_from(["engine-client", "--presentation-upload-reuse"]).is_err());
        Args::try_parse_from([
            "engine-client",
            "--benchmark-presentation",
            "--presentation-upload",
            "--presentation-upload-reuse",
        ])
        .unwrap();
        for option in [
            "--presentation-raster",
            "--presentation-memory",
            "--presentation-text",
            "--presentation-detail",
            "--presentation-republish",
        ] {
            assert!(
                Args::try_parse_from([
                    "engine-client",
                    "--benchmark-presentation",
                    "--presentation-upload",
                    option,
                ])
                .is_err(),
                "{option} must not silently change or be ignored by the upload probe"
            );
        }
        assert!(
            Args::try_parse_from([
                "engine-client",
                "--benchmark-presentation",
                "--presentation-upload",
                "--presentation-frames",
                "0",
            ])
            .is_err()
        );
    }

    #[test]
    fn bulk_join_probe_requires_explicit_round_join_comparison() {
        let probe = [
            "engine-client",
            "--benchmark-presentation",
            "--presentation-geometry",
            "--geometry-stroke-profile",
        ];
        Args::try_parse_from(
            probe
                .into_iter()
                .chain(["--geometry-round-joins", "--geometry-stroke-bulk"]),
        )
        .unwrap();
        assert!(Args::try_parse_from(["engine-client", "--geometry-stroke-bulk"]).is_err());
        assert!(Args::try_parse_from(probe.into_iter().chain(["--geometry-stroke-bulk"])).is_err());
        for conflicting in ["--geometry-small-strokes", "--geometry-stroke-rejection"] {
            assert!(
                Args::try_parse_from(probe.into_iter().chain([
                    "--geometry-round-joins",
                    "--geometry-stroke-bulk",
                    conflicting
                ]))
                .is_err()
            );
        }
    }

    #[test]
    fn static_stroke_probe_requires_explicit_bulk_and_join_controls() {
        let probe = [
            "engine-client",
            "--benchmark-presentation",
            "--presentation-geometry",
            "--geometry-stroke-profile",
        ];
        Args::try_parse_from(probe.into_iter().chain([
            "--geometry-round-joins",
            "--geometry-stroke-bulk",
            "--geometry-stroke-static",
        ]))
        .unwrap();
        for partial in [
            vec!["--geometry-stroke-static"],
            vec!["--geometry-round-joins", "--geometry-stroke-static"],
            vec!["--geometry-stroke-bulk", "--geometry-stroke-static"],
            vec![
                "--geometry-round-joins",
                "--geometry-stroke-bulk",
                "--geometry-stroke-static",
                "--geometry-small-strokes",
            ],
            vec![
                "--geometry-round-joins",
                "--geometry-stroke-bulk",
                "--geometry-stroke-static",
                "--geometry-stroke-rejection",
            ],
        ] {
            assert!(Args::try_parse_from(probe.into_iter().chain(partial)).is_err());
        }
    }

    #[test]
    fn polygon_stroke_probe_requires_explicit_static_controls() {
        let probe = [
            "engine-client",
            "--benchmark-presentation",
            "--presentation-geometry",
            "--geometry-stroke-profile",
            "--geometry-round-joins",
            "--geometry-stroke-bulk",
        ];
        Args::try_parse_from(
            probe
                .into_iter()
                .chain(["--geometry-stroke-static", "--geometry-stroke-polygon"]),
        )
        .unwrap();
        assert!(
            Args::try_parse_from(probe.into_iter().chain(["--geometry-stroke-polygon"])).is_err()
        );
        assert!(Args::try_parse_from(["engine-client", "--geometry-stroke-polygon"]).is_err());
    }

    #[test]
    fn prepared_stroke_probe_requires_explicit_static_controls_and_is_exclusive() {
        let probe = [
            "engine-client",
            "--benchmark-presentation",
            "--presentation-geometry",
            "--geometry-stroke-profile",
            "--geometry-round-joins",
            "--geometry-stroke-bulk",
        ];
        let prepared = ["--geometry-stroke-static", "--geometry-stroke-prepared"];
        Args::try_parse_from(probe.into_iter().chain(prepared)).unwrap();
        assert!(Args::try_parse_from(["engine-client", "--geometry-stroke-prepared"]).is_err());
        assert!(
            Args::try_parse_from(probe.into_iter().chain(["--geometry-stroke-prepared"])).is_err()
        );
        for conflict in [
            "--geometry-stroke-polygon",
            "--geometry-stroke-edges",
            "--geometry-stroke-attribution",
            "--geometry-stroke-invariants",
            "--geometry-small-strokes",
            "--geometry-stroke-rejection",
        ] {
            assert!(
                Args::try_parse_from(probe.into_iter().chain(prepared).chain([conflict])).is_err(),
                "accepted conflicting control {conflict}"
            );
        }
        Args::try_parse_from(probe.into_iter().chain(prepared).chain([
            "--geometry-stroke-cases",
            "clock-idle,clock-rain,pizza-300,pizza-5000,mixed-interleaved",
        ]))
        .unwrap();
    }

    #[test]
    fn topology_stroke_probe_requires_attribution_and_is_exclusive() {
        let probe = [
            "engine-client",
            "--benchmark-presentation",
            "--presentation-geometry",
            "--geometry-stroke-profile",
            "--geometry-stroke-attribution",
            "--geometry-stroke-topology",
        ];
        Args::try_parse_from(probe).unwrap();
        for missing in 1..5 {
            assert!(
                Args::try_parse_from(
                    probe
                        .iter()
                        .enumerate()
                        .filter_map(|(i, s)| (i != missing).then_some(*s))
                )
                .is_err()
            );
        }
        for conflict in [
            "--geometry-stroke-invariants",
            "--geometry-round-joins",
            "--geometry-stroke-rejection",
            "--geometry-small-strokes",
        ] {
            assert!(Args::try_parse_from(probe.into_iter().chain([conflict])).is_err());
        }
    }

    #[test]
    fn stroke_adapter_probe_requires_topology_and_keeps_other_probes_exclusive() {
        let probe = [
            "engine-client",
            "--benchmark-presentation",
            "--presentation-geometry",
            "--geometry-stroke-profile",
            "--geometry-stroke-attribution",
            "--geometry-stroke-topology",
            "--geometry-stroke-adapter",
        ];
        Args::try_parse_from(probe).unwrap();
        for missing in 1..6 {
            assert!(
                Args::try_parse_from(
                    probe
                        .iter()
                        .enumerate()
                        .filter_map(|(i, arg)| (i != missing).then_some(*arg))
                )
                .is_err()
            );
        }
        for conflict in [
            "--geometry-stroke-invariants",
            "--geometry-round-joins",
            "--geometry-stroke-single-pass",
            "--geometry-stroke-rejection",
        ] {
            assert!(Args::try_parse_from(probe.into_iter().chain([conflict])).is_err());
        }
    }

    #[test]
    fn single_pass_renderer_probe_requires_explicit_controls_and_is_exclusive() {
        let args = [
            "engine-client",
            "--benchmark-presentation",
            "--presentation-geometry",
            "--geometry-stroke-profile",
            "--geometry-round-joins",
            "--geometry-stroke-bulk",
            "--geometry-stroke-static",
            "--geometry-stroke-single-pass",
        ];
        Args::try_parse_from(args).unwrap();
        for missing in 1..7 {
            assert!(
                Args::try_parse_from(
                    args.iter()
                        .enumerate()
                        .filter_map(|(i, s)| (i != missing).then_some(*s))
                )
                .is_err()
            );
        }
        for conflict in [
            "--geometry-stroke-polygon",
            "--geometry-stroke-edges",
            "--geometry-stroke-prepared",
            "--geometry-stroke-attribution",
            "--geometry-stroke-topology",
            "--geometry-small-strokes",
            "--geometry-stroke-rejection",
        ] {
            assert!(
                Args::try_parse_from(args.into_iter().chain([conflict])).is_err(),
                "accepted {conflict}"
            );
        }
        Args::try_parse_from(
            args.into_iter()
                .chain(["--geometry-stroke-cases", "clock-idle,mixed-interleaved"]),
        )
        .unwrap();
    }

    #[test]
    fn broad_stroke_probe_requires_exact_controls_and_known_scenes() {
        let probe = [
            "engine-client",
            "--benchmark-presentation",
            "--presentation-geometry",
            "--geometry-stroke-profile",
        ];
        let scenes = "clock-idle,clock-rain,pizza-300,pizza-5000,mixed-interleaved";
        for writer in [
            vec![],
            vec!["--geometry-stroke-bulk"],
            vec!["--geometry-stroke-bulk", "--geometry-stroke-static"],
        ] {
            Args::try_parse_from(
                probe
                    .into_iter()
                    .chain(["--geometry-round-joins", "--geometry-stroke-cases", scenes])
                    .chain(writer),
            )
            .unwrap();
        }
        for args in [
            vec!["--geometry-stroke-cases", "clock-rain"],
            vec![
                "--geometry-round-joins",
                "--geometry-stroke-cases",
                "unknown",
            ],
            vec![
                "--geometry-round-joins",
                "--geometry-stroke-cases",
                "clock-rain",
                "--geometry-small-strokes",
            ],
            vec![
                "--geometry-round-joins",
                "--geometry-stroke-cases",
                "clock-rain",
                "--geometry-cases",
                "clock-rain",
            ],
        ] {
            assert!(Args::try_parse_from(probe.into_iter().chain(args)).is_err());
        }
    }

    #[test]
    fn geometry_probe_requires_opt_in_and_bounded_work() {
        let probe = [
            "engine-client",
            "--benchmark-presentation",
            "--presentation-geometry",
        ];
        Args::try_parse_from(probe).unwrap();
        Args::try_parse_from(probe.into_iter().chain(["--geometry-layouts"])).unwrap();
        Args::try_parse_from(probe.into_iter().chain(["--geometry-terrain"])).unwrap();
        Args::try_parse_from(probe.into_iter().chain(["--geometry-live-retained"])).unwrap();
        Args::try_parse_from(probe.into_iter().chain([
            "--geometry-live-retained",
            "--geometry-live-modes",
            "retained-memoized,retained-scan,retained-ranges",
        ]))
        .unwrap();
        assert!(
            Args::try_parse_from(
                probe
                    .into_iter()
                    .chain(["--geometry-live-modes", "retained-scan"])
            )
            .is_err()
        );
        assert!(
            Args::try_parse_from(probe.into_iter().chain([
                "--geometry-live-retained",
                "--geometry-live-modes",
                "not-a-mode"
            ]))
            .is_err()
        );
        Args::try_parse_from(probe.into_iter().chain(["--geometry-churn"])).unwrap();
        Args::try_parse_from(probe.into_iter().chain(["--geometry-build-profile"])).unwrap();
        Args::try_parse_from(probe.into_iter().chain(["--geometry-encode-profile"])).unwrap();
        assert!(Args::try_parse_from(["engine-client", "--geometry-encode-profile"]).is_err());
        for conflicting in [
            "--geometry-build-profile",
            "--geometry-live-retained",
            "--geometry-churn",
            "--geometry-terrain",
            "--geometry-layouts",
        ] {
            assert!(
                Args::try_parse_from(
                    probe
                        .into_iter()
                        .chain(["--geometry-encode-profile", conflicting])
                )
                .is_err()
            );
        }
        assert!(Args::try_parse_from(["engine-client", "--geometry-build-profile"]).is_err());
        for conflicting in [
            "--geometry-churn",
            "--geometry-terrain",
            "--geometry-layouts",
            "--geometry-live-retained",
        ] {
            assert!(
                Args::try_parse_from(
                    probe
                        .into_iter()
                        .chain(["--geometry-build-profile", conflicting])
                )
                .is_err()
            );
        }
        assert!(Args::try_parse_from(["engine-client", "--geometry-churn"]).is_err());
        for conflicting in [
            "--geometry-terrain",
            "--geometry-layouts",
            "--geometry-live-retained",
        ] {
            assert!(
                Args::try_parse_from(probe.into_iter().chain(["--geometry-churn", conflicting]))
                    .is_err()
            );
        }
        assert!(Args::try_parse_from(["engine-client", "--geometry-live-retained"]).is_err());
        for conflicting in ["--geometry-terrain", "--geometry-layouts"] {
            assert!(
                Args::try_parse_from(
                    probe
                        .into_iter()
                        .chain(["--geometry-live-retained", conflicting])
                )
                .is_err()
            );
        }
        assert!(Args::try_parse_from(["engine-client", "--geometry-terrain"]).is_err());
        assert!(
            Args::try_parse_from(
                probe
                    .into_iter()
                    .chain(["--geometry-terrain", "--geometry-layouts"])
            )
            .is_err()
        );
        assert!(Args::try_parse_from(["engine-client", "--geometry-layouts"]).is_err());
        assert!(
            Args::try_parse_from(probe.into_iter().chain([
                "--geometry-layouts",
                "--geometry-modes",
                "triangles"
            ]))
            .is_err()
        );
        Args::try_parse_from(probe.into_iter().chain([
            "--geometry-cases",
            "pizza-10000,overlap-128,meshes-grouped,meshes-interleaved,meshes-churn,ships-pair,ships-fleet,ships-zoom,ships-pair-local,ships-fleet-local,ships-zoom-local",
            "--geometry-in-flight",
            "8",
            "--geometry-modes",
            "triangles,triangles-split,triangles-programs,circles,circles-expanded,circles-uniforms,circles-bindings,circles-submission,circles-unified,circles-unified-instanced,circles-unified-layout,circles-unified-vao,meshes-streamed,meshes,meshes-expanded",
        ]))
        .unwrap();
        assert!(Args::try_parse_from(["engine-client", "--presentation-geometry"]).is_err());
        assert!(Args::try_parse_from(["engine-client", "--geometry-no-gpu-timing"]).is_err());
        assert!(Args::try_parse_from(["engine-client", "--geometry-modes", "circles"]).is_err());
        for args in [
            vec!["--geometry-cases", "unknown"],
            vec!["--geometry-modes", "auto"],
            vec!["--geometry-in-flight", "0"],
            vec!["--geometry-in-flight", "9"],
            vec!["--presentation-frames", "0"],
            vec!["--presentation-frames", "10001"],
            vec!["--presentation-repeats", "0"],
            vec!["--presentation-upload"],
            vec!["--presentation-memory"],
            vec!["--presentation-text"],
            vec!["--presentation-raster"],
            vec!["--presentation-republish"],
            vec!["--presentation-detail"],
        ] {
            assert!(
                Args::try_parse_from(probe.into_iter().chain(args.clone())).is_err(),
                "{args:?}"
            );
        }
    }

    #[test]
    fn generic_nes_launch_resolves_the_persisted_library_cartridge() {
        let config = tempfile::tempdir().unwrap();
        let mut catalog = nes_roms::NesRomCatalog::new(config.path());
        catalog.refresh().unwrap();
        std::fs::write(
            catalog.directory().join("falling-copy.nes"),
            scenario_falling::FALLING_ROM,
        )
        .unwrap();
        catalog.refresh().unwrap();
        let id = catalog.first_supported_id().unwrap().to_string();
        let mut settings = Settings::default();
        settings.nes.selected_rom_id = Some(id.clone());
        let launch = EffectiveLaunch {
            scenario: "nes".into(),
            seed: 0,
        };

        let asset =
            resolve_launch_asset(&launch, None, &settings, &catalog, Some(config.path())).unwrap();

        let client_scenarios::ScenarioAsset::NesRom(asset) = asset else {
            panic!("NES launch did not resolve a cartridge asset");
        };
        assert_eq!(asset.digest.to_string(), id);
        assert_eq!(asset.display_name, "falling-copy");
    }

    #[test]
    fn chess_keeps_its_game_in_the_config_directory_when_there_is_one() {
        let config = tempfile::tempdir().unwrap();
        let catalog = nes_roms::NesRomCatalog::new(config.path());
        let settings = Settings::default();
        let launch = EffectiveLaunch {
            scenario: "chess".into(),
            seed: 0,
        };

        let asset =
            resolve_launch_asset(&launch, None, &settings, &catalog, Some(config.path())).unwrap();
        let nowhere = resolve_launch_asset(&launch, None, &settings, &catalog, None).unwrap();

        let directory = config.path().to_path_buf();
        assert_eq!(asset, client_scenarios::ScenarioAsset::Chess(directory));
        assert_eq!(nowhere, client_scenarios::ScenarioAsset::None);
    }

    #[test]
    fn benchmark_without_cli_scenario_uses_classic_spacewars() {
        let mut settings = Settings::default();
        settings.launch.scenario = "null".into();
        let mut args = base_args();
        args.benchmark = true;

        let launch = effective_launch_options(&args, &settings);

        assert_eq!(launch.scenario, "spacewars-classic");
    }

    #[test]
    fn launcher_values_parse_to_effective_launch() {
        let launch = launch_options_from_values("spacewars", "123").unwrap();

        assert_eq!(launch.scenario, "spacewars");
        assert_eq!(launch.seed, 123);
    }

    #[test]
    fn launcher_values_report_invalid_input() {
        assert!(launch_options_from_values("bogus", "0").is_err());
        assert!(launch_options_from_values("spacewars", "-1").is_err());
    }

    #[test]
    fn spacewars_setup_values_parse_and_normalize() {
        let setup =
            spacewars_setup_from_values("2400", "off", "on", "75.5", "250", "420", "640").unwrap();

        assert_eq!(setup.universe_radius, 2400);
        assert!(!setup.use_planets);
        assert!(setup.asteroids_enabled);
        assert_eq!(setup.asteroid_probability_per_sec, 75.5);
        assert_eq!(setup.player_health_percent, 250);
        assert_eq!(setup.player_1_view_height, 420.0);
        assert_eq!(setup.player_2_view_height, 640.0);
        assert_eq!(setup.player_2_controller, SpacewarsController::Human);
        assert_eq!(
            spacewars_controller_from_label("rule bot").unwrap(),
            SpacewarsController::RuleBot
        );

        let clamped =
            spacewars_setup_from_values("99999", "on", "off", "9999", "0", "1", "99999").unwrap();
        assert_eq!(clamped.universe_radius, MAX_SPACEWARS_UNIVERSE_RADIUS);
        assert!(clamped.use_planets);
        assert!(!clamped.asteroids_enabled);
        assert_eq!(
            clamped.asteroid_probability_per_sec,
            MAX_SPACEWARS_ASTEROID_PROBABILITY_PER_SEC
        );
        assert_eq!(
            clamped.player_health_percent,
            MIN_SPACEWARS_PLAYER_HEALTH_PERCENT
        );
        assert_eq!(
            clamped.player_1_view_height,
            MIN_SPACEWARS_PLAYER_VIEW_HEIGHT
        );
        assert_eq!(
            clamped.player_2_view_height,
            MAX_SPACEWARS_PLAYER_VIEW_HEIGHT
        );
    }

    #[test]
    fn spacewars_setup_values_report_invalid_input() {
        assert!(
            spacewars_setup_from_values("wide", "on", "on", "20", "100", "320", "320").is_err()
        );
        assert!(
            spacewars_setup_from_values("1200", "maybe", "on", "20", "100", "320", "320").is_err()
        );
        assert!(
            spacewars_setup_from_values("1200", "on", "sometimes", "20", "100", "320", "320")
                .is_err()
        );
        assert!(
            spacewars_setup_from_values("1200", "on", "on", "dense", "100", "320", "320").is_err()
        );
        assert!(
            spacewars_setup_from_values("1200", "on", "on", "20", "strong", "320", "320").is_err()
        );
        assert!(
            spacewars_setup_from_values("1200", "on", "on", "20", "100", "near", "320").is_err()
        );
        assert!(
            spacewars_setup_from_values("1200", "on", "on", "20", "100", "320", "far").is_err()
        );
        assert!(spacewars_controller_from_label("mystery").is_err());
    }

    #[test]
    fn spacewars_presets_map_to_setup_fields() {
        assert_eq!(
            spacewars_preset_from_label(PRESET_ORIGINAL).unwrap(),
            Some(SpacewarsSettings::default())
        );
        assert_eq!(
            spacewars_preset_from_label(PRESET_SMALL_DUEL).unwrap(),
            Some(SpacewarsSettings {
                universe_radius: 600,
                use_planets: false,
                asteroids_enabled: false,
                asteroid_probability_per_sec: 0.0,
                player_health_percent: 100,
                ..SpacewarsSettings::default()
            })
        );
        assert_eq!(
            spacewars_preset_from_label(PRESET_DENSE_ASTEROIDS).unwrap(),
            Some(SpacewarsSettings {
                universe_radius: 1200,
                use_planets: true,
                asteroids_enabled: true,
                asteroid_probability_per_sec: 80.0,
                player_health_percent: 100,
                ..SpacewarsSettings::default()
            })
        );
        assert_eq!(
            spacewars_preset_from_label(PRESET_LONG_GAME).unwrap(),
            Some(SpacewarsSettings {
                universe_radius: 2400,
                use_planets: true,
                asteroids_enabled: true,
                asteroid_probability_per_sec: 10.0,
                player_health_percent: 250,
                ..SpacewarsSettings::default()
            })
        );
        assert_eq!(spacewars_preset_from_label(PRESET_CUSTOM).unwrap(), None);
        assert!(spacewars_preset_from_label("Arcade").is_err());
    }

    #[test]
    fn setup_fields_infer_matching_preset_label() {
        assert_eq!(
            preset_label_for_setup(&SpacewarsSettings::default()),
            PRESET_ORIGINAL
        );
        assert_eq!(
            preset_label_for_setup(&small_duel_spacewars_preset()),
            PRESET_SMALL_DUEL
        );

        let mut duel_with_bot = small_duel_spacewars_preset();
        duel_with_bot.player_2_controller = SpacewarsController::RuleBot;
        assert_eq!(preset_label_for_setup(&duel_with_bot), PRESET_SMALL_DUEL);

        let mut custom = SpacewarsSettings::default();
        custom.universe_radius = 1800;
        assert_eq!(preset_label_for_setup(&custom), PRESET_CUSTOM);
    }

    #[test]
    fn launch_directly_only_when_cli_or_special_mode_requests_it() {
        let mut args = base_args();
        assert!(!should_launch_directly(&args));

        args.scenario = Some("spacewars".into());
        assert!(should_launch_directly(&args));

        let mut args = base_args();
        args.rom = Some(PathBuf::from("game.nes"));
        assert!(should_launch_directly(&args));

        let mut args = base_args();
        args.benchmark = true;
        assert!(should_launch_directly(&args));

        let mut args = base_args();
        args.debug_render = true;
        assert!(should_launch_directly(&args));

        let mut args = base_args();
        args.kiosk = true;
        assert!(should_launch_directly(&args));

        let mut args = base_args();
        args.fullscreen = true;
        assert!(!should_launch_directly(&args));

        let mut args = base_args();
        args.seed = Some(42);
        assert!(!should_launch_directly(&args));
    }

    #[test]
    fn touch_test_opens_without_direct_scenario_launch() {
        let args = Args::try_parse_from(["engine-client", "--touch-test"]).unwrap();

        assert!(args.touch_test);
        assert!(!should_launch_directly(&args));
    }

    #[test]
    fn successful_launch_hides_touch_test_and_menu_overlays() {
        use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
        use slint::platform::{Platform, PlatformError, WindowAdapter};

        struct TestPlatform;

        impl Platform for TestPlatform {
            fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
                Ok(MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer)
                    as Rc<dyn WindowAdapter>)
            }
        }

        slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
        let window = MainWindow::new().unwrap();
        // The same row in match, combat and travel must cycle in both directions.
        for (scenario, focus) in [
            ("spacewars", 8),
            ("spacewars-terrain-combat", 5),
            ("spacewars-terrain-travel", 2),
        ] {
            window.set_launcher_scenario(scenario.into());
            window.set_launcher_settings_focus_index(focus);
            window.set_launcher_loose_dirt(false);
            adjust_launcher_setting(&window, 1);
            assert!(window.get_launcher_loose_dirt());
            assert_eq!(window.get_launcher_dirt_mode().as_str(), "Round grains");
            for _ in 0..3 {
                adjust_launcher_setting(&window, 1);
            }
            assert_eq!(window.get_launcher_dirt_mode().as_str(), "Weak · Angular");
            for _ in 0..4 {
                adjust_launcher_setting(&window, -1);
            }
            assert!(!window.get_launcher_loose_dirt());
            adjust_launcher_setting(&window, -1);
            assert_eq!(window.get_launcher_dirt_mode().as_str(), "Strong · Angular");
            adjust_launcher_setting(&window, 1);
            assert!(!window.get_launcher_loose_dirt());
        }
        // Applying a Space-Wars preset preserves selected remote seat labels.
        window.set_launcher_p1_controller("human".into());
        window.set_launcher_p2_controller("sw-picade · P1".into());
        window.set_launcher_spacewars_preset(PRESET_SMALL_DUEL.into());
        handle_launcher_apply_preset(&window.as_weak());
        assert_eq!(window.get_launcher_error_text().as_str(), "");
        assert_eq!(window.get_launcher_p1_controller().as_str(), "human");
        assert_eq!(
            window.get_launcher_p2_controller().as_str(),
            "sw-picade · P1"
        );
        assert_eq!(window.get_launcher_universe_radius_text().as_str(), "600");
        window.set_launcher_visible(true);
        window.set_launcher_settings_visible(true);
        window.set_launcher_controls_visible(true);
        window.set_touch_test_visible(true);
        window.set_ingame_menu_visible(true);
        window.set_ingame_controls_visible(true);
        window.set_game_over_visible(true);
        window.set_runtime_diagnostics(SharedString::from(
            "scenario=pizza\nscenario_revision=3\npaused=false\nbenchmark_active=false",
        ));

        hide_launcher_surfaces(&window);

        assert!(!window.get_launcher_visible());
        assert!(!window.get_launcher_settings_visible());
        assert!(!window.get_launcher_controls_visible());
        assert!(!window.get_touch_test_visible());
        assert!(!window.get_ingame_menu_visible());
        assert!(!window.get_ingame_controls_visible());
        assert!(!window.get_game_over_visible());

        camera_probe::request(&window, camera_probe::ZoomMode::Sweep);
        clear_runtime_diagnostics(&window);
        assert!(camera_probe::diagnostics().contains("camera_zoom_mode=off"));
        assert_eq!(
            window.get_runtime_diagnostics().as_str(),
            NO_ACTIVE_SCENARIO_DIAGNOSTICS
        );
    }

    #[test]
    fn settings_path_from_args_uses_config_dir_override() {
        let dir = tempfile::tempdir().unwrap();
        let mut args = base_args();
        args.config_dir = Some(dir.path().to_path_buf());

        assert_eq!(
            settings_path_from_args(&args).unwrap(),
            dir.path().join(settings::SETTINGS_FILENAME)
        );
    }

    #[test]
    fn effective_fullscreen_uses_cli_and_settings_precedence() {
        let mut settings = Settings::default();
        let mut args = base_args();
        assert!(!effective_fullscreen(&args, &settings));

        settings.video.fullscreen = true;
        assert!(effective_fullscreen(&args, &settings));

        args.windowed = true;
        assert!(!effective_fullscreen(&args, &settings));

        args.windowed = false;
        args.fullscreen = true;
        settings.video.fullscreen = false;
        assert!(effective_fullscreen(&args, &settings));

        args.fullscreen = false;
        args.kiosk = true;
        assert!(effective_fullscreen(&args, &settings));
    }

    #[test]
    fn apply_video_settings_honors_windowed_size_and_skips_zero_or_fullscreen() {
        use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
        use slint::platform::{Platform, PlatformError, WindowAdapter};

        struct TestPlatform;

        impl Platform for TestPlatform {
            fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
                Ok(MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer)
                    as Rc<dyn WindowAdapter>)
            }
        }

        slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
        let window = MainWindow::new().unwrap();
        let mut settings = Settings::default();
        let mut args = base_args();

        for (width, height) in [(800, 480), (1024, 768), (480, 800)] {
            settings.video.width = width;
            settings.video.height = height;
            settings.video.fullscreen = false;
            apply_video_settings(&window, &args, &settings);
            assert!(!window.get_app_full_screen());
            assert_eq!(window.get_initial_width(), width as f32);
            assert_eq!(window.get_initial_height(), height as f32);
            assert_eq!(
                window.window().size(),
                slint::PhysicalSize::new(width, height)
            );
        }

        // Zero dimensions keep the existing window size rather than collapsing it.
        settings.video.width = 0;
        settings.video.height = 480;
        apply_video_settings(&window, &args, &settings);
        assert_eq!(window.get_initial_width(), 480.0);
        assert_eq!(window.get_initial_height(), 800.0);

        // Fullscreen mode sets the fullscreen flag without overriding windowed dimensions.
        settings.video.width = 640;
        settings.video.height = 360;
        args.fullscreen = true;
        apply_video_settings(&window, &args, &settings);
        assert!(window.get_app_full_screen());
        assert_eq!(window.get_initial_width(), 480.0);
        assert_eq!(window.get_initial_height(), 800.0);
    }

    #[test]
    fn kiosk_mode_does_not_force_desktop_slint_backend() {
        let mut args = base_args();
        assert_eq!(forced_slint_backend_for_env(&args, false), Some("winit"));
        assert_eq!(forced_slint_backend_for_env(&args, true), None);

        args.kiosk = true;
        assert_eq!(forced_slint_backend_for_env(&args, false), None);
    }

    #[test]
    fn launcher_selections_update_defaults_setup_and_last_scenario() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let settings = Arc::new(RwLock::new(Settings::default()));
        let selections = LauncherSelections {
            spacewars_match: engine_common::MatchSettings::default(),
            material_combat: engine_common::MaterialCombatSettings {
                loose_dirt: true,
                dirt_mode: engine_common::DirtMode::WeakAngular,
                water: false,
                mission: engine_common::MaterialCombatMission::Capture,
                asteroids: engine_common::MaterialAsteroidSettings {
                    interval_seconds: 3,
                    severity: engine_common::MaterialAsteroidSeverity::Heavy,
                },
            },
            combat_breaks: engine_common::CombatBreakSettings {
                interval_seconds: 8,
                duration_seconds: 6,
            },
            surface_expedition: engine_common::SurfaceExpeditionSettings {
                players: engine_common::SurfaceExpeditionPlayers::Two,
            },
            launch: EffectiveLaunch {
                scenario: "spacewars".into(),
                seed: 123,
            },
            nes_rom_id: Some("abc123".into()),
            remote_seats: std::array::from_fn(|_| None),
            clock: ClockSettings {
                fonts: Default::default(),
                time_format: ClockTimeFormat::TwelveHour,
                show_date: true,
                week_start: engine_common::ClockWeekStart::Sunday,
                event_profile: ClockEventProfile::Demo,
                bedtime: engine_common::ClockBedtimeSettings::default(),
                events: engine_common::ClockEvents {
                    falling: false,
                    color_cycle: true,
                    meltdown: false,
                    duck: false,
                    marquee: false,
                    digit_slide: false,
                    rain: false,
                    crow: false,
                    explosion: false,
                    aquarium: false,
                    cell_swap: false,
                    grass: false,
                    slot_machine: false,
                    spider: false,
                    coins: false,
                    tanks: false,
                    chess: false,
                    snow: false,
                    evergreen: false,
                    cocoa: false,
                    life: false,
                    santa: false,
                    new_year: false,
                    counting_sheep: false,
                    calendar: false,
                    night_sky: false,
                },
                marquee_preset: engine_common::ClockMarqueePreset::TextRibbon,
                marquee_message: "CUSTOM TEXT".parse().unwrap(),
                rain_amount: engine_common::ClockRainAmount::Heavy,
                snow_amount: engine_common::ClockSnowAmount::Deep,
                crow_water_tolerance: engine_common::ClockCrowWaterTolerance::Hardy,
                crow_brains: engine_common::ClockCrowBrainMode::Neural,
                tank_brains: engine_common::ClockTankBrainMode::Neural,
                duck_brains: engine_common::ClockDuckBrainMode::Neural,
                lamps: engine_common::ClockLampMode::Steady,
                afterglow: engine_common::ClockAfterglow::Embers,
                life_preset: engine_common::ClockLifePreset::Rewind,
                theme: engine_common::ClockThemeChoice::Christmas,
            },
            spacewars: SpacewarsSettings {
                universe_radius: 2400,
                use_planets: false,
                asteroids_enabled: false,
                asteroid_probability_per_sec: 80.0,
                player_health_percent: 250,
                player_1_view_height: 420.0,
                player_2_view_height: 640.0,
                player_1_controller: SpacewarsController::RuleBot,
                player_2_controller: SpacewarsController::RuleBot,
                ..SpacewarsSettings::default()
            },
            pizza: PizzaSettings {
                live_ball_limit: 500,
                automatic_events: true,
                desired_balls: 321,
                ball_spawn_rate: 0.42,
            },
        };

        assert!(apply_launcher_selections(
            &mut settings.write().unwrap(),
            &selections
        ));
        assert!(!apply_launcher_selections(
            &mut settings.write().unwrap(),
            &selections
        ));
        settings::save_settings(&settings.read().unwrap(), &path).unwrap();

        let stored = settings.read().unwrap();
        assert_eq!(stored.launch.scenario, "spacewars");
        assert_eq!(stored.launch.seed, 123);
        assert_eq!(stored.spacewars, selections.spacewars);
        assert_eq!(stored.pizza, selections.pizza);
        assert_eq!(stored.clock, selections.clock);
        assert_eq!(stored.last_scenario.as_deref(), Some("spacewars"));
        assert_eq!(stored.nes.selected_rom_id.as_deref(), Some("abc123"));
        drop(stored);

        let reloaded = settings::load_settings(&path).unwrap();
        assert_eq!(reloaded.status, settings::LoadStatus::Existing);
        assert_eq!(reloaded.settings.launch.seed, 123);
        assert_eq!(reloaded.settings.spacewars, selections.spacewars);
        assert_eq!(
            reloaded.settings.surface_expedition,
            selections.surface_expedition
        );
        assert_eq!(reloaded.settings.combat_breaks, selections.combat_breaks);
        assert_eq!(
            reloaded.settings.material_combat,
            selections.material_combat
        );
        assert_eq!(reloaded.settings.pizza, selections.pizza);
        assert_eq!(reloaded.settings.clock, selections.clock);
        assert_eq!(
            reloaded.settings.nes.selected_rom_id.as_deref(),
            Some("abc123")
        );
        assert_eq!(
            reloaded.settings.last_scenario.as_deref(),
            Some("spacewars")
        );
    }

    #[test]
    fn startup_settings_writeback_does_not_record_cli_launch() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let mut settings = Settings::default();
        settings.last_scenario = None;
        let settings = Arc::new(RwLock::new(settings));

        assert!(save_startup_settings_if_needed(&settings, &path, true).unwrap());

        let reloaded = settings::load_settings(&path).unwrap();
        assert_eq!(reloaded.status, settings::LoadStatus::Existing);
        assert_eq!(reloaded.settings.last_scenario, None);
    }

    #[test]
    fn default_spacewars_settings_map_to_default_config() {
        assert_eq!(
            spacewars_config_from_settings(&Settings::default()),
            SpacewarsConfig::default()
        );
    }

    #[test]
    fn spacewars_settings_map_to_scenario_config() {
        let mut settings = Settings::default();
        settings.spacewars = SpacewarsSettings {
            universe_radius: 2400,
            use_planets: false,
            asteroids_enabled: true,
            asteroid_probability_per_sec: 75.0,
            player_health_percent: 250,
            player_1_view_height: 420.0,
            player_2_view_height: 640.0,
            player_1_controller: SpacewarsController::Human,
            player_2_controller: SpacewarsController::RuleBot,
            ..SpacewarsSettings::default()
        };

        let config = spacewars_config_from_settings(&settings);

        assert_eq!(config.universe_radius, 2400);
        assert!(!config.use_planets);
        assert_eq!(config.asteroid_probability_per_sec, 75.0);
        assert_eq!(config.players[0].health_percent, 250);
        assert_eq!(config.players[1].health_percent, 250);
        assert_eq!(config.player_view_heights, [420.0, 640.0]);
        assert!(config.use_starfield);
        assert!(config.use_textures);
        assert_eq!(config.fps, 60);
    }

    #[test]
    fn disabled_asteroids_keep_density_setting_but_disable_scenario_spawn() {
        let mut settings = Settings::default();
        settings.spacewars.asteroids_enabled = false;
        settings.spacewars.asteroid_probability_per_sec = 75.0;

        let config = spacewars_config_from_settings(&settings);

        assert_eq!(settings.spacewars.asteroid_probability_per_sec, 75.0);
        assert_eq!(config.asteroid_probability_per_sec, 0.0);
    }

    #[test]
    fn spacewars_settings_normalization_clamps_saved_values() {
        let mut settings = Settings::default();
        settings.spacewars.universe_radius = 1;
        settings.spacewars.asteroid_probability_per_sec = 9999.0;
        settings.spacewars.player_health_percent = 0;
        settings.spacewars.player_1_view_height = f32::NAN;
        settings.spacewars.player_2_view_height = 99999.0;

        assert!(normalize_spacewars_settings(&mut settings));
        assert_eq!(settings.spacewars.universe_radius, 300);
        assert_eq!(
            settings.spacewars.asteroid_probability_per_sec,
            MAX_SPACEWARS_ASTEROID_PROBABILITY_PER_SEC
        );
        assert_eq!(settings.spacewars.player_health_percent, 1);
        assert_eq!(
            settings.spacewars.player_1_view_height,
            DEFAULT_SPACEWARS_PLAYER_VIEW_HEIGHT
        );
        assert_eq!(
            settings.spacewars.player_2_view_height,
            MAX_SPACEWARS_PLAYER_VIEW_HEIGHT
        );

        assert!(!normalize_spacewars_settings(&mut settings));
    }

    #[test]
    fn pizza_settings_normalization_clamps_saved_values() {
        let mut settings = Settings::default();
        settings.pizza.live_ball_limit = MAX_PIZZA_DESIRED_BALLS + 1;
        settings.pizza.desired_balls = MAX_PIZZA_DESIRED_BALLS + 1;
        settings.pizza.ball_spawn_rate = f32::NAN;

        assert!(normalize_pizza_settings(&mut settings));
        assert_eq!(settings.pizza.desired_balls, MAX_PIZZA_DESIRED_BALLS);
        assert_eq!(
            settings.pizza.ball_spawn_rate,
            engine_common::DEFAULT_PIZZA_BALL_SPAWN_RATE
        );
        assert!(!normalize_pizza_settings(&mut settings));
    }

    #[test]
    fn pizza_setup_values_parse_and_validate_caps() {
        assert_eq!(
            pizza_setup_from_values("321", "0.42", true, "500").unwrap(),
            PizzaSettings {
                live_ball_limit: 500,
                automatic_events: true,
                desired_balls: 321,
                ball_spawn_rate: 0.42,
            }
        );
        assert_eq!(
            pizza_setup_from_values("5001", "1.0", true, "5001").unwrap(),
            PizzaSettings {
                live_ball_limit: 5_000,
                automatic_events: true,
                desired_balls: MAX_PIZZA_DESIRED_BALLS,
                ball_spawn_rate: MAX_PIZZA_BALL_SPAWN_RATE,
            }
        );
        let limited = pizza_setup_from_values("5000", "0.1", false, "250").unwrap();
        assert_eq!(limited.desired_balls, 250);
        assert_eq!(limited.live_ball_limit, 250);
        assert_eq!(
            pizza_setup_from_values("0", "0.1", false, "0")
                .unwrap()
                .live_ball_limit,
            1
        );
        assert!(pizza_setup_from_values("24", "0.1", true, "many").is_err());
        assert!(pizza_setup_from_values("many", "0.42", true, "500").is_err());
        assert!(pizza_setup_from_values("24", "often", true, "500").is_err());
    }

    #[test]
    fn player_zoom_buttons_adjust_view_height_by_original_slider_step() {
        let zoomed_in = adjust_player_view_height(320.0, 1200, true);
        let zoomed_out = adjust_player_view_height(320.0, 1200, false);

        assert_eq!(zoomed_in, 320.0 - player_zoom_step(1200));
        assert_eq!(zoomed_out, 320.0 + player_zoom_step(1200));
        assert_eq!(
            adjust_player_view_height(1.0, 1200, true),
            MIN_SPACEWARS_PLAYER_VIEW_HEIGHT
        );
        assert_eq!(
            adjust_player_view_height(99999.0, 1200, false),
            player_zoom_max(1200)
        );
    }

    #[test]
    fn launch_settings_normalization_migrates_spaceling_lab_working_name() {
        let mut settings = Settings::default();
        settings.launch.scenario = "human-lab".into();
        settings.last_scenario = Some("human-lab".into());
        settings.launch.seed = 77;
        let mut expected = settings.clone();
        expected.launch.scenario = "spaceling-lab".into();
        expected.last_scenario = Some("spaceling-lab".into());

        assert!(normalize_launch_settings(&mut settings));
        assert_eq!(
            serde_json::to_value(&settings).unwrap(),
            serde_json::to_value(&expected).unwrap()
        );
        assert!(!normalize_launch_settings(&mut settings));
        let launch = effective_launch_options(&base_args(), &settings);
        assert_eq!(launch.scenario, "spaceling-lab");
    }

    #[test]
    fn launch_settings_normalization_recovers_invalid_saved_values() {
        let mut settings = Settings::default();
        settings.launch.scenario.clear();

        assert!(normalize_launch_settings(&mut settings));
        assert_eq!(settings.launch.scenario, "spacewars");
    }
}
