//! Saved device time zone preference, persisted under `/data/spacewars-system/timezone`
//! so it survives reboots and A/B rootfs OTA updates.
//!
//! Changes validate the requested IANA time zone name against the installed
//! zoneinfo database, persist atomically via [`Saved`], and atomically update
//! `/run/spacewars-timezone/localtime` (the symlink target of `/etc/localtime`
//! on kiosk images) so both OS tools and device services reflect the zone
//! immediately.
use crate::saved_state::{Revised, Saved};
use crate::schedule_store::StateRecord;
use crate::{Error, Result};
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const STATE_DIRECTORY: &str = "/data/spacewars-system/timezone";
pub const RUNTIME_LOCALTIME_PATH: &str = "/run/spacewars-timezone/localtime";
pub const ZONEINFO_ROOT: &str = "/usr/share/zoneinfo";
pub const DEFAULT_TIMEZONE: &str = "America/Los_Angeles";
const MAX_ZONE_LEN: usize = 128;
const MAX_TZIF_BYTES: u64 = 128 * 1024;
static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Status {
    /// Zero until the first saved change; each saved change adds one.
    pub generation: u64,
    /// Active IANA time zone name, such as `America/New_York`.
    pub zone: String,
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
/// meta-directories (`posix`, `right`), and non-zoneinfo data files.
pub fn valid_zone_syntax(zone: &str) -> bool {
    if zone.is_empty()
        || zone.len() > MAX_ZONE_LEN
        || zone.starts_with('/')
        || zone.ends_with('/')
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
/// real TZif file inside `zoneinfo_root`, and returns the parsed [`TimeZone`].
pub fn load_zone(zone: &str, zoneinfo_root: &Path) -> Result<TimeZone> {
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
    TimeZone::tzif(zone, &bytes).map_err(|_| invalid("time zone file could not be parsed"))
}

/// Atomically updates `localtime_path` to symlink to `zoneinfo_root/<zone>`.
/// If `localtime_path`'s parent directory does not exist (for example on a host
/// without `/run/spacewars-timezone`), returns `Ok(false)`.
pub fn apply_localtime(zone: &str, zoneinfo_root: &Path, localtime_path: &Path) -> Result<bool> {
    let _ = load_zone(zone, zoneinfo_root)?;
    let Some(parent) = localtime_path.parent() else {
        return Err(invalid("localtime path has no parent directory"));
    };
    if !parent.is_dir() {
        return Ok(false);
    }
    let target = zoneinfo_root.join(zone);
    let nonce = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(".localtime.tmp.{}.{nonce}", std::process::id()));
    let _ = fs::remove_file(&tmp);
    symlink(&target, &tmp)?;
    if let Err(error) = fs::rename(&tmp, localtime_path) {
        let _ = fs::remove_file(&tmp);
        return Err(error.into());
    }
    Ok(true)
}

/// The device service's single owner of the saved time zone preference.
pub struct Preference {
    saved: Saved<Record>,
    zoneinfo_root: PathBuf,
    localtime_path: PathBuf,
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

    pub fn open_with_paths(
        path: &Path,
        zoneinfo_root: &Path,
        localtime_path: &Path,
    ) -> Self {
        Self {
            saved: Saved::open("timezone", path),
            zoneinfo_root: zoneinfo_root.to_path_buf(),
            localtime_path: localtime_path.to_path_buf(),
        }
    }

    /// Applies the current saved (or default) zone to `/run/spacewars-timezone/localtime`
    /// once on service startup. Logs and continues if the runtime directory is absent.
    pub fn apply_runtime_localtime(&self) {
        let Some(current) = self.status() else {
            return;
        };
        match apply_localtime(&current.zone, &self.zoneinfo_root, &self.localtime_path) {
            Ok(true) => tracing::info!(zone = %current.zone, "applied persisted runtime localtime"),
            Ok(false) => {}
            Err(error) => {
                tracing::warn!(%error, zone = %current.zone, "could not update runtime localtime symlink");
            }
        }
    }

    /// `None` while saved state is unreadable.
    pub fn status(&self) -> Option<Status> {
        self.saved.read().as_ref().map(status)
    }

    /// Active [`TimeZone`] for immediate local-time calculations (such as
    /// `install_admission`'s daily automatic update window).
    pub fn active_zone(&self) -> Option<TimeZone> {
        let current = self.status()?;
        load_zone(&current.zone, &self.zoneinfo_root)
            .ok()
            .or_else(|| TimeZone::get(&current.zone).ok())
            .or_else(|| TimeZone::try_system().ok())
    }

    /// Validates `zone`, persists durably, and updates the runtime localtime
    /// symlink before returning the confirmed status.
    pub fn change(&self, zone: &str) -> Result<Status> {
        let trimmed = zone.trim();
        let _ = load_zone(trimmed, &self.zoneinfo_root)?;
        let saved = self
            .saved
            .change(|current| {
                Ok(Record {
                    zone: trimmed.to_owned(),
                    ..current.clone()
                })
            })
            .map(|record| status(&record))?;
        if let Err(error) = apply_localtime(&saved.zone, &self.zoneinfo_root, &self.localtime_path)
        {
            tracing::warn!(%error, zone = %saved.zone, "saved timezone but could not update runtime localtime");
        }
        Ok(saved)
    }
}

fn status(record: &Record) -> Status {
    Status {
        generation: record.generation,
        zone: record.zone.clone(),
    }
}

fn invalid(message: &str) -> Error {
    Error::Invalid(message.into())
}

#[cfg(test)]
#[path = "timezone_tests.rs"]
mod tests;
