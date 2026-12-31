//! Saved device time zone preference, persisted under `/data/spacewars-system/timezone`
//! so it survives reboots and A/B rootfs OTA updates.
//!
//! Changes validate the requested IANA time zone name against the installed
//! zoneinfo database, persist atomically via [`Saved`], and atomically update
//! `/run/spacewars-timezone/localtime` (the symlink target of `/etc/localtime`
//! on kiosk images) under one writer lock so persisted state and runtime
//! localtime cannot reorder or desynchronize.
use crate::saved_state::{Revised, Saved};
use crate::schedule_store::StateRecord;
use crate::{Error, Result};
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

pub const STATE_DIRECTORY: &str = "/data/spacewars-system/timezone";
pub const RUNTIME_LOCALTIME_PATH: &str = "/run/spacewars-timezone/localtime";
pub const ZONEINFO_ROOT: &str = "/usr/share/zoneinfo";
pub const DEFAULT_TIMEZONE: &str = "America/Los_Angeles";
const MAX_ZONE_LEN: usize = 128;
const MAX_TZIF_BYTES: u64 = 128 * 1024;
const MAX_ERROR_BYTES: usize = 160;
static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Status {
    /// Zero until the first saved change; each saved change adds one.
    pub generation: u64,
    /// Active IANA time zone name, such as `America/New_York`.
    pub zone: String,
    /// Non-empty when persisting succeeded or state opened, but updating the
    /// runtime `/run/spacewars-timezone/localtime` symlink failed and is pending retry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_error: Option<String>,
}

/// Later timezone state belongs in a store of its own. An image rolled back
/// to this version refuses a record with a field it does not know.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    schema: u32,
    generation: u64,
    zone: String,
}

impl StateRecord for Record {
    fn initial() -> Self {
        Self {
            schema: 1,
            generation: 0,
            zone: DEFAULT_TIMEZONE.to_owned(),
        }
    }

    fn generation(&self) -> u64 {
        self.generation
    }

    fn validate(&self) -> Result<()> {
        if self.schema != 1 || !valid_zone_syntax(&self.zone) {
            return Err(invalid("invalid timezone record"));
        }
        Ok(())
    }
}

impl Revised for Record {
    fn at(mut self, generation: u64) -> Self {
        self.generation = generation;
        self
    }
}

/// Syntactic check for an IANA time zone identifier. Prevents path traversal,
/// meta-directories (`posix`, `right`), dynamic aliases (`localtime`), and
/// non-zoneinfo data files.
pub fn valid_zone_syntax(zone: &str) -> bool {
    if zone.is_empty() || zone.len() > MAX_ZONE_LEN || zone.starts_with('/') || zone.ends_with('/')
    {
        return false;
    }
    let mut parts = zone.split('/');
    let Some(first) = parts.next() else {
        return false;
    };
    if matches!(
        first,
        "posix"
            | "right"
            | "localtime"
            | "posixrules"
            | "tzdata.zi"
            | "leapseconds"
            | "leap-seconds.list"
            | "zone.tab"
            | "zone1970.tab"
            | "iso3166.tab"
            | "SECURITY"
    ) {
        return false;
    }
    for segment in std::iter::once(first).chain(parts) {
        if segment.is_empty()
            || segment == "."
            || segment == ".."
            || segment.starts_with('.')
            || !segment
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'+' | b'.'))
        {
            return false;
        }
    }
    true
}

/// Validates that `zone` is a syntactically valid IANA identifier backed by a
/// real TZif file inside `zoneinfo_root`, returning both the parsed [`TimeZone`]
/// and its canonical file path inside `zoneinfo_root`.
fn load_zone_resolved(zone: &str, zoneinfo_root: &Path) -> Result<(TimeZone, PathBuf)> {
    if !valid_zone_syntax(zone) {
        return Err(invalid("invalid time zone identifier"));
    }
    let root = fs::canonicalize(zoneinfo_root)
        .map_err(|_| invalid("zoneinfo directory is unavailable"))?;
    let candidate = zoneinfo_root.join(zone);
    let resolved =
        fs::canonicalize(&candidate).map_err(|_| invalid("unknown or uninstalled time zone"))?;
    if !resolved.starts_with(&root) {
        return Err(invalid("time zone resolves outside zoneinfo directory"));
    }
    let metadata = fs::metadata(&resolved)?;
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > MAX_TZIF_BYTES {
        return Err(invalid("time zone entry is not a valid TZif file"));
    }
    let bytes = fs::read(&resolved)?;
    if !bytes.starts_with(b"TZif") {
        return Err(invalid("time zone file is not in TZif format"));
    }
    let parsed =
        TimeZone::tzif(zone, &bytes).map_err(|_| invalid("time zone file could not be parsed"))?;
    Ok((parsed, resolved))
}

/// Validates that `zone` is a syntactically valid IANA identifier backed by a
/// real TZif file inside `zoneinfo_root`, and returns the parsed [`TimeZone`].
pub fn load_zone(zone: &str, zoneinfo_root: &Path) -> Result<TimeZone> {
    load_zone_resolved(zone, zoneinfo_root).map(|(tz, _)| tz)
}

/// Atomically updates `localtime_path` to symlink to the validated canonical
/// TZif target inside `zoneinfo_root`. Fails loudly if the parent directory is
/// missing or the replacement fails.
pub fn apply_localtime(zone: &str, zoneinfo_root: &Path, localtime_path: &Path) -> Result<()> {
    let (_, target) = load_zone_resolved(zone, zoneinfo_root)?;
    let Some(parent) = localtime_path.parent() else {
        return Err(invalid("localtime path has no parent directory"));
    };
    if !parent.is_dir() {
        return Err(invalid("runtime localtime directory is unavailable"));
    }
    let nonce = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(".localtime.tmp.{}.{nonce}", std::process::id()));
    let _ = fs::remove_file(&tmp);
    symlink(&target, &tmp)?;
    if let Err(error) = fs::rename(&tmp, localtime_path) {
        let _ = fs::remove_file(&tmp);
        return Err(error.into());
    }
    Ok(())
}

