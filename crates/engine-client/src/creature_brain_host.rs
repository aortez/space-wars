//! Client host bridge to the named C3 creature brain library.
//!
//! Resolves configured brain slugs, JSON/zstd paths, built-in brains, or
//! multi-brain rosters (`"mix"`, `"roster"`, `"builtin"`) for live scenarios
//! (Clock, Spaceling Lab, Spacewars Surface Expedition) from either saved
//! `Settings` or explicit environment overrides (`SPACEWARS_CLOCK_DUCK_BRAIN`,
//! `SPACEWARS_SPACELING_BRAIN`, `SPACEWARS_SURFACE_PILOT_BRAIN`).

use engine_agent::creature_brains::{self, CreatureBrainEntry, LiveCreatureDriver};
use engine_common::{CreatureTask, brain_controls::BodyProfile};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub(crate) const ENV_CLOCK_DUCK_BRAIN: &str = "SPACEWARS_CLOCK_DUCK_BRAIN";
pub(crate) const ENV_CLOCK_CROW_BRAIN: &str = "SPACEWARS_CLOCK_CROW_BRAIN";
pub(crate) const ENV_CLOCK_TANK_BRAIN: &str = "SPACEWARS_CLOCK_TANK_BRAIN";
pub(crate) const ENV_SPACELING_BRAIN: &str = "SPACEWARS_SPACELING_BRAIN";
pub(crate) const ENV_SURFACE_PILOT_BRAIN: &str = "SPACEWARS_SURFACE_PILOT_BRAIN";
pub(crate) const ENV_SPACEWARS_SHIP_BRAIN: &str = "SPACEWARS_SHIP_BRAIN";
pub(crate) const ENV_FALLING_BRAIN: &str = "SPACEWARS_FALLING_BRAIN";
pub(crate) const ENV_NES_BRAIN: &str = "SPACEWARS_NES_BRAIN";

/// Number of scripted personality slots (`Careful` and `Flowing`) mixed into
/// the visitor rotation when `"mix"` mode is active.
const SCRIPTED_MIX_SLOTS: usize = 2;

/// Resolved live neural brain roster for a scenario (`"mix"`, `"roster"`,
/// `"builtin"`, or a single pinned slug / file path).
pub(crate) struct LiveBrainRoster {
    drivers: Vec<LiveCreatureDriver>,
    include_scripted: bool,
}

impl LiveBrainRoster {
    pub(crate) fn single(driver: LiveCreatureDriver) -> Self {
        Self {
            drivers: vec![driver],
            include_scripted: false,
        }
    }

    pub(crate) fn from_drivers(
        drivers: Vec<LiveCreatureDriver>,
        include_scripted: bool,
    ) -> Option<Self> {
        (!drivers.is_empty()).then_some(Self {
            drivers,
            include_scripted,
        })
    }

    pub(crate) fn drivers(&self) -> &[LiveCreatureDriver] {
        &self.drivers
    }

    pub(crate) fn drivers_mut(&mut self) -> &mut [LiveCreatureDriver] {
        &mut self.drivers
    }

    pub(crate) fn clone_fresh(&self) -> Self {
        Self {
            drivers: self
                .drivers
                .iter()
                .map(LiveCreatureDriver::clone_fresh)
                .collect(),
            include_scripted: self.include_scripted,
        }
    }

    /// Deterministically selects which neural driver (or `None` for a scripted
    /// personality in `"mix"` mode) owns visit `visit_index`.
    pub(crate) fn select_visit(&self, seed: u64, visit_index: u64) -> Option<usize> {
        self.select_with_mix(seed, visit_index, self.include_scripted)
    }

    pub(crate) fn includes_scripted(&self) -> bool {
        self.include_scripted
    }

    /// The standalone pilot button can switch between the same roster with
    /// or without scripted seats without reloading the library.
    pub(crate) fn select_with_mix(
        &self,
        seed: u64,
        visit_index: u64,
        mixed: bool,
    ) -> Option<usize> {
        let neural = self.drivers.len();
        if neural == 0 {
            return None;
        }
        let total = if mixed {
            neural + SCRIPTED_MIX_SLOTS
        } else {
            neural
        };
        let slot = (seed.wrapping_add(visit_index) as usize) % total;
        (slot < neural).then_some(slot)
    }
}

