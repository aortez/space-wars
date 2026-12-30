use super::*;
use spacewars_control::{
    ClockEventKind, ClockMessageRequest, ClockState, ClockStatePredicate, ClockTriggerRequest,
};
use std::collections::BTreeMap;

#[test]
#[ignore = "requires an explicit display and real client"]
fn art_studio_tries_sheep_and_resumes_the_same_flock() {
    run_functional_test("clock-art-sheep", |h| {
        let launcher = h.wait_until_ready();
        let studio = h.activate_guarded("launcher.art-studio", &launcher);
        let sheep = h.activate_guarded("art.sheep", &studio);
        assert_eq!(control_value(&sheep, "art.sheep"), Some("On"));
        let tucked = h.activate_guarded("art.accessory", &sheep);
        let animated = h.activate_guarded("art.animate", &tucked);
        h.capture_screenshot("sheep-art.png");
        h.activate_guarded("art.try", &animated);
        let game = h.wait_clock_screen(UiScreen::Gameplay, animated.revision);
        let started = h.clock_until("first sheep", TRANSITION_TIMEOUT, |state| {
            state
                .counting_sheep
                .as_ref()
                .is_some_and(|s| s.admitted > 0)
        });
        assert_eq!(started.event_kind, Some(ClockEventKind::CountingSheep));
        let settings = h.open_clock_settings(&game, UiScreen::PauseClock);
        let look = h.activate_guarded("pause.clock.look", &settings);
        let artwork = h.activate_guarded("pause.clock.artwork", &look);
        let studio = h.activate_guarded("pause.clock.art-studio", &artwork);
        assert_eq!(control_value(&studio, "art.try"), None);
        assert_eq!(selected_control(&studio), "art.sheep");
        let held = h.clock_state().counting_sheep.unwrap();
        h.activate_guarded("art.try", &studio);
        h.wait_clock_screen(UiScreen::Gameplay, studio.revision);
        let resumed = h.clock_until("same flock moving", TRANSITION_TIMEOUT, |state| {
            state
                .counting_sheep
                .as_ref()
                .is_some_and(|s| s.ticks > held.ticks)
        });
        assert_eq!(resumed.event_id, started.event_id);
        assert_eq!(resumed.settings, started.settings);
    });
}

#[test]
#[ignore = "requires an explicit display and real client"]
fn art_studio_navigates_the_library_and_invites_the_selected_creature() {
    run_functional_test("clock-art-library", |h| {
        let launcher = h.wait_until_ready();
        let birds = h.activate_guarded("launcher.art-studio", &launcher);
        let group = h.press_guarded(UiAction::Up, &birds);
        assert_eq!(selected_control(&group), "art.birds");
        let fish = h.press_guarded(UiAction::Right, &group);
        let fish = h.press_guarded(UiAction::Confirm, &fish);
        assert_eq!(control_value(&fish, "art.neon-tetra"), Some("On"));
        assert!(!control_ids(&fish).contains(&"art.duck"));
        let tetra = h.press_guarded(UiAction::Down, &fish);
        assert_eq!(selected_control(&tetra), "art.neon-tetra");
        let danio = h.activate_guarded("art.zebra-danio", &tetra);
        assert_eq!(control_value(&danio, "art.zebra-danio"), Some("On"));
        let cory = h.activate_guarded("art.corydoras", &danio);
        let turning = h.activate_guarded("art.accessory", &cory);
        assert_eq!(control_value(&turning, "art.accessory"), Some("On"));
        h.press_guarded(UiAction::Start, &turning);
        let gameplay = h.wait_clock_screen(UiScreen::Gameplay, turning.revision);
        let deadline = Instant::now() + TRANSITION_TIMEOUT;
        while h.clock_state().aquarium.is_none() {
            assert!(Instant::now() < deadline, "fish did not start Aquarium");
            thread::sleep(POLL_INTERVAL);
        }
        // The spider cannot share Aquarium. Studio explains that the trial
        // will resume the current event, and leaves the school in the room.
        let settings = h.open_clock_settings(&gameplay, UiScreen::PauseClock);
        let look = h.activate_guarded("pause.clock.look", &settings);
        let artwork = h.activate_guarded("pause.clock.artwork", &look);
        let studio = h.activate_guarded("pause.clock.art-studio", &artwork);
        assert_eq!(control_value(&studio, "art.try"), None);
        let busy = h.activate_guarded("art.spider", &studio);
        assert!(control_value(&busy, "art.try").unwrap().contains("spider"));
        h.capture_screenshot("spider-waits-for-aquarium.png");
        h.activate_guarded("art.try", &busy);
        let resumed = h.wait_clock_screen(UiScreen::Gameplay, busy.revision);
        assert_eq!(resumed.scenario_revision, gameplay.scenario_revision);
        assert!(h.clock_state().aquarium.is_some());
        h.pause_guarded(&resumed);
        let menu = h.wait_clock_screen(UiScreen::PauseMain, resumed.revision);
        h.clock_more("pause.return-to-launcher", &menu);
        let launcher = h.wait_clock_screen(UiScreen::LauncherMain, menu.revision);
        let studio = h.activate_guarded("launcher.art-studio", &launcher);
        let spider = h.activate_guarded("art.spider", &studio);
        assert_eq!(control_value(&spider, "art.try"), None);
        assert_eq!(control_value(&spider, "art.spider"), Some("On"));
        assert_eq!(control_value(&spider, "art.accessory"), Some("Off"));
        assert!(!control_ids(&spider).contains(&"art.corydoras"));
        let animate = h.press_guarded(UiAction::Down, &spider);
        assert_eq!(selected_control(&animate), "art.animate");
        let spider = h.press_guarded(UiAction::Up, &animate);
        assert_eq!(selected_control(&spider), "art.spider");
        h.activate_guarded("art.try", &spider);
        h.wait_clock_screen(UiScreen::Gameplay, spider.revision);
        let deadline = Instant::now() + TRANSITION_TIMEOUT;
        while h.clock_state().spider.is_none() {
            assert!(Instant::now() < deadline, "spider did not arrive");
            thread::sleep(POLL_INTERVAL);
        }
    });
}

#[test]
#[ignore = "requires an explicit display and real client"]
fn art_studio_brings_the_spaceling_straight_to_the_digits() {
    run_functional_test("clock-art-spaceling", |h| {
        let launcher = h.wait_until_ready();
        let studio = h.activate_guarded("launcher.art-studio", &launcher);
        let birds = h.press_guarded(UiAction::Up, &studio);
        let sheep = h.press_guarded(UiAction::Left, &birds);
        assert_eq!(selected_control(&sheep), "art.sheep");
        let pilot = h.press_guarded(UiAction::Left, &sheep);
        assert_eq!(selected_control(&pilot), "art.spaceling");
        let pilot = h.press_guarded(UiAction::Confirm, &pilot);
        assert_eq!(control_value(&pilot, "art.spaceling"), Some("On"));
        assert!(!control_ids(&pilot).contains(&"art.duck"));
        let follow = h.press_guarded(UiAction::Down, &pilot);
        assert_eq!(selected_control(&follow), "art.follow");
        assert_eq!(control_value(&follow, "art.follow"), Some("On"));
        let jet = h.activate_guarded("art.accessory", &follow);
        assert_eq!(control_value(&jet, "art.accessory"), Some("On"));
        h.capture_screenshot("spaceling-jetpack.png");
        h.press_guarded(UiAction::Start, &jet);
        let game = h.wait_clock_screen(UiScreen::Gameplay, jet.revision);
        let clock = h.clock_state();
        assert!(clock.tanks.is_none());
        assert!(clock.stranded.unwrap().spaceling.is_some());
        let settings = h.open_clock_settings(&game, UiScreen::PauseClock);
        let look = h.activate_guarded("pause.clock.look", &settings);
        let artwork = h.activate_guarded("pause.clock.artwork", &look);
        let studio = h.activate_guarded("pause.clock.art-studio", &artwork);
        assert_eq!(selected_control(&studio), "art.spaceling");
        let full = h.activate_guarded("art.follow", &studio);
        assert_eq!(control_value(&full, "art.follow"), Some("Off"));
        h.activate_guarded("art.try", &full);
        let resumed = h.wait_clock_screen(UiScreen::Gameplay, studio.revision);
        assert_eq!(resumed.scenario_revision, game.scenario_revision);
        let same = h.clock_state().stranded.unwrap();
        assert_eq!(same.accounting.stranded, 1);
        assert!(same.spaceling.is_some());

        // Restart keeps the last settings page but retires the trial pack.
        h.pause_guarded(&resumed);
        let menu = h.wait_clock_screen(UiScreen::PauseMain, resumed.revision);
        h.clock_more("pause.restart", &menu);
        let fresh = h.wait_clock_screen(UiScreen::Gameplay, menu.revision);
        assert_ne!(fresh.scenario_revision, resumed.scenario_revision);
        let art = h.open_clock_settings(&fresh, UiScreen::PauseClockArtwork);
        assert_eq!(
            control_value(&art, "pause.clock.art-pack.next"),
            Some("Original")
        );

        // A host benchmark can replace Clock without going through Back.
        // The game must not run underneath a stale pause overlay.
        let studio = h.activate_guarded("pause.clock.art-studio", &art);
        h.client
            .request_before("host clock-benchmark\nidle\n", request_deadline())
            .unwrap();
        let benchmark = h.wait_clock_screen(UiScreen::Gameplay, studio.revision);
        assert_ne!(benchmark.scenario_revision, fresh.scenario_revision);
    });
}

#[test]
#[ignore = "requires an explicit display and real client"]
fn art_studio_tries_a_bird_without_saving_then_keeps_only_the_chosen_pack() {
    run_functional_test("clock-art-studio", |h| {
        let settings_file = h.run_path().join("config/settings.toml");
        let saved = || -> engine_common::Settings {
            toml::from_str(&fs::read_to_string(&settings_file).unwrap()).unwrap()
        };
        let initial = h.wait_until_ready();
        let drawings = h.run_path().join("config/Clock Art");
        assert!(!drawings.exists());
        let studio = h.activate_guarded("launcher.art-studio", &initial);
        assert_eq!(studio.screen, UiScreen::LauncherArtStudio);
        assert_eq!(selected_control(&studio), "art.duck");
        let sprites = scenario_clock::creature_art::Sprite::ALL;
        assert_eq!(fs::read_dir(&drawings).unwrap().count(), sprites.len());
        for sprite in sprites {
            assert!(drawings.join(sprite.filename()).is_file());
        }
        let path = drawings.join("duck.png");
        let mut edit = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut edit, 13, 8);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut pixels = [20, 210, 130, 255].repeat(13 * 8);
            pixels[3] = 0;
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&pixels)
                .unwrap();
        }
        fs::write(&path, &edit).unwrap();
        h.activate_guarded("art.try", &studio);
        let gameplay = h.wait_clock_screen(UiScreen::Gameplay, studio.revision);
        let deadline = Instant::now() + TRANSITION_TIMEOUT;
        let duck = loop {
            if let Some(duck) = h.clock_state().player_duck {
                break duck;
            }
            assert!(Instant::now() < deadline, "trial duck did not join");
            thread::sleep(POLL_INTERVAL);
        };
        assert_eq!(duck.player, 1);
        assert!(!saved().local_clock_art);
        assert_eq!(saved().launch.scenario, initial.selected_scenario);

        let settings = h.open_clock_settings(&gameplay, UiScreen::PauseClock);
        let look = h.activate_guarded("pause.clock.look", &settings);
        let artwork = h.activate_guarded("pause.clock.artwork", &look);
        assert_eq!(artwork.screen, UiScreen::PauseClockArtwork);
        assert_eq!(
            control_value(&artwork, "pause.clock.art-pack.next"),
            Some("Trial PNGs")
        );
        let studio = h.activate_guarded("pause.clock.art-studio", &artwork);
        assert_eq!(studio.screen, UiScreen::PauseArtStudio);
        h.activate_guarded("art.try", &studio);
        let resumed = h.wait_clock_screen(UiScreen::Gameplay, studio.revision);
        assert_eq!(resumed.scenario_revision, gameplay.scenario_revision);
        assert_eq!(
            h.clock_state().player_duck.unwrap().session_id,
            duck.session_id
        );
        h.pause_guarded(&resumed);
        let menu = h.wait_clock_screen(UiScreen::PauseMain, resumed.revision);
        h.clock_more("pause.return-to-launcher", &menu);
        let launcher = h.wait_clock_screen(UiScreen::LauncherMain, menu.revision);

        let settings = h.activate_guarded("launcher.settings", &launcher);
        let look = h.activate_guarded("launcher.settings.clock.look", &settings);
        let art = h.activate_guarded("launcher.settings.clock.artwork", &look);
        let next = "launcher.settings.clock.art-pack.next";
        assert_eq!(art.screen, UiScreen::LauncherClockArtwork);
        assert_eq!(control_value(&art, next), Some("Original"));
        let local = h.activate_guarded(next, &art);
        assert_eq!(control_value(&local, next), Some("Local PNGs"));
        let deadline = Instant::now() + TRANSITION_TIMEOUT;
        while !saved().local_clock_art {
            assert!(
                Instant::now() < deadline,
                "local artwork selection was not saved"
            );
            thread::sleep(POLL_INTERVAL);
        }
        h.restart_client();
        let initial = h.wait_until_ready();
        let launcher = h.activate_until_scenario("clock", initial);
        let settings = h.activate_guarded("launcher.settings", &launcher);
        let look = h.activate_guarded("launcher.settings.clock.look", &settings);
        let art = h.activate_guarded("launcher.settings.clock.artwork", &look);
        assert_eq!(control_value(&art, next), Some("Local PNGs"));
        let studio = h.activate_guarded("launcher.settings.clock.art-studio", &art);
        let back = h.press_guarded(UiAction::Back, &studio);
        assert_eq!(back.screen, UiScreen::LauncherClockArtwork);
        let original = h.activate_guarded("launcher.settings.clock.restore-art", &back);
        assert_eq!(control_value(&original, next), Some("Original"));
        assert_eq!(fs::read(path).unwrap(), edit);
    });
}

#[test]
#[ignore = "requires an explicit display and real client"]
fn grass_recovery_keeps_the_original_clock_resident() {
    for backend in ["winit-software", "winit-femtovg"] {
        let mut settings = engine_common::Settings::default();
        settings.launch.scenario = "clock".into();
        settings.clock.event_profile = engine_common::ClockEventProfile::Off;
        settings.audio.muted = true;
        run_functional_test_with_settings(
            "clock-grass-recovery",
            backend,
            351,
            Some(settings),
            |h| {
                let initial = start_clock(h).grass.unwrap();
                let growing = h
                    .clock_until("root tip", Duration::from_secs(12), |s| {
                        s.grass
                            .as_ref()
                            .and_then(|g| g.inspection.as_ref())
                            .is_some_and(|v| v.rooting.iter().any(|a| a.growth_ms >= 300))
                    })
                    .grass
                    .unwrap();
                assert_eq!(growing.loose_tissues, 2);
                assert_eq!(growing.organisms, initial.organisms);
                let tip = growing.inspection.as_ref().unwrap().rooting[0].tip;
                let gameplay = h.state();
                h.pause_guarded(&gameplay);
                let menu = h.wait_clock_screen(UiScreen::PauseMain, gameplay.revision);
                let paused = h.clock_state();
                assert_eq!(paused.grass.as_ref().unwrap().active_contacts, 1);
                h.assert_clock_paused_state_unchanged(&paused);
                h.activate_guarded("pause.resume", &menu);
                h.wait_clock_screen(UiScreen::Gameplay, menu.revision);
                h.capture_screenshot("growing.png");
                let paid = h
                    .clock_until("new root", Duration::from_secs(12), |s| {
                        s.grass.as_ref().is_some_and(|g| g.recovered == 1)
                    })
                    .grass
                    .unwrap();
                assert_eq!(paid.loose_tissues, 0);
                assert_eq!(paid.organisms, initial.organisms);
                assert_eq!(paid.seeded, 0);
                let view = paid.inspection.unwrap();
                assert!(view.rooting.is_empty());
                assert!(
                    view.tissues
                        .iter()
                        .any(|t| t.role == "root" && t.cell == tip && t.support.is_some())
                );
                h.capture_screenshot("paid.png");

                // Restart clears the completed payment. Leaving the next
                // trial during contact must also discard its pending tip.
                let gameplay = h.state();
                h.pause_guarded(&gameplay);
                let menu = h.wait_clock_screen(UiScreen::PauseMain, gameplay.revision);
                h.clock_more("pause.restart", &menu);
                h.wait_clock_screen(UiScreen::Gameplay, menu.revision);
                let again = h.clock_until("contact after restart", Duration::from_secs(12), |s| {
                    s.grass.as_ref().is_some_and(|g| g.active_contacts == 1)
                });
                assert_ne!(again.scenario_revision, paused.scenario_revision);
                assert_eq!(again.grass.unwrap().recovered, 0);
                let gameplay = h.state();
                h.pause_guarded(&gameplay);
                let menu = h.wait_clock_screen(UiScreen::PauseMain, gameplay.revision);
                h.clock_more("pause.return-to-launcher", &menu);
                h.wait_for(
                    UiStatePredicate {
                        screen: Some(UiScreen::LauncherMain),
                        revision_after: Some(menu.revision),
                        ..UiStatePredicate::default()
                    },
                    TRANSITION_TIMEOUT,
                );
                let fresh = start_clock(h).grass.unwrap();
                assert_eq!(fresh.recovered, 0);
                assert_eq!(fresh.active_contacts, 0);
                assert!(fresh.inspection.unwrap().rooting.is_empty());
            },
        );
    }
}

#[test]
#[ignore = "requires an explicit display and real client"]
fn grass_raster_admission_controls_smoke() {
    grass_admission_smoke("clock-grass-smoke-raster", "raster");
}

fn grass_admission_smoke(name: &'static str, renderer: &'static str) {
    run_functional_test_with_backend(name, "winit-femtovg", |h| {
        let ready = h.wait_until_ready();
        let state = h.activate_until_scenario("clock", ready);
        let mut page = h.activate_guarded("launcher.settings", &state);
        page = h.activate_launcher_clock("launcher.settings.clock.event-profile.previous", &page);
        h.activate_guarded("launcher.settings.start", &page);
        h.wait_clock_screen(UiScreen::Gameplay, page.revision);
        let initial = h.clock_state();
        assert_eq!(initial.profile, "off");
        assert_eq!(initial.grass.as_ref().unwrap().soil_retained, 0);
        h.clock_trigger_event(&initial, ClockEventKind::Grass);
        // The ordinary shelf runs one biology tick every six seconds.
        let deadline = Instant::now() + Duration::from_secs(70);
        let early = loop {
            let current = h.clock_state();
            assert!(current.player_duck.is_none());
            if current.grass.as_ref().unwrap().shoots > 0 && current.event_kind.is_none() {
                break current;
            }
            assert!(
                Instant::now() < deadline,
                "default-light early shoot missing"
            );
            thread::sleep(Duration::from_millis(50));
        };
        let grass = early.grass.as_ref().unwrap();
        assert!(grass.soil_retained > 0 && grass.soil_retained <= 2880);
        assert_eq!(grass.soil_added, grass.soil_retained as u64);
        assert_eq!(grass.seeded, 3);
        assert!(grass.biology_tick <= 10);
        assert_eq!(grass.intensity, engine_rapier::plant_light::DIM_ROOM as u16);
        assert!(
            grass.inspection.is_none(),
            "smoke uses the ordinary presentation"
        );
        h.capture_screenshot(&format!("grass-{renderer}-normal-early.png"));
        write_json(&h.run_path().join("normal-early.json"), &early);
        let gameplay = h.state();
        let page = h.open_clock_settings(&gameplay, UiScreen::PauseClock);
        let page = h.activate_guarded("pause.clock.events", &page);
        let page = h.change_clock_setting("pause.clock.grass", "Off", &page);
        let deadline = Instant::now() + TRANSITION_TIMEOUT;
        let paused = loop {
            let current = h.clock_state();
            assert_eq!(current.settings_error, None);
            if !current.settings_pending {
                break current;
            }
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(10));
        };
        assert!(!paused.settings.events.grass);
        assert_eq!(
            paused.event_kind, None,
            "the short Grass notice has finished"
        );
        assert_eq!(paused.grass.as_ref().unwrap().soil_added, grass.soil_added);
        assert_eq!(paused.grass.as_ref().unwrap().organisms, grass.organisms);
        h.assert_clock_ceiling_stays_paused(&paused);
        write_json(&h.run_path().join("disabled-paused.json"), &paused);
        let page = h.leave_clock_controls(&page);
        h.clock_more("pause.restart", &page);
        h.wait_clock_screen(UiScreen::Gameplay, page.revision);
        let restarted = h.clock_state();
        let clean = restarted.grass.as_ref().unwrap();
        assert_eq!(clean.soil_retained, 0);
        assert_eq!(clean.soil_added, 0);
        assert_eq!(clean.living_tissues, 0);
        assert!(clean.organisms.is_empty());
        assert!(!restarted.settings.events.grass);
        assert_eq!(clean.ceiling_phase, "closed");
        assert_eq!(clean.ceiling_sequence, 0);
        h.capture_screenshot(&format!("grass-{renderer}-normal-restarted.png"));
        write_json(&h.run_path().join("restarted.json"), &restarted);
    });
}

#[test]
#[ignore = "requires an explicit display and a real five-minute normal-speed sequence"]
fn grass_raster_normal_speed_progress_and_persistent_controls() {
    grass_progress("clock-grass-progress-raster", "raster");
}
fn grass_progress(name: &'static str, renderer: &'static str) {
    run_functional_test_with_backend(name, "winit-femtovg", |h| {
        let ready = h.wait_until_ready();
        let state = h.activate_until_scenario("clock", ready);
        let mut page = h.activate_guarded("launcher.settings", &state);
        page = h.activate_launcher_clock("launcher.settings.clock.event-profile.previous", &page);
        h.activate_guarded("launcher.settings.start", &page);
        h.wait_clock_screen(UiScreen::Gameplay, page.revision);
        let initial = h.clock_state();
        assert_eq!(initial.profile, "off");
        h.clock_trigger_event(&initial, ClockEventKind::Grass);
        let start = Instant::now();
        let mut sequence = Vec::new();
        let mut checkpoints = [0, 1, 5, 30, 60, 120, 180, 240, 300].into_iter().peekable();
        let mut first_shoot = None;
        let mut established = None;
        let mut first_underground = None;
        let mut underground_history = Vec::new();
        loop {
            let current = h.clock_state();
            let grass = current.grass.as_ref().unwrap();
            let inspection = grass
                .inspection
                .as_ref()
                .expect("read-only cutaway enabled");
            assert!(inspection.tissues.len() <= 64 && inspection.soil_cells.len() <= 2880);
            let underground: Vec<_> = inspection
                .tissues
                .iter()
                .filter(|t| t.role == "root" || t.role == "runner")
                .map(|t| t.cell)
                .collect();
            if first_underground.is_none() && !underground.is_empty() {
                first_underground = Some(underground.clone());
            }
            assert!(grass.living_tissues <= 64);
            assert!(grass.soil_retained <= 2880);
            assert_eq!(
                grass.soil_added,
                grass.soil_retained as u64 + grass.soil_exported
            );
            assert_eq!(grass.optical_refusals, 0);
            assert_eq!(
                grass.intensity, 1000,
                "favorable-v1 fixture must be explicit"
            );
            if first_shoot.is_none() && grass.shoots > 0 {
                first_shoot = Some(grass.biology_tick);
            }
            if established.is_none() && grass.mature_blades >= 3 {
                established = Some(grass.biology_tick);
            }
            if checkpoints
                .peek()
                .is_some_and(|at| grass.biology_tick >= *at)
            {
                let at = checkpoints.next().unwrap();
                underground_history.push(
                    serde_json::json!({"biology_tick":grass.biology_tick,"inspection":inspection}),
                );
                h.capture_screenshot(&format!("grass-{renderer}-{at:03}.png"));
                write_json(
                    &h.run_path().join(format!("grass-{renderer}-{at:03}.json")),
                    &current,
                );
                sequence.push(serde_json::json!({"biological_seconds":grass.biology_tick,"wall_seconds":start.elapsed().as_secs_f64(),"capture":at}));
            }
            if checkpoints.peek().is_none() {
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(450),
                "normal-speed fixture did not advance in time"
            );
            thread::sleep(Duration::from_millis(200));
        }
        write_json(
            &h.run_path().join("grass-timing.json"),
            &serde_json::json!({"fixture":"favorable-v1","seed":4242,"renderer":renderer,"playback":1,"first_visible":first_shoot,"three_mature":established,"sequence":sequence}),
        );
        assert!(first_shoot.is_some_and(|s| s <= 5));
        // Each seed now grows from its own origin (#559), matching the
        // headless favorable-establishment contract's 120–200 second window.
        assert!(
            established.is_some_and(|s| (120..=200).contains(&s)),
            "three mature blades at biological second {established:?}"
        );
        let final_state = h.clock_state();
        let view = final_state
            .grass
            .as_ref()
            .unwrap()
            .inspection
            .as_ref()
            .unwrap();
        assert!(view.tissues.iter().any(|t| t.role == "root"));
        assert!(view.tissues.iter().any(|t| t.role == "runner"));
        let first = first_underground.unwrap();
        assert!(
            view.tissues
                .iter()
                .any(|t| (t.role == "root" || t.role == "runner") && !first.contains(&t.cell)),
            "actual underground network must spread beyond initial cells"
        );
        h.capture_screenshot(&format!("grass-{renderer}-underground-300.png"));
        write_json(
            &h.run_path()
                .join(format!("grass-{renderer}-underground-history.json")),
            &underground_history,
        );
        let before = h.clock_state();
        let identity = before.grass.as_ref().unwrap().organisms.clone();
        let added = before.grass.as_ref().unwrap().soil_added;
        h.clock_trigger_event(&before, ClockEventKind::Grass);
        let repeated = h.clock_state();
        assert_eq!(repeated.grass.as_ref().unwrap().soil_added, added);
        assert_eq!(repeated.grass.as_ref().unwrap().organisms, identity);
        for kind in [ClockEventKind::Falling, ClockEventKind::Rain] {
            let deadline = Instant::now() + Duration::from_secs(90);
            let before = loop {
                let current = h.clock_state();
                if current.can_trigger {
                    break current;
                }
                assert!(Instant::now() < deadline);
                thread::sleep(Duration::from_millis(100));
            };
            h.clock_trigger_event(&before, kind);
            let deadline = Instant::now() + Duration::from_secs(20);
            loop {
                let current = h.clock_state();
                let grass = current.grass.as_ref().unwrap();
                assert_eq!(grass.soil_added, added);
                assert_eq!(
                    grass.soil_added,
                    grass.soil_retained as u64 + grass.soil_exported
                );
                assert!(grass.living_tissues <= 64 && grass.soil_retained <= 2880);
                if grass.biology_tick >= before.grass.as_ref().unwrap().biology_tick + 3 {
                    h.capture_screenshot(&format!("grass-{renderer}-{kind:?}-transition.png"));
                    write_json(
                        &h.run_path()
                            .join(format!("grass-{renderer}-{kind:?}-transition.json")),
                        &current,
                    );
                    break;
                }
                assert!(Instant::now() < deadline);
                thread::sleep(Duration::from_millis(200));
            }
        }
        let deadline = Instant::now() + Duration::from_secs(90);
        let before = loop {
            let current = h.clock_state();
            if current.can_trigger {
                break current;
            }
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(100));
        };
        let retained = before.grass.as_ref().unwrap().soil_retained;
        h.clock_trigger_event(&before, ClockEventKind::ColorCycle);
        // A pause that lands before the host admits the trigger drops it, so
        // the cycle must be running before the pause menu pauses the clock.
        h.clock_wait(&before, "cycling", before.event_id + 1, 0);
        let gameplay = h.state();
        let page = h.open_clock_settings(&gameplay, UiScreen::PauseClock);
        let page = h.activate_guarded("pause.clock.events", &page);
        let page = h.change_clock_setting("pause.clock.grass", "Off", &page);
        // UI enablement acknowledges the simulation setting, while its disk
        // write may still be pending. Establish a fully persisted baseline
        // before the complete paused-state comparison below.
        let pending = h.clock_state();
        let mut expected = pending.clone();
        expected.settings_pending = false;
        let deadline = Instant::now() + TRANSITION_TIMEOUT;
        let paused = loop {
            let current = h.clock_state();
            assert_eq!(current.settings_error, None);
            if !current.settings_pending {
                // Persistence completion is the only allowed transition here;
                // animation, biology and every other field must stay frozen.
                assert_eq!(current, expected);
                break current;
            }
            assert_eq!(current, pending);
            assert!(
                Instant::now() < deadline,
                "paused settings were not persisted"
            );
            thread::sleep(Duration::from_millis(10));
        };
        assert!(!paused.settings_pending);
        assert!(!paused.settings.events.grass);
        assert_eq!(paused.grass.as_ref().unwrap().soil_retained, retained);
        h.assert_clock_stays_paused(&paused);
        let page = h.leave_clock_controls(&page);
        h.clock_more("pause.restart", &page);
        h.wait_clock_screen(UiScreen::Gameplay, page.revision);
        let restarted = h.clock_state();
        assert_eq!(restarted.grass.as_ref().unwrap().soil_retained, 0);
        assert_eq!(restarted.grass.as_ref().unwrap().living_tissues, 0);
        assert!(!restarted.settings.events.grass);
    });
}

