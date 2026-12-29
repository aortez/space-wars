//! Named, SHA-256-verified C3 creature brain library and live neural driver.
//!
//! Stores promoted [`C3Genome`] creature brains from any [`CreatureTask`]
//! (`ClockDuck`, `ClockCrow`, `ClockTank`, `Spaceling`, `SpacewarsShip`,
//! `NesFalling`, `NesSmb`) so trained champions can be named, archived,
//! verified, and bound directly into live **Clock**, **Spaceling Lab**,
//! **Spacewars**, and **NES** runs.

use crate::{
    evolution::{EvolutionError, read_bounded},
    trainer::Trainer,
};
use engine_common::{
    CreatureTask,
    brain_controls::{
        BUBBLE_BOBBLE_PROFILE, BodyProfile, BrainBinding, BubbleBobbleControls, CONTRA_PROFILE,
        CROW_PROFILE, ContraControls, CreatureControls, CrowControls, LIFE_FORCE_PROFILE,
        LifeForceControls, SHIP_PROFILE, SMB2_PROFILE, SMB3_PROFILE, SPACELING_PROFILE,
        ShipControls, Smb2Controls, Smb3Controls, SpacelingControls, TANK_PROFILE, TankControls,
    },
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use spacewars_ai::{
    c3::{C3Genome, C3State, CreatureObservation},
    model::MAX_MODEL_BYTES,
};
use std::{
    collections::BTreeMap,
    env, fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

pub const LIBRARY_VERSION: u32 = 1;
const MAX_ENTRY_BYTES: usize = MAX_MODEL_BYTES + 16 * 1024;
const MAX_ENTRIES: usize = 256;
const MAX_SLUG_LEN: usize = 64;
const MAX_NAME_LEN: usize = 128;
const MAX_RUN_ID_LEN: usize = 128;
const MAX_RECIPE_LEN: usize = 128;
const MAX_NOTES_LEN: usize = 512;
const ZSTD_MAGIC: [u8; 4] = [0x28, 0xB5, 0x2F, 0xFD];
const ZSTD_LEVEL: i32 = 11;

/// A curated C3 creature brain bundled directly into the binary as a
/// zstd-compressed, SHA-256-verified [`CreatureBrainEntry`] (`.json.zst`).
#[derive(Clone, Copy)]
pub struct BuiltinBrain {
    pub slug: &'static str,
    pub task: CreatureTask,
    pub bytes: &'static [u8],
}

/// Curated creature brains shipped inside the binary (`include_bytes!`).
/// Add promoted `.json.zst` champions under
/// `crates/engine-agent/fixtures/creature-brains/` via `deploy/pull-brain.sh`.
pub const BUILTIN_BRAINS: &[BuiltinBrain] = &[];

/// Prefix for explicitly selecting a bundled built-in brain (`builtin:<slug>`).
pub const BUILTIN_PREFIX: &str = "builtin:";

fn error(e: impl std::fmt::Display) -> EvolutionError {
    EvolutionError(e.to_string())
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Subdirectory under the client/CLI training root holding saved C3 brains.
pub fn library_dir(training_root: &Path) -> PathBuf {
    training_root.join("creature-brains")
}

/// Default creature brain library directory matching `engine-client`'s config
/// location (`$SPACEWARS_CONFIG_DIR/training/creature-brains`, or the platform
/// config directory `spacewars/training/creature-brains`).
pub fn default_library_dir() -> Result<PathBuf, EvolutionError> {
    if let Some(override_dir) = env::var_os("SPACEWARS_CONFIG_DIR") {
        return Ok(library_dir(&PathBuf::from(override_dir).join("training")));
    }
    #[cfg(target_os = "windows")]
    let config_root = env::var_os("APPDATA")
        .map(|dir| PathBuf::from(dir).join("spacewars"))
        .ok_or_else(|| error("APPDATA is not set; pass --library explicitly"))?;
    #[cfg(target_os = "macos")]
    let config_root = env::var_os("HOME")
        .map(|home| {
            PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("spacewars")
        })
        .ok_or_else(|| error("HOME is not set; pass --library explicitly"))?;
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    let config_root = env::var_os("XDG_CONFIG_HOME")
        .filter(|dir| !dir.is_empty())
        .map(|dir| PathBuf::from(dir).join("spacewars"))
        .or_else(|| {
            env::var_os("HOME").map(|home| PathBuf::from(home).join(".config").join("spacewars"))
        })
        .ok_or_else(|| error("HOME is not set; pass --library explicitly"))?;
    Ok(library_dir(&config_root.join("training")))
}

/// Provenance recorded alongside a promoted C3 creature brain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreatureBrainOrigin {
    pub name: String,
    pub task: CreatureTask,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_run_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generation: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipe: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

/// A validated C3 brain entry stored on disk inside a tamper-checked envelope.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreatureBrainEntry {
    pub version: u32,
    pub slug: String,
    pub genome_id: String,
    pub binding: BrainBinding,
    pub origin: CreatureBrainOrigin,
    #[serde(with = "c3_genome_json")]
    pub genome: C3Genome,
}

impl PartialEq for CreatureBrainEntry {
    fn eq(&self, other: &Self) -> bool {
        self.version == other.version
            && self.slug == other.slug
            && self.genome_id == other.genome_id
            && self.binding == other.binding
            && self.origin == other.origin
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    sha256: String,
    entry: CreatureBrainEntry,
}

/// Listing result from scanning a creature brain library directory.
#[derive(Debug, Clone, Default)]
pub struct Catalog {
    pub entries: Vec<CreatureBrainEntry>,
    pub warnings: Vec<String>,
}

mod c3_genome_json {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use spacewars_ai::c3::C3Genome;

    pub fn serialize<S: Serializer>(genome: &C3Genome, serializer: S) -> Result<S::Ok, S::Error> {
        let bytes = genome.to_json().map_err(serde::ser::Error::custom)?;
        let value: serde_json::Value =
            serde_json::from_slice(&bytes).map_err(serde::ser::Error::custom)?;
        value.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<C3Genome, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        let bytes = serde_json::to_vec(&value).map_err(serde::de::Error::custom)?;
        C3Genome::from_json(&bytes).map_err(serde::de::Error::custom)
    }
}

/// Converts a human-friendly brain name into a safe filesystem slug
/// (`[a-z0-9_-]`, 1..=64 bytes, never empty or path-traversing).
pub fn slug_from_name(name: &str) -> Result<String, EvolutionError> {
    let mut slug = String::new();
    let mut last_dash = true;
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if ch == '_' {
            slug.push('_');
            last_dash = false;
        } else if !last_dash {
            slug.push('-');
            last_dash = true;
        }
        if slug.len() >= MAX_SLUG_LEN {
            break;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.is_empty() {
        return Err(error(
            "brain name must contain at least one ASCII letter or digit",
        ));
    }
    validate_slug(&slug)?;
    Ok(slug)
}

pub fn validate_slug(slug: &str) -> Result<(), EvolutionError> {
    if slug.is_empty()
        || slug.len() > MAX_SLUG_LEN
        || !slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
        || slug.starts_with('-')
        || slug.ends_with('-')
    {
        return Err(error(format!(
            "invalid brain slug '{slug}': use 1..={MAX_SLUG_LEN} lowercase letters, digits, '-' or '_'"
        )));
    }
    Ok(())
}

impl CreatureBrainEntry {
    pub fn new(
        slug: impl Into<String>,
        origin: CreatureBrainOrigin,
        genome: C3Genome,
    ) -> Result<Self, EvolutionError> {
        let entry = Self {
            version: LIBRARY_VERSION,
            slug: slug.into(),
            genome_id: genome.id().to_owned(),
            binding: genome.binding().clone(),
            origin,
            genome,
        };
        entry.validate()?;
        Ok(entry)
    }

    pub fn validate(&self) -> Result<(), EvolutionError> {
        if self.version != LIBRARY_VERSION {
            return Err(error(format!(
                "unsupported creature brain entry version {}",
                self.version
            )));
        }
        validate_slug(&self.slug)?;
        if self.genome_id != self.genome.id() {
            return Err(error(
                "creature brain genome_id does not match genome weights",
            ));
        }
        if &self.binding != self.genome.binding() {
            return Err(error(
                "creature brain binding disagrees with genome contract",
            ));
        }
        let name = self.origin.name.trim();
        if name.is_empty() || name.len() > MAX_NAME_LEN {
            return Err(error("creature brain name must be 1..=128 bytes"));
        }
        if self
            .origin
            .source_run_id
            .as_ref()
            .is_some_and(|s| s.len() > MAX_RUN_ID_LEN)
        {
            return Err(error("creature brain source_run_id exceeds length limit"));
        }
        if self
            .origin
            .recipe
            .as_ref()
            .is_some_and(|s| s.len() > MAX_RECIPE_LEN)
        {
            return Err(error("creature brain recipe exceeds length limit"));
        }
        if self
            .origin
            .notes
            .as_ref()
            .is_some_and(|s| s.len() > MAX_NOTES_LEN)
        {
            return Err(error("creature brain notes exceed length limit"));
        }
        // Re-validate full JSON tensor bounds via C3Genome::from_json.
        let bytes = self.genome.to_json().map_err(error)?;
        let reloaded = C3Genome::from_json(&bytes).map_err(error)?;
        if reloaded.id() != self.genome_id {
            return Err(error(
                "creature brain genome failed round-trip integrity check",
            ));
        }
        Ok(())
    }

    /// Validates that this brain can legally drive `body` under the shared
    /// [`BrainBinding`] control and sensor contract (allowing cross-body
    /// transfer between Duck and Spaceling).
    pub fn bind_for(&self, body: &BodyProfile<'_>) -> Result<C3Genome, EvolutionError> {
        self.binding.bind(body).map_err(error)?;
        Ok(self.genome.clone())
    }

    /// Short human-readable label for menus and status bars.
    pub fn display_label(&self) -> String {
        match self.origin.generation {
            Some(gen_num) => format!("{} (G{gen_num})", self.origin.name),
            None => self.origin.name.clone(),
        }
    }
}

fn is_compressed_path(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|name| name.ends_with(".json.zst"))
}

fn entry_slug_from_path(path: &Path) -> Option<&str> {
    let name = path.file_name()?.to_str()?;
    name.strip_suffix(".json.zst")
        .or_else(|| name.strip_suffix(".json"))
}

/// Serializes and signs a validated [`CreatureBrainEntry`] as JSON, optionally
/// compressing it with zstd (`.json.zst`).
pub fn encode_entry_bytes(
    entry: &CreatureBrainEntry,
    compressed: bool,
) -> Result<Vec<u8>, EvolutionError> {
    entry.validate()?;
    let payload = serde_json::to_vec(entry).map_err(error)?;
    let bytes = serde_json::to_vec(&Envelope {
        sha256: sha256_hex(&payload),
        entry: entry.clone(),
    })
    .map_err(error)?;
    if bytes.len() > MAX_ENTRY_BYTES {
        return Err(error("creature brain artifact exceeds size limit"));
    }
    if compressed {
        zstd::bulk::compress(&bytes, ZSTD_LEVEL).map_err(error)
    } else {
        Ok(bytes)
    }
}

/// Decodes and verifies a signed [`CreatureBrainEntry`] from raw JSON or
/// zstd-compressed JSON bytes (enforcing the uncompressed size cap).
pub fn decode_entry_bytes(raw: &[u8]) -> Result<CreatureBrainEntry, EvolutionError> {
    let owned;
    let json_bytes: &[u8] = if raw.starts_with(&ZSTD_MAGIC) {
        let decoder = zstd::stream::read::Decoder::new(raw).map_err(error)?;
        let mut buf = Vec::new();
        decoder
            .take((MAX_ENTRY_BYTES + 1) as u64)
            .read_to_end(&mut buf)
            .map_err(error)?;
        if buf.len() > MAX_ENTRY_BYTES {
            return Err(error("decompressed creature brain exceeds size limit"));
        }
        owned = buf;
        &owned
    } else {
        raw
    };
    let envelope: Envelope = serde_json::from_slice(json_bytes).map_err(error)?;
    let canonical = serde_json::to_vec(&envelope.entry).map_err(error)?;
    if sha256_hex(&canonical) != envelope.sha256 {
        return Err(error("creature brain checksum mismatch"));
    }
    envelope.entry.validate()?;
    Ok(envelope.entry)
}

/// Returns all validated built-in brains compiled into the binary.
pub fn builtin_entries() -> Vec<CreatureBrainEntry> {
    BUILTIN_BRAINS
        .iter()
        .filter_map(|builtin| {
            let entry = decode_entry_bytes(builtin.bytes).ok()?;
            (entry.slug == builtin.slug && entry.origin.task == builtin.task).then_some(entry)
        })
        .collect()
}

/// Loads a single built-in brain by exact `slug` (with or without `builtin:` prefix).
pub fn load_builtin(slug: &str) -> Result<CreatureBrainEntry, EvolutionError> {
    let trimmed = slug.trim();
    let slug = trimmed.strip_prefix(BUILTIN_PREFIX).unwrap_or(trimmed);
    let builtin = BUILTIN_BRAINS
        .iter()
        .find(|b| b.slug == slug)
        .ok_or_else(|| error(format!("built-in creature brain '{slug}' not found")))?;
    let entry = decode_entry_bytes(builtin.bytes)?;
    if entry.slug != builtin.slug {
        return Err(error("built-in creature brain slug mismatch"));
    }
    Ok(entry)
}

/// Loads all compatible [`LiveCreatureDriver`]s from the built-in registry
/// (optionally filtered to `task`), sorted deterministically by slug.
pub fn load_builtin_roster(
    task: Option<CreatureTask>,
    body: BodyProfile<'static>,
) -> Vec<LiveCreatureDriver> {
    let mut entries: Vec<_> = builtin_entries()
        .into_iter()
        .filter(|e| task.is_none_or(|t| e.origin.task == t))
        .collect();
    entries.sort_by(|a, b| a.slug.cmp(&b.slug));
    entries
        .iter()
        .filter_map(|entry| LiveCreatureDriver::from_entry(entry, body).ok())
        .collect()
}

/// Loads all compatible [`LiveCreatureDriver`]s from both the built-in registry
/// and an optional local library directory `root` (local slugs override built-ins),
/// optionally filtered to `task`, in deterministic slug order.
pub fn load_roster(
    root: Option<&Path>,
    task: Option<CreatureTask>,
    body: BodyProfile<'static>,
) -> Vec<LiveCreatureDriver> {
    let mut by_slug: BTreeMap<String, CreatureBrainEntry> = BTreeMap::new();
    for entry in builtin_entries() {
        if task.is_none_or(|t| entry.origin.task == t) {
            by_slug.insert(entry.slug.clone(), entry);
        }
    }
    if let Some(dir) = root {
        for entry in list(dir).entries {
            if task.is_none_or(|t| entry.origin.task == t) {
                by_slug.insert(entry.slug.clone(), entry);
            }
        }
    }
    by_slug
        .values()
        .filter_map(|entry| LiveCreatureDriver::from_entry(entry, body).ok())
        .collect()
}

/// Saves a validated C3 brain entry atomically with a SHA-256 checksum as `<slug>.json`.
pub fn save(
    root: &Path,
    entry: &CreatureBrainEntry,
    overwrite: bool,
) -> Result<PathBuf, EvolutionError> {
    save_in_dir(root, entry, false, overwrite)
}

/// Saves a validated C3 brain entry atomically as zstd-compressed `<slug>.json.zst`.
pub fn save_compressed(
    root: &Path,
    entry: &CreatureBrainEntry,
    overwrite: bool,
) -> Result<PathBuf, EvolutionError> {
    save_in_dir(root, entry, true, overwrite)
}

fn save_in_dir(
    root: &Path,
    entry: &CreatureBrainEntry,
    compressed: bool,
    overwrite: bool,
) -> Result<PathBuf, EvolutionError> {
    let ext = if compressed { "json.zst" } else { "json" };
    let path = root.join(format!("{}.{ext}", entry.slug));
    save_to_path(&path, entry, overwrite)
}

/// Saves a validated C3 brain entry atomically to an explicit `.json` or `.json.zst` path.
pub fn save_to_path(
    path: &Path,
    entry: &CreatureBrainEntry,
    overwrite: bool,
) -> Result<PathBuf, EvolutionError> {
    let Some(stem) = entry_slug_from_path(path) else {
        return Err(error(
            "creature brain output path must end in .json or .json.zst",
        ));
    };
    if stem != entry.slug {
        return Err(error(format!(
            "output filename stem '{stem}' disagrees with entry slug '{}'",
            entry.slug
        )));
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(error)?;
    if !overwrite && path.try_exists().map_err(error)? {
        let existing = load_file(path)?;
        if existing.genome_id == entry.genome_id && existing.origin == entry.origin {
            return Ok(path.to_path_buf());
        }
        return Err(error(format!(
            "brain '{}' already exists at {}; pass --overwrite or choose a different name",
            entry.slug,
            path.display()
        )));
    }
    let compressed = is_compressed_path(path);
    let bytes = encode_entry_bytes(entry, compressed)?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(error)?;
    tmp.write_all(&bytes).map_err(error)?;
    tmp.as_file().sync_all().map_err(error)?;
    if overwrite {
        tmp.persist(path).map_err(|e| error(e.error))?;
    } else if let Err(e) = tmp.persist_noclobber(path) {
        if e.error.kind() != std::io::ErrorKind::AlreadyExists {
            return Err(error(e.error));
        }
        let existing = load_file(path)?;
        if existing.genome_id != entry.genome_id {
            return Err(error(format!("brain '{}' already exists", entry.slug)));
        }
    }
    #[cfg(unix)]
    fs::File::open(parent)
        .and_then(|f| f.sync_all())
        .map_err(error)?;
    Ok(path.to_path_buf())
}

/// Saves a brain under a unique slug derived from `origin.name`.
///
/// If an entry with the same slug already holds the exact same `genome_id`,
/// returns that existing entry without creating a duplicate; otherwise appends
/// `-2`, `-3`, ... until a free slug is found.
pub fn save_unique(
    root: &Path,
    origin: CreatureBrainOrigin,
    genome: C3Genome,
) -> Result<CreatureBrainEntry, EvolutionError> {
    let base = slug_from_name(&origin.name)?;
    for suffix in 1..=MAX_ENTRIES {
        let candidate = if suffix == 1 {
            base.clone()
        } else {
            let tail = format!("-{suffix}");
            let prefix_len = MAX_SLUG_LEN.saturating_sub(tail.len());
            let prefix = base[..base.len().min(prefix_len)].trim_end_matches('-');
            format!("{prefix}{tail}")
        };
        let json_path = root.join(format!("{candidate}.json"));
        let zst_path = root.join(format!("{candidate}.json.zst"));
        let existing_path = if zst_path.try_exists().map_err(error)? {
            Some(zst_path)
        } else if json_path.try_exists().map_err(error)? {
            Some(json_path)
        } else {
            None
        };
        if let Some(path) = existing_path {
            if let Ok(existing) = load_file(&path)
                && existing.genome_id == genome.id()
            {
                return Ok(existing);
            }
            continue;
        }
        let mut unique_origin = origin;
        if suffix > 1 {
            unique_origin.name = format!("{} #{suffix}", unique_origin.name.trim());
        }
        let entry = CreatureBrainEntry::new(candidate, unique_origin, genome)?;
        save(root, &entry, false)?;
        return Ok(entry);
    }
    Err(error("creature brain library is full"))
}

/// Builds a validated [`CreatureBrainEntry`] directly from an in-memory
/// [`C3Genome`] and provenance metadata (used by both local and `--remote`
/// promotion) without writing it to disk.
pub fn build_entry_from_genome(
    name: &str,
    task: CreatureTask,
    genome: C3Genome,
    generation: Option<u32>,
    source_run_id: Option<String>,
    notes: Option<String>,
) -> Result<CreatureBrainEntry, EvolutionError> {
    let slug = slug_from_name(name)?;
    let source_run_id = source_run_id
        .map(|s| s.trim().chars().take(MAX_RUN_ID_LEN).collect::<String>())
        .filter(|s| !s.is_empty());
    let origin = CreatureBrainOrigin {
        name: name.trim().to_owned(),
        task,
        source_run_id,
        generation,
        recipe: Some(crate::creature_task::recipe_id(task).to_owned()),
        notes: notes.map(|n| n.trim().to_owned()).filter(|n| !n.is_empty()),
    };
    CreatureBrainEntry::new(slug, origin, genome)
}

/// Builds a validated [`CreatureBrainEntry`] from a saved training run
/// directory without writing it to disk.
pub fn build_entry_from_run(
    run_dir: &Path,
    name: &str,
    genome_spec: Option<&str>,
    notes: Option<String>,
) -> Result<CreatureBrainEntry, EvolutionError> {
    let config = Trainer::read_config(run_dir).map_err(error)?;
    let snapshot = Trainer::read_snapshot(run_dir).ok();
    let (genome, generation) = match genome_spec {
        Some(spec) => {
            let path = Path::new(spec);
            let genome = if path.is_file() {
                let bytes = read_bounded(path, MAX_MODEL_BYTES)?;
                C3Genome::from_json(&bytes).map_err(error)?
            } else {
                Trainer::read_genome(run_dir, spec).map_err(error)?
            };
            let gen_num = snapshot.as_ref().and_then(|snap| {
                snap.archive
                    .iter()
                    .find(|(c, _)| c.genome == genome.id())
                    .map(|(c, _)| c.generation)
                    .or_else(|| {
                        snap.history
                            .iter()
                            .rev()
                            .find(|h| h.champion.genome == genome.id())
                            .map(|h| h.generation)
                    })
            });
            (genome, gen_num)
        }
        None => {
            let genome = Trainer::read_champion(run_dir).map_err(error)?;
            let gen_num = snapshot
                .as_ref()
                .and_then(|snap| snap.history.last().map(|h| h.champion.generation));
            (genome, gen_num)
        }
    };
    let source_run_id = run_dir
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::to_owned);
    build_entry_from_genome(name, config.task, genome, generation, source_run_id, notes)
}

/// Promotes the latest champion (or a specific genome file/ID) from a saved
/// training run directory into the named C3 brain library.
pub fn promote_from_run(
    run_dir: &Path,
    library_root: &Path,
    name: &str,
    genome_spec: Option<&str>,
    notes: Option<String>,
    overwrite: bool,
) -> Result<CreatureBrainEntry, EvolutionError> {
    let entry = build_entry_from_run(run_dir, name, genome_spec, notes)?;
    save(library_root, &entry, overwrite)?;
    Ok(entry)
}

/// Scans `root` for saved C3 creature brains. Missing directories yield an
/// empty catalog; corrupted or tampered files are skipped with warnings.
pub fn list(root: &Path) -> Catalog {
    let mut catalog = Catalog::default();
    let read_dir = match fs::read_dir(root) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return catalog,
        Err(e) => {
            catalog
                .warnings
                .push(format!("cannot read brain library: {e}"));
            return catalog;
        }
    };
    let mut paths: Vec<PathBuf> = read_dir
        .filter_map(|res| res.ok().map(|entry| entry.path()))
        .filter(|path| entry_slug_from_path(path).is_some())
        .collect();
    paths.sort();
    for path in paths.into_iter().take(MAX_ENTRIES) {
        match load_file(&path) {
            Ok(entry) => {
                if !catalog.entries.iter().any(|e| e.slug == entry.slug) {
                    catalog.entries.push(entry);
                }
            }
            Err(e) => {
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("<unknown>");
                catalog.warnings.push(format!("{name}: {e}"));
            }
        }
    }
    catalog
}

/// Loads a single saved C3 brain by `builtin:<slug>`, exact `slug`, exact
/// `genome_id`, or unique `genome_id` prefix (at least 8 hex characters).
pub fn load(root: &Path, slug_or_id: &str) -> Result<CreatureBrainEntry, EvolutionError> {
    let trimmed = slug_or_id.trim();
    if trimmed.is_empty() {
        return Err(error("brain identifier must not be empty"));
    }
    if trimmed.starts_with(BUILTIN_PREFIX) {
        return load_builtin(trimmed);
    }
    if validate_slug(trimmed).is_ok() {
        for ext in ["json.zst", "json"] {
            let direct = root.join(format!("{trimmed}.{ext}"));
            if direct.try_exists().map_err(error)? {
                return load_file(&direct);
            }
        }
    }
    let mut by_slug: BTreeMap<String, CreatureBrainEntry> = BTreeMap::new();
    for entry in builtin_entries() {
        by_slug.insert(entry.slug.clone(), entry);
    }
    for entry in list(root).entries {
        by_slug.insert(entry.slug.clone(), entry);
    }
    let mut matches: Vec<CreatureBrainEntry> = by_slug
        .into_values()
        .filter(|entry| {
            entry.slug == trimmed
                || entry.genome_id == trimmed
                || (trimmed.len() >= 8
                    && trimmed.bytes().all(|b| b.is_ascii_hexdigit())
                    && entry.genome_id.starts_with(&trimmed.to_ascii_lowercase()))
        })
        .collect();
    match matches.len() {
        0 => Err(error(format!(
            "creature brain '{trimmed}' not found in {}",
            root.display()
        ))),
        1 => Ok(matches.remove(0)),
        n => Err(error(format!(
            "creature brain identifier '{trimmed}' is ambiguous ({n} matches)"
        ))),
    }
}

/// Resolves a brain specifier that may be `builtin:<slug>`, a saved library
/// slug/ID in `root`, or a direct path to a signed `.json`/`.json.zst` entry or
/// raw `C3Genome` JSON file.
pub fn load_spec(root: &Path, spec: &str) -> Result<CreatureBrainEntry, EvolutionError> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return Err(error("brain specifier must not be empty"));
    }
    if trimmed.starts_with(BUILTIN_PREFIX) {
        return load_builtin(trimmed);
    }
    let path = Path::new(trimmed);
    if path.is_file() {
        if let Ok(entry) = load_file(path) {
            return Ok(entry);
        }
        let bytes = read_bounded(path, MAX_MODEL_BYTES)?;
        let genome = C3Genome::from_json(&bytes).map_err(error)?;
        let stem = entry_slug_from_path(path)
            .or_else(|| path.file_stem().and_then(|s| s.to_str()))
            .unwrap_or("brain");
        let slug = slug_from_name(stem).unwrap_or_else(|_| "brain".into());
        let task = if genome.binding().profile == CROW_PROFILE {
            CreatureTask::ClockCrow
        } else if genome.binding().profile == TANK_PROFILE {
            CreatureTask::ClockTank
        } else if genome.binding().profile == SPACELING_PROFILE {
            CreatureTask::Spaceling
        } else if genome.binding().profile == SHIP_PROFILE {
            CreatureTask::SpacewarsShip
        } else if genome.binding().profile == CONTRA_PROFILE {
            CreatureTask::NesContra
        } else if genome.binding().profile == SMB2_PROFILE {
            CreatureTask::NesSmb2
        } else if genome.binding().profile == BUBBLE_BOBBLE_PROFILE {
            CreatureTask::NesBubbleBobble
        } else if genome.binding().profile == SMB3_PROFILE {
            CreatureTask::NesSmb3
        } else if genome.binding().profile == LIFE_FORCE_PROFILE {
            CreatureTask::NesLifeForce
        } else {
            CreatureTask::ClockDuck
        };
        return CreatureBrainEntry::new(
            slug,
            CreatureBrainOrigin {
                name: stem.to_owned(),
                task,
                source_run_id: None,
                generation: None,
                recipe: None,
                notes: Some(path.display().to_string()),
            },
            genome,
        );
    }
    load(root, trimmed)
}

