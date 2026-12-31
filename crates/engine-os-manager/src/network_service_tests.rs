use super::*;
use crate::network_controller::{Snapshot, WriteResult};
use crate::network_observation::Observation;
use crate::network_policy::{Activity, Clock};
use std::io::{BufRead, BufReader, Read};
use std::process::{Command, Stdio};
use std::sync::Mutex;

struct World {
    ms: u64,
    radio: Observation,
    activity: Activity,
    writes: Vec<bool>,
    barrier: Option<(SyncSender<()>, Receiver<()>)>,
    snapshot_delay: Duration,
    snapshots: usize,
    wg_factory: Option<Box<dyn Fn() -> Box<dyn crate::network_wireguard::WireGuardBackend> + Send>>,
}
#[derive(Clone)]
struct Fake(Arc<Mutex<World>>);
impl Fake {
    fn new() -> Self {
        Self(Arc::new(Mutex::new(World {
            ms: 0,
            radio: Observation {
                schema: 1,
                bus_owner: ":1.7".into(),
                pid: 71,
                networking_enabled: true,
                wireless_enabled: true,
                wireless_hardware_enabled: true,
                startup: false,
                checkpoint_count: 0,
                state: 70,
                profile_revision: engine_ota::Sha256::digest(b"fixture"),
                profile_count: 1,
                ethernet_available: false,
                wireless_available: true,
            },
            activity: Activity {
                ssh_sessions: Some(false),
                checkpoints: Some(false),
                install_lock: Some(false),
                operations: Some(false),
            },
            writes: Vec::new(),
            barrier: None,
            snapshot_delay: Duration::ZERO,
            snapshots: 0,
            wg_factory: None,
        })))
    }
}
impl Backend for Fake {
    type ShutdownGuard = ();
    fn clock(&mut self) -> Result<Clock> {
        Ok(Clock {
            boot_id: "11111111-2222-3333-4444-555555555555".into(),
            ms: self.0.lock().unwrap().ms,
        })
    }
    fn snapshot(&mut self) -> Result<Snapshot> {
        let delay = {
            let mut world = self.0.lock().unwrap();
            world.snapshots += 1;
            world.snapshot_delay
        };
        thread::sleep(delay);
        let clock = self.clock()?;
        let world = self.0.lock().unwrap();
        Ok(Snapshot {
            change: None,
            expected: None,
            clock,
            radio: world.radio.clone(),
            activity: world.activity,
        })
    }
    fn shutdown_guard(&mut self) -> Result<Option<()>> {
        Ok(Some(()))
    }
    fn set_wireless(&mut self, _expected: &Observation, enabled: bool) -> Result<WriteResult> {
        let barrier = self.0.lock().unwrap().barrier.take();
        if let Some((entered, resume)) = barrier {
            entered.send(()).unwrap();
            resume.recv_timeout(Duration::from_secs(5)).unwrap();
        }
        let mut world = self.0.lock().unwrap();
        world.writes.push(enabled);
        world.radio.wireless_enabled = enabled;
        Ok(WriteResult::Returned)
    }
    fn wireguard_backend(&self) -> Option<Box<dyn crate::network_wireguard::WireGuardBackend>> {
        self.0
            .lock()
            .unwrap()
            .wg_factory
            .as_ref()
            .map(|factory| factory())
    }
}

fn uid() -> u32 {
    unsafe { libc::geteuid() }
}
fn request(path: &Path, operation: &Request) -> Result<serde_json::Value> {
    request_from(path, operation, uid())
}
fn status(path: &Path) -> serde_json::Value {
    request(path, &Request::Status { schema: 1 }).unwrap()
}

#[test]
fn diagnostic_reads_do_not_start_slow_refreshes_or_report_themselves_busy() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("network.sock");
    let fake = Fake::new();
    let controller = Controller::open(&temp.path().join("state"), fake.clone()).unwrap();
    let access = controller.access();
    let _server = NetworkServer::bind(&path, uid(), controller).unwrap();
    let until = Instant::now() + Duration::from_secs(1);
    while access.status().is_none_or(|s| s.actual.is_none()) {
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(2));
    }
    let snapshots = {
        let mut world = fake.0.lock().unwrap();
        world.snapshot_delay = Duration::from_millis(150);
        world.snapshots
    };
    for _ in 0..3 {
        let observed = status(&path);
        assert!(observed["error"].is_null());
        assert!(observed["status"]["deferred"].is_null(), "{observed}");
        assert_eq!(observed["status"]["actual"]["wireless_enabled"], true);
    }
    assert_eq!(fake.0.lock().unwrap().snapshots, snapshots);
}

