//! Recovers a stale kernel WireGuard tunnel (`spacewars-wg` / `wg-sw`) when
//! the hub's DDNS IP rotates or an upstream NAT mapping expires (#1281).
//!
//! NetworkManager 1.46.6 already schedules periodic DNS re-resolution after
//! 30 minutes and on DNS changes, while kernel WireGuard keeps sending packets
//! to its current numeric endpoint IP until refreshed. With
//! `persistent-keepalive=25`, a healthy peer rekeys roughly every two minutes;
//! if the latest handshake stops advancing for 5 minutes of monotonic uptime
//! while primary networking is up, a dedicated background worker re-resolves
//! the configured endpoint and reactivates `spacewars-wg` with bounded
//! exponential backoff, without blocking the network coordinator, disturbing
//! Wi-Fi/OTA policy, or rebooting the device.
use crate::network_controller::{Status, may_recover_wireguard};
use crate::network_observation::Observation;
use crate::network_policy::Clock;
use std::net::SocketAddr;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// NetworkManager connection ID provisioned by `yocto/scripts/wireguard.mjs`.
pub const PROFILE_ID: &str = "spacewars-wg";
/// Kernel WireGuard interface name provisioned by `yocto/scripts/wireguard.mjs`.
pub const INTERFACE_NAME: &str = "wg-sw";

/// Interval between routine WireGuard handshake checks.
const CHECK_MS: u64 = 30_000;
/// Maximum monotonic duration without a fresh handshake while primary
/// networking is up before triggering endpoint re-resolution and tunnel
/// reactivation (5 minutes).
const STALE_THRESHOLD_MS: u64 = 300_000;
/// Initial backoff after a recovery attempt (2 minutes), doubling up to 30 min.
const INITIAL_BACKOFF_MS: u64 = 120_000;
const MAX_BACKOFF_MS: u64 = 1_800_000;
const WORKER_POLL_INTERVAL: Duration = Duration::from_secs(2);

/// Read-only kernel WireGuard peer snapshot. Never stores secret key material.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WireGuardPeer {
    /// Unix epoch seconds of the latest WireGuard handshake (`0` = none yet).
    pub last_handshake_sec: u64,
    /// Currently configured kernel peer socket address, if known.
    pub current_endpoint: Option<SocketAddr>,
}

/// Stable identity of a saved `spacewars-wg` NetworkManager profile.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProfileIdentity {
    pub path: String,
    pub uuid: String,
}

/// Combined NetworkManager profile + kernel WireGuard interface snapshot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WireGuardStatus {
    /// Stable NetworkManager Settings profile path and UUID.
    pub profile: ProfileIdentity,
    /// ActiveConnection object path if `spacewars-wg` is currently `ACTIVATED`.
    pub active_connection: Option<String>,
    /// True while NetworkManager is actively activating or deactivating `spacewars-wg`.
    pub activating: bool,
    /// Public endpoint string from the saved profile (e.g. `"vpn.example.invalid:51820"`).
    pub configured_endpoint: String,
    /// Peers currently reported by kernel interface `wg-sw`.
    pub peers: Vec<WireGuardPeer>,
}