pub(crate) fn resolve_tank_roster(
    library_dir_override: Option<&std::path::Path>,
    override_spec: Option<&str>,
    mode: engine_common::ClockTankBrainMode,
) -> Option<LiveBrainRoster> {
    let effective = override_spec.or_else(|| mode.roster_spec());
    if let Some(dir) = library_dir_override {
        resolve_live_roster_with_dir(
            Some(dir),
            effective,
            None,
            CreatureTask::ClockTank,
            BodyProfile::tank(),
        )
    } else {
        resolve_live_roster(
            effective,
            ENV_CLOCK_TANK_BRAIN,
            CreatureTask::ClockTank,
            BodyProfile::tank(),
        )
    }
}

pub(crate) use scenario_scorched_earth::pilot::TankHistory;

// The launcher can load scenarios on another thread. Bind its library to
// the same directory as settings.toml before starting any scenario.
static CLIENT_LIBRARY: OnceLock<PathBuf> = OnceLock::new();

pub(crate) fn init_library(config_dir: &Path) {
    CLIENT_LIBRARY.get_or_init(|| creature_brains::library_dir(&config_dir.join("training")));
}

pub(crate) fn library_dir() -> Option<PathBuf> {
    if let Some(dir) = CLIENT_LIBRARY.get() {
        return Some(dir.clone());
    }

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

fn effective_spec<'a>(
    settings_spec: Option<&'a str>,
    env_override: Option<&'a str>,
) -> Option<&'a str> {
    let raw = env_override.or(settings_spec)?;
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("none")
        || trimmed.eq_ignore_ascii_case("off")
        || trimmed.eq_ignore_ascii_case("scripted")
    {
        return None;
    }
    Some(trimmed)
}

