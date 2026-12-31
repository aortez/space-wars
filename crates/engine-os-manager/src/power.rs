//! Controlled device power transitions and bounded normal-boot crash-loop
//! recovery (#1282).
//!
//! Neither user-initiated Restart/Shut Down nor self-healing kiosk escalation
//! ever touches `/boot` or `/dev/watchdog0`, neither overwrites a non-empty
//! logind `RebootParameter`, and neither interrupts an active OTA installation,
//! an uncommitted OTA trial boot, or an active supervised bootstrap.
use crate::{Error, Result, linux, recovery_status, service};
use engine_ota::RecoveryStore;
use engine_ota::boot_linux::BootController;
use engine_ota::bootstrap::require_no_active_bootstrap;
use engine_ota::coordinator::RecoveryStage;
use engine_ota::install_lock::InstallLock;
use engine_ota::recovery::Phase;
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Private root-owned directory preserved across supervised bootstrap and
/// production record retirement (`crates/engine-ota/src/bootstrap_retire.rs`).
pub const RECOVERY_BREAKER_DIR: &str = "/data/spacewars-system/kiosk-recovery";
pub const RECOVERY_BREAKER_FILE: &str = "state.json";
const KIOSK_UNIT_NAME: &str = "spacewars-kiosk.service";
const TRYBOOT_PATH: &str = "/sys/firmware/devicetree/base/chosen/bootloader/tryboot";
const MAX_BREAKER_BYTES: u64 = 4096;
const BREAKER_SCHEMA: u32 = 1;
pub const MAX_REBOOTS_PER_HOUR: usize = 2;
pub const RATE_LIMIT_WINDOW_MS: u64 = 60 * 60 * 1000;
pub const RATE_LIMIT_WINDOW_US: u64 = 60 * 60 * 1_000_000;
const DBUS_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PowerAction {
    Restart,
    ShutDown,
}

impl PowerAction {
    pub fn as_str(self) -> &'static str {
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

