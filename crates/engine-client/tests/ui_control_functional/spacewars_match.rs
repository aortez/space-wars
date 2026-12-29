use super::*;

#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn normal_spacewars_all_player_choices_persist_across_restart_and_both_renderers() {
    run_functional_test_with_backend("spacewars-player-choices", "winit-femtovg", |harness| {
        let mut state = harness.wait_until_ready();
        assert_launcher_main(&state);
        for (p1, p2) in [
            ("human", "human"),
            ("human", "legacy bot"),
            ("legacy bot", "legacy bot"),
            ("legacy bot", "human"),
            ("planner bot", "legacy bot"),
            ("legacy bot", "planner bot"),
            ("planner bot", "planner bot"),
            ("value v13", "planner bot"),
            ("planner bot", "value v13"),
            ("value v13", "value v13"),
            ("recovery v1", "human"),
            ("value v13", "recovery v1"),
            ("recovery v1", "recovery v1"),
            ("mission v12", "planner bot"),
            ("planner bot", "mission v12"),
            ("mission v12", "mission v12"),
        ] {
            state = harness.activate_guarded("launcher.settings", &state);
            assert_eq!(
                state
                    .controls
                    .iter()
                    .find(|c| c.id == "launcher.settings.start")
                    .unwrap()
                    .label,
                "Play World"
            );
            assert!(!control_ids(&state).contains(&"launcher.settings.spacewars.preset.next"));
            assert!(!control_ids(&state).contains(&"launcher.settings.combat.mission.next"));
            for (control, expected) in [
                ("launcher.settings.match.player-1.next", p1),
                ("launcher.settings.match.player-2.next", p2),
            ] {
                let mut visited = std::collections::BTreeSet::new();
                while control_value(&state, control) != Some(expected) {
                    let value = control_value(&state, control).unwrap().to_owned();
                    assert!(
                        visited.insert(value),
                        "{expected:?} is absent from {control}"
                    );
                    state = harness.activate_guarded(control, &state);
                }
                assert_eq!(control_value(&state, control), Some(expected));
            }
            for (control, expected) in [
                ("launcher.settings.match.break-interval.next", "8"),
                ("launcher.settings.match.break-duration.next", "6"),
                ("launcher.settings.match.asteroid-interval.next", "8"),
                ("launcher.settings.match.asteroid-strength.next", "Heavy"),
                ("launcher.settings.match.starfield.next", "Dim"),
                (
                    "launcher.settings.match.loose-dirt.next",
                    "Strong · Angular",
                ),
            ] {
                let mut visited = std::collections::BTreeSet::new();
                while control_value(&state, control) != Some(expected) {
                    let value = control_value(&state, control).unwrap().to_owned();
                    assert!(
                        visited.insert(value),
                        "{expected:?} is absent from {control}"
                    );
                    state = harness.activate_guarded(control, &state);
                }
                assert_eq!(control_value(&state, control), Some(expected));
            }
            let settings_name = format!("settings-{p1}-{p2}.png");
            harness.capture_screenshot(&settings_name);
            let revision = state.revision;
            harness.activate_guarded("launcher.settings.start", &state);
            state = harness.wait_for(
                UiStatePredicate {
                    screen: Some(UiScreen::Gameplay),
                    scenario: Some("spacewars".into()),
                    revision_after: Some(revision),
                },
                TRANSITION_TIMEOUT,
            );
            terrain_lab::wait_for_terrain_frame(harness, &format!("play-{p1}-{p2}.png"), 20_000);
            assert_recovery_profiles(harness, p1, p2);
            let first_instance = state.scenario_revision;
            harness.pause_guarded(&state);
            state = harness.wait_for(
                UiStatePredicate {
                    screen: Some(UiScreen::PauseMain),
                    scenario: Some("spacewars".into()),
                    revision_after: None,
                },
                TRANSITION_TIMEOUT,
            );
            assert!(!control_ids(&state).contains(&"pause.benchmark"));
            state = harness.activate_guarded("pause.controls", &state);
            assert_eq!(state.screen, UiScreen::PauseControls);
            harness.capture_screenshot("controls.png");
            state = harness.activate_guarded("pause.controls.back", &state);
            harness.activate_guarded("pause.restart", &state);
            state = harness.wait_for(
                UiStatePredicate {
                    screen: Some(UiScreen::Gameplay),
                    scenario: Some("spacewars".into()),
                    revision_after: None,
                },
                TRANSITION_TIMEOUT,
            );
            assert_ne!(state.scenario_revision, first_instance);
            assert_recovery_profiles(harness, p1, p2);
            harness.pause_guarded(&state);
            state = harness.wait_for(
                UiStatePredicate {
                    screen: Some(UiScreen::PauseMain),
                    scenario: Some("spacewars".into()),
                    revision_after: None,
                },
                TRANSITION_TIMEOUT,
            );
            state = harness.activate_guarded("pause.return-to-launcher", &state);
            assert_launcher_main(&state);
            state = harness.activate_guarded("launcher.settings", &state);
            assert_eq!(
                control_value(&state, "launcher.settings.match.player-1.next"),
                Some(p1)
            );
            assert_eq!(
                control_value(&state, "launcher.settings.match.player-2.next"),
                Some(p2)
            );
            for (control, expected) in [
                ("launcher.settings.match.break-interval.next", "8"),
                ("launcher.settings.match.break-duration.next", "6"),
                ("launcher.settings.match.asteroid-interval.next", "8"),
                ("launcher.settings.match.asteroid-strength.next", "Heavy"),
                ("launcher.settings.match.starfield.next", "Dim"),
                (
                    "launcher.settings.match.loose-dirt.next",
                    "Strong · Angular",
                ),
            ] {
                assert_eq!(control_value(&state, control), Some(expected));
            }
            state = harness.activate_guarded("launcher.settings.back", &state);
        }
    });
}