type DriverPinKey = (Option<PathBuf>, String, Option<CreatureTask>, &'static str);
type RosterPinKey = (Option<PathBuf>, String, CreatureTask, &'static str);

#[derive(Default)]
struct SessionBrainPinCache {
    drivers: HashMap<DriverPinKey, Option<LiveCreatureDriver>>,
    rosters: HashMap<RosterPinKey, Option<LiveBrainRoster>>,
}

thread_local! {
    static IGNORE_AMBIENT_BRAIN_ENV: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static SESSION_BRAIN_PIN: RefCell<Option<SessionBrainPinCache>> = const { RefCell::new(None) };
}

/// Thread-scoped guard that pins resolved C3 creature brains and rosters in
/// memory for the lifetime of an interactive stage session so deterministic
/// rewinds, atomic rollbacks, and final renders never re-read mutable files
/// from disk.
pub(crate) struct SessionBrainPinGuard {
    prev: Option<SessionBrainPinCache>,
}

impl SessionBrainPinGuard {
    pub(crate) fn install() -> Self {
        let prev = SESSION_BRAIN_PIN
            .with(|cell| cell.borrow_mut().replace(SessionBrainPinCache::default()));
        Self { prev }
    }
}

impl Drop for SessionBrainPinGuard {
    fn drop(&mut self) {
        SESSION_BRAIN_PIN.with(|cell| {
            *cell.borrow_mut() = self.prev.take();
        });
    }
}

fn lookup_pinned_driver(key: &DriverPinKey) -> Option<Option<LiveCreatureDriver>> {
    SESSION_BRAIN_PIN.with(|cell| {
        cell.borrow()
            .as_ref()
            .and_then(|cache| cache.drivers.get(key))
            .map(|opt| opt.as_ref().map(LiveCreatureDriver::clone_fresh))
    })
}

fn store_pinned_driver(key: DriverPinKey, driver: Option<&LiveCreatureDriver>) {
    SESSION_BRAIN_PIN.with(|cell| {
        if let Some(cache) = cell.borrow_mut().as_mut() {
            cache
                .drivers
                .insert(key, driver.map(LiveCreatureDriver::clone_fresh));
        }
    });
}

fn lookup_pinned_roster(key: &RosterPinKey) -> Option<Option<LiveBrainRoster>> {
    SESSION_BRAIN_PIN.with(|cell| {
        cell.borrow()
            .as_ref()
            .and_then(|cache| cache.rosters.get(key))
            .map(|opt| opt.as_ref().map(LiveBrainRoster::clone_fresh))
    })
}

fn store_pinned_roster(key: RosterPinKey, roster: Option<&LiveBrainRoster>) {
    SESSION_BRAIN_PIN.with(|cell| {
        if let Some(cache) = cell.borrow_mut().as_mut() {
            cache
                .rosters
                .insert(key, roster.map(LiveBrainRoster::clone_fresh));
        }
    });
}

/// Thread-scoped guard suppressing ambient `SPACEWARS_*_BRAIN` env overrides
/// during deterministic offline filming (`engine-client --film`).
pub(crate) struct AmbientBrainEnvGuard(bool);

impl AmbientBrainEnvGuard {
    pub(crate) fn disable_for_film() -> Self {
        let prev = IGNORE_AMBIENT_BRAIN_ENV.with(|flag| flag.replace(true));
        Self(prev)
    }

    pub(crate) fn disable_for_linked_nes() -> Self {
        let prev = IGNORE_AMBIENT_BRAIN_ENV.with(|flag| flag.replace(true));
        Self(prev)
    }
}

impl Drop for AmbientBrainEnvGuard {
    fn drop(&mut self) {
        IGNORE_AMBIENT_BRAIN_ENV.with(|flag| flag.set(self.0));
    }
}

fn ambient_brain_env(env_var: &str) -> Option<String> {
    if IGNORE_AMBIENT_BRAIN_ENV.with(|flag| flag.get()) {
        None
    } else {
        std::env::var(env_var).ok()
    }
}

/// Resolves an optional live C3 brain driver, giving precedence to `env_var`
/// over `settings_spec` (`""`, `"none"`, `"off"`, or `"scripted"` explicitly
/// disables the brain).
pub(crate) fn resolve_live_driver(
    settings_spec: Option<&str>,
    env_var: &str,
    body: BodyProfile<'static>,
) -> Option<LiveCreatureDriver> {
    let env_val = ambient_brain_env(env_var);
    let trimmed = effective_spec(settings_spec, env_val.as_deref())?;
    let lib_dir = library_dir();
    let pin_key = (
        lib_dir.clone(),
        format!("live:{trimmed}"),
        None,
        body.profile,
    );
    if let Some(pinned) = lookup_pinned_driver(&pin_key) {
        return pinned;
    }
    if trimmed.starts_with(creature_brains::BUILTIN_PREFIX) {
        let resolved = match creature_brains::load_builtin(trimmed)
            .and_then(|entry| LiveCreatureDriver::from_entry(&entry, body))
        {
            Ok(driver) => {
                tracing::info!(
                    slug = driver.slug(),
                    label = driver.label(),
                    genome_id = &driver.genome_id()[..12.min(driver.genome_id().len())],
                    profile = body.profile,
                    "bound built-in C3 creature brain"
                );
                Some(driver)
            }
            Err(error) => {
                tracing::warn!(spec = trimmed, %error, "failed to load built-in C3 creature brain");
                None
            }
        };
        store_pinned_driver(pin_key, resolved.as_ref());
        return resolved;
    }
    let Some(lib_dir) = lib_dir else {
        tracing::warn!(
            spec = trimmed,
            "cannot resolve creature brain library directory"
        );
        store_pinned_driver(pin_key, None);
        return None;
    };
    let resolved = match load_driver_from_dir(&lib_dir, trimmed, body) {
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
    };
    store_pinned_driver(pin_key, resolved.as_ref());
    resolved
}

/// Resolves the live C3 ship brain for a `"c3 ship"` match seat:
/// 1. Explicit `SPACEWARS_SHIP_BRAIN` env override or `settings_spec`, if set
///    (`"none"`, `"off"`, or `"scripted"` explicitly disables the brain).
/// 2. Otherwise auto-selects the highest-generation compatible `SpacewarsShip`
///    brain in the local library (falling back to any bundled built-in ship
///    brain). Returns `None` when no ship brain is available so the match seat
///    falls back cleanly to scripted `MissionBot`.
pub(crate) fn resolve_c3_ship_driver(settings_spec: Option<&str>) -> Option<LiveCreatureDriver> {
    let env_val = ambient_brain_env(ENV_SPACEWARS_SHIP_BRAIN);
    let lib_dir = library_dir();
    resolve_c3_ship_driver_with_dir(lib_dir.as_deref(), settings_spec, env_val.as_deref())
}

pub(crate) fn resolve_c3_ship_driver_with_dir(
    lib_dir: Option<&Path>,
    settings_spec: Option<&str>,
    env_override: Option<&str>,
) -> Option<LiveCreatureDriver> {
    let raw = env_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| settings_spec.map(str::trim).filter(|s| !s.is_empty()));
    let pin_key = (
        lib_dir.map(Path::to_path_buf),
        format!("c3ship:{}", raw.unwrap_or("")),
        Some(CreatureTask::SpacewarsShip),
        BodyProfile::ship().profile,
    );
    if let Some(pinned) = lookup_pinned_driver(&pin_key) {
        return pinned;
    }
    let resolved = resolve_c3_ship_driver_uncached(lib_dir, raw);
    store_pinned_driver(pin_key, resolved.as_ref());
    resolved
}

fn resolve_c3_ship_driver_uncached(
    lib_dir: Option<&Path>,
    raw: Option<&str>,
) -> Option<LiveCreatureDriver> {
    if let Some(spec) = raw {
        if is_scripted_spec(spec) {
            return None;
        }
        return match resolve_explicit_driver_with_dir(
            lib_dir,
            spec,
            Some(CreatureTask::SpacewarsShip),
            BodyProfile::ship(),
        ) {
            Ok(driver) => {
                if let Some(driver) = &driver {
                    tracing::info!(
                        slug = driver.slug(),
                        label = driver.label(),
                        genome_id = &driver.genome_id()[..12.min(driver.genome_id().len())],
                        "bound configured C3 ship brain"
                    );
                }
                driver
            }
            Err(error) => {
                tracing::warn!(spec, %error, "failed to load configured C3 ship brain; falling back to scripted MissionBot");
                None
            }
        };
    }

    if let Some(dir) = lib_dir {
        let mut entries: Vec<CreatureBrainEntry> = creature_brains::list(dir)
            .entries
            .into_iter()
            .filter(|entry| entry.origin.task == CreatureTask::SpacewarsShip)
            .collect();
        entries.sort_by(|a, b| {
            b.origin
                .generation
                .unwrap_or(0)
                .cmp(&a.origin.generation.unwrap_or(0))
                .then_with(|| b.slug.cmp(&a.slug))
        });
        for entry in entries {
            if let Ok(driver) = LiveCreatureDriver::from_entry(&entry, BodyProfile::ship()) {
                tracing::info!(
                    slug = driver.slug(),
                    label = driver.label(),
                    generation = entry.origin.generation,
                    genome_id = &driver.genome_id()[..12.min(driver.genome_id().len())],
                    "auto-selected C3 ship brain from library"
                );
                return Some(driver);
            }
        }
    }

    if let Some(driver) =
        creature_brains::load_builtin_roster(Some(CreatureTask::SpacewarsShip), BodyProfile::ship())
            .into_iter()
            .next()
    {
        tracing::info!(
            slug = driver.slug(),
            label = driver.label(),
            "auto-selected built-in C3 ship brain"
        );
        return Some(driver);
    }

    tracing::warn!(
        "c3 ship controller selected with no SpacewarsShip brain installed; falling back to scripted MissionBot"
    );
    None
}

/// Optional `SPACEWARS_NES_BRAIN` override for SMB1 modes (`cadence`, `race`, `human`).
pub(crate) fn env_nes_smb_mode_override() -> Option<engine_common::NesSmbPlayerMode> {
    let raw = ambient_brain_env(ENV_NES_BRAIN)?;
    match raw.trim().to_ascii_lowercase().as_str() {
        "cadence" => Some(engine_common::NesSmbPlayerMode::Cadence),
        "race" | "cadence-vs-neural" | "race-cadence-vs-neural" => {
            Some(engine_common::NesSmbPlayerMode::RaceCadenceVsNeural)
        }
        "human" | "none" | "off" => Some(engine_common::NesSmbPlayerMode::Human),
        _ => None,
    }
}

/// Resolves an SMB1 C3 neural driver from explicit `SPACEWARS_NES_BRAIN` /
/// `settings_spec`, or otherwise auto-selects the highest-generation compatible
/// `NesSmb` / `NesSmbGym` brain from the local creature brain library.
pub(crate) fn resolve_smb_neural_driver(settings_spec: Option<&str>) -> Option<LiveCreatureDriver> {
    let env_val = ambient_brain_env(ENV_NES_BRAIN);
    let lib_dir = library_dir();
    resolve_smb_neural_driver_with_dir(lib_dir.as_deref(), settings_spec, env_val.as_deref())
}

pub(crate) fn resolve_smb_neural_driver_with_dir(
    lib_dir: Option<&Path>,
    settings_spec: Option<&str>,
    env_override: Option<&str>,
) -> Option<LiveCreatureDriver> {
    let ignore_mode = |s: &str| {
        matches!(
            s.trim().to_ascii_lowercase().as_str(),
            "" | "cadence"
                | "race"
                | "cadence-vs-neural"
                | "race-cadence-vs-neural"
                | "human"
                | "neural"
                | "none"
                | "off"
                | "scripted"
        )
    };
    let explicit = env_override
        .filter(|s| !ignore_mode(s))
        .or_else(|| settings_spec.filter(|s| !ignore_mode(s)));
    if let Some(spec) = explicit {
        // Resolve the filtered specifier directly without rereading the env var
        // so `SPACEWARS_NES_BRAIN=race` never discards a pinned `settings_spec`.
        match resolve_explicit_driver_with_dir(lib_dir, spec, None, BodyProfile::nes_smb()) {
            Ok(Some(driver)) => return Some(driver),
            Ok(None) => {}
            Err(error) => {
                tracing::warn!(
                    spec,
                    %error,
                    "failed to load configured SMB1 neural brain; checking local library"
                );
            }
        }
    }

    if let Some(dir) = lib_dir {
        let mut entries: Vec<CreatureBrainEntry> = creature_brains::list(dir)
            .entries
            .into_iter()
            .filter(|entry| {
                matches!(
                    entry.origin.task,
                    CreatureTask::NesSmb | CreatureTask::NesSmbGym
                )
            })
            .collect();
        entries.sort_by(|a, b| {
            b.origin
                .generation
                .unwrap_or(0)
                .cmp(&a.origin.generation.unwrap_or(0))
                .then_with(|| b.slug.cmp(&a.slug))
        });
        for entry in entries {
            if let Ok(driver) = LiveCreatureDriver::from_entry(&entry, BodyProfile::nes_smb()) {
                tracing::info!(
                    slug = driver.slug(),
                    label = driver.label(),
                    generation = entry.origin.generation,
                    "auto-selected SMB1 C3 neural brain from library"
                );
                return Some(driver);
            }
        }
    }

    creature_brains::load_builtin_roster(Some(CreatureTask::NesSmb), BodyProfile::nes_smb())
        .into_iter()
        .next()
}

/// Resolves a live C3 brain roster for scenarios supporting multi-brain
/// rotation (`"mix"`, `"roster"` / `"neural"` / `"all"`, `"builtin"`, or any
/// single brain specifier accepted by [`resolve_live_driver`]).
pub(crate) fn resolve_live_roster(
    settings_spec: Option<&str>,
    env_var: &str,
    task: CreatureTask,
    body: BodyProfile<'static>,
) -> Option<LiveBrainRoster> {
    let env_val = ambient_brain_env(env_var);
    let lib_dir = library_dir();
    resolve_live_roster_with_dir(
        lib_dir.as_deref(),
        settings_spec,
        env_val.as_deref(),
        task,
        body,
    )
}

pub(crate) fn resolve_live_roster_with_dir(
    lib_dir: Option<&Path>,
    settings_spec: Option<&str>,
    env_override: Option<&str>,
    task: CreatureTask,
    body: BodyProfile<'static>,
) -> Option<LiveBrainRoster> {
    let trimmed = effective_spec(settings_spec, env_override)?;
    let pin_key = (
        lib_dir.map(Path::to_path_buf),
        format!("live_roster:{trimmed}"),
        task,
        body.profile,
    );
    if let Some(pinned) = lookup_pinned_roster(&pin_key) {
        return pinned;
    }
    let resolved = resolve_live_roster_uncached(lib_dir, trimmed, task, body);
    store_pinned_roster(pin_key, resolved.as_ref());
    resolved
}

fn resolve_live_roster_uncached(
    lib_dir: Option<&Path>,
    trimmed: &str,
    task: CreatureTask,
    body: BodyProfile<'static>,
) -> Option<LiveBrainRoster> {
    if trimmed.eq_ignore_ascii_case("mix") {
        let drivers = creature_brains::load_roster(lib_dir, Some(task), body);
        if drivers.is_empty() {
            tracing::info!(
                task = task.slug(),
                "creature brain mix requested with no available brains; using scripted visits"
            );
            return None;
        }
        tracing::info!(
            task = task.slug(),
            brains = drivers.len(),
            "bound live C3 creature brain mix roster"
        );
        return LiveBrainRoster::from_drivers(drivers, true);
    }
    if trimmed.eq_ignore_ascii_case("roster")
        || trimmed.eq_ignore_ascii_case("neural")
        || trimmed.eq_ignore_ascii_case("all")
    {
        let drivers = creature_brains::load_roster(lib_dir, Some(task), body);
        if drivers.is_empty() {
            tracing::warn!(
                task = task.slug(),
                spec = trimmed,
                "creature brain roster requested but no compatible brains were found"
            );
            return None;
        }
        tracing::info!(
            task = task.slug(),
            brains = drivers.len(),
            "bound live C3 creature brain roster"
        );
        return LiveBrainRoster::from_drivers(drivers, false);
    }
    if trimmed.eq_ignore_ascii_case("builtin") {
        let drivers = creature_brains::load_builtin_roster(Some(task), body);
        if drivers.is_empty() {
            tracing::warn!(
                task = task.slug(),
                "built-in creature brain requested but none are bundled for this task"
            );
            return None;
        }
        tracing::info!(
            task = task.slug(),
            brains = drivers.len(),
            "bound built-in C3 creature brain roster"
        );
        return LiveBrainRoster::from_drivers(drivers, false);
    }
    if trimmed.starts_with(creature_brains::BUILTIN_PREFIX) {
        return creature_brains::load_builtin(trimmed)
            .and_then(|entry| LiveCreatureDriver::from_entry(&entry, body))
            .ok()
            .map(LiveBrainRoster::single);
    }
    let dir = lib_dir?;
    load_driver_from_dir(dir, trimmed, body)
        .ok()
        .map(LiveBrainRoster::single)
}

pub(crate) fn is_scripted_spec(spec: &str) -> bool {
    let trimmed = spec.trim();
    trimmed.eq_ignore_ascii_case("scripted")
        || trimmed.eq_ignore_ascii_case("none")
        || trimmed.eq_ignore_ascii_case("off")
}

/// Strictly resolves a single live C3 driver for explicit operator hot-swap
/// (`scene brain`). Returns `Ok(None)` only for `"scripted"`/`"none"`/`"off"`,
/// and returns an actionable error for missing or incompatible specs.
pub(crate) fn resolve_explicit_driver(
    spec: &str,
    task: Option<CreatureTask>,
    body: BodyProfile<'static>,
) -> Result<Option<LiveCreatureDriver>, String> {
    let lib_dir = library_dir();
    resolve_explicit_driver_with_dir(lib_dir.as_deref(), spec, task, body)
}

pub(crate) fn resolve_explicit_driver_with_dir(
    lib_dir: Option<&Path>,
    spec: &str,
    task: Option<CreatureTask>,
    body: BodyProfile<'static>,
) -> Result<Option<LiveCreatureDriver>, String> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return Err("brain specifier must not be empty".into());
    }
    if is_scripted_spec(trimmed) {
        return Ok(None);
    }
    let pin_key = (
        lib_dir.map(Path::to_path_buf),
        format!("explicit_driver:{trimmed}"),
        task,
        body.profile,
    );
    if let Some(pinned) = lookup_pinned_driver(&pin_key) {
        return Ok(pinned);
    }
    let resolved = resolve_explicit_driver_uncached(lib_dir, trimmed, task, body)?;
    store_pinned_driver(pin_key, resolved.as_ref());
    Ok(resolved)
}

