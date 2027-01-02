//! Observable launcher preparation, with durable writes and cartridge I/O off
//! the UI thread. Only one launch can be in flight; settings are committed to
//! memory after saving succeeds, so a failed save remains retryable.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, RwLock, mpsc};
use std::time::{Duration, Instant};

use engine_common::Settings;
use slint::{ComponentHandle, Timer, TimerMode};

use crate::client_scenarios::ScenarioAsset;
use crate::{EffectiveLaunch, MainWindow, SharedNesRomCatalog, host, input};

const POLL_INTERVAL: Duration = Duration::from_millis(16);
type SaveSettings = Arc<dyn Fn(&Settings) -> Result<(), String> + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StartMode {
    SelectedWorld,
    NewMatch,
    Benchmark,
    ArtTrial,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Preparing,
    Saving,
    Loading,
    Starting,
}

impl Stage {
    fn id(self) -> &'static str {
        match self {
            Self::Preparing => "preparing",
            Self::Saving => "saving_settings",
            Self::Loading => "loading_cartridge",
            Self::Starting => "starting_scenario",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Preparing => "Preparing launch…",
            Self::Saving => "Saving settings to storage…",
            Self::Loading => "Loading cartridge…",
            Self::Starting => "Starting scenario…",
        }
    }
}

enum PreparationMessage {
    Stage(Stage),
    SaveFinished(Result<(), String>, Duration),
    Ready(Result<ScenarioAsset, String>, Duration),
}

#[derive(Default)]
struct Timings {
    save: Duration,
    load: Duration,
    start: Duration,
}

struct PendingLaunch {
    automatic: bool,
    receiver: mpsc::Receiver<PreparationMessage>,
    launch: EffectiveLaunch,
    settings: Settings,
    remote_seats: [Option<host::RemoteSeatSpec>; scenario_spacewars::MAX_SPACEWARS_SEATS],
    remote_auto_join: bool,
    benchmark: bool,
    started_at: Instant,
    stage: Stage,
    timings: Timings,
    ready: Option<ScenarioAsset>,
}

impl PendingLaunch {
    fn publish(&self, window: &MainWindow, now: Instant, outcome: &str) {
        let elapsed = now.saturating_duration_since(self.started_at);
        window.set_launcher_busy_stage(self.stage.id().into());
        window.set_launcher_busy_detail(self.stage.label().into());
        window.set_launcher_busy_elapsed(format!("{:.1} s", elapsed.as_secs_f64()).into());
        window.set_launcher_busy_progress((elapsed.as_secs_f32() / 1.5).fract());
        window.set_launcher_diagnostics(
            format!(
                "launch_state={outcome}\nlaunch_scenario={}\nlaunch_stage={}\nlaunch_elapsed_ms={}\nlaunch_save_ms={}\nlaunch_asset_ms={}\nlaunch_start_ms={}",
                self.launch.scenario,
                self.stage.id(),
                elapsed.as_millis(),
                self.timings.save.as_millis(),
                self.timings.load.as_millis(),
                self.timings.start.as_millis(),
            )
            .into(),
        );
    }
}

pub(crate) struct Launcher {
    window: slint::Weak<MainWindow>,
    render_timer: Rc<RefCell<Option<Timer>>>,
    controls: host::SharedScenarioControls,
    input: input::SharedInput,
    settings: Arc<RwLock<Settings>>,
    catalog: SharedNesRomCatalog,
    writer: SaveSettings,
    config_directory: Option<std::path::PathBuf>,
    pending: RefCell<Option<PendingLaunch>>,
    timer: Timer,
}

impl Launcher {
    pub(crate) fn new(
        window: &MainWindow,
        render_timer: Rc<RefCell<Option<Timer>>>,
        controls: host::SharedScenarioControls,
        input: input::SharedInput,
        settings: Arc<RwLock<Settings>>,
        catalog: SharedNesRomCatalog,
        settings_writer: crate::settings_writer::SettingsWriter,
    ) -> Rc<Self> {
        Rc::new(Self {
            window: window.as_weak(),
            render_timer,
            controls,
            input,
            settings,
            catalog,
            config_directory: settings_writer.config_directory().map(ToOwned::to_owned),
            writer: Arc::new(move |settings| settings_writer.save_blocking(settings.clone())),
            pending: RefCell::new(None),
            timer: Timer::default(),
        })
    }

