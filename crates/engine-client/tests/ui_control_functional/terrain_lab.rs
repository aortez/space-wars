use super::*;

#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn terrain_lab_launch_pause_restart_and_both_renderers() {
    run_terrain_lifecycle("terrain-lab");
}

#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn terrain_grains_launch_pause_restart_and_both_renderers() {
    run_terrain_lifecycle("terrain-grains");
}

#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn scorched_earth_launch_pause_restart_and_both_renderers() {
    // The backend is selected at startup. Relaunching a scenario in one
    // client would exercise the same presentation path twice.
    run_terrain_passes("scorched-earth", "winit-femtovg", &["femtovg"]);
    run_terrain_passes("scorched-earth", "winit-software", &["software"]);
}

#[test]
#[ignore = "requires a display and an isolated client"]
fn scorched_earth_loads_a_clock_pilot_from_the_selected_config_directory() {
    use engine_agent::creature_brains::{CreatureBrainEntry, CreatureBrainOrigin, save_compressed};
    use engine_common::{CreatureTask, brain_controls::BrainBinding};
    use spacewars_ai::c3::C3Genome;
    use spacewars_control::{InputButton, InputPressRequest};

    let mut settings = engine_common::Settings::default();
    settings.creature_brains.clock_tank_brain = Some("pine-test".into());
    run_functional_test_with_settings(
        "scorched-pilots",
        "winit-software",
        42,
        Some(settings),
        |harness| {
            let ready = harness.wait_until_ready();
            let entry = CreatureBrainEntry::new(
                "pine-test",
                CreatureBrainOrigin {
                    name: "Pine test".into(),
                    task: CreatureTask::ClockTank,
                    source_run_id: None,
                    generation: None,
                    recipe: None,
                    notes: None,
                },
                C3Genome::random_for_binding(41, 0, BrainBinding::tank()),
            )
            .unwrap();
            let library = harness.run_path().join("config/training/creature-brains");
            save_compressed(&library, &entry, false).unwrap();
            let selection = harness.activate_until_scenario("scorched-earth", ready);
            harness.activate_guarded("launcher.start", &selection);
            let state = harness.wait_for(
                UiStatePredicate {
                    screen: Some(UiScreen::Gameplay),
                    scenario: Some("scorched-earth".into()),
                    revision_after: Some(selection.revision),
                },
                TRANSITION_TIMEOUT,
            );
            let solo = performance::wait_status(harness, |s| {
                s.get("scorched_t2_brain").is_some_and(|v| v == "pine-test")
            });
            assert_eq!(solo["scorched_t1_brain"], "human");
            let demo = InputPressRequest::new(&state, InputButton::RightShoulder);
            harness
                .client
                .input_press_before(&demo, Instant::now() + Duration::from_secs(4))
                .unwrap();
            performance::wait_status(harness, |s| {
                ["scorched_t1_brain", "scorched_t2_brain"]
                    .into_iter()
                    .all(|key| {
                        s.get(key).is_some_and(|v| v == "pine-test")
                            && s.get(&format!("{key}_decisions"))
                                .and_then(|n| n.parse::<u64>().ok())
                                .is_some_and(|n| n >= 10)
                    })
            });
        },
    );
}

pub(super) fn run_terrain_lifecycle(scenario: &'static str) {
    run_terrain_passes(scenario, "winit-femtovg", &["first", "raster"]);
}

