//! Recovers a stale kernel WireGuard tunnel (`spacewars-wg` / `wg-sw`) when
//! the hub's DDNS IP rotates or an upstream NAT mapping expires (#1281).
//!
//! Linux kernel WireGuard resolves a DNS endpoint only once when NetworkManager
//! activates the profile. With `persistent-keepalive=25`, a healthy peer rekeys
//! roughly every two minutes; if the latest handshake stops advancing past the
//! stale threshold while Wi-Fi or Ethernet is up, the coordinator re-resolves
//! the configured endpoint and reactivates `spacewars-wg` with bounded
//! exponential backoff, without rebooting or disturbing Wi-Fi/OTA policy.
use crate::network_policy::Clock;
use std::net::SocketAddr;

/// NetworkManager connection ID provisioned by `yocto/scripts/wireguard.mjs`.
pub const PROFILE_ID: &str = "spacewars-wg";
/// Kernel WireGuard interface name provisioned by `yocto/scripts/wireguard.mjs`.
pub const INTERFACE_NAME: &str = "wg-sw";

/// Interval between routine WireGuard handshake checks.
const CHECK_MS: u64 = 30_000;
/// Maximum age without a fresh handshake while primary networking is up before
/// triggering endpoint re-resolution and tunnel reactivation (5 minutes).
const STALE_THRESHOLD_MS: u64 = 300_000;
const STALE_THRESHOLD_SECS: u64 = STALE_THRESHOLD_MS / 1000;
/// Initial backoff after a recovery attempt (2 minutes), doubling up to 30 min.
const INITIAL_BACKOFF_MS: u64 = 120_000;
const MAX_BACKOFF_MS: u64 = 1_800_000;

/// Read-only kernel WireGuard peer snapshot. Never stores key material.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WireGuardPeer {
    /// Unix epoch seconds of the latest WireGuard handshake (`0` = none yet).
    pub last_handshake_sec: u64,
    /// Currently configured kernel peer socket address, if known.
    pub current_endpoint: Option<SocketAddr>,
}

/// Combined NetworkManager profile + kernel WireGuard interface snapshot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WireGuardStatus {
    /// NetworkManager Settings profile object path (`/org/freedesktop/NetworkManager/Settings/<n>`).
    pub profile_path: String,
    /// ActiveConnection object path if `spacewars-wg` is currently active.
    pub active_connection: Option<String>,
    /// True while NetworkManager is actively bringing `spacewars-wg` up.
    pub activating: bool,
    /// Public endpoint string from the saved profile (e.g. `"vpn.example.invalid:51820"`).
    pub configured_endpoint: Option<String>,
    /// Peers currently reported by kernel interface `wg-sw`.
    pub peers: Vec<WireGuardPeer>,
    /// Wall-clock Unix epoch seconds observed alongside the kernel peer dump.
    pub wall_clock_sec: Option<u64>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecoveryReason {
    /// Tunnel stayed active past the threshold with zero completed handshakes.
    NeverHandshaked,
    /// Tunnel's latest handshake timestamp stopped advancing past the threshold.
    HandshakeStale,
    /// A previous recovery deactivated the tunnel and activation did not complete.
    ReactivateMissing,
}

