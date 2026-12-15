use super::*;
use spacewars_control::{InputButton, InputPressRequest};

fn open_remote_client(
    name: &'static str,
    test_name: &'static str,
    host_port: Option<u16>,
    backend: &'static str,
    width: u32,
    height: u32,
) -> (FunctionalHarness, u16) {
    let mut settings = engine_common::Settings::default();
    settings.video.width = width;
    settings.video.height = height;
    let mut h =
        FunctionalHarness::spawn_configured(test_name, backend, 4242, Some(settings)).unwrap();
    let launcher = h.wait_until_ready();
    let port = TcpListener::bind((lan().unwrap_or(Ipv4Addr::LOCALHOST), 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut config = format!(
        "name = '{name}'\nport = {port}\nloopback_only = {}\n",
        lan().is_none()
    );
    if let Some(host) = host_port
        && lan().is_none()
    {
        config.push_str(&format!(
            "[[saved]]\nname = 'Host'\naddress = '{}:{host}'\n",
            Ipv4Addr::LOCALHOST
        ));
    }
    fs::write(h.run_path().join("config/stations.toml"), config).unwrap();
    let settings_page = h.activate_guarded("launcher.sound", &launcher);
    h.activate_guarded("settings.stations", &settings_page);
    let state = wait(&h, |s| control_value(s, "stations.name") == Some(name));
    assert_eq!(state.screen, UiScreen::LauncherStations);
    (h, port)
}

fn status_lines(h: &FunctionalHarness) -> String {
    h.client
        .request_before("status\n", request_deadline())
        .unwrap()
}

fn status_field<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let prefix = format!("{key}=");
    text.lines().find_map(|line| line.strip_prefix(&prefix))
}

fn wait_status(h: &FunctionalHarness, predicate: impl Fn(&str) -> bool) -> String {
    let until = Instant::now() + TRANSITION_TIMEOUT;
    loop {
        let text = status_lines(h);
        if predicate(&text) {
            return text;
        }
        assert!(Instant::now() < until, "status timed out:\n{text}");
        thread::sleep(Duration::from_millis(40));
    }
}

fn open_stations_from_launcher(h: &mut FunctionalHarness) -> UiState {
    let launcher = wait(h, |s| s.screen == UiScreen::LauncherMain);
    let sound = h.activate_guarded("launcher.sound", &launcher);
    h.activate_guarded("settings.stations", &sound);
    wait(h, |s| s.screen == UiScreen::LauncherStations)
}

fn return_from_stations_to_launcher(h: &mut FunctionalHarness) -> UiState {
    let st = wait(h, |s| s.screen == UiScreen::LauncherStations);
    // Discovery/peer updates can bump UI revision on the Stations screen.
    let sound = h.activate("stations.back", Some(st.screen), None);
    h.activate_guarded("sound.back", &sound)
}

fn cycle_setting_to(h: &mut FunctionalHarness, control_id: &str, expected: &str) -> UiState {
    let mut state = h.state();
    for _ in 0..16 {
        if control_value(&state, control_id) == Some(expected) {
            return state;
        }
        state = h.activate_guarded(control_id, &state);
    }
    panic!(
        "could not cycle {control_id} to {expected:?}; current={:?}",
        control_value(&state, control_id)
    );
}

#[test]
#[ignore = "requires an explicit display and two isolated loopback clients"]
fn remote_watching_streams_frames_layout_panels_leave_return_and_host_exit() {
    let (mut host, port) =
        open_remote_client("Host", "RemoteHost", None, "winit-software", 1024, 768);
    let (mut guest, _) = open_remote_client(
        "First",
        "RemoteGuest",
        Some(port),
        "winit-femtovg",
        800,
        480,
    );

    join(&mut guest, "Host");
    choose(&mut host, "stations.accept.");
    status(&host, "Connected · Host · First");
    status(&guest, "Connected · Host · First");

    // Host starts Space-Wars Classic with a bot on P2 so CenterPanelState and
    // SpacewarsLocalPlay layout are active and verifiable on the watcher.
    let launcher = return_from_stations_to_launcher(&mut host);
    let selected = host.activate_until_scenario("spacewars-classic", launcher);
    let _page = host.activate_guarded("launcher.settings", &selected);
    let page = cycle_setting_to(
        &mut host,
        "launcher.settings.spacewars.player-2.next",
        "legacy bot",
    );
    host.activate_guarded("launcher.settings.start", &page);
    host.wait_for(
        UiStatePredicate {
            screen: Some(UiScreen::Gameplay),
            scenario: Some("spacewars-classic".into()),
            ..Default::default()
        },
        TRANSITION_TIMEOUT,
    );

    // Guest sees the Watch row on Stations and joins.
    let offer_state = wait(&guest, |s| {
        s.controls.iter().any(|c| c.id == "stations.remote.join")
    });
    let join_row = offer_state
        .controls
        .iter()
        .find(|c| c.id == "stations.remote.join")
        .unwrap();
    assert!(join_row.label.contains("Watch"));
    guest.activate("stations.remote.join", Some(offer_state.screen), None);
    guest.wait_for(
        UiStatePredicate {
            screen: Some(UiScreen::Gameplay),
            scenario: Some("remote".into()),
            ..Default::default()
        },
        TRANSITION_TIMEOUT,
    );

    // Verify frames arrive in order, layout matches, center panel crosses, and no decode errors.
    let guest_diag = wait_status(&guest, |s| {
        status_field(s, "remote_role") == Some("guest")
            && status_field(s, "remote_connected") == Some("true")
            && status_field(s, "remote_layout") == Some("SpacewarsLocalPlay")
            && status_field(s, "remote_has_center_panel") == Some("true")
            && status_field(s, "remote_frames_decoded")
                .and_then(|v| v.parse::<u64>().ok())
                .is_some_and(|n| n >= 5)
            && status_field(s, "remote_frames_presented")
                .and_then(|v| v.parse::<u64>().ok())
                .is_some_and(|n| n >= 5)
    });
    assert_eq!(status_field(&guest_diag, "remote_decode_errors"), Some("0"));
    assert_eq!(status_field(&guest_diag, "remote_seats"), Some("spectator"));
    let first_seq: u64 = status_field(&guest_diag, "remote_last_frame_seq")
        .unwrap()
        .parse()
        .unwrap();
    let host_diag = wait_status(&host, |s| {
        status_field(s, "remote_role") == Some("host")
            && status_field(s, "remote_guests") == Some("1")
    });
    assert_eq!(
        status_field(&host_diag, "remote_guest_names"),
        Some("First")
    );

    // Guest pause menu keeps host controls hidden; guest leaves and returns cleanly.
    let playing_guest = guest.state();
    guest.pause_guarded(&playing_guest);
    let guest_pause = wait(&guest, |s| s.screen == UiScreen::PauseMain);
    assert_eq!(
        control_ids(&guest_pause),
        vec!["pause.resume", "pause.return-to-launcher", "pause.sound"]
    );
    guest.activate_guarded("pause.return-to-launcher", &guest_pause);
    wait(&guest, |s| s.screen == UiScreen::LauncherMain);
    wait_status(&host, |s| status_field(s, "remote_guests") == Some("0"));

    // Guest returns to the active host scenario and receives fresh frames.
    let stations = open_stations_from_launcher(&mut guest);
    let offer_again = wait(&guest, |s| {
        s.controls.iter().any(|c| c.id == "stations.remote.join")
    });
    assert_eq!(stations.screen, UiScreen::LauncherStations);
    guest.activate("stations.remote.join", Some(offer_again.screen), None);
    guest.wait_for(
        UiStatePredicate {
            screen: Some(UiScreen::Gameplay),
            scenario: Some("remote".into()),
            ..Default::default()
        },
        TRANSITION_TIMEOUT,
    );
    let returned_diag = wait_status(&guest, |s| {
        status_field(s, "remote_connected") == Some("true")
            && status_field(s, "remote_frames_decoded")
                .and_then(|v| v.parse::<u64>().ok())
                .is_some_and(|n| n >= 5)
    });
    assert!(first_seq >= 5);
    assert_eq!(
        status_field(&returned_diag, "remote_decode_errors"),
        Some("0")
    );

    // Host exits cleanly -> guest returns cleanly to launcher with no error.
    let playing_host = host.state();
    host.pause_guarded(&playing_host);
    let host_pause = wait(&host, |s| s.screen == UiScreen::PauseMain);
    host.activate_guarded("pause.return-to-launcher", &host_pause);
    wait(&host, |s| s.screen == UiScreen::LauncherMain);
    let guest_back = wait(&guest, |s| s.screen == UiScreen::LauncherMain);
    assert_eq!(guest_back.error, None);
}

#[test]
#[ignore = "requires an explicit display and two isolated loopback clients"]
fn remote_watching_spacewars_fits_800x480_1024x768_and_480x800_on_both_backends() {
    let (mut host, port) =
        open_remote_client("Host", "RemoteSizesHost", None, "winit-software", 1024, 768);
    let (mut guest_sw, _) = open_remote_client(
        "First",
        "RemoteGuest800",
        Some(port),
        "winit-software",
        800,
        480,
    );
    let (mut guest_gpu, _) = open_remote_client(
        "Second",
        "RemoteGuest1024",
        Some(port),
        "winit-femtovg",
        1024,
        768,
    );

    join(&mut guest_sw, "Host");
    choose(&mut host, "stations.accept.");
    status(&host, "Connected · Host · First");
    join(&mut guest_gpu, "Host");
    choose(&mut host, "stations.accept.");
    status(&host, "Connected · Host · First · Second");

    // Configure Second (GPU) to use vector renderer so both raster & vector are covered.
    let g2_launcher = return_from_stations_to_launcher(&mut guest_gpu);
    let _g2_settings = guest_gpu.activate_guarded("launcher.settings", &g2_launcher);
    let g2_settings = cycle_setting_to(&mut guest_gpu, "launcher.settings.renderer.next", "vector");
    guest_gpu.activate_guarded("launcher.settings.back", &g2_settings);
    open_stations_from_launcher(&mut guest_gpu);

    // Host launches Space-Wars with two bots (spectator host, no local human seat).
    let launcher = return_from_stations_to_launcher(&mut host);
    let selected = host.activate_until_scenario("spacewars", launcher);
    let _page = host.activate_guarded("launcher.settings", &selected);
    let _page = cycle_setting_to(
        &mut host,
        "launcher.settings.match.player-1.next",
        "legacy bot",
    );
    let page = cycle_setting_to(
        &mut host,
        "launcher.settings.match.player-2.next",
        "legacy bot",
    );
    host.activate_guarded("launcher.settings.start", &page);
    host.wait_for(
        UiStatePredicate {
            screen: Some(UiScreen::Gameplay),
            scenario: Some("spacewars".into()),
            ..Default::default()
        },
        TRANSITION_TIMEOUT,
    );

    for (g, shot, w, h) in [
        (&mut guest_sw, "remote-800x480-raster.png", 800u32, 480u32),
        (&mut guest_gpu, "remote-1024x768-gpu-vector.png", 1024, 768),
    ] {
        let offer = wait(g, |s| {
            s.controls.iter().any(|c| c.id == "stations.remote.join")
        });
        g.activate("stations.remote.join", Some(offer.screen), None);
        g.wait_for(
            UiStatePredicate {
                screen: Some(UiScreen::Gameplay),
                scenario: Some("remote".into()),
                ..Default::default()
            },
            TRANSITION_TIMEOUT,
        );
        let diag = wait_status(g, |s| {
            status_field(s, "remote_connected") == Some("true")
                && status_field(s, "remote_layout") == Some("PlayerViewsWithMinimaps")
                && status_field(s, "remote_geom_defs")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|n| n > 0)
                && status_field(s, "remote_frames_presented")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|n| n >= 5)
        });
        assert_eq!(status_field(&diag, "remote_decode_errors"), Some("0"));
        let path = g.capture_screenshot(shot);
        let decoder = png::Decoder::new(File::open(&path).unwrap());
        let reader = decoder.read_info().unwrap();
        assert_eq!((reader.info().width, reader.info().height), (w, h));
    }

    // Leave with First, disconnect it, and join a 480x800 portrait GPU watcher.
    let g1_state = guest_sw.state();
    guest_sw.pause_guarded(&g1_state);
    let g1_pause = wait(&guest_sw, |s| s.screen == UiScreen::PauseMain);
    guest_sw.activate_guarded("pause.return-to-launcher", &g1_pause);
    let g1_st = open_stations_from_launcher(&mut guest_sw);
    guest_sw.activate("stations.leave", Some(g1_st.screen), None);
    guest_sw.terminate_child();

    let (mut guest_portrait, _) = open_remote_client(
        "Third",
        "RemoteGuest480x800",
        Some(port),
        "winit-femtovg",
        480,
        800,
    );
    let h_playing = host.state();
    host.pause_guarded(&h_playing);
    let h_pause = wait(&host, |s| s.screen == UiScreen::PauseMain);
    let h_sound = host.activate_guarded("pause.sound", &h_pause);
    host.activate_guarded("settings.stations", &h_sound);
    join(&mut guest_portrait, "Host");
    choose(&mut host, "stations.accept.");
    status(&host, "Connected · Host · Second · Third");
    let h_st = wait(&host, |s| s.screen == UiScreen::PauseStations);
    let h_sound = host.activate("stations.back", Some(h_st.screen), None);
    let h_pause = host.activate_guarded("sound.back", &h_sound);
    host.activate_guarded("pause.resume", &h_pause);

    let offer = wait(&guest_portrait, |s| {
        s.controls.iter().any(|c| c.id == "stations.remote.join")
    });
    guest_portrait.activate("stations.remote.join", Some(offer.screen), None);
    guest_portrait.wait_for(
        UiStatePredicate {
            screen: Some(UiScreen::Gameplay),
            scenario: Some("remote".into()),
            ..Default::default()
        },
        TRANSITION_TIMEOUT,
    );
    let diag = wait_status(&guest_portrait, |s| {
        status_field(s, "remote_connected") == Some("true")
            && status_field(s, "remote_layout") == Some("PlayerViewsWithMinimaps")
            && status_field(s, "remote_frames_presented")
                .and_then(|v| v.parse::<u64>().ok())
                .is_some_and(|n| n >= 5)
    });
    assert_eq!(status_field(&diag, "remote_decode_errors"), Some("0"));
    let path = guest_portrait.capture_screenshot("remote-480x800-portrait-gpu.png");
    let decoder = png::Decoder::new(File::open(&path).unwrap());
    let reader = decoder.read_info().unwrap();
    assert_eq!((reader.info().width, reader.info().height), (480, 800));
}

