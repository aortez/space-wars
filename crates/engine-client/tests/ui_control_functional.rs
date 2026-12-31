#![cfg(unix)]

use std::any::Any;
use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde_json::{Value, json};
use spacewars_control::{
    ControlClient, ControlClientError, ControlFailure, ControlFailureCode, HostPauseRequest,
    UiAction, UiActivateRequest, UiPressRequest, UiScreen, UiState, UiStatePredicate,
};
use tempfile::{Builder, TempDir};

const ARTIFACT_REQUEST_TIMEOUT: Duration = Duration::from_secs(1);
const POLL_INTERVAL: Duration = Duration::from_millis(10);
// The first femtovg launcher on a fresh CI runner has needed over 10 seconds
// before serving control requests. Startup gets a separate budget from actions.
const READINESS_TIMEOUT: Duration = Duration::from_secs(30);
const REQUEST_TIMEOUT: Duration = Duration::from_millis(250);
const TRANSITION_TIMEOUT: Duration = Duration::from_secs(10);

#[path = "ui_control_functional/launcher_catalog.rs"]
mod launcher_catalog;

#[path = "ui_control_functional/material_lab.rs"]
mod material_lab;

#[path = "ui_control_functional/garden_lab.rs"]
mod garden_lab;

#[path = "ui_control_functional/pizza.rs"]
mod pizza;

#[path = "ui_control_functional/clock.rs"]
mod clock;

#[path = "ui_control_functional/sound.rs"]
mod sound;

#[path = "ui_control_functional/device_info.rs"]
mod device_info;

#[path = "ui_control_functional/attached.rs"]
mod attached;

#[path = "ui_control_functional/controllers.rs"]
mod controllers;

#[path = "ui_control_functional/network.rs"]
mod network;
#[path = "ui_control_functional/stations.rs"]
mod stations;

#[path = "ui_control_functional/performance.rs"]
mod performance;

#[path = "ui_control_functional/compact_hud.rs"]
mod compact_hud;

#[path = "ui_control_functional/hud_regions.rs"]
mod hud_regions;

#[path = "ui_control_functional/spaceling_lab.rs"]
mod spaceling_lab;

#[path = "ui_control_functional/terrain_lab.rs"]
mod terrain_lab;

#[path = "ui_control_functional/spacewars_terrain.rs"]
mod spacewars_terrain;

#[path = "ui_control_functional/autostart.rs"]
mod autostart;

#[path = "ui_control_functional/timezone.rs"]
mod timezone;

#[path = "ui_control_functional/power.rs"]
mod power;

#[path = "ui_control_functional/spacewars_match.rs"]
mod spacewars_match;

#[path = "ui_control_functional/chess.rs"]
mod chess;

#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn kiosk_health_challenges_run_on_the_live_ui_thread() {
    run_functional_test("kiosk-health", |harness| {
        let before = harness.wait_until_ready();
        let mut previous = 0;
        for nonce in [17, 18, 19] {
            let response = harness
                .client
                .request_before(
                    &format!("health\n{{\"schema_version\":1,\"nonce\":{nonce}}}\n"),
                    Instant::now() + Duration::from_secs(2),
                )
                .unwrap();
            let health = spacewars_control::HealthState::from_json(&response, nonce).unwrap();
            assert_eq!(health.process_id, harness.child.0.id());
            assert!(health.ui_responses > previous);
            // Xvfb exercises the UI responder, not physical DRM presentation.
            assert_eq!(health.presented_frames, None);
            previous = health.ui_responses;
        }
        let after = harness.client.ui_state().unwrap();
        assert_eq!(
            before, after,
            "health checks must not navigate or act as input"
        );
    });
}