#[test]
#[ignore = "requires an explicit display and a normal-speed shortage sequence"]
fn grass_raster_shortage_and_retirement() {
    grass_shortage("clock-grass-shortage-raster", "raster");
}
fn grass_shortage(name: &'static str, renderer: &'static str) {
    run_functional_test_with_backend(name, "winit-femtovg", |h| {
        let ready = h.wait_until_ready();
        let state = h.activate_until_scenario("clock", ready);
        let mut page = h.activate_guarded("launcher.settings", &state);
        page = h.activate_launcher_clock("launcher.settings.clock.event-profile.previous", &page);
        h.activate_guarded("launcher.settings.start", &page);
        h.wait_clock_screen(UiScreen::Gameplay, page.revision);
        let initial = h.clock_state();
        h.clock_trigger_event(&initial, ClockEventKind::Grass);
        let start = Instant::now();
        let mut checkpoints = [1, 5, 30, 60, 90, 180, 240].into_iter().peekable();
        let mut admitted = false;
        loop {
            let current = h.clock_state();
            let grass = current.grass.as_ref().unwrap();
            assert_eq!(grass.intensity, 0, "explicit shortage-v1 fixture");
            assert!(grass.intake.iter().all(|v| *v == 0));
            assert!(grass.living_tissues <= 64 && grass.soil_retained <= 2880);
            assert_eq!(
                grass.soil_added,
                grass.soil_retained as u64 + grass.soil_exported
            );
            admitted |= grass.seeded > 0;
            if checkpoints
                .peek()
                .is_some_and(|at| grass.biology_tick >= *at)
            {
                let at = checkpoints.next().unwrap();
                h.capture_screenshot(&format!("grass-shortage-{renderer}-{at:03}.png"));
                write_json(
                    &h.run_path()
                        .join(format!("grass-shortage-{renderer}-{at:03}.json")),
                    &serde_json::json!({"state": current, "wall_seconds":start.elapsed().as_secs_f64(), "fixture":"shortage-v1", "playback":1}),
                );
            }
            if checkpoints.peek().is_none() {
                assert!(admitted);
                assert_eq!(grass.living_tissues, 0);
                let cutaway = grass
                    .inspection
                    .as_ref()
                    .expect("read-only cutaway enabled");
                assert!(cutaway.tissues.is_empty() && cutaway.organism.is_none());
                assert!(grass.organisms.is_empty());
                assert!(
                    grass.soil_retained > 0,
                    "plant retirement must not erase soil"
                );
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(360));
            thread::sleep(Duration::from_millis(200));
        }
    });
}

#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn cell_swap_preview_and_saved_switch_use_the_public_controls() {
    run_functional_test("clock-cell-swap", |h| {
        let page = h.wait_until_ready();
        let page = h.activate_until_scenario("clock", page);
        let page = h.activate_guarded("launcher.settings", &page);
        let page =
            h.activate_launcher_clock("launcher.settings.clock.event-profile.previous", &page);
        let page = h.activate_launcher_clock("launcher.settings.clock.cell-swap", &page);
        assert_eq!(
            control_value(&page, "launcher.settings.clock.cell-swap"),
            Some("Off")
        );
        h.activate_guarded("launcher.settings.start", &page);
        let gameplay = h.wait_clock_screen(UiScreen::Gameplay, page.revision);
        let page = h.open_clock_settings(&gameplay, UiScreen::PauseClock);
        let page = h.activate_guarded("pause.clock.events", &page);
        assert_eq!(control_value(&page, "pause.clock.cell-swap"), Some("Off"));
        let initial = h.clock_state();
        h.activate_guarded("pause.clock.cell-swap.play", &page);
        let gameplay = h.wait_clock_screen(UiScreen::Gameplay, page.revision);
        // The one-second animation is covered at exact ticks by core/render
        // tests; this process workflow must tolerate a loaded CI host.
        let recovered = h.clock_wait(&initial, "idle", 1, 0);
        assert!(recovered.cell_swap.is_none());
        assert!(!recovered.settings.events.cell_swap);
        assert_eq!((recovered.body_count, recovered.collider_count), (0, 0));
        assert_eq!(recovered.next_event_tick, None);
        // Settings reopen where they were left: on Cell Swap, just played.
        let page = h.open_clock_settings(&gameplay, UiScreen::PauseClockEvents);
        assert_eq!(
            page.selected_control.as_deref(),
            Some("pause.clock.cell-swap")
        );
        let paused = h.clock_state();
        let page = h.change_clock_setting("pause.clock.cell-swap", "On", &page);
        let configured = h.clock_state();
        assert_eq!(configured.simulation_tick, paused.simulation_tick);
        assert!(configured.settings.events.cell_swap);
        let page = h.leave_clock_controls(&page);
        h.activate_guarded("pause.resume", &page);
        h.wait_clock_screen(UiScreen::Gameplay, page.revision);
        let gameplay = h.state();
        let page = h.open_clock_settings(&gameplay, UiScreen::PauseClock);
        let page = h.leave_clock_controls(&page);
        h.clock_more("pause.restart", &page);
        h.wait_clock_screen(UiScreen::Gameplay, page.revision);
        let restarted = h.clock_state();
        assert_ne!(restarted.scenario_revision, initial.scenario_revision);
        assert!(restarted.cell_swap.is_none());
        assert_eq!(restarted.settings, configured.settings);
        let deadline = Instant::now() + TRANSITION_TIMEOUT;
        loop {
            let saved: engine_common::Settings = toml::from_str(
                &fs::read_to_string(h.run_path().join("config/settings.toml")).unwrap(),
            )
            .unwrap();
            if saved.clock == configured.settings {
                break;
            }
            assert!(Instant::now() < deadline, "Cell Swap choice was not saved");
            thread::sleep(POLL_INTERVAL);
        }
    });
}

#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn snow_preview_pause_enablement_and_restart_use_the_public_ui() {
    run_functional_test("clock-snow", |harness| {
        let page = harness.wait_until_ready();
        let page = harness.activate_until_scenario("clock", page);
        let page = harness.activate_guarded("launcher.settings", &page);
        let page = harness
            .activate_launcher_clock("launcher.settings.clock.event-profile.previous", &page);
        let page = harness.activate_launcher_clock("launcher.settings.clock.snow.previous", &page);
        assert_eq!(
            control_value(&page, "launcher.settings.clock.snow.next"),
            Some("Off")
        );
        harness.activate_guarded("launcher.settings.start", &page);
        let gameplay = harness.wait_clock_screen(UiScreen::Gameplay, page.revision);
        let page = harness.open_clock_settings(&gameplay, UiScreen::PauseClock);
        let page = harness.activate_guarded("pause.clock.events", &page);
        let initial = harness.clock_state();
        harness.activate_guarded("pause.clock.snow.play", &page);
        let gameplay = harness.wait_clock_screen(UiScreen::Gameplay, page.revision);
        let falling = harness.clock_wait(&initial, "snowing", 1, 60);
        assert!(falling.snow.unwrap().emitted > 0);
        assert!(!falling.settings.events.snow);
        let page = harness.open_clock_settings(&gameplay, UiScreen::PauseClockEvents);
        let paused = harness.clock_state();
        harness.assert_clock_stays_paused(&paused);
        let page = harness.change_clock_setting("pause.clock.snow.next", "Varied", &page);
        let configured = harness.clock_state();
        assert!(configured.settings.events.snow);
        assert_eq!(paused.snow, configured.snow);
        let page = harness.leave_clock_controls(&page);
        harness.clock_more("pause.restart", &page);
        harness.wait_clock_screen(UiScreen::Gameplay, page.revision);
        let restarted = harness.clock_state();
        assert_ne!(restarted.scenario_revision, initial.scenario_revision);
        assert!(restarted.snow.is_none());
        assert_eq!(restarted.settings, configured.settings);
    });
}

#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn evergreen_preview_pauses_with_the_seedling_and_restart_clears_the_bank() {
    run_functional_test("clock-evergreen", |harness| {
        let page = harness.wait_until_ready();
        let page = harness.activate_until_scenario("clock", page);
        let page = harness.activate_guarded("launcher.settings", &page);
        let page = harness
            .activate_launcher_clock("launcher.settings.clock.event-profile.previous", &page);
        let page = harness.activate_launcher_clock("launcher.settings.clock.evergreen", &page);
        assert_eq!(
            control_value(&page, "launcher.settings.clock.evergreen"),
            Some("Off")
        );
        harness.activate_guarded("launcher.settings.start", &page);
        let gameplay = harness.wait_clock_screen(UiScreen::Gameplay, page.revision);
        let page = harness.open_clock_settings(&gameplay, UiScreen::PauseClock);
        let page = harness.activate_guarded("pause.clock.events", &page);
        let initial = harness.clock_state();
        harness.activate_guarded("pause.clock.evergreen.play", &page);
        let gameplay = harness.wait_clock_screen(UiScreen::Gameplay, page.revision);
        let growing = harness.clock_wait(&initial, "growing", 1, 120);
        assert_eq!(growing.event_kind, Some(ClockEventKind::Evergreen));
        assert_eq!(growing.snow.unwrap().emitted, 0);
        assert!(!growing.settings.events.evergreen);
        let page = harness.open_clock_settings(&gameplay, UiScreen::PauseClockEvents);
        let paused = harness.clock_state();
        harness.assert_clock_stays_paused(&paused);
        let page = harness.change_clock_setting("pause.clock.evergreen", "On", &page);
        let configured = harness.clock_state();
        assert!(configured.settings.events.evergreen);
        let tree = |state: &ClockState| state.arena.as_ref().and_then(|a| a.evergreen.clone());
        let sapling = tree(&paused).unwrap();
        assert!(sapling.age >= 64 && sapling.age < 320);
        assert_eq!(tree(&configured).unwrap(), sapling);
        let page = harness.leave_clock_controls(&page);
        harness.clock_more("pause.restart", &page);
        harness.wait_clock_screen(UiScreen::Gameplay, page.revision);
        let restarted = harness.clock_state();
        assert_ne!(restarted.scenario_revision, initial.scenario_revision);
        assert!(tree(&restarted).is_none() && restarted.snow.is_none());
        assert_eq!(restarted.settings, configured.settings);
    });
}

#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn aquarium_preview_pause_enablement_and_restart_use_the_public_ui() {
    run_functional_test("clock-aquarium", |harness| {
        let page = harness.wait_until_ready();
        let page = harness.activate_until_scenario("clock", page);
        let page = harness.activate_guarded("launcher.settings", &page);
        let page = harness
            .activate_launcher_clock("launcher.settings.clock.event-profile.previous", &page);
        let page = harness.activate_launcher_clock("launcher.settings.clock.aquarium", &page);
        assert_eq!(
            control_value(&page, "launcher.settings.clock.aquarium"),
            Some("Off")
        );
        harness.capture_screenshot("aquarium-launcher-controls.png");
        harness.activate_guarded("launcher.settings.start", &page);
        let gameplay = harness.wait_clock_screen(UiScreen::Gameplay, page.revision);
        let page = harness.open_clock_settings(&gameplay, UiScreen::PauseClock);
        let page = harness.activate_guarded("pause.clock.events", &page);
        harness.capture_screenshot("aquarium-pause-controls.png");
        let initial = harness.clock_state();
        harness.activate_guarded("pause.clock.aquarium.play", &page);
        let gameplay = harness.wait_clock_screen(UiScreen::Gameplay, page.revision);
        let swimming = harness.clock_wait(&initial, "swimming", 1, 60);
        let aquarium = swimming.aquarium.unwrap();
        assert_eq!(aquarium.admitted, 12);
        assert_eq!(aquarium.live_by_species, [6, 4, 2]);
        assert!(!swimming.settings.events.aquarium);
        assert_eq!((swimming.body_count, swimming.collider_count), (0, 0));
        harness.capture_screenshot("aquarium-swimming.png");
        let page = harness.open_clock_settings(&gameplay, UiScreen::PauseClockEvents);
        let paused = harness.clock_state();
        harness.assert_clock_stays_paused(&paused);
        let page = harness.change_clock_setting("pause.clock.aquarium", "On", &page);
        let configured = harness.clock_state();
        assert!(configured.settings.events.aquarium);
        // Configuring while paused leaves the aquarium as it was. The live
        // minute can change meanwhile, and its new digits reshape the fish's
        // obstacles without a step.
        let mut expected = paused.aquarium;
        if configured.display_digits != paused.display_digits
            && let (Some(expected), Some(actual)) = (&mut expected, &configured.aquarium)
        {
            expected.geometry_revisions = actual.geometry_revisions;
            expected.navigation_searches = actual.navigation_searches;
            expected.clearance_corrections = actual.clearance_corrections;
        }
        assert_eq!(configured.aquarium, expected);
        let page = harness.leave_clock_controls(&page);
        harness.clock_more("pause.restart", &page);
        harness.wait_clock_screen(UiScreen::Gameplay, page.revision);
        let restarted = harness.clock_state();
        assert_ne!(restarted.scenario_revision, initial.scenario_revision);
        assert!(restarted.aquarium.is_none());
        assert_eq!((restarted.body_count, restarted.collider_count), (0, 0));
        assert_eq!(restarted.settings, configured.settings);
        // Live settings are applied before the background writer completes.
        // Restarting the scenario does not wait for that filesystem write.
        let save_deadline = Instant::now() + TRANSITION_TIMEOUT;
        loop {
            let saved: engine_common::Settings = toml::from_str(
                &fs::read_to_string(harness.run_path().join("config/settings.toml")).unwrap(),
            )
            .unwrap();
            if saved.clock == configured.settings {
                break;
            }
            assert!(
                Instant::now() < save_deadline,
                "Aquarium settings were not saved"
            );
            thread::sleep(POLL_INTERVAL);
        }
    });
}

#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn clock_fonts_save_live_choices_and_survive_restart() {
    use engine_common::ClockFont;
    run_functional_test("clock-fonts", |harness| {
        let page = harness.wait_until_ready();
        let page = harness.activate_until_scenario("clock", page);
        let page = harness.activate_guarded("launcher.settings", &page);
        let page = harness
            .activate_launcher_clock("launcher.settings.clock.event-profile.previous", &page);
        let page = harness.activate_launcher_clock("launcher.settings.clock.fonts", &page);
        assert_eq!(page.screen, UiScreen::LauncherClockFonts);
        let page = harness.activate_guarded("clock.fonts.select.sans", &page);
        let page = harness.activate_guarded("clock.fonts.pool.classic", &page);
        let page = harness.activate_guarded("clock.fonts.pool.matrix", &page);
        let page = harness.activate_guarded("clock.fonts.rotate", &page);
        assert_eq!(control_value(&page, "clock.fonts.rotate"), Some("On"));
        harness.capture_screenshot("clock-font-picker.png");
        let page = harness.activate_guarded("clock.fonts.back", &page);
        harness.activate_guarded("launcher.settings.start", &page);
        let gameplay = harness.wait_clock_screen(UiScreen::Gameplay, page.revision);
        let initial = harness.clock_state();
        assert_eq!(initial.active_font, ClockFont::Sans);
        assert_eq!(
            initial.settings.fonts.pool.fonts().collect::<Vec<_>>(),
            vec![ClockFont::Sans, ClockFont::Serif]
        );
        let page = harness.open_clock_settings(&gameplay, UiScreen::PauseClock);
        let page = harness.activate_guarded("pause.clock.look", &page);
        let page = harness.activate_guarded("pause.clock.fonts", &page);
        assert_eq!(page.screen, UiScreen::PauseClockFonts);
        let pending = harness.activate_guarded("clock.fonts.select.serif", &page);
        let page = harness.wait_clock_screen(UiScreen::PauseClockFonts, pending.revision);
        // UI enablement acknowledges the choice while its disk write may still
        // be pending, so the comparison below starts once it is saved.
        let deadline = Instant::now() + TRANSITION_TIMEOUT;
        let changed = loop {
            let current = harness.clock_state();
            assert_eq!(current.settings_error, None);
            if !current.settings_pending {
                break current;
            }
            assert!(Instant::now() < deadline, "the font choice was not saved");
            thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(changed.active_font, ClockFont::Serif);
        assert_eq!(changed.settings.fonts.selected, ClockFont::Serif);
        assert!(changed.paused);
        assert_eq!(harness.clock_state(), changed);
        let pending = harness.activate_guarded("clock.fonts.pool.sans", &page);
        let page = harness.wait_clock_screen(UiScreen::PauseClockFonts, pending.revision);
        assert!(
            !page
                .controls
                .iter()
                .find(|c| c.id == "clock.fonts.pool.serif")
                .unwrap()
                .enabled
        );
        let pending = harness.activate_guarded("clock.fonts.rotate", &page);
        let page = harness.wait_clock_screen(UiScreen::PauseClockFonts, pending.revision);
        let expected = harness.clock_state();
        assert!(!expected.settings.fonts.rotate);
        let page = harness.activate_guarded("clock.fonts.back", &page);
        let page = harness.leave_clock_controls(&page);
        harness.clock_more("pause.restart", &page);
        harness.wait_clock_screen(UiScreen::Gameplay, page.revision);
        let restarted = harness.clock_state();
        assert_ne!(restarted.scenario_revision, initial.scenario_revision);
        assert_eq!(restarted.settings, expected.settings);
        assert_eq!(restarted.active_font, ClockFont::Serif);
        let saved: engine_common::Settings = toml::from_str(
            &fs::read_to_string(harness.run_path().join("config/settings.toml")).unwrap(),
        )
        .unwrap();
        assert_eq!(saved.clock, expected.settings);
        harness.capture_screenshot("clock-serif-restarted.png");
    });
}

#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn explosion_controls_pause_recovery_and_restart_preserve_settings() {
    run_functional_test("clock-explosion", |harness| {
        let state = harness.wait_until_ready();
        let state = harness.activate_until_scenario("clock", state);
        let state = harness.activate_guarded("launcher.settings", &state);
        let state = harness
            .activate_launcher_clock("launcher.settings.clock.event-profile.previous", &state);
        let state = harness.activate_launcher_clock("launcher.settings.clock.explosion", &state);
        assert_eq!(
            control_value(&state, "launcher.settings.clock.explosion"),
            Some("Off")
        );
        harness.activate_guarded("launcher.settings.start", &state);
        let gameplay = harness.wait_clock_screen(UiScreen::Gameplay, state.revision);
        let initial = harness.clock_state();
        assert_eq!(initial.profile, "off");
        assert!(!initial.settings.events.explosion);
        // Explicit admission bypasses the saved automatic-event switch. Exact
        // subsecond warning timing is covered by deterministic core tests.
        harness.clock_trigger_event(&initial, ClockEventKind::Explosion);
        let exploding = harness.clock_wait(&initial, "exploding", 1, 0);
        let debris = exploding.explosion.unwrap();
        assert_eq!(debris.live_cells, debris.cells);
        assert!(debris.cells > 0 && debris.cells <= debris.max_cells);
        assert_eq!(exploding.body_count, debris.cells as usize + 4);
        let page = harness.open_clock_settings(&gameplay, UiScreen::PauseClock);
        let page = harness.activate_guarded("pause.clock.events", &page);
        let paused = harness.clock_state();
        harness.assert_clock_stays_paused(&paused);
        let mut page = harness.change_clock_setting("pause.clock.explosion", "On", &page);
        let configured = harness.clock_state();
        assert!(configured.settings.events.explosion);
        assert_eq!(configured.explosion, paused.explosion);
        assert_eq!(configured.phase_tick, paused.phase_tick);
        harness.capture_screenshot("clock-explosion-controls.png");
        page = harness.leave_clock_controls(&page);
        harness.activate_guarded("pause.resume", &page);
        let gameplay = harness.wait_clock_screen(UiScreen::Gameplay, page.revision);
        let recovered = harness.clock_wait(&initial, "idle", 1, 0);
        assert!(recovered.explosion.is_none());
        assert_eq!((recovered.body_count, recovered.collider_count), (0, 0));
        assert_eq!(recovered.next_event_tick, None);
        assert_eq!(recovered.settings, configured.settings);

        harness.clock_trigger_event(&recovered, ClockEventKind::Explosion);
        harness.clock_wait(&initial, "exploding", 2, 0);
        harness.pause_guarded(&gameplay);
        let menu = harness.wait_clock_screen(UiScreen::PauseMain, gameplay.revision);
        harness.clock_more("pause.restart", &menu);
        harness.wait_clock_screen(UiScreen::Gameplay, menu.revision);
        let restarted = harness.clock_state();
        assert_ne!(restarted.scenario_revision, initial.scenario_revision);
        assert!(restarted.explosion.is_none());
        assert_eq!((restarted.body_count, restarted.collider_count), (0, 0));
        assert_eq!(restarted.settings, configured.settings);
        let saved: engine_common::Settings = toml::from_str(
            &fs::read_to_string(harness.run_path().join("config/settings.toml")).unwrap(),
        )
        .unwrap();
        assert_eq!(saved.clock, configured.settings);
    });
}

#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn crow_trigger_pause_settings_and_restart_preserve_the_resident_contract() {
    run_functional_test("clock-crow", |harness| {
        let state = harness.wait_until_ready();
        let state = harness.activate_until_scenario("clock", state);
        let state = harness.activate_guarded("launcher.settings", &state);
        let state = harness
            .activate_launcher_clock("launcher.settings.clock.event-profile.previous", &state);
        let state =
            harness.activate_launcher_clock("launcher.settings.clock.crow.previous", &state);
        assert_eq!(
            control_value(&state, "launcher.settings.clock.crow.next"),
            Some("Off")
        );
        harness.activate_guarded("launcher.settings.start", &state);
        let gameplay = harness.wait_clock_screen(UiScreen::Gameplay, state.revision);
        let initial = harness.clock_state();
        assert_eq!(initial.profile, "off");
        assert!(!initial.settings.events.crow);
        // Explicit triggers work when the saved automatic switch is Off. The
        // socket wait observes admission, not a narrow animation timing window.
        harness.clock_trigger_event(&initial, ClockEventKind::Crow);
        let predicate =
            ClockTriggerRequest::new(&initial, ClockEventKind::Crow).started_predicate();
        let result = harness
            .client
            .wait_for_clock_state(&predicate, TRANSITION_TIMEOUT);
        let admitted = harness.require_clock("crow admission", result);
        // An admission brings a crow alone or a flock, as this run's first
        // visit draws: four crows, listed by member, the first of which
        // `crow` shows too.
        let members: Vec<u8> = admitted.crows.iter().map(|crow| crow.member).collect();
        assert_eq!(members, [0, 1, 2, 3], "{:?}", admitted.crows);
        let first = admitted.crows[0];
        assert_eq!(Some(first), admitted.crow);
        let visit_id = first.visit_id;
        assert!(admitted.crows.iter().all(|crow| crow.visit_id == visit_id));
        assert_eq!(admitted.event_kind, None);
        // Each crow is a body in the arena, with a perch for each column the
        // crows may land on and the floor the arena keeps under them. Their
        // claim alone holds the arena, and their bodies and perches have a
        // collider each.
        let arena = admitted.arena.as_ref().expect("Clock publishes its arena");
        let [crow] = arena.claims.as_slice() else {
            panic!("the crow's claim alone holds the arena: {:?}", arena.claims);
        };
        assert_eq!(crow.owner, engine_common::ClockArenaOwner::Crow);
        assert!(
            crow.population.bodies > members.len(),
            "the crows' bodies and their perches: {crow:?}"
        );
        assert_eq!(crow.population.colliders, crow.population.bodies);
        assert_eq!(
            (admitted.body_count, admitted.collider_count),
            (
                crow.population.bodies + arena.floor.bodies,
                crow.population.colliders + arena.floor.colliders
            )
        );
        // Another Crow is refused while the flock visits, and the refusal
        // shows the same four crows.
        let busy = harness.clock_trigger_refusal(&admitted, ClockEventKind::Crow);
        assert_eq!(busy.code, ControlFailureCode::ActionUnavailable);
        assert_eq!(
            busy.message,
            "A crow is already visiting; wait for departure"
        );
        let refused = busy.current_clock_state.expect("the refusal's Clock state");
        assert!(
            refused
                .crows
                .iter()
                .map(|crow| (crow.visit_id, crow.member))
                .eq(members.iter().map(|member| (visit_id, *member))),
            "{:?}",
            refused.crows
        );
        let page = harness.open_clock_settings(&gameplay, UiScreen::PauseClock);
        let page = harness.activate_guarded("pause.clock.events", &page);
        let paused = harness.clock_state();
        harness.assert_clock_stays_paused(&paused);
        let page = harness.change_clock_setting("pause.clock.crow.next", "Varied", &page);
        let configured = harness.clock_state();
        assert!(configured.settings.events.crow);
        assert_eq!(configured.crow, paused.crow);
        // A second preview is turned away. Settings say why and stay, and
        // the resident is neither replaced nor extended.
        harness.capture_screenshot("clock-crow-controls.png");
        harness.activate_guarded("pause.clock.crow.play", &page);
        let page = harness.clock_play_refused("Crow is already visiting");
        let refused = harness.clock_state();
        assert!(refused.paused);
        assert_eq!(refused.crow.unwrap().visit_id, visit_id);
        assert!(
            refused
                .crows
                .iter()
                .all(|crow| crow.visit_id == visit_id && members.contains(&crow.member)),
            "{:?}",
            refused.crows
        );
        let menu = harness.leave_clock_controls(&page);
        harness.clock_more("pause.restart", &menu);
        harness.wait_clock_screen(UiScreen::Gameplay, menu.revision);
        let restarted = harness.clock_state();
        assert_ne!(restarted.scenario_revision, initial.scenario_revision);
        assert!(restarted.crow.is_none() && restarted.crows.is_empty());
        assert_eq!((restarted.body_count, restarted.collider_count), (0, 0));
        assert_eq!(restarted.settings, configured.settings);
        let saved: engine_common::Settings = toml::from_str(
            &fs::read_to_string(harness.run_path().join("config/settings.toml")).unwrap(),
        )
        .unwrap();
        assert_eq!(saved.clock, configured.settings);
    });
}

/// The digit surfaces of a face no event is moving: all anchored and none
/// departing, with every one the run admitted either live or retired.
fn digit_surfaces_at_rest(state: &ClockState) -> engine_common::ClockSurfaceAccounting {
    let surfaces = state.digit_surfaces.as_ref().expect("the digit surfaces");
    let run = surfaces.accounting;
    assert!(run.live > 0 && run.live <= surfaces.limits.live);
    assert_eq!(run.departing, 0);
    assert_eq!(
        surfaces
            .sources
            .iter()
            .map(|count| (count.source, count.live))
            .collect::<Vec<_>>(),
        [(engine_common::ClockSurfaceSource::Anchored, run.live)]
    );
    assert_eq!(run.admitted - run.retired.total(), run.live as u64);
    assert!(!surfaces.sample.is_empty() && surfaces.sample.len() <= surfaces.limits.sample);
    run
}