/// The device service's single owner of the saved time zone preference.
pub struct Preference {
    saved: Saved<Record>,
    zoneinfo_root: PathBuf,
    localtime_path: PathBuf,
    /// Serializes durable saves, runtime symlink updates, and status snapshots
    /// so concurrent callers can never apply `/run/spacewars-timezone/localtime`
    /// out of order relative to `/data/spacewars-system/timezone`.
    writer: Mutex<Option<String>>,
}

impl Preference {
    /// Creates nothing: a unit keeping the default has no directory on `/data`.
    pub fn open(path: &Path) -> Self {
        Self::open_with_paths(
            path,
            Path::new(ZONEINFO_ROOT),
            Path::new(RUNTIME_LOCALTIME_PATH),
        )
    }

    pub fn open_with_paths(path: &Path, zoneinfo_root: &Path, localtime_path: &Path) -> Self {
        Self {
            saved: Saved::open("timezone", path),
            zoneinfo_root: zoneinfo_root.to_path_buf(),
            localtime_path: localtime_path.to_path_buf(),
            writer: Mutex::new(None),
        }
    }

    /// Applies the current saved (or default) zone to `/run/spacewars-timezone/localtime`
    /// under the writer lock. Records any failure in `status().runtime_error` so
    /// status readers observe it and the daemon can retry.
    pub fn apply_runtime_localtime(&self) {
        let Ok(mut runtime_error) = self.writer.lock() else {
            return;
        };
        let Some(current) = self.saved.read() else {
            return;
        };
        match apply_localtime(&current.zone, &self.zoneinfo_root, &self.localtime_path) {
            Ok(()) => {
                if runtime_error.take().is_some() {
                    tracing::info!(zone = %current.zone, "runtime localtime recovered");
                } else {
                    tracing::info!(zone = %current.zone, "applied persisted runtime localtime");
                }
            }
            Err(error) => {
                let message = bounded_error(&error);
                if runtime_error.as_deref() != Some(message.as_str()) {
                    tracing::warn!(%error, zone = %current.zone, "could not update runtime localtime symlink");
                }
                *runtime_error = Some(message);
            }
        }
    }

    /// Retries runtime localtime application only when a prior startup or save
    /// attempt left a pending `runtime_error`.
    pub fn retry_runtime_localtime(&self) {
        let needs_retry = self
            .writer
            .lock()
            .map(|guard| guard.is_some())
            .unwrap_or(false);
        if needs_retry {
            self.apply_runtime_localtime();
        }
    }

    /// `None` while saved state is unreadable.
    pub fn status(&self) -> Option<Status> {
        let runtime_error = self.writer.lock().ok()?.clone();
        self.saved
            .read()
            .as_ref()
            .map(|record| status(record, runtime_error))
    }

    /// Active [`TimeZone`] for immediate local-time calculations (such as
    /// `install_admission`'s daily automatic update window).
    ///
    /// Never falls back to `TimeZone::try_system()`: if an explicitly saved
    /// zone is missing from `zoneinfo_root` (for example after a rollback or
    /// tzdata change), returns `None` so automatic installation stays gated
    /// as `time-unknown`.
    pub fn active_zone(&self) -> Option<TimeZone> {
        let current = self.status()?;
        load_zone(&current.zone, &self.zoneinfo_root).ok()
    }

    /// Validates `zone`, persists durably, and updates the runtime localtime
    /// symlink under one serialized lock before returning the confirmed status.
    ///
    /// If persisting succeeds but updating `/run/spacewars-timezone/localtime`
    /// fails, the durable preference is retained, `status().runtime_error` is
    /// populated for retry, and this call returns an error instead of falsely
    /// confirming runtime application.
    pub fn change(&self, zone: &str) -> Result<Status> {
        self.change_with_hook(zone, || {})
    }

    fn change_with_hook(&self, zone: &str, before_apply: impl FnOnce()) -> Result<Status> {
        let trimmed = zone.trim();
        let _ = load_zone(trimmed, &self.zoneinfo_root)?;
        let mut runtime_error = self
            .writer
            .lock()
            .map_err(|_| invalid("timezone lock poisoned"))?;
        let record = self.saved.change(|current| {
            Ok(Record {
                zone: trimmed.to_owned(),
                ..current.clone()
            })
        })?;
        before_apply();
        match apply_localtime(&record.zone, &self.zoneinfo_root, &self.localtime_path) {
            Ok(()) => {
                *runtime_error = None;
                Ok(status(&record, None))
            }
            Err(error) => {
                let message = bounded_error(&error);
                tracing::warn!(%error, zone = %record.zone, "saved timezone but could not update runtime localtime");
                *runtime_error = Some(message);
                Err(error)
            }
        }
    }
}

fn status(record: &Record, runtime_error: Option<String>) -> Status {
    Status {
        generation: record.generation,
        zone: record.zone.clone(),
        runtime_error,
    }
}

fn bounded_error(error: &Error) -> String {
    let text = error.to_string().replace(['\n', '\r'], " ");
    let mut out = String::new();
    for ch in text.chars() {
        if out.len() + ch.len_utf8() > MAX_ERROR_BYTES {
            break;
        }
        out.push(ch);
    }
    out
}

fn invalid(message: &str) -> Error {
    Error::Invalid(message.into())
}

#[cfg(test)]
#[path = "timezone_tests.rs"]
mod tests;