#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn launcher_navigation_uses_the_public_control_api() {
    run_functional_test("launcher-navigation", |harness| {
        let mut state = harness.wait_until_ready();
        assert_launcher_main(&state);

        let mut reached = BTreeSet::from([selected_control(&state)]);
        for action in [
            UiAction::Down,
            UiAction::Down,
            UiAction::Right,
            UiAction::Down,
            UiAction::Left,
            UiAction::Left,
            UiAction::Left,
            UiAction::Down,
            UiAction::Right,
            UiAction::Right,
            UiAction::Right,
            UiAction::Down,
        ] {
            state = harness.press_guarded(action, &state);
            reached.insert(selected_control(&state));
        }
        assert_eq!(
            reached,
            BTreeSet::from([
                "launcher.controls".into(),
                "launcher.multiplayer".into(),
                "launcher.quit".into(),
                "launcher.scenario".into(),
                "launcher.scenarios.show_all".into(),
                "launcher.settings".into(),
                "launcher.sound".into(),
                "launcher.start".into(),
                "launcher.new-match".into(),
                "launcher.training".into(),
                "launcher.art-studio".into(),
            ])
        );
        assert_eq!(selected_control(&state), "launcher.scenario");

        let scenario_before = state.selected_scenario.clone();
        let seed_before = control_value(&state, "launcher.start").map(str::to_owned);
        state = harness.press_guarded(UiAction::Right, &state);
        assert_ne!(state.selected_scenario, scenario_before);
        state = harness.press_guarded(UiAction::Left, &state);
        assert_eq!(state.selected_scenario, scenario_before);
        state = harness.press_guarded(UiAction::Confirm, &state);
        assert_eq!(state.screen, UiScreen::LauncherMain);
        assert_eq!(selected_control(&state), "launcher.start");
        assert_eq!(state.selected_scenario, scenario_before);
        assert_eq!(
            control_value(&state, "launcher.start"),
            seed_before.as_deref()
        );

        state = harness.activate_guarded("launcher.settings", &state);
        assert_eq!(state.screen, UiScreen::LauncherSettings);
        assert_eq!(
            control_ids(&state),
            [
                "launcher.settings.match.mode.previous",
                "launcher.settings.match.mode.next",
                "launcher.settings.match.player-1.previous",
                "launcher.settings.match.player-1.next",
                "launcher.settings.match.player-2.previous",
                "launcher.settings.match.player-2.next",
                "launcher.settings.match.break-interval.previous",
                "launcher.settings.match.break-interval.next",
                "launcher.settings.match.break-duration.previous",
                "launcher.settings.match.break-duration.next",
                "launcher.settings.match.asteroid-interval.previous",
                "launcher.settings.match.asteroid-interval.next",
                "launcher.settings.match.asteroid-strength.previous",
                "launcher.settings.match.asteroid-strength.next",
                "launcher.settings.match.length.previous",
                "launcher.settings.match.length.next",
                "launcher.settings.match.loose-dirt.previous",
                "launcher.settings.match.loose-dirt.next",
                "launcher.settings.match.starfield.previous",
                "launcher.settings.match.starfield.next",
                "launcher.settings.match.water.previous",
                "launcher.settings.match.water.next",
                "launcher.settings.match.atmospheres.previous",
                "launcher.settings.match.atmospheres.next",
                "launcher.settings.match.wind.previous",
                "launcher.settings.match.wind.next",
                "launcher.settings.match.storms.previous",
                "launcher.settings.match.storms.next",
                "launcher.settings.match.start.previous",
                "launcher.settings.match.start.next",
                "launcher.settings.match.plants.previous",
                "launcher.settings.match.plants.next",
                "launcher.settings.match.wildlife.previous",
                "launcher.settings.match.wildlife.next",
                "launcher.settings.match.climate.previous",
                "launcher.settings.match.climate.next",
                "launcher.settings.back",
                "launcher.settings.start",
            ]
        );
        assert_eq!(state.actions, UiAction::ALL);

        let length_before = control_value(&state, "launcher.settings.match.length.next");
        let adjusted = harness.activate_guarded("launcher.settings.match.length.next", &state);
        assert!(adjusted.revision > state.revision);
        assert_ne!(
            control_value(&adjusted, "launcher.settings.match.length.next"),
            length_before
        );
        state = harness.activate_guarded("launcher.settings.back", &adjusted);
        assert_eq!(state.screen, UiScreen::LauncherMain);

        state = harness.activate_guarded("launcher.controls", &state);
        assert_eq!(state.screen, UiScreen::LauncherControls);
        assert_eq!(
            control_ids(&state),
            [
                "launcher.controls.back",
                "launcher.controls.touch-test",
                "launcher.controls.start",
            ]
        );

        state = harness.activate_guarded("launcher.controls.touch-test", &state);
        assert_eq!(state.screen, UiScreen::LauncherTouchTest);
        assert_eq!(control_ids(&state), ["launcher.touch-test.done"]);
        assert_eq!(state.actions, [UiAction::Back, UiAction::Controls]);

        let unavailable = harness.expect_press_failure(
            UiAction::Up,
            Some(UiScreen::LauncherTouchTest),
            Some(state.revision),
        );
        assert_eq!(unavailable.code, ControlFailureCode::ActionUnavailable);
        assert_eq!(unavailable.current_state.as_ref(), Some(&state));

        state = harness.activate_guarded("launcher.touch-test.done", &state);
        assert_eq!(state.screen, UiScreen::LauncherControls);
        state = harness.activate_guarded("launcher.controls.back", &state);
        assert_eq!(state.screen, UiScreen::LauncherMain);

        let wrong_screen = harness.expect_activate_failure(
            "launcher.settings",
            Some(UiScreen::PauseMain),
            Some(state.revision),
        );
        assert_eq!(wrong_screen.code, ControlFailureCode::WrongScreen);
        assert_eq!(wrong_screen.current_state.as_ref(), Some(&state));

        let stale = harness.expect_activate_failure(
            "launcher.settings",
            Some(UiScreen::LauncherMain),
            Some(state.revision.saturating_add(1)),
        );
        assert_eq!(stale.code, ControlFailureCode::StaleRevision);
        assert_eq!(stale.current_state.as_ref(), Some(&state));

        let unavailable = harness.expect_activate_failure(
            "launcher.missing",
            Some(UiScreen::LauncherMain),
            Some(state.revision),
        );
        assert_eq!(unavailable.code, ControlFailureCode::ControlUnavailable);
        assert_eq!(unavailable.current_state.as_ref(), Some(&state));

        let unavailable = harness.expect_press_failure(
            UiAction::Back,
            Some(UiScreen::LauncherMain),
            Some(state.revision),
        );
        assert_eq!(unavailable.code, ControlFailureCode::ActionUnavailable);
        assert_eq!(unavailable.current_state.as_ref(), Some(&state));

        let original_scenario = state.selected_scenario.clone();
        state = harness.activate_until_scenario("nes", state);
        assert!(!control_enabled(&state, "launcher.start"));
        let disabled = harness.expect_activate_failure(
            "launcher.start",
            Some(UiScreen::LauncherMain),
            Some(state.revision),
        );
        assert_eq!(disabled.code, ControlFailureCode::ControlDisabled);
        assert_eq!(disabled.current_state.as_ref(), Some(&state));
        assert_eq!(harness.state(), state);

        state = harness.activate_until_scenario(&original_scenario, state);
        assert!(control_enabled(&state, "launcher.start"));
        assert_eq!(harness.state(), state);
        harness.capture_screenshot("launcher.png");
    });
}

#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn launcher_can_run_the_clock_menu_lifecycle() {
    run_functional_test("launcher-clock-menu-lifecycle", |harness| {
        let mut state = harness.wait_until_ready();
        assert_launcher_main(&state);
        state = harness.activate_until_scenario("clock", state);
        assert_eq!(state.selected_scenario, "clock");

        state = harness.activate_guarded("launcher.settings", &state);
        assert_eq!(state.screen, UiScreen::LauncherSettings);
        state = harness.activate_guarded("launcher.settings.clock.look", &state);
        assert_eq!(state.screen, UiScreen::LauncherClockLook);
        assert_eq!(
            control_value(&state, "launcher.settings.clock.time-format.next"),
            Some("24-hour")
        );
        state = harness.activate_guarded("launcher.settings.clock.time-format.next", &state);
        assert_eq!(
            control_value(&state, "launcher.settings.clock.time-format.next"),
            Some("12-hour")
        );
        state = harness.activate_guarded("launcher.settings.clock.time-format.previous", &state);
        assert_eq!(
            control_value(&state, "launcher.settings.clock.time-format.next"),
            Some("24-hour")
        );
        // Back goes up to the top page, then out of Scenario Settings.
        state = harness.activate_guarded("launcher.settings.back", &state);
        assert_eq!(state.screen, UiScreen::LauncherSettings);
        state = harness.activate_guarded("launcher.settings.back", &state);
        harness.capture_screenshot("clock-launcher.png");

        let launch_revision = state.revision;
        let opening = harness.activate_guarded("launcher.start", &state);
        assert_eq!(opening.screen, UiScreen::LauncherBusy);
        assert!(opening.active_scenario.is_none());
        assert!(opening.actions.is_empty());
        assert_eq!(
            control_value(&opening, "launcher.busy.stage"),
            Some("preparing")
        );
        state = harness.wait_for(
            UiStatePredicate {
                screen: Some(UiScreen::Gameplay),
                scenario: Some("clock".into()),
                revision_after: Some(launch_revision),
            },
            TRANSITION_TIMEOUT,
        );
        assert_eq!(state.active_scenario.as_deref(), Some("clock"));
        assert!(!state.paused);
        assert!(!state.benchmark_active);
        let first_scenario_revision = state
            .scenario_revision
            .expect("Clock gameplay must report a scenario revision");
        harness.capture_screenshot("clock-gameplay.png");

        let pause_requested = harness.pause_guarded(&state);
        state = harness.wait_for(
            UiStatePredicate {
                screen: Some(UiScreen::PauseMain),
                scenario: Some("clock".into()),
                revision_after: Some(pause_requested.revision),
            },
            TRANSITION_TIMEOUT,
        );
        assert!(state.paused);
        // The Clock's pause menu is its own, with its activities, and keeps
        // the pause menu's other controls on More.
        assert_eq!(
            control_ids(&state),
            [
                "pause.resume",
                "pause.play",
                "pause.invite",
                "pause.events",
                "pause.clock",
                "pause.more",
            ]
        );
        harness.capture_screenshot("clock-pause.png");
        state = harness.activate_guarded("pause.more", &state);
        assert_eq!(state.screen, UiScreen::PauseMore);
        assert_eq!(
            control_ids(&state),
            [
                "pause.controls",
                "pause.restart",
                "pause.return-to-launcher",
                "pause.sound",
                "pause.more.back",
            ]
        );
        harness.capture_screenshot("clock-pause-more.png");

        let return_revision = state.revision;
        harness.activate_guarded("pause.return-to-launcher", &state);
        state = harness.wait_for(
            UiStatePredicate {
                screen: Some(UiScreen::LauncherMain),
                scenario: None,
                revision_after: Some(return_revision),
            },
            TRANSITION_TIMEOUT,
        );
        assert_eq!(state.screen, UiScreen::LauncherMain);
        assert_eq!(state.active_scenario, None);
        assert_eq!(selected_control(&state), "launcher.scenario");
        assert_eq!(state.selected_scenario, "clock");
        assert_eq!(state.scenario_revision, None);

        let relaunch_revision = state.revision;
        harness.activate_guarded("launcher.start", &state);
        state = harness.wait_for(
            UiStatePredicate {
                screen: Some(UiScreen::Gameplay),
                scenario: Some("clock".into()),
                revision_after: Some(relaunch_revision),
            },
            TRANSITION_TIMEOUT,
        );
        assert_ne!(state.scenario_revision, Some(first_scenario_revision));
        assert!(!state.paused);
        assert!(!state.benchmark_active);
        harness.capture_screenshot("clock-relaunched-gameplay.png");
    });
}

