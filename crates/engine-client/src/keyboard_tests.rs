//! Exercise real Slint key dispatch without a Winit adapter, as on LinuxKMS.
use super::*;
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Key, Platform, PlatformError, WindowAdapter, WindowEvent};
use std::cell::Cell;
use std::time::Duration;

struct TestPlatform;

mod brain_assemblies;
mod duck_training;
mod training_history;

#[test]
fn training_replays_keep_results_identical_and_support_pinning_speed_and_navigation() {
    use engine_agent::training_job::{JobSpec, JobState, Recipe, TrainingManager};
    slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
    let window = MainWindow::new().unwrap();
    let wait = |predicate: &dyn Fn() -> bool| {
        // Both complete training runs and validation use this bounded wait.
        // Shared CI runner speed must not decide checkpoint-equivalence checks.
        let deadline = std::time::Instant::now() + Duration::from_secs(60);
        while !predicate() {
            assert!(
                std::time::Instant::now() < deadline,
                "training preview timed out: {}",
                window.get_training_snapshot()
            );
            std::thread::sleep(Duration::from_millis(2));
            slint::platform::update_timers_and_animations();
        }
    };
    window
        .window()
        .set_size(slint::LogicalSize::new(800.0, 480.0));
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("observed");
    let runtime = training_controls::install(&window, root.clone()).unwrap();
    install_ui_navigation(&window);
    install_keyboard_navigation(
        &window,
        Rc::new(RefCell::new(input::ClientInput::default())),
    );
    window.set_launcher_visible(true);
    window.show().unwrap();
    wait(&|| window.get_training_status_code() == "ready");
    assert!(ui_activation::activate(&window, "launcher.training"));
    window.set_training_recipe(1);
    window.set_training_population(8);
    window.set_training_generations(4);
    window.set_training_seed(21);
    training_controls::publish_setup(&window);
    assert!(ui_activation::activate(&window, "training.start"));
    wait(&|| window.get_training_can_pause());
    // Real keyboard dispatch reaches Current, leaving job-control focus intact.
    window.set_training_focus(5);
    key(&window, Key::Return);
    assert_eq!(window.get_training_preview_mode(), 1);
    wait(&|| !window.get_training_preview_id().is_empty());
    assert!(
        window
            .get_training_preview_label()
            .starts_with("Replay · Sample")
    );
    assert!(ui_activation::activate(&window, "training.pause"));
    wait(&|| window.get_training_status_code() == "paused");
    assert!(ui_activation::activate(&window, "training.preview.follow"));
    assert!(!window.get_training_preview_follow());
    let pinned = window.get_training_preview_id();
    wait(&|| window.get_training_preview_tick() >= 20);
    for _ in 0..3 {
        assert!(ui_activation::activate(&window, "training.preview.speed"));
    }
    assert_eq!(window.get_training_preview_speed_label(), "Still");
    let frozen = window.get_training_preview_tick();
    let until = std::time::Instant::now() + Duration::from_millis(170);
    wait(&|| std::time::Instant::now() >= until);
    assert_eq!(window.get_training_preview_tick(), frozen);
    assert!(ui_activation::activate(&window, "training.resume"));
    key(&window, Key::Escape);
    assert!(!window.get_training_visible());
    wait(&|| window.get_training_status_code() == "completed");
    assert!(ui_activation::activate(&window, "launcher.training"));
    assert_eq!(window.get_training_preview_id(), pinned);
    assert!(ui_activation::activate(&window, "training.preview.best"));
    wait(&|| {
        window
            .get_training_preview_label()
            .starts_with("Replay · Best")
    });
    let completed: serde_json::Value =
        serde_json::from_str(&window.get_training_snapshot()).unwrap();
    assert_eq!(
        window.get_training_preview_id().as_str(),
        completed["best_id"].as_str().unwrap()
    );
    assert_eq!(completed["validation"].as_array().unwrap().len(), 2);
    assert!(
        window
            .get_training_validation()
            .contains("Outside selection")
    );
    // Unobserved control performs exactly the same selection and validation.
    let control_root = directory.path().join("control");
    let control = TrainingManager::new(control_root.clone()).unwrap();
    wait(&|| control.control().snapshot().state == JobState::Ready);
    control
        .control()
        .start(JobSpec {
            recipe: Recipe::MixedArrival,
            seed: 21,
            population: 8,
            generations: 4,
            initial_genomes: None,
        })
        .unwrap();
    wait(&|| control.control().snapshot().state == JobState::Completed);
    let load = |path: &std::path::Path, id: &str| -> serde_json::Value {
        serde_json::from_slice(&std::fs::read(path.join(format!("{id}.json"))).unwrap()).unwrap()
    };
    let observed = load(&root, completed["run_id"].as_str().unwrap());
    let unobserved = load(
        &control_root,
        control.control().snapshot().run_id.as_ref().unwrap(),
    );
    assert_eq!(
        observed["job"]["checkpoint"],
        unobserved["job"]["checkpoint"]
    );
    assert_eq!(
        observed["job"]["validation"],
        unobserved["job"]["validation"]
    );
    // All five replay controls are reachable through actual touch at 1×.
    for (width, height) in [(800, 480), (1024, 768), (480, 800)] {
        window
            .window()
            .set_size(slint::LogicalSize::new(width as f32, height as f32));
        slint::platform::update_timers_and_animations();
        window.window().take_snapshot().unwrap();
        let page_width = (width as f32 - 32.0).min(760.0);
        let page_height = (height as f32 - 24.0).min(520.0);
        let body = page_width - 48.0;
        let y = (height as f32 - page_height) / 2.0 + 84.0 + 62.0 + 18.0;
        let x = |i: f32| {
            (width as f32 - page_width) / 2.0 + 24.0 + i * (body + 6.0) / 5.0 + (body - 24.0) / 10.0
        };
        for mode in 0..3 {
            click(&window, x(mode as f32), y);
            assert_eq!(window.get_training_preview_mode(), mode);
            if mode == 2 {
                wait(&|| {
                    window
                        .get_training_preview_label()
                        .starts_with("Replay · Best")
                });
            }
        }
        let speed = window.get_training_preview_speed();
        click(&window, x(3.0), y);
        assert_eq!(window.get_training_preview_speed(), (speed + 1) % 4);
        let follow = window.get_training_preview_follow();
        click(&window, x(4.0), y);
        assert_ne!(window.get_training_preview_follow(), follow);
        // Freeze a useful mid-flight frame for consistent rendered evidence.
        while window.get_training_preview_speed() != 2 {
            window.invoke_training_command("training.preview.speed".into());
        }
        wait(&|| window.get_training_preview_tick() >= 60);
        window.invoke_training_command("training.preview.speed".into());
        if let Some(output) = std::env::var_os("SPACEWARS_PREVIEW_ARTIFACTS") {
            let output = std::path::PathBuf::from(output);
            std::fs::create_dir_all(&output).unwrap();
            for (id, name) in [
                ("training.preview.best", "best-replay"),
                ("training.preview.progress", "validated-progress"),
            ] {
                window.invoke_training_command(id.into());
                slint::platform::update_timers_and_animations();
                if name == "best-replay" {
                    wait(&|| {
                        window.get_training_preview_image().size().width
                            == window.get_training_preview_width() as u32
                            && window.get_training_preview_image().size().height
                                == window.get_training_preview_height() as u32
                    });
                }
                let pixels = window.window().take_snapshot().unwrap();
                let file =
                    std::fs::File::create(output.join(format!("{name}-{width}x{height}.png")))
                        .unwrap();
                let mut encoder = png::Encoder::new(file, pixels.width(), pixels.height());
                encoder.set_color(png::ColorType::Rgba);
                encoder.set_depth(png::BitDepth::Eight);
                encoder
                    .write_header()
                    .unwrap()
                    .write_image_data(pixels.as_bytes())
                    .unwrap();
            }
        }
    }
    // A new run must clear old replay identity, including replies in flight.
    assert!(ui_activation::activate(&window, "training.new"));
    window.set_training_seed(22);
    assert!(ui_activation::activate(&window, "training.start"));
    wait(&|| window.get_training_can_pause());
    assert!(ui_activation::activate(&window, "training.preview.best"));
    wait(&|| window.get_training_preview_id().is_empty());
    drop(runtime); // joins both workers with the view still open
}

#[test]
fn clock_generation_selector_wraps_and_starts_a_long_run() {
    // Warm the cached executable hash before timed UI waits; hashing a ~1 GiB
    // unstripped debug test binary can otherwise exceed the startup deadline.
    let _ = engine_agent::evolution::runtime_id().unwrap();
    slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
    let window = MainWindow::new().unwrap();
    window
        .window()
        .set_size(slint::LogicalSize::new(800., 480.));
    let directory = tempfile::tempdir().unwrap();
    // One course per generation keeps the single generation this selector test
    // waits on short even on a single-core runner.
    let _job = training_controls::install_with_duck_cases(&window, directory.path().to_owned(), 1)
        .unwrap();
    install_ui_navigation(&window);
    window.set_launcher_visible(true);
    window.show().unwrap();
    pump_worker_until(&window, || window.get_training_can_start());
    let activate = |id| assert!(ui_activation::activate(&window, id), "{id}");
    activate("launcher.training");

    // Ship runs still wrap at their supported limit of 64.
    activate("training.generations.next");
    assert_eq!(window.get_training_generations(), 64);
    activate("training.generations.next");
    assert_eq!(window.get_training_generations(), 1);
    for _ in 0..7 {
        activate("training.recipe.previous");
        if window.get_training_recipe() == crate::duck_training::RECIPE {
            break;
        }
    }
    assert_eq!(window.get_training_recipe(), crate::duck_training::RECIPE);
    assert_eq!(window.get_training_generations(), 8);
    // A Clock run starts from Auto-start's population, and the arrows step from it.
    assert_eq!(window.get_training_population(), 50);
    activate("training.population.next");
    assert_eq!(window.get_training_population(), 64);
    activate("training.population.previous");
    assert_eq!(window.get_training_population(), 50);
    // Three genomes fit the default tournament size while keeping the waited
    // generation short.
    window.set_training_population(3);

    window.set_training_focus(2);
    training_controls::handle_action(&window, UiAction::Left);
    activate("training.generations.previous");
    assert_eq!(window.get_training_generations(), 1);
    window.window().take_snapshot().unwrap();
    click(&window, 280., 222.);
    assert_eq!(window.get_training_generations(), 100_000);
    training_controls::handle_action(&window, UiAction::Right);
    assert_eq!(window.get_training_generations(), 1);
    activate("training.generations.previous");
    activate("training.start");
    pump_worker_for(&window, Duration::from_secs(60), || {
        window.get_training_can_stop()
    });
    activate("training.stop");
    // Stop takes effect when the generation in progress has been scored, and
    // the first generation also re-checks its winner on the validation courses.
    // That takes minutes on a shared runner, so the wait only catches a run
    // that doesn't stop.
    pump_worker_for(&window, Duration::from_secs(600), || {
        window.get_training_status_code() == "stopped"
    });
    let snapshot: serde_json::Value =
        serde_json::from_str(&window.get_training_snapshot()).unwrap();
    let dir = std::path::Path::new(snapshot["run_dir"].as_str().unwrap());
    assert_eq!(
        engine_agent::trainer::Trainer::read_config(dir)
            .unwrap()
            .generations,
        100_000
    );
}