#[test]
fn socket_wireless_fallback_changes_only_the_owned_time_reservation() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("network.sock");
    let fake = Fake::new();
    fake.0.lock().unwrap().radio.ethernet_available = true;
    let _server =
        crate::network_runtime::start_with(&temp.path().join("state"), &path, uid(), fake.clone())
            .unwrap();
    let token = "a".repeat(64);
    let admitted = request(
        &path,
        &Request::Admit {
            schema: 1,
            token: token.clone(),
            kind: HoldKind::TimeCheck,
        },
    )
    .unwrap();
    assert_eq!(admitted["availability"], "ethernet-ready");
    fake.0.lock().unwrap().ms = 15_000;
    let fallback = request(
        &path,
        &Request::RequireWireless {
            schema: 1,
            token: token.clone(),
        },
    )
    .unwrap();
    assert!(fallback["error"].is_null());
    assert_eq!(fallback["availability"], "wireless-ready");
    assert_eq!(
        fallback["status"]["policy"]["holds"][0]["expires_in_ms"],
        105_000
    );
    assert!(!fallback.to_string().contains(&token));
    fake.0.lock().unwrap().ms = 120_000;
    let late = request(&path, &Request::RequireWireless { schema: 1, token }).unwrap();
    assert!(!late["error"].is_null());
}

#[test]
fn network_watch_revokes_old_authority_before_a_blocking_policy_mutation() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("network.sock");
    let fake = Fake::new();
    let mut controller = Controller::open(&temp.path().join("state"), fake.clone()).unwrap();
    let generation = controller.status().unwrap().policy.generation;
    controller
        .set_policy(
            generation,
            Policy {
                partial_offline: true,
                stay_connected: false,
            },
        )
        .unwrap();
    for ms in (0..=110_000).step_by(1000) {
        fake.0.lock().unwrap().ms = ms;
        controller.tick().unwrap();
    }
    assert!(!fake.0.lock().unwrap().radio.wireless_enabled);
    let watch = Watch::default();
    let _server = NetworkServer::bind_watched(&path, uid(), controller, watch.clone()).unwrap();
    let before = status(&path);
    let clock = Clock {
        boot_id: "11111111-2222-3333-4444-555555555555".into(),
        ms: 110_000,
    };
    assert!(
        watch
            .read(|| Some(clock.clone()))
            .unwrap()
            .status
            .policy
            .policy
            .partial_offline
    );
    let (entered_tx, entered_rx) = mpsc::sync_channel(1);
    let (resume_tx, resume_rx) = mpsc::sync_channel(1);
    fake.0.lock().unwrap().barrier = Some((entered_tx, resume_rx));
    let work = thread::spawn(move || {
        request(
            &path,
            &Request::SetPolicy {
                schema: 1,
                generation: before["status"]["policy"]["generation"].as_u64().unwrap(),
                policy: Policy::default(),
            },
        )
        .unwrap()
    });
    entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(
        watch.read(|| Some(clock.clone())).is_none(),
        "provider guard must not see old mode during write"
    );
    resume_tx.send(()).unwrap();
    assert!(work.join().unwrap()["error"].is_null());
    assert!(
        !watch
            .read(|| Some(clock.clone()))
            .unwrap()
            .status
            .policy
            .policy
            .partial_offline
    );
}

#[test]
fn runtime_start_owns_policy_before_replacing_a_stale_socket_and_preserves_saved_policy() {
    use crate::network_runtime::start_with;
    use std::os::unix::fs::MetadataExt;
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("network.sock");
    let state = temp.path().join("state");
    let server = start_with(&state, &path, uid(), Fake::new()).unwrap();
    let original = fs::metadata(&path).unwrap().ino();
    assert!(start_with(&state, &path, uid(), Fake::new()).is_err());
    assert_eq!(fs::metadata(&path).unwrap().ino(), original);
    let before = status(&path);
    let reply = request(
        &path,
        &Request::SetPolicy {
            schema: 1,
            generation: before["status"]["policy"]["generation"].as_u64().unwrap(),
            policy: Policy {
                partial_offline: false,
                stay_connected: true,
            },
        },
    )
    .unwrap();
    assert!(reply["error"].is_null());
    drop(server);
    let _server = start_with(&state, &path, uid(), Fake::new()).unwrap();
    assert_eq!(
        status(&path)["status"]["policy"]["policy"]["stay_connected"],
        true
    );

    let regular = temp.path().join("regular");
    fs::write(&regular, b"keep this file").unwrap();
    assert!(
        start_with(
            &temp.path().join("other-state"),
            &regular,
            uid(),
            Fake::new()
        )
        .is_err()
    );
    assert_eq!(fs::read(&regular).unwrap(), b"keep this file");
}

#[test]
fn native_off_write_without_a_live_install_guard_is_never_submitted() {
    use crate::network_runtime::Native;
    let expected = Fake::new().0.lock().unwrap().radio.clone();
    // No host bus or install path is touched: the guard check precedes both.
    let mut backend = Native::default();
    assert_eq!(
        backend.set_wireless(&expected, false).unwrap(),
        WriteResult::NotSubmitted
    );
}