#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn launcher_can_run_the_pizza_menu_lifecycle() {
    run_functional_test("launcher-pizza-menu-lifecycle", |harness| {
        let mut state = harness.wait_until_ready();
        assert_launcher_main(&state);
        state = harness.activate_until_scenario("pizza", state);

        let launcher_revision = state.revision;
        harness.activate_guarded("launcher.start", &state);
        state = harness.wait_for(
            UiStatePredicate {
                screen: Some(UiScreen::Gameplay),
                scenario: Some("pizza".into()),
                revision_after: Some(launcher_revision),
            },
            TRANSITION_TIMEOUT,
        );
        assert_eq!(state.active_scenario.as_deref(), Some("pizza"));
        assert_eq!(state.selected_scenario, "pizza");
        let original_scenario_revision = state
            .scenario_revision
            .expect("Pizza gameplay must report a scenario revision");
        assert!(!state.paused);

        let pause_requested = harness.pause_guarded(&state);
        state = harness.wait_for(
            UiStatePredicate {
                screen: Some(UiScreen::PauseMain),
                scenario: Some("pizza".into()),
                revision_after: Some(pause_requested.revision),
            },
            TRANSITION_TIMEOUT,
        );
        assert_eq!(state.active_scenario.as_deref(), Some("pizza"));
        assert!(state.paused);
        assert_eq!(state.scenario_revision, Some(original_scenario_revision));
        harness.capture_screenshot("pause.png");

        let restart_requested = harness.activate_guarded("pause.restart", &state);
        state = harness.wait_for(
            UiStatePredicate {
                screen: Some(UiScreen::Gameplay),
                scenario: Some("pizza".into()),
                revision_after: Some(restart_requested.revision),
            },
            TRANSITION_TIMEOUT,
        );
        assert_eq!(state.active_scenario.as_deref(), Some("pizza"));
        assert_eq!(state.selected_scenario, "pizza");
        let restarted_scenario_revision = state
            .scenario_revision
            .expect("restarted Pizza gameplay must report a scenario revision");
        assert_ne!(restarted_scenario_revision, original_scenario_revision);
        assert!(!state.paused);

        let pause_requested = harness.pause_guarded(&state);
        state = harness.wait_for(
            UiStatePredicate {
                screen: Some(UiScreen::PauseMain),
                scenario: Some("pizza".into()),
                revision_after: Some(pause_requested.revision),
            },
            TRANSITION_TIMEOUT,
        );
        assert!(state.paused);
        assert_eq!(state.scenario_revision, Some(restarted_scenario_revision));

        let return_from_revision = state.revision;
        harness.activate_guarded("pause.return-to-launcher", &state);
        state = harness.wait_for(
            UiStatePredicate {
                screen: Some(UiScreen::LauncherMain),
                scenario: None,
                revision_after: Some(return_from_revision),
            },
            TRANSITION_TIMEOUT,
        );
        assert_eq!(state.screen, UiScreen::LauncherMain);
        assert!(!state.paused);
        assert_eq!(state.active_scenario, None);
        assert_eq!(state.scenario_revision, None);
        assert_eq!(state.selected_scenario, "pizza");
        assert_eq!(state.error, None);
        harness.capture_screenshot("returned-launcher.png");
    });
}