/// Distinguishes a definitively absent/ineligible profile from a transient
/// observation failure so transient D-Bus/Netlink errors preserve backoff.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WireGuardProbe {
    /// Eligible saved `spacewars-wg` profile (with keepalive > 0, never-default IPv4,
    /// and disabled IPv6) observed cleanly.
    Present(WireGuardStatus),
    /// Confirmed no eligible `spacewars-wg` profile is installed.
    Absent,
    /// Transient D-Bus or Netlink error; preserve existing timers and backoff.
    Unavailable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecoveryReason {
    /// Tunnel stayed active past the threshold with zero completed handshakes.
    NeverHandshaked,
    /// Tunnel's latest handshake timestamp stopped advancing past the threshold.
    HandshakeStale,
    /// A prior recovery deactivated or attempted to reactivate this profile and
    /// it has not yet reached a confirmed `ACTIVATED` state.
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
    pub profile: ProfileIdentity,
    pub active_connection: Option<String>,
    pub configured_endpoint: String,
    pub current_endpoint: Option<SocketAddr>,
    pub reason: RecoveryReason,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WireGuardRefresh {
    /// Endpoint resolved cleanly and NetworkManager accepted reactivation.
    /// Note: NetworkManager returns an ActiveConnection path asynchronously
    /// before activation finishes, so reactivation stays tracked until confirmed.
    Refreshed {
        resolved: Option<SocketAddr>,
        endpoint_changed: bool,
    },
    /// Hostname DNS resolution failed; tunnel was left untouched to avoid churn.
    DnsUnavailable,
    /// Deactivation was dispatched (succeeded or timed out ambiguously) and
    /// activation did not complete; subsequent retries must reactivate the profile.
    DeactivatedThenFailed,
    /// Preflight failed before contacting NetworkManager; retry at next check.
    NotSubmitted,
    /// NetworkManager refused deactivation or activation before deactivating.
    Rejected,
}

/// Off-coordinator backend for WireGuard observation, DNS re-resolution, and refresh.
pub trait WireGuardBackend: Send + 'static {
    fn clock(&mut self) -> crate::Result<Clock>;
    fn observe(&mut self) -> crate::Result<WireGuardProbe>;
    fn resolve(&mut self, endpoint: &str) -> Option<Vec<SocketAddr>>;
    fn refresh(
        &mut self,
        expected: &Observation,
        action: &RecoveryAction,
        resolved: &[SocketAddr],
    ) -> crate::Result<WireGuardRefresh>;
}

/// Pure monotonic timing, eligibility, and backoff state machine for one boot.
#[derive(Debug, Default)]
pub struct WireGuardRecovery {
    boot_id: String,
    next_check_ms: u64,
    /// Last non-zero kernel `last_handshake_sec` observed on `wg-sw`.
    last_observed_handshake_sec: Option<u64>,
    /// Pure monotonic timestamp (ms) when `last_observed_handshake_sec` was first observed.
    handshake_observed_at_ms: Option<u64>,
    /// True after observing `last_handshake_sec == 0`, so any transition to a
    /// non-zero timestamp is recognized as a fresh handshake.
    saw_zero_handshake: bool,
    /// Monotonic timestamp (ms) when an active tunnel was first seen with zero handshakes.
    never_handshaked_since_ms: Option<u64>,
    /// Earliest monotonic timestamp (ms) allowed for the next recovery attempt.
    retry_at_ms: u64,
    attempts: u32,
    /// Profile identity whose reactivation was initiated by recovery and has not
    /// yet been observed in a confirmed `ACTIVATED` state (or definitively removed/replaced).
    pending_reactivation: Option<ProfileIdentity>,
    /// Last observed coordinator link-ineligibility counter so brief link drops
    /// or Setup holds between 30 s checks still restart the grace period.
    last_ineligible_seq: u64,
}

impl WireGuardRecovery {
    fn reset_for_boot(&mut self, boot_id: &str) {
        if self.boot_id != boot_id {
            *self = Self {
                boot_id: boot_id.to_string(),
                ..Self::default()
            };
        }
    }

    fn reset_handshake_window(&mut self) {
        self.last_observed_handshake_sec = None;
        self.handshake_observed_at_ms = None;
        self.saw_zero_handshake = false;
        self.never_handshaked_since_ms = None;
    }

    /// Processes coordinator link eligibility on every tick (or whenever the
    /// coordinator's `ineligible_seq` advances), independently of the 30-second
    /// WireGuard sampling gate.
    pub fn observe_link(&mut self, clock: &Clock, eligible: bool, ineligible_seq: u64) {
        self.reset_for_boot(&clock.boot_id);
        let disrupted = !eligible || ineligible_seq != self.last_ineligible_seq;
        self.last_ineligible_seq = ineligible_seq;
        if disrupted {
            self.reset_handshake_window();
            self.retry_at_ms = 0;
            self.attempts = 0;
        }
    }

    /// Whether to inspect WireGuard state now (every 30 seconds).
    pub fn check(&mut self, clock: &Clock) -> bool {
        self.reset_for_boot(&clock.boot_id);
        if clock.ms < self.next_check_ms {
            return false;
        }
        self.next_check_ms = clock.ms.saturating_add(CHECK_MS);
        true
    }