#[test]
fn training_keyboard_touch_and_control_ids_manage_a_job_independently_of_navigation() {
    slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
    let window = MainWindow::new().unwrap();
    window
        .window()
        .set_size(slint::LogicalSize::new(800.0, 480.0));
    let directory = tempfile::tempdir().unwrap();
    let runtime = training_controls::install(&window, directory.path().join("training")).unwrap();
    install_ui_navigation(&window);
    install_keyboard_navigation(
        &window,
        Rc::new(RefCell::new(input::ClientInput::default())),
    );
    window.set_launcher_visible(true);
    window.show().unwrap();
    pump_worker_until(&window, || window.get_training_status_code() == "ready");
    window.set_launcher_focus_index(4);
    key(&window, Key::RightArrow);
    assert_eq!(window.get_launcher_focus_index(), 7);
    key(&window, Key::Return);
    assert!(window.get_training_visible());
    assert!(window.get_training_setup());
    // Touch selects the mixed recipe through the same callback as control IDs.
    window.window().take_snapshot().unwrap();
    click(&window, 728.0, 118.0);
    assert_eq!(window.get_training_recipe(), 1);
    for id in [
        "training.population.previous",
        "training.population.previous",
        "training.generations.previous",
        "training.generations.previous",
    ] {
        assert!(ui_activation::activate(&window, id));
    }
    assert_eq!(window.get_training_population(), 8);
    assert_eq!(window.get_training_generations(), 8);
    assert_eq!(window.get_training_worker_label(), "Auto 75%");
    window.set_training_focus(9);
    key(&window, Key::RightArrow);
    assert_eq!(window.get_training_worker_label(), "Auto 90%");
    key(&window, Key::Return);
    assert_eq!(window.get_training_worker_label(), "Fixed 1");
    assert!(ui_activation::activate(&window, "training.start"));
    pump_worker_until(&window, || window.get_training_can_pause());
    assert!(window.get_training_active());
    assert!(!window.get_training_setup());
    assert!(!ui_activation::activate(&window, "training.start"));
    window.set_training_focus(0);
    key(&window, Key::Return);
    pump_worker_until(&window, || window.get_training_status_code() == "paused");
    assert!(!window.get_training_active());
    let before: serde_json::Value = serde_json::from_str(&window.get_training_snapshot()).unwrap();
    assert_eq!(before["evaluated_candidates"], before["saved_candidates"]);
    assert_eq!(before["workers"]["config"]["mode"], "fixed");
    assert!(ui_activation::activate(
        &window,
        "training.workers.previous"
    ));
    assert_eq!(window.get_training_worker_label(), "Auto 90%");
    assert!(ui_activation::activate(&window, "training.resume"));
    key(&window, Key::Escape);
    assert!(!window.get_training_visible());
    assert!(window.get_training_active());
    pump_worker_until(&window, || {
        let after: serde_json::Value =
            serde_json::from_str(&window.get_training_snapshot()).unwrap();
        after["evaluated_candidates"].as_u64() > before["evaluated_candidates"].as_u64()
    });
    assert!(ui_activation::activate(&window, "launcher.training"));
    assert!(!window.get_training_setup());
    assert!(ui_activation::activate(&window, "training.stop"));
    pump_worker_until(&window, || window.get_training_status_code() == "stopped");
    let stopped = window.get_training_snapshot();
    drop(runtime);
    let restored = training_controls::install(&window, directory.path().join("training")).unwrap();
    pump_worker_until(&window, || window.get_training_status_code() == "paused");
    let restored_snapshot: serde_json::Value =
        serde_json::from_str(&window.get_training_snapshot()).unwrap();
    let stopped_snapshot: serde_json::Value = serde_json::from_str(&stopped).unwrap();
    assert_eq!(restored_snapshot["run_id"], stopped_snapshot["run_id"]);
    assert_eq!(
        restored_snapshot["saved_candidates"],
        stopped_snapshot["saved_candidates"]
    );
    // Starting another run preserves the stopped run and exports the new winner.
    assert!(ui_activation::activate(&window, "training.new"));
    window.set_training_recipe(0);
    window.set_training_generations(1);
    training_controls::publish_setup(&window);
    assert!(ui_activation::activate(&window, "training.start"));
    pump_worker_until(&window, || window.get_training_status_code() == "completed");
    assert!(!window.get_training_active());
    let completed: serde_json::Value =
        serde_json::from_str(&window.get_training_snapshot()).unwrap();
    assert_eq!(completed["evaluated_candidates"], 8);
    assert_eq!(completed["saved_candidates"], 8);
    assert_eq!(completed["evaluated_episodes"], 32);
    let id = completed["run_id"].as_str().unwrap();
    assert_ne!(completed["run_id"], restored_snapshot["run_id"]);
    let old_id = restored_snapshot["run_id"].as_str().unwrap();
    assert!(
        directory
            .path()
            .join(format!("training/{old_id}.json"))
            .is_file()
    );
    let genome = serde_json::from_slice(
        &std::fs::read(directory.path().join(format!("training/{id}.best.json"))).unwrap(),
    )
    .unwrap();
    let model = spacewars_ai::model::DenseModel::new(genome).unwrap();
    assert_eq!(model.id(), completed["best_id"].as_str().unwrap());
    drop(restored);
    let _completed_runtime =
        training_controls::install(&window, directory.path().join("training")).unwrap();
    pump_worker_until(&window, || window.get_training_status_code() == "completed");
    let loaded: serde_json::Value = serde_json::from_str(&window.get_training_snapshot()).unwrap();
    assert_eq!(loaded["run_id"], completed["run_id"]);
    assert_eq!(loaded["best_id"], completed["best_id"]);
    assert!(!ui_activation::activate(&window, "training.resume"));
    key(&window, Key::Escape);
    assert!(!window.get_training_visible());
}
#[test]
fn genome_browser_trials_and_seed_selection_preserve_identity_and_navigation() {
    slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
    let window = MainWindow::new().unwrap();
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("training");
    let _training = training_controls::install(&window, root.clone()).unwrap();
    let _browser = genome_controls::install(&window, root.clone()).unwrap();
    install_ui_navigation(&window);
    install_keyboard_navigation(
        &window,
        Rc::new(RefCell::new(input::ClientInput::default())),
    );
    window.set_launcher_visible(true);
    window.show().unwrap();
    pump_worker_until(&window, || window.get_training_status_code() == "ready");
    window.set_launcher_focus_index(7);
    key(&window, Key::RightArrow);
    assert_eq!(window.get_launcher_focus_index(), 8);
    key(&window, Key::Return);
    pump_worker_until(&window, || {
        !window.get_genomes_busy() && window.get_genomes_count() >= 4
    });
    let selected = window.get_genomes_id();
    let before = window.get_training_snapshot();
    assert!(ui_activation::activate(&window, "genomes.try"));
    assert!(window.get_genomes_busy());
    key(&window, Key::Escape);
    assert!(!window.get_genomes_visible());
    pump_worker_until(&window, || !window.get_genomes_busy());
    assert!(window.get_genomes_result().starts_with("Arrived"));
    assert_eq!(window.get_training_snapshot(), before);
    let receipt_path = window.get_genomes_receipt().to_string();
    let receipt = std::fs::read(&receipt_path).unwrap();
    let value: serde_json::Value = serde_json::from_slice(&receipt).unwrap();
    assert_eq!(value["brain"]["controller"], selected.as_str());
    assert!(ui_activation::activate(&window, "launcher.genomes"));
    pump_worker_until(&window, || !window.get_genomes_busy());
    assert_eq!(window.get_genomes_id(), selected);
    assert!(ui_activation::activate(&window, "genomes.practice.next"));
    assert!(ui_activation::activate(&window, "genomes.try"));
    pump_worker_until(&window, || !window.get_genomes_busy());
    assert!(window.get_genomes_result().contains("moving_right"));
    assert!(window.get_genomes_result().starts_with("Arrived"));
    for (width, height) in [(800, 480), (1024, 768), (480, 800)] {
        window
            .window()
            .set_size(slint::LogicalSize::new(width as f32, height as f32));
        slint::platform::update_timers_and_animations();
        let pixels = window.window().take_snapshot().unwrap();
        if let Some(path) = std::env::var_os("SPACEWARS_GENOME_ARTIFACTS") {
            let path = std::path::PathBuf::from(path);
            std::fs::create_dir_all(&path).unwrap();
            let file =
                std::fs::File::create(path.join(format!("genomes-{width}x{height}.png"))).unwrap();
            let mut encoder = png::Encoder::new(file, pixels.width(), pixels.height());
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(pixels.as_bytes())
                .unwrap();
        }
        let page_width = (width as f32 - 32.0).min(760.0);
        let page_height = (height as f32 - 24.0).min(520.0);
        let body = page_width - 48.0;
        let x = |index: f32| {
            (width as f32 - page_width) / 2.0
                + 24.0
                + index * (body + 10.0) / 5.0
                + (body - 40.0) / 10.0
        };
        let y = (height as f32 - page_height) / 2.0 + page_height - 56.0;
        click(&window, x(0.0), y);
        pump_worker_until(&window, || !window.get_genomes_busy());
        assert!(window.get_genomes_result().starts_with("Arrived"));
        click(&window, x(3.0), y);
        pump_worker_until(&window, || !window.get_genomes_busy());
        click(&window, x(4.0), y);
        assert!(!window.get_genomes_visible());
        assert!(ui_activation::activate(&window, "launcher.genomes"));
        pump_worker_until(&window, || !window.get_genomes_busy());
        window.window().take_snapshot().unwrap();
        click(&window, x(1.0), y);
        assert!(!window.get_genomes_visible());
        assert!(window.get_training_visible());
        assert!(window.get_training_setup());
        let genome = serde_json::from_str(&window.get_training_seed_genome()).unwrap();
        assert_eq!(
            spacewars_ai::model::DenseModel::new(genome).unwrap().id(),
            selected.as_str()
        );
        key(&window, Key::Escape);
        assert!(ui_activation::activate(&window, "launcher.genomes"));
        pump_worker_until(&window, || !window.get_genomes_busy());
    }
    assert!(ui_activation::activate(&window, "genomes.seed"));
    window.set_training_population(8);
    window.set_training_generations(1);
    training_controls::publish_setup(&window);
    assert!(ui_activation::activate(&window, "training.start"));
    pump_worker_until(&window, || window.get_training_status_code() == "completed");
    let state: serde_json::Value = serde_json::from_str(&window.get_training_snapshot()).unwrap();
    let seeded = serde_json::from_value(state["spec"]["initial_genomes"][0].clone()).unwrap();
    assert_eq!(
        spacewars_ai::model::DenseModel::new(seeded).unwrap().id(),
        selected.as_str()
    );
    assert_eq!(state["evaluated_candidates"], 8);
    assert!(root.join("genomes").read_dir().unwrap().count() > 0);
    assert_eq!(std::fs::read(receipt_path).unwrap(), receipt);
}

