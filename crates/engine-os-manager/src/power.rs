//! Controlled device power transitions and bounded normal-boot crash-loop
//! recovery (#1282).
//!
//! Neither user-initiated Restart/Shut Down nor self-healing kiosk escalation
//! ever touches `/boot` or `/dev/watchdog0`, and neither interrupts an active
//! OTA installation or OTA trial boot.
use crate::{Error, Result, linux, recovery_status, service};
use engine_ota::RecoveryStore;
use engine_ota::coordinator::RecoveryStage;
use engine_ota::install_lock::InstallLock;
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

pub const RECOVERY_BREAKER_DIR: &str = "/data/spacewars-system";
pub const RECOVERY_BREAKER_FILE: &str = "kiosk-recovery.json";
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
    SkippedTrialBoot,
    SkippedOtaBusy,
    SkippedRecoveryActive,
    SkippedDuplicateBoot,
    SkippedRateLimited { recent_reboots: usize },
}

/// Abstract OS hooks so both user power controls and crash-loop escalation can
/// be exhaustively tested without touching D-Bus, `/boot`, or real reboots.
trait PowerHost {
    type Guard;

    fn boot_id(&self) -> Result<String>;
    fn uptime_ms(&self) -> Result<u64>;
    fn tryboot(&self) -> Result<bool>;
    fn try_acquire_install_lock(&self) -> std::result::Result<Self::Guard, LockError>;
    fn recovery_stage(&self, boot_id: &str, uptime_ms: u64) -> Option<RecoveryStage>;
    fn has_active_recovery_transaction(&self) -> Result<bool>;
    fn trusted_utc_us(&self) -> Option<u64>;
    fn trigger_power(&self, action: PowerAction) -> Result<()>;
}

#[derive(Debug)]
enum LockError {
    Busy,
    Other(Error),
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

    fn recovery_stage(&self, boot_id: &str, uptime_ms: u64) -> Option<RecoveryStage> {
        recovery_status::read(boot_id, uptime_ms)
            .report
            .map(|report| report.progress.stage)
    }

    fn has_active_recovery_transaction(&self) -> Result<bool> {
        match fs::symlink_metadata(&self.recovery_dir) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error.into()),
            Ok(_) => {
                let store = RecoveryStore::open(&self.recovery_dir)?;
                Ok(store.record().transaction().is_some())
            }
        }
    }

    fn trusted_utc_us(&self) -> Option<u64> {
        let status = service::read_status(&self.status_socket).ok()?;
        status.time.usable.then_some(status.time.utc_us).flatten()
    }

    fn trigger_power(&self, action: PowerAction) -> Result<()> {
        futures_lite::future::block_on(futures_lite::future::or(
            request_system_power(action),
            async {
                async_io::Timer::after(DBUS_TIMEOUT).await;
                Err(Error::Invalid(format!(
                    "{} request timed out waiting for systemd/logind",
                    action.as_str()
                )))
            },
        ))
    }
}

/// Serializes user-initiated power requests inside `spacewars-system.service`
/// and retains `InstallLock` once a transition has been queued with PID 1 so
/// no automatic OTA write can race with shutdown.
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
        if let Some(stage) = self.host.recovery_stage(&boot_id, uptime_ms)
            && !is_settled_recovery_stage(stage)
        {
            return Err(Error::Invalid(
                "an update or recovery operation is in progress; wait for it to finish".into(),
            ));
        }
        self.host.trigger_power(action)?;
        *guard = Some(lock);
        Ok(PowerAccepted {
            schema: 1,
            power: PowerResult { action },
        })
    }
}

