use super::*;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use zbus::zvariant::Value;

struct PrivateBus(Child, String);
impl PrivateBus {
    fn new() -> Self {
        let mut child = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address=1"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut address = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        Self(child, address.trim().into())
    }
    async fn connect(&self) -> zbus::Connection {
        zbus::connection::Builder::address(self.1.as_str())
            .unwrap()
            .build()
            .await
            .unwrap()
    }
}
impl Drop for PrivateBus {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[derive(Default)]
struct Fixture {
    unstable: AtomicBool,
    slow: AtomicBool,
    reads: AtomicU32,
    mutations: AtomicU32,
    profile_changes: AtomicBool,
    revision_reads: AtomicU32,
    controls: AtomicBool,
    radio_off: AtomicBool,
    deny_write: AtomicBool,
    delay_write: AtomicBool,
    slow_write: AtomicBool,
    write_received: AtomicBool,
    release_write: AtomicBool,
    omit_second_profile: AtomicBool,
    wireless_primary: AtomicBool,
    disconnected: AtomicBool,
    second_wifi: AtomicBool,
    wifi_state: AtomicU32,
    device_autoconnect_off: AtomicBool,
    available: Mutex<Vec<u32>>,
    saved: Mutex<Vec<Saved>>,
    deny_activation: AtomicBool,
    activations: Mutex<Vec<(String, String, String)>>,
    wg_active: AtomicBool,
    wg_activating: AtomicBool,
    deny_deactivate: AtomicBool,
    deactivations: Mutex<Vec<String>>,
}

/// Settings/1 and Settings/2, in order. A missing entry can't be read.
#[derive(Clone)]
struct Saved {
    kind: &'static str,
    id: &'static str,
    interface_name: &'static str,
    autoconnect: bool,
    priority: i32,
    timestamp: u64,
    mode: &'static str,
    flags: u32,
    never_default: bool,
    ipv6_method: &'static str,
    endpoint: &'static str,
    keepalive: u32,
}
impl Saved {
    fn new(priority: i32, timestamp: u64) -> Self {
        Self {
            kind: "802-11-wireless",
            id: "Space-Wars fixture",
            interface_name: "",
            autoconnect: true,
            priority,
            timestamp,
            mode: "",
            flags: 0,
            never_default: false,
            ipv6_method: "auto",
            endpoint: "",
            keepalive: 0,
        }
    }
    fn wireguard(id: &'static str, never_default: bool, endpoint: &'static str) -> Self {
        Self {
            kind: "wireguard",
            id,
            interface_name: "wg-sw",
            autoconnect: true,
            priority: 0,
            timestamp: 500,
            mode: "",
            flags: 0,
            never_default,
            ipv6_method: "disabled",
            endpoint,
            keepalive: 25,
        }
    }
}

fn settings_path(n: u32) -> OwnedObjectPath {
    format!("/org/freedesktop/NetworkManager/Settings/{n}")
        .try_into()
        .unwrap()
}

fn device_path(n: u32) -> OwnedObjectPath {
    format!("/org/freedesktop/NetworkManager/Devices/{n}")
        .try_into()
        .unwrap()
}
struct Manager(Arc<Fixture>);
#[zbus::interface(name = "org.freedesktop.NetworkManager")]
impl Manager {
    #[zbus(property)]
    fn networking_enabled(&self) -> bool {
        true
    }
    #[zbus(property)]
    async fn wireless_enabled(&self) -> bool {
        if self.0.slow.load(Ordering::SeqCst) {
            async_io::Timer::after(Duration::from_secs(2)).await;
        }
        let reads = self.0.reads.fetch_add(1, Ordering::SeqCst);
        !self.0.radio_off.load(Ordering::SeqCst)
            && (!self.0.unstable.load(Ordering::SeqCst) || reads.is_multiple_of(2))
    }
    #[zbus(property)]
    fn wireless_hardware_enabled(&self) -> bool {
        self.0.controls.load(Ordering::SeqCst)
    }
    #[zbus(property)]
    fn startup(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn checkpoints(&self) -> Vec<OwnedObjectPath> {
        if self.0.controls.load(Ordering::SeqCst) {
            return Vec::new();
        }
        vec![
            "/org/freedesktop/NetworkManager/Checkpoint/1"
                .try_into()
                .unwrap(),
        ]
    }
    #[zbus(property)]
    fn state(&self) -> u32 {
        if self.0.disconnected.load(Ordering::SeqCst) {
            40
        } else {
            70
        }
    }
    #[zbus(property)]
    fn primary_connection_type(&self) -> &str {
        if self.0.wireless_primary.load(Ordering::SeqCst) {
            "802-11-wireless"
        } else {
            "802-3-ethernet"
        }
    }
    fn enable(&self, _enabled: bool) {
        self.0.mutations.fetch_add(1, Ordering::SeqCst);
    }
    fn get_devices(&self) -> Vec<OwnedObjectPath> {
        let mut paths = vec![device_path(1), device_path(2)];
        if self.0.second_wifi.load(Ordering::SeqCst) {
            paths.push(device_path(3));
        }
        paths
    }
    fn activate_connection(
        &self,
        connection: OwnedObjectPath,
        device: OwnedObjectPath,
        specific: OwnedObjectPath,
    ) -> zbus::fdo::Result<OwnedObjectPath> {
        if self.0.deny_activation.load(Ordering::SeqCst) {
            return Err(zbus::fdo::Error::AccessDenied(
                "private fixture denial".into(),
            ));
        }
        self.0.activations.lock().unwrap().push((
            connection.to_string(),
            device.to_string(),
            specific.to_string(),
        ));
        if connection.as_str() == "/org/freedesktop/NetworkManager/Settings/2" {
            self.0.wg_active.store(true, Ordering::SeqCst);
        }
        Ok("/org/freedesktop/NetworkManager/ActiveConnection/1"
            .try_into()
            .unwrap())
    }
    #[zbus(property)]
    fn active_connections(&self) -> Vec<OwnedObjectPath> {
        if self.0.wg_active.load(Ordering::SeqCst) || self.0.wg_activating.load(Ordering::SeqCst) {
            vec![
                "/org/freedesktop/NetworkManager/ActiveConnection/1"
                    .try_into()
                    .unwrap(),
            ]
        } else {
            Vec::new()
        }
    }
    fn deactivate_connection(&self, active: OwnedObjectPath) -> zbus::fdo::Result<()> {
        if self.0.deny_deactivate.load(Ordering::SeqCst) {
            return Err(zbus::fdo::Error::AccessDenied(
                "private fixture denial".into(),
            ));
        }
        self.0
            .deactivations
            .lock()
            .unwrap()
            .push(active.to_string());
        self.0.wg_active.store(false, Ordering::SeqCst);
        self.0.wg_activating.store(false, Ordering::SeqCst);
        Ok(())
    }
    #[zbus(property)]
    async fn set_wireless_enabled(&mut self, enabled: bool) -> zbus::fdo::Result<()> {
        if self.0.deny_write.load(Ordering::SeqCst) {
            return Err(zbus::fdo::Error::AccessDenied(
                "private fixture denial".into(),
            ));
        }
        if self.0.slow_write.load(Ordering::SeqCst) {
            self.0.write_received.store(true, Ordering::SeqCst);
            bounded(Duration::from_secs(5), async {
                while !self.0.release_write.load(Ordering::SeqCst) {
                    async_io::Timer::after(Duration::from_millis(1)).await;
                }
                Ok(())
            })
            .await
            .map_err(|_| zbus::fdo::Error::Failed("fixture release deadline".into()))?;
        }
        self.0.mutations.fetch_add(1, Ordering::SeqCst);
        // NM 1.46.6 can reply, and notify the old value, before its cached
        // rfkill state is exported. Delayed tests apply the target later.
        if !self.0.delay_write.load(Ordering::SeqCst) {
            self.0.radio_off.store(!enabled, Ordering::SeqCst);
        }
        Ok(())
    }
}

async fn server(bus: &PrivateBus, fixture: &Arc<Fixture>) -> zbus::Connection {
    zbus::connection::Builder::address(bus.1.as_str())
        .unwrap()
        .name(NAME)
        .unwrap()
        .serve_at(OBJECT, Manager(fixture.clone()))
        .unwrap()
        .serve_at(
            "/org/freedesktop/NetworkManager/Settings",
            Settings(fixture.clone()),
        )
        .unwrap()
        .serve_at(
            "/org/freedesktop/NetworkManager/Settings/1",
            Profile(fixture.clone(), 1),
        )
        .unwrap()
        .serve_at(
            "/org/freedesktop/NetworkManager/Settings/2",
            Profile(fixture.clone(), 2),
        )
        .unwrap()
        .serve_at(device_path(1), Device(fixture.clone(), 1))
        .unwrap()
        .serve_at(device_path(2), Device(fixture.clone(), 2))
        .unwrap()
        .serve_at(device_path(3), Device(fixture.clone(), 3))
        .unwrap()
        .serve_at(
            "/org/freedesktop/NetworkManager/ActiveConnection/1",
            ActiveConn(fixture.clone()),
        )
        .unwrap()
        .build()
        .await
        .unwrap()
}

async fn radio_signal(
    connection: &zbus::Connection,
    fields: HashMap<String, OwnedValue>,
    invalidated: Vec<String>,
) {
    connection
        .emit_signal(
            None::<&str>,
            OBJECT,
            "org.freedesktop.DBus.Properties",
            "PropertiesChanged",
            &(NAME, fields, invalidated),
        )
        .await
        .unwrap();
}

async fn wireless_signal(connection: &zbus::Connection, enabled: bool) {
    radio_signal(
        connection,
        HashMap::from([("WirelessEnabled".into(), OwnedValue::from(enabled))]),
        vec![],
    )
    .await;
}

#[test]
fn continuous_monitor_latches_changes_reversed_between_snapshots_and_ignores_other_senders() {
    use crate::network_controller::Suspension;
    use crate::network_monitor::Monitor;
    let bus = PrivateBus::new();
    futures_lite::future::block_on(async {
        let fixture = Arc::new(Fixture::default());
        fixture.controls.store(true, Ordering::SeqCst);
        let server = server(&bus, &fixture).await;
        let uid = unsafe { libc::geteuid() };
        let mut monitor = Monitor::connect(bus.connect().await, uid).await.unwrap();
        let (before, change) = monitor.observe().await.unwrap();
        assert!(change.is_none());
        let other = bus.connect().await;
        radio_signal(
            &other,
            HashMap::from([("WirelessEnabled".into(), OwnedValue::from(false))]),
            vec![],
        )
        .await;
        assert!(monitor.observe().await.unwrap().1.is_none());
        for enabled in [false, true] {
            radio_signal(
                &server,
                HashMap::from([("WirelessEnabled".into(), OwnedValue::from(enabled))]),
                vec![],
            )
            .await;
        }
        let (after, change) = monitor.observe().await.unwrap();
        assert_eq!(before, after);
        assert_eq!(change, Some(Suspension::ExternalRadioChange));
        assert_eq!(monitor.observe().await.unwrap().1, change);
        assert!(!monitor.prepare(&before, false).await.unwrap());
        let mut resumed = Monitor::connect(bus.connect().await, uid).await.unwrap();
        assert!(resumed.observe().await.unwrap().1.is_none());
        assert_eq!(fixture.mutations.load(Ordering::SeqCst), 0);
    });
}

#[test]
fn continuous_monitor_attributes_one_own_change_and_keeps_later_changes_external() {
    use crate::network_controller::{Suspension, WriteResult};
    use crate::network_monitor::Monitor;
    let bus = PrivateBus::new();
    futures_lite::future::block_on(async {
        let fixture = Arc::new(Fixture::default());
        fixture.controls.store(true, Ordering::SeqCst);
        let server = server(&bus, &fixture).await;
        let uid = unsafe { libc::geteuid() };
        let client = bus.connect().await;
        let mut monitor = Monitor::connect(bus.connect().await, uid).await.unwrap();
        let (before, _) = monitor.observe().await.unwrap();
        assert!(!monitor.prepare(&before, true).await.unwrap());
        assert!(monitor.prepare(&before, false).await.unwrap());
        assert!(!monitor.prepare(&before, false).await.unwrap());
        let result = crate::network_radio::write(&client, uid, &before, false).await;
        assert_eq!(result.as_ref().unwrap(), &WriteResult::Returned);
        monitor.finish_write(&result);
        let (after, change) = monitor.observe().await.unwrap();
        assert!(!after.wireless_enabled);
        assert!(change.is_none());
        // A later transition is not another allowance for our Set.
        radio_signal(
            &server,
            HashMap::from([("WirelessEnabled".into(), OwnedValue::from(true))]),
            vec![],
        )
        .await;
        assert_eq!(
            monitor.observe().await.unwrap().1,
            Some(Suspension::ExternalRadioChange)
        );
        assert_eq!(fixture.mutations.load(Ordering::SeqCst), 1);
    });
}

#[test]
fn continuous_monitor_ignores_redundant_notifications_around_own_transition() {
    use crate::network_controller::{Suspension, WriteResult};
    use crate::network_monitor::Monitor;
    let bus = PrivateBus::new();
    futures_lite::future::block_on(async {
        for enabled in [true, false] {
            let fixture = Arc::new(Fixture::default());
            fixture.controls.store(true, Ordering::SeqCst);
            fixture.radio_off.store(enabled, Ordering::SeqCst);
            let server = server(&bus, &fixture).await;
            let uid = unsafe { libc::geteuid() };
            let client = bus.connect().await;
            let mut monitor = Monitor::connect(bus.connect().await, uid).await.unwrap();
            let (before, _) = monitor.observe().await.unwrap();
            assert!(monitor.prepare(&before, enabled).await.unwrap());
            // NM 1.46.6 reports the old exported value while its cached rfkill
            // bit catches up, then reports the requested value. Replay both.
            radio_signal(
                &server,
                HashMap::from([("WirelessEnabled".into(), OwnedValue::from(!enabled))]),
                vec![],
            )
            .await;
            let result = crate::network_radio::write(&client, uid, &before, enabled).await;
            assert_eq!(result.as_ref().unwrap(), &WriteResult::Returned);
            monitor.finish_write(&result);
            let (after, change) = monitor.observe().await.unwrap();
            assert_eq!(after.wireless_enabled, enabled);
            assert_eq!(change, None, "redundant old value before target {enabled}");
            for _ in 0..2 {
                radio_signal(
                    &server,
                    HashMap::from([("WirelessEnabled".into(), OwnedValue::from(enabled))]),
                    vec![],
                )
                .await;
            }
            assert!(monitor.observe().await.unwrap().1.is_none());
            // A real reversal remains external even if the next snapshot is
            // identical and more duplicate notifications follow it.
            for value in [!enabled, !enabled, enabled, enabled] {
                radio_signal(
                    &server,
                    HashMap::from([("WirelessEnabled".into(), OwnedValue::from(value))]),
                    vec![],
                )
                .await;
            }
            let (last, change) = monitor.observe().await.unwrap();
            assert_eq!(last, after);
            assert_eq!(change, Some(Suspension::ExternalRadioChange));
            assert_eq!(fixture.mutations.load(Ordering::SeqCst), 1);
            server.release_name(NAME).await.unwrap();
        }
    });
}

#[test]
fn continuous_monitor_redundant_notifications_do_not_complete_a_missing_transition() {
    use crate::network_controller::{Suspension, WriteResult};
    use crate::network_monitor::Monitor;
    let bus = PrivateBus::new();
    futures_lite::future::block_on(async {
        let fixture = Arc::new(Fixture::default());
        fixture.controls.store(true, Ordering::SeqCst);
        fixture.radio_off.store(true, Ordering::SeqCst);
        let server = server(&bus, &fixture).await;
        let uid = unsafe { libc::geteuid() };
        let mut monitor = Monitor::connect(bus.connect().await, uid).await.unwrap();
        let (before, _) = monitor.observe().await.unwrap();
        assert!(monitor.prepare(&before, true).await.unwrap());
        // A returned method without the target signal is still incomplete.
        monitor.finish_write(&Ok(WriteResult::Returned));
        for delay in [Duration::ZERO, Duration::from_millis(5100)] {
            async_io::Timer::after(delay).await;
            radio_signal(
                &server,
                HashMap::from([("WirelessEnabled".into(), OwnedValue::from(false))]),
                vec![],
            )
            .await;
            let (_, change) = monitor.observe().await.unwrap();
            if delay.is_zero() {
                assert!(change.is_none());
            } else {
                assert_eq!(change, Some(Suspension::ObservationLost));
            }
        }
        assert!(!monitor.prepare(&before, true).await.unwrap());
        assert_eq!(fixture.mutations.load(Ordering::SeqCst), 0);
    });
}

#[test]
fn continuous_monitor_keeps_a_delayed_transition_until_signal_and_readback_agree() {
    use crate::network_controller::WriteResult;
    use crate::network_monitor::Monitor;
    let bus = PrivateBus::new();
    futures_lite::future::block_on(async {
        for enabled in [true, false] {
            for signal_first in [true, false] {
                let fixture = Arc::new(Fixture::default());
                fixture.controls.store(true, Ordering::SeqCst);
                fixture.radio_off.store(enabled, Ordering::SeqCst);
                fixture.delay_write.store(true, Ordering::SeqCst);
                let server = server(&bus, &fixture).await;
                let uid = unsafe { libc::geteuid() };
                let client = bus.connect().await;
                let mut monitor = Monitor::connect(bus.connect().await, uid).await.unwrap();
                let (before, _) = monitor.observe().await.unwrap();
                assert!(monitor.prepare(&before, enabled).await.unwrap());
                let result = crate::network_radio::write(&client, uid, &before, enabled).await;
                assert_eq!(result.as_ref().unwrap(), &WriteResult::Returned);
                monitor.finish_write(&result);
                // The reply and old-value notifications leave readback unchanged.
                for _ in 0..2 {
                    let (after, change) = monitor.observe().await.unwrap();
                    assert_eq!(after, before);
                    assert!(change.is_none());
                    assert_eq!(monitor.expected(), Some(enabled));
                    wireless_signal(&server, !enabled).await;
                }
                if signal_first {
                    wireless_signal(&server, enabled).await;
                } else {
                    fixture.radio_off.store(!enabled, Ordering::SeqCst);
                }
                let (partial, change) = monitor.observe().await.unwrap();
                let readback = if signal_first { !enabled } else { enabled };
                assert_eq!(partial.wireless_enabled, readback);
                assert!(change.is_none());
                assert_eq!(monitor.expected(), Some(enabled));
                if signal_first {
                    fixture.radio_off.store(!enabled, Ordering::SeqCst);
                } else {
                    wireless_signal(&server, enabled).await;
                }
                let (complete, change) = monitor.observe().await.unwrap();
                assert_eq!(complete.wireless_enabled, enabled);
                assert!(change.is_none(), "enabled={enabled}, first={signal_first}");
                assert_eq!(monitor.expected(), None);
                assert_eq!(fixture.mutations.load(Ordering::SeqCst), 1);
                server.release_name(NAME).await.unwrap();
            }
        }
    });
}

#[test]
fn continuous_monitor_judges_a_delayed_transition_at_its_original_deadline() {
    use crate::network_controller::{Suspension, WriteResult};
    use crate::network_monitor::Monitor;
    let bus = PrivateBus::new();
    futures_lite::future::block_on(async {
        for case in ["duplicates", "queued", "late", "signalled"] {
            let fixture = Arc::new(Fixture::default());
            fixture.controls.store(true, Ordering::SeqCst);
            fixture.radio_off.store(true, Ordering::SeqCst);
            fixture.delay_write.store(true, Ordering::SeqCst);
            let server = server(&bus, &fixture).await;
            let uid = unsafe { libc::geteuid() };
            let client = bus.connect().await;
            let mut monitor = Monitor::connect(bus.connect().await, uid).await.unwrap();
            let (before, _) = monitor.observe().await.unwrap();
            assert!(monitor.prepare(&before, true).await.unwrap());
            let result = crate::network_radio::write(&client, uid, &before, true).await;
            assert_eq!(result.as_ref().unwrap(), &WriteResult::Returned);
            monitor.finish_write(&result);
            match case {
                // Old-value notifications do not extend the original deadline.
                "duplicates" => {
                    for _ in 0..3 {
                        wireless_signal(&server, false).await;
                    }
                    assert!(monitor.observe().await.unwrap().1.is_none());
                    wireless_signal(&server, false).await;
                }
                // Queued before the deadline, but drained after it.
                "queued" => wireless_signal(&server, true).await,
                "signalled" => {
                    wireless_signal(&server, true).await;
                    assert!(monitor.observe().await.unwrap().1.is_none());
                    assert_eq!(monitor.expected(), Some(true));
                }
                _ => {}
            }
            monitor.reach_deadline();
            let (_, change) = monitor.observe().await.unwrap();
            assert_eq!(monitor.expected(), None, "{case}");
            if case == "signalled" {
                // The coordinator rejects the unchanged readback, not the monitor.
                assert!(change.is_none());
            } else {
                assert_eq!(change, Some(Suspension::ObservationLost), "{case}");
                // Late readback and notification cannot clear or renew it.
                fixture.radio_off.store(false, Ordering::SeqCst);
                wireless_signal(&server, true).await;
                let (after, change) = monitor.observe().await.unwrap();
                assert!(after.wireless_enabled);
                assert_eq!(change, Some(Suspension::ObservationLost), "{case}");
                assert!(!monitor.prepare(&after, false).await.unwrap());
            }
            assert_eq!(fixture.mutations.load(Ordering::SeqCst), 1);
            server.release_name(NAME).await.unwrap();
        }
    });
}

#[derive(Clone, Copy)]
enum Step {
    Wait,
    Duplicate,
    Complete,
    Deadline,
}

/// Runs the coordinator against the real monitor and private bus, with the
/// native adapter's prepare, write and finish sequence.
struct Bus {
    monitor: crate::network_monitor::Monitor,
    client: zbus::Connection,
    server: zbus::Connection,
    fixture: Arc<Fixture>,
    uid: u32,
    ms: u64,
    steps: std::collections::VecDeque<Step>,
    pauses: Arc<AtomicU32>,
}

impl crate::network_controller::Backend for Bus {
    type ShutdownGuard = ();
    fn clock(&mut self) -> Result<crate::network_policy::Clock> {
        Ok(crate::network_policy::Clock {
            boot_id: "11111111-2222-3333-4444-555555555555".into(),
            ms: self.ms,
        })
    }
    fn snapshot(&mut self) -> Result<crate::network_controller::Snapshot> {
        let (radio, change) = futures_lite::future::block_on(self.monitor.observe())?;
        Ok(crate::network_controller::Snapshot {
            clock: self.clock()?,
            radio,
            activity: crate::network_policy::Activity {
                ssh_sessions: Some(false),
                checkpoints: None,
                install_lock: Some(false),
                operations: Some(false),
            },
            change,
            expected: self.monitor.expected(),
        })
    }
    fn shutdown_guard(&mut self) -> Result<Option<()>> {
        Ok(Some(()))
    }
    fn set_wireless(
        &mut self,
        expected: &Observation,
        enabled: bool,
    ) -> Result<crate::network_controller::WriteResult> {
        if !futures_lite::future::block_on(self.monitor.prepare(expected, enabled))
            .is_ok_and(|ready| ready)
        {
            return Ok(crate::network_controller::WriteResult::NotSubmitted);
        }
        let result = futures_lite::future::block_on(crate::network_radio::write(
            &self.client,
            self.uid,
            expected,
            enabled,
        ));
        self.monitor.finish_write(&result);
        result
    }
    fn pause(&mut self, duration: Duration) {
        self.ms += duration.as_millis() as u64;
        self.pauses.fetch_add(1, Ordering::SeqCst);
        match self.steps.pop_front().unwrap_or(Step::Wait) {
            Step::Wait => {}
            Step::Duplicate => futures_lite::future::block_on(wireless_signal(&self.server, false)),
            Step::Complete => {
                self.fixture.radio_off.store(false, Ordering::SeqCst);
                futures_lite::future::block_on(wireless_signal(&self.server, true));
            }
            Step::Deadline => self.monitor.reach_deadline(),
        }
    }
}

#[test]
fn coordinator_waits_for_a_delayed_readback_from_the_real_monitor() {
    use crate::network_controller::{Availability, Controller, Suspension};
    use crate::network_monitor::Monitor;
    use crate::network_policy::{Caller, HoldKind, HoldToken, Policy};
    for (steps, completes) in [
        (vec![Step::Wait, Step::Complete], true),
        (vec![Step::Duplicate, Step::Duplicate, Step::Complete], true),
        (vec![Step::Duplicate, Step::Deadline], false),
    ] {
        let bus = PrivateBus::new();
        let fixture = Arc::new(Fixture::default());
        fixture.controls.store(true, Ordering::SeqCst);
        fixture.radio_off.store(true, Ordering::SeqCst);
        fixture.delay_write.store(true, Ordering::SeqCst);
        let uid = unsafe { libc::geteuid() };
        let (server, monitor, client) = futures_lite::future::block_on(async {
            let server = server(&bus, &fixture).await;
            let monitor = Monitor::connect(bus.connect().await, uid).await.unwrap();
            (server, monitor, bus.connect().await)
        });
        let pauses = Arc::new(AtomicU32::new(0));
        let backend = Bus {
            monitor,
            client,
            server: server.clone(),
            fixture: fixture.clone(),
            uid,
            ms: 0,
            steps: steps.iter().copied().collect(),
            pauses: pauses.clone(),
        };
        let temp = tempfile::tempdir().unwrap();
        let mut controller = Controller::open(&temp.path().join("network"), backend).unwrap();
        let generation = controller.status().unwrap().policy.generation;
        let policy = Policy {
            partial_offline: true,
            stay_connected: false,
        };
        controller.set_policy(generation, policy).unwrap();
        let token = HoldToken::parse("a".repeat(64)).unwrap();
        let caller = Caller {
            uid: 1000,
            pid: 73,
            process_start_ticks: 17,
        };
        // The setup hold restores Wi-Fi; NM replies before exporting it.
        let admitted = controller.admit(&token, caller, HoldKind::Setup);
        assert_eq!(pauses.load(Ordering::SeqCst) as usize, steps.len());
        if completes {
            let admitted = admitted.unwrap();
            assert_eq!(admitted.availability, Availability::WirelessReady);
            assert!(admitted.status.pending.is_none());
            assert!(admitted.status.suspended.is_none());
        } else {
            assert!(admitted.is_err());
            // A late completion is visible but does not complete the write.
            fixture.radio_off.store(false, Ordering::SeqCst);
            futures_lite::future::block_on(wireless_signal(&server, true));
            let status = controller.tick().unwrap();
            assert!(status.actual.unwrap().wireless_enabled);
            assert_eq!(status.suspended, Some(Suspension::ObservationLost));
            assert!(
                status
                    .pending
                    .is_some_and(|p| p.method_returned && p.target_enabled)
            );
            assert!(controller.admit(&token, caller, HoldKind::Setup).is_err());
            assert_eq!(pauses.load(Ordering::SeqCst) as usize, steps.len());
        }
        assert_eq!(fixture.mutations.load(Ordering::SeqCst), 1);
    }
}

#[test]
fn continuous_monitor_expected_wireless_transition_keeps_other_radio_controls_external() {
    use crate::network_controller::Suspension;
    use crate::network_monitor::Monitor;
    let bus = PrivateBus::new();
    futures_lite::future::block_on(async {
        let fixture = Arc::new(Fixture::default());
        fixture.controls.store(true, Ordering::SeqCst);
        let server = server(&bus, &fixture).await;
        let uid = unsafe { libc::geteuid() };
        for name in ["NetworkingEnabled", "WirelessHardwareEnabled"] {
            let mut monitor = Monitor::connect(bus.connect().await, uid).await.unwrap();
            let (before, _) = monitor.observe().await.unwrap();
            assert!(monitor.prepare(&before, false).await.unwrap());
            radio_signal(
                &server,
                HashMap::from([
                    ("WirelessEnabled".into(), OwnedValue::from(false)),
                    (name.into(), OwnedValue::from(false)),
                ]),
                vec![],
            )
            .await;
            assert_eq!(
                monitor.observe().await.unwrap().1,
                Some(Suspension::ExternalRadioChange),
                "{name}"
            );
        }
        assert_eq!(fixture.mutations.load(Ordering::SeqCst), 0);
    });
}

#[test]
fn continuous_monitor_reports_invalidated_evidence_and_manager_replacement() {
    use crate::network_controller::Suspension;
    use crate::network_monitor::Monitor;
    let bus = PrivateBus::new();
    futures_lite::future::block_on(async {
        let fixture = Arc::new(Fixture::default());
        fixture.controls.store(true, Ordering::SeqCst);
        let first = server(&bus, &fixture).await;
        let uid = unsafe { libc::geteuid() };
        assert!(
            Monitor::connect(bus.connect().await, uid.wrapping_add(1))
                .await
                .is_err()
        );
        let mut monitor = Monitor::connect(bus.connect().await, uid).await.unwrap();
        radio_signal(&first, HashMap::new(), vec!["WirelessEnabled".into()]).await;
        assert_eq!(
            monitor.observe().await.unwrap().1,
            Some(Suspension::ObservationLost)
        );
        let mut monitor = Monitor::connect(bus.connect().await, uid).await.unwrap();
        first.release_name(NAME).await.unwrap();
        let _second = server(&bus, &fixture).await;
        assert_eq!(
            monitor.observe().await.unwrap().1,
            Some(Suspension::ManagerChanged)
        );
        assert_eq!(fixture.mutations.load(Ordering::SeqCst), 0);
    });
}

#[test]
fn wireless_only_command_checks_owner_revision_hardware_and_permission() {
    use crate::network_controller::WriteResult;
    use crate::network_radio::write;
    let bus = PrivateBus::new();
    futures_lite::future::block_on(async {
        let fixture = Arc::new(Fixture::default());
        fixture.controls.store(true, Ordering::SeqCst);
        let _server = server(&bus, &fixture).await;
        let client = bus.connect().await;
        let uid = unsafe { libc::geteuid() };
        let before = connection_observation(&client, uid).await.unwrap();
        for field in ["owner", "revision", "pid"] {
            let mut stale = before.clone();
            match field {
                "owner" => stale.bus_owner = ":1.999999".into(),
                "revision" => stale.profile_revision = Sha256::digest(b"changed"),
                "pid" => stale.pid += 1,
                _ => unreachable!(),
            }
            assert_eq!(
                write(&client, uid, &stale, false).await.unwrap(),
                WriteResult::Rejected
            );
        }
        assert_eq!(
            write(&client, uid.wrapping_add(1), &before, false)
                .await
                .unwrap(),
            WriteResult::NotSubmitted
        );
        assert_eq!(fixture.mutations.load(Ordering::SeqCst), 0);
        assert_eq!(
            write(&client, uid, &before, false).await.unwrap(),
            WriteResult::Returned
        );
        let off = connection_observation(&client, uid).await.unwrap();
        assert!(!off.wireless_enabled);
        assert!(off.networking_enabled && off.ethernet_available);
        assert_eq!(off.profile_revision, before.profile_revision);
        assert_eq!(
            write(&client, uid, &before, true).await.unwrap(),
            WriteResult::Rejected
        );
        assert_eq!(
            write(&client, uid, &off, true).await.unwrap(),
            WriteResult::Returned
        );
        let on = connection_observation(&client, uid).await.unwrap();
        assert!(on.wireless_enabled);
        fixture.deny_write.store(true, Ordering::SeqCst);
        assert_eq!(
            write(&client, uid, &on, false).await.unwrap(),
            WriteResult::Rejected
        );
        assert!(
            connection_observation(&client, uid)
                .await
                .unwrap()
                .wireless_enabled
        );
        fixture.controls.store(false, Ordering::SeqCst);
        let blocked = connection_observation(&client, uid).await.unwrap();
        assert_eq!(
            write(&client, uid, &blocked, false).await.unwrap(),
            WriteResult::Rejected
        );
        assert_eq!(fixture.mutations.load(Ordering::SeqCst), 2);
    });
}

#[test]
fn timed_out_dbus_write_can_still_execute_and_is_not_a_rejection() {
    use crate::network_radio::write;
    let bus = PrivateBus::new();
    futures_lite::future::block_on(async {
        let fixture = Arc::new(Fixture::default());
        fixture.controls.store(true, Ordering::SeqCst);
        let _server = server(&bus, &fixture).await;
        let client = bus.connect().await;
        let uid = unsafe { libc::geteuid() };
        let before = connection_observation(&client, uid).await.unwrap();
        fixture.slow_write.store(true, Ordering::SeqCst);
        // Establish dispatch explicitly: a short deadline around the whole
        // preflight can expire before Set reaches a slower target's provider.
        // Dropping the losing future uses the same cancellation as bounded().
        let timed_out = bounded(
            Duration::from_secs(5),
            futures_lite::future::or(
                async { write(&client, uid, &before, false).await.map(|_| false) },
                async {
                    while !fixture.write_received.load(Ordering::SeqCst) {
                        async_io::Timer::after(Duration::from_millis(1)).await;
                    }
                    async_io::Timer::after(Duration::from_millis(30)).await;
                    Ok(true)
                },
            ),
        )
        .await
        .unwrap();
        assert!(timed_out);
        assert_eq!(fixture.mutations.load(Ordering::SeqCst), 0);
        assert!(!fixture.radio_off.load(Ordering::SeqCst));
        fixture.release_write.store(true, Ordering::SeqCst);
        let after = bounded(Duration::from_secs(3), connection_observation(&client, uid))
            .await
            .unwrap();
        assert!(!after.wireless_enabled);
        assert_eq!(fixture.mutations.load(Ordering::SeqCst), 1);
    });
}

struct Settings(Arc<Fixture>);
#[zbus::interface(name = "org.freedesktop.NetworkManager.Settings")]
impl Settings {
    #[zbus(property)]
    fn connections(&self) -> Vec<OwnedObjectPath> {
        let mut paths = vec![
            "/org/freedesktop/NetworkManager/Settings/1"
                .try_into()
                .unwrap(),
        ];
        if !self.0.omit_second_profile.load(Ordering::SeqCst) {
            paths.push(
                "/org/freedesktop/NetworkManager/Settings/2"
                    .try_into()
                    .unwrap(),
            );
        }
        paths
    }
}

/// Devices/1 is Ethernet; Devices/2 and Devices/3 are Wi-Fi.
struct Device(Arc<Fixture>, u32);
#[zbus::interface(name = "org.freedesktop.NetworkManager.Device")]
impl Device {
    #[zbus(property)]
    fn device_type(&self) -> u32 {
        if self.1 == 1 { 1 } else { 2 }
    }
    #[zbus(property)]
    fn managed(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn state(&self) -> u32 {
        if self.1 == 1 {
            100
        } else {
            self.0.wifi_state.load(Ordering::SeqCst)
        }
    }
    #[zbus(property)]
    fn autoconnect(&self) -> bool {
        !self.0.device_autoconnect_off.load(Ordering::SeqCst)
    }
    #[zbus(property)]
    fn available_connections(&self) -> Vec<OwnedObjectPath> {
        if self.1 == 1 {
            return Vec::new();
        }
        let available = self.0.available.lock().unwrap();
        available.iter().map(|&n| settings_path(n)).collect()
    }
}

struct Profile(Arc<Fixture>, usize);
#[zbus::interface(name = "org.freedesktop.NetworkManager.Settings.Connection")]
impl Profile {
    fn get_settings(&self) -> zbus::fdo::Result<HashMap<String, HashMap<String, OwnedValue>>> {
        let saved = self.0.saved.lock().unwrap();
        let Some(saved) = saved.get(self.1 - 1) else {
            return Err(zbus::fdo::Error::UnknownObject("gone".into()));
        };
        let text = |value: &str| -> OwnedValue { Value::from(value).try_into().unwrap() };
        let mut connection = HashMap::from([
            ("type".to_string(), text(saved.kind)),
            ("id".into(), text(saved.id)),
            (
                "uuid".into(),
                text(&format!("{}0000000-0000-4000-8000-000000000000", self.1)),
            ),
            ("autoconnect".into(), OwnedValue::from(saved.autoconnect)),
            (
                "autoconnect-priority".into(),
                OwnedValue::from(saved.priority),
            ),
            ("timestamp".into(), OwnedValue::from(saved.timestamp)),
        ]);
        if !saved.interface_name.is_empty() {
            connection.insert("interface-name".into(), text(saved.interface_name));
        }
        let mut map = HashMap::from([("connection".to_string(), connection)]);
        if saved.kind == "802-11-wireless" {
            let mut wireless = HashMap::from([(
                "ssid".to_string(),
                OwnedValue::try_from(Value::from(b"fixture".to_vec())).unwrap(),
            )]);
            if !saved.mode.is_empty() {
                wireless.insert("mode".into(), text(saved.mode));
            }
            map.insert("802-11-wireless".into(), wireless);
        } else if saved.kind == "wireguard" {
            let mut wg = HashMap::from([("mtu".to_string(), OwnedValue::from(1420u32))]);
            if !saved.endpoint.is_empty() {
                // Match NetworkManager 1.46.6's actual `aa{sv}` peer signature
                // including `persistent-keepalive`.
                let peer: HashMap<String, OwnedValue> = HashMap::from([
                    ("endpoint".to_string(), text(saved.endpoint)),
                    (
                        "persistent-keepalive".to_string(),
                        OwnedValue::from(saved.keepalive),
                    ),
                ]);
                wg.insert(
                    "peers".into(),
                    OwnedValue::try_from(Value::from(vec![peer])).unwrap(),
                );
            }
            map.insert("wireguard".into(), wg);
            map.insert(
                "ipv4".into(),
                HashMap::from([(
                    "never-default".to_string(),
                    OwnedValue::from(saved.never_default),
                )]),
            );
            map.insert(
                "ipv6".into(),
                HashMap::from([("method".to_string(), text(saved.ipv6_method))]),
            );
        }
        Ok(map)
    }
    #[zbus(property)]
    fn flags(&self) -> u32 {
        let saved = self.0.saved.lock().unwrap();
        saved.get(self.1 - 1).map_or(0, |saved| saved.flags)
    }
    #[zbus(property, name = "VersionId")]
    fn version_id(&self) -> u64 {
        let count = self.0.revision_reads.fetch_add(1, Ordering::SeqCst);
        7 + if self.0.profile_changes.load(Ordering::SeqCst) {
            u64::from(count)
        } else {
            0
        }
    }
}

#[test]
fn actual_private_bus_reports_radio_and_checkpoint_state_without_mutations() {
    let bus = PrivateBus::new();
    futures_lite::future::block_on(async {
        let fixture = Arc::new(Fixture::default());
        let server = server(&bus, &fixture).await;
        let client = bus.connect().await;
        let uid = unsafe { libc::geteuid() };
        let observed = bounded(DEADLINE, connection_observation(&client, uid))
            .await
            .unwrap();
        assert!(observed.networking_enabled && observed.wireless_enabled);
        assert!(!observed.wireless_hardware_enabled);
        assert_eq!(observed.checkpoint_count, 1);
        assert_eq!(observed.state, 70);
        assert!(observed.ethernet_available);
        assert_eq!(observed.profile_count, 2);
        assert_eq!(observed.bus_owner, server.unique_name().unwrap().as_str());
        fixture.omit_second_profile.store(true, Ordering::SeqCst);
        let fewer = connection_observation(&client, uid).await.unwrap();
        assert_eq!(fewer.profile_count, 1);
        assert_ne!(fewer.profile_revision, observed.profile_revision);
        fixture.omit_second_profile.store(false, Ordering::SeqCst);
        assert!(
            connection_observation(&client, uid.wrapping_add(1))
                .await
                .is_err()
        );
        fixture.profile_changes.store(true, Ordering::SeqCst);
        assert!(connection_observation(&client, uid).await.is_err());
        fixture.profile_changes.store(false, Ordering::SeqCst);
        fixture.unstable.store(true, Ordering::SeqCst);
        assert!(connection_observation(&client, uid).await.is_err());
        fixture.slow.store(true, Ordering::SeqCst);
        let started = std::time::Instant::now();
        assert!(
            bounded(
                Duration::from_millis(30),
                connection_observation(&client, uid)
            )
            .await
            .is_err()
        );
        assert!(started.elapsed() < Duration::from_secs(1));
        assert_eq!(fixture.mutations.load(Ordering::SeqCst), 0);
    });
}

#[test]
fn primary_wireless_observation_requires_association_and_available_radio() {
    let bus = PrivateBus::new();
    futures_lite::future::block_on(async {
        let fixture = Arc::new(Fixture::default());
        fixture.controls.store(true, Ordering::SeqCst);
        fixture.wireless_primary.store(true, Ordering::SeqCst);
        let _server = server(&bus, &fixture).await;
        let client = bus.connect().await;
        let uid = unsafe { libc::geteuid() };
        let ready = connection_observation(&client, uid).await.unwrap();
        assert!(ready.wireless_available);
        assert!(!ready.ethernet_available);
        for unavailable in [&fixture.radio_off, &fixture.disconnected] {
            unavailable.store(true, Ordering::SeqCst);
            assert!(
                !connection_observation(&client, uid)
                    .await
                    .unwrap()
                    .wireless_available
            );
            unavailable.store(false, Ordering::SeqCst);
        }
        fixture.controls.store(false, Ordering::SeqCst);
        assert!(
            !connection_observation(&client, uid)
                .await
                .unwrap()
                .wireless_available
        );
        assert_eq!(fixture.mutations.load(Ordering::SeqCst), 0);
    });
}

fn values() -> HashMap<String, OwnedValue> {
    let mut values = HashMap::from([
        ("NetworkingEnabled".into(), true.into()),
        ("WirelessEnabled".into(), false.into()),
        ("WirelessHardwareEnabled".into(), true.into()),
        ("Startup".into(), false.into()),
        ("State".into(), 30u32.into()),
        (
            "PrimaryConnectionType".into(),
            zbus::zvariant::Str::from("802-11-wireless").into(),
        ),
    ]);
    values.insert(
        "Checkpoints".into(),
        OwnedValue::try_from(zbus::zvariant::Value::from(Vec::<OwnedObjectPath>::new())).unwrap(),
    );
    values
}

#[test]
fn missing_malformed_or_unbounded_properties_cannot_imply_an_idle_radio() {
    assert!(!parse(values()).unwrap().wireless);
    for name in [
        "NetworkingEnabled",
        "WirelessEnabled",
        "WirelessHardwareEnabled",
        "Startup",
        "State",
        "PrimaryConnectionType",
        "Checkpoints",
    ] {
        let mut input = values();
        input.remove(name);
        assert!(parse(input).is_err());
        let mut input = values();
        input.insert(name.into(), 99u64.into());
        assert!(parse(input).is_err());
    }
    let mut input = values();
    input.insert("State".into(), 999u32.into());
    assert!(parse(input).is_err());
    for value in ["x".repeat(65), "ethernet\n".into(), "../device".into()] {
        let mut input = values();
        input.insert(
            "PrimaryConnectionType".into(),
            zbus::zvariant::Str::from(value.as_str()).into(),
        );
        assert!(parse(input).is_err());
    }
    for paths in [
        vec!["/foreign"],
        vec!["/org/freedesktop/NetworkManager/Checkpoint/1"; 2],
        vec!["/org/freedesktop/NetworkManager/Checkpoint/1"; 33],
    ] {
        let paths: Vec<OwnedObjectPath> =
            paths.into_iter().map(|p| p.try_into().unwrap()).collect();
        let mut input = values();
        input.insert(
            "Checkpoints".into(),
            OwnedValue::try_from(zbus::zvariant::Value::from(paths)).unwrap(),
        );
        assert!(parse(input).is_err());
    }
}

#[test]
fn profile_inventory_is_bounded_unique_and_limited_to_connection_objects() {
    assert!(profile_paths(true.into()).is_err());
    for paths in [
        vec!["/org/freedesktop/NetworkManager/Settings/1".to_string(); 2],
        vec!["/org/freedesktop/NetworkManager/Settings".into()],
        vec!["/org/freedesktop/NetworkManager/Devices/1".into()],
        (1..=65)
            .map(|n| format!("/org/freedesktop/NetworkManager/Settings/{n}"))
            .collect(),
    ] {
        let paths: Vec<OwnedObjectPath> = paths
            .into_iter()
            .map(|path| path.try_into().unwrap())
            .collect();
        let value = OwnedValue::try_from(zbus::zvariant::Value::from(paths)).unwrap();
        assert!(profile_paths(value).is_err());
    }
    let paths: Vec<OwnedObjectPath> = [
        "/org/freedesktop/NetworkManager/Settings/2",
        "/org/freedesktop/NetworkManager/Settings/1",
    ]
    .into_iter()
    .map(|path| path.try_into().unwrap())
    .collect();
    let value = OwnedValue::try_from(zbus::zvariant::Value::from(paths)).unwrap();
    assert_eq!(
        profile_paths(value).unwrap()[0].as_str(),
        "/org/freedesktop/NetworkManager/Settings/1"
    );
}

fn wifi_fixture() -> Arc<Fixture> {
    let fixture = Arc::new(Fixture::default());
    fixture.controls.store(true, Ordering::SeqCst);
    fixture
        .wifi_state
        .store(network_reconnect::DISCONNECTED, Ordering::SeqCst);
    *fixture.available.lock().unwrap() = vec![1, 2];
    *fixture.saved.lock().unwrap() = vec![Saved::new(0, 300), Saved::new(5, 100)];
    fixture
}

fn ranked(wifi: &Wifi) -> Vec<&str> {
    wifi.candidates
        .iter()
        .map(|c| c.path.rsplit('/').next().unwrap())
        .collect()
}

#[test]
fn wifi_read_lists_saved_automatic_profiles_in_range_best_first_and_changes_nothing() {
    let bus = PrivateBus::new();
    futures_lite::future::block_on(async {
        let fixture = wifi_fixture();
        let _server = server(&bus, &fixture).await;
        let client = bus.connect().await;
        let uid = unsafe { libc::geteuid() };
        let wifi = connection_wifi(&client, uid).await.unwrap().unwrap();
        assert_eq!(wifi.device, "/org/freedesktop/NetworkManager/Devices/2");
        assert_eq!(wifi.state, network_reconnect::DISCONNECTED);
        assert!(wifi.autoconnect);
        assert_eq!(ranked(&wifi), ["2", "1"]);
        assert_eq!(
            wifi.candidates[0].uuid,
            "20000000-0000-4000-8000-000000000000"
        );
        assert_eq!(wifi.candidates[0].priority, 5);
        // Automatic connection off, a hotspot, an unsaved profile and another
        // type are not candidates. An explicit infrastructure mode is.
        for change in 0..5 {
            let mut saved = vec![Saved::new(0, 300), Saved::new(5, 100)];
            match change {
                0 => saved[1].autoconnect = false,
                1 => saved[1].mode = "ap",
                2 => saved[1].flags = 4,
                3 => saved[1].kind = "802-3-ethernet",
                _ => saved[1].mode = "infrastructure",
            }
            *fixture.saved.lock().unwrap() = saved;
            let wifi = connection_wifi(&client, uid).await.unwrap().unwrap();
            let expected: &[&str] = if change == 4 { &["2", "1"] } else { &["1"] };
            assert_eq!(ranked(&wifi), expected, "{change}");
        }
        // A profile that can't be read is skipped.
        *fixture.saved.lock().unwrap() = vec![Saved::new(0, 300)];
        let wifi = connection_wifi(&client, uid).await.unwrap().unwrap();
        assert_eq!(ranked(&wifi), ["1"]);
        fixture
            .wifi_state
            .store(network_reconnect::ACTIVATED, Ordering::SeqCst);
        let wifi = connection_wifi(&client, uid).await.unwrap().unwrap();
        assert!(wifi.candidates.is_empty());
        fixture.second_wifi.store(true, Ordering::SeqCst);
        assert_eq!(connection_wifi(&client, uid).await.unwrap(), None);
        assert!(connection_wifi(&client, uid.wrapping_add(1)).await.is_err());
        assert_eq!(fixture.mutations.load(Ordering::SeqCst), 0);
        assert!(fixture.activations.lock().unwrap().is_empty());
    });
}

#[test]
fn activation_rechecks_radio_device_and_profile_then_asks_only_for_that_profile() {
    use crate::network_controller::WriteResult;
    use crate::network_radio::activation;
    let bus = PrivateBus::new();
    futures_lite::future::block_on(async {
        let fixture = wifi_fixture();
        let _server = server(&bus, &fixture).await;
        let client = bus.connect().await;
        let uid = unsafe { libc::geteuid() };
        let radio = connection_observation(&client, uid).await.unwrap();
        let wifi = connection_wifi(&client, uid).await.unwrap().unwrap();
        let profile = "/org/freedesktop/NetworkManager/Settings/2";
        let mut stale = radio.clone();
        stale.pid += 1;
        assert_eq!(
            activation(&client, uid, &stale, &wifi, profile)
                .await
                .unwrap(),
            WriteResult::NotSubmitted
        );
        assert_eq!(
            activation(&client, uid.wrapping_add(1), &radio, &wifi, profile)
                .await
                .unwrap(),
            WriteResult::NotSubmitted
        );
        for change in ["activating", "manual", "gone"] {
            match change {
                "activating" => fixture.wifi_state.store(40, Ordering::SeqCst),
                "manual" => fixture.device_autoconnect_off.store(true, Ordering::SeqCst),
                _ => *fixture.available.lock().unwrap() = vec![1],
            }
            assert_eq!(
                activation(&client, uid, &radio, &wifi, profile)
                    .await
                    .unwrap(),
                WriteResult::NotSubmitted,
                "{change}"
            );
            fixture
                .wifi_state
                .store(network_reconnect::DISCONNECTED, Ordering::SeqCst);
            fixture
                .device_autoconnect_off
                .store(false, Ordering::SeqCst);
            *fixture.available.lock().unwrap() = vec![1, 2];
        }
        assert!(fixture.activations.lock().unwrap().is_empty());
        assert_eq!(
            activation(&client, uid, &radio, &wifi, profile)
                .await
                .unwrap(),
            WriteResult::Returned
        );
        assert_eq!(
            *fixture.activations.lock().unwrap(),
            [(
                profile.to_string(),
                "/org/freedesktop/NetworkManager/Devices/2".to_string(),
                "/".to_string()
            )]
        );
        fixture.deny_activation.store(true, Ordering::SeqCst);
        assert_eq!(
            activation(&client, uid, &radio, &wifi, profile)
                .await
                .unwrap(),
            WriteResult::Rejected
        );
        fixture.deny_activation.store(false, Ordering::SeqCst);
        fixture.radio_off.store(true, Ordering::SeqCst);
        let off = connection_observation(&client, uid).await.unwrap();
        assert_eq!(
            activation(&client, uid, &off, &wifi, profile)
                .await
                .unwrap(),
            WriteResult::NotSubmitted
        );
        assert_eq!(fixture.activations.lock().unwrap().len(), 1);
        assert_eq!(fixture.mutations.load(Ordering::SeqCst), 0);
    });
}

struct ActiveConn(Arc<Fixture>);
#[zbus::interface(name = "org.freedesktop.NetworkManager.Connection.Active")]
impl ActiveConn {
    #[zbus(property)]
    fn connection(&self) -> OwnedObjectPath {
        settings_path(2)
    }
    #[zbus(property)]
    fn state(&self) -> u32 {
        if self.0.wg_activating.load(Ordering::SeqCst) {
            1
        } else {
            2
        }
    }
}

#[test]
fn wireguard_profile_alongside_wifi_keeps_wireless_available_and_skips_reconnect_candidates() {
    let bus = PrivateBus::new();
    futures_lite::future::block_on(async {
        let fixture = wifi_fixture();
        // Profile 1: primary Wi-Fi; Profile 2: autoconnect WireGuard tunnel (#890).
        let mut wg = Saved::new(0, 500);
        wg.kind = "wireguard";
        *fixture.saved.lock().unwrap() = vec![Saved::new(0, 300), wg];
        fixture.disconnected.store(false, Ordering::SeqCst);
        fixture.wireless_primary.store(true, Ordering::SeqCst);
        fixture.controls.store(true, Ordering::SeqCst);
        let _server = server(&bus, &fixture).await;
        let client = bus.connect().await;
        let uid = unsafe { libc::geteuid() };

        // With ipv4.never-default=true on the WireGuard profile, Wi-Fi stays
        // NetworkManager's primary connection and wireless_available remains true.
        let observed = connection_observation(&client, uid).await.unwrap();
        assert!(observed.wireless_available);
        assert!(!observed.ethernet_available);
        assert_eq!(observed.profile_count, 2);

        // When Wi-Fi disconnects, reconnect candidate discovery skips the
        // wireguard profile and considers only the 802-11-wireless profile.
        fixture.disconnected.store(true, Ordering::SeqCst);
        let wifi = connection_wifi(&client, uid).await.unwrap().unwrap();
        let ids: Vec<_> = wifi
            .candidates
            .iter()
            .map(|c| c.path.rsplit('/').next().unwrap())
            .collect();
        assert_eq!(ids, ["1"]);
    });
}

#[test]
fn wireguard_observation_and_refresh_re_resolve_endpoint_and_preserve_wifi_primary() {
    use crate::network_radio::{refresh_wireguard_with, resolve_endpoint_bounded};
    use crate::network_wireguard::{
        ProfileIdentity, RecoveryAction, RecoveryReason, WireGuardPeer, WireGuardProbe,
        WireGuardRefresh,
    };
    use std::net::SocketAddr;

    // IP literal resolves immediately without DNS; invalid endpoint fails cleanly.
    let v4: SocketAddr = "203.0.113.55:51820".parse().unwrap();
    let v6: SocketAddr = "[2001:db8::5]:51820".parse().unwrap();
    assert_eq!(
        resolve_endpoint_bounded("203.0.113.55:51820", Duration::from_secs(1)),
        Some(vec![v4])
    );
    assert_eq!(
        resolve_endpoint_bounded("[2001:db8::5]:51820", Duration::from_secs(1)),
        Some(vec![v6])
    );
    assert_eq!(
        resolve_endpoint_bounded("not-a-valid-endpoint", Duration::from_millis(200)),
        None
    );

    let bus = PrivateBus::new();
    futures_lite::future::block_on(async {
        let fixture = wifi_fixture();
        fixture.disconnected.store(false, Ordering::SeqCst);
        fixture.wireless_primary.store(true, Ordering::SeqCst);
        fixture.controls.store(true, Ordering::SeqCst);
        fixture.wg_active.store(true, Ordering::SeqCst);
        let _server = server(&bus, &fixture).await;
        let client = bus.connect().await;
        let uid = unsafe { libc::geteuid() };

        // Negative eligibility checks: never-default=false, keepalive=0, UNSAVED
        // flag (0x01), ipv6 enabled, missing interface-name, or missing peers.
        for (label, bad_profile) in [
            (
                "default-route",
                Saved::wireguard("spacewars-wg", false, "wg.example.invalid:51820"),
            ),
            ("keepalive-zero", {
                let mut p = Saved::wireguard("spacewars-wg", true, "wg.example.invalid:51820");
                p.keepalive = 0;
                p
            }),
            ("unsaved-flag-0x1", {
                let mut p = Saved::wireguard("spacewars-wg", true, "wg.example.invalid:51820");
                p.flags = 0x1;
                p
            }),
            ("ipv6-enabled", {
                let mut p = Saved::wireguard("spacewars-wg", true, "wg.example.invalid:51820");
                p.ipv6_method = "auto";
                p
            }),
            ("missing-ifname", {
                let mut p = Saved::wireguard("spacewars-wg", true, "wg.example.invalid:51820");
                p.interface_name = "";
                p
            }),
            ("missing-peers", Saved::wireguard("spacewars-wg", true, "")),
        ] {
            *fixture.saved.lock().unwrap() = vec![Saved::new(0, 300), bad_profile];
            assert_eq!(
                connection_wireguard(&client, uid, |_| Ok(Some(vec![])))
                    .await
                    .unwrap(),
                WireGuardProbe::Absent,
                "ineligible profile ({label}) must be ignored"
            );
        }

        // Canonical spacewars-wg profile with aa{sv} peers and keepalive=25.
        *fixture.saved.lock().unwrap() = vec![
            Saved::new(0, 300),
            Saved::wireguard("spacewars-wg", true, "wg.example.invalid:51820"),
        ];
        let old_ip: SocketAddr = "198.51.100.10:51820".parse().unwrap();
        let new_ip: SocketAddr = "203.0.113.42:51820".parse().unwrap();
        let WireGuardProbe::Present(observed_wg) = connection_wireguard(&client, uid, |ifname| {
            assert_eq!(ifname, "wg-sw");
            Ok(Some(vec![WireGuardPeer {
                last_handshake_sec: 1_798_680_000,
                current_endpoint: Some(old_ip),
            }]))
        })
        .await
        .unwrap() else {
            panic!("expected eligible saved spacewars-wg profile");
        };
        assert_eq!(
            observed_wg.profile,
            ProfileIdentity {
                path: "/org/freedesktop/NetworkManager/Settings/2".into(),
                uuid: "20000000-0000-4000-8000-000000000000".into(),
            }
        );
        assert_eq!(
            observed_wg.active_connection.as_deref(),
            Some("/org/freedesktop/NetworkManager/ActiveConnection/1")
        );
        assert_eq!(observed_wg.configured_endpoint, "wg.example.invalid:51820");
        assert_eq!(observed_wg.peers[0].last_handshake_sec, 1_798_680_000);

        let radio = connection_observation(&client, uid).await.unwrap();
        assert!(radio.wireless_available);

        let action = RecoveryAction {
            profile: observed_wg.profile.clone(),
            active_connection: observed_wg.active_connection.clone(),
            configured_endpoint: observed_wg.configured_endpoint.clone(),
            current_endpoint: Some(old_ip),
            reason: RecoveryReason::HandshakeStale,
        };
        // DDNS rotated from old_ip -> new_ip.
        let outcome = refresh_wireguard_with(&client, uid, &radio, &action, &[new_ip])
            .await
            .unwrap();
        assert_eq!(
            outcome,
            WireGuardRefresh::Refreshed {
                resolved: Some(new_ip),
                endpoint_changed: true,
            }
        );
        assert_eq!(
            *fixture.deactivations.lock().unwrap(),
            vec!["/org/freedesktop/NetworkManager/ActiveConnection/1".to_string()]
        );
        assert_eq!(
            *fixture.activations.lock().unwrap(),
            vec![(
                "/org/freedesktop/NetworkManager/Settings/2".to_string(),
                "/".to_string(),
                "/".to_string(),
            )]
        );
        // Primary Wi-Fi remains untouched and zero radio mutations occurred.
        let after = connection_observation(&client, uid).await.unwrap();
        assert!(after.wireless_available);
        assert_eq!(fixture.mutations.load(Ordering::SeqCst), 0);

        // Mismatched profile UUID is refused before contacting NM.
        let mut wrong_uuid = action.clone();
        wrong_uuid.profile.uuid = "99999999-0000-4000-8000-000000000000".into();
        assert_eq!(
            refresh_wireguard_with(&client, uid, &after, &wrong_uuid, &[new_ip])
                .await
                .unwrap(),
            WireGuardRefresh::NotSubmitted
        );

        // If deactivation succeeds and activation is denied, report DeactivatedThenFailed.
        fixture.deny_activation.store(true, Ordering::SeqCst);
        let partial = refresh_wireguard_with(&client, uid, &after, &action, &[old_ip])
            .await
            .unwrap();
        assert_eq!(partial, WireGuardRefresh::DeactivatedThenFailed);
    });
}
