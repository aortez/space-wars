//! Where the Clock learns whether it may show the host's time (#257) and
//! which persisted IANA time zone is active (#1280).
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use scenario_clock::ClockOfflineNetwork;
use spacewars_control::device_time::{
    DeviceClockSnapshot, DeviceNetworkState, DeviceTimezone, STATUS_SOCKET, clock_snapshot,
};

/// How often the device service is asked.
const POLL: Duration = Duration::from_secs(1);
/// How long each complete question may wait.
const CALL: Duration = Duration::from_secs(2);
/// The longest the first answer may hold up the Clock's first frame.
const FIRST_CALL: Duration = Duration::from_millis(250);
/// A verdict outlives the service's silence this long, so a busy moment
/// doesn't blank the face. After it, the time is unknown. The service takes
/// longer than this to restart, so a restart shows `--:--` until it answers.
const HOLD: Duration = Duration::from_secs(5);

static SHARED: OnceLock<Arc<DeviceTime>> = OnceLock::new();

/// Decides whether the Clock may show the host's time.
#[derive(Clone)]
pub(crate) enum TimeSource {
    /// The OS keeps a desktop's time, and the person at it sets it.
    Host,
    /// A kiosk shows a time only while its device service vouches for it.
    Device(Arc<DeviceTime>),
    /// Never trusted: the development preview of `--:--`.
    Unknown,
    /// A deterministic caller-controlled time (tests and offline stage filming):
    /// `None` while nobody vouches for it.
    Scripted(Arc<Mutex<Option<scenario_clock::ClockReading>>>),
}

impl TimeSource {
    /// `SPACEWARS_CLOCK_TIME=unknown` previews `--:--`, `host` trusts the
    /// host's clock even on a kiosk, and `device` queries the device service
    /// even on desktop. Otherwise a kiosk build asks its device service and a
    /// desktop trusts its own clock.
    pub(crate) fn from_override(value: Option<&str>) -> Self {
        match value {
            Some("unknown") => Self::Unknown,
            Some("host") => Self::Host,
            Some("device") => Self::Device(DeviceTime::shared()),
            // Tests never ask the real service, so none depends on the
            // machine it runs on.
            _ if cfg!(all(feature = "pi-kiosk", not(test))) => Self::Device(DeviceTime::shared()),
            _ => Self::Host,
        }
    }

    pub(crate) fn usable(&self) -> bool {
        self.reading_context().0
    }

    /// Reads usability, active IANA time zone, and read-only link state
    /// atomically from one device status observation so a frame cannot combine
    /// two different snapshots.
    pub(crate) fn reading_context(&self) -> (bool, Option<String>, ClockOfflineNetwork) {
        match self {
            Self::Host => (true, None, ClockOfflineNetwork::Unknown),
            Self::Device(device) => device.snapshot(),
            Self::Unknown => (false, None, ClockOfflineNetwork::Unknown),
            Self::Scripted(reading) => (
                reading.lock().unwrap().is_some(),
                None,
                ClockOfflineNetwork::Unknown,
            ),
        }
    }
}

#[derive(Default)]
struct DeviceClockState {
    /// The latest usability verdict, optional primary link state, and when it arrived.
    latest: Option<(bool, Option<DeviceNetworkState>, Instant)>,
    /// The latest persisted IANA time zone and generation reported by or saved
    /// to the device service.
    timezone: Option<DeviceTimezone>,
}

/// The device service's latest word on the time, time zone, and link state,
/// kept fresh by a thread of its own so that no frame ever waits on the service.
pub(crate) struct DeviceTime {
    state: Mutex<DeviceClockState>,
    /// Bumped by local saves so an in-flight status poll cannot overwrite a
    /// newer confirmed time zone with stale data.
    timezone_write_seq: AtomicU64,
    hold: Duration,
}

