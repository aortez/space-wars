use super::*;
use std::net::{Ipv4Addr, TcpListener};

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

fn open(name: &'static str, host: Option<u16>) -> (FunctionalHarness, u16) {
    let backend = if name == "Second" {
        "winit-femtovg"
    } else {
        "winit-software"
    };
    let mut h = FunctionalHarness::spawn_configured(name, backend, 4242, None).unwrap();
    let launcher = h.wait_until_ready();
    let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut config = format!("name = '{name}'\nport = {port}\nloopback_only = true\n");
    if let Some(host) = host {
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
#[ignore = "requires an explicit display; uses only loopback and isolated settings"]
fn stations_require_approval_and_track_three_clients_across_page_changes() {
    let (mut host, port) = open("Host", None);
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
        let mut stream = std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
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
    let (mut first, _) = open("First", Some(port));
    choose(&mut first, "stations.join.");
    let prompt = status(&host, "First wants to join");
    assert!(!selected_control(&prompt).starts_with("stations.accept."));
    assert!(!control_ids(&prompt).contains(&"stations.leave"));
    host.capture_screenshot("request.png");
    choose(&mut host, "stations.decline.");
    status(&first, "declined");
    assert!(!host.run_path().join("config/recent-stations.json").exists());

    choose(&mut first, "stations.join.");
    choose(&mut host, "stations.accept.");
    status(&first, "Connected · Host · First");
    let joined = status(&host, "Connected · Host · First");
    let settings = host.activate_guarded("stations.back", &joined);
    assert_eq!(settings.screen, UiScreen::LauncherSound);
    assert_eq!(selected_control(&settings), "settings.stations");

    let (mut second, _) = open("Second", Some(port));
    choose(&mut second, "stations.join.");
    status(&second, "Waiting");
    host.activate_guarded("settings.stations", &settings);
    status(&host, "Second wants to join");
    choose(&mut host, "stations.accept.");
    for h in [&host, &first, &second] {
        status(h, "Connected · Host · First · Second");
    }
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
    // Reconnect in the opposite direction using an automatically saved address.
    let state = wait(&host, |s| s.controls.iter().any(|c| c.label == "First"));
    let id = &state
        .controls
        .iter()
        .find(|c| c.label == "First")
        .unwrap()
        .id;
    host.activate_guarded(id, &state);
    choose(&mut first, "stations.accept.");
    status(&host, "Connected · First · Host");
    first.terminate_child();
    status(&host, "disconnected");
    choose(&mut host, "stations.back");
    let until = Instant::now() + TRANSITION_TIMEOUT;
    while TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_err() {
        assert!(Instant::now() < until, "listener survived the page");
        thread::sleep(Duration::from_millis(40));
    }
}