fn assert_recovery_profiles(harness: &mut FunctionalHarness, p1: &str, p2: &str) {
    // Gameplay becomes visible before the first runtime diagnostics sample.
    let diagnostics = performance::wait_status(harness, |status| {
        status.contains_key("mission_recovery_profile_p1")
            && status.contains_key("mission_recovery_profile_p2")
            && status.contains_key("mission_hunt_clearance_handoff_p1")
            && status.contains_key("mission_hunt_clearance_handoff_p2")
    });
    for (seat, controller) in [p1, p2].iter().enumerate() {
        let profile = if *controller == "recovery v1" {
            "terrain_recovery_supported_hatch_ordinary_offsets_v1"
        } else {
            "standard"
        };
        let key = format!("mission_recovery_profile_p{}", seat + 1);
        assert_eq!(diagnostics[&key], profile, "{diagnostics:?}");
        let handoff = if *controller == "recovery v1" {
            "material_hunt_clearance_handoff_v1"
        } else {
            "off"
        };
        let key = format!("mission_hunt_clearance_handoff_p{}", seat + 1);
        assert_eq!(diagnostics[&key], handoff, "{diagnostics:?}");
    }
}

#[test]
#[ignore = "requires an explicit display and a bounded physical match; run under Xvfb"]
fn normal_spacewars_physical_round_reaches_result_and_play_again() {
    let mut settings = engine_common::Settings::default();
    settings.spacewars_match.time_limit_seconds = 60;
    run_functional_test_with_settings(
        "spacewars-finished-match",
        "winit-femtovg",
        7,
        Some(settings),
        |harness| {
            let mut state = harness.wait_until_ready();
            state = harness.activate_guarded("launcher.settings", &state);
            assert_eq!(
                control_value(&state, "launcher.settings.match.length.next"),
                Some("1 min")
            );
            for control in [
                "launcher.settings.match.player-1.next",
                "launcher.settings.match.player-2.next",
            ] {
                state = harness.activate_guarded(control, &state);
                assert_eq!(control_value(&state, control), Some("legacy bot"));
            }
            harness.activate_guarded("launcher.settings.start", &state);
            state = harness.wait_for(
                UiStatePredicate {
                    screen: Some(UiScreen::Gameplay),
                    scenario: Some("spacewars".into()),
                    revision_after: None,
                },
                TRANSITION_TIMEOUT,
            );
            let first_instance = state.scenario_revision;
            // Both ordinary mission bots play a real, timed match. A particular
            // seed's accidental pilot death is not a stable result-screen fixture.
            // No damage, pose, ownership or outcome is injected. Keep the wall-time
            // allowance separate from the game's simulation-time limit.
            state = harness.wait_for(
                UiStatePredicate {
                    screen: Some(UiScreen::GameOver),
                    scenario: Some("spacewars".into()),
                    revision_after: None,
                },
                Duration::from_secs(180),
            );
            assert_timed_match_result(harness);
            assert_eq!(
                state
                    .controls
                    .iter()
                    .filter(|c| c.enabled)
                    .map(|c| c.id.as_str())
                    .collect::<Vec<_>>(),
                [
                    "game-over.play-again",
                    "game-over.new-match",
                    "game-over.return-to-launcher"
                ]
            );
            assert_eq!(control_value(&state, "game-over.play-again"), Some("7"));
            harness.capture_screenshot("physical-result.png");
            assert_scoreboard(&state, 1, ["Legacy bot v9", "Legacy bot v9"]);
            harness.activate_guarded("game-over.play-again", &state);
            state = harness.wait_for(
                UiStatePredicate {
                    screen: Some(UiScreen::Gameplay),
                    scenario: Some("spacewars".into()),
                    revision_after: None,
                },
                TRANSITION_TIMEOUT,
            );
            assert_ne!(state.scenario_revision, first_instance);
            assert!(!state.paused);
            harness.pause_guarded(&state);
            state = harness.wait_for(
                UiStatePredicate {
                    screen: Some(UiScreen::PauseMain),
                    scenario: Some("spacewars".into()),
                    revision_after: None,
                },
                TRANSITION_TIMEOUT,
            );
            assert_eq!(control_value(&state, "pause.restart"), Some("7"));
            harness.capture_screenshot("play-again-paused.png");
            harness.activate_guarded("pause.resume", &state);
            state = harness.wait_for(
                UiStatePredicate {
                    screen: Some(UiScreen::GameOver),
                    scenario: Some("spacewars".into()),
                    revision_after: None,
                },
                Duration::from_secs(180),
            );
            assert_timed_match_result(harness);
            assert_scoreboard(&state, 2, ["Legacy bot v9", "Legacy bot v9"]);
            assert_eq!(control_value(&state, "game-over.play-again"), Some("7"));
            harness.activate_guarded("game-over.new-match", &state);
            state = harness.wait_for(
                UiStatePredicate {
                    screen: Some(UiScreen::Gameplay),
                    scenario: Some("spacewars".into()),
                    revision_after: None,
                },
                TRANSITION_TIMEOUT,
            );
            harness.pause_guarded(&state);
            state = harness.wait_for(
                UiStatePredicate {
                    screen: Some(UiScreen::PauseMain),
                    scenario: Some("spacewars".into()),
                    revision_after: None,
                },
                TRANSITION_TIMEOUT,
            );
            assert_ne!(control_value(&state, "pause.restart"), Some("7"));
            harness.capture_screenshot("new-match-after-result.png");
            state = harness.activate_guarded("pause.return-to-launcher", &state);
            assert_launcher_main(&state);
            state = harness.activate_guarded("launcher.settings", &state);
            for control in [
                "launcher.settings.match.player-1.next",
                "launcher.settings.match.player-2.next",
            ] {
                assert_eq!(control_value(&state, control), Some("legacy bot"));
            }
        },
    );
}

