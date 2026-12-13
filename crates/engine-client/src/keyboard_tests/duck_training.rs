use super::*;

#[test]
fn automatic_clock_training_resumes_the_saved_run_and_leaves_completed_runs_visible() {
    slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
    let root = tempfile::tempdir().unwrap();
    let directory = root.path().join("duck-clock/run-test");
    let mut trainer = engine_agent::trainer::Trainer::new(
        engine_agent::trainer::TrainerConfig {
            population: 2,
            tournament: 2,
            cases_per_generation: 1,
            generations: 2,
            workers: 1,
            ..Default::default()
        },
        directory.clone(),
    )
    .unwrap();
    trainer.run_generation().unwrap();
    drop(trainer);
    std::fs::write(root.path().join("duck-clock/last-run"), "run-test").unwrap();
    let window = MainWindow::new().unwrap();
    window.set_launcher_visible(true);
    let _job = training_controls::install(&window, root.path().to_owned()).unwrap();
    let wait = |state: &str, budget: Duration| {
        let deadline = std::time::Instant::now() + budget;
        while window.get_training_status_code() != state {
            assert!(
                std::time::Instant::now() < deadline,
                "{}",
                window.get_training_snapshot()
            );
            std::thread::sleep(Duration::from_millis(5));
            slint::platform::update_timers_and_animations();
        }
    };
    wait("paused", Duration::from_secs(60));
    let id = window.get_training_run_id();
    training_controls::autostart_clock(&window);
    assert!(window.get_training_visible());
    assert!(!window.get_training_setup());
    // Generation 2 and its possible robust re-check can take minutes in an
    // unoptimized debug build on a busy runner.
    wait("completed", Duration::from_secs(600));
    assert_eq!(window.get_training_run_id(), id);
    window.set_training_visible(false);
    training_controls::autostart_clock(&window);
    assert_eq!(window.get_training_status_code(), "completed");
    assert!(window.get_training_visible());
    assert_eq!(
        std::fs::read_dir(root.path().join("duck-clock"))
            .unwrap()
            .count(),
        2
    );
}

#[test]
fn runs_from_another_build_are_deleted_and_this_builds_last_run_reopens() {
    slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
    let root = tempfile::tempdir().unwrap();
    let runs = root.path().join("duck-clock");
    let config = engine_agent::trainer::TrainerConfig {
        population: 2,
        tournament: 2,
        cases_per_generation: 1,
        generations: 3,
        workers: 1,
        ..Default::default()
    };
    for name in ["run-old", "run-mine"] {
        let mut trainer =
            engine_agent::trainer::Trainer::new(config.clone(), runs.join(name)).unwrap();
        trainer.run_generation().unwrap();
    }
    // Pretend that another executable wrote one run.
    let manifest = runs.join("run-old/checkpoint.json");
    let mut checkpoint: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&manifest).unwrap()).unwrap();
    checkpoint["runtime"] = "another build".into();
    std::fs::write(&manifest, serde_json::to_vec(&checkpoint).unwrap()).unwrap();
    std::fs::write(runs.join("last-run"), "run-mine").unwrap();

    let window = MainWindow::new().unwrap();
    window.set_launcher_visible(true);
    let _job = training_controls::install(&window, root.path().to_owned()).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    while window.get_training_status_code() != "paused" {
        assert!(
            std::time::Instant::now() < deadline,
            "{}",
            window.get_training_snapshot()
        );
        std::thread::sleep(Duration::from_millis(5));
        slint::platform::update_timers_and_animations();
    }
    assert!(window.get_training_can_resume());
    let snapshot: serde_json::Value =
        serde_json::from_str(&window.get_training_snapshot()).unwrap();
    assert_eq!(snapshot["run_dir"], runs.join("run-mine").to_str().unwrap());
    assert!(!runs.join("run-old").exists());

    // On short wide viewports, a paused run with system metrics falls back to
    // the compact header badge so the rail Back button stays clickable.
    window.invoke_training_open();
    window.set_duck_system_visible(true);
    window.set_duck_system_health_label("L 8.0 · 1.4G · 70°C".into());
    for (width, height, pad, rail_w, btn_h) in
        [(1024., 600., 18., 136., 36.), (1440., 720., 22., 176., 42.)]
    {
        window.set_training_visible(true);
        window
            .window()
            .set_size(slint::LogicalSize::new(width, height));
        window.window().take_snapshot().unwrap();
        click(&window, pad + rail_w / 2., height - pad - 4. - btn_h / 2.);
        assert!(
            !window.get_training_visible(),
            "Back must remain reachable on a paused run at {width}×{height}"
        );
    }

    // The UI Stop button requires a second press within 3s to confirm, and
    // leaving the training screen via Back disarms it.
    window.invoke_training_open();
    assert!(ui_activation::activate(
        &window,
        "training.duck.stop_button"
    ));
    assert!(window.get_duck_stop_armed());
    assert!(ui_activation::activate(&window, "training.back"));
    assert!(!window.get_training_visible());
    assert!(!window.get_duck_stop_armed());
    window.invoke_training_open();
    assert!(ui_activation::activate(
        &window,
        "training.duck.stop_button"
    ));
    assert!(window.get_duck_stop_armed());
    assert_eq!(window.get_training_status_code(), "paused");
    assert!(ui_activation::activate(
        &window,
        "training.duck.stop_button"
    ));
    assert!(!window.get_duck_stop_armed());
    let stop_deadline = std::time::Instant::now() + Duration::from_secs(10);
    while window.get_training_status_code() != "stopped" {
        assert!(std::time::Instant::now() < stop_deadline);
        std::thread::sleep(Duration::from_millis(5));
        slint::platform::update_timers_and_animations();
    }
}