    pub(crate) fn start(self: &Rc<Self>, mode: StartMode) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        if window.get_install_fenced()
            || window.get_launcher_busy()
            || !window.get_launcher_visible()
        {
            return;
        }
        window.set_launcher_error_text("".into());
        let mut candidate = self.settings.read().unwrap().clone();
        if mode == StartMode::ArtTrial {
            let mut launch = crate::launch_from_settings(&candidate);
            launch.scenario = "clock".into();
            if let Some(clock) = crate::clock_menu::settings(&window) {
                candidate.clock = clock;
            }
            window.set_lobby_return_active(false);
            self.begin(
                launch,
                candidate,
                std::array::from_fn(|_| None),
                false,
                false,
                false,
                false,
            );
            return;
        }
        let mut selections = match crate::launcher_selections_from_window(&window, &candidate) {
            Ok(selections) => selections,
            Err(error) => {
                window.set_launcher_error_text(error.into());
                return;
            }
        };
        if mode == StartMode::NewMatch {
            if selections.launch.scenario != "spacewars" {
                return;
            }
            selections.launch.seed = crate::match_world::fresh_seed(selections.launch.seed);
        }
        let benchmark = mode == StartMode::Benchmark;
        if benchmark
            && !host::scenario_registration(&selections.launch.scenario)
                .is_some_and(|registration| registration.capabilities.benchmark)
        {
            window.set_launcher_error_text(
                "The selected scenario does not support benchmark mode.".into(),
            );
            return;
        }