impl Platform for TestPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer))
    }
}

#[cfg(unix)]
fn simulated_ui(screen: spacewars_control::UiScreen) -> spacewars_control::UiState {
    spacewars_control::UiState {
        schema_version: 1,
        revision: 1,
        screen,
        active_scenario: Some("clock".into()),
        selected_scenario: "clock".into(),
        selected_control: None,
        controls: vec![],
        actions: vec![],
        scenario_revision: Some(1),
        paused: screen == spacewars_control::UiScreen::PauseMain,
        benchmark_active: false,
        error: None,
    }
}

#[cfg(unix)]
#[test]
fn simulated_controller_uses_shared_clock_routing_and_bounded_single_edges() {
    use spacewars_control::{
        InputButton, InputPressRequest, InputProfile, InputReleaseReason, UiScreen,
    };
    use std::time::Instant;
    slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
    let window = MainWindow::new().unwrap();
    window.set_launcher_visible(false);
    window.set_launcher_scenario("clock".into());
    let (input, gamepads) = input::new_shared_input();
    let mut driver = gamepad::SimulatedInput::new(Rc::clone(&input), Rc::clone(&gamepads));
    let state = simulated_ui(UiScreen::Gameplay);
    for (profile, button) in [
        (InputProfile::Standard, InputButton::RightShoulder),
        (InputProfile::Picade, InputButton::West),
    ] {
        let mut request = InputPressRequest::new(&state, button);
        request.profile = profile;
        request.hold_ms = 1200;
        let now = Instant::now();
        driver.press(&window, &state, request.clone(), now).unwrap();
        assert!(input.borrow_mut().take_clock_next_event_requested());
        assert!(driver.press(&window, &state, request.clone(), now).is_err());
        for tick in 1..12 {
            assert!(
                driver
                    .tick(&window, &state, now + Duration::from_millis(tick * 100))
                    .is_none()
            );
            assert!(!input.borrow_mut().take_clock_next_event_requested());
        }
        assert_eq!(
            driver.tick(&window, &state, now + Duration::from_millis(1200)),
            Some((request.clone(), InputReleaseReason::Elapsed))
        );
        assert!(!gamepads.borrow().has_simulated());
        driver
            .press(&window, &state, request, Instant::now())
            .unwrap();
        assert!(input.borrow_mut().take_clock_next_event_requested());
        driver.cancel();
    }
    window.set_controllers_visible(true);
    let error = driver
        .press(
            &window,
            &state,
            InputPressRequest::new(&state, InputButton::South),
            Instant::now(),
        )
        .unwrap_err();
    assert!(error.contains("physical input"));
    assert!(!gamepads.borrow().has_simulated());
}

#[test]
fn art_studio_repeats_navigation_but_never_activations_over_settings() {
    slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
    let window = MainWindow::new().unwrap();
    for launcher in [false, true] {
        window.set_launcher_visible(launcher);
        window.set_launcher_settings_visible(launcher);
        window.set_ingame_clock_visible(!launcher);
        window.set_art_visible(true);
        for code in 0..=3 {
            assert!(may_repeat(&window, code));
        }
        assert!(!may_repeat(&window, UiAction::Confirm.code()));
        assert!(!may_repeat(&window, UiAction::Start.code()));
        window.set_art_visible(false);
        assert!(!may_repeat(&window, UiAction::Left.code()));
        assert!(!may_repeat(&window, UiAction::Right.code()));
    }
}

#[cfg(unix)]
#[test]
fn a_held_controller_direction_changes_a_clock_setting_once_but_still_moves_through_rows() {
    use spacewars_control::{InputButton, InputPressRequest, UiScreen};
    use std::time::Instant;
    slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
    let window = MainWindow::new().unwrap();
    install_ui_navigation(&window);
    window.set_launcher_visible(false);
    window.set_launcher_scenario("clock".into());
    window.set_ingame_menu_visible(true);
    window.set_ingame_clock_visible(true);
    clock_menu::publish(&window, &engine_common::ClockSettings::default());
    clock_menu::show(
        &window,
        clock_menu::Menu::Pause,
        clock_menu::Page::Events,
        None,
    );
    let adjusted = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&adjusted);
    window.on_clock_menu_adjust(move |index, delta| log.borrow_mut().push((index, delta)));
    let (input, gamepads) = input::new_shared_input();
    let mut driver = gamepad::SimulatedInput::new(input, gamepads);
    let state = simulated_ui(UiScreen::PauseClockEvents);
    // Each direction is held well past the controller's repeat delay.
    let hold = |driver: &mut gamepad::SimulatedInput, button| {
        let mut request = InputPressRequest::new(&state, button);
        request.hold_ms = 1200;
        let now = Instant::now();
        driver.press(&window, &state, request, now).unwrap();
        for tick in 1..=12 {
            driver.tick(&window, &state, now + Duration::from_millis(tick * 100));
        }
    };
    hold(&mut driver, InputButton::Right);
    assert_eq!(*adjusted.borrow(), [(0, 1)]);
    hold(&mut driver, InputButton::Down);
    assert!(window.get_ingame_clock_focus_index() > 2);
    assert_eq!(adjusted.borrow().len(), 1);
}

#[cfg(unix)]
#[test]
fn simulated_controller_never_leaks_across_context_changes_or_input_clear() {
    use spacewars_control::{InputButton, InputPressRequest, InputReleaseReason, UiScreen};
    use std::time::Instant;
    slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
    let window = MainWindow::new().unwrap();
    window.set_launcher_visible(false);
    window.set_launcher_scenario("clock".into());
    let (input, gamepads) = input::new_shared_input();
    let mut driver = gamepad::SimulatedInput::new(Rc::clone(&input), Rc::clone(&gamepads));
    let state = simulated_ui(UiScreen::Gameplay);
    for change in 0..3 {
        let now = Instant::now();
        driver
            .press(
                &window,
                &state,
                InputPressRequest::new(&state, InputButton::South),
                now,
            )
            .unwrap();
        assert!(gamepads.borrow().seat(0).unwrap().south);
        let mut next = state.clone();
        let reason = match change {
            0 => {
                next.screen = UiScreen::PauseMain;
                InputReleaseReason::ContextChanged
            }
            1 => {
                next.scenario_revision = Some(2);
                InputReleaseReason::ContextChanged
            }
            _ => {
                input.borrow_mut().clear();
                assert!(
                    !gamepads.borrow().seat(0).unwrap().south,
                    "host clear releases immediately"
                );
                InputReleaseReason::InputCleared
            }
        };
        assert_eq!(driver.tick(&window, &next, now).unwrap().1, reason);
        assert!(!gamepads.borrow().seat(0).unwrap().south);
    }
}

#[cfg(unix)]
#[test]
fn simulated_player_two_merges_without_replacing_physical_controls() {
    use spacewars_control::{InputButton, InputPressRequest, UiScreen};
    use std::time::Instant;
    slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
    let window = MainWindow::new().unwrap();
    window.set_launcher_visible(false);
    let (input, gamepads) = input::new_shared_input();
    let mut driver = gamepad::SimulatedInput::new(input, Rc::clone(&gamepads));
    let state = simulated_ui(UiScreen::Gameplay);
    let mut request = InputPressRequest::new(&state, InputButton::South);
    request.player = 2;
    driver
        .press(&window, &state, request, Instant::now())
        .unwrap();
    assert!(!gamepads.borrow().seat(0).unwrap().south);
    assert!(gamepads.borrow().seat(1).unwrap().south);
    gamepads.borrow_mut().set_seat(
        1,
        input::GamepadSeatInput {
            connected: true,
            west: true,
            left_stick_x: 0.7,
            ..Default::default()
        },
    );
    assert!(gamepads.borrow().seat(1).unwrap().south);
    assert!(gamepads.borrow().seat(1).unwrap().west);
    assert_eq!(gamepads.borrow().seat(1).unwrap().left_stick_x, 0.7);
    drop(driver);
    assert!(!gamepads.borrow().seat(1).unwrap().south);
    assert!(gamepads.borrow().seat(1).unwrap().west);
}

#[cfg(unix)]
#[test]
fn simulated_directions_repeat_but_confirm_does_not() {
    use spacewars_control::{InputButton, InputPressRequest, UiScreen};
    use std::time::Instant;
    slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
    let window = MainWindow::new().unwrap();
    window.set_launcher_visible(false);
    window.set_ingame_menu_visible(true);
    let actions = Rc::new(RefCell::new(Vec::new()));
    let observed = Rc::clone(&actions);
    window.on_ui_action(move |code| observed.borrow_mut().push(code));
    let (input, gamepads) = input::new_shared_input();
    let mut driver = gamepad::SimulatedInput::new(input, gamepads);
    let state = simulated_ui(UiScreen::PauseMain);
    for button in [InputButton::Down, InputButton::South] {
        actions.borrow_mut().clear();
        let mut request = InputPressRequest::new(&state, button);
        request.hold_ms = 1000;
        let now = Instant::now();
        driver.press(&window, &state, request, now).unwrap();
        assert_eq!(actions.borrow().len(), 1);
        driver.tick(&window, &state, now + Duration::from_millis(300));
        assert_eq!(actions.borrow().len(), 1);
        driver.tick(&window, &state, now + Duration::from_millis(350));
        assert_eq!(
            actions.borrow().len(),
            if button == InputButton::Down { 2 } else { 1 }
        );
        driver.cancel();
    }
}

#[cfg(unix)]
#[test]
fn simulated_clock_duck_button_is_a_single_edge_for_the_requesting_player() {
    use spacewars_control::{InputButton, InputPressRequest, UiScreen};
    use std::time::Instant;
    slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
    let window = MainWindow::new().unwrap();
    window.set_launcher_visible(false);
    window.set_launcher_scenario("clock".into());
    let (input, gamepads) = input::new_shared_input();
    let mut driver = gamepad::SimulatedInput::new(Rc::clone(&input), gamepads);
    let state = simulated_ui(UiScreen::Gameplay);
    let mut request = InputPressRequest::new(&state, InputButton::North);
    request.player = 2;
    request.hold_ms = 1200;
    let now = Instant::now();
    driver.press(&window, &state, request, now).unwrap();
    assert_eq!(
        input.borrow_mut().take_clock_player_duck_requested(),
        Some(2)
    );
    for tick in 1..=12 {
        driver.tick(&window, &state, now + Duration::from_millis(tick * 100));
        assert_eq!(input.borrow_mut().take_clock_player_duck_requested(), None);
    }
    window.set_ingame_menu_visible(true);
    let menu = simulated_ui(UiScreen::PauseMain);
    driver
        .press(
            &window,
            &menu,
            InputPressRequest::new(&menu, InputButton::North),
            Instant::now(),
        )
        .unwrap();
    assert_eq!(input.borrow_mut().take_clock_player_duck_requested(), None);
}