#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn digit_slide_controls_preview_cleanup_and_persistence() {
    run_functional_test("clock-digit-slide", |harness| {
        let state = harness.wait_until_ready();
        let state = harness.activate_until_scenario("clock", state);
        let state = harness.activate_guarded("launcher.settings", &state);
        let state = harness
            .activate_launcher_clock("launcher.settings.clock.event-profile.previous", &state);
        let state = harness.activate_launcher_clock("launcher.settings.clock.digit-slide", &state);
        assert_eq!(
            control_value(&state, "launcher.settings.clock.digit-slide"),
            Some("Off")
        );
        harness.capture_screenshot("clock-digit-slide-launcher.png");
        harness.activate_guarded("launcher.settings.start", &state);
        let gameplay = harness.wait_clock_screen(UiScreen::Gameplay, state.revision);
        let initial = harness.clock_state();
        assert!(!initial.settings.events.digit_slide);
        assert_eq!(initial.profile, "off");
        let catalog = initial
            .events
            .iter()
            .find(|e| e.kind == ClockEventKind::DigitSlide)
            .unwrap();
        assert_eq!(
            catalog.trigger,
            engine_common::ClockEventTrigger::TimeChange
        );
        // The slide's length at the pace of the client's window, which the
        // harness leaves at the default video size.
        let video = engine_common::Settings::default().video;
        assert_eq!(
            catalog.duration_ticks,
            scenario_clock::room_ticks(
                video.width as f32 / video.height as f32,
                scenario_clock::DIGIT_SLIDE_TICKS
            )
        );
        let face = digit_surfaces_at_rest(&initial);
        harness.clock_trigger_event(&initial, ClockEventKind::DigitSlide);
        // The animation lasts less than a second. Don't require a loaded CI
        // process to catch it: exact phases/pause/rendering are core tests.
        let recovered = harness.clock_wait(&initial, "idle", initial.event_id + 1, 0);
        assert!(recovered.digit_slide.is_none());
        // The live minute can change before or during this preview. Outgoing
        // cells change owner once; incoming cells either settle (another
        // handoff) or retire as interrupted when a newer reading supersedes
        // them. Neither outcome may leave surfaces owned by the slide.
        let slid = digit_surfaces_at_rest(&recovered);
        let outgoing = slid.departed - face.departed;
        let interrupted = slid.retired.interrupted - face.retired.interrupted;
        assert!(outgoing > 0);
        assert!(slid.retired.replaced >= face.retired.replaced + outgoing);
        assert!(slid.handed_off - face.handed_off + interrupted >= 2 * outgoing);
        if interrupted > 0 {
            assert_ne!(initial.display_digits, recovered.display_digits);
        }
        assert_eq!((recovered.body_count, recovered.collider_count), (0, 0));
        assert_eq!(recovered.next_event_tick, None);
        let page = harness.open_clock_settings(&gameplay, UiScreen::PauseClock);
        let page = harness.activate_guarded("pause.clock.events", &page);
        let page = harness.change_clock_setting("pause.clock.digit-slide", "On", &page);
        let configured = harness.clock_state();
        assert!(configured.settings.events.digit_slide);
        harness.capture_screenshot("clock-digit-slide-controls.png");
        harness.activate_guarded("pause.clock.digit-slide.play", &page);
        let gameplay = harness.wait_clock_screen(UiScreen::Gameplay, page.revision);
        let recovered = harness.clock_wait(&initial, "idle", initial.event_id + 2, 0);
        assert!(recovered.digit_slide.is_none());
        assert_eq!(recovered.settings, configured.settings);
        harness.capture_screenshot("clock-digit-slide-recovered.png");
        harness.pause_guarded(&gameplay);
        let menu = harness.wait_clock_screen(UiScreen::PauseMain, gameplay.revision);
        harness.clock_more("pause.restart", &menu);
        let gameplay = harness.wait_clock_screen(UiScreen::Gameplay, menu.revision);
        let restarted = harness.clock_state();
        assert_eq!(restarted.event_id, 0);
        assert_eq!(restarted.settings, configured.settings);
        // A restart is a new run, which admits a new face and nothing else.
        let fresh = digit_surfaces_at_rest(&restarted);
        assert!(fresh.admitted < digit_surfaces_at_rest(&recovered).admitted);
        harness.pause_guarded(&gameplay);
        let menu = harness.wait_clock_screen(UiScreen::PauseMain, gameplay.revision);
        harness.clock_more("pause.return-to-launcher", &menu);
        let launcher = harness.wait_clock_screen(UiScreen::LauncherMain, menu.revision);
        harness.activate_guarded("launcher.start", &launcher);
        harness.wait_clock_screen(UiScreen::Gameplay, launcher.revision);
        assert_eq!(harness.clock_state().settings, configured.settings);
        let saved: engine_common::Settings = toml::from_str(
            &fs::read_to_string(harness.run_path().join("config/settings.toml")).unwrap(),
        )
        .unwrap();
        assert_eq!(saved.clock, configured.settings);
    });
}

#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn marquee_preview_settings_and_recovery_smoke() {
    use engine_common::ClockMarqueePreset;
    run_functional_test("marquee-smoke", |h| {
        let ready = h.wait_until_ready();
        let launcher = h.activate_until_scenario("clock", ready);
        let settings = h.activate_guarded("launcher.settings", &launcher);
        let settings = h.disable_clock_holidays(&settings);
        h.activate_guarded("launcher.settings.start", &settings);
        let game = h.wait_clock_screen(UiScreen::Gameplay, settings.revision);
        let page = h.open_clock_settings(&game, UiScreen::PauseClock);
        let page = h.activate_guarded("pause.clock.events", &page);
        let page = h.change_clock_setting("pause.clock.event-profile.previous", "Off", &page);
        // Before Random come Off and then Text spin, the last recipe.
        let page = h.change_clock_setting("pause.clock.marquee.previous", "Off", &page);
        h.change_clock_setting("pause.clock.marquee.previous", "Text spin", &page);
        let paused = h.clock_state();
        let configured = h.clock_message(&paused, "Smoke test");
        assert_eq!(configured.settings.marquee_message.as_str(), "SMOKE TEST");
        let page = h.state();
        h.activate_guarded("pause.clock.marquee.play", &page);
        h.wait_clock_screen(UiScreen::Gameplay, page.revision);
        let running = h.clock_wait(&configured, "presenting", configured.event_id + 1, 90);
        let marquee = running.marquee.as_ref().unwrap();
        assert_eq!(marquee.preset, ClockMarqueePreset::TextSpin);
        assert_eq!(marquee.content, "SMOKE TEST");
        h.capture_screenshot("marquee-smoke-preview.png");
        let recovered = h.clock_wait(&running, "idle", running.event_id, 0);
        assert!(recovered.marquee.is_none());
        assert_eq!(recovered.next_event_tick, None);
        assert_eq!((recovered.body_count, recovered.collider_count), (0, 0));
        assert_eq!(recovered.settings, configured.settings);
        let saved: engine_common::Settings =
            toml::from_str(&fs::read_to_string(h.run_path().join("config/settings.toml")).unwrap())
                .unwrap();
        assert_eq!(saved.clock, configured.settings);
    });
}

#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn marquee_recipes_preview_pause_persist_and_restore_live_clock() {
    use engine_common::ClockMarqueePreset;
    run_functional_test("clock-marquee", |harness| {
        let state = harness.wait_until_ready();
        let state = harness.activate_until_scenario("clock", state);
        let mut state = harness.activate_guarded("launcher.settings", &state);
        state = harness
            .activate_launcher_clock("launcher.settings.clock.event-profile.previous", &state);
        assert_eq!(
            control_value(&state, "launcher.settings.clock.marquee.next"),
            Some("Random")
        );
        harness.capture_screenshot("clock-marquee-random-launcher.png");
        // Launcher changes apply immediately; keep each returned revision for
        // the next guarded activation instead of waiting for live controls.
        for _ in 0..ClockMarqueePreset::ALL.len() {
            assert_eq!(state.screen, UiScreen::LauncherClockEvents);
            assert_eq!(state.error, None);
            if control_value(&state, "launcher.settings.clock.marquee.next") == Some("Text ribbon")
            {
                break;
            }
            state = harness.activate_guarded("launcher.settings.clock.marquee.next", &state);
        }
        assert_eq!(
            control_value(&state, "launcher.settings.clock.marquee.next"),
            Some("Text ribbon")
        );
        harness.capture_screenshot("clock-marquee-launcher.png");
        harness.activate_guarded("launcher.settings.start", &state);
        let gameplay = harness.wait_clock_screen(UiScreen::Gameplay, state.revision);
        let initial = harness.clock_state();
        assert!(initial.settings.events.marquee);
        assert_eq!(
            initial.settings.marquee_preset,
            ClockMarqueePreset::TextRibbon
        );
        harness.clock_trigger_event(&initial, ClockEventKind::Marquee);
        let running = harness.clock_wait(&initial, "presenting", 1, 180);
        assert_eq!(running.event_kind, Some(ClockEventKind::Marquee));
        assert_eq!((running.body_count, running.collider_count), (0, 0));
        let marquee = running.marquee.unwrap();
        assert!(marquee.scrolling && marquee.waving);
        assert_eq!(marquee.content, "SPACE WARS");
        harness.capture_screenshot("clock-marquee-ribbon.png");
        harness.open_clock_settings(&gameplay, UiScreen::PauseClock);
        let paused = harness.clock_state();
        harness.assert_clock_stays_paused(&paused);
        assert_eq!(harness.clock_state().marquee, paused.marquee);
        let updated = harness.clock_message(&paused, "Hello, pi!");
        assert_eq!(updated.settings.marquee_message.as_str(), "HELLO, PI!");
        assert_eq!(updated.marquee, paused.marquee);
        assert_eq!(updated.phase_tick, paused.phase_tick);
        assert_eq!(updated.simulation_tick, paused.simulation_tick);
        // Read a fresh UI snapshot: settings acknowledgement may briefly disable
        // controls and therefore legitimately change its revision.
        let page = harness.state();
        let page = harness.activate_guarded("pause.clock.events", &page);
        let page = harness.change_clock_setting("pause.clock.marquee.next", "Text spin", &page);
        let configured = harness.clock_state();
        assert_eq!(
            configured.marquee.unwrap().preset,
            ClockMarqueePreset::TextRibbon
        );
        assert_eq!(
            configured.settings.marquee_preset,
            ClockMarqueePreset::TextSpin
        );
        assert_eq!(configured.phase_tick, paused.phase_tick);
        harness.capture_screenshot("clock-marquee-controls.png");
        harness.activate_guarded("pause.clock.marquee.play", &page);
        let gameplay = harness.wait_clock_screen(UiScreen::Gameplay, page.revision);
        let spinning = harness.clock_wait(&initial, "presenting", 2, 150);
        let content = spinning.marquee.unwrap();
        assert_eq!(content.preset, ClockMarqueePreset::TextSpin);
        assert_eq!(content.content, "HELLO, PI!");
        harness.capture_screenshot("clock-marquee-spin.png");
        let idle = harness.clock_wait(&initial, "idle", 2, 0);
        assert!(idle.marquee.is_none());
        assert_eq!(idle.next_event_tick, None);
        assert_eq!((idle.body_count, idle.collider_count), (0, 0));
        harness.capture_screenshot("clock-marquee-recovered.png");
        let page = harness.open_clock_settings(&gameplay, UiScreen::PauseClockEvents);
        // After Text spin come Off and Random. The live helper advances once
        // and waits for the settings acknowledgement before returning.
        let page = harness.change_clock_setting("pause.clock.marquee.next", "Off", &page);
        let page = harness.change_clock_setting("pause.clock.marquee.next", "Random", &page);
        assert_eq!(
            harness.clock_state().settings.marquee_preset,
            ClockMarqueePreset::Random
        );
        harness.capture_screenshot("clock-marquee-random-controls.png");
        harness.activate_guarded("pause.clock.marquee.play", &page);
        let gameplay = harness.wait_clock_screen(UiScreen::Gameplay, page.revision);
        let preview = harness.clock_wait(&idle, "presenting", idle.event_id + 1, 90);
        assert_eq!(preview.event_kind, Some(ClockEventKind::Marquee));
        assert_eq!(preview.settings.marquee_preset, ClockMarqueePreset::Random);
        let preview_preset = preview.marquee.as_ref().unwrap().preset;
        assert!(ClockMarqueePreset::CONCRETE.contains(&preview_preset));
        assert_eq!((preview.body_count, preview.collider_count), (0, 0));
        harness.capture_screenshot("clock-marquee-random-preview.png");
        // Play admits an event itself. Finish it before issuing
        // another trigger with the idle event id and scenario revision.
        let mut baseline = harness.clock_wait(&preview, "idle", preview.event_id, 0);
        assert!(baseline.marquee.is_none());
        assert_eq!(baseline.next_event_tick, None);
        assert_eq!((baseline.body_count, baseline.collider_count), (0, 0));
        let mut choices = vec![preview_preset];
        for _ in 0..8 {
            assert!(baseline.can_trigger);
            assert!(!baseline.trigger_pending && !baseline.settings_pending);
            assert_eq!(baseline.settings.marquee_preset, ClockMarqueePreset::Random);
            harness.clock_trigger_event(&baseline, ClockEventKind::Marquee);
            let running = harness.clock_wait(&baseline, "presenting", baseline.event_id + 1, 90);
            assert_eq!(running.settings.marquee_preset, ClockMarqueePreset::Random);
            let preset = running.marquee.as_ref().unwrap().preset;
            assert!(ClockMarqueePreset::CONCRETE.contains(&preset));
            choices.push(preset);
            baseline = harness.clock_wait(&baseline, "idle", running.event_id, 0);
            assert!(baseline.marquee.is_none());
            assert_eq!(baseline.next_event_tick, None);
            assert_eq!((baseline.body_count, baseline.collider_count), (0, 0));
        }
        assert!(choices.iter().any(|preset| *preset != choices[0]));
        let configured = harness.clock_state();

        harness.pause_guarded(&gameplay);
        let menu = harness.wait_clock_screen(UiScreen::PauseMain, gameplay.revision);
        harness.clock_more("pause.restart", &menu);
        let gameplay = harness.wait_clock_screen(UiScreen::Gameplay, menu.revision);
        let restarted = harness.clock_state();
        assert_eq!(restarted.settings, configured.settings);
        assert!(restarted.marquee.is_none());
        harness.pause_guarded(&gameplay);
        let menu = harness.wait_clock_screen(UiScreen::PauseMain, gameplay.revision);
        harness.clock_more("pause.return-to-launcher", &menu);
        let launcher = harness.wait_clock_screen(UiScreen::LauncherMain, menu.revision);
        harness.activate_guarded("launcher.start", &launcher);
        harness.wait_clock_screen(UiScreen::Gameplay, launcher.revision);
        assert_eq!(harness.clock_state().settings, configured.settings);
        let saved: engine_common::Settings = toml::from_str(
            &fs::read_to_string(harness.run_path().join("config/settings.toml")).unwrap(),
        )
        .unwrap();
        assert_eq!(saved.clock, configured.settings);
    });
}

#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn rain_settings_preview_pause_cleanup_and_persistence() {
    use engine_common::{ClockFloorMode, ClockRainAmount};
    run_functional_test("clock-rain", |harness| {
        let state = harness.wait_until_ready();
        let state = harness.activate_until_scenario("clock", state);
        let state = harness.activate_guarded("launcher.settings", &state);
        let mut state = harness
            .activate_launcher_clock("launcher.settings.clock.event-profile.previous", &state);
        for _ in 0..3 {
            state = harness.activate_launcher_clock("launcher.settings.clock.rain.next", &state);
        }
        assert_eq!(
            control_value(&state, "launcher.settings.clock.rain.next"),
            Some("Heavy")
        );
        harness.capture_screenshot("clock-rain-launcher.png");
        harness.activate_guarded("launcher.settings.start", &state);
        let gameplay = harness.wait_clock_screen(UiScreen::Gameplay, state.revision);
        let initial = harness.clock_state();
        assert_eq!(initial.settings.rain_amount, ClockRainAmount::Heavy);
        assert_eq!(initial.floor, ClockFloorMode::Closed);
        assert_eq!(
            initial
                .events
                .iter()
                .map(|event| event.kind)
                .collect::<Vec<_>>(),
            ClockEventKind::ALL
        );
        harness.clock_trigger_event(&initial, ClockEventKind::Rain);
        let raining = harness.clock_wait(&initial, "raining", 1, 300);
        assert_eq!(raining.floor, ClockFloorMode::EventOwned);
        assert!(raining.rain.unwrap().injected_microunits > 0);
        harness.capture_screenshot("clock-rain-shower.png");
        let page = harness.open_clock_settings(&gameplay, UiScreen::PauseClock);
        let page = harness.activate_guarded("pause.clock.events", &page);
        let paused = harness.clock_state();
        harness.assert_clock_stays_paused(&paused);
        let page = harness.change_clock_setting("pause.clock.rain.next", "Off", &page);
        let configured = harness.clock_state();
        assert!(!configured.settings.events.rain);
        assert_eq!(configured.settings.rain_amount, ClockRainAmount::Heavy);
        assert_eq!(configured.rain, paused.rain);
        assert_eq!(configured.floor, ClockFloorMode::EventOwned);
        harness.capture_screenshot("clock-rain-controls.png");
        harness.press_guarded(UiAction::Start, &page);
        let gameplay = harness.wait_clock_screen(UiScreen::Gameplay, page.revision);
        harness.clock_wait(&initial, "raining", 1, 720);
        harness.capture_screenshot("clock-rain-floating.png");
        let recovered = harness.clock_wait(&initial, "idle", 1, 0);
        assert!(recovered.rain.is_none());
        assert_eq!(recovered.floor, ClockFloorMode::Closed);
        assert_eq!((recovered.body_count, recovered.collider_count), (0, 0));
        assert_eq!(recovered.next_event_tick, None);
        let page = harness.open_clock_settings(&gameplay, UiScreen::PauseClockEvents);
        // Explicit preview still works when Rain is disabled.
        harness.activate_guarded("pause.clock.rain.play", &page);
        let gameplay = harness.wait_clock_screen(UiScreen::Gameplay, page.revision);
        let preview = harness.clock_wait(&initial, "raining", 2, 1);
        assert_eq!(preview.rain.unwrap().amount, ClockRainAmount::Heavy);
        assert_eq!(preview.floor, ClockFloorMode::EventOwned);
        harness.pause_guarded(&gameplay);
        let menu = harness.wait_clock_screen(UiScreen::PauseMain, gameplay.revision);
        harness.clock_more("pause.restart", &menu);
        let gameplay = harness.wait_clock_screen(UiScreen::Gameplay, menu.revision);
        let restarted = harness.clock_state();
        assert!(restarted.rain.is_none());
        assert_eq!(restarted.floor, ClockFloorMode::Closed);
        assert_eq!(restarted.settings, configured.settings);
        assert_eq!((restarted.body_count, restarted.collider_count), (0, 0));
        // Restart keeps Settings where Rain's Play left them.
        let page = harness.open_clock_settings(&gameplay, UiScreen::PauseClockEvents);
        assert_eq!(page.selected_control.as_deref(), Some("pause.clock.rain"));
        let menu = harness.leave_clock_controls(&page);
        harness.clock_more("pause.return-to-launcher", &menu);
        let launcher = harness.wait_clock_screen(UiScreen::LauncherMain, menu.revision);
        harness.activate_guarded("launcher.start", &launcher);
        let gameplay = harness.wait_clock_screen(UiScreen::Gameplay, launcher.revision);
        assert_eq!(harness.clock_state().settings, configured.settings);
        let saved: engine_common::Settings = toml::from_str(
            &fs::read_to_string(harness.run_path().join("config/settings.toml")).unwrap(),
        )
        .unwrap();
        assert_eq!(saved.clock, configured.settings);
        // A new launch starts Settings on their top page.
        harness.open_clock_settings(&gameplay, UiScreen::PauseClock);
    });
}

#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn marquee_message_guards_validation_and_save_failure_retry() {
    run_functional_test("clock-message", |harness| {
        let state = harness.wait_until_ready();
        let state = harness.activate_until_scenario("clock", state);
        harness.activate_guarded("launcher.start", &state);
        let gameplay = harness.wait_clock_screen(UiScreen::Gameplay, state.revision);
        let initial = harness.clock_state();
        let request = ClockMessageRequest::new(&initial, "HELLO!".parse().unwrap());
        let Err(ControlClientError::Failure(failure)) = harness
            .client
            .clock_message_before(&request, request_deadline())
        else {
            panic!("running Clock must reject settings changes")
        };
        assert_eq!(failure.code, ControlFailureCode::WrongScreen);
        assert_eq!(harness.clock_state().settings, initial.settings);
        harness.pause_guarded(&gameplay);
        harness.wait_clock_screen(UiScreen::PauseMain, gameplay.revision);
        let paused = harness.clock_state();
        for stale in [
            ClockMessageRequest {
                expected_scenario_revision: initial.scenario_revision + 1,
                ..request.clone()
            },
            ClockMessageRequest {
                expected_message: "STALE".parse().unwrap(),
                ..request.clone()
            },
        ] {
            let Err(ControlClientError::Failure(failure)) = harness
                .client
                .clock_message_before(&stale, request_deadline())
            else {
                panic!("stale guard must fail")
            };
            assert_eq!(failure.code, ControlFailureCode::StaleRevision);
            assert_eq!(failure.current_clock_state.as_ref(), Some(&paused));
        }
        for invalid in ["", "é", "A\nB", &"A".repeat(33)] {
            let mut value = serde_json::to_value(&request).unwrap();
            value["message"] = invalid.into();
            let Err(ControlClientError::Failure(failure)) = harness
                .client
                .request_before(&format!("clock message\n{value}\n"), request_deadline())
            else {
                panic!("invalid message must fail")
            };
            assert_eq!(failure.code, ControlFailureCode::InvalidRequest);
        }
        assert_eq!(harness.clock_state(), paused);

        // An owned, empty directory at the destination forces persistence to fail
        // even when tests run as root. No permissions or timing assumptions.
        let path = harness.run_path().join("config/settings.toml");
        let backup = harness.run_path().join("config/settings-before-error.toml");
        fs::rename(&path, &backup).unwrap();
        fs::create_dir(&path).unwrap();
        let result = harness
            .client
            .clock_message_before(&request, request_deadline());
        harness.require_clock("clock message before forced save failure", result);
        let Err(ControlClientError::Failure(failure)) = harness
            .client
            .wait_for_clock_message(&request, TRANSITION_TIMEOUT)
        else {
            panic!("save failure must be reported")
        };
        assert_eq!(failure.code, ControlFailureCode::ActionUnavailable);
        let failed = failure.current_clock_state.unwrap();
        assert_eq!(failed.settings.marquee_message, request.message);
        assert!(failed.settings_error.is_some());
        assert_eq!(failed.simulation_tick, paused.simulation_tick);
        fs::remove_dir(&path).unwrap();
        fs::rename(&backup, &path).unwrap();
        // Retrying the SAME effective value must actually retry the disk write.
        let saved = harness.clock_message(&failed, request.message.as_str());
        assert!(saved.settings_error.is_none());
        let persisted: engine_common::Settings =
            toml::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(persisted.clock, saved.settings);
        let menu = harness.state();
        assert_eq!(menu.screen, UiScreen::PauseMain);
        harness.clock_more("pause.return-to-launcher", &menu);
        harness.wait_clock_screen(UiScreen::LauncherMain, menu.revision);
        let Err(ControlClientError::Failure(failure)) = harness
            .client
            .clock_message_before(&request, request_deadline())
        else {
            panic!("inactive Clock must reject settings changes")
        };
        assert_eq!(failure.code, ControlFailureCode::ControlUnavailable);
    });
}

/// Every event appears once, visitors stay under Invite, and Back comes last.
fn event_controls(page: &UiState) -> Vec<&str> {
    use scenario_clock::{ActivityGroup, ClockActivity};
    let mut expected: BTreeSet<_> = ClockEventKind::ALL
        .into_iter()
        .filter(|&kind| ClockActivity::Event(kind).group() == ActivityGroup::Events)
        .map(|kind| format!("pause.events.{}", kind.as_str()))
        .collect();
    let mut ids = control_ids(page);
    assert_eq!(ids.pop(), Some("pause.events.back"));
    for &id in &ids {
        assert!(expected.remove(id), "unexpected or repeated event {id}");
    }
    assert!(expected.is_empty(), "missing events {expected:?}");
    ids
}

/// The pause menu's activity pages, through the real client: Invite, Play as
/// for each seat, and Events, by control ID, by the menu's keys and by each
/// player's controller. A choice the Clock makes closes the menu; one it
/// refuses leaves the menu open with the Clock's reason, however often it's
/// asked, and the scene as it was. No choice changes the saved settings.
#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn activity_pages_invite_play_and_start_events_through_the_real_client() {
    use spacewars_control::InputButton::{Down, Right, South, Up};
    // With the events off, so that only the menu brings anything in.
    let mut settings = engine_common::Settings::default();
    settings.launch.scenario = "clock".into();
    settings.clock.event_profile = engine_common::ClockEventProfile::Off;
    run_functional_test_with_settings(
        "clock-activity-pages",
        "winit-software",
        4242,
        Some(settings),
        |h| {
            let initial = start_clock(h);
            assert!(initial.crow.is_none() && initial.player_duck.is_none());

            // Invite › Crow: the crow comes, and play resumes.
            let gameplay = h.state();
            let requested = h.pause_guarded(&gameplay);
            let menu = h.wait_clock_screen(UiScreen::PauseMain, requested.revision);
            let invite = h.activate_guarded("pause.invite", &menu);
            assert_eq!(invite.screen, UiScreen::PauseInvite);
            assert_eq!(
                control_ids(&invite),
                [
                    "pause.invite.duck",
                    "pause.invite.crow",
                    "pause.invite.spider",
                    "pause.invite.chess",
                    "pause.invite.back"
                ]
            );
            assert_eq!(control_value(&invite, "pause.invite.crow"), Some("Invite"));
            h.activate_guarded("pause.invite.crow", &invite);
            h.wait_clock_screen(UiScreen::Gameplay, invite.revision);
            let visited =
                h.clock_until("the crow", TRANSITION_TIMEOUT, |state| state.crow.is_some());

            // The crow's row now says it can't come, and each ask leaves
            // the menu open with the Clock's reason and the crow as it was.
            let gameplay = h.state();
            h.activate_guarded("gameplay.clock-controls", &gameplay);
            let menu = h.wait_clock_screen(UiScreen::PauseMain, gameplay.revision);
            let mut invite = h.activate_guarded("pause.invite", &menu);
            assert_eq!(control_value(&invite, "pause.invite.crow"), Some("Busy"));
            for _ in 0..2 {
                h.activate_guarded("pause.invite.crow", &invite);
                invite = h.clock_play_refused("Crow is already visiting");
                assert_eq!(
                    (invite.screen, invite.paused),
                    (UiScreen::PauseInvite, true)
                );
            }
            let paused = h.clock_state();
            assert_eq!(
                paused.crow.as_ref().unwrap().visit_id,
                visited.crow.as_ref().unwrap().visit_id
            );
            assert!(!paused.trigger_pending);

            // By the menu's keys, Back and up a row to Play as, which is for
            // Player 1. Player 2's controller turns it to Player 2's seat, and
            // their duck comes in beside the crow.
            let menu = h.press_guarded(UiAction::Back, &invite);
            assert_eq!(menu.selected_control.as_deref(), Some("pause.invite"));
            let menu = h.press_guarded(UiAction::Up, &menu);
            let play = h.press_guarded(UiAction::Confirm, &menu);
            assert_eq!(play.screen, UiScreen::PausePlay);
            assert_eq!(
                control_ids(&play),
                [
                    "pause.play.seat.previous",
                    "pause.play.seat.next",
                    "pause.play.duck",
                    "pause.play.back"
                ]
            );
            assert_eq!(
                control_value(&play, "pause.play.seat.next"),
                Some("Player 1")
            );
            let play = seat_press(h, 2, Right, &play);
            assert_eq!(
                control_value(&play, "pause.play.seat.next"),
                Some("Player 2")
            );
            assert_eq!(control_value(&play, "pause.play.duck"), Some("Join"));
            let play = seat_press(h, 2, Down, &play);
            assert_eq!(play.selected_control.as_deref(), Some("pause.play.duck"));
            seat_press(h, 2, South, &play);
            h.wait_clock_screen(UiScreen::Gameplay, play.revision);
            h.clock_until("Player 2's duck", TRANSITION_TIMEOUT, |state| {
                state
                    .player_duck
                    .as_ref()
                    .is_some_and(|duck| duck.player == 2)
            });

            // The next pause opens Play as for Player 1, whose duck the
            // Clock refuses while Player 2 plays it, with no Stop playing.
            let gameplay = h.state();
            let requested = h.pause_guarded(&gameplay);
            let menu = h.wait_clock_screen(UiScreen::PauseMain, requested.revision);
            let play = h.activate_guarded("pause.play", &menu);
            assert_eq!(
                control_value(&play, "pause.play.seat.next"),
                Some("Player 1")
            );
            assert_eq!(control_value(&play, "pause.play.duck"), Some("Busy"));
            assert!(!control_ids(&play).contains(&"pause.play.stop"));
            h.activate_guarded("pause.play.duck", &play);
            let play = h.clock_play_refused("Player 2 is playing the duck");
            assert_eq!(h.clock_state().player_duck.unwrap().player, 2);

            // Player 1's controller turns to Player 2's seat, which plays the
            // duck and can stop, and stops it.
            let play = seat_press(h, 1, Up, &play);
            let play = seat_press(h, 1, Right, &play);
            assert_eq!(
                control_value(&play, "pause.play.seat.next"),
                Some("Player 2")
            );
            assert_eq!(control_value(&play, "pause.play.duck"), Some("Playing"));
            assert_eq!(control_value(&play, "pause.play.stop"), Some("Duck"));
            let play = seat_press(h, 1, Down, &play);
            let play = seat_press(h, 1, Down, &play);
            assert_eq!(play.selected_control.as_deref(), Some("pause.play.stop"));
            seat_press(h, 1, South, &play);
            h.wait_clock_screen(UiScreen::Gameplay, play.revision);
            h.clock_until("the duck's departure", Duration::from_secs(45), |state| {
                state.player_duck.is_none()
            });

            // On a fresh scene, Events › Rain: the rain falls, and then its
            // row starts it over, and the others would replace it.
            let gameplay = h.state();
            let requested = h.pause_guarded(&gameplay);
            let menu = h.wait_clock_screen(UiScreen::PauseMain, requested.revision);
            h.clock_more("pause.restart", &menu);
            h.wait_clock_screen(UiScreen::Gameplay, menu.revision);
            let restarted = h.clock_state();
            assert_ne!(restarted.scenario_revision, initial.scenario_revision);
            let gameplay = h.state();
            let requested = h.pause_guarded(&gameplay);
            let menu = h.wait_clock_screen(UiScreen::PauseMain, requested.revision);
            let events = h.activate_guarded("pause.events", &menu);
            assert_eq!(events.screen, UiScreen::PauseEvents);
            let ids = event_controls(&events);
            assert_eq!(
                control_value(&events, "pause.events.counting-sheep"),
                Some("Start")
            );
            assert_eq!(control_value(&events, "pause.events.life"), Some("Start"));
            assert_eq!(
                control_value(&events, "pause.events.calendar"),
                Some("Start")
            );
            assert_eq!(control_value(&events, "pause.events.snow"), Some("Start"));
            assert_eq!(
                control_value(&events, "pause.events.evergreen"),
                Some("Start")
            );
            assert_eq!(control_value(&events, "pause.events.santa"), Some("Start"));
            assert_eq!(
                control_value(&events, "pause.events.new-year"),
                Some("Start")
            );
            assert!(ids.contains(&"pause.events.rain") && !ids.contains(&"pause.events.crow"));
            assert_eq!(control_value(&events, "pause.events.rain"), Some("Start"));
            h.activate_guarded("pause.events.rain", &events);
            h.wait_clock_screen(UiScreen::Gameplay, events.revision);
            h.clock_until("the rain", TRANSITION_TIMEOUT, |state| {
                state.event_kind == Some(ClockEventKind::Rain)
            });
            let gameplay = h.state();
            let requested = h.pause_guarded(&gameplay);
            let menu = h.wait_clock_screen(UiScreen::PauseMain, requested.revision);
            let events = h.activate_guarded("pause.events", &menu);
            assert_eq!(
                control_value(&events, "pause.events.rain"),
                Some("Starts over")
            );
            assert_eq!(
                control_value(&events, "pause.events.falling"),
                Some("Replaces Rain")
            );
            let events = refuse(
                h,
                &events,
                "pause.events.calendar",
                "Busy",
                "Calendar waits for a quiet room",
            );
            let menu = h.activate_guarded("pause.events.back", &events);
            assert_eq!(menu.selected_control.as_deref(), Some("pause.events"));
            h.activate_guarded("pause.resume", &menu);
            h.wait_clock_screen(UiScreen::Gameplay, menu.revision);
            let resumed = h.clock_state();
            assert_eq!(resumed.event_kind, Some(ClockEventKind::Rain));
            assert_eq!(resumed.settings, initial.settings);
        },
    );
}