#[test]
#[ignore = "run explicitly as root inside a user namespace; uses only private state and a fake radio"]
fn shared_setup_client_recovers_capacity_from_expired_ssh_admissions() {
    assert_eq!(uid(), 0);
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("network.sock");
    let fake = Fake::new();
    fake.0.lock().unwrap().activity.ssh_sessions = Some(true);
    let _server =
        crate::network_runtime::start_with(&temp.path().join("state"), &path, uid(), fake.clone())
            .unwrap();
    for n in 0..32 {
        let reply = request(
            &path,
            &Request::Admit {
                schema: 1,
                token: format!("{n:064x}"),
                kind: HoldKind::Ssh,
            },
        )
        .unwrap();
        assert!(reply["error"].is_null());
        assert_eq!(reply["availability"], "session-protected");
    }
    let hold = spacewars_control::network::SetupHold::at(&path).unwrap();
    futures_lite::future::block_on(async {
        // Live SSH admission slots cannot be evicted by the setup screen.
        assert!(hold.admit().await.is_err());
        fake.0.lock().unwrap().ms = 120_000;
        assert_eq!(
            status(&path)["status"]["policy"]["holds"]
                .as_array()
                .unwrap()
                .len(),
            32
        );
        hold.admit().await.unwrap();
        let admitted = status(&path);
        let holds = admitted["status"]["policy"]["holds"].as_array().unwrap();
        assert_eq!(holds.len(), 1);
        assert_eq!(holds[0]["kind"], "setup");
        hold.renew().await.unwrap();
        hold.release().await.unwrap();
        assert!(
            status(&path)["status"]["policy"]["holds"]
                .as_array()
                .unwrap()
                .is_empty()
        );
    });
    assert!(fake.0.lock().unwrap().writes.is_empty());
}

#[test]
#[ignore = "run explicitly as root inside a user namespace; uses only private state and a fake radio"]
fn shared_setup_client_interoperates_with_the_root_coordinator() {
    assert_eq!(uid(), 0);
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("network.sock");
    let state = temp.path().join("state");
    let fake = Fake::new();
    let server = crate::network_runtime::start_with(&state, &path, uid(), fake.clone()).unwrap();
    let hold = spacewars_control::network::SetupHold::at(&path).unwrap();
    futures_lite::future::block_on(async {
        hold.admit().await.unwrap();
        assert_eq!(
            status(&path)["status"]["policy"]["holds"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        fake.0.lock().unwrap().radio.profile_revision =
            engine_ota::Sha256::digest(b"setup profile");
        hold.renew().await.unwrap();
        assert_eq!(status(&path)["status"]["suspended"], "profiles-changed");
        hold.release().await.unwrap();
        assert!(
            status(&path)["status"]["policy"]["holds"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        assert_eq!(status(&path)["status"]["suspended"], "profiles-changed");
        hold.admit().await.unwrap();
    });
    drop(server);
    let _server = crate::network_runtime::start_with(&state, &path, uid(), fake).unwrap();
    futures_lite::future::block_on(async {
        assert!(hold.renew().await.is_err()); // A restart loses temporary ownership.
        hold.admit().await.unwrap();
        hold.release().await.unwrap();
    });
}

#[test]
fn runtime_retries_initial_owner_contention_without_initializing_over_the_owner() {
    use crate::network_runtime::{spawn_with, start_with};
    let temp = tempfile::tempdir().unwrap();
    let state = temp.path().join("state");
    let path = temp.path().join("network.sock");
    let held = Controller::open(&state, Fake::new()).unwrap();
    let (attempt_tx, attempt_rx) = mpsc::sync_channel(1);
    let service_path = path.clone();
    let _runtime = spawn_with(move || {
        let result = start_with(&state, &service_path, uid(), Fake::new());
        let _ = attempt_tx.try_send(result.is_ok());
        result
    });
    assert!(!attempt_rx.recv_timeout(Duration::from_secs(2)).unwrap());
    assert!(!path.exists());
    drop(held);
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if attempt_rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap()
        {
            break;
        }
    }
    assert!(status(&path)["error"].is_null());
}

#[test]
fn runtime_restarts_a_stopped_coordinator_after_releasing_its_store() {
    use crate::network_runtime::{spawn_with, start_with};
    let temp = tempfile::tempdir().unwrap();
    let state = temp.path().join("state");
    let path = temp.path().join("network.sock");
    let service_path = path.clone();
    let (started_tx, started_rx) = mpsc::sync_channel(1);
    let _runtime = spawn_with(move || {
        let server = start_with(&state, &service_path, uid(), Fake::new())?;
        started_tx.try_send(server.stop.clone()).unwrap();
        Ok(server)
    });
    let first = started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    let before = status(&path);
    let reply = request(
        &path,
        &Request::SetPolicy {
            schema: 1,
            generation: before["status"]["policy"]["generation"].as_u64().unwrap(),
            policy: Policy {
                partial_offline: false,
                stay_connected: true,
            },
        },
    )
    .unwrap();
    assert!(reply["error"].is_null());
    first.store(true, Ordering::Relaxed);
    let _second = started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let after = status(&path);
    assert_eq!(after["status"]["policy"]["policy"]["stay_connected"], true);
    assert!(
        after["status"]["policy"]["generation"].as_u64().unwrap()
            > reply["status"]["policy"]["generation"].as_u64().unwrap()
    );
}
fn raw(path: &Path, bytes: &[u8]) -> serde_json::Value {
    let mut stream = UnixStream::connect(path).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(7)))
        .unwrap();
    stream.write_all(bytes).unwrap();
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).unwrap();
    serde_json::from_str(&line).unwrap()
}