#[test]
fn clock_duck_keys_use_backend_neutral_holds_without_repeating_across_pause() {
    slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
    let window = MainWindow::new().unwrap();
    let (input, _) = input::new_shared_input();
    install_keyboard_navigation(&window, Rc::clone(&input));
    window.set_launcher_scenario("clock".into());
    window.set_launcher_visible(false);
    window.show().unwrap();
    key(&window, "d");
    assert_eq!(
        input.borrow_mut().take_clock_player_duck_requested(),
        Some(1)
    );
    window
        .window()
        .dispatch_event(WindowEvent::KeyPressRepeated { text: "d".into() });
    assert_eq!(input.borrow_mut().take_clock_player_duck_requested(), None);
    input.borrow_mut().clock_duck_input(Some((1, 1))); // Observe neutral before control.
    for (text, code) in [
        (Key::LeftArrow.into(), 0),
        (Key::RightArrow.into(), 1),
        (SharedString::from(" "), 2),
        (Key::Shift.into(), 4),
        (Key::ShiftR.into(), 5),
        (Key::DownArrow.into(), 6),
    ] {
        window
            .window()
            .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        let sampled = input.borrow_mut().clock_duck_input(Some((1, 1))).unwrap();
        assert_eq!(
            sampled.move_milli,
            match code {
                0 => -1000,
                1 => 1000,
                _ => 0,
            }
        );
        assert_eq!(sampled.jump, code == 2);
        assert_eq!(sampled.run, matches!(code, 4 | 5));
        assert_eq!(sampled.dive, code == 6);
        window
            .window()
            .dispatch_event(WindowEvent::KeyReleased { text });
        let sampled = input.borrow_mut().clock_duck_input(Some((1, 1))).unwrap();
        assert_eq!(sampled.move_milli, 0);
        assert!(!sampled.jump);
        assert!(!sampled.run);
        assert!(!sampled.dive);
    }
    window.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::RightArrow.into(),
    });
    input.borrow_mut().clear();
    window.set_ingame_menu_visible(true);
    key(&window, "d");
    assert_eq!(input.borrow_mut().take_clock_player_duck_requested(), None);
    window.set_ingame_menu_visible(false);
    window
        .window()
        .dispatch_event(WindowEvent::KeyPressRepeated {
            text: Key::RightArrow.into(),
        });
    assert_eq!(
        input
            .borrow_mut()
            .clock_duck_input(Some((1, 1)))
            .unwrap()
            .move_milli,
        0
    );
}

fn key(window: &MainWindow, text: impl Into<SharedString>) {
    slint::platform::update_timers_and_animations();
    let text = text.into();
    window
        .window()
        .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    window
        .window()
        .dispatch_event(WindowEvent::KeyReleased { text });
}

#[test]
fn scenario_confirmation_focuses_play_without_changing_the_selection() {
    slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
    let window = MainWindow::new().unwrap();
    window
        .window()
        .set_size(slint::LogicalSize::new(800.0, 480.0));
    install_ui_navigation(&window);
    install_keyboard_navigation(
        &window,
        Rc::new(RefCell::new(input::ClientInput::default())),
    );
    window.set_launcher_scenarios(ModelRc::new(VecModel::from(vec![
        "spacewars".into(),
        "clock".into(),
        "pizza".into(),
    ])));
    window.set_launcher_scenario("spacewars".into());
    window.set_launcher_seed_text("12345".into());
    window.set_launcher_visible(true);
    let starts = Rc::new(Cell::new(0));
    let started = Rc::clone(&starts);
    window.on_launcher_start_game(move || started.set(started.get() + 1));
    window.show().unwrap();

    key(&window, Key::RightArrow);
    assert_eq!(window.get_launcher_scenario(), "clock");
    key(&window, Key::LeftArrow);
    assert_eq!(window.get_launcher_scenario(), "spacewars");
    click(&window, 565.0, 125.0);
    assert_eq!(window.get_launcher_scenario(), "clock");
    click(&window, 75.0, 125.0);
    assert_eq!(window.get_launcher_scenario(), "spacewars");
    assert_eq!(window.get_launcher_focus_index(), 0);

    // Exercise both launcher layouts and the shared controller action as well
    // as real Slint keyboard dispatch. Confirmation must not start or browse.
    for scenario in ["spacewars", "clock"] {
        for keyboard in [true, false] {
            window.set_launcher_scenario(scenario.into());
            window.set_launcher_focus_index(0);
            let before = starts.get();
            if keyboard {
                key(&window, Key::Return);
                window
                    .window()
                    .dispatch_event(WindowEvent::KeyPressRepeated {
                        text: Key::Return.into(),
                    });
            } else {
                window.invoke_ui_action(UiAction::Confirm.code());
            }
            assert_eq!(window.get_launcher_focus_index(), 1);
            assert_eq!(starts.get(), before);
            assert_eq!(window.get_launcher_scenario(), scenario);
            assert_eq!(window.get_launcher_seed_text(), "12345");

            if keyboard {
                key(&window, Key::Return);
            } else {
                window.invoke_ui_action(UiAction::Confirm.code());
            }
            assert_eq!(starts.get(), before + 1);

            window.set_launcher_focus_index(0);
            window.invoke_ui_action(UiAction::Start.code());
            assert_eq!(starts.get(), before + 2);
            assert_eq!(window.get_launcher_scenario(), scenario);
        }
    }
}

#[test]
fn automatic_activity_uses_normal_controls_and_explicit_launcher_exit() {
    slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
    let window = MainWindow::new().unwrap();
    window
        .window()
        .set_size(slint::LogicalSize::new(800.0, 480.0));
    let directory = tempfile::tempdir().unwrap();
    let settings = Arc::new(RwLock::new(Settings::default()));
    let writer =
        settings_writer::SettingsWriter::new(directory.path().join("settings.toml")).unwrap();
    let catalog = Rc::new(RefCell::new(nes_roms::NesRomCatalog::new(directory.path())));
    let (input, _) = input::new_shared_input();
    let launcher = launcher::Launcher::new(
        &window,
        Rc::new(RefCell::new(None)),
        host::new_scenario_controls(),
        Rc::clone(&input),
        Arc::clone(&settings),
        Rc::clone(&catalog),
        writer.clone(),
    );
    install_ui_navigation(&window);
    install_keyboard_navigation(&window, Rc::clone(&input));
    let _timer = autostart::install(&window, launcher, settings, writer, catalog, true);
    let exits = Rc::new(Cell::new(0));
    let exited = Rc::clone(&exits);
    let weak = window.as_weak();
    window.on_ingame_return_launcher(move || {
        exited.set(exited.get() + 1);
        let window = weak.upgrade().unwrap();
        window.set_launcher_visible(true);
        window.set_launcher_focus_index(1);
    });
    let starts = Rc::new(Cell::new(0));
    let started = Rc::clone(&starts);
    window.on_launcher_start_game(move || started.set(started.get() + 1));
    window.show().unwrap();
    window.set_launcher_visible(false);
    for automatic in [false, true] {
        window.set_autostart_running(automatic);
        for scenario in ["clock", "spacewars"] {
            window.set_launcher_scenario(scenario.into());
            key(&window, Key::Return);
            key(&window, Key::LeftArrow);
            assert!(!window.global::<UserActivity>().invoke_notify());
            assert!(!window.get_launcher_visible());
            assert_eq!(exits.get(), 0);
            key(&window, "p");
            assert!(input.borrow_mut().take_pause_requested());
            key(&window, Key::Escape);
            assert!(input.borrow_mut().take_back_requested());
        }
        window.set_launcher_scenario("clock".into());
        key(&window, "n");
        assert!(input.borrow_mut().take_clock_next_event_requested());
        window
            .window()
            .dispatch_event(WindowEvent::KeyPressRepeated { text: "n".into() });
        assert!(!input.borrow_mut().take_clock_next_event_requested());
        click(&window, 400.0, 280.0);
        assert!(input.borrow_mut().take_pause_requested());
        assert_eq!(exits.get(), 0);
        assert_eq!(starts.get(), 0);
        window.set_ingame_menu_visible(true);
        key(&window, "n");
        assert!(!input.borrow_mut().take_clock_next_event_requested());
        window.set_ingame_menu_visible(false);
    }

    window.global::<UserActivity>().set_pointer_held(true);
    window.global::<UserActivity>().invoke_focus_lost();
    assert!(!window.global::<UserActivity>().get_pointer_held());
    window.invoke_autostart_return();
    assert_eq!(exits.get(), 1);
    assert!(!window.get_autostart_running());

    // The new App Settings list must reveal Auto-start below Device Info,
    // even when a short window cannot show all rows at once.
    window.set_sound_visible(true);
    window.set_sound_focus_index(3);
    window
        .window()
        .set_size(slint::LogicalSize::new(800.0, 360.0));
    key(&window, Key::DownArrow);
    assert_eq!(window.get_sound_focus_index(), 4);
    window.window().take_snapshot().unwrap();
    click(&window, 400.0, 190.0);
    assert!(window.get_autostart_settings_visible());
    assert_eq!(window.get_autostart_focus_index(), 0);
    key(&window, Key::DownArrow);
    key(&window, Key::RightArrow);
    assert_eq!(window.get_autostart_delay(), "60");
    // The child's Back action stays below its rows and returns one level.
    click(&window, 600.0, 288.0);
    assert!(!window.get_autostart_settings_visible());
    assert!(window.get_sound_visible());
    assert_eq!(window.get_sound_focus_index(), 4);
    assert_eq!(exits.get(), 1);
    window.window().take_snapshot().unwrap();
    click(&window, 400.0, 288.0);
    assert!(!window.get_sound_visible());
}