/// Presses `button` on `player`'s controller for a moment, from `state`, and
/// returns the state once it is let go.
fn seat_press(
    h: &mut FunctionalHarness,
    player: u8,
    button: spacewars_control::InputButton,
    state: &UiState,
) -> UiState {
    let mut request = spacewars_control::InputPressRequest::new(state, button);
    request.player = player;
    request.hold_ms = 100;
    let result = h
        .client
        .input_press_before(&request, request_deadline())
        .unwrap();
    h.history
        .push(json!({"command":"input press","request":request,"result":result}));
    result.state
}

/// The Clock's pause menu through the real client, drawn by the software
/// renderer and by the GPU's. On the first page and each page it opens but
/// Settings, Down steps the focus through the rows in the order the control
/// API lists them, and round to the first again. The row the control API
/// selects is drawn lit, in the same place through both backends. The window
/// opens at the desktop's size: the cabinets' sizes are drawn and tapped in
/// `ui_render_tests::clock_pause_rows_take_taps_where_they_are_drawn_at_each_size`.
#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn activity_menu_draws_what_it_lists_through_both_backends() {
    let mut drawn = BTreeMap::new();
    for (name, backend) in [
        ("clock-menu-software", "winit-software"),
        ("clock-menu-gpu", "winit-femtovg"),
    ] {
        let mut settings = engine_common::Settings::default();
        settings.launch.scenario = "clock".into();
        settings.clock.event_profile = engine_common::ClockEventProfile::Off;
        settings.audio.muted = true;
        run_functional_test_with_settings(name, backend, 4242, Some(settings), |h| {
            start_clock(h);
            let gameplay = h.state();
            let requested = h.pause_guarded(&gameplay);
            let mut menu = h.wait_clock_screen(UiScreen::PauseMain, requested.revision);
            for open in [
                None,
                Some("pause.play"),
                Some("pause.invite"),
                Some("pause.events"),
                Some("pause.more"),
            ] {
                let mut state = match open {
                    Some(id) => h.activate_guarded(id, &menu),
                    None => menu.clone(),
                };
                let screen = state.screen;
                // Each row once: a choice's ‹ and › are one row.
                let mut rows: Vec<String> = Vec::new();
                for control in &state.controls {
                    let row = control
                        .id
                        .strip_suffix(".previous")
                        .or_else(|| control.id.strip_suffix(".next"))
                        .unwrap_or(&control.id);
                    if rows.last().map(String::as_str) != Some(row) {
                        rows.push(row.to_owned());
                    }
                }
                for (step, row) in rows.iter().enumerate() {
                    assert_eq!(
                        state.selected_control.as_deref(),
                        Some(row.as_str()),
                        "{name}: {screen}, step {step}"
                    );
                    let shot = h.capture_screenshot(&format!("{screen}-{step}.png"));
                    let lit =
                        lit_rows(&shot).unwrap_or_else(|| panic!("{name}: {row} isn't drawn lit"));
                    let first = *drawn.entry(row.clone()).or_insert(lit);
                    assert!(
                        first.0.abs_diff(lit.0) <= 3 && first.1.abs_diff(lit.1) <= 3,
                        "{name}: {row} is lit from line {} to {}, and through the software renderer from {} to {}",
                        lit.0,
                        lit.1,
                        first.0,
                        first.1
                    );
                    state = h.press_guarded(UiAction::Down, &state);
                }
                assert_eq!(
                    state.selected_control.as_deref(),
                    Some(rows[0].as_str()),
                    "{name}: {screen} goes round"
                );
                menu = match open {
                    Some(id) => {
                        let back = h.press_guarded(UiAction::Back, &state);
                        assert_eq!(back.screen, UiScreen::PauseMain);
                        assert_eq!(back.selected_control.as_deref(), Some(id));
                        back
                    }
                    None => state,
                };
            }
        });
    }
}

/// The lines that the focused row's lit border spans in the picture at
/// `path`: its only long straight runs of that color, give or take the little
/// that a GPU's blending changes it.
fn lit_rows(path: &Path) -> Option<(usize, usize)> {
    let mut reader = png::Decoder::new(std::io::BufReader::new(File::open(path).unwrap()))
        .read_info()
        .unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    let lit = |pixel: &[u8]| {
        pixel[0].abs_diff(0x80) <= 12
            && pixel[1].abs_diff(0xd8) <= 12
            && pixel[2].abs_diff(0xff) <= 12
    };
    let mut rows = None;
    for (y, line) in pixels[..info.buffer_size()]
        .chunks_exact(info.width as usize * 4)
        .enumerate()
    {
        let (mut run, mut longest) = (0, 0);
        for pixel in line.chunks_exact(4) {
            run = if lit(pixel) { run + 1 } else { 0 };
            longest = longest.max(run);
        }
        if longest >= 200 {
            rows = Some(rows.map_or((y, y), |(top, _)| (top, y)));
        }
    }
    rows
}

/// From play, opens the Clock's menu as C does, and `page` on it. There,
/// presses each of `steps` and then `row`, which the Clock makes, and
/// returns once play has resumed.
fn choose_from_play(h: &mut FunctionalHarness, page: &str, steps: &[&str], row: &str) {
    let gameplay = h.state();
    assert_eq!(gameplay.screen, UiScreen::Gameplay);
    h.activate_guarded("gameplay.clock-controls", &gameplay);
    let menu = h.wait_clock_screen(UiScreen::PauseMain, gameplay.revision);
    let mut page = h.activate_guarded(page, &menu);
    for step in steps {
        page = h.activate_guarded(step, &page);
    }
    h.activate_guarded(row, &page);
    h.wait_clock_screen(UiScreen::Gameplay, page.revision);
}

/// From play, opens the Clock's menu as C does, and `page` on it.
fn open_from_play(h: &mut FunctionalHarness, page: &str) -> UiState {
    let gameplay = h.state();
    assert_eq!(gameplay.screen, UiScreen::Gameplay);
    h.activate_guarded("gameplay.clock-controls", &gameplay);
    let menu = h.wait_clock_screen(UiScreen::PauseMain, gameplay.revision);
    h.activate_guarded(page, &menu)
}

/// Backs out of `page` to the menu's first page, and resumes play.
fn resume_from(h: &mut FunctionalHarness, page: &UiState, back: &str) {
    let menu = h.activate_guarded(back, page);
    assert_eq!(menu.screen, UiScreen::PauseMain);
    h.activate_guarded("pause.resume", &menu);
    h.wait_clock_screen(UiScreen::Gameplay, menu.revision);
}

/// The pause menu holds the Clock still however long it is open (#411).
/// With the rain falling, the crow visiting and Player 2's duck in, each
/// brought by the menu, Start's pause opens the menu. For three seconds it
/// is browsed through Settings and every page, by control ID and by both
/// players' controllers, and nothing in the scene moves: no tick, no phase,
/// no visitor's age, no digit. Resumed, the scene goes on from where it was
/// at the pace of play, without making up the time the menu was open.
#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn activity_menu_holds_the_scene_still_while_open_and_resumes_where_it_was() {
    use spacewars_control::InputButton::Down;
    let mut settings = engine_common::Settings::default();
    settings.launch.scenario = "clock".into();
    settings.clock.event_profile = engine_common::ClockEventProfile::Off;
    run_functional_test_with_settings(
        "clock-menu-still",
        "winit-software",
        4242,
        Some(settings),
        |h| {
            start_clock(h);
            choose_from_play(h, "pause.events", &[], "pause.events.rain");
            h.clock_until("the rain", TRANSITION_TIMEOUT, |state| {
                state.event_kind == Some(ClockEventKind::Rain)
            });
            choose_from_play(h, "pause.invite", &[], "pause.invite.crow");
            h.clock_until("the crow", TRANSITION_TIMEOUT, |state| state.crow.is_some());
            choose_from_play(
                h,
                "pause.play",
                &["pause.play.seat.next"],
                "pause.play.duck",
            );
            h.clock_until("Player 2's duck", TRANSITION_TIMEOUT, |state| {
                state
                    .player_duck
                    .as_ref()
                    .is_some_and(|duck| duck.player == 2)
            });

            // Start's pause opens the menu, and the scene stops where it is.
            let gameplay = h.state();
            let requested = h.pause_guarded(&gameplay);
            let opened = Instant::now();
            let mut menu = h.wait_clock_screen(UiScreen::PauseMain, requested.revision);
            let paused = h.clock_state();
            assert!(paused.paused);
            assert_eq!(paused.event_kind, Some(ClockEventKind::Rain));
            let crow = paused.crow.clone().expect("the crow");
            let duck = paused.player_duck.clone().expect("Player 2's duck");
            let still = |h: &mut FunctionalHarness, page: &str| {
                assert_eq!(h.clock_state(), paused, "the scene moved on {page}");
            };

            // Settings, as far as their Events page.
            let page = h.activate_guarded("pause.clock", &menu);
            let page = h.activate_guarded("pause.clock.events", &page);
            still(h, "Settings");
            menu = h.leave_clock_controls(&page);
            // Play as, for Player 2's seat and back to Player 1's.
            let play = h.activate_guarded("pause.play", &menu);
            let play = h.activate_guarded("pause.play.seat.next", &play);
            assert_eq!(control_value(&play, "pause.play.duck"), Some("Playing"));
            let play = h.activate_guarded("pause.play.seat.previous", &play);
            still(h, "Play as");
            menu = h.activate_guarded("pause.play.back", &play);
            // Every row of Invite by Player 2's controller, and of Events by
            // Player 1's.
            for (page, player) in [("pause.invite", 2), ("pause.events", 1)] {
                let mut rows = h.activate_guarded(page, &menu);
                for _ in 0..control_ids(&rows).len() {
                    rows = seat_press(h, player, Down, &rows);
                }
                still(h, page);
                menu = h.activate_guarded(&format!("{page}.back"), &rows);
            }
            let more = h.activate_guarded("pause.more", &menu);
            still(h, "More");
            menu = h.activate_guarded("pause.more.back", &more);
            // However long the menu stays open.
            while opened.elapsed() < Duration::from_secs(3) {
                h.assert_clock_paused_state_unchanged(&paused);
            }

            // Resumed, the scene goes on where it was, at the pace of play:
            // 60 ticks a second, and none for the time the menu was open.
            let resumed = Instant::now();
            h.activate_guarded("pause.resume", &menu);
            h.wait_clock_screen(UiScreen::Gameplay, menu.revision);
            for wait in [Duration::ZERO, Duration::from_secs(1)] {
                thread::sleep(wait);
                let state = h.clock_state();
                let ticks = state.simulation_tick - paused.simulation_tick;
                let most = (resumed.elapsed().as_secs_f64() * 72.0) as u64 + 6;
                assert!(
                    !state.paused && ticks <= most,
                    "{ticks} ticks in {:?} of play",
                    resumed.elapsed()
                );
                assert_eq!(
                    (state.event_kind, state.event_id, &state.phase),
                    (paused.event_kind, paused.event_id, &paused.phase)
                );
                assert!(
                    (paused.phase_tick..=paused.phase_tick + ticks).contains(&state.phase_tick)
                );
                let now = state.crow.as_ref().expect("the same crow");
                assert_eq!(now.visit_id, crow.visit_id);
                assert!((crow.age_ticks..=crow.age_ticks + ticks).contains(&now.age_ticks));
                let now = state.player_duck.as_ref().expect("the same duck");
                assert_eq!((now.session_id, now.player), (duck.session_id, 2));
            }
            assert_eq!(h.clock_state().settings, paused.settings);
        },
    );
}

/// Every choice the activity menu offers, through the real client (#411).
/// Invite › Duck brings the visiting duck in, and Play as › Duck takes it
/// over for Player 1: the same duck, on its course. While Player 1 plays it,
/// Invite's Duck and Events' Tanks are busy. Resume leaves the duck in
/// Player 1's hands, and Stop playing lets it go. Then each event is chosen
/// in turn, Tanks last, and each starts in place of the one before, as its
/// row says. While Tanks holds the arena, the visitors and the duck are
/// busy, and an event still replaces it. A busy row leaves the menu open
/// with the Clock's reason and the scene as it was. No choice moves a saved
/// switch.
#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn activity_menu_makes_every_choice_it_offers_through_the_real_client() {
    let mut settings = engine_common::Settings::default();
    settings.launch.scenario = "clock".into();
    settings.clock.event_profile = engine_common::ClockEventProfile::Off;
    run_functional_test_with_settings(
        "clock-menu-choices",
        "winit-software",
        4242,
        Some(settings),
        |h| {
            let initial = start_clock(h);
            choose_from_play(h, "pause.events", &[], "pause.events.calendar");
            let shown = h.clock_until("Calendar presenting", TRANSITION_TIMEOUT, |state| {
                state
                    .calendar
                    .as_ref()
                    .is_some_and(|c| c.phase == "presenting")
            });
            assert_eq!(shown.event_id, initial.event_id + 1);
            assert_eq!(shown.settings, initial.settings);
            assert_eq!(Some(shown.calendar.unwrap().date), shown.date);
            h.capture_screenshot("clock-calendar.png");
            let events = open_from_play(h, "pause.events");
            let held = h.clock_state().calendar.unwrap();
            let events = refuse(
                h,
                &events,
                "pause.events.calendar",
                "Busy",
                "Calendar is showing. Use Next to return to Clock.",
            );
            assert_eq!(h.clock_state().calendar.unwrap().ticks, held.ticks);
            assert_eq!(
                control_value(&events, "pause.events.rain"),
                Some("Replaces Calendar")
            );
            h.activate_guarded("pause.events.rain", &events);
            h.wait_clock_screen(UiScreen::Gameplay, events.revision);
            let rain = h.clock_state();
            assert!(rain.calendar.is_none());
            assert_eq!(rain.event_kind, Some(ClockEventKind::Rain));
            assert_eq!(rain.event_id, shown.event_id + 1);
            let play = h.state();
            let menu = h.pause_guarded(&play);
            let menu = h.wait_clock_screen(UiScreen::PauseMain, menu.revision);
            h.clock_more("pause.restart", &menu);
            h.wait_clock_screen(UiScreen::Gameplay, menu.revision);
            let first = h.clock_state();
            choose_from_play(h, "pause.events", &[], "pause.events.life");
            let life = h.clock_until("Life evolving", TRANSITION_TIMEOUT, |state| {
                state.life.is_some_and(|life| life.generation > 0)
            });
            assert_eq!(life.event_id, first.event_id + 1);
            assert_eq!(life.settings, first.settings);
            h.capture_screenshot("clock-life.png");
            let events = open_from_play(h, "pause.events");
            let held = h.clock_state().life.unwrap();
            let events = refuse(
                h,
                &events,
                "pause.events.rain",
                "Busy",
                "Game of Life is running. Use Next to return to Clock.",
            );
            assert_eq!(h.clock_state().life, Some(held));
            let menu = h.activate_guarded("pause.events.back", &events);
            h.clock_more("pause.restart", &menu);
            h.wait_clock_screen(UiScreen::Gameplay, menu.revision);
            let initial = h.clock_state();
            assert!(initial.life.is_none());
            choose_from_play(h, "pause.events", &[], "pause.events.counting-sheep");
            let visit = h.clock_until("first sheep across", Duration::from_secs(20), |state| {
                state
                    .counting_sheep
                    .as_ref()
                    .is_some_and(|s| s.crossed == 1)
            });
            assert_eq!(visit.event_id, initial.event_id + 1);
            assert_eq!(visit.settings, initial.settings);
            h.capture_screenshot("clock-counting-sheep.png");
            let events = open_from_play(h, "pause.events");
            let held = h.clock_state();
            let events = refuse(
                h,
                &events,
                "pause.events.counting-sheep",
                "Busy",
                "Counting Sheep is running. Use Next to return to Clock.",
            );
            assert_eq!(h.clock_state().counting_sheep, held.counting_sheep);
            let menu = h.activate_guarded("pause.events.back", &events);
            h.clock_more("pause.restart", &menu);
            h.wait_clock_screen(UiScreen::Gameplay, menu.revision);
            let initial = h.clock_state();
            assert!(initial.counting_sheep.is_none());
            assert_eq!(initial.body_count, 0);
            // Invite › Duck: the visiting duck comes in, beside the event
            // slot.
            choose_from_play(h, "pause.invite", &[], "pause.invite.duck");
            let visiting = h.clock_until("the visiting duck", TRANSITION_TIMEOUT, |state| {
                state.duck.as_ref().is_some_and(|duck| duck.visit.is_some())
            });
            assert!(visiting.player_duck.is_none() && visiting.event_kind.is_none());

            // Play as › Duck takes it over for Player 1: the same duck, whose
            // visit goes on from where it was.
            let play = open_from_play(h, "pause.play");
            assert_eq!(
                control_value(&play, "pause.play.duck"),
                Some("Take control")
            );
            assert!(!control_ids(&play).contains(&"pause.play.stop"));
            h.activate_guarded("pause.play.duck", &play);
            h.wait_clock_screen(UiScreen::Gameplay, play.revision);
            let taken = h.clock_until("Player 1's duck", TRANSITION_TIMEOUT, |state| {
                state
                    .player_duck
                    .as_ref()
                    .is_some_and(|duck| duck.player == 1)
            });
            let visit = |duck: &engine_common::ClockDuckState| {
                let visit = duck.visit.as_ref().expect("the duck's visit");
                (duck.left_to_right, visit.tick)
            };
            let duck = taken.player_duck.as_ref().unwrap();
            let (way, tick) = visit(visiting.duck.as_ref().unwrap());
            let since = taken.simulation_tick - visiting.simulation_tick;
            assert_eq!(visit(&duck.duck), (way, tick + since));
            assert_eq!(taken.event_id, visiting.event_id);
            let session = duck.session_id;

            // While Player 1 plays it, the duck can't be invited, and Tanks
            // can't take its ground.
            let invite = open_from_play(h, "pause.invite");
            let why = "Player 1 is playing the duck";
            let invite = refuse(h, &invite, "pause.invite.duck", "Busy", why);
            let menu = h.activate_guarded("pause.invite.back", &invite);
            let events = h.activate_guarded("pause.events", &menu);
            let events = refuse(h, &events, "pause.events.tanks", "Busy", why);
            let menu = h.activate_guarded("pause.events.back", &events);
            // Resume leaves the duck in Player 1's hands.
            let play = h.activate_guarded("pause.play", &menu);
            assert_eq!(control_value(&play, "pause.play.duck"), Some("Playing"));
            assert_eq!(control_value(&play, "pause.play.stop"), Some("Duck"));
            resume_from(h, &play, "pause.play.back");
            thread::sleep(Duration::from_secs(1));
            let kept = h.clock_state();
            assert_eq!(
                kept.player_duck.map(|duck| (duck.session_id, duck.player)),
                Some((session, 1))
            );
            // Stop playing lets it go.
            choose_from_play(h, "pause.play", &[], "pause.play.stop");
            h.clock_until("the duck's departure", Duration::from_secs(45), |state| {
                state.player_duck.is_none() && state.duck.is_none()
            });

            // Plant last so the earlier events still have both banks.
            let events = open_from_play(h, "pause.events");
            let mut ids: Vec<String> = event_controls(&events)
                .into_iter()
                .map(str::to_owned)
                .collect();
            // The quiet-room previews were exercised before the visitors.
            ids.retain(|id| {
                !matches!(
                    id.as_str(),
                    "pause.events.evergreen"
                        | "pause.events.life"
                        | "pause.events.counting-sheep"
                        | "pause.events.calendar"
                )
            });
            ids.sort_by_key(|id| id == "pause.events.tanks");
            resume_from(h, &events, "pause.events.back");
            for id in &ids {
                let kind = ClockEventKind::ALL
                    .into_iter()
                    .find(|kind| id.strip_prefix("pause.events.") == Some(kind.as_str()))
                    .expect("an event's row");
                let events = open_from_play(h, "pause.events");
                let before = h.clock_state();
                let expected = match before.event_kind {
                    None => "Start".to_owned(),
                    Some(current) => format!("Replaces {}", current.label()),
                };
                assert_eq!(control_value(&events, id), Some(&*expected), "{id}");
                h.activate_guarded(id, &events);
                h.wait_clock_screen(UiScreen::Gameplay, events.revision);
                h.clock_until(id, TRANSITION_TIMEOUT, |state| {
                    state.event_kind == Some(kind) && state.event_id > before.event_id
                });
            }

            // While Tanks holds the arena, the visitors and the duck are
            // busy, and an event still replaces it.
            let invite = open_from_play(h, "pause.invite");
            for id in [
                "pause.invite.duck",
                "pause.invite.crow",
                "pause.invite.spider",
                "pause.invite.chess",
            ] {
                assert_eq!(control_value(&invite, id), Some("Busy"), "{id}");
            }
            let why = "Tanks is using the arena";
            let invite = refuse(h, &invite, "pause.invite.crow", "Busy", why);
            let menu = h.activate_guarded("pause.invite.back", &invite);
            let play = h.activate_guarded("pause.play", &menu);
            let play = refuse(h, &play, "pause.play.duck", "Busy", why);
            let menu = h.activate_guarded("pause.play.back", &play);
            let events = h.activate_guarded("pause.events", &menu);
            assert_eq!(
                control_value(&events, "pause.events.rain"),
                Some("Replaces Tanks")
            );
            let before = h.clock_state();
            h.activate_guarded("pause.events.rain", &events);
            h.wait_clock_screen(UiScreen::Gameplay, events.revision);
            let rain = h.clock_until("the rain", TRANSITION_TIMEOUT, |state| {
                state.event_kind == Some(ClockEventKind::Rain) && state.event_id > before.event_id
            });
            assert_eq!(rain.settings, initial.settings);
            choose_from_play(h, "pause.events", &[], "pause.events.evergreen");
            let growing = h.clock_until("the seedling", TRANSITION_TIMEOUT, |state| {
                state.event_kind == Some(ClockEventKind::Evergreen)
                    && state.event_id > rain.event_id
            });
            assert!(growing.arena.as_ref().unwrap().evergreen.is_some());
        },
    );
}

/// Chooses `id` on `page`, whose row says `word`, Busy or Unavailable, and
/// returns the page once the Clock has said `why`: still open, with the
/// scene as it was.
fn refuse(h: &mut FunctionalHarness, page: &UiState, id: &str, word: &str, why: &str) -> UiState {
    assert_eq!(control_value(page, id), Some(word), "{id}");
    let before = h.clock_state();
    h.activate_guarded(id, page);
    let refused = h.clock_play_refused(why);
    assert_eq!((refused.screen, refused.paused), (page.screen, true));
    assert_same_scene(&h.clock_state(), &before);
    refused
}