#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn launcher_can_run_the_classic_spacewars_menu_lifecycle() {
    run_functional_test("launcher-classic-spacewars-menu-lifecycle", |harness| {
        let mut state = harness.wait_until_ready();
        assert_launcher_main(&state);
        state = harness.activate_until_scenario("spacewars-classic", state);

        let unavailable = harness.expect_pause_failure(&state);
        assert_eq!(unavailable.code, ControlFailureCode::WrongScreen);
        assert_eq!(unavailable.current_state.as_ref(), Some(&state));
        assert_eq!(harness.state(), state);

        let launcher_revision = state.revision;
        harness.activate_guarded("launcher.start", &state);

        state = harness.wait_for(
            UiStatePredicate {
                screen: Some(UiScreen::Gameplay),
                scenario: Some("spacewars-classic".into()),
                revision_after: Some(launcher_revision),
            },
            TRANSITION_TIMEOUT,
        );
        assert_eq!(state.screen, UiScreen::Gameplay);
        assert_eq!(state.active_scenario.as_deref(), Some("spacewars-classic"));
        assert_eq!(state.selected_scenario, "spacewars-classic");
        let gameplay_scenario_revision = state
            .scenario_revision
            .expect("gameplay must report a scenario revision");
        assert!(!state.paused);
        assert!(!state.benchmark_active);
        assert!(state.controls.is_empty());
        assert!(state.actions.is_empty());
        harness.capture_screenshot("gameplay.png");

        let pause_requested = harness.pause_guarded(&state);
        state = harness.wait_for(
            UiStatePredicate {
                screen: Some(UiScreen::PauseMain),
                scenario: Some("spacewars-classic".into()),
                revision_after: Some(pause_requested.revision),
            },
            TRANSITION_TIMEOUT,
        );
        assert!(state.paused);
        assert!(!state.benchmark_active);
        assert_eq!(
            control_ids(&state),
            [
                "pause.resume",
                "pause.restart",
                "pause.benchmark",
                "pause.controls",
                "pause.return-to-launcher",
                "pause.sound",
            ]
        );
        harness.capture_screenshot("pause.png");

        let benchmark_requested = harness.activate_guarded("pause.benchmark", &state);
        state = harness.wait_for(
            UiStatePredicate {
                screen: Some(UiScreen::Gameplay),
                scenario: Some("spacewars-classic".into()),
                revision_after: Some(benchmark_requested.revision),
            },
            TRANSITION_TIMEOUT,
        );
        assert!(!state.paused);
        assert!(state.benchmark_active);
        let benchmark_scenario_revision = state
            .scenario_revision
            .expect("benchmark must report a scenario revision");
        assert_ne!(benchmark_scenario_revision, gameplay_scenario_revision);
        harness.capture_screenshot("benchmark.png");

        let pause_requested = harness.pause_guarded(&state);
        state = harness.wait_for(
            UiStatePredicate {
                screen: Some(UiScreen::PauseMain),
                scenario: Some("spacewars-classic".into()),
                revision_after: Some(pause_requested.revision),
            },
            TRANSITION_TIMEOUT,
        );
        assert!(state.paused);
        assert!(state.benchmark_active);

        let restart_requested = harness.activate_guarded("pause.restart", &state);
        state = harness.wait_for(
            UiStatePredicate {
                screen: Some(UiScreen::Gameplay),
                scenario: Some("spacewars-classic".into()),
                revision_after: Some(restart_requested.revision),
            },
            TRANSITION_TIMEOUT,
        );
        let restarted_scenario_revision = state
            .scenario_revision
            .expect("restarted gameplay must report a scenario revision");
        assert_ne!(restarted_scenario_revision, benchmark_scenario_revision);
        assert!(!state.paused);
        assert!(!state.benchmark_active);
        assert!(state.controls.is_empty());
        assert!(state.actions.is_empty());
        harness.capture_screenshot("restarted-gameplay.png");

        let pause_requested = harness.pause_guarded(&state);
        state = harness.wait_for(
            UiStatePredicate {
                screen: Some(UiScreen::PauseMain),
                scenario: Some("spacewars-classic".into()),
                revision_after: Some(pause_requested.revision),
            },
            TRANSITION_TIMEOUT,
        );
        assert!(state.paused);
        assert!(!state.benchmark_active);

        let return_from_revision = state.revision;
        harness.activate_guarded("pause.return-to-launcher", &state);
        state = harness.wait_for(
            UiStatePredicate {
                screen: Some(UiScreen::LauncherMain),
                scenario: None,
                revision_after: Some(return_from_revision),
            },
            TRANSITION_TIMEOUT,
        );
        assert_eq!(state.screen, UiScreen::LauncherMain);
        assert_eq!(state.selected_scenario, "spacewars-classic");
        assert_eq!(state.scenario_revision, None);
        assert!(!state.paused);
        assert!(!state.benchmark_active);
        assert_eq!(state.error, None);
        harness.capture_screenshot("returned-launcher.png");

        let returned_launcher_revision = state.revision;
        harness.activate_guarded("launcher.start", &state);
        state = harness.wait_for(
            UiStatePredicate {
                screen: Some(UiScreen::Gameplay),
                scenario: Some("spacewars-classic".into()),
                revision_after: Some(returned_launcher_revision),
            },
            TRANSITION_TIMEOUT,
        );
        let relaunched_scenario_revision = state
            .scenario_revision
            .expect("relaunched gameplay must report a scenario revision");
        assert_ne!(relaunched_scenario_revision, restarted_scenario_revision);
        assert!(!state.paused);
        assert!(!state.benchmark_active);
        assert!(state.controls.is_empty());
        assert!(state.actions.is_empty());
        harness.capture_screenshot("relaunched-gameplay.png");
    });
}

fn run_functional_test(name: &'static str, workflow: impl FnOnce(&mut FunctionalHarness)) {
    run_functional_test_with_backend(name, "winit-software", workflow);
}

fn run_functional_test_with_backend(
    name: &'static str,
    backend: &'static str,
    workflow: impl FnOnce(&mut FunctionalHarness),
) {
    run_functional_test_with_seed(name, backend, 4242, workflow);
}

fn run_functional_test_with_seed(
    name: &'static str,
    backend: &'static str,
    seed: u64,
    workflow: impl FnOnce(&mut FunctionalHarness),
) {
    run_functional_test_with_settings(name, backend, seed, None, workflow);
}

fn run_functional_test_with_env(
    name: &'static str,
    extra_env: &[(&str, String)],
    workflow: impl FnOnce(&mut FunctionalHarness),
) {
    let mut harness =
        FunctionalHarness::spawn_configured_with_env(name, "winit-software", 4242, None, extra_env)
            .unwrap_or_else(|error| panic!("could not start {name}: {error}"));
    let result = catch_unwind(AssertUnwindSafe(|| workflow(&mut harness)));
    if let Err(payload) = result {
        harness.failure = Some(panic_message(payload.as_ref()));
        drop(harness);
        resume_unwind(payload);
    }
}

fn run_functional_test_with_settings(
    name: &'static str,
    backend: &'static str,
    seed: u64,
    settings: Option<engine_common::Settings>,
    workflow: impl FnOnce(&mut FunctionalHarness),
) {
    let mut harness = FunctionalHarness::spawn_configured(name, backend, seed, settings)
        .unwrap_or_else(|error| panic!("could not start {name}: {error}"));
    let result = catch_unwind(AssertUnwindSafe(|| workflow(&mut harness)));
    if let Err(payload) = result {
        harness.failure = Some(panic_message(payload.as_ref()));
        drop(harness);
        resume_unwind(payload);
    }
}

/// Starts engine-client for `test_name` on the configuration in
/// `run_directory`, writing to the end of its log. The client answers on a
/// control socket of its own, whose path comes back with the client and its
/// arguments.
fn launch(
    test_name: &'static str,
    backend: &'static str,
    seed: u64,
    run_directory: &Path,
) -> Result<(OwnedChild, PathBuf, Vec<String>), String> {
    launch_with_env(test_name, backend, seed, run_directory, &[])
}

