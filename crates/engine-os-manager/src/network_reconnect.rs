//! Restarts Wi-Fi's automatic connection when NetworkManager stops trying.
//!
//! When an association fails, NetworkManager asks a secret agent for a new
//! password. A kiosk has none, so the activation ends `no-secrets` and NM stops
//! auto-activating that profile until something activates it explicitly
//! ([#908](https://github.com/aortez/space-wars/issues/908)). The coordinator
//! then activates a saved automatic profile in range itself, after a grace
//! period and with backoff. It never changes a profile, the radio or the
//! device's own autoconnect setting.
use crate::network_policy::Clock;

/// NetworkManager's device states (`NMDeviceState`) that this check tells apart.
pub const DISCONNECTED: u32 = 30;
pub const ACTIVATED: u32 = 100;

/// Reads of the Wi-Fi device are this far apart.
const CHECK_MS: u64 = 10_000;
/// NetworkManager auto-activates within seconds of a saved network coming
/// into range, so Wi-Fi left disconnected this long means it stopped trying.
const GRACE_MS: u64 = 60_000;
/// Retries back off from two minutes to this.
const MAX_RETRY_MS: u64 = 600_000;

/// The only managed Wi-Fi device, as one check reads it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Wifi {
    pub device: String,
    pub state: u32,
    /// The device's own autoconnect. NetworkManager clears it when someone
    /// disconnects the device by hand.
    pub autoconnect: bool,
    /// Saved automatic infrastructure profiles that NetworkManager lists as
    /// available on the device, best first. Read only while it's disconnected.
    pub candidates: Vec<Candidate>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Candidate {
    pub path: String,
    pub uuid: String,
    pub priority: i32,
    /// When the profile last connected, in seconds since the epoch.
    pub timestamp: u64,
}

/// Orders candidates as NetworkManager's autoconnect does: the higher
/// `autoconnect-priority` first, then the most recently connected.
pub fn rank(candidates: &mut [Candidate]) {
    candidates.sort_by(|a, b| {
        b.priority
            .cmp(&a.priority)
            .then(b.timestamp.cmp(&a.timestamp))
            .then(a.path.cmp(&b.path))
    });
}

/// Timing for one boot. A restarted service starts a new grace period.
#[derive(Debug, Default)]
pub struct Reconnect {
    boot_id: String,
    next_check_ms: u64,
    /// When the device was first seen disconnected with a candidate in range.
    down_since_ms: Option<u64>,
    retry_ms: u64,
    attempts: u32,
}

impl Reconnect {
    /// Whether to read the device now.
    pub fn check(&mut self, clock: &Clock) -> bool {
        if self.boot_id != clock.boot_id {
            *self = Self {
                boot_id: clock.boot_id.clone(),
                ..Self::default()
            };
        }
        if clock.ms < self.next_check_ms {
            return false;
        }
        self.next_check_ms = clock.ms.saturating_add(CHECK_MS);
        true
    }

    /// The profile to activate now, if any. `wifi` is None when the check
    /// isn't allowed or the device couldn't be read, which restarts the grace.
    pub fn due<'a>(&mut self, clock: &Clock, wifi: Option<&'a Wifi>) -> Option<&'a Candidate> {
        let Some(wifi) = wifi else {
            self.down_since_ms = None;
            return None;
        };
        if wifi.state == ACTIVATED {
            self.down_since_ms = None;
            self.retry_ms = 0;
            self.attempts = 0;
            return None;
        }
        if wifi.state != DISCONNECTED || !wifi.autoconnect || wifi.candidates.is_empty() {
            self.down_since_ms = None;
            return None;
        }
        let since = *self.down_since_ms.get_or_insert(clock.ms);
        if clock.ms < since.saturating_add(GRACE_MS) || clock.ms < self.retry_ms {
            return None;
        }
        // Take turns, so a network that keeps failing can't starve another.
        let turn = usize::try_from(self.attempts).unwrap_or(0) % wifi.candidates.len();
        wifi.candidates.get(turn)
    }

    /// Backs off after a request reached NetworkManager, whatever its answer:
    /// two, four and eight minutes, then every ten.
    pub fn attempted(&mut self, clock: &Clock) {
        self.attempts = self.attempts.saturating_add(1);
        let delay = (GRACE_MS << self.attempts.min(4)).min(MAX_RETRY_MS);
        self.retry_ms = clock.ms.saturating_add(delay);
        self.down_since_ms = None;
    }

    /// Requests since Wi-Fi last connected.
    pub fn attempts(&self) -> u32 {
        self.attempts
    }
}

#[cfg(test)]
#[path = "network_reconnect_tests.rs"]
mod tests;