/// The activity menu beside the arena's residents (#411). The run starts
/// with the arena fixture's two residents, and Invite › Duck brings a visit
/// into their world. Beside them there is no room for Meltdown: its row says
/// Unavailable, and each time it is chosen the menu stays open with the
/// arena's reason, the scene as it was and the refusal counted. Browsing and
/// closing the menu keeps the residents with all their balls, and the Clock
/// goes on taking choices. Restart, from More, ends the run with its
/// residents, visit and rain, and the next run starts anew and takes choices
/// too, as does a new start from the launcher.
#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn activity_menu_keeps_the_arenas_residents_and_ends_with_the_run() {
    use engine_common::{ClockArenaOwner, ClockArenaUnavailable};
    let mut settings = engine_common::Settings::default();
    settings.launch.scenario = "clock".into();
    settings.clock.event_profile = engine_common::ClockEventProfile::Off;
    // The harness starts every clock-arena run with the arena fixture's two
    // residents.
    run_functional_test_with_settings(
        "clock-arena-menu",
        "winit-software",
        4242,
        Some(settings),
        |h| {
            let fixtures = [
                (ClockArenaOwner::Fixture { index: 0 }, true),
                (ClockArenaOwner::Fixture { index: 1 }, true),
            ];
            // A run as it starts: the residents alone, with all their balls.
            let fresh = |state: &ClockState| {
                assert_eq!(arena_owners(state), fixtures);
                let arena = state.arena.as_ref().unwrap();
                let balls: Vec<_> = arena
                    .claims
                    .iter()
                    .map(|claim| claim.population.bodies)
                    .collect();
                assert_eq!(balls, [3, 2]);
                let run = arena.accounting;
                assert_eq!(
                    (run.granted, run.released, run.refused, run.worlds),
                    (2, 0, 0, 1)
                );
                assert!(state.event_kind.is_none() && state.duck.is_none() && state.crow.is_none());
            };
            let initial = start_clock(h);
            fresh(&initial);

            // The residents have settled across the sheep's path. Opening
            // the page and trying the row both leave those residents alone.
            h.clock_until("the floor is occupied", TRANSITION_TIMEOUT, |s| {
                s.events.iter().any(|event| {
                    event.kind == ClockEventKind::CountingSheep
                        && event.blocked_by_arena == Some(ClockArenaUnavailable::Placement)
                })
            });
            let page = open_from_play(h, "pause.events");
            let refused = refuse(
                h,
                &page,
                "pause.events.counting-sheep",
                "Unavailable",
                "The sheep need a clear, dry path across the floor",
            );
            assert!(h.clock_state().counting_sheep.is_none());
            resume_from(h, &refused, "pause.events.back");

            // Invite › Duck: a visit joins the residents' world.
            choose_from_play(h, "pause.invite", &[], "pause.invite.duck");
            h.clock_until("the visit", TRANSITION_TIMEOUT, |state| {
                arena_owners(state).contains(&(ClockArenaOwner::Visit, false))
            });

            // Beside them there is no room for Meltdown, however often it is
            // chosen.
            let mut events = open_from_play(h, "pause.events");
            let why = ClockArenaUnavailable::Capacity.notice();
            for refused in 1..=2 {
                events = refuse(h, &events, "pause.events.meltdown", "Unavailable", why);
                let arena = h.clock_state().arena.unwrap();
                assert_eq!(arena.accounting.refused, refused);
            }

            // Browsed and closed, the menu keeps the residents and the visit
            // with all they had, and play goes on.
            let paused = h.clock_state();
            let menu = h.activate_guarded("pause.events.back", &events);
            let invite = h.activate_guarded("pause.invite", &menu);
            let menu = h.activate_guarded("pause.invite.back", &invite);
            let more = h.activate_guarded("pause.more", &menu);
            let menu = h.activate_guarded("pause.more.back", &more);
            assert_eq!(h.clock_state(), paused);
            h.activate_guarded("pause.resume", &menu);
            h.wait_clock_screen(UiScreen::Gameplay, menu.revision);
            let resumed = h.clock_until("play", TRANSITION_TIMEOUT, |state| {
                state.simulation_tick > paused.simulation_tick + 30
            });
            let residents = |state: &ClockState| {
                let arena = state.arena.as_ref().unwrap();
                let claims = arena.claims.iter().filter(|claim| claim.resident);
                claims.cloned().collect::<Vec<_>>()
            };
            assert_eq!(residents(&resumed), residents(&paused));
            assert!(arena_owners(&resumed).contains(&(ClockArenaOwner::Visit, false)));
            let steps = |state: &ClockState| state.arena.as_ref().unwrap().accounting.steps;
            assert!(steps(&resumed) > steps(&paused));
            // The Clock goes on taking choices.
            choose_from_play(h, "pause.events", &[], "pause.events.rain");
            h.clock_until("the rain", TRANSITION_TIMEOUT, |state| {
                state.event_kind == Some(ClockEventKind::Rain)
            });

            // Restart ends the run with its residents, the visit and the
            // rain. The next starts anew, and takes choices.
            let gameplay = h.state();
            let requested = h.pause_guarded(&gameplay);
            let menu = h.wait_clock_screen(UiScreen::PauseMain, requested.revision);
            h.clock_more("pause.restart", &menu);
            h.wait_clock_screen(UiScreen::Gameplay, menu.revision);
            let restarted = h.clock_state();
            assert_ne!(restarted.scenario_revision, initial.scenario_revision);
            fresh(&restarted);
            choose_from_play(h, "pause.invite", &[], "pause.invite.crow");
            h.clock_until("the crow", TRANSITION_TIMEOUT, |state| state.crow.is_some());

            // So does a new start from the launcher.
            let gameplay = h.state();
            let requested = h.pause_guarded(&gameplay);
            let menu = h.wait_clock_screen(UiScreen::PauseMain, requested.revision);
            h.clock_more("pause.return-to-launcher", &menu);
            let launcher = h.wait_clock_screen(UiScreen::LauncherMain, menu.revision);
            h.activate_guarded("launcher.start", &launcher);
            h.wait_clock_screen(UiScreen::Gameplay, launcher.revision);
            let relaunched = h.clock_state();
            assert_ne!(relaunched.scenario_revision, restarted.scenario_revision);
            fresh(&relaunched);
            choose_from_play(h, "pause.events", &[], "pause.events.rain");
            let rain = h.clock_until("the rain", TRANSITION_TIMEOUT, |state| {
                state.event_kind == Some(ClockEventKind::Rain)
            });
            assert_eq!(rain.settings, initial.settings);
        },
    );
}

/// Asserts that a refused choice left the scene as it was: the same tick,
/// event, phase and bodies, and the same visitors.
fn assert_same_scene(now: &ClockState, before: &ClockState) {
    assert!(now.paused);
    assert_eq!(
        (
            now.simulation_tick,
            now.event_kind,
            now.event_id,
            &now.phase
        ),
        (
            before.simulation_tick,
            before.event_kind,
            before.event_id,
            &before.phase
        )
    );
    assert_eq!(
        (now.phase_tick, now.body_count),
        (before.phase_tick, before.body_count)
    );
    // A live minute can turn even in the pause menu. At the start of Tanks
    // each lit digit cell has one collider. Only those may change with the face.
    if before.event_kind == Some(ClockEventKind::Tanks)
        && now.display_digits != before.display_digits
    {
        assert_eq!(
            now.collider_count - digit_surfaces_at_rest(now).live,
            before.collider_count - digit_surfaces_at_rest(before).live
        );
    } else {
        assert_eq!(now.collider_count, before.collider_count);
    }
    assert_eq!(
        (&now.crow, &now.duck, &now.player_duck),
        (&before.crow, &before.duck, &before.player_duck)
    );
    assert_eq!(
        (&now.spider, &now.chess, &now.tanks),
        (&before.spider, &before.chess, &before.tanks)
    );
}

#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn live_clock_controls_preserve_events_preview_and_persist_across_restart_and_relaunch() {
    run_functional_test("clock-live-controls", |harness| {
        let state = harness.wait_until_ready();
        let state = harness.activate_until_scenario("clock", state);
        let state = harness.activate_guarded("launcher.settings", &state);
        // This workflow checks explicit event IDs, not host wall-clock edges.
        let state = harness.activate_launcher_clock("launcher.settings.clock.digit-slide", &state);
        let state = harness.disable_clock_holidays(&state);
        harness.activate_guarded("launcher.settings.start", &state);
        let gameplay = harness.wait_clock_screen(UiScreen::Gameplay, state.revision);
        let initial = harness.clock_state();
        harness.clock_trigger(&initial);
        harness.clock_wait(&initial, "falling", 1, 30);
        // The same operation as the on-face touchscreen affordance.
        let page = harness.open_clock_settings(&gameplay, UiScreen::PauseClock);
        let paused = harness.clock_state();
        assert!(paused.paused && paused.body_count > 4);
        // Events: how often, and every event switched off.
        let mut page = harness.activate_guarded("pause.clock.events", &page);
        assert_eq!(page.screen, UiScreen::PauseClockEvents);
        page = harness.change_clock_setting("pause.clock.event-profile.previous", "Off", &page);
        for event in [
            "falling",
            "color-cycle",
            "meltdown",
            "explosion",
            "aquarium",
            "cell-swap",
            "grass",
            "slot-machine",
            "spider",
            "coins",
            "tanks",
            "chess",
            "cocoa",
            "counting-sheep",
            "calendar",
            "evergreen",
            "night-sky",
        ] {
            page = harness.change_clock_setting(&format!("pause.clock.{event}"), "Off", &page);
        }
        // Off comes just before Random, Marquee's first recipe.
        page = harness.change_clock_setting("pause.clock.marquee.previous", "Off", &page);
        for choice in ["Bloom", "Quick", "Rewind", "Long rewind", "Off"] {
            page = harness.change_clock_setting("pause.clock.life.next", choice, &page);
        }
        assert_eq!(
            control_value(&page, "pause.clock.crow.next"),
            Some("Varied")
        );
        for choice in ["Shy", "Hardy", "Off"] {
            page = harness.change_clock_setting("pause.clock.crow.next", choice, &page);
        }
        assert_eq!(control_value(&page, "pause.clock.duck.next"), Some("Mix"));
        for choice in ["Neural", "Scripted", "Off"] {
            page = harness.change_clock_setting("pause.clock.duck.next", choice, &page);
        }
        page = harness.change_clock_setting("pause.clock.rain.previous", "Off", &page);
        page = harness.change_clock_setting("pause.clock.snow.previous", "Off", &page);
        // Look: the time, the date, the theme and the lamps.
        page = harness.activate_guarded("pause.clock.back", &page);
        page = harness.activate_guarded("pause.clock.look", &page);
        assert_eq!(page.screen, UiScreen::PauseClockLook);
        page = harness.change_clock_setting("pause.clock.time-format.next", "12-hour", &page);
        page = harness.change_clock_setting("pause.clock.show-date", "On", &page);
        assert_eq!(control_value(&page, "pause.clock.theme.next"), Some("Auto"));
        harness.change_clock_setting("pause.clock.theme.next", "Normal", &page);
        // Normal is saved before the next save is made to fail, or its own
        // save could fail too, and its error change the page.
        harness.clock_settings_settled();
        page = harness.state();
        assert_eq!(page.screen, UiScreen::PauseClockLook);
        assert_eq!(page.error, None);
        // A theme whose save fails still reaches the face, and the page says
        // the save failed. An owned, empty directory at the destination forces
        // the failure. Christmas turns the face whatever the date: paused, it
        // heads for Christmas and holds its fade at the start.
        let path = harness.run_path().join("config/settings.toml");
        let backup = harness.run_path().join("config/settings-before-error.toml");
        fs::rename(&path, &backup).unwrap();
        fs::create_dir(&path).unwrap();
        let pending = harness.activate_guarded("pause.clock.theme.next", &page);
        harness.wait_clock_screen(UiScreen::PauseClockLook, pending.revision);
        let failed = harness.clock_settings_settled();
        assert!(failed.settings_error.is_some());
        assert_eq!(
            failed.settings.theme,
            engine_common::ClockThemeChoice::Christmas
        );
        let theme = failed.theme.unwrap();
        assert_eq!(
            (theme.theme, theme.fade_milli),
            (engine_common::ClockTheme::Christmas, 0)
        );
        page = harness.state();
        assert_eq!(page.screen, UiScreen::PauseClockLook);
        assert_eq!(
            control_value(&page, "pause.clock.theme.next"),
            Some("Christmas")
        );
        assert!(page.error.is_some());
        fs::remove_dir(&path).unwrap();
        fs::rename(&backup, &path).unwrap();
        // The next change, to the lamps, saves the theme with it, and leaves
        // the fade where it was.
        assert_eq!(
            control_value(&page, "pause.clock.lamps.next"),
            Some("Lively")
        );
        page = harness.change_clock_setting("pause.clock.lamps.next", "Steady", &page);
        assert_eq!(
            control_value(&page, "pause.clock.afterglow.next"),
            Some("Random")
        );
        page = harness.change_clock_setting("pause.clock.afterglow.next", "Pinpoints", &page);
        page = harness.change_clock_setting("pause.clock.afterglow.next", "Embers", &page);
        assert_eq!(
            control_value(&page, "pause.clock.week-start.next"),
            Some("Monday")
        );
        page = harness.change_clock_setting("pause.clock.week-start.next", "Sunday", &page);
        let configured = harness.clock_settings_settled();
        assert_eq!(
            configured.settings.afterglow,
            engine_common::ClockAfterglow::Embers
        );
        assert_eq!(configured.settings_error, None);
        let saved: engine_common::Settings =
            toml::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved.clock, configured.settings);
        assert!(configured.settings.show_date);
        assert_eq!(
            configured.settings.week_start,
            engine_common::ClockWeekStart::Sunday
        );
        assert_eq!(
            configured.settings.duck_brains,
            engine_common::ClockDuckBrainMode::Scripted
        );
        assert_eq!(
            configured.settings.lamps,
            engine_common::ClockLampMode::Steady
        );
        assert_eq!(
            configured.settings.theme,
            engine_common::ClockThemeChoice::Christmas
        );
        assert_eq!(configured.theme, failed.theme);
        assert!(configured.date.is_some() && configured.date_label.is_some());
        assert_eq!(configured.scenario_revision, initial.scenario_revision);
        assert_eq!(configured.event_id, paused.event_id);
        assert_eq!(configured.phase_tick, paused.phase_tick);
        assert_eq!(configured.simulation_tick, paused.simulation_tick);
        assert_eq!(configured.body_count, paused.body_count);
        assert_eq!(configured.collider_count, paused.collider_count);
        assert_eq!(configured.profile, "off");
        assert!(configured.events.iter().all(|event| !event.enabled));
        assert!(!configured.settings.events.grass);
        assert_eq!(
            configured.settings.time_format,
            engine_common::ClockTimeFormat::TwelveHour
        );
        assert_eq!(
            harness
                .expect_activate_failure(
                    "pause.clock.back",
                    Some(UiScreen::PauseClockLook),
                    Some(page.revision - 1)
                )
                .code,
            ControlFailureCode::StaleRevision
        );
        // Play shows Color Cycle, Off as it is, and resumes.
        page = harness.activate_guarded("pause.clock.back", &page);
        page = harness.activate_guarded("pause.clock.events", &page);
        harness.capture_screenshot("clock-live-controls.png");
        harness.activate_guarded("pause.clock.color-cycle.play", &page);
        let gameplay = harness.wait_clock_screen(UiScreen::Gameplay, page.revision);
        let color = harness.clock_wait(&configured, "cycling", 2, 35);
        assert_eq!(color.scenario_revision, initial.scenario_revision);
        assert_eq!((color.body_count, color.collider_count), (0, 0));
        assert!(!color.paused);
        assert_eq!(color.settings, configured.settings);
        // Running again, the face has faded to Christmas.
        let theme = color.theme.unwrap();
        assert_eq!(
            (theme.theme, theme.fade_milli),
            (engine_common::ClockTheme::Christmas, 1000)
        );
        harness.capture_screenshot("clock-live-preview.png");

        // Controller-style navigation reaches Settings, four rows down the
        // pause menu's first page. They reopen where they were left: on
        // Events, at the event just played. Three rows down, A plays Falling.
        harness.pause_guarded(&gameplay);
        let mut menu = harness.wait_clock_screen(UiScreen::PauseMain, gameplay.revision);
        for _ in 0..4 {
            menu = harness.press_guarded(UiAction::Down, &menu);
        }
        assert_eq!(menu.selected_control.as_deref(), Some("pause.clock"));
        let mut page = harness.press_guarded(UiAction::Confirm, &menu);
        assert_eq!(page.screen, UiScreen::PauseClockEvents);
        assert_eq!(
            page.selected_control.as_deref(),
            Some("pause.clock.color-cycle")
        );
        for _ in 0..3 {
            page = harness.press_guarded(UiAction::Down, &page);
        }
        assert_eq!(
            page.selected_control.as_deref(),
            Some("pause.clock.falling")
        );
        harness.press_guarded(UiAction::Confirm, &page);
        let gameplay = harness.wait_clock_screen(UiScreen::Gameplay, page.revision);
        let falling = harness.clock_wait(&color, "falling", 3, 30);
        assert!(falling.body_count > 4 && falling.collider_count <= 100);

        harness.pause_guarded(&gameplay);
        let menu = harness.wait_clock_screen(UiScreen::PauseMain, gameplay.revision);
        harness.clock_more("pause.restart", &menu);
        let gameplay = harness.wait_clock_screen(UiScreen::Gameplay, menu.revision);
        let restarted = harness.clock_state();
        assert_ne!(restarted.scenario_revision, initial.scenario_revision);
        assert_eq!(restarted.settings, configured.settings);
        assert_eq!(restarted.event_id, 0);
        assert_eq!((restarted.body_count, restarted.collider_count), (0, 0));
        harness.pause_guarded(&gameplay);
        let menu = harness.wait_clock_screen(UiScreen::PauseMain, gameplay.revision);
        harness.clock_more("pause.return-to-launcher", &menu);
        let launcher = harness.wait_clock_screen(UiScreen::LauncherMain, menu.revision);
        // The launcher's pages show what was saved.
        let page = harness.activate_guarded("launcher.settings", &launcher);
        let look = harness.activate_guarded("launcher.settings.clock.look", &page);
        for (id, value) in [
            ("launcher.settings.clock.time-format.next", "12-hour"),
            ("launcher.settings.clock.show-date", "On"),
            ("launcher.settings.clock.lamps.next", "Steady"),
            ("launcher.settings.clock.afterglow.next", "Embers"),
            ("launcher.settings.clock.week-start.next", "Sunday"),
            ("launcher.settings.clock.theme.next", "Christmas"),
        ] {
            assert_eq!(control_value(&look, id), Some(value), "{id}");
        }
        let page = harness.activate_guarded("launcher.settings.back", &look);
        let events = harness.activate_guarded("launcher.settings.clock.events", &page);
        for (id, value) in [
            ("launcher.settings.clock.event-profile.next", "Off"),
            ("launcher.settings.clock.grass", "Off"),
            ("launcher.settings.clock.marquee.next", "Off"),
            ("launcher.settings.clock.life.next", "Off"),
            ("launcher.settings.clock.counting-sheep", "Off"),
            ("launcher.settings.clock.calendar", "Off"),
        ] {
            assert_eq!(control_value(&events, id), Some(value), "{id}");
        }
        harness.activate_guarded("launcher.settings.start", &events);
        harness.wait_clock_screen(UiScreen::Gameplay, events.revision);
        let relaunched = harness.clock_state();
        assert_ne!(relaunched.scenario_revision, restarted.scenario_revision);
        assert_eq!(relaunched.settings, configured.settings);
        // A new run wears the saved theme.
        assert_eq!(
            relaunched.theme.unwrap().theme,
            engine_common::ClockTheme::Christmas
        );
        let saved: engine_common::Settings = toml::from_str(
            &fs::read_to_string(harness.run_path().join("config/settings.toml")).unwrap(),
        )
        .unwrap();
        assert_eq!(saved.clock, configured.settings);
        assert!(!saved.clock.events.grass);
    });
}