fn child(path: &Path, operation: &Request) -> serde_json::Value {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "network_service::tests::subprocess_request",
            "--nocapture",
        ])
        .env("SPACEWARS_NETWORK_TEST_SOCKET", path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(&serde_json::to_vec(operation).unwrap())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let output = String::from_utf8(output.stdout).unwrap();
    let reply = output
        .lines()
        .find_map(|line| line.split_once("NETWORK_REPLY=").map(|(_, reply)| reply))
        .unwrap();
    serde_json::from_str(reply).unwrap()
}

// Invoked by child() to exercise real peer credentials without Python or other
// optional packages on the target image. Ordinary suite execution is a no-op.
#[test]
fn subprocess_request() {
    let Some(path) = std::env::var_os("SPACEWARS_NETWORK_TEST_SOCKET") else {
        return;
    };
    let mut bytes = Vec::new();
    std::io::stdin()
        .take(FRAME_LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .unwrap();
    assert!(bytes.len() <= FRAME_LIMIT);
    let operation: Request = serde_json::from_slice(&bytes).unwrap();
    let reply = request(Path::new(&path), &operation).unwrap();
    println!("NETWORK_REPLY={reply}");
}

#[test]
fn real_peers_own_temporary_holds_but_deployments_survive_process_gaps() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("network.sock");
    let controller = Controller::open(&temp.path().join("state"), Fake::new()).unwrap();
    let _server = NetworkServer::bind(&path, uid(), controller).unwrap();
    assert!(request_from(&path, &Request::Status { schema: 1 }, uid() + 1).is_err());
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o660
    );
    let token = HoldToken::generate().unwrap().expose().to_owned();
    let request_admit = Request::Admit {
        schema: 1,
        token: token.clone(),
        kind: HoldKind::Setup,
    };
    let admitted = request(&path, &request_admit).unwrap();
    assert_eq!(admitted["availability"], "wireless-ready");
    assert!(!admitted.to_string().contains(&token));
    assert_eq!(
        request(&path, &request_admit).unwrap()["status"]["policy"]["holds"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let release = Request::Release {
        schema: 1,
        token: token.clone(),
    };
    assert_eq!(child(&path, &release)["error"], "rejected");
    assert!(
        request(
            &path,
            &Request::Renew {
                schema: 1,
                token: token.clone()
            }
        )
        .unwrap()["error"]
            .is_null()
    );
    assert!(request(&path, &release).unwrap()["error"].is_null());
    assert!(request(&path, &release).unwrap()["error"].is_null());
    let deploy = Request::Admit {
        schema: 1,
        token,
        kind: HoldKind::Deployment,
    };
    assert!(child(&path, &deploy)["error"].is_null());
    assert_eq!(
        status(&path)["status"]["policy"]["holds"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert!(request(&path, &release).unwrap()["error"].is_null());
}

#[test]
fn narrow_protocol_rejects_spoofed_identity_arbitrary_operations_and_stale_policy() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("network.sock");
    let fake = Fake::new();
    let controller = Controller::open(&temp.path().join("state"), fake.clone()).unwrap();
    let _server = NetworkServer::bind(&path, uid(), controller).unwrap();
    if uid() != 0 {
        let before = status(&path);
        assert_eq!(
            request(
                &path,
                &Request::Admit {
                    schema: 1,
                    token: HoldToken::generate().unwrap().expose().into(),
                    kind: HoldKind::Ssh,
                }
            )
            .unwrap()["error"],
            "rejected"
        );
        assert_eq!(
            status(&path)["status"]["policy"],
            before["status"]["policy"]
        );
    } else {
        let reply = request(
            &path,
            &Request::Admit {
                schema: 1,
                token: HoldToken::generate().unwrap().expose().into(),
                kind: HoldKind::Ssh,
            },
        )
        .unwrap();
        assert!(reply["error"].is_null());
        assert_eq!(reply["availability"], "session-protected");
        assert_eq!(reply["status"]["policy"]["holds"][0]["kind"], "ssh");
    }
    for bytes in [
        b"{\"schema\":2,\"command\":\"status\"}\n".as_slice(),
        b"{\"schema\":1,\"command\":\"status\",\"uid\":0}\n",
        b"{\"schema\":1,\"command\":\"status\",\"pid\":1}\n",
        b"{\"schema\":1,\"command\":\"execute\",\"path\":\"/bin/sh\"}\n",
        b"{\"schema\":1,\"command\":\"restart\",\"unit\":\"sshd\"}\n",
        b"not-json\n",
    ] {
        assert_eq!(raw(&path, bytes)["error"], "invalid-request");
    }
    let mut large = vec![b' '; FRAME_LIMIT + 1];
    large.push(b'\n');
    assert_eq!(raw(&path, &large)["error"], "invalid-request");
    let generation = status(&path)["status"]["policy"]["generation"]
        .as_u64()
        .unwrap();
    let change = Request::SetPolicy {
        schema: 1,
        generation,
        policy: Policy {
            partial_offline: false,
            stay_connected: true,
        },
    };
    assert!(request(&path, &change).unwrap()["error"].is_null());
    assert_eq!(
        request(
            &path,
            &Request::SetPolicy {
                schema: 1,
                generation,
                policy: Policy::default()
            }
        )
        .unwrap()["error"],
        "rejected"
    );
    assert!(
        status(&path)["status"]["policy"]["policy"]["stay_connected"]
            .as_bool()
            .unwrap()
    );
    assert!(fake.0.lock().unwrap().writes.is_empty());
    fs::write(temp.path().join("state/state.json"), b"{}").unwrap();
    // Mutations still check storage even when diagnostics use a completed
    // snapshot. Once detected, corruption invalidates cached radio evidence.
    assert_eq!(request(&path, &change).unwrap()["error"], "rejected");
    let failed = status(&path);
    assert_eq!(failed["status"]["deferred"], "storage-unavailable");
    assert!(failed["status"]["actual"].is_null());
    assert!(failed["status"]["activity"].is_null());
    assert!(fake.0.lock().unwrap().writes.is_empty());
}

#[test]
fn client_deadline_includes_a_stalled_reply() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("network.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let worker = thread::spawn(move || {
        let (_stream, _) = listener.accept().unwrap();
        thread::sleep(Duration::from_millis(200));
    });
    let start = Instant::now();
    assert!(
        request_before(
            &path,
            &Request::Status { schema: 1 },
            uid(),
            start + Duration::from_millis(30)
        )
        .is_err()
    );
    assert!(start.elapsed() < Duration::from_millis(150));
    worker.join().unwrap();
}

