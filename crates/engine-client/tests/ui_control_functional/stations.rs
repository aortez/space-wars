#[path = "stations/clock.rs"]
mod clock;
#[path = "stations/recovery.rs"]
mod recovery;
#[path = "stations/refusal.rs"]
mod refusal;
#[path = "stations/remote_seats.rs"]
mod remote_seats;

use super::*;
use std::net::{Ipv4Addr, TcpListener};

// The ordinary PR run uses loopback. Only the namespace fixture provides
// a private bus and an isolated interface for the discovery run.
fn lan() -> Option<Ipv4Addr> {
    let ip = std::env::var("SPACEWARS_TEST_LAN").ok()?;
    assert!(Path::new("/run/dbus/stations-test").exists());
    Some(ip.parse().unwrap())
}

pub(super) fn client_executable(name: &str) -> std::ffi::OsString {
    if name == "Newer" {
        std::env::var_os("SPACEWARS_NEWER_CLIENT").expect("alternate station client")
    } else {
        env!("CARGO_BIN_EXE_engine-client").into()
    }
}

pub(super) fn configure_test_bus(name: &str, command: &mut Command) {
    if matches!(name, "Host" | "First" | "Second" | "Newer") && lan().is_some() {
        command.env(
            "DBUS_SYSTEM_BUS_ADDRESS",
            "unix:path=/run/dbus/stations-test",
        );
    }
}

fn assert_closed(port: u16) {
    let until = Instant::now() + TRANSITION_TIMEOUT;
    while TcpListener::bind((lan().unwrap_or(Ipv4Addr::LOCALHOST), port)).is_err() {
        assert!(Instant::now() < until, "unexpected station listener");
        thread::sleep(Duration::from_millis(40));
    }
}

fn assert_withdrawn() {
    if lan().is_none() {
        return;
    }
    let until = Instant::now() + TRANSITION_TIMEOUT;
    loop {
        let output = Command::new("avahi-browse")
            .args(["-cp", "_spacewars._tcp"])
            .output()
            .unwrap();
        assert!(output.status.success());
        if output.stdout.is_empty() {
            return;
        }
        assert!(Instant::now() < until, "stations still advertised");
        thread::sleep(Duration::from_millis(100));
    }
}

fn wait(h: &FunctionalHarness, predicate: impl Fn(&UiState) -> bool) -> UiState {
    let until = Instant::now() + TRANSITION_TIMEOUT;
    loop {
        let state = h.client.ui_state().unwrap();
        if predicate(&state) {
            return state;
        }
        assert!(Instant::now() < until, "Stations timed out: {state:?}");
        thread::sleep(Duration::from_millis(40));
    }
}

fn status(h: &FunctionalHarness, text: &str) -> UiState {
    wait(h, |s| {
        control_value(s, "stations.status").is_some_and(|value| value.contains(text))
    })
}

fn choose(h: &mut FunctionalHarness, prefix: &str) {
    // Async peer and lobby updates can bump UI revision between reads while
    // the control ID itself still identifies the same request or seat row.
    let state = wait(h, |s| s.controls.iter().any(|c| c.id.starts_with(prefix)));
    let control = state
        .controls
        .iter()
        .find(|c| c.id.starts_with(prefix))
        .unwrap();
    h.activate(&control.id, Some(state.screen), None);
}

fn join(h: &mut FunctionalHarness, name: &str) {
    // Discovery may change unrelated rows between reads. The join ID
    // identifies one name and address even when the list changes.
    let state = wait(h, |s| s.controls.iter().any(|c| c.label == name));
    let row = state.controls.iter().find(|c| c.label == name).unwrap();
    assert!(row.id.starts_with("stations.join."));
    h.activate(&row.id, Some(state.screen), None);
}

fn open(name: &'static str, host: Option<u16>) -> (FunctionalHarness, u16) {
    open_with_game(name, host, None)
}

fn open_with_game(
    name: &'static str,
    host: Option<u16>,
    game: Option<engine_chess_save::station::Match>,
) -> (FunctionalHarness, u16) {
    open_client(name, name, host, game)
}

