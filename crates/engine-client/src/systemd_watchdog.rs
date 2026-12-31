//! Layer 1 systemd `sd_notify` readiness and main-loop liveness watchdog (#1282).
//!
//! When `spacewars-kiosk.service` runs with `Type=notify` and `WatchdogSec=60s`:
//! - Sends `READY=1` on the first turn of Slint's main event loop.
//! - Sends `WATCHDOG=1` from a main-thread Slint timer only while frames are
//!   actually advancing (on static screens such as Launcher or Pause, triggers
//!   a non-user redraw and waits for `presented_frames` to advance before
//!   pinging, so a wedged KMS/DRM loop or hung UI thread lets systemd abort
//!   the process, capture a coredump, and restart cleanly).
use std::cell::RefCell;
use std::io;
use std::rc::Rc;
use std::time::Duration;

use slint::{ComponentHandle, Timer, TimerMode};

use crate::MainWindow;

const MIN_WATCHDOG_POLL: Duration = Duration::from_millis(250);
const MAX_WATCHDOG_POLL: Duration = Duration::from_secs(5);

/// Keeps the startup readiness and periodic watchdog timers alive for the
/// lifetime of the main window.
pub(crate) struct WatchdogGuard {
    _ready_timer: Timer,
    _watchdog_timer: Option<Timer>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum NotifyTarget {
    #[cfg(unix)]
    Path(std::path::PathBuf),
    #[cfg(target_os = "linux")]
    Abstract(String),
}

impl NotifyTarget {
    fn from_env() -> Option<Self> {
        let value = std::env::var_os("NOTIFY_SOCKET")?;
        Self::parse(&value.to_string_lossy())
    }

    fn parse(raw: &str) -> Option<Self> {
        if raw.is_empty() {
            return None;
        }
        #[cfg(target_os = "linux")]
        if let Some(name) = raw.strip_prefix('@') {
            return (!name.is_empty()).then(|| Self::Abstract(name.to_owned()));
        }
        #[cfg(unix)]
        if raw.starts_with('/') {
            return Some(Self::Path(std::path::PathBuf::from(raw)));
        }
        None
    }

    #[cfg(unix)]
    fn send(&self, payload: &str) -> io::Result<()> {
        use std::os::unix::net::UnixDatagram;
        let socket = UnixDatagram::unbound()?;
        socket.set_nonblocking(true)?;
        match self {
            Self::Path(path) => {
                socket.send_to(payload.as_bytes(), path)?;
                Ok(())
            }
            #[cfg(target_os = "linux")]
            Self::Abstract(name) => {
                use std::os::linux::net::SocketAddrExt;
                use std::os::unix::net::SocketAddr;
                let addr = SocketAddr::from_abstract_name(name.as_bytes())?;
                socket.send_to_addr(payload.as_bytes(), &addr)?;
                Ok(())
            }
        }
    }

    #[cfg(not(unix))]
    fn send(&self, _payload: &str) -> io::Result<()> {
        Ok(())
    }
}

fn watchdog_poll_interval(
    watchdog_usec: Option<&str>,
    watchdog_pid: Option<&str>,
    current_pid: u32,
) -> Option<Duration> {
    if let Some(pid_text) = watchdog_pid
        && !pid_text.is_empty()
        && pid_text.parse::<u32>().ok() != Some(current_pid)
    {
        return None;
    }
    let usec = watchdog_usec?.parse::<u64>().ok().filter(|&v| v > 0)?;
    // Poll at ~1/6 of WatchdogSec (clamped to [250ms, 5s]) so even a static
    // screen needing one redraw probe sends WATCHDOG=1 well inside the timeout.
    let poll = Duration::from_micros((usec / 6).max(1));
    Some(poll.clamp(MIN_WATCHDOG_POLL, MAX_WATCHDOG_POLL))
}

struct FrameLiveness {
    last_presented: Option<u64>,
}

impl FrameLiveness {
    fn new(initial_frames: Option<u64>) -> Self {
        Self {
            last_presented: initial_frames,
        }
    }