/// Deletes a saved C3 brain by exact `slug` (`.json` or `.json.zst`).
pub fn delete(root: &Path, slug: &str) -> Result<(), EvolutionError> {
    validate_slug(slug)?;
    let mut removed = false;
    for ext in ["json.zst", "json"] {
        let path = root.join(format!("{slug}.{ext}"));
        if !path.try_exists().map_err(error)? {
            continue;
        }
        if !path
            .symlink_metadata()
            .map_err(error)?
            .file_type()
            .is_file()
        {
            return Err(error("creature brain entry must be a regular file"));
        }
        fs::remove_file(&path).map_err(error)?;
        removed = true;
    }
    if !removed {
        return Err(error(format!("creature brain '{slug}' does not exist")));
    }
    Ok(())
}

fn load_file(path: &Path) -> Result<CreatureBrainEntry, EvolutionError> {
    if !path
        .symlink_metadata()
        .map_err(error)?
        .file_type()
        .is_file()
    {
        return Err(error("creature brain artifact must be a regular file"));
    }
    let bytes = read_bounded(path, MAX_ENTRY_BYTES)?;
    let entry = decode_entry_bytes(&bytes)?;
    if entry_slug_from_path(path) != Some(entry.slug.as_str()) {
        return Err(error("creature brain filename disagrees with entry slug"));
    }
    Ok(entry)
}