fn open_client(
    name: &'static str,
    test_name: &'static str,
    host: Option<u16>,
    game: Option<engine_chess_save::station::Match>,
) -> (FunctionalHarness, u16) {
    let backend = if name == "Second" {
        "winit-femtovg"
    } else {
        "winit-software"
    };
    let mut h = FunctionalHarness::spawn_configured(test_name, backend, 4242, None).unwrap();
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
    if let Some(host) = host
        && lan().is_none()
    {
        config.push_str(&format!(
            "[[saved]]\nname = 'Host'\naddress = '{}:{host}'\n",
            Ipv4Addr::LOCALHOST
        ));
    }
    fs::write(h.run_path().join("config/stations.toml"), config).unwrap();
    if let Some(m) = game {
        m.save(&h.run_path().join("config")).unwrap();
    }
    let settings = h.activate_guarded("launcher.sound", &launcher);
    h.activate_guarded("settings.stations", &settings);
    let state = wait(&h, |s| control_value(s, "stations.name") == Some(name));
    assert_eq!(state.screen, UiScreen::LauncherStations);
    (h, port)
}

#[test]
#[ignore = "requires an explicit display; uses isolated settings and loopback or the private Avahi fixture"]
fn stations_require_approval_and_track_three_clients_across_page_changes() {
    let (mut host, port) = open("Host", None);
    let interface = lan().unwrap_or(Ipv4Addr::LOCALHOST);
    // A peer cannot turn an unsolicited command into a settings edit or
    // launch, even when it writes a malformed or oversized record.
    use std::io::{Read, Write};
    let settings = host.run_path().join("config/settings.toml");
    let original = fs::read(&settings).ok();
    for bytes in [
        b"not json\n".to_vec(),
        vec![b'x'; 1024],
        br#"{"type":"join"}
"#
        .to_vec(),
        br#"{"type":"start_scenario","scenario":"clock"}
"#
        .to_vec(),
    ] {
        let mut stream = std::net::TcpStream::connect((interface, port)).unwrap();
        stream.set_read_timeout(Some(TRANSITION_TIMEOUT)).unwrap();
        stream.write_all(&bytes).unwrap();
        let mut reply = Vec::new();
        stream.read_to_end(&mut reply).unwrap();
        assert!(reply.len() < 1024);
        let state = host.client.ui_state().unwrap();
        assert_eq!(state.screen, UiScreen::LauncherStations);
        assert!(
            !control_ids(&state)
                .iter()
                .any(|id| id.starts_with("stations.accept."))
        );
        assert_eq!(fs::read(&settings).ok(), original);
    }
    if std::env::var_os("SPACEWARS_NEWER_CLIENT").is_some() {
        let (mut newer, _) = open("Newer", Some(port));
        join(&mut newer, "Host");
        for h in [&host, &newer] {
            let mismatch = status(h, "Host needs an update");
            assert!(!control_ids(&mismatch).contains(&"stations.leave"));
            assert!(!h.run_path().join("config/recent-stations.json").exists());
        }
    }
    let (mut first, first_port) = open("First", Some(port));
    if lan().is_some() {
        for (h, peer) in [(&host, "First"), (&first, "Host")] {
            wait(h, |state| {
                state
                    .controls
                    .iter()
                    .any(|c| c.label == peer && c.value.as_deref() == Some("Nearby · Ask to join"))
            });
        }
    }
    join(&mut first, "Host");
    let prompt = status(&host, "First wants to join");
    assert!(!selected_control(&prompt).starts_with("stations.accept."));
    assert!(!control_ids(&prompt).contains(&"stations.leave"));
    host.capture_screenshot("request.png");
    choose(&mut host, "stations.decline.");
    status(&first, "declined");
    assert!(!host.run_path().join("config/recent-stations.json").exists());

    join(&mut first, "Host");
    choose(&mut host, "stations.accept.");
    status(&first, "Connected · Host · First");
    let joined = status(&host, "Connected · Host · First");
    let settings = host.activate("stations.back", Some(joined.screen), None);
    assert_eq!(settings.screen, UiScreen::LauncherSound);
    assert_eq!(selected_control(&settings), "settings.stations");

    // Leave the setup page and play the Clock. An incoming request must
    // never pause the host or switch scenarios on its own.
    let launcher = host.activate_guarded("sound.back", &settings);
    let clock = host.activate_until_scenario("clock", launcher);
    host.activate_guarded("launcher.start", &clock);
    let game = host.wait_for(
        UiStatePredicate {
            screen: Some(UiScreen::Gameplay),
            scenario: Some("clock".into()),
            ..Default::default()
        },
        TRANSITION_TIMEOUT,
    );
    let (mut second, second_port) = open("Second", Some(port));
    let state = wait(&second, |s| s.controls.iter().any(|c| c.label == "Host"));
    let host_row = state.controls.iter().find(|c| c.label == "Host").unwrap();
    if lan().is_some() {
        assert_eq!(host_row.value.as_deref(), Some("Nearby · Ask to join"));
    }
    join(&mut second, "Host");
    status(&second, "Waiting");
    let playing = host.client.ui_state().unwrap();
    assert_eq!(playing.screen, UiScreen::Gameplay);
    assert!(!playing.paused);
    assert_eq!(playing.scenario_revision, game.scenario_revision);
    host.pause_guarded(&playing);
    let paused = host.wait_for(
        UiStatePredicate {
            screen: Some(UiScreen::PauseMain),
            ..Default::default()
        },
        TRANSITION_TIMEOUT,
    );
    let settings = host.clock_more("pause.sound", &paused);
    host.activate_guarded("settings.stations", &settings);
    let request = status(&host, "Second wants to join");
    assert_eq!(request.screen, UiScreen::PauseStations);
    assert!(request.paused);
    assert_eq!(request.scenario_revision, game.scenario_revision);
    choose(&mut host, "stations.accept.");
    for h in [&host, &first, &second] {
        status(h, "Connected · Host · First · Second");
    }
    for port in [port, first_port, second_port] {
        assert_closed(port);
    }
    assert_withdrawn();
    host.capture_screenshot("joined.png");
    second.capture_screenshot("joined-gpu.png");
    choose(&mut second, "stations.leave");
    for h in [&host, &first] {
        wait(h, |s| {
            control_value(s, "stations.status")
                .is_some_and(|v| v.trim() == "Connected · Host · First")
        });
    }
    choose(&mut host, "stations.leave");
    status(&first, "disconnected");
    // In the loopback run this address comes only from the earlier acceptance.
    join(&mut host, "First");
    choose(&mut first, "stations.accept.");
    status(&host, "Connected · First · Host");
    first.terminate_child();
    status(&host, "disconnected");
    let returned = host.activate("stations.back", Some(UiScreen::PauseStations), None);
    assert_eq!(returned.screen, UiScreen::PauseSound);
    assert!(returned.paused);
    assert_eq!(returned.scenario_revision, game.scenario_revision);
    second.activate("stations.back", Some(UiScreen::LauncherStations), None);
    assert_closed(port);
    assert_closed(second_port);
    assert_withdrawn();
}

