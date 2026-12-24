//! Named, SHA-256-verified C3 creature brain library and live neural driver.
//!
//! Unlike the legacy ship `genome_library` (which holds `DenseGenome` ship
//! controllers), this store holds promoted [`C3Genome`] creature brains from
//! any [`CreatureTask`] (`ClockDuck`, `SpacelingFlat`, and future creature
//! tasks) so trained champions can be named, archived, verified, and bound
//! directly into live **Clock**, **Spaceling Lab**, and **Spacewars** runs.

use crate::{
    evolution::{EvolutionError, read_bounded},
    trainer::Trainer,
};
use engine_common::{
    CreatureTask,
    brain_controls::{BodyProfile, BrainBinding, CreatureControls},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use spacewars_ai::{
    c3::{C3Genome, C3Lesion, C3State, CreatureObservation},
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
    /// True when the source run trained and qualified this genome with the
    /// polar `water_coverage` map masked off (`--mask-water-map true`), so
    /// [`LiveCreatureDriver`] preserves the matched mask unless explicitly overridden.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mask_water_map: bool,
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
                && existing.origin.mask_water_map == origin.mask_water_map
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

/// Selects which genome to promote from a saved training run directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunBrainSelector<'a> {
    /// The run's latest dry curriculum benchmark champion.
    Champion,
    /// The run's latest dual-qualified live swimmer candidate (errors if absent).
    LiveChampion,
    /// An explicit genome file path or ID stored inside the run.
    Genome(&'a str),
}

/// Builds a validated [`CreatureBrainEntry`] from a saved training run
/// directory using an explicit [`RunBrainSelector`], without writing to disk.
pub fn build_entry_from_run_selected(
    run_dir: &Path,
    name: &str,
    selector: RunBrainSelector<'_>,
    notes: Option<String>,
) -> Result<CreatureBrainEntry, EvolutionError> {
    let slug = slug_from_name(name)?;
    let snapshot = Trainer::read_snapshot(run_dir).map_err(error)?;
    let committed_config = &snapshot.config;
    let (genome, generation, mask_water_map) = match selector {
        RunBrainSelector::Genome(spec) => {
            let path = Path::new(spec);
            let genome = if path.is_file() {
                let bytes = read_bounded(path, MAX_MODEL_BYTES)?;
                C3Genome::from_json(&bytes).map_err(error)?
            } else {
                Trainer::read_genome(run_dir, spec).map_err(error)?
            };
            let live_match = Trainer::read_live_champion(run_dir)
                .ok()
                .filter(|(live, _)| live.genome == genome.id());
            let gen_num = live_match
                .as_ref()
                .map(|(live, _)| live.generation)
                .or_else(|| {
                    snapshot
                        .archive
                        .iter()
                        .find(|(c, _)| c.genome == genome.id())
                        .map(|(c, _)| c.generation)
                })
                .or_else(|| {
                    snapshot
                        .history
                        .iter()
                        .rev()
                        .find(|h| h.champion.genome == genome.id())
                        .map(|h| h.generation)
                });
            let mask = live_match
                .as_ref()
                .map_or(committed_config.mask_water_map, |(live, _)| {
                    live.context.mask_water_map
                });
            (genome, gen_num, mask)
        }
        RunBrainSelector::LiveChampion => {
            let (live, genome) = Trainer::read_live_champion(run_dir).map_err(error)?;
            (genome, Some(live.generation), live.context.mask_water_map)
        }
        RunBrainSelector::Champion => {
            let (champ, genome) = snapshot
                .champion
                .ok_or_else(|| error("No generation has finished"))?;
            (
                (*genome).clone(),
                Some(champ.generation),
                committed_config.mask_water_map,
            )
        }
    };
    let source_run_id = run_dir
        .file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.chars().take(MAX_RUN_ID_LEN).collect());
    let origin = CreatureBrainOrigin {
        name: name.trim().to_owned(),
        task: committed_config.task,
        source_run_id,
        generation,
        recipe: Some(crate::creature_task::recipe_id(committed_config.task).to_owned()),
        notes: notes.map(|n| n.trim().to_owned()).filter(|n| !n.is_empty()),
        mask_water_map,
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
    let selector = match genome_spec {
        Some(spec) => RunBrainSelector::Genome(spec),
        None => RunBrainSelector::Champion,
    };
    build_entry_from_run_selected(run_dir, name, selector, notes)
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

/// Like [`load_spec`], also returning whether `origin.mask_water_map` came from
/// recorded metadata (`true` for builtins and library/signed entries) or was
/// assumed `false` for a raw `C3Genome` JSON file (`false`).
pub fn load_spec_with_provenance(
    root: &Path,
    spec: &str,
) -> Result<(CreatureBrainEntry, bool), EvolutionError> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return Err(error("brain specifier must not be empty"));
    }
    if trimmed.starts_with(BUILTIN_PREFIX) {
        return load_builtin(trimmed).map(|entry| (entry, true));
    }
    let path = Path::new(trimmed);
    if path.is_file() {
        if let Ok(entry) = load_file(path) {
            return Ok((entry, true));
        }
        let bytes = read_bounded(path, MAX_MODEL_BYTES)?;
        let genome = C3Genome::from_json(&bytes).map_err(error)?;
        let stem = entry_slug_from_path(path)
            .or_else(|| path.file_stem().and_then(|s| s.to_str()))
            .unwrap_or("brain");
        let slug = slug_from_name(stem).unwrap_or_else(|_| "brain".into());
        let entry = CreatureBrainEntry::new(
            slug,
            CreatureBrainOrigin {
                name: stem.to_owned(),
                task: CreatureTask::ClockDuck,
                source_run_id: None,
                generation: None,
                recipe: None,
                notes: Some(path.display().to_string()),
                mask_water_map: false,
            },
            genome,
        )?;
        return Ok((entry, false));
    }
    load(root, trimmed).map(|entry| (entry, true))
}

/// Resolves a brain specifier that may be `builtin:<slug>`, a saved library
/// slug/ID in `root`, or a direct path to a signed `.json`/`.json.zst` entry or
/// raw `C3Genome` JSON file.
pub fn load_spec(root: &Path, spec: &str) -> Result<CreatureBrainEntry, EvolutionError> {
    load_spec_with_provenance(root, spec).map(|(entry, _)| entry)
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
    mask_water_map: bool,
    state: C3State,
    last_controls: CreatureControls,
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
            mask_water_map: entry.origin.mask_water_map,
            state: C3State::default(),
            last_controls: CreatureControls::default(),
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
            mask_water_map: false,
            state: C3State::default(),
            last_controls: CreatureControls::default(),
            invalid_decisions: 0,
        })
    }

    pub fn mask_water_map(&self) -> bool {
        self.mask_water_map
    }

    /// Explicitly overrides whether this driver masks polar `water_coverage`
    /// (for matched transfer tests vs labeled unmasked-map interventions).
    pub fn with_mask_water_map(mut self, mask_water_map: bool) -> Self {
        self.mask_water_map = mask_water_map;
        self
    }

    pub fn slug(&self) -> &str {
        &self.slug
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn genome_id(&self) -> &str {
        self.genome.id()
    }

    pub fn last_controls(&self) -> CreatureControls {
        self.last_controls
    }

    pub fn invalid_decisions(&self) -> u64 {
        self.invalid_decisions
    }

    /// Resets recurrent working memory and held control history (call when a
    /// new Clock duck visit starts, a scenario resets, or a human hands control
    /// back to the brain).
    pub fn reset(&mut self) {
        self.state = C3State::default();
        self.last_controls = CreatureControls::default();
    }

    /// Runs one forward step through the C3 network and decodes ordinary
    /// [`CreatureControls`] for the bound body profile, honoring recorded
    /// `mask_water_map` provenance when present.
    pub fn decide(&mut self, observation: &CreatureObservation) -> CreatureControls {
        let inferred = if self.mask_water_map && !observation.geometry.water_cells.is_empty() {
            self.genome
                .infer_lesioned(observation, &mut self.state, C3Lesion::NoWaterMap)
        } else {
            self.genome.infer(observation, &mut self.state)
        };
        let controls = match inferred {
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
            mask_water_map: false,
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

        // Cross-body binding: a creature_controls_v1 brain binds to both Duck and Spaceling.
        let loaded = load(dir.path(), &slug).unwrap();
        assert_eq!(
            loaded.bind_for(&BodyProfile::duck()).unwrap().id(),
            genome.id()
        );
        assert_eq!(
            loaded.bind_for(&BodyProfile::spaceling()).unwrap().id(),
            genome.id()
        );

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
                task: CreatureTask::SpacelingFlat,
                source_run_id: None,
                generation: None,
                recipe: None,
                notes: None,
                mask_water_map: false,
            },
            sample_genome(11),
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
        let mut config = TrainerConfig::spaceling_flat();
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
        assert_eq!(promoted.origin.task, CreatureTask::SpacelingFlat);
        assert_eq!(promoted.origin.generation, Some(1));
        assert_eq!(promoted.origin.notes.as_deref(), Some("smoke promotion"));
    }

    #[test]
    fn live_creature_driver_is_deterministic_and_resettable() {
        let genome = Arc::new(sample_genome(3));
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
        obs.self_goal[0] = 1.0;
        obs.self_goal[2] = 0.5;
        let c1 = a.decide(&obs);
        let c2 = a.decide(&obs);
        assert_eq!(c1, b.decide(&obs));
        assert_eq!(c2, b.decide(&obs));
        // Spaceling body profile suppresses Duck-only run/dive slots.
        assert!(!c1.run && !c1.dive);
        assert!(!c2.run && !c2.dive);
        a.reset();
        assert_eq!(a.decide(&obs), c1);
    }

    #[test]
    fn compressed_zst_round_trip_and_roster_loading() {
        let dir = tempfile::tempdir().unwrap();
        let g1 = sample_genome(17);
        let g2 = sample_genome(23);
        let duck_entry = CreatureBrainEntry::new(
            "duck-alpha",
            CreatureBrainOrigin {
                name: "Duck Alpha".into(),
                task: CreatureTask::ClockDuck,
                source_run_id: Some("run-a".into()),
                generation: Some(120),
                recipe: Some(crate::creature_task::recipe_id(CreatureTask::ClockDuck).into()),
                notes: None,
                mask_water_map: false,
            },
            g1.clone(),
        )
        .unwrap();
        let spaceling_entry = CreatureBrainEntry::new(
            "spaceling-beta",
            CreatureBrainOrigin {
                name: "Spaceling Beta".into(),
                task: CreatureTask::SpacelingFlat,
                source_run_id: Some("run-b".into()),
                generation: Some(80),
                recipe: Some(crate::creature_task::recipe_id(CreatureTask::SpacelingFlat).into()),
                notes: None,
                mask_water_map: false,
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

        // Task-filtered roster loads only ClockDuck brains for Clock, or all when None.
        let duck_roster = load_roster(
            Some(dir.path()),
            Some(CreatureTask::ClockDuck),
            BodyProfile::duck(),
        );
        assert_eq!(duck_roster.len(), 1);
        assert_eq!(duck_roster[0].slug(), "duck-alpha");
        let full_roster = load_roster(Some(dir.path()), None, BodyProfile::duck());
        assert_eq!(full_roster.len(), 2);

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
    fn live_champion_promotion_and_water_mask_provenance_are_enforced() {
        let run_dir = tempfile::tempdir().unwrap();
        let lib_dir = tempfile::tempdir().unwrap();
        let config = TrainerConfig {
            task: CreatureTask::ClockDuck,
            population: 4,
            islands: 1,
            migration_interval: 0,
            seed: 42,
            generations: 1,
            tournament: 2,
            case_mix: vec![engine_common::CoursePattern::ClockDuck(
                engine_common::ClockDuckCoursePattern::Steps,
            )],
            cases_per_generation: 1,
            workers: 2,
            auto_curriculum: true,
            swim_lesson: true,
            swim_weight: 0.20,
            mask_water_map: true,
            ..TrainerConfig::default()
        };
        let mut trainer = Trainer::new(config, run_dir.path().to_path_buf()).unwrap();
        trainer.run_generation().unwrap();

        // Explicit LiveChampion selector reports absence cleanly when none has qualified.
        let missing = build_entry_from_run_selected(
            run_dir.path(),
            "Live Swimmer",
            RunBrainSelector::LiveChampion,
            None,
        );
        assert!(missing.is_err());

        // Dry champion promotion preserves mask_water_map provenance from the run.
        let dry_entry = build_entry_from_run_selected(
            run_dir.path(),
            "Masked Dry Champ",
            RunBrainSelector::Champion,
            None,
        )
        .unwrap();
        assert!(dry_entry.origin.mask_water_map);
        save(lib_dir.path(), &dry_entry, false).unwrap();
        let reloaded = load(lib_dir.path(), &dry_entry.slug).unwrap();
        assert!(reloaded.origin.mask_water_map);

        // LiveCreatureDriver built from a masked entry honors mask_water_map on real wet
        // observations (bit-identical to clearing water_cells), while `.with_mask_water_map(false)`
        // enables an explicit unmasked intervention.
        let ep = scenario_clock::duck_swim::DuckSwimEpisode::new(
            scenario_clock::duck_swim::DuckSwimCase {
                seed: 42,
                entrance_right: false,
                width: 800,
                height: 480,
                kind: scenario_clock::duck_swim::DuckSwimKind::Submerged,
            },
        )
        .unwrap();
        let sensor = ep.shared_sensor().unwrap();
        let full_obs = ep.observation(&sensor).unwrap();
        assert!(
            full_obs.geometry.water_cells.iter().any(|&w| w > 0.0),
            "expected visible water pool from dry start bank"
        );
        let mut masked_obs = full_obs.clone();
        masked_obs.geometry.water_cells.clear();

        // Pick a deterministic genome whose output changes when water_cells is exposed (seed 42, idx 22).
        let sensitive = C3Genome::random(42, 22);
        let masked_entry = CreatureBrainEntry::new(
            "masked-swimmer",
            CreatureBrainOrigin {
                name: "Masked Swimmer".into(),
                task: CreatureTask::ClockDuck,
                source_run_id: Some("run-ab-masked".into()),
                generation: Some(10),
                recipe: Some(crate::creature_task::recipe_id(CreatureTask::ClockDuck).into()),
                notes: None,
                mask_water_map: true,
            },
            sensitive.clone(),
        )
        .unwrap();

        let mut masked_driver =
            LiveCreatureDriver::from_entry(&masked_entry, BodyProfile::duck()).unwrap();
        assert!(masked_driver.mask_water_map());
        let mut ref_driver =
            LiveCreatureDriver::from_genome("ref", "Ref", Arc::new(sensitive), BodyProfile::duck())
                .unwrap();
        let masked_ctrl = masked_driver.decide(&full_obs);
        let ref_masked_ctrl = ref_driver.decide(&masked_obs);
        assert_eq!(masked_ctrl, ref_masked_ctrl);

        let mut intervention_driver =
            LiveCreatureDriver::from_entry(&masked_entry, BodyProfile::duck())
                .unwrap()
                .with_mask_water_map(false);
        assert!(!intervention_driver.mask_water_map());
        ref_driver.reset();
        let exposed_ctrl = intervention_driver.decide(&full_obs);
        assert_eq!(exposed_ctrl, ref_driver.decide(&full_obs));
        assert_ne!(
            masked_ctrl, exposed_ctrl,
            "sensitive genome must differ between matched masked transfer and unmasked intervention"
        );

        // Queuing an unmask edit for the next generation must NOT rewrite committed
        // mask_water_map provenance for already-scored champions or genomes.
        let mut next_cfg = trainer.config().clone();
        next_cfg.generations = 2;
        next_cfg.mask_water_map = false;
        trainer.queue_edit(next_cfg).unwrap();
        let after_edit_champ = build_entry_from_run_selected(
            run_dir.path(),
            "Champ After Queued Edit",
            RunBrainSelector::Champion,
            None,
        )
        .unwrap();
        assert!(
            after_edit_champ.origin.mask_water_map,
            "queued unmask edit must not change committed champion mask provenance"
        );
        let champ_id = after_edit_champ.genome_id.clone();
        let after_edit_by_id = build_entry_from_run_selected(
            run_dir.path(),
            "Genome After Queued Edit",
            RunBrainSelector::Genome(&champ_id),
            None,
        )
        .unwrap();
        assert!(
            after_edit_by_id.origin.mask_water_map,
            "queued unmask edit must not change committed genome mask provenance"
        );

        // save_unique must treat masked vs visible entries of the same genome+name as distinct.
        let dup_dir = tempfile::tempdir().unwrap();
        let g = C3Genome::random(9, 0);
        let masked_origin = CreatureBrainOrigin {
            name: "Shared Weights".into(),
            task: CreatureTask::ClockDuck,
            source_run_id: Some("run-1".into()),
            generation: Some(1),
            recipe: Some(crate::creature_task::recipe_id(CreatureTask::ClockDuck).into()),
            notes: None,
            mask_water_map: true,
        };
        let visible_origin = CreatureBrainOrigin {
            mask_water_map: false,
            ..masked_origin.clone()
        };
        let saved_masked = save_unique(dup_dir.path(), masked_origin, g.clone()).unwrap();
        let saved_visible = save_unique(dup_dir.path(), visible_origin, g).unwrap();
        assert_ne!(saved_masked.slug, saved_visible.slug);
        assert!(saved_masked.origin.mask_water_map);
        assert!(!saved_visible.origin.mask_water_map);
    }
}