/// Live stateful C3 neural driver shared by Clock, Spaceling Lab, and Spacewars.
///
/// Wraps an immutable validated [`C3Genome`] with its recurrent [`C3State`] and
/// target [`BodyProfile`], converting [`CreatureObservation`] inputs into
/// ordinary [`CreatureControls`] on every decision tick.
#[derive(Clone)]
pub struct LiveCreatureDriver {
    slug: String,
    label: String,
    genome: Arc<C3Genome>,
    body: BodyProfile<'static>,
    state: C3State,
    last_controls: CreatureControls,
    last_crow_controls: CrowControls,
    last_tank_controls: TankControls,
    last_spaceling_controls: SpacelingControls,
    last_ship_controls: ShipControls,
    last_contra_controls: ContraControls,
    last_smb2_controls: Smb2Controls,
    last_bb_controls: BubbleBobbleControls,
    last_smb3_controls: Smb3Controls,
    last_lf_controls: LifeForceControls,
    invalid_decisions: u64,
}

impl LiveCreatureDriver {
    pub fn from_entry(
        entry: &CreatureBrainEntry,
        body: BodyProfile<'static>,
    ) -> Result<Self, EvolutionError> {
        let genome = entry.bind_for(&body)?;
        Ok(Self {
            slug: entry.slug.clone(),
            label: entry.display_label(),
            genome: Arc::new(genome),
            body,
            state: C3State::default(),
            last_controls: CreatureControls::default(),
            last_crow_controls: CrowControls::default(),
            last_tank_controls: TankControls::default(),
            last_spaceling_controls: SpacelingControls::default(),
            last_ship_controls: ShipControls::default(),
            last_contra_controls: ContraControls::default(),
            last_smb2_controls: Smb2Controls::default(),
            last_bb_controls: BubbleBobbleControls::default(),
            last_smb3_controls: Smb3Controls::default(),
            last_lf_controls: LifeForceControls::default(),
            invalid_decisions: 0,
        })
    }