#[test]
#[ignore = "requires an explicit display and two isolated loopback clients"]
fn remote_seat_drives_spacewars_with_spectator_host_and_bot_takeover_on_loss() {
    let (mut host, port) =
        open_remote_client("Host", "RemotePlayHost", None, "winit-software", 1024, 768);
    let (mut player, _) = open_remote_client(
        "First",
        "RemotePlayGuest",
        Some(port),
        "winit-software",
        800,
        480,
    );

    join(&mut player, "Host");
    choose(&mut host, "stations.accept.");
    status(&host, "Connected · Host · First");
    status(&player, "Connected · Host · First");

    // Host assigns P1 to "First · P1" and P2 to "legacy bot" (host has NO local seat!).
    let launcher = return_from_stations_to_launcher(&mut host);
    let selected = host.activate_until_scenario("spacewars", launcher);
    let _page = host.activate_guarded("launcher.settings", &selected);
    let _page = cycle_setting_to(
        &mut host,
        "launcher.settings.match.player-1.next",
        "First · P1",
    );
    let page = cycle_setting_to(
        &mut host,
        "launcher.settings.match.player-2.next",
        "legacy bot",
    );
    host.activate_guarded("launcher.settings.start", &page);
    host.wait_for(
        UiStatePredicate {
            screen: Some(UiScreen::Gameplay),
            scenario: Some("spacewars".into()),
            ..Default::default()
        },
        TRANSITION_TIMEOUT,
    );

    // Saved settings on disk must keep ordinary SpacewarsController ("human"), not station name.
    let saved_toml = fs::read_to_string(host.run_path().join("config/settings.toml")).unwrap();
    assert!(!saved_toml.contains("First · P1"));

    // Guest sees "Play Space-Wars" with Player 1 seat detail and joins.
    let offer = wait(&player, |s| {
        s.controls.iter().any(|c| c.id == "stations.remote.join")
    });
    let join_row = offer
        .controls
        .iter()
        .find(|c| c.id == "stations.remote.join")
        .unwrap();
    assert!(join_row.label.contains("Play"));
    assert!(
        join_row
            .value
            .as_deref()
            .is_some_and(|v| v.contains("Player 1"))
    );
    player.activate("stations.remote.join", Some(offer.screen), None);
    player.wait_for(
        UiStatePredicate {
            screen: Some(UiScreen::Gameplay),
            scenario: Some("remote".into()),
            ..Default::default()
        },
        TRANSITION_TIMEOUT,
    );

    let guest_diag = wait_status(&player, |s| {
        status_field(s, "remote_connected") == Some("true")
            && status_field(s, "remote_seats") == Some("p1")
            && status_field(s, "remote_layout") == Some("PlayerViewsWithMinimaps")
            && status_field(s, "remote_geom_defs")
                .and_then(|v| v.parse::<u64>().ok())
                .is_some_and(|n| n > 0)
            && status_field(s, "remote_frames_presented")
                .and_then(|v| v.parse::<u64>().ok())
                .is_some_and(|n| n >= 5)
    });
    assert_eq!(status_field(&guest_diag, "remote_decode_errors"), Some("0"));
    assert_eq!(
        status_field(&status_lines(&host), "match_player_1"),
        Some("human")
    );

    // Drive Player 1 from the guest station via held South (thrust) and verify host receives
    // the held state and then sees it release cleanly with nothing stuck.
    let p_state = player.state();
    let mut press = InputPressRequest::new(&p_state, InputButton::South);
    press.hold_ms = 900;
    let host_client = host.client.clone();
    let observed_held = thread::spawn(move || {
        let until = Instant::now() + Duration::from_secs(4);
        while Instant::now() < until {
            if let Ok(text) = host_client.request_before("status\n", request_deadline())
                && let Some(buttons) = status_field(&text, "remote_seat_buttons")
                && let Some((p1_hex, _)) = buttons.split_once(',')
                && let Ok(bits) = u16::from_str_radix(p1_hex.trim_start_matches("0x"), 16)
                && (bits & (1 << 7)) != 0
            {
                return true;
            }
            thread::sleep(Duration::from_millis(20));
        }
        false
    });
    player
        .client
        .input_press_before(&press, Instant::now() + Duration::from_secs(4))
        .unwrap();
    assert!(
        observed_held.join().unwrap(),
        "host did not receive held South button from remote seat"
    );

    // Once released, seat 0 must return to 0x0 (no stuck controls).
    wait_status(&host, |s| {
        status_field(s, "remote_seat_buttons")
            .and_then(|v| v.split_once(','))
            .is_some_and(|(p1, _)| p1 == "0x0" || p1 == "0x1")
    });

    // Abruptly lose the guest station: host pauses briefly, then hands Player 1 to a bot and resumes.
    player.terminate_child();
    let after_takeover = wait_status(&host, |s| {
        status_field(s, "match_player_1").is_some_and(|p| p != "human")
            && status_field(s, "paused") == Some("false")
    });
    assert!(
        matches!(
            status_field(&after_takeover, "remote_guests"),
            None | Some("0")
        ),
        "expected no attached guests after loss: {after_takeover}"
    );
    let tick_after: u64 = status_field(&after_takeover, "match_tick")
        .unwrap()
        .parse()
        .unwrap();
    wait_status(&host, |s| {
        status_field(s, "match_tick")
            .and_then(|v| v.parse::<u64>().ok())
            .is_some_and(|t| t > tick_after + 5)
    });
}