        window.set_lobby_return_active(false);
        let save_needed = crate::apply_launcher_selections(&mut candidate, &selections);
        self.begin(
            selections.launch,
            candidate,
            selections.remote_seats,
            false,
            benchmark,
            save_needed,
            false,
        );
    }

    pub(crate) fn start_from_lobby(self: &Rc<Self>, request: crate::station_controls::LobbyLaunch) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        if window.get_install_fenced() || window.get_launcher_busy() {
            return;
        }
        window.set_launcher_error_text("".into());
        // If NES was requested by a guest who doesn't have the matching ROM yet,
        // take them straight to NES Options with the peer link ready.
        if let crate::station_controls::LobbyLaunch::Nes { rom_id } = &request
            && rom_id.is_empty()
        {
            window.set_stations_visible(false);
            window.set_sound_visible(false);
            window.set_launcher_visible(true);
            window.set_launcher_scenario("nes".into());
            crate::apply_scenario_metadata(&window, "nes");
            window.set_nes_linked(!window.get_nes_peer().is_empty());
            window.set_launcher_settings_visible(true);
            window.set_launcher_settings_focus_index(0);
            return;
        }
        let mut candidate = self.settings.read().unwrap().clone();
        let mut launch = crate::launch_from_settings(&candidate);
        launch.scenario = request.scenario_id().to_owned();
        let mut remote_seats: [Option<host::RemoteSeatSpec>;
            scenario_spacewars::MAX_SPACEWARS_SEATS] = std::array::from_fn(|_| None);
        let mut remote_auto_join = false;
        match request {
            crate::station_controls::LobbyLaunch::Spacewars { mode, seats, sides } => {
                candidate.spacewars.apply_match_mode(mode);
                candidate.spacewars.seat_sides = sides;
                let active = candidate.spacewars.active_seat_count();
                // Keep explicit custom clocks (Unlimited / 15 min), while using the #885
                // per-seat defaults when the saved clock is one of the standard defaults.
                if matches!(
                    candidate.spacewars_match.normalized().time_limit_seconds,
                    300 | 360 | 600
                ) {
                    candidate.spacewars_match.time_limit_seconds = match active {
                        2 => 600,
                        3 => 360,
                        _ => 300,
                    };
                }
                for (slot, raw) in seats.iter().enumerate().take(active) {
                    let controller = if let Some(spec) = crate::parse_remote_seat_label(raw) {
                        let c = spec
                            .bot
                            .unwrap_or(engine_common::SpacewarsController::Human);
                        remote_seats[slot] = Some(spec);
                        c
                    } else if let Ok(c) = crate::spacewars_controller_from_label(raw) {
                        c
                    } else {
                        continue;
                    };
                    match slot {
                        0 => candidate.spacewars.player_1_controller = controller,
                        1 => candidate.spacewars.player_2_controller = controller,
                        2 => candidate.spacewars.player_3_controller = controller,
                        3 => candidate.spacewars.player_4_controller = controller,
                        _ => {}
                    }
                }
                candidate.spacewars = candidate.spacewars.normalized();
                remote_auto_join = true;
            }
            crate::station_controls::LobbyLaunch::ScorchedEarth { p2 } => {
                if !p2.is_empty() {
                    remote_seats[1] = crate::parse_remote_seat_label(&p2);
                }
                remote_auto_join = true;
            }
            crate::station_controls::LobbyLaunch::Pizza => {
                remote_auto_join = true;
            }
            crate::station_controls::LobbyLaunch::Nes { rom_id } => {
                candidate.nes.selected_rom_id = Some(rom_id);
                let linked = !window.get_nes_peer().is_empty();
                window.set_nes_linked(linked);
                if linked {
                    candidate.nes.smb_player_mode = engine_common::NesSmbPlayerMode::Human;
                    candidate.creature_brains.nes_brain = None;
                }
            }
            crate::station_controls::LobbyLaunch::Chess => {}
        }
        window.set_lobby_return_active(true);
        window.set_stations_visible(false);
        self.begin(
            launch,
            candidate,
            remote_seats,
            remote_auto_join,
            false,
            false,
            false,
        );
    }

    pub(crate) fn start_automatic(self: &Rc<Self>, activity: &crate::autostart::Activity) {
        let crate::autostart::ActivityTarget::Scenario(scenario) = activity.target else {
            return;
        };
        let Some(window) = self.window.upgrade() else {
            return;
        };
        if window.get_install_fenced()
            || window.get_launcher_busy()
            || !window.get_launcher_visible()
        {
            return;
        }
        window.set_launcher_error_text("".into());
        let mut effective = self.settings.read().unwrap().clone();
        let mut launch = crate::launch_from_settings(&effective);
        apply_automatic_overrides(activity, scenario, &mut launch, &mut effective);
        window.set_lobby_return_active(false);
        self.begin(
            launch,
            effective,
            std::array::from_fn(|_| None),
            false,
            false,
            false,
            true,
        );
    }

    pub(crate) fn cancel_automatic(&self) {
        if self.pending.borrow().as_ref().is_some_and(|p| p.automatic) {
            self.timer.stop();
            self.pending.borrow_mut().take();
            if let Some(window) = self.window.upgrade() {
                window.set_launcher_busy(false);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn begin(
        self: &Rc<Self>,
        launch: EffectiveLaunch,
        candidate: Settings,
        remote_seats: [Option<host::RemoteSeatSpec>; scenario_spacewars::MAX_SPACEWARS_SEATS],
        remote_auto_join: bool,
        benchmark: bool,
        save_needed: bool,
        automatic: bool,
    ) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let catalog = self.catalog.borrow().clone();
        tracing::info!(
            scenario = launch.scenario,
            seed = launch.seed,
            automatic,
            benchmark,
            save_needed,
            "launcher operation started."
        );
        let (sender, receiver) = mpsc::channel();
        let started_at = Instant::now();
        let pending = PendingLaunch {
            automatic,
            receiver,
            launch: launch.clone(),
            settings: candidate.clone(),
            remote_seats,
            remote_auto_join,
            benchmark,
            started_at,
            stage: Stage::Preparing,
            timings: Timings::default(),
            ready: None,
        };
        self.input.borrow_mut().clear();
        window.set_launcher_busy(true);
        window.set_launcher_busy_title(format!("Opening {}", launch.scenario).into());
        pending.publish(&window, started_at, "busy");
        *self.pending.borrow_mut() = Some(pending);

        let writer = Arc::clone(&self.writer);
        let config_directory = self.config_directory.clone();
        // The worker owns snapshots, never UI objects or the shared settings
        // lock. Dropping a window must not join a thread stuck in filesystem I/O.
        if let Err(error) = std::thread::Builder::new()
            .name("spacewars-launch-io".into())
            .spawn(move || {
                prepare(
                    launch,
                    candidate,
                    save_needed,
                    catalog,
                    writer,
                    sender,
                    config_directory,
                );
            })
        {
            let pending = self.pending.borrow_mut().take().unwrap();
            self.finish(
                &window,
                pending,
                Err(format!("Could not prepare launch: {error}")),
            );
            return;
        }

        let weak = Rc::downgrade(self);
        self.timer
            .start(TimerMode::Repeated, POLL_INTERVAL, move || {
                if let Some(launcher) = weak.upgrade() {
                    launcher.poll(Instant::now());
                }
            });
    }

    fn poll(&self, now: Instant) {
        let Some(window) = self.window.upgrade() else {
            self.timer.stop();
            self.pending.borrow_mut().take();
            return;
        };
        let Some(mut pending) = self.pending.borrow_mut().take() else {
            return;
        };
        if let Some(asset) = pending.ready.take() {
            // Preparation yielded through the event loop with the Starting
            // stage visible. Scenario construction still requires the UI
            // thread; report its duration separately from storage work.
            let start = Instant::now();
            let result = crate::start_scenario_from_launch(
                &window,
                &pending.launch,
                pending.benchmark,
                host::BenchmarkConfiguration::default(),
                Rc::clone(&self.controls),
                Rc::clone(&self.input),
                pending.settings.clone(),
                asset,
                pending.remote_seats.clone(),
                pending.remote_auto_join,
            )
            .map_err(|error| error.to_string());
            pending.timings.start = start.elapsed();
            self.finish(&window, pending, result);
            return;
        }

        loop {
            match pending.receiver.try_recv() {
                Ok(PreparationMessage::Stage(stage)) => pending.stage = stage,
                Ok(PreparationMessage::SaveFinished(result, duration)) => {
                    pending.timings.save = duration;
                    if let Err(error) = result {
                        self.finish(
                            &window,
                            pending,
                            Err(format!("Could not save settings: {error}")),
                        );
                        return;
                    }
                    // A successful save stays committed even if the selected
                    // cartridge subsequently fails to load.
                    if !pending.automatic {
                        *self.settings.write().unwrap() = pending.settings.clone();
                    }
                }
                Ok(PreparationMessage::Ready(result, duration)) => {
                    pending.timings.load = duration;
                    match result {
                        Ok(asset) => {
                            pending.stage = Stage::Starting;
                            pending.ready = Some(asset);
                            break;
                        }
                        Err(error) => {
                            self.finish(&window, pending, Err(error));
                            return;
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.finish(
                        &window,
                        pending,
                        Err("Launch worker stopped unexpectedly.".into()),
                    );
                    return;
                }
            }
        }
        pending.publish(&window, now, "busy");
        *self.pending.borrow_mut() = Some(pending);
    }

    fn finish(&self, window: &MainWindow, pending: PendingLaunch, result: Result<Timer, String>) {
        self.timer.stop();
        self.input.borrow_mut().clear();
        let outcome = if result.is_ok() { "complete" } else { "failed" };
        pending.publish(window, Instant::now(), outcome);
        match result {
            Ok(timer) => {
                let mut slot = self.render_timer.borrow_mut();
                if let Some(previous) = slot.take() {
                    previous.stop();
                }
                self.controls.borrow_mut().clear();
                *slot = Some(timer);
                crate::hide_launcher_surfaces(window);
            }
            Err(error) => {
                window.invoke_art_end_trial();
                crate::clear_runtime_diagnostics(window);
                window.set_launcher_error_text(error.into());
            }
        }
        window.set_launcher_busy(false);
        tracing::info!(
            scenario = pending.launch.scenario,
            automatic = pending.automatic,
            outcome,
            elapsed_ms = pending.started_at.elapsed().as_millis() as u64,
            save_ms = pending.timings.save.as_millis() as u64,
            asset_ms = pending.timings.load.as_millis() as u64,
            start_ms = pending.timings.start.as_millis() as u64,
            "launcher operation finished."
        );
    }
}

fn prepare(
    launch: EffectiveLaunch,
    settings: Settings,
    save_needed: bool,
    catalog: crate::nes_roms::NesRomCatalog,
    writer: SaveSettings,
    sender: mpsc::Sender<PreparationMessage>,
    config_directory: Option<std::path::PathBuf>,
) {
    if save_needed {
        if sender
            .send(PreparationMessage::Stage(Stage::Saving))
            .is_err()
        {
            return;
        }
        let started = Instant::now();
        let result = writer(&settings);
        let failed = result.is_err();
        if sender
            .send(PreparationMessage::SaveFinished(result, started.elapsed()))
            .is_err()
            || failed
        {
            return;
        }
    }
    if launch.scenario == "nes"
        && sender
            .send(PreparationMessage::Stage(Stage::Loading))
            .is_err()
    {
        return;
    }
    let started = Instant::now();
    let result = crate::resolve_launch_asset(
        &launch,
        None,
        &settings,
        &catalog,
        config_directory.as_deref(),
    );
    let _ = sender.send(PreparationMessage::Ready(result, started.elapsed()));
}

fn apply_automatic_overrides(
    activity: &crate::autostart::Activity,
    scenario: &str,
    launch: &mut EffectiveLaunch,
    effective: &mut Settings,
) {
    launch.scenario = scenario.into();
    if scenario == "chess" {
        launch.seed = crate::match_world::fresh_seed(launch.seed);
        effective.chess.autostart_watch = true;
    }
    if activity.repeat_matches {
        launch.seed = crate::match_world::fresh_seed(launch.seed);
        if effective.spacewars.seat_count != 4 {
            effective
                .spacewars
                .apply_match_mode(engine_common::SpacewarsMatchMode::FourPlayerFfa);
        }
        effective.spacewars.player_1_controller =
            effective.spacewars.player_1_controller.automatic_bot();
        effective.spacewars.player_2_controller =
            effective.spacewars.player_2_controller.automatic_bot();
        effective.spacewars.player_3_controller =
            effective.spacewars.player_3_controller.automatic_bot();
        effective.spacewars.player_4_controller =
            effective.spacewars.player_4_controller.automatic_bot();
        effective.spacewars.autostart_single_view = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
    use slint::platform::{Key, Platform, PlatformError, WindowAdapter, WindowEvent};
    use spacewars_control::UiAction;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct TestPlatform;

    impl Platform for TestPlatform {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
            Ok(MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer))
        }
    }

    struct Harness {
        window: MainWindow,
        settings_writer: crate::settings_writer::SettingsWriter,
        launcher: Rc<Launcher>,
        _directory: tempfile::TempDir,
    }

    impl Harness {
        fn new(writer: SaveSettings) -> Self {
            slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
            let window = MainWindow::new().unwrap();
            window
                .window()
                .set_size(slint::LogicalSize::new(800.0, 480.0));
            let directory = tempfile::tempdir().unwrap();
            let settings = Arc::new(RwLock::new(Settings::default()));
            let catalog = Rc::new(RefCell::new(crate::nes_roms::NesRomCatalog::new(
                directory.path(),
            )));
            let (input, _) = input::new_shared_input();
            crate::install_ui_navigation(&window);
            crate::install_keyboard_navigation(&window, Rc::clone(&input));
            let settings_writer =
                crate::settings_writer::SettingsWriter::new(directory.path().join("settings.toml"))
                    .unwrap();
            let controls = host::new_scenario_controls();
            // The Clock's settings pages change their rows through these, as
            // in the app.
            crate::clock_controls::install(
                &window,
                Rc::clone(&controls),
                Arc::clone(&settings),
                settings_writer.clone(),
            );
            let mut launcher = Launcher::new(
                &window,
                Rc::new(RefCell::new(None)),
                controls,
                input,
                settings,
                catalog,
                settings_writer.clone(),
            );
            Rc::get_mut(&mut launcher).unwrap().writer = writer;
            let start = Rc::clone(&launcher);
            window.on_launcher_start_game(move || start.start(StartMode::SelectedWorld));
            let harness = Self {
                window,
                launcher,
                settings_writer,
                _directory: directory,
            };
            harness.show_menu();
            harness.window.set_launcher_scenario("falling".into());
            harness.window.show().unwrap();
            harness
        }

        fn show_menu(&self) {
            let settings = self.launcher.settings.read().unwrap().clone();
            crate::show_launcher(
                &self.window,
                &crate::launch_from_settings(&settings),
                &self.launcher.settings,
                &self.settings_writer,
                &self.launcher.catalog,
            );
        }

        fn wait_for(&self, condition: impl Fn() -> bool) {
            // This is only a deadlock guard. Tests hold/release the worker with
            // channels and assert states, never storage speed or timer jitter.
            let deadline = Instant::now() + Duration::from_secs(10);
            while !condition() {
                assert!(
                    Instant::now() < deadline,
                    "launch failed to reach expected state: {}",
                    self.window.get_launcher_diagnostics()
                );
                self.launcher.poll(Instant::now());
                std::thread::yield_now();
            }
        }
    }

    #[test]
    fn clock_settings_start_on_their_top_page_after_a_change_of_scenario_or_a_run() {
        use crate::clock_menu::{self, Page};
        let harness = Harness::new(Arc::new(|_| Ok(())));
        let window = &harness.window;
        harness.launcher.settings.write().unwrap().launch.scenario = "clock".into();
        harness.show_menu();
        let menu = clock_menu::Menu::Launcher;
        let at = || (clock_menu::page(window), menu.focus(window));
        // F1 leaves Scenario Settings for the launcher's Controls and keeps
        // the page, here Events with Duck focused.
        let leave_on_duck = || {
            window.set_launcher_settings_visible(true);
            clock_menu::show(window, menu, Page::Events, Some("duck"));
            let duck_focus = menu.focus(window);
            assert!(duck_focus > 0);
            window.invoke_ui_action(UiAction::Controls.code());
            assert!(window.get_launcher_controls_visible());
            assert!(!window.get_launcher_settings_visible());
            let (page, focus) = at();
            assert_eq!(page, Page::Events);
            assert_eq!(clock_menu::row(window, menu, focus).unwrap().id, "duck");
            window.set_launcher_controls_visible(false);
        };

        leave_on_duck();
        crate::cycle_launcher_scenario(window, 1);
        assert_ne!(window.get_launcher_scenario(), "clock");
        crate::cycle_launcher_scenario(window, -1);
        assert_eq!(window.get_launcher_scenario(), "clock");
        assert_eq!(at(), (Page::Top, 0));

        // The launcher showing again, as it does after a run.
        leave_on_duck();
        harness.show_menu();
        assert_eq!(at(), (Page::Top, 0));
    }

    fn assert_clock_is_raster(window: &MainWindow) {
        assert!(window.get_launcher_error_text().is_empty());
        assert!(window.get_raster_visible());
        let pixels = window.get_raster_frame().to_rgb8().unwrap();
        // Verify actual Clock content, not just a responsive host or HUD.
        assert!(
            pixels
                .as_slice()
                .iter()
                .filter(|pixel| pixel.g > 100 && pixel.b > 100)
                .count()
                > 100
        );
    }

    #[test]
    fn automatic_clock_launches_raster_without_saving_autostart_overrides() {
        let harness = Harness::new(Arc::new(|_| {
            panic!("automatic launch must not save settings")
        }));
        harness
            .launcher
            .start_automatic(&crate::autostart::Activity {
                id: "clock",
                label: "Clock",
                target: crate::autostart::ActivityTarget::Scenario("clock"),
                repeat_matches: false,
            });
        harness.wait_for(|| !harness.window.get_launcher_busy());
        assert_clock_is_raster(&harness.window);
    }

    #[test]
    fn direct_clock_launch_renders_raster_frame() {
        let harness = Harness::new(Arc::new(|_| Ok(())));
        let settings = harness.launcher.settings.read().unwrap().clone();
        let mut launch = crate::launch_from_settings(&settings);
        launch.scenario = "clock".into();
        let timer = crate::start_scenario_from_launch(
            &harness.window,
            &launch,
            false,
            host::BenchmarkConfiguration::default(),
            Rc::clone(&harness.launcher.controls),
            Rc::clone(&harness.launcher.input),
            settings,
            ScenarioAsset::None,
            std::array::from_fn(|_| None),
            false,
        )
        .unwrap();
        assert_clock_is_raster(&harness.window);
        timer.stop();
    }

    #[test]
    fn blocked_save_keeps_ui_drawable_and_ignores_duplicate_keyboard_touch_and_menu_input() {
        let (entered, entry) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let gate = Mutex::new(gate);
        let calls = Arc::new(AtomicUsize::new(0));
        let writes = Arc::clone(&calls);
        let harness = Harness::new(Arc::new(move |_| {
            writes.fetch_add(1, Ordering::SeqCst);
            entered.send(()).unwrap();
            gate.lock()
                .unwrap()
                .recv()
                .map_err(|error| error.to_string())
        }));
        let window = &harness.window;
        window.set_launcher_focus_index(1);
        window.invoke_launcher_start_game();
        assert!(window.get_launcher_busy());
        entry.recv_timeout(Duration::from_secs(10)).unwrap();
        harness.launcher.poll(Instant::now());
        assert_eq!(window.get_launcher_busy_stage(), "saving_settings");
        assert_ne!(
            harness.launcher.settings.read().unwrap().launch.scenario,
            "falling"
        );
        // A blocked worker must not hold the shared settings lock either.
        assert!(harness.launcher.settings.try_write().is_ok());

        window.invoke_launcher_start_game();
        harness.launcher.start(StartMode::Benchmark);
        window.invoke_ui_action(0); // Up: would change the focused menu row.
        window.invoke_keyboard_action(1, false); // Down.
        for text in [Key::DownArrow, Key::Return, Key::Escape] {
            window
                .window()
                .dispatch_event(WindowEvent::KeyPressed { text: text.into() });
            window
                .window()
                .dispatch_event(WindowEvent::KeyReleased { text: text.into() });
        }
        // The Start Game button is underneath the modal.
        let position = slint::LogicalPosition::new(400.0, 278.0);
        window.window().dispatch_event(WindowEvent::PointerPressed {
            position,
            button: slint::platform::PointerEventButton::Left,
        });
        window
            .window()
            .dispatch_event(WindowEvent::PointerReleased {
                position,
                button: slint::platform::PointerEventButton::Left,
            });
        assert_eq!(window.get_launcher_focus_index(), 1);
        assert!(!harness.launcher.input.borrow_mut().take_pause_requested());
        assert!(!harness.launcher.input.borrow_mut().take_back_requested());
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        let started = harness
            .launcher
            .pending
            .borrow()
            .as_ref()
            .unwrap()
            .started_at;
        harness
            .launcher
            .poll(started + Duration::from_millis(12_400));
        assert_eq!(window.get_launcher_busy_elapsed(), "12.4 s");
        let progress = window.get_launcher_busy_progress();
        let first = window.window().take_snapshot().unwrap();
        harness
            .launcher
            .poll(started + Duration::from_millis(12_700));
        assert_ne!(window.get_launcher_busy_progress(), progress);
        let second = window.window().take_snapshot().unwrap();
        assert_eq!((second.width(), second.height()), (800, 480));
        assert_ne!(
            first.as_bytes(),
            second.as_bytes(),
            "busy indicator must visibly update"
        );
        assert!(
            window
                .get_launcher_diagnostics()
                .contains("launch_elapsed_ms=12700")
        );
        if let Some(path) = std::env::var_os("SPACEWARS_TEST_BUSY_SCREENSHOT") {
            let file = std::fs::File::create(path).unwrap();
            let mut encoder = png::Encoder::new(file, second.width(), second.height());
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(second.as_bytes())
                .unwrap();
        }

        release.send(()).unwrap();
        harness.wait_for(|| window.get_launcher_busy_stage() == "starting_scenario");
        assert!(
            window.get_launcher_busy(),
            "Starting stage must get an event-loop turn"
        );
        assert_eq!(
            harness.launcher.settings.read().unwrap().launch.scenario,
            "falling"
        );
        assert!(harness.launcher.render_timer.borrow().is_none());
        harness.wait_for(|| !window.get_launcher_busy());
        assert!(!window.get_launcher_visible());
        assert!(harness.launcher.render_timer.borrow().is_some());
        assert!(
            window
                .get_launcher_diagnostics()
                .contains("launch_state=complete")
        );
        assert!(
            window
                .get_runtime_diagnostics()
                .contains("scenario=falling")
        );
    }

    #[test]
    fn failed_save_leaves_settings_unchanged_and_retry_really_saves() {
        let calls = Arc::new(AtomicUsize::new(0));
        let writes = Arc::clone(&calls);
        let harness = Harness::new(Arc::new(move |_| {
            if writes.fetch_add(1, Ordering::SeqCst) == 0 {
                Err("test storage failure".into())
            } else {
                Ok(())
            }
        }));
        let window = &harness.window;
        let original = harness
            .launcher
            .settings
            .read()
            .unwrap()
            .launch
            .scenario
            .clone();
        window.invoke_launcher_start_game();
        harness.wait_for(|| !window.get_launcher_busy());
        assert!(window.get_launcher_visible());
        assert_eq!(
            window.get_launcher_error_text(),
            "Could not save settings: test storage failure"
        );
        assert_eq!(
            harness.launcher.settings.read().unwrap().launch.scenario,
            original
        );
        assert!(
            window
                .get_launcher_diagnostics()
                .contains("launch_state=failed")
        );
        assert!(harness.launcher.render_timer.borrow().is_none());

        window.invoke_launcher_start_game();
        assert!(window.get_launcher_error_text().is_empty());
        harness.wait_for(|| !window.get_launcher_busy());
        assert!(!window.get_launcher_visible());
        assert_eq!(
            harness.launcher.settings.read().unwrap().launch.scenario,
            "falling"
        );
        assert_eq!(calls.load(Ordering::SeqCst), 2);

        // Returning and opening unchanged settings does not rewrite storage.
        harness
            .launcher
            .render_timer
            .borrow_mut()
            .take()
            .unwrap()
            .stop();
        harness.show_menu();
        window.invoke_launcher_start_game();
        assert!(window.get_launcher_busy());
        harness.wait_for(|| !window.get_launcher_busy());
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert!(
            window
                .get_launcher_diagnostics()
                .contains("launch_save_ms=0")
        );
    }

    #[test]
    fn new_world_save_failure_preserves_the_seed_and_retry_publishes_the_saved_world() {
        let snapshots = Arc::new(Mutex::new(Vec::<Settings>::new()));
        let saved = Arc::clone(&snapshots);
        let harness = Harness::new(Arc::new(move |settings| {
            let mut saved = saved.lock().unwrap();
            saved.push(settings.clone());
            if saved.len() == 1 {
                Err("test new-world save failure".into())
            } else {
                Ok(())
            }
        }));
        harness.window.set_launcher_scenario("spacewars".into());
        let original_seed = harness.launcher.settings.read().unwrap().launch.seed;

        harness.launcher.start(StartMode::NewMatch);
        harness.launcher.start(StartMode::NewMatch);
        harness.wait_for(|| !harness.window.get_launcher_busy());
        assert!(harness.window.get_launcher_visible());
        assert!(harness.launcher.render_timer.borrow().is_none());
        assert_eq!(snapshots.lock().unwrap().len(), 1);
        assert_ne!(snapshots.lock().unwrap()[0].launch.seed, original_seed);
        assert_eq!(
            harness.launcher.settings.read().unwrap().launch.seed,
            original_seed
        );
        assert_eq!(
            harness.window.get_launcher_seed_text(),
            original_seed.to_string()
        );

        harness.launcher.start(StartMode::NewMatch);
        harness.wait_for(|| !harness.window.get_launcher_busy());
        assert!(!harness.window.get_launcher_visible());
        assert!(harness.window.get_launcher_error_text().is_empty());
        let new_seed = harness.launcher.settings.read().unwrap().launch.seed;
        assert_ne!(new_seed, original_seed);
        assert_eq!(snapshots.lock().unwrap().len(), 2);
        assert_eq!(snapshots.lock().unwrap()[1].launch.seed, new_seed);
        assert_eq!(
            harness.window.get_launcher_seed_text(),
            new_seed.to_string()
        );

        harness
            .launcher
            .render_timer
            .borrow_mut()
            .take()
            .unwrap()
            .stop();
        harness.show_menu();
        harness.launcher.start(StartMode::SelectedWorld);
        harness.wait_for(|| !harness.window.get_launcher_busy());
        assert_eq!(
            harness.window.get_launcher_seed_text(),
            new_seed.to_string()
        );
        assert_eq!(snapshots.lock().unwrap().len(), 2);
    }

    #[test]
    fn asset_failure_returns_to_menu_after_committing_successful_save() {
        let harness = Harness::new(Arc::new(|_| Ok(())));
        let window = &harness.window;
        window.set_launcher_scenario("nes".into());
        window.invoke_launcher_start_game();
        harness.wait_for(|| !window.get_launcher_busy());
        assert!(window.get_launcher_visible());
        assert!(!window.get_launcher_error_text().is_empty());
        assert_eq!(
            harness.launcher.settings.read().unwrap().launch.scenario,
            "nes"
        );
        assert_eq!(window.get_launcher_busy_stage(), "loading_cartridge");
        assert!(
            window
                .get_launcher_diagnostics()
                .contains("launch_state=failed")
        );
        assert!(harness.launcher.render_timer.borrow().is_none());
    }

    #[test]
    fn automatic_spacewars_uses_four_bots_and_single_view_without_mutating_saved_settings() {
        use engine_common::{SpacewarsController, SpacewarsMatchMode};

        let activity = crate::autostart::activity("spacewars-bots").unwrap();

        // Default 1v1 human settings upgrade to 4P FFA with 4 bots and single view.
        let mut default_effective = Settings::default();
        let mut launch = crate::launch_from_settings(&default_effective);
        let original_seed = launch.seed;
        apply_automatic_overrides(activity, "spacewars", &mut launch, &mut default_effective);
        assert_eq!(launch.scenario, "spacewars");
        assert_ne!(launch.seed, original_seed);
        assert_eq!(default_effective.spacewars.seat_count, 4);
        assert_eq!(default_effective.spacewars.seat_sides, [1, 2, 3, 4]);
        assert_eq!(
            default_effective.spacewars.player_1_controller,
            SpacewarsController::RuleBot
        );
        assert_eq!(
            default_effective.spacewars.player_2_controller,
            SpacewarsController::RuleBot
        );
        assert_eq!(
            default_effective.spacewars.player_3_controller,
            SpacewarsController::ValueBot
        );
        assert_eq!(
            default_effective.spacewars.player_4_controller,
            SpacewarsController::ValueBot
        );
        assert!(default_effective.spacewars.autostart_single_view);

        // Saved 3P FFA also expands to 4 bots in 4P FFA.
        let mut three_player = Settings::default();
        three_player
            .spacewars
            .apply_match_mode(SpacewarsMatchMode::ThreePlayerFfa);
        let mut launch = crate::launch_from_settings(&three_player);
        apply_automatic_overrides(activity, "spacewars", &mut launch, &mut three_player);
        assert_eq!(three_player.spacewars.seat_count, 4);
        assert_eq!(three_player.spacewars.seat_sides, [1, 2, 3, 4]);
        assert!(three_player.spacewars.autostart_single_view);

        // Saved 2v2 Teams keeps its team sides while filling human seats with bots.
        let mut two_v_two = Settings::default();
        two_v_two
            .spacewars
            .apply_match_mode(SpacewarsMatchMode::TwoVsTwo);
        two_v_two.spacewars.player_1_controller = SpacewarsController::Human;
        two_v_two.spacewars.player_2_controller = SpacewarsController::PlannerBot;
        two_v_two.spacewars.player_3_controller = SpacewarsController::RecoveryBot;
        two_v_two.spacewars.player_4_controller = SpacewarsController::Human;
        let mut launch = crate::launch_from_settings(&two_v_two);
        apply_automatic_overrides(activity, "spacewars", &mut launch, &mut two_v_two);
        assert_eq!(two_v_two.spacewars.seat_count, 4);
        assert_eq!(two_v_two.spacewars.seat_sides, [1, 1, 2, 2]);
        assert_eq!(
            two_v_two.spacewars.player_1_controller,
            SpacewarsController::RuleBot
        );
        assert_eq!(
            two_v_two.spacewars.player_2_controller,
            SpacewarsController::PlannerBot
        );
        assert_eq!(
            two_v_two.spacewars.player_3_controller,
            SpacewarsController::RecoveryBot
        );
        assert_eq!(
            two_v_two.spacewars.player_4_controller,
            SpacewarsController::RuleBot
        );
        assert!(two_v_two.spacewars.autostart_single_view);

        // Launching via Launcher::start_automatic must neither save nor mutate canonical settings.
        let harness = Harness::new(Arc::new(|_| {
            panic!("automatic launch must not save settings")
        }));
        let before = harness.launcher.settings.read().unwrap().spacewars.clone();
        harness.launcher.start_automatic(activity);
        harness.wait_for(|| !harness.window.get_launcher_busy());
        assert!(harness.window.get_launcher_error_text().is_empty());
        assert!(!harness.window.get_launcher_visible());
        assert_eq!(harness.launcher.settings.read().unwrap().spacewars, before);
        if let Some(timer) = harness.launcher.render_timer.borrow_mut().take() {
            timer.stop();
        }
    }
}