#[test]
fn steering_a_clock_run_updates_the_next_scored_generation_and_preserves_the_replay() {
    slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
    let window = MainWindow::new().unwrap();
    let directory = tempfile::tempdir().unwrap();
    let job = training_controls::install(&window, directory.path().to_owned()).unwrap();
    // Two generations of 32 visits at the duck's pace take minutes on a
    // shared runner, so a wait only catches a run that has stopped.
    let wait = |condition: &dyn Fn() -> bool| {
        let deadline = std::time::Instant::now() + Duration::from_secs(600);
        while !condition() {
            assert!(
                std::time::Instant::now() < deadline,
                "{}",
                window.get_training_snapshot()
            );
            std::thread::sleep(Duration::from_millis(5));
            slint::platform::update_timers_and_animations();
        }
    };
    let activate = |id| assert!(ui_activation::activate(&window, id), "{id}");
    window
        .window()
        .set_size(slint::LogicalSize::new(800., 480.));
    install_ui_navigation(&window);
    window.set_launcher_visible(true);
    window.show().unwrap();
    wait(&|| window.get_training_can_start());
    activate("launcher.training");
    activate("training.recipe.previous");
    assert_eq!(window.get_training_recipe_label(), "Clock duck · Parkour");
    window.set_training_population(4);
    window.set_training_generations(2);
    activate("training.start");
    wait(&|| window.get_training_can_pause());
    // Four genomes visit four courses from both doors.
    assert!(window.get_training_worker_status().contains("/32 visits"));
    assert!(window.get_duck_system_visible());
    assert!(!window.get_duck_system_workers_label().is_empty());
    assert!(window.get_duck_system_sparkline().size().width > 0);
    // First Stop button press arms confirmation; another command disarms it.
    activate("training.duck.stop_button");
    assert!(window.get_duck_stop_armed());
    assert_eq!(window.get_training_status_code(), "running");
    activate("training.duck.steer");
    assert!(!window.get_duck_stop_armed());
    assert_eq!(window.get_duck_settings().row_count(), 6);
    assert_eq!(window.get_duck_settings().row_data(5).unwrap(), "Auto 75%");
    activate("training.duck.workers.next");
    assert_eq!(window.get_duck_settings().row_data(5).unwrap(), "Auto 90%");
    assert!(
        window.get_duck_system_workers_label().contains("Auto 90%"),
        "live pool should immediately adopt Auto 90%, got {}",
        window.get_duck_system_workers_label()
    );
    activate("training.duck.sigma.next");
    assert!(window.get_duck_edit_status().contains("generation 2"));
    let proposed: serde_json::Value =
        serde_json::from_str(&window.get_training_snapshot()).unwrap();
    let expected_sigma = proposed["pending"][0]["sigma"].as_f64().unwrap() as f32;
    activate("training.duck.steer");
    // Leaving Steer puts focus on the replay on show, not on Steer.
    assert_eq!(
        training_controls::selected_id(&window),
        "training.preview.current"
    );
    // Back from Steer returns to the replays, as the Back key does.
    activate("training.duck.steer");
    activate("training.back");
    assert!(!window.get_duck_steering());
    assert!(window.get_training_visible());
    assert_eq!(
        training_controls::selected_id(&window),
        "training.preview.current"
    );
    // The rail keeps Latest and Best while Steer shows, and either closes it.
    activate("training.duck.steer");
    activate("training.preview.current");
    assert!(!window.get_duck_steering());
    assert_eq!(window.get_training_preview_mode(), 1);
    wait(&|| window.get_duck_current_frame().size().width > 0);
    assert_eq!(window.get_training_preview_mode(), 1);
    assert_eq!(window.get_duck_best_frame().size().width, 0);
    // Pinning holds the visit's identity while scoring and playback continue.
    activate("training.preview.follow");
    assert!(!window.get_training_preview_follow());
    let pinned_id = window.get_duck_current_id();
    let case = |details: SharedString| details.split(" · Tick ").next().unwrap().to_string();
    let pinned_case = case(window.get_duck_current_details());
    wait(&|| window.get_training_status_code() == "completed");
    assert_eq!(window.get_duck_current_id(), pinned_id);
    assert_eq!(case(window.get_duck_current_details()), pinned_case);
    let snapshot: serde_json::Value =
        serde_json::from_str(&window.get_training_snapshot()).unwrap();
    let path = std::path::PathBuf::from(snapshot["run_dir"].as_str().unwrap());
    activate("training.preview.best");
    assert_eq!(window.get_training_focus(), 5);
    wait(&|| window.get_duck_best_frame().size().width > 0);
    assert!(window.get_duck_best_details().contains("Tick "));
    assert!(
        window
            .get_training_worker_status()
            .contains("0 active workers")
    );
    assert!(window.get_duck_replay_paused());
    let frozen = window.get_duck_best_details();
    let until = std::time::Instant::now() + Duration::from_millis(120);
    wait(&|| std::time::Instant::now() >= until);
    assert_eq!(window.get_duck_best_details(), frozen);
    activate("training.preview.speed");
    activate("training.preview.speed");
    assert!(window.get_duck_replay_paused());
    activate("training.duck.replay.toggle");
    wait(&|| window.get_duck_best_details() != frozen);
    wait(&|| window.get_duck_replay_paused());
    let terminal = window.get_duck_best_details();
    assert!(
        ["Exited", "Fell", "TimedOut"]
            .iter()
            .any(|s| terminal.ends_with(s))
    );
    activate("training.duck.replay.toggle");
    wait(&|| window.get_duck_best_details() != terminal);
    assert_eq!(window.get_training_status_code(), "completed");
    assert!(!window.get_duck_phase_badge().is_empty());
    assert_eq!(window.get_training_points().row_count(), 2);
    assert_eq!(window.get_duck_terms().row_count(), 6);
    let output = std::env::var_os("SPACEWARS_PREVIEW_ARTIFACTS").map(std::path::PathBuf::from);
    if let Some(path) = &output {
        std::fs::create_dir_all(path).unwrap();
    }
    // Slint runs the plot's resize handler on a later pass of the event loop.
    let plot_size = |expected| {
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        loop {
            let size = window.get_duck_plot().size();
            if (size.width, size.height) == expected || std::time::Instant::now() > deadline {
                return (size.width, size.height);
            }
            slint::platform::update_timers_and_animations();
        }
    };
    let assert_title_visible = |pixels: &slint::SharedPixelBuffer<slint::Rgba8Pixel>,
                                width: u32,
                                height: u32,
                                x0: u32,
                                y0: u32,
                                x1: u32,
                                y1: u32| {
        let mut bright = 0usize;
        let slice = pixels.as_slice();
        for y in y0..y1.min(height) {
            for x in x0..x1.min(width) {
                let p = slice[(y * width + x) as usize];
                if p.r > 180 && p.g > 180 && p.b > 180 {
                    bright += 1;
                }
            }
        }
        assert!(
            bright > 200,
            "Training heading should be visible at {width}×{height} (found {bright} bright pixels)"
        );
    };
    for (width, height, chart_x, chart_y, plot) in [
        (800, 480, 742., 78., (186, 124)),
        (1024, 768, 532., 540., (358, 147)),
    ] {
        window
            .window()
            .set_size(slint::LogicalSize::new(width as f32, height as f32));
        let snap = window.window().take_snapshot().unwrap();
        assert_title_visible(&snap, width, height, 8, 2, 340, 48);
        assert_eq!(plot_size(plot), plot, "plot image at {width}×{height}");
        let before = window.get_duck_term();
        click(&window, chart_x, chart_y);
        assert_eq!(
            window.get_duck_term(),
            (before + 1) % 6,
            "Chart term must be touchable at {width}×{height}"
        );
        while window.get_duck_term() != before {
            activate("training.duck.term");
        }
        if let Some(path) = &output {
            let in_play = |details: SharedString| {
                let Some((_, ticks)) = details.rsplit_once("Tick ") else {
                    return false;
                };
                let Some((now, total)) = ticks.split_once(" / ") else {
                    return false;
                };
                now.parse::<u64>().unwrap_or(0)
                    >= (total
                        .split_whitespace()
                        .next()
                        .unwrap()
                        .parse::<u64>()
                        .unwrap()
                        / 2)
                    .clamp(1, 150)
            };
            wait(&|| in_play(window.get_duck_best_details()));
            let pixels = window.window().take_snapshot().unwrap();
            let file = std::fs::File::create(
                path.join(format!("clock-duck-training-{width}x{height}.png")),
            )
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
    // A new display scale alone redraws the plot at its new pixel size.
    let scale = |scale_factor| {
        window
            .window()
            .dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor });
    };
    scale(2.);
    assert_eq!(plot_size((716, 295)), (716, 295));
    scale(1.);
    // Verify the large-display (duck-xl) layout renders the heading cleanly too.
    window
        .window()
        .set_size(slint::LogicalSize::new(1440., 900.));
    let xl_snap = window.window().take_snapshot().unwrap();
    assert_title_visible(&xl_snap, 1440, 900, 16, 8, 420, 56);
    if let Some(path) = &output {
        let file = std::fs::File::create(path.join("clock-duck-training-1440x900.png")).unwrap();
        let mut encoder = png::Encoder::new(file, xl_snap.width(), xl_snap.height());
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(xl_snap.as_bytes())
            .unwrap();
    }
    drop(job);
    let saved = engine_agent::trainer::Trainer::resume(path.clone()).unwrap();
    assert_eq!(saved.completed(), 2);
    let history = saved.history().unwrap();
    assert_eq!(
        history[0].config.sigma,
        engine_agent::trainer::TrainerConfig::default().sigma
    );
    assert_ne!(history[0].config.sigma, expected_sigma);
    assert_eq!(history[1].config.sigma, expected_sigma);
    assert_eq!(history[0].config.target_cpu_percent, 75);
    assert_eq!(history[1].config.target_cpu_percent, 90);
    assert_eq!(saved.config().target_cpu_percent, 90);

    // A viewer can follow a historical champion while the job directory has an owner.
    let archive = engine_agent::trainer::Trainer::read_replay(&path, Some(1)).unwrap();
    let winner = archive.0.champion.genome[..8].to_owned();
    let scored = archive.0.best.clone();
    let expected_doors = archive.0.door_exits;
    let viewer = MainWindow::new().unwrap();
    viewer
        .window()
        .set_size(slint::LogicalSize::new(1024., 768.));
    viewer.set_launcher_visible(true);
    let viewer_dir = tempfile::tempdir().unwrap();
    let _viewer = training_controls::install_with_replay(
        &viewer,
        viewer_dir.path().to_owned(),
        Some((path, archive.0, archive.1)),
    )
    .unwrap();
    viewer.show().unwrap();
    wait(&|| viewer.get_duck_best_id().contains(&winner));
    assert_eq!(viewer.get_duck_current_frame().size().width, 0);
    assert_eq!(viewer.get_training_preview_mode(), 2);
    assert_eq!(viewer.get_training_status_code(), "watching");
    assert_eq!(viewer.get_training_points().row_count(), 1);
    assert!(!viewer.get_training_can_resume());
    assert!(!viewer.get_duck_can_edit());
    assert!(viewer.get_duck_door_exits().contains(&format!(
        "L {}/{}",
        expected_doors[0][0], expected_doors[0][1]
    )));

    let command = |id| assert!(ui_activation::activate(&viewer, id), "{id}");
    command("training.duck.brain.best");
    command("training.duck.brain.pause");
    let inspected_visit = viewer.get_duck_best_details();
    command("training.duck.brain.compare");
    command("training.duck.brain.step");
    wait(&|| viewer.get_duck_units().row_count() == 64);
    assert_eq!(viewer.get_duck_best_outputs().row_count(), 4);
    assert_eq!(viewer.get_duck_current_outputs().row_count(), 4);
    assert!(viewer.get_duck_current_id().contains(&winner));
    assert!(viewer.get_duck_current_details().contains("Left door"));
    assert!(viewer.get_duck_best_details().contains("Right door"));
    assert!(viewer.get_duck_polar().size().width > 0);
    let decision_tick = || {
        viewer
            .get_duck_inspect_status()
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse::<u64>()
            .unwrap()
    };
    let start = decision_tick();
    let recorded = scored.control_at(start);
    let outputs = if scored.case.entrance_right {
        viewer.get_duck_best_outputs()
    } else {
        viewer.get_duck_current_outputs()
    };
    assert_eq!(
        outputs.row_data(1).unwrap().applied,
        f32::from(u8::from(recorded.jump))
    );
    command("training.duck.brain.step");
    wait(&|| decision_tick() == start + u64::from(spacewars_ai::c3::DECISION_TICKS));
    command("training.duck.brain.current");
    assert_eq!(
        decision_tick(),
        start + u64::from(spacewars_ai::c3::DECISION_TICKS)
    );
    command("training.duck.brain.move");
    assert_eq!(viewer.get_duck_action(), 0);
    assert!(viewer.get_duck_signal().row_count() >= 2);
    command("training.duck.brain.close");
    assert!(!viewer.get_duck_compare());
    assert_eq!(viewer.get_duck_inspect(), -1);
    assert_eq!(viewer.get_training_preview_mode(), 2);
    assert_eq!(viewer.get_duck_best_details(), inspected_visit);
}