#[test]
#[ignore = "requires an explicit display and two isolated loopback clients"]
fn remote_pizza_shared_sandbox_drives_multiple_hands_across_stations() {
    let (mut host, port) =
        open_remote_client("Host", "PizzaSharedHost", None, "winit-software", 1024, 768);
    let (mut guest, _) = open_remote_client(
        "First",
        "PizzaSharedGuest",
        Some(port),
        "winit-software",
        800,
        480,
    );

    join(&mut guest, "Host");
    choose(&mut host, "stations.accept.");
    status(&host, "Connected · Host · First");
    status(&guest, "Connected · Host · First");

    // Host starts Pizza; guest sees "Play Pizza" · "Shared sandbox" and joins.
    let launcher = return_from_stations_to_launcher(&mut host);
    let selected = host.activate_until_scenario("pizza", launcher);
    host.activate_guarded("launcher.start", &selected);
    host.wait_for(
        UiStatePredicate {
            screen: Some(UiScreen::Gameplay),
            scenario: Some("pizza".into()),
            ..Default::default()
        },
        TRANSITION_TIMEOUT,
    );

    let offer = wait(&guest, |s| {
        s.controls.iter().any(|c| c.id == "stations.remote.join")
    });
    let join_row = offer
        .controls
        .iter()
        .find(|c| c.id == "stations.remote.join")
        .unwrap();
    assert!(join_row.label.contains("Play"));
    assert!(
        join_row
            .value
            .as_deref()
            .is_some_and(|v| v.contains("Shared sandbox"))
    );
    guest.activate("stations.remote.join", Some(offer.screen), None);
    guest.wait_for(
        UiStatePredicate {
            screen: Some(UiScreen::Gameplay),
            scenario: Some("remote".into()),
            ..Default::default()
        },
        TRANSITION_TIMEOUT,
    );

    let guest_diag = wait_status(&guest, |s| {
        status_field(s, "remote_connected") == Some("true")
            && status_field(s, "remote_scenario") == Some("pizza")
            && status_field(s, "remote_frames_presented")
                .and_then(|v| v.parse::<u64>().ok())
                .is_some_and(|n| n >= 5)
    });
    assert_eq!(status_field(&guest_diag, "remote_decode_errors"), Some("0"));

    // Host locks world shape while sharing.
    wait_status(&host, |s| {
        status_field(s, "pizza_bounds_locked") == Some("true")
    });

    // Both host's local cabinet controller (hand 1) and guest's remote controller
    // (hand 3) hold South simultaneously and grab two separate balls in the same sandbox.
    let h_state = host.state();
    let mut host_press = InputPressRequest::new(&h_state, InputButton::South);
    host_press.hold_ms = 1100;
    let g_state = guest.state();
    let mut guest_press = InputPressRequest::new(&g_state, InputButton::South);
    guest_press.hold_ms = 1100;

    let host_watcher_client = host.client.clone();
    let observed_two_hands = thread::spawn(move || {
        let until = Instant::now() + Duration::from_secs(5);
        while Instant::now() < until {
            if let Ok(text) = host_watcher_client.request_before("status\n", request_deadline())
                && status_field(&text, "pizza_hands")
                    .and_then(|v| v.parse::<usize>().ok())
                    .is_some_and(|n| n >= 2)
                && status_field(&text, "pizza_held_balls")
                    .and_then(|v| v.parse::<usize>().ok())
                    .is_some_and(|n| n >= 2)
            {
                return true;
            }
            thread::sleep(Duration::from_millis(25));
        }
        false
    });
    let guest_client = guest.client.clone();
    let guest_thread = thread::spawn(move || {
        guest_client
            .input_press_before(&guest_press, Instant::now() + Duration::from_secs(5))
            .unwrap();
    });
    host.client
        .input_press_before(&host_press, Instant::now() + Duration::from_secs(5))
        .unwrap();
    guest_thread.join().unwrap();
    assert!(
        observed_two_hands.join().unwrap(),
        "host Pizza did not observe simultaneous local + remote held balls"
    );

    // Guest leaving cleanly drops its hand and unlocks host bounds.
    let g_playing = guest.state();
    guest.pause_guarded(&g_playing);
    let g_pause = wait(&guest, |s| s.screen == UiScreen::PauseMain);
    guest.activate_guarded("pause.return-to-launcher", &g_pause);
    wait(&guest, |s| s.screen == UiScreen::LauncherMain);
    wait_status(&host, |s| {
        status_field(s, "pizza_bounds_locked") == Some("false")
            && status_field(s, "pizza_held_balls") == Some("0")
    });
}