fn open_chess(h: &mut FunctionalHarness) {
    let state = status(h, "Connected");
    let settings = h.activate("stations.back", Some(state.screen), None);
    let launcher = h.activate_guarded("sound.back", &settings);
    let game = h.activate_until_scenario("chess", launcher);
    h.activate_guarded("launcher.start", &game);
    wait(h, |s| control_ids(s).contains(&"gameplay.chess.new-game"));
}

fn tap_chess(h: &mut FunctionalHarness, name: &str) {
    let id = format!("gameplay.chess.{name}");
    wait(h, |s| s.controls.iter().any(|c| c.id == id));
    h.activate(&id, Some(UiScreen::Gameplay), None);
}

fn chess_status(h: &FunctionalHarness, predicate: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + TRANSITION_TIMEOUT;
    loop {
        let response = h
            .client
            .request_before("status\n", request_deadline())
            .unwrap();
        let value: Value = serde_json::from_str(
            response
                .lines()
                .find_map(|l| l.strip_prefix("chess="))
                .unwrap(),
        )
        .unwrap();
        if predicate(&value) {
            return value;
        }
        assert!(Instant::now() < deadline, "Chess timed out. {value}");
        thread::sleep(POLL_INTERVAL);
    }
}

#[test]
#[ignore = "two graphical clients with separate configuration directories on loopback"]
fn chess_two_clients_play_timed_moves_and_pause() {
    let (mut white, port) = open("Host", None);
    let (mut black, _) = open("Second", Some(port));
    join(&mut black, "Host");
    choose(&mut white, "stations.accept.");
    open_chess(&mut white);
    open_chess(&mut black);
    for control in ["new-game", "station-new", "time.next", "invite"] {
        tap_chess(&mut white, control);
    }
    tap_chess(&mut black, "invitation");
    assert_eq!(selected_control(&black.state()), "gameplay.chess.back");
    assert_eq!(
        control_value(&black.state(), "gameplay.chess.accept"),
        Some("Chess invitation · Host · Human · You play Black · 3+2")
    );
    black.capture_screenshot("chess-invitation.png");
    tap_chess(&mut black, "accept");
    for (h, color, opponent) in [(&white, "white", "Second"), (&black, "black", "Host")] {
        let v = chess_status(h, |s| {
            s["station"]["apart"] == false && s["clock"]["running"] == "white"
        });
        assert_eq!(v["station"]["local"], color);
        assert_eq!(v["station"]["opponent"], opponent);
    }
    assert_eq!(selected_control(&black.state()), "gameplay.chess.square.e7");
    black.capture_screenshot("chess-black.png");
    white.capture_screenshot("chess-white.png");
    tap_chess(&mut black, "square.e2");
    assert_eq!(
        control_value(&black.state(), "gameplay.chess.square.e2"),
        Some("White pawn")
    );
    tap_chess(&mut black, "menu");
    let held = chess_status(&white, |s| {
        s["station"]["peer_paused"] == true && s["clock"]["running"].is_null()
    });
    chess_status(&black, |s| {
        s["clock"]["white_ms"] == held["clock"]["white_ms"]
    });
    thread::sleep(Duration::from_millis(180));
    assert_eq!(chess_status(&white, |_| true)["clock"], held["clock"]);
    tap_chess(&mut black, "back-to-game");
    chess_status(&white, |s| s["clock"]["running"] == "white");
    for (i, text) in ["f2f3", "e7e5", "g2g4", "d8h4"].into_iter().enumerate() {
        let h = if i % 2 == 0 { &mut white } else { &mut black };
        for square in [&text[..2], &text[2..]] {
            tap_chess(h, &format!("square.{square}"));
        }
        let done = |s: &Value| s["actions"] == i + 1 && s["station"]["pending"] == false;
        let w = chess_status(&white, done);
        let b = chess_status(&black, done);
        assert_eq!(w["position"], b["position"]);
        assert_eq!(w["last_move"], text);
        if i == 3 {
            assert_eq!(w["result"], json!({"winner":"black","by":"checkmate"}));
            assert_eq!(w["clock"], b["clock"]);
        }
    }
    for h in [&white, &black] {
        let dir = h.run_path().join("config");
        assert!(!dir.join("chess-game.json").exists());
        assert!(dir.join("chess-station-game.json").exists());
    }
}