#[test]
fn a_socket_hold_during_shutdown_waits_for_restoration() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("network.sock");
    let fake = Fake::new();
    let mut controller = Controller::open(&temp.path().join("state"), fake.clone()).unwrap();
    let generation = controller.status().unwrap().policy.generation;
    controller
        .set_policy(
            generation,
            Policy {
                partial_offline: true,
                stay_connected: false,
            },
        )
        .unwrap();
    for ms in (0..=110_000).step_by(1000) {
        fake.0.lock().unwrap().ms = ms;
        controller.status().unwrap();
    }
    let (entered_tx, entered_rx) = mpsc::sync_channel(1);
    let (resume_tx, resume_rx) = mpsc::sync_channel(1);
    fake.0.lock().unwrap().barrier = Some((entered_tx, resume_rx));
    let _server = NetworkServer::bind(&path, uid(), controller).unwrap();
    entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    let (ack_tx, ack_rx) = mpsc::sync_channel(1);
    let worker = thread::spawn(move || {
        ack_tx
            .send(request(
                &path,
                &Request::Admit {
                    schema: 1,
                    token: HoldToken::generate().unwrap().expose().into(),
                    kind: HoldKind::Setup,
                },
            ))
            .unwrap();
    });
    assert!(matches!(
        ack_rx.recv_timeout(Duration::from_millis(100)),
        Err(mpsc::RecvTimeoutError::Timeout)
    ));
    resume_tx.send(()).unwrap();
    let reply = ack_rx
        .recv_timeout(Duration::from_secs(3))
        .unwrap()
        .unwrap();
    assert_eq!(reply["availability"], "wireless-ready");
    assert_eq!(reply["status"]["actual"]["wireless_enabled"], true);
    assert_eq!(fake.0.lock().unwrap().writes, [false, true]);
    worker.join().unwrap();
}

#[test]
fn expired_queue_work_and_changed_process_identity_cannot_mutate_policy() {
    let temp = tempfile::tempdir().unwrap();
    let controller = Controller::open(&temp.path().join("state"), Fake::new()).unwrap();
    let access = controller.access();
    let (tx, rx) = mpsc::sync_channel(4);
    let stop = Arc::new(AtomicBool::new(false));
    let stopping = stop.clone();
    let worker =
        thread::spawn(move || coordinate(controller, rx, &stopping, Watch::default(), None));
    let identity = Caller {
        uid: uid(),
        pid: std::process::id(),
        process_start_ticks: kiosk_health::process(std::process::id(), uid()).unwrap(),
    };
    for expired in [true, false] {
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        tx.send(Work {
            request: Request::Admit {
                schema: 1,
                token: HoldToken::generate().unwrap().expose().into(),
                kind: HoldKind::Setup,
            },
            caller: Caller {
                process_start_ticks: identity.process_start_ticks + u64::from(!expired),
                ..identity
            },
            deadline: if expired {
                Instant::now() - Duration::from_secs(1)
            } else {
                Instant::now() + Duration::from_secs(2)
            },
            reply: reply_tx,
        })
        .unwrap();
        let reply = reply_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(
            serde_json::to_value(reply).unwrap()["error"],
            if expired { "expired" } else { "owner-gone" }
        );
    }
    assert!(access.status().unwrap().policy.holds.is_empty());
    stop.store(true, Ordering::Relaxed);
    worker.join().unwrap();
}

