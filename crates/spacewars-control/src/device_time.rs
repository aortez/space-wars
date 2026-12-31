//! Whether the device can vouch for its time and which IANA time zone is active.
//! The independent device service decides time usability from a confirmed network
//! sync or a retained RTC (#256) and owns the persisted time zone (#1280),
//! answering on its status socket. The Clock shows `--:--` without usable time (#257).
use std::io;
#[cfg(unix)]
use std::io::{Read, Write};
#[cfg(unix)]
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

/// The device service's status socket, open to root and the kiosk user.
pub const STATUS_SOCKET: &str = "/run/spacewars-system/status.sock";

/// The service never sends a status longer than this.
#[cfg(unix)]
const MAX_STATUS_BYTES: usize = 16 * 1024;

/// Persisted time zone status reported by the device service.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceTimezone {
    pub generation: u64,
    pub zone: String,
    pub runtime_error: Option<String>,
}

/// Read-only primary network link state reported by the device service (#1284).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceNetworkState {
    Offline,
    WifiConnected,
    EthernetConnected,
}

/// What the Clock needs from one device status response.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceClockSnapshot {
    pub usable: bool,
    pub timezone: Option<DeviceTimezone>,
    pub network: Option<DeviceNetworkState>,
}

/// Asks the device service once whether the time is usable, waiting at most
/// `timeout` for the complete exchange. Only the `time.usable` verdict of the
/// service's first status schema counts: any other answer is an error, never
/// a usable time.
pub fn time_usable(path: &Path, timeout: Duration) -> io::Result<bool> {
    clock_snapshot(path, timeout).map(|snapshot| snapshot.usable)
}

/// Asks the device service once for time usability, active IANA time zone, and
/// optional read-only link state.
pub fn clock_snapshot(path: &Path, timeout: Duration) -> io::Result<DeviceClockSnapshot> {
    parse_snapshot(&exchange_line(
        path,
        b"{\"schema\":1,\"command\":\"status\"}\n",
        timeout,
        None,
    )?)
}

/// User-confirmed device power actions exposed over the device service socket (#1282).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DevicePowerAction {
    Restart,
    ShutDown,
}

impl DevicePowerAction {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Restart => "restart",
            Self::ShutDown => "shut-down",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "restart" => Some(Self::Restart),
            "shut-down" => Some(Self::ShutDown),
            _ => None,
        }
    }
}

/// Persists a validated IANA time zone through the root-owned device service.
pub fn set_timezone(path: &Path, timeout: Duration, zone: &str) -> io::Result<DeviceTimezone> {
    set_timezone_for_owner(path, Some(0), timeout, zone)
}

/// Variant that allows tests to assert a specific socket peer UID.
pub fn set_timezone_for_owner(
    path: &Path,
    expected_uid: Option<u32>,
    timeout: Duration,
    zone: &str,
) -> io::Result<DeviceTimezone> {
    let mut payload = serde_json::to_vec(&json!({
        "schema": 1,
        "command": "timezone",
        "zone": zone.trim(),
    }))
    .map_err(|_| invalid("could not encode time zone request"))?;
    payload.push(b'\n');
    let reply = exchange_line(path, &payload, timeout, expected_uid)?;
    parse_timezone_saved(&reply)
}

/// Requests a clean device Restart or Shut Down through the root-owned device service.
pub fn request_power(
    path: &Path,
    timeout: Duration,
    action: DevicePowerAction,
) -> io::Result<DevicePowerAction> {
    request_power_for_owner(path, Some(0), timeout, action)
}

/// Variant that allows tests to assert a specific socket peer UID.
pub fn request_power_for_owner(
    path: &Path,
    expected_uid: Option<u32>,
    timeout: Duration,
    action: DevicePowerAction,
) -> io::Result<DevicePowerAction> {
    let mut payload = serde_json::to_vec(&json!({
        "schema": 1,
        "command": "power",
        "action": action.as_str(),
    }))
    .map_err(|_| invalid("could not encode power request"))?;
    payload.push(b'\n');
    let reply = exchange_line(path, &payload, timeout, expected_uid)?;
    parse_power_reply(&reply)
}