fn reopen_stations(h: &mut FunctionalHarness) {
    h.restart_client();
    let launcher = h.wait_until_ready();
    let settings = h.activate_guarded("launcher.sound", &launcher);
    h.activate_guarded("settings.stations", &settings);
    wait(h, |v| {
        control_value(v, "stations.name") == Some(h.test_name)
    });
}

#[test]
#[ignore = "two graphical clients rejoining from their saved configuration"]
fn chess_restarts_with_one_queued_move_and_keeps_the_local_game() {
    let (mut white, port) = open("Host", None);
    let (mut black, _) = open("Second", Some(port));
    join(&mut black, "Host");
    choose(&mut white, "stations.accept.");
    open_chess(&mut white);
    open_chess(&mut black);
    for id in [
        "new-game",
        "mode.next",
        "start",
        "square.d2",
        "square.d4",
        "menu",
    ] {
        tap_chess(&mut white, id);
    }
    chess_status(&white, |s| s["save"] == "saved");
    let path = white.run_path().join("config/chess-game.json");
    let original = fs::read(&path).unwrap();
    for id in ["new-game", "station-new", "side.next", "invite"] {
        tap_chess(&mut black, id);
    }
    tap_chess(&mut white, "invitation");
    tap_chess(&mut white, "accept");
    for h in [&white, &black] {
        chess_status(h, |s| s["station"]["apart"] == false);
    }
    black.terminate_child();
    chess_status(&white, |s| s["station"]["apart"] == true);
    for id in ["square.e2", "square.e4"] {
        tap_chess(&mut white, id);
    }
    chess_status(&white, |s| {
        s["actions"] == 1 && s["station"]["pending"] == true
    });
    reopen_stations(&mut white);
    reopen_stations(&mut black);
    join(&mut black, "Host");
    choose(&mut white, "stations.accept.");
    for h in [&mut white, &mut black] {
        open_chess(h);
        tap_chess(h, "station-game");
        tap_chess(h, "resume-station");
    }
    for h in [&white, &black] {
        let game = chess_status(h, |s| {
            s["station"]["apart"] == false && s["station"]["pending"] == false && s["actions"] == 1
        });
        assert_eq!(game["last_move"], "e2e4");
    }
    tap_chess(&mut white, "resign");
    tap_chess(&mut white, "dialog.resign");
    for h in [&white, &black] {
        let game = chess_status(h, |s| {
            s["result"]["by"] == "resignation" && s["station"]["pending"] == false
        });
        assert_eq!(game["result"]["winner"], "black");
    }
    assert_eq!(fs::read(path).unwrap(), original);
    for id in ["menu", "close-station", "continue"] {
        tap_chess(&mut white, id);
    }
    let local = chess_status(&white, |s| s["kept_on_board"] == true);
    assert_eq!(local["last_move"], "d2d4");
    assert!(local["station"].is_null());
}

