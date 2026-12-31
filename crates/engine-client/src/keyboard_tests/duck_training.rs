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

    // B5 regression: a paused run with Compare active (11 rail buttons, including
    // End compare) must also keep Back inside the viewport at 800×480 and 1024×600.
    window.set_duck_compare(true);
    for (width, height, pad, rail_w) in [(800., 480., 10., 106.), (1024., 600., 18., 136.)] {
        window.set_training_visible(true);
        window
            .window()
            .set_size(slint::LogicalSize::new(width, height));
        window.window().take_snapshot().unwrap();
        // Bottom of rail is `height - pad - 4`; click 12px above that bottom edge.
        click(&window, pad + rail_w / 2., height - pad - 16.);
        assert!(
            !window.get_training_visible(),
            "Back must remain reachable on a paused comparison at {width}×{height}"
        );
    }
    window.set_duck_compare(false);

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
    assert_eq!(window.get_training_recipe_label(), "NES · Life Force");
    activate("training.recipe.previous");
    assert_eq!(
        window.get_training_recipe_label(),
        "NES · Super Mario Bros. 3"
    );
    activate("training.recipe.previous");
    assert_eq!(window.get_training_recipe_label(), "NES · Bubble Bobble");
    activate("training.recipe.previous");
    assert_eq!(
        window.get_training_recipe_label(),
        "NES · Super Mario Bros. 2"
    );
    activate("training.recipe.previous");
    assert_eq!(window.get_training_recipe_label(), "NES · Contra");
    activate("training.recipe.previous");
    assert_eq!(window.get_training_recipe_label(), "NES · SMB1 Gym");
    activate("training.recipe.previous");
    assert_eq!(
        window.get_training_recipe_label(),
        "NES · Super Mario Bros."
    );
    activate("training.recipe.previous");
    assert_eq!(window.get_training_recipe_label(), "NES · Falling");
    activate("training.recipe.previous");
    assert_eq!(
        window.get_training_recipe_label(),
        "Spacewars ship · Flight & Combat"
    );
    activate("training.recipe.previous");
    assert_eq!(
        window.get_training_recipe_label(),
        "Clock tank · Artillery Duel"
    );
    activate("training.recipe.previous");
    assert_eq!(
        window.get_training_recipe_label(),
        "Clock crow · Joust Flight"
    );
    activate("training.recipe.previous");
    assert_eq!(window.get_training_recipe_label(), "Spaceling · Parkour");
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
    assert_eq!(window.get_duck_settings().row_count(), 7);
    assert_eq!(window.get_duck_settings().row_data(5).unwrap(), "Auto 75%");
    assert_eq!(window.get_duck_settings().row_data(6).unwrap(), "2");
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
    // Completed runs auto-play immediately instead of freezing until Play is pressed.
    assert!(!window.get_duck_replay_paused());
    let initial = window.get_duck_best_details();
    wait(&|| window.get_duck_best_details() != initial);
    // Explicit Pause replay holds the frame still.
    activate("training.duck.replay.toggle");
    assert!(window.get_duck_replay_paused());
    let frozen = window.get_duck_best_details();
    let until = std::time::Instant::now() + Duration::from_millis(120);
    wait(&|| std::time::Instant::now() >= until);
    assert_eq!(window.get_duck_best_details(), frozen);
    // Switching modes (e.g., to Latest and back to Best) auto-plays again.
    activate("training.preview.current");
    assert!(!window.get_duck_replay_paused());
    activate("training.preview.best");
    assert!(!window.get_duck_replay_paused());
    // Toggling global Goals overlay updates window state immediately.
    assert!(window.get_training_preview_goals());
    activate("training.preview.goals");
    assert!(!window.get_training_preview_goals());
    activate("training.preview.goals");
    assert!(window.get_training_preview_goals());
    // Cycling speed up to 4x and into Still pauses, then Play replay resumes.
    activate("training.preview.speed");
    activate("training.preview.speed");
    activate("training.preview.speed");
    assert!(window.get_duck_replay_paused());
    activate("training.duck.replay.toggle");
    assert!(!window.get_duck_replay_paused());
    let resumed = window.get_duck_best_details();
    wait(&|| window.get_duck_best_details() != resumed);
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
        let before_view = window.get_duck_chart_view_label();
        click(&window, chart_x, chart_y);
        assert_ne!(
            window.get_duck_chart_view_label(),
            before_view,
            "Chart view button must be touchable at {width}×{height}"
        );
        while window.get_duck_chart_view_label() != before_view {
            activate("training.duck.chart_view");
        }
        let before = window.get_duck_term();
        activate("training.duck.term");
        assert_eq!(window.get_duck_chart_view_label(), "Terms");
        assert_eq!(window.get_duck_term(), (before + 1) % 6);
        while window.get_duck_term() != before {
            activate("training.duck.term");
        }
        while window.get_duck_chart_view_label() != before_view {
            activate("training.duck.chart_view");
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
    // Raising Generations on a completed run enables Resume, and New run offers
    // seeding from the completed run's population or champion.
    assert!(window.get_duck_can_edit_generations());
    assert!(!window.get_training_can_resume());
    activate("training.duck.steer");
    assert_eq!(
        training_controls::selected_id(&window),
        "training.duck.generations.next"
    );
    activate("training.duck.generations.next");
    assert_eq!(window.get_duck_settings().row_data(6).unwrap(), "100");
    assert!(window.get_training_can_resume());
    activate("training.duck.steer");
    activate("training.new");
    assert!(
        window
            .get_training_seed_label()
            .contains("random C3 genomes")
    );
    activate("training.initial.next");
    assert!(window.get_training_seed_label().contains("population"));
    activate("training.initial.next");
    assert!(window.get_training_seed_label().contains("champion"));
    activate("training.initial.reset");
    assert!(
        window
            .get_training_seed_label()
            .contains("random C3 genomes")
    );
    drop(job);
    let saved = engine_agent::trainer::Trainer::resume(path.clone()).unwrap();
    assert_eq!(saved.completed(), 2);
    assert_eq!(saved.effective_generations(), 100);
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
        None,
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
    wait(&|| viewer.get_duck_units().row_count() == spacewars_ai::c3::RECURRENT_UNITS);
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
    let outputs = if scored.case.entrance_right() {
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

#[test]
fn training_ui_exposes_behavior_sensory_drivers_scrubber_comparisons_and_insights() {
    slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
    let root = tempfile::tempdir().unwrap();
    let run_dir = root.path().join("duck-clock/run-insights-test");
    let mut trainer = engine_agent::trainer::Trainer::new(
        engine_agent::trainer::TrainerConfig {
            population: 4,
            tournament: 2,
            cases_per_generation: 1,
            generations: 2,
            workers: 2,
            case_mix: vec![engine_common::CoursePattern::ClockDuck(
                engine_common::ClockDuckCoursePattern::Steps,
            )],
            auto_curriculum: true,
            ..Default::default()
        },
        run_dir.clone(),
    )
    .unwrap();
    let _g1 = trainer.run_generation().unwrap();
    let g2 = trainer.run_generation().unwrap();
    let history = trainer.history().unwrap();
    assert!(
        g2.behavior.is_some(),
        "scored generation must record population behavior"
    );
    drop(trainer);

    let viewer = MainWindow::new().unwrap();
    viewer
        .window()
        .set_size(slint::LogicalSize::new(1440., 900.));
    viewer.set_launcher_visible(true);
    let viewer_root = tempfile::tempdir().unwrap();
    let _job = training_controls::install_with_replay(
        &viewer,
        viewer_root.path().to_owned(),
        Some((run_dir.clone(), g2, history)),
        None,
    )
    .unwrap();
    viewer.show().unwrap();

    let wait = |condition: &dyn Fn() -> bool| {
        let deadline = std::time::Instant::now() + Duration::from_secs(60);
        while !condition() {
            assert!(
                std::time::Instant::now() < deadline,
                "timed out: status={} err={}",
                viewer.get_duck_insights_status(),
                viewer.get_training_error()
            );
            std::thread::sleep(Duration::from_millis(5));
            slint::platform::update_timers_and_animations();
        }
    };
    let activate = |id| assert!(ui_activation::activate(&viewer, id), "{id}");
    let preview_dir = std::env::var_os("SPACEWARS_UI_PREVIEW_DIR").map(std::path::PathBuf::from);
    if let Some(dir) = &preview_dir {
        std::fs::create_dir_all(dir).unwrap();
    }
    let save_shot = |name: &str| {
        if let Some(dir) = &preview_dir {
            let pixels = viewer.window().take_snapshot().unwrap();
            let file = std::fs::File::create(dir.join(format!("{name}.png"))).unwrap();
            let mut encoder = png::Encoder::new(file, pixels.width(), pixels.height());
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(pixels.as_bytes())
                .unwrap();
        }
    };
    let save_all_viewports = |prefix: &str| {
        if preview_dir.is_some() {
            for (w, h) in [(800., 480.), (1024., 600.), (1024., 768.), (1440., 900.)] {
                viewer.window().set_size(slint::LogicalSize::new(w, h));
                slint::platform::update_timers_and_animations();
                save_shot(&format!("{prefix}-{}x{}", w as u32, h as u32));
            }
            viewer
                .window()
                .set_size(slint::LogicalSize::new(1440., 900.));
            slint::platform::update_timers_and_animations();
        }
    };
    let parse_tick_of = |details: SharedString| -> Option<u64> {
        let (_, rest) = details.rsplit_once("Tick ")?;
        rest.split_whitespace().next()?.parse().ok()
    };
    let parse_timeline = || -> (u64, u64, bool) {
        let label = viewer.get_duck_timeline_label();
        let parts: Vec<&str> = label.split_whitespace().collect();
        let now = parts[0].parse::<u64>().unwrap();
        let total = parts[2].parse::<u64>().unwrap();
        let seeking = label.contains('(');
        (now, total, seeking)
    };
    let reachable_actions = || -> std::collections::BTreeSet<String> {
        use std::collections::{BTreeSet, VecDeque};
        let start = viewer.get_training_focus();
        let mut seen_focus = BTreeSet::new();
        let mut seen_ids = BTreeSet::new();
        let mut queue = VecDeque::new();
        seen_focus.insert(start);
        queue.push_back(start);
        while let Some(f) = queue.pop_front() {
            viewer.set_training_focus(f);
            seen_ids.insert(training_controls::selected_id(&viewer).into_owned());
            for action in [
                UiAction::Up,
                UiAction::Down,
                UiAction::Left,
                UiAction::Right,
            ] {
                viewer.set_training_focus(f);
                handle_ui_action(&viewer, action);
                let next = viewer.get_training_focus();
                if seen_focus.insert(next) {
                    queue.push_back(next);
                }
            }
        }
        viewer.set_training_focus(start);
        seen_ids
    };
    install_ui_navigation(&viewer);

    // 1. Default view shows population behavior summary, cycles chart scope, and exposes all controls via D-pad.
    wait(&|| viewer.get_duck_best_frame().size().width > 0);
    save_all_viewports("01-default");
    assert!(
        viewer.get_duck_behavior_summary().contains("Run "),
        "behavior summary: {}",
        viewer.get_duck_behavior_summary()
    );
    let best_nav = reachable_actions();
    for expected in [
        "training.duck.lens",
        "training.duck.brain.vs_scripted",
        "training.duck.replay.toggle",
        "training.duck.chart_view",
        "training.duck.chart_scope",
        "training.duck.insights",
        "training.duck.brain.best",
    ] {
        assert!(
            best_nav.contains(expected),
            "expected {expected} reachable via D-pad on Best view; got {best_nav:?}"
        );
    }
    // Cycle through all 5 flexible chart views, verifying sub-mode D-pad reachability,
    // dynamic legends, and direct score-row jump to Terms.
    assert_eq!(viewer.get_duck_chart_view_label(), "Progress");
    assert_eq!(viewer.get_duck_chart_legend().row_count(), 4);
    activate("training.duck.chart_view");
    assert_eq!(viewer.get_duck_chart_view_label(), "Doors");
    activate("training.duck.chart_view");
    assert_eq!(viewer.get_duck_chart_view_label(), "Behavior");
    assert_eq!(viewer.get_duck_chart_sub_label(), "Skills");
    assert!(reachable_actions().contains("training.duck.term"));
    save_all_viewports("01b-behavior");
    activate("training.duck.term");
    assert_eq!(viewer.get_duck_chart_sub_label(), "Motor");
    activate("training.duck.chart_view");
    assert_eq!(viewer.get_duck_chart_view_label(), "Mutation");
    save_all_viewports("01c-mutation");
    activate("training.duck.chart_view");
    assert_eq!(viewer.get_duck_chart_view_label(), "Terms");
    assert!(viewer.get_duck_chart_terms_active());
    assert!(reachable_actions().contains("training.duck.term"));
    activate("training.duck.term.2");
    assert_eq!(viewer.get_duck_term(), 2);
    assert_eq!(viewer.get_duck_chart_sub_label(), "Hops");
    save_all_viewports("01d-terms");
    activate("training.duck.chart_view");
    assert_eq!(viewer.get_duck_chart_view_label(), "Progress");
    assert!(!viewer.get_duck_chart_terms_active());
    activate("training.preview.current");
    let latest_nav = reachable_actions();
    assert!(
        latest_nav.contains("training.duck.brain.vs_scripted"),
        "expected Vs Scripted reachable on Latest view; got {latest_nav:?}"
    );
    activate("training.preview.best");

    assert_eq!(viewer.get_duck_chart_scope_label(), "All");
    activate("training.duck.chart_scope");
    assert_eq!(viewer.get_duck_chart_scope_label(), "Tier");
    activate("training.duck.chart_scope");
    assert_eq!(viewer.get_duck_chart_scope_label(), "100g");
    activate("training.duck.chart_scope");
    assert_eq!(viewer.get_duck_chart_scope_label(), "All");

    // 2. B2 regression + Random course lens: cycling Best -> Challenge -> Random -> Best
    //    rolls fresh champion courses on Random and must NOT reset the paused Best replay
    //    when the background Challenge search finishes later.
    assert_eq!(viewer.get_duck_best_lens_label(), "Best");
    activate("training.duck.lens");
    assert_eq!(viewer.get_duck_best_lens_label(), "Challenge");
    activate("training.duck.lens");
    assert_eq!(viewer.get_duck_best_lens_label(), "Random");
    assert_eq!(viewer.get_duck_right_heading(), "Random course");
    wait(&|| viewer.get_duck_best_id().starts_with("Random "));
    let first_random_details = viewer.get_duck_best_details().to_string();
    assert!(
        reachable_actions().contains("training.duck.random_next"),
        "expected Next random course reachable via D-pad in Random lens"
    );
    save_all_viewports("01e-random");
    activate("training.duck.random_next");
    wait(&|| viewer.get_duck_best_details().as_str() != first_random_details);
    let second_random_details = viewer.get_duck_best_details().to_string();
    assert_ne!(
        first_random_details.contains("Left door"),
        second_random_details.contains("Left door"),
        "random_next should alternate door sides: {first_random_details} -> {second_random_details}"
    );
    activate("training.duck.lens");
    assert_eq!(viewer.get_duck_best_lens_label(), "Best");

    // 3. Brain Inspector: clicking Brain again on the active pane toggles it closed;
    //    reopening verifies B1 exact midpoint seek, delayed trace convergence, Next Event,
    //    and full D-pad reachability across timeline & comparison controls.
    activate("training.duck.brain.best");
    assert_eq!(viewer.get_duck_inspect(), 1);
    activate("training.duck.brain.best");
    assert_eq!(viewer.get_duck_inspect(), -1);
    activate("training.duck.brain.best");
    assert_eq!(viewer.get_duck_inspect(), 1);
    activate("training.duck.brain.step");
    wait(&|| viewer.get_duck_drivers().row_count() == 8);
    assert_eq!(
        viewer.get_duck_units().row_count(),
        spacewars_ai::c3::RECURRENT_UNITS
    );
    assert_eq!(
        viewer.get_duck_memory_units().row_count(),
        spacewars_ai::c3::RECURRENT_UNITS
    );
    assert!(!viewer.get_duck_timeline_label().is_empty());

    let brain_nav = reachable_actions();
    for expected in [
        "training.duck.brain.polar_scale",
        "training.duck.brain.step_back",
        "training.duck.brain.next_event",
        "training.duck.brain.lesion",
        "training.duck.brain.vs_scripted",
        "training.duck.brain.archive",
        "training.duck.brain.close",
    ] {
        assert!(
            brain_nav.contains(expected),
            "expected {expected} reachable via D-pad in Brain Inspector; got {brain_nav:?}"
        );
    }

    // B1: Scrub to exact midpoint and verify asynchronous seek converges all the way
    // past the 96-tick buffer ceiling while paused.
    viewer.invoke_duck_scrub(0.5);
    wait(&|| {
        let (_, _, seeking) = parse_timeline();
        !seeking && viewer.get_duck_drivers().row_count() == 8
    });
    let (mid_tick, total_ticks, _) = parse_timeline();
    let expected_mid = (0.5 * total_ticks as f64).round() as u64;
    assert_eq!(
        mid_tick, expected_mid,
        "scrub(0.5) must arrive at exact midpoint {expected_mid}/{total_ticks}, got {mid_tick}"
    );
    // Log/Lin polar radial scale toggle routes through live UI command dispatch and
    // re-renders immediately while paused without advancing the replay tick.
    assert!(viewer.get_duck_brain_polar_log_scale());
    let polar_log_bytes = viewer
        .get_duck_polar()
        .to_rgb8()
        .unwrap()
        .as_bytes()
        .to_vec();
    assert!(ui_activation::activate(
        &viewer,
        "training.duck.brain.polar_scale"
    ));
    assert!(!viewer.get_duck_brain_polar_log_scale());
    assert_eq!(parse_timeline().0, mid_tick);
    let polar_lin_bytes = viewer
        .get_duck_polar()
        .to_rgb8()
        .unwrap()
        .as_bytes()
        .to_vec();
    assert_ne!(
        polar_lin_bytes, polar_log_bytes,
        "toggling polar scale from Log to Lin must redraw the paused radar"
    );
    assert!(ui_activation::activate(
        &viewer,
        "training.duck.brain.polar_scale"
    ));
    assert!(viewer.get_duck_brain_polar_log_scale());
    assert_eq!(parse_timeline().0, mid_tick);
    assert_eq!(
        viewer.get_duck_polar().to_rgb8().unwrap().as_bytes(),
        polar_log_bytes.as_slice(),
        "toggling polar scale back to Log must restore the exact paused radar"
    );
    save_all_viewports("02-brain-inspector");

    // B2 continued: poll extra time so any in-flight Challenge search completes,
    // verifying it does not reset the paused Best Inspector replay.
    let settle = std::time::Instant::now() + Duration::from_millis(400);
    while std::time::Instant::now() < settle {
        std::thread::sleep(Duration::from_millis(10));
        slint::platform::update_timers_and_animations();
    }
    assert_eq!(
        parse_timeline().0,
        expected_mid,
        "late Challenge result must not reset paused Best Inspector replay"
    );

    activate("training.duck.brain.step_back");
    wait(&|| !parse_timeline().2);
    assert_eq!(parse_timeline().0, mid_tick - 10);

    // Next Event jumps asynchronously to a future event without error.
    let before_event = parse_timeline().0;
    activate("training.duck.brain.next_event");
    wait(&|| !parse_timeline().2);
    assert_eq!(viewer.get_training_error(), "");
    assert_ne!(
        parse_timeline().0,
        before_event,
        "Next Event should move to a different event tick"
    );

    // B3: Champion vs Scripted blocks inspecting Scripted on every path.
    activate("training.duck.brain.vs_scripted");
    assert!(viewer.get_duck_compare());
    assert_eq!(viewer.get_duck_compare_mode(), 2);
    assert_eq!(viewer.get_duck_inspect(), 0);
    assert_eq!(viewer.get_duck_right_heading(), "Scripted");
    assert!(
        !ui_activation::activate(&viewer, "training.duck.brain.best"),
        "Inspecting Scripted pane must be disabled"
    );
    assert!(
        !ui_activation::activate(&viewer, "training.preview.best"),
        "Selecting Scripted rail button while inspecting must be disabled"
    );
    assert_eq!(viewer.get_duck_inspect(), 0);
    wait(&|| viewer.get_duck_current_frame().size().width > 0);
    save_all_viewports("03-vs-scripted");

    // B1 paired seek sync: scrub in Archive mode and verify both panes land on the exact same tick.
    activate("training.duck.brain.archive");
    assert_eq!(viewer.get_duck_compare_mode(), 3);
    assert!(viewer.get_duck_left_heading().starts_with("Archive G"));
    let archive_nav = reachable_actions();
    for expected in [
        "training.duck.brain.archive_prev",
        "training.duck.brain.archive_next",
    ] {
        assert!(
            archive_nav.contains(expected),
            "expected {expected} reachable in Archive mode; got {archive_nav:?}"
        );
    }
    wait(&|| {
        parse_tick_of(viewer.get_duck_current_details()).is_some()
            && parse_tick_of(viewer.get_duck_best_details()).is_some()
    });
    let (_, arch_total, _) = parse_timeline();
    let expected_arch_tick = (0.1 * arch_total as f64).round() as u64;
    assert!(
        expected_arch_tick > 150,
        "archive timeline total should allow forward scrub past buffer ceiling, got {arch_total}"
    );
    viewer.invoke_duck_scrub(0.1);
    wait(&|| {
        !parse_timeline().2
            && parse_tick_of(viewer.get_duck_current_details()) == Some(expected_arch_tick)
            && parse_tick_of(viewer.get_duck_best_details()) == Some(expected_arch_tick)
    });
    save_all_viewports("03b-archive");
    activate("training.duck.brain.archive_next");
    assert_eq!(viewer.get_duck_compare_mode(), 3);

    // Live brain lesion cycling: NoMemory zeroes carried leaky-recurrent hidden state and resets on close.
    assert!(!viewer.get_duck_lesion_active());
    assert_eq!(viewer.get_duck_lesion_label(), "Lesion");
    activate("training.duck.brain.lesion");
    assert!(viewer.get_duck_lesion_active());
    assert_eq!(viewer.get_duck_lesion_label(), "No Mem");
    activate("training.duck.brain.step");
    wait(&|| {
        viewer
            .get_duck_inspect_status()
            .contains("LESION: No Memory")
    });
    assert_eq!(
        viewer.get_duck_memory_units().row_count(),
        spacewars_ai::c3::RECURRENT_UNITS
    );
    for u in 0..spacewars_ai::c3::RECURRENT_UNITS {
        assert_eq!(
            viewer.get_duck_memory_units().row_data(u).unwrap(),
            0.0,
            "NoMemory lesion must clamp leaky memory unit {u} to 0.0"
        );
    }

    activate("training.duck.brain.close");
    assert!(!viewer.get_duck_lesion_active());
    assert_eq!(viewer.get_duck_lesion_label(), "Lesion");
    assert!(!viewer.get_duck_compare());
    assert_eq!(viewer.get_duck_inspect(), -1);

    // 4. Insights panel: runs read-only duck_analysis, D-pad reaches header buttons,
    //    and B4 Watch still works even if the member's genome file is pruned from disk.
    activate("training.duck.insights");
    assert!(viewer.get_duck_insights());
    wait(&|| {
        !viewer.get_duck_insights_loading() && viewer.get_duck_insights_senses().row_count() == 8
    });
    assert!(viewer.get_duck_insights_tiers().row_count() >= 1);
    assert!(viewer.get_duck_insights_archetypes().row_count() >= 1);
    assert!(viewer.get_duck_insights_watch_enabled());
    assert_eq!(viewer.get_duck_insights_error(), "");
    assert!(!viewer.get_duck_insights_pop().is_empty());
    assert!(!viewer.get_duck_insights_arc().is_empty());
    let insights_nav = reachable_actions();
    for expected in [
        "training.duck.insights.scope",
        "training.duck.insights.refresh",
        "training.duck.insights",
        "training.duck.insights.watch.0",
    ] {
        assert!(
            insights_nav.contains(expected),
            "expected {expected} reachable via D-pad in Insights; got {insights_nav:?}"
        );
    }
    if viewer.get_duck_insights_has_distinct() {
        assert!(
            insights_nav.contains("training.duck.insights.watch_pair"),
            "expected Watch pair reachable via D-pad in Insights; got {insights_nav:?}"
        );
    }
    save_all_viewports("04-insights");

    // B4 + N1: Simulate live retention pruning every genome file on disk, then
    // navigate via D-pad at 800×480 to Watch archetype 0 and press Confirm!
    let genomes_dir = run_dir.join("genomes");
    let backup_dir = root.path().join("genomes-backup");
    std::fs::rename(&genomes_dir, &backup_dir).unwrap();
    viewer
        .window()
        .set_size(slint::LogicalSize::new(800., 480.));
    slint::platform::update_timers_and_animations();
    for _ in 0..32 {
        if training_controls::selected_id(&viewer) == "training.duck.insights.watch.0" {
            break;
        }
        handle_ui_action(&viewer, UiAction::Down);
    }
    assert_eq!(
        training_controls::selected_id(&viewer),
        "training.duck.insights.watch.0"
    );
    handle_ui_action(&viewer, UiAction::Confirm);
    assert!(!viewer.get_duck_insights());
    assert!(viewer.get_duck_compare());
    assert_eq!(viewer.get_duck_compare_mode(), 4);
    assert_eq!(viewer.get_training_error(), "");
    // N1: Watch immediately displays the watched archetype (left pane) and focuses its rail button.
    assert_eq!(viewer.get_training_preview_mode(), 1);
    assert_eq!(viewer.get_training_focus(), 4);
    assert_eq!(
        training_controls::selected_id(&viewer),
        "training.preview.current"
    );
    wait(&|| viewer.get_duck_current_frame().size().width > 0);

    // N1: At 800x480, tapping the Compare rail buttons switches panes without ending comparison.
    viewer
        .window()
        .set_size(slint::LogicalSize::new(800., 480.));
    slint::platform::update_timers_and_animations();
    viewer.window().take_snapshot().unwrap();
    // Rail starts at x=10, y=62; padding 5/4, title 17+4=21 => button 0 center y ≈ 62+4+17+4+15 = 102, button 1 y ≈ 136, End compare y ≈ 170.
    click(&viewer, 63., 102.);
    assert!(
        viewer.get_duck_compare(),
        "tapping Compare left rail button at 800x480 must keep comparison active"
    );
    assert_eq!(viewer.get_training_preview_mode(), 1);
    click(&viewer, 63., 136.);
    assert!(
        viewer.get_duck_compare(),
        "tapping Compare right rail button at 800x480 must keep comparison active"
    );
    assert_eq!(viewer.get_training_preview_mode(), 2);
    click(&viewer, 63., 170.);
    assert!(
        !viewer.get_duck_compare(),
        "tapping End compare rail button at 800x480 must exit comparison"
    );
    assert_eq!(viewer.get_duck_compare_mode(), 0);
    // N1: Exiting comparison restores focus to the visible return_mode rail button (5 = Best),
    // so pressing Confirm again does NOT unexpectedly launch Both doors.
    assert_eq!(viewer.get_training_focus(), 5);
    assert_eq!(
        training_controls::selected_id(&viewer),
        "training.preview.best"
    );
    handle_ui_action(&viewer, UiAction::Confirm);
    assert!(
        !viewer.get_duck_compare(),
        "Confirm after End compare must stay on Best, not start Both doors"
    );

    // N4: Failed Insights refresh after scope change surfaces error prominently,
    // keeps analyzed scope label honest, and disables stale Watch buttons.
    // (`genomes/` is still moved aside, so switching scope triggers a failing refresh.)
    activate("training.duck.insights");
    activate("training.duck.insights.scope");
    wait(&|| !viewer.get_duck_insights_loading());
    assert!(
        viewer
            .get_duck_insights_error()
            .starts_with("Showing Active G2 (Watch off)"),
        "failed refresh must place retained scope/gen before error detail, got: {}",
        viewer.get_duck_insights_error()
    );
    assert!(
        !viewer.get_duck_insights_watch_enabled()
            && !viewer.get_duck_insights_distinct_watch_enabled(),
        "stale/errored Insights must disable Watch and Watch pair buttons"
    );
    assert!(
        viewer.get_duck_insights_overview().contains("Active"),
        "retained overview must still identify analyzed scope (Active), got {}",
        viewer.get_duck_insights_overview()
    );
    viewer.invoke_duck_insights_watch(0);
    assert!(
        !viewer.get_duck_compare(),
        "Watch must be refused while Insights snapshot is stale/errored"
    );

    // Restore genomes directory and verify B4 historical replay (Gen 1 of 2-gen run)
    // explicitly states Checkpoint Gen 2 vs replay Gen 1.
    std::fs::rename(&backup_dir, &genomes_dir).unwrap();
    let (g1_rec, g1_hist) = engine_agent::trainer::Trainer::read_replay(&run_dir, Some(1)).unwrap();
    let hist_viewer = MainWindow::new().unwrap();
    hist_viewer
        .window()
        .set_size(slint::LogicalSize::new(1024., 768.));
    hist_viewer.set_launcher_visible(true);
    let hist_root = tempfile::tempdir().unwrap();
    let _hist_job = training_controls::install_with_replay(
        &hist_viewer,
        hist_root.path().to_owned(),
        Some((run_dir, g1_rec, g1_hist)),
        None,
    )
    .unwrap();
    hist_viewer.show().unwrap();
    assert!(ui_activation::activate(
        &hist_viewer,
        "training.duck.insights"
    ));
    let hist_deadline = std::time::Instant::now() + Duration::from_secs(60);
    while hist_viewer.get_duck_insights_loading()
        || hist_viewer.get_duck_insights_overview().is_empty()
    {
        assert!(std::time::Instant::now() < hist_deadline);
        std::thread::sleep(Duration::from_millis(5));
        slint::platform::update_timers_and_animations();
    }
    assert!(
        hist_viewer
            .get_duck_insights_overview()
            .contains("Checkpoint Gen 2 (replay Gen 1)"),
        "historical replay Insights must distinguish checkpoint vs replay gen: {}",
        hist_viewer.get_duck_insights_overview()
    );
}

#[test]
fn remote_head_attaches_streams_toggles_read_only_steers_and_detaches_without_stopping_server() {
    slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
    let server_root = tempfile::tempdir().unwrap();
    let server =
        engine_agent::remote::ManagedServer::start(engine_agent::remote::ManagedServeOptions {
            root: server_root.path().to_path_buf(),
            watch_dirs: Vec::new(),
            serve: engine_agent::remote::ServeOptions {
                bind: "127.0.0.1:0".into(),
                host_name: Some("framework".into()),
                advertise_mdns: false,
                read_only: false,
            },
            auto_start: true,
            default_config: engine_agent::trainer::TrainerConfig {
                population: 4,
                tournament: 2,
                cases_per_generation: 1,
                generations: 2,
                workers: 2,
                islands: 1,
                case_mix: vec![engine_common::CoursePattern::ClockDuck(
                    engine_common::ClockDuckCoursePattern::Steps,
                )],
                auto_curriculum: true,
                ..Default::default()
            },
        })
        .unwrap();
    let addr = server.local_addr().to_string();

    let viewer = MainWindow::new().unwrap();
    viewer
        .window()
        .set_size(slint::LogicalSize::new(1440., 900.));
    viewer.set_launcher_visible(true);
    let client_root = tempfile::tempdir().unwrap();
    let _job = training_controls::install_with_remote(
        &viewer,
        client_root.path().to_owned(),
        training_controls::RemoteStartup {
            address: addr.clone(),
            read_only: false,
        },
    )
    .unwrap();
    viewer.show().unwrap();

    let wait = |condition: &dyn Fn() -> bool, label: &str| {
        let deadline = std::time::Instant::now() + Duration::from_secs(60);
        while !condition() {
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for {label}: status={} err={}",
                viewer.get_training_status_code(),
                viewer.get_training_error()
            );
            std::thread::sleep(Duration::from_millis(10));
            slint::platform::update_timers_and_animations();
        }
    };

    wait(
        &|| viewer.get_duck_remote_active() && viewer.get_duck_remote_host() == "framework",
        "remote welcome",
    );
    wait(
        &|| viewer.get_training_points().row_count() >= 2,
        "remote 2 generations completed",
    );
    wait(
        &|| viewer.get_training_status_code() == "completed",
        "remote completed",
    );
    assert!(!viewer.get_duck_remote_read_only());
    assert!(viewer.get_training_can_start());
    assert!(
        client_root.path().join("training-remotes.toml").exists(),
        "connecting via --training-remote must bookmark the host"
    );

    if let Some(dir) = std::env::var_os("SPACEWARS_UI_PREVIEW_DIR").map(std::path::PathBuf::from) {
        std::fs::create_dir_all(&dir).unwrap();
        for (w, h) in [(1440., 900.), (800., 480.)] {
            viewer.window().set_size(slint::LogicalSize::new(w, h));
            slint::platform::update_timers_and_animations();
            let pixels = viewer.window().take_snapshot().unwrap();
            let file = std::fs::File::create(
                dir.join(format!("remote-ctrl-{}x{}.png", w as u32, h as u32)),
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
        viewer
            .window()
            .set_size(slint::LogicalSize::new(1440., 900.));
        slint::platform::update_timers_and_animations();
    }

    // Toggling View-only disables control actions (New run / Pause / Edit) while keeping Brain & Insights usable.
    assert!(ui_activation::activate(
        &viewer,
        "training.duck.remote_read_only"
    ));
    wait(&|| viewer.get_duck_remote_read_only(), "read-only toggle");
    assert!(!viewer.get_training_can_start());
    assert!(!viewer.get_duck_can_edit());

    // Remote Insights runs on the server and returns watchable archetypes.
    assert!(ui_activation::activate(&viewer, "training.duck.insights"));
    wait(
        &|| !viewer.get_duck_insights_loading() && !viewer.get_duck_insights_overview().is_empty(),
        "remote insights completion",
    );
    assert!(
        viewer.get_duck_insights_error().is_empty(),
        "remote insights error: {}",
        viewer.get_duck_insights_error()
    );
    assert!(ui_activation::activate(&viewer, "training.duck.insights"));

    // Switching host back to Local detaches cleanly without stopping or crashing the remote server.
    assert!(ui_activation::activate(&viewer, "training.host.next"));
    assert!(!viewer.get_duck_remote_active());
    assert!(viewer.get_training_host_picker_visible());
    assert_eq!(viewer.get_training_host_label(), "Host: Local");

    // Re-attaching via the host picker reconnects straight back to the same remote run!
    assert!(ui_activation::activate(&viewer, "training.host.next"));
    wait(
        &|| {
            viewer.get_duck_remote_active()
                && viewer.get_duck_remote_host() == "framework"
                && viewer.get_training_points().row_count() >= 2
        },
        "re-attach via host picker",
    );

    drop(_job);
    server.shutdown();

    // Also verify `WatchServer` exposes multiple existing runs (a live background trainer +
    // an older completed run) and lets the UI head flip between them via the header run pill.
    let watch_parent = tempfile::tempdir().unwrap();
    let mut old_cfg = engine_agent::trainer::TrainerConfig {
        population: 4,
        tournament: 2,
        cases_per_generation: 1,
        generations: 1,
        workers: 2,
        islands: 1,
        case_mix: vec![engine_common::CoursePattern::ClockDuck(
            engine_common::ClockDuckCoursePattern::Steps,
        )],
        auto_curriculum: true,
        ..Default::default()
    };
    {
        let mut old_t = engine_agent::trainer::Trainer::new(
            old_cfg.clone(),
            watch_parent.path().join("old-run"),
        )
        .unwrap();
        old_t.run_generation().unwrap();
    }
    old_cfg.generations = 3;
    let mut live_t =
        engine_agent::trainer::Trainer::new(old_cfg, watch_parent.path().join("live-bg")).unwrap();
    live_t.run_generation().unwrap();

    let watch_server =
        engine_agent::remote::WatchServer::start(engine_agent::remote::WatchServeOptions {
            paths: vec![watch_parent.path().to_path_buf()],
            serve: engine_agent::remote::ServeOptions {
                bind: "127.0.0.1:0".into(),
                host_name: Some("garden".into()),
                advertise_mdns: false,
                read_only: false,
            },
        })
        .unwrap();
    let watch_viewer = MainWindow::new().unwrap();
    watch_viewer
        .window()
        .set_size(slint::LogicalSize::new(1440., 900.));
    watch_viewer.set_launcher_visible(true);
    let watch_client_root = tempfile::tempdir().unwrap();
    let _watch_job = training_controls::install_with_remote(
        &watch_viewer,
        watch_client_root.path().to_owned(),
        training_controls::RemoteStartup {
            address: watch_server.local_addr().to_string(),
            read_only: false,
        },
    )
    .unwrap();
    watch_viewer.show().unwrap();

    let wait_watch = |condition: &dyn Fn() -> bool, label: &str| {
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while !condition() {
            assert!(
                std::time::Instant::now() < deadline,
                "watch timed out waiting for {label}: status={} run={} err={}",
                watch_viewer.get_training_status_code(),
                watch_viewer.get_duck_remote_run_label(),
                watch_viewer.get_training_error()
            );
            std::thread::sleep(Duration::from_millis(10));
            slint::platform::update_timers_and_animations();
        }
    };
    wait_watch(
        &|| {
            watch_viewer.get_duck_remote_has_runs()
                && watch_viewer.get_duck_remote_run_label() == "live-bg · LIVE ▾"
                && watch_viewer.get_training_status_code() == "running"
        },
        "watch opens live background run",
    );

    if let Some(dir) = std::env::var_os("SPACEWARS_UI_PREVIEW_DIR").map(std::path::PathBuf::from) {
        std::fs::create_dir_all(&dir).unwrap();
        for (w, h) in [(1440., 900.), (800., 480.)] {
            watch_viewer
                .window()
                .set_size(slint::LogicalSize::new(w, h));
            slint::platform::update_timers_and_animations();
            let pixels = watch_viewer.window().take_snapshot().unwrap();
            let file = std::fs::File::create(
                dir.join(format!("remote-watch-{}x{}.png", w as u32, h as u32)),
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

    assert!(ui_activation::activate(
        &watch_viewer,
        "training.duck.remote_run.next"
    ));
    wait_watch(
        &|| {
            watch_viewer.get_duck_remote_run_label() == "old-run ▾"
                && watch_viewer.get_training_status_code() == "completed"
        },
        "watch switches to old completed run",
    );

    drop(_watch_job);
    drop(live_t);
    watch_server.shutdown();
}

#[test]
fn runs_dashboard_cards_overlay_race_and_ab_champion_compare() {
    use slint::Model;
    let _ = slint::platform::set_platform(Box::new(TestPlatform));

    let watch_parent = tempfile::tempdir().unwrap();
    let base_cfg = engine_agent::trainer::TrainerConfig {
        population: 4,
        tournament: 2,
        cases_per_generation: 1,
        generations: 10,
        workers: 2,
        islands: 1,
        case_mix: vec![engine_common::CoursePattern::ClockDuck(
            engine_common::ClockDuckCoursePattern::Steps,
        )],
        auto_curriculum: true,
        adaptive_mutation: false,
        ..Default::default()
    };

    // Completed earlier run (`s1-A-pin-only`: 2/2 gens).
    {
        let mut cfg = base_cfg.clone();
        cfg.seed = 1;
        cfg.generations = 2;
        let mut t =
            engine_agent::trainer::Trainer::new(cfg, watch_parent.path().join("s1-A-pin-only"))
                .unwrap();
        t.run_generation().unwrap();
        t.run_generation().unwrap();
    }

    // Two concurrent live runs (`s2-A-pin-only`: 3/10 gens, `s2-B-portfolio`: 2/10 gens with adaptive portfolio).
    let mut live_a = {
        let mut cfg = base_cfg.clone();
        cfg.seed = 2;
        engine_agent::trainer::Trainer::new(cfg, watch_parent.path().join("s2-A-pin-only")).unwrap()
    };
    live_a.run_generation().unwrap();
    live_a.run_generation().unwrap();
    live_a.run_generation().unwrap();

    let mut live_b = {
        let mut cfg = base_cfg;
        cfg.seed = 2;
        cfg.adaptive_mutation = true;
        cfg.islands = 2;
        engine_agent::trainer::Trainer::new(cfg, watch_parent.path().join("s2-B-portfolio"))
            .unwrap()
    };
    live_b.run_generation().unwrap();
    live_b.run_generation().unwrap();

    let watch_server =
        engine_agent::remote::WatchServer::start(engine_agent::remote::WatchServeOptions {
            paths: vec![watch_parent.path().to_path_buf()],
            serve: engine_agent::remote::ServeOptions {
                bind: "127.0.0.1:0".into(),
                host_name: Some("garden".into()),
                advertise_mdns: false,
                read_only: false,
            },
        })
        .unwrap();

    let viewer = MainWindow::new().unwrap();
    viewer
        .window()
        .set_size(slint::LogicalSize::new(1440., 900.));
    viewer.set_launcher_visible(true);
    let client_root = tempfile::tempdir().unwrap();
    let _job = training_controls::install_with_remote(
        &viewer,
        client_root.path().to_owned(),
        training_controls::RemoteStartup {
            address: watch_server.local_addr().to_string(),
            read_only: false,
        },
    )
    .unwrap();
    viewer.show().unwrap();

    let wait = |condition: &dyn Fn() -> bool, label: &str| {
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while !condition() {
            assert!(
                std::time::Instant::now() < deadline,
                "runs dashboard timed out waiting for {label}: count={} open={} items={} legend={} err={}",
                viewer.get_duck_runs_count(),
                viewer.get_duck_runs_open(),
                viewer.get_duck_queue_items().row_count(),
                viewer.get_duck_runs_race_legend().row_count(),
                viewer.get_training_error()
            );
            std::thread::sleep(Duration::from_millis(10));
            slint::platform::update_timers_and_animations();
        }
    };

    // Wait for all 3 runs to be discovered and the Runs rail button to appear.
    wait(
        &|| viewer.get_duck_runs_count() == 3 && viewer.get_training_points().row_count() >= 1,
        "3 runs catalog received",
    );

    // Open Training Manager via rail command; on a watch host (no queue), the
    // Overlay Race chart defaults open and auto-fills all 3 runs off-thread.
    assert!(ui_activation::activate(&viewer, "training.duck.runs"));
    wait(
        &|| {
            viewer.get_duck_runs_open()
                && viewer.get_duck_runs_race_chart_open()
                && viewer.get_duck_queue_items().row_count() == 3
                && viewer.get_duck_runs_race_legend().row_count() == 3
                && viewer.get_duck_runs_race_plot().size().width > 0
                && viewer.get_duck_runs_race_empty().is_empty()
        },
        "runs dashboard items and overlay race chart rendered",
    );
    assert!(
        !viewer.get_duck_focus_tip().is_empty(),
        "keyboard focus should populate footer tooltip"
    );

    // Every item has a non-empty sparkline image and distinct metadata.
    for i in 0..3 {
        let row = viewer.get_duck_queue_items().row_data(i).unwrap();
        assert!(
            row.has_sparkline && row.sparkline.size().width > 0,
            "item {i} sparkline missing"
        );
        assert!(!row.detail_line.is_empty());
        assert!(!row.progress_label.is_empty());
    }

    // Optional visual preview capture at both 1440x900 and 800x480.
    let save_preview = |name: &str, w: f32, h: f32| {
        if let Some(dir) =
            std::env::var_os("SPACEWARS_UI_PREVIEW_DIR").map(std::path::PathBuf::from)
        {
            std::fs::create_dir_all(&dir).unwrap();
            viewer.window().set_size(slint::LogicalSize::new(w, h));
            slint::platform::update_timers_and_animations();
            let pixels = viewer.window().take_snapshot().unwrap();
            let file =
                std::fs::File::create(dir.join(format!("{name}-{}x{}.png", w as u32, h as u32)))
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
    };
    save_preview("runs-dashboard", 1440., 900.);
    save_preview("runs-dashboard", 800., 480.);
    viewer
        .window()
        .set_size(slint::LogicalSize::new(1440., 900.));
    slint::platform::update_timers_and_animations();

    // Cycle race metric across Progress -> Champ % -> Pop % -> Fall % -> Run % -> Progress.
    for expected in ["Champ %", "Pop %", "Fall %", "Run %", "Progress"] {
        assert!(ui_activation::activate(
            &viewer,
            "training.duck.runs.metric"
        ));
        assert_eq!(viewer.get_duck_runs_race_metric(), expected);
    }

    // Toggle card 0 out of and back into the Overlay Race.
    assert!(ui_activation::activate(
        &viewer,
        "training.duck.runs.race.0"
    ));
    assert_eq!(viewer.get_duck_runs_race_legend().row_count(), 2);
    assert!(ui_activation::activate(
        &viewer,
        "training.duck.runs.race.0"
    ));
    assert_eq!(viewer.get_duck_runs_race_legend().row_count(), 3);

    // One-click Watch on the completed run (`s1-A-pin-only`, last row after the two LIVE runs).
    let completed_idx = (0..3)
        .find(|&i| viewer.get_duck_queue_items().row_data(i).unwrap().run_name == "s1-A-pin-only")
        .expect("s1-A-pin-only row");
    assert!(ui_activation::activate(
        &viewer,
        &format!("training.duck.runs.open.{completed_idx}")
    ));
    wait(
        &|| {
            !viewer.get_duck_runs_open()
                && viewer.get_duck_remote_run_label() == "s1-A-pin-only ▾"
                && viewer.get_training_status_code() == "completed"
        },
        "open completed run from dashboard",
    );

    // Re-open Training Manager and launch 2-click Run A vs Run B Champion Compare!
    assert!(ui_activation::activate(&viewer, "training.duck.runs"));
    wait(&|| viewer.get_duck_runs_open(), "reopen runs dashboard");

    let live_idx = (0..3)
        .find(|&i| viewer.get_duck_queue_items().row_data(i).unwrap().run_name == "s2-A-pin-only")
        .expect("s2-A-pin-only row");
    assert!(ui_activation::activate(
        &viewer,
        &format!("training.duck.runs.compare.{live_idx}")
    ));
    assert_eq!(viewer.get_duck_runs_compare_a(), "s2-A-pin-only");

    assert!(ui_activation::activate(
        &viewer,
        &format!("training.duck.runs.compare.{completed_idx}")
    ));
    wait(
        &|| {
            !viewer.get_duck_runs_open()
                && viewer.get_duck_compare()
                && viewer.get_duck_compare_mode() == 4
                && viewer.get_duck_current_frame().size().width > 0
                && viewer.get_duck_best_frame().size().width > 0
        },
        "Run A vs Run B champion playback active",
    );
    assert!(viewer.get_duck_left_heading().contains("s2-A-pin-only"));
    assert!(viewer.get_duck_right_heading().contains("s1-A-pin-only"));
    assert!(viewer.get_duck_compare_banner().contains(" vs. "));
    save_preview("runs-compare-ab", 1440., 900.);

    // End compare restores cleanly.
    assert!(ui_activation::activate(
        &viewer,
        "training.duck.brain.compare"
    ));
    assert!(!viewer.get_duck_compare());

    drop(_job);
    drop(live_a);
    drop(live_b);
    watch_server.shutdown();
}

#[test]
fn remote_fifo_queue_ui_enqueues_reorders_removes_and_syncs_live() {
    slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
    let server_root = tempfile::tempdir().unwrap();
    let server =
        engine_agent::remote::ManagedServer::start(engine_agent::remote::ManagedServeOptions {
            root: server_root.path().to_path_buf(),
            watch_dirs: Vec::new(),
            serve: engine_agent::remote::ServeOptions {
                bind: "127.0.0.1:0".into(),
                host_name: Some("framework-q".into()),
                advertise_mdns: false,
                read_only: false,
            },
            auto_start: false,
            default_config: engine_agent::trainer::TrainerConfig::clock_crow(),
        })
        .unwrap();

    let viewer = MainWindow::new().unwrap();
    viewer
        .window()
        .set_size(slint::LogicalSize::new(1440., 900.));
    viewer.set_launcher_visible(true);
    let client_root = tempfile::tempdir().unwrap();
    let _job = training_controls::install_with_remote(
        &viewer,
        client_root.path().to_owned(),
        training_controls::RemoteStartup {
            address: server.local_addr().to_string(),
            read_only: false,
        },
    )
    .unwrap();
    viewer.show().unwrap();

    // First trainer startup hashes the unoptimized test executable for `runtime_id()`.
    let wait = |condition: &dyn Fn() -> bool, label: &str| {
        let deadline = std::time::Instant::now() + Duration::from_secs(45);
        while !condition() {
            assert!(
                std::time::Instant::now() < deadline,
                "queue UI timed out waiting for {label}: avail={} edit={} count={} active={} pause={} items={} err={}",
                viewer.get_duck_queue_available(),
                viewer.get_duck_queue_can_edit(),
                viewer.get_duck_queue_count(),
                viewer.get_duck_queue_has_active(),
                viewer.get_duck_queue_pause_after(),
                viewer.get_duck_queue_items().row_count(),
                viewer.get_training_error()
            );
            std::thread::sleep(Duration::from_millis(10));
            slint::platform::update_timers_and_animations();
        }
    };

    wait(
        &|| viewer.get_duck_queue_available() && viewer.get_duck_queue_can_edit(),
        "queue capability welcome",
    );

    // Open unified Training Manager; on a managed queue host, queue controls
    // show immediately and the Overlay Race chart starts collapsed.
    assert!(ui_activation::activate(&viewer, "training.duck.runs"));
    wait(&|| viewer.get_duck_runs_open(), "training manager open");
    assert!(!viewer.get_duck_runs_race_chart_open());
    assert!(ui_activation::activate(
        &viewer,
        "training.duck.runs.race_chart"
    ));
    assert!(viewer.get_duck_runs_race_chart_open());
    assert!(ui_activation::activate(
        &viewer,
        "training.duck.runs.race_chart"
    ));
    assert!(!viewer.get_duck_runs_race_chart_open());

    // Arm Hold after so queued items stay pending while we test reorder/remove/clear.
    assert!(ui_activation::activate(
        &viewer,
        "training.duck.queue.pause_after"
    ));
    assert!(viewer.get_duck_queue_pause_after());

    // Enqueue Clock Tank (default draft) and then cycle to Clock Crow and enqueue a second job.
    assert_eq!(viewer.get_duck_queue_draft_recipe(), "Clock Tank");
    assert!(ui_activation::activate(&viewer, "training.duck.queue.add"));
    assert!(ui_activation::activate(
        &viewer,
        "training.duck.queue.recipe"
    ));
    assert_eq!(viewer.get_duck_queue_draft_recipe(), "Clock Crow");
    assert!(ui_activation::activate(
        &viewer,
        "training.duck.queue.budget"
    ));
    assert_eq!(viewer.get_duck_queue_draft_budget(), "1h cap");
    assert!(ui_activation::activate(&viewer, "training.duck.queue.add"));

    assert_eq!(viewer.get_duck_queue_count(), 2);
    assert_eq!(viewer.get_duck_queue_items().row_count(), 2);
    let first_before = viewer.get_duck_queue_items().row_data(0).unwrap();
    let second_before = viewer.get_duck_queue_items().row_data(1).unwrap();
    assert_eq!(first_before.task_label, "Clock Tank");
    assert_eq!(second_before.task_label, "Clock Crow");

    // Reorder second job ahead of first via Slint callback and verify unified active/queued actions.
    viewer.invoke_duck_queue_move_up(1);
    let first_after = viewer.get_duck_queue_items().row_data(0).unwrap();
    assert_eq!(first_after.task_label, "Clock Crow");
    assert!(first_after.detail_line.contains("1h"));
    assert!(first_after.can_move_down);
    assert!(!first_after.can_move_up);

    // Move first job back down using D-pad / ui_activation command ID, then clear the heavy default drafts.
    assert!(ui_activation::activate(
        &viewer,
        "training.duck.queue.down.0"
    ));
    let first_restored = viewer.get_duck_queue_items().row_data(0).unwrap();
    assert_eq!(first_restored.task_label, "Clock Tank");
    assert!(ui_activation::activate(
        &viewer,
        "training.duck.queue.clear"
    ));
    assert_eq!(viewer.get_duck_queue_count(), 0);

    // Enqueue two lightweight 4-genome jobs so debug initialization starts in <1s,
    // then test Start queue -> LIVE -> promote above LIVE -> NEXT/YIELDING -> Cancel -> two-click End?.
    let (helper_client, _) = engine_agent::remote::RemoteClient::connect_blocking(
        server.local_addr().to_string(),
        false,
        Duration::from_secs(5),
    )
    .unwrap();
    let helper = helper_client.handle();
    let fast_tank = engine_agent::trainer::TrainerConfig {
        population: 4,
        tournament: 2,
        islands: 2,
        generations: 10,
        cases_per_generation: 1,
        workers: 2,
        ..engine_agent::trainer::TrainerConfig::clock_tank()
    };
    let fast_crow = engine_agent::trainer::TrainerConfig {
        population: 4,
        tournament: 2,
        islands: 2,
        generations: 10,
        cases_per_generation: 1,
        workers: 2,
        ..engine_agent::trainer::TrainerConfig::clock_crow()
    };
    helper
        .queue_enqueue(
            Some("tank-fast".into()),
            engine_agent::remote::QueueJobSpec::Train {
                config: fast_tank,
                seed: None,
            },
            engine_agent::remote::QueueStopConditions {
                max_minutes: Some(120),
                ..Default::default()
            },
            true,
        )
        .unwrap();
    helper
        .queue_enqueue(
            Some("crow-fast".into()),
            engine_agent::remote::QueueJobSpec::Train {
                config: fast_crow,
                seed: None,
            },
            engine_agent::remote::QueueStopConditions::default(),
            false,
        )
        .unwrap();
    helper_client.disconnect();
    wait(
        &|| viewer.get_duck_queue_count() == 2,
        "two fast jobs queued",
    );

    // Start queue via the idle `Start queue` action (`pause_after` when idle with queued items).
    assert!(!viewer.get_duck_queue_has_active());
    assert!(ui_activation::activate(
        &viewer,
        "training.duck.queue.pause_after"
    ));
    wait(
        &|| viewer.get_duck_queue_has_active(),
        "first queued job starts running",
    );

    // While Job 1 is LIVE, promote Job 2 ahead of LIVE and verify NEXT + YIELDING states,
    // then cancel yield cleanly via `training.duck.queue.cancel_yield`.
    let live_items = viewer.get_duck_queue_items();
    assert_eq!(live_items.row_count(), 2);
    assert!(live_items.row_data(0).unwrap().is_active);
    assert!(live_items.row_data(0).unwrap().has_progress);
    assert!(live_items.row_data(0).unwrap().can_move_down);
    assert!(live_items.row_data(1).unwrap().can_move_up);

    assert!(ui_activation::activate(&viewer, "training.duck.queue.up.1"));
    assert!(viewer.get_duck_queue_yielding());
    let next_row = viewer.get_duck_queue_items().row_data(0).unwrap();
    let yielding_row = viewer.get_duck_queue_items().row_data(1).unwrap();
    assert_eq!(next_row.status_label, "NEXT");
    assert_eq!(yielding_row.status_label, "YIELDING");
    assert!(yielding_row.is_yielding);

    assert!(ui_activation::activate(
        &viewer,
        "training.duck.queue.cancel_yield"
    ));
    assert!(!viewer.get_duck_queue_yielding());
    assert_eq!(
        viewer
            .get_duck_queue_items()
            .row_data(0)
            .unwrap()
            .status_label,
        "LIVE"
    );

    // Verify two-click `×` -> `End?` guard on the LIVE row: first click arms without ending.
    assert!(!viewer.get_duck_queue_items().row_data(0).unwrap().end_armed);
    assert!(ui_activation::activate(
        &viewer,
        "training.duck.queue.remove.0"
    ));
    assert!(viewer.get_duck_queue_items().row_data(0).unwrap().end_armed);
    assert!(viewer.get_duck_queue_has_active());

    // Clear the pending job (disarming End? and leaving LIVE running cleanly).
    assert!(ui_activation::activate(
        &viewer,
        "training.duck.queue.clear"
    ));
    assert_eq!(viewer.get_duck_queue_count(), 0);
    assert!(!viewer.get_duck_queue_items().row_data(0).unwrap().end_armed);

    // `New run` stays enabled while a managed run is live and routes through `Add to queue`
    // with the optional Time cap row, returning straight to Training Manager.
    assert!(viewer.get_training_can_start());
    assert!(ui_activation::activate(&viewer, "training.new"));
    assert!(viewer.get_training_setup());
    assert!(!viewer.get_duck_runs_open());
    assert!(ui_activation::activate(&viewer, "training.time_cap.next"));
    assert_eq!(viewer.get_training_time_cap_minutes(), 60);
    assert_eq!(viewer.get_training_time_cap_label(), "1h cap");
    assert!(ui_activation::activate(&viewer, "training.start"));
    assert!(!viewer.get_training_setup());
    assert!(viewer.get_duck_runs_open());
    assert_eq!(viewer.get_duck_queue_count(), 1);
    let added = viewer.get_duck_queue_items().row_data(1).unwrap();
    assert!(added.detail_line.contains("1h"));

    // Verify `Resume` is hidden on the LIVE row in the unified list.
    for i in 0..viewer.get_duck_queue_items().row_count() {
        let row = viewer.get_duck_queue_items().row_data(i).unwrap();
        if row.status_label == "LIVE" {
            assert!(!row.can_resume);
        }
    }

    // Exercise Top-N time-slicing + per-job Pause/Resume:
    // add two more jobs so we have 4 non-terminal items (LIVE + 3 queued).
    assert!(ui_activation::activate(&viewer, "training.duck.queue.add"));
    assert!(ui_activation::activate(&viewer, "training.duck.queue.add"));
    assert_eq!(viewer.get_duck_queue_count(), 3);

    // Cycle active slots: FIFO (1) -> Top 2 -> Top 3, and slice: 15m -> 30m.
    assert_eq!(viewer.get_duck_queue_active_slots(), 1);
    assert!(ui_activation::activate(
        &viewer,
        "training.duck.queue.slots"
    ));
    assert_eq!(viewer.get_duck_queue_active_slots(), 2);
    assert!(ui_activation::activate(
        &viewer,
        "training.duck.queue.slots"
    ));
    assert_eq!(viewer.get_duck_queue_active_slots(), 3);
    assert_eq!(viewer.get_duck_queue_slots_label(), "Top 3");
    assert!(ui_activation::activate(
        &viewer,
        "training.duck.queue.slice"
    ));
    assert_eq!(viewer.get_duck_queue_slice_label(), "30m");
    assert_eq!(viewer.get_duck_queue_mode_label(), "Equal");
    assert!(ui_activation::activate(&viewer, "training.duck.queue.mode"));
    assert_eq!(viewer.get_duck_queue_mode_label(), "Priority");

    // Verify Top 3 Priority active window (50% / 25% / 25%) vs Waiting Backlog section headers and badges.
    let items = viewer.get_duck_queue_items();
    assert_eq!(items.row_count(), 4);
    assert!(items.row_data(0).unwrap().in_active_window);
    assert!(
        items
            .row_data(0)
            .unwrap()
            .section_header
            .contains("ACTIVE ROTATION")
    );
    assert!(
        items.row_data(0).unwrap().detail_line.contains("50%"),
        "rank 1 in Top 3 Priority should show 50% share: {}",
        items.row_data(0).unwrap().detail_line
    );
    assert!(items.row_data(1).unwrap().in_active_window);
    assert_eq!(items.row_data(1).unwrap().status_label, "NEXT");
    assert!(
        items.row_data(1).unwrap().detail_line.contains("25%"),
        "rank 2 in Top 3 Priority should show 25% share: {}",
        items.row_data(1).unwrap().detail_line
    );
    assert!(items.row_data(2).unwrap().in_active_window);
    assert_eq!(items.row_data(2).unwrap().status_label, "ACTIVE");
    assert!(
        items.row_data(2).unwrap().detail_line.contains("25%"),
        "rank 3 in Top 3 Priority should show 25% share: {}",
        items.row_data(2).unwrap().detail_line
    );
    assert!(!items.row_data(3).unwrap().in_active_window);
    assert_eq!(items.row_data(3).unwrap().section_header, "WAITING BACKLOG");
    // Toggle back to Equal cleanly.
    assert!(ui_activation::activate(&viewer, "training.duck.queue.mode"));
    assert_eq!(viewer.get_duck_queue_mode_label(), "Equal");

    // Pause 2 of the 3 active jobs (#2 and #3): they stay in the active window as
    // PAUSED, backlog #4 stays outside, and LIVE runs solo.
    assert!(ui_activation::activate(
        &viewer,
        "training.duck.queue.pause.1"
    ));
    assert!(ui_activation::activate(
        &viewer,
        "training.duck.queue.pause.2"
    ));
    let paused_items = viewer.get_duck_queue_items();
    assert!(paused_items.row_data(1).unwrap().is_paused);
    assert_eq!(paused_items.row_data(1).unwrap().status_label, "PAUSED");
    assert!(paused_items.row_data(2).unwrap().is_paused);
    assert_eq!(paused_items.row_data(2).unwrap().status_label, "PAUSED");
    assert!(!paused_items.row_data(3).unwrap().in_active_window);
    assert!(viewer.get_duck_queue_summary().contains("solo in Top 3"));

    // Unpause row 1 -> back to NEXT in rotation.
    assert!(ui_activation::activate(
        &viewer,
        "training.duck.queue.pause.1"
    ));
    assert!(!viewer.get_duck_queue_items().row_data(1).unwrap().is_paused);
    assert_eq!(
        viewer
            .get_duck_queue_items()
            .row_data(1)
            .unwrap()
            .status_label,
        "NEXT"
    );

    // Pause the LIVE row -> enters YIELDING, and Cancel Yield unpauses it cleanly.
    assert!(ui_activation::activate(
        &viewer,
        "training.duck.queue.pause.0"
    ));
    assert!(viewer.get_duck_queue_yielding());
    assert_eq!(
        viewer
            .get_duck_queue_items()
            .row_data(0)
            .unwrap()
            .status_label,
        "YIELDING"
    );
    assert!(ui_activation::activate(
        &viewer,
        "training.duck.queue.cancel_yield"
    ));
    assert!(!viewer.get_duck_queue_yielding());
    assert!(!viewer.get_duck_queue_items().row_data(0).unwrap().is_paused);

    // End the active job cleanly into terminal history (clear queued -> arm End? -> confirm -> Switch now),
    // then verify `training.duck.queue.prune` clears terminal history.
    assert!(ui_activation::activate(
        &viewer,
        "training.duck.queue.clear"
    ));
    assert!(ui_activation::activate(
        &viewer,
        "training.duck.queue.remove.0"
    ));
    assert!(ui_activation::activate(
        &viewer,
        "training.duck.queue.remove.0"
    ));
    if viewer.get_duck_queue_yielding() {
        let _ = ui_activation::activate(&viewer, "training.duck.queue.switch_now");
    }
    wait(
        &|| viewer.get_duck_queue_history_count() >= 1,
        "ended job appears in terminal queue history",
    );
    assert!(ui_activation::activate(
        &viewer,
        "training.duck.queue.prune"
    ));
    wait(
        &|| viewer.get_duck_queue_history_count() == 0,
        "queue history pruned cleanly",
    );

    drop(_job);
    server.shutdown();
}

#[test]
fn multi_training_header_chips_split_view_and_cross_organism_best_showcase() {
    use slint::Model;
    let _ = slint::platform::set_platform(Box::new(TestPlatform));

    let root = tempfile::tempdir().unwrap();
    let watch_root = tempfile::tempdir().unwrap();

    // Seed a completed 1-gen Clock Tank run in the watch dir so the Top-2 queue
    // has both a live Clock Crow run AND a ready Clock Tank champion immediately.
    let tank_cfg = engine_agent::trainer::TrainerConfig {
        population: 4,
        tournament: 2,
        islands: 2,
        generations: 1,
        cases_per_generation: 1,
        workers: 2,
        ..engine_agent::trainer::TrainerConfig::clock_tank()
    };
    let mut tank_trainer =
        engine_agent::trainer::Trainer::new(tank_cfg.clone(), watch_root.path().join("tank-seed"))
            .unwrap();
    tank_trainer.run_generation().unwrap();
    drop(tank_trainer);

    let crow_cfg = engine_agent::trainer::TrainerConfig {
        population: 4,
        tournament: 2,
        islands: 2,
        generations: 20,
        cases_per_generation: 1,
        workers: 2,
        ..engine_agent::trainer::TrainerConfig::clock_crow()
    };

    let server =
        engine_agent::remote::ManagedServer::start(engine_agent::remote::ManagedServeOptions {
            root: root.path().to_path_buf(),
            watch_dirs: vec![watch_root.path().to_path_buf()],
            serve: engine_agent::remote::ServeOptions {
                bind: "127.0.0.1:0".into(),
                host_name: Some("multi-box".into()),
                advertise_mdns: false,
                read_only: false,
            },
            auto_start: false,
            default_config: crow_cfg.clone(),
        })
        .unwrap();
    let addr = server.local_addr().to_string();

    // Configure Top-2 time-slicing on the server before attaching the UI head:
    // #1 crow-live (Clock Crow, Live) and #2 tank-next (Clock Tank, seeded from tank-seed).
    let (helper_client, _) = engine_agent::remote::RemoteClient::connect_blocking(
        addr.clone(),
        false,
        Duration::from_secs(5),
    )
    .unwrap();
    let helper = helper_client.handle();
    helper.queue_set_pause_after_current(true).unwrap();
    helper.queue_set_schedule(Some(2), Some(900), None).unwrap();
    helper
        .queue_enqueue(
            Some("crow-live".into()),
            engine_agent::remote::QueueJobSpec::Train {
                config: crow_cfg,
                seed: None,
            },
            engine_agent::remote::QueueStopConditions::default(),
            false,
        )
        .unwrap();
    helper
        .queue_enqueue(
            Some("tank-next".into()),
            engine_agent::remote::QueueJobSpec::Train {
                config: engine_agent::trainer::TrainerConfig {
                    generations: 20,
                    ..tank_cfg
                },
                seed: Some(engine_agent::remote::RunSeedSource::Run {
                    run_name: "tank-seed".into(),
                    mode: engine_agent::trainer::RunSeedMode::Population,
                }),
            },
            engine_agent::remote::QueueStopConditions::default(),
            false,
        )
        .unwrap();
    helper.queue_set_pause_after_current(false).unwrap();
    helper_client.disconnect();

    let viewer = MainWindow::new().unwrap();
    viewer
        .window()
        .set_size(slint::LogicalSize::new(1440., 900.));
    viewer.set_launcher_visible(true);
    let viewer_store = tempfile::tempdir().unwrap();
    let _job = training_controls::install_with_remote(
        &viewer,
        viewer_store.path().to_owned(),
        training_controls::RemoteStartup {
            address: addr,
            read_only: false,
        },
    )
    .unwrap();
    viewer.show().unwrap();
    slint::platform::update_timers_and_animations();

    let wait = |condition: &dyn Fn() -> bool, label: &str| {
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while !condition() {
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for {label}: split={} chips={} src={} left={}x{} right={}x{} err={}",
                viewer.get_duck_split_view(),
                viewer.get_duck_active_chips().row_count(),
                viewer.get_duck_best_source_label(),
                viewer.get_duck_current_frame().size().width,
                viewer.get_duck_current_frame().size().height,
                viewer.get_duck_best_frame().size().width,
                viewer.get_duck_best_frame().size().height,
                viewer.get_training_error()
            );
            std::thread::sleep(Duration::from_millis(15));
            slint::platform::update_timers_and_animations();
        }
    };

    // Attaching to a Top-2 queue on a wide display automatically enables Split view,
    // shows Active Rotation header chips, and sets Best source to `All active`.
    // Wait until crow-live finishes G1 so both Top-2 candidates are ready in `All active`.
    wait(
        &|| {
            viewer.get_duck_split_view()
                && viewer.get_duck_active_chips().row_count() == 2
                && viewer
                    .get_duck_active_chips()
                    .row_data(0)
                    .is_some_and(|c| c.is_live && c.is_selected)
                && viewer.get_duck_best_source_label() == "All active"
                && viewer.get_duck_best_can_next()
                && viewer.get_duck_current_frame().size().width > 0
                && viewer.get_duck_best_frame().size().width > 0
        },
        "auto-split view with Top-2 header chips and All active showcase",
    );
    assert!(viewer.get_duck_active_chips().row_data(0).unwrap().is_live);
    assert!(
        viewer
            .get_duck_active_chips()
            .row_data(0)
            .unwrap()
            .is_selected
    );
    assert!(!viewer.get_duck_show_run_picker());
    let first_channel = |outputs: slint::ModelRc<crate::DuckOutput>| {
        outputs.row_data(0).map(|row| row.name.to_string())
    };
    assert_eq!(
        first_channel(viewer.get_duck_current_outputs()).as_deref(),
        Some("Move X")
    );

    // Ensure the Right pane displays Tank (either already on tank-next or after
    // clicking Next to rotate All active from crow-live to tank-next) — proving
    // independent cross-organism Split playback!
    if first_channel(viewer.get_duck_best_outputs()).as_deref() != Some("Drive") {
        assert!(ui_activation::activate(
            &viewer,
            "training.duck.random_next"
        ));
    }
    wait(
        &|| {
            first_channel(viewer.get_duck_current_outputs()).as_deref() == Some("Move X")
                && first_channel(viewer.get_duck_best_outputs()).as_deref() == Some("Drive")
                && viewer.get_duck_right_heading().contains("tank-next")
                && viewer.get_duck_best_frame().size().width > 0
        },
        "cross-organism Split view: Crow on Left, Tank on Right",
    );
    // And clicking Next rotates cleanly back to Crow in `All active`!
    assert!(ui_activation::activate(
        &viewer,
        "training.duck.random_next"
    ));
    wait(
        &|| {
            first_channel(viewer.get_duck_best_outputs()).as_deref() == Some("Move X")
                && viewer.get_duck_right_heading().contains("crow-live")
        },
        "All active Next rotates Right pane back to crow-live",
    );

    // Clicking the unstarted 2nd active header chip (`tank-next`) opens the
    // unified Training Manager with the Race Chart initially collapsed.
    assert!(ui_activation::activate(
        &viewer,
        "training.duck.active_chip.1"
    ));
    assert!(viewer.get_duck_runs_open());
    assert!(!viewer.get_duck_runs_race_chart_open());

    // Unified list shows Active Rotation (#1 crow-live, #2 tank-next) AND
    // Completed & Archive (tank-seed) together without duplicates.
    let all_items = viewer.get_duck_queue_items();
    assert_eq!(all_items.row_count(), 3);
    let seed_all_idx = (0..all_items.row_count())
        .find(|&i| all_items.row_data(i).unwrap().run_name == "tank-seed")
        .expect("tank-seed archive row");
    let seed_row = all_items.row_data(seed_all_idx).unwrap();
    assert_eq!(seed_row.status_label, "DONE");
    assert!(seed_row.can_resume);
    assert_eq!(seed_row.resume_label, "Extend +2k g");
    assert!(seed_row.can_race);
    assert!(seed_row.can_pin_best);

    // Clicking `Race` on a row while the Race Chart is collapsed auto-expands it.
    if seed_row.race_slot >= 0 {
        assert!(ui_activation::activate(
            &viewer,
            &format!("training.duck.runs.race.{seed_all_idx}")
        ));
    }
    assert!(ui_activation::activate(
        &viewer,
        &format!("training.duck.runs.race.{seed_all_idx}")
    ));
    assert!(viewer.get_duck_runs_race_chart_open());

    // Cycle filter `All -> Active -> Duck -> Crow -> Tank` in the unified list,
    // verify only Clock Tank rows remain (`tank-next` + `tank-seed`), and pin
    // `tank-seed` straight to the Right (`Best`) pane!
    assert_eq!(viewer.get_duck_runs_filter_label(), "All");
    for expected in ["Active", "Duck", "Crow", "Tank"] {
        assert!(ui_activation::activate(
            &viewer,
            "training.duck.runs.filter"
        ));
        assert_eq!(viewer.get_duck_runs_filter_label(), expected);
    }
    let tank_items = viewer.get_duck_queue_items();
    assert_eq!(tank_items.row_count(), 2);
    let seed_tank_idx = (0..tank_items.row_count())
        .find(|&i| tank_items.row_data(i).unwrap().run_name == "tank-seed")
        .expect("tank-seed in Tank filter");
    assert!(ui_activation::activate(
        &viewer,
        &format!("training.duck.runs.pin_best.{seed_tank_idx}")
    ));
    assert!(!viewer.get_duck_runs_open());
    assert!(viewer.get_duck_split_view());
    assert_eq!(viewer.get_duck_best_source_label(), "tank-seed");

    // Re-open Manager and resume completed `tank-seed` directly from its DONE
    // row (`+2k g`), confirming it joins the queue and is deduplicated.
    assert!(ui_activation::activate(&viewer, "training.duck.runs"));
    wait(&|| viewer.get_duck_runs_open(), "reopen training manager");
    let queued_before = viewer.get_duck_queue_count();
    let tank_items_before = viewer.get_duck_queue_items();
    let resume_idx = (0..tank_items_before.row_count())
        .find(|&i| tank_items_before.row_data(i).unwrap().run_name == "tank-seed")
        .expect("tank-seed row before resume");
    assert!(ui_activation::activate(
        &viewer,
        &format!("training.duck.queue.resume.{resume_idx}")
    ));
    assert_eq!(viewer.get_duck_queue_count(), queued_before + 1);
    let tank_items_after = viewer.get_duck_queue_items();
    let seed_occurrences = (0..tank_items_after.row_count())
        .filter(|&i| tank_items_after.row_data(i).unwrap().run_name == "tank-seed")
        .count();
    assert_eq!(seed_occurrences, 1, "resumed run should be deduplicated");
    let resumed_row = (0..tank_items_after.row_count())
        .map(|i| tank_items_after.row_data(i).unwrap())
        .find(|r| r.run_name == "tank-seed")
        .unwrap();
    assert!(resumed_row.is_queued);
    assert!(!resumed_row.can_resume);
    assert!(ui_activation::activate(&viewer, "training.duck.runs"));
    assert!(!viewer.get_duck_runs_open());

    // Clicking `Latest` on the left rail exits Split to single-pane Latest,
    // and clicking `Split` brings back side-by-side Split view cleanly.
    assert!(ui_activation::activate(&viewer, "training.preview.current"));
    assert!(!viewer.get_duck_split_view());
    assert!(ui_activation::activate(&viewer, "training.preview.split"));
    assert!(viewer.get_duck_split_view());

    drop(_job);
    server.shutdown();
}
