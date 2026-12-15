use super::*;
use spacewars_control::{ClockState, ClockTriggerRequest, InputButton, InputPressRequest};

fn clock_state(h: &FunctionalHarness) -> ClockState {
    h.client.clock_state_before(request_deadline()).unwrap()
}

fn wait_clock(h: &FunctionalHarness, predicate: impl Fn(&ClockState) -> bool) -> ClockState {
    let until = Instant::now() + TRANSITION_TIMEOUT;
    loop {
        let state = clock_state(h);
        if predicate(&state) {
            return state;
        }
        assert!(Instant::now() < until, "clock state timed out: {state:?}");
        thread::sleep(Duration::from_millis(40));
    }
}

fn open_clock_station(
    name: &'static str,
    test_name: &'static str,
    host_port: Option<u16>,
    width: u32,
    height: u32,
) -> (FunctionalHarness, u16) {
    let mut settings = engine_common::Settings::default();
    settings.video.width = width;
    settings.video.height = height;
    settings.clock.event_profile = engine_common::ClockEventProfile::Off;
    settings.clock.events.duck = true;
    settings.clock.events.rain = true;
    settings.clock.events.chess = true;
    settings.clock.rain_amount = engine_common::ClockRainAmount::Light;
    let mut h =
        FunctionalHarness::spawn_configured(test_name, "winit-software", 4242, Some(settings))
            .unwrap();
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
    h.activate_guarded("launcher.multiplayer", &launcher);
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

fn start_clock_from_lobby(h: &mut FunctionalHarness) -> UiState {
    let st = wait(h, |s| s.screen == UiScreen::LauncherStations);
    let launcher = h.activate("stations.back", Some(st.screen), None);
    let selected = h.activate_until_scenario("clock", launcher);
    h.activate_guarded("launcher.start", &selected);
    h.wait_for(
        UiStatePredicate {
            screen: Some(UiScreen::Gameplay),
            scenario: Some("clock".into()),
            ..Default::default()
        },
        TRANSITION_TIMEOUT,
    )
}

#[test]
#[ignore = "requires an explicit display and two isolated loopback clients"]
fn clock_two_stations_share_presence_and_cross_visiting_duck() {
    // 800x480 HyperPixel Clock paired with a 1024x768 cabinet also running Clock (#889).
    let (mut host, port) = open_clock_station("Host", "ClockVisitHost", None, 800, 480);
    let (mut peer, _) = open_clock_station("First", "ClockVisitPeer", Some(port), 1024, 768);

    join(&mut peer, "Host");
    choose(&mut host, "stations.accept.");
    status(&host, "Connected · Host · First");
    status(&peer, "Connected · Host · First");

    let host_play = start_clock_from_lobby(&mut host);
    let _peer_play = start_clock_from_lobby(&mut peer);

    // Both stations detect each other as active Clocks regardless of hardware/window size.
    wait_status(&host, |s| status_field(s, "clock_peers") == Some("First"));
    wait_status(&peer, |s| status_field(s, "clock_peers") == Some("Host"));

    // Start Rain on Host (flat responsive floor) and bring in a player duck, then walk it
    // straight out Host's hinged side door so it crosses directly into First's Clock.
    let initial = clock_state(&host);
    host.client
        .clock_trigger_before(
            &ClockTriggerRequest::new(&initial, engine_common::ClockEventKind::Rain),
            request_deadline(),
        )
        .unwrap();
    let rain_ready = wait_clock(&host, |s| {
        s.event_kind == Some(engine_common::ClockEventKind::Rain)
    });
    assert_eq!(
        rain_ready.event_kind,
        Some(engine_common::ClockEventKind::Rain)
    );

    let press_join = InputPressRequest::new(&host_play, InputButton::North);
    host.client
        .input_press_before(&press_join, request_deadline())
        .unwrap();
    let spawned = wait_clock(&host, |s| {
        s.player_duck
            .as_ref()
            .is_some_and(|p| p.phase == "running" || p.phase == "exiting")
    });
    let left_to_right = spawned.player_duck.as_ref().unwrap().duck.left_to_right;
    let move_btn = if left_to_right {
        InputButton::Right
    } else {
        InputButton::Left
    };
    // Walk the duck across the flat Rain floor and straight out Host's hinged side door.
    // InputPressRequest caps hold_ms at 2000ms, so issue bounded holds until it crosses.
    let until = Instant::now() + Duration::from_secs(14);
    let mut arrived = false;
    while Instant::now() < until {
        if status_field(&status_lines(&peer), "clock_duck_received") == Some("1") {
            arrived = true;
            break;
        }
        let state = host.state();
        let mut walk = InputPressRequest::new(&state, move_btn);
        walk.hold_ms = 1500;
        host.client
            .input_press_before(&walk, Instant::now() + Duration::from_secs(4))
            .unwrap();
    }
    assert!(arrived, "duck did not exit Host and arrive on peer in time");

    // As soon as the duck exits Host's side door, First opens its opposite door and admits
    // Host's visiting duck wearing Host's scarf.
    let peer_diag = wait_status(&peer, |s| {
        status_field(s, "clock_duck_visitor_home") == Some("Host")
            && status_field(s, "clock_duck_visitor_returning") == Some("false")
            && status_field(s, "clock_duck_received") == Some("1")
    });
    assert_eq!(status_field(&peer_diag, "clock_peers"), Some("Host"));
    let peer_clock = wait_clock(&peer, |s| {
        s.duck
            .as_ref()
            .and_then(|d| d.visit.as_ref())
            .is_some_and(|v| v.phase == engine_common::ClockDuckPhase::Running)
    });
    let visiting = peer_clock
        .duck
        .as_ref()
        .expect("visiting duck should be live on peer Clock");
    assert_eq!(
        visiting.left_to_right,
        left_to_right,
        "duck exiting Host's {} door should enter peer's opposite door",
        if left_to_right { "right" } else { "left" }
    );
    peer.capture_screenshot("clock-visiting-duck-peer.png");

    let host_diag = wait_status(&host, |s| {
        status_field(s, "clock_duck_sent") == Some("1")
            && status_field(s, "clock_duck_away") == Some("First")
    });
    assert_eq!(status_field(&host_diag, "clock_duck_refused"), Some("0"));

    // When First leaves Clock back to Launcher, Host immediately clears First from clock_peers
    // and clears its away-duck state cleanly.
    let peer_playing = peer.state();
    peer.pause_guarded(&peer_playing);
    let peer_pause = wait(&peer, |s| s.screen == UiScreen::PauseMain);
    let peer_more = peer.activate_guarded("pause.more", &peer_pause);
    peer.activate_guarded("pause.return-to-launcher", &peer_more);
    wait(&peer, |s| s.screen == UiScreen::LauncherMain);
    wait_status(&host, |s| {
        status_field(s, "clock_peers") == Some("")
            && status_field(s, "clock_duck_away") == Some("none")
    });
}

#[test]
#[ignore = "requires an explicit display and two isolated loopback clients"]
fn clock_two_stations_play_birds_chess_across_clocks() {
    // 800x480 HyperPixel Clock paired with a 1024x768 cabinet running Clock (#889 Part B):
    // Host's duck plays First's crow on one shared chess match across both Clocks.
    let (mut host, port) = open_clock_station("Host", "ClockChessHost", None, 800, 480);
    let (mut peer, _) = open_clock_station("First", "ClockChessPeer", Some(port), 1024, 768);

    join(&mut peer, "Host");
    choose(&mut host, "stations.accept.");
    status(&host, "Connected · Host · First");
    status(&peer, "Connected · Host · First");

    let _host_play = start_clock_from_lobby(&mut host);
    let _peer_play = start_clock_from_lobby(&mut peer);

    wait_status(&host, |s| status_field(s, "clock_peers") == Some("First"));
    wait_status(&peer, |s| status_field(s, "clock_peers") == Some("Host"));

    // Trigger Chess on Host: Host invites First so Host plays Duck and First plays Crow.
    let initial = clock_state(&host);
    host.client
        .clock_trigger_before(
            &ClockTriggerRequest::new(&initial, engine_common::ClockEventKind::Chess),
            request_deadline(),
        )
        .unwrap();

    let host_diag = wait_status(&host, |s| {
        status_field(s, "clock_chess_peer") == Some("First")
            && status_field(s, "clock_chess_local_bird") == Some("duck")
            && status_field(s, "clock_chess_match_id").is_some_and(|id| id != "0")
    });
    let peer_diag = wait_status(&peer, |s| {
        status_field(s, "clock_chess_peer") == Some("Host")
            && status_field(s, "clock_chess_local_bird") == Some("crow")
            && status_field(s, "clock_chess_match_id").is_some_and(|id| id != "0")
    });
    let match_id = status_field(&host_diag, "clock_chess_match_id").unwrap();
    assert_eq!(
        status_field(&peer_diag, "clock_chess_match_id"),
        Some(match_id),
        "both Clocks should play the same chess match ID"
    );

    // Wait for setup and at least two alternating moves (one by Host's duck, one by First's crow).
    let play_deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let h_diag = status_lines(&host);
        let p_diag = status_lines(&peer);
        let h_sent: u64 = status_field(&h_diag, "clock_chess_moves_sent")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let h_recv: u64 = status_field(&h_diag, "clock_chess_moves_received")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let p_sent: u64 = status_field(&p_diag, "clock_chess_moves_sent")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let p_recv: u64 = status_field(&p_diag, "clock_chess_moves_received")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let h_actions = clock_state(&host)
            .chess_run
            .as_ref()
            .and_then(|r| r.current_match.as_ref())
            .map_or(0, |m| m.actions);
        let p_actions = clock_state(&peer)
            .chess_run
            .as_ref()
            .and_then(|r| r.current_match.as_ref())
            .map_or(0, |m| m.actions);
        if h_sent >= 1
            && h_recv >= 1
            && p_sent >= 1
            && p_recv >= 1
            && h_actions >= 2
            && p_actions >= 2
        {
            break;
        }
        assert!(
            Instant::now() < play_deadline,
            "two-Clock chess timed out waiting for alternating moves:\nHost:\n{h_diag}\nPeer:\n{p_diag}"
        );
        thread::sleep(Duration::from_millis(80));
    }

    // Wait briefly until both boards are on the same action count and verify identical move history.
    let sync_deadline = Instant::now() + Duration::from_secs(6);
    let (host_match, peer_match) = loop {
        let hm = clock_state(&host)
            .chess_run
            .and_then(|r| r.current_match)
            .unwrap();
        let pm = clock_state(&peer)
            .chess_run
            .and_then(|r| r.current_match)
            .unwrap();
        if hm.actions == pm.actions && hm.actions >= 2 {
            break (hm, pm);
        }
        assert!(
            Instant::now() < sync_deadline,
            "boards did not converge on identical action count: host={hm:?} peer={pm:?}"
        );
        thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(host_match.white, peer_match.white);
    assert_eq!(host_match.side_to_move, peer_match.side_to_move);
    assert_eq!(host_match.last_move, peer_match.last_move);
    assert!(host_match.last_move.is_some());

    host.capture_screenshot("clock-chess-host.png");
    peer.capture_screenshot("clock-chess-peer.png");

    // Leaving Clock on First sends ChessPack so Host packs up its visit cleanly.
    let peer_playing = peer.state();
    peer.pause_guarded(&peer_playing);
    let peer_pause = wait(&peer, |s| s.screen == UiScreen::PauseMain);
    let peer_more = peer.activate_guarded("pause.more", &peer_pause);
    peer.activate_guarded("pause.return-to-launcher", &peer_more);
    wait(&peer, |s| s.screen == UiScreen::LauncherMain);

    wait_status(&host, |s| status_field(s, "clock_peers") == Some(""));
    let host_packing = wait_clock(&host, |s| {
        s.chess.as_ref().is_none_or(|c| {
            matches!(
                c.phase,
                engine_common::ClockChessPhase::Clearing
                    | engine_common::ClockChessPhase::Closing
                    | engine_common::ClockChessPhase::Leaving
            ) || c.ending.is_some()
        })
    });
    assert!(
        host_packing
            .chess
            .as_ref()
            .is_none_or(|c| c.ending == Some(engine_common::ClockChessEnding::Next))
    );
}