// A saved turn close to its deadline exercises the live timeout without a
// three-minute sleep. Rematches use only menu choices and the live board.
#[test]
#[ignore = "two graphical clients playing a timeout, claim and computer match"]
fn chess_station_timeout_draw_claim_and_computer_turns() {
    use engine_chess_save::station::{Match, Preset, Seat, Side, Terms};
    let fixture = |side, name: &str| {
        let mut m = Match::new(
            Terms {
                game: 901,
                seed: 42,
                white: Seat::Human,
                black: Seat::Human,
                time: Preset::ThreePlusTwo,
            },
            side,
            name.into(),
        )
        .unwrap();
        m.hold(179500).unwrap();
        Some(m)
    };
    let (mut a, port) = open_with_game("Host", None, fixture(Side::White, "Second"));
    let (mut b, _) = open_with_game("Second", Some(port), fixture(Side::Black, "Host"));
    join(&mut b, "Host");
    choose(&mut a, "stations.accept.");
    for h in [&mut a, &mut b] {
        open_chess(h);
        tap_chess(h, "station-game");
        tap_chess(h, "resume-station");
    }
    for h in [&a, &b] {
        let ended = chess_status(h, |s| {
            s["result"]["by"] == "timeout" && s["station"]["pending"] == false
        });
        assert_eq!(ended["result"]["winner"], "black");
        assert_eq!(ended["clock"]["white_ms"], 0);
    }
    let rematch = |a: &mut FunctionalHarness, b: &mut FunctionalHarness, computers: bool| {
        for h in [&mut *a, &mut *b] {
            tap_chess(h, "menu");
            tap_chess(h, "close-station");
            wait(h, |s| control_ids(s).contains(&"gameplay.chess.new-game"));
        }
        tap_chess(a, "new-game");
        tap_chess(a, "station-new");
        if computers {
            tap_chess(a, "station-player.next");
        }
        tap_chess(a, "invite");
        tap_chess(b, "invitation");
        if computers {
            tap_chess(b, "station-player.next");
        }
        tap_chess(b, "accept");
        for h in [a, b] {
            chess_status(h, |s| {
                s["station"]["apart"] == false && s["result"].is_null()
            });
        }
    };
    rematch(&mut a, &mut b, false);
    for (i, mv) in ["g1f3", "g8f6", "f3g1", "f6g8", "g1f3", "g8f6", "f3g1"]
        .into_iter()
        .enumerate()
    {
        let h = if i % 2 == 0 { &mut a } else { &mut b };
        for square in [&mv[..2], &mv[2..]] {
            tap_chess(h, &format!("square.{square}"));
        }
        for h in [&a, &b] {
            chess_status(h, |s| {
                s["actions"] == i + 1 && s["station"]["pending"] == false
            });
        }
    }
    for id in ["claim-draw", "square.f6", "square.g8"] {
        tap_chess(&mut b, id);
    }
    for h in [&a, &b] {
        let result = chess_status(h, |s| {
            s["result"]["by"] == "threefold-claim" && s["station"]["pending"] == false
        });
        assert_eq!(result["last_move"], "f3g1");
        assert_eq!(result["actions"], 8);
    }
    rematch(&mut a, &mut b, true);
    for h in [&a, &b] {
        let live = chess_status(h, |s| s["actions"].as_u64().is_some_and(|n| n >= 2));
        assert_eq!(live["white"]["level"], "easy");
        assert_eq!(live["black"]["level"], "easy");
    }
}