fn run_terrain_passes(scenario: &'static str, backend: &'static str, passes: &[&str]) {
    run_functional_test_with_backend(scenario, backend, |harness| {
        let ready = harness.wait_until_ready();
        let mut state = harness.activate_until_scenario(scenario, ready);
        for &renderer in passes {
            state = harness.activate_guarded("launcher.settings", &state);
            if matches!(
                scenario,
                "spacewars-terrain-combat" | "spacewars-terrain-duel"
            ) {
                let loose = "launcher.settings.combat.loose-dirt.next";
                if renderer == "first" {
                    assert_eq!(control_value(&state, loose), Some("Off"));
                    let choices = [
                        "Off",
                        "Round grains",
                        "Angular grains",
                        "Weak · Round",
                        "Weak · Angular",
                        "Strong · Round",
                        "Strong · Angular",
                    ];
                    for expected in choices.iter().skip(1).chain(choices.first()) {
                        state = harness.activate_guarded(loose, &state);
                        assert_eq!(control_value(&state, loose), Some(*expected));
                    }
                    for expected in choices.iter().rev() {
                        state = harness.activate_guarded(
                            "launcher.settings.combat.loose-dirt.previous",
                            &state,
                        );
                        assert_eq!(control_value(&state, loose), Some(*expected));
                    }
                    for expected in choices.iter().skip(1).take(4) {
                        state = harness.activate_guarded(loose, &state);
                        assert_eq!(control_value(&state, loose), Some(*expected));
                    }
                }
                assert_eq!(control_value(&state, loose), Some("Weak · Angular"));
                let interval = "launcher.settings.combat.break-interval.next";
                let duration = "launcher.settings.combat.break-duration.next";
                let mission = "launcher.settings.combat.mission.next";
                let asteroids = "launcher.settings.combat.asteroid-interval.next";
                let strength = "launcher.settings.combat.asteroid-strength.next";
                if renderer == "first" {
                    assert_eq!(control_value(&state, asteroids), Some("Off"));
                    for expected in ["8", "3"] {
                        state = harness.activate_guarded(asteroids, &state);
                        assert_eq!(control_value(&state, asteroids), Some(expected));
                    }
                    state = harness.activate_guarded(strength, &state);
                    assert_eq!(control_value(&state, strength), Some("Heavy"));
                    assert_eq!(control_value(&state, mission), Some("Dogfight"));
                    state = harness.activate_guarded(mission, &state);
                    assert_eq!(control_value(&state, mission), Some("Capture"));
                    assert_eq!(control_value(&state, interval), Some("15"));
                    assert_eq!(control_value(&state, duration), Some("4"));
                    for expected in ["30", "Off", "8"] {
                        state = harness.activate_guarded(interval, &state);
                        assert_eq!(control_value(&state, interval), Some(expected));
                    }
                    state = harness.activate_guarded(duration, &state);
                    assert_eq!(control_value(&state, duration), Some("6"));
                } else {
                    assert_eq!(control_value(&state, asteroids), Some("3"));
                    assert_eq!(control_value(&state, strength), Some("Heavy"));
                    for expected in ["1", "Off"] {
                        state = harness.activate_guarded(asteroids, &state);
                        assert_eq!(control_value(&state, asteroids), Some(expected));
                    }
                    // Returning through launch/restart reloads the persisted choices.
                    assert_eq!(control_value(&state, mission), Some("Capture"));
                    state = harness.activate_guarded(mission, &state);
                    assert_eq!(control_value(&state, mission), Some("Dogfight"));
                    assert_eq!(control_value(&state, interval), Some("8"));
                    assert_eq!(control_value(&state, duration), Some("6"));
                    state = harness.activate_guarded(
                        "launcher.settings.combat.break-interval.previous",
                        &state,
                    );
                    assert_eq!(control_value(&state, interval), Some("Off"));
                }
                harness.capture_screenshot(&format!("{scenario}-{renderer}-break-settings.png"));
            }
            if scenario.starts_with("spacewars-terrain-travel")
                || scenario.starts_with("spacewars-terrain-arena")
            {
                let asteroids = "launcher.settings.travel.asteroid-interval.next";
                let strength = "launcher.settings.travel.asteroid-strength.next";
                assert_eq!(
                    control_value(&state, "launcher.settings.combat.mission.next"),
                    None
                );
                if renderer == "first" {
                    assert_eq!(control_value(&state, asteroids), Some("Off"));
                    state = harness.activate_guarded(asteroids, &state);
                    assert_eq!(control_value(&state, asteroids), Some("8"));
                    state = harness.activate_guarded(strength, &state);
                    assert_eq!(control_value(&state, strength), Some("Heavy"));
                } else {
                    assert_eq!(control_value(&state, asteroids), Some("8"));
                    assert_eq!(control_value(&state, strength), Some("Heavy"));
                    state = harness.activate_guarded(
                        "launcher.settings.travel.asteroid-interval.previous",
                        &state,
                    );
                    assert_eq!(control_value(&state, asteroids), Some("Off"));
                }
                harness.capture_screenshot(&format!("{scenario}-{renderer}-settings.png"));
            }
            if scenario.starts_with("spacewars-surface-") {
                let players = "launcher.settings.expedition.players.next";
                assert_eq!(control_value(&state, players), Some("1"));
                state = harness.activate_guarded(players, &state);
                assert_eq!(control_value(&state, players), Some("2"));
                state = harness.activate_guarded(players, &state);
                assert_eq!(control_value(&state, players), Some("1"));
            }
            state = harness.activate_guarded("launcher.settings.back", &state);
            let revision = state.revision;
            harness.activate_guarded("launcher.start", &state);
            state = harness.wait_for(
                UiStatePredicate {
                    screen: Some(UiScreen::Gameplay),
                    scenario: Some(scenario.into()),
                    revision_after: Some(revision),
                },
                TRANSITION_TIMEOUT,
            );
            assert!(!state.benchmark_active);
            // A flying combat camera can legitimately leave the planet off
            // screen, especially after a ship loss. Its minimap and bodies
            // still provide scene pixels; a large filled planet is optional.
            let minimum_scene_pixels = if matches!(
                scenario,
                "spacewars-terrain-combat" | "spacewars-terrain-duel"
            ) {
                1_500
            } else {
                20_000
            };
            wait_for_terrain_frame(
                harness,
                &format!("{scenario}-{renderer}.png"),
                minimum_scene_pixels,
            );
            if scenario == "scorched-earth" {
                for button in [
                    spacewars_control::InputButton::East,
                    spacewars_control::InputButton::LeftShoulder,
                ] {
                    let request = spacewars_control::InputPressRequest::new(&state, button);
                    state = harness
                        .client
                        .input_press_before(&request, Instant::now() + Duration::from_secs(4))
                        .unwrap()
                        .state;
                }
                for _ in 0..2 {
                    let mut request = spacewars_control::InputPressRequest::new(
                        &state,
                        spacewars_control::InputButton::South,
                    );
                    request.hold_ms = 2000;
                    state = harness
                        .client
                        .input_press_before(&request, Instant::now() + Duration::from_secs(4))
                        .unwrap()
                        .state;
                }
                let path = harness.capture_screenshot(&format!("{scenario}-{renderer}-impact.png"));
                let mut reader =
                    png::Decoder::new(std::io::BufReader::new(File::open(path).unwrap()))
                        .read_info()
                        .unwrap();
                let mut buffer = vec![0; reader.output_buffer_size().unwrap()];
                let info = reader.next_frame(&mut buffer).unwrap();
                let grains = buffer[..info.buffer_size()]
                    .chunks_exact(4)
                    .filter(|p| {
                        (194..=198).contains(&p[0])
                            && (148..=152).contains(&p[1])
                            && (85..=89).contains(&p[2])
                    })
                    .count();
                assert!(
                    grains > 10,
                    "shell did not displace visible dirt on {renderer}: {grains} pixels"
                );
                // Barrage -> bank -> two drops -> hillside -> roof -> flat -> step.
                // Exercise the course through the same scene-cycle controller
                // input used by the Picade, then retain both renderer captures.
                for _ in 0..7 {
                    let request = spacewars_control::InputPressRequest::new(
                        &state,
                        spacewars_control::InputButton::LeftShoulder,
                    );
                    state = harness
                        .client
                        .input_press_before(&request, Instant::now() + Duration::from_secs(4))
                        .unwrap()
                        .state;
                }
                harness.capture_screenshot(&format!("{scenario}-{renderer}-driving-course.png"));
            }
            if scenario == "terrain-grains" {
                // Fire is edge-triggered. Two long button holds can let every
                // grain pack or deposit before the screenshot. Inspect the
                // fresh blast after a short press, then exercise the box.
                let request = spacewars_control::InputPressRequest::new(
                    &state,
                    spacewars_control::InputButton::South,
                );
                state = harness
                    .client
                    .input_press_before(&request, Instant::now() + Duration::from_secs(5))
                    .unwrap()
                    .state;
                let path = harness.capture_screenshot(&format!("{scenario}-{renderer}-grains.png"));
                let mut reader =
                    png::Decoder::new(std::io::BufReader::new(File::open(path).unwrap()))
                        .read_info()
                        .unwrap();
                let mut buffer = vec![0; reader.output_buffer_size().unwrap()];
                let info = reader.next_frame(&mut buffer).unwrap();
                let grains = buffer[..info.buffer_size()]
                    .chunks_exact(4)
                    .filter(|p| {
                        (174..=179).contains(&p[0])
                            && (120..=125).contains(&p[1])
                            && (64..=69).contains(&p[2])
                    })
                    .count();
                assert!(
                    grains > 100,
                    "blasted grains are absent from {renderer}: {grains} pixels"
                );
                let request = spacewars_control::InputPressRequest::new(
                    &state,
                    spacewars_control::InputButton::West,
                );
                state = harness
                    .client
                    .input_press_before(&request, Instant::now() + Duration::from_secs(5))
                    .unwrap()
                    .state;
                harness.capture_screenshot(&format!("{scenario}-{renderer}-box-and-grains.png"));
            }
            let first_instance = state.scenario_revision;
            let pause = harness.pause_guarded(&state);
            state = harness.wait_for(
                UiStatePredicate {
                    screen: Some(UiScreen::PauseMain),
                    scenario: Some(scenario.into()),
                    revision_after: Some(pause.revision),
                },
                TRANSITION_TIMEOUT,
            );
            assert!(!control_ids(&state).contains(&"pause.benchmark"));
            let revision = state.revision;
            harness.activate_guarded("pause.restart", &state);
            state = harness.wait_for(
                UiStatePredicate {
                    screen: Some(UiScreen::Gameplay),
                    scenario: Some(scenario.into()),
                    revision_after: Some(revision),
                },
                TRANSITION_TIMEOUT,
            );
            assert_ne!(state.scenario_revision, first_instance);
            let pause = harness.pause_guarded(&state);
            state = harness.wait_for(
                UiStatePredicate {
                    screen: Some(UiScreen::PauseMain),
                    scenario: Some(scenario.into()),
                    revision_after: Some(pause.revision),
                },
                TRANSITION_TIMEOUT,
            );
            let revision = state.revision;
            harness.activate_guarded("pause.return-to-launcher", &state);
            state = harness.wait_for(
                UiStatePredicate {
                    screen: Some(UiScreen::LauncherMain),
                    scenario: None,
                    revision_after: Some(revision),
                },
                TRANSITION_TIMEOUT,
            );
            assert_eq!(state.selected_scenario, scenario);
        }
    });
}

