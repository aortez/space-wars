//! Serialized Wi-Fi control. One coordinator owns this value; requests queue
//! behind a radio command and are acknowledged only after a fresh readback.
use crate::network_observation::Observation;
use crate::network_policy::{
    self, Activity, Caller, Clock, DownloadReservation, HoldKind, HoldToken, Intent, NetworkPolicy,
    Policy,
};
use crate::network_radio_state::{Pending, Phase, RadioState, Witness};
use crate::network_reconnect::{Reconnect, Wifi};
use crate::network_wireguard::{
    RecoveryAction, WireGuardRecovery, WireGuardRefresh, WireGuardStatus,
};
use crate::{Error, Result};
use serde::Serialize;
use std::path::Path;
use std::time::Duration;

pub use crate::network_radio_state::Suspension;

/// The monitor's deadline ends a readback wait; this only caps one call.
const READBACK_POLL: Duration = Duration::from_millis(100);
const READBACK_POLLS: usize = 50;

pub struct Snapshot {
    pub clock: Clock,
    pub radio: Observation,
    pub activity: Activity,
    /// Latched continuous-monitor evidence, even if the current values match.
    pub change: Option<Suspension>,
    /// The monitor's single prepared target, while its original deadline is
    /// live. A reopened monitor has none, so a restart cannot extend a wait.
    pub expected: Option<bool>,
}

/// A successful D-Bus reply fences the request, but still requires readback.
/// Rejected is only for a command known not to have been submitted or applied.
/// Transport errors/timeouts after dispatch must return Err, never Rejected.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WriteResult {
    Returned,
    Rejected,
    /// Transport/preflight failed before dispatch. A later tick may retry.
    NotSubmitted,
}