fn assert_timed_match_result(harness: &FunctionalHarness) {
    let status = harness.client.request("status\n").unwrap();
    assert!(
        status.contains("match_finish_reason=Some(TimeLimit)"),
        "{status}"
    );
    assert!(status.contains("match_remaining_seconds=0.000"), "{status}");
    assert!(status.contains("autostart_session=manual"), "{status}");
}

pub(super) fn assert_scoreboard(state: &UiState, rounds: u64, controllers: [&str; 2]) {
    assert!(
        control_value(state, "game-over.scoreboard.round")
            .unwrap()
            .starts_with(&format!("Round {rounds} · "))
    );
    let counts: [[u64; 3]; 2] = std::array::from_fn(|seat| {
        assert_eq!(
            control_value(
                state,
                &format!("game-over.scoreboard.p{}.controller", seat + 1)
            ),
            Some(controllers[seat])
        );
        ["wins", "losses", "draws"].map(|field| {
            let id = format!("game-over.scoreboard.p{}.{field}", seat + 1);
            let control = state.controls.iter().find(|c| c.id == id).unwrap();
            assert!(!control.enabled);
            control.value.as_ref().unwrap().parse().unwrap()
        })
    });
    assert_eq!(counts[0].iter().sum::<u64>(), rounds);
    assert_eq!(counts[1].iter().sum::<u64>(), rounds);
    assert_eq!(counts[0][0], counts[1][1]);
    assert_eq!(counts[0][1], counts[1][0]);
    assert_eq!(counts[0][2], counts[1][2]);
}