pub(super) fn wait_for_terrain_frame(
    harness: &mut FunctionalHarness,
    name: &str,
    minimum_scene_pixels: usize,
) {
    // UI state can be published before the matching frame is presented.
    let deadline = Instant::now() + TRANSITION_TIMEOUT;
    loop {
        let path = harness.capture_screenshot(name);
        let (terrain_pixels, text_pixels) =
            terrain_pixel_counts(&path, name.starts_with("scorched-earth-"));
        if terrain_pixels > minimum_scene_pixels && text_pixels > 150 {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "terrain frame did not appear: {terrain_pixels} material pixels, {text_pixels} title/vitals pixels"
        );
        thread::sleep(POLL_INTERVAL);
    }
}

fn terrain_pixel_counts(path: &Path, centered_hud: bool) -> (usize, usize) {
    let mut reader = png::Decoder::new(std::io::BufReader::new(File::open(path).unwrap()))
        .read_info()
        .unwrap();
    let mut buffer = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut buffer).unwrap();
    let pixels = &buffer[..info.buffer_size()];
    let terrain_pixels = pixels
        .chunks_exact(4)
        .filter(|p| p[0] > 25 && p[0] < 115 && p[1] > 45 && p[1] < 140 && p[2] > 45 && p[2] < 150)
        .count();
    let text_pixels = pixels
        .chunks_exact(4)
        .enumerate()
        .filter(|(index, p)| {
            let width = info.width as usize;
            let height = info.height as usize;
            let x = *index % width;
            let y = *index / width;
            // Terrain Lab retains its title. Gameplay instead places the
            // persistent labels beside the bottom radars; prompts may be absent.
            // Scorched Earth fits its full canvas in narrow windows, including
            // its HUD; the title can therefore be below the top screen edge.
            (centered_hud
                || y < height / 8
                || hud_regions::vitals(x, y, width, height, 0)
                || hud_regions::vitals(x, y, width, height, 1))
                && p[0] > 170
                && p[1] > 170
                && p[2] > 170
        })
        .count();
    (terrain_pixels, text_pixels)
}