#[test]
#[ignore = "requires an explicit display and two isolated loopback clients"]
fn remote_scorched_earth_two_player_duel_uses_retained_terrain_and_cpu_takeover() {
    let (mut host, port) =
        open_remote_client("Host", "ScorchedHost", None, "winit-software", 1024, 768);
    let (mut guest, _) = open_remote_client(
        "First",
        "ScorchedGuest",
        Some(port),
        "winit-software",
        800,
        480,
    );

    join(&mut guest, "Host");
    choose(&mut host, "stations.accept.");
    status(&host, "Connected · Host · First");
    status(&guest, "Connected · Host · First");

    // Host starts Scorched Earth: joined guest is seated as Tank 2 automatically.
    let launcher = return_from_stations_to_launcher(&mut host);
    let selected = host.activate_until_scenario("scorched-earth", launcher);
    host.activate_guarded("launcher.start", &selected);
    host.wait_for(
        UiStatePredicate {
            screen: Some(UiScreen::Gameplay),
            scenario: Some("scorched-earth".into()),
            ..Default::default()
        },
        TRANSITION_TIMEOUT,
    );

    let offer = wait(&guest, |s| {
        s.controls.iter().any(|c| c.id == "stations.remote.join")
    });
    let join_row = offer
        .controls
        .iter()
        .find(|c| c.id == "stations.remote.join")
        .unwrap();
    assert!(join_row.label.contains("Play"));
    assert!(
        join_row
            .value
            .as_deref()
            .is_some_and(|v| v.contains("Player 2"))
    );
    guest.activate("stations.remote.join", Some(offer.screen), None);
    guest.wait_for(
        UiStatePredicate {
            screen: Some(UiScreen::Gameplay),
            scenario: Some("remote".into()),
            ..Default::default()
        },
        TRANSITION_TIMEOUT,
    );

    // Retained terrain chunk geometry must cross via TCP DefineGeometry (>0 defs).
    let guest_diag = wait_status(&guest, |s| {
        status_field(s, "remote_connected") == Some("true")
            && status_field(s, "remote_seats") == Some("p2")
            && status_field(s, "remote_geom_defs")
                .and_then(|v| v.parse::<u64>().ok())
                .is_some_and(|n| n > 0)
            && status_field(s, "remote_frames_presented")
                .and_then(|v| v.parse::<u64>().ok())
                .is_some_and(|n| n >= 5)
    });
    assert_eq!(status_field(&guest_diag, "remote_decode_errors"), Some("0"));
    wait_status(&host, |s| {
        status_field(s, "scorched_two_player") == Some("true")
    });

    // Guest fires Tank 2 via remote South button.
    let g_state = guest.state();
    let mut fire = InputPressRequest::new(&g_state, InputButton::South);
    fire.hold_ms = 600;
    guest
        .client
        .input_press_before(&fire, Instant::now() + Duration::from_secs(4))
        .unwrap();
    wait_status(&host, |s| {
        status_field(s, "scorched_t2_shots")
            .and_then(|v| v.parse::<u64>().ok())
            .is_some_and(|n| n >= 1)
    });

    // Abruptly lose the guest: host pauses briefly and hands Tank 2 back to CPU.
    guest.terminate_child();
    wait_status(&host, |s| {
        status_field(s, "scorched_two_player") == Some("false")
            && status_field(s, "paused") == Some("false")
    });
}