pub(super) fn assert_multi_seat_scoreboard(state: &UiState, rounds: u64, controllers: &[&str]) {
    assert!(
        control_value(state, "game-over.scoreboard.round")
            .unwrap()
            .starts_with(&format!("Round {rounds} · "))
    );
    let mut total_wins = 0u64;
    let mut draws = None;
    for (seat, expected) in controllers.iter().enumerate() {
        assert_eq!(
            control_value(
                state,
                &format!("game-over.scoreboard.p{}.controller", seat + 1)
            ),
            Some(*expected)
        );
        let counts: [u64; 3] = ["wins", "losses", "draws"].map(|field| {
            let id = format!("game-over.scoreboard.p{}.{field}", seat + 1);
            let control = state.controls.iter().find(|c| c.id == id).unwrap();
            assert!(!control.enabled);
            control.value.as_ref().unwrap().parse().unwrap()
        });
        assert_eq!(counts.iter().sum::<u64>(), rounds);
        total_wins += counts[0];
        if let Some(expected_draws) = draws {
            assert_eq!(counts[2], expected_draws);
        } else {
            draws = Some(counts[2]);
        }
    }
    assert_eq!(total_wins + draws.unwrap_or(0), rounds);
}

#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn scoreboard_keeps_rematches_and_new_worlds_and_resets_at_launcher() {
    let mut settings = engine_common::Settings::default();
    settings.video.width = 800;
    settings.video.height = 480;
    settings.audio.muted = true;
    settings.spacewars_match.time_limit_seconds = 3;
    run_functional_test_with_settings(
        "spacewars-scoreboard",
        "winit-software",
        7,
        Some(settings),
        |h| {
            let root = h.wait_until_ready();
            h.activate_guarded("launcher.start", &root);
            let game = wait_match(h);
            // Restarting an unfinished round must not award a result.
            h.pause_guarded(&game);
            let pause = h.wait_for(
                UiStatePredicate {
                    screen: Some(UiScreen::PauseMain),
                    ..Default::default()
                },
                TRANSITION_TIMEOUT,
            );
            h.activate_guarded("pause.restart", &pause);
            wait_match(h);
            for round in 1..=3 {
                let result = h.wait_for(
                    UiStatePredicate {
                        screen: Some(UiScreen::GameOver),
                        ..Default::default()
                    },
                    TRANSITION_TIMEOUT,
                );
                assert_scoreboard(&result, round, ["Human", "Human"]);
                assert_eq!(selected_control(&result), "game-over.play-again");
                h.capture_screenshot(&format!("round-{round}.png"));
                // Multiple render/observation passes cannot award another result.
                let deadline = Instant::now() + Duration::from_millis(150);
                while Instant::now() < deadline {
                    assert_eq!(h.state(), result);
                    thread::sleep(POLL_INTERVAL);
                }
                if round < 3 {
                    h.activate_guarded(
                        if round == 1 {
                            "game-over.play-again"
                        } else {
                            "game-over.new-match"
                        },
                        &result,
                    );
                    wait_match(h);
                } else {
                    let root = h.activate_guarded("game-over.return-to-launcher", &result);
                    assert_launcher_main(&root);
                    h.activate_guarded("launcher.start", &root);
                    wait_match(h);
                }
            }
            let result = h.wait_for(
                UiStatePredicate {
                    screen: Some(UiScreen::GameOver),
                    ..Default::default()
                },
                TRANSITION_TIMEOUT,
            );
            assert_scoreboard(&result, 1, ["Human", "Human"]);
            h.capture_screenshot("fresh-session.png");
        },
    );
}

fn wait_match(harness: &mut FunctionalHarness) -> UiState {
    harness.wait_for(
        UiStatePredicate {
            screen: Some(UiScreen::Gameplay),
            scenario: Some("spacewars".into()),
            revision_after: None,
        },
        TRANSITION_TIMEOUT,
    )
}

fn pause_match(harness: &mut FunctionalHarness, state: &UiState) -> UiState {
    harness.pause_guarded(state);
    harness.wait_for(
        UiStatePredicate {
            screen: Some(UiScreen::PauseMain),
            scenario: Some("spacewars".into()),
            revision_after: None,
        },
        TRANSITION_TIMEOUT,
    )
}