impl FunctionalHarness {
    fn clock_message(&mut self, state: &ClockState, text: &str) -> ClockState {
        let request = ClockMessageRequest::new(state, text.parse().unwrap());
        let result = self
            .client
            .clock_message_before(&request, request_deadline());
        let queued = self.require_clock("clock message", result);
        assert!(queued.settings_pending);
        let result = self
            .client
            .wait_for_clock_message(&request, TRANSITION_TIMEOUT);
        self.require_clock("clock message applied and saved", result)
    }
    /// The Clock's state once its settings have saved or failed to.
    fn clock_settings_settled(&mut self) -> ClockState {
        let deadline = Instant::now() + TRANSITION_TIMEOUT;
        loop {
            let current = self.clock_state();
            if !current.settings_pending {
                return current;
            }
            assert!(Instant::now() < deadline, "the settings never settled");
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// Changes a setting on the page of Settings showing, and waits for the
    /// host to apply it there.
    fn change_clock_setting(&mut self, id: &str, value: &str, state: &UiState) -> UiState {
        let pending = self.activate_guarded(id, state);
        let applied = self.wait_clock_screen(pending.screen, pending.revision);
        assert_eq!(control_value(&applied, id), Some(value));
        assert!(applied.controls.iter().all(|control| control.enabled));
        assert_eq!(applied.error, None);
        applied
    }

    /// Keep the test's event IDs and empty floor independent of the host date.
    fn disable_clock_holidays(&mut self, settings: &UiState) -> UiState {
        let mut state = settings.clone();
        for event in scenario_clock::EVENT_CATALOG {
            if event.trigger == engine_common::ClockEventTrigger::Calendar {
                let id = format!("launcher.settings.clock.{}", event.kind.as_str());
                state = self.activate_launcher_clock(&id, &state);
                assert_eq!(control_value(&state, &id), Some("Off"));
            }
        }
        state
    }

    /// Presses a control in the launcher's Clock settings from whichever of
    /// their pages shows, first opening the page that lists it.
    fn activate_launcher_clock(&mut self, id: &str, state: &UiState) -> UiState {
        let lists = |state: &UiState| state.controls.iter().any(|control| control.id == id);
        let mut state = state.clone();
        for page in [
            "launcher.settings.clock.look",
            "launcher.settings.clock.events",
        ] {
            if lists(&state) {
                break;
            }
            if state.screen != UiScreen::LauncherSettings {
                state = self.activate_guarded("launcher.settings.back", &state);
            }
            if !lists(&state) {
                state = self.activate_guarded(page, &state);
            }
        }
        self.activate_guarded(id, &state)
    }

    /// Waits for Settings to say `why` the Play just pressed was turned
    /// away, and returns the page that says it.
    fn clock_play_refused(&mut self, why: &str) -> UiState {
        let deadline = Instant::now() + TRANSITION_TIMEOUT;
        loop {
            let page = self.state();
            if page.error.as_deref() == Some(why) {
                return page;
            }
            assert!(
                Instant::now() < deadline,
                "Settings never said {why:?}: {:?}",
                page.error
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Opens the Clock's pause menu from play, as C/F1 does, and then its
    /// Settings, which open on `screen`: where they were left, or their top
    /// page.
    fn open_clock_settings(&mut self, gameplay: &UiState, screen: UiScreen) -> UiState {
        self.activate_guarded("gameplay.clock-controls", gameplay);
        let menu = self.wait_clock_screen(UiScreen::PauseMain, gameplay.revision);
        assert_eq!(menu.selected_control.as_deref(), Some("pause.resume"));
        let page = self.activate_guarded("pause.clock", &menu);
        assert_eq!(page.screen, screen);
        page
    }

    /// Backs out of the Clock's settings, from whichever page shows, to the
    /// pause menu's first page.
    fn leave_clock_controls(&mut self, state: &UiState) -> UiState {
        let mut state = state.clone();
        for _ in 0..2 {
            if state.screen == UiScreen::PauseMain {
                break;
            }
            state = self.activate_guarded("pause.clock.back", &state);
        }
        assert_eq!(state.screen, UiScreen::PauseMain);
        state
    }
}

#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn falling_digits_recover_and_survive_pause_restart_and_relaunch() {
    run_functional_test("clock-falling-digits", |harness| {
        let state = harness.wait_until_ready();
        let state = harness.activate_until_scenario("clock", state);
        let state = harness.activate_guarded("launcher.settings", &state);
        let state = harness.activate_guarded("launcher.settings.clock.events", &state);
        assert_eq!(
            control_value(&state, "launcher.settings.clock.event-profile.next"),
            Some("Calm")
        );
        let state =
            harness.activate_guarded("launcher.settings.clock.event-profile.previous", &state);
        assert_eq!(
            control_value(&state, "launcher.settings.clock.event-profile.next"),
            Some("Off")
        );
        let state =
            harness.activate_launcher_clock("launcher.settings.clock.time-format.next", &state);
        harness.capture_screenshot("clock-settings.png");
        harness.activate_guarded("launcher.settings.start", &state);
        let gameplay = harness.wait_clock_screen(UiScreen::Gameplay, state.revision);
        let initial = harness.clock_state();
        assert_eq!(initial.profile, "off");
        assert_eq!(initial.next_event_tick, None);
        assert_eq!(initial.event_id, 0);
        assert_eq!((initial.body_count, initial.collider_count), (0, 0));
        let idle = harness.clock_wait(&initial, "idle", 0, 60);
        harness.capture_screenshot("clock-idle.png");
        harness.clock_trigger(&idle);
        let falling = harness.clock_wait(&idle, "falling", 1, 30);
        assert!(falling.body_count > 4 && falling.body_count <= 32);
        assert!(falling.collider_count > falling.body_count && falling.collider_count <= 100);
        harness.capture_screenshot("clock-falling.png");
        // Animation/time diagnostics must not invalidate unrelated UI guards.
        assert_eq!(harness.state(), gameplay);
        harness.clock_trigger_failure(&idle, ControlFailureCode::StaleRevision);
        harness.clock_trigger_failure(&falling, ControlFailureCode::ActionUnavailable);

        harness.pause_guarded(&gameplay);
        let paused_ui = harness.wait_clock_screen(UiScreen::PauseMain, gameplay.revision);
        let paused = harness.clock_state();
        assert!(paused.paused);
        assert_eq!(paused.phase.as_deref(), Some("falling"));
        harness.clock_trigger_failure(&paused, ControlFailureCode::WrongScreen);
        harness.assert_clock_stays_paused(&paused);
        harness.capture_screenshot("clock-paused.png");

        harness.activate_guarded("pause.resume", &paused_ui);
        harness.wait_clock_screen(UiScreen::Gameplay, paused_ui.revision);
        harness.clock_wait(&falling, "falling", 1, 175);
        harness.capture_screenshot("clock-floor.png");
        let reforming = harness.clock_wait(&falling, "reforming", 1, 35);
        assert_eq!((reforming.body_count, reforming.collider_count), (0, 0));
        harness.capture_screenshot("clock-reforming.png");
        let recovered = harness.clock_wait(&falling, "idle", 1, 0);
        assert!(recovered.can_trigger);
        assert_eq!((recovered.body_count, recovered.collider_count), (0, 0));
        let [hour, minute, _] = recovered.reading.unwrap();
        let hour = match hour % 12 {
            0 => 12,
            h => h,
        };
        assert_eq!(
            recovered.display_digits,
            [
                (hour >= 10).then_some(hour / 10),
                Some(hour % 10),
                Some(minute / 10),
                Some(minute % 10)
            ]
        );
        harness.capture_screenshot("clock-recovered.png");

        harness.clock_trigger(&recovered);
        let second = harness.clock_wait(&recovered, "falling", 2, 30);
        let gameplay = harness.state();
        harness.pause_guarded(&gameplay);
        let paused_ui = harness.wait_clock_screen(UiScreen::PauseMain, gameplay.revision);
        harness.clock_more("pause.restart", &paused_ui);
        let restarted_ui = harness.wait_clock_screen(UiScreen::Gameplay, paused_ui.revision);
        let restarted = harness.clock_state();
        assert_ne!(restarted.scenario_revision, second.scenario_revision);
        assert_eq!(restarted.event_id, 0);
        assert_eq!(restarted.body_count, 0);
        harness.clock_trigger_failure(&second, ControlFailureCode::StaleRevision);
        let error = harness
            .client
            .wait_for_clock_state(
                &ClockStatePredicate {
                    scenario_revision: second.scenario_revision,
                    lifecycle: Some("idle".into()),
                    event_kind: None,
                    phase: None,
                    event_id: None,
                    min_phase_tick: 0,
                },
                TRANSITION_TIMEOUT,
            )
            .unwrap_err();
        harness.record_error("clock wait (stale instance)", &error);
        assert_eq!(
            error.failure().unwrap().code,
            ControlFailureCode::StaleRevision
        );

        harness.pause_guarded(&restarted_ui);
        let paused_ui = harness.wait_clock_screen(UiScreen::PauseMain, restarted_ui.revision);
        harness.clock_more("pause.return-to-launcher", &paused_ui);
        let launcher = harness.wait_for(
            UiStatePredicate {
                screen: Some(UiScreen::LauncherMain),
                revision_after: Some(paused_ui.revision),
                ..UiStatePredicate::default()
            },
            TRANSITION_TIMEOUT,
        );
        let error = harness
            .client
            .clock_state_before(request_deadline())
            .unwrap_err();
        harness.record_error("clock state (launcher)", &error);
        assert_eq!(
            error.failure().unwrap().code,
            ControlFailureCode::ControlUnavailable
        );
        harness.clock_trigger_failure(&restarted, ControlFailureCode::ControlUnavailable);
        harness.activate_guarded("launcher.start", &launcher);
        harness.wait_clock_screen(UiScreen::Gameplay, launcher.revision);
        let relaunched = harness.clock_state();
        assert_ne!(relaunched.scenario_revision, restarted.scenario_revision);
        assert_eq!(relaunched.profile, "off");
        assert_eq!((relaunched.event_id, relaunched.body_count), (0, 0));
    });
}

#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn demo_profile_automatically_runs_multiple_bounded_events() {
    run_functional_test("clock-demo-events", |harness| {
        let state = harness.wait_until_ready();
        let state = harness.activate_until_scenario("clock", state);
        let state = harness.activate_guarded("launcher.settings", &state);
        let state =
            harness.activate_launcher_clock("launcher.settings.clock.event-profile.next", &state);
        // Keep the periodic schedule test independent of when a real minute
        // rolls over or calendar holiday triggers fire. Time-change triggers
        // are driven by injected core readings.
        let state = harness.activate_launcher_clock("launcher.settings.clock.digit-slide", &state);
        let state = harness.disable_clock_holidays(&state);
        // This real-time UI smoke checks timed-event cadence. Resident-actor
        // scheduling/composition is covered at exact ticks in headless tests.
        let state =
            harness.activate_launcher_clock("launcher.settings.clock.duck.previous", &state);
        assert_eq!(
            control_value(&state, "launcher.settings.clock.duck.next"),
            Some("Off")
        );
        // Resident admissions consume a global ID but never occupy the active
        // timed slot. Keep exact-ID waits scoped to the timed catalog.
        let state =
            harness.activate_launcher_clock("launcher.settings.clock.crow.previous", &state);
        assert_eq!(
            control_value(&state, "launcher.settings.clock.crow.next"),
            Some("Off")
        );
        // The spider is a resident visit too, in the run's arena.
        let state = harness.activate_launcher_clock("launcher.settings.clock.spider", &state);
        assert_eq!(
            control_value(&state, "launcher.settings.clock.spider"),
            Some("Off")
        );
        // This smoke checks for an empty arena between events. Evergreen and
        // Grass keep residents/soil until restart, covered by their own tests.
        let state = harness.activate_launcher_clock("launcher.settings.clock.evergreen", &state);
        let state = harness.activate_launcher_clock("launcher.settings.clock.grass", &state);
        // A visit to the chess board holds the slot for up to ten minutes,
        // longer than this smoke waits for an event. Headless tests cover its
        // schedule.
        let state = harness.activate_launcher_clock("launcher.settings.clock.chess", &state);
        assert_eq!(
            control_value(&state, "launcher.settings.clock.chess"),
            Some("Off")
        );
        assert_eq!(
            control_value(&state, "launcher.settings.clock.event-profile.next"),
            Some("Demo")
        );
        harness.activate_guarded("launcher.settings.start", &state);
        harness.wait_clock_screen(UiScreen::Gameplay, state.revision);
        let initial = harness.clock_state();
        assert_eq!(initial.profile, "demo");
        assert_eq!(
            initial
                .events
                .iter()
                .map(|event| event.kind)
                .collect::<Vec<_>>(),
            ClockEventKind::ALL
        );
        assert!(initial.events.iter().all(|event| event.enabled
            == (event.trigger == engine_common::ClockEventTrigger::Periodic
                && !matches!(
                    event.kind,
                    ClockEventKind::Duck
                        | ClockEventKind::Crow
                        | ClockEventKind::Spider
                        | ClockEventKind::Chess
                        | ClockEventKind::Evergreen
                        | ClockEventKind::Grass
                ))));
        assert!((360..=600).contains(&initial.next_event_tick.unwrap()));
        let mut previous = None;
        for event_id in 1..=2 {
            let active = harness.clock_wait(&initial, "active", event_id, 30);
            assert_ne!(active.event_kind, previous);
            previous = active.event_kind;
            assert_eq!(active.event_id, event_id);
            assert!(active.duck.is_none() && active.crow.is_none());
            let kind = active.event_kind.expect("automatic timed event");
            let definition = active.events.iter().find(|e| e.kind == kind).unwrap();
            assert!(definition.enabled);
            assert_eq!(
                definition.trigger,
                engine_common::ClockEventTrigger::Periodic
            );
            assert!(active.phase_tick <= definition.duration_ticks);
            match kind {
                ClockEventKind::Falling => {
                    assert!((5..=33).contains(&active.body_count));
                    assert!(active.collider_count <= 130);
                }
                ClockEventKind::Explosion => {
                    let explosion = active.explosion.as_ref().unwrap();
                    assert!(explosion.live_cells <= explosion.max_cells);
                    assert!(active.body_count <= explosion.max_cells as usize + 5);
                    assert!(active.collider_count <= explosion.max_cells as usize + 34);
                }
                ClockEventKind::Tanks => {
                    let tanks = active.tanks.as_ref().unwrap();
                    assert!(tanks.loose_cells + tanks.converted_cells <= 192);
                    assert!(tanks.combat_ticks <= 60 * 60);
                }
                ClockEventKind::Coins => {
                    let coins = active.coins.as_ref().unwrap();
                    assert!(coins.live_cells <= coins.max_cells);
                    assert!(active.body_count <= coins.max_cells as usize + 5);
                    assert!(active.collider_count <= coins.max_cells as usize + 34);
                }
                ClockEventKind::Snow => {
                    let snow = active.snow.unwrap();
                    assert!(snow.peak_live <= 256);
                }
                ClockEventKind::Calendar => {
                    let month = active.calendar.as_ref().unwrap();
                    assert_eq!(Some(month.date), active.date);
                    assert_eq!(month.week_start, active.settings.week_start);
                    assert_eq!((active.body_count, active.collider_count), (0, 0));
                }
                ClockEventKind::NightSky => {
                    let sky = active.night_sky.unwrap();
                    assert!(sky.star_count > 0 && sky.strength_milli <= 1000);
                    assert!(active.body_count <= 8 && active.collider_count <= 260);
                }
                ClockEventKind::CountingSheep => {
                    let visit = active.counting_sheep.as_ref().unwrap();
                    assert!(visit.admitted <= 6 && visit.crossed <= visit.admitted);
                    assert_eq!(visit.ending, None);
                }
                ClockEventKind::Life => {
                    let life = active.life.unwrap();
                    assert!(life.digit_cells > 0 && life.grid.iter().all(|size| *size <= 160));
                }
                ClockEventKind::Cocoa => {
                    assert!(active.body_count <= 10 && active.collider_count <= 40);
                }
                ClockEventKind::Rain | ClockEventKind::Meltdown | ClockEventKind::Aquarium => {
                    // Two panels plus the one bounded retained-soil body;
                    // its derived geometry uses at most 30 compound colliders.
                    assert!(active.body_count <= 3 && active.collider_count <= 35);
                    match kind {
                        ClockEventKind::Rain => assert!(active.rain.is_some()),
                        ClockEventKind::Meltdown => assert!(active.meltdown.is_some()),
                        ClockEventKind::Aquarium => assert!(active.aquarium.is_some()),
                        _ => unreachable!(),
                    }
                }
                ClockEventKind::ColorCycle
                | ClockEventKind::Marquee
                | ClockEventKind::CellSwap
                | ClockEventKind::SlotMachine => {
                    assert_eq!((active.body_count, active.collider_count), (0, 0));
                }
                ClockEventKind::Duck
                | ClockEventKind::Crow
                | ClockEventKind::Spider
                | ClockEventKind::DigitSlide
                | ClockEventKind::Chess
                | ClockEventKind::Evergreen
                | ClockEventKind::Grass
                | ClockEventKind::Santa
                | ClockEventKind::NewYear => {
                    panic!("a kind this smoke switches off was admitted: {kind:?}");
                }
            }
            let soil = active.grass.as_ref().unwrap();
            assert!(soil.living_tissues <= 64 && soil.soil_retained <= 2880);
            assert_eq!(
                soil.soil_added,
                soil.soil_retained as u64 + soil.soil_exported
            );
            let recovered = harness.clock_wait(&initial, "idle", event_id, 0);
            assert_eq!((recovered.body_count, recovered.collider_count), (0, 0));
            let next_wait = recovered.next_event_tick.unwrap() - recovered.simulation_tick;
            assert!((350..=600).contains(&next_wait));
        }
        harness.capture_screenshot("clock-demo-recovered.png");
    });
}

#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn color_cycle_preview_preserves_time_and_resets_after_pause_restart_and_relaunch() {
    run_functional_test("clock-color-cycle", |harness| {
        let state = harness.wait_until_ready();
        let state = harness.activate_until_scenario("clock", state);
        let mut state = harness.activate_guarded("launcher.settings", &state);
        state =
            harness.activate_launcher_clock("launcher.settings.clock.event-profile.next", &state);
        for id in [
            "launcher.settings.clock.falling",
            "launcher.settings.clock.color-cycle",
            "launcher.settings.clock.meltdown",
            "launcher.settings.clock.explosion",
            "launcher.settings.clock.aquarium",
            "launcher.settings.clock.cell-swap",
            "launcher.settings.clock.grass",
            "launcher.settings.clock.digit-slide",
            "launcher.settings.clock.slot-machine",
            "launcher.settings.clock.spider",
            "launcher.settings.clock.coins",
            "launcher.settings.clock.tanks",
            "launcher.settings.clock.chess",
            "launcher.settings.clock.cocoa",
            "launcher.settings.clock.counting-sheep",
            "launcher.settings.clock.calendar",
            "launcher.settings.clock.night-sky",
            "launcher.settings.clock.evergreen",
            "launcher.settings.clock.santa",
            "launcher.settings.clock.new-year",
        ] {
            assert_eq!(control_value(&state, id), Some("On"));
            state = harness.activate_guarded(id, &state);
            assert_eq!(control_value(&state, id), Some("Off"));
        }
        // Crow, Duck, Marquee, Rain and Snow are Off a step back from their first choice.
        for (id, first) in [
            ("snow", "Varied"),
            ("crow", "Varied"),
            ("duck", "Mix"),
            ("marquee", "Random"),
            ("life", "Random"),
            ("rain", "Varied"),
        ] {
            let next = format!("launcher.settings.clock.{id}.next");
            assert_eq!(control_value(&state, &next), Some(first), "{id}");
            state =
                harness.activate_guarded(&format!("launcher.settings.clock.{id}.previous"), &state);
            assert_eq!(control_value(&state, &next), Some("Off"), "{id}");
        }
        harness.capture_screenshot("clock-event-switches.png");
        harness.activate_guarded("launcher.settings.start", &state);
        let gameplay = harness.wait_clock_screen(UiScreen::Gameplay, state.revision);
        let initial = harness.clock_state();
        assert_eq!(initial.profile, "demo");
        assert!(initial.events.iter().all(|event| !event.enabled));
        assert!(!initial.settings.events.grass);
        assert_eq!(initial.next_event_tick, None);
        harness.clock_trigger_event(&initial, ClockEventKind::ColorCycle);
        let cycling = harness.clock_wait(&initial, "cycling", 1, 72);
        assert_eq!(cycling.event_kind, Some(ClockEventKind::ColorCycle));
        assert_eq!((cycling.body_count, cycling.collider_count), (0, 0));
        assert_ne!(cycling.palette_rgb, initial.palette_rgb);
        let [hour, minute, _] = cycling.reading.unwrap();
        assert_eq!(
            cycling.display_digits,
            [
                Some(hour / 10),
                Some(hour % 10),
                Some(minute / 10),
                Some(minute % 10)
            ]
        );
        assert_eq!(harness.state(), gameplay);
        harness.capture_screenshot("clock-color-cycle.png");
        // Cross-event requests must obey the same busy/stale/paused guards.
        harness.clock_trigger_failure(&initial, ControlFailureCode::StaleRevision);
        harness.clock_trigger_failure(&cycling, ControlFailureCode::ActionUnavailable);
        harness.pause_guarded(&gameplay);
        let pause_ui = harness.wait_clock_screen(UiScreen::PauseMain, gameplay.revision);
        let paused = harness.clock_state();
        harness.clock_trigger_failure(&paused, ControlFailureCode::WrongScreen);
        harness.assert_clock_stays_paused(&paused);
        harness.activate_guarded("pause.resume", &pause_ui);
        let recovered = harness.clock_wait(&initial, "idle", 1, 0);
        assert_eq!(recovered.palette_rgb, initial.palette_rgb);
        assert_eq!(recovered.event_kind, None);
        assert_eq!(recovered.next_event_tick, None);
        harness.capture_screenshot("clock-color-recovered.png");

        harness.clock_trigger_event(&recovered, ClockEventKind::ColorCycle);
        let second = harness.clock_wait(&initial, "cycling", 2, 60);
        let gameplay = harness.state();
        harness.pause_guarded(&gameplay);
        let pause_ui = harness.wait_clock_screen(UiScreen::PauseMain, gameplay.revision);
        harness.clock_more("pause.restart", &pause_ui);
        let gameplay = harness.wait_clock_screen(UiScreen::Gameplay, pause_ui.revision);
        let restarted = harness.clock_state();
        assert_ne!(restarted.scenario_revision, second.scenario_revision);
        assert_eq!(restarted.event_id, 0);
        assert_eq!(restarted.palette_rgb, initial.palette_rgb);
        assert_eq!((restarted.body_count, restarted.collider_count), (0, 0));
        harness.clock_trigger_failure(&second, ControlFailureCode::StaleRevision);

        harness.pause_guarded(&gameplay);
        let pause_ui = harness.wait_clock_screen(UiScreen::PauseMain, gameplay.revision);
        harness.clock_more("pause.return-to-launcher", &pause_ui);
        let launcher = harness.wait_for(
            UiStatePredicate {
                screen: Some(UiScreen::LauncherMain),
                revision_after: Some(pause_ui.revision),
                ..UiStatePredicate::default()
            },
            TRANSITION_TIMEOUT,
        );
        let settings = harness.activate_guarded("launcher.settings", &launcher);
        let settings = harness.activate_guarded("launcher.settings.clock.events", &settings);
        for id in [
            "launcher.settings.clock.falling",
            "launcher.settings.clock.color-cycle",
            "launcher.settings.clock.meltdown",
            "launcher.settings.clock.duck.next",
            "launcher.settings.clock.crow.next",
            "launcher.settings.clock.explosion",
            "launcher.settings.clock.marquee.next",
            "launcher.settings.clock.grass",
        ] {
            assert_eq!(control_value(&settings, id), Some("Off"));
        }
        harness.activate_guarded("launcher.settings.start", &settings);
        harness.wait_clock_screen(UiScreen::Gameplay, settings.revision);
        let relaunched = harness.clock_state();
        assert_ne!(relaunched.scenario_revision, restarted.scenario_revision);
        assert_eq!(relaunched.event_id, 0);
        assert_eq!(relaunched.palette_rgb, initial.palette_rgb);
        assert!(relaunched.events.iter().all(|event| !event.enabled));
        assert_eq!(relaunched.next_event_tick, None);
        assert!(!relaunched.settings.events.grass);
        let saved: engine_common::Settings = toml::from_str(
            &fs::read_to_string(harness.run_path().join("config/settings.toml")).unwrap(),
        )
        .unwrap();
        assert_eq!(saved.clock, relaunched.settings);
        assert!(!saved.clock.events.grass);
    });
}

impl FunctionalHarness {
    fn assert_clock_stays_paused(&mut self, paused: &ClockState) {
        assert!(paused.paused);
        assert!(paused.event_kind.is_some() || paused.duck.is_some() || paused.crow.is_some());
        self.assert_clock_paused_state_unchanged(paused);
    }

    fn assert_clock_ceiling_stays_paused(&mut self, paused: &ClockState) {
        assert!(paused.paused);
        let grass = paused.grass.as_ref().expect("retained ceiling habitat");
        assert_eq!(grass.ceiling_phase, "open");
        assert_eq!(grass.ceiling_opening_milli, 1000);
        assert_eq!(grass.ceiling_sequence, 1);
        assert_eq!(grass.ceiling_deliveries, 1);
        assert!(grass.biology_tick > 0 && grass.living_tissues > 0);
        assert!(grass.soil_retained > 0);
        assert_eq!(grass.ceiling_pending_material, 0);
        let observed = self.assert_clock_paused_state_unchanged(paused);
        let after = observed.grass.as_ref().unwrap();
        assert_eq!(after.ceiling_elapsed_ms, grass.ceiling_elapsed_ms);
        assert_eq!(after.ceiling_phase, grass.ceiling_phase);
        assert_eq!(after.ceiling_sequence, grass.ceiling_sequence);
        assert_eq!(after.biology_tick, grass.biology_tick);
        assert_eq!(after.organisms, grass.organisms);
        assert_eq!(after.reserves, grass.reserves);
        assert_eq!(after.soil_added, grass.soil_added);
        assert_eq!(after.soil_retained, grass.soil_retained);
        assert_eq!(after.soil_exported, grass.soil_exported);
        assert_eq!(after, grass);
    }

    fn assert_clock_paused_state_unchanged(&mut self, paused: &ClockState) -> ClockState {
        assert!(paused.paused);
        let predicate = ClockStatePredicate {
            scenario_revision: paused.scenario_revision,
            lifecycle: Some(paused.lifecycle.clone()),
            event_kind: paused.event_kind,
            phase: paused.phase.clone(),
            event_id: Some(paused.event_id),
            min_phase_tick: paused.phase_tick + 1,
        };
        // This is an observation window, not a response-latency requirement.
        // A loaded runner may receive no replies before this short wait expires.
        let error = self
            .client
            .wait_for_clock_state(&predicate, Duration::from_millis(250))
            .unwrap_err();
        self.record_error("clock wait (paused animation must not advance)", &error);
        let failure = error.failure().unwrap();
        assert_eq!(failure.code, ControlFailureCode::Timeout);
        if let Some(observed) = &failure.current_clock_state {
            assert_eq!(observed, paused);
        }
        // Always obtain a fresh successful snapshot with the normal transition
        // budget. Allowing an absent timeout snapshot must not skip the actual
        // assertion that the complete paused state is still unchanged.
        let result = self
            .client
            .clock_state_before(Instant::now() + TRANSITION_TIMEOUT);
        let observed = self.require_clock("clock state (verify paused state after wait)", result);
        assert_eq!(&observed, paused);
        observed
    }

    fn clock_state(&mut self) -> ClockState {
        let result = self.client.clock_state_before(request_deadline());
        self.require_clock("clock state", result)
    }

    fn clock_wait(
        &mut self,
        state: &ClockState,
        phase: &str,
        event_id: u64,
        min_phase_tick: u64,
    ) -> ClockState {
        let duck_phase = ["opening", "running", "exiting", "resetting"].contains(&phase);
        let predicate = ClockStatePredicate {
            scenario_revision: state.scenario_revision,
            lifecycle: (!duck_phase).then(|| {
                if ["idle", "active", "cooldown"].contains(&phase) {
                    phase
                } else {
                    "active"
                }
                .into()
            }),
            event_kind: duck_phase.then_some(ClockEventKind::Duck),
            phase: (!["idle", "active", "cooldown"].contains(&phase)).then(|| phase.into()),
            event_id: Some(event_id),
            min_phase_tick,
        };
        // Follow the declared event envelope (Duck now lasts up to 35 s),
        // with host scheduling margin rather than assuming all events < 30 s.
        // A visit to the chess board may stay ten minutes, so its envelope
        // counts only when the birds are there in the state waited from.
        let max_ticks = state
            .events
            .iter()
            .filter(|event| {
                event.kind != ClockEventKind::Chess
                    || state.event_kind == Some(ClockEventKind::Chess)
            })
            .map(|event| event.duration_ticks)
            .max()
            .unwrap_or(0);
        let timeout = Duration::from_secs_f64(max_ticks as f64 / 60.0) + Duration::from_secs(10);
        let result = self.client.wait_for_clock_state(&predicate, timeout);
        self.require_clock(&format!("clock wait {predicate:?}"), result)
    }

    fn clock_wait_no_duck(&mut self, initial: &ClockState) -> ClockState {
        let deadline = Instant::now() + Duration::from_secs(45);
        loop {
            let result = self.client.clock_state_before(deadline);
            let state = self.require_clock("clock wait for visit departure", result);
            assert_eq!(state.scenario_revision, initial.scenario_revision);
            if state.duck.is_none() {
                return state;
            }
            assert!(Instant::now() < deadline, "duck never departed: {state:?}");
            thread::sleep(POLL_INTERVAL.min(deadline.saturating_duration_since(Instant::now())));
        }
    }

    fn clock_trigger(&mut self, state: &ClockState) {
        self.clock_trigger_event(state, ClockEventKind::Falling);
    }

    fn clock_trigger_event(&mut self, state: &ClockState, event: ClockEventKind) -> ClockState {
        let request = ClockTriggerRequest::new(state, event);
        let result = self
            .client
            .clock_trigger_before(&request, request_deadline());
        let accepted = self.require_clock(&format!("clock trigger {request:?}"), result);
        assert!(accepted.trigger_pending);
        assert!(!accepted.can_trigger);
        accepted
    }

    fn clock_trigger_failure(&mut self, state: &ClockState, code: ControlFailureCode) {
        let failure = self.clock_trigger_refusal(state, ClockEventKind::Falling);
        assert_eq!(failure.code, code);
    }

    fn clock_trigger_refusal(
        &mut self,
        state: &ClockState,
        event: ClockEventKind,
    ) -> ControlFailure {
        let request = ClockTriggerRequest::new(state, event);
        let error = self
            .client
            .clock_trigger_before(&request, request_deadline())
            .unwrap_err();
        self.record_error(
            &format!("clock trigger {request:?} (expected rejection)"),
            &error,
        );
        error.failure().unwrap().clone()
    }

    fn require_clock(
        &mut self,
        command: &str,
        result: Result<ClockState, ControlClientError>,
    ) -> ClockState {
        match result {
            Ok(state) => {
                self.history.push(json!({ "elapsed_ms": self.elapsed_ms(), "command": command, "outcome": "ok", "clock_state": state }));
                state
            }
            Err(error) => {
                self.record_error(command, &error);
                panic!("{command} failed: {error}");
            }
        }
    }

    fn wait_clock_screen(&mut self, screen: UiScreen, revision: u64) -> UiState {
        self.wait_for(
            UiStatePredicate {
                screen: Some(screen),
                scenario: Some("clock".into()),
                revision_after: Some(revision),
            },
            TRANSITION_TIMEOUT,
        )
    }
}

#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn meltdown_pools_drains_previews_and_cleans_up_through_the_real_client() {
    let mode = scenario_clock::ClockWaterLab::from_override(
        std::env::var("SPACEWARS_CLOCK_WATER_LAB").ok().as_deref(),
    );
    let water_lab = mode != scenario_clock::ClockWaterLab::Off;
    run_functional_test("clock-meltdown", |harness| {
        let state = harness.wait_until_ready();
        let state = harness.activate_until_scenario("clock", state);
        let state = harness.activate_guarded("launcher.settings", &state);
        let state = harness
            .activate_launcher_clock("launcher.settings.clock.event-profile.previous", &state);
        assert_eq!(
            control_value(&state, "launcher.settings.clock.event-profile.next"),
            Some("Off")
        );
        harness.activate_guarded("launcher.settings.start", &state);
        let gameplay = harness.wait_clock_screen(UiScreen::Gameplay, state.revision);
        let initial = harness.clock_state();
        harness.clock_trigger_event(&initial, ClockEventKind::Meltdown);
        let melting = harness.clock_wait(&initial, "melting", 1, 75);
        if water_lab {
            assert_eq!(melting.meltdown.unwrap().initial_cells, 24);
            assert_eq!(
                (melting.body_count, melting.collider_count),
                if mode.is_spilling_tank() {
                    (4, 9)
                } else if mode.is_multiple_tank() {
                    (4, 6)
                } else if mode.is_tank() {
                    (3, 5)
                } else {
                    (4, 10)
                }
            );
        } else {
            assert!(melting.meltdown.unwrap().airborne_cells > 0);
            assert_eq!((melting.body_count, melting.collider_count), (0, 0));
        }
        harness.capture_screenshot("clock-melting.png");
        let page = harness.open_clock_settings(&gameplay, UiScreen::PauseClock);
        let page = harness.activate_guarded("pause.clock.events", &page);
        let paused = harness.clock_state();
        harness.assert_clock_stays_paused(&paused);
        let page = harness.change_clock_setting("pause.clock.meltdown", "Off", &page);
        assert_eq!(harness.clock_state().meltdown, paused.meltdown);
        harness.capture_screenshot("clock-meltdown-controls.png");
        harness.activate_guarded("pause.clock.meltdown.play", &page);
        let gameplay = harness.wait_clock_screen(UiScreen::Gameplay, page.revision);
        let draining = harness.clock_wait(&initial, "draining", 2, 10);
        let material = draining.meltdown.unwrap();
        assert!(material.pooled_microunits > 0);
        assert_eq!(material.drained_microunits > 0, !water_lab);
        assert_eq!(material.displaced_microunits > 0, mode.has_displacement());
        assert!(material.water_columns <= scenario_clock::WATER_COLUMNS);
        assert_eq!(draining.scenario_revision, initial.scenario_revision);
        assert!(!draining.settings.events.meltdown);
        harness.capture_screenshot("clock-draining.png");
        harness.pause_guarded(&gameplay);
        let menu = harness.wait_clock_screen(UiScreen::PauseMain, gameplay.revision);
        let paused = harness.clock_state();
        harness.assert_clock_stays_paused(&paused);
        harness.activate_guarded("pause.resume", &menu);
        let reforming = harness.clock_wait(&initial, "reforming", 2, 15);
        let material = reforming.meltdown.unwrap();
        assert_eq!((material.waiting_cells, material.airborne_cells), (0, 0));
        assert_eq!(material.drained_microunits > 0, !water_lab);
        assert!(material.reclaimed_microunits > 0);
        assert!(
            (material.pooled_microunits
                + material.spilling_microunits
                + material.drained_microunits
                + material.reclaimed_microunits)
                .abs_diff(material.initial_microunits)
                <= 3
        );
        assert!(material.spill_parcels <= scenario_clock::MAX_SPILL_PARCELS);
        harness.capture_screenshot("clock-melt-reforming.png");
        let idle = harness.clock_wait(&initial, "idle", 2, 0);
        assert_eq!(idle.meltdown, None);
        assert_eq!((idle.body_count, idle.collider_count), (0, 0));
        assert_eq!(idle.next_event_tick, None);
        harness.capture_screenshot("clock-melt-recovered.png");
        harness.clock_trigger_event(&idle, ClockEventKind::Meltdown);
        harness.clock_wait(&idle, "melting", 3, 30);
        let gameplay = harness.state();
        harness.pause_guarded(&gameplay);
        let menu = harness.wait_clock_screen(UiScreen::PauseMain, gameplay.revision);
        harness.clock_more("pause.restart", &menu);
        let gameplay = harness.wait_clock_screen(UiScreen::Gameplay, menu.revision);
        let restarted = harness.clock_state();
        assert_ne!(restarted.scenario_revision, idle.scenario_revision);
        assert_eq!(restarted.meltdown, None);
        assert_eq!(restarted.event_id, 0);
        assert!(!restarted.settings.events.meltdown);
        harness.pause_guarded(&gameplay);
        let menu = harness.wait_clock_screen(UiScreen::PauseMain, gameplay.revision);
        harness.clock_more("pause.return-to-launcher", &menu);
        let launcher = harness.wait_clock_screen(UiScreen::LauncherMain, menu.revision);
        harness.activate_guarded("launcher.start", &launcher);
        harness.wait_clock_screen(UiScreen::Gameplay, launcher.revision);
        let relaunched = harness.clock_state();
        assert_ne!(relaunched.scenario_revision, restarted.scenario_revision);
        assert_eq!(relaunched.meltdown, None);
        assert!(!relaunched.settings.events.meltdown);
    });
}

#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn duck_runs_jumps_exits_and_supports_live_controls_and_cleanup() {
    run_functional_test("clock-duck", |harness| {
        let state = harness.wait_until_ready();
        let state = harness.activate_until_scenario("clock", state);
        let state = harness.activate_guarded("launcher.settings", &state);
        let state = harness
            .activate_launcher_clock("launcher.settings.clock.event-profile.previous", &state);
        let state =
            harness.activate_launcher_clock("launcher.settings.clock.duck.previous", &state);
        assert_eq!(
            control_value(&state, "launcher.settings.clock.duck.next"),
            Some("Off")
        );
        harness.capture_screenshot("clock-duck-launcher.png");
        harness.activate_guarded("launcher.settings.start", &state);
        let gameplay = harness.wait_clock_screen(UiScreen::Gameplay, state.revision);
        let initial = harness.clock_state();
        harness.clock_trigger_event(&initial, ClockEventKind::Duck);
        // Short door phases are checked at exact simulation ticks in the core
        // tests. A loaded UI runner need not catch a sub-second animation.
        let running = harness.clock_wait(&initial, "running", 1, 140);
        let flap_count = running
            .duck
            .unwrap()
            .flaps
            .iter()
            .filter(|f| f.body_id.is_some())
            .count();
        let surfaces = running
            .duck
            .unwrap()
            .navigation
            .unwrap()
            .planning
            .unwrap()
            .surface_count;
        assert_eq!(
            (running.body_count, running.collider_count),
            (surfaces + 1 + flap_count, surfaces + 1 + flap_count)
        );
        assert!(running.duck.unwrap().jumps >= 1);
        harness.capture_screenshot("clock-duck-running.png");
        let page = harness.open_clock_settings(&gameplay, UiScreen::PauseClock);
        let paused = harness.clock_state();
        harness.assert_clock_stays_paused(&paused);
        assert_eq!(harness.clock_state().duck, paused.duck);
        let page = harness.activate_guarded("pause.clock.events", &page);
        harness.capture_screenshot("clock-duck-controls.png");
        // A second Duck is turned away. Settings say why and stay, and the
        // resident duck goes on once play resumes.
        harness.activate_guarded("pause.clock.duck.play", &page);
        let page = harness.clock_play_refused("The duck is visiting");
        assert_eq!(harness.clock_state().duck, paused.duck);
        let menu = harness.leave_clock_controls(&page);
        harness.activate_guarded("pause.resume", &menu);
        let gameplay = harness.wait_clock_screen(UiScreen::Gameplay, menu.revision);
        let resetting = harness.clock_wait(&initial, "resetting", 1, 5);
        assert_eq!(resetting.scenario_revision, initial.scenario_revision);
        assert!(!resetting.settings.events.duck);
        let duck = resetting.duck.unwrap();
        assert_eq!(duck.outcome, Some(engine_common::ClockDuckOutcome::Exited));
        assert_eq!(duck.cleared_obstacles, duck.obstacle_count);
        let navigation = duck.navigation.unwrap();
        match std::env::var("SPACEWARS_CLOCK_DUCK_PROFILE").as_deref() {
            Ok("flowing") => assert_eq!(
                navigation.jump_profile,
                engine_common::ClockDuckJumpProfile::Flowing
            ),
            Ok("careful") => assert_eq!(
                navigation.jump_profile,
                engine_common::ClockDuckJumpProfile::Careful
            ),
            _ => {} // Mixed selects a concrete personality once per event.
        }
        assert_eq!(navigation.calibrated_jumps, 2);
        assert_eq!(navigation.speed_samples, 9);
        assert!(navigation.wall_tags.iter().all(|tags| *tags > 0));
        let planning = navigation.planning.unwrap();
        if navigation.jump_profile == engine_common::ClockDuckJumpProfile::Flowing {
            assert!(planning.running_jumps > 0);
            assert!(planning.moving_landings > 0);
        } else {
            assert_eq!(planning.running_jumps, 0);
        }
        assert_eq!(duck.jumps, 2 + planning.confirmed_landings);
        assert!(
            planning.confirmed_landings + planning.skipped_platforms
                >= (planning.surface_count - 1) as u32 * 3
        );
        assert_eq!(
            (
                planning.undershoots,
                planning.overshoots,
                planning.wrong_surface_landings
            ),
            (0, 0, 0)
        );
        assert!(navigation.exit_visible);
        let flap_count = duck.flaps.iter().filter(|f| f.body_id.is_some()).count();
        let closing_bodies = if flap_count == 0 {
            0
        } else {
            surfaces + flap_count
        };
        assert_eq!(
            (resetting.body_count, resetting.collider_count),
            (closing_bodies, closing_bodies)
        );
        assert!(
            duck.position_milli.is_none(),
            "the character has left while the doors close"
        );
        harness.capture_screenshot("clock-duck-resetting.png");
        let idle = harness.clock_wait_no_duck(&initial);
        assert_eq!(idle.duck, None);
        assert_eq!(idle.next_event_tick, None);
        harness.capture_screenshot("clock-duck-recovered.png");
        harness.clock_trigger_event(&idle, ClockEventKind::Duck);
        harness.clock_wait(&idle, "running", 2, 60);
        harness.pause_guarded(&gameplay);
        let menu = harness.wait_clock_screen(UiScreen::PauseMain, gameplay.revision);
        harness.clock_more("pause.restart", &menu);
        let gameplay = harness.wait_clock_screen(UiScreen::Gameplay, menu.revision);
        let restarted = harness.clock_state();
        assert_ne!(restarted.scenario_revision, initial.scenario_revision);
        assert_eq!(restarted.duck, None);
        assert_eq!(restarted.body_count, 0);
        assert!(!restarted.settings.events.duck);
        harness.pause_guarded(&gameplay);
        let menu = harness.wait_clock_screen(UiScreen::PauseMain, gameplay.revision);
        harness.clock_more("pause.return-to-launcher", &menu);
        let launcher = harness.wait_clock_screen(UiScreen::LauncherMain, menu.revision);
        harness.activate_guarded("launcher.start", &launcher);
        harness.wait_clock_screen(UiScreen::Gameplay, launcher.revision);
        let relaunched = harness.clock_state();
        assert_eq!(relaunched.duck, None);
        assert_eq!(relaunched.body_count, 0);
        assert!(!relaunched.settings.events.duck);
    });
}