/// Connects a local Unix stream socket without blocking past `deadline`,
/// including when the peer's listen backlog is temporarily full (`EAGAIN`).
#[cfg(unix)]
fn connect_unix_with_deadline(path: &Path, deadline: Instant) -> io::Result<UnixStream> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;

    let raw_bytes = path.as_os_str().as_bytes();
    if raw_bytes.is_empty() || raw_bytes.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid device service socket path",
        ));
    }
    // SAFETY: sockaddr_un is a plain C struct initialized with zeros.
    let mut addr: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    if raw_bytes.len() >= addr.sun_path.len() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "device service socket path is too long",
        ));
    }
    addr.sun_family = libc::AF_UNIX as libc::sa_family_t;
    for (idx, &byte) in raw_bytes.iter().enumerate() {
        addr.sun_path[idx] = byte as libc::c_char;
    }
    let addr_len = (std::mem::offset_of!(libc::sockaddr_un, sun_path) + raw_bytes.len() + 1)
        as libc::socklen_t;

    let fd_raw = unsafe { libc::socket(libc::AF_UNIX, libc::SOCK_STREAM, 0) };
    if fd_raw < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: fd_raw is a freshly opened socket descriptor owned exclusively here.
    let owned = unsafe { OwnedFd::from_raw_fd(fd_raw) };
    let fd = owned.as_raw_fd();

    let fd_flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
    if fd_flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFD, fd_flags | libc::FD_CLOEXEC) } < 0 {
        return Err(io::Error::last_os_error());
    }
    let file_flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if file_flags < 0
        || unsafe { libc::fcntl(fd, libc::F_SETFL, file_flags | libc::O_NONBLOCK) } < 0
    {
        return Err(io::Error::last_os_error());
    }

    loop {
        let rc = unsafe {
            libc::connect(
                fd,
                (&addr as *const libc::sockaddr_un).cast::<libc::sockaddr>(),
                addr_len,
            )
        };
        if rc == 0 {
            break;
        }
        let err = io::Error::last_os_error();
        match err.raw_os_error() {
            Some(libc::EINTR) => continue,
            Some(libc::EINPROGRESS) => {
                loop {
                    let Some(rem) = deadline
                        .checked_duration_since(Instant::now())
                        .filter(|d| !d.is_zero())
                    else {
                        return Err(io::Error::new(
                            io::ErrorKind::TimedOut,
                            "device service timed out",
                        ));
                    };
                    let timeout_ms = rem.as_millis().clamp(1, i32::MAX as u128) as libc::c_int;
                    let mut pfd = libc::pollfd {
                        fd,
                        events: libc::POLLOUT,
                        revents: 0,
                    };
                    let polled = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
                    if polled == 0 {
                        return Err(io::Error::new(
                            io::ErrorKind::TimedOut,
                            "device service timed out",
                        ));
                    }
                    if polled < 0 {
                        let poll_err = io::Error::last_os_error();
                        if poll_err.raw_os_error() == Some(libc::EINTR) {
                            continue;
                        }
                        return Err(poll_err);
                    }
                    let mut so_error: libc::c_int = 0;
                    let mut len = std::mem::size_of_val(&so_error) as libc::socklen_t;
                    if unsafe {
                        libc::getsockopt(
                            fd,
                            libc::SOL_SOCKET,
                            libc::SO_ERROR,
                            (&mut so_error as *mut libc::c_int).cast(),
                            &mut len,
                        )
                    } != 0
                    {
                        return Err(io::Error::last_os_error());
                    }
                    if so_error != 0 {
                        return Err(io::Error::from_raw_os_error(so_error));
                    }
                    break;
                }
                break;
            }
            Some(libc::EAGAIN) => {
                // On Linux AF_UNIX, a saturated listen backlog returns EAGAIN
                // immediately without queuing the socket; wait briefly and retry
                // until the overall deadline expires.
                let Some(rem) = deadline
                    .checked_duration_since(Instant::now())
                    .filter(|d| !d.is_zero())
                else {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "device service timed out",
                    ));
                };
                std::thread::sleep(rem.min(Duration::from_millis(10)));
            }
            _ => return Err(err),
        }
    }

    // Restore blocking mode so subsequent read/write calls honor SO_RCVTIMEO/SO_SNDTIMEO.
    if unsafe { libc::fcntl(fd, libc::F_SETFL, file_flags & !libc::O_NONBLOCK) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(UnixStream::from(owned))
}