/// OS adapters own clocks, observations and the admission/install locks. None
/// of these values may be filled from an untrusted client's request.
pub trait Backend {
    /// Held through the final snapshot, radio write and readback. This excludes
    /// new SSH admissions and installs, while snapshot accounts for live work.
    type ShutdownGuard;
    fn clock(&mut self) -> Result<Clock>;
    fn snapshot(&mut self) -> Result<Snapshot>;
    /// None means protection is busy or incomplete; it never permits shutdown.
    fn shutdown_guard(&mut self) -> Result<Option<Self::ShutdownGuard>>;
    /// Must target only WirelessEnabled on the observed unique bus owner, with
    /// a bounded deadline and a last comparison against expected before sending.
    fn set_wireless(&mut self, expected: &Observation, enabled: bool) -> Result<WriteResult>;
    /// Explicit user resume establishes a new continuous observation baseline.
    fn reconcile(&mut self) -> Result<()> {
        Ok(())
    }
    /// Spaces read-only observations while a returned command awaits readback.
    fn pause(&mut self, duration: Duration) {
        std::thread::sleep(duration);
    }
    /// Reads the only managed Wi-Fi device for the reconnect check. Never
    /// scans, connects or changes settings.
    fn wifi(&mut self) -> Result<Option<Wifi>> {
        Ok(None)
    }
    /// Must recheck the radio against `expected`, and that the device is still
    /// disconnected with its autoconnect on and `profile` available, then ask
    /// the observed unique bus owner to activate only that profile on that
    /// device, with a bounded deadline.
    fn activate(
        &mut self,
        _expected: &Observation,
        _wifi: &Wifi,
        _profile: &str,
    ) -> Result<WriteResult> {
        Ok(WriteResult::NotSubmitted)
    }
    /// Reads the saved `spacewars-wg` profile, active state, and kernel peer
    /// handshake timestamps. Reads no secrets and mutates nothing.
    fn wireguard(&mut self) -> Result<Option<WireGuardStatus>> {
        Ok(None)
    }
    /// Re-resolves the configured WireGuard endpoint and reactivates
    /// `spacewars-wg` via NetworkManager without disturbing Wi-Fi or routes.
    fn refresh_wireguard(
        &mut self,
        _expected: &Observation,
        _action: &RecoveryAction,
    ) -> Result<WireGuardRefresh> {
        Ok(WireGuardRefresh::NotSubmitted)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Deferred {
    ObservationUnavailable,
    CoordinatorBusy,
    CoordinatorUnavailable,
    StorageUnavailable,
    ProtectionUnavailable,
    RadioUnavailable,
    Suspended,
    CommandUncertain,
    /// A returned command awaits readback within the monitor's deadline.
    ReadbackPending,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Transition {
    pub target_enabled: bool,
    pub method_returned: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Status {
    pub observed: Clock,
    pub policy: network_policy::Status,
    pub actual: Option<Observation>,
    pub activity: Option<Activity>,
    pub owned_off: bool,
    pub pending: Option<Transition>,
    pub suspended: Option<Suspension>,
    pub deferred: Option<Deferred>,
}

impl Status {
    /// Whether holds may use the radio as it is now. With partial offline off,
    /// the service changes the radio only to undo its own shutdown, so a
    /// suspension for a change it merely observed leaves nothing to protect.
    pub fn usable(&self) -> bool {
        if self.pending.is_some() {
            return false;
        }
        match (self.suspended, self.deferred) {
            (None, None) => true,
            (Some(suspension), Some(Deferred::Suspended)) => {
                suspension.observed() && !self.policy.policy.partial_offline && !self.owned_off
            }
            _ => false,
        }
    }
}

/// Admission permits an operation to start, without asserting Internet access
/// or a successful association with a particular access point.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Availability {
    WirelessReady,
    EthernetReady,
    /// Mode Off preserves OS radio state, including a disabled/blocked radio.
    /// The setup worker can still inspect and manage saved profiles normally.
    SetupProtected,
    /// Mode Off leaves connectivity to the OS; the deployment reservation
    /// protects later policy changes without claiming a working radio/link.
    DeploymentProtected,
    /// The root SSH helper may continue an already accepted TCP connection.
    /// This does not assert Wi-Fi readiness or change an independently off radio.
    SessionProtected,
}

#[derive(Debug, Serialize)]
pub struct Admission {
    pub availability: Availability,
    pub status: Status,
}

pub struct Controller<B: Backend> {
    policy: NetworkPolicy,
    access: crate::network_access::Access,
    backend: B,
    actual: Option<Observation>,
    observed_clock: Option<Clock>,
    activity: Option<Activity>,
    deferred: Option<Deferred>,
    reconnect: Reconnect,
    wireguard: WireGuardRecovery,
}

impl<B: Backend> Controller<B> {
    pub fn open(directory: &Path, mut backend: B) -> Result<Self> {
        let clock = backend.clock()?;
        let mut policy = NetworkPolicy::open(directory, clock.clone())?;
        let access = crate::network_access::Access::default();
        access.initialize(policy.radio(&clock)?.blocks_ssh(&clock.boot_id));
        policy.attach_access(access.clone());
        Ok(Self {
            policy,
            access,
            backend,
            actual: None,
            observed_clock: None,
            activity: None,
            deferred: None,
            reconnect: Reconnect::default(),
            wireguard: WireGuardRecovery::default(),
        })
    }

    #[cfg(test)]
    pub(crate) fn pause_save_at(
        &mut self,
        point: &'static str,
        entered: std::sync::mpsc::SyncSender<()>,
        resume: std::sync::mpsc::Receiver<()>,
    ) {
        self.policy.pause_save_at(point, entered, resume);
    }

    pub(crate) fn access(&self) -> crate::network_access::Access {
        self.access.clone()
    }

    pub(crate) fn ssh_blocked(&self) -> bool {
        self.policy.ssh_blocked()
    }

    /// Refresh actual state without requesting a radio change.
    pub fn status(&mut self) -> Result<Status> {
        self.refresh()?;
        self.report()
    }

    pub fn set_policy(&mut self, generation: u64, policy: Policy) -> Result<Status> {
        let clock = self.backend.clock()?;
        self.policy.set_policy(generation, policy, &clock)?;
        self.tick()
    }

    pub fn admit(
        &mut self,
        token: &HoldToken,
        caller: Caller,
        kind: HoldKind,
    ) -> Result<Admission> {
        let clock = self.backend.clock()?;
        self.policy.reserve(token, caller, kind, &clock)?;
        self.admission(token, caller)
    }

    pub fn renew(&mut self, token: &HoldToken, caller: Caller) -> Result<Admission> {
        let clock = self.backend.clock()?;
        self.policy.renew(token, caller, &clock)?;
        self.admission(token, caller)
    }

    pub fn admit_time(
        &mut self,
        token: &HoldToken,
        caller: Caller,
        deadline: &Clock,
        admission_deadline_ms: u64,
        mode_generation: Option<u64>,
        wireless_required: bool,
    ) -> Result<Admission> {
        let clock = self.backend.clock()?;
        self.policy.reserve_time(
            token,
            caller,
            &clock,
            deadline,
            admission_deadline_ms,
            mode_generation,
        )?;
        if wireless_required {
            self.policy.require_wireless(token, caller, &clock)?;
        }
        self.admission(token, caller)
    }

    pub fn require_wireless(&mut self, token: &HoldToken, caller: Caller) -> Result<Admission> {
        let clock = self.backend.clock()?;
        self.policy.require_wireless(token, caller, &clock)?;
        self.admission(token, caller)
    }

    pub fn admit_download(
        &mut self,
        token: &HoldToken,
        caller: Caller,
        request: &DownloadReservation,
    ) -> Result<Admission> {
        // Refresh without changing the radio. A stale Connected opportunity
        // cannot create a new automatic wake after the last connection ended.
        let snapshot = self.refresh()?;
        let clock = self.backend.clock()?;
        let connected = snapshot.as_ref().is_some_and(|s| {
            s.clock.boot_id == clock.boot_id
                && clock
                    .ms
                    .checked_sub(s.clock.ms)
                    .is_some_and(|age| age <= 5000)
                && (s.radio.ethernet_available || s.radio.wireless_available)
        });
        self.policy
            .reserve_download(token, caller, &clock, request, connected)?;
        self.admission(token, caller)
    }

    fn admission(&mut self, token: &HoldToken, caller: Caller) -> Result<Admission> {
        let status = self.tick()?;
        let clock = self.backend.clock()?;
        let kind = self.policy.held_kind(token, caller, &clock)?;
        let wireless_required = self.policy.requires_wireless(token, caller, &clock)?;
        if kind == HoldKind::Ssh {
            // The queued hold excludes future off decisions. Same-boot pending
            // writes and owned-off state still require reconciliation. A reboot
            // fences old commands, permitting SSH recovery while retaining their
            // saved fault and ownership until an explicit resume succeeds.
            if self.policy.radio(&clock)?.blocks_ssh(&clock.boot_id) {
                return Err(invalid("SSH protection awaits radio reconciliation"));
            }
            return Ok(Admission {
                availability: Availability::SessionProtected,
                status,
            });
        }
        if kind == HoldKind::Deployment
            && !status.policy.policy.partial_offline
            && status.pending.is_none()
            && !status.owned_off
        {
            return Ok(Admission {
                availability: Availability::DeploymentProtected,
                status,
            });
        }
        // Setup must remain usable to repair a profile conflict. A live hold
        // protects it while automatic toggles remain suspended; this does not
        // accept the changed baseline or forgive an uncertain radio command.
        let setup_conflict = kind == HoldKind::Setup
            && status.suspended == Some(Suspension::ProfilesChanged)
            && status.deferred == Some(Deferred::Suspended);
        if status.pending.is_some() || !(setup_conflict || status.usable()) {
            return Err(invalid(
                "network hold reserved but availability is not confirmed",
            ));
        }
        let radio = status
            .actual
            .as_ref()
            .ok_or_else(|| invalid("network state unavailable"))?;
        let wireless_ready = radio.networking_enabled
            && radio.wireless_enabled
            && radio.wireless_hardware_enabled
            && !radio.startup;
        let availability = if kind == HoldKind::Setup
            && !status.policy.policy.partial_offline
            && !status.owned_off
            && !wireless_ready
        {
            Availability::SetupProtected
        } else if any_network(kind) && !wireless_required && radio.ethernet_available {
            Availability::EthernetReady
        } else if wireless_ready {
            Availability::WirelessReady
        } else {
            return Err(invalid(
                "network hold reserved but the required radio is unavailable",
            ));
        };
        Ok(Admission {
            availability,
            status,
        })
    }

    pub fn release(&mut self, token: &HoldToken, caller: Caller) -> Result<Status> {
        let clock = self.backend.clock()?;
        self.policy.release(token, caller, &clock)?;
        self.tick()
    }

    /// Explicitly accept a new baseline after an external change. An ambiguous
    /// old request cannot be dismissed in the same boot: a late Set could still
    /// disconnect a newly admitted caller. A reboot fences that old request.
    pub fn resume(&mut self, generation: u64) -> Result<Status> {
        let clock = self.backend.clock()?;
        if self.policy.status(&clock)?.generation != generation {
            return Err(invalid("stale network policy generation"));
        }
        let mut state = self.policy.radio(&clock)?;
        if state.pending.as_ref().is_some_and(|pending| {
            pending.phase == Phase::Requested && pending.before.boot_id == clock.boot_id
        }) {
            return Err(invalid(
                "uncertain radio command requires a new boot before reconciliation",
            ));
        }
        self.backend.reconcile()?;
        let Some(snapshot) = self.snapshot()? else {
            return self.report();
        };
        if snapshot.change.is_some() {
            return Err(invalid("radio changed during reconciliation"));
        }
        // Keep responsibility for a policy-owned off state. Otherwise accepting
        // an externally disabled radio does not silently make it our off state.
        state.owned_off = !snapshot.radio.wireless_enabled
            && (state.owned_off || state.pending.as_ref().is_some_and(|p| !p.enabled));
        state.witness = Some(Witness::new(&snapshot.clock, &snapshot.radio));
        state.pending = None;
        let cleared = state.suspended.take();
        self.policy.save_radio(state, &snapshot.clock)?;
        if let Some(suspension) = cleared {
            tracing::warn!(?suspension, "owner resume cleared the network suspension");
        }
        self.policy.reset_quiet();
        self.tick()
    }

    pub fn tick(&mut self) -> Result<Status> {
        let Some(mut snapshot) = self.settle()? else {
            return self.report();
        };
        let Some(enabled) = self.desired(&snapshot)? else {
            return self.report();
        };
        if enabled == snapshot.radio.wireless_enabled {
            return self.report();
        }
        if !snapshot.radio.networking_enabled
            || !snapshot.radio.wireless_hardware_enabled
            || snapshot.radio.startup
            || snapshot.radio.checkpoint_count != 0
        {
            self.deferred = Some(Deferred::RadioUnavailable);
            return self.report();
        }
        // The guard stays in scope until readback or uncertainty is recorded.
        let _guard = if enabled {
            None
        } else {
            match self.backend.shutdown_guard() {
                Ok(Some(guard)) => Some(guard),
                Ok(None) | Err(_) => {
                    self.deferred = Some(Deferred::ProtectionUnavailable);
                    return self.report();
                }
            }
        };
        // An admission during the final observation (including a slow disk
        // integrity read) invalidates it even if the ten-second bridge expires.
        let admission_epoch = self.access.epoch();
        // Observations before obtaining protection cannot authorize this write.
        let Some(fresh) = self.refresh()? else {
            return self.report();
        };
        snapshot = fresh;
        if self.desired(&snapshot)? != Some(enabled)
            || snapshot.radio.wireless_enabled == enabled
            || !snapshot.radio.networking_enabled
            || !snapshot.radio.wireless_hardware_enabled
            || snapshot.radio.startup
            || snapshot.radio.checkpoint_count != 0
        {
            return self.report();
        }
        if !self.access.begin_radio(enabled, admission_epoch) {
            self.policy.reset_quiet();
            self.deferred = Some(Deferred::ProtectionUnavailable);
            return self.report();
        }
        let mut state = self.policy.radio(&snapshot.clock)?;
        state.pending = Some(Pending {
            before: Witness::new(&snapshot.clock, &snapshot.radio),
            enabled,
            phase: Phase::Requested,
        });
        self.policy.save_radio(state.clone(), &snapshot.clock)?;
        let outcome = self.backend.set_wireless(&snapshot.radio, enabled);
        let clock = self.backend.clock()?;
        match outcome {
            Ok(WriteResult::Returned) => {
                state.pending.as_mut().expect("saved transition").phase = Phase::Returned;
                self.policy.save_radio(state, &clock)?;
                self.settle()?;
            }
            Ok(WriteResult::Rejected) => {
                state.pending = None;
                state.suspended = Some(Suspension::CommandRejected);
                self.policy.save_radio(state, &clock)?;
                tracing::warn!(enabled, "radio command rejected; network control suspended");
                self.actual = None;
                self.deferred = Some(Deferred::Suspended);
            }
            Ok(WriteResult::NotSubmitted) => {
                state.pending = None;
                self.policy.save_radio(state, &clock)?;
                self.actual = None;
                self.deferred = Some(Deferred::ObservationUnavailable);
                self.policy.reset_quiet();
            }
            Err(error) => {
                state.suspended = Some(Suspension::CommandUncertain);
                self.policy.save_radio(state, &clock)?;
                tracing::warn!(
                    enabled,
                    %error,
                    "radio command outcome unknown; network control suspended"
                );
                self.actual = None;
                self.deferred = Some(Deferred::CommandUncertain);
            }
        }
        self.report()
    }

    /// Activates saved Wi-Fi when NetworkManager has stopped trying (#908).
    /// The coordinator calls this between ticks with the tick's status, never
    /// while a request waits for its reply. It never changes the radio.
    pub fn reconnect_wifi(&mut self, status: &Status) -> Result<()> {
        let clock = self.backend.clock()?;
        if !self.reconnect.check(&clock) {
            return Ok(());
        }
        let radio = status.actual.as_ref().filter(|_| may_reconnect(status));
        let wifi = match radio {
            Some(_) => self.backend.wifi().ok().flatten(),
            None => None,
        };
        let (Some(radio), Some(wifi)) = (radio, wifi) else {
            self.reconnect.due(&clock, None);
            return Ok(());
        };
        let Some(candidate) = self.reconnect.due(&clock, Some(&wifi)).cloned() else {
            return Ok(());
        };
        let outcome = self.backend.activate(radio, &wifi, &candidate.path);
        if matches!(outcome, Ok(WriteResult::NotSubmitted)) {
            return Ok(());
        }
        self.reconnect.attempted(&clock);
        let attempt = self.reconnect.attempts();
        match outcome {
            Ok(WriteResult::Returned) => tracing::info!(
                profile = %candidate.uuid,
                attempt,
                "activating saved Wi-Fi after NetworkManager stopped trying"
            ),
            Ok(_) => tracing::warn!(
                profile = %candidate.uuid,
                attempt,
                "NetworkManager refused to activate saved Wi-Fi"
            ),
            Err(error) => tracing::warn!(
                profile = %candidate.uuid,
                attempt,
                %error,
                "saved Wi-Fi activation outcome unknown"
            ),
        }
        Ok(())
    }

    /// Recovers a stale `spacewars-wg` tunnel when the hub's DDNS IP rotates
    /// or an upstream NAT mapping goes stale (#1281). Never reboots, never
    /// touches Wi-Fi profiles/radio, and stays idle while Network setup is open.
    pub fn recover_wireguard(&mut self, status: &Status) -> Result<()> {
        let clock = self.backend.clock()?;
        if !self.wireguard.check(&clock) {
            return Ok(());
        }
        let radio = status
            .actual
            .as_ref()
            .filter(|_| may_recover_wireguard(status));
        let wg = match radio {
            Some(_) => match self.backend.wireguard() {
                Ok(wg) => wg,
                Err(error) => {
                    tracing::debug!(%error, "could not inspect WireGuard handshake state");
                    None
                }
            },
            None => None,
        };
        let (Some(radio), Some(wg)) = (radio, wg) else {
            self.wireguard.due(&clock, None);
            return Ok(());
        };
        let Some(action) = self.wireguard.due(&clock, Some(&wg)) else {
            return Ok(());
        };
        let outcome = self.backend.refresh_wireguard(radio, &action);
        if matches!(outcome, Ok(WireGuardRefresh::NotSubmitted)) {
            return Ok(());
        }
        let expecting_reactivation = matches!(outcome, Ok(WireGuardRefresh::DeactivatedThenFailed));
        self.wireguard.attempted(&clock, expecting_reactivation);
        let attempt = self.wireguard.attempts();
        let reason = action.reason.as_str();
        match outcome {
            Ok(WireGuardRefresh::Refreshed {
                resolved,
                endpoint_changed,
            }) => tracing::info!(
                reason,
                attempt,
                endpoint_changed,
                resolved = resolved
                    .map(|addr| addr.to_string())
                    .as_deref()
                    .unwrap_or("none"),
                "refreshed WireGuard tunnel after stale handshake"
            ),
            Ok(WireGuardRefresh::DnsUnavailable) => tracing::warn!(
                reason,
                attempt,
                "WireGuard endpoint DNS resolution unavailable; keeping tunnel active and backing off"
            ),
            Ok(WireGuardRefresh::DeactivatedThenFailed) => tracing::warn!(
                reason,
                attempt,
                "deactivated WireGuard tunnel for refresh, but reactivation failed; will retry"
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

    fn snapshot(&mut self) -> Result<Option<Snapshot>> {
        self.actual = None;
        self.observed_clock = None;
        self.activity = None;
        self.deferred = None;
        let mut snapshot = match self.backend.snapshot() {
            Ok(snapshot) => snapshot,
            Err(_) => {
                let clock = self.backend.clock()?;
                self.policy.observe(Activity::default(), &clock)?;
                self.deferred = Some(Deferred::ObservationUnavailable);
                return Ok(None);
            }
        };
        // Checkpoints always come from the same coherent NetworkManager read.
        snapshot.activity.checkpoints = Some(snapshot.radio.checkpoint_count != 0);
        self.policy.observe(snapshot.activity, &snapshot.clock)?;
        self.actual = Some(snapshot.radio.clone());
        self.observed_clock = Some(snapshot.clock.clone());
        self.activity = Some(snapshot.activity);
        Ok(Some(snapshot))
    }

    /// Refresh, then keep observing while a returned command's readback is
    /// deferred. This never repeats Set; the monitor's deadline ends the wait.
    fn settle(&mut self) -> Result<Option<Snapshot>> {
        let mut snapshot = self.refresh()?;
        for _ in 0..READBACK_POLLS {
            if self.deferred != Some(Deferred::ReadbackPending) {
                break;
            }
            self.backend.pause(READBACK_POLL);
            snapshot = self.refresh()?;
        }
        Ok(snapshot)
    }

    fn refresh(&mut self) -> Result<Option<Snapshot>> {
        let Some(snapshot) = self.snapshot()? else {
            return Ok(None);
        };
        let mut state = self.policy.radio(&snapshot.clock)?;
        let previous = state.suspended;
        let observed = Witness::new(&snapshot.clock, &snapshot.radio);
        let mut awaiting = false;
        if state.suspended.is_none() {
            state.suspended = snapshot.change;
        }
        if let Some(pending) = &state.pending {
            if pending.phase == Phase::Requested {
                state.suspended = Some(Suspension::CommandUncertain);
            } else if state.suspended.is_none() {
                let mut expected = pending.before.clone();
                expected.wireless = pending.enabled;
                // A reply followed by a daemon/reboot change is not attribution.
                if expected == observed {
                    state.owned_off = !pending.enabled;
                    state.witness = Some(observed);
                    state.pending = None;
                } else if observed == pending.before
                    && snapshot.radio.wireless_hardware_enabled
                    && snapshot.expected == Some(pending.enabled)
                {
                    // NM can return from Set before its cached rfkill state is
                    // exported. Only the monitor's original, still-live
                    // transition defers an otherwise unchanged readback.
                    awaiting = true;
                } else {
                    state.suspended = Some(Suspension::ReadbackMismatch);
                }
            }
        } else if state.suspended.is_none() {
            state.suspended = state
                .witness
                .as_ref()
                .and_then(|old| old.conflict(&observed));
            if state.suspended.is_none() {
                // NetworkManager's settings counter restarts on a new boot.
                // This is a baseline, not proof profiles were unchanged offline.
                state.witness = Some(observed);
            }
        }
        self.policy.save_radio(state.clone(), &snapshot.clock)?;
        if previous.is_none()
            && let Some(suspension) = state.suspended
        {
            // Only an owner resume clears it, so this marks when it began.
            tracing::warn!(
                ?suspension,
                "network control suspended until an owner resume"
            );
        }
        self.deferred = if awaiting {
            Some(Deferred::ReadbackPending)
        } else if state.pending.is_some() {
            Some(Deferred::CommandUncertain)
        } else if state.suspended.is_some() {
            Some(Deferred::Suspended)
        } else {
            None
        };
        Ok(Some(snapshot))
    }

    fn desired(&mut self, snapshot: &Snapshot) -> Result<Option<bool>> {
        let state = self.policy.radio(&snapshot.clock)?;
        if state.pending.is_some() || state.suspended.is_some() {
            return Ok(None);
        }
        let status = self.policy.status(&snapshot.clock)?;
        if !status.policy.partial_offline {
            return Ok(state.owned_off.then_some(true));
        }
        if status.policy.stay_connected
            || self.access.protected()
            || status.holds.iter().any(|hold| {
                hold.expires_in_ms > 0
                    && (hold.wireless_required
                        || !any_network(hold.kind)
                        || !snapshot.radio.ethernet_available)
            })
        {
            return Ok(Some(true));
        }
        Ok((status.intent == Intent::MayDisable).then_some(false))
    }

    fn report(&mut self) -> Result<Status> {
        let clock = self.backend.clock()?;
        let state: RadioState = self.policy.radio(&clock)?;
        Ok(Status {
            observed: self.observed_clock.clone().unwrap_or_else(|| clock.clone()),
            policy: self.policy.status(&clock)?,
            actual: self.actual.clone(),
            activity: self.activity,
            owned_off: state.owned_off,
            pending: state.pending.map(|p| Transition {
                target_enabled: p.enabled,
                method_returned: p.phase == Phase::Returned,
            }),
            suspended: state.suspended,
            deferred: self.deferred,
        })
    }
}

/// The radio is on and settled, and Settings → Network isn't in use.
fn may_reconnect(status: &Status) -> bool {
    let radio = status.actual.as_ref().is_some_and(|radio| {
        radio.networking_enabled
            && radio.wireless_enabled
            && radio.wireless_hardware_enabled
            && !radio.startup
            && radio.checkpoint_count == 0
    });
    let settled = status.pending.is_none()
        && match (status.suspended, status.deferred) {
            (None, None) => true,
            (Some(suspension), Some(Deferred::Suspended)) => suspension.observed(),
            _ => false,
        };
    let setup = status
        .policy
        .holds
        .iter()
        .any(|hold| hold.kind == HoldKind::Setup && hold.expires_in_ms > 0);
    radio && settled && !setup
}

/// Primary networking is up and settled, and Settings → Network isn't in use.
fn may_recover_wireguard(status: &Status) -> bool {
    let link = status.actual.as_ref().is_some_and(|radio| {
        radio.networking_enabled
            && !radio.startup
            && radio.checkpoint_count == 0
            && ((radio.wireless_available && radio.wireless_enabled && !status.owned_off)
                || radio.ethernet_available)
    });
    let settled = status.pending.is_none()
        && match (status.suspended, status.deferred) {
            (None, None) => true,
            (Some(suspension), Some(Deferred::Suspended)) => suspension.observed(),
            _ => false,
        };
    let setup = status
        .policy
        .holds
        .iter()
        .any(|hold| hold.kind == HoldKind::Setup && hold.expires_in_ms > 0);
    link && settled && !setup
}

fn any_network(kind: HoldKind) -> bool {
    matches!(kind, HoldKind::TimeCheck | HoldKind::Download)
}

fn invalid(message: &str) -> Error {
    Error::Invalid(message.into())
}

#[cfg(test)]
#[path = "network_controller_tests.rs"]
mod tests;