fn nes_pair(peer: &'static str) -> (FunctionalHarness, FunctionalHarness) {
    let (mut a, port) = open_client("Host", "NesHost", None, None);
    let (mut b, _) = open_client("Peer", peer, Some(port), None);
    join(&mut b, "Host");
    choose(&mut a, "stations.accept.");
    for (h, other) in [(&mut a, "Peer"), (&mut b, "Host")] {
        let state = status(h, "Connected");
        let settings = h.activate("stations.back", Some(state.screen), None);
        let launcher = h.activate_guarded("sound.back", &settings);
        let selected = h.activate_until_scenario("nes", launcher);
        let page = h.activate_guarded("launcher.settings", &selected);
        let choice = "launcher.settings.nes.peer.next";
        assert_eq!(control_value(&page, choice), Some("Local"));
        let linked = h.activate_guarded(choice, &page);
        assert_eq!(control_value(&linked, choice), Some(other));
        h.activate_guarded("launcher.settings.start", &linked);
    }
    (a, b)
}

fn nes_status(h: &FunctionalHarness, predicate: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + TRANSITION_TIMEOUT;
    loop {
        let response = h
            .client
            .request_before("status\n", request_deadline())
            .unwrap();
        if let Some(text) = response.lines().find_map(|line| line.strip_prefix("nes=")) {
            let status = serde_json::from_str(text).unwrap();
            if predicate(&status) {
                return status;
            }
        }
        assert!(Instant::now() < deadline, "NES timed out. {response}");
        thread::sleep(POLL_INTERVAL);
    }
}

#[test]
#[ignore = "requires an explicit display and two isolated loopback clients"]
fn nes_two_clients_play_pause_and_repair_a_divergence() {
    use spacewars_control::{InputButton, InputPressRequest};
    let (mut a, mut b) = nes_pair("NesPeer");
    for (client, role) in [(&a, 1), (&b, 2)] {
        let s = nes_status(client, |s| s["player"] == role && s["delay"] != 0);
        assert!(matches!(s["delay"].as_u64(), Some(1 | 2)));
    }
    for (client, button) in [
        (&a, InputButton::East),
        (&b, InputButton::Right),
        (&a, InputButton::Left),
        (&b, InputButton::East),
    ] {
        let state = client.client.ui_state().unwrap();
        let request = InputPressRequest::new(&state, button);
        client
            .client
            .input_press_before(&request, request_deadline())
            .unwrap();
    }
    let s = b.state();
    b.pause_guarded(&s);
    nes_status(&a, |s| s["message"] == "Paused at the other station");
    let pause = wait(&b, |s| s.screen == UiScreen::PauseMain);
    b.activate_guarded("pause.resume", &pause);
    let checked = |s: &Value| s["last_check"][0] == 240;
    let first = nes_status(&a, checked);
    let second = nes_status(&b, checked);
    assert_eq!(first["last_check"], second["last_check"]);
    let repairs = u32::from(cfg!(debug_assertions) && lan().is_none());
    for s in [first, second] {
        assert_eq!(s["resyncs"], repairs);
    }
    a.terminate_child();
    wait(&b, |s| s.error.is_some());
}

#[test]
#[ignore = "requires an explicit display and two isolated loopback clients"]
fn nes_different_cartridges_never_start() {
    let (a, b) = nes_pair("NesMismatch");
    for h in [&a, &b] {
        wait(h, |s| {
            s.error
                .as_deref()
                .is_some_and(|msg| msg.contains("Different cartridges"))
        });
    }
}