fn is_settled_recovery_stage(stage: RecoveryStage) -> bool {
    matches!(
        stage,
        RecoveryStage::Healthy | RecoveryStage::Unprovisioned | RecoveryStage::BootstrapConfirmed
    )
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

/// Clears any stale tryboot reboot parameter through logind, verifies it read
/// back empty, and starts the requested systemd target (`reboot.target` or
/// `poweroff.target`).
async fn request_system_power(action: PowerAction) -> Result<()> {
    let connection = zbus::connection::Builder::system()
        .map_err(dbus_error)?
        .method_timeout(Duration::from_secs(2))
        .build()
        .await
        .map_err(dbus_error)?;
    request_system_power_on(&connection, action).await
}

async fn request_system_power_on(connection: &zbus::Connection, action: PowerAction) -> Result<()> {
    let login = zbus::Proxy::new(
        connection,
        "org.freedesktop.login1",
        "/org/freedesktop/login1",
        "org.freedesktop.login1.Manager",
    )
    .await
    .map_err(dbus_error)?;
    login
        .call::<_, _, ()>("SetRebootParameter", &("",))
        .await
        .map_err(dbus_error)?;
    let properties = zbus::Proxy::new(
        connection,
        "org.freedesktop.login1",
        "/org/freedesktop/login1",
        "org.freedesktop.DBus.Properties",
    )
    .await
    .map_err(dbus_error)?;
    let value: zbus::zvariant::OwnedValue = properties
        .call(
            "Get",
            &("org.freedesktop.login1.Manager", "RebootParameter"),
        )
        .await
        .map_err(dbus_error)?;
    let parameter: String = value.try_into().map_err(dbus_error)?;
    if !parameter.is_empty() {
        return Err(Error::Invalid(
            "logind reboot parameter did not clear before power transition".into(),
        ));
    }
    let manager = zbus::Proxy::new(
        connection,
        "org.freedesktop.systemd1",
        "/org/freedesktop/systemd1",
        "org.freedesktop.systemd1.Manager",
    )
    .await
    .map_err(dbus_error)?;
    let _: zbus::zvariant::OwnedObjectPath = manager
        .call(
            "StartUnit",
            &(action.systemd_target(), "replace-irreversibly"),
        )
        .await
        .map_err(dbus_error)?;
    Ok(())
}

fn dbus_error(error: impl std::fmt::Display) -> Error {
    Error::Invalid(format!("system power D-Bus request failed: {error}"))
}

/// Bounded self-healing escalation invoked by `spacewars-kiosk-escalate.service`
/// after `spacewars-kiosk.service` hits its normal-boot crash/hang burst limit.
pub fn run_kiosk_escalation() -> Result<EscalationOutcome> {
    let host = LinuxPowerHost::default();
    let outcome = escalate_with(&host, Path::new(RECOVERY_BREAKER_DIR), 0)?;
    if matches!(outcome, EscalationOutcome::RebootRequested { .. }) {
        // Hold briefly so PID 1 begins stopping services before this oneshot exits.
        std::thread::sleep(Duration::from_secs(5));
    }
    Ok(outcome)
}

fn escalate_with<H: PowerHost>(
    host: &H,
    breaker_dir: &Path,
    expected_uid: u32,
) -> Result<EscalationOutcome> {
    // 1. Never escalate during an OTA trial boot (or if tryboot state is ambiguous).
    if host.tryboot().unwrap_or(true) {
        tracing::info!("skipping kiosk crash-loop reboot: firmware tryboot is active or unknown");
        return Ok(EscalationOutcome::SkippedTrialBoot);
    }

    // 2. Never race with an active OTA installation or recovery observer.
    let _lock = match host.try_acquire_install_lock() {
        Ok(lock) => lock,
        Err(LockError::Busy) => {
            tracing::info!(
                "skipping kiosk crash-loop reboot: OTA install or recovery lock is busy"
            );
            return Ok(EscalationOutcome::SkippedOtaBusy);
        }
        Err(LockError::Other(error)) => return Err(error),
    };

    // 3. Require settled startup recovery status on this boot and no active OTA transaction.
    let boot_id = host.boot_id()?;
    let uptime_ms = host.uptime_ms()?;
    let Some(stage) = host.recovery_stage(&boot_id, uptime_ms) else {
        tracing::info!(
            "skipping kiosk crash-loop reboot: startup recovery status is not yet settled"
        );
        return Ok(EscalationOutcome::SkippedRecoveryActive);
    };
    if !is_settled_recovery_stage(stage) {
        tracing::info!(
            ?stage,
            "skipping kiosk crash-loop reboot: recovery stage is not settled"
        );
        return Ok(EscalationOutcome::SkippedRecoveryActive);
    }
    if host.has_active_recovery_transaction()? {
        tracing::info!(
            "skipping kiosk crash-loop reboot: an uncommitted OTA recovery transaction exists"
        );
        return Ok(EscalationOutcome::SkippedRecoveryActive);
    }

    // 4. Enforce the durable rolling-hour boot-loop breaker before requesting reboot.
    let mut state = load_breaker(breaker_dir, expected_uid)?;
    if state.reboots.iter().any(|entry| entry.boot_id == boot_id) {
        tracing::warn!(
            %boot_id,
            "skipping kiosk crash-loop reboot: this boot already escalated once"
        );
        return Ok(EscalationOutcome::SkippedDuplicateBoot);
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
        return Ok(EscalationOutcome::SkippedRateLimited { recent_reboots });
    }

    state.schema = BREAKER_SCHEMA;
    state.reboots.push(RebootRecord {
        boot_id,
        utc_us: trusted_utc_us,
        uptime_ms,
    });
    save_breaker(breaker_dir, expected_uid, &state)?;
    let recent_reboots = state.reboots.len();
    tracing::warn!(
        recent_reboots,
        limit = MAX_REBOOTS_PER_HOUR,
        "kiosk hit crash-loop burst limit on settled normal boot; requesting clean reboot"
    );
    host.trigger_power(PowerAction::Restart)?;
    Ok(EscalationOutcome::RebootRequested { recent_reboots })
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
            // entries until a boot stays healthy for a full hour.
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

fn load_breaker(dir: &Path, expected_uid: u32) -> Result<BreakerState> {
    check_private(&fs::symlink_metadata(dir)?, expected_uid, true)?;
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
    use std::sync::atomic::{AtomicBool, Ordering};

    struct FakeHost {
        boot_id: RefCell<String>,
        uptime_ms: Cell<u64>,
        tryboot: Cell<Option<bool>>,
        lock_busy: Arc<AtomicBool>,
        stage: Cell<Option<RecoveryStage>>,
        active_tx: Cell<bool>,
        trusted_utc_us: Cell<Option<u64>>,
        fail_power: Cell<bool>,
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
                stage: Cell::new(Some(RecoveryStage::Healthy)),
                active_tx: Cell::new(false),
                trusted_utc_us: Cell::new(Some(1_798_690_000_000_000)),
                fail_power: Cell::new(false),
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

        fn recovery_stage(&self, _boot_id: &str, _uptime_ms: u64) -> Option<RecoveryStage> {
            self.stage.get()
        }

        fn has_active_recovery_transaction(&self) -> Result<bool> {
            Ok(self.active_tx.get())
        }

        fn trusted_utc_us(&self) -> Option<u64> {
            self.trusted_utc_us.get()
        }

        fn trigger_power(&self, action: PowerAction) -> Result<()> {
            if self.fail_power.get() {
                return Err(Error::Invalid("dbus failure".into()));
            }
            self.actions.borrow_mut().push(action);
            Ok(())
        }
    }

    fn private_dir() -> (tempfile::TempDir, u32) {
        let dir = tempfile::tempdir().unwrap();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
        (dir, unsafe { libc::geteuid() })
    }

    #[test]
    fn user_power_requests_check_ota_lock_and_recovery_and_hold_lock_once_queued() {
        // Busy OTA install lock refuses restart cleanly.
        let busy = FakeHost::settled("boot-1");
        busy.lock_busy.store(true, Ordering::SeqCst);
        let controller = ControllerCore::new(busy);
        let err = controller.request(PowerAction::Restart).unwrap_err();
        assert!(err.to_string().contains("update or recovery"));

        // Active recovery observation also refuses shut down.
        let observing = FakeHost::settled("boot-2");
        observing.stage.set(Some(RecoveryStage::Observing));
        let controller = ControllerCore::new(observing);
        let err = controller.request(PowerAction::ShutDown).unwrap_err();
        assert!(err.to_string().contains("update or recovery"));

        // Failed D-Bus call releases the install lock so the user can retry.
        let failing = FakeHost::settled("boot-3");
        let lock_flag = Arc::clone(&failing.lock_busy);
        failing.fail_power.set(true);
        let controller = ControllerCore::new(failing);
        assert!(controller.request(PowerAction::Restart).is_err());
        assert!(!lock_flag.load(Ordering::SeqCst));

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
    fn escalation_skips_during_trial_boot_busy_ota_or_unsettled_recovery() {
        let (dir, uid) = private_dir();

        // Trial boot (tryboot == 1).
        let host = FakeHost::settled("trial-1");
        host.tryboot.set(Some(true));
        assert_eq!(
            escalate_with(&host, dir.path(), uid).unwrap(),
            EscalationOutcome::SkippedTrialBoot
        );
        assert!(host.actions.borrow().is_empty());

        // Ambiguous/unreadable tryboot fails closed.
        host.tryboot.set(None);
        assert_eq!(
            escalate_with(&host, dir.path(), uid).unwrap(),
            EscalationOutcome::SkippedTrialBoot
        );

        // Busy OTA lock skips cleanly.
        host.tryboot.set(Some(false));
        host.lock_busy.store(true, Ordering::SeqCst);
        assert_eq!(
            escalate_with(&host, dir.path(), uid).unwrap(),
            EscalationOutcome::SkippedOtaBusy
        );
        host.lock_busy.store(false, Ordering::SeqCst);

        // Unsettled or missing recovery status skips cleanly.
        for stage in [
            None,
            Some(RecoveryStage::Starting),
            Some(RecoveryStage::Observing),
            Some(RecoveryStage::Promoting),
            Some(RecoveryStage::RollingBack),
            Some(RecoveryStage::RebootRequested),
            Some(RecoveryStage::Blocked),
        ] {
            host.stage.set(stage);
            assert_eq!(
                escalate_with(&host, dir.path(), uid).unwrap(),
                EscalationOutcome::SkippedRecoveryActive,
                "{stage:?}"
            );
        }

        // Active recovery transaction skips even if status was stale/settled.
        host.stage.set(Some(RecoveryStage::Healthy));
        host.active_tx.set(true);
        assert_eq!(
            escalate_with(&host, dir.path(), uid).unwrap(),
            EscalationOutcome::SkippedRecoveryActive
        );
        assert!(host.actions.borrow().is_empty());
    }

    #[test]
    fn escalation_rate_limits_at_two_reboots_per_hour_online_and_offline() {
        let (dir, uid) = private_dir();
        let host = FakeHost::settled("boot-1");
        let base_utc = 1_798_690_000_000_000u64;
        host.trusted_utc_us.set(Some(base_utc));

        // 1st escalation succeeds.
        assert_eq!(
            escalate_with(&host, dir.path(), uid).unwrap(),
            EscalationOutcome::RebootRequested { recent_reboots: 1 }
        );
        // Same boot cannot escalate twice.
        assert_eq!(
            escalate_with(&host, dir.path(), uid).unwrap(),
            EscalationOutcome::SkippedDuplicateBoot
        );

        // 2nd escalation 10 minutes later on a new boot succeeds.
        *host.boot_id.borrow_mut() = "boot-2".into();
        host.trusted_utc_us.set(Some(base_utc + 600_000_000));
        assert_eq!(
            escalate_with(&host, dir.path(), uid).unwrap(),
            EscalationOutcome::RebootRequested { recent_reboots: 2 }
        );

        // 3rd escalation 20 minutes later is capped by the boot-loop breaker.
        *host.boot_id.borrow_mut() = "boot-3".into();
        host.trusted_utc_us.set(Some(base_utc + 1_200_000_000));
        assert_eq!(
            escalate_with(&host, dir.path(), uid).unwrap(),
            EscalationOutcome::SkippedRateLimited { recent_reboots: 2 }
        );
        assert_eq!(host.actions.borrow().len(), 2);

        // After 61 minutes, boot-1's record expires and one reboot slot re-opens.
        *host.boot_id.borrow_mut() = "boot-4".into();
        host.trusted_utc_us.set(Some(base_utc + 3_660_000_000));
        assert_eq!(
            escalate_with(&host, dir.path(), uid).unwrap(),
            EscalationOutcome::RebootRequested { recent_reboots: 2 }
        );

        // Offline (no trusted UTC): breaker still caps at 2 reboots and resets
        // only after a boot survives a full hour of uptime.
        let (offline_dir, uid) = private_dir();
        let offline = FakeHost::settled("off-1");
        offline.trusted_utc_us.set(None);
        offline.stage.set(Some(RecoveryStage::Unprovisioned));
        assert_eq!(
            escalate_with(&offline, offline_dir.path(), uid).unwrap(),
            EscalationOutcome::RebootRequested { recent_reboots: 1 }
        );
        *offline.boot_id.borrow_mut() = "off-2".into();
        assert_eq!(
            escalate_with(&offline, offline_dir.path(), uid).unwrap(),
            EscalationOutcome::RebootRequested { recent_reboots: 2 }
        );
        *offline.boot_id.borrow_mut() = "off-3".into();
        assert_eq!(
            escalate_with(&offline, offline_dir.path(), uid).unwrap(),
            EscalationOutcome::SkippedRateLimited { recent_reboots: 2 }
        );
        // Once a boot stays up for >= 1 hour, the rolling budget resets.
        *offline.boot_id.borrow_mut() = "off-4".into();
        offline.uptime_ms.set(RATE_LIMIT_WINDOW_MS);
        assert_eq!(
            escalate_with(&offline, offline_dir.path(), uid).unwrap(),
            EscalationOutcome::RebootRequested { recent_reboots: 1 }
        );
    }

    #[test]
    fn corrupt_or_unsafe_breaker_file_fails_closed() {
        let (dir, uid) = private_dir();
        let path = dir.path().join(RECOVERY_BREAKER_FILE);
        fs::write(&path, b"not valid json").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        let host = FakeHost::settled("boot-corrupt");
        assert!(escalate_with(&host, dir.path(), uid).is_err());
        assert!(host.actions.borrow().is_empty());

        // Group-readable breaker file is rejected.
        fs::write(&path, b"{\"schema\":1,\"reboots\":[]}").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
        assert!(escalate_with(&host, dir.path(), uid).is_err());
    }

    #[test]
    fn read_tryboot_file_distinguishes_normal_trial_and_invalid() {
        let dir = tempfile::tempdir().unwrap();
        let normal = dir.path().join("normal");
        fs::write(&normal, [0u8, 0, 0, 0]).unwrap();
        assert!(!read_tryboot_file(&normal).unwrap());

        let trial = dir.path().join("trial");
        fs::write(&trial, [0u8, 0, 0, 1]).unwrap();
        assert!(read_tryboot_file(&trial).unwrap());

        let bad = dir.path().join("bad");
        fs::write(&bad, [0u8, 0, 0, 2]).unwrap();
        assert!(read_tryboot_file(&bad).is_err());
    }
}