#[test]
fn backend_neutral_keyboard_reaches_clock_settings_and_does_not_repeat_shortcuts() {
    slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
    let window = MainWindow::new().unwrap();
    window
        .window()
        .set_size(slint::LogicalSize::new(800.0, 480.0));
    let input = Rc::new(RefCell::new(input::ClientInput::default()));
    install_ui_navigation(&window);
    install_keyboard_navigation(&window, Rc::clone(&input));
    window.set_launcher_visible(true);
    window.show().unwrap();
    key(&window, Key::DownArrow);
    assert_eq!(window.get_launcher_focus_index(), 9);
    key(&window, Key::DownArrow);
    assert_eq!(window.get_launcher_focus_index(), 1);
    let starts = Rc::new(Cell::new(0));
    let started = Rc::clone(&starts);
    window.on_launcher_start_game(move || started.set(started.get() + 1));
    key(&window, Key::Return);
    window
        .window()
        .dispatch_event(WindowEvent::KeyPressRepeated {
            text: Key::Return.into(),
        });
    assert_eq!(starts.get(), 1);

    window.set_launcher_scenario("clock".into());
    window.set_launcher_visible(false);
    key(&window, "p");
    assert!(input.borrow_mut().take_pause_requested());
    window
        .window()
        .dispatch_event(WindowEvent::KeyPressRepeated { text: "p".into() });
    assert!(!input.borrow_mut().take_pause_requested());
    key(&window, Key::Escape);
    assert!(input.borrow_mut().take_back_requested());
    key(&window, Key::F1);
    assert!(input.borrow_mut().take_controls_requested());

    use crate::clock_menu::{self, Menu, Page};
    use slint::Model;
    let page = || clock_menu::page(&window);
    let focus = || window.get_ingame_clock_focus_index();
    let back = || clock_menu::page_rows(&window, Menu::Pause).row_count() as i32;
    clock_menu::publish(&window, &engine_common::ClockSettings::default());
    // The host opens the Clock's pause menu on its first page: Resume, Play
    // as, Invite, Events, Settings and More, with no Back, and around from
    // either end. A on Settings opens its top page.
    clock_menu::reset(&window, Menu::Pause);
    window.set_ingame_clock_visible(true);
    window.set_ingame_menu_visible(true);
    assert_eq!((page(), focus()), (Page::Activities, 0));
    key(&window, Key::UpArrow);
    assert_eq!(focus(), 5);
    key(&window, Key::DownArrow);
    assert_eq!(focus(), 0);
    for _ in 0..4 {
        key(&window, Key::DownArrow);
    }
    key(&window, Key::Return);
    let adjusted = Rc::new(Cell::new(None));
    let adjustment = Rc::clone(&adjusted);
    window.on_clock_menu_adjust(move |index, delta| adjustment.set(Some((index, delta))));
    let played = Rc::new(Cell::new(None));
    let play = Rc::clone(&played);
    window.on_clock_menu_play(move |index| play.set(Some(index)));
    // The top page: Look, Events and Back, and around from either end.
    assert_eq!((page(), focus()), (Page::Top, 0));
    key(&window, Key::UpArrow);
    assert_eq!(focus(), 2);
    key(&window, Key::DownArrow);
    assert_eq!(focus(), 0);
    key(&window, Key::DownArrow);
    key(&window, Key::RightArrow);
    assert_eq!((page(), focus()), (Page::Events, 0));
    // Right steps How often on, once however long it is held. A steps it on
    // too, since it has no Play.
    key(&window, Key::RightArrow);
    assert_eq!(adjusted.get(), Some((0, 1)));
    adjusted.set(None);
    window
        .window()
        .dispatch_event(WindowEvent::KeyPressRepeated {
            text: Key::RightArrow.into(),
        });
    assert_eq!(adjusted.get(), None);
    key(&window, Key::Return);
    assert_eq!((adjusted.get(), played.get()), (Some((0, 1)), None));
    // Down passes over the Digits heading to Calendar. Left and Right flip
    // its switch, and A plays it.
    key(&window, Key::DownArrow);
    assert_eq!(focus(), 2);
    key(&window, Key::LeftArrow);
    assert_eq!(adjusted.get(), Some((2, -1)));
    key(&window, Key::Return);
    assert_eq!(played.get(), Some(2));
    assert_eq!(
        clock_menu::row(&window, Menu::Pause, focus()).unwrap().id,
        "calendar"
    );
    // A plays Marquee too, though it is a choice.
    let index = |id: &str| {
        clock_menu::page_rows(&window, Menu::Pause)
            .iter()
            .position(|row| row.id == id)
            .unwrap() as i32
    };
    let marquee = index("marquee");
    for _ in focus()..marquee {
        key(&window, Key::DownArrow);
    }
    assert_eq!(focus(), marquee);
    key(&window, Key::Return);
    assert_eq!(
        (adjusted.get(), played.get()),
        (Some((2, -1)), Some(marquee))
    );
    // Up passes over the Visitors heading. The last row leads to Back.
    let visitors = index("chess");
    window.set_ingame_clock_focus_index(visitors);
    key(&window, Key::UpArrow);
    assert_eq!(focus(), visitors - 2);
    window.set_ingame_clock_focus_index(back() - 1);
    key(&window, Key::DownArrow);
    assert_eq!(focus(), back());
    key(&window, Key::DownArrow);
    assert_eq!(focus(), 0);
    // Back returns to the top page on Events. A on Look opens it, and A on
    // its Fonts row opens Fonts.
    key(&window, Key::Escape);
    assert_eq!((page(), focus()), (Page::Top, 1));
    key(&window, Key::UpArrow);
    key(&window, Key::Return);
    assert_eq!((page(), focus()), (Page::Look, 0));
    let fonts_opened = Rc::new(Cell::new(false));
    let opened = Rc::clone(&fonts_opened);
    window.on_clock_fonts_open(move || opened.set(true));
    clock_menu::show(&window, Menu::Pause, Page::Look, Some("fonts"));
    key(&window, Key::Return);
    assert!(fonts_opened.get());
    key(&window, Key::Escape);
    assert_eq!((page(), focus()), (Page::Top, 0));
    let resumes = Rc::new(Cell::new(0));
    let resumed = Rc::clone(&resumes);
    window.on_ingame_resume(move || resumed.set(resumed.get() + 1));
    // Back from Settings returns to the first page, on Settings.
    key(&window, Key::Escape);
    assert_eq!((page(), focus()), (Page::Activities, 4));
    assert!(window.get_ingame_clock_visible());
    assert_eq!(resumes.get(), 0);
    // Play as, Invite and Events list what the host says each activity would
    // do. On Play as, ‹ and › step the seat, and A on a choice asks for it, as
    // Play does. Back returns to the first page, on the row that opened the
    // page.
    let activities = scenario_clock::ClockActivity::all()
        .map(|activity| scenario_clock::ActivityChoice {
            activity,
            outlook: scenario_clock::ActivityOutlook::Ready(scenario_clock::ActivityOutcome::Start),
        })
        .collect::<Vec<_>>();
    clock_menu::publish_activities(&window, &activities);
    adjusted.set(None);
    played.set(None);
    for _ in 0..3 {
        key(&window, Key::UpArrow);
    }
    key(&window, Key::Return);
    assert_eq!((page(), focus()), (Page::Play, 0));
    key(&window, Key::RightArrow);
    assert_eq!(adjusted.get(), Some((0, 1)));
    key(&window, Key::DownArrow);
    key(&window, Key::Return);
    assert_eq!(played.get(), Some(1));
    key(&window, Key::Escape);
    assert_eq!((page(), focus()), (Page::Activities, 1));
    key(&window, Key::DownArrow);
    key(&window, Key::RightArrow);
    assert_eq!((page(), focus()), (Page::Invite, 0));
    key(&window, Key::Return);
    assert_eq!(played.get(), Some(0));
    key(&window, Key::Escape);
    key(&window, Key::DownArrow);
    key(&window, Key::Return);
    assert_eq!((page(), focus()), (Page::Start, 0));
    key(&window, Key::UpArrow);
    assert_eq!(focus(), back());
    key(&window, Key::Return);
    assert_eq!((page(), focus()), (Page::Activities, 3));
    // More holds Controls, Restart, Return to Launcher and App Settings, then
    // Back. A on Controls shows the help, as F1 does, and either closes it.
    key(&window, Key::DownArrow);
    key(&window, Key::DownArrow);
    key(&window, Key::Return);
    assert_eq!((page(), focus()), (Page::More, 0));
    key(&window, Key::Return);
    assert!(window.get_ingame_controls_visible());
    key(&window, Key::F1);
    assert!(!window.get_ingame_controls_visible());
    key(&window, Key::F1);
    assert!(window.get_ingame_controls_visible());
    key(&window, Key::Escape);
    assert!(!window.get_ingame_controls_visible());
    assert_eq!((page(), focus()), (Page::More, 0));
    let pressed = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&pressed);
    window.on_ingame_restart(move || log.borrow_mut().push("restart"));
    let log = Rc::clone(&pressed);
    window.on_ingame_return_launcher(move || log.borrow_mut().push("launcher"));
    let log = Rc::clone(&pressed);
    window.on_sound_open(move || log.borrow_mut().push("sound"));
    for _ in 0..3 {
        key(&window, Key::DownArrow);
        key(&window, Key::Return);
    }
    assert_eq!(*pressed.borrow(), ["restart", "launcher", "sound"]);
    key(&window, Key::DownArrow);
    assert_eq!(focus(), 4);
    key(&window, Key::DownArrow);
    assert_eq!(focus(), 0);
    key(&window, Key::UpArrow);
    key(&window, Key::Return);
    assert_eq!((page(), focus()), (Page::Activities, 5));
    // Back on the first page resumes, once however long it is held.
    key(&window, Key::Escape);
    assert_eq!(resumes.get(), 1);
    window
        .window()
        .dispatch_event(WindowEvent::KeyPressRepeated {
            text: Key::Escape.into(),
        });
    assert_eq!(resumes.get(), 1);
    key(&window, "R");
    assert!(input.borrow_mut().take_reset_requested());
    key(&window, "q");
    assert!(input.borrow_mut().take_return_launcher_requested());

    // Full-screen keyboard focus must not steal pointer hits from sibling UI.
    window.set_ingame_menu_visible(false);
    click(&window, 710.0, 34.0);
    assert!(input.borrow_mut().take_pause_requested());
    window.set_ingame_menu_visible(true);
    window.set_ingame_clock_visible(true);
    // At 800×480 the first page's rows take taps, as Settings' top page's do,
    // which open their pages.
    let activated = Rc::new(Cell::new(None));
    let activation = Rc::clone(&activated);
    window.on_clock_menu_activate(move |index| activation.set(Some(index)));
    let backs = Rc::new(Cell::new(0));
    let backed = Rc::clone(&backs);
    window.on_clock_menu_back(move || backed.set(backed.get() + 1));
    clock_menu::reset(&window, Menu::Pause);
    click(&window, 300.0, 120.0);
    assert_eq!(activated.get(), Some(0));
    click(&window, 300.0, 216.0);
    assert_eq!(activated.get(), Some(2));
    clock_menu::show(&window, Menu::Pause, Page::Top, None);
    click(&window, 300.0, 238.0);
    assert_eq!(activated.get(), Some(1));
    click(&window, 400.0, 332.0);
    assert_eq!(backs.get(), 1);
    // On Events, scrolled to the top: How often's ‹ and ›, Cell Swap's switch
    // and Play, a tap on the row itself, and Back.
    clock_menu::show(&window, Menu::Pause, Page::Events, None);
    click(&window, 337.0, 96.0);
    assert_eq!(adjusted.get(), Some((0, -1)));
    click(&window, 640.0, 96.0);
    assert_eq!(adjusted.get(), Some((0, 1)));
    click(&window, 554.0, 176.0);
    assert_eq!(adjusted.get(), Some((2, 1)));
    played.set(None);
    click(&window, 637.0, 176.0);
    assert_eq!(played.get(), Some(2));
    click(&window, 200.0, 176.0);
    assert_eq!(activated.get(), Some(2));
    click(&window, 400.0, 426.0);
    assert_eq!(backs.get(), 2);
    // Scenario Settings show the same pages, without Play.
    window.set_ingame_menu_visible(false);
    window.set_ingame_clock_visible(false);
    window.set_launcher_visible(true);
    window.set_launcher_settings_visible(true);
    clock_menu::reset(&window, Menu::Launcher);
    let focus = || window.get_launcher_settings_focus_index();
    key(&window, Key::UpArrow);
    assert_eq!((page(), focus()), (Page::Top, 2));
    // A on an event flips its switch.
    window.set_launcher_settings_focus_index(1);
    key(&window, Key::Return);
    assert_eq!((page(), focus()), (Page::Events, 0));
    key(&window, Key::DownArrow);
    adjusted.set(None);
    played.set(None);
    key(&window, Key::Return);
    assert_eq!((adjusted.get(), played.get()), (Some((2, 1)), None));
    // Back goes up a page, then out of Scenario Settings, which next open on
    // the top page's first row. F1 turns them to the launcher's Controls.
    key(&window, Key::Escape);
    assert_eq!((page(), focus()), (Page::Top, 1));
    key(&window, Key::Escape);
    assert!(!window.get_launcher_settings_visible());
    assert_eq!((page(), focus()), (Page::Top, 0));
    window.set_launcher_settings_visible(true);
    key(&window, Key::F1);
    assert!(!window.get_launcher_settings_visible());
    assert!(window.get_launcher_controls_visible());
    // At 800×480 the top page's rows, Back and Start Game take taps, and Look's
    // choice rows take ‹ and › taps.
    window.set_launcher_controls_visible(false);
    window.set_launcher_settings_visible(true);
    click(&window, 200.0, 244.0);
    assert_eq!(activated.get(), Some(1));
    clock_menu::show(&window, Menu::Launcher, Page::Look, None);
    click(&window, 257.0, 124.0);
    assert_eq!(adjusted.get(), Some((0, -1)));
    click(&window, 720.0, 220.0);
    assert_eq!(adjusted.get(), Some((2, 1)));
    clock_menu::show(&window, Menu::Launcher, Page::Top, None);
    click(&window, 666.0, 340.0);
    assert_eq!(starts.get(), 2);
    click(&window, 119.0, 340.0);
    assert_eq!(backs.get(), 3);
}