/// Sends one newline-delimited request and reads one newline-delimited response
/// within an absolute total deadline of `timeout`.
#[cfg(unix)]
fn exchange_line(
    path: &Path,
    request: &[u8],
    timeout: Duration,
    expected_uid: Option<u32>,
) -> io::Result<Vec<u8>> {
    let deadline = Instant::now() + timeout;
    let remaining = |deadline: Instant| -> io::Result<Duration> {
        deadline
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "device service timed out"))
    };
    let mut stream = connect_unix_with_deadline(path, deadline)?;
    #[cfg(target_os = "linux")]
    if let Some(expected) = expected_uid {
        use std::os::fd::AsRawFd;
        // SAFETY: SO_PEERCRED initializes a libc::ucred on a Linux AF_UNIX stream.
        let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
        let mut len = std::mem::size_of_val(&cred) as libc::socklen_t;
        let rc = unsafe {
            libc::getsockopt(
                stream.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                (&mut cred as *mut libc::ucred).cast(),
                &mut len,
            )
        };
        if rc != 0 || len as usize != std::mem::size_of_val(&cred) {
            return Err(io::Error::last_os_error());
        }
        if cred.uid != expected {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "unexpected device service owner",
            ));
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = expected_uid;

    let mut written = 0;
    while written < request.len() {
        stream.set_write_timeout(Some(remaining(deadline)?))?;
        match stream.write(&request[written..]) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::WriteZero,
                    "device service closed while writing request",
                ));
            }
            Ok(n) => written += n,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }

    let mut answer = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        stream.set_read_timeout(Some(remaining(deadline)?))?;
        match stream.read(&mut byte) {
            Ok(0) => return Err(invalid("the status answer was cut short or too long")),
            Ok(_) => {
                if byte[0] == b'\n' {
                    return Ok(answer);
                }
                if answer.len() >= MAX_STATUS_BYTES {
                    return Err(invalid("the status answer was cut short or too long"));
                }
                answer.push(byte[0]);
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
}

/// Only a unix device runs the service, so elsewhere nothing vouches for the
/// time.
#[cfg(not(unix))]
fn exchange_line(_: &Path, _: &[u8], _: Duration, _: Option<u32>) -> io::Result<Vec<u8>> {
    Err(io::ErrorKind::Unsupported.into())
}

fn parse_timezone_object(value: &Value) -> Option<DeviceTimezone> {
    let generation = value.get("generation").and_then(Value::as_u64)?;
    let zone = value
        .get("zone")
        .and_then(Value::as_str)
        .filter(|zone| !zone.is_empty())?
        .to_owned();
    let runtime_error = value
        .get("runtime_error")
        .and_then(Value::as_str)
        .filter(|error| !error.is_empty())
        .map(ToOwned::to_owned);
    Some(DeviceTimezone {
        generation,
        zone,
        runtime_error,
    })
}

fn parse_snapshot(answer: &[u8]) -> io::Result<DeviceClockSnapshot> {
    let status: Value =
        serde_json::from_slice(answer).map_err(|_| invalid("the status answer is not JSON"))?;
    if status.get("schema").and_then(Value::as_u64) != Some(1) {
        return Err(invalid("the status answer has an unsupported schema"));
    }
    let usable = status
        .get("time")
        .and_then(|time| time.get("usable"))
        .and_then(Value::as_bool)
        .ok_or_else(|| invalid("the status answer has no time verdict"))?;
    let timezone = status.get("timezone").and_then(parse_timezone_object);
    let network = status.get("network").and_then(|value| {
        let wifi = value.get("wifi_connected").and_then(Value::as_bool)?;
        let ethernet = value.get("ethernet_connected").and_then(Value::as_bool)?;
        Some(if wifi {
            DeviceNetworkState::WifiConnected
        } else if ethernet {
            DeviceNetworkState::EthernetConnected
        } else {
            DeviceNetworkState::Offline
        })
    });
    Ok(DeviceClockSnapshot {
        usable,
        timezone,
        network,
    })
}

fn parse_timezone_saved(answer: &[u8]) -> io::Result<DeviceTimezone> {
    let reply: Value =
        serde_json::from_slice(answer).map_err(|_| invalid("the time zone reply is not JSON"))?;
    if reply.get("schema").and_then(Value::as_u64) != Some(1) {
        return Err(invalid("the time zone reply has an unsupported schema"));
    }
    if let Some(error) = reply.get("error").and_then(Value::as_str) {
        return Err(io::Error::other(format!("time zone save refused: {error}")));
    }
    reply
        .get("timezone")
        .and_then(parse_timezone_object)
        .ok_or_else(|| invalid("the time zone reply omitted the saved zone"))
}

fn parse_power_reply(answer: &[u8]) -> io::Result<DevicePowerAction> {
    let reply: Value =
        serde_json::from_slice(answer).map_err(|_| invalid("the power reply is not JSON"))?;
    if reply.get("schema").and_then(Value::as_u64) != Some(1) {
        return Err(invalid("the power reply has an unsupported schema"));
    }
    if let Some(error) = reply.get("error").and_then(Value::as_str) {
        return Err(io::Error::other(error.to_owned()));
    }
    reply
        .get("power")
        .and_then(|power| power.get("action"))
        .and_then(Value::as_str)
        .and_then(DevicePowerAction::parse)
        .ok_or_else(|| invalid("the power reply omitted the accepted action"))
}

fn invalid(why: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::os::unix::net::UnixListener;
    use std::thread;

    /// Asks a one-answer stand-in for the device service, which checks the
    /// request it was sent.
    fn ask(answer: &[u8]) -> io::Result<bool> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("status.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let answer = answer.to_vec();
        let service = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut request = String::new();
            BufReader::new(&stream).read_line(&mut request).unwrap();
            let _ = (&stream).write_all(&answer);
            request
        });
        let verdict = time_usable(&path, Duration::from_secs(2));
        assert_eq!(
            service.join().unwrap(),
            "{\"schema\":1,\"command\":\"status\"}\n"
        );
        verdict
    }

    fn ask_snapshot(answer: &[u8]) -> io::Result<DeviceClockSnapshot> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("status.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let answer = answer.to_vec();
        let service = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut request = String::new();
            BufReader::new(&stream).read_line(&mut request).unwrap();
            let _ = (&stream).write_all(&answer);
            request
        });
        let snapshot = clock_snapshot(&path, Duration::from_secs(2));
        assert_eq!(
            service.join().unwrap(),
            "{\"schema\":1,\"command\":\"status\"}\n"
        );
        snapshot
    }

    #[test]
    fn the_service_vouches_for_the_time_or_says_it_cannot() {
        assert!(
            ask(b"{\"schema\":1,\"time\":{\"usable\":true,\"source\":\"network-sync\"}}\n")
                .unwrap()
        );
        assert!(
            !ask(b"{\"schema\":1,\"time\":{\"usable\":false,\"reason\":\"rtc-absent\"}}\n")
                .unwrap()
        );
    }

    #[test]
    fn clock_snapshot_parses_optional_network_summary_and_ignores_malformed_network() {
        assert_eq!(
            ask_snapshot(b"{\"schema\":1,\"time\":{\"usable\":false}}\n").unwrap(),
            DeviceClockSnapshot {
                usable: false,
                timezone: None,
                network: None,
            }
        );
        assert_eq!(
            ask_snapshot(
                b"{\"schema\":1,\"time\":{\"usable\":false},\"network\":{\"wifi_connected\":false,\"ethernet_connected\":false}}\n"
            )
            .unwrap(),
            DeviceClockSnapshot {
                usable: false,
                timezone: None,
                network: Some(DeviceNetworkState::Offline),
            }
        );
        assert_eq!(
            ask_snapshot(
                b"{\"schema\":1,\"time\":{\"usable\":false},\"network\":{\"wifi_connected\":true,\"ethernet_connected\":false}}\n"
            )
            .unwrap(),
            DeviceClockSnapshot {
                usable: false,
                timezone: None,
                network: Some(DeviceNetworkState::WifiConnected),
            }
        );
        assert_eq!(
            ask_snapshot(
                b"{\"schema\":1,\"time\":{\"usable\":false},\"network\":{\"wifi_connected\":false,\"ethernet_connected\":true}}\n"
            )
            .unwrap(),
            DeviceClockSnapshot {
                usable: false,
                timezone: None,
                network: Some(DeviceNetworkState::EthernetConnected),
            }
        );
        // A malformed or null optional network summary never invalidates the time verdict.
        for answer in [
            &b"{\"schema\":1,\"time\":{\"usable\":true},\"network\":null}\n"[..],
            b"{\"schema\":1,\"time\":{\"usable\":true},\"network\":{\"wifi_connected\":true}}\n",
            b"{\"schema\":1,\"time\":{\"usable\":true},\"network\":{\"wifi_connected\":\"yes\",\"ethernet_connected\":false}}\n",
        ] {
            assert_eq!(
                ask_snapshot(answer).unwrap(),
                DeviceClockSnapshot {
                    usable: true,
                    timezone: None,
                    network: None,
                }
            );
        }
    }

    #[test]
    fn anything_but_a_verdict_is_an_error_and_never_a_usable_time() {
        for answer in [
            &b"{\"schema\":2,\"time\":{\"usable\":true}}\n"[..],
            b"{\"time\":{\"usable\":true}}\n",
            b"{\"schema\":1,\"time\":{\"usable\":\"yes\"}}\n",
            b"{\"schema\":1,\"usable\":true}\n",
            b"{\"schema\":1,\"error\":\"unavailable\"}\n",
            b"not json\n",
            // Cut short before the line ends.
            b"{\"schema\":1,\"time\":{\"usable\":true}}",
            b"",
        ] {
            let error = ask(answer).unwrap_err();
            assert_eq!(
                error.kind(),
                io::ErrorKind::InvalidData,
                "{}",
                String::from_utf8_lossy(answer)
            );
        }
    }

    #[test]
    fn an_answer_longer_than_the_service_ever_sends_is_refused() {
        let padding = "x".repeat(MAX_STATUS_BYTES);
        let answer =
            format!("{{\"schema\":1,\"time\":{{\"usable\":true}},\"pad\":\"{padding}\"}}\n");
        let error = ask(answer.as_bytes()).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn a_missing_service_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        assert!(time_usable(&dir.path().join("status.sock"), Duration::from_secs(1)).is_err());
    }

    #[test]
    fn a_silent_or_trickling_service_respects_the_absolute_deadline() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("status.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let held = thread::spawn(move || listener.accept().unwrap());
        let error = time_usable(&path, Duration::from_millis(100)).unwrap_err();
        assert!(
            matches!(
                error.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
            ),
            "{error:?}"
        );
        drop(held.join());

        // A trickling peer sending one byte every 25 ms must still fail near the 120 ms deadline.
        let trickle_path = dir.path().join("trickle.sock");
        let trickle_listener = UnixListener::bind(&trickle_path).unwrap();
        let trickle = thread::spawn(move || {
            let (mut stream, _) = trickle_listener.accept().unwrap();
            let mut request = String::new();
            let _ = BufReader::new(&stream).read_line(&mut request);
            for _ in 0..40 {
                if stream.write_all(b" ").is_err() {
                    break;
                }
                thread::sleep(Duration::from_millis(25));
            }
        });
        let started = Instant::now();
        let error = time_usable(&trickle_path, Duration::from_millis(120)).unwrap_err();
        assert!(
            matches!(
                error.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
            ),
            "{error:?}"
        );
        assert!(started.elapsed() < Duration::from_millis(500));
        drop(trickle.join());
    }

    #[test]
    fn clock_snapshot_reads_optional_timezone_generation_and_runtime_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("status.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let service = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut request = String::new();
            BufReader::new(&stream).read_line(&mut request).unwrap();
            let _ = (&stream).write_all(
                b"{\"schema\":1,\"time\":{\"usable\":true},\"timezone\":{\"generation\":2,\"zone\":\"America/Denver\"}}\n",
            );
            request
        });
        let snapshot = clock_snapshot(&path, Duration::from_secs(2)).unwrap();
        assert_eq!(
            service.join().unwrap(),
            "{\"schema\":1,\"command\":\"status\"}\n"
        );
        assert_eq!(
            snapshot,
            DeviceClockSnapshot {
                usable: true,
                timezone: Some(DeviceTimezone {
                    generation: 2,
                    zone: "America/Denver".into(),
                    runtime_error: None,
                }),
                network: None,
            }
        );

        let path2 = dir.path().join("status-no-tz.sock");
        let listener2 = UnixListener::bind(&path2).unwrap();
        let service2 = thread::spawn(move || {
            let (stream, _) = listener2.accept().unwrap();
            let mut request = String::new();
            BufReader::new(&stream).read_line(&mut request).unwrap();
            let _ = (&stream).write_all(b"{\"schema\":1,\"time\":{\"usable\":false}}\n");
        });
        let snapshot2 = clock_snapshot(&path2, Duration::from_secs(2)).unwrap();
        service2.join().unwrap();
        assert_eq!(
            snapshot2,
            DeviceClockSnapshot {
                usable: false,
                timezone: None,
                network: None,
            }
        );
    }

    #[test]
    fn set_timezone_sends_command_and_checks_owner_and_reply() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("status.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let service = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut request = String::new();
            BufReader::new(&stream).read_line(&mut request).unwrap();
            let _ = (&stream).write_all(
                b"{\"schema\":1,\"timezone\":{\"generation\":3,\"zone\":\"America/Chicago\"}}\n",
            );
            request
        });
        #[cfg(target_os = "linux")]
        let current_uid = Some(unsafe { libc::geteuid() });
        #[cfg(not(target_os = "linux"))]
        let current_uid = None;
        let saved = set_timezone_for_owner(
            &path,
            current_uid,
            Duration::from_secs(2),
            " America/Chicago ",
        )
        .unwrap();
        assert_eq!(
            saved,
            DeviceTimezone {
                generation: 3,
                zone: "America/Chicago".into(),
                runtime_error: None,
            }
        );
        let sent: Value = serde_json::from_str(&service.join().unwrap()).unwrap();
        assert_eq!(
            sent,
            json!({"schema": 1, "command": "timezone", "zone": "America/Chicago"})
        );

        let err_path = dir.path().join("err.sock");
        let err_listener = UnixListener::bind(&err_path).unwrap();
        let err_service = thread::spawn(move || {
            let (stream, _) = err_listener.accept().unwrap();
            let mut request = String::new();
            BufReader::new(&stream).read_line(&mut request).unwrap();
            let _ = (&stream).write_all(b"{\"schema\":1,\"error\":\"invalid time zone\"}\n");
        });
        let err = set_timezone_for_owner(
            &err_path,
            current_uid,
            Duration::from_secs(2),
            "Mars/Phobos",
        )
        .unwrap_err();
        err_service.join().unwrap();
        assert!(err.to_string().contains("invalid time zone"));

        #[cfg(target_os = "linux")]
        if unsafe { libc::geteuid() } != 0 {
            let owner_path = dir.path().join("owner.sock");
            let owner_listener = UnixListener::bind(&owner_path).unwrap();
            let owner_service = thread::spawn(move || {
                let (stream, _) = owner_listener.accept().unwrap();
                let mut request = String::new();
                let _ = BufReader::new(&stream).read_line(&mut request);
                request
            });
            let err = set_timezone(&owner_path, Duration::from_secs(2), "UTC").unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
            assert!(owner_service.join().unwrap().is_empty());
        }
    }

    #[test]
    fn request_power_sends_command_validates_reply_and_checks_owner() {
        let dir = tempfile::tempdir().unwrap();
        #[cfg(target_os = "linux")]
        let current_uid = Some(unsafe { libc::geteuid() });
        #[cfg(not(target_os = "linux"))]
        let current_uid = None;

        for action in [DevicePowerAction::Restart, DevicePowerAction::ShutDown] {
            let path = dir.path().join(format!("{}.sock", action.as_str()));
            let listener = UnixListener::bind(&path).unwrap();
            let reply = format!(
                "{{\"schema\":1,\"power\":{{\"action\":\"{}\"}}}}\n",
                action.as_str()
            );
            let service = thread::spawn(move || {
                let (stream, _) = listener.accept().unwrap();
                let mut request = String::new();
                BufReader::new(&stream).read_line(&mut request).unwrap();
                let _ = (&stream).write_all(reply.as_bytes());
                request
            });
            let accepted =
                request_power_for_owner(&path, current_uid, Duration::from_secs(2), action)
                    .unwrap();
            assert_eq!(accepted, action);
            let sent: Value = serde_json::from_str(&service.join().unwrap()).unwrap();
            assert_eq!(
                sent,
                json!({"schema": 1, "command": "power", "action": action.as_str()})
            );
        }

        let err_path = dir.path().join("busy.sock");
        let err_listener = UnixListener::bind(&err_path).unwrap();
        let err_service = thread::spawn(move || {
            let (stream, _) = err_listener.accept().unwrap();
            let mut request = String::new();
            BufReader::new(&stream).read_line(&mut request).unwrap();
            let _ = (&stream).write_all(
                b"{\"schema\":1,\"error\":\"an update or recovery operation is in progress\"}\n",
            );
        });
        let err = request_power_for_owner(
            &err_path,
            current_uid,
            Duration::from_secs(2),
            DevicePowerAction::Restart,
        )
        .unwrap_err();
        err_service.join().unwrap();
        assert!(err.to_string().contains("update or recovery"));

        #[cfg(target_os = "linux")]
        if unsafe { libc::geteuid() } != 0 {
            let owner_path = dir.path().join("owner-power.sock");
            let owner_listener = UnixListener::bind(&owner_path).unwrap();
            let owner_service = thread::spawn(move || {
                let (stream, _) = owner_listener.accept().unwrap();
                let mut request = String::new();
                let _ = BufReader::new(&stream).read_line(&mut request);
                request
            });
            let err = request_power(
                &owner_path,
                Duration::from_secs(2),
                DevicePowerAction::ShutDown,
            )
            .unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
            assert!(owner_service.join().unwrap().is_empty());
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn connect_honors_deadline_when_unix_listen_backlog_is_full() {
        use std::os::fd::AsRawFd;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("full-backlog.sock");
        let listener = UnixListener::bind(&path).unwrap();
        // Shrink the listen backlog to 1 and fill it without calling accept().
        assert_eq!(unsafe { libc::listen(listener.as_raw_fd(), 1) }, 0);
        let mut fillers = Vec::new();
        for _ in 0..8 {
            match connect_unix_with_deadline(&path, Instant::now() + Duration::from_millis(25)) {
                Ok(stream) => fillers.push(stream),
                Err(error) if error.kind() == io::ErrorKind::TimedOut => break,
                Err(error) => panic!("unexpected connect error while filling backlog: {error}"),
            }
        }
        assert!(
            !fillers.is_empty(),
            "expected at least one queued connection before backlog saturated"
        );

        let started = Instant::now();
        let err = request_power_for_owner(
            &path,
            None,
            Duration::from_millis(180),
            DevicePowerAction::Restart,
        )
        .unwrap_err();
        let elapsed = started.elapsed();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
        assert!(
            elapsed < Duration::from_secs(1),
            "connect blocked past deadline: {elapsed:?}"
        );
        drop(fillers);
        drop(listener);
    }
}