#[test]
fn unauthorized_peers_and_excess_or_incomplete_connections_are_bounded() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("network.sock");
    let controller = Controller::open(&temp.path().join("state"), Fake::new()).unwrap();
    let _server = NetworkServer::bind(&path, uid(), controller).unwrap();
    let mut clients = Vec::new();
    for _ in 0..CLIENTS {
        let mut client = UnixStream::connect(&path).unwrap();
        client.write_all(b"{").unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(7)))
            .unwrap();
        clients.push(client);
    }
    thread::sleep(Duration::from_millis(250));
    let started = Instant::now();
    assert!(request(&path, &Request::Status { schema: 1 }).is_err());
    assert!(started.elapsed() < Duration::from_secs(2));
    for client in &mut clients {
        let mut bytes = String::new();
        client.read_to_string(&mut bytes).unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&bytes).unwrap()["error"],
            "invalid-request"
        );
    }
    if uid() != 0 {
        let other = temp.path().join("other.sock");
        let controller = Controller::open(&temp.path().join("other"), Fake::new()).unwrap();
        let _other = NetworkServer::bind(&other, uid() + 1, controller).unwrap();
        assert!(request(&other, &Request::Status { schema: 1 }).is_err());
    }
}

#[test]
fn a_dead_coordinator_is_unavailable_rather_than_temporary_queue_pressure() {
    let (mut client, server) = UnixStream::pair().unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let caller = peer(&server, uid()).unwrap();
    let (tx, rx) = mpsc::sync_channel(1);
    drop(rx);
    let worker = thread::spawn(move || {
        handle(
            server,
            caller,
            tx,
            Access::default(),
            Arc::new(AtomicUsize::new(0)),
        )
        .unwrap()
    });
    client
        .write_all(b"{\"schema\":1,\"command\":\"status\"}\n")
        .unwrap();
    let mut line = String::new();
    BufReader::new(client).read_line(&mut line).unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&line).unwrap()["error"],
        "unavailable"
    );
    worker.join().unwrap();
}

// Exercise the root-only handler without requiring the test runner to be root.
// Production supplies Caller exclusively from SO_PEERCRED; the real listener's
// non-root rejection is tested separately below.
fn root_protection(access: Access) -> serde_json::Value {
    unqueued_request(access, b"{\"command\":\"protect-ssh\",\"schema\":1}\n")
}

fn unqueued_request(access: Access, request: &[u8]) -> serde_json::Value {
    let (mut client, server) = UnixStream::pair().unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(1)))
        .unwrap();
    let (tx, rx) = mpsc::sync_channel(1);
    let worker = thread::spawn(move || {
        handle(
            server,
            Caller {
                uid: 0,
                pid: std::process::id(),
                process_start_ticks: 1,
            },
            tx,
            access,
            Arc::new(AtomicUsize::new(0)),
        )
        .unwrap()
    });
    client.write_all(request).unwrap();
    let mut line = String::new();
    BufReader::new(client).read_line(&mut line).unwrap();
    worker.join().unwrap();
    assert!(rx.try_recv().is_err()); // no work queued behind the stalled save
    serde_json::from_str(&line).unwrap()
}

#[test]
fn diagnostic_cache_bounds_startup_and_preserves_staleness_and_failure() {
    let request = b"{\"command\":\"status\",\"schema\":1}\n";
    let started = Instant::now();
    assert_eq!(
        unqueued_request(Access::default(), request)["error"],
        "unavailable"
    );
    assert!(started.elapsed() < Duration::from_secs(1));

    let temp = tempfile::tempdir().unwrap();
    let mut controller = Controller::open(&temp.path().join("state"), Fake::new()).unwrap();
    let initial = controller.status().unwrap();
    let observed = serde_json::to_value(&initial.observed).unwrap();
    let access = controller.access();
    access.finish(Some(initial), controller.ssh_blocked());
    thread::sleep(Duration::from_millis(5_100));
    let stale = unqueued_request(access.clone(), request);
    assert_eq!(stale["status"]["observed"], observed);
    assert_eq!(stale["status"]["deferred"], "observation-unavailable");
    assert!(stale["status"]["actual"].is_null());
    assert!(stale["status"]["activity"].is_null());
    access.stop();
    let stopped = unqueued_request(access, request);
    assert_eq!(stopped["status"]["deferred"], "coordinator-unavailable");
    assert!(stopped["status"]["actual"].is_null());
}

