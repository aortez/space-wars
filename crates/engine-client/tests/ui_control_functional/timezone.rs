use super::*;

#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn timezone_is_reachable_from_launcher_and_pause_without_resuming() {
    run_functional_test("timezone", |h| {
        let launcher = h.wait_until_ready();
        let settings = h.activate_guarded("launcher.sound", &launcher);
        let tz = h.activate_guarded("settings.timezone", &settings);
        assert_eq!(tz.screen, UiScreen::LauncherTimezone);
        assert!(control_ids(&tz).contains(&"timezone.region.previous"));
        assert!(control_ids(&tz).contains(&"timezone.region.next"));
        assert!(control_ids(&tz).contains(&"timezone.back"));
        assert_eq!(
            control_value(&tz, "timezone.region.next"),
            Some("US & Canada")
        );
        assert!(control_ids(&tz).contains(&"timezone.zone.America/Los_Angeles"));
        h.capture_screenshot("launcher-timezone.png");

        let tz = h.activate(
            "timezone.region.next",
            Some(UiScreen::LauncherTimezone),
            None,
        );
        assert_eq!(control_value(&tz, "timezone.region.next"), Some("Americas"));
        let tz = h.activate(
            "timezone.region.next",
            Some(UiScreen::LauncherTimezone),
            None,
        );
        assert_eq!(control_value(&tz, "timezone.region.next"), Some("Europe"));
        assert!(control_ids(&tz).contains(&"timezone.zone.Europe/London"));

        let settings = h.activate("timezone.back", Some(UiScreen::LauncherTimezone), None);
        assert_eq!(settings.screen, UiScreen::LauncherSound);
        assert_eq!(selected_control(&settings), "settings.timezone");

        // Reaching Time Zone from a paused Clock keeps Clock paused and returns cleanly.
        let launcher = h.activate_guarded("sound.back", &settings);
        let launcher = h.activate_until_scenario("clock", launcher);
        h.activate_guarded("launcher.start", &launcher);
        let game = h.wait_for(
            UiStatePredicate {
                screen: Some(UiScreen::Gameplay),
                ..Default::default()
            },
            TRANSITION_TIMEOUT,
        );
        h.pause_guarded(&game);
        let pause = h.wait_for(
            UiStatePredicate {
                screen: Some(UiScreen::PauseMain),
                ..Default::default()
            },
            TRANSITION_TIMEOUT,
        );
        let settings = h.clock_more("pause.sound", &pause);
        let tz = h.activate_guarded("settings.timezone", &settings);
        assert_eq!(tz.screen, UiScreen::PauseTimezone);
        assert!(tz.paused);
        assert_eq!(tz.scenario_revision, game.scenario_revision);
        h.capture_screenshot("pause-timezone.png");

        let settings = h.press(UiAction::Back, Some(UiScreen::PauseTimezone), None);
        assert_eq!(settings.screen, UiScreen::PauseSound);
        assert!(settings.paused);
        assert_eq!(selected_control(&settings), "settings.timezone");
        assert_eq!(settings.scenario_revision, game.scenario_revision);
    });
}