    fn systemd_target(self) -> &'static str {
        match self {
            Self::Restart => "reboot.target",
            Self::ShutDown => "poweroff.target",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PowerResult {
    pub action: PowerAction,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PowerAccepted {
    pub schema: u32,
    pub power: PowerResult,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RebootRecord {
    boot_id: String,
    utc_us: Option<u64>,
    uptime_ms: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BreakerState {
    schema: u32,
    reboots: Vec<RebootRecord>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EscalationOutcome {
    RebootRequested { recent_reboots: usize },
    SkippedKioskNotExhausted,
    SkippedTrialBoot,
    SkippedOtaBusy,
    SkippedRecoveryActive,
    SkippedDuplicateBoot,
    SkippedRateLimited { recent_reboots: usize },
}

#[derive(Debug)]
enum LockError {
    Busy,
    Other(Error),
}

#[derive(Debug)]
enum PowerDispatchError {
    /// Rejected cleanly before PID 1 queued a power job (for example, a
    /// non-empty `RebootParameter`, unreachable bus, or explicit D-Bus
    /// `MethodError`). Safe to release `InstallLock` and allow retry.
    Definite(Error),
    /// Timed out or lost the D-Bus reply after `StartUnit` was dispatched.
    /// PID 1 may still be transitioning, so callers retain `InstallLock`
    /// through the shutdown handoff and treat the attempt conservatively.
    Uncertain(Error),
}

/// Abstract OS hooks so both user power controls and crash-loop escalation can
/// be exhaustively tested without touching D-Bus, `/boot`, or real reboots.
trait PowerHost {
    type Guard;

    fn boot_id(&self) -> Result<String>;
    fn uptime_ms(&self) -> Result<u64>;
    fn tryboot(&self) -> Result<bool>;
    fn try_acquire_install_lock(&self) -> std::result::Result<Self::Guard, LockError>;
    fn require_no_active_bootstrap(&self, lock: &Self::Guard) -> Result<()>;
    fn recovery_stage(&self, boot_id: &str, uptime_ms: u64) -> Option<RecoveryStage>;
    fn has_active_recovery_transaction(&self) -> Result<bool>;
    fn authorize_confirming_reboot(&self, lock: &Self::Guard) -> Result<()>;
    fn kiosk_start_limit_exhausted(&self) -> Result<bool>;
    fn trusted_utc_us(&self) -> Option<u64>;
    fn preflight_reboot_parameter_empty(&self) -> Result<()>;
    fn trigger_power(&self, action: PowerAction) -> std::result::Result<(), PowerDispatchError>;
}

struct LinuxPowerHost {
    tryboot_path: PathBuf,
    recovery_dir: PathBuf,
    status_socket: PathBuf,
}

impl Default for LinuxPowerHost {
    fn default() -> Self {
        Self {
            tryboot_path: PathBuf::from(TRYBOOT_PATH),
            recovery_dir: PathBuf::from(crate::recovery_service::RECOVERY_DIRECTORY),
            status_socket: PathBuf::from(crate::SOCKET_PATH),
        }
    }
}

impl PowerHost for LinuxPowerHost {
    type Guard = InstallLock;

    fn boot_id(&self) -> Result<String> {
        linux::boot_id()
    }

    fn uptime_ms(&self) -> Result<u64> {
        Ok(linux::clock_reading()?.boottime_us / 1000)
    }

    fn tryboot(&self) -> Result<bool> {
        read_tryboot_file(&self.tryboot_path)
    }

    fn try_acquire_install_lock(&self) -> std::result::Result<Self::Guard, LockError> {
        match InstallLock::acquire() {
            Ok(lock) => Ok(lock),
            Err(engine_ota::Error::Busy) => Err(LockError::Busy),
            Err(error) => Err(LockError::Other(error.into())),
        }
    }

    fn require_no_active_bootstrap(&self, lock: &Self::Guard) -> Result<()> {
        require_no_active_bootstrap(lock).map_err(Error::from)
    }

    fn recovery_stage(&self, boot_id: &str, uptime_ms: u64) -> Option<RecoveryStage> {
        recovery_status::read(boot_id, uptime_ms)
            .report
            .map(|report| report.progress.stage)
    }

    fn has_active_recovery_transaction(&self) -> Result<bool> {
        has_active_recovery_transaction_at(&self.recovery_dir)
    }

    fn authorize_confirming_reboot(&self, lock: &Self::Guard) -> Result<()> {
        let boot = BootController::open(lock)?;
        let store = RecoveryStore::open(&self.recovery_dir)?;
        boot.authorize_confirming_reboot(&store)
            .map_err(Error::from)
    }

    fn kiosk_start_limit_exhausted(&self) -> Result<bool> {
        futures_lite::future::block_on(futures_lite::future::or(
            query_kiosk_start_limit_exhausted(),
            async {
                async_io::Timer::after(DBUS_TIMEOUT).await;
                Err(Error::Invalid(
                    "timed out querying kiosk unit status from systemd".into(),
                ))
            },
        ))
    }

    fn trusted_utc_us(&self) -> Option<u64> {
        let status = service::read_status(&self.status_socket).ok()?;
        status.time.usable.then_some(status.time.utc_us).flatten()
    }

    fn preflight_reboot_parameter_empty(&self) -> Result<()> {
        futures_lite::future::block_on(futures_lite::future::or(
            check_reboot_parameter_empty(),
            async {
                async_io::Timer::after(DBUS_TIMEOUT).await;
                Err(Error::Invalid(
                    "timed out reading logind RebootParameter".into(),
                ))
            },
        ))
    }

    fn trigger_power(&self, action: PowerAction) -> std::result::Result<(), PowerDispatchError> {
        let dispatched = AtomicBool::new(false);
        futures_lite::future::block_on(futures_lite::future::or(
            request_system_power(action, &dispatched),
            async {
                async_io::Timer::after(DBUS_TIMEOUT).await;
                let error = Error::Invalid(format!(
                    "{} request timed out waiting for systemd/logind",
                    action.as_str()
                ));
                if dispatched.load(Ordering::SeqCst) {
                    Err(PowerDispatchError::Uncertain(error))
                } else {
                    Err(PowerDispatchError::Definite(error))
                }
            },
        ))
    }
}

/// Checks whether a persisted `RecoveryStore` carries a non-terminal OTA
/// transaction, matching `install_journal.rs`. Terminal `Committed` and
/// `RolledBack` records remain in the journal across reboots and are NOT
/// active transactions.
fn has_active_recovery_transaction_at(recovery_dir: &Path) -> Result<bool> {
    match fs::symlink_metadata(recovery_dir) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
        Ok(_) => {
            let store = RecoveryStore::open(recovery_dir)?;
            let record = store.durable_record()?;
            Ok(record
                .transaction()
                .is_some_and(|tx| !matches!(tx.phase, Phase::Committed | Phase::RolledBack)))
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AdmissionBlock {
    TrialBoot,
    AmbiguousBoot,
    RecoveryOrBootstrapActive,
}

/// Shared fail-closed OTA/bootstrap admission check executed under `InstallLock`
/// for both user-initiated power requests and automatic crash-loop escalation.
fn verify_power_admission<H: PowerHost>(
    host: &H,
    lock: &H::Guard,
    boot_id: &str,
    uptime_ms: u64,
    allow_confirming_trial: bool,
) -> std::result::Result<(), AdmissionBlock> {
    if host.require_no_active_bootstrap(lock).is_err() {
        return Err(AdmissionBlock::RecoveryOrBootstrapActive);
    }
    let Some(stage) = host.recovery_stage(boot_id, uptime_ms) else {
        return Err(AdmissionBlock::RecoveryOrBootstrapActive);
    };
    if !is_settled_recovery_stage(stage) {
        return Err(AdmissionBlock::RecoveryOrBootstrapActive);
    }
    if host.has_active_recovery_transaction().unwrap_or(true) {
        return Err(AdmissionBlock::RecoveryOrBootstrapActive);
    }
    match host.tryboot() {
        Ok(false) => Ok(()),
        Ok(true) => {
            if allow_confirming_trial && host.authorize_confirming_reboot(lock).is_ok() {
                Ok(())
            } else {
                Err(AdmissionBlock::TrialBoot)
            }
        }
        Err(_) => Err(AdmissionBlock::AmbiguousBoot),
    }
}

/// Serializes user-initiated power requests inside `spacewars-system.service`
/// and retains `InstallLock` once a transition has been queued (or its dispatch
/// is uncertain) so no automatic OTA write can race with shutdown.
pub struct PowerController {
    inner: ControllerCore<LinuxPowerHost>,
}

impl Default for PowerController {
    fn default() -> Self {
        Self::new()
    }
}

impl PowerController {
    pub fn new() -> Self {
        Self {
            inner: ControllerCore::new(LinuxPowerHost::default()),
        }
    }

    pub fn request(&self, action: PowerAction) -> Result<PowerAccepted> {
        self.inner.request(action)
    }
}

struct ControllerCore<H: PowerHost> {
    host: H,
    active_lock: Mutex<Option<H::Guard>>,
}

impl<H: PowerHost> ControllerCore<H> {
    fn new(host: H) -> Self {
        Self {
            host,
            active_lock: Mutex::new(None),
        }
    }

    fn request(&self, action: PowerAction) -> Result<PowerAccepted> {
        let mut guard = self
            .active_lock
            .lock()
            .map_err(|_| Error::Invalid("power controller state unavailable".into()))?;
        if guard.is_some() {
            return Err(Error::Invalid(
                "a restart or shut down is already in progress".into(),
            ));
        }
        let lock = match self.host.try_acquire_install_lock() {
            Ok(lock) => lock,
            Err(LockError::Busy) => {
                return Err(Error::Invalid(
                    "an update or recovery operation is in progress; wait for it to finish".into(),
                ));
            }
            Err(LockError::Other(error)) => return Err(error),
        };
        let boot_id = self.host.boot_id()?;
        let uptime_ms = self.host.uptime_ms()?;
        match verify_power_admission(&self.host, &lock, &boot_id, uptime_ms, true) {
            Ok(()) => {}
            Err(AdmissionBlock::TrialBoot | AdmissionBlock::RecoveryOrBootstrapActive) => {
                return Err(Error::Invalid(
                    "an update or recovery operation is in progress; wait for it to finish".into(),
                ));
            }
            Err(AdmissionBlock::AmbiguousBoot) => {
                return Err(Error::Invalid(
                    "could not verify firmware boot state; refusing power transition".into(),
                ));
            }
        }
        match self.host.trigger_power(action) {
            Ok(()) => {
                *guard = Some(lock);
                Ok(PowerAccepted {
                    schema: 1,
                    power: PowerResult { action },
                })
            }
            Err(PowerDispatchError::Uncertain(error)) => {
                // StartUnit may already be executing in PID 1; keep InstallLock held.
                *guard = Some(lock);
                Err(error)
            }
            Err(PowerDispatchError::Definite(error)) => Err(error),
        }
    }
}

/// Only `Healthy` and `Unprovisioned` are settled normal states.
/// `BootstrapConfirmed` still leaves canonical migration/provisioning pending
/// under an active bootstrap reservation.
fn is_settled_recovery_stage(stage: RecoveryStage) -> bool {
    matches!(stage, RecoveryStage::Healthy | RecoveryStage::Unprovisioned)
}

fn read_tryboot_file(path: &Path) -> Result<bool> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let mut bytes = Vec::new();
    file.take(8).read_to_end(&mut bytes)?;
    match bytes.as_slice() {
        [0, 0, 0, 0] => Ok(false),
        [0, 0, 0, 1] => Ok(true),
        _ => Err(Error::Invalid(
            "missing or ambiguous firmware tryboot state".into(),
        )),
    }
}

async fn system_bus() -> Result<zbus::Connection> {
    zbus::connection::Builder::system()
        .map_err(dbus_error)?
        .method_timeout(Duration::from_secs(2))
        .build()
        .await
        .map_err(dbus_error)
}

async fn read_reboot_parameter_on(connection: &zbus::Connection) -> Result<String> {
    let properties = zbus::Proxy::new(
        connection,
        "org.freedesktop.login1",
        "/org/freedesktop/login1",
        "org.freedesktop.DBus.Properties",
    )
    .await
    .map_err(dbus_error)?;
    // Uncached Get: logind does not emit PropertiesChanged for every external write.
    let value: zbus::zvariant::OwnedValue = properties
        .call(
            "Get",
            &("org.freedesktop.login1.Manager", "RebootParameter"),
        )
        .await
        .map_err(dbus_error)?;
    value.try_into().map_err(dbus_error)
}

async fn ensure_reboot_parameter_empty_on(connection: &zbus::Connection) -> Result<()> {
    let parameter = read_reboot_parameter_on(connection).await?;
    if !parameter.is_empty() {
        return Err(Error::Invalid(
            "another reboot parameter is present; left unchanged".into(),
        ));
    }
    Ok(())
}

async fn check_reboot_parameter_empty() -> Result<()> {
    let connection = system_bus().await?;
    ensure_reboot_parameter_empty_on(&connection).await
}

async fn query_kiosk_start_limit_exhausted() -> Result<bool> {
    let connection = system_bus().await?;
    query_kiosk_start_limit_exhausted_on(&connection).await
}

async fn query_kiosk_start_limit_exhausted_on(connection: &zbus::Connection) -> Result<bool> {
    let manager = zbus::Proxy::new(
        connection,
        "org.freedesktop.systemd1",
        "/org/freedesktop/systemd1",
        "org.freedesktop.systemd1.Manager",
    )
    .await
    .map_err(dbus_error)?;
    let unit_path: zbus::zvariant::OwnedObjectPath = manager
        .call("GetUnit", &(KIOSK_UNIT_NAME,))
        .await
        .map_err(dbus_error)?;
    let properties = zbus::Proxy::new(
        connection,
        "org.freedesktop.systemd1",
        unit_path.as_str(),
        "org.freedesktop.DBus.Properties",
    )
    .await
    .map_err(dbus_error)?;
    let active_value: zbus::zvariant::OwnedValue = properties
        .call("Get", &("org.freedesktop.systemd1.Unit", "ActiveState"))
        .await
        .map_err(dbus_error)?;
    let active_state: String = active_value.try_into().map_err(dbus_error)?;
    let result_value: zbus::zvariant::OwnedValue = properties
        .call("Get", &("org.freedesktop.systemd1.Service", "Result"))
        .await
        .map_err(dbus_error)?;
    let result: String = result_value.try_into().map_err(dbus_error)?;
    Ok(active_state == "failed" && result == "start-limit-hit")
}

/// Verifies logind's `RebootParameter` is empty (refusing to clobber an
/// unrelated queued parameter) and starts the requested systemd target
/// (`reboot.target` or `poweroff.target`).
async fn request_system_power(
    action: PowerAction,
    dispatched: &AtomicBool,
) -> std::result::Result<(), PowerDispatchError> {
    let connection = system_bus().await.map_err(PowerDispatchError::Definite)?;
    request_system_power_on(&connection, action, dispatched).await
}

async fn request_system_power_on(
    connection: &zbus::Connection,
    action: PowerAction,
    dispatched: &AtomicBool,
) -> std::result::Result<(), PowerDispatchError> {
    ensure_reboot_parameter_empty_on(connection)
        .await
        .map_err(PowerDispatchError::Definite)?;
    let manager = zbus::Proxy::new(
        connection,
        "org.freedesktop.systemd1",
        "/org/freedesktop/systemd1",
        "org.freedesktop.systemd1.Manager",
    )
    .await
    .map_err(|error| PowerDispatchError::Definite(dbus_error(error)))?;
    dispatched.store(true, Ordering::SeqCst);
    match manager
        .call::<_, _, zbus::zvariant::OwnedObjectPath>(
            "StartUnit",
            &(action.systemd_target(), "replace-irreversibly"),
        )
        .await
    {
        Ok(_) => Ok(()),
        Err(error @ zbus::Error::MethodError(..)) => {
            Err(PowerDispatchError::Definite(dbus_error(error)))
        }
        Err(error) => Err(PowerDispatchError::Uncertain(dbus_error(error))),
    }
}

fn dbus_error(error: impl std::fmt::Display) -> Error {
    Error::Invalid(format!("system power D-Bus request failed: {error}"))
}

/// Bounded self-healing escalation invoked by `spacewars-kiosk-escalate.service`
/// after `spacewars-kiosk.service` hits its normal-boot crash/hang burst limit.
pub fn run_kiosk_escalation() -> Result<EscalationOutcome> {
    let host = LinuxPowerHost::default();
    run_kiosk_escalation_with(&host, Path::new(RECOVERY_BREAKER_DIR), 0, || {
        // Hold InstallLock briefly so PID 1 begins stopping services before
        // this oneshot exits, preventing concurrent maintenance/OTA writes.
        std::thread::sleep(Duration::from_secs(5));
    })
}

fn run_kiosk_escalation_with<H: PowerHost>(
    host: &H,
    breaker_dir: &Path,
    expected_uid: u32,
    wait_handoff: impl FnOnce(),
) -> Result<EscalationOutcome> {
    match escalate_with(host, breaker_dir, expected_uid) {
        Ok((outcome, guard)) => {
            if matches!(outcome, EscalationOutcome::RebootRequested { .. }) {
                wait_handoff();
            }
            drop(guard);
            Ok(outcome)
        }
        Err((error, guard)) => {
            if guard.is_some() {
                wait_handoff();
            }
            drop(guard);
            Err(error)
        }
    }
}

type EscalationAttempt<G> = std::result::Result<(EscalationOutcome, Option<G>), (Error, Option<G>)>;

fn escalate_with<H: PowerHost>(
    host: &H,
    breaker_dir: &Path,
    expected_uid: u32,
) -> EscalationAttempt<H::Guard> {
    // 1. Independently confirm spacewars-kiosk.service actually exhausted its
    //    StartLimitBurst and remains failed (never reboot on a single crash or
    //    stray manual invocation).
    match host.kiosk_start_limit_exhausted() {
        Ok(true) => {}
        Ok(false) => {
            tracing::info!(
                "skipping kiosk crash-loop reboot: kiosk service has not exhausted its start limit"
            );
            return Ok((EscalationOutcome::SkippedKioskNotExhausted, None));
        }
        Err(error) => return Err((error, None)),
    }

    // 2. Fast-path check before lock acquisition: never escalate on a trial boot
    //    or ambiguous firmware tryboot state.
    if host.tryboot().unwrap_or(true) {
        tracing::info!("skipping kiosk crash-loop reboot: firmware tryboot is active or unknown");
        return Ok((EscalationOutcome::SkippedTrialBoot, None));
    }

    // 3. Never race with an active OTA installation or recovery observer.
    let lock = match host.try_acquire_install_lock() {
        Ok(lock) => lock,
        Err(LockError::Busy) => {
            tracing::info!(
                "skipping kiosk crash-loop reboot: OTA install or recovery lock is busy"
            );
            return Ok((EscalationOutcome::SkippedOtaBusy, None));
        }
        Err(LockError::Other(error)) => return Err((error, None)),
    };

    // 4. Shared fail-closed OTA/bootstrap admission under InstallLock.
    let boot_id = host.boot_id().map_err(|error| (error, None))?;
    let uptime_ms = host.uptime_ms().map_err(|error| (error, None))?;
    match verify_power_admission(host, &lock, &boot_id, uptime_ms, false) {
        Ok(()) => {}
        Err(AdmissionBlock::TrialBoot | AdmissionBlock::AmbiguousBoot) => {
            tracing::info!(
                "skipping kiosk crash-loop reboot: firmware tryboot is active or unknown"
            );
            return Ok((EscalationOutcome::SkippedTrialBoot, None));
        }
        Err(AdmissionBlock::RecoveryOrBootstrapActive) => {
            tracing::info!(
                "skipping kiosk crash-loop reboot: OTA recovery or supervised bootstrap is active"
            );
            return Ok((EscalationOutcome::SkippedRecoveryActive, None));
        }
    }

    // 5. Enforce the durable rolling-hour boot-loop breaker before requesting reboot.
    let mut state = load_breaker(breaker_dir, expected_uid).map_err(|error| (error, None))?;
    if state.reboots.iter().any(|entry| entry.boot_id == boot_id) {
        tracing::warn!(
            %boot_id,
            "skipping kiosk crash-loop reboot: this boot already escalated once"
        );
        return Ok((EscalationOutcome::SkippedDuplicateBoot, None));
    }
    let trusted_utc_us = host.trusted_utc_us();
    prune_expired_reboots(&mut state.reboots, uptime_ms, trusted_utc_us);
    if state.reboots.len() >= MAX_REBOOTS_PER_HOUR {
        let recent_reboots = state.reboots.len();
        tracing::warn!(
            recent_reboots,
            limit = MAX_REBOOTS_PER_HOUR,
            "kiosk crash-loop reboot rate limit reached; stopping automatic escalation"
        );
        return Ok((
            EscalationOutcome::SkippedRateLimited { recent_reboots },
            None,
        ));
    }

    // 6. Verify logind's RebootParameter is empty before persisting the breaker
    //    record so a definite refusal never leaves behind an unrequested record.
    host.preflight_reboot_parameter_empty()
        .map_err(|error| (error, None))?;

    let prior_state = state.clone();
    state.schema = BREAKER_SCHEMA;
    state.reboots.push(RebootRecord {
        boot_id,
        utc_us: trusted_utc_us,
        uptime_ms,
    });
    save_breaker(breaker_dir, expected_uid, &state).map_err(|error| (error, None))?;
    let recent_reboots = state.reboots.len();
    tracing::warn!(
        recent_reboots,
        limit = MAX_REBOOTS_PER_HOUR,
        "kiosk hit crash-loop burst limit on settled normal boot; requesting clean reboot"
    );
    match host.trigger_power(PowerAction::Restart) {
        Ok(()) => Ok((
            EscalationOutcome::RebootRequested { recent_reboots },
            Some(lock),
        )),
        Err(PowerDispatchError::Uncertain(error)) => {
            // Keep the breaker record AND hold InstallLock across handoff wait
            // because StartUnit may still be transitioning PID 1.
            Err((error, Some(lock)))
        }
        Err(PowerDispatchError::Definite(error)) => {
            // Definite refusal before reboot started: restore prior breaker state
            // so a transient D-Bus rejection does not burn this boot's budget.
            let _ = save_breaker(breaker_dir, expected_uid, &prior_state);
            Err((error, None))
        }
    }
}

/// Clears stale offline/rolling-hour breaker records once a normal boot has run
/// healthy for at least `RATE_LIMIT_WINDOW_MS` (1 hour). Returns `true` when no
/// further work is needed on this boot.
pub fn prune_breaker_after_healthy_uptime(uptime_ms: u64) -> bool {
    prune_breaker_after_healthy_uptime_at(Path::new(RECOVERY_BREAKER_DIR), 0, uptime_ms, || {
        InstallLock::acquire().ok()
    })
}

fn prune_breaker_after_healthy_uptime_at<G>(
    breaker_dir: &Path,
    expected_uid: u32,
    uptime_ms: u64,
    try_lock: impl FnOnce() -> Option<G>,
) -> bool {
    if uptime_ms < RATE_LIMIT_WINDOW_MS {
        return false;
    }
    let state_path = breaker_dir.join(RECOVERY_BREAKER_FILE);
    match fs::symlink_metadata(&state_path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return true,
        Err(_) => return false,
        Ok(_) => {}
    }
    let Some(_lock) = try_lock() else {
        return false;
    };
    let Ok(mut state) = load_breaker(breaker_dir, expected_uid) else {
        return false;
    };
    if state.reboots.is_empty() {
        return true;
    }
    state.reboots.clear();
    save_breaker(breaker_dir, expected_uid, &state).is_ok()
}

fn prune_expired_reboots(
    reboots: &mut Vec<RebootRecord>,
    current_uptime_ms: u64,
    trusted_utc_us: Option<u64>,
) {
    // If this single boot stayed alive for at least the full rolling window,
    // any previous self-healing reboot happened more than an hour ago even
    // without a trusted wall clock.
    if current_uptime_ms >= RATE_LIMIT_WINDOW_MS {
        reboots.clear();
        return;
    }
    if let Some(now_utc) = trusted_utc_us {
        reboots.retain(|entry| match entry.utc_us {
            Some(recorded_utc) if now_utc >= recorded_utc => {
                now_utc.saturating_sub(recorded_utc) < RATE_LIMIT_WINDOW_US
            }
            // Conservatively keep untimed (offline) entries and backward-clock
            // entries until a boot stays healthy for a full hour (when
            // engine-os-manager serve or a later escalation prunes them).
            _ => true,
        });
    }
}

fn check_private(metadata: &fs::Metadata, expected_uid: u32, is_dir: bool) -> Result<()> {
    if metadata.uid() != expected_uid
        || metadata.mode() & 0o077 != 0
        || if is_dir {
            !metadata.is_dir()
        } else {
            !metadata.is_file() || metadata.nlink() != 1
        }
    {
        return Err(Error::Invalid(
            "unsafe kiosk recovery breaker ownership, permissions, or file type".into(),
        ));
    }
    Ok(())
}

fn check_breaker_parent(dir: &Path, expected_uid: u32) -> Result<&Path> {
    let parent = dir
        .parent()
        .ok_or_else(|| Error::Invalid("kiosk recovery breaker directory has no parent".into()))?;
    check_private(&fs::symlink_metadata(parent)?, expected_uid, true)?;
    Ok(parent)
}

fn load_breaker(dir: &Path, expected_uid: u32) -> Result<BreakerState> {
    check_breaker_parent(dir, expected_uid)?;
    match fs::symlink_metadata(dir) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(BreakerState {
                schema: BREAKER_SCHEMA,
                reboots: Vec::new(),
            });
        }
        Err(error) => return Err(error.into()),
        Ok(meta) => check_private(&meta, expected_uid, true)?,
    }
    let path = dir.join(RECOVERY_BREAKER_FILE);
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(&path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(BreakerState {
                schema: BREAKER_SCHEMA,
                reboots: Vec::new(),
            });
        }
        Err(error) => return Err(error.into()),
    };
    let meta = file.metadata()?;
    check_private(&meta, expected_uid, false)?;
    if meta.len() > MAX_BREAKER_BYTES {
        return Err(Error::Invalid(
            "oversized kiosk recovery breaker file".into(),
        ));
    }
    let mut bytes = Vec::new();
    file.take(MAX_BREAKER_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BREAKER_BYTES {
        return Err(Error::Invalid(
            "oversized kiosk recovery breaker file".into(),
        ));
    }
    let state: BreakerState = serde_json::from_slice(&bytes)?;
    if state.schema != BREAKER_SCHEMA {
        return Err(Error::Invalid(
            "unsupported kiosk recovery breaker schema".into(),
        ));
    }
    Ok(state)
}

fn save_breaker(dir: &Path, expected_uid: u32, state: &BreakerState) -> Result<()> {
    let parent = check_breaker_parent(dir, expected_uid)?;
    match fs::DirBuilder::new().mode(0o700).create(dir) {
        Ok(()) => {
            File::open(parent)?.sync_all()?;
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error.into()),
    }
    check_private(&fs::symlink_metadata(dir)?, expected_uid, true)?;
    let bytes = serde_json::to_vec(state)?;
    if bytes.len() as u64 > MAX_BREAKER_BYTES {
        return Err(Error::Invalid(
            "oversized kiosk recovery breaker state".into(),
        ));
    }
    let mut temporary = tempfile::NamedTempFile::new_in(dir)?;
    temporary
        .as_file()
        .set_permissions(fs::Permissions::from_mode(0o600))?;
    temporary.write_all(&bytes)?;
    temporary.as_file().sync_all()?;
    temporary
        .persist(dir.join(RECOVERY_BREAKER_FILE))
        .map_err(|error| error.error)?;
    File::open(dir)?.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::sync::Arc;

    #[derive(Clone, Copy)]
    enum FakePowerMode {
        Ok,
        DefiniteFail,
        UncertainTimeout,
    }

    struct FakeHost {
        boot_id: RefCell<String>,
        uptime_ms: Cell<u64>,
        tryboot: Cell<Option<bool>>,
        lock_busy: Arc<AtomicBool>,
        bootstrap_active: Cell<bool>,
        stage: Cell<Option<RecoveryStage>>,
        active_tx: Cell<bool>,
        confirming_trial_authorized: Cell<bool>,
        kiosk_exhausted: Cell<bool>,
        trusted_utc_us: Cell<Option<u64>>,
        reboot_parameter_busy: Cell<bool>,
        power_mode: Cell<FakePowerMode>,
        actions: RefCell<Vec<PowerAction>>,
    }

    struct FakeGuard(Arc<AtomicBool>);
    impl Drop for FakeGuard {
        fn drop(&mut self) {
            self.0.store(false, Ordering::SeqCst);
        }
    }

    impl FakeHost {
        fn settled(boot_id: &str) -> Self {
            Self {
                boot_id: RefCell::new(boot_id.into()),
                uptime_ms: Cell::new(60_000),
                tryboot: Cell::new(Some(false)),
                lock_busy: Arc::new(AtomicBool::new(false)),
                bootstrap_active: Cell::new(false),
                stage: Cell::new(Some(RecoveryStage::Healthy)),
                active_tx: Cell::new(false),
                confirming_trial_authorized: Cell::new(false),
                kiosk_exhausted: Cell::new(true),
                trusted_utc_us: Cell::new(Some(1_798_690_000_000_000)),
                reboot_parameter_busy: Cell::new(false),
                power_mode: Cell::new(FakePowerMode::Ok),
                actions: RefCell::new(Vec::new()),
            }
        }
    }

    impl PowerHost for FakeHost {
        type Guard = FakeGuard;

        fn boot_id(&self) -> Result<String> {
            Ok(self.boot_id.borrow().clone())
        }

        fn uptime_ms(&self) -> Result<u64> {
            Ok(self.uptime_ms.get())
        }

        fn tryboot(&self) -> Result<bool> {
            self.tryboot
                .get()
                .ok_or_else(|| Error::Invalid("ambiguous tryboot".into()))
        }

        fn try_acquire_install_lock(&self) -> std::result::Result<Self::Guard, LockError> {
            if self.lock_busy.swap(true, Ordering::SeqCst) {
                Err(LockError::Busy)
            } else {
                Ok(FakeGuard(Arc::clone(&self.lock_busy)))
            }
        }

        fn require_no_active_bootstrap(&self, _lock: &Self::Guard) -> Result<()> {
            if self.bootstrap_active.get() {
                Err(Error::Invalid("supervised bootstrap is active".into()))
            } else {
                Ok(())
            }
        }

        fn recovery_stage(&self, _boot_id: &str, _uptime_ms: u64) -> Option<RecoveryStage> {
            self.stage.get()
        }

        fn has_active_recovery_transaction(&self) -> Result<bool> {
            Ok(self.active_tx.get())
        }

        fn authorize_confirming_reboot(&self, _lock: &Self::Guard) -> Result<()> {
            if self.confirming_trial_authorized.get() {
                Ok(())
            } else {
                Err(Error::Invalid("confirming reboot not authorized".into()))
            }
        }

        fn kiosk_start_limit_exhausted(&self) -> Result<bool> {
            Ok(self.kiosk_exhausted.get())
        }

        fn trusted_utc_us(&self) -> Option<u64> {
            self.trusted_utc_us.get()
        }

        fn preflight_reboot_parameter_empty(&self) -> Result<()> {
            if self.reboot_parameter_busy.get() {
                Err(Error::Invalid(
                    "another reboot parameter is present; left unchanged".into(),
                ))
            } else {
                Ok(())
            }
        }

        fn trigger_power(
            &self,
            action: PowerAction,
        ) -> std::result::Result<(), PowerDispatchError> {
            if self.reboot_parameter_busy.get() {
                return Err(PowerDispatchError::Definite(Error::Invalid(
                    "another reboot parameter is present; left unchanged".into(),
                )));
            }
            match self.power_mode.get() {
                FakePowerMode::Ok => {
                    self.actions.borrow_mut().push(action);
                    Ok(())
                }
                FakePowerMode::DefiniteFail => Err(PowerDispatchError::Definite(Error::Invalid(
                    "dbus refused".into(),
                ))),
                FakePowerMode::UncertainTimeout => {
                    self.actions.borrow_mut().push(action);
                    Err(PowerDispatchError::Uncertain(Error::Invalid(
                        "dbus timed out after StartUnit".into(),
                    )))
                }
            }
        }
    }

    fn private_breaker_dir() -> (tempfile::TempDir, PathBuf, u32) {
        let root = tempfile::tempdir().unwrap();
        let system = root.path().join("spacewars-system");
        fs::create_dir(&system).unwrap();
        fs::set_permissions(&system, fs::Permissions::from_mode(0o700)).unwrap();
        (root, system.join("kiosk-recovery"), unsafe {
            libc::geteuid()
        })
    }

    #[test]
    fn user_power_shares_fail_closed_ota_and_bootstrap_admission_and_allows_confirming_reboot() {
        // Busy OTA install lock refuses restart cleanly.
        let busy = FakeHost::settled("boot-1");
        busy.lock_busy.store(true, Ordering::SeqCst);
        let controller = ControllerCore::new(busy);
        assert!(
            controller
                .request(PowerAction::Restart)
                .unwrap_err()
                .to_string()
                .contains("update or recovery")
        );

        // Missing recovery status, BootstrapConfirmed, active bootstrap, active
        // transaction, uncommitted tryboot, and ambiguous tryboot ALL refuse.
        for case in [
            "missing-stage",
            "observing",
            "bootstrap-confirmed",
            "active-bootstrap",
            "active-tx",
            "uncommitted-trial",
            "ambiguous-tryboot",
        ] {
            let host = FakeHost::settled("boot-guard");
            match case {
                "missing-stage" => host.stage.set(None),
                "observing" => host.stage.set(Some(RecoveryStage::Observing)),
                "bootstrap-confirmed" => host.stage.set(Some(RecoveryStage::BootstrapConfirmed)),
                "active-bootstrap" => host.bootstrap_active.set(true),
                "active-tx" => host.active_tx.set(true),
                "uncommitted-trial" => host.tryboot.set(Some(true)),
                "ambiguous-tryboot" => host.tryboot.set(None),
                _ => unreachable!(),
            }
            let controller = ControllerCore::new(host);
            assert!(controller.request(PowerAction::ShutDown).is_err(), "{case}");
        }

        // Explicitly authorized confirming reboot on a committed trial boot IS allowed.
        let committed_trial = FakeHost::settled("boot-trial-committed");
        committed_trial.tryboot.set(Some(true));
        committed_trial.confirming_trial_authorized.set(true);
        let controller = ControllerCore::new(committed_trial);
        assert_eq!(
            controller
                .request(PowerAction::Restart)
                .unwrap()
                .power
                .action,
            PowerAction::Restart
        );

        // Definite D-Bus refusal (or busy RebootParameter) releases InstallLock for retry.
        let failing = FakeHost::settled("boot-3");
        let lock_flag = Arc::clone(&failing.lock_busy);
        failing.reboot_parameter_busy.set(true);
        let controller = ControllerCore::new(failing);
        assert!(
            controller
                .request(PowerAction::Restart)
                .unwrap_err()
                .to_string()
                .contains("reboot parameter")
        );
        assert!(!lock_flag.load(Ordering::SeqCst));

        // Uncertain D-Bus timeout retains InstallLock so OTA cannot race pending shutdown.
        let uncertain = FakeHost::settled("boot-uncertain");
        let lock_flag = Arc::clone(&uncertain.lock_busy);
        uncertain.power_mode.set(FakePowerMode::UncertainTimeout);
        let controller = ControllerCore::new(uncertain);
        assert!(controller.request(PowerAction::Restart).is_err());
        assert!(lock_flag.load(Ordering::SeqCst));
        assert!(controller.request(PowerAction::Restart).is_err());

        // Successful ShutDown holds the lock and rejects duplicate concurrent requests.
        let ok_host = FakeHost::settled("boot-4");
        let lock_flag = Arc::clone(&ok_host.lock_busy);
        let controller = ControllerCore::new(ok_host);
        let accepted = controller.request(PowerAction::ShutDown).unwrap();
        assert_eq!(accepted.schema, 1);
        assert_eq!(accepted.power.action, PowerAction::ShutDown);
        assert!(lock_flag.load(Ordering::SeqCst));
        assert_eq!(
            *controller.host.actions.borrow(),
            vec![PowerAction::ShutDown]
        );
        assert!(controller.request(PowerAction::Restart).is_err());
    }

    #[test]
    fn escalation_requires_exhausted_kiosk_limit_and_skips_unsafe_ota_or_bootstrap_states() {
        let (_root, dir, uid) = private_breaker_dir();

        // Single crash or stray invocation where kiosk has NOT exhausted StartLimitBurst.
        let host = FakeHost::settled("single-crash");
        host.kiosk_exhausted.set(false);
        assert_eq!(
            run_kiosk_escalation_with(&host, &dir, uid, || panic!("must not wait")).unwrap(),
            EscalationOutcome::SkippedKioskNotExhausted
        );
        assert!(host.actions.borrow().is_empty());
        assert!(!dir.exists());

        // Trial boot (tryboot == 1) skips even if confirming reboot would be allowed for user.
        host.kiosk_exhausted.set(true);
        host.tryboot.set(Some(true));
        host.confirming_trial_authorized.set(true);
        assert_eq!(
            run_kiosk_escalation_with(&host, &dir, uid, || panic!("must not wait")).unwrap(),
            EscalationOutcome::SkippedTrialBoot
        );
        host.confirming_trial_authorized.set(false);

        // Ambiguous/unreadable tryboot fails closed.
        host.tryboot.set(None);
        assert_eq!(
            run_kiosk_escalation_with(&host, &dir, uid, || panic!("must not wait")).unwrap(),
            EscalationOutcome::SkippedTrialBoot
        );

        // Busy OTA lock skips cleanly.
        host.tryboot.set(Some(false));
        host.lock_busy.store(true, Ordering::SeqCst);
        assert_eq!(
            run_kiosk_escalation_with(&host, &dir, uid, || panic!("must not wait")).unwrap(),
            EscalationOutcome::SkippedOtaBusy
        );
        host.lock_busy.store(false, Ordering::SeqCst);

        // Unsettled, missing, or BootstrapConfirmed recovery stages all skip cleanly.
        for stage in [
            None,
            Some(RecoveryStage::Starting),
            Some(RecoveryStage::Observing),
            Some(RecoveryStage::Promoting),
            Some(RecoveryStage::RollingBack),
            Some(RecoveryStage::RebootRequested),
            Some(RecoveryStage::Blocked),
            Some(RecoveryStage::BootstrapConfirmed),
        ] {
            host.stage.set(stage);
            assert_eq!(
                run_kiosk_escalation_with(&host, &dir, uid, || panic!("must not wait")).unwrap(),
                EscalationOutcome::SkippedRecoveryActive,
                "{stage:?}"
            );
        }

        // Active supervised bootstrap skips even if stage was Healthy.
        host.stage.set(Some(RecoveryStage::Healthy));
        host.bootstrap_active.set(true);
        assert_eq!(
            run_kiosk_escalation_with(&host, &dir, uid, || panic!("must not wait")).unwrap(),
            EscalationOutcome::SkippedRecoveryActive
        );
        host.bootstrap_active.set(false);

        // Active recovery transaction skips.
        host.active_tx.set(true);
        assert_eq!(
            run_kiosk_escalation_with(&host, &dir, uid, || panic!("must not wait")).unwrap(),
            EscalationOutcome::SkippedRecoveryActive
        );
        host.active_tx.set(false);

        // Non-empty RebootParameter refuses BEFORE creating the breaker directory.
        host.reboot_parameter_busy.set(true);
        assert!(run_kiosk_escalation_with(&host, &dir, uid, || panic!("must not wait")).is_err());
        assert!(!dir.exists());
        assert!(host.actions.borrow().is_empty());
    }

    #[test]
    fn escalation_retains_install_lock_across_handoff_wait_and_uncertain_timeout() {
        let (_root, dir, uid) = private_breaker_dir();
        let host = FakeHost::settled("boot-handoff");
        let lock_flag = Arc::clone(&host.lock_busy);
        let saw_lock_held = Cell::new(false);

        let outcome = run_kiosk_escalation_with(&host, &dir, uid, || {
            saw_lock_held.set(lock_flag.load(Ordering::SeqCst));
        })
        .unwrap();
        assert_eq!(
            outcome,
            EscalationOutcome::RebootRequested { recent_reboots: 1 }
        );
        assert!(
            saw_lock_held.get(),
            "InstallLock must stay held during handoff wait"
        );
        assert!(
            !lock_flag.load(Ordering::SeqCst),
            "lock releases when escalation exits"
        );

        // Uncertain D-Bus timeout ALSO retains InstallLock across the handoff wait
        // and keeps the conservative breaker entry.
        *host.boot_id.borrow_mut() = "boot-uncertain".into();
        host.power_mode.set(FakePowerMode::UncertainTimeout);
        saw_lock_held.set(false);
        assert!(
            run_kiosk_escalation_with(&host, &dir, uid, || {
                saw_lock_held.set(lock_flag.load(Ordering::SeqCst));
            })
            .is_err()
        );
        assert!(
            saw_lock_held.get(),
            "InstallLock must stay held on uncertain timeout"
        );
        assert_eq!(load_breaker(&dir, uid).unwrap().reboots.len(), 2);

        // Definite D-Bus refusal rolls back the breaker entry and does NOT enter handoff wait.
        let (_root2, dir2, uid) = private_breaker_dir();
        let refused = FakeHost::settled("boot-refused");
        refused.power_mode.set(FakePowerMode::DefiniteFail);
        assert!(
            run_kiosk_escalation_with(&refused, &dir2, uid, || panic!("must not wait")).is_err()
        );
        assert!(load_breaker(&dir2, uid).unwrap().reboots.is_empty());
    }

    #[test]
    fn escalation_rate_limits_at_two_reboots_per_hour_and_healthy_uptime_prunes_offline_records() {
        let (_root, dir, uid) = private_breaker_dir();
        let host = FakeHost::settled("boot-1");
        let base_utc = 1_798_690_000_000_000u64;
        host.trusted_utc_us.set(Some(base_utc));

        // 1st escalation succeeds and writes state.json inside private kiosk-recovery/.
        assert_eq!(
            run_kiosk_escalation_with(&host, &dir, uid, || {}).unwrap(),
            EscalationOutcome::RebootRequested { recent_reboots: 1 }
        );
        assert!(dir.join(RECOVERY_BREAKER_FILE).is_file());
        assert_eq!(fs::metadata(&dir).unwrap().mode() & 0o777, 0o700);
        // Same boot cannot escalate twice.
        assert_eq!(
            run_kiosk_escalation_with(&host, &dir, uid, || {}).unwrap(),
            EscalationOutcome::SkippedDuplicateBoot
        );

        // 2nd escalation 10 minutes later on a new boot succeeds.
        *host.boot_id.borrow_mut() = "boot-2".into();
        host.trusted_utc_us.set(Some(base_utc + 600_000_000));
        assert_eq!(
            run_kiosk_escalation_with(&host, &dir, uid, || {}).unwrap(),
            EscalationOutcome::RebootRequested { recent_reboots: 2 }
        );

        // 3rd escalation 20 minutes later is capped by the boot-loop breaker.
        *host.boot_id.borrow_mut() = "boot-3".into();
        host.trusted_utc_us.set(Some(base_utc + 1_200_000_000));
        assert_eq!(
            run_kiosk_escalation_with(&host, &dir, uid, || {}).unwrap(),
            EscalationOutcome::SkippedRateLimited { recent_reboots: 2 }
        );
        assert_eq!(host.actions.borrow().len(), 2);

        // After 61 minutes, boot-1's record expires and one reboot slot re-opens.
        *host.boot_id.borrow_mut() = "boot-4".into();
        host.trusted_utc_us.set(Some(base_utc + 3_660_000_000));
        assert_eq!(
            run_kiosk_escalation_with(&host, &dir, uid, || {}).unwrap(),
            EscalationOutcome::RebootRequested { recent_reboots: 2 }
        );

        // Offline (no trusted UTC): breaker caps at 2 reboots; a later healthy
        // boot running >= 1 hour prunes the untimed entries via serve cleanup.
        let (_offline_root, offline_dir, uid) = private_breaker_dir();
        let offline = FakeHost::settled("off-1");
        offline.trusted_utc_us.set(None);
        offline.stage.set(Some(RecoveryStage::Unprovisioned));
        assert_eq!(
            run_kiosk_escalation_with(&offline, &offline_dir, uid, || {}).unwrap(),
            EscalationOutcome::RebootRequested { recent_reboots: 1 }
        );
        *offline.boot_id.borrow_mut() = "off-2".into();
        assert_eq!(
            run_kiosk_escalation_with(&offline, &offline_dir, uid, || {}).unwrap(),
            EscalationOutcome::RebootRequested { recent_reboots: 2 }
        );
        *offline.boot_id.borrow_mut() = "off-3".into();
        assert_eq!(
            run_kiosk_escalation_with(&offline, &offline_dir, uid, || {}).unwrap(),
            EscalationOutcome::SkippedRateLimited { recent_reboots: 2 }
        );
        // Before 1 hour uptime, healthy cleanup does not clear the breaker.
        assert!(!prune_breaker_after_healthy_uptime_at(
            &offline_dir,
            uid,
            RATE_LIMIT_WINDOW_MS - 1,
            || Some(())
        ));
        assert_eq!(load_breaker(&offline_dir, uid).unwrap().reboots.len(), 2);
        // Once a boot runs healthy for >= 1 hour, cleanup clears stale untimed entries.
        assert!(prune_breaker_after_healthy_uptime_at(
            &offline_dir,
            uid,
            RATE_LIMIT_WINDOW_MS,
            || Some(())
        ));
        assert!(load_breaker(&offline_dir, uid).unwrap().reboots.is_empty());
        // Fresh boot after that healthy hour gets its budget back.
        *offline.boot_id.borrow_mut() = "off-4".into();
        offline.uptime_ms.set(60_000);
        assert_eq!(
            run_kiosk_escalation_with(&offline, &offline_dir, uid, || {}).unwrap(),
            EscalationOutcome::RebootRequested { recent_reboots: 1 }
        );
    }

    #[test]
    fn recovery_transaction_check_treats_only_non_terminal_phases_as_active() {
        use crate::test_feed as feed;
        use engine_ota::recovery::{
            AppInstance, BootBinding, BootObservation, FailureReason, HealthMonitor, HealthSample,
            RECOVERY_PROTOCOL, RecoveryCapability, RecoveryRecord, Slot, SlotImage,
        };
        use engine_ota::{Channel as FeedChannel, Sha256, TrustStore};

        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let signed = feed::Fixture::new().await;
                let temp = tempfile::tempdir().unwrap();
                let rec_dir = temp.path().join("recovery");

                // 1. Absent recovery dir -> false.
                assert!(!has_active_recovery_transaction_at(&rec_dir).unwrap());

                let baseline = feed::descriptor(FeedChannel::Release, 1);
                let binding = BootBinding {
                    device_id: Sha256::digest(b"board"),
                    layout_id: Sha256::digest(b"layout"),
                    boot_identity: baseline.boot_identity,
                    hardware_profile: Sha256::digest(b"profile"),
                };
                let good = SlotImage {
                    slot: Slot::A,
                    build_id: baseline.build_id.clone(),
                    generation: 1,
                    payload: baseline.compressed.sha256,
                    expanded: baseline.expanded.sha256,
                    data: baseline.data,
                };
                let normal_a = BootObservation {
                    binding: binding.clone(),
                    boot_id: "11111111-1111-4111-8111-111111111111".into(),
                    uptime_ms: 10_000,
                    actual_slot: Some(Slot::A),
                    actual_build_id: Some(good.build_id.clone()),
                    recovery_protocol: RECOVERY_PROTOCOL,
                    default_slot: Some(Slot::A),
                    tryboot: false,
                    trial_id: None,
                };

                // 2. Fresh bootstrapped RecoveryStore (transaction == None) -> false.
                // Drop and reopen around each check so we exercise the real persisted
                // file lock and on-disk record just like production.
                let record = RecoveryRecord::bootstrap(binding.clone(), good, &normal_a).unwrap();
                let store = RecoveryStore::initialize(&rec_dir, record).unwrap();
                let history = store.record().image_history();
                drop(store);
                assert!(!has_active_recovery_transaction_at(&rec_dir).unwrap());

                let mut trust = TrustStore::initialize(
                    &temp.path().join("trust"),
                    &signed.root_bytes,
                    feed::location(),
                )
                .unwrap();
                let image2 = feed::descriptor(FeedChannel::Release, 2);
                let transport = signed
                    .publish(
                        1,
                        std::slice::from_ref(&image2),
                        feed::EXPIRES.parse().unwrap(),
                        feed::Fault::None,
                    )
                    .await;
                let candidate2 = feed::candidate(
                    trust
                        .refresh(
                            Arc::new(transport),
                            feed::time(),
                            FeedChannel::Release,
                            &feed::device(),
                            &history,
                        )
                        .await
                        .unwrap(),
                );
                let capability = RecoveryCapability {
                    binding: binding.clone(),
                    tryboot_qualified: true,
                    watchdog_qualified: true,
                };

                // 3. Non-terminal transaction phases (Writing, Prepared, TrialRequested,
                //    Observing, Promoting) -> true.
                let mut store = RecoveryStore::open(&rec_dir).unwrap();
                let _ = store
                    .advance(|r| r.begin(&candidate2, &normal_a, &capability))
                    .unwrap();
                let tx_id = store.record().transaction().unwrap().id;
                drop(store);
                assert!(has_active_recovery_transaction_at(&rec_dir).unwrap());

                let mut store = RecoveryStore::open(&rec_dir).unwrap();
                let _ = store
                    .advance(|r| {
                        r.written(
                            tx_id,
                            image2.compressed.sha256,
                            image2.expanded.sha256,
                            &normal_a,
                        )
                    })
                    .unwrap();
                drop(store);
                assert!(has_active_recovery_transaction_at(&rec_dir).unwrap());

                let mut store = RecoveryStore::open(&rec_dir).unwrap();
                let _ = store
                    .advance(|r| r.trial_prepared(tx_id, &normal_a))
                    .unwrap();
                drop(store);
                assert!(has_active_recovery_transaction_at(&rec_dir).unwrap());

                let trial_b = BootObservation {
                    binding: binding.clone(),
                    boot_id: "22222222-2222-4222-8222-222222222222".into(),
                    uptime_ms: 15_000,
                    actual_slot: Some(Slot::B),
                    actual_build_id: Some(image2.build_id.clone()),
                    recovery_protocol: RECOVERY_PROTOCOL,
                    default_slot: Some(Slot::A),
                    tryboot: true,
                    trial_id: Some(tx_id),
                };
                let mut store = RecoveryStore::open(&rec_dir).unwrap();
                let _ = store.advance(|r| r.reconcile(&trial_b)).unwrap();
                let mut monitor = HealthMonitor::new(store.record(), &trial_b).unwrap();
                drop(store);
                assert!(has_active_recovery_transaction_at(&rec_dir).unwrap());

                let mut proof = None;
                let mut sample_count = 0u64;
                let mut last_uptime = 15_000u64;
                for uptime in (15_000u64..=85_000).step_by(2_000) {
                    sample_count += 1;
                    last_uptime = uptime;
                    proof = monitor
                        .observe(Some(HealthSample {
                            uptime_ms: uptime,
                            instance: AppInstance {
                                pid: 42,
                                start_ticks: 100,
                                invocation_id: "a".repeat(32),
                            },
                            build_id: image2.build_id.clone(),
                            executable_verified: true,
                            state_writable: true,
                            control_response: sample_count,
                            presented_frames: sample_count * 10,
                        }))
                        .unwrap();
                    if proof.is_some() {
                        break;
                    }
                }
                let mut confirmed_trial_b = trial_b.clone();
                confirmed_trial_b.uptime_ms = last_uptime;
                let mut store = RecoveryStore::open(&rec_dir).unwrap();
                let _ = store
                    .advance(|r| r.health_confirmed(proof.unwrap(), &confirmed_trial_b))
                    .unwrap();
                drop(store);
                assert!(has_active_recovery_transaction_at(&rec_dir).unwrap());

                // 4. Terminal Committed transaction -> false (must NOT suppress escalation!).
                let mut promoted_b = confirmed_trial_b;
                promoted_b.default_slot = Some(Slot::B);
                let mut store = RecoveryStore::open(&rec_dir).unwrap();
                let _ = store.advance(|r| r.finish_promotion(&promoted_b)).unwrap();
                assert_eq!(
                    store.record().transaction().unwrap().phase,
                    Phase::Committed
                );
                let history_b = store.record().image_history();
                drop(store);
                assert!(!has_active_recovery_transaction_at(&rec_dir).unwrap());

                // 5. Terminal RolledBack transaction -> false as well.
                let normal_b = BootObservation {
                    binding: binding.clone(),
                    boot_id: "33333333-3333-4333-8333-333333333333".into(),
                    uptime_ms: 10_000,
                    actual_slot: Some(Slot::B),
                    actual_build_id: Some(image2.build_id.clone()),
                    recovery_protocol: RECOVERY_PROTOCOL,
                    default_slot: Some(Slot::B),
                    tryboot: false,
                    trial_id: None,
                };
                let image3 = feed::descriptor(FeedChannel::Release, 3);
                let transport3 = signed
                    .publish(
                        2,
                        &[image3],
                        feed::EXPIRES.parse().unwrap(),
                        feed::Fault::None,
                    )
                    .await;
                let candidate3 = feed::candidate(
                    trust
                        .refresh(
                            Arc::new(transport3),
                            feed::time(),
                            FeedChannel::Release,
                            &feed::device(),
                            &history_b,
                        )
                        .await
                        .unwrap(),
                );
                let mut store = RecoveryStore::open(&rec_dir).unwrap();
                let _ = store
                    .advance(|r| r.begin(&candidate3, &normal_b, &capability))
                    .unwrap();
                drop(store);
                assert!(has_active_recovery_transaction_at(&rec_dir).unwrap());

                let mut store = RecoveryStore::open(&rec_dir).unwrap();
                let _ = store
                    .advance(|r| r.fail(FailureReason::InstallationFailed, &normal_b))
                    .unwrap();
                assert_eq!(
                    store.record().transaction().unwrap().phase,
                    Phase::RolledBack
                );
                drop(store);
                assert!(!has_active_recovery_transaction_at(&rec_dir).unwrap());
            });
    }

    #[test]
    fn tryboot_file_parser_accepts_only_exact_four_byte_values() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tryboot");
        fs::write(&path, [0, 0, 0, 0]).unwrap();
        assert!(!read_tryboot_file(&path).unwrap());
        fs::write(&path, [0, 0, 0, 1]).unwrap();
        assert!(read_tryboot_file(&path).unwrap());
        for bad in [
            &[][..],
            &[0, 0, 0][..],
            &[0, 0, 0, 2][..],
            &[0, 0, 0, 0, 0][..],
        ] {
            fs::write(&path, bad).unwrap();
            assert!(read_tryboot_file(&path).is_err());
        }
    }

    #[test]
    fn breaker_rejects_public_permissions_and_symlinks() {
        let (_root, dir, uid) = private_breaker_dir();
        let state = BreakerState {
            schema: BREAKER_SCHEMA,
            reboots: vec![],
        };
        save_breaker(&dir, uid, &state).unwrap();
        fs::set_permissions(
            dir.join(RECOVERY_BREAKER_FILE),
            fs::Permissions::from_mode(0o644),
        )
        .unwrap();
        assert!(load_breaker(&dir, uid).is_err());
        fs::remove_file(dir.join(RECOVERY_BREAKER_FILE)).unwrap();
        std::os::unix::fs::symlink("/etc/hostname", dir.join(RECOVERY_BREAKER_FILE)).unwrap();
        assert!(load_breaker(&dir, uid).is_err());
    }
}
