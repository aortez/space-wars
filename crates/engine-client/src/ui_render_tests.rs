//! Real menu trees must repaint correctly as panels are created and removed.
use crate::{MainWindow, TimezoneRow};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, PlatformError, WindowAdapter};
use slint::{ComponentHandle, Image, PhysicalSize, Rgb8Pixel, SharedPixelBuffer};
use std::{cell::RefCell, rc::Rc};

mod duck_flaps;

struct TestPlatform(Rc<RefCell<Vec<Rc<MinimalSoftwareWindow>>>>);
type MenuCase = (&'static str, fn(&MainWindow));

mod cell_swap;
mod chess;
mod coins;
mod lamps;
mod pizza;
mod scorched;
mod tanks;

#[test]
fn launcher_filter_keyboard_and_touch_share_selection_and_save_behavior() {
    use engine_common::Settings;
    use slint::platform::{Key, PointerEventButton, WindowEvent};
    use spacewars_control::UiAction;
    use std::sync::{Arc, RwLock};

    let windows = Rc::new(RefCell::new(Vec::new()));
    slint::platform::set_platform(Box::new(TestPlatform(windows.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    let directory = tempfile::tempdir().unwrap();
    let settings = Arc::new(RwLock::new(Settings::default()));
    let writer =
        crate::settings_writer::SettingsWriter::new(directory.path().join("settings.toml"))
            .unwrap();
    crate::launcher_catalog::install(&ui, Arc::clone(&settings), writer.clone());
    crate::install_ui_navigation(&ui);
    crate::install_keyboard_navigation(&ui, crate::input::new_shared_input().0);
    ui.show().unwrap();
    for (width, height) in [(800, 480), (1024, 768), (480, 800)] {
        windows.borrow()[0].set_size(PhysicalSize::new(width, height));
        reset_panels(&ui);
        ui.set_launcher_visible(true);
        ui.set_launcher_seed_text("4242".into());
        crate::launcher_catalog::restore(&ui, "clock", &settings, &writer);
        for key in [Key::DownArrow, Key::Return] {
            ui.window()
                .dispatch_event(WindowEvent::KeyPressed { text: key.into() });
            ui.window()
                .dispatch_event(WindowEvent::KeyReleased { text: key.into() });
        }
        assert_eq!(ui.get_launcher_focus_index(), 9);
        assert!(ui.get_launcher_show_all());
        assert_eq!(ui.get_launcher_scenario(), "clock");
        assert_eq!(ui.get_launcher_seed_text(), "4242");

        crate::launcher_catalog::restore(
            &ui,
            "planetary-tank-comparison-angular",
            &settings,
            &writer,
        );
        slint::platform::update_timers_and_animations();
        let mut pixels = SharedPixelBuffer::<Rgb8Pixel>::new(width, height);
        windows.borrow()[0].draw_if_needed(|renderer| {
            renderer.render(pixels.make_mut_slice(), width as usize);
        });
        let page_width = (width as f32 - 32.0).min(760.0);
        let page_height = (height as f32 - 24.0).min(if width < 600 { 580.0 } else { 520.0 });
        let x = if width < 600 {
            width as f32 / 2.0
        } else {
            (width as f32 + page_width) / 2.0 - 24.0 - 74.0
        };
        let y = (height as f32 - page_height) / 2.0 + 82.0 + if width < 600 { 98.0 } else { 32.0 };
        for event in [
            WindowEvent::PointerPressed {
                position: slint::LogicalPosition::new(x, y),
                button: PointerEventButton::Left,
            },
            WindowEvent::PointerReleased {
                position: slint::LogicalPosition::new(x, y),
                button: PointerEventButton::Left,
            },
        ] {
            ui.window().dispatch_event(event);
        }
        assert!(
            !ui.get_launcher_show_all(),
            "touch toggle at {width}x{height}"
        );
        assert_eq!(ui.get_launcher_scenario(), "spacewars");
        assert_eq!(ui.get_launcher_scenario_title(), "Space-Wars");
        assert_eq!(ui.get_launcher_focus_index(), 9);
        assert_eq!(ui.get_launcher_seed_text(), "4242");
        assert!(ui.get_launcher_visible());
        assert!(!settings.read().unwrap().launcher.show_all);
        ui.invoke_ui_action(UiAction::Back.code());
        assert!(ui.get_launcher_visible());
    }
    writer
        .save_blocking(settings.read().unwrap().clone())
        .unwrap();
    assert!(
        !crate::settings::load_settings(&directory.path().join("settings.toml"))
            .unwrap()
            .settings
            .launcher
            .show_all
    );
}

#[test]
fn training_setup_and_errors_render_with_working_back_controls() {
    use engine_agent::training_workers::WorkerConfig;
    use slint::platform::{PointerEventButton, WindowEvent};
    let windows = Rc::new(RefCell::new(Vec::new()));
    slint::platform::set_platform(Box::new(TestPlatform(windows.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    ui.show().unwrap();
    let clicked = Rc::new(RefCell::new(String::new()));
    let next = clicked.clone();
    ui.on_training_command(move |id| *next.borrow_mut() = id.to_string());
    let output = std::env::var_os("SPACEWARS_TRAINING_ARTIFACTS").map(std::path::PathBuf::from);
    if let Some(output) = &output {
        std::fs::create_dir_all(output).unwrap();
    }
    for (width, height) in [(800, 480), (1024, 768), (480, 800)] {
        windows.borrow()[0].set_size(PhysicalSize::new(width, height));
        // ReusedBuffer requires retaining unchanged pixels across partial redraws.
        let mut pixels = SharedPixelBuffer::<Rgb8Pixel>::new(width, height);
        for name in ["setup", "setup-with-job", "error"] {
            reset_panels(&ui);
            ui.set_launcher_visible(true);
            ui.set_training_visible(true);
            crate::training_controls::publish_idle(&ui, WorkerConfig::default());
            if name == "setup-with-job" {
                ui.set_training_has_job(true);
            }
            if name == "error" {
                ui.set_training_error("Selected ROM was not found under roms/.".into());
            }
            crate::training_controls::publish_setup(&ui);
            ui.set_training_setup(true);
            slint::platform::update_timers_and_animations();
            windows.borrow()[0].request_redraw();
            windows.borrow()[0].draw_if_needed(|renderer| {
                renderer.render(pixels.make_mut_slice(), width as usize);
            });
            if let Some(output) = &output {
                crate::thruster_visual_tests::write_png(
                    &output.join(format!("{name}-{width}x{height}.png")),
                    &pixels,
                );
            }
            let compact = width.min(height) <= 540;
            let page_width = if compact {
                width as f32 - 16.0
            } else {
                (width as f32 - 32.0).min(760.0)
            };
            let page_height = if compact {
                height as f32 - 16.0
            } else {
                (height as f32 - 24.0).min(520.0)
            };
            let body_width = page_width - 48.0;
            let buttons: Vec<(&str, bool)> = if ui.get_training_has_job() {
                vec![
                    ("training.start", true),
                    ("training.back", true),
                    ("training.current", true),
                ]
            } else {
                vec![("training.start", true), ("training.back", true)]
            };
            let columns = buttons.len() as f32;
            for (index, (id, enabled)) in buttons.into_iter().enumerate() {
                let x = (width as f32 - page_width) / 2.0
                    + 24.0
                    + index as f32 * (body_width + 10.0) / columns
                    + (body_width - (columns - 1.0) * 10.0) / columns / 2.0;
                let y = (height as f32 - page_height) / 2.0 + page_height - 56.0;
                clicked.borrow_mut().clear();
                for event in [
                    WindowEvent::PointerPressed {
                        position: slint::LogicalPosition::new(x, y),
                        button: PointerEventButton::Left,
                    },
                    WindowEvent::PointerReleased {
                        position: slint::LogicalPosition::new(x, y),
                        button: PointerEventButton::Left,
                    },
                ] {
                    ui.window().dispatch_event(event);
                }
                assert_eq!(
                    *clicked.borrow(),
                    if enabled { id } else { "" },
                    "{name} {width}x{height} {id}"
                );
            }
            let position = slint::LogicalPosition::new(
                (width as f32 - page_width) / 2.0 + page_width - 78.0,
                (height as f32 - page_height) / 2.0 + 32.0,
            );
            clicked.borrow_mut().clear();
            ui.window().dispatch_event(WindowEvent::PointerPressed {
                position,
                button: PointerEventButton::Left,
            });
            ui.window().dispatch_event(WindowEvent::PointerReleased {
                position,
                button: PointerEventButton::Left,
            });
            assert_eq!(*clicked.borrow(), "training.workers.next");
        }
    }
}

#[test]
fn scoreboard_renders_and_buttons_work_on_device_layouts() {
    use crate::scoreboard::{RoundResult, Scoreboard};
    use scenario_spacewars::{PlayerId, surface_sortie::match_rules::MatchOutcome};
    use slint::platform::{PointerEventButton, WindowEvent};
    use std::cell::Cell;
    use std::time::Duration;

    let windows = Rc::new(RefCell::new(Vec::new()));
    slint::platform::set_platform(Box::new(TestPlatform(windows.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    ui.show().unwrap();
    let clicked = Rc::new(Cell::new(None));
    let next = clicked.clone();
    ui.on_ingame_restart(move || next.set(Some(0)));
    let next = clicked.clone();
    ui.on_ingame_new_match(move || next.set(Some(1)));
    let next = clicked.clone();
    ui.on_ingame_return_launcher(move || next.set(Some(2)));
    let output = std::env::var_os("SPACEWARS_SCOREBOARD_ARTIFACTS").map(std::path::PathBuf::from);
    if let Some(path) = &output {
        std::fs::create_dir_all(path).unwrap();
    }
    for (width, height) in [(800, 480), (1024, 768), (480, 800)] {
        windows.borrow()[0].set_size(PhysicalSize::new(width, height));
        reset_panels(&ui);
        ui.set_launcher_scenario("spacewars".into());
        ui.set_launcher_seed_text(u64::MAX.to_string().into());
        ui.set_game_over_visible(true);
        let mut scores = Scoreboard::default();
        let mut result = RoundResult {
            outcome: MatchOutcome::Winner(PlayerId::PLAYER_1),
            elapsed: Duration::from_secs(135),
            planets: [2, 1],
            controllers: ["Value bot v13".into(), "Destination bot v12".into()],
            seats: Vec::new(),
        };
        for revision in 1..=12 {
            scores.record(revision, &result);
        }
        for (name, outcome, message) in [
            (
                "winner",
                MatchOutcome::Winner(PlayerId::PLAYER_2),
                "Player 2 wins / time limit / more planets owned",
            ),
            ("draw", MatchOutcome::Draw, "Draw / both pilots lost"),
        ] {
            result.outcome = outcome;
            result.planets = [0, 2];
            let revision = if name == "winner" { 13 } else { 14 };
            scores.record(revision, &result);
            scores.publish(&ui, &result);
            ui.set_spacewars_message_text(message.into());
            slint::platform::update_timers_and_animations();
            let mut pixels = SharedPixelBuffer::<Rgb8Pixel>::new(width, height);
            windows.borrow()[0].request_redraw();
            windows.borrow()[0].draw_if_needed(|renderer| {
                renderer.render(pixels.make_mut_slice(), width as usize);
            });
            if let Some(path) = &output {
                crate::thruster_visual_tests::write_png(
                    &path.join(format!("{name}-{width}x{height}.png")),
                    &pixels,
                );
            }
            let panel_width = (width as f32 - 32.0).min(640.0);
            for button in 0..3 {
                clicked.set(None);
                let x = (width as f32 - panel_width) / 2.0
                    + 24.0
                    + button as f32 * (panel_width - 38.0) / 3.0
                    + (panel_width - 68.0) / 6.0;
                let y = height as f32 / 2.0 - 212.0 + 364.0;
                for event in [
                    WindowEvent::PointerPressed {
                        position: slint::LogicalPosition::new(x, y),
                        button: PointerEventButton::Left,
                    },
                    WindowEvent::PointerReleased {
                        position: slint::LogicalPosition::new(x, y),
                        button: PointerEventButton::Left,
                    },
                ] {
                    ui.window().dispatch_event(event);
                }
                assert_eq!(
                    clicked.get(),
                    Some(button),
                    "{name} {width}x{height} button {button}"
                );
            }
        }
    }
}

#[test]
fn controller_setup_renders_on_picade_and_hyperpixel_layouts() {
    use crate::controller_controls::{self, Device};
    use crate::controller_profile::RawState;
    use crate::input::GamepadSeatInput;
    use crate::settings_writer::SettingsWriter;
    use engine_common::{ControllerControl, Settings};
    use std::sync::{Arc, RwLock};
    use std::time::Instant;

    let windows = Rc::new(RefCell::new(Vec::new()));
    slint::platform::set_platform(Box::new(TestPlatform(windows.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    ui.show().unwrap();
    let directory = tempfile::tempdir().unwrap();
    let state = controller_controls::install(
        &ui,
        Arc::new(RwLock::new(Settings::default())),
        SettingsWriter::new(directory.path().join("settings.toml")).unwrap(),
        crate::input::new_shared_input().1,
    );
    for (id, name) in [(0, "Space-Wars Picade"), (1, "Xbox 360 USB Controller")] {
        state.borrow_mut().connect(Device {
            id,
            name: name.into(),
            key: format!("gilrs-v1:linux:{id}"),
            seat: Some(id),
        });
    }
    ui.set_launcher_visible(true);
    ui.set_sound_visible(true);
    let output = std::env::var_os("SPACEWARS_CONTROLLER_ARTIFACTS").map(std::path::PathBuf::from);
    if let Some(output) = &output {
        std::fs::create_dir_all(output).unwrap();
    }
    for (width, height) in [(800, 480), (1024, 768), (480, 800)] {
        windows.borrow()[0].set_size(PhysicalSize::new(width, height));
        // ReusedBuffer repaints only dirty regions. Retain the other pixels
        // across small updates such as changing a player label or selection.
        let mut pixels = SharedPixelBuffer::<Rgb8Pixel>::new(width, height);
        ui.invoke_controllers_open();
        for stage in [
            "devices",
            "device",
            "assigned",
            "device-bottom",
            "capture",
            "review",
            "trial",
            "tester",
            "settings",
        ] {
            match stage {
                "device" => ui.invoke_controllers_command("controllers.device.0".into()),
                "assigned" => ui.invoke_controllers_command("controllers.assign-p2".into()),
                "device-bottom" => ui.set_controllers_focus_index(5),
                "capture" => ui.invoke_controllers_command("controllers.remap".into()),
                "review" => {
                    for (code, _) in ControllerControl::ALL.iter().enumerate() {
                        let mut state = state.borrow_mut();
                        state.observe(
                            0,
                            &RawState::default(),
                            &GamepadSeatInput::default(),
                            None,
                            Instant::now(),
                        );
                        state.observe(
                            0,
                            &RawState {
                                buttons: vec![(code as u32, 1.0)],
                                ..Default::default()
                            },
                            &GamepadSeatInput::default(),
                            Some(true),
                            Instant::now(),
                        );
                        state.observe(
                            0,
                            &RawState::default(),
                            &GamepadSeatInput::default(),
                            Some(false),
                            Instant::now(),
                        );
                    }
                    state.borrow_mut().tick(&ui, Instant::now());
                }
                "trial" => ui.invoke_controllers_command("controllers.try".into()),
                "tester" => {
                    ui.invoke_controllers_command("controllers.back".into());
                    ui.invoke_controllers_command("controllers.test".into());
                    state.borrow_mut().observe(
                        0,
                        &RawState::default(),
                        &GamepadSeatInput::default(),
                        None,
                        Instant::now(),
                    );
                    state.borrow_mut().observe(
                        0,
                        &RawState {
                            buttons: vec![(304, 1.0), (308, 1.0)],
                            axes: vec![(0, -1.0)],
                            ..Default::default()
                        },
                        &GamepadSeatInput {
                            south: true,
                            west: true,
                            left_stick_x: -1.0,
                            ..Default::default()
                        },
                        Some(true),
                        Instant::now(),
                    );
                    state
                        .borrow_mut()
                        .tick(&ui, Instant::now() + std::time::Duration::from_millis(101));
                }
                "settings" => {
                    ui.set_controllers_visible(false);
                    ui.set_sound_focus_index(7);
                }
                _ => {}
            }
            // The real event loop runs deferred property-change handlers,
            // including scrolling a newly focused controller row into view.
            slint::platform::update_timers_and_animations();
            windows.borrow()[0].request_redraw();
            windows.borrow()[0].draw_if_needed(|renderer| {
                renderer.render(pixels.make_mut_slice(), width as usize);
            });
            assert!(
                pixels
                    .as_slice()
                    .iter()
                    .filter(|pixel| pixel.r > 150 && pixel.g > 150 && pixel.b > 150)
                    .count()
                    > 300,
                "missing menu text for {stage}"
            );
            if stage == "device-bottom" {
                let selected_pixels = pixels
                    .as_slice()
                    .chunks(width as usize)
                    .skip(height as usize / 2)
                    .flatten()
                    .filter(|pixel| {
                        pixel.r < 70 && pixel.g > 60 && pixel.b > 90 && pixel.b > pixel.g
                    })
                    .count();
                assert!(
                    selected_pixels > 1000,
                    "focused Back row did not scroll into view at {width}x{height}"
                );
            }
            if let Some(output) = &output {
                crate::thruster_visual_tests::write_png(
                    &output.join(format!("controllers-{width}x{height}-{stage}.png")),
                    &pixels,
                );
            }
        }
    }
}

#[test]
fn clock_explosion_captures_warning_burst_reformation_and_controls_on_device_layouts() {
    use crate::render::{FrameLayout, Viewport};
    use engine_common::{
        ClockEventKind, ClockEventProfile, ClockFont, ClockFontSettings, ClockTimeFormat, Scenario,
    };
    use scenario_clock::{ClockAction, ClockConfig, ClockDate, ClockReading, ClockScenario};
    use std::time::Duration;
    let windows = Rc::new(RefCell::new(Vec::new()));
    slint::platform::set_platform(Box::new(TestPlatform(windows.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    ui.show().unwrap();
    let windows = windows.borrow();
    let output = std::env::var_os("SPACEWARS_EXPLOSION_ARTIFACTS").map(std::path::PathBuf::from);
    if let Some(output) = &output {
        std::fs::create_dir_all(output).unwrap();
    }
    for (width, height) in [(800, 480), (1024, 768), (480, 800)] {
        windows[0].set_size(PhysicalSize::new(width, height));
        let viewport = Viewport::new(width as f32, height as f32);
        for (name, elapsed) in [
            ("warning", 18),
            ("burst", 68),
            ("bounce", 272),
            ("return-start", 406),
            ("return-early", 448),
            ("reforming", 480),
            ("return-late", 543),
            ("recovered", 564),
            ("retargeted", 512),
            ("retargeted-recovered", 564),
            ("serif-reforming", 480),
            ("serif-retargeted", 512),
            ("serif-retargeted-recovered", 564),
            ("duck", 131),
            ("controls", 18),
        ] {
            let font = if name.starts_with("serif-") {
                ClockFont::Serif
            } else {
                ClockFont::Classic
            };
            let mut state = ClockScenario::init(
                ClockConfig {
                    // Steady lamps, which never change a frame on their own.
                    lamps: engine_common::ClockLampMode::Steady,
                    fonts: ClockFontSettings {
                        selected: font,
                        ..Default::default()
                    },
                    aspect_ratio: viewport.aspect_ratio(),
                    event_profile: ClockEventProfile::Off,
                    time_format: ClockTimeFormat::TwelveHour,
                    show_date: true,
                    ..Default::default()
                },
                42,
            );
            ClockScenario::step(
                &mut state,
                &[ClockAction::set_reading(
                    ClockReading::new(12, 58, 0)
                        .unwrap()
                        .with_date(ClockDate::new(2026, 9, 26).unwrap()),
                )],
                Duration::ZERO,
            );
            let baseline = crate::thruster_visual_tests::raster(
                &ClockScenario::render_frame(&state),
                viewport,
            );
            if name == "duck" {
                ClockScenario::step(
                    &mut state,
                    &[ClockAction::toggle_player_duck(1)],
                    Duration::ZERO,
                );
                for _ in 0..90 {
                    ClockScenario::step(&mut state, &[], Duration::from_millis(16));
                }
            }
            ClockScenario::step(
                &mut state,
                &[ClockAction::preview_event(ClockEventKind::Explosion)],
                Duration::ZERO,
            );
            for tick in 0..elapsed {
                if name.contains("retargeted") && tick == 448 {
                    ClockScenario::step(
                        &mut state,
                        &[ClockAction::set_reading(
                            ClockReading::new(0, 11, 0)
                                .unwrap()
                                .with_date(ClockDate::new(2026, 9, 27).unwrap()),
                        )],
                        Duration::ZERO,
                    );
                }
                ClockScenario::step(&mut state, &[], Duration::from_millis(16));
            }
            let frame = ClockScenario::render_frame(&state);
            let pixels = crate::thruster_visual_tests::raster(&frame, viewport);
            let changed = pixels
                .as_slice()
                .iter()
                .zip(baseline.as_slice())
                .filter(|(a, b)| a != b)
                .count();
            if name == "recovered" {
                assert_eq!(changed, 0);
            } else {
                assert!(changed > 100);
            }
            if name.ends_with("retargeted-recovered") {
                let mut clean = ClockScenario::init(
                    ClockConfig {
                        // Steady lamps, which never change a frame on their own.
                        lamps: engine_common::ClockLampMode::Steady,
                        fonts: ClockFontSettings {
                            selected: font,
                            ..Default::default()
                        },
                        aspect_ratio: viewport.aspect_ratio(),
                        event_profile: ClockEventProfile::Off,
                        time_format: ClockTimeFormat::TwelveHour,
                        show_date: true,
                        ..Default::default()
                    },
                    42,
                );
                ClockScenario::step(
                    &mut clean,
                    &[ClockAction::set_reading(state.reading().unwrap())],
                    Duration::ZERO,
                );
                assert_eq!(frame, ClockScenario::render_frame(&clean));
            }
            let vector = crate::thruster_visual_tests::svg(&frame, viewport);
            assert!(!vector.contains("NaN") && !vector.contains("inf"));
            reset_panels(&ui);
            ui.set_raster_visible(true);
            ui.set_raster_frame(Image::from_rgb8(pixels));
            ui.set_primitives(
                Rc::new(slint::VecModel::from(crate::render::raster_text_overlay(
                    std::slice::from_ref(&frame),
                    viewport,
                    FrameLayout::EqualHorizontal,
                )))
                .into(),
            );
            if name == "controls" {
                ui.set_launcher_scenario("clock".into());
                ui.set_ingame_menu_visible(true);
                ui.set_ingame_clock_visible(true);
                crate::clock_controls::publish_settings(
                    &ui,
                    engine_common::ClockSettings::default(),
                );
                crate::clock_menu::show(
                    &ui,
                    crate::clock_menu::Menu::Pause,
                    crate::clock_menu::Page::Events,
                    Some("explosion"),
                );
                // The list scrolls to the row in a change handler, which runs
                // with the timers.
                slint::platform::update_timers_and_animations();
            }
            let mut screenshot = SharedPixelBuffer::<Rgb8Pixel>::new(width, height);
            windows[0].request_redraw();
            windows[0].draw_if_needed(|renderer| {
                renderer.render(screenshot.make_mut_slice(), width as usize);
            });
            if let Some(output) = &output {
                let stem = format!("explosion-{width}x{height}-{name}");
                crate::thruster_visual_tests::write_png(
                    &output.join(format!("{stem}.png")),
                    &screenshot,
                );
                std::fs::write(output.join(format!("{stem}.svg")), vector).unwrap();
            }
        }
    }
}

#[test]
fn clock_crow_renders_visible_perches_hops_and_shared_events_on_device_layouts() {
    use crate::render::{FrameLayout, Viewport};
    use engine_common::{ClockEventKind, ClockEventProfile, Scenario};
    use scenario_clock::{ClockAction, ClockConfig, ClockDate, ClockReading, ClockScenario};
    use std::time::Duration;
    let windows = Rc::new(RefCell::new(Vec::new()));
    slint::platform::set_platform(Box::new(TestPlatform(windows.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    ui.show().unwrap();
    let windows = windows.borrow();
    let output = std::env::var_os("SPACEWARS_CROW_ARTIFACTS").map(std::path::PathBuf::from);
    if let Some(output) = &output {
        std::fs::create_dir_all(output).unwrap();
    }
    for (width, height) in [(800, 480), (1024, 768), (480, 800)] {
        windows[0].set_size(PhysicalSize::new(width, height));
        let viewport = Viewport::new(width as f32, height as f32);
        for name in ["entering", "perched", "hopping", "rain", "duck", "leaving"] {
            let mut state = ClockScenario::init(
                ClockConfig {
                    aspect_ratio: viewport.aspect_ratio(),
                    event_profile: ClockEventProfile::Off,
                    rain_amount: engine_common::ClockRainAmount::Heavy,
                    show_date: true,
                    ..Default::default()
                },
                // Seed 2 retains a hopping visit at every fixture size.
                if name == "hopping" { 2 } else { 42 },
            );
            ClockScenario::step(
                &mut state,
                &[ClockAction::set_reading(
                    ClockReading::new(12, 34, 0)
                        .unwrap()
                        .with_date(ClockDate::new(2026, 9, 25).unwrap()),
                )],
                Duration::ZERO,
            );
            let baseline = crate::thruster_visual_tests::raster(
                &ClockScenario::render_frame(&state),
                viewport,
            );
            ClockScenario::step(
                &mut state,
                &[ClockAction::preview_event(ClockEventKind::Crow)],
                Duration::ZERO,
            );
            for _ in 0..if name == "entering" { 65 } else { 480 } {
                if name != "entering"
                    && state
                        .crow_state()
                        .is_some_and(|c| c.phase.as_str() == "perched")
                {
                    break;
                }
                ClockScenario::step(&mut state, &[], Duration::from_millis(16));
            }
            if name == "hopping" {
                for _ in 0..22 * 60 {
                    if state
                        .crow_state()
                        .is_some_and(|c| c.phase.as_str() == "hopping" && c.phase_tick >= 12)
                    {
                        break;
                    }
                    ClockScenario::step(&mut state, &[], Duration::from_millis(16));
                }
                assert_eq!(state.crow_state().unwrap().phase.as_str(), "hopping");
            } else if matches!(name, "rain" | "duck" | "leaving") {
                let action = match name {
                    "rain" => ClockAction::preview_event(ClockEventKind::Rain),
                    "duck" => ClockAction::toggle_player_duck(1),
                    _ => ClockAction::preview_event(ClockEventKind::Falling),
                };
                ClockScenario::step(&mut state, &[action], Duration::ZERO);
                // Under a heavy shower at the world's pull more drops are in
                // the air at once, and a shy crow gives up its perches sooner:
                // it leaves about 1.6 s in on the Picade, where at the room's
                // old pull it kept trying past 3.
                let steps = match name {
                    "leaving" => 20,
                    "rain" => 60,
                    _ => 180,
                };
                for _ in 0..steps {
                    ClockScenario::step(&mut state, &[], Duration::from_millis(16));
                }
            } else {
                assert_eq!(state.crow_state().unwrap().phase.as_str(), name);
            }
            assert!(state.crow_state().is_some());
            let frame = ClockScenario::render_frame(&state);
            let pixels = crate::thruster_visual_tests::raster(&frame, viewport);
            if matches!(name, "entering" | "perched" | "hopping") {
                let changed = pixels
                    .as_slice()
                    .iter()
                    .zip(baseline.as_slice())
                    .filter(|(a, b)| a != b)
                    .count();
                assert!(
                    changed > 80,
                    "{width}x{height} {name}: crow must reach visible pixels, got {changed}"
                );
            }
            let vector = crate::thruster_visual_tests::svg(&frame, viewport);
            assert!(!vector.contains("NaN") && !vector.contains("inf"));
            reset_panels(&ui);
            let overlay = crate::render::raster_text_overlay(
                std::slice::from_ref(&frame),
                viewport,
                FrameLayout::EqualHorizontal,
            );
            ui.set_raster_visible(true);
            ui.set_raster_frame(Image::from_rgb8(pixels));
            ui.set_primitives(Rc::new(slint::VecModel::from(overlay)).into());
            let mut screenshot = SharedPixelBuffer::<Rgb8Pixel>::new(width, height);
            windows[0].request_redraw();
            windows[0].draw_if_needed(|renderer| {
                renderer.render(screenshot.make_mut_slice(), width as usize);
            });
            if let Some(output) = &output {
                let stem = format!("crow-{width}x{height}-{name}");
                crate::thruster_visual_tests::write_png(
                    &output.join(format!("{stem}.png")),
                    &screenshot,
                );
                std::fs::write(output.join(format!("{stem}.svg")), vector).unwrap();
            }
        }
    }
}

#[test]
fn clock_calendar_month_moves_today_between_the_first_and_sixth_rows() {
    use crate::render::{FrameLayout, Viewport};
    use crate::thruster_visual_tests::{raster, svg, write_png};
    use engine_common::{
        ClockEventKind, ClockEventProfile, ClockTimeFormat, ClockWeekStart, Scenario,
    };
    use scenario_clock::{ClockAction, ClockConfig, ClockDate, ClockReading, ClockScenario};
    use std::time::Duration;

    let output = std::env::var_os("SPACEWARS_CALENDAR_ARTIFACTS").map(std::path::PathBuf::from);
    // In both examples the 1st is in the last column and the 30th in the
    // first. Compare the actual ink so header text and brass rings cancel.
    for (year, week_start, time_format) in [
        (2024, ClockWeekStart::Monday, ClockTimeFormat::TwelveHour),
        (
            2029,
            ClockWeekStart::Sunday,
            ClockTimeFormat::TwentyFourHour,
        ),
    ] {
        for (width, height) in [(800, 480), (1024, 768), (480, 800)] {
            let viewport = Viewport::new(width as f32, height as f32);
            let mut state = ClockScenario::init(
                ClockConfig {
                    aspect_ratio: viewport.aspect_ratio(),
                    event_profile: ClockEventProfile::Off,
                    show_date: true,
                    week_start,
                    time_format,
                    ..Default::default()
                },
                186,
            );
            state.set_viewport(viewport.width, viewport.height);
            let date = |day| {
                ClockAction::set_reading(
                    ClockReading::new(23, 59, 0)
                        .unwrap()
                        .with_date(ClockDate::new(year, 9, day).unwrap()),
                )
            };
            ClockScenario::step(
                &mut state,
                &[
                    date(1),
                    ClockAction::preview_event(ClockEventKind::Calendar),
                ],
                Duration::ZERO,
            );
            for _ in 0..90 {
                ClockScenario::step(&mut state, &[], Duration::from_millis(16));
            }
            let [first, last] = [1, 30].map(|day| {
                ClockScenario::step(&mut state, &[date(day)], Duration::ZERO);
                let frame = ClockScenario::render_frame(&state);
                let overlay = crate::render::raster_text_overlay(
                    std::slice::from_ref(&frame),
                    viewport,
                    FrameLayout::EqualHorizontal,
                );
                assert!(overlay.is_empty(), "the ordinary date line must give way");
                let pixels = raster(&frame, viewport);
                let vector = svg(&frame, viewport);
                assert!(!vector.contains("NaN") && !vector.contains("inf"));
                if let Some(dir) = &output {
                    std::fs::create_dir_all(dir).unwrap();
                    let name = format!("month-{width}x{height}-{year}-09-{day:02}");
                    write_png(&dir.join(format!("{name}.png")), &pixels);
                    std::fs::write(dir.join(format!("{name}.svg")), vector).unwrap();
                }
                pixels
            });
            let gold = |p: &Rgb8Pixel| p.r > 230 && p.g > 150 && p.b < 120;
            let mut gained = 0;
            let mut lost = 0;
            for (index, (a, b)) in first.as_slice().iter().zip(last.as_slice()).enumerate() {
                let (x, y) = (index % width, index / width);
                if gold(a) && !gold(b) {
                    assert!(x > width / 2 && y < height / 2);
                    lost += 1;
                } else if gold(b) && !gold(a) {
                    assert!(x < width / 2 && y > height / 2);
                    gained += 1;
                }
            }
            assert!(gained > 250 && lost > 250, "{width}×{height} in {year}");
        }
    }
}

#[test]
fn clock_calendar_date_renders_in_band_through_native_text_overlay() {
    use crate::render::{FrameLayout, Viewport};
    use engine_common::{ClockEventKind, ClockEventProfile, Scenario};
    use scenario_clock::{ClockAction, ClockConfig, ClockDate, ClockReading, ClockScenario};
    use std::time::Duration;
    let windows = Rc::new(RefCell::new(Vec::new()));
    slint::platform::set_platform(Box::new(TestPlatform(windows.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    ui.show().unwrap();
    let windows = windows.borrow();
    for (width, height) in [(800, 480), (1024, 768), (480, 800)] {
        windows[0].set_size(PhysicalSize::new(width, height));
        let viewport = Viewport::new(width as f32, height as f32);
        let mut state = ClockScenario::init(
            ClockConfig {
                aspect_ratio: viewport.aspect_ratio(),
                show_date: true,
                event_profile: ClockEventProfile::Off,
                ..Default::default()
            },
            42,
        );
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_reading(
                ClockReading::new(23, 58, 0)
                    .unwrap()
                    .with_date(ClockDate::new(2026, 9, 30).unwrap()),
            )],
            Duration::ZERO,
        );
        for (name, event) in [
            ("idle", None),
            ("rain", Some(ClockEventKind::Rain)),
            ("marquee", Some(ClockEventKind::Marquee)),
        ] {
            if let Some(event) = event {
                ClockScenario::step(
                    &mut state,
                    &[ClockAction::preview_event(event)],
                    Duration::ZERO,
                );
                for _ in 0..120 {
                    ClockScenario::step(&mut state, &[], Duration::from_millis(16));
                }
            }
            reset_panels(&ui);
            ui.set_launcher_scenario("clock".into());
            let frame = ClockScenario::render_frame(&state);
            let frames = [frame];
            let overlay =
                crate::render::raster_text_overlay(&frames, viewport, FrameLayout::EqualHorizontal);
            assert!(overlay.iter().any(|p| p.text == "WEDNESDAY · SEPTEMBER 30"));
            let pixels = crate::thruster_visual_tests::raster(&frames[0], viewport);
            ui.set_raster_visible(true);
            ui.set_raster_frame(Image::from_rgb8(pixels));
            ui.set_primitives(Rc::new(slint::VecModel::from(overlay)).into());
            let mut screenshot = SharedPixelBuffer::<Rgb8Pixel>::new(width, height);
            windows[0].request_redraw();
            windows[0].draw_if_needed(|renderer| {
                renderer.render(screenshot.make_mut_slice(), width as usize);
            });
            let label: Vec<_> = screenshot
                .as_slice()
                .iter()
                .enumerate()
                .filter(|(i, p)| {
                    *i / (width as usize) < height as usize * 7 / 100
                        && p.r > 80
                        && p.g > 120
                        && p.b > 120
                })
                .map(|(i, _)| (i % width as usize, i / width as usize))
                .collect();
            assert!(label.len() > 100, "date text must reach real Slint pixels");
            assert!(
                label
                    .iter()
                    .all(|&(x, y)| x > 3 && x + 3 < width as usize && y > 1)
            );
            if let Some(directory) = std::env::var_os("SPACEWARS_CALENDAR_ARTIFACTS") {
                let directory = std::path::PathBuf::from(directory);
                std::fs::create_dir_all(&directory).unwrap();
                crate::thruster_visual_tests::write_png(
                    &directory.join(format!("calendar-{width}x{height}-{name}.png")),
                    &screenshot,
                );
            }
        }
    }
}

#[test]
fn clock_themes_dress_the_date_line_through_native_text_overlay() {
    use crate::render::{FrameLayout, Viewport};
    use engine_common::{ClockEventProfile, ClockLampMode, ClockThemeChoice, Scenario};
    use scenario_clock::{ClockAction, ClockConfig, ClockDate, ClockReading, ClockScenario};
    use std::time::Duration;
    let windows = Rc::new(RefCell::new(Vec::new()));
    slint::platform::set_platform(Box::new(TestPlatform(windows.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    ui.show().unwrap();
    let windows = windows.borrow();
    for (width, height) in [(800, 480), (1024, 768), (480, 800)] {
        windows[0].set_size(PhysicalSize::new(width, height));
        let viewport = Viewport::new(width as f32, height as f32);
        // Each theme's date line color: Normal's pale teal, Christmas's red.
        for (theme, name, [r, g, b]) in [
            (ClockThemeChoice::Normal, "normal", [0.52, 0.72, 0.77]),
            (ClockThemeChoice::Christmas, "christmas", [0.92, 0.42, 0.40]),
        ] {
            let mut state = ClockScenario::init(
                ClockConfig {
                    aspect_ratio: viewport.aspect_ratio(),
                    show_date: true,
                    time_format: engine_common::ClockTimeFormat::TwelveHour,
                    lamps: ClockLampMode::Steady,
                    event_profile: ClockEventProfile::Off,
                    theme,
                    ..Default::default()
                },
                42,
            );
            ClockScenario::step(
                &mut state,
                &[ClockAction::set_reading(
                    ClockReading::new(21, 34, 0)
                        .unwrap()
                        .with_date(ClockDate::new(2026, 12, 24).unwrap()),
                )],
                Duration::ZERO,
            );
            reset_panels(&ui);
            ui.set_launcher_scenario("clock".into());
            let frames = [ClockScenario::render_frame(&state)];
            let overlay =
                crate::render::raster_text_overlay(&frames, viewport, FrameLayout::EqualHorizontal);
            let date = overlay
                .iter()
                .find(|p| p.text == "THURSDAY · DECEMBER 24")
                .unwrap();
            assert_eq!(
                date.color,
                slint::Brush::SolidColor(slint::Color::from_argb_f32(1.0, r, g, b)),
                "{name}: the date line wears the theme's label color"
            );
            let pixels = crate::thruster_visual_tests::raster(&frames[0], viewport);
            ui.set_raster_visible(true);
            ui.set_raster_frame(Image::from_rgb8(pixels));
            ui.set_primitives(Rc::new(slint::VecModel::from(overlay)).into());
            let mut screenshot = SharedPixelBuffer::<Rgb8Pixel>::new(width, height);
            windows[0].request_redraw();
            windows[0].draw_if_needed(|renderer| {
                renderer.render(screenshot.make_mut_slice(), width as usize);
            });
            // Red text pixels in the upper band, clear of the bulbs below it.
            let band = height as usize * 6 / 100;
            let red = screenshot
                .as_slice()
                .iter()
                .enumerate()
                .filter(|(i, p)| {
                    *i / (width as usize) < band && p.r > 150 && p.g < 110 && p.b < 110
                })
                .count();
            if theme == ClockThemeChoice::Christmas {
                assert!(
                    red > 50,
                    "{width}x{height}: the red date must reach real Slint pixels, got {red}"
                );
            } else {
                assert_eq!(red, 0, "{width}x{height}: Normal's date line is not red");
            }
            if let Some(directory) = std::env::var_os("SPACEWARS_CLOCK_ARTIFACTS") {
                let directory = std::path::PathBuf::from(directory);
                std::fs::create_dir_all(&directory).unwrap();
                crate::thruster_visual_tests::write_png(
                    &directory.join(format!("theme-{width}x{height}-{name}.png")),
                    &screenshot,
                );
            }
        }
    }
}

#[test]
fn clock_events_and_a_change_of_theme_wear_the_theme_in_real_pixels() {
    use crate::render::{FrameLayout, Viewport};
    use engine_common::{
        ClockEventKind, ClockEventProfile, ClockLampMode, ClockMarqueePreset, ClockThemeChoice,
        Scenario,
    };
    use scenario_clock::{ClockAction, ClockConfig, ClockDate, ClockReading, ClockScenario};
    use std::time::Duration;
    const TICK: Duration = Duration::from_nanos(16_666_667);
    let windows = Rc::new(RefCell::new(Vec::new()));
    slint::platform::set_platform(Box::new(TestPlatform(windows.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    ui.show().unwrap();
    let windows = windows.borrow();
    let (width, height) = (800, 480);
    windows[0].set_size(PhysicalSize::new(width, height));
    let viewport = Viewport::new(width as f32, height as f32);
    let clock = |theme| {
        let mut state = ClockScenario::init(
            ClockConfig {
                aspect_ratio: viewport.aspect_ratio(),
                show_date: true,
                time_format: engine_common::ClockTimeFormat::TwelveHour,
                lamps: ClockLampMode::Steady,
                event_profile: ClockEventProfile::Off,
                marquee_preset: ClockMarqueePreset::ClockChase,
                theme,
                ..Default::default()
            },
            42,
        );
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_reading(
                ClockReading::new(21, 34, 0)
                    .unwrap()
                    .with_date(ClockDate::new(2026, 12, 24).unwrap()),
            )],
            Duration::ZERO,
        );
        state
    };
    let shoot = |state: &scenario_clock::ClockState| {
        reset_panels(&ui);
        ui.set_launcher_scenario("clock".into());
        let frames = [ClockScenario::render_frame(state)];
        let overlay =
            crate::render::raster_text_overlay(&frames, viewport, FrameLayout::EqualHorizontal);
        let pixels = crate::thruster_visual_tests::raster(&frames[0], viewport);
        ui.set_raster_visible(true);
        ui.set_raster_frame(Image::from_rgb8(pixels));
        ui.set_primitives(Rc::new(slint::VecModel::from(overlay)).into());
        let mut screenshot = SharedPixelBuffer::<Rgb8Pixel>::new(width, height);
        windows[0].request_redraw();
        windows[0].draw_if_needed(|renderer| {
            renderer.render(screenshot.make_mut_slice(), width as usize);
        });
        screenshot
    };
    let count = |shot: &SharedPixelBuffer<Rgb8Pixel>, matches: fn(&Rgb8Pixel) -> bool| {
        shot.as_slice().iter().filter(|p| matches(p)).count()
    };
    // Normal's lit cells are cyan at any brightness: green and blue alike, and
    // both well above red. The string's blue bulbs are bluer than green.
    let cyan: fn(&Rgb8Pixel) -> bool =
        |p| p.g > p.r.saturating_add(60) && p.b > p.r.saturating_add(60) && p.g.abs_diff(p.b) < 40;
    let save = |shot: &SharedPixelBuffer<Rgb8Pixel>, name: &str| {
        if let Some(directory) = std::env::var_os("SPACEWARS_CLOCK_ARTIFACTS") {
            let directory = std::path::PathBuf::from(directory);
            std::fs::create_dir_all(&directory).unwrap();
            crate::thruster_visual_tests::write_png(
                &directory.join(format!("theme-{width}x{height}-{name}.png")),
                shot,
            );
        }
    };
    // An event runs the same in both, and only Normal's face shows its cyan.
    // Color Cycle sets out from the theme's colors toward its own violet, and
    // Explosion's pieces and the chase's trail start from the theme's warm
    // white.
    for (kind, ticks, name) in [
        (ClockEventKind::ColorCycle, 25, "christmas-color-cycle"),
        (ClockEventKind::Explosion, 150, "christmas-explosion"),
        (ClockEventKind::Marquee, 140, "christmas-marquee"),
    ] {
        let mut normal = clock(ClockThemeChoice::Normal);
        let mut christmas = clock(ClockThemeChoice::Christmas);
        for state in [&mut normal, &mut christmas] {
            ClockScenario::step(state, &[ClockAction::trigger_event(kind)], Duration::ZERO);
            for _ in 0..ticks {
                ClockScenario::step(state, &[], TICK);
            }
            assert_eq!(state.event_kind(), Some(kind), "{name}");
        }
        let (normal, christmas) = (shoot(&normal), shoot(&christmas));
        assert!(count(&normal, cyan) > 200, "{name}");
        assert_eq!(count(&christmas, cyan), 0, "{name}");
        save(&christmas, name);
    }
    // Half a second's fade, at its middle: the face is half way from cyan to
    // warm white, and the string is half lit.
    let mut state = clock(ClockThemeChoice::Normal);
    ClockScenario::step(&mut state, &[], TICK);
    let christmas = ClockAction::configure(engine_common::ClockSettings {
        theme: ClockThemeChoice::Christmas,
        ..state.settings()
    });
    ClockScenario::step(&mut state, &[christmas], TICK);
    for _ in 1..15 {
        ClockScenario::step(&mut state, &[], TICK);
    }
    let fade = shoot(&state);
    let halfway: fn(&Rgb8Pixel) -> bool = |p| (150..=190).contains(&p.r) && p.g > 215 && p.b > 195;
    assert_eq!(count(&fade, cyan), 0, "the fade has left Normal's cyan");
    assert!(count(&fade, halfway) > 200, "the face is half way");
    save(&fade, "fade");
}

/// The Clock's settings pages at each device size, over the paused Clock and
/// in the launcher, and the pause menu's first page, its activity pages and
/// More. With `SPACEWARS_CLOCK_ARTIFACTS` set, each page is saved as
/// `pages-<W>x<H>-<page>.png`, or `pages-<W>x<H>-launcher-<page>.png`.
#[test]
fn clock_settings_pages_render_at_each_size() {
    use crate::clock_menu::{Menu, Page};
    use crate::render::{FrameLayout, Viewport};
    use engine_common::{
        ClockCrowWaterTolerance, ClockEventKind, ClockEventProfile, ClockEvents,
        ClockMarqueePreset, ClockRainAmount, ClockSettings, ClockThemeChoice, ClockTimeFormat,
        Scenario,
    };
    use scenario_clock::{ClockAction, ClockConfig, ClockDate, ClockReading, ClockScenario};
    use slint::Model;
    use std::time::Duration;
    let windows = Rc::new(RefCell::new(Vec::new()));
    slint::platform::set_platform(Box::new(TestPlatform(windows.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    ui.show().unwrap();
    let windows = windows.borrow();
    // The longest values, and an event Off, so the summaries and rows show
    // what they do with them. Crow and Rain have the least room, beside Play.
    let settings = ClockSettings {
        afterglow: engine_common::ClockAfterglow::Constellations,
        time_format: ClockTimeFormat::TwelveHour,
        show_date: true,
        theme: ClockThemeChoice::Christmas,
        event_profile: ClockEventProfile::Demo,
        events: ClockEvents {
            coins: false,
            ..ClockEvents::default()
        },
        rain_amount: ClockRainAmount::Medium,
        crow_water_tolerance: ClockCrowWaterTolerance::Varied,
        marquee_preset: ClockMarqueePreset::TextRibbon,
        ..ClockSettings::default()
    };
    for (width, height) in [(800, 480), (1024, 768), (480, 800)] {
        windows[0].set_size(PhysicalSize::new(width, height));
        let viewport = Viewport::new(width as f32, height as f32);
        let mut state = ClockScenario::init(
            ClockConfig {
                aspect_ratio: viewport.aspect_ratio(),
                ..Default::default()
            },
            42,
        );
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_reading(
                ClockReading::new(21, 34, 0)
                    .unwrap()
                    .with_date(ClockDate::new(2026, 12, 24).unwrap()),
            )],
            Duration::ZERO,
        );
        let frames = [ClockScenario::render_frame(&state)];
        let overlay =
            crate::render::raster_text_overlay(&frames, viewport, FrameLayout::EqualHorizontal);
        let face = crate::thruster_visual_tests::raster(&frames[0], viewport);
        // The activity pages say what each choice would do once rain has
        // started: the duck joins it, and most events would replace it. The
        // face behind them, which they all but hide, is the one before.
        ClockScenario::step(
            &mut state,
            &[ClockAction::preview_event(ClockEventKind::Rain)],
            Duration::ZERO,
        );
        let activities = state.activities();
        // Focus on Events on the top page, on Theme, on Cell Swap
        // under its heading, on Crow under its own, and on Rain at the end of
        // the Events page, on the first row of the pause menu's first page
        // and More, where they open, and on the first choice of each activity
        // page. Each is found by its ID, so a row added above it moves the
        // focus with it.
        for (menu, page, focus, name) in [Menu::Pause, Menu::Launcher]
            .into_iter()
            .flat_map(|menu| {
                [
                    (Page::Top, "events", "top"),
                    (Page::Look, "theme", "look"),
                    (Page::Look, "afterglow", "afterglow"),
                    (Page::Events, "cell-swap", "events"),
                    (Page::Events, "crow", "events-visitors"),
                    (Page::Events, "rain", "events-room"),
                ]
                .map(|(page, focus, name)| (menu, page, focus, name))
            })
            .chain([
                (Menu::Pause, Page::Activities, "resume", "pause"),
                (Menu::Pause, Page::Play, "duck", "play"),
                (Menu::Pause, Page::Invite, "duck", "invite"),
                (Menu::Pause, Page::Start, "falling", "start"),
                (Menu::Pause, Page::More, "controls", "more"),
            ])
        {
            reset_panels(&ui);
            ui.set_launcher_scenario("clock".into());
            crate::apply_scenario_metadata(&ui, "clock");
            crate::clock_controls::publish_settings(&ui, settings);
            crate::clock_menu::publish_activities(&ui, &activities);
            ui.set_clock_menu_page(page.name().into());
            // The time the face shows, in its format.
            ui.set_clock_menu_time("9:34 PM".into());
            let name = match menu {
                Menu::Pause => {
                    ui.set_raster_visible(true);
                    ui.set_raster_frame(Image::from_rgb8(face.clone()));
                    ui.set_primitives(Rc::new(slint::VecModel::from(overlay.clone())).into());
                    ui.set_ingame_menu_visible(true);
                    ui.set_ingame_clock_visible(true);
                    name.to_owned()
                }
                Menu::Launcher => {
                    ui.set_launcher_visible(true);
                    ui.set_launcher_settings_visible(true);
                    format!("launcher-{name}")
                }
            };
            let index = crate::clock_menu::page_rows(&ui, menu)
                .iter()
                .position(|row| row.id == focus)
                .unwrap_or_else(|| panic!("{name}: no {focus} row"));
            menu.set_focus(&ui, index as i32);
            // The list scrolls to the focused row in a change handler, which
            // runs with the timers.
            slint::platform::update_timers_and_animations();
            let mut shot = SharedPixelBuffer::<Rgb8Pixel>::new(width, height);
            windows[0].request_redraw();
            windows[0].draw_if_needed(|renderer| {
                renderer.render(shot.make_mut_slice(), width as usize);
            });
            // Only the focused row's border draws a long straight run of its
            // lit color, so finding one shows the list scrolled the row into
            // view.
            let lit = Rgb8Pixel::new(0x80, 0xd8, 0xff);
            assert!(
                shot.as_slice().chunks(width as usize).any(|line| line
                    .split(|pixel| *pixel != lit)
                    .any(|run| run.len() >= 200)),
                "{name} at {width}×{height}: the focused row is out of view"
            );
            if let Some(directory) = std::env::var_os("SPACEWARS_CLOCK_ARTIFACTS") {
                let directory = std::path::PathBuf::from(directory);
                std::fs::create_dir_all(&directory).unwrap();
                crate::thruster_visual_tests::write_png(
                    &directory.join(format!("pages-{width}x{height}-{name}.png")),
                    &shot,
                );
            }
        }
    }
}

/// At each size, every row of every page of the Clock's pause menu takes a tap
/// where it is drawn, scrolled into view or not. Focused, a row draws its lit
/// border, and a tap inside that border presses the row the control API
/// selects, which it lists at that row. Back takes a tap the same way.
#[test]
fn clock_pause_rows_take_taps_where_they_are_drawn_at_each_size() {
    use crate::SettingsRowKind;
    use crate::clock_menu::{Menu, Page};
    use engine_common::{ClockEventKind, ClockSettings, Scenario};
    use scenario_clock::{ClockAction, ClockConfig, ClockScenario};
    use slint::Model;
    use slint::platform::{PointerEventButton, WindowEvent};
    use std::cell::Cell;
    use std::time::Duration;
    let windows = Rc::new(RefCell::new(Vec::new()));
    slint::platform::set_platform(Box::new(TestPlatform(windows.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    ui.show().unwrap();
    let windows = windows.borrow();
    let activated = Rc::new(Cell::new(None));
    ui.on_clock_menu_activate({
        let activated = Rc::clone(&activated);
        move |index| activated.set(Some(index))
    });
    let backs = Rc::new(Cell::new(0));
    ui.on_clock_menu_back({
        let backs = Rc::clone(&backs);
        move || backs.set(backs.get() + 1)
    });
    let tap = |x: f32, y: f32| {
        let position = slint::LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        ui.window()
            .dispatch_event(WindowEvent::PointerPressed { position, button });
        ui.window()
            .dispatch_event(WindowEvent::PointerReleased { position, button });
    };
    // With rain falling, every activity page has rows, and Events has its
    // most.
    let mut state = ClockScenario::init(ClockConfig::default(), 42);
    ClockScenario::step(
        &mut state,
        &[ClockAction::preview_event(ClockEventKind::Rain)],
        Duration::ZERO,
    );
    let activities = state.activities();
    for (width, height) in [(800, 480), (1024, 768), (480, 800)] {
        windows[0].set_size(PhysicalSize::new(width, height));
        // The window repaints only what changes, into the frame before.
        let mut shot = SharedPixelBuffer::<Rgb8Pixel>::new(width, height);
        for page in [
            Page::Activities,
            Page::Play,
            Page::Invite,
            Page::Start,
            Page::More,
            Page::Top,
            Page::Look,
            Page::Events,
        ] {
            reset_panels(&ui);
            ui.set_launcher_scenario("clock".into());
            crate::apply_scenario_metadata(&ui, "clock");
            crate::clock_controls::publish_settings(&ui, ClockSettings::default());
            crate::clock_menu::publish_activities(&ui, &activities);
            ui.set_ingame_menu_visible(true);
            ui.set_ingame_clock_visible(true);
            crate::clock_menu::show(&ui, Menu::Pause, page, None);
            let rows = crate::clock_menu::page_rows(&ui, Menu::Pause);
            let targets = crate::clock_menu::targets(&ui, Menu::Pause);
            let last = rows.row_count() as i32 + i32::from(page.has_back());
            for index in 0..last {
                let row = rows.row_data(index as usize);
                if row
                    .as_ref()
                    .is_some_and(|row| row.kind == SettingsRowKind::Heading)
                {
                    continue;
                }
                let name = row.map_or_else(|| "Back".into(), |row| row.id.to_string());
                let at = format!("{} › {name} at {width}×{height}", page.name());
                Menu::Pause.set_focus(&ui, index);
                // The list scrolls to the focused row in a change handler,
                // which runs with the timers.
                slint::platform::update_timers_and_animations();
                windows[0].request_redraw();
                windows[0].draw_if_needed(|renderer| {
                    renderer.render(shot.make_mut_slice(), width as usize);
                });
                let (left, top, bottom) =
                    lit_border(&shot).unwrap_or_else(|| panic!("{at}: the row is out of view"));
                // Left of the row's ‹ and ›, its switch and its Play.
                activated.set(None);
                let before = backs.get();
                tap(left as f32 + 24.0, (top + bottom) as f32 / 2.0);
                if index < rows.row_count() as i32 {
                    assert_eq!(activated.get(), Some(index), "{at}");
                } else {
                    assert_eq!(backs.get(), before + 1, "{at}");
                }
                let selected = crate::clock_menu::selected(&ui, Menu::Pause);
                assert!(
                    targets.iter().any(|(control, row, _)| *row == index
                        && (control.id == selected
                            || control.id.starts_with(&format!("{selected}.")))),
                    "{at}: the control API lists {selected} elsewhere"
                );
            }
        }
    }
}

/// The left edge, top and bottom of the focused row's border in `shot`: the
/// only long straight runs of its lit color.
fn lit_border(shot: &SharedPixelBuffer<Rgb8Pixel>) -> Option<(usize, usize, usize)> {
    let lit = Rgb8Pixel::new(0x80, 0xd8, 0xff);
    let mut border: Option<(usize, usize, usize)> = None;
    for (y, line) in shot.as_slice().chunks(shot.width() as usize).enumerate() {
        let mut x = 0;
        for run in line.split(|pixel| *pixel != lit) {
            if run.len() >= 200 {
                border = Some(border.map_or((x, y, y), |(left, top, _)| (left.min(x), top, y)));
            }
            x += run.len() + 1;
        }
    }
    border
}

#[test]
fn the_theme_control_and_what_auto_does_show_on_both_settings_pages() {
    use crate::clock_menu::Menu;
    use crate::render::{FrameLayout, Viewport};
    use engine_common::{
        ClockEventProfile, ClockLampMode, ClockSettings, ClockThemeChoice, Scenario,
    };
    use scenario_clock::{ClockAction, ClockConfig, ClockDate, ClockReading, ClockScenario};
    use slint::Model;
    use std::time::Duration;
    let windows = Rc::new(RefCell::new(Vec::new()));
    slint::platform::set_platform(Box::new(TestPlatform(windows.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    ui.show().unwrap();
    let windows = windows.borrow();
    // Christmas, the longest choice.
    let settings = ClockSettings {
        theme: ClockThemeChoice::Christmas,
        ..ClockSettings::default()
    };
    // How wide the line about Auto is in each menu, at each size.
    let mut widths = [Vec::new(), Vec::new()];
    for (width, height) in [(800, 480), (1024, 768), (480, 800)] {
        windows[0].set_size(PhysicalSize::new(width, height));
        let viewport = Viewport::new(width as f32, height as f32);
        // The live page shows over the paused Clock, here in Christmas.
        let mut state = ClockScenario::init(
            ClockConfig {
                aspect_ratio: viewport.aspect_ratio(),
                show_date: true,
                lamps: ClockLampMode::Steady,
                event_profile: ClockEventProfile::Off,
                theme: ClockThemeChoice::Christmas,
                ..Default::default()
            },
            42,
        );
        ClockScenario::step(
            &mut state,
            &[ClockAction::set_reading(
                ClockReading::new(21, 34, 0)
                    .unwrap()
                    .with_date(ClockDate::new(2026, 12, 24).unwrap()),
            )],
            Duration::ZERO,
        );
        let frames = [ClockScenario::render_frame(&state)];
        let overlay =
            crate::render::raster_text_overlay(&frames, viewport, FrameLayout::EqualHorizontal);
        let face = crate::thruster_visual_tests::raster(&frames[0], viewport);
        let shoot = |menu: Menu, focus: i32| {
            reset_panels(&ui);
            ui.set_launcher_scenario("clock".into());
            crate::apply_scenario_metadata(&ui, "clock");
            crate::clock_controls::publish_settings(&ui, settings);
            match menu {
                Menu::Pause => {
                    ui.set_raster_visible(true);
                    ui.set_raster_frame(Image::from_rgb8(face.clone()));
                    ui.set_primitives(Rc::new(slint::VecModel::from(overlay.clone())).into());
                    ui.set_ingame_menu_visible(true);
                    ui.set_ingame_clock_visible(true);
                }
                Menu::Launcher => {
                    ui.set_launcher_visible(true);
                    ui.set_launcher_settings_visible(true);
                }
            }
            ui.set_clock_menu_page("look".into());
            menu.set_focus(&ui, focus);
            let mut shot = SharedPixelBuffer::<Rgb8Pixel>::new(width, height);
            windows[0].request_redraw();
            windows[0].draw_if_needed(|renderer| {
                renderer.render(shot.make_mut_slice(), width as usize);
            });
            shot
        };
        let band = |shot: &SharedPixelBuffer<Rgb8Pixel>, top: u32, rows: u32| {
            let at = (top * width) as usize;
            shot.as_slice()[at..at + (rows * width) as usize].to_vec()
        };
        // How wide a line of text is in its box, `from` to `to` across and
        // `rows` down from `top`: from the first column anything differs from
        // the panel beside the box to the last.
        let ink = |shot: &SharedPixelBuffer<Rgb8Pixel>, top: u32, rows: u32, from: u32, to: u32| {
            let pixels = shot.as_slice();
            let panel = pixels[(top * width + from - 12) as usize];
            let inked: Vec<u32> = (from..to)
                .filter(|&x| {
                    (top..top + rows).any(|y| {
                        let p = pixels[(y * width + x) as usize];
                        p.r.abs_diff(panel.r)
                            .max(p.g.abs_diff(panel.g))
                            .max(p.b.abs_diff(panel.b))
                            > 40
                    })
                })
                .collect();
            inked.last().unwrap() - inked.first().unwrap()
        };
        // The Look page's help line says what Auto does while Theme is
        // selected, and what Lamps do while they are. Follow the Look
        // list's actual height at each layout size.
        let compact = width.min(height) <= 540;
        let portrait = compact && height > width;
        let row_stride: u32 = if portrait {
            64
        } else if compact {
            60
        } else {
            48
        };
        let row_gap: u32 = if compact { 6 } else { 4 };
        for (index, menu, chrome, above_foot, widest, pad, page) in [
            (
                0,
                Menu::Pause,
                if compact { 164 } else { 176 },
                if compact { 106 } else { 108 },
                600,
                if compact { 16 } else { 24 },
                "live",
            ),
            (
                1,
                Menu::Launcher,
                if compact { 192 } else { 184 },
                if compact { 116 } else { 106 },
                760,
                24,
                "launcher",
            ),
        ] {
            let theme = shoot(menu, 2);
            let rows = crate::clock_menu::page_rows(&ui, menu).row_count() as u32;
            let available = if compact {
                height - 16
            } else if height > width {
                height - 24
            } else {
                (height - 24).min(520)
            };
            let panel_height = (chrome + rows * row_stride - row_gap).min(available);
            let status = (height - panel_height) / 2 + panel_height - above_foot + 8;
            assert_ne!(
                band(&theme, status, 20),
                band(&shoot(menu, 3), status, 20),
                "{menu:?} at {width}x{height}"
            );
            let panel_width = if compact {
                width - 16
            } else {
                (width - 32).min(widest)
            };
            widths[index].push(ink(
                &theme,
                status,
                20,
                (width - panel_width) / 2 + pad,
                (width + panel_width) / 2 - pad,
            ));
            if let Some(directory) = std::env::var_os("SPACEWARS_CLOCK_ARTIFACTS") {
                let directory = std::path::PathBuf::from(directory);
                std::fs::create_dir_all(&directory).unwrap();
                crate::thruster_visual_tests::write_png(
                    &directory.join(format!("theme-{width}x{height}-{page}-controls.png")),
                    &theme,
                );
            }
        }
    }
    // The line is whole at every size. Its box is narrower in portrait, so a
    // line cut short with an ellipsis would be narrower there too.
    for widths in widths {
        assert!(widths[0] > 250, "{widths:?}");
        assert!(widths.iter().all(|w| *w == widths[0]), "{widths:?}");
    }
}

#[test]
fn retained_text_updates_match_replaced_models_and_full_repaints() {
    use crate::{ScenePrimitive, host::update_scene_primitives};
    use slint::{Color, ModelRc, VecModel};
    let windows = Rc::new(RefCell::new(Vec::new()));
    slint::platform::set_platform(Box::new(TestPlatform(windows.clone()))).unwrap();
    let uis = [MainWindow::new().unwrap(), MainWindow::new().unwrap()];
    for ui in &uis {
        ui.show().unwrap();
    }
    let windows = windows.borrow();
    for (width, height) in [(320, 180), (180, 320)] {
        for window in windows.iter() {
            window.set_size(PhysicalSize::new(width, height));
        }
        let mut pixels = [
            SharedPixelBuffer::<Rgb8Pixel>::new(width, height),
            SharedPixelBuffer::<Rgb8Pixel>::new(width, height),
        ];
        let first = ScenePrimitive {
            width: width as f32 / 2.0,
            height: height as f32,
            text: "Walking back to ship".into(),
            text_x: 10.0,
            text_y: 30.0,
            color: Color::from_rgb_u8(255, 230, 150).into(),
            font_size: 16.0,
            ..Default::default()
        };
        let mut rows = vec![
            first.clone(),
            ScenePrimitive {
                x: width as f32 / 2.0,
                text: "Other pilot".into(),
                ..first.clone()
            },
        ];
        for step in 0..10 {
            match step {
                1 => {} // Identical publication must preserve existing pixels.
                2 => rows[0].text = "Board".into(),
                3 => {
                    rows[0].text_x = -12.0;
                    rows[0].text_y = 80.0;
                }
                4 => {
                    rows[0].font_size = 24.0;
                    rows[0].color = Color::from_argb_u8(120, 20, 255, 100).into();
                }
                5 => rows.push(ScenePrimitive {
                    text_y: 120.0,
                    text: "Rebuilt".into(),
                    ..first.clone()
                }),
                6 => {
                    rows.remove(0);
                }
                7 => rows.clear(),
                8 => rows.push(first.clone()),
                9 => rows[0].width = 30.0,
                _ => {}
            }
            update_scene_primitives(&uis[0], rows.clone());
            uis[1].set_primitives(ModelRc::new(VecModel::from(rows.clone())));
            for index in 0..2 {
                windows[index].request_redraw();
                assert!(windows[index].draw_if_needed(|renderer| {
                    renderer.render(pixels[index].make_mut_slice(), width as usize);
                }));
            }
            assert!(
                pixels[0].as_bytes() == pixels[1].as_bytes(),
                "text step {step}, {width}×{height}: stale pixels or clipping changed"
            );
        }
    }
}

impl Platform for TestPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        let mut windows = self.0.borrow_mut();
        let mode = if windows.is_empty() {
            RepaintBufferType::ReusedBuffer
        } else {
            RepaintBufferType::NewBuffer
        };
        let window = MinimalSoftwareWindow::new(mode);
        windows.push(window.clone());
        Ok(window)
    }
}

#[test]
fn clock_fonts_picker_and_faces_render_and_select_across_device_layouts() {
    use crate::render::Viewport;
    use engine_common::{ClockEventProfile, ClockFont, ClockFontSettings, Scenario};
    use scenario_clock::{ClockAction, ClockConfig, ClockReading, ClockScenario};
    let windows = Rc::new(RefCell::new(Vec::new()));
    slint::platform::set_platform(Box::new(TestPlatform(windows.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    ui.show().unwrap();
    crate::clock_fonts::install(&ui, crate::host::new_scenario_controls());
    let output = std::env::var_os("SPACEWARS_FONT_ARTIFACTS").map(std::path::PathBuf::from);
    if let Some(path) = &output {
        std::fs::create_dir_all(path).unwrap();
    }
    for (width, height) in [(800, 480), (1024, 768), (480, 800)] {
        windows.borrow()[0].set_size(PhysicalSize::new(width, height));
        reset_panels(&ui);
        ui.set_launcher_visible(true);
        ui.set_launcher_settings_visible(true);
        crate::clock_controls::publish_settings(&ui, engine_common::ClockSettings::default());
        crate::clock_menu::show(
            &ui,
            crate::clock_menu::Menu::Launcher,
            crate::clock_menu::Page::Look,
            None,
        );
        assert!(crate::ui_activation::activate(
            &ui,
            "launcher.settings.clock.fonts"
        ));
        assert!(ui.get_clock_fonts_visible());
        assert!(crate::ui_activation::activate(
            &ui,
            "clock.fonts.select.serif"
        ));
        assert_eq!(
            crate::clock_fonts::settings(&ui).unwrap().selected,
            ClockFont::Serif
        );
        assert!(crate::ui_activation::activate(
            &ui,
            "clock.fonts.pool.classic"
        ));
        assert!(
            !crate::clock_fonts::settings(&ui)
                .unwrap()
                .pool
                .contains(ClockFont::Classic)
        );
        assert!(crate::ui_activation::activate(&ui, "clock.fonts.rotate"));
        assert!(crate::clock_fonts::settings(&ui).unwrap().rotate);
        // The launcher's pages keep the choices until Start saves them.
        assert_eq!(
            crate::clock_menu::settings(&ui).map(|settings| settings.fonts),
            crate::clock_fonts::settings(&ui).ok()
        );
        let mut pixels = SharedPixelBuffer::<Rgb8Pixel>::new(width, height);
        windows.borrow()[0].request_redraw();
        windows.borrow()[0].draw_if_needed(|renderer| {
            renderer.render(pixels.make_mut_slice(), width as usize);
        });
        if let Some(path) = &output {
            crate::thruster_visual_tests::write_png(
                &path.join(format!("picker-{width}x{height}.png")),
                &pixels,
            );
        }
        assert!(crate::ui_activation::activate(&ui, "clock.fonts.back"));
        assert!(!ui.get_clock_fonts_visible());
        let mut faces = Vec::new();
        for font in ClockFont::ALL {
            let mut state = ClockScenario::init(
                ClockConfig {
                    aspect_ratio: width as f32 / height as f32,
                    fonts: ClockFontSettings {
                        selected: font,
                        ..Default::default()
                    },
                    event_profile: ClockEventProfile::Off,
                    ..Default::default()
                },
                42,
            );
            ClockScenario::step(
                &mut state,
                &[ClockAction::set_reading(
                    ClockReading::new(23, 58, 0).unwrap(),
                )],
                std::time::Duration::ZERO,
            );
            let frame = ClockScenario::render_frame(&state);
            let viewport = Viewport::new(width as f32, height as f32);
            let pixels = crate::thruster_visual_tests::raster(&frame, viewport);
            assert!(
                faces
                    .iter()
                    .all(|old: &SharedPixelBuffer<Rgb8Pixel>| old.as_slice() != pixels.as_slice())
            );
            let svg = crate::thruster_visual_tests::svg(&frame, viewport);
            assert!(!svg.contains("NaN") && !svg.contains("inf"));
            if let Some(path) = &output {
                crate::thruster_visual_tests::write_png(
                    &path.join(format!(
                        "{}-{width}x{height}.png",
                        font.label().to_ascii_lowercase()
                    )),
                    &pixels,
                );
            }
            faces.push(pixels);
        }
    }
}

fn reset_panels(ui: &MainWindow) {
    ui.set_training_visible(false);
    ui.set_launcher_visible(false);
    ui.set_launcher_settings_visible(false);
    ui.set_launcher_controls_visible(false);
    ui.set_ingame_menu_visible(false);
    ui.set_ingame_controls_visible(false);
    ui.set_ingame_clock_visible(false);
    ui.set_clock_fonts_visible(false);
    ui.set_game_over_visible(false);
    ui.set_scoreboard_visible(false);
    ui.set_autostart_settings_visible(false);
    ui.set_timezone_visible(false);
    ui.set_power_visible(false);
    ui.set_autostart_running(false);
    ui.set_autostart_caption("".into());
    ui.set_controller_disconnected_visible(false);
    ui.set_scenario_error_text("".into());
    ui.set_touch_test_visible(false);
    ui.set_sound_visible(false);
    ui.set_settings_save_error("".into());
    ui.set_settings_save_pending(false);
    ui.set_sound_focus_index(0);
    ui.set_device_info_visible(false);
    ui.set_controllers_visible(false);
    ui.set_performance_overlay_enabled(false);
    ui.set_performance_overlay_text("".into());
    ui.set_performance_overlay_details("".into());
    ui.set_launcher_busy(false);
    ui.set_spacewars_ui_visible(false);
    ui.set_launcher_scenario("clock".into());
    ui.set_launcher_scenario_title("Clock".into());
    ui.set_launcher_show_all(false);
    ui.set_launcher_focus_index(0);
}

#[test]
fn menu_lifecycles_match_full_repaints_and_preserve_root_state() {
    let windows = Rc::new(RefCell::new(Vec::new()));
    slint::platform::set_platform(Box::new(TestPlatform(windows.clone()))).unwrap();
    let uis = [MainWindow::new().unwrap(), MainWindow::new().unwrap()];
    let mut frame = SharedPixelBuffer::<Rgb8Pixel>::new(32, 24);
    for (index, pixel) in frame.make_mut_slice().iter_mut().enumerate() {
        *pixel = Rgb8Pixel::new((index % 32 * 7) as u8, (index / 32 * 9) as u8, 40);
    }
    let clock = engine_common::ClockSettings {
        time_format: engine_common::ClockTimeFormat::TwelveHour,
        event_profile: engine_common::ClockEventProfile::Off,
        ..Default::default()
    };
    for ui in &uis {
        ui.set_raster_visible(true);
        ui.set_raster_frame(Image::from_rgb8(frame.clone()));
        crate::clock_menu::publish(ui, &clock);
        // On the Clock's top page, Back in both menus. Theme on Look, and Cell
        // Swap on Events.
        ui.set_launcher_settings_focus_index(2);
        ui.set_ingame_clock_focus_index(2);
        ui.set_scenario_controls_help("Move with the joystick. A selects. B goes back.".into());
        ui.set_sound_volume_percent(5);
        ui.set_device_info_ready(true);
        ui.set_device_info_rows(slint::ModelRc::new(slint::VecModel::from(vec![
            crate::DeviceInfoRow {
                id: "info.hostname".into(),
                label: "Device · Hostname".into(),
                value: "sw-picade-2".into(),
            },
            crate::DeviceInfoRow {
                id: "info.addresses".into(),
                label: "Network · Local addresses".into(),
                value: "wlan0: 192.168.1.142\nwlan0: fe80::1234:5678:abcd:ef12".into(),
            },
            crate::DeviceInfoRow {
                id: "info.controllers".into(),
                label: "Controllers · Current player assignments".into(),
                value: "Space-Wars Picade · Player 1\nMicrosoft X-Box 360 pad · Player 2".into(),
            },
        ])));
        ui.set_p1_name("Player 1".into());
        ui.set_p1_status("Ship Health: 80%".into());
        ui.set_p1_status_fraction(0.8);
        ui.set_p2_name("Rule Bot".into());
        ui.set_p2_status("Pod Rebuild: 30%".into());
        ui.set_p2_status_fraction(0.3);
        ui.set_spacewars_message_text("Player 1 wins!".into());
        ui.set_controller_disconnected_text(
            "P1 controller disconnected — slot reserved. Tap to dismiss or use System → Controllers."
                .into(),
        );
        ui.set_launcher_busy_title("Opening Clock".into());
        ui.set_launcher_busy_detail("Preparing scenario".into());
        ui.show().unwrap();
    }
    let windows = windows.borrow();
    let cases: &[MenuCase] = &[
        ("gameplay", |_| {}),
        ("overlay-enabled", |ui| {
            ui.set_performance_overlay_enabled(true);
            ui.set_performance_overlay_text("FPS 60 | UPS 60".into());
            ui.set_performance_overlay_details(
                "CPU 74% | Prep 6.2ms\nDraw CPU 5.1ms\nraster -> CPU software".into(),
            );
        }),
        ("overlay-gpu", |ui| {
            ui.set_performance_overlay_enabled(true);
            ui.set_performance_overlay_text("FPS 60 | UPS 60".into());
            ui.set_performance_overlay_details(
                "CPU 124% | Prep 6.2ms\nDraw CPU 1.2ms | GPU n/a\nraster -> GPU (V3D)".into(),
            );
        }),
        ("overlay-native", |ui| {
            ui.set_performance_overlay_enabled(true);
            ui.set_performance_overlay_text("FPS 60 | UPS 60".into());
            ui.set_performance_overlay_details(
                "CPU 124% | Prep --\nDraw CPU -- | GPU n/a\nvideo -> desktop".into(),
            );
        }),
        ("overlay-paused", |ui| {
            ui.set_performance_overlay_enabled(true);
            ui.set_performance_overlay_text("Paused".into());
            ui.set_ingame_menu_visible(true);
        }),
        ("overlay-disabled", |ui| {
            ui.set_performance_overlay_text("FPS 60 | UPS 60".into());
        }),
        ("launcher", |ui| ui.set_launcher_visible(true)),
        ("launcher-show-all", |ui| {
            ui.set_launcher_visible(true);
            ui.set_launcher_show_all(true);
            ui.set_launcher_focus_index(9);
            ui.set_launcher_scenario("planetary-tank-comparison-angular".into());
            crate::apply_scenario_metadata(ui, "planetary-tank-comparison-angular");
        }),
        ("launcher-filter-save-error", |ui| {
            ui.set_launcher_visible(true);
            ui.set_launcher_show_all(true);
            ui.set_launcher_focus_index(9);
            ui.set_settings_save_error("Storage is not writable".into());
        }),
        ("launcher-filter-save-recovered", |ui| {
            ui.set_launcher_visible(true);
            ui.set_launcher_show_all(true);
            ui.set_launcher_focus_index(9);
        }),
        ("training-setup", |ui| {
            ui.set_launcher_visible(true);
            ui.set_training_visible(true);
            ui.set_training_setup(true);
            crate::training_controls::publish_setup(ui);
        }),
        ("training-progress", |ui| {
            ui.set_launcher_visible(true);
            ui.set_training_visible(true);
            ui.set_training_setup(false);
            ui.set_duck_job(true);
            ui.set_training_status("Paused · checkpoint saved".into());
            ui.set_training_can_resume(true);
            ui.set_training_progress(0.5);
            ui.set_training_points(slint::ModelRc::new(slint::VecModel::from(vec![
                crate::TrainingPoint {
                    best: 0.5,
                    median: 0.0,
                },
                crate::TrainingPoint {
                    best: 1.0,
                    median: 0.25,
                },
            ])));
        }),
        ("launcher-after-training", |ui| {
            ui.set_launcher_visible(true)
        }),
        ("launcher-confirmed", |ui| {
            ui.set_launcher_visible(true);
            ui.set_launcher_focus_index(1);
        }),
        ("launcher-countdown", |ui| {
            ui.set_launcher_visible(true);
            ui.set_autostart_caption("Spacewars bots starts in 30 seconds".into());
        }),
        ("launcher-spacewars", |ui| {
            ui.set_launcher_scenario("spacewars".into());
            ui.set_launcher_scenario_title("Space-Wars".into());
            ui.set_launcher_seed_text(u64::MAX.to_string().into());
            ui.set_launcher_p2_controller("rule bot".into());
            ui.set_launcher_visible(true);
        }),
        ("launcher-long-title", |ui| {
            ui.set_launcher_scenario("spacewars-terrain-travel-duel".into());
            ui.set_launcher_scenario_title("Space-Wars Terrain Travel Duel".into());
            ui.set_launcher_visible(true);
        }),
        ("launcher-settings", |ui| {
            ui.set_clock_menu_page("top".into());
            ui.set_launcher_visible(true);
            ui.set_launcher_settings_visible(true);
        }),
        // The launcher's longest Clock page, which scrolls.
        ("launcher-clock-events", |ui| {
            ui.set_clock_menu_page("events".into());
            ui.set_launcher_visible(true);
            ui.set_launcher_settings_visible(true);
        }),
        ("launcher-match-settings", |ui| {
            ui.set_launcher_visible(true);
            ui.set_launcher_scenario("spacewars".into());
            ui.set_launcher_settings_visible(true);
        }),
        ("launcher-controls", |ui| {
            ui.set_launcher_visible(true);
            ui.set_launcher_controls_visible(true);
        }),
        ("touch-test", |ui| {
            ui.set_launcher_visible(true);
            ui.set_launcher_controls_visible(true);
            ui.set_touch_test_visible(true);
        }),
        ("launcher-sound", |ui| {
            ui.set_launcher_visible(true);
            ui.set_sound_visible(true);
        }),
        ("launcher-autostart", |ui| {
            ui.set_launcher_visible(true);
            ui.set_sound_visible(true);
            ui.set_autostart_settings_visible(true);
            ui.set_autostart_choice("Spacewars bots".into());
            ui.set_autostart_start_available(true);
        }),
        ("launcher-sound-autostart", |ui| {
            ui.set_launcher_visible(true);
            ui.set_sound_visible(true);
            ui.set_sound_focus_index(4);
        }),
        ("launcher-autostart-save-error", |ui| {
            ui.set_launcher_visible(true);
            ui.set_sound_visible(true);
            ui.set_autostart_settings_visible(true);
            ui.set_settings_save_error("Storage is not writable".into());
        }),
        ("launcher-info", |ui| {
            ui.set_launcher_visible(true);
            ui.set_sound_visible(true);
            ui.set_device_info_visible(true);
        }),
        ("launcher-timezone", |ui| {
            ui.set_launcher_visible(true);
            ui.set_sound_visible(true);
            ui.set_timezone_visible(true);
            ui.set_timezone_region("US & Canada".into());
            ui.set_timezone_subtitle("Current: Pacific (Los Angeles) · 6:42 PM PST".into());
            ui.set_timezone_preview_title("Eastern (New York) · America/New_York".into());
            ui.set_timezone_preview_time("9:42 PM EST · Wed Dec 30".into());
            ui.set_timezone_status("Tap or press A on a time zone to save immediately".into());
            ui.set_timezone_focus_index(2);
            ui.set_timezone_rows(slint::ModelRc::new(slint::VecModel::from(vec![
                TimezoneRow {
                    id: "timezone.zone.America/Los_Angeles".into(),
                    zone: "America/Los_Angeles".into(),
                    label: "Pacific (Los Angeles)".into(),
                    offset: "PST · UTC-8".into(),
                    active: true,
                },
                TimezoneRow {
                    id: "timezone.zone.America/New_York".into(),
                    zone: "America/New_York".into(),
                    label: "Eastern (New York)".into(),
                    offset: "EST · UTC-5".into(),
                    active: false,
                },
                TimezoneRow {
                    id: "timezone.zone.America/Phoenix".into(),
                    zone: "America/Phoenix".into(),
                    label: "Arizona (Phoenix, no DST)".into(),
                    offset: "MST · UTC-7".into(),
                    active: false,
                },
            ])));
        }),
        ("launcher-sound-save-error", |ui| {
            ui.set_launcher_visible(true);
            ui.set_sound_visible(true);
            ui.set_settings_save_error("Storage is not writable".into());
            ui.set_sound_focus_index(6);
        }),
        ("busy", |ui| {
            ui.set_launcher_visible(true);
            ui.set_launcher_busy(true);
        }),
        ("pause", |ui| ui.set_ingame_menu_visible(true)),
        ("pause-controls", |ui| {
            ui.set_ingame_menu_visible(true);
            ui.set_ingame_controls_visible(true);
        }),
        ("pause-clock", |ui| {
            ui.set_clock_menu_page("top".into());
            ui.set_ingame_menu_visible(true);
            ui.set_ingame_clock_visible(true);
        }),
        // The longest Clock page, which scrolls, with its headings and Play.
        ("pause-clock-events", |ui| {
            ui.set_clock_menu_page("events".into());
            ui.set_ingame_menu_visible(true);
            ui.set_ingame_clock_visible(true);
        }),
        ("pause-sound", |ui| {
            ui.set_ingame_menu_visible(true);
            ui.set_sound_visible(true);
        }),
        ("pause-info", |ui| {
            ui.set_ingame_menu_visible(true);
            ui.set_sound_visible(true);
            ui.set_device_info_visible(true);
        }),
        ("pause-autostart", |ui| {
            ui.set_ingame_menu_visible(true);
            ui.set_sound_visible(true);
            ui.set_autostart_settings_visible(true);
        }),
        ("pause-timezone", |ui| {
            ui.set_ingame_menu_visible(true);
            ui.set_sound_visible(true);
            ui.set_timezone_visible(true);
            ui.set_timezone_region("US & Canada".into());
            ui.set_timezone_subtitle("Current: Pacific (Los Angeles) · 6:42 PM PST".into());
            ui.set_timezone_preview_title("Pacific (Los Angeles) · America/Los_Angeles".into());
            ui.set_timezone_preview_time("6:42 PM PST · Wed Dec 30".into());
            ui.set_timezone_status("Saved · Pacific (Los Angeles)".into());
            ui.set_timezone_focus_index(1);
            ui.set_timezone_rows(slint::ModelRc::new(slint::VecModel::from(vec![
                TimezoneRow {
                    id: "timezone.zone.America/Los_Angeles".into(),
                    zone: "America/Los_Angeles".into(),
                    label: "Pacific (Los Angeles)".into(),
                    offset: "PST · UTC-8".into(),
                    active: true,
                },
            ])));
        }),
        ("disconnected", |ui| {
            ui.set_controller_disconnected_visible(true)
        }),
        ("error", |ui| {
            ui.set_scenario_error_text("Test error".into())
        }),
        ("spacewars-hud", |ui| {
            ui.set_launcher_scenario("spacewars".into());
            ui.set_spacewars_ui_visible(true);
        }),
        ("game-over", |ui| {
            ui.set_launcher_scenario("spacewars".into());
            ui.set_spacewars_ui_visible(true);
            ui.set_game_over_visible(true);
        }),
        ("falling", |ui| ui.set_launcher_scenario("falling".into())),
        ("gameplay-restored", |_| {}),
    ];
    // Keep both trees alive across transitions and a resize. The first buffer
    // preserves old pixels; the reference repaints the entire window every time.
    for (width, height) in [(800, 480), (1024, 768), (480, 800)] {
        for window in windows.iter() {
            window.set_size(PhysicalSize::new(width, height));
        }
        let mut pixels = [
            SharedPixelBuffer::<Rgb8Pixel>::new(width, height),
            SharedPixelBuffer::<Rgb8Pixel>::new(width, height),
        ];
        for (name, configure) in cases {
            for ui in &uis {
                reset_panels(ui);
                configure(ui);
            }
            slint::platform::update_timers_and_animations();
            for index in 0..2 {
                assert!(
                    windows[index].draw_if_needed(|renderer| {
                        renderer.render(pixels[index].make_mut_slice(), width as usize);
                    }),
                    "{name}: changing panels must invalidate the window"
                );
            }
            assert!(
                pixels[0].as_bytes() == pixels[1].as_bytes(),
                "{name} at {width}×{height}: partial repaint left different pixels"
            );
            for ui in &uis {
                assert_eq!(crate::clock_menu::settings(ui), Some(clock));
                assert_eq!(ui.get_launcher_settings_focus_index(), 2);
                assert_eq!(ui.get_ingame_clock_focus_index(), 2);
                assert_eq!(ui.get_sound_volume_percent(), 5);
            }
            // Optional, local before/after visual comparison. No golden hashes
            // in CI: system fonts can differ between machines.
            if let Some(directory) = std::env::var_os("SPACEWARS_MENU_TEST_ARTIFACTS") {
                let directory = std::path::PathBuf::from(directory);
                std::fs::create_dir_all(&directory).unwrap();
                let file =
                    std::fs::File::create(directory.join(format!("{width}-{height}-{name}.png")))
                        .unwrap();
                let mut encoder = png::Encoder::new(file, width, height);
                encoder.set_color(png::ColorType::Rgb);
                encoder.set_depth(png::BitDepth::Eight);
                encoder
                    .write_header()
                    .unwrap()
                    .write_image_data(pixels[0].as_bytes())
                    .unwrap();
            }
        }
    }
}

#[test]
fn stations_request_keyboard_and_touch_on_cabinet_and_clock_layouts() {
    use slint::platform::{Key, PointerEventButton, WindowEvent};
    let windows = Rc::new(RefCell::new(Vec::new()));
    slint::platform::set_platform(Box::new(TestPlatform(windows.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    crate::install_ui_navigation(&ui);
    crate::install_keyboard_navigation(&ui, crate::input::new_shared_input().0);
    let pressed = Rc::new(RefCell::new(String::new()));
    let result = pressed.clone();
    ui.on_stations_command(move |id| *result.borrow_mut() = id.to_string());
    ui.show().unwrap();
    ui.set_launcher_visible(true);
    ui.set_sound_visible(true);
    ui.set_stations_visible(true);
    for (width, height) in [(800, 480), (1024, 768), (480, 800)] {
        windows.borrow()[0].set_size(PhysicalSize::new(width, height));
        crate::station_controls::publish(
            &ui,
            &crate::stations::View {
                name: "Arcade".into(),
                request: Some((7, "Clock".into())),
                ..Default::default()
            },
        );
        ui.set_stations_focus_index(0);
        for key in [Key::DownArrow, Key::Return] {
            ui.window()
                .dispatch_event(WindowEvent::KeyPressed { text: key.into() });
            ui.window()
                .dispatch_event(WindowEvent::KeyReleased { text: key.into() });
        }
        assert_eq!(pressed.borrow().as_str(), "stations.accept.7");
        slint::platform::update_timers_and_animations();
        let mut pixels = SharedPixelBuffer::<Rgb8Pixel>::new(width, height);
        windows.borrow()[0].request_redraw();
        windows.borrow()[0].draw_if_needed(|renderer| {
            renderer.render(pixels.make_mut_slice(), width as usize);
        });
        if let Some(dir) = std::env::var_os("SPACEWARS_STATION_ARTIFACTS") {
            crate::thruster_visual_tests::write_png(
                &std::path::PathBuf::from(dir).join(format!("request-{width}x{height}.png")),
                &pixels,
            );
        }
        let compact = width.min(height) <= 540;
        let page_h = if compact {
            height as f32 - 16.
        } else {
            (height as f32 - 24.).min(680.)
        };
        let top = (height as f32 - page_h) / 2.;
        let row_h = if compact { 58. } else { 52. };
        let position = slint::LogicalPosition::new(width as f32 / 2., top + 158. + row_h / 2.);
        ui.window().dispatch_event(WindowEvent::PointerPressed {
            position,
            button: PointerEventButton::Left,
        });
        ui.window().dispatch_event(WindowEvent::PointerReleased {
            position,
            button: PointerEventButton::Left,
        });
        assert_eq!(pressed.borrow().as_str(), "stations.decline.7");
    }
}

#[test]
fn four_seat_spacewars_settings_and_scoreboard_render_and_click_on_all_layouts() {
    use crate::scoreboard::{RoundResult, Scoreboard, SeatRoundResult};
    use engine_common::RenderColor;
    use scenario_spacewars::{PlayerId, SideId, surface_sortie::match_rules::MatchOutcome};
    use slint::Model;
    use slint::platform::{PointerEventButton, WindowEvent};
    use std::cell::Cell;
    use std::time::Duration;

    let windows = Rc::new(RefCell::new(Vec::new()));
    slint::platform::set_platform(Box::new(TestPlatform(windows.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    crate::install_ui_navigation(&ui);
    crate::install_keyboard_navigation(&ui, crate::input::new_shared_input().0);
    ui.show().unwrap();

    let clicked = Rc::new(Cell::new(None));
    let next = clicked.clone();
    ui.on_ingame_restart(move || next.set(Some(0)));
    let next = clicked.clone();
    ui.on_ingame_new_match(move || next.set(Some(1)));
    let next = clicked.clone();
    ui.on_ingame_return_launcher(move || next.set(Some(2)));
    let started = Rc::new(Cell::new(false));
    let next_start = started.clone();
    ui.on_launcher_start_game(move || next_start.set(true));

    let output = std::env::var_os("SPACEWARS_FOUR_SEAT_ARTIFACTS").map(std::path::PathBuf::from);
    if let Some(path) = &output {
        std::fs::create_dir_all(path).unwrap();
    }

    let click_at = |x: f32, y: f32| {
        for event in [
            WindowEvent::PointerPressed {
                position: slint::LogicalPosition::new(x, y),
                button: PointerEventButton::Left,
            },
            WindowEvent::PointerReleased {
                position: slint::LogicalPosition::new(x, y),
                button: PointerEventButton::Left,
            },
        ] {
            ui.window().dispatch_event(event);
        }
    };

    for (width, height) in [(800, 480), (1024, 768), (480, 800)] {
        windows.borrow()[0].set_size(PhysicalSize::new(width, height));

        // 1. Spacewars Settings across 2, 3, and 4 seats (scrollable body + fixed bottom bar).
        for (tag, seats, mode, focus) in [
            ("settings-1v1", 2, "1v1", 0),
            ("settings-3p-ffa", 3, "3P FFA", 6),
            ("settings-2v2-top", 4, "2v2 Teams", 0),
            ("settings-2v2-wind", 4, "2v2 Teams", 16),
            ("settings-2v2-storms", 4, "2v2 Teams", 17),
            ("settings-2v2-start", 4, "2v2 Teams", 18),
            ("settings-2v2-plants", 4, "2v2 Teams", 19),
            ("settings-2v2-wildlife", 4, "2v2 Teams", 20),
            ("settings-2v2-bottom", 4, "2v2 Teams", 21),
        ] {
            reset_panels(&ui);
            ui.set_launcher_visible(true);
            ui.set_launcher_settings_visible(true);
            ui.set_launcher_scenario("spacewars".into());
            ui.set_launcher_seed_text("42".into());
            ui.set_launcher_match_seat_count(seats);
            ui.set_launcher_match_mode(mode.into());
            ui.set_launcher_p1_controller("human".into());
            ui.set_launcher_p2_controller("human".into());
            ui.set_launcher_p3_controller("value v13".into());
            ui.set_launcher_p4_controller("recovery v1".into());
            ui.set_launcher_p1_side("Side 1".into());
            ui.set_launcher_p2_side(if seats == 4 { "Side 1" } else { "Side 2" }.into());
            ui.set_launcher_p3_side(if seats == 4 { "Side 2" } else { "Side 3" }.into());
            ui.set_launcher_p4_side("Side 2".into());
            ui.set_launcher_settings_focus_index(focus);
            slint::platform::update_timers_and_animations();

            let mut pixels = SharedPixelBuffer::<Rgb8Pixel>::new(width, height);
            windows.borrow()[0].request_redraw();
            windows.borrow()[0].draw_if_needed(|renderer| {
                renderer.render(pixels.make_mut_slice(), width as usize);
            });
            if let Some(path) = &output {
                crate::thruster_visual_tests::write_png(
                    &path.join(format!("{tag}-{width}x{height}.png")),
                    &pixels,
                );
            }

            let compact = width.min(height) <= 540;
            let page_w = if compact {
                width as f32 - 16.0
            } else {
                (width as f32 - 32.0).min(760.0)
            };
            let page_h = if compact {
                height as f32 - 16.0
            } else {
                (height as f32 - 24.0).min(if width < 600 { 680.0 } else { 440.0 })
            };
            let bar_y = (height as f32 + page_h) / 2.0 - 38.0;

            if tag == "settings-2v2-bottom" {
                let next_x = (width as f32 + page_w) / 2.0 - 62.0;
                for label in ["Mild", "Humid", "Arid", "Frost", "Varied"] {
                    click_at(next_x, bar_y - 56.0);
                    assert_eq!(
                        ui.get_launcher_match_climate().as_str(),
                        label,
                        "{width}x{height}"
                    );
                }
            }
            if tag == "settings-2v2-plants" {
                // The last row must scroll into view above the fixed buttons.
                let next_x = (width as f32 + page_w) / 2.0 - 62.0;
                assert!(ui.get_launcher_match_plants());
                click_at(next_x, bar_y - 56.0);
                assert!(!ui.get_launcher_match_plants(), "{width}x{height}");
                ui.window().dispatch_event(WindowEvent::KeyPressed {
                    text: slint::platform::Key::LeftArrow.into(),
                });
                ui.window().dispatch_event(WindowEvent::KeyReleased {
                    text: slint::platform::Key::LeftArrow.into(),
                });
                assert!(ui.get_launcher_match_plants());
            }
            if tag == "settings-2v2-wind" {
                let next_x = (width as f32 + page_w) / 2.0 - 62.0;
                assert!(ui.get_launcher_match_wind());
                click_at(next_x, bar_y - 56.0);
                assert!(!ui.get_launcher_match_wind(), "{width}x{height}");
                click_at(next_x, bar_y - 56.0);
                assert!(ui.get_launcher_match_wind());
            }
            if tag == "settings-2v2-storms" {
                let next_x = (width as f32 + page_w) / 2.0 - 62.0;
                assert!(ui.get_launcher_match_storms());
                click_at(next_x, bar_y - 56.0);
                assert!(!ui.get_launcher_match_storms(), "{width}x{height}");
                click_at(next_x, bar_y - 56.0);
                assert!(ui.get_launcher_match_storms());
            }
            if tag == "settings-2v2-wildlife" {
                let next_x = (width as f32 + page_w) / 2.0 - 62.0;
                assert!(ui.get_launcher_match_wildlife());
                click_at(next_x, bar_y - 56.0);
                assert!(!ui.get_launcher_match_wildlife(), "{width}x{height}");
                click_at(next_x, bar_y - 56.0);
                assert!(ui.get_launcher_match_wildlife());
            }
            if tag == "settings-2v2-start" {
                let next_x = (width as f32 + page_w) / 2.0 - 62.0;
                assert_eq!(ui.get_launcher_match_start().as_str(), "Ships");
                click_at(next_x, bar_y - 56.0);
                assert_eq!(
                    ui.get_launcher_match_start().as_str(),
                    "Planetary",
                    "{width}x{height}"
                );
                click_at(next_x, bar_y - 56.0);
                assert_eq!(ui.get_launcher_match_start().as_str(), "Ships");
            }

            started.set(false);
            let play_x = (width as f32 + page_w) / 2.0 - 114.0;
            click_at(play_x, bar_y);
            assert!(started.get(), "{tag} {width}x{height} Play World click");

            let back_x = (width as f32 - page_w) / 2.0 + 99.0;
            click_at(back_x, bar_y);
            assert!(
                !ui.get_launcher_settings_visible(),
                "{tag} {width}x{height} Back click"
            );
        }

        // 2. Game-over scoreboard for 2v2 Teams (side rows) and 4P FFA (compact 4 rows).
        let team_result = RoundResult {
            outcome: MatchOutcome::SideWinner(SideId::SIDE_1),
            elapsed: Duration::from_secs(184),
            planets: [3, 1],
            controllers: ["Human".into(), "Value bot v13".into()],
            seats: vec![
                SeatRoundResult {
                    seat: 0,
                    side: SideId::SIDE_1,
                    controller: "Human".into(),
                    planets: 2,
                    alive: true,
                    color: RenderColor::rgb(0.96, 0.27, 0.27),
                },
                SeatRoundResult {
                    seat: 1,
                    side: SideId::SIDE_1,
                    controller: "Value bot v13".into(),
                    planets: 1,
                    alive: false,
                    color: RenderColor::rgb(1.0, 0.74, 0.22),
                },
                SeatRoundResult {
                    seat: 2,
                    side: SideId::SIDE_2,
                    controller: "Value bot v13".into(),
                    planets: 1,
                    alive: false,
                    color: RenderColor::rgb(0.22, 0.88, 0.44),
                },
                SeatRoundResult {
                    seat: 3,
                    side: SideId::SIDE_2,
                    controller: "Recovery bot v1".into(),
                    planets: 0,
                    alive: false,
                    color: RenderColor::rgb(0.25, 0.72, 1.0),
                },
            ],
        };
        let ffa_result = RoundResult {
            outcome: MatchOutcome::Winner(PlayerId::PLAYER_3),
            elapsed: Duration::from_secs(210),
            planets: [1, 1],
            controllers: ["Human".into(), "Human".into()],
            seats: vec![
                SeatRoundResult {
                    seat: 0,
                    side: SideId::SIDE_1,
                    controller: "Human".into(),
                    planets: 1,
                    alive: false,
                    color: RenderColor::rgb(0.95, 0.25, 0.25),
                },
                SeatRoundResult {
                    seat: 1,
                    side: SideId::SIDE_2,
                    controller: "Human".into(),
                    planets: 1,
                    alive: false,
                    color: RenderColor::rgb(0.25, 0.90, 0.35),
                },
                SeatRoundResult {
                    seat: 2,
                    side: SideId::SIDE_3,
                    controller: "Value bot v13".into(),
                    planets: 2,
                    alive: true,
                    color: RenderColor::rgb(0.28, 0.68, 1.0),
                },
                SeatRoundResult {
                    seat: 3,
                    side: SideId::SIDE_4,
                    controller: "Recovery bot v1".into(),
                    planets: 0,
                    alive: false,
                    color: RenderColor::rgb(1.0, 0.78, 0.22),
                },
            ],
        };

        for (tag, result, message, expected_rows, compact) in [
            (
                "scoreboard-2v2",
                &team_result,
                "Side 1 wins / last team standing",
                2usize,
                false,
            ),
            (
                "scoreboard-4p-ffa",
                &ffa_result,
                "Player 3 wins / last pilot standing",
                4usize,
                true,
            ),
        ] {
            reset_panels(&ui);
            ui.set_launcher_scenario("spacewars".into());
            ui.set_launcher_seed_text("42".into());
            ui.set_game_over_visible(true);
            let mut scores = Scoreboard::default();
            scores.record(1, result);
            scores.publish(&ui, result);
            ui.set_spacewars_message_text(message.into());
            assert_eq!(ui.get_scoreboard_rows().row_count(), expected_rows);
            slint::platform::update_timers_and_animations();

            let mut pixels = SharedPixelBuffer::<Rgb8Pixel>::new(width, height);
            windows.borrow()[0].request_redraw();
            windows.borrow()[0].draw_if_needed(|renderer| {
                renderer.render(pixels.make_mut_slice(), width as usize);
            });
            if let Some(path) = &output {
                crate::thruster_visual_tests::write_png(
                    &path.join(format!("{tag}-{width}x{height}.png")),
                    &pixels,
                );
            }

            let panel_width = (width as f32 - 32.0).min(640.0);
            let button_y = if compact {
                height as f32 / 2.0 - 228.0 + 392.0
            } else {
                height as f32 / 2.0 - 212.0 + 364.0
            };
            for button in 0..3 {
                clicked.set(None);
                let x = (width as f32 - panel_width) / 2.0
                    + 24.0
                    + button as f32 * (panel_width - 38.0) / 3.0
                    + (panel_width - 68.0) / 6.0;
                click_at(x, button_y);
                assert_eq!(
                    clicked.get(),
                    Some(button),
                    "{tag} {width}x{height} button {button}"
                );
            }
        }
    }
}

#[test]
fn multiplayer_lobby_and_launcher_fit_cabinet_and_clock_layouts() {
    use slint::platform::{Key, WindowEvent};
    let windows = Rc::new(RefCell::new(Vec::new()));
    slint::platform::set_platform(Box::new(TestPlatform(windows.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    crate::install_ui_navigation(&ui);
    crate::install_keyboard_navigation(&ui, crate::input::new_shared_input().0);
    let opened_lobby = Rc::new(RefCell::new(false));
    let opened_flag = opened_lobby.clone();
    ui.on_stations_open_from_launcher(move || *opened_flag.borrow_mut() = true);
    let adjusted = Rc::new(RefCell::new(Vec::new()));
    let adj_sink = adjusted.clone();
    ui.on_stations_adjust(move |id, delta| adj_sink.borrow_mut().push((id.to_string(), delta)));
    ui.show().unwrap();
    ui.set_launcher_visible(true);
    ui.set_launcher_scenario("spacewars".into());
    ui.set_launcher_scenario_title("Space-Wars".into());
    ui.set_launcher_p1_controller("human".into());
    ui.set_launcher_p2_controller("human".into());

    let host_view = crate::stations::View {
        name: "sw-picade-3".into(),
        members: vec!["sw-picade-3".into(), "sw-picade".into()],
        is_host: true,
        connected_peers: vec![(
            "sw-picade".into(),
            std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
        )],
        ..Default::default()
    };
    let guest_view = crate::stations::View {
        name: "sw-picade".into(),
        members: vec!["sw-picade-3".into(), "sw-picade".into()],
        is_host: false,
        lobby: Some(crate::stations::LobbySelection {
            mode: "spacewars".into(),
            summary: "P1 sw-picade-3 · P2 sw-picade".into(),
        }),
        ..Default::default()
    };

    for (width, height) in [(800, 480), (1024, 768), (480, 800)] {
        windows.borrow()[0].set_size(PhysicalSize::new(width, height));

        // 1. Launcher main screen with Options | Controls | Multiplayer | System.
        ui.set_stations_visible(false);
        ui.set_sound_visible(false);
        crate::station_controls::publish(&ui, &host_view);
        ui.set_launcher_focus_index(10);
        *opened_lobby.borrow_mut() = false;
        ui.window().dispatch_event(WindowEvent::KeyPressed {
            text: Key::Return.into(),
        });
        ui.window().dispatch_event(WindowEvent::KeyReleased {
            text: Key::Return.into(),
        });
        assert!(
            *opened_lobby.borrow(),
            "confirm on focus 10 opens Multiplayer"
        );
        slint::platform::update_timers_and_animations();
        let mut pixels = SharedPixelBuffer::<Rgb8Pixel>::new(width, height);
        windows.borrow()[0].request_redraw();
        windows.borrow()[0].draw_if_needed(|renderer| {
            renderer.render(pixels.make_mut_slice(), width as usize);
        });
        if let Some(dir) = std::env::var_os("SPACEWARS_STATION_ARTIFACTS") {
            std::fs::create_dir_all(&dir).unwrap();
            crate::thruster_visual_tests::write_png(
                &std::path::PathBuf::from(&dir).join(format!("launcher-{width}x{height}.png")),
                &pixels,
            );
        }

        // 2. Host Multiplayer Lobby (opened directly without sound_visible!).
        ui.set_stations_visible(true);
        crate::station_controls::publish(&ui, &host_view);
        ui.set_stations_focus_index(0);
        adjusted.borrow_mut().clear();
        ui.window().dispatch_event(WindowEvent::KeyPressed {
            text: Key::RightArrow.into(),
        });
        ui.window().dispatch_event(WindowEvent::KeyReleased {
            text: Key::RightArrow.into(),
        });
        assert_eq!(
            adjusted.borrow().as_slice(),
            &[("stations.lobby.mode".to_owned(), 1)]
        );
        slint::platform::update_timers_and_animations();
        windows.borrow()[0].request_redraw();
        windows.borrow()[0].draw_if_needed(|renderer| {
            renderer.render(pixels.make_mut_slice(), width as usize);
        });
        if let Some(dir) = std::env::var_os("SPACEWARS_STATION_ARTIFACTS") {
            crate::thruster_visual_tests::write_png(
                &std::path::PathBuf::from(&dir).join(format!("lobby-host-{width}x{height}.png")),
                &pixels,
            );
        }

        // 3. Guest Multiplayer Lobby (live host mirror).
        crate::station_controls::publish(&ui, &guest_view);
        slint::platform::update_timers_and_animations();
        windows.borrow()[0].request_redraw();
        windows.borrow()[0].draw_if_needed(|renderer| {
            renderer.render(pixels.make_mut_slice(), width as usize);
        });
        if let Some(dir) = std::env::var_os("SPACEWARS_STATION_ARTIFACTS") {
            crate::thruster_visual_tests::write_png(
                &std::path::PathBuf::from(&dir).join(format!("lobby-guest-{width}x{height}.png")),
                &pixels,
            );
        }

        // 4. Guest Chess Invite Lobby (seat picker + Join Chess + Decline Chess).
        let chess_invite_view = crate::stations::View {
            name: "sw-picade".into(),
            members: vec!["sw-picade-3".into(), "sw-picade".into()],
            is_host: false,
            chess: crate::stations::chess::View {
                request: 4,
                invitation: Some((
                    "sw-picade-3".into(),
                    crate::stations::chess::Offer {
                        game: 99,
                        seed: 100,
                        side: engine_chess_save::station::Side::White,
                        player: engine_chess_save::station::Seat::Human,
                        time: engine_chess_save::station::Preset::FivePlusThree,
                    },
                    crate::stations::chess::Invitation::Received,
                )),
                ..Default::default()
            },
            ..Default::default()
        };
        crate::station_controls::publish(&ui, &chess_invite_view);
        slint::platform::update_timers_and_animations();
        windows.borrow()[0].request_redraw();
        windows.borrow()[0].draw_if_needed(|renderer| {
            renderer.render(pixels.make_mut_slice(), width as usize);
        });
        if let Some(dir) = std::env::var_os("SPACEWARS_STATION_ARTIFACTS") {
            crate::thruster_visual_tests::write_png(
                &std::path::PathBuf::from(&dir)
                    .join(format!("lobby-chess-invite-{width}x{height}.png")),
                &pixels,
            );
        }

        // 5. Host 3-station 2v2 Teams Spacewars Lobby (Format + Teams + P1..P4).
        let three_station_host = crate::stations::View {
            name: "sw-picade-3".into(),
            members: vec![
                "sw-picade-3".into(),
                "sw-picade".into(),
                "sw-picade-2".into(),
            ],
            is_host: true,
            connected_peers: vec![
                (
                    "sw-picade".into(),
                    std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
                ),
                (
                    "sw-picade-2".into(),
                    std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
                ),
            ],
            ..Default::default()
        };
        crate::station_controls::publish_spacewars_lobby(
            &ui,
            &three_station_host,
            engine_common::SpacewarsMatchMode::TwoVsTwo,
            0,
        );
        slint::platform::update_timers_and_animations();
        windows.borrow()[0].request_redraw();
        windows.borrow()[0].draw_if_needed(|renderer| {
            renderer.render(pixels.make_mut_slice(), width as usize);
        });
        if let Some(dir) = std::env::var_os("SPACEWARS_STATION_ARTIFACTS") {
            crate::thruster_visual_tests::write_png(
                &std::path::PathBuf::from(&dir)
                    .join(format!("lobby-host-2v2-{width}x{height}.png")),
                &pixels,
            );
        }
    }
}

#[test]
fn nes_settings_rows_and_buttons_do_not_overlap_on_desktop_and_cabinet_layouts() {
    use slint::platform::{PointerEventButton, WindowEvent};
    use std::cell::Cell;

    let windows = Rc::new(RefCell::new(Vec::new()));
    slint::platform::set_platform(Box::new(TestPlatform(windows.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    crate::install_ui_navigation(&ui);
    crate::install_keyboard_navigation(&ui, crate::input::new_shared_input().0);
    ui.show().unwrap();

    let started = Rc::new(Cell::new(false));
    let next_start = started.clone();
    ui.on_launcher_start_game(move || next_start.set(true));

    let click_at = |x: f32, y: f32| {
        for event in [
            WindowEvent::PointerPressed {
                position: slint::LogicalPosition::new(x, y),
                button: PointerEventButton::Left,
            },
            WindowEvent::PointerReleased {
                position: slint::LogicalPosition::new(x, y),
                button: PointerEventButton::Left,
            },
        ] {
            ui.window().dispatch_event(event);
        }
    };

    for (width, height) in [(1280u32, 720u32), (800u32, 480u32)] {
        windows.borrow()[0].set_size(PhysicalSize::new(width, height));
        reset_panels(&ui);
        ui.set_launcher_visible(true);
        ui.set_launcher_settings_visible(true);
        ui.set_launcher_scenario("nes".into());
        ui.set_launcher_nes_rom_name("Super Mario Bros.".into());
        ui.set_launcher_nes_rom_supported(true);
        ui.set_launcher_nes_smb_player("Human".into());
        ui.set_launcher_nes_ai_overlay(true);
        ui.set_launcher_settings_focus_index(0);
        slint::platform::update_timers_and_animations();

        // Launcher card geometry matches `ui/main.slint` (`width: min(w-32, 760)`,
        // `height: min(h-24, 440)`, settings body at `(x: 24, y: 72)`).
        let page_w = (width as f32 - 32.0).min(760.0);
        let page_h = (height as f32 - 24.0).min(440.0);
        let card_x = (width as f32 - page_w) / 2.0;
        let card_y = (height as f32 - page_h) / 2.0;
        let body_y = card_y + 72.0;
        let row_next_x = card_x + page_w - 24.0 - 24.0;

        // Render once so layout & hit testing settle cleanly.
        let mut shot = SharedPixelBuffer::<Rgb8Pixel>::new(width, height);
        windows.borrow()[0].request_redraw();
        windows.borrow()[0].draw_if_needed(|renderer| {
            renderer.render(shot.make_mut_slice(), width as usize);
        });

        // Row 2: SMB1 Player (y=104..152) cycles Human -> Cadence without launching.
        started.set(false);
        click_at(row_next_x, body_y + 104.0 + 24.0);
        assert!(
            !started.get(),
            "{width}x{height}: clicking SMB1 Player must not trigger Start Game"
        );
        assert_eq!(ui.get_launcher_nes_smb_player().as_str(), "Cadence");
        assert_eq!(ui.get_launcher_settings_focus_index(), 2);

        // Row 3: AI Overlay (y=156..204) toggles On -> Off without launching.
        started.set(false);
        click_at(row_next_x, body_y + 156.0 + 24.0);
        assert!(
            !started.get(),
            "{width}x{height}: clicking AI Overlay must not trigger Start Game"
        );
        assert!(
            !ui.get_launcher_nes_ai_overlay(),
            "{width}x{height}: clicking AI Overlay right arrow must toggle overlay off"
        );
        assert_eq!(ui.get_launcher_settings_focus_index(), 3);

        // Bottom bar: Start Game and Back sit cleanly below status text.
        let bar_y = card_y + page_h - 16.0 - 22.0;
        started.set(false);
        click_at(card_x + page_w - 24.0 - 90.0, bar_y);
        assert!(started.get(), "{width}x{height}: Start Game button click");

        // Confirm at index 4 activates Back (closing settings cleanly).
        ui.set_launcher_settings_focus_index(4);
        ui.invoke_ui_action(4);
        assert!(
            !ui.get_launcher_settings_visible(),
            "{width}x{height}: Back must sit at NES settings focus index 4"
        );
    }
}
