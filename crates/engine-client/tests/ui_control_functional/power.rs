use super::*;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixDatagram, UnixListener};
use std::sync::{Arc, Mutex};
use std::thread;

#[test]
#[ignore = "requires an explicit display; CI runs this test under Xvfb"]
fn power_controls_kiosk_quit_and_systemd_notify_smoke() {
    let dir = tempfile::tempdir().unwrap();

    // 1. Fake systemd NOTIFY_SOCKET to verify READY=1 and WATCHDOG=1 datagrams.
    let notify_path = dir.path().join("notify.sock");
    let notify_sock = UnixDatagram::bind(&notify_path).unwrap();
    notify_sock
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();

    // 2. Fake device status socket to verify confirmed Power requests.
    let status_path = dir.path().join("status.sock");
    let status_listener = UnixListener::bind(&status_path).unwrap();
    let power_requests: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&power_requests);
    thread::spawn(move || {
        for stream in status_listener.incoming() {
            let Ok(stream) = stream else { break };
            let mut line = String::new();
            if BufReader::new(&stream).read_line(&mut line).is_err() {
                continue;
            }
            if let Ok(req) = serde_json::from_str::<serde_json::Value>(&line) {
                if req.get("command").and_then(|v| v.as_str()) == Some("power") {
                    let action = req
                        .get("action")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_owned();
                    recorded.lock().unwrap().push(action.clone());
                    let reply = format!("{{\"schema\":1,\"power\":{{\"action\":\"{action}\"}}}}\n");
                    let _ = (&stream).write_all(reply.as_bytes());
                } else {
                    let _ = (&stream).write_all(b"{\"schema\":1,\"time\":{\"usable\":true}}\n");
                }
            }
        }
    });

    let extra_env = vec![
        ("SPACEWARS_KIOSK_MODE", "1".to_owned()),
        ("NOTIFY_SOCKET", notify_path.display().to_string()),
        ("WATCHDOG_USEC", "2000000".to_owned()),
        (
            "SPACEWARS_DEVICE_STATUS_SOCKET",
            status_path.display().to_string(),
        ),
        ("SPACEWARS_DEVICE_STATUS_ALLOW_CURRENT_UID", "1".to_owned()),
    ];

    run_functional_test_with_env("power-kiosk", &extra_env, |h| {
        let launcher = h.wait_until_ready();
        // Kiosk mode hides Quit from the launcher so users cannot hit a blank screen.
        assert!(!control_ids(&launcher).contains(&"launcher.quit"));

        // Verify READY=1 and at least one WATCHDOG=1 arrived from the live client.
        let mut saw_ready = false;
        let mut saw_watchdog = false;
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut buf = [0u8; 128];
        while !(saw_ready && saw_watchdog) && Instant::now() < deadline {
            if let Ok(n) = notify_sock.recv(&mut buf) {
                let text = std::str::from_utf8(&buf[..n]).unwrap_or("");
                if text.contains("READY=1") {
                    saw_ready = true;
                }
                if text.contains("WATCHDOG=1") {
                    saw_watchdog = true;
                }
            }
        }
        assert!(saw_ready, "expected systemd READY=1 datagram from client");
        assert!(
            saw_watchdog,
            "expected systemd WATCHDOG=1 datagram from client"
        );

        // Open System -> Power from launcher and verify two-step confirmation defaults to Cancel.
        let settings = h.activate_guarded("launcher.sound", &launcher);
        let power = h.activate_guarded("settings.power", &settings);
        assert_eq!(power.screen, UiScreen::LauncherPower);
        assert!(control_ids(&power).contains(&"power.restart"));
        assert!(control_ids(&power).contains(&"power.shutdown"));
        assert!(control_ids(&power).contains(&"power.back"));
        h.capture_screenshot("launcher-power.png");

        let confirm = h.activate("power.shutdown", Some(UiScreen::LauncherPower), None);
        assert_eq!(selected_control(&confirm), "power.cancel");
        assert!(power_requests.lock().unwrap().is_empty());
        h.capture_screenshot("launcher-power-confirm.png");

        let cancelled = h.activate("power.cancel", Some(UiScreen::LauncherPower), None);
        assert_eq!(selected_control(&cancelled), "power.shutdown");
        assert!(power_requests.lock().unwrap().is_empty());

        let settings = h.activate("power.back", Some(UiScreen::LauncherPower), None);
        assert_eq!(settings.screen, UiScreen::LauncherSound);
        assert_eq!(selected_control(&settings), "settings.power");

        // Reaching Power from a paused Clock keeps Clock paused, then confirmed Restart hits the socket.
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
        let power = h.activate_guarded("settings.power", &settings);
        assert_eq!(power.screen, UiScreen::PausePower);
        assert!(power.paused);
        assert_eq!(power.scenario_revision, game.scenario_revision);

        let confirm = h.activate("power.restart", Some(UiScreen::PausePower), None);
        assert_eq!(selected_control(&confirm), "power.cancel");
        let _ = h.activate("power.confirm", Some(UiScreen::PausePower), None);

        let wait_deadline = Instant::now() + Duration::from_secs(5);
        while power_requests.lock().unwrap().is_empty() && Instant::now() < wait_deadline {
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(*power_requests.lock().unwrap(), vec!["restart"]);
    });
}