fn click(window: &MainWindow, x: f32, y: f32) {
    slint::platform::update_timers_and_animations();
    let position = slint::LogicalPosition::new(x, y);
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
}

#[test]
fn scorched_seat_key_keeps_pointer_buttons_and_pause_available() {
    slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
    let window = MainWindow::new().unwrap();
    window
        .window()
        .set_size(slint::LogicalSize::new(800.0, 480.0));
    window.set_launcher_scenario("scorched-earth".into());
    window.set_launcher_visible(false);
    window.set_scenario_pointer_enabled(true);
    let presses = Rc::new(Cell::new(0));
    let seen = Rc::clone(&presses);
    window.on_scenario_pointer(move |_, _, phase| {
        if phase == 0 {
            seen.set(seen.get() + 1);
        }
    });
    let paused = Rc::new(Cell::new(false));
    let pause = Rc::clone(&paused);
    window.on_keyboard_action(move |action, _| pause.set(action == 5));
    window.show().unwrap();

    // A tap selects a tank. Holding the same key with K toggles the crest.
    key(&window, Key::Tab);
    click(&window, 670., 38.);
    assert_eq!(presses.get(), 1);
    window.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::Tab.into(),
    });
    key(&window, "k");
    window.window().dispatch_event(WindowEvent::KeyReleased {
        text: Key::Tab.into(),
    });
    key(&window, Key::Escape);
    assert!(paused.get());
    click(&window, 400., 135.);
    assert_eq!(presses.get(), 2);
}

#[test]
fn clock_tap_opens_only_on_release_without_clicking_through_or_repeating() {
    slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
    let window = MainWindow::new().unwrap();
    window
        .window()
        .set_size(slint::LogicalSize::new(800.0, 480.0));
    window.set_launcher_visible(false);
    window.set_launcher_scenario("clock".into());
    let opens = Rc::new(Cell::new(0));
    let opened = Rc::clone(&opens);
    let weak = window.as_weak();
    window.on_keyboard_action(move |code, repeat| {
        assert_eq!((code, repeat), (8, false));
        opened.set(opened.get() + 1);
        weak.upgrade().unwrap().set_ingame_menu_visible(true);
    });
    let resumes = Rc::new(Cell::new(0));
    let resumed = Rc::clone(&resumes);
    window.on_ingame_resume(move || resumed.set(resumed.get() + 1));
    window.show().unwrap();
    for automatic in [false, true] {
        window.set_autostart_running(automatic);
        for (x, y) in [(10.0, 10.0), (400.0, 170.0), (790.0, 470.0)] {
            window.set_ingame_menu_visible(false);
            slint::platform::update_timers_and_animations();
            let before = opens.get();
            let position = slint::LogicalPosition::new(x, y);
            window.window().dispatch_event(WindowEvent::PointerPressed {
                position,
                button: slint::platform::PointerEventButton::Left,
            });
            assert_eq!(
                opens.get(),
                before,
                "press must not expose menu to the pending release"
            );
            assert!(window.global::<UserActivity>().get_pointer_held());
            window
                .window()
                .dispatch_event(WindowEvent::PointerReleased {
                    position,
                    button: slint::platform::PointerEventButton::Left,
                });
            assert_eq!(opens.get(), before + 1);
            assert!(window.get_ingame_menu_visible());
            assert!(!window.global::<UserActivity>().get_pointer_held());
            assert_eq!(resumes.get(), 0, "opening tap must not also hit Resume");
        }
    }
    window.set_ingame_menu_visible(false);
    window.set_launcher_scenario("pizza".into());
    let before = opens.get();
    click(&window, 400.0, 170.0);
    assert_eq!(
        opens.get(),
        before,
        "other scenarios retain their own pointer controls"
    );
}

#[test]
fn recreated_launcher_buttons_do_not_retain_pressed_state_or_lose_shortcuts() {
    slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
    let window = MainWindow::new().unwrap();
    window
        .window()
        .set_size(slint::LogicalSize::new(800.0, 480.0));
    let input = Rc::new(RefCell::new(input::ClientInput::default()));
    install_ui_navigation(&window);
    install_keyboard_navigation(&window, Rc::clone(&input));
    let starts = Rc::new(Cell::new(0));
    let started = Rc::clone(&starts);
    window.on_launcher_start_game(move || started.set(started.get() + 1));
    window.show().unwrap();

    for cycle in 0..3 {
        window.set_launcher_visible(true);
        window.set_launcher_focus_index(0);
        slint::platform::update_timers_and_animations();
        let position = slint::LogicalPosition::new(220.0, 278.0);
        window.window().dispatch_event(WindowEvent::PointerPressed {
            position,
            button: slint::platform::PointerEventButton::Left,
        });
        // Remove the menu while its Start button has a pointer grab. A later
        // release must not activate the old button or latch the recreated one.
        window.set_launcher_visible(false);
        slint::platform::update_timers_and_animations();
        // This headless adapter has no render loop. Commit the conditional
        // tree removal before testing input against the newly displayed tree.
        window.window().take_snapshot().unwrap();
        window
            .window()
            .dispatch_event(WindowEvent::PointerReleased {
                position,
                button: slint::platform::PointerEventButton::Left,
            });
        assert_eq!(starts.get(), cycle * 2);

        window.set_launcher_visible(true);
        click(&window, 220.0, 278.0);
        assert_eq!(starts.get(), cycle * 2 + 1);
        window.set_launcher_focus_index(0);
        key(&window, Key::DownArrow);
        assert_eq!(window.get_launcher_focus_index(), 9);
        key(&window, Key::DownArrow);
        assert_eq!(window.get_launcher_focus_index(), 1);
        key(&window, Key::Return);
        assert_eq!(starts.get(), cycle * 2 + 2);
        window.set_launcher_visible(false);
        key(&window, "p");
        assert!(input.borrow_mut().take_pause_requested());
    }
}