fn paused_seed(state: &UiState) -> u64 {
    control_value(state, "pause.restart")
        .unwrap()
        .parse()
        .unwrap()
}

fn relaunch(harness: &mut FunctionalHarness, extra: &[&str]) -> UiState {
    harness.child.0.kill().unwrap();
    harness.child.0.wait().unwrap();
    let _ = fs::remove_file(&harness._socket_path.0);
    let directory = harness.run_directory.as_ref().unwrap().path();
    let log = fs::OpenOptions::new()
        .append(true)
        .open(directory.join("engine-client.log"))
        .unwrap();
    let child = Command::new(env!("CARGO_BIN_EXE_engine-client"))
        .arg("--config-dir")
        .arg(directory.join("config"))
        .args(extra)
        .current_dir(workspace_root())
        .env("SLINT_BACKEND", "winit-femtovg")
        .env("SPACEWARS_CONTROL_SOCKET", &harness._socket_path.0)
        .env_remove("WAYLAND_DISPLAY")
        .stdin(Stdio::null())
        .stderr(Stdio::from(log.try_clone().unwrap()))
        .stdout(Stdio::from(log))
        .spawn()
        .unwrap();
    harness.child = OwnedChild(child);
    harness.last_state = None;
    harness
        .history
        .push(json!({"command":"relaunch saved settings", "extra_arguments":extra}));
    harness.wait_until_ready()
}