impl DeviceTime {
    /// The socket path used to query the device service, allowing tests or
    /// development runs to override it via `SPACEWARS_DEVICE_STATUS_SOCKET`.
    pub(crate) fn status_socket_path() -> PathBuf {
        std::env::var_os("SPACEWARS_DEVICE_STATUS_SOCKET")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(STATUS_SOCKET))
    }

    /// The one watcher every Clock on this kiosk shares. It starts with the
    /// first Clock and keeps watching through pauses and other scenarios.
    pub(crate) fn shared() -> Arc<Self> {
        SHARED
            .get_or_init(|| Self::watch(Self::status_socket_path(), POLL, HOLD))
            .clone()
    }

    /// Immediately notifies an already-running shared watcher that a new time
    /// zone was durably saved, so the live Clock updates without waiting for
    /// the next status poll.
    pub(crate) fn notify_saved_timezone(saved: &DeviceTimezone) {
        if let Some(device) = SHARED.get() {
            device.set_timezone_now(saved.clone());
        }
    }

    /// Asks the service at `path` on a thread of its own, at once and then
    /// every `poll`, and waits at most `FIRST_CALL` for the first answer
    /// before returning. A kiosk whose service answers promptly opens on its
    /// time rather than on `--:--`, and a stuck service can't hold the Clock
    /// up for longer than that. Until an answer comes, and once `hold` has
    /// passed without one, the time is unknown: a kiosk never falls back to
    /// trusting the host's clock.
    pub(crate) fn watch(path: PathBuf, poll: Duration, hold: Duration) -> Arc<Self> {
        let device = Arc::new(Self {
            state: Mutex::new(DeviceClockState::default()),
<<<<<<< HEAD
            timezone_write_seq: AtomicU64::new(0),
=======
>>>>>>> b2032f0a (Clock: show helpful offline setup marquee while time is unknown)
            hold,
        });
        let (answered, first_answer) = mpsc::channel();
        let watcher = Arc::downgrade(&device);
        let spawned = thread::Builder::new()
            .name("clock-device-time".into())
            .spawn(move || {
                let mut answered = Some(answered);
                let mut said = None;
                loop {
                    let seq = watcher
                        .upgrade()
                        .map(|device| device.timezone_write_seq.load(Ordering::Acquire));
                    let Some(seq) = seq else {
                        return;
                    };
                    let answer = clock_snapshot(&path, CALL);
                    let Some(device) = watcher.upgrade() else {
                        return;
                    };
                    said = device.hear(answer, seq, said);
                    drop(device);
                    if let Some(answered) = answered.take() {
                        let _ = answered.send(());
                    }
                    thread::sleep(poll);
                }
            });
        match spawned {
            Ok(_) => {
                let _ = first_answer.recv_timeout(FIRST_CALL);
            }
            Err(error) => {
                tracing::error!(%error, "cannot watch the device service; the time will be unknown");
            }
        }
        device
    }

    /// Keeps the service's latest verdict, time zone, and link state, and logs
    /// usability transitions.
    fn hear(
        &self,
        answer: io::Result<DeviceClockSnapshot>,
        poll_seq: u64,
        said: Option<bool>,
    ) -> Option<bool> {
        let usable = {
            let mut state = self.state.lock().unwrap();
            if let Ok(snapshot) = &answer {
                state.latest = Some((snapshot.usable, snapshot.network, Instant::now()));
                if self.timezone_write_seq.load(Ordering::Acquire) == poll_seq {
                    state.timezone = snapshot.timezone.clone();
                } else if let Some(observed) = &snapshot.timezone
                    && state
                        .timezone
                        .as_ref()
                        .is_none_or(|current| observed.generation > current.generation)
                {
                    state.timezone = Some(observed.clone());
                }
            }
            state
                .latest
                .is_some_and(|(usable, _, at)| usable && at.elapsed() <= self.hold)
        };
        if said != Some(usable) {
            match answer {
                Err(error) => tracing::warn!(
                    %error,
                    usable,
                    "the device service did not say whether the time is usable"
                ),
                Ok(_) => {
                    tracing::info!(usable, "the device service says whether the time is usable")
                }
            }
        }
        Some(usable)
    }

    pub(crate) fn snapshot(&self) -> (bool, Option<String>, ClockOfflineNetwork) {
        let state = self.state.lock().unwrap();
        let zone = state.timezone.as_ref().map(|tz| tz.zone.clone());
        match state.latest {
            Some((usable, network, at)) if at.elapsed() <= self.hold => (
                usable,
                zone,
                match network {
                    Some(DeviceNetworkState::Offline) => ClockOfflineNetwork::NoNetwork,
                    Some(DeviceNetworkState::WifiConnected) => ClockOfflineNetwork::WifiConnected,
                    Some(DeviceNetworkState::EthernetConnected) => {
                        ClockOfflineNetwork::EthernetConnected
                    }
                    None => ClockOfflineNetwork::Unknown,
                },
            ),
            _ => (false, zone, ClockOfflineNetwork::Unknown),
        }
    }

    pub(crate) fn usable(&self) -> bool {
        self.snapshot().0
    }

    #[cfg(test)]
    pub(crate) fn timezone(&self) -> Option<String> {
        self.snapshot().1
    }

    pub(crate) fn set_timezone_now(&self, saved: DeviceTimezone) {
        self.timezone_write_seq.fetch_add(1, Ordering::AcqRel);
        let mut state = self.state.lock().unwrap();
        if state
            .timezone
            .as_ref()
            .is_none_or(|current| saved.generation >= current.generation)
        {
            state.timezone = Some(saved);
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;
    use std::sync::atomic::{AtomicU8, Ordering};

    const NO_ANSWER: u8 = 0;
    const USABLE: u8 = 1;
    const UNKNOWN: u8 = 2;

    /// A stand-in device service whose verdict a test can change, or silence.
    fn service(verdict: Arc<AtomicU8>) -> (tempfile::TempDir, PathBuf) {
        service_with_zone(verdict, Arc::new(Mutex::new(None)))
    }

    fn service_with_zone(
        verdict: Arc<AtomicU8>,
        zone: Arc<Mutex<Option<(u64, String)>>>,
    ) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("status.sock");
        let listener = UnixListener::bind(&path).unwrap();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let stream = stream.unwrap();
                let mut request = String::new();
                BufReader::new(&stream).read_line(&mut request).unwrap();
                let tz_json = zone
                    .lock()
                    .unwrap()
                    .as_ref()
                    .map(|(generation, z)| {
                        format!(",\"timezone\":{{\"generation\":{generation},\"zone\":\"{z}\"}}")
                    })
                    .unwrap_or_default();
                let answer = match verdict.load(Ordering::SeqCst) {
                    USABLE => format!("{{\"schema\":1,\"time\":{{\"usable\":true}}{tz_json}}}\n"),
                    UNKNOWN => {
                        format!("{{\"schema\":1,\"time\":{{\"usable\":false}}{tz_json}}}\n")
                    }
                    _ => continue,
                };
                let _ = (&stream).write_all(answer.as_bytes());
            }
        });
        (dir, path)
    }

    fn eventually(device: &DeviceTime, usable: bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while device.usable() != usable {
            assert!(Instant::now() < deadline, "never became usable={usable}");
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn the_time_is_usable_only_while_the_service_says_so() {
        let verdict = Arc::new(AtomicU8::new(UNKNOWN));
        let (_dir, path) = service(verdict.clone());
        let device = DeviceTime::watch(path, Duration::from_millis(10), Duration::from_secs(60));
        thread::sleep(Duration::from_millis(50));
        assert!(!device.usable());
        verdict.store(USABLE, Ordering::SeqCst);
        eventually(&device, true);
        verdict.store(UNKNOWN, Ordering::SeqCst);
        eventually(&device, false);
    }

    #[test]
    fn the_first_answer_is_in_before_the_first_frame() {
        let (_dir, path) = service(Arc::new(AtomicU8::new(USABLE)));
        // Polls an hour apart, so only the first question has been asked.
        let device = DeviceTime::watch(path, Duration::from_secs(3600), Duration::from_secs(60));
        assert!(device.usable());

        // A service that takes the question and never answers holds the first
        // frame up only briefly.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("status.sock");
        let _listener = UnixListener::bind(&path).unwrap();
        let asked = Instant::now();
        let device = DeviceTime::watch(path, Duration::from_secs(3600), Duration::from_secs(60));
        assert!(asked.elapsed() < BRIEFLY, "{:?}", asked.elapsed());
        assert!(!device.usable());
    }

    /// Well under the stuck service's 5 seconds, with room for a busy machine.
    const BRIEFLY: Duration = Duration::from_millis(FIRST_CALL.as_millis() as u64 + 750);

    #[test]
    fn a_service_that_never_finishes_its_answer_holds_the_first_frame_up_only_briefly() {
        // It sends a byte every 50 milliseconds for 5 seconds, so no single
        // read ever waits long enough to time out.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("status.sock");
        let listener = UnixListener::bind(&path).unwrap();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                thread::spawn(move || {
                    for _ in 0..100 {
                        if stream.write_all(b" ").is_err() {
                            return;
                        }
                        thread::sleep(Duration::from_millis(50));
                    }
                });
            }
        });
        let asked = Instant::now();
        let device = DeviceTime::watch(path, Duration::from_secs(3600), Duration::from_secs(60));
        assert!(asked.elapsed() < BRIEFLY, "{:?}", asked.elapsed());
        assert!(!device.usable());
    }

    #[test]
    fn a_silent_or_missing_service_leaves_the_time_unknown() {
        let dir = tempfile::tempdir().unwrap();
        let missing = DeviceTime::watch(
            dir.path().join("status.sock"),
            Duration::from_millis(10),
            Duration::from_secs(60),
        );
        thread::sleep(Duration::from_millis(50));
        assert!(!missing.usable());

        // A service that vouched for the time and then fell silent is
        // believed only for the hold.
        let verdict = Arc::new(AtomicU8::new(USABLE));
        let (_dir, path) = service(verdict.clone());
        let device = DeviceTime::watch(path, Duration::from_millis(10), Duration::from_secs(2));
        eventually(&device, true);
        verdict.store(NO_ANSWER, Ordering::SeqCst);
        thread::sleep(Duration::from_millis(100));
        assert!(device.usable(), "a short silence keeps the last verdict");
        eventually(&device, false);
    }

    #[test]
    fn timezone_tracks_service_generations_monotonically_across_polls_and_saves() {
        let verdict = Arc::new(AtomicU8::new(USABLE));
        let zone = Arc::new(Mutex::new(Some((1, "America/Los_Angeles".to_owned()))));
        let (_dir, path) = service_with_zone(verdict, zone.clone());
        let device = DeviceTime::watch(path, Duration::from_secs(3600), Duration::from_secs(60));
        assert_eq!(
            device.snapshot(),
            (
                true,
                Some("America/Los_Angeles".into()),
                ClockOfflineNetwork::Unknown
            )
        );

        // A poll observes a newer CLI change at generation 3 (Tokyo).
        let current_seq = device.timezone_write_seq.load(Ordering::Acquire);
        device.hear(
            Ok(DeviceClockSnapshot {
                usable: true,
                timezone: Some(DeviceTimezone {
                    generation: 3,
                    zone: "Asia/Tokyo".into(),
                    runtime_error: None,
                }),
                network: None,
            }),
            current_seq,
            Some(true),
        );
        assert_eq!(device.timezone().as_deref(), Some("Asia/Tokyo"));

        // A delayed generation-2 save reply cannot overwrite the newer generation-3 poll.
        device.set_timezone_now(DeviceTimezone {
            generation: 2,
            zone: "America/New_York".into(),
            runtime_error: None,
        });
        assert_eq!(device.timezone().as_deref(), Some("Asia/Tokyo"));

        // A newer generation-4 local save updates immediately.
        device.set_timezone_now(DeviceTimezone {
            generation: 4,
            zone: "America/Chicago".into(),
            runtime_error: None,
        });
        assert_eq!(device.timezone().as_deref(), Some("America/Chicago"));

        // A stale poll started before the generation-4 save cannot roll it back.
        let stale_seq = device.timezone_write_seq.load(Ordering::Acquire) - 1;
        device.hear(
            Ok(DeviceClockSnapshot {
                usable: true,
                timezone: Some(DeviceTimezone {
                    generation: 3,
                    zone: "Asia/Tokyo".into(),
                    runtime_error: None,
                }),
                network: None,
            }),
            stale_seq,
            Some(true),
        );
        assert_eq!(device.timezone().as_deref(), Some("America/Chicago"));
    }

    #[test]
    fn the_preview_the_override_and_tests_never_ask_the_service() {
        assert!(!TimeSource::from_override(Some("unknown")).usable());
        assert_eq!(
            TimeSource::from_override(Some("host")).reading_context(),
            (true, None, ClockOfflineNetwork::Unknown)
        );
        // Not even in a kiosk build.
        assert!(TimeSource::from_override(None).usable());
    }

    #[test]
    fn device_network_summary_tracks_live_updates_and_expires_on_silence() {
        const OFFLINE: u8 = 10;
        const WIFI: u8 = 11;
        const ETHERNET: u8 = 12;

        let mode = Arc::new(AtomicU8::new(OFFLINE));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("status.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let server_mode = Arc::clone(&mode);
        thread::spawn(move || {
            for stream in listener.incoming() {
                let stream = stream.unwrap();
                let mut request = String::new();
                BufReader::new(&stream).read_line(&mut request).unwrap();
                let answer = match server_mode.load(Ordering::SeqCst) {
                    OFFLINE => {
                        "{\"schema\":1,\"time\":{\"usable\":false},\"network\":{\"wifi_connected\":false,\"ethernet_connected\":false}}\n"
                    }
                    WIFI => {
                        "{\"schema\":1,\"time\":{\"usable\":false},\"network\":{\"wifi_connected\":true,\"ethernet_connected\":false}}\n"
                    }
                    ETHERNET => {
                        "{\"schema\":1,\"time\":{\"usable\":false},\"network\":{\"wifi_connected\":false,\"ethernet_connected\":true}}\n"
                    }
                    _ => continue,
                };
                let _ = (&stream).write_all(answer.as_bytes());
            }
        });

        let device = DeviceTime::watch(path, Duration::from_millis(10), Duration::from_millis(250));
        let wait_for = |want: (bool, ClockOfflineNetwork)| {
            let deadline = Instant::now() + Duration::from_secs(5);
            while (device.snapshot().0, device.snapshot().2) != want {
                assert!(Instant::now() < deadline, "never reached {want:?}");
                thread::sleep(Duration::from_millis(5));
            }
        };
        wait_for((false, ClockOfflineNetwork::NoNetwork));

        mode.store(WIFI, Ordering::SeqCst);
        wait_for((false, ClockOfflineNetwork::WifiConnected));

        mode.store(ETHERNET, Ordering::SeqCst);
        wait_for((false, ClockOfflineNetwork::EthernetConnected));

        // Once the service goes silent past hold, link state clears back to Unknown.
        mode.store(NO_ANSWER, Ordering::SeqCst);
        wait_for((false, ClockOfflineNetwork::Unknown));
    }
}