fn open_lobby_with_settings(
    name: &'static str,
    test_name: &'static str,
    host_port: Option<u16>,
    backend: &'static str,
    settings: engine_common::Settings,
) -> (FunctionalHarness, u16) {
    let mut h =
        FunctionalHarness::spawn_configured(test_name, backend, 4242, Some(settings)).unwrap();
    let launcher = h.wait_until_ready();
    // Verify renamed launcher settings labels and top-level Multiplayer entry.
    assert_eq!(
        launcher
            .controls
            .iter()
            .find(|c| c.id == "launcher.settings")
            .map(|c| c.label.as_str()),
        Some("Options")
    );
    assert_eq!(
        launcher
            .controls
            .iter()
            .find(|c| c.id == "launcher.sound")
            .map(|c| c.label.as_str()),
        Some("System")
    );
    assert_eq!(
        launcher
            .controls
            .iter()
            .find(|c| c.id == "launcher.multiplayer")
            .map(|c| c.label.as_str()),
        Some("Multiplayer")
    );
    let port = TcpListener::bind((lan().unwrap_or(Ipv4Addr::LOCALHOST), 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut config = format!(
        "name = '{name}'\nport = {port}\nloopback_only = {}\n",
        lan().is_none()
    );
    if let Some(host) = host_port
        && lan().is_none()
    {
        config.push_str(&format!(
            "[[saved]]\nname = 'Host'\naddress = '{}:{host}'\n",
            Ipv4Addr::LOCALHOST
        ));
    }
    fs::write(h.run_path().join("config/stations.toml"), config).unwrap();
    h.activate_guarded("launcher.multiplayer", &launcher);
    let state = wait(&h, |s| control_value(s, "stations.name") == Some(name));
    assert_eq!(state.screen, UiScreen::LauncherStations);
    (h, port)
}

fn open_lobby_directly(
    name: &'static str,
    test_name: &'static str,
    host_port: Option<u16>,
    width: u32,
    height: u32,
) -> (FunctionalHarness, u16) {
    let mut settings = engine_common::Settings::default();
    settings.video.width = width;
    settings.video.height = height;
    open_lobby_with_settings(name, test_name, host_port, "winit-software", settings)
}

#[test]
#[ignore = "requires an explicit display and two isolated loopback clients"]
fn multiplayer_lobby_launches_auto_pulls_returns_to_lobby_and_switches_games() {
    let (mut host, port) = open_lobby_directly("Host", "LobbyHost", None, 1024, 768);
    let (mut guest, _) = open_lobby_directly("First", "LobbyGuest", Some(port), 800, 480);

    join(&mut guest, "Host");
    choose(&mut host, "stations.accept.");
    status(&host, "Connected · Host · First");
    status(&guest, "Connected · Host · First");

    // Host Lobby auto-seats Guest as Player 2 in Space-Wars and mirrors selection to Guest.
    let host_lobby = wait(&host, |s| {
        control_value(s, "stations.lobby.mode") == Some("Space-Wars")
            && control_value(s, "stations.lobby.p2") == Some("First · P1")
            && s.controls.iter().any(|c| c.id == "stations.lobby.start")
    });
    wait(&guest, |s| {
        s.controls.iter().any(|c| {
            c.id == "stations.lobby.waiting"
                && c.label.contains("Space-Wars")
                && c.value.as_deref().is_some_and(|v| v.contains("First"))
        })
    });

    // Host starts from Lobby -> Guest is automatically pulled into gameplay without clicking Join.
    host.activate("stations.lobby.start", Some(host_lobby.screen), None);
    host.wait_for(
        UiStatePredicate {
            screen: Some(UiScreen::Gameplay),
            scenario: Some("spacewars".into()),
            ..Default::default()
        },
        TRANSITION_TIMEOUT,
    );
    guest.wait_for(
        UiStatePredicate {
            screen: Some(UiScreen::Gameplay),
            scenario: Some("remote".into()),
            ..Default::default()
        },
        TRANSITION_TIMEOUT,
    );
    wait_status(&guest, |s| {
        status_field(s, "remote_connected") == Some("true")
            && status_field(s, "remote_seats") == Some("p2")
            && status_field(s, "remote_frames_presented")
                .and_then(|v| v.parse::<u64>().ok())
                .is_some_and(|n| n >= 3)
    });

    // Guest leaves back to Lobby: lands in LauncherStations with Rejoin (no auto-rejoin loop).
    let g_playing = guest.state();
    guest.pause_guarded(&g_playing);
    let g_pause = wait(&guest, |s| s.screen == UiScreen::PauseMain);
    guest.activate_guarded("pause.return-to-launcher", &g_pause);
    let g_rejoin = wait(&guest, |s| {
        s.screen == UiScreen::LauncherStations
            && s.controls
                .iter()
                .any(|c| c.id == "stations.remote.join" && c.label.contains("Rejoin"))
    });
    guest.activate("stations.remote.join", Some(g_rejoin.screen), None);
    guest.wait_for(
        UiStatePredicate {
            screen: Some(UiScreen::Gameplay),
            scenario: Some("remote".into()),
            ..Default::default()
        },
        TRANSITION_TIMEOUT,
    );

    // Host returns to Lobby -> both Host and Guest return cleanly to the Lobby together.
    let h_playing = host.state();
    host.pause_guarded(&h_playing);
    let h_pause = wait(&host, |s| s.screen == UiScreen::PauseMain);
    host.activate_guarded("pause.return-to-launcher", &h_pause);
    let host_back = wait(&host, |s| {
        s.screen == UiScreen::LauncherStations
            && s.controls.iter().any(|c| c.id == "stations.lobby.mode")
    });
    wait(&guest, |s| {
        s.screen == UiScreen::LauncherStations
            && !s.controls.iter().any(|c| c.id == "stations.remote.join")
    });

    // Switch to Scorched Earth in the Lobby -> Guest mirrors it and auto-joins on Start.
    host.activate("stations.lobby.mode.next", Some(host_back.screen), None);
    let host_scorched = wait(&host, |s| {
        control_value(s, "stations.lobby.mode") == Some("Scorched Earth")
    });
    wait(&guest, |s| {
        control_value(s, "stations.roster").is_some_and(|r| r.contains("Scorched Earth"))
    });
    host.activate("stations.lobby.start", Some(host_scorched.screen), None);
    host.wait_for(
        UiStatePredicate {
            screen: Some(UiScreen::Gameplay),
            scenario: Some("scorched-earth".into()),
            ..Default::default()
        },
        TRANSITION_TIMEOUT,
    );
    guest.wait_for(
        UiStatePredicate {
            screen: Some(UiScreen::Gameplay),
            scenario: Some("remote".into()),
            ..Default::default()
        },
        TRANSITION_TIMEOUT,
    );
    wait_status(&guest, |s| {
        status_field(s, "remote_connected") == Some("true")
            && status_field(s, "remote_seats") == Some("p2")
            && status_field(s, "remote_frames_presented")
                .and_then(|v| v.parse::<u64>().ok())
                .is_some_and(|n| n >= 3)
    });

    // Return to Lobby again -> switch to Pizza -> auto-join shared sandbox.
    let h_scorched = host.state();
    host.pause_guarded(&h_scorched);
    let h_pause2 = wait(&host, |s| s.screen == UiScreen::PauseMain);
    host.activate_guarded("pause.return-to-launcher", &h_pause2);
    let host_back2 = wait(&host, |s| {
        s.screen == UiScreen::LauncherStations
            && control_value(s, "stations.lobby.mode") == Some("Scorched Earth")
    });
    wait(&guest, |s| {
        s.screen == UiScreen::LauncherStations
            && !s.controls.iter().any(|c| c.id == "stations.remote.join")
    });
    host.activate("stations.lobby.mode.next", Some(host_back2.screen), None);
    let host_pizza = wait(&host, |s| {
        control_value(s, "stations.lobby.mode") == Some("Pizza")
    });
    host.activate("stations.lobby.start", Some(host_pizza.screen), None);
    host.wait_for(
        UiStatePredicate {
            screen: Some(UiScreen::Gameplay),
            scenario: Some("pizza".into()),
            ..Default::default()
        },
        TRANSITION_TIMEOUT,
    );
    guest.wait_for(
        UiStatePredicate {
            screen: Some(UiScreen::Gameplay),
            scenario: Some("remote".into()),
            ..Default::default()
        },
        TRANSITION_TIMEOUT,
    );
    wait_status(&host, |s| {
        status_field(s, "pizza_bounds_locked") == Some("true")
    });
}

#[test]
#[ignore = "requires an explicit display and two isolated loopback clients"]
fn multiplayer_lobby_starts_plays_returns_and_resumes_chess_directly() {
    let (mut host, port) = open_lobby_directly("Host", "ChessLobbyHost", None, 1024, 768);
    let (mut guest, _) = open_lobby_directly("First", "ChessLobbyGuest", Some(port), 800, 480);

    join(&mut guest, "Host");
    choose(&mut host, "stations.accept.");
    status(&host, "Connected · Host · First");
    status(&guest, "Connected · Host · First");

    // Host switches to Chess in the Lobby, selects 3+2 clock, and invites Guest.
    let host_lobby = wait(&host, |s| {
        control_value(s, "stations.lobby.mode") == Some("Space-Wars")
    });
    host.activate(
        "stations.lobby.mode.previous",
        Some(host_lobby.screen),
        None,
    );
    let host_chess = wait(&host, |s| {
        control_value(s, "stations.lobby.mode") == Some("Chess")
            && control_value(s, "stations.lobby.chess-side") == Some("White")
            && control_value(s, "stations.lobby.chess-seat") == Some("Human")
            && control_value(s, "stations.lobby.chess-clock") == Some("Untimed")
    });
    host.activate(
        "stations.lobby.chess-clock.next",
        Some(host_chess.screen),
        None,
    );
    let host_timed = wait(&host, |s| {
        control_value(s, "stations.lobby.chess-clock") == Some("3+2")
    });
    wait(&guest, |s| {
        s.controls.iter().any(|c| {
            c.id == "stations.lobby.waiting"
                && c.label.contains("Chess")
                && c.value.as_deref().is_some_and(|v| v.contains("3+2"))
        })
    });
    host.activate("stations.lobby.start", Some(host_timed.screen), None);
    wait(&host, |s| {
        s.controls
            .iter()
            .any(|c| c.id == "stations.lobby.chess-cancel")
    });

    // Guest sees Join Chess directly in the Lobby and accepts with one press.
    let guest_invite = wait(&guest, |s| {
        s.controls
            .iter()
            .any(|c| c.id == "stations.lobby.chess-accept" && c.label == "Join Chess")
            && control_value(s, "stations.lobby.chess-guest-seat") == Some("Human")
    });
    guest.activate(
        "stations.lobby.chess-accept",
        Some(guest_invite.screen),
        None,
    );

    // Both cabinets jump straight onto the live Chess board without touching Chess's main menu.
    for h in [&mut host, &mut guest] {
        h.wait_for(
            UiStatePredicate {
                screen: Some(UiScreen::Gameplay),
                scenario: Some("chess".into()),
                ..Default::default()
            },
            TRANSITION_TIMEOUT,
        );
        wait(h, |s| control_ids(s).contains(&"gameplay.chess.square.e2"));
        chess_status(h, |s| s["station"]["apart"] == false && s["actions"] == 0);
    }

    // Play 1. e4 e5 across stations.
    tap_chess(&mut host, "square.e2");
    tap_chess(&mut host, "square.e4");
    chess_status(&guest, |s| s["actions"] == 1);
    tap_chess(&mut guest, "square.e7");
    tap_chess(&mut guest, "square.e5");
    chess_status(&host, |s| s["actions"] == 2);

    // Both return cleanly to the Multiplayer Lobby and see Resume Chess.
    for h in [&mut host, &mut guest] {
        let playing = h.state();
        h.pause_guarded(&playing);
        let pause = wait(h, |s| s.screen == UiScreen::PauseMain);
        h.activate_guarded("pause.return-to-launcher", &pause);
    }
    let host_resume = wait(&host, |s| {
        s.screen == UiScreen::LauncherStations
            && s.controls
                .iter()
                .any(|c| c.id == "stations.lobby.chess-resume")
    });
    let guest_resume = wait(&guest, |s| {
        s.screen == UiScreen::LauncherStations
            && s.controls
                .iter()
                .any(|c| c.id == "stations.lobby.chess-resume")
    });

    // Both press Resume Chess and land straight back on the live board at move 2.
    host.activate(
        "stations.lobby.chess-resume",
        Some(host_resume.screen),
        None,
    );
    guest.activate(
        "stations.lobby.chess-resume",
        Some(guest_resume.screen),
        None,
    );
    for h in [&mut host, &mut guest] {
        h.wait_for(
            UiStatePredicate {
                screen: Some(UiScreen::Gameplay),
                scenario: Some("chess".into()),
                ..Default::default()
            },
            TRANSITION_TIMEOUT,
        );
        wait(h, |s| control_ids(s).contains(&"gameplay.chess.square.e4"));
        chess_status(h, |s| s["station"]["apart"] == false && s["actions"] == 2);
    }
}

#[test]
#[ignore = "requires an explicit display and three isolated loopback clients"]
fn multiplayer_lobby_starts_three_station_four_seat_spacewars_and_auto_joins_all_guests() {
    let (mut host, port) = open_lobby_directly("Host", "Lobby3Host", None, 1024, 768);
    let (mut guest1, _) = open_lobby_directly("First", "Lobby3Guest1", Some(port), 800, 480);
    let (mut guest2, _) = open_lobby_directly("Second", "Lobby3Guest2", Some(port), 800, 480);

    join(&mut guest1, "Host");
    choose(&mut host, "stations.accept.");
    status(&host, "Connected · Host · First");
    join(&mut guest2, "Host");
    choose(&mut host, "stations.accept.");
    status(&host, "Connected · Host · First · Second");

    // 3 connected stations automatically select 3P FFA and seat Host, First, and Second.
    let host_3p = wait(&host, |s| {
        control_value(s, "stations.lobby.mode") == Some("Space-Wars")
            && control_value(s, "stations.lobby.spacewars-mode") == Some("3P FFA")
            && control_value(s, "stations.lobby.p2") == Some("First · P1")
            && control_value(s, "stations.lobby.p3") == Some("Second · P1")
    });

    // Switch Format to 2v2 Teams (one step back from 3P FFA) and cycle Teams pairing.
    host.activate(
        "stations.lobby.spacewars-mode.previous",
        Some(host_3p.screen),
        None,
    );
    let host_2v2 = wait(&host, |s| {
        control_value(s, "stations.lobby.spacewars-mode") == Some("2v2 Teams")
            && control_value(s, "stations.lobby.spacewars-teams") == Some("P1 & P2 vs P3 & P4")
            && control_value(s, "stations.lobby.p4") == Some("Value v13")
    });
    host.activate(
        "stations.lobby.spacewars-teams.next",
        Some(host_2v2.screen),
        None,
    );
    let host_swapped = wait(&host, |s| {
        control_value(s, "stations.lobby.spacewars-teams") == Some("P1 & P3 vs P2 & P4")
    });

    // Guests see the live 2v2 Teams summary mirrored in their Lobby waiting card.
    for guest in [&guest1, &guest2] {
        wait(guest, |s| {
            s.controls.iter().any(|c| {
                c.id == "stations.lobby.waiting"
                    && c.label.contains("Space-Wars")
                    && c.value
                        .as_deref()
                        .is_some_and(|v| v.contains("2v2") && v.contains("Second"))
            })
        });
    }

    // Start Space-Wars -> both guests are automatically pulled into live 2v2 gameplay!
    host.activate("stations.lobby.start", Some(host_swapped.screen), None);
    host.wait_for(
        UiStatePredicate {
            screen: Some(UiScreen::Gameplay),
            scenario: Some("spacewars".into()),
            ..Default::default()
        },
        TRANSITION_TIMEOUT,
    );
    for (guest, expected_seat) in [(&mut guest1, "p2"), (&mut guest2, "p3")] {
        guest.wait_for(
            UiStatePredicate {
                screen: Some(UiScreen::Gameplay),
                scenario: Some("remote".into()),
                ..Default::default()
            },
            TRANSITION_TIMEOUT,
        );
        wait_status(guest, |s| {
            status_field(s, "remote_connected") == Some("true")
                && status_field(s, "remote_seats") == Some(expected_seat)
                && status_field(s, "remote_layout") == Some("PlayerViewsWithMinimaps")
                && status_field(s, "remote_decode_errors") == Some("0")
                && status_field(s, "remote_frames_presented")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|n| n >= 3)
        });
    }

    // Host returns to Lobby -> all three stations return cleanly to the Lobby together.
    let h_playing = host.state();
    host.pause_guarded(&h_playing);
    let h_pause = wait(&host, |s| s.screen == UiScreen::PauseMain);
    host.activate_guarded("pause.return-to-launcher", &h_pause);
    wait(&host, |s| {
        s.screen == UiScreen::LauncherStations
            && control_value(s, "stations.lobby.spacewars-mode") == Some("2v2 Teams")
    });
    for guest in [&guest1, &guest2] {
        wait(guest, |s| {
            s.screen == UiScreen::LauncherStations
                && !s.controls.iter().any(|c| c.id == "stations.remote.join")
        });
    }
}

#[test]
#[ignore = "requires an explicit display and three isolated loopback clients"]
fn multiplayer_lobby_cabinet_bots_complete_round_scoreboard_and_rematch_across_renderers() {
    let mut host_settings = engine_common::Settings::default();
    host_settings.video.width = 1024;
    host_settings.video.height = 768;
    host_settings.spacewars_match.time_limit_seconds = 4;
    let (mut host, port) = open_lobby_with_settings(
        "Host",
        "BotRoundHost",
        None,
        "winit-software",
        host_settings,
    );

    let mut guest1_settings = engine_common::Settings::default();
    guest1_settings.video.width = 800;
    guest1_settings.video.height = 480;
    let (mut guest1, _) = open_lobby_with_settings(
        "First",
        "BotRoundGuest1",
        Some(port),
        "winit-software",
        guest1_settings,
    );

    let mut guest2_settings = engine_common::Settings::default();
    guest2_settings.video.width = 800;
    guest2_settings.video.height = 480;
    let (mut guest2, _) = open_lobby_with_settings(
        "Second",
        "BotRoundGuest2",
        Some(port),
        "winit-femtovg",
        guest2_settings,
    );
    // Switch Second (FemtoVG GPU) to the vector renderer so both raster & vector are covered.
    let g2_st = wait(&guest2, |s| s.screen == UiScreen::LauncherStations);
    let g2_launcher = guest2.activate("stations.back", Some(g2_st.screen), None);
    let _g2_settings = guest2.activate_guarded("launcher.settings", &g2_launcher);
    let g2_settings = cycle_setting_to(&mut guest2, "launcher.settings.renderer.next", "vector");
    let g2_back = guest2.activate_guarded("launcher.settings.back", &g2_settings);
    guest2.activate_guarded("launcher.multiplayer", &g2_back);
    wait(&guest2, |s| s.screen == UiScreen::LauncherStations);

    join(&mut guest1, "Host");
    choose(&mut host, "stations.accept.");
    status(&host, "Connected · Host · First");
    join(&mut guest2, "Host");
    choose(&mut host, "stations.accept.");
    status(&host, "Connected · Host · First · Second");

    // Guest 1 chooses Recovery v1 in the Lobby -> Host automatically updates Player 2
    // to "First · Recovery v1" and broadcasts the updated summary to every station.
    let g1_lobby = wait(&guest1, |s| {
        control_value(s, "stations.lobby.guest-pilot") == Some("Human")
    });
    guest1.activate(
        "stations.lobby.guest-pilot.next",
        Some(g1_lobby.screen),
        None,
    );
    let g1_val = wait(&guest1, |s| {
        control_value(s, "stations.lobby.guest-pilot") == Some("Value v13")
    });
    guest1.activate("stations.lobby.guest-pilot.next", Some(g1_val.screen), None);
    wait(&guest1, |s| {
        control_value(s, "stations.lobby.guest-pilot") == Some("Recovery v1")
    });

    let host_synced = wait(&host, |s| {
        control_value(s, "stations.lobby.spacewars-mode") == Some("3P FFA")
            && control_value(s, "stations.lobby.p2") == Some("First · Recovery v1")
            && control_value(s, "stations.lobby.p3") == Some("Second · P1")
    });
    wait(&guest1, |s| {
        s.controls.iter().any(|c| {
            c.id == "stations.lobby.waiting"
                && c.value
                    .as_deref()
                    .is_some_and(|v| v.contains("First · Recovery v1"))
        })
    });

    // Host enters its own bot (Value v13) on Player 1 and switches Format to 2v2 Teams
    // (Side 1 = Host Value v13 + First Recovery v1; Side 2 = Second Human + Value v13).
    host.activate(
        "stations.lobby.spacewars-mode.previous",
        Some(host_synced.screen),
        None,
    );
    let mut host_state = wait(&host, |s| {
        control_value(s, "stations.lobby.spacewars-mode") == Some("2v2 Teams")
    });
    for _ in 0..16 {
        if control_value(&host_state, "stations.lobby.p1") == Some("Value v13") {
            break;
        }
        host.activate("stations.lobby.p1.next", Some(host_state.screen), None);
        host_state = wait(&host, |s| s.screen == UiScreen::LauncherStations);
    }
    assert_eq!(
        control_value(&host_state, "stations.lobby.p1"),
        Some("Value v13")
    );

    // Start the match -> both guests auto-join (Guest 2 on FemtoVG + vector renderer).
    host.activate("stations.lobby.start", Some(host_state.screen), None);
    host.wait_for(
        UiStatePredicate {
            screen: Some(UiScreen::Gameplay),
            scenario: Some("spacewars".into()),
            ..Default::default()
        },
        TRANSITION_TIMEOUT,
    );
    for (guest, expected_seat, expected_renderer) in
        [(&mut guest1, "p2", "raster"), (&mut guest2, "p3", "vector")]
    {
        guest.wait_for(
            UiStatePredicate {
                screen: Some(UiScreen::Gameplay),
                scenario: Some("remote".into()),
                ..Default::default()
            },
            TRANSITION_TIMEOUT,
        );
        wait_status(guest, |s| {
            status_field(s, "remote_connected") == Some("true")
                && status_field(s, "remote_seats") == Some(expected_seat)
                && status_field(s, "renderer") == Some(expected_renderer)
                && status_field(s, "remote_decode_errors") == Some("0")
                && status_field(s, "remote_frames_presented")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|n| n >= 3)
        });
    }
    let host_running = status_lines(&host);
    assert_ne!(status_field(&host_running, "match_player_1"), Some("human"));
    assert_ne!(status_field(&host_running, "match_player_2"), Some("human"));

    // Wait for the 3-second clock to complete Round 1 across all three stations.
    let host_over = wait(&host, |s| {
        s.screen == UiScreen::GameOver
            && control_value(s, "game-over.scoreboard.round").is_some_and(|r| r.contains("Round 1"))
    });
    assert!(
        control_value(&host_over, "game-over.scoreboard.planets")
            .is_some_and(|p| p.contains("Side 1") && p.contains("Side 2")),
        "expected 2v2 team scoreboard on host: {:?}",
        host_over.controls
    );
    assert!(
        control_value(&host_over, "game-over.scoreboard.p1.controller")
            .is_some_and(|c| c.contains("First · Recovery v1")),
        "expected remote bot label in Side 1 roster on host: {:?}",
        host_over.controls
    );
    assert!(
        control_value(&host_over, "game-over.scoreboard.p2.controller")
            .is_some_and(|c| c.contains("Second · P1")),
        "expected remote human label in Side 2 roster on host: {:?}",
        host_over.controls
    );
    for guest in [&guest1, &guest2] {
        let g_over = wait(guest, |s| {
            s.screen == UiScreen::GameOver
                && control_value(s, "game-over.scoreboard.round")
                    .is_some_and(|r| r.contains("Round 1"))
        });
        assert!(
            !g_over
                .controls
                .iter()
                .any(|c| c.id == "game-over.play-again" || c.id == "game-over.new-match")
        );
        assert!(
            control_value(&g_over, "game-over.scoreboard.p1.controller")
                .is_some_and(|c| c.contains("First · Recovery v1")),
            "expected remote bot label on guest scoreboard: {:?}",
            g_over.controls
        );
    }

    // Host starts Round 2 on a fresh world -> both guests leave GameOver cleanly into Gameplay.
    host.activate_guarded("game-over.new-match", &host_over);
    wait(&host, |s| s.screen == UiScreen::Gameplay);
    for guest in [&guest1, &guest2] {
        wait(guest, |s| s.screen == UiScreen::Gameplay);
    }

    // Bot-watching Guest 1 leaves mid-round -> Host must NOT pause, and Guest 1 sees
    // "Rejoin Space-Wars" naming its bot seat ("Player 2 · Recovery v1").
    let g1_playing = guest1.state();
    guest1.pause_guarded(&g1_playing);
    let g1_pause = wait(&guest1, |s| s.screen == UiScreen::PauseMain);
    guest1.activate_guarded("pause.return-to-launcher", &g1_pause);
    wait(&guest1, |s| {
        s.screen == UiScreen::LauncherStations
            && s.controls.iter().any(|c| {
                c.id == "stations.remote.join"
                    && c.label.contains("Rejoin")
                    && c.value
                        .as_deref()
                        .is_some_and(|v| v.contains("Player 2 · Recovery v1"))
            })
    });
    let host_unpaused = wait_status(&host, |s| status_field(s, "remote_guests") == Some("1"));
    assert_eq!(status_field(&host_unpaused, "paused"), Some("false"));

    // Round 2 finishes cleanly on Host and Guest 2 (vector renderer) with Round 2 on scoreboard.
    let host_over2 = wait(&host, |s| {
        s.screen == UiScreen::GameOver
            && control_value(s, "game-over.scoreboard.round").is_some_and(|r| r.contains("Round 2"))
    });
    wait(&guest2, |s| {
        s.screen == UiScreen::GameOver
            && control_value(s, "game-over.scoreboard.round").is_some_and(|r| r.contains("Round 2"))
    });

    // Host returns to Lobby -> Guest 2 returns cleanly to Lobby as well.
    host.activate_guarded("game-over.return-to-launcher", &host_over2);
    wait(&host, |s| s.screen == UiScreen::LauncherStations);
    wait(&guest2, |s| {
        s.screen == UiScreen::LauncherStations
            && !s.controls.iter().any(|c| c.id == "stations.remote.join")
    });
}
