//! Client host bridge to the named C3 creature brain library.
//!
//! Resolves configured brain slugs or JSON paths for live scenarios (Clock,
//! Spaceling Lab, Spacewars Surface Expedition) from either saved `Settings`
//! or explicit environment overrides (`SPACEWARS_CLOCK_DUCK_BRAIN`,
//! `SPACEWARS_SPACELING_BRAIN`, `SPACEWARS_SURFACE_PILOT_BRAIN`).

use engine_agent::creature_brains::{self, CreatureBrainEntry, LiveCreatureDriver};
use engine_common::brain_controls::BodyProfile;
use std::path::{Path, PathBuf};

pub(crate) const ENV_CLOCK_DUCK_BRAIN: &str = "SPACEWARS_CLOCK_DUCK_BRAIN";
pub(crate) const ENV_SPACELING_BRAIN: &str = "SPACEWARS_SPACELING_BRAIN";
pub(crate) const ENV_SURFACE_PILOT_BRAIN: &str = "SPACEWARS_SURFACE_PILOT_BRAIN";

pub(crate) fn library_dir() -> Option<PathBuf> {
    crate::settings::config_dir()
        .ok()
        .map(|dir| creature_brains::library_dir(&dir.join("training")))
        .or_else(|| creature_brains::default_library_dir().ok())
}

pub(crate) fn load_driver_from_dir(
    lib_dir: &Path,
    spec: &str,
    body: BodyProfile<'static>,
) -> Result<LiveCreatureDriver, String> {
    let entry: CreatureBrainEntry =
        creature_brains::load_spec(lib_dir, spec).map_err(|e| e.to_string())?;
    LiveCreatureDriver::from_entry(&entry, body).map_err(|e| e.to_string())
}

/// Resolves an optional live C3 brain driver, giving precedence to `env_var`
/// over `settings_spec` (`""`, `"none"`, or `"off"` explicitly disables the brain).
pub(crate) fn resolve_live_driver(
    settings_spec: Option<&str>,
    env_var: &str,
    body: BodyProfile<'static>,
) -> Option<LiveCreatureDriver> {
    let env_val = std::env::var(env_var).ok();
    let raw = match env_val.as_deref() {
        Some(value) => Some(value),
        None => settings_spec,
    }?;
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("none")
        || trimmed.eq_ignore_ascii_case("off")
        || trimmed.eq_ignore_ascii_case("scripted")
    {
        return None;
    }
    let Some(lib_dir) = library_dir() else {
        tracing::warn!(
            spec = trimmed,
            "cannot resolve creature brain library directory"
        );
        return None;
    };
    match load_driver_from_dir(&lib_dir, trimmed, body) {
        Ok(driver) => {
            tracing::info!(
                slug = driver.slug(),
                label = driver.label(),
                genome_id = &driver.genome_id()[..12.min(driver.genome_id().len())],
                profile = body.profile,
                "bound live C3 creature brain"
            );
            Some(driver)
        }
        Err(error) => {
            tracing::warn!(spec = trimmed, %error, "failed to load live C3 creature brain");
            None
        }
    }
}