    pub fn from_genome(
        slug: impl Into<String>,
        label: impl Into<String>,
        genome: Arc<C3Genome>,
        body: BodyProfile<'static>,
    ) -> Result<Self, EvolutionError> {
        genome.binding().bind(&body).map_err(error)?;
        Ok(Self {
            slug: slug.into(),
            label: label.into(),
            genome,
            body,
            state: C3State::default(),
            last_controls: CreatureControls::default(),
            last_crow_controls: CrowControls::default(),
            last_tank_controls: TankControls::default(),
            last_spaceling_controls: SpacelingControls::default(),
            last_ship_controls: ShipControls::default(),
            last_contra_controls: ContraControls::default(),
            last_smb2_controls: Smb2Controls::default(),
            last_bb_controls: BubbleBobbleControls::default(),
            last_smb3_controls: Smb3Controls::default(),
            last_lf_controls: LifeForceControls::default(),
            invalid_decisions: 0,
        })
    }

    pub fn slug(&self) -> &str {
        &self.slug
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    /// Creates a fresh driver sharing the immutable [`Arc<C3Genome>`] with
    /// zeroed recurrent state and control history (used by stage-session brain
    /// pinning so deterministic rewinds never re-read mutable files from disk).
    pub fn clone_fresh(&self) -> Self {
        Self {
            slug: self.slug.clone(),
            label: self.label.clone(),
            genome: Arc::clone(&self.genome),
            body: self.body,
            state: C3State::default(),
            last_controls: CreatureControls::default(),
            last_crow_controls: CrowControls::default(),
            last_tank_controls: TankControls::default(),
            last_spaceling_controls: SpacelingControls::default(),
            last_ship_controls: ShipControls::default(),
            last_contra_controls: ContraControls::default(),
            last_smb2_controls: Smb2Controls::default(),
            last_bb_controls: BubbleBobbleControls::default(),
            last_smb3_controls: Smb3Controls::default(),
            last_lf_controls: LifeForceControls::default(),
            invalid_decisions: 0,
        }
    }

    pub fn genome_id(&self) -> &str {
        self.genome.id()
    }

    pub fn last_controls(&self) -> CreatureControls {
        self.last_controls
    }

    pub fn last_crow_controls(&self) -> CrowControls {
        self.last_crow_controls
    }

    pub fn last_tank_controls(&self) -> TankControls {
        self.last_tank_controls
    }

    pub fn last_spaceling_controls(&self) -> SpacelingControls {
        self.last_spaceling_controls
    }

    pub fn last_ship_controls(&self) -> ShipControls {
        self.last_ship_controls
    }

    pub fn last_contra_controls(&self) -> ContraControls {
        self.last_contra_controls
    }

    pub fn last_smb2_controls(&self) -> Smb2Controls {
        self.last_smb2_controls
    }

    pub fn last_bb_controls(&self) -> BubbleBobbleControls {
        self.last_bb_controls
    }

    pub fn last_smb3_controls(&self) -> Smb3Controls {
        self.last_smb3_controls
    }

    pub fn last_lf_controls(&self) -> LifeForceControls {
        self.last_lf_controls
    }

    pub fn invalid_decisions(&self) -> u64 {
        self.invalid_decisions
    }

    /// Resets recurrent working memory and held control history (call when a
    /// new Clock duck/crow/tank, Spaceling, Spacewars ship, or NES visit
    /// starts, a scenario resets, or a human hands control back to the brain).
    pub fn reset(&mut self) {
        self.state = C3State::default();
        self.last_controls = CreatureControls::default();
        self.last_crow_controls = CrowControls::default();
        self.last_tank_controls = TankControls::default();
        self.last_spaceling_controls = SpacelingControls::default();
        self.last_ship_controls = ShipControls::default();
        self.last_contra_controls = ContraControls::default();
        self.last_smb2_controls = Smb2Controls::default();
        self.last_bb_controls = BubbleBobbleControls::default();
        self.last_smb3_controls = Smb3Controls::default();
        self.last_lf_controls = LifeForceControls::default();
    }

    /// Runs one forward step through the C3 network and decodes ordinary
    /// [`CreatureControls`] for the bound body profile.
    pub fn decide(&mut self, observation: &CreatureObservation) -> CreatureControls {
        let controls = match self.genome.infer(observation, &mut self.state) {
            Ok(raw) => {
                let decoded = CreatureControls::decode(&raw, &self.body);
                if decoded.invalid {
                    self.invalid_decisions += 1;
                }
                decoded.controls
            }
            Err(_) => {
                self.invalid_decisions += 1;
                CreatureControls::default()
            }
        };
        self.last_controls = controls;
        controls
    }

    /// Runs one forward step through the C3 network and decodes ordinary
    /// [`CrowControls`] for a bound `crow_controls_v1` body profile.
    pub fn decide_crow(&mut self, observation: &CreatureObservation) -> CrowControls {
        let controls = match self.genome.infer(observation, &mut self.state) {
            Ok(raw) => {
                let decoded = CrowControls::decode(&raw, &self.body);
                if decoded.invalid {
                    self.invalid_decisions += 1;
                }
                decoded.controls
            }
            Err(_) => {
                self.invalid_decisions += 1;
                CrowControls::default()
            }
        };
        self.last_crow_controls = controls;
        controls
    }

    /// Runs one forward step through the C3 network and decodes ordinary
    /// [`TankControls`] for a bound `tank_controls_v1` body profile.
    pub fn decide_tank(&mut self, observation: &CreatureObservation) -> TankControls {
        let controls = match self.genome.infer(observation, &mut self.state) {
            Ok(raw) => {
                let decoded = TankControls::decode(&raw, &self.body);
                if decoded.invalid {
                    self.invalid_decisions += 1;
                }
                decoded.controls
            }
            Err(_) => {
                self.invalid_decisions += 1;
                TankControls::default()
            }
        };
        self.last_tank_controls = controls;
        controls
    }

    /// Runs one forward step through the C3 network and decodes ordinary
    /// [`SpacelingControls`] for a bound `spaceling_controls_v1` body profile.
    pub fn decide_spaceling(&mut self, observation: &CreatureObservation) -> SpacelingControls {
        let controls = match self.genome.infer(observation, &mut self.state) {
            Ok(raw) => {
                let decoded = SpacelingControls::decode(&raw, &self.body);
                if decoded.invalid {
                    self.invalid_decisions += 1;
                }
                decoded.controls
            }
            Err(_) => {
                self.invalid_decisions += 1;
                SpacelingControls::default()
            }
        };
        self.last_spaceling_controls = controls;
        controls
    }

    /// Runs one forward step through the 6-action C3 network and decodes
    /// ordinary [`ShipControls`] for a bound `ship_controls_v1` body profile.
    pub fn decide_ship(&mut self, observation: &CreatureObservation) -> ShipControls {
        let controls = match self.genome.infer_ship(observation, &mut self.state) {
            Ok(raw) => {
                let decoded = ShipControls::decode(&raw, &self.body);
                if decoded.invalid {
                    self.invalid_decisions += 1;
                }
                decoded.controls
            }
            Err(_) => {
                self.invalid_decisions += 1;
                ShipControls::default()
            }
        };
        self.last_ship_controls = controls;
        controls
    }

    /// Runs one forward step through the C3 network and decodes ordinary
    /// [`ContraControls`] for a bound `contra_controls_v1` body profile.
    pub fn decide_contra(&mut self, observation: &CreatureObservation) -> ContraControls {
        let controls = match self.genome.infer(observation, &mut self.state) {
            Ok(raw) => {
                let decoded = ContraControls::decode(&raw, &self.body);
                if decoded.invalid {
                    self.invalid_decisions += 1;
                }
                decoded.controls
            }
            Err(_) => {
                self.invalid_decisions += 1;
                ContraControls::default()
            }
        };
        self.last_contra_controls = controls;
        controls
    }

    /// Runs one forward step through the C3 network and decodes ordinary
    /// [`Smb2Controls`] for a bound `smb2_controls_v1` body profile.
    pub fn decide_smb2(&mut self, observation: &CreatureObservation) -> Smb2Controls {
        let controls = match self.genome.infer(observation, &mut self.state) {
            Ok(raw) => {
                let decoded = Smb2Controls::decode(&raw, &self.body);
                if decoded.invalid {
                    self.invalid_decisions += 1;
                }
                decoded.controls
            }
            Err(_) => {
                self.invalid_decisions += 1;
                Smb2Controls::default()
            }
        };
        self.last_smb2_controls = controls;
        controls
    }

    /// Runs one forward step through the 3-action C3 network and decodes
    /// ordinary [`BubbleBobbleControls`] for a bound `bubble_bobble_controls_v1`
    /// body profile.
    pub fn decide_bubble_bobble(
        &mut self,
        observation: &CreatureObservation,
    ) -> BubbleBobbleControls {
        let controls = match self
            .genome
            .infer_bubble_bobble(observation, &mut self.state)
        {
            Ok(raw) => {
                let decoded = BubbleBobbleControls::decode(&raw, &self.body);
                if decoded.invalid {
                    self.invalid_decisions += 1;
                }
                decoded.controls
            }
            Err(_) => {
                self.invalid_decisions += 1;
                BubbleBobbleControls::default()
            }
        };
        self.last_bb_controls = controls;
        controls
    }

    /// Runs one forward step through the C3 network and decodes ordinary
    /// [`Smb3Controls`] for a bound `smb3_controls_v1` body profile.
    pub fn decide_smb3(&mut self, observation: &CreatureObservation) -> Smb3Controls {
        let controls = match self.genome.infer(observation, &mut self.state) {
            Ok(raw) => {
                let decoded = Smb3Controls::decode(&raw, &self.body);
                if decoded.invalid {
                    self.invalid_decisions += 1;
                }
                decoded.controls
            }
            Err(_) => {
                self.invalid_decisions += 1;
                Smb3Controls::default()
            }
        };
        self.last_smb3_controls = controls;
        controls
    }

    /// Runs one forward step through the C3 network and decodes ordinary
    /// [`LifeForceControls`] for a bound `life_force_controls_v1` body profile.
    pub fn decide_life_force(&mut self, observation: &CreatureObservation) -> LifeForceControls {
        let controls = match self.genome.infer(observation, &mut self.state) {
            Ok(raw) => {
                let decoded = LifeForceControls::decode(&raw, &self.body);
                if decoded.invalid {
                    self.invalid_decisions += 1;
                }
                decoded.controls
            }
            Err(_) => {
                self.invalid_decisions += 1;
                LifeForceControls::default()
            }
        };
        self.last_lf_controls = controls;
        controls
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trainer::{Trainer, TrainerConfig};

    fn sample_genome(seed: u64) -> C3Genome {
        C3Genome::random(seed, 0)
    }

    #[test]
    fn round_trip_save_list_load_bind_and_delete() {
        let dir = tempfile::tempdir().unwrap();
        let genome = sample_genome(7);
        let origin = CreatureBrainOrigin {
            name: "Duck Champ G42!".into(),
            task: CreatureTask::ClockDuck,
            source_run_id: Some("run-123".into()),
            generation: Some(42),
            recipe: Some(crate::creature_task::recipe_id(CreatureTask::ClockDuck).into()),
            notes: Some("Variable jump test".into()),
        };
        let slug = slug_from_name(&origin.name).unwrap();
        assert_eq!(slug, "duck-champ-g42");
        let entry = CreatureBrainEntry::new(slug.clone(), origin.clone(), genome.clone()).unwrap();
        let path = save(dir.path(), &entry, false).unwrap();
        assert!(path.is_file());

        let catalog = list(dir.path());
        assert!(catalog.warnings.is_empty());
        assert_eq!(catalog.entries.len(), 1);
        assert_eq!(catalog.entries[0].genome_id, genome.id());
        assert_eq!(catalog.entries[0].origin, origin);

        // Load by slug, full genome_id, and 10-char prefix.
        assert_eq!(load(dir.path(), &slug).unwrap().genome_id, genome.id());
        assert_eq!(
            load(dir.path(), genome.id()).unwrap().slug,
            "duck-champ-g42"
        );
        assert_eq!(
            load(dir.path(), &genome.id()[..10]).unwrap().slug,
            "duck-champ-g42"
        );

        // Profile-checked binding: a creature_controls_v1 duck brain binds to Duck
        // and rejects incompatible control schemas like Spaceling.
        let loaded = load(dir.path(), &slug).unwrap();
        assert_eq!(
            loaded.bind_for(&BodyProfile::duck()).unwrap().id(),
            genome.id()
        );
        assert!(loaded.bind_for(&BodyProfile::spaceling()).is_err());

        // Save-unique is idempotent for identical weights and suffixes distinct weights.
        let same = save_unique(dir.path(), origin.clone(), genome.clone()).unwrap();
        assert_eq!(same.slug, "duck-champ-g42");
        let other = save_unique(dir.path(), origin, sample_genome(99)).unwrap();
        assert_eq!(other.slug, "duck-champ-g42-2");

        delete(dir.path(), &slug).unwrap();
        assert!(load(dir.path(), &slug).is_err());
    }

    #[test]
    fn tampered_checksum_and_wrong_filename_are_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let entry = CreatureBrainEntry::new(
            "tamper-test",
            CreatureBrainOrigin {
                name: "Tamper Test".into(),
                task: CreatureTask::Spaceling,
                source_run_id: None,
                generation: None,
                recipe: None,
                notes: None,
            },
            C3Genome::random_for_binding(11, 0, BrainBinding::spaceling()),
        )
        .unwrap();
        let path = save(dir.path(), &entry, false).unwrap();

        // Corrupt a character in the stored notes/name field without updating sha256.
        let raw = fs::read_to_string(&path).unwrap();
        let tampered = raw.replace("Tamper Test", "Tamper Pest");
        fs::write(&path, tampered).unwrap();
        assert!(load(dir.path(), "tamper-test").is_err());
        let catalog = list(dir.path());
        assert!(catalog.entries.is_empty());
        assert_eq!(catalog.warnings.len(), 1);
        assert!(catalog.warnings[0].contains("checksum mismatch"));

        // Restore valid file under a mismatched filename stem.
        fs::write(&path, &raw).unwrap();
        let renamed = dir.path().join("wrong-name.json");
        fs::rename(&path, &renamed).unwrap();
        let catalog = list(dir.path());
        assert!(catalog.entries.is_empty());
        assert_eq!(catalog.warnings.len(), 1);
        assert!(catalog.warnings[0].contains("filename disagrees"));
    }

    #[test]
    fn promote_from_run_exports_trained_champion_and_metadata() {
        let run_dir = tempfile::tempdir().unwrap();
        let lib_dir = tempfile::tempdir().unwrap();
        let mut config = TrainerConfig::spaceling();
        config.population = 4;
        config.cases_per_generation = 1;
        config.generations = 1;
        config.seed = 5;
        let mut trainer = Trainer::new(config, run_dir.path().to_path_buf()).unwrap();
        trainer.run_generation().unwrap();
        let expected_champion = Trainer::read_champion(run_dir.path()).unwrap();

        let promoted = promote_from_run(
            run_dir.path(),
            lib_dir.path(),
            "Spaceling Gen 1",
            None,
            Some("smoke promotion".into()),
            false,
        )
        .unwrap();
        assert_eq!(promoted.slug, "spaceling-gen-1");
        assert_eq!(promoted.genome_id, expected_champion.id());
        assert_eq!(promoted.origin.task, CreatureTask::Spaceling);
        assert_eq!(promoted.origin.generation, Some(1));
        assert_eq!(promoted.origin.notes.as_deref(), Some("smoke promotion"));
    }

    #[test]
    fn live_creature_driver_is_deterministic_and_resettable() {
        let genome = Arc::new(C3Genome::random_for_binding(
            3,
            0,
            BrainBinding::spaceling(),
        ));
        let mut a = LiveCreatureDriver::from_genome(
            "g3",
            "G3",
            Arc::clone(&genome),
            BodyProfile::spaceling(),
        )
        .unwrap();
        let mut b =
            LiveCreatureDriver::from_genome("g3", "G3", genome, BodyProfile::spaceling()).unwrap();
        let mut obs = CreatureObservation::default();
        obs.geometry.cells = vec![[0.0; 2]; 64 * 23];
        obs.geometry.rays = vec![[0.0; 4]; 128];
        obs.self_goal[0] = 1.0;
        obs.self_goal[2] = 0.5;
        obs.spaceling_extras[0] = 1.0;
        let c1 = a.decide_spaceling(&obs);
        let c2 = a.decide_spaceling(&obs);
        assert_eq!(c1, b.decide_spaceling(&obs));
        assert_eq!(c2, b.decide_spaceling(&obs));
        assert_eq!(a.last_spaceling_controls(), c2);
        assert_eq!(a.invalid_decisions(), 0);
        assert!((-1000..=1000).contains(&c1.move_milli));
        a.reset();
        assert_eq!(a.decide_spaceling(&obs), c1);
    }

    #[test]
    fn compressed_zst_round_trip_and_roster_loading() {
        let dir = tempfile::tempdir().unwrap();
        let g1 = sample_genome(17);
        let g2 = C3Genome::random_for_binding(23, 0, BrainBinding::spaceling());
        let duck_entry = CreatureBrainEntry::new(
            "duck-alpha",
            CreatureBrainOrigin {
                name: "Duck Alpha".into(),
                task: CreatureTask::ClockDuck,
                source_run_id: Some("run-a".into()),
                generation: Some(120),
                recipe: Some(crate::creature_task::recipe_id(CreatureTask::ClockDuck).into()),
                notes: None,
            },
            g1.clone(),
        )
        .unwrap();
        let spaceling_entry = CreatureBrainEntry::new(
            "spaceling-beta",
            CreatureBrainOrigin {
                name: "Spaceling Beta".into(),
                task: CreatureTask::Spaceling,
                source_run_id: Some("run-b".into()),
                generation: Some(80),
                recipe: Some(crate::creature_task::recipe_id(CreatureTask::Spaceling).into()),
                notes: None,
            },
            g2.clone(),
        )
        .unwrap();

        let zst_path = save_compressed(dir.path(), &duck_entry, false).unwrap();
        assert!(zst_path.to_string_lossy().ends_with("duck-alpha.json.zst"));
        let raw_json = encode_entry_bytes(&duck_entry, false).unwrap();
        let zst_len = fs::metadata(&zst_path).unwrap().len() as usize;
        assert!(
            zst_len < raw_json.len() / 2,
            "expected zstd to compress C3 genome by >2x: zst={zst_len} json={}",
            raw_json.len()
        );
        save(dir.path(), &spaceling_entry, false).unwrap();

        // Both .json and .json.zst appear in list/load/load_spec.
        let catalog = list(dir.path());
        assert!(catalog.warnings.is_empty(), "{:?}", catalog.warnings);
        assert_eq!(catalog.entries.len(), 2);
        assert_eq!(load(dir.path(), "duck-alpha").unwrap().genome_id, g1.id());
        assert_eq!(
            load_spec(dir.path(), zst_path.to_str().unwrap())
                .unwrap()
                .genome_id,
            g1.id()
        );

        // Task- and profile-filtered rosters isolate ClockDuck and Spaceling brains cleanly.
        let duck_roster = load_roster(
            Some(dir.path()),
            Some(CreatureTask::ClockDuck),
            BodyProfile::duck(),
        );
        assert_eq!(duck_roster.len(), 1);
        assert_eq!(duck_roster[0].slug(), "duck-alpha");
        let spaceling_roster = load_roster(
            Some(dir.path()),
            Some(CreatureTask::Spaceling),
            BodyProfile::spaceling(),
        );
        assert_eq!(spaceling_roster.len(), 1);
        assert_eq!(spaceling_roster[0].slug(), "spaceling-beta");

        // Deleting by slug removes the .json.zst file cleanly.
        delete(dir.path(), "duck-alpha").unwrap();
        assert!(!zst_path.exists());
    }

    #[test]
    fn bundled_builtin_brains_validate_and_decode() {
        for builtin in BUILTIN_BRAINS {
            let entry = load_builtin(builtin.slug).expect("valid builtin brain");
            assert_eq!(entry.slug, builtin.slug);
            assert_eq!(entry.origin.task, builtin.task);
        }
    }

    #[test]
    fn crow_brain_entry_saves_filters_roster_and_decodes_crow_controls() {
        let dir = tempfile::tempdir().unwrap();
        let crow_genome = C3Genome::random_for_binding(77, 0, BrainBinding::crow());
        let duck_genome = sample_genome(78);

        let crow_entry = CreatureBrainEntry::new(
            "crow-island-0",
            CreatureBrainOrigin {
                name: "Crow Island 0".into(),
                task: CreatureTask::ClockCrow,
                source_run_id: Some("crow-run".into()),
                generation: Some(25),
                recipe: Some(crate::creature_task::recipe_id(CreatureTask::ClockCrow).into()),
                notes: None,
            },
            crow_genome,
        )
        .unwrap();
        let duck_entry = CreatureBrainEntry::new(
            "duck-island-0",
            CreatureBrainOrigin {
                name: "Duck Island 0".into(),
                task: CreatureTask::ClockDuck,
                source_run_id: Some("duck-run".into()),
                generation: Some(25),
                recipe: Some(crate::creature_task::recipe_id(CreatureTask::ClockDuck).into()),
                notes: None,
            },
            duck_genome,
        )
        .unwrap();

        save(dir.path(), &crow_entry, false).unwrap();
        save(dir.path(), &duck_entry, false).unwrap();

        let crow_roster = load_roster(
            Some(dir.path()),
            Some(CreatureTask::ClockCrow),
            BodyProfile::crow(),
        );
        assert_eq!(crow_roster.len(), 1);
        assert_eq!(crow_roster[0].slug(), "crow-island-0");

        let duck_roster = load_roster(
            Some(dir.path()),
            Some(CreatureTask::ClockDuck),
            BodyProfile::duck(),
        );
        assert_eq!(duck_roster.len(), 1);
        assert_eq!(duck_roster[0].slug(), "duck-island-0");

        // Crow brain binds only to crow body, and decides valid CrowControls.
        assert!(crow_entry.bind_for(&BodyProfile::duck()).is_err());
        let mut driver = crow_roster.into_iter().next().unwrap();
        let mut obs = CreatureObservation::default();
        obs.geometry.cells = vec![[0.0; 2]; 64 * 23];
        obs.geometry.rays = vec![[0.0; 4]; 128];
        obs.self_goal[0] = 0.75;
        obs.crow_extras[0] = 1.0;
        obs.crow_extras[4] = 1.0;
        let controls = driver.decide_crow(&obs);
        assert_eq!(driver.last_crow_controls(), controls);
        assert_eq!(driver.invalid_decisions(), 0);
        assert!((-1000..=1000).contains(&controls.move_x_milli));
        assert!((-1000..=1000).contains(&controls.flap_y_milli));
        driver.reset();
        assert_eq!(driver.last_crow_controls(), CrowControls::default());
    }

    #[test]
    fn tank_brain_entry_saves_filters_roster_and_decodes_tank_controls() {
        let dir = tempfile::tempdir().unwrap();
        let tank_genome = C3Genome::random_for_binding(83, 0, BrainBinding::tank());
        let duck_genome = sample_genome(84);

        let tank_entry = CreatureBrainEntry::new(
            "tank-island-0",
            CreatureBrainOrigin {
                name: "Tank Island 0".into(),
                task: CreatureTask::ClockTank,
                source_run_id: Some("tank-run".into()),
                generation: Some(25),
                recipe: Some(crate::creature_task::recipe_id(CreatureTask::ClockTank).into()),
                notes: None,
            },
            tank_genome,
        )
        .unwrap();
        let duck_entry = CreatureBrainEntry::new(
            "duck-island-0",
            CreatureBrainOrigin {
                name: "Duck Island 0".into(),
                task: CreatureTask::ClockDuck,
                source_run_id: Some("duck-run".into()),
                generation: Some(25),
                recipe: Some(crate::creature_task::recipe_id(CreatureTask::ClockDuck).into()),
                notes: None,
            },
            duck_genome,
        )
        .unwrap();

        save(dir.path(), &tank_entry, false).unwrap();
        save(dir.path(), &duck_entry, false).unwrap();

        let tank_roster = load_roster(
            Some(dir.path()),
            Some(CreatureTask::ClockTank),
            BodyProfile::tank(),
        );
        assert_eq!(tank_roster.len(), 1);
        assert_eq!(tank_roster[0].slug(), "tank-island-0");

        assert!(tank_entry.bind_for(&BodyProfile::duck()).is_err());
        assert!(tank_entry.bind_for(&BodyProfile::crow()).is_err());
        let mut driver = tank_roster.into_iter().next().unwrap();
        let mut obs = CreatureObservation::default();
        obs.geometry.cells = vec![[0.0; 2]; 64 * 23];
        obs.geometry.rays = vec![[0.0; 4]; 128];
        obs.self_goal[0] = 0.5;
        obs.tank_extras[0] = 0.7;
        obs.tank_extras[1] = 0.7;
        obs.tank_extras[3] = 1.0;
        let controls = driver.decide_tank(&obs);
        assert_eq!(driver.last_tank_controls(), controls);
        assert_eq!(driver.invalid_decisions(), 0);
        assert!((-1000..=1000).contains(&controls.drive_milli));
        assert!((-1000..=1000).contains(&controls.aim_milli));
        assert!((-1000..=1000).contains(&controls.power_milli));
        driver.reset();
        assert_eq!(driver.last_tank_controls(), TankControls::default());
    }

    #[test]
    fn build_entry_from_genome_roundtrips_spacewars_ship_brain() {
        let dir = tempfile::tempdir().unwrap();
        let genome = C3Genome::random_for_binding(42, 0, BrainBinding::ship());
        let entry = build_entry_from_genome(
            "Ship V5",
            CreatureTask::SpacewarsShip,
            genome,
            Some(1186),
            Some("run-ship-v5-1798374830".into()),
            Some("promoted remotely".into()),
        )
        .unwrap();
        assert_eq!(entry.slug, "ship-v5");
        assert_eq!(entry.origin.task, CreatureTask::SpacewarsShip);
        assert_eq!(entry.origin.generation, Some(1186));
        assert_eq!(
            entry.origin.source_run_id.as_deref(),
            Some("run-ship-v5-1798374830")
        );
        assert_eq!(entry.origin.notes.as_deref(), Some("promoted remotely"));
        assert_eq!(
            entry.origin.recipe.as_deref(),
            Some(crate::creature_task::recipe_id(CreatureTask::SpacewarsShip))
        );

        save(dir.path(), &entry, false).unwrap();
        let loaded = load(dir.path(), "ship-v5").unwrap();
        assert_eq!(loaded, entry);
        let driver = LiveCreatureDriver::from_entry(&loaded, BodyProfile::ship()).unwrap();
        assert_eq!(driver.slug(), "ship-v5");
    }
}