    /// Evaluates whether `spacewars-wg` needs endpoint re-resolution and reactivation.
    pub fn due(&mut self, clock: &Clock, probe: &WireGuardProbe) -> Option<RecoveryAction> {
        self.reset_for_boot(&clock.boot_id);
        let status = match probe {
            WireGuardProbe::Present(status) => status,
            WireGuardProbe::Absent => {
                // Profile definitively removed or ineligible: drop all tracking.
                self.reset_handshake_window();
                self.retry_at_ms = 0;
                self.attempts = 0;
                self.pending_reactivation = None;
                return None;
            }
            WireGuardProbe::Unavailable => {
                // Transient D-Bus/Netlink failure: preserve backoff, timers, and
                // any outstanding reactivation obligation.
                return None;
            }
        };

        // If the saved profile was replaced by a different path or UUID, drop
        // any reactivation obligation belonging to the previous profile.
        if self
            .pending_reactivation
            .as_ref()
            .is_some_and(|pending| pending != &status.profile)
        {
            self.pending_reactivation = None;
            self.reset_handshake_window();
            self.retry_at_ms = 0;
            self.attempts = 0;
        }

        if status.activating {
            return None;
        }

        if status.active_connection.is_none() {
            self.reset_handshake_window();
            if self.pending_reactivation.as_ref() == Some(&status.profile)
                && clock.ms >= self.retry_at_ms
            {
                return Some(RecoveryAction {
                    profile: status.profile.clone(),
                    active_connection: None,
                    configured_endpoint: status.configured_endpoint.clone(),
                    current_endpoint: None,
                    reason: RecoveryReason::ReactivateMissing,
                });
            }
            return None;
        }

        // Confirmed `ACTIVATED` state satisfies any pending reactivation for this profile.
        if self.pending_reactivation.as_ref() == Some(&status.profile) {
            self.pending_reactivation = None;
        }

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
                // Always anchor to pure monotonic uptime (never wall-clock delta)
                // so NTP forward/backward steps before or after the first sample
                // can never trigger false-positive recovery.
                self.handshake_observed_at_ms = Some(clock.ms);
                if transitioned_fresh {
                    self.attempts = 0;
                    self.retry_at_ms = 0;
                }
                return None;
            }

            let observed_at = self.handshake_observed_at_ms.unwrap_or(clock.ms);
            if clock.ms.saturating_sub(observed_at) >= STALE_THRESHOLD_MS
                && clock.ms >= self.retry_at_ms
            {
                return Some(RecoveryAction {
                    profile: status.profile.clone(),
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
                    profile: status.profile.clone(),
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
                profile: status.profile.clone(),
                active_connection: status.active_connection.clone(),
                configured_endpoint: status.configured_endpoint.clone(),
                current_endpoint,
                reason: RecoveryReason::NeverHandshaked,
            });
        }
        None
    }

    /// Records a recovery attempt outcome and advances bounded exponential
    /// backoff (2m, 4m, 8m, 16m, then 30m). Never clears an existing
    /// `pending_reactivation` on retry failure (DNS failure, rejection, error).
    pub fn attempted(
        &mut self,
        clock: &Clock,
        action: &RecoveryAction,
        outcome: &crate::Result<WireGuardRefresh>,
    ) {
        self.attempts = self.attempts.saturating_add(1);
        let shift = self.attempts.saturating_sub(1).min(4);
        let delay = (INITIAL_BACKOFF_MS << shift).min(MAX_BACKOFF_MS);
        self.retry_at_ms = clock.ms.saturating_add(delay);
        self.never_handshaked_since_ms = Some(clock.ms);

        // Set (and retain) reactivation tracking whenever deactivation was
        // dispatched or NetworkManager accepted asynchronous activation,
        // because NM 1.46.6 disables autoconnect after explicit deactivation
        // and returns before activation finishes.
        match outcome {
            Ok(WireGuardRefresh::Refreshed { .. } | WireGuardRefresh::DeactivatedThenFailed) => {
                self.pending_reactivation = Some(action.profile.clone());
            }
            Ok(WireGuardRefresh::DnsUnavailable | WireGuardRefresh::Rejected) | Err(_) => {
                // Retain any existing pending_reactivation rather than dropping it.
            }
            Ok(WireGuardRefresh::NotSubmitted) => {}
        }
    }

    /// Recovery attempts since the last fresh handshake or link reset.
    pub fn attempts(&self) -> u32 {
        self.attempts
    }

    #[cfg(test)]
    pub(crate) fn pending_reactivation(&self) -> Option<&ProfileIdentity> {
        self.pending_reactivation.as_ref()
    }
}

