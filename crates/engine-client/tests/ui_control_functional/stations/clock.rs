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