fn resolve_explicit_driver_uncached(
    lib_dir: Option<&Path>,
    trimmed: &str,
    task: Option<CreatureTask>,
    body: BodyProfile<'static>,
) -> Result<Option<LiveCreatureDriver>, String> {
    if trimmed.eq_ignore_ascii_case("builtin") {
        let drivers = creature_brains::load_builtin_roster(task, body);
        return drivers.into_iter().next().map(Some).ok_or_else(|| {
            format!(
                "no built-in C3 brain is bundled for profile {:?}",
                body.profile
            )
        });
    }
    if trimmed.eq_ignore_ascii_case("roster")
        || trimmed.eq_ignore_ascii_case("neural")
        || trimmed.eq_ignore_ascii_case("all")
        || trimmed.eq_ignore_ascii_case("mix")
    {
        let drivers = creature_brains::load_roster(lib_dir, task, body);
        return drivers.into_iter().next().map(Some).ok_or_else(|| {
            format!(
                "no compatible C3 brain found in library for profile {:?}",
                body.profile
            )
        });
    }
    if trimmed.starts_with(creature_brains::BUILTIN_PREFIX) {
        let entry = creature_brains::load_builtin(trimmed).map_err(|e| e.to_string())?;
        return LiveCreatureDriver::from_entry(&entry, body)
            .map(Some)
            .map_err(|e| e.to_string());
    }
    let dir = lib_dir.unwrap_or_else(|| Path::new("."));
    load_driver_from_dir(dir, trimmed, body).map(Some)
}