/// Each owner holding the arena, in the order it claimed it, and whether it
/// is a resident.
fn arena_owners(state: &ClockState) -> Vec<(engine_common::ClockArenaOwner, bool)> {
    state
        .arena
        .as_ref()
        .expect("Clock publishes its arena")
        .claims
        .iter()
        .map(|claim| (claim.owner, claim.resident))
        .collect()
}

#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn arena_residents_share_a_visit_refuse_what_has_no_room_and_end_with_the_run() {
    use engine_common::{ClockArenaOwner, ClockArenaUnavailable};
    // The harness starts every clock-arena run with the arena fixture's two
    // owners: the ordinary three balls, and two more near the walls, where
    // every visit's course has ground.
    run_functional_test("clock-arena-residents", |harness| {
        let fixtures = [
            (ClockArenaOwner::Fixture { index: 0 }, true),
            (ClockArenaOwner::Fixture { index: 1 }, true),
        ];
        // A run's arena as it starts: the fixtures alone, with all their
        // balls, in the run's one world.
        let fresh = |state: &ClockState| {
            assert_eq!(arena_owners(state), fixtures);
            let arena = state.arena.as_ref().unwrap();
            let balls: Vec<_> = arena
                .claims
                .iter()
                .map(|claim| claim.population.bodies)
                .collect();
            assert_eq!(balls, [3, 2]);
            let run = arena.accounting;
            assert_eq!(
                (run.granted, run.released, run.refused, run.worlds),
                (2, 0, 0, 1)
            );
        };
        let state = harness.wait_until_ready();
        let state = harness.activate_until_scenario("clock", state);
        let state = harness.activate_guarded("launcher.settings", &state);
        let state = harness
            .activate_launcher_clock("launcher.settings.clock.event-profile.previous", &state);
        assert_eq!(
            control_value(&state, "launcher.settings.clock.event-profile.next"),
            Some("Off")
        );
        harness.activate_guarded("launcher.settings.start", &state);
        harness.wait_clock_screen(UiScreen::Gameplay, state.revision);
        let initial = harness.clock_state();
        fresh(&initial);

        // Idle, the residents keep the arena with all they had while it steps
        // under them.
        let steps = initial.arena.as_ref().unwrap().accounting.steps + 120;
        let deadline = Instant::now() + TRANSITION_TIMEOUT;
        let resting = loop {
            let state = harness.clock_state();
            if state.arena.as_ref().unwrap().accounting.steps >= steps {
                break state;
            }
            assert!(
                Instant::now() < deadline,
                "the arena stopped stepping: {state:?}"
            );
            thread::sleep(POLL_INTERVAL);
        };
        fresh(&resting);
        let arena = resting.arena.as_ref().unwrap();
        assert_eq!(arena.claims, initial.arena.as_ref().unwrap().claims);
        assert!(arena.last_step.is_some());
        // The residents occupy the hills, board sites and the flock's path.
        // Snow reserves the visit's panels before the first duck arrives.
        for event in &resting.events {
            let expected = match event.kind {
                ClockEventKind::Tanks
                | ClockEventKind::Chess
                | ClockEventKind::Evergreen
                | ClockEventKind::CountingSheep => Some(ClockArenaUnavailable::Placement),
                ClockEventKind::Snow => Some(ClockArenaUnavailable::Capacity),
                _ => None,
            };
            assert_eq!(event.blocked_by_arena, expected, "{:?}", event.kind);
        }
        let failure = harness.clock_trigger_refusal(&resting, ClockEventKind::CountingSheep);
        assert_eq!(failure.code, ControlFailureCode::ActionUnavailable);
        assert_eq!(
            failure.message,
            "The sheep need a clear, dry path across the floor"
        );
        let unchanged = failure.current_clock_state.unwrap();
        assert_eq!(unchanged.event_id, resting.event_id);
        assert_eq!(unchanged.arena.unwrap().claims, arena.claims);
        assert!(unchanged.counting_sheep.is_none());
        harness.capture_screenshot("clock-arena-residents.png");

        // A visit joins their world. Beside it, the two leave no room for the
        // largest events, and the client refuses Meltdown for that reason.
        harness.clock_trigger_event(&resting, ClockEventKind::Duck);
        let predicate = ClockStatePredicate {
            scenario_revision: resting.scenario_revision,
            lifecycle: None,
            event_kind: Some(ClockEventKind::Duck),
            phase: None,
            event_id: Some(1),
            min_phase_tick: 0,
        };
        let result = harness
            .client
            .wait_for_clock_state(&predicate, TRANSITION_TIMEOUT);
        let visiting = harness.require_clock(&format!("clock wait {predicate:?}"), result);
        let refusal = harness.clock_trigger_refusal(&visiting, ClockEventKind::Meltdown);
        assert_eq!(refusal.code, ControlFailureCode::ActionUnavailable);
        assert_eq!(refusal.message, ClockArenaUnavailable::Capacity.notice());
        // The client refused from what Clock published, so the arena was
        // never asked.
        let refused = refusal
            .current_clock_state
            .expect("the state it refused in");
        let owners = arena_owners(&refused);
        assert_eq!(owners[..2], fixtures);
        assert!(owners.contains(&(ClockArenaOwner::Visit, false)));
        let run = refused.arena.as_ref().unwrap().accounting;
        assert_eq!((run.refused, run.worlds), (0, 1));
        // The spider's room is Meltdown's, so it is refused with them; Tanks
        // admits Duck visits and is refused by capacity alongside the other
        // heavy arena events, while Chess and Evergreen are refused by placement.
        for event in &refused.events {
            let expected = if matches!(
                event.kind,
                ClockEventKind::Chess | ClockEventKind::Evergreen
            ) {
                Some(ClockArenaUnavailable::Placement)
            } else {
                matches!(
                    event.kind,
                    ClockEventKind::Aquarium
                        | ClockEventKind::Explosion
                        | ClockEventKind::Coins
                        | ClockEventKind::Meltdown
                        | ClockEventKind::Snow
                        | ClockEventKind::Spider
                        | ClockEventKind::Tanks
                )
                .then_some(ClockArenaUnavailable::Capacity)
            };
            assert_eq!(event.blocked_by_arena, expected, "{:?}", event.kind);
        }
        harness.capture_screenshot("clock-arena-visit.png");

        // A restart ends the run with its residents and the visit, and the
        // next starts anew, as does a new start from the launcher.
        let gameplay = harness.state();
        harness.pause_guarded(&gameplay);
        let menu = harness.wait_clock_screen(UiScreen::PauseMain, gameplay.revision);
        harness.clock_more("pause.restart", &menu);
        let gameplay = harness.wait_clock_screen(UiScreen::Gameplay, menu.revision);
        let restarted = harness.clock_state();
        assert_ne!(restarted.scenario_revision, initial.scenario_revision);
        assert_eq!(restarted.duck, None);
        fresh(&restarted);
        harness.pause_guarded(&gameplay);
        let menu = harness.wait_clock_screen(UiScreen::PauseMain, gameplay.revision);
        harness.clock_more("pause.return-to-launcher", &menu);
        let launcher = harness.wait_clock_screen(UiScreen::LauncherMain, menu.revision);
        harness.activate_guarded("launcher.start", &launcher);
        harness.wait_clock_screen(UiScreen::Gameplay, launcher.revision);
        let relaunched = harness.clock_state();
        assert_ne!(relaunched.scenario_revision, restarted.scenario_revision);
        fresh(&relaunched);
    });
}

#[test]
#[ignore = "requires display and the complete ordinary-speed sunlight/aftermath sequence"]
fn ceiling_opening_raster_normal_speed_and_aftermath() {
    ceiling_sequence("clock-ceiling-raster", "raster");
}
fn ceiling_sequence(name: &'static str, renderer: &'static str) {
    run_functional_test_with_backend(name, "winit-femtovg", |h| {
        let provenance = ceiling_source_provenance(h);
        let ready = h.wait_until_ready();
        let page = h.activate_until_scenario("clock", ready);
        let mut page = h.activate_guarded("launcher.settings", &page);
        page = h.activate_launcher_clock("launcher.settings.clock.event-profile.previous", &page);
        h.activate_guarded("launcher.settings.start", &page);
        h.wait_clock_screen(UiScreen::Gameplay, page.revision);
        let initial = h.clock_state();
        assert_eq!(initial.profile, "off");
        assert_eq!(initial.grass.as_ref().unwrap().intensity, 50);
        // Measure checkpoints from the accepted request, not the earlier read.
        let origin = h
            .clock_trigger_event(&initial, ClockEventKind::Grass)
            .simulation_tick;
        let start = Instant::now();
        let mut checkpoints = [
            (1, "opening"),
            (6, "material-arrival"),
            (30, "early-growth"),
            (180, "paid-growth"),
            (304, "hold-end"),
            (335, "partial-closing"),
            (366, "closed"),
            (426, "aftermath-60"),
            (486, "aftermath-120"),
            (546, "aftermath-180"),
            (666, "aftermath-300"),
        ]
        .into_iter()
        .peekable();
        let mut history = Vec::new();
        let mut readings = std::collections::BTreeSet::new();
        let mut hold_shoots = 0;
        let mut mat_at_close = 0;
        loop {
            let current = h.clock_state();
            // The client can report the accepted request before its first simulation tick.
            if current.trigger_pending {
                assert!(
                    start.elapsed() < TRANSITION_TIMEOUT,
                    "Grass trigger stayed pending"
                );
                thread::sleep(POLL_INTERVAL);
                continue;
            }
            let g = current.grass.as_ref().unwrap();
            let seconds = current.simulation_tick.saturating_sub(origin) / 60;
            readings.insert(current.reading);
            assert_eq!(g.ceiling_sequence, 1);
            assert_eq!(g.optical_refusals, 0);
            assert_eq!(g.soil_added, g.soil_retained as u64 + g.soil_exported);
            assert!(g.living_tissues <= 64 && g.soil_retained <= 2880);
            // Grass and the retained mat each answer to their own budget.
            assert!(g.moss_tissues + g.moss_dead <= 18);
            assert_eq!(
                g.ceiling_planned_material,
                g.ceiling_pending_material as u64
                    + g.ceiling_committed_material
                    + g.ceiling_cancelled_material
            );
            if checkpoints.peek().is_some_and(|(at, _)| seconds >= *at) {
                let (at, label) = checkpoints.next().unwrap();
                if label == "opening" {
                    assert_eq!(g.ceiling_phase, "opening");
                }
                if label == "material-arrival" {
                    assert_eq!(g.ceiling_deliveries, 1);
                    assert_eq!(g.seeded, 3);
                }
                if label == "hold-end" {
                    assert_eq!(g.ceiling_phase, "open");
                    assert!(g.shoots > 0 && g.development.iter().all(|v| *v > 0));
                    assert!(g.maintenance.iter().all(|v| *v > 0));
                    hold_shoots = g.shoots;
                }
                if label == "partial-closing" {
                    assert_eq!(g.ceiling_phase, "closing");
                    assert!((100..900).contains(&g.ceiling_opening_milli));
                    // Nothing is admitted while the ceiling is still closing.
                    assert_eq!(g.moss_tissues, 0);
                }
                if at >= 366 {
                    assert_eq!(g.ceiling_phase, "closed");
                }
                if label == "closed" {
                    // Succession is admitted at the boundary the hold ends on,
                    // one mat per opening, while the lit patch is still whole.
                    assert!(g.moss_tissues > 0);
                    assert_eq!(g.living_tissues, 64);
                    mat_at_close = g.moss_tissues;
                }
                if label == "aftermath-60" {
                    assert!(g.shoots > 0 && g.stressed_tissues > 0);
                    // Checkpoints are sampled against a real clock, so growth
                    // is only required to hold, not to have advanced yet.
                    assert!(g.moss_tissues >= mat_at_close);
                }
                if label == "aftermath-120" {
                    assert!(g.shoots > 0 && g.stressed_tissues > 0);
                }
                if label == "aftermath-180" {
                    assert_eq!(g.shoots, 0);
                }
                if label == "aftermath-300" {
                    // The grass is gone and the mat is what the floor keeps:
                    // the dim room saturates moss where it shades a blade out.
                    assert!(g.shoots < hold_shoots);
                    assert!(g.moss_tissues > mat_at_close && g.moss_dead == 0);
                    assert!(g.living_tissues < 64);
                }
                let capture = format!("ceiling-{renderer}-{at:03}-{label}.png");
                h.capture_screenshot(&capture);
                write_json(
                    &h.run_path()
                        .join(format!("ceiling-{renderer}-{at:03}-{label}.json")),
                    &current,
                );
                history.push(serde_json::json!({"label":label,"simulation_seconds":seconds,
                    "wall_seconds":start.elapsed().as_secs_f64(),"capture":capture,"state":current}));
                write_json(
                    &h.run_path().join("ceiling-sequence.json"),
                    &serde_json::json!({
                    "seed":4242,"renderer":renderer,"playback":1,"room_intensity":50,
                    "lamp_plant_light":false,
                    "opening_seconds":5,"hold_seconds":300,"closing_seconds":60,
                    "grace_seconds":60,"damage_per_second":1,
                    "source_commit":provenance["source_commit"],
                    "client_sha256":provenance["client_sha256"],
                    "source_manifest_sha256":provenance["source_manifest_sha256"],"history":history}),
                );
            }
            if checkpoints.peek().is_none() {
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(900),
                "normal-speed ceiling sequence exceeded deadline"
            );
            thread::sleep(Duration::from_millis(100));
        }
        assert!(
            readings.len() >= 5,
            "Clock readings must continue through sunlight and aftermath"
        );
        // A retained mat is not grass occupancy, so the next opening still
        // delivers its layer and still plants its batch over the cover the
        // last one left. Only the admission is sampled at this speed; the
        // deterministic sequence belongs to the scenario contracts.
        // Reseeding answers to grass occupancy, and the patch still holds its
        // last tissues at the final checkpoint, so wait for it to retire
        // first. Otherwise the refusal under test is the old patch's, not the
        // mat's, and the mat outliving the patch is the claim being made here.
        let cleared = Instant::now();
        let mats = loop {
            let current = h.clock_state();
            let g = current.grass.as_ref().unwrap();
            if g.living_tissues == 0 {
                assert!(
                    g.moss_tissues > 0,
                    "the mat must outlive the patch it succeeded"
                );
                break g.moss_tissues;
            }
            assert!(
                cleared.elapsed() < Duration::from_secs(240),
                "the grass patch must retire before the mat is asked to share"
            );
            thread::sleep(Duration::from_millis(100));
        };
        let succeeded = h.clock_state();
        h.clock_trigger_event(&succeeded, ClockEventKind::Grass);
        let reseed = Instant::now();
        loop {
            let current = h.clock_state();
            let g = current.grass.as_ref().unwrap();
            if g.ceiling_sequence == 2 && g.ceiling_deliveries == 2 && g.seeded > 0 {
                assert_eq!(g.seeded, 3);
                assert_eq!(g.refusal, None);
                assert!(g.moss_tissues >= mats);
                h.capture_screenshot(&format!("ceiling-{renderer}-reseeded.png"));
                break;
            }
            assert!(
                reseed.elapsed() < Duration::from_secs(120),
                "a later opening must reseed over the retained mat"
            );
            thread::sleep(Duration::from_millis(100));
        }
        let before = h.clock_state();
        let gameplay = h.state();
        let page = h.open_clock_settings(&gameplay, UiScreen::PauseClock);
        let page = h.leave_clock_controls(&page);
        h.clock_more("pause.restart", &page);
        h.wait_clock_screen(UiScreen::Gameplay, page.revision);
        let restarted = h.clock_state();
        assert!(restarted.scenario_revision > before.scenario_revision);
        assert_eq!(restarted.grass.as_ref().unwrap().ceiling_sequence, 0);
        assert_eq!(restarted.grass.as_ref().unwrap().soil_retained, 0);
    });
}

#[test]
#[ignore = "requires display and same-pose moving-blocker captures"]
fn ceiling_opening_raster_moving_blocker_evidence() {
    ceiling_moving_blocker("clock-ceiling-moving-raster", "raster");
}

fn ceiling_moving_blocker(name: &'static str, renderer: &'static str) {
    run_functional_test_with_backend(name, "winit-femtovg", |h| {
        let sources = ceiling_source_provenance(h);
        let provenance = json!({"seed":4242,"renderer":renderer,"backend":"winit-femtovg",
            "playback":1,"room_intensity":50,"opening_seconds":5,"hold_seconds":300,"closing_seconds":60,
            "source_commit":sources["source_commit"],
            "source_manifest_sha256":sources["source_manifest_sha256"],
            "client_sha256":sources["client_sha256"],
            "capture_method":"public pause, fresh state, screenshot, identical fresh state, resume",
            "controller_script":"North takeover; Right until x > aperture.right+16; Left until x < right-4; Left until x < midpoint+4; Right until x > right+16; 100ms direction leases, with at most six 100ms East jumps at the grounded soil lip (x < right+10)",
            "camera_height_world":480,
            "presentation_note":"Pause menu is visible; inspect the left-margin beam outside the central menu."});
        write_json(
            &h.run_path().join("ceiling-moving-provenance.json"),
            &provenance,
        );
        let ready = h.wait_until_ready();
        let page = h.activate_until_scenario("clock", ready);
        let mut page = h.activate_guarded("launcher.settings", &page);
        page = h.activate_launcher_clock("launcher.settings.clock.event-profile.previous", &page);
        h.activate_guarded("launcher.settings.start", &page);
        h.wait_clock_screen(UiScreen::Gameplay, page.revision);
        let initial = h.clock_state();
        assert_eq!(initial.profile, "off");
        h.clock_trigger_event(&initial, ClockEventKind::Grass);
        let start = Instant::now();
        // Wait for the transient Grass notice/cooldown, retaining its independent
        // sunlight owner, before submitting a public Duck trigger.
        loop {
            let s = h.clock_state();
            if s.can_trigger && s.grass.as_ref().unwrap().ceiling_phase == "open" {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(90));
            thread::sleep(Duration::from_millis(25));
        }
        let mut history = Vec::new();
        let s = h.clock_state();
        h.clock_trigger_event(&s, ClockEventKind::Duck);
        loop {
            let s = h.clock_state();
            if s.duck.as_ref().is_some_and(|d| d.position_milli.is_some()) {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(100));
            thread::sleep(Duration::from_millis(20));
        }
        // Public North takes over the existing body without teleporting it.
        ceiling_drive_input(h, spacewars_control::InputButton::North);
        assert!(h.clock_state().player_duck.is_some());
        let mut stage = 0;
        let mut hops = 0;
        let mut stage_started = Instant::now();
        let mut crossing_samples = Vec::new();
        let source_id = h
            .clock_state()
            .grass
            .unwrap()
            .ceiling_optics
            .unwrap()
            .source_id;
        loop {
            let s = h.clock_state();
            let optics = s.grass.as_ref().unwrap().ceiling_optics.as_ref().unwrap();
            assert_eq!(optics.simulation_tick, s.simulation_tick);
            assert_eq!(optics.geometry_generation, s.simulation_tick);
            let [a, b, _] = optics.aperture_milli;
            let x = s
                .player_duck
                .as_ref()
                .and_then(|d| d.duck.position_milli)
                .expect("controlled solid remains present")[0];
            // Use the actual span in millimeters. The entering pose is
            // just inside the right edge, the crossing near the center.
            // Leave room to coast while the client handles the pause.
            let span = b - a;
            let reached = match stage {
                0 | 3 => x > b + span / 2,
                1 => x < b - span / 8,
                2 => x < (a + b) / 2 + span / 8,
                _ => unreachable!(),
            };
            if reached {
                let label = ["before-entry", "entering", "crossing", "leaving"][stage];
                let frozen = ceiling_frozen_capture(h, renderer, label, start, &mut history);
                assert_eq!(frozen.source_id, source_id, "one source owns the crossing");
                if stage == 2 {
                    crossing_samples = frozen
                        .samples
                        .iter()
                        .enumerate()
                        .filter_map(|(i, s)| {
                            (s.sunlight == 0
                                && s.first_blocker.is_some()
                                && s.first_blocker == frozen.moving_blocker)
                                .then_some(i)
                        })
                        .collect();
                    assert!(
                        !crossing_samples.is_empty(),
                        "captured crossing must contain a Duck shadow"
                    );
                }
                if stage == 3 {
                    assert!(
                        crossing_samples
                            .iter()
                            .any(|i| frozen.samples[*i].sunlight > 0),
                        "light returns at a previously Duck-shadowed receiver after departure"
                    );
                    break;
                }
                stage += 1;
                stage_started = Instant::now();
            }
            // A short press can stop at the lip of the retained soil.
            // Jump with the public East button and steer in the air.
            let duck = &s.player_duck.as_ref().unwrap().duck;
            write_json(
                &h.run_path().join("ceiling-moving-progress.json"),
                &json!({"stage":stage,"simulation_tick":s.simulation_tick,
                    "wall_seconds":start.elapsed().as_secs_f64(),"position_milli":duck.position_milli,
                    "velocity_milli":s.player_duck.as_ref().unwrap().velocity_milli,
                    "grounded":duck.grounded,"hops":hops,"aperture_milli":optics.aperture_milli}),
            );
            assert!(
                stage_started.elapsed() < Duration::from_secs(30),
                "controlled blocker made no stage progress; stage={stage}; see ceiling-moving-progress.json"
            );
            if stage == 1 && duck.grounded && x < b + span / 3 {
                hops += 1;
                assert!(hops <= 6, "bounded soil lip jump attempts");
                ceiling_drive_input(h, spacewars_control::InputButton::East);
            }
            assert!(
                start.elapsed() < Duration::from_secs(180),
                "controlled blocker stalled; stage={stage}"
            );
            ceiling_drive_input(
                h,
                if stage == 1 || stage == 2 {
                    spacewars_control::InputButton::Left
                } else {
                    spacewars_control::InputButton::Right
                },
            );
        }
        write_json(
            &h.run_path().join("ceiling-moving-summary.json"),
            &json!({"provenance":provenance,"history":history,"canonical_shadow_observed":true}),
        );
    });
}

/// Source commit, a digest of the workspace Rust/Slint sources and Cargo
/// manifests, and the client executable digest for ceiling evidence records.
fn ceiling_source_provenance(h: &mut FunctionalHarness) -> Value {
    use sha2::{Digest, Sha256};
    let revision = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(workspace_root())
        .output()
        .unwrap();
    assert!(revision.status.success());
    let listing = Command::new("git")
        .args([
            "ls-files",
            "--cached",
            "--others",
            "--exclude-standard",
            "-z",
        ])
        .current_dir(workspace_root())
        .output()
        .unwrap();
    assert!(listing.status.success());
    let paths: std::collections::BTreeSet<_> = listing
        .stdout
        .split(|b| *b == 0)
        .filter_map(|p| std::str::from_utf8(p).ok())
        .filter(|p| {
            *p == "Cargo.lock"
                || *p == "Cargo.toml"
                || ((p.starts_with("crates/") || p.starts_with("scenarios/"))
                    && (p.ends_with(".rs") || p.ends_with(".slint") || p.ends_with(".toml")))
        })
        .collect();
    let sources: Vec<_> = paths
        .iter()
        .map(|path| {
            let bytes = fs::read(workspace_root().join(path)).unwrap();
            (*path, format!("{:x}", Sha256::digest(bytes)))
        })
        .collect();
    write_json(&h.run_path().join("ceiling-source-files.json"), &sources);
    let executable = fs::read(env!("CARGO_BIN_EXE_engine-client")).unwrap();
    json!({
        "source_commit": String::from_utf8_lossy(&revision.stdout).trim(),
        "source_manifest_sha256": format!("{:x}", Sha256::digest(serde_json::to_vec(&sources).unwrap())),
        "client_sha256": format!("{:x}", Sha256::digest(&executable)),
    })
}

fn ceiling_drive_input(h: &mut FunctionalHarness, button: spacewars_control::InputButton) {
    let state = h.state();
    let mut request = spacewars_control::InputPressRequest::new(&state, button);
    request.hold_ms = 100;
    let result = h
        .client
        .input_press_before(&request, request_deadline())
        .unwrap();
    assert_eq!(
        result.release_reason,
        spacewars_control::InputReleaseReason::Elapsed
    );
    assert_eq!(result.state.screen, UiScreen::Gameplay);
    h.history
        .push(json!({"command":"input press","request":request,"result":result}));
}