fn launch_with_env(
    test_name: &'static str,
    backend: &'static str,
    seed: u64,
    run_directory: &Path,
    extra_env: &[(&str, String)],
) -> Result<(OwnedChild, PathBuf, Vec<String>), String> {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| format!("system clock is before the Unix epoch: {error}"))?
        .as_nanos();
    let socket_path = std::env::temp_dir().join(format!(
        "spacewars-functional-{}-{nonce}.sock",
        std::process::id()
    ));
    let log_path = run_directory.join("engine-client.log");
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .map_err(|error| format!("could not open {}: {error}", log_path.display()))?;
    let stderr_log = log
        .try_clone()
        .map_err(|error| format!("could not clone engine log handle: {error}"))?;

    let arguments = vec![
        "--ignore-physical-controllers".to_string(),
        "--config-dir".to_string(),
        run_directory.join("config").display().to_string(),
        "--seed".into(),
        seed.to_string(),
    ];
    let mut command = Command::new(stations::client_executable(test_name));
    command
        .args(&arguments)
        .current_dir(workspace_root())
        .env("RUST_LOG", "info")
        .env("SLINT_BACKEND", backend)
        .env("SPACEWARS_CONTROL_SOCKET", &socket_path)
        .envs(extra_env.iter().map(|(k, v)| (*k, v.as_str())))
        .env(
            "SPACEWARS_CLOCK_GRASS_INSPECT",
            if test_name.starts_with("clock-grass-progress")
                || test_name == "clock-grass-recovery"
                || test_name.starts_with("clock-grass-shortage")
            {
                "1"
            } else {
                "0"
            },
        )
        .env(
            "SPACEWARS_CLOCK_GRASS_FIXTURE",
            if test_name == "clock-grass-recovery" {
                "recovery-v1"
            } else if test_name.starts_with("clock-grass-progress") {
                "favorable-v1"
            } else if test_name.starts_with("clock-grass-shortage") {
                "shortage-v1"
            } else if test_name == "clock-ceiling-raster" {
                "ceiling-v1"
            } else {
                ""
            },
        )
        .env(
            "SPACEWARS_CLOCK_CEILING_OPTICS",
            if test_name.starts_with("clock-ceiling-moving") {
                "1"
            } else {
                "0"
            },
        )
        // The ceiling's reference sequence is the sun's and the room's
        // light. By day the corner lamps would keep its grass after the
        // ceiling closes, so on the wall clock its aftermath would
        // depend on the hour it ran at.
        .env(
            "SPACEWARS_CLOCK_LAMP_PLANT_LIGHT",
            if test_name.starts_with("clock-ceiling-vector")
                || test_name.starts_with("clock-ceiling-raster")
            {
                "0"
            } else {
                "1"
            },
        )
        .env(
            "SPACEWARS_CLOCK_ARENA_FIXTURE",
            if test_name.starts_with("clock-arena") {
                "two-owners"
            } else {
                ""
            },
        )
        // These UI workflows must not reach the host's NetworkManager or
        // BlueZ. Wire-protocol tests supply their own private D-Bus daemon.
        .env(
            "DBUS_SYSTEM_BUS_ADDRESS",
            format!(
                "unix:path={}",
                run_directory.join("absent-system-bus").display()
            ),
        )
        .env_remove("WAYLAND_DISPLAY")
        .stdin(Stdio::null())
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(stderr_log));
    if matches!(test_name, "NesHost" | "NesPeer" | "NesMismatch") {
        // Original NROM loop strobes both controllers, reads each A
        // button and remembers presses in separate zero-page bytes.
        let mut rom = engine_nes::test_rom::NromBuilder::new_16k();
        rom.write(
            0x8000,
            &[
                0xa9, 1, 0x8d, 0x16, 0x40, 0xa9, 0, 0x8d, 0x16, 0x40, 0xad, 0x16, 0x40, 0x29, 1,
                0x05, 0, 0x85, 0, 0xad, 0x17, 0x40, 0x29, 1, 0x05, 1, 0x85, 1, 0x4c, 0, 0x80,
            ],
        );
        rom.set_vectors(0x8000, 0x8000, 0x8000);
        if test_name == "NesMismatch" {
            rom.write(0x8100, &[1]);
        }
        let dir = run_directory.join("config/roms");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("Two ports.nes"), rom.build()).unwrap();
        if test_name == "NesPeer" {
            command.env("SPACEWARS_TEST_NES_DIVERGE", "1");
        }
    }
    stations::configure_test_bus(test_name, &mut command);
    let child = OwnedChild(
        command
            .spawn()
            .map_err(|error| format!("could not spawn engine-client: {error}"))?,
    );
    Ok((child, socket_path, arguments))
}

struct FunctionalHarness {
    test_name: &'static str,
    backend: &'static str,
    seed: u64,
    started_at: Instant,
    run_directory: Option<TempDir>,
    _socket_path: OwnedSocketPath,
    client: ControlClient,
    child: OwnedChild,
    history: Vec<Value>,
    last_state: Option<UiState>,
    failure: Option<String>,
}

impl FunctionalHarness {
    fn spawn_configured(
        test_name: &'static str,
        backend: &'static str,
        seed: u64,
        settings: Option<engine_common::Settings>,
    ) -> Result<Self, String> {
        Self::spawn_configured_with_env(test_name, backend, seed, settings, &[])
    }