#[test]
fn stalled_saves_leave_status_and_root_admission_responsive_without_early_ack() {
    for point in ["written", "file-synced", "renamed", "directory-synced"] {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("network.sock");
        let fake = Fake::new();
        let mut controller = Controller::open(&temp.path().join("state"), fake.clone()).unwrap();
        let initial = controller.status().unwrap();
        let access = controller.access();
        access.finish(Some(initial.clone()), controller.ssh_blocked());
        let (entered_tx, entered_rx) = mpsc::sync_channel(1);
        let (resume_tx, resume_rx) = mpsc::sync_channel(1);
        controller.pause_save_at(point, entered_tx, resume_rx);
        let _server = NetworkServer::bind(&path, uid(), controller).unwrap();
        let client_path = path.clone();
        let writer = thread::spawn(move || {
            request(
                &client_path,
                &Request::SetPolicy {
                    schema: 1,
                    generation: initial.policy.generation,
                    policy: Policy {
                        partial_offline: false,
                        stay_connected: true,
                    },
                },
            )
            .unwrap()
        });
        entered_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        let started = Instant::now();
        let observed = status(&path);
        assert!(started.elapsed() < Duration::from_secs(1));
        assert!(observed["error"].is_null());
        assert_eq!(observed["status"]["deferred"], "coordinator-busy");
        assert!(observed["status"]["actual"].is_null());
        assert_eq!(
            observed["status"]["policy"]["policy"]["stay_connected"],
            false
        );
        let live_admission = request(&path, &Request::ProtectSsh { schema: 1 }).unwrap();
        if uid() == 0 {
            assert_eq!(live_admission["availability"], "session-protected");
            assert!(live_admission["error"].is_null());
        } else {
            assert_eq!(live_admission["error"], "rejected");
        }
        for _ in 0..40 {
            let admitted = root_protection(access.clone());
            assert_eq!(admitted["availability"], "session-protected");
            assert!(admitted["error"].is_null());
        }
        assert!(!writer.is_finished());
        assert!(fake.0.lock().unwrap().writes.is_empty());
        resume_tx.send(()).unwrap();
        let committed = writer.join().unwrap();
        assert!(committed["error"].is_null());
        assert_eq!(
            committed["status"]["policy"]["policy"]["stay_connected"],
            true
        );
        assert!(
            committed["status"]["policy"]["holds"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        if uid() != 0 {
            assert_eq!(
                request(&path, &Request::ProtectSsh { schema: 1 }).unwrap()["error"],
                "rejected"
            );
        }
    }
}

#[test]
fn ssh_bridge_waits_for_owned_off_restoration_without_allocating_a_hold() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("network.sock");
    let fake = Fake::new();
    let mut controller = Controller::open(&temp.path().join("state"), fake.clone()).unwrap();
    let generation = controller.status().unwrap().policy.generation;
    controller
        .set_policy(
            generation,
            Policy {
                partial_offline: true,
                stay_connected: false,
            },
        )
        .unwrap();
    for ms in (200_000..=210_000).step_by(1_000) {
        fake.0.lock().unwrap().ms = ms;
        controller.tick().unwrap();
    }
    assert_eq!(fake.0.lock().unwrap().writes, vec![false]);
    let access = controller.access();
    access.finish(Some(controller.status().unwrap()), controller.ssh_blocked());
    let _server = NetworkServer::bind(&path, uid(), controller).unwrap();
    let first = root_protection(access.clone());
    assert_eq!(first["error"], "unavailable");
    let until = Instant::now() + Duration::from_secs(4);
    loop {
        let reply = root_protection(access.clone());
        if reply["error"].is_null() {
            assert_eq!(reply["availability"], "session-protected");
            assert!(
                reply["status"]["policy"]["holds"]
                    .as_array()
                    .unwrap()
                    .is_empty()
            );
            break;
        }
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(fake.0.lock().unwrap().writes, vec![false, true]);
}

#[test]
fn slow_radio_intent_save_fences_admission_and_never_submits_an_early_set() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("network.sock");
    let fake = Fake::new();
    let mut controller = Controller::open(&temp.path().join("state"), fake.clone()).unwrap();
    let generation = controller.status().unwrap().policy.generation;
    controller
        .set_policy(
            generation,
            Policy {
                partial_offline: true,
                stay_connected: false,
            },
        )
        .unwrap();
    for ms in (200_000..210_000).step_by(1_000) {
        fake.0.lock().unwrap().ms = ms;
        controller.tick().unwrap();
    }
    let access = controller.access();
    access.finish(Some(controller.status().unwrap()), controller.ssh_blocked());
    let (entered_tx, entered_rx) = mpsc::sync_channel(1);
    let (resume_tx, resume_rx) = mpsc::sync_channel(1);
    controller.pause_save_at("written", entered_tx, resume_rx);
    fake.0.lock().unwrap().ms = 210_000;
    let _server = NetworkServer::bind(&path, uid(), controller).unwrap();
    entered_rx.recv_timeout(Duration::from_secs(3)).unwrap();
    let started = Instant::now();
    assert_eq!(root_protection(access.clone())["error"], "unavailable");
    assert_eq!(status(&path)["status"]["deferred"], "coordinator-busy");
    assert!(started.elapsed() < Duration::from_secs(1));
    assert!(fake.0.lock().unwrap().writes.is_empty());
    resume_tx.send(()).unwrap();
    let until = Instant::now() + Duration::from_secs(4);
    while !root_protection(access.clone())["error"].is_null() {
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(fake.0.lock().unwrap().writes, vec![false, true]);
}

#[test]
fn stalled_wireguard_dns_never_blocks_coordinator_watch_and_rechecks_setup_before_refresh() {
    use crate::network_wireguard::{
        ProfileIdentity, RecoveryAction, WireGuardBackend, WireGuardPeer, WireGuardProbe,
        WireGuardRefresh, WireGuardStatus,
    };
    use std::net::SocketAddr;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct StalledDnsBackend {
        started: Instant,
        wg_clock_calls: AtomicUsize,
        dns_entered: SyncSender<()>,
        dns_release: Mutex<Option<Receiver<()>>>,
        refreshes: Arc<AtomicUsize>,
    }

    impl WireGuardBackend for StalledDnsBackend {
        fn clock(&mut self) -> Result<Clock> {
            // Advance simulated WireGuard monotonic time past the 5-minute stale
            // threshold by the second probe so recovery triggers immediately.
            let n = self.wg_clock_calls.fetch_add(1, Ordering::SeqCst);
            let ms = if n < 1 {
                self.started.elapsed().as_millis() as u64
            } else {
                310_000 + self.started.elapsed().as_millis() as u64
            };
            Ok(Clock {
                boot_id: "11111111-2222-3333-4444-555555555555".into(),
                ms,
            })
        }

        fn observe(&mut self) -> Result<WireGuardProbe> {
            Ok(WireGuardProbe::Present(WireGuardStatus {
                profile: ProfileIdentity {
                    path: "/org/freedesktop/NetworkManager/Settings/2".into(),
                    uuid: "20000000-0000-4000-8000-000000000000".into(),
                },
                active_connection: Some(
                    "/org/freedesktop/NetworkManager/ActiveConnection/1".into(),
                ),
                activating: false,
                configured_endpoint: "wg.example.invalid:51820".into(),
                peers: vec![WireGuardPeer {
                    last_handshake_sec: 0,
                    current_endpoint: None,
                }],
            }))
        }

        fn resolve(&mut self, _endpoint: &str) -> Option<Vec<SocketAddr>> {
            let _ = self.dns_entered.try_send(());
            if let Some(rx) = self.dns_release.lock().unwrap().take() {
                let _ = rx.recv_timeout(Duration::from_secs(10));
            }
            Some(vec!["203.0.113.99:51820".parse().unwrap()])
        }

        fn refresh(
            &mut self,
            _expected: &Observation,
            _action: &RecoveryAction,
            _resolved: &[SocketAddr],
        ) -> Result<WireGuardRefresh> {
            self.refreshes.fetch_add(1, Ordering::SeqCst);
            Ok(WireGuardRefresh::Refreshed {
                resolved: Some("203.0.113.99:51820".parse().unwrap()),
                endpoint_changed: true,
            })
        }
    }

    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("network.sock");
    let started = Instant::now();
    let fake = Fake::new();
    let (dns_entered_tx, dns_entered_rx) = mpsc::sync_channel(1);
    let (dns_release_tx, dns_release_rx) = mpsc::sync_channel(1);
    let dns_release = Arc::new(Mutex::new(Some(dns_release_rx)));
    let refreshes = Arc::new(AtomicUsize::new(0));
    let refreshes_clone = Arc::clone(&refreshes);
    fake.0.lock().unwrap().wg_factory = Some(Box::new(move || {
        Box::new(StalledDnsBackend {
            started,
            wg_clock_calls: AtomicUsize::new(0),
            dns_entered: dns_entered_tx.clone(),
            dns_release: Mutex::new(dns_release.lock().unwrap().take()),
            refreshes: Arc::clone(&refreshes_clone),
        })
    }));

    let watch = Watch::default();
    let controller = Controller::open(&temp.path().join("state"), fake.clone()).unwrap();
    let _server = NetworkServer::bind_watched(&path, uid(), controller, watch.clone()).unwrap();

    // Advance the coordinator's simulated monotonic clock alongside real wall time.
    let clock_fake = fake.clone();
    let clock_stop = Arc::new(AtomicBool::new(false));
    let clock_stop_bg = Arc::clone(&clock_stop);
    let ticker = thread::spawn(move || {
        while !clock_stop_bg.load(Ordering::Relaxed) {
            clock_fake.0.lock().unwrap().ms = started.elapsed().as_millis() as u64;
            thread::sleep(Duration::from_millis(50));
        }
    });

    // Wait until the off-coordinator WireGuard worker is actively stalled in DNS.
    dns_entered_rx
        .recv_timeout(Duration::from_secs(6))
        .expect("WireGuard worker should enter DNS resolution");

    // Hold DNS stalled for >3.5s while asserting Watch stays fresh for OTA (<5s)
    // and coordinator requests stay immediately responsive.
    let stall_start = Instant::now();
    while stall_start.elapsed() < Duration::from_millis(3_500) {
        let now_ms = started.elapsed().as_millis() as u64;
        let snap = watch.read(|| {
            Some(Clock {
                boot_id: "11111111-2222-3333-4444-555555555555".into(),
                ms: now_ms,
            })
        });
        assert!(
            snap.is_some(),
            "Watch observation went stale (>5s) during WireGuard DNS stall at {:?}",
            stall_start.elapsed()
        );
        thread::sleep(Duration::from_millis(200));
    }
    let req_start = Instant::now();
    let live_status = status(&path);
    assert!(req_start.elapsed() < Duration::from_secs(1));
    assert!(live_status["error"].is_null());

    // Open a Setup hold while DNS is still stalled, then release DNS:
    // the worker's pre-mutation recheck must abort refresh cleanly!
    let admitted = request(
        &path,
        &Request::Admit {
            schema: 1,
            token: HoldToken::generate().unwrap().expose().into(),
            kind: HoldKind::Setup,
        },
    )
    .unwrap();
    assert!(admitted["error"].is_null());
    let _ = dns_release_tx.send(());
    thread::sleep(Duration::from_millis(300));
    assert_eq!(
        refreshes.load(Ordering::SeqCst),
        0,
        "opening Network setup mid-DNS must abort WireGuard refresh"
    );

    clock_stop.store(true, Ordering::Relaxed);
    let _ = ticker.join();
}