#[test]
fn sound_keyboard_touch_and_menu_actions_share_persistent_controls() {
    slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
    let window = MainWindow::new().unwrap();
    window
        .window()
        .set_size(slint::LogicalSize::new(800.0, 480.0));
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("settings.toml");
    let settings = Arc::new(RwLock::new(Settings::default()));
    let writer = settings_writer::SettingsWriter::new(path.clone()).unwrap();
    let _status = settings_writer::install_status(&window, writer.clone());
    let input = Rc::new(RefCell::new(input::ClientInput::default()));
    install_ui_navigation(&window);
    install_keyboard_navigation(&window, input);
    sound_controls::install(
        &window,
        host::new_scenario_controls(),
        Arc::clone(&settings),
        writer.clone(),
    );
    device_info::install(&window, directory.path().to_path_buf()).unwrap();
    let resumes = Rc::new(Cell::new(0));
    let resumed = Rc::clone(&resumes);
    window.on_ingame_resume(move || resumed.set(resumed.get() + 1));
    window.set_launcher_visible(true);
    window.show().unwrap();

    key(&window, Key::DownArrow);
    key(&window, Key::DownArrow);
    key(&window, Key::DownArrow);
    key(&window, Key::RightArrow);
    key(&window, Key::RightArrow);
    assert_eq!(window.get_launcher_focus_index(), 10);
    key(&window, Key::RightArrow);
    assert_eq!(window.get_launcher_focus_index(), 5);
    key(&window, Key::Return);
    assert!(window.get_sound_visible());
    assert_eq!(window.get_sound_volume_percent(), 25);
    key(&window, Key::RightArrow);
    assert_eq!(window.get_sound_volume_percent(), 30);
    // Touch hits the same shared callbacks; no platform-specific key injection.
    click(&window, 710.0, 120.0);
    assert_eq!(window.get_sound_volume_percent(), 35);
    click(&window, 400.0, 182.0);
    assert!(window.get_sound_muted());
    click(&window, 400.0, 244.0);
    assert!(window.get_performance_overlay_enabled());
    key(&window, Key::DownArrow);
    assert_eq!(window.get_sound_focus_index(), 3);
    let audio_before_info = settings.read().unwrap().audio;
    key(&window, Key::Return);
    assert!(window.get_device_info_visible());
    pump_until(|| window.get_device_info_ready());
    // The minimal non-Winit test platform has no draw loop. Realize the new
    // scroll layout before using its bounds, just as a displayed frame does.
    window.window().take_snapshot().unwrap();
    pump_until(|| window.get_device_info_scroll_limit() > 0.0);
    key(&window, Key::DownArrow);
    assert!(window.get_device_info_scroll_offset() < 0.0);
    // Touch Back belongs to Info, not the covered launcher or App Settings.
    click(&window, 250.0, 410.0);
    assert!(!window.get_device_info_visible());
    assert!(window.get_sound_visible());
    assert_eq!(window.get_sound_focus_index(), 3);
    assert_eq!(settings.read().unwrap().audio, audio_before_info);
    assert_eq!(resumes.get(), 0);
    // A shorter window forces the settings body to scroll. Its focused Device
    // Info row is revealed after resizing and remains a real touch target.
    window
        .window()
        .set_size(slint::LogicalSize::new(800.0, 360.0));
    window.window().take_snapshot().unwrap();
    click(&window, 400.0, 190.0);
    assert!(window.get_device_info_visible());
    key(&window, Key::Escape);
    assert!(window.get_sound_visible());
    assert_eq!(window.get_sound_focus_index(), 3);
    window.window().take_snapshot().unwrap();
    // Back remains below the scroll area, even when the last row is selected.
    click(&window, 400.0, 288.0);
    assert!(!window.get_sound_visible());
    assert_eq!(resumes.get(), 0);
    window
        .window()
        .set_size(slint::LogicalSize::new(800.0, 480.0));
    window.invoke_sound_open();
    window.set_sound_focus_index(3);
    key(&window, Key::UpArrow);
    assert_eq!(window.get_sound_focus_index(), 2);
    key(&window, Key::LeftArrow);
    assert!(!window.get_performance_overlay_enabled());
    key(&window, Key::RightArrow);
    assert!(window.get_performance_overlay_enabled());
    key(&window, Key::Escape);
    assert!(!window.get_sound_visible());
    assert_eq!(resumes.get(), 0);

    window.set_launcher_visible(false);
    window.set_launcher_scenario("falling".into());
    window.set_ingame_menu_visible(true);
    key(&window, Key::DownArrow);
    key(&window, Key::DownArrow);
    assert_eq!(window.get_ingame_menu_focus_index(), 4);
    key(&window, Key::Return);
    assert!(window.get_sound_visible());
    assert_eq!(window.get_sound_volume_percent(), 35);
    assert!(window.get_sound_muted());
    assert!(window.get_performance_overlay_enabled());
    let snapshot = settings.read().unwrap().clone();
    writer.save_blocking(snapshot).unwrap();
    pump_until(|| !window.get_settings_save_pending());

    if let Some(path) = std::env::var_os("SPACEWARS_TEST_SOUND_SCREENSHOT") {
        let snapshot = window.window().take_snapshot().unwrap();
        let mut encoder = png::Encoder::new(
            std::fs::File::create(path).unwrap(),
            snapshot.width(),
            snapshot.height(),
        );
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(snapshot.as_bytes())
            .unwrap();
    }

    // A failed save must not prevent adjustment, backing out, or retrying.
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    window.invoke_ui_action(UiAction::Right.code());
    pump_until(|| !window.get_settings_save_pending());
    assert_eq!(settings.read().unwrap().audio.master_volume, 0.40);
    assert!(!window.get_settings_save_error().is_empty());
    std::fs::remove_dir(&path).unwrap();
    window.set_sound_focus_index(6);
    window.invoke_ui_action(UiAction::Confirm.code());
    pump_until(|| !window.get_settings_save_pending());
    assert!(window.get_settings_save_error().is_empty());
    let saved = settings::load_settings(&path).unwrap().settings;
    assert_eq!(saved.audio.master_volume, 0.40);
    assert!(saved.audio.muted);
    assert!(saved.video.show_fps);

    // Confirm repeats must never toggle mute repeatedly; Start resumes only in-game.
    window.set_sound_focus_index(1);
    key(&window, Key::Return);
    window
        .window()
        .dispatch_event(WindowEvent::KeyPressRepeated {
            text: Key::Return.into(),
        });
    assert!(!window.get_sound_muted());
    key(&window, Key::Escape);
    assert_eq!(resumes.get(), 0);
    window.invoke_sound_open();
    window.invoke_ui_action(UiAction::Start.code());
    assert_eq!(resumes.get(), 1);
    assert!(!window.get_sound_visible());
    let snapshot = settings.read().unwrap().clone();
    writer.save_blocking(snapshot).unwrap();
}

#[test]
fn keyboard_return_to_launcher_releases_input_before_invoking_ui_callback() {
    slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
    let window = MainWindow::new().unwrap();
    window
        .window()
        .set_size(slint::LogicalSize::new(800.0, 480.0));
    window.set_launcher_visible(false);
    let input = Rc::new(RefCell::new(input::ClientInput::default()));
    let controls = host::new_scenario_controls();
    install_keyboard_navigation(&window, Rc::clone(&input));
    let returned = Rc::new(Cell::new(false));
    let return_flag = Rc::clone(&returned);
    let callback_input = Rc::clone(&input);
    window.on_ingame_return_launcher(move || {
        // The normal launcher callback clears the shared input too.
        callback_input.borrow_mut().clear();
        return_flag.set(true);
    });
    window.show().unwrap();
    let timer = host::start_scenario_loop(
        &window,
        "clock",
        4242,
        host::ScenarioLoopOptions {
            input: Some(Rc::clone(&input)),
            controls: Some(Rc::clone(&controls)),
            ..Default::default()
        },
    )
    .unwrap();
    key(&window, "p");
    pump_until(|| {
        controls
            .borrow()
            .clock_state()
            .is_some_and(|state| state.paused)
    });
    key(&window, "q");
    pump_until(|| returned.get());
    timer.stop();
}

#[test]
fn calendar_date_live_control_reaches_host_and_persists_without_restarting() {
    slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
    let window = MainWindow::new().unwrap();
    window
        .window()
        .set_size(slint::LogicalSize::new(800.0, 480.0));
    window.set_launcher_visible(false);
    window.set_launcher_scenario("clock".into());
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("settings.toml");
    let mut initial = Settings::default();
    initial.clock.event_profile = engine_common::ClockEventProfile::Off;
    let settings = Arc::new(RwLock::new(initial.clone()));
    let writer = settings_writer::SettingsWriter::new(path.clone()).unwrap();
    let controls = host::new_scenario_controls();
    clock_controls::publish_settings(&window, initial.clock);
    clock_controls::install(
        &window,
        Rc::clone(&controls),
        Arc::clone(&settings),
        writer.clone(),
    );
    window.show().unwrap();
    let timer = host::start_scenario_loop(
        &window,
        "clock",
        4242,
        host::ScenarioLoopOptions {
            controls: Some(Rc::clone(&controls)),
            settings: initial,
            ..Default::default()
        },
    )
    .unwrap();
    window.invoke_ingame_clock_open();
    pump_until(|| controls.borrow().clock_state().is_some_and(|s| s.paused));
    let before = controls.borrow().clock_state().unwrap();
    crate::clock_menu::show(
        &window,
        crate::clock_menu::Menu::Pause,
        crate::clock_menu::Page::Look,
        Some("show-date"),
    );
    for show_date in [true, false, true] {
        window.invoke_clock_menu_adjust(window.get_ingame_clock_focus_index(), 1);
        pump_until(|| {
            controls
                .borrow()
                .clock_state()
                .is_some_and(|s| s.settings.show_date == show_date && !s.settings_pending)
        });
        assert_eq!(
            crate::clock_menu::settings(&window).map(|settings| settings.show_date),
            Some(show_date)
        );
        assert_eq!(settings.read().unwrap().clock.show_date, show_date);
        let after = controls.borrow().clock_state().unwrap();
        assert_eq!(after.scenario_revision, before.scenario_revision);
        assert_eq!(after.simulation_tick, before.simulation_tick);
        assert!(after.date.is_some() && after.date_label.is_some());
        assert_eq!((after.body_count, after.collider_count), (0, 0));
    }
    timer.stop();
    // Flush through the real writer, then reload using the normal settings path.
    writer
        .save_blocking(settings.read().unwrap().clone())
        .unwrap();
    let reloaded = settings::load_settings(&path).unwrap().settings;
    assert!(reloaded.clock.show_date);
    let timer = host::start_scenario_loop(
        &window,
        "clock",
        4242,
        host::ScenarioLoopOptions {
            controls: Some(Rc::clone(&controls)),
            settings: reloaded,
            ..Default::default()
        },
    )
    .unwrap();
    pump_until(|| {
        controls
            .borrow()
            .clock_state()
            .is_some_and(|s| !s.paused && s.settings.show_date)
    });
    timer.stop();
}

// Candidate-boundary commands and complete practice/training runs step physics;
// they need a separate budget from the two-second menu transitions below.
#[track_caller]
fn pump_worker_until(window: &MainWindow, predicate: impl Fn() -> bool) {
    pump_worker_for(window, Duration::from_secs(20), predicate);
}

#[track_caller]
fn pump_worker_for(window: &MainWindow, budget: Duration, predicate: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + budget;
    while !predicate() {
        assert!(
            std::time::Instant::now() < deadline,
            "background UI work timed out: training={}, genomes_busy={}",
            window.get_training_snapshot(),
            window.get_genomes_busy()
        );
        std::thread::sleep(Duration::from_millis(1));
        slint::platform::update_timers_and_animations();
    }
}

#[track_caller]
#[test]
fn clock_menu_play_resumes_once_an_event_starts_and_says_why_one_cannot() {
    use crate::clock_menu::{Menu, Page};
    slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
    let window = MainWindow::new().unwrap();
    window
        .window()
        .set_size(slint::LogicalSize::new(800.0, 480.0));
    window.set_launcher_visible(false);
    window.set_launcher_scenario("clock".into());
    let directory = tempfile::tempdir().unwrap();
    let mut initial = Settings::default();
    initial.clock.event_profile = engine_common::ClockEventProfile::Off;
    let settings = Arc::new(RwLock::new(initial.clone()));
    let writer =
        settings_writer::SettingsWriter::new(directory.path().join("settings.toml")).unwrap();
    let controls = host::new_scenario_controls();
    clock_controls::publish_settings(&window, initial.clock);
    clock_controls::install(&window, Rc::clone(&controls), settings, writer);
    window.show().unwrap();
    let timer = host::start_scenario_loop(
        &window,
        "clock",
        4242,
        host::ScenarioLoopOptions {
            controls: Some(Rc::clone(&controls)),
            settings: initial,
            ..Default::default()
        },
    )
    .unwrap();
    let paused = || {
        controls
            .borrow()
            .clock_state()
            .is_some_and(|state| state.paused)
    };
    let open_on_the_crow = || {
        window.invoke_ingame_clock_open();
        pump_until(paused);
        crate::clock_menu::show(&window, Menu::Pause, Page::Events, Some("crow"));
        window.get_ingame_clock_focus_index()
    };

    // Play the crow: it comes, and play resumes.
    let crow = open_on_the_crow();
    window.invoke_clock_menu_play(crow);
    pump_until(|| {
        controls
            .borrow()
            .clock_state()
            .is_some_and(|state| !state.paused && state.crow.is_some())
    });
    assert!(!window.get_ingame_clock_visible());

    // Play it again: the menu says why it can't, and stays open.
    let crow = open_on_the_crow();
    window.invoke_clock_menu_play(crow);
    pump_until(|| !window.get_clock_controls_pending());
    assert_eq!(
        window.get_clock_activity_refusal().as_str(),
        "Crow is already visiting"
    );
    for _ in 0..20 {
        std::thread::sleep(std::time::Duration::from_millis(1));
        slint::platform::update_timers_and_animations();
    }
    assert!(paused());
    assert!(window.get_ingame_clock_visible());
    assert!(!window.get_clock_controls_pending());

    // The reason is about its row: moving on clears it.
    Menu::Pause.set_focus(&window, crow + 1);
    assert_eq!(window.get_clock_activity_refusal().as_str(), "");
    timer.stop();
}