    fn spawn_configured_with_env(
        test_name: &'static str,
        backend: &'static str,
        seed: u64,
        settings: Option<engine_common::Settings>,
        extra_env: &[(&str, String)],
    ) -> Result<Self, String> {
        let artifact_root = std::env::var_os("SPACEWARS_FUNCTIONAL_ARTIFACT_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| workspace_root().join("target/functional-test-artifacts"));
        fs::create_dir_all(&artifact_root).map_err(|error| {
            format!(
                "could not create artifact root {}: {error}",
                artifact_root.display()
            )
        })?;
        let run_directory = Builder::new()
            .prefix(&format!("{test_name}-"))
            .tempdir_in(&artifact_root)
            .map_err(|error| format!("could not create test directory: {error}"))?;
        let config_directory = run_directory.path().join("config");
        fs::create_dir(&config_directory)
            .map_err(|error| format!("could not create isolated config directory: {error}"))?;
        if let Some(settings) = settings {
            fs::write(
                config_directory.join("settings.toml"),
                toml::to_string_pretty(&settings).unwrap(),
            )
            .map_err(|error| error.to_string())?;
        }

        let (child, socket_path, arguments) =
            launch_with_env(test_name, backend, seed, run_directory.path(), extra_env)?;

        Ok(Self {
            test_name,
            backend,
            seed,
            started_at: Instant::now(),
            run_directory: Some(run_directory),
            _socket_path: OwnedSocketPath(socket_path.clone()),
            client: ControlClient::new(socket_path),
            child,
            history: vec![json!({
                "elapsed_ms": 0,
                "command": "spawn engine-client",
                "arguments": arguments,
                "backend": backend,
            })],
            last_state: None,
            failure: None,
        })
    }

    /// Ends the client without warning, as a power cut would, and starts it
    /// again on the same configuration. The new client answers on a control
    /// socket of its own, and writes to the end of the same log.
    fn restart_client(&mut self) {
        self.terminate_child();
        let (child, socket_path, arguments) =
            launch(self.test_name, self.backend, self.seed, self.run_path())
                .unwrap_or_else(|error| panic!("could not restart engine-client: {error}"));
        self.child = child;
        self._socket_path = OwnedSocketPath(socket_path.clone());
        self.client = ControlClient::new(socket_path);
        self.history.push(json!({
            "elapsed_ms": self.elapsed_ms(),
            "command": "restart engine-client",
            "arguments": arguments,
        }));
    }

    fn wait_until_ready(&mut self) -> UiState {
        let deadline = Instant::now()
            .checked_add(READINESS_TIMEOUT)
            .expect("readiness deadline must fit in Instant");
        let mut last_error = None;

        loop {
            match self.child.0.try_wait() {
                Ok(Some(status)) => {
                    panic!("engine-client exited before readiness with {status}");
                }
                Ok(None) => {}
                Err(error) => panic!("could not inspect engine-client: {error}"),
            }

            let now = Instant::now();
            if now >= deadline {
                panic!(
                    "timed out after {READINESS_TIMEOUT:?} waiting for engine-client readiness; last error: {}",
                    last_error.as_deref().unwrap_or("none")
                );
            }
            let request_deadline = deadline.min(
                now.checked_add(REQUEST_TIMEOUT)
                    .expect("request deadline must fit in Instant"),
            );
            match self.client.ui_state_before(request_deadline) {
                Ok(state) => {
                    self.record_state("ui state (readiness)", &state);
                    return state;
                }
                Err(error) if is_retryable_readiness_error(&error) => {
                    self.record_error("ui state (readiness)", &error);
                    last_error = Some(error.to_string());
                }
                Err(error) => {
                    self.record_error("ui state (readiness)", &error);
                    panic!("engine-client readiness failed: {error}");
                }
            }
            thread::sleep(POLL_INTERVAL.min(deadline.saturating_duration_since(now)));
        }
    }

    fn state(&mut self) -> UiState {
        let result = self.client.ui_state_before(request_deadline());
        self.require_state_result("ui state", result)
    }

    fn press_guarded(&mut self, action: UiAction, state: &UiState) -> UiState {
        self.press(action, Some(state.screen), Some(state.revision))
    }

    fn press(
        &mut self,
        action: UiAction,
        expected_screen: Option<UiScreen>,
        expected_revision: Option<u64>,
    ) -> UiState {
        let request = press_request(action, expected_screen, expected_revision);
        let command = format!(
            "ui press {action} --expect-screen={} --expect-revision={}",
            optional_screen(expected_screen),
            optional_revision(expected_revision)
        );
        let result = self.client.ui_press_before(&request, request_deadline());
        self.require_state_result(&command, result)
    }

    fn activate_guarded(&mut self, control_id: &str, state: &UiState) -> UiState {
        self.activate(control_id, Some(state.screen), Some(state.revision))
    }

    fn activate(
        &mut self,
        control_id: &str,
        expected_screen: Option<UiScreen>,
        expected_revision: Option<u64>,
    ) -> UiState {
        let request = activate_request(control_id, expected_screen, expected_revision);
        let command = format!(
            "ui activate {control_id:?} --expect-screen={} --expect-revision={}",
            optional_screen(expected_screen),
            optional_revision(expected_revision)
        );
        let result = self.client.ui_activate_before(&request, request_deadline());
        self.require_state_result(&command, result)
    }

    fn activate_until_scenario(&mut self, target: &str, mut state: UiState) -> UiState {
        if state.selected_scenario == target {
            return state;
        }
        if ![
            "clock",
            "spacewars",
            "scorched-earth",
            "pizza",
            "falling",
            "nes",
            "chess",
        ]
        .contains(&target)
            && control_value(&state, "launcher.scenarios.show_all") == Some("Off")
        {
            state = self.activate_guarded("launcher.scenarios.show_all", &state);
        }
        let mut visited = BTreeSet::from([state.selected_scenario.clone()]);
        loop {
            state = self.activate_guarded("launcher.scenario.next", &state);
            if state.selected_scenario == target {
                return state;
            }
            assert!(
                visited.insert(state.selected_scenario.clone()),
                "scenario {target:?} is not reachable through launcher.scenario.next; visited {visited:?}"
            );
        }
    }

    fn pause_guarded(&mut self, state: &UiState) -> UiState {
        let request = pause_request(Some(state.screen), Some(state.revision));
        let command = format!(
            "host pause --expect-screen={} --expect-revision={}",
            state.screen, state.revision
        );
        let result = self.client.host_pause_before(&request, request_deadline());
        self.require_state_result(&command, result)
    }

    /// Presses `id` on the More page of the Clock's pause menu, from the
    /// menu's first page: Controls, Restart, Return to Launcher or App
    /// Settings.
    fn clock_more(&mut self, id: &str, menu: &UiState) -> UiState {
        assert_eq!(menu.screen, UiScreen::PauseMain);
        let more = self.activate_guarded("pause.more", menu);
        assert_eq!(more.screen, UiScreen::PauseMore);
        self.activate_guarded(id, &more)
    }

    fn expect_pause_failure(&mut self, state: &UiState) -> ControlFailure {
        let request = pause_request(Some(state.screen), Some(state.revision));
        let command = format!(
            "host pause --expect-screen={} --expect-revision={}",
            state.screen, state.revision
        );
        match self.client.host_pause_before(&request, request_deadline()) {
            Err(ControlClientError::Failure(failure)) => {
                if let Some(state) = &failure.current_state {
                    self.last_state = Some(state.clone());
                }
                self.history.push(json!({
                    "elapsed_ms": self.elapsed_ms(),
                    "command": command,
                    "outcome": "rejected",
                    "failure": failure,
                }));
                *failure
            }
            Ok(state) => {
                self.record_state(&command, &state);
                panic!("{command} succeeded, but a structured rejection was expected");
            }
            Err(error) => {
                self.record_error(&command, &error);
                panic!("{command} returned an unexpected error: {error}");
            }
        }
    }

    fn expect_press_failure(
        &mut self,
        action: UiAction,
        expected_screen: Option<UiScreen>,
        expected_revision: Option<u64>,
    ) -> ControlFailure {
        let request = press_request(action, expected_screen, expected_revision);
        let command = format!(
            "ui press {action} --expect-screen={} --expect-revision={}",
            optional_screen(expected_screen),
            optional_revision(expected_revision)
        );
        match self.client.ui_press_before(&request, request_deadline()) {
            Err(ControlClientError::Failure(failure)) => {
                if let Some(state) = &failure.current_state {
                    self.last_state = Some(state.clone());
                }
                self.history.push(json!({
                    "elapsed_ms": self.elapsed_ms(),
                    "command": command,
                    "outcome": "rejected",
                    "failure": failure,
                }));
                *failure
            }
            Ok(state) => {
                self.record_state(&command, &state);
                panic!("{command} succeeded, but a structured rejection was expected");
            }
            Err(error) => {
                self.record_error(&command, &error);
                panic!("{command} returned an unexpected error: {error}");
            }
        }
    }

    fn expect_activate_failure(
        &mut self,
        control_id: &str,
        expected_screen: Option<UiScreen>,
        expected_revision: Option<u64>,
    ) -> ControlFailure {
        let request = activate_request(control_id, expected_screen, expected_revision);
        let command = format!(
            "ui activate {control_id:?} --expect-screen={} --expect-revision={}",
            optional_screen(expected_screen),
            optional_revision(expected_revision)
        );
        match self.client.ui_activate_before(&request, request_deadline()) {
            Err(ControlClientError::Failure(failure)) => {
                if let Some(state) = &failure.current_state {
                    self.last_state = Some(state.clone());
                }
                self.history.push(json!({
                    "elapsed_ms": self.elapsed_ms(),
                    "command": command,
                    "outcome": "rejected",
                    "failure": failure,
                }));
                *failure
            }
            Ok(state) => {
                self.record_state(&command, &state);
                panic!("{command} succeeded, but a structured rejection was expected");
            }
            Err(error) => {
                self.record_error(&command, &error);
                panic!("{command} returned an unexpected error: {error}");
            }
        }
    }

    fn wait_for(&mut self, predicate: UiStatePredicate, timeout: Duration) -> UiState {
        let command = format!(
            "ui wait --screen={} --scenario={} --revision-after={} --timeout={timeout:?}",
            optional_screen(predicate.screen),
            predicate.scenario.as_deref().unwrap_or("none"),
            optional_revision(predicate.revision_after),
        );
        let result = self.client.wait_for_ui_state(&predicate, timeout);
        self.require_state_result(&command, result)
    }

    fn capture_screenshot(&mut self, name: &str) -> PathBuf {
        let path = self.run_path().join(name);
        let deadline = Instant::now() + TRANSITION_TIMEOUT;
        loop {
            let response = self.screenshot_request(&path, TRANSITION_TIMEOUT);
            match response {
                Ok(message) => {
                    self.history.push(json!({
                        "elapsed_ms": self.elapsed_ms(),
                        "command": format!("screenshot {}", path.display()),
                        "outcome": "ok",
                        "response": message,
                    }));
                }
                Err(error) => {
                    self.record_error_message(
                        &format!("screenshot {}", path.display()),
                        &error.to_string(),
                        error.failure(),
                    );
                    panic!("screenshot capture failed: {error}");
                }
            }
            let bytes = fs::read(&path).unwrap_or_else(|error| {
                panic!("could not read screenshot {}: {error}", path.display())
            });
            let mut reader = png::Decoder::new(std::io::Cursor::new(bytes.as_slice()))
                .read_info()
                .unwrap_or_else(|error| panic!("invalid PNG {}: {error}", path.display()));
            let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
            let info = reader
                .next_frame(&mut pixels)
                .unwrap_or_else(|error| panic!("could not decode {}: {error}", path.display()));
            assert!(info.width > 0 && info.height > 0);
            assert_eq!(info.color_type, png::ColorType::Rgba);
            assert_eq!(info.bit_depth, png::BitDepth::Eight);
            let pixels = &pixels[..info.buffer_size()];
            let first_rgb = &pixels[..3];
            let opaque = pixels.chunks_exact(4).all(|pixel| pixel[3] == 255);
            // The control socket can become ready before the first Slint draw.
            // Keep the opacity assertion, but wait for that initial frame to exist.
            if !opaque && Instant::now() < deadline {
                self.history.push(json!({"elapsed_ms": self.elapsed_ms(), "command": "wait for opaque screenshot frame"}));
                thread::sleep(POLL_INTERVAL);
                continue;
            }
            assert!(
                opaque,
                "{} contains transparent screenshot pixels",
                path.display()
            );
            assert!(
                pixels.chunks_exact(4).any(|pixel| &pixel[..3] != first_rgb),
                "{} is a blank, single-color screenshot",
                path.display()
            );
            return path;
        }
    }

    fn require_state_result(
        &mut self,
        command: &str,
        result: Result<UiState, ControlClientError>,
    ) -> UiState {
        match result {
            Ok(state) => {
                self.record_state(command, &state);
                state
            }
            Err(error) => {
                self.record_error(command, &error);
                panic!("{command} failed: {error}");
            }
        }
    }

    fn record_state(&mut self, command: &str, state: &UiState) {
        self.last_state = Some(state.clone());
        self.history.push(json!({
            "elapsed_ms": self.elapsed_ms(),
            "command": command,
            "outcome": "ok",
            "state": state,
        }));
    }

    fn record_error(&mut self, command: &str, error: &ControlClientError) {
        if let Some(state) = error
            .failure()
            .and_then(|failure| failure.current_state.as_ref())
        {
            self.last_state = Some(state.clone());
        }
        self.record_error_message(command, &error.to_string(), error.failure());
    }

    fn record_error_message(
        &mut self,
        command: &str,
        message: &str,
        failure: Option<&ControlFailure>,
    ) {
        self.history.push(json!({
            "elapsed_ms": self.elapsed_ms(),
            "command": command,
            "outcome": "error",
            "error": message,
            "failure": failure,
        }));
    }

    fn screenshot_request(
        &self,
        path: &Path,
        timeout: Duration,
    ) -> Result<String, ControlClientError> {
        let output = path
            .to_str()
            .expect("functional-test paths must be valid UTF-8");
        let deadline = Instant::now()
            .checked_add(timeout)
            .expect("screenshot deadline must fit in Instant");
        self.client
            .request_before(&format!("screenshot\n{output}\n"), deadline)
    }

    fn elapsed_ms(&self) -> u128 {
        self.started_at.elapsed().as_millis()
    }

    fn run_path(&self) -> &Path {
        self.run_directory
            .as_ref()
            .expect("run directory must exist until harness cleanup")
            .path()
    }

    fn capture_live_failure_artifacts(&mut self) {
        let deadline = Instant::now()
            .checked_add(ARTIFACT_REQUEST_TIMEOUT)
            .expect("artifact deadline must fit in Instant");
        if let Ok(state) = self.client.ui_state_before(deadline) {
            self.record_state("ui state (failure capture)", &state);
        }

        let screenshot = self.run_path().join("failure.png");
        match self.screenshot_request(&screenshot, ARTIFACT_REQUEST_TIMEOUT) {
            Ok(message) => self.history.push(json!({
                "elapsed_ms": self.elapsed_ms(),
                "command": format!("screenshot {} (failure capture)", screenshot.display()),
                "outcome": "ok",
                "response": message,
            })),
            Err(error) => self.record_error_message(
                "screenshot (failure capture)",
                &error.to_string(),
                error.failure(),
            ),
        }
    }

    fn write_failure_artifacts(&self) {
        if let Some(state) = &self.last_state {
            write_json(&self.run_path().join("last-state.json"), state);
        }
        write_json(&self.run_path().join("command-history.json"), &self.history);
        write_json(
            &self.run_path().join("summary.json"),
            &json!({
                "schema_version": 1,
                "name": self.test_name,
                "duration_ms": self.elapsed_ms(),
                "result": {
                    "success": self.failure.is_none() && !thread::panicking(),
                    "error": self.failure,
                },
                "engine_log": "engine-client.log",
                "last_state": self.last_state.as_ref().map(|_| "last-state.json"),
                "command_history": "command-history.json",
                "failure_screenshot": self
                    .run_path()
                    .join("failure.png")
                    .exists()
                    .then_some("failure.png"),
            }),
        );
    }

    fn terminate_child(&mut self) {
        match self.child.0.try_wait() {
            Ok(Some(_)) => {}
            Ok(None) => {
                let _ = self.child.0.kill();
                let _ = self.child.0.wait();
            }
            Err(_) => {
                let _ = self.child.0.kill();
                let _ = self.child.0.wait();
            }
        }
    }
}

impl Drop for FunctionalHarness {
    fn drop(&mut self) {
        let failed = self.failure.is_some() || thread::panicking();
        let preserve = failed
            || self.test_name.starts_with("clock-grass-smoke-")
            || std::env::var("SPACEWARS_KEEP_FUNCTIONAL_ARTIFACTS").as_deref() == Ok("1");
        if failed {
            self.capture_live_failure_artifacts();
        }
        self.terminate_child();

        if preserve {
            self.write_failure_artifacts();
            if let Some(run_directory) = self.run_directory.take() {
                let path = run_directory.keep();
                eprintln!("Preserved functional-test artifacts at {}", path.display());
            }
        }
    }
}

struct OwnedChild(Child);

impl Drop for OwnedChild {
    fn drop(&mut self) {
        match self.0.try_wait() {
            Ok(Some(_)) => {}
            Ok(None) | Err(_) => {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
    }
}

struct OwnedSocketPath(PathBuf);

impl Drop for OwnedSocketPath {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn press_request(
    action: UiAction,
    expected_screen: Option<UiScreen>,
    expected_revision: Option<u64>,
) -> UiPressRequest {
    let mut request = UiPressRequest::new(action);
    request.expected_screen = expected_screen;
    request.expected_revision = expected_revision;
    request
}

fn activate_request(
    control_id: &str,
    expected_screen: Option<UiScreen>,
    expected_revision: Option<u64>,
) -> UiActivateRequest {
    let mut request = UiActivateRequest::new(control_id);
    request.expected_screen = expected_screen;
    request.expected_revision = expected_revision;
    request
}

fn pause_request(
    expected_screen: Option<UiScreen>,
    expected_revision: Option<u64>,
) -> HostPauseRequest {
    let mut request = HostPauseRequest::new();
    request.expected_screen = expected_screen;
    request.expected_revision = expected_revision;
    request
}

fn assert_launcher_main(state: &UiState) {
    assert_eq!(state.screen, UiScreen::LauncherMain);
    assert_eq!(state.active_scenario, None);
    assert_eq!(state.selected_scenario, "spacewars");
    assert_eq!(selected_control(state), "launcher.scenario");
    assert_eq!(
        control_ids(state),
        [
            "launcher.scenario.previous",
            "launcher.scenario.next",
            "launcher.scenarios.show_all",
            "launcher.start",
            "launcher.settings",
            "launcher.controls",
            "launcher.multiplayer",
            "launcher.sound",
            "launcher.quit",
            "launcher.art-studio",
            "launcher.training",
            "launcher.new-match",
        ]
    );
    assert_eq!(
        state.actions,
        [
            UiAction::Up,
            UiAction::Down,
            UiAction::Left,
            UiAction::Right,
            UiAction::Confirm,
            UiAction::Start,
            UiAction::Controls,
        ]
    );
}

fn selected_control(state: &UiState) -> String {
    state
        .selected_control
        .clone()
        .unwrap_or_else(|| panic!("{} has no selected control", state.screen))
}

fn control_ids(state: &UiState) -> Vec<&str> {
    state
        .controls
        .iter()
        .map(|control| control.id.as_str())
        .collect()
}

fn control_value<'a>(state: &'a UiState, id: &str) -> Option<&'a str> {
    state
        .controls
        .iter()
        .find(|control| control.id == id)
        .and_then(|control| control.value.as_deref())
}

fn control_enabled(state: &UiState, id: &str) -> bool {
    state
        .controls
        .iter()
        .find(|control| control.id == id)
        .unwrap_or_else(|| panic!("{} does not expose control {id:?}", state.screen))
        .enabled
}

fn optional_screen(screen: Option<UiScreen>) -> &'static str {
    screen.map(UiScreen::as_str).unwrap_or("none")
}

fn optional_revision(revision: Option<u64>) -> String {
    revision
        .map(|revision| revision.to_string())
        .unwrap_or_else(|| "none".into())
}

fn request_deadline() -> Instant {
    Instant::now()
        .checked_add(TRANSITION_TIMEOUT)
        .expect("functional-test request deadline must fit in Instant")
}

fn is_retryable_readiness_error(error: &ControlClientError) -> bool {
    match error {
        ControlClientError::DeadlineElapsed => true,
        ControlClientError::Io(error) => matches!(
            error.kind(),
            std::io::ErrorKind::NotFound
                | std::io::ErrorKind::ConnectionRefused
                | std::io::ErrorKind::ConnectionReset
                | std::io::ErrorKind::ConnectionAborted
                | std::io::ErrorKind::BrokenPipe
                | std::io::ErrorKind::TimedOut
                | std::io::ErrorKind::WouldBlock
        ),
        _ => false,
    }
}

fn panic_message(payload: &(dyn Any + Send)) -> String {
    if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).into()
    } else {
        "non-string panic payload".into()
    }
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("engine-client must live under <workspace>/crates")
        .to_path_buf()
}

fn write_json(path: &Path, value: &impl Serialize) {
    if let Ok(json) = serde_json::to_vec_pretty(value) {
        let _ = fs::write(path, json);
    }
}