impl RecoveryReason {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NeverHandshaked => "never-handshaked",
            Self::HandshakeStale => "handshake-stale",
            Self::ReactivateMissing => "reactivate-missing",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecoveryAction {
    pub profile_path: String,
    pub active_connection: Option<String>,
    pub configured_endpoint: Option<String>,
    pub current_endpoint: Option<SocketAddr>,
    pub reason: RecoveryReason,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WireGuardRefresh {
    /// Endpoint resolved cleanly and NetworkManager accepted reactivation.
    Refreshed {
        resolved: Option<SocketAddr>,
        endpoint_changed: bool,
    },
    /// Hostname DNS resolution failed; tunnel was left untouched to avoid churn.
    DnsUnavailable,
    /// Deactivation succeeded, but reactivation failed; retry must bring it back up.
    DeactivatedThenFailed,
    /// Preflight failed before contacting NetworkManager; retry at next check.
    NotSubmitted,
    /// NetworkManager refused deactivation or activation.
    Rejected,
}

/// Monotonic timing and backoff state for one boot.
#[derive(Debug, Default)]
pub struct WireGuardRecovery {
    boot_id: String,
    next_check_ms: u64,
    /// Last non-zero kernel `last_handshake_sec` observed on `wg-sw`.
    last_observed_handshake_sec: Option<u64>,
    /// Monotonic timestamp (ms) when `last_observed_handshake_sec` was established.
    handshake_observed_at_ms: Option<u64>,
    /// True after observing `last_handshake_sec == 0`, so any transition to a
    /// non-zero timestamp is recognized as a fresh handshake even under clock skew.
    saw_zero_handshake: bool,
    /// Monotonic timestamp (ms) when an active tunnel was first seen with zero handshakes.
    never_handshaked_since_ms: Option<u64>,
    /// Earliest monotonic timestamp (ms) allowed for the next recovery attempt.
    retry_at_ms: u64,
    attempts: u32,
    /// Set when a recovery attempt deactivated `spacewars-wg` and failed to bring
    /// it back up, ensuring subsequent retries still reactivate the profile.
    expecting_reactivation: bool,
}

impl WireGuardRecovery {
    /// Whether to inspect WireGuard state on this coordinator tick.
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

    /// Evaluates whether `spacewars-wg` needs endpoint re-resolution and reactivation.
    /// `status` is `None` when primary networking is down, Network Setup holds are
    /// active, or no saved `spacewars-wg` profile is enrolled.
    pub fn due(
        &mut self,
        clock: &Clock,
        status: Option<&WireGuardStatus>,
    ) -> Option<RecoveryAction> {
        let Some(status) = status else {
            // Link down, Setup in use, or profile absent: restart grace and backoff
            // so a newly connected network gets a clean first window.
            self.last_observed_handshake_sec = None;
            self.handshake_observed_at_ms = None;
            self.saw_zero_handshake = false;
            self.never_handshaked_since_ms = None;
            self.retry_at_ms = 0;
            self.attempts = 0;
            return None;
        };

        if status.activating {
            return None;
        }

        if status.active_connection.is_none() {
            self.last_observed_handshake_sec = None;
            self.handshake_observed_at_ms = None;
            self.saw_zero_handshake = false;
            self.never_handshaked_since_ms = None;
            if self.expecting_reactivation && clock.ms >= self.retry_at_ms {
                return Some(RecoveryAction {
                    profile_path: status.profile_path.clone(),
                    active_connection: None,
                    configured_endpoint: status.configured_endpoint.clone(),
                    current_endpoint: None,
                    reason: RecoveryReason::ReactivateMissing,
                });
            }
            return None;
        }

        // Profile is active again; any prior reactivation obligation is satisfied.
        self.expecting_reactivation = false;

        let current_endpoint = status.peers.iter().find_map(|peer| peer.current_endpoint);
        let latest_handshake = status
            .peers
            .iter()
            .map(|peer| peer.last_handshake_sec)
            .max()
            .unwrap_or(0);

        if latest_handshake > 0 {
            self.never_handshaked_since_ms = None;
            if self.last_observed_handshake_sec != Some(latest_handshake) {
                let transitioned_fresh =
                    self.last_observed_handshake_sec.is_some() || self.saw_zero_handshake;
                self.saw_zero_handshake = false;
                self.last_observed_handshake_sec = Some(latest_handshake);

                if transitioned_fresh {
                    self.handshake_observed_at_ms = Some(clock.ms);
                    self.attempts = 0;
                    self.retry_at_ms = 0;
                    return None;
                }

                // First observation with a pre-existing handshake: use wall clock
                // when plausible to detect already-stale tunnels after a daemon restart.
                if let Some(wall_sec) = status.wall_clock_sec
                    && wall_sec >= latest_handshake
                {
                    let age_secs = wall_sec - latest_handshake;
                    if age_secs < STALE_THRESHOLD_SECS {
                        self.handshake_observed_at_ms =
                            Some(clock.ms.saturating_sub(age_secs.saturating_mul(1000)));
                        self.attempts = 0;
                        self.retry_at_ms = 0;
                        return None;
                    }
                    self.handshake_observed_at_ms =
                        Some(clock.ms.saturating_sub(STALE_THRESHOLD_MS));
                } else {
                    // Wall clock unavailable or behind the kernel handshake (e.g. Pi 4
                    // before NTP sync); start the monotonic watch cleanly from now.
                    self.handshake_observed_at_ms = Some(clock.ms);
                    return None;
                }
            }

            let observed_at = self.handshake_observed_at_ms.unwrap_or(clock.ms);
            if clock.ms.saturating_sub(observed_at) >= STALE_THRESHOLD_MS
                && clock.ms >= self.retry_at_ms
            {
                return Some(RecoveryAction {
                    profile_path: status.profile_path.clone(),
                    active_connection: status.active_connection.clone(),
                    configured_endpoint: status.configured_endpoint.clone(),
                    current_endpoint,
                    reason: RecoveryReason::HandshakeStale,
                });
            }
            return None;
        }

        // Active tunnel with zero completed handshakes.
        self.last_observed_handshake_sec = None;
        self.handshake_observed_at_ms = None;
        self.saw_zero_handshake = true;

        if self.attempts == 0 {
            let since = *self.never_handshaked_since_ms.get_or_insert(clock.ms);
            if clock.ms.saturating_sub(since) >= STALE_THRESHOLD_MS && clock.ms >= self.retry_at_ms
            {
                return Some(RecoveryAction {
                    profile_path: status.profile_path.clone(),
                    active_connection: status.active_connection.clone(),
                    configured_endpoint: status.configured_endpoint.clone(),
                    current_endpoint,
                    reason: RecoveryReason::NeverHandshaked,
                });
            }
            return None;
        }

        if clock.ms >= self.retry_at_ms {
            return Some(RecoveryAction {
                profile_path: status.profile_path.clone(),
                active_connection: status.active_connection.clone(),
                configured_endpoint: status.configured_endpoint.clone(),
                current_endpoint,
                reason: RecoveryReason::NeverHandshaked,
            });
        }
        None
    }

    /// Records a completed recovery attempt and advances bounded exponential
    /// backoff (2m, 4m, 8m, 16m, then 30m).
    pub fn attempted(&mut self, clock: &Clock, expecting_reactivation: bool) {
        self.attempts = self.attempts.saturating_add(1);
        let shift = self.attempts.saturating_sub(1).min(4);
        let delay = (INITIAL_BACKOFF_MS << shift).min(MAX_BACKOFF_MS);
        self.retry_at_ms = clock.ms.saturating_add(delay);
        self.never_handshaked_since_ms = Some(clock.ms);
        self.expecting_reactivation = expecting_reactivation;
    }

    /// Recovery attempts since the last fresh handshake or link reset.
    pub fn attempts(&self) -> u32 {
        self.attempts
    }
}

#[cfg(test)]
#[path = "network_wireguard_tests.rs"]
mod tests;