    /// Evaluates one watchdog tick. Returns `true` when `WATCHDOG=1` should be
    /// sent, or invokes `request_redraw` and returns `false` when the display
    /// backend reports frames that have not yet advanced since the last ping.
    fn tick(&mut self, current_frames: Option<u64>, request_redraw: impl FnOnce()) -> bool {
        match current_frames {
            Some(current) => {
                if self.last_presented.is_none_or(|prev| current > prev) {
                    self.last_presented = Some(current);
                    true
                } else {
                    request_redraw();
                    false
                }
            }
            // Non-LinuxKMS backends do not expose KMS frame presentation counts;
            // firing this Slint main-loop timer still verifies UI loop liveness.
            None => true,
        }
    }
}

fn current_presented_frames() -> Option<u64> {
    #[cfg(all(target_os = "linux", feature = "pi-kiosk"))]
    {
        i_slint_backend_linuxkms::profiling::presented_frames()
    }
    #[cfg(not(all(target_os = "linux", feature = "pi-kiosk")))]
    {
        None
    }
}

pub(crate) fn install(window: &MainWindow) -> Option<WatchdogGuard> {
    let target = NotifyTarget::from_env()?;
    let watchdog_usec = std::env::var("WATCHDOG_USEC").ok();
    let watchdog_pid = std::env::var("WATCHDOG_PID").ok();
    let poll = watchdog_poll_interval(
        watchdog_usec.as_deref(),
        watchdog_pid.as_deref(),
        std::process::id(),
    );

    let ready_timer = Timer::default();
    {
        let ready_target = target.clone();
        ready_timer.start(TimerMode::SingleShot, Duration::ZERO, move || {
            if let Err(error) = ready_target.send("READY=1") {
                tracing::warn!(%error, "failed to send systemd READY=1 notification");
            }
        });
    }

    let watchdog_timer = poll.map(|interval| {
        let timer = Timer::default();
        let weak = window.as_weak();
        let liveness = Rc::new(RefCell::new(FrameLiveness::new(current_presented_frames())));
        timer.start(TimerMode::Repeated, interval, move || {
            let Some(window) = weak.upgrade() else {
                return;
            };
            let advanced = liveness.borrow_mut().tick(current_presented_frames(), || {
                window.window().request_redraw()
            });
            if advanced && let Err(error) = target.send("WATCHDOG=1") {
                tracing::warn!(%error, "failed to send systemd WATCHDOG=1 notification");
            }
        });
        timer
    });

    Some(WatchdogGuard {
        _ready_timer: ready_timer,
        _watchdog_timer: watchdog_timer,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watchdog_interval_validates_usec_and_pid() {
        assert_eq!(
            watchdog_poll_interval(Some("60000000"), None, 1234),
            Some(MAX_WATCHDOG_POLL)
        );
        assert_eq!(
            watchdog_poll_interval(Some("60000000"), Some("1234"), 1234),
            Some(MAX_WATCHDOG_POLL)
        );
        assert_eq!(
            watchdog_poll_interval(Some("60000000"), Some("9999"), 1234),
            None
        );
        assert_eq!(watchdog_poll_interval(Some("0"), None, 1234), None);
        assert_eq!(watchdog_poll_interval(None, None, 1234), None);
        assert_eq!(
            watchdog_poll_interval(Some("6000000"), None, 1234),
            Some(Duration::from_secs(1))
        );
    }

    #[test]
    fn frame_liveness_pings_only_when_frames_advance_and_probes_static_screens() {
        let mut liveness = FrameLiveness::new(Some(10));
        let mut redraws = 0u32;

        // Static screen: requests a redraw and withholds WATCHDOG=1.
        assert!(!liveness.tick(Some(10), || redraws += 1));
        assert_eq!(redraws, 1);

        // Wedged KMS (still 10 after redraw): keeps withholding WATCHDOG=1.
        assert!(!liveness.tick(Some(10), || redraws += 1));
        assert_eq!(redraws, 2);

        // Frame presents -> immediately pings WATCHDOG=1 without requesting another redraw.
        assert!(liveness.tick(Some(11), || redraws += 1));
        assert_eq!(redraws, 2);

        // Continuous 60 Hz animation pings every interval with zero extra redraws.
        assert!(liveness.tick(Some(311), || redraws += 1));
        assert_eq!(redraws, 2);

        // Non-KMS fallback pings whenever the main Slint event-loop timer fires.
        let mut desktop = FrameLiveness::new(None);
        assert!(desktop.tick(None, || redraws += 1));
        assert_eq!(redraws, 2);
    }

    #[cfg(unix)]
    #[test]
    fn notify_target_delivers_ready_and_watchdog_datagrams() {
        use std::os::unix::net::UnixDatagram;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notify.sock");
        let receiver = UnixDatagram::bind(&path).unwrap();
        receiver
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();

        let target = NotifyTarget::parse(path.to_str().unwrap()).unwrap();
        target.send("READY=1").unwrap();
        target.send("WATCHDOG=1").unwrap();

        let mut buf = [0u8; 64];
        let n1 = receiver.recv(&mut buf).unwrap();
        assert_eq!(&buf[..n1], b"READY=1");
        let n2 = receiver.recv(&mut buf).unwrap();
        assert_eq!(&buf[..n2], b"WATCHDOG=1");

        assert_eq!(NotifyTarget::parse(""), None);
        assert_eq!(NotifyTarget::parse("relative.sock"), None);
    }
}