#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn normal_spacewars_new_worlds_rematches_and_relaunch_preserve_settings() {
    run_functional_test_with_seed("spacewars-worlds", "winit-femtovg", u64::MAX, |harness| {
        let mut state = harness.wait_until_ready();
        assert_eq!(
            control_value(&state, "launcher.start"),
            Some("18446744073709551615")
        );
        harness.capture_screenshot("launcher-max-seed.png");
        state = harness.activate_guarded("launcher.settings", &state);
        state = harness.activate_guarded("launcher.settings.match.player-1.next", &state);
        state = harness.activate_guarded("launcher.settings.match.asteroid-interval.next", &state);
        state = harness.activate_guarded("launcher.settings.match.break-interval.next", &state);
        let air = "launcher.settings.match.atmospheres.next";
        assert_eq!(control_value(&state, air), Some("On"));
        state = harness.activate_guarded("launcher.settings.match.water.next", &state);
        state = harness.press_guarded(UiAction::Down, &state);
        assert_eq!(
            selected_control(&state),
            "launcher.settings.match.atmospheres"
        );
        state = harness.press_guarded(UiAction::Left, &state);
        assert_eq!(control_value(&state, air), Some("Off"));
        harness.capture_screenshot("atmospheres-next-match.png");
        state = harness.press_guarded(UiAction::Down, &state);
        assert_eq!(selected_control(&state), "launcher.settings.match.wind");
        let wind = "launcher.settings.match.wind.next";
        assert_eq!(control_value(&state, wind), Some("On"));
        state = harness.press_guarded(UiAction::Right, &state);
        assert_eq!(control_value(&state, wind), Some("Off"));
        state = harness.press_guarded(UiAction::Down, &state);
        assert_eq!(selected_control(&state), "launcher.settings.match.storms");
        let storms = "launcher.settings.match.storms.next";
        assert_eq!(control_value(&state, storms), Some("On"));
        state = harness.press_guarded(UiAction::Right, &state);
        assert_eq!(control_value(&state, storms), Some("Off"));
        let plants = "launcher.settings.match.plants.next";
        assert_eq!(control_value(&state, plants), Some("On"));
        state = harness.press_guarded(UiAction::Down, &state);
        state = harness.press_guarded(UiAction::Down, &state);
        assert_eq!(selected_control(&state), "launcher.settings.match.plants");
        state = harness.press_guarded(UiAction::Right, &state);
        assert_eq!(control_value(&state, plants), Some("Off"));
        state = harness.press_guarded(UiAction::Right, &state);
        assert_eq!(control_value(&state, plants), Some("On"));
        harness.capture_screenshot("plants-next-match.png");
        state = harness.press_guarded(UiAction::Down, &state);
        assert_eq!(selected_control(&state), "launcher.settings.match.wildlife");
        let wildlife = "launcher.settings.match.wildlife.next";
        assert_eq!(control_value(&state, wildlife), Some("On"));
        state = harness.press_guarded(UiAction::Right, &state);
        assert_eq!(control_value(&state, wildlife), Some("Off"));
        let climate = "launcher.settings.match.climate.next";
        assert_eq!(control_value(&state, climate), Some("Varied"));
        state = harness.press_guarded(UiAction::Down, &state);
        assert_eq!(selected_control(&state), "launcher.settings.match.climate");
        state = harness.press_guarded(UiAction::Left, &state);
        assert_eq!(control_value(&state, climate), Some("Frost"));
        harness.capture_screenshot("climate-next-match.png");
        let choices: Vec<_> = state
            .controls
            .iter()
            .filter(|c| c.id.ends_with(".next"))
            .map(|c| (c.id.clone(), c.value.clone()))
            .collect();
        state = harness.activate_guarded("launcher.settings.back", &state);
        // Reach New Match using the same directional menu path as a gamepad.
        state = harness.press_guarded(UiAction::Up, &state);
        state = harness.press_guarded(UiAction::Right, &state);
        assert_eq!(selected_control(&state), "launcher.new-match");
        harness.press_guarded(UiAction::Confirm, &state);
        state = wait_match(harness);
        state = pause_match(harness, &state);
        let first_seed = paused_seed(&state);
        let check_off = |harness: &mut FunctionalHarness| {
            let status = performance::wait_status(harness, |s| s.contains_key("match_atmospheres"));
            assert_eq!(status["match_atmospheres"], "off");
            assert_eq!(status["match_wind"], "off");
            assert_eq!(status["match_storms"], "off");
            assert_eq!(status["match_plants"], "on");
            assert_eq!(status["match_wildlife"], "off");
            assert_eq!(status["lake_fish"], "0");
            assert_eq!(status["match_climate"], "Frost");
            assert_eq!(status["planet_climates"], "Frost,Frost,Frost");
            assert!(status["plant_moss_patches"].parse::<usize>().unwrap() > 0);
            assert!(status["plant_moss_cells"].parse::<usize>().unwrap() > 0);
            assert!(!status.contains_key("planet_atmospheres"));
        };
        check_off(harness);
        assert_ne!(first_seed, u64::MAX);
        harness.capture_screenshot("first-new-world.png");
        for action in ["pause.restart", "pause.new-match", "pause.restart"] {
            let old_seed = paused_seed(&state);
            let old_revision = state.scenario_revision;
            harness.activate_guarded(action, &state);
            state = wait_match(harness);
            assert_ne!(state.scenario_revision, old_revision);
            state = pause_match(harness, &state);
            assert_eq!(paused_seed(&state) == old_seed, action == "pause.restart");
            check_off(harness);
        }
        let final_seed = paused_seed(&state);
        harness.capture_screenshot("new-world-rematched.png");
        state = harness.activate_guarded("pause.return-to-launcher", &state);
        assert_eq!(
            control_value(&state, "launcher.start")
                .unwrap()
                .parse::<u64>()
                .unwrap(),
            final_seed
        );
        state = relaunch(harness, &[]);
        assert_launcher_main(&state);
        assert_eq!(
            control_value(&state, "launcher.start")
                .unwrap()
                .parse::<u64>()
                .unwrap(),
            final_seed
        );
        harness.capture_screenshot("saved-world-launcher.png");
        state = harness.activate_guarded("launcher.settings", &state);
        for (id, value) in &choices {
            assert_eq!(control_value(&state, id), value.as_deref(), "{id}");
        }
        harness.activate_guarded("launcher.settings.start", &state);
        state = wait_match(harness);
        state = pause_match(harness, &state);
        assert_eq!(paused_seed(&state), final_seed);
        check_off(harness);
        // An explicitly supplied seed remains reproducible, even when a different
        // world was saved by the preceding process.
        state = relaunch(
            harness,
            &["--scenario", "spacewars", "--seed", "18446744073709551615"],
        );
        if state.screen != UiScreen::Gameplay {
            state = wait_match(harness);
        }
        state = pause_match(harness, &state);
        assert_eq!(paused_seed(&state), u64::MAX);
        harness.capture_screenshot("explicit-seed-paused.png");
        state = harness.activate_guarded("pause.return-to-launcher", &state);
        assert_eq!(
            control_value(&state, "launcher.start"),
            Some("18446744073709551615")
        );
    });
}