/// Strictly resolves a live C3 roster for explicit operator hot-swap
/// (`scene brain`). Returns `Ok(None)` only for `"scripted"`/`"none"`/`"off"`,
/// and returns an actionable error for missing or incompatible specs.
pub(crate) fn resolve_explicit_roster(
    spec: &str,
    task: CreatureTask,
    body: BodyProfile<'static>,
) -> Result<Option<LiveBrainRoster>, String> {
    let lib_dir = library_dir();
    resolve_explicit_roster_with_dir(lib_dir.as_deref(), spec, task, body)
}

pub(crate) fn resolve_explicit_roster_with_dir(
    lib_dir: Option<&Path>,
    spec: &str,
    task: CreatureTask,
    body: BodyProfile<'static>,
) -> Result<Option<LiveBrainRoster>, String> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return Err("brain specifier must not be empty".into());
    }
    if is_scripted_spec(trimmed) {
        return Ok(None);
    }
    let pin_key = (
        lib_dir.map(Path::to_path_buf),
        format!("explicit_roster:{trimmed}"),
        task,
        body.profile,
    );
    if let Some(pinned) = lookup_pinned_roster(&pin_key) {
        return Ok(pinned);
    }
    let resolved = resolve_explicit_roster_uncached(lib_dir, trimmed, task, body)?;
    store_pinned_roster(pin_key, resolved.as_ref());
    Ok(resolved)
}