/// The activity pages through the real host, at 800×480. A tap on Invite's
/// Crow brings the crow in, and play resumes. Asked again with A, the row
/// says the crow is busy, the Clock says why, and the menu stays open. On
/// Play as, › steps the seat to Player 2, and the next pause opens it for
/// Player 1 again.
#[test]
fn clock_activity_pages_choose_by_tap_and_key_through_the_host() {
    use crate::clock_menu::{self, Menu, Page};
    use slint::Model;
    slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
    let window = MainWindow::new().unwrap();
    window
        .window()
        .set_size(slint::LogicalSize::new(800.0, 480.0));
    window.set_launcher_visible(false);
    window.set_launcher_scenario("clock".into());
    let input = Rc::new(RefCell::new(input::ClientInput::default()));
    install_ui_navigation(&window);
    install_keyboard_navigation(&window, Rc::clone(&input));
    let directory = tempfile::tempdir().unwrap();
    let mut initial = Settings::default();
    initial.clock.event_profile = engine_common::ClockEventProfile::Off;
    let settings = Arc::new(RwLock::new(initial.clone()));
    let writer =
        settings_writer::SettingsWriter::new(directory.path().join("settings.toml")).unwrap();
    let controls = host::new_scenario_controls();
    clock_controls::publish_settings(&window, initial.clock);
    clock_controls::install(&window, Rc::clone(&controls), settings, writer);
    let resume = Rc::clone(&controls);
    window.on_ingame_resume(move || resume.borrow_mut().request_resume());
    window.show().unwrap();
    let timer = host::start_scenario_loop(
        &window,
        "clock",
        4242,
        host::ScenarioLoopOptions {
            controls: Some(Rc::clone(&controls)),
            settings: initial,
            ..Default::default()
        },
    )
    .unwrap();
    let paused = || {
        controls
            .borrow()
            .clock_state()
            .is_some_and(|state| state.paused)
    };
    // C pauses, and the host opens the menu on its first page. A on its row
    // at `row` opens that page.
    let open = |row: i32| {
        window.invoke_ingame_clock_open();
        pump_until(paused);
        assert_eq!(clock_menu::page(&window), Page::Activities);
        for _ in 0..row {
            key(&window, Key::DownArrow);
        }
        key(&window, Key::Return);
    };
    let value = |id: &str| {
        clock_menu::page_rows(&window, Menu::Pause)
            .iter()
            .find(|row| row.id == id)
            .map(|row| row.value.to_string())
    };

    open(2);
    assert_eq!(clock_menu::page(&window), Page::Invite);
    assert_eq!(value("crow").as_deref(), Some("Invite"));
    // The header tells the time now, 14:05, and keeps telling it: each loop
    // puts back the time, whatever the header last showed.
    let told = || {
        let header = window.get_clock_menu_time();
        let (hour, minute) = header.split_once(':')?;
        (header.len() == 5 && hour.parse::<u8>().ok()? < 24 && minute.parse::<u8>().ok()? < 60)
            .then(|| header.to_string())
    };
    pump_until(|| told().is_some());
    window.set_clock_menu_time("stale".into());
    pump_until(|| told().is_some());
    click(&window, 300.0, 190.0);
    pump_until(|| {
        controls
            .borrow()
            .clock_state()
            .is_some_and(|state| !state.paused && state.crow.is_some())
    });
    assert!(!window.get_ingame_clock_visible());

    open(2);
    key(&window, Key::DownArrow);
    assert_eq!(value("crow").as_deref(), Some("Busy"));
    key(&window, Key::Return);
    pump_until(|| !window.get_clock_controls_pending());
    assert_eq!(
        window.get_clock_activity_refusal().as_str(),
        "Crow is already visiting"
    );
    assert!(paused());
    assert_eq!(clock_menu::page(&window), Page::Invite);

    key(&window, Key::Escape);
    key(&window, Key::UpArrow);
    key(&window, Key::Return);
    assert_eq!(clock_menu::page(&window), Page::Play);
    key(&window, Key::RightArrow);
    assert_eq!(value("seat").as_deref(), Some("Player 2"));
    key(&window, Key::Escape);
    key(&window, Key::Escape);
    pump_until(|| !paused());
    open(1);
    assert_eq!(value("seat").as_deref(), Some("Player 1"));
    timer.stop();
}

/// A controller held through the activity menu moves the duck only once it
/// has let go (#411). Player 2's controller holds Run and Right while Play
/// as › Duck brings its duck in, and the duck neither runs nor walks until
/// the controller lets go. Held again while the menu opens and play
/// resumes, and through a disconnect and a reconnect while the menu is open,
/// the same: the duck stays Player 2's and waits for the controller to let
/// go, and the next press moves it.
#[test]
fn a_controller_held_through_the_clock_menu_moves_the_duck_only_once_let_go() {
    use crate::clock_menu::{self, Page};
    slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
    let window = MainWindow::new().unwrap();
    window
        .window()
        .set_size(slint::LogicalSize::new(800.0, 480.0));
    window.set_launcher_visible(false);
    window.set_launcher_scenario("clock".into());
    let (input, gamepads) = input::new_shared_input();
    install_ui_navigation(&window);
    install_keyboard_navigation(&window, Rc::clone(&input));
    let directory = tempfile::tempdir().unwrap();
    let mut initial = Settings::default();
    initial.clock.event_profile = engine_common::ClockEventProfile::Off;
    let settings = Arc::new(RwLock::new(initial.clone()));
    let writer =
        settings_writer::SettingsWriter::new(directory.path().join("settings.toml")).unwrap();
    let controls = host::new_scenario_controls();
    clock_controls::publish_settings(&window, initial.clock);
    clock_controls::install(&window, Rc::clone(&controls), settings, writer);
    let resume = Rc::clone(&controls);
    window.on_ingame_resume(move || resume.borrow_mut().request_resume());
    window.show().unwrap();
    let timer = host::start_scenario_loop(
        &window,
        "clock",
        4242,
        host::ScenarioLoopOptions {
            controls: Some(Rc::clone(&controls)),
            input: Some(Rc::clone(&input)),
            settings: initial,
            ..Default::default()
        },
    )
    .unwrap();
    // Player 2's controller, holding Right, Run (South), both or neither.
    let pad = |right: bool, run: bool| {
        let held = input::GamepadSeatInput {
            connected: true,
            dpad_right: right,
            south: run,
            ..Default::default()
        };
        gamepads.borrow_mut().set_seat(1, held);
    };
    let paused = || {
        controls
            .borrow()
            .clock_state()
            .is_some_and(|state| state.paused)
    };
    let duck = || {
        controls
            .borrow()
            .clock_state()
            .and_then(|state| state.player_duck)
    };
    let pump_for = |time: Duration| {
        let until = std::time::Instant::now() + time;
        while std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(1));
            slint::platform::update_timers_and_animations();
        }
    };
    let tick = || {
        controls
            .borrow()
            .clock_state()
            .map_or(0, |state| state.simulation_tick)
    };
    // For half a second of play after tick `since`, the duck stands: no
    // step, no run, no jump.
    let stands = |since: u64| {
        pump_until(|| tick() > since);
        let until = std::time::Instant::now() + Duration::from_millis(500);
        while std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(1));
            slint::platform::update_timers_and_animations();
            assert!(!paused());
            let duck = duck().unwrap();
            assert_eq!(
                (duck.move_milli, duck.run_held, duck.jump_held),
                (0, false, false)
            );
        }
    };
    // Let go, and the next press walks the duck right.
    let walks_once_let_go = || {
        pad(false, false);
        pump_for(Duration::from_millis(100));
        pad(true, false);
        pump_until(|| duck().is_some_and(|duck| duck.move_milli == 1000));
    };

    // Player 2's controller holds Run and Right as Play as › Duck, for
    // Player 2's seat, brings its duck in.
    pad(false, false);
    window.invoke_ingame_clock_open();
    pump_until(paused);
    key(&window, Key::DownArrow);
    key(&window, Key::Return);
    assert_eq!(clock_menu::page(&window), Page::Play);
    key(&window, Key::RightArrow);
    assert_eq!(clock_menu::seat(&window), 2);
    key(&window, Key::DownArrow);
    pad(true, true);
    key(&window, Key::Return);
    pump_until(|| !paused() && duck().is_some_and(|duck| duck.player == 2));
    pump_until(|| duck().is_some_and(|duck| duck.phase == "running"));
    stands(tick());
    walks_once_let_go();
    let session = duck().unwrap().session_id;

    // Held through the menu opening and play resuming.
    window.invoke_ingame_clock_open();
    pump_until(paused);
    pump_for(Duration::from_millis(100));
    let since = tick();
    window.invoke_ingame_resume();
    stands(since);
    walks_once_let_go();

    // Disconnected while the menu is open, and back holding Right.
    window.invoke_ingame_clock_open();
    pump_until(paused);
    gamepads.borrow_mut().disconnect_seat(1);
    pump_for(Duration::from_millis(100));
    pad(true, false);
    let since = tick();
    window.invoke_ingame_resume();
    stands(since);
    assert_eq!(
        duck().map(|duck| (duck.session_id, duck.player)),
        Some((session, 2))
    );
    walks_once_let_go();
    timer.stop();
}

/// Play as's seat row takes a held controller direction once, as Settings'
/// rows do: held past the repeat delay, Right turns Play as to the other
/// seat and not back again (#411).
#[cfg(unix)]
#[test]
fn a_held_controller_direction_turns_play_as_to_the_other_seat_once() {
    use spacewars_control::{InputButton, InputPressRequest, UiScreen};
    use std::time::Instant;
    slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
    let window = MainWindow::new().unwrap();
    install_ui_navigation(&window);
    window.set_launcher_visible(false);
    window.set_launcher_scenario("clock".into());
    window.set_ingame_menu_visible(true);
    window.set_ingame_clock_visible(true);
    clock_menu::publish(&window, &engine_common::ClockSettings::default());
    clock_menu::publish_activities(&window, &[]);
    clock_menu::show(
        &window,
        clock_menu::Menu::Pause,
        clock_menu::Page::Play,
        None,
    );
    let adjusted = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&adjusted);
    window.on_clock_menu_adjust(move |index, delta| log.borrow_mut().push((index, delta)));
    let (input, gamepads) = input::new_shared_input();
    let mut driver = gamepad::SimulatedInput::new(input, gamepads);
    let state = simulated_ui(UiScreen::PausePlay);
    let mut request = InputPressRequest::new(&state, InputButton::Right);
    request.player = 2;
    request.hold_ms = 1200;
    let now = Instant::now();
    driver.press(&window, &state, request, now).unwrap();
    for tick in 1..=12 {
        driver.tick(&window, &state, now + Duration::from_millis(tick * 100));
    }
    assert_eq!(*adjusted.borrow(), [(0, 1)]);
}

fn pump_until(predicate: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while !predicate() {
        assert!(
            std::time::Instant::now() < deadline,
            "Slint host transition timed out"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
        slint::platform::update_timers_and_animations();
    }
}