/// Drives `WireGuardRecovery` against a `WireGuardBackend`, re-checking
/// coordinator authorization after potentially slow inspection/DNS work.
pub struct WireGuardRunner<W: WireGuardBackend> {
    backend: W,
    recovery: WireGuardRecovery,
}

impl<W: WireGuardBackend> WireGuardRunner<W> {
    pub fn new(backend: W) -> Self {
        Self {
            backend,
            recovery: WireGuardRecovery::default(),
        }
    }

    /// Runs one tick of WireGuard supervision. `recheck_authorized` returns a
    /// fresh `Observation` right before mutating NetworkManager only if no
    /// link drop, Setup hold, or stop occurred while observing/resolving DNS.
    pub fn step(
        &mut self,
        status: &Status,
        ineligible_seq: u64,
        recheck_authorized: impl Fn() -> Option<Observation>,
    ) -> crate::Result<()> {
        let clock = self.backend.clock()?;
        let eligible = may_recover_wireguard(status);
        self.recovery.observe_link(&clock, eligible, ineligible_seq);
        if !eligible || !self.recovery.check(&clock) {
            return Ok(());
        }
        let probe = match self.backend.observe() {
            Ok(probe) => probe,
            Err(error) => {
                tracing::debug!(%error, "could not inspect WireGuard handshake state");
                WireGuardProbe::Unavailable
            }
        };
        let Some(action) = self.recovery.due(&clock, &probe) else {
            return Ok(());
        };
        let Some(resolved) = self.backend.resolve(&action.configured_endpoint) else {
            let outcome = Ok(WireGuardRefresh::DnsUnavailable);
            self.recovery.attempted(&clock, &action, &outcome);
            tracing::warn!(
                reason = action.reason.as_str(),
                attempt = self.recovery.attempts(),
                "WireGuard endpoint DNS resolution unavailable; keeping tunnel active and backing off"
            );
            return Ok(());
        };
        let Some(fresh_radio) = recheck_authorized() else {
            return Ok(());
        };
        let outcome = self.backend.refresh(&fresh_radio, &action, &resolved);
        if matches!(outcome, Ok(WireGuardRefresh::NotSubmitted)) {
            return Ok(());
        }
        self.recovery.attempted(&clock, &action, &outcome);
        let attempt = self.recovery.attempts();
        let reason = action.reason.as_str();
        match outcome {
            Ok(WireGuardRefresh::Refreshed {
                resolved,
                endpoint_changed,
            }) => tracing::warn!(
                reason,
                attempt,
                endpoint_changed,
                resolved = resolved
                    .map(|addr| addr.to_string())
                    .as_deref()
                    .unwrap_or("none"),
                "NetworkManager accepted WireGuard tunnel reactivation after stale handshake"
            ),
            Ok(WireGuardRefresh::DnsUnavailable) => tracing::warn!(
                reason,
                attempt,
                "WireGuard endpoint DNS resolution unavailable; keeping tunnel active and backing off"
            ),
            Ok(WireGuardRefresh::DeactivatedThenFailed) => tracing::warn!(
                reason,
                attempt,
                "WireGuard tunnel deactivation did not complete reactivation; will retry"
            ),
            Ok(WireGuardRefresh::Rejected) => tracing::warn!(
                reason,
                attempt,
                "NetworkManager refused to refresh WireGuard tunnel"
            ),
            Ok(WireGuardRefresh::NotSubmitted) => {}
            Err(error) => tracing::warn!(
                reason,
                attempt,
                %error,
                "failed to refresh WireGuard tunnel"
            ),
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn recovery(&self) -> &WireGuardRecovery {
        &self.recovery
    }
}

struct SharedWorkerState {
    latest_status: Option<Status>,
    ineligible_seq: u64,
    status_seq: u64,
    stop: bool,
}

/// Non-blocking handle held by the network coordinator. Updating it takes
/// microseconds and never blocks `Watch` publication or OTA route checks.
pub(crate) struct WireGuardWorker {
    shared: Arc<(Mutex<SharedWorkerState>, Condvar)>,
    thread: Option<JoinHandle<()>>,
}

/// Cloneable non-blocking notifier handed to the coordinator loop.
#[derive(Clone)]
pub(crate) struct WireGuardNotifier {
    shared: Arc<(Mutex<SharedWorkerState>, Condvar)>,
}

impl WireGuardNotifier {
    /// Publishes the latest coordinator status without blocking. Increments
    /// `ineligible_seq` whenever primary networking drops or Setup/checkpoints
    /// become active, even between 30-second WireGuard probes.
    pub(crate) fn notify(&self, status: Option<&Status>) {
        let (lock, cvar) = &*self.shared;
        let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
        let eligible = status.is_some_and(may_recover_wireguard);
        if !eligible {
            state.ineligible_seq = state.ineligible_seq.saturating_add(1);
        }
        state.latest_status = status.cloned();
        state.status_seq = state.status_seq.saturating_add(1);
        cvar.notify_one();
    }
}

impl WireGuardWorker {
    pub(crate) fn spawn(backend: Box<dyn WireGuardBackend>) -> Self {
        let shared = Arc::new((
            Mutex::new(SharedWorkerState {
                latest_status: None,
                ineligible_seq: 0,
                status_seq: 0,
                stop: false,
            }),
            Condvar::new(),
        ));
        let worker_shared = Arc::clone(&shared);
        let thread = thread::Builder::new()
            .name("wg-recovery".into())
            .spawn(move || worker_loop(worker_shared, BoxedBackend(backend)))
            .ok();
        Self { shared, thread }
    }

    pub(crate) fn notifier(&self) -> WireGuardNotifier {
        WireGuardNotifier {
            shared: Arc::clone(&self.shared),
        }
    }
}

impl Drop for WireGuardWorker {
    fn drop(&mut self) {
        {
            let (lock, cvar) = &*self.shared;
            let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
            state.stop = true;
            cvar.notify_all();
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

struct BoxedBackend(Box<dyn WireGuardBackend>);
impl WireGuardBackend for BoxedBackend {
    fn clock(&mut self) -> crate::Result<Clock> {
        self.0.clock()
    }
    fn observe(&mut self) -> crate::Result<WireGuardProbe> {
        self.0.observe()
    }
    fn resolve(&mut self, endpoint: &str) -> Option<Vec<SocketAddr>> {
        self.0.resolve(endpoint)
    }
    fn refresh(
        &mut self,
        expected: &Observation,
        action: &RecoveryAction,
        resolved: &[SocketAddr],
    ) -> crate::Result<WireGuardRefresh> {
        self.0.refresh(expected, action, resolved)
    }
}

fn worker_loop(shared: Arc<(Mutex<SharedWorkerState>, Condvar)>, backend: BoxedBackend) {
    let mut runner = WireGuardRunner::new(backend);
    let mut last_status_seq = 0u64;
    loop {
        let (status, ineligible_seq) = {
            let (lock, cvar) = &*shared;
            let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            while !guard.stop && guard.status_seq == last_status_seq {
                let (next, timeout) = cvar
                    .wait_timeout(guard, WORKER_POLL_INTERVAL)
                    .unwrap_or_else(|e| e.into_inner());
                guard = next;
                if timeout.timed_out() {
                    break;
                }
            }
            if guard.stop {
                return;
            }
            last_status_seq = guard.status_seq;
            (guard.latest_status.clone(), guard.ineligible_seq)
        };
        let Some(status) = status else {
            continue;
        };
        let start_ineligible = ineligible_seq;
        let _ = runner.step(&status, start_ineligible, || {
            let (lock, _) = &*shared;
            let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            if guard.stop || guard.ineligible_seq != start_ineligible {
                return None;
            }
            let current = guard.latest_status.as_ref()?;
            if !may_recover_wireguard(current) {
                return None;
            }
            current.actual.clone()
        });
    }
}

#[cfg(test)]
#[path = "network_wireguard_tests.rs"]
mod tests;