fn resolve_explicit_roster_uncached(
    lib_dir: Option<&Path>,
    trimmed: &str,
    task: CreatureTask,
    body: BodyProfile<'static>,
) -> Result<Option<LiveBrainRoster>, String> {
    if trimmed.eq_ignore_ascii_case("mix") {
        let drivers = creature_brains::load_roster(lib_dir, Some(task), body);
        return LiveBrainRoster::from_drivers(drivers, true)
            .map(Some)
            .ok_or_else(|| {
                format!(
                    "no compatible C3 brains found for {} mix roster",
                    task.slug()
                )
            });
    }
    if trimmed.eq_ignore_ascii_case("roster")
        || trimmed.eq_ignore_ascii_case("neural")
        || trimmed.eq_ignore_ascii_case("all")
    {
        let drivers = creature_brains::load_roster(lib_dir, Some(task), body);
        return LiveBrainRoster::from_drivers(drivers, false)
            .map(Some)
            .ok_or_else(|| format!("no compatible C3 brains found for {} roster", task.slug()));
    }
    if trimmed.eq_ignore_ascii_case("builtin") {
        let drivers = creature_brains::load_builtin_roster(Some(task), body);
        return LiveBrainRoster::from_drivers(drivers, false)
            .map(Some)
            .ok_or_else(|| {
                format!(
                    "no built-in C3 brains are bundled for {} ({})",
                    task.slug(),
                    body.profile
                )
            });
    }
    if trimmed.starts_with(creature_brains::BUILTIN_PREFIX) {
        let entry = creature_brains::load_builtin(trimmed).map_err(|e| e.to_string())?;
        let driver = LiveCreatureDriver::from_entry(&entry, body).map_err(|e| e.to_string())?;
        return Ok(Some(LiveBrainRoster::single(driver)));
    }
    let dir = lib_dir.unwrap_or_else(|| Path::new("."));
    let driver = load_driver_from_dir(dir, trimmed, body)?;
    Ok(Some(LiveBrainRoster::single(driver)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_agent::creature_brains::{CreatureBrainEntry, CreatureBrainOrigin};
    use spacewars_ai::c3::C3Genome;

    #[test]
    fn roster_resolution_supports_mix_roster_single_and_scripted() {
        let dir = tempfile::tempdir().unwrap();
        for (slug, seed) in [("duck-a", 11_u64), ("duck-b", 12)] {
            let entry = CreatureBrainEntry::new(
                slug,
                CreatureBrainOrigin {
                    name: slug.into(),
                    task: CreatureTask::ClockDuck,
                    source_run_id: None,
                    generation: Some(10),
                    recipe: None,
                    notes: None,
                },
                C3Genome::random(seed, 0),
            )
            .unwrap();
            creature_brains::save_compressed(dir.path(), &entry, false).unwrap();
        }
        let mix = resolve_live_roster_with_dir(
            Some(dir.path()),
            Some("mix"),
            None,
            CreatureTask::ClockDuck,
            BodyProfile::duck(),
        )
        .expect("mix roster");
        assert_eq!(mix.drivers().len(), 2);
        // 2 neural + 2 scripted slots => 4-visit cycle hits both brains and scripted slots.
        let cycle: Vec<Option<usize>> = (0..4).map(|v| mix.select_visit(0, v)).collect();
        assert_eq!(cycle, vec![Some(0), Some(1), None, None]);

        let neural_only = resolve_live_roster_with_dir(
            Some(dir.path()),
            Some("roster"),
            None,
            CreatureTask::ClockDuck,
            BodyProfile::duck(),
        )
        .expect("neural-only roster");
        assert_eq!(
            (0..4)
                .map(|v| neural_only.select_visit(0, v))
                .collect::<Vec<_>>(),
            vec![Some(0), Some(1), Some(0), Some(1)]
        );

        assert!(
            resolve_live_roster_with_dir(
                Some(dir.path()),
                Some("mix"),
                Some("scripted"),
                CreatureTask::ClockDuck,
                BodyProfile::duck(),
            )
            .is_none()
        );
    }

    #[test]
    fn resolve_c3_ship_driver_auto_selects_highest_generation_and_respects_overrides() {
        let dir = tempfile::tempdir().unwrap();
        // Empty library returns None (graceful scripted fallback).
        assert!(resolve_c3_ship_driver_with_dir(Some(dir.path()), None, None).is_none());

        for (slug, generation, seed) in [("ship-gen-50", 50u32, 11u64), ("ship-gen-200", 200, 12)] {
            let entry = CreatureBrainEntry::new(
                slug,
                CreatureBrainOrigin {
                    name: slug.into(),
                    task: CreatureTask::SpacewarsShip,
                    source_run_id: None,
                    generation: Some(generation),
                    recipe: None,
                    notes: None,
                },
                C3Genome::random_for_binding(
                    seed,
                    0,
                    engine_common::brain_controls::BrainBinding::ship(),
                ),
            )
            .unwrap();
            creature_brains::save(dir.path(), &entry, false).unwrap();
        }
        // Unrelated ClockDuck entry must be ignored.
        let duck = CreatureBrainEntry::new(
            "duck-gen-999",
            CreatureBrainOrigin {
                name: "duck-gen-999".into(),
                task: CreatureTask::ClockDuck,
                source_run_id: None,
                generation: Some(999),
                recipe: None,
                notes: None,
            },
            C3Genome::random(99, 0),
        )
        .unwrap();
        creature_brains::save(dir.path(), &duck, false).unwrap();

        // Auto-select picks the highest-generation SpacewarsShip brain.
        let auto = resolve_c3_ship_driver_with_dir(Some(dir.path()), None, None)
            .expect("auto-select ship brain");
        assert_eq!(auto.slug(), "ship-gen-200");

        // Explicit settings spec overrides auto-selection.
        let pinned = resolve_c3_ship_driver_with_dir(Some(dir.path()), Some("ship-gen-50"), None)
            .expect("pinned ship brain");
        assert_eq!(pinned.slug(), "ship-gen-50");

        // Explicit env "scripted" disables the brain even when settings pins one.
        assert!(
            resolve_c3_ship_driver_with_dir(
                Some(dir.path()),
                Some("ship-gen-50"),
                Some("scripted"),
            )
            .is_none()
        );
    }

    #[test]
    fn smb_neural_resolver_preserves_pinned_brain_under_race_env_override() {
        let dir = tempfile::tempdir().unwrap();
        for (slug, generation, seed, task) in [
            ("smb-pinned", 50, 11, CreatureTask::NesSmb),
            ("smb-latest", 250, 22, CreatureTask::NesSmbGym),
        ] {
            let entry = CreatureBrainEntry::new(
                slug,
                CreatureBrainOrigin {
                    name: slug.into(),
                    task,
                    source_run_id: None,
                    generation: Some(generation),
                    recipe: None,
                    notes: None,
                },
                C3Genome::random_for_binding(
                    seed,
                    0,
                    engine_common::brain_controls::BrainBinding::creature(),
                ),
            )
            .unwrap();
            creature_brains::save(dir.path(), &entry, false).unwrap();
        }

        // Without settings override, auto-select picks the highest-generation SMB brain.
        let auto = resolve_smb_neural_driver_with_dir(Some(dir.path()), None, Some("race"))
            .expect("auto-select highest-gen SMB brain");
        assert_eq!(auto.slug(), "smb-latest");

        // Under `SPACEWARS_NES_BRAIN=race`, a pinned settings brain must NOT be discarded!
        let pinned =
            resolve_smb_neural_driver_with_dir(Some(dir.path()), Some("smb-pinned"), Some("race"))
                .expect("pinned SMB brain preserved under race env override");
        assert_eq!(pinned.slug(), "smb-pinned");
    }
}
