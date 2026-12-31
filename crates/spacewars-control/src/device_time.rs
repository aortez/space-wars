//! Whether the device can vouch for its time and which IANA time zone is active.
//! The independent device service decides time usability from a confirmed network
//! sync or a retained RTC (#256) and owns the persisted time zone (#1280),
//! answering on its status socket. The Clock shows `--:--` without usable time (#257).
use std::io;
#[cfg(unix)]
use std::io::{BufRead, BufReader, Read, Write};
#[cfg(unix)]
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

/// The device service's status socket, open to root and the kiosk user.
pub const STATUS_SOCKET: &str = "/run/spacewars-system/status.sock";

/// The service never sends a status longer than this.
#[cfg(unix)]
const MAX_STATUS_BYTES: u64 = 16 * 1024;

/// What the Clock needs from one device status response.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceClockSnapshot {
    pub usable: bool,
    pub timezone: Option<String>,
}

/// Asks the device service once whether the time is usable, waiting at most
/// `timeout` for each read or write. Only the `time.usable` verdict of the
/// service's first status schema counts: any other answer is an error, never
/// a usable time.
pub fn time_usable(path: &Path, timeout: Duration) -> io::Result<bool> {
    clock_snapshot(path, timeout).map(|snapshot| snapshot.usable)
}

/// Asks the device service once for time usability and the active IANA time zone.
pub fn clock_snapshot(path: &Path, timeout: Duration) -> io::Result<DeviceClockSnapshot> {
    parse_snapshot(&exchange_line(path, b"{\"schema\":1,\"command\":\"status\"}\n", timeout, None)?)
}

/// Persists a validated IANA time zone through the root-owned device service.
pub fn set_timezone(path: &Path, timeout: Duration, zone: &str) -> io::Result<String> {
    set_timezone_for_owner(path, Some(0), timeout, zone)
}

/// Variant that allows tests to assert a specific socket peer UID.
pub fn set_timezone_for_owner(
    path: &Path,
    expected_uid: Option<u32>,
    timeout: Duration,
    zone: &str,
) -> io::Result<String> {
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

/// Sends one newline-delimited request and reads one newline-delimited response.
#[cfg(unix)]
fn exchange_line(
    path: &Path,
    request: &[u8],
    timeout: Duration,
    expected_uid: Option<u32>,
) -> io::Result<Vec<u8>> {
    let mut stream = UnixStream::connect(path)?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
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
    stream.write_all(request)?;
    let mut answer = Vec::new();
    BufReader::new(stream.take(MAX_STATUS_BYTES + 1)).read_until(b'\n', &mut answer)?;
    if answer.pop() != Some(b'\n') {
        return Err(invalid("the status answer was cut short or too long"));
    }
    Ok(answer)
}

/// Only a unix device runs the service, so elsewhere nothing vouches for the
/// time.
#[cfg(not(unix))]
fn exchange_line(
    _: &Path,
    _: &[u8],
    _: Duration,
    _: Option<u32>,
) -> io::Result<Vec<u8>> {
    Err(io::ErrorKind::Unsupported.into())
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
    let timezone = status
        .get("timezone")
        .and_then(|tz| tz.get("zone"))
        .and_then(Value::as_str)
        .filter(|zone| !zone.is_empty())
        .map(ToOwned::to_owned);
    Ok(DeviceClockSnapshot { usable, timezone })
}

fn parse_timezone_saved(answer: &[u8]) -> io::Result<String> {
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
        .and_then(|tz| tz.get("zone"))
        .and_then(Value::as_str)
        .filter(|zone| !zone.is_empty())
        .map(ToOwned::to_owned)
        .ok_or_else(|| invalid("the time zone reply omitted the saved zone"))
}

fn invalid(why: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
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
        let padding = "x".repeat(MAX_STATUS_BYTES as usize);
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
    fn a_silent_service_times_out() {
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
    }

    #[test]
    fn clock_snapshot_reads_optional_timezone_from_status() {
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
                timezone: Some("America/Denver".into()),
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
                b"{\"schema\":1,\"timezone\":{\"generation\":1,\"zone\":\"America/Chicago\"}}\n",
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
        assert_eq!(saved, "America/Chicago");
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
        let err = set_timezone_for_owner(&err_path, current_uid, Duration::from_secs(2), "Mars/Phobos")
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
}