fn ceiling_frozen_capture(
    h: &mut FunctionalHarness,
    renderer: &str,
    label: &str,
    start: Instant,
    history: &mut Vec<Value>,
) -> engine_common::ClockCeilingOptics {
    use sha2::{Digest, Sha256};
    let gameplay = h.state();
    h.pause_guarded(&gameplay);
    let menu = h.wait_clock_screen(UiScreen::PauseMain, gameplay.revision);
    let before = h.clock_state();
    assert!(before.paused);
    let optics = before
        .grass
        .as_ref()
        .unwrap()
        .ceiling_optics
        .as_ref()
        .unwrap();
    assert_eq!(optics.simulation_tick, before.simulation_tick);
    if matches!(label, "entering" | "crossing") {
        let x = before
            .player_duck
            .as_ref()
            .and_then(|d| d.duck.position_milli)
            .unwrap()[0];
        assert!(
            optics.aperture_milli[0] < x && x < optics.aperture_milli[1],
            "frozen capture missed the aperture; retain failure evidence"
        );
    }
    let capture = format!("ceiling-{renderer}-blocker-{label}.png");
    let path = h.capture_screenshot(&capture);
    let capture_sha256 = format!("{:x}", Sha256::digest(fs::read(path).unwrap()));
    let frozen = optics.clone();
    let after = h.clock_state();
    assert_eq!(
        before, after,
        "capture must use exactly the queried solid pose"
    );
    let record = json!({"label":label,"capture":capture,"wall_seconds":start.elapsed().as_secs_f64(),
        "simulation_tick":before.simulation_tick,"state":before,"capture_sha256":capture_sha256});
    write_json(
        &h.run_path()
            .join(format!("ceiling-{renderer}-blocker-{label}.json")),
        &record,
    );
    history.push(record);
    // Save incrementally so a failed later pose preserves useful evidence.
    write_json(&h.run_path().join("ceiling-moving-history.json"), history);
    h.activate_guarded("pause.resume", &menu);
    h.wait_clock_screen(UiScreen::Gameplay, menu.revision);
    frozen
}

impl FunctionalHarness {
    /// The Clock's state once `done` holds for it, within `timeout`. Only
    /// the last state read goes into the history.
    fn clock_until(
        &mut self,
        what: &str,
        timeout: Duration,
        done: impl Fn(&ClockState) -> bool,
    ) -> ClockState {
        let deadline = Instant::now() + timeout;
        loop {
            let result = self.client.clock_state_before(request_deadline());
            let matched = result.as_ref().is_ok_and(&done);
            if matched || result.is_err() || Instant::now() >= deadline {
                let state = self.require_clock(&format!("clock state until {what}"), result);
                assert!(matched, "{what} never came: {state:?}");
                return state;
            }
            thread::sleep(POLL_INTERVAL);
        }
    }

    /// The Clock's state once a visit to the chess board holds the event
    /// slot as event `event_id`, in `phase` if one is named.
    fn chess_wait(
        &mut self,
        state: &ClockState,
        phase: Option<&str>,
        event_id: u64,
        timeout: Duration,
    ) -> ClockState {
        let predicate = ClockStatePredicate {
            scenario_revision: state.scenario_revision,
            lifecycle: Some("active".into()),
            event_kind: Some(ClockEventKind::Chess),
            phase: phase.map(Into::into),
            event_id: Some(event_id),
            min_phase_tick: 0,
        };
        let result = self.client.wait_for_clock_state(&predicate, timeout);
        self.require_clock(&format!("clock wait {predicate:?}"), result)
    }
}

#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn chess_play_pause_refusals_and_next_through_the_real_client() {
    use engine_common::{ClockArenaOwner, ClockChessEnding, ClockChessRefusal};
    run_functional_test("clock-chess-play", |h| {
        let page = h.wait_until_ready();
        let page = h.activate_until_scenario("clock", page);
        let page = h.activate_guarded("launcher.settings", &page);
        let page =
            h.activate_launcher_clock("launcher.settings.clock.event-profile.previous", &page);
        h.activate_guarded("launcher.settings.start", &page);
        let gameplay = h.wait_clock_screen(UiScreen::Gameplay, page.revision);
        let initial = h.clock_state();
        assert_eq!(initial.profile, "off");
        assert!(initial.chess.is_none());
        let run = initial.chess_run.as_ref().expect("the run's chess");
        assert_eq!((run.visits, run.current_match.as_ref()), (0, None));

        // Play on the Chess row brings the birds, and their visit holds the
        // event slot.
        let page = h.open_clock_settings(&gameplay, UiScreen::PauseClock);
        let page = h.activate_guarded("pause.clock.events", &page);
        assert_eq!(control_value(&page, "pause.clock.chess"), Some("On"));
        h.activate_guarded("pause.clock.chess.play", &page);
        let gameplay = h.wait_clock_screen(UiScreen::Gameplay, page.revision);
        let visiting = h.chess_wait(&initial, None, 1, TRANSITION_TIMEOUT);
        let chess = visiting.chess.as_ref().expect("the visit");
        assert_eq!(
            (chess.visit_id, chess.match_number, chess.actions),
            (1, 1, 0)
        );
        assert_eq!(chess.ending, None);
        assert_eq!(
            chess.elapsed_ticks + chess.remaining_ticks,
            scenario_clock::chess::VISIT_TICKS
        );
        let run = visiting.chess_run.as_ref().unwrap();
        assert_eq!(run.visits, 1);
        assert_eq!(run.current_match.as_ref().map(|game| game.number), Some(1));
        // The board and its birds hold the arena alone, and every event,
        // Chess too, waits for them to leave.
        assert_eq!(arena_owners(&visiting), [(ClockArenaOwner::Chess, false)]);
        assert!(visiting.events.iter().all(|event| event.blocked_by_chess));
        for kind in [ClockEventKind::Rain, ClockEventKind::Chess] {
            let busy = h.clock_trigger_refusal(&visiting, kind);
            assert_eq!(busy.code, ControlFailureCode::ActionUnavailable);
            assert_eq!(
                busy.message,
                "The birds are playing chess; wait for them and their board to leave"
            );
        }
        h.capture_screenshot("clock-chess-visit.png");

        // The pause menu holds the visit still. Play on the Chess row again
        // is turned away and recorded, Settings say why and stay, and the
        // same visit goes on once play resumes.
        let page = h.open_clock_settings(&gameplay, UiScreen::PauseClockEvents);
        let paused = h.clock_state();
        h.assert_clock_stays_paused(&paused);
        h.activate_guarded("pause.clock.chess.play", &page);
        let page = h.clock_play_refused("The birds are playing chess");
        let refused = h.clock_state();
        let refusal = refused.chess_run.as_ref().unwrap().last_refusal.unwrap();
        assert_eq!(refusal.refusal, ClockChessRefusal::Busy);
        assert_eq!(refusal.tick, paused.simulation_tick);
        assert!(refused.paused);
        assert_eq!(refused.chess.as_ref().map(|chess| chess.visit_id), Some(1));
        let menu = h.leave_clock_controls(&page);
        h.activate_guarded("pause.resume", &menu);
        h.wait_clock_screen(UiScreen::Gameplay, menu.revision);

        // Next, a controller's right shoulder, has the birds pack up, and a
        // second Next while they do starts nothing.
        ceiling_drive_input(h, spacewars_control::InputButton::RightShoulder);
        let packing = h.clock_until("packing up", TRANSITION_TIMEOUT, |state| {
            state
                .chess
                .as_ref()
                .is_some_and(|chess| chess.ending.is_some())
        });
        assert_eq!(
            packing.chess.as_ref().unwrap().ending,
            Some(ClockChessEnding::Next)
        );
        ceiling_drive_input(h, spacewars_control::InputButton::RightShoulder);
        let still = h.clock_state();
        let chess = still.chess.as_ref().expect("the birds packing up");
        assert_eq!(
            (chess.visit_id, chess.ending),
            (1, Some(ClockChessEnding::Next))
        );
        assert_eq!(
            (still.event_kind, still.event_id),
            (Some(ClockEventKind::Chess), 1)
        );

        // Once they have gone, the run keeps how the visit ended and the
        // match in hand, and the arena is empty again.
        let idle = h.clock_wait(&initial, "idle", 1, 0);
        assert!(idle.chess.is_none());
        let run = idle.chess_run.as_ref().unwrap();
        let departure = run.last_departure.expect("the visit's departure");
        assert_eq!(
            (departure.visit_id, departure.ending, departure.cut_short),
            (1, ClockChessEnding::Next, None)
        );
        assert!(departure.elapsed_ticks < scenario_clock::chess::VISIT_TICKS);
        assert!(departure.tick <= idle.simulation_tick);
        assert_eq!(run.visits, 1);
        assert_eq!(run.current_match.as_ref().map(|game| game.number), Some(1));
        assert!(arena_owners(&idle).is_empty());
        assert!(idle.events.iter().all(|event| !event.blocked_by_chess));
    });
}

#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn chess_schedule_switch_trigger_and_restart_through_the_real_client() {
    use engine_common::{ClockChessEnding, ClockEventProfile, ClockEvents};
    // Demo, with Chess the only event switched on, so that the schedule
    // brings the birds six to ten seconds after the Clock starts.
    let mut settings = engine_common::Settings::default();
    settings.launch.scenario = "clock".into();
    settings.clock.event_profile = ClockEventProfile::Demo;
    settings.clock.events = ClockEvents {
        falling: false,
        color_cycle: false,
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
        chess: true,
        snow: false,
        evergreen: false,
        cocoa: false,
        life: false,
        santa: false,
        new_year: false,
        counting_sheep: false,
        calendar: false,
        night_sky: false,
    };
    run_functional_test_with_settings(
        "clock-chess-schedule",
        "winit-software",
        4242,
        Some(settings),
        |h| {
            let page = h.wait_until_ready();
            assert_eq!(page.selected_scenario, "clock");
            h.activate_guarded("launcher.start", &page);
            let gameplay = h.wait_clock_screen(UiScreen::Gameplay, page.revision);
            let initial = h.clock_state();
            assert_eq!(initial.profile, "demo");
            assert!(
                initial
                    .events
                    .iter()
                    .all(|event| event.enabled == (event.kind == ClockEventKind::Chess))
            );
            assert!(
                initial
                    .next_event_tick
                    .is_some_and(|tick| tick <= initial.simulation_tick + 600)
            );

            // The schedule brings the birds, and they play the match on.
            h.chess_wait(&initial, Some("playing"), 1, Duration::from_secs(30));
            let moved = h.clock_until("the first move", Duration::from_secs(20), |state| {
                state.chess.as_ref().is_some_and(|chess| chess.actions > 0)
            });
            assert_eq!(moved.chess.as_ref().unwrap().visit_id, 1);
            let game = moved
                .chess_run
                .as_ref()
                .unwrap()
                .current_match
                .clone()
                .unwrap();
            assert_eq!(game.number, 1);
            assert!(game.last_move.is_some());
            h.capture_screenshot("clock-chess-playing.png");

            // Switched off in Settings, Chess has the birds pack up at once,
            // before the Clock goes on.
            let page = h.open_clock_settings(&gameplay, UiScreen::PauseClock);
            let page = h.activate_guarded("pause.clock.events", &page);
            let page = h.change_clock_setting("pause.clock.chess", "Off", &page);
            let configured = h.clock_state();
            assert!(!configured.settings.events.chess);
            assert_eq!(
                configured.chess.as_ref().unwrap().ending,
                Some(ClockChessEnding::SwitchedOff)
            );
            let page = h.leave_clock_controls(&page);
            h.activate_guarded("pause.resume", &page);
            h.wait_clock_screen(UiScreen::Gameplay, page.revision);
            let idle = h.clock_wait(&initial, "idle", 1, 0);
            let run = idle.chess_run.clone().unwrap();
            let departure = run.last_departure.unwrap();
            assert_eq!(
                (departure.visit_id, departure.ending, departure.cut_short),
                (1, ClockChessEnding::SwitchedOff, None)
            );
            let kept = run.current_match.unwrap();
            assert_eq!(kept.number, 1);
            assert!(kept.actions >= game.actions);

            // A trigger brings them with the switch off, and the next visit
            // sets out the match where the last one left it.
            h.clock_trigger_event(&idle, ClockEventKind::Chess);
            let next = h.chess_wait(&idle, None, 2, TRANSITION_TIMEOUT);
            let chess = next.chess.as_ref().unwrap();
            assert_eq!(
                (chess.visit_id, chess.match_number, chess.actions),
                (2, 1, kept.actions)
            );
            assert_eq!(next.chess_run.as_ref().unwrap().visits, 2);

            // A restart ends the visit and the match, and Chess stays off.
            let gameplay = h.state();
            let page = h.open_clock_settings(&gameplay, UiScreen::PauseClock);
            let page = h.leave_clock_controls(&page);
            h.clock_more("pause.restart", &page);
            h.wait_clock_screen(UiScreen::Gameplay, page.revision);
            let restarted = h.clock_state();
            assert_ne!(restarted.scenario_revision, initial.scenario_revision);
            assert!(restarted.chess.is_none());
            let run = restarted.chess_run.as_ref().unwrap();
            assert_eq!((run.visits, run.current_match.as_ref()), (0, None));
            assert_eq!(restarted.settings, configured.settings);
            let deadline = Instant::now() + TRANSITION_TIMEOUT;
            loop {
                let saved: engine_common::Settings = toml::from_str(
                    &fs::read_to_string(h.run_path().join("config/settings.toml")).unwrap(),
                )
                .unwrap();
                if saved.clock == configured.settings {
                    break;
                }
                assert!(Instant::now() < deadline, "the Chess switch was not saved");
                thread::sleep(POLL_INTERVAL);
            }
        },
    );
}

#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn chess_a_player_who_would_join_sends_the_birds_home_through_the_real_client() {
    use engine_common::{ClockChessEnding, ClockEventProfile};
    // With the events off, so that only the trigger brings the birds.
    let mut settings = engine_common::Settings::default();
    settings.launch.scenario = "clock".into();
    settings.clock.event_profile = ClockEventProfile::Off;
    run_functional_test_with_settings(
        "clock-chess-player",
        "winit-software",
        4242,
        Some(settings),
        |h| {
            let page = h.wait_until_ready();
            assert_eq!(page.selected_scenario, "clock");
            h.activate_guarded("launcher.start", &page);
            h.wait_clock_screen(UiScreen::Gameplay, page.revision);
            let initial = h.clock_state();
            assert_eq!(initial.profile, "off");
            h.clock_trigger_event(&initial, ClockEventKind::Chess);
            let playing = h.chess_wait(&initial, Some("playing"), 1, Duration::from_secs(20));
            assert!(playing.player_duck.is_none());

            // A player's press to join, a controller's North, has the birds
            // pack up and go, as Next does. The player gets no duck while
            // they do, and a second press does no more.
            for press in 1..=2 {
                ceiling_drive_input(h, spacewars_control::InputButton::North);
                let packing = h.clock_until("packing up", TRANSITION_TIMEOUT, |state| {
                    state
                        .chess
                        .as_ref()
                        .is_some_and(|chess| chess.ending.is_some())
                });
                let chess = packing.chess.as_ref().unwrap();
                assert_eq!(
                    (chess.visit_id, chess.ending),
                    (1, Some(ClockChessEnding::Player)),
                    "press {press}"
                );
                assert!(packing.player_duck.is_none(), "press {press}");
            }
            h.capture_screenshot("clock-chess-player-packing.png");

            // Once they and their board have gone, the run says that they
            // went for the player. Nothing waited for them, and the next
            // press brings the player's duck.
            let idle = h.clock_wait(&initial, "idle", 1, 0);
            let run = idle.chess_run.as_ref().unwrap();
            let departure = run.last_departure.expect("the visit's departure");
            assert_eq!(
                (departure.visit_id, departure.ending, departure.cut_short),
                (1, ClockChessEnding::Player, None)
            );
            assert!(idle.chess.is_none() && idle.player_duck.is_none());
            ceiling_drive_input(h, spacewars_control::InputButton::North);
            let joined = h.clock_until("the player's duck", TRANSITION_TIMEOUT, |state| {
                state.player_duck.is_some()
            });
            assert!(joined.chess.is_none());
            assert_eq!(joined.chess_run.as_ref().unwrap().visits, 1);
        },
    );
}

#[test]
#[ignore = "requires an explicit display and takes about two minutes; run it on demand under Xvfb"]
fn chess_a_match_over_visits_ends_with_its_run_and_saves_nothing_through_the_real_client() {
    use engine_common::ClockEventProfile;
    // With the events off, so that only the trigger brings the birds.
    let mut settings = engine_common::Settings::default();
    settings.launch.scenario = "clock".into();
    settings.clock.event_profile = ClockEventProfile::Off;
    run_functional_test_with_settings(
        "clock-chess-match",
        "winit-software",
        4242,
        Some(settings),
        |h| {
            let initial = start_clock(h);
            // From here on, nothing under the client's configuration changes
            // through the visits, sending the birds home, leaving the Clock
            // and restarting the app.
            let config = h.run_path().join("config");
            let stored = files_under(&config);

            // Three visits play the run's first match on, with three
            // actions, one and two, so that each opens with the other
            // side's move. Each sets out the match where the last left it.
            let mut first = Followed::new();
            let mut state = initial.clone();
            for (visit_id, plays) in [(1, 3), (2, 1), (3, 2)] {
                let playing = h.chess_play(&mut first, &state, visit_id, plays);
                state = h.chess_next(&mut first, &playing);
            }
            assert_eq!(first.moves.len(), 6);
            assert_eq!(state.chess_run.as_ref().unwrap().visits, 3);
            assert_unchanged(&stored, &config, "after three visits");

            // A person's unfinished game, kept as the standalone Chess board
            // keeps it, comes through the rest untouched, and the birds never
            // take it up.
            keep_a_human_game(&config);
            let stored = files_under(&config);
            let save = config.join(engine_chess_save::FILE_NAME);
            let written = last_written(&save);

            // Leaving the Clock ends its run, and the match with it. The
            // next run, from the same seed, sets out the same match from the
            // start.
            let gameplay = h.state();
            h.pause_guarded(&gameplay);
            let menu = h.wait_clock_screen(UiScreen::PauseMain, gameplay.revision);
            h.clock_more("pause.return-to-launcher", &menu);
            h.wait_for(
                UiStatePredicate {
                    screen: Some(UiScreen::LauncherMain),
                    revision_after: Some(menu.revision),
                    ..UiStatePredicate::default()
                },
                TRANSITION_TIMEOUT,
            );
            let again = start_clock(h);
            assert_ne!(again.scenario_revision, initial.scenario_revision);
            assert_no_match(&again);
            let mut second = Followed::new();
            h.chess_play(&mut second, &again, 1, 1);
            assert_same_match(&first, &second);

            // Restarting the app while the birds play ends the run too.
            h.restart_client();
            let restarted = start_clock(h);
            assert_no_match(&restarted);
            let mut third = Followed::new();
            let playing = h.chess_play(&mut third, &restarted, 1, 1);
            assert_same_match(&first, &third);
            h.chess_next(&mut third, &playing);
            assert_unchanged(
                &stored,
                &config,
                "after leaving the Clock and restarting the app",
            );
            assert_eq!(last_written(&save), written);
        },
    );
}

/// Keeps a person's unfinished game in `config` through the slot that the
/// standalone Chess board will keep it in.
fn keep_a_human_game(config: &Path) {
    use engine_chess_save::{Checkpoint, Found, GameId, Player, Players, Slot};
    let mut game = engine_chess::Game::new(1, engine_chess::Position::initial());
    for text in ["a2a3", "h7h6", "b2b3"] {
        let action = engine_chess::Action::Move(engine_chess::Move::parse(text).unwrap());
        let player = game.position().side_to_move();
        game.apply(game.revision(), player, action).unwrap();
    }
    let players = Players {
        white: Player::Human,
        black: Player::Computer(engine_chess::search::Level::Normal),
    };
    let (slot, found) = Slot::open(config).unwrap();
    assert_eq!(found, Found::Empty);
    slot.begin(Checkpoint::new(GameId(399), players, 7, &game).unwrap());
    let status = slot.flush(TRANSITION_TIMEOUT);
    assert_eq!(status.saved, Some((GameId(399), 3)), "{status:?}");
}

/// The file's inode and when it was last written. Writing the same bytes
/// again would change one or the other.
fn last_written(path: &Path) -> (u64, SystemTime) {
    use std::os::unix::fs::MetadataExt;
    let metadata = fs::metadata(path).unwrap();
    (metadata.ino(), metadata.modified().unwrap())
}

/// A match at the chess board followed through `clock state`: the match as
/// last seen, a board that plays each move seen, and the visit at the board
/// with the number of actions the match had when it came.
struct Followed {
    game: Option<engine_common::ClockChessMatchState>,
    board: engine_chess::Position,
    moves: Vec<String>,
    visit: Option<(u64, u32)>,
}

impl Followed {
    fn new() -> Self {
        Self {
            game: None,
            board: engine_chess::Position::initial(),
            moves: Vec::new(),
            visit: None,
        }
    }

    /// Checks the match in `state` against the match as last seen, and
    /// plays its last move on the board if it has made one since.
    fn see(&mut self, state: &ClockState) {
        use engine_common::{ClockChessColor, ClockChessPhase};
        let run = state.chess_run.as_ref().expect("the run's chess");
        let Some(game) = run.current_match.as_ref() else {
            // Until a visit is admitted, the run has no match.
            assert!(self.game.is_none() && state.chess.is_none(), "{run:?}");
            return;
        };
        let chess = state.chess.as_ref();
        match &self.game {
            // The run's first match is set out from the start.
            None => assert_eq!(
                (game.number, game.actions, game.last_move.as_deref()),
                (1, 0, None)
            ),
            // Only birds at play act, one action at a time, and the match
            // keeps the bird playing White and the strengths drawn for the
            // birds. Each action is a legal move where it is played.
            Some(last) if game.actions != last.actions => {
                assert_eq!(game.actions, last.actions + 1, "an action went unseen");
                let chess = chess.expect("an action with no birds at the board");
                assert_eq!(
                    (chess.phase, chess.ending),
                    (ClockChessPhase::Playing, None)
                );
                assert_eq!(
                    (game.number, game.white, game.positions),
                    (last.number, last.white, last.positions)
                );
                let text = game.last_move.as_deref().expect("each action a move");
                let mv = engine_chess::Move::parse(text).expect("a move in coordinates");
                self.board = self
                    .board
                    .play(mv)
                    .unwrap_or_else(|| panic!("{text} is not a legal move after {:?}", self.moves));
                self.moves.push(text.into());
            }
            // Between actions nothing of the match changes.
            Some(last) => assert_eq!(game, last),
        }
        assert_eq!(game.result, None);
        let to_move = match self.board.side_to_move() {
            engine_chess::Color::White => ClockChessColor::White,
            engine_chess::Color::Black => ClockChessColor::Black,
        };
        assert_eq!(
            (game.side_to_move, game.move_number),
            (to_move, self.board.fullmove_number())
        );
        let Some(chess) = chess else {
            return;
        };
        assert_eq!(
            (chess.match_number, chess.actions),
            (game.number, game.actions)
        );
        assert_eq!(
            chess.elapsed_ticks + chess.remaining_ticks,
            scenario_clock::chess::VISIT_TICKS
        );
        // Each bird plays the color the match gives it.
        for actor in &chess.actors {
            assert_eq!(actor.white, actor.bird == game.white, "{actor:?}");
        }
        if self.visit.is_none_or(|(visit, _)| visit != chess.visit_id) {
            self.visit = Some((chess.visit_id, game.actions));
        }
        // At play, an action ends each turn of three seconds that the Clock
        // runs.
        let (_, arrived) = self.visit.unwrap();
        if chess.phase == ClockChessPhase::Playing && chess.ending.is_none() {
            assert_eq!(
                u64::from(game.actions - arrived),
                chess.phase_tick / scenario_clock::chess::Pace::CLOCK.turn,
                "{chess:?}"
            );
        }
        self.game = Some(game.clone());
    }
}

impl FunctionalHarness {
    /// The Clock's state once `done` holds for it, within `timeout`, with
    /// each state read on the way checked by `followed`. Only the last state
    /// read goes into the history.
    fn follow_chess(
        &mut self,
        followed: &mut Followed,
        revision: u64,
        what: &str,
        timeout: Duration,
        done: impl Fn(&ClockState) -> bool,
    ) -> ClockState {
        let deadline = Instant::now() + timeout;
        loop {
            let result = self.client.clock_state_before(request_deadline());
            if let Ok(state) = &result {
                assert_eq!(state.scenario_revision, revision, "the run changed");
                followed.see(state);
            }
            let matched = result.as_ref().is_ok_and(&done);
            if matched || result.is_err() || Instant::now() >= deadline {
                let state = self.require_clock(&format!("clock state until {what}"), result);
                assert!(matched, "{what} never came: {state:?}");
                return state;
            }
            thread::sleep(POLL_INTERVAL);
        }
    }

    /// Brings the birds to the board for the run's visit `visit_id`, and
    /// follows the match until they have taken `plays` actions in it.
    fn chess_play(
        &mut self,
        followed: &mut Followed,
        from: &ClockState,
        visit_id: u64,
        plays: u32,
    ) -> ClockState {
        let revision = from.scenario_revision;
        self.clock_trigger_event(from, ClockEventKind::Chess);
        let arrived = self.follow_chess(
            followed,
            revision,
            "the birds",
            TRANSITION_TIMEOUT,
            |state| {
                state
                    .chess
                    .as_ref()
                    .is_some_and(|chess| chess.visit_id == visit_id)
            },
        );
        let goal = arrived.chess.as_ref().unwrap().actions + plays;
        self.follow_chess(
            followed,
            revision,
            "the birds' actions",
            Duration::from_secs(30 + 3 * u64::from(plays)),
            |state| {
                state
                    .chess
                    .as_ref()
                    .is_some_and(|chess| chess.actions == goal)
            },
        )
    }

    /// Sends the birds home with Next, a controller's right shoulder, and
    /// follows the match until they and their board have gone.
    fn chess_next(&mut self, followed: &mut Followed, from: &ClockState) -> ClockState {
        use engine_common::ClockChessEnding;
        let chess = from.chess.as_ref().expect("the birds at the board");
        let (visit_id, actions) = (chess.visit_id, chess.actions);
        ceiling_drive_input(self, spacewars_control::InputButton::RightShoulder);
        let gone = self.follow_chess(
            followed,
            from.scenario_revision,
            "the birds gone",
            Duration::from_secs(30),
            |state| state.chess.is_none() && state.lifecycle == "idle",
        );
        let run = gone.chess_run.as_ref().unwrap();
        let departure = run.last_departure.expect("the visit's departure");
        assert_eq!(
            (departure.visit_id, departure.ending, departure.cut_short),
            (visit_id, ClockChessEnding::Next, None)
        );
        // Nothing more was played once they were sent home.
        assert_eq!(
            run.current_match.as_ref().map(|game| game.actions),
            Some(actions)
        );
        gone
    }
}

/// Starts the Clock from the launcher once the client answers, and returns
/// the Clock's first state.
fn start_clock(h: &mut FunctionalHarness) -> ClockState {
    let page = h.wait_until_ready();
    assert_eq!(page.screen, UiScreen::LauncherMain);
    assert_eq!(page.selected_scenario, "clock");
    h.activate_guarded("launcher.start", &page);
    h.wait_clock_screen(UiScreen::Gameplay, page.revision);
    h.clock_state()
}

/// Asserts that the run has had no visit to the chess board, and has no
/// match.
fn assert_no_match(state: &ClockState) {
    assert!(state.chess.is_none());
    let run = state.chess_run.as_ref().expect("the run's chess");
    assert_eq!((run.visits, run.current_match.as_ref()), (0, None));
    assert_eq!((run.last_departure, run.last_refusal), (None, None));
}

/// Asserts that `next` followed the match that `first` did, as far as it
/// went: the same bird plays White, each bird plays as strongly, and the
/// moves are the same.
fn assert_same_match(first: &Followed, next: &Followed) {
    let (a, b) = (first.game.as_ref().unwrap(), next.game.as_ref().unwrap());
    assert_eq!((b.number, b.white, b.positions), (1, a.white, a.positions));
    assert!(!next.moves.is_empty());
    assert_eq!(next.moves[..], first.moves[..next.moves.len()]);
}

/// Every file and directory under a root, by its path from the root, with
/// what each file holds.
type Stored = BTreeMap<PathBuf, Option<Vec<u8>>>;

/// What is stored under `root`.
fn files_under(root: &Path) -> Stored {
    let mut files = Stored::new();
    let mut directories = vec![root.to_path_buf()];
    while let Some(directory) = directories.pop() {
        for entry in fs::read_dir(&directory).unwrap() {
            let path = entry.unwrap().path();
            let name = path.strip_prefix(root).unwrap().to_path_buf();
            if path.is_dir() {
                directories.push(path);
                files.insert(name, None);
            } else {
                files.insert(name, Some(fs::read(&path).unwrap()));
            }
        }
    }
    files
}

/// Asserts that every file and directory under `root` is as `stored` has
/// it, and that there are no others.
fn assert_unchanged(stored: &Stored, root: &Path, when: &str) {
    let now = files_under(root);
    let changed: BTreeSet<_> = stored
        .keys()
        .chain(now.keys())
        .filter(|name| stored.get(*name) != now.get(*name))
        .collect();
    assert!(changed.is_empty(), "{when}, the client changed {changed:?}");
}
