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
            .args(["-cpk", "_spacewars._tcp"])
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
    let state = wait(h, |s| s.controls.iter().any(|c| c.id.starts_with(prefix)));
    let control = state
        .controls
        .iter()
        .find(|c| c.id.starts_with(prefix))
        .unwrap();
    h.activate_guarded(&control.id, &state);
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
    let backend = if name == "Second" {
        "winit-femtovg"
    } else {
        "winit-software"
    };
    let mut h = FunctionalHarness::spawn_configured(name, backend, 4242, None).unwrap();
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
    let settings = host.activate_guarded("stations.back", &joined);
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
