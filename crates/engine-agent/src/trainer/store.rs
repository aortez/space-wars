//! The manifest is the commit point. Genome files and a generation's replay and
//! summary are durable before it advances. A crashed append is truncated on resume.
use super::{
    Generation, GenerationSummary, TrainerConfig, reason,
    selection::{Mutation, MutationPortfolio, NesState, PhaseTracker},
};
use crate::{
    creature_task, duck_recipe,
    evolution::{atomic_write, read_bounded},
};
use engine_common::{
    CoursePattern, CreatureTask,
    brain_controls::{CREATURE_PROFILE, CREATURE_SENSES},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use spacewars_ai::c3::{ARCHITECTURE, C3Genome, DECISION_TICKS};
use std::{
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, Read, Seek, SeekFrom, Write},
    path::Path,
    sync::Arc,
};

mod retention;

pub(super) const MANIFEST: &str = "checkpoint.json";
const HISTORY: &str = "generations.jsonl";
const MAILBOX: &str = "pending-edit.json";
const MANIFEST_LIMIT: usize = 1024 * 1024;
/// Worst-case 60 Hz generation (three traces up to 180,000 ticks on 2P Bubble
/// Bobble Full Run episodes via compact packed controls, plus robust check)
/// stays comfortably below 8 MiB.
const RECORD_LIMIT: usize = 8 * 1024 * 1024;
const MODEL_LIMIT: usize = 2 * 1024 * 1024;
const NES_STATE_LIMIT: usize = 8 * 1024 * 1024;
pub(super) const CHECKPOINT_VERSION: u32 = 1;
/// Compatibility epoch for checkpoint persistence and simulation semantics.
/// Bump this whenever a physics, sensor, curriculum, or checkpoint change
/// invalidates saved runs without already altering `Contract` fields.
pub(super) const COMPAT_EPOCH: &str = "c3_train_v2";

pub(super) fn compatibility_stamp(task: CreatureTask) -> String {
    let contract = Contract::for_task(task);
    let payload = serde_json::to_vec(&(COMPAT_EPOCH, CHECKPOINT_VERSION, &contract))
        .expect("contract compatibility stamp serializes");
    let digest = format!("{:x}", Sha256::digest(payload));
    format!(
        "{COMPAT_EPOCH}/v{CHECKPOINT_VERSION}/{}/{}",
        task.slug(),
        &digest[..16]
    )
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Contract {
    pub recipe: String,
    pub scoring: String,
    pub senses: String,
    pub profile: String,
    pub architecture: String,
    pub decision_ticks: u32,
    pub selection: String,
}
impl Contract {
    pub fn for_task(task: CreatureTask) -> Self {
        let binding = creature_task::binding_for_task(task);
        Self {
            recipe: creature_task::recipe_id(task).into(),
            scoring: creature_task::score_id(task).into(),
            senses: binding.senses,
            profile: binding.profile,
            ..Self::default()
        }
    }
}

impl Default for Contract {
    fn default() -> Self {
        Self {
            recipe: duck_recipe::RECIPE.into(),
            scoring: duck_recipe::SCORE.into(),
            senses: CREATURE_SENSES.into(),
            profile: CREATURE_PROFILE.into(),
            architecture: ARCHITECTURE.into(),
            decision_ticks: DECISION_TICKS,
            // Island demes with graduation-aligned curriculum review ranking
            // across all auto-curriculum tasks with review slots, protected
            // wild island, pinned robust champions, soft weight decay,
            // single-layer micro edits, coupled recurrent-unit wiring, and
            // antithetic Rank-NES + momentum.
            selection: "islands_pinned_nes_v6".into(),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Checkpoint {
    version: u32,
    pub run_id: String,
    pub runtime: String,
    contract: Contract,
    pub config: TrainerConfig,
    pub completed: u32,
    /// The kept genomes, the best first. Before the first generation, the
    /// starting genomes.
    pub population: Vec<String>,
    /// The kept genomes' fitness in their last generation.
    pub fitness: Vec<duck_recipe::Fitness>,
    pub phase: PhaseTracker,
    /// The mutation that bred the last generation's children.
    pub mutation: Mutation,
    pub history_bytes: u64,
    edit_revision: u64,
    archive: Vec<super::Champion>,
    /// Next generation's automatic 2D curriculum tier when enabled.
    #[serde(default)]
    pub curriculum_tier: Option<u8>,
    /// Re-baselined champion fitness on a newly graduated tier, applied on the
    /// next generation's promotion check.
    #[serde(default)]
    pub champion_override: Option<duck_recipe::Fitness>,
    /// Adaptive multi-scale mutation portfolio state (per-arm credit EMAs).
    #[serde(default)]
    pub portfolio: MutationPortfolio,
    /// Home island index that anchors the validated robust champion.
    #[serde(default)]
    pub champion_island: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Edit {
    run_id: String,
    revision: u64,
    pub effective_generation: u32,
    pub config: TrainerConfig,
    /// True when the edit explicitly changed `auto_curriculum` or `case_mix`,
    /// rather than inheriting them during a sparse edit of unrelated settings.
    #[serde(default)]
    pub explicit_mix: bool,
}

fn read<T: DeserializeOwned>(path: &Path, limit: usize) -> Result<T, String> {
    let bytes = read_bounded(path, limit).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}
fn write<T: Serialize>(path: &Path, value: &T, limit: usize) -> Result<(), String> {
    let json = serde_json::to_vec(value).map_err(reason)?;
    if json.len() > limit {
        return Err(format!("{} exceeds size limit", path.display()));
    }
    atomic_write(path, &json).map_err(reason)
}
fn lock_file(path: &Path) -> Result<File, String> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(reason)
}
pub(super) fn lock_run(dir: &Path) -> Result<File, String> {
    fs::create_dir_all(dir).map_err(reason)?;
    let file = lock_file(&dir.join("worker.lock"))?;
    file.try_lock().map_err(|e| {
        format!(
            "Run directory {} already in use or unavailable: {e}",
            dir.display()
        )
    })?;
    Ok(file)
}
/// Non-invasively checks whether another trainer process currently holds
/// `worker.lock` in `dir`, without creating files or blocking writers.
pub(super) fn is_run_locked(dir: &Path) -> bool {
    let Ok(file) = File::open(dir.join("worker.lock")) else {
        return false;
    };
    matches!(
        file.try_lock_shared(),
        Err(std::fs::TryLockError::WouldBlock)
    )
}
pub(super) fn prepare(dir: &Path) -> Result<(), String> {
    for child in ["genomes", "replays", "nes"] {
        fs::create_dir_all(dir.join(child)).map_err(reason)?;
    }
    atomic_write(&dir.join(HISTORY), b"").map_err(reason)
}
fn valid_id(id: &str) -> bool {
    id.len() == 64
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
pub(super) fn load_genome(dir: &Path, id: &str) -> Result<C3Genome, String> {
    if !valid_id(id) {
        return Err("Invalid C3 genome ID".into());
    }
    let bytes = read_bounded(&dir.join("genomes").join(format!("{id}.json")), MODEL_LIMIT)
        .map_err(|e| format!("Could not load genome {id}: {e}"))?;
    let genome = C3Genome::from_json(&bytes).map_err(|e| format!("Genome {id}: {e}"))?;
    if genome.id() != id {
        return Err(format!("Content does not match genome ID {id}"));
    }
    Ok(genome)
}
pub(super) fn save_genome(dir: &Path, genome: &C3Genome) -> Result<(), String> {
    let path = dir.join("genomes").join(format!("{}.json", genome.id()));
    if !path.try_exists().map_err(reason)? {
        atomic_write(&path, &genome.to_json().map_err(reason)?).map_err(reason)?;
    }
    Ok(())
}
pub(super) fn save_population(dir: &Path, population: &[Arc<C3Genome>]) -> Result<(), String> {
    population
        .iter()
        .try_for_each(|genome| save_genome(dir, genome))
}

impl Checkpoint {
    pub fn new(config: TrainerConfig, genomes: &[Arc<C3Genome>]) -> Result<Self, String> {
        let population: Vec<_> = genomes.iter().map(|g| g.id().to_owned()).collect();
        let contract = Contract::for_task(config.task);
        let runtime = compatibility_stamp(config.task);
        let identity =
            serde_json::to_vec(&(&contract, &config, &population, &runtime)).map_err(reason)?;
        let curriculum_tier = config.auto_curriculum.then(|| {
            config
                .case_mix
                .first()
                .and_then(|p| p.curriculum_tier())
                .unwrap_or(0)
        });
        Ok(Self {
            version: CHECKPOINT_VERSION,
            run_id: format!("{:x}", Sha256::digest(identity)),
            contract,
            mutation: config.mutation(),
            config,
            runtime,
            completed: 0,
            population,
            fitness: Vec::new(),
            phase: PhaseTracker::default(),
            history_bytes: 0,
            edit_revision: 0,
            archive: Vec::new(),
            curriculum_tier,
            champion_override: None,
            portfolio: MutationPortfolio::default(),
            champion_island: 0,
        })
    }
    pub fn save(&self, dir: &Path) -> Result<(), String> {
        write(&dir.join(MANIFEST), self, MANIFEST_LIMIT)
    }
    pub(super) fn archive(&self) -> &[super::Champion] {
        &self.archive
    }
    /// Effective configuration for the next generation, reflecting any automatic
    /// 2D curriculum tier graduation recorded in `curriculum_tier`.
    pub(super) fn effective_config(&self) -> TrainerConfig {
        let mut config = self.config.clone();
        if config.auto_curriculum
            && let Some(tier) = self.curriculum_tier
            && let Some(pattern) = CoursePattern::from_task_tier(config.task, tier)
        {
            config.case_mix = vec![pattern];
        }
        config
    }
    pub fn load(dir: &Path) -> Result<Self, String> {
        let s: Self = read(&dir.join(MANIFEST), MANIFEST_LIMIT)?;
        s.config.validate()?;
        let scored = if s.completed == 0 {
            s.fitness.is_empty()
        } else {
            s.fitness.len() == s.population.len()
        };
        if s.version != CHECKPOINT_VERSION
            || s.contract != Contract::for_task(s.config.task)
            || !valid_id(&s.run_id)
            || s.completed > s.config.generations
            || s.population.len() != s.config.population
            || s.population.iter().any(|id| !valid_id(id))
            || !scored
            || s.history_bytes > u64::from(s.completed) * 16384
            || !retention::valid(&s.archive, s.completed)
        {
            return Err("Invalid trainer checkpoint".into());
        }
        Ok(s)
    }
    pub fn load_nes(&self, dir: &Path, expected_dim: usize) -> Result<NesState, String> {
        if self.completed == 0 {
            return Ok(NesState::default());
        }
        let path = dir.join("nes").join(format!("{}.bin", self.completed));
        let bytes =
            read_bounded(&path, NES_STATE_LIMIT).map_err(|e| format!("{}: {e}", path.display()))?;
        let state = NesState::from_bytes(&bytes, expected_dim)?;
        let max_islands = self
            .config
            .effective_islands()
            .min((self.population.len() / 2).max(1));
        if state.islands.len() > max_islands {
            return Err(format!(
                "NES island count {} exceeds checkpoint island count {max_islands}",
                state.islands.len()
            ));
        }
        Ok(state)
    }
    pub fn edit(&self, dir: &Path) -> Result<Option<Edit>, String> {
        let path = dir.join(MAILBOX);
        if !path.try_exists().map_err(reason)? {
            return Ok(None);
        }
        let mut edit: Edit = read(&path, 16384)?;
        if edit.run_id != self.run_id {
            return Err("Edit belongs to a different run".into());
        }
        if edit.revision <= self.edit_revision {
            return Ok(None);
        }
        edit.config.validate_edit(&self.config)?;
        // A non-explicit pending edit inherits automatic tier graduations so
        // `read_config()`, `pending()`, and follow-up sparse edits never see a
        // stale pre-graduation tier.
        if !edit.explicit_mix
            && edit.effective_generation <= self.completed + 1
            && edit.config.auto_curriculum
            && let Some(tier) = self.curriculum_tier
            && let Some(pattern) = CoursePattern::from_task_tier(edit.config.task, tier)
        {
            edit.config.case_mix = vec![pattern];
        }
        Ok(Some(edit))
    }
    pub fn latest(&self, dir: &Path) -> Result<Option<Generation>, String> {
        if self.completed == 0 {
            return Ok(None);
        }
        let record = self.record(dir, self.completed)?;
        if record.config != self.config {
            return Err("Saved generation does not match its checkpoint".into());
        }
        Ok(Some(record))
    }

    pub fn record(&self, dir: &Path, generation: u32) -> Result<Generation, String> {
        if generation == 0 || generation > self.completed {
            return Err("Choose a completed generation for playback".into());
        }
        let path = dir.join("replays").join(format!("{generation}.json"));
        if generation <= self.completed.saturating_sub(retention::REPLAY_GENERATIONS)
            && !path.try_exists().map_err(reason)?
        {
            return Err(
                "This replay has expired; the generation's score remains in history".into(),
            );
        }
        let record: Generation = read(&path, RECORD_LIMIT)?;
        // The champion's replay comes from the generation that promoted it.
        if record.run_id != self.run_id
            || record.generation != generation
            || record.best.genome_id != record.champion.genome
            || record.best.generation != record.champion.generation
            || !(1..=generation).contains(&record.champion.generation)
            || [&record.current, &record.last_finished]
                .iter()
                .any(|replay| replay.generation != generation)
        {
            return Err("Saved replay does not match its generation".into());
        }
        for replay in [&record.current, &record.best, &record.last_finished] {
            if !valid_id(&replay.genome_id) {
                return Err("Saved replay does not match its generation".into());
            }
            replay.validate_replay().map_err(reason)?;
        }
        Ok(record)
    }
    pub fn history(&self, dir: &Path) -> Result<Vec<GenerationSummary>, String> {
        let f = File::open(dir.join(HISTORY)).map_err(reason)?;
        let mut history = Vec::new();
        for line in BufReader::new(f.take(self.history_bytes)).lines() {
            let r: GenerationSummary =
                serde_json::from_str(&line.map_err(reason)?).map_err(reason)?;
            if r.generation != history.len() as u32 + 1 || r.run_id != self.run_id {
                return Err("Generation history is out of order".into());
            }
            history.push(r);
        }
        if history.len() != self.completed as usize {
            return Err("Incomplete generation history".into());
        }
        Ok(history)
    }
    #[allow(clippy::too_many_arguments)]
    pub fn commit(
        &self,
        dir: &Path,
        record: &Generation,
        kept: &[Arc<C3Genome>],
        fitness: Vec<duck_recipe::Fitness>,
        phase: PhaseTracker,
        edit: Option<&Edit>,
        curriculum_tier: Option<u8>,
        champion_override: Option<duck_recipe::Fitness>,
        portfolio: MutationPortfolio,
        champion_island: usize,
        nes: &NesState,
    ) -> Result<Self, String> {
        let mut next = self.clone();
        next.completed = record.generation;
        next.config = record.config.clone();
        next.population = kept.iter().map(|g| g.id().to_owned()).collect();
        next.fitness = fitness;
        next.phase = phase;
        next.mutation = record.mutation;
        next.curriculum_tier = curriculum_tier;
        next.champion_override = champion_override;
        next.portfolio = portfolio;
        next.champion_island = champion_island;
        if record.robust.as_ref().is_some_and(|check| check.promoted) {
            retention::remember(&mut next.archive, &record.champion);
        }
        if let Some(e) = edit {
            next.edit_revision = e.revision;
        }
        write(
            &dir.join("replays")
                .join(format!("{}.json", record.generation)),
            record,
            RECORD_LIMIT,
        )?;
        let nes_bytes = nes.to_bytes();
        if nes_bytes.len() > NES_STATE_LIMIT {
            return Err("NES state exceeds size limit".into());
        }
        let nes_dir = dir.join("nes");
        fs::create_dir_all(&nes_dir).map_err(reason)?;
        atomic_write(
            &nes_dir.join(format!("{}.bin", record.generation)),
            &nes_bytes,
        )
        .map_err(reason)?;
        let mut history = restore_history(dir, self.history_bytes)?;
        let mut bytes = serde_json::to_vec(record.summary()).map_err(reason)?;
        bytes.push(b'\n');
        history.seek(SeekFrom::End(0)).map_err(reason)?;
        history
            .write_all(&bytes)
            .and_then(|_| history.sync_all())
            .map_err(reason)?;
        next.history_bytes += bytes.len() as u64;
        next.save(dir)?;
        Ok(next)
    }

    pub fn prune(&self, dir: &Path) -> Result<(), String> {
        retention::prune(self, dir)
    }
}
const MAX_DIAGNOSTIC_VALUE_CHARS: usize = 96;

#[derive(Deserialize)]
struct VersionHeader {
    version: u32,
}

fn sanitize_diagnostic_value(raw: &str) -> String {
    let mut out = String::new();
    let mut count = 0usize;
    let mut truncated = false;
    for ch in raw.chars() {
        for esc in ch.escape_default() {
            if count >= MAX_DIAGNOSTIC_VALUE_CHARS {
                truncated = true;
                break;
            }
            out.push(esc);
            count += 1;
        }
        if truncated {
            break;
        }
    }
    if truncated {
        out.push('…');
    }
    out
}

fn contract_mismatch_fields(saved: &Contract, expected: &Contract) -> Vec<String> {
    let mut diffs = Vec::new();
    let mut push_str = |name: &str, a: &str, b: &str| {
        if a != b {
            diffs.push(format!(
                "{name} '{}' != '{}'",
                sanitize_diagnostic_value(a),
                sanitize_diagnostic_value(b)
            ));
        }
    };
    push_str("recipe", &saved.recipe, &expected.recipe);
    push_str("scoring", &saved.scoring, &expected.scoring);
    push_str("senses", &saved.senses, &expected.senses);
    push_str("profile", &saved.profile, &expected.profile);
    push_str("architecture", &saved.architecture, &expected.architecture);
    push_str("selection", &saved.selection, &expected.selection);
    if saved.decision_ticks != expected.decision_ticks {
        diffs.push(format!(
            "decision_ticks {} != {}",
            saved.decision_ticks, expected.decision_ticks
        ));
    }
    diffs
}

/// Returns `None` when `dir` holds a valid checkpoint matching the current
/// format version, task contract, and compatibility epoch; otherwise returns
/// a concise single-line diagnostic explaining why the run will be rolled
/// forward.
pub(super) fn incompatibility_reason(dir: &Path) -> Option<String> {
    let state = match Checkpoint::load(dir) {
        Ok(state) => state,
        Err(err) => {
            let manifest = dir.join(MANIFEST);
            if let Ok(header) = read::<VersionHeader>(&manifest, MANIFEST_LIMIT)
                && header.version != CHECKPOINT_VERSION
            {
                return Some(format!(
                    "checkpoint version {} != expected {CHECKPOINT_VERSION}",
                    header.version
                ));
            }
            if let Ok(raw) = read::<Checkpoint>(&manifest, MANIFEST_LIMIT) {
                let expected = Contract::for_task(raw.config.task);
                if raw.contract != expected {
                    let diffs = contract_mismatch_fields(&raw.contract, &expected);
                    return Some(format!(
                        "{} contract mismatch ({})",
                        raw.config.task.label(),
                        diffs.join(", "),
                    ));
                }
            }
            return Some(sanitize_diagnostic_value(&err));
        }
    };
    let expected = compatibility_stamp(state.config.task);
    if state.runtime != expected {
        return Some(format!(
            "{} runtime stamp '{}' != expected '{expected}'",
            state.config.task.label(),
            sanitize_diagnostic_value(&state.runtime),
        ));
    }
    None
}

/// Returns whether `dir` contains a valid checkpoint matching the current
/// format version, task contract, and compatibility epoch.
#[cfg(test)]
#[allow(dead_code)]
pub(super) fn is_compatible(dir: &Path) -> bool {
    incompatibility_reason(dir).is_none()
}
pub(super) fn restore_history(dir: &Path, length: u64) -> Result<File, String> {
    let f = OpenOptions::new()
        .read(true)
        .write(true)
        .open(dir.join(HISTORY))
        .map_err(reason)?;
    match f.metadata().map_err(reason)?.len().cmp(&length) {
        std::cmp::Ordering::Less => {
            return Err("Generation history is shorter than its checkpoint".into());
        }
        std::cmp::Ordering::Greater => f
            .set_len(length)
            .and_then(|_| f.sync_all())
            .map_err(reason)?,
        std::cmp::Ordering::Equal => {}
    }
    Ok(f)
}
#[derive(Serialize, Deserialize)]
struct Scheduled {
    run_id: String,
    generation: u32,
    edit: Option<Edit>,
}
fn boundary_lock(dir: &Path) -> Result<File, String> {
    let lock = lock_file(&dir.join("edit.lock"))?;
    lock.lock().map_err(reason)?;
    Ok(lock)
}
pub(super) fn active_generation(dir: &Path, state: &Checkpoint) -> Option<u32> {
    active(dir, state).ok().flatten().map(|s| s.generation)
}
fn active(dir: &Path, state: &Checkpoint) -> Result<Option<Scheduled>, String> {
    let path = dir.join("active-generation.json");
    if !path.try_exists().map_err(reason)? {
        return Ok(None);
    }
    let active: Scheduled = read(&path, 32768)?;
    if active.run_id != state.run_id || active.generation > state.completed + 1 {
        return Err("Invalid scheduled generation".into());
    }
    Ok((active.generation > state.completed).then_some(active))
}
/// Freeze scheduling and offspring settings before workers see the generation.
/// A restarted owner repeats the reserved generation with its original edits.
pub(super) fn schedule(dir: &Path, state: &Checkpoint) -> Result<Option<Edit>, String> {
    let _lock = boundary_lock(dir)?;
    if let Some(active) = active(dir, state)? {
        return Ok(active.edit);
    }
    let generation = state.completed + 1;
    let edit = state
        .edit(dir)?
        .filter(|e| e.effective_generation <= generation);
    let schedule = Scheduled {
        run_id: state.run_id.clone(),
        generation,
        edit: edit.clone(),
    };
    write(&dir.join("active-generation.json"), &schedule, 32768)?;
    Ok(edit)
}
pub(super) fn submit_edit(dir: &Path, config: TrainerConfig) -> Result<Edit, String> {
    modify_edit(dir, |current| {
        *current = config;
        Ok(())
    })
}

pub(super) fn modify_edit(
    dir: &Path,
    modify: impl FnOnce(&mut TrainerConfig) -> Result<(), String>,
) -> Result<Edit, String> {
    try_modify_edit(dir, modify)?.ok_or_else(|| "Completed run cannot accept edits".into())
}

/// Applies `modify` to the next editable generation under the generation
/// boundary lock. Returns `Ok(None)` exclusively when the run has no remaining
/// unscheduled generation to edit; I/O, lock, and validation failures return `Err`.
pub(super) fn try_modify_edit(
    dir: &Path,
    modify: impl FnOnce(&mut TrainerConfig) -> Result<(), String>,
) -> Result<Option<Edit>, String> {
    let _lock = boundary_lock(dir)?;
    let state = Checkpoint::load(dir)?;
    let effective_generation =
        active(dir, &state)?.map_or(state.completed + 1, |s| s.generation + 1);
    let (previous, mut config, prev_explicit_mix) = match state.edit(dir)? {
        Some(edit) => {
            // Only merge `explicit_mix` across edits targeting the same
            // effective generation; preserve the active edit's configuration as
            // the base so reverting an active override back to the prior tier
            // still registers as an explicit mix change.
            let inherit_explicit =
                edit.effective_generation == effective_generation && edit.explicit_mix;
            (edit.revision, edit.config, inherit_explicit)
        }
        None => (state.edit_revision, state.effective_config(), false),
    };
    let before_mix = (config.auto_curriculum, config.case_mix.clone());
    modify(&mut config)?;
    config.validate_edit(&state.config)?;
    if config.generations < state.completed {
        return Err(format!(
            "Generation limit ({}) cannot be below completed generations ({})",
            config.generations, state.completed
        ));
    }
    if effective_generation > config.generations {
        return Ok(None);
    }
    let explicit_mix =
        prev_explicit_mix || (config.auto_curriculum, config.case_mix.clone()) != before_mix;
    let e = Edit {
        run_id: state.run_id,
        effective_generation,
        revision: previous.checked_add(1).ok_or("Edit sequence exhausted")?,
        config,
        explicit_mix,
    };
    write(&dir.join(MAILBOX), &e, 16384)?;
    Ok(Some(e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        duck_recipe::{DuckCase, DuckControls, Fitness, Score, Visit},
        trainer::{Champion, Phase, Replay, RobustCheck},
    };
    use engine_common::ClockDuckOutcome;
    use scenario_clock::{DUCK_TICKS, duck_training::DuckProgress};

    #[test]
    fn worst_case_60hz_generation_fits_record_limit_and_round_trips() {
        let ticks = DUCK_TICKS;
        let control_count = ticks.div_ceil(u64::from(DECISION_TICKS)) as usize;
        let progress = DuckProgress {
            tick: ticks,
            crossings: 3,
            cleared: 12,
            outcome: Some(ClockDuckOutcome::TimedOut),
            ..Default::default()
        };
        let score = Score::of(progress);
        // In JSON, `false` is one byte longer than `true`.
        let worst_control = DuckControls {
            move_milli: -1000,
            jump: false,
            run: false,
            dive: false,
        };
        let visit = Visit {
            case: DuckCase::seeded(1).into(),
            reference: None,
            progress,
            score,
            invalid_decisions: 0,
            decision_ticks: DECISION_TICKS,
            controls: vec![worst_control; control_count],
            crow_controls: Vec::new(),
            tank_controls: Vec::new(),
            enemy_tank_controls: Vec::new(),
            spaceling_controls: Vec::new(),
            ship_controls: Vec::new(),
            enemy_ship_controls: Vec::new(),
            contra_controls: Vec::new(),
            smb2_controls: Vec::new(),
            bb_controls: Vec::new(),
            bb_p2_controls: Vec::new(),
            smb3_controls: Vec::new(),
            lf_controls: Vec::new(),
            lf_p2_controls: Vec::new(),
            behavior: None,
        };
        let genome_id = "a".repeat(64);
        let replay = Replay {
            generation: 1,
            genome_id: genome_id.clone(),
            live_genome: None,
            visit,
        };
        let fitness = Fitness {
            worse: score,
            better: score,
            review: None,
        };
        let record = Generation {
            report: GenerationSummary {
                run_id: "b".repeat(64),
                generation: 1,
                config: TrainerConfig::default(),
                best_terms: score.terms(),
                door_exits: [[4, 4], [4, 4]],
                robust: Some(RobustCheck {
                    tank: None,
                    genome: genome_id.clone(),
                    samples: vec![fitness; 3],
                    fitness,
                    promoted: true,
                }),
                champion: Champion {
                    genome: genome_id,
                    generation: 1,
                    fitness,
                },
                mutation: TrainerConfig::default().mutation(),
                phase: Phase::Normal,
                mean_terms: score.terms(),
                spread_terms: [0.; 6],
                elapsed_seconds: 12.5,
                episodes_per_second: 16.0,
                curriculum_tier: None,
                curriculum_graduation: None,
                behavior: None,
                mutation_stats: None,
            },
            current: replay.clone(),
            best: replay.clone(),
            last_finished: replay,
        };

        let bytes = serde_json::to_vec(&record).unwrap();
        assert!(
            bytes.len() <= RECORD_LIMIT,
            "worst-case 60 Hz generation ({} bytes) exceeded RECORD_LIMIT ({RECORD_LIMIT})",
            bytes.len()
        );

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("1.json");
        write(&path, &record, RECORD_LIMIT).unwrap();
        let loaded: Generation = read(&path, RECORD_LIMIT).unwrap();
        for replay in [&loaded.current, &loaded.best, &loaded.last_finished] {
            replay.validate_replay().unwrap();
            assert_eq!(replay.controls.len(), control_count);
        }
    }

    #[test]
    fn worst_case_54000_tick_contra_generation_fits_record_limit_and_contract_matches_binding() {
        use crate::{creature_task::CreatureCase, nes_training::NesContraCase};
        use engine_common::{NesContraCoursePattern, brain_controls::ContraControls};

        let contract = Contract::for_task(CreatureTask::NesContra);
        assert_eq!(contract.senses, "contra_polar_v1");
        assert_eq!(contract.profile, "contra_controls_v1");

        let case = CreatureCase::NesContra(NesContraCase::seeded(
            42,
            NesContraCoursePattern::ContraFullGame,
            false,
        ));
        let ticks = NesContraCoursePattern::ContraFullGame.visit_ticks();
        assert_eq!(ticks, 54_000);
        let control_count = ticks.div_ceil(u64::from(DECISION_TICKS)) as usize;
        let progress = DuckProgress {
            tick: ticks,
            crossings: 48,
            cleared: 192,
            outcome: Some(ClockDuckOutcome::TimedOut),
            ..Default::default()
        };
        let score = Score::of_for_case(progress, case);
        let contra_controls: Vec<ContraControls> = (0..control_count)
            .map(|i| ContraControls {
                move_x_milli: ((i as i32 * 37) % 2001 - 1000) as i16,
                aim_y_milli: ((i as i32 * 53) % 2001 - 1000) as i16,
                jump: i % 3 == 0,
                fire: i % 2 == 0,
            })
            .collect();
        let visit = Visit {
            case,
            reference: None,
            progress,
            score,
            invalid_decisions: 0,
            decision_ticks: DECISION_TICKS,
            controls: Vec::new(),
            crow_controls: Vec::new(),
            tank_controls: Vec::new(),
            enemy_tank_controls: Vec::new(),
            spaceling_controls: Vec::new(),
            ship_controls: Vec::new(),
            enemy_ship_controls: Vec::new(),
            contra_controls: contra_controls.clone(),
            smb2_controls: Vec::new(),
            bb_controls: Vec::new(),
            bb_p2_controls: Vec::new(),
            smb3_controls: Vec::new(),
            lf_controls: Vec::new(),
            lf_p2_controls: Vec::new(),
            behavior: None,
        };
        let genome_id = "c".repeat(64);
        let replay = Replay {
            generation: 1,
            genome_id: genome_id.clone(),
            live_genome: None,
            visit,
        };
        let fitness = Fitness {
            worse: score,
            better: score,
            review: None,
        };
        let record = Generation {
            report: GenerationSummary {
                run_id: "d".repeat(64),
                generation: 1,
                config: TrainerConfig::nes_contra(None),
                best_terms: score.terms(),
                door_exits: [[0, 0], [0, 0]],
                robust: Some(RobustCheck {
                    tank: None,
                    genome: genome_id.clone(),
                    samples: vec![fitness; 3],
                    fitness,
                    promoted: true,
                }),
                champion: Champion {
                    genome: genome_id,
                    generation: 1,
                    fitness,
                },
                mutation: TrainerConfig::nes_contra(None).mutation(),
                phase: Phase::Normal,
                mean_terms: score.terms(),
                spread_terms: [0.; 6],
                elapsed_seconds: 120.0,
                episodes_per_second: 4.0,
                curriculum_tier: Some(9),
                curriculum_graduation: None,
                behavior: None,
                mutation_stats: None,
            },
            current: replay.clone(),
            best: replay.clone(),
            last_finished: replay,
        };

        let bytes = serde_json::to_vec(&record).unwrap();
        assert!(
            bytes.len() <= RECORD_LIMIT,
            "worst-case 54,000-tick Contra generation ({} bytes) exceeded RECORD_LIMIT ({RECORD_LIMIT})",
            bytes.len()
        );
        assert!(
            bytes.len() <= crate::remote::wire::MAX_FRAME_BYTES,
            "worst-case Contra generation exceeded remote wire frame bound"
        );

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("1.json");
        write(&path, &record, RECORD_LIMIT).unwrap();
        let loaded: Generation = read(&path, RECORD_LIMIT).unwrap();
        for replay in [&loaded.current, &loaded.best, &loaded.last_finished] {
            replay.validate_replay().unwrap();
            assert_eq!(replay.contra_controls, contra_controls);
        }
    }

    #[test]
    fn worst_case_54000_tick_smb2_generation_fits_record_limit_and_contract_matches_binding() {
        use crate::{creature_task::CreatureCase, nes_training::NesSmb2Case};
        use engine_common::{NesSmb2CoursePattern, brain_controls::Smb2Controls};

        let contract = Contract::for_task(CreatureTask::NesSmb2);
        assert_eq!(contract.senses, "smb2_polar_v1");
        assert_eq!(contract.profile, "smb2_controls_v1");

        let case = CreatureCase::NesSmb2(NesSmb2Case::seeded(
            42,
            NesSmb2CoursePattern::Smb2FullGame,
            false,
        ));
        let ticks = NesSmb2CoursePattern::Smb2FullGame.visit_ticks();
        assert_eq!(ticks, 54_000);
        let control_count = ticks.div_ceil(u64::from(DECISION_TICKS)) as usize;
        let progress = DuckProgress {
            tick: ticks,
            crossings: 84,
            cleared: 336,
            outcome: Some(ClockDuckOutcome::TimedOut),
            ..Default::default()
        };
        let score = Score::of_for_case(progress, case);
        let smb2_controls: Vec<Smb2Controls> = (0..control_count)
            .map(|i| Smb2Controls {
                move_x_milli: ((i as i32 * 41) % 2001 - 1000) as i16,
                move_y_milli: ((i as i32 * 59) % 2001 - 1000) as i16,
                jump: i % 3 == 0,
                action: i % 2 == 0,
            })
            .collect();
        let visit = Visit {
            case,
            reference: None,
            progress,
            score,
            invalid_decisions: 0,
            decision_ticks: DECISION_TICKS,
            controls: Vec::new(),
            crow_controls: Vec::new(),
            tank_controls: Vec::new(),
            enemy_tank_controls: Vec::new(),
            spaceling_controls: Vec::new(),
            ship_controls: Vec::new(),
            enemy_ship_controls: Vec::new(),
            contra_controls: Vec::new(),
            smb2_controls: smb2_controls.clone(),
            bb_controls: Vec::new(),
            bb_p2_controls: Vec::new(),
            smb3_controls: Vec::new(),
            lf_controls: Vec::new(),
            lf_p2_controls: Vec::new(),
            behavior: None,
        };
        let genome_id = "e".repeat(64);
        let replay = Replay {
            generation: 1,
            genome_id: genome_id.clone(),
            live_genome: None,
            visit,
        };
        let fitness = Fitness {
            worse: score,
            better: score,
            review: None,
        };
        let record = Generation {
            report: GenerationSummary {
                run_id: "f".repeat(64),
                generation: 1,
                config: TrainerConfig::nes_smb2(None),
                best_terms: score.terms(),
                door_exits: [[0, 0], [0, 0]],
                robust: Some(RobustCheck {
                    tank: None,
                    genome: genome_id.clone(),
                    samples: vec![fitness; 3],
                    fitness,
                    promoted: true,
                }),
                champion: Champion {
                    genome: genome_id,
                    generation: 1,
                    fitness,
                },
                mutation: TrainerConfig::nes_smb2(None).mutation(),
                phase: Phase::Normal,
                mean_terms: score.terms(),
                spread_terms: [0.; 6],
                elapsed_seconds: 120.0,
                episodes_per_second: 4.0,
                curriculum_tier: Some(9),
                curriculum_graduation: None,
                behavior: None,
                mutation_stats: None,
            },
            current: replay.clone(),
            best: replay.clone(),
            last_finished: replay,
        };

        let bytes = serde_json::to_vec(&record).unwrap();
        assert!(
            bytes.len() <= RECORD_LIMIT,
            "worst-case 54,000-tick SMB2 generation ({} bytes) exceeded RECORD_LIMIT ({RECORD_LIMIT})",
            bytes.len()
        );
        assert!(
            bytes.len() <= crate::remote::wire::MAX_FRAME_BYTES,
            "worst-case SMB2 generation exceeded remote wire frame bound"
        );

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("1.json");
        write(&path, &record, RECORD_LIMIT).unwrap();
        let loaded: Generation = read(&path, RECORD_LIMIT).unwrap();
        for replay in [&loaded.current, &loaded.best, &loaded.last_finished] {
            replay.validate_replay().unwrap();
            assert_eq!(replay.smb2_controls, smb2_controls);
        }
    }

    #[test]
    fn worst_case_180000_tick_2p_bb_generation_fits_record_limit_and_contract_matches_binding() {
        use crate::{creature_task::CreatureCase, nes_training::NesBubbleBobbleCase};
        use engine_common::{NesBubbleBobbleCoursePattern, brain_controls::BubbleBobbleControls};

        let contract = Contract::for_task(CreatureTask::NesBubbleBobble);
        assert_eq!(contract.senses, "bubble_bobble_polar_v1");
        assert_eq!(contract.profile, "bubble_bobble_controls_v1");

        let case = CreatureCase::NesBubbleBobble(NesBubbleBobbleCase::seeded(
            42,
            NesBubbleBobbleCoursePattern::BbFullRun,
            false,
        ));
        let ticks = NesBubbleBobbleCoursePattern::BbFullRun.visit_ticks();
        assert_eq!(ticks, 180_000);
        let control_count = ticks.div_ceil(u64::from(DECISION_TICKS)) as usize;
        let progress = DuckProgress {
            tick: ticks,
            crossings: 400,
            cleared: 1600,
            outcome: Some(ClockDuckOutcome::TimedOut),
            ..Default::default()
        };
        let score = Score::of_for_case(progress, case);
        let bb_controls: Vec<BubbleBobbleControls> = (0..control_count)
            .map(|i| BubbleBobbleControls {
                move_x_milli: ((i as i32 * 43) % 2001 - 1000) as i16,
                jump: i % 3 == 0,
                bubble: i % 2 == 0,
            })
            .collect();
        let bb_p2_controls: Vec<BubbleBobbleControls> = (0..control_count)
            .map(|i| BubbleBobbleControls {
                move_x_milli: ((i as i32 * 61) % 2001 - 1000) as i16,
                jump: i % 5 == 0,
                bubble: i % 3 == 1,
            })
            .collect();
        let visit = Visit {
            case,
            reference: None,
            progress,
            score,
            invalid_decisions: 0,
            decision_ticks: DECISION_TICKS,
            controls: Vec::new(),
            crow_controls: Vec::new(),
            tank_controls: Vec::new(),
            enemy_tank_controls: Vec::new(),
            spaceling_controls: Vec::new(),
            ship_controls: Vec::new(),
            enemy_ship_controls: Vec::new(),
            contra_controls: Vec::new(),
            smb2_controls: Vec::new(),
            bb_controls: bb_controls.clone(),
            bb_p2_controls: bb_p2_controls.clone(),
            smb3_controls: Vec::new(),
            lf_controls: Vec::new(),
            lf_p2_controls: Vec::new(),
            behavior: None,
        };
        let genome_id = "1".repeat(64);
        let replay = Replay {
            generation: 1,
            genome_id: genome_id.clone(),
            live_genome: None,
            visit,
        };
        let fitness = Fitness {
            worse: score,
            better: score,
            review: None,
        };
        let record = Generation {
            report: GenerationSummary {
                run_id: "2".repeat(64),
                generation: 1,
                config: TrainerConfig::nes_bubble_bobble(None),
                best_terms: score.terms(),
                door_exits: [[0, 0], [0, 0]],
                robust: Some(RobustCheck {
                    tank: None,
                    genome: genome_id.clone(),
                    samples: vec![fitness; 3],
                    fitness,
                    promoted: true,
                }),
                champion: Champion {
                    genome: genome_id,
                    generation: 1,
                    fitness,
                },
                mutation: TrainerConfig::nes_bubble_bobble(None).mutation(),
                phase: Phase::Normal,
                mean_terms: score.terms(),
                spread_terms: [0.; 6],
                elapsed_seconds: 120.0,
                episodes_per_second: 4.0,
                curriculum_tier: Some(9),
                curriculum_graduation: None,
                behavior: None,
                mutation_stats: None,
            },
            current: replay.clone(),
            best: replay.clone(),
            last_finished: replay,
        };

        let bytes = serde_json::to_vec(&record).unwrap();
        assert!(
            bytes.len() <= RECORD_LIMIT,
            "worst-case 180,000-tick 2P Bubble Bobble generation ({} bytes) exceeded RECORD_LIMIT ({RECORD_LIMIT})",
            bytes.len()
        );
        assert!(
            bytes.len() <= crate::remote::wire::MAX_FRAME_BYTES,
            "worst-case 2P Bubble Bobble generation exceeded remote wire frame bound"
        );

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("1.json");
        write(&path, &record, RECORD_LIMIT).unwrap();
        let loaded: Generation = read(&path, RECORD_LIMIT).unwrap();
        for replay in [&loaded.current, &loaded.best, &loaded.last_finished] {
            replay.validate_replay().unwrap();
            assert_eq!(replay.bb_controls, bb_controls);
            assert_eq!(replay.bb_p2_controls, bb_p2_controls);
        }
    }

    #[test]
    fn worst_case_120000_tick_smb3_generation_fits_record_limit_and_contract_matches_binding() {
        use crate::{creature_task::CreatureCase, nes_training::NesSmb3Case};
        use engine_common::{NesSmb3CoursePattern, brain_controls::Smb3Controls};

        let contract = Contract::for_task(CreatureTask::NesSmb3);
        assert_eq!(contract.senses, "smb3_polar_v1");
        assert_eq!(contract.profile, "smb3_controls_v1");

        let case = CreatureCase::NesSmb3(NesSmb3Case::seeded(
            7,
            NesSmb3CoursePattern::Smb3FullGame,
            false,
        ));
        let ticks = NesSmb3CoursePattern::Smb3FullGame.visit_ticks();
        assert_eq!(ticks, 120_000);
        let control_count = ticks.div_ceil(u64::from(DECISION_TICKS)) as usize;
        let progress = DuckProgress {
            tick: ticks,
            crossings: 240,
            cleared: 960,
            outcome: Some(ClockDuckOutcome::TimedOut),
            ..Default::default()
        };
        let score = Score::of_for_case(progress, case);
        let smb3_controls: Vec<Smb3Controls> = (0..control_count)
            .map(|i| Smb3Controls {
                move_x_milli: ((i as i32 * 37) % 2001 - 1000) as i16,
                move_y_milli: ((i as i32 * 53) % 2001 - 1000) as i16,
                jump: i % 3 == 0,
                action: i % 2 == 0,
            })
            .collect();
        let visit = Visit {
            case,
            reference: None,
            progress,
            score,
            invalid_decisions: 0,
            decision_ticks: DECISION_TICKS,
            controls: Vec::new(),
            crow_controls: Vec::new(),
            tank_controls: Vec::new(),
            enemy_tank_controls: Vec::new(),
            spaceling_controls: Vec::new(),
            ship_controls: Vec::new(),
            enemy_ship_controls: Vec::new(),
            contra_controls: Vec::new(),
            smb2_controls: Vec::new(),
            bb_controls: Vec::new(),
            bb_p2_controls: Vec::new(),
            smb3_controls: smb3_controls.clone(),
            lf_controls: Vec::new(),
            lf_p2_controls: Vec::new(),
            behavior: None,
        };
        let genome_id = "3".repeat(64);
        let replay = Replay {
            generation: 1,
            genome_id: genome_id.clone(),
            live_genome: None,
            visit,
        };
        let fitness = Fitness {
            worse: score,
            better: score,
            review: None,
        };
        let record = Generation {
            report: GenerationSummary {
                run_id: "4".repeat(64),
                generation: 1,
                config: TrainerConfig::nes_smb3(None),
                best_terms: score.terms(),
                door_exits: [[0, 0], [0, 0]],
                robust: Some(RobustCheck {
                    tank: None,
                    genome: genome_id.clone(),
                    samples: vec![fitness; 3],
                    fitness,
                    promoted: true,
                }),
                champion: Champion {
                    genome: genome_id,
                    generation: 1,
                    fitness,
                },
                mutation: TrainerConfig::nes_smb3(None).mutation(),
                phase: Phase::Normal,
                mean_terms: score.terms(),
                spread_terms: [0.; 6],
                elapsed_seconds: 120.0,
                episodes_per_second: 4.0,
                curriculum_tier: Some(9),
                curriculum_graduation: None,
                behavior: None,
                mutation_stats: None,
            },
            current: replay.clone(),
            best: replay.clone(),
            last_finished: replay,
        };

        let bytes = serde_json::to_vec(&record).unwrap();
        assert!(
            bytes.len() <= RECORD_LIMIT,
            "worst-case 120,000-tick SMB3 generation ({} bytes) exceeded RECORD_LIMIT ({RECORD_LIMIT})",
            bytes.len()
        );
        assert!(
            bytes.len() <= crate::remote::wire::MAX_FRAME_BYTES,
            "worst-case SMB3 generation exceeded remote wire frame bound"
        );

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("1.json");
        write(&path, &record, RECORD_LIMIT).unwrap();
        let loaded: Generation = read(&path, RECORD_LIMIT).unwrap();
        for replay in [&loaded.current, &loaded.best, &loaded.last_finished] {
            replay.validate_replay().unwrap();
            assert_eq!(replay.smb3_controls, smb3_controls);
        }
    }

    #[test]
    fn worst_case_126000_tick_2p_life_force_generation_fits_record_limit_and_contract_matches_binding()
     {
        use crate::{creature_task::CreatureCase, nes_training::NesLifeForceCase};
        use engine_common::{NesLifeForceCoursePattern, brain_controls::LifeForceControls};

        let contract = Contract::for_task(CreatureTask::NesLifeForce);
        assert_eq!(contract.senses, "life_force_polar_v1");
        assert_eq!(contract.profile, "life_force_controls_v1");

        let case = CreatureCase::NesLifeForce(NesLifeForceCase::seeded(
            19,
            NesLifeForceCoursePattern::LfFullCoop,
            false,
        ));
        let ticks = NesLifeForceCoursePattern::LfFullCoop.visit_ticks();
        assert_eq!(ticks, 126_000);
        let control_count = ticks.div_ceil(u64::from(DECISION_TICKS)) as usize;
        let progress = DuckProgress {
            tick: ticks,
            crossings: 24,
            cleared: 120,
            outcome: Some(ClockDuckOutcome::TimedOut),
            ..Default::default()
        };
        let score = Score::of_for_case(progress, case);
        let lf_controls: Vec<LifeForceControls> = (0..control_count)
            .map(|i| LifeForceControls {
                move_x_milli: ((i as i32 * 37) % 2001 - 1000) as i16,
                move_y_milli: ((i as i32 * 53) % 2001 - 1000) as i16,
                fire: i % 2 == 0,
                power_up: i % 11 == 0,
            })
            .collect();
        let lf_p2_controls: Vec<LifeForceControls> = (0..control_count)
            .map(|i| LifeForceControls {
                move_x_milli: ((i as i32 * 67) % 2001 - 1000) as i16,
                move_y_milli: ((i as i32 * 29) % 2001 - 1000) as i16,
                fire: i % 3 == 0,
                power_up: i % 13 == 0,
            })
            .collect();
        let visit = Visit {
            case,
            reference: None,
            progress,
            score,
            invalid_decisions: 0,
            decision_ticks: DECISION_TICKS,
            controls: Vec::new(),
            crow_controls: Vec::new(),
            tank_controls: Vec::new(),
            enemy_tank_controls: Vec::new(),
            spaceling_controls: Vec::new(),
            ship_controls: Vec::new(),
            enemy_ship_controls: Vec::new(),
            contra_controls: Vec::new(),
            smb2_controls: Vec::new(),
            bb_controls: Vec::new(),
            bb_p2_controls: Vec::new(),
            smb3_controls: Vec::new(),
            lf_controls: lf_controls.clone(),
            lf_p2_controls: lf_p2_controls.clone(),
            behavior: None,
        };
        let genome_id = "5".repeat(64);
        let replay = Replay {
            generation: 1,
            genome_id: genome_id.clone(),
            live_genome: None,
            visit,
        };
        let fitness = Fitness {
            worse: score,
            better: score,
            review: None,
        };
        let record = Generation {
            report: GenerationSummary {
                run_id: "6".repeat(64),
                generation: 1,
                config: TrainerConfig::nes_life_force(None),
                best_terms: score.terms(),
                door_exits: [[0, 0], [0, 0]],
                robust: Some(RobustCheck {
                    tank: None,
                    genome: genome_id.clone(),
                    samples: vec![fitness; 3],
                    fitness,
                    promoted: true,
                }),
                champion: Champion {
                    genome: genome_id,
                    generation: 1,
                    fitness,
                },
                mutation: TrainerConfig::nes_life_force(None).mutation(),
                phase: Phase::Normal,
                mean_terms: score.terms(),
                spread_terms: [0.; 6],
                elapsed_seconds: 120.0,
                episodes_per_second: 4.0,
                curriculum_tier: Some(8),
                curriculum_graduation: None,
                behavior: None,
                mutation_stats: None,
            },
            current: replay.clone(),
            best: replay.clone(),
            last_finished: replay,
        };

        let bytes = serde_json::to_vec(&record).unwrap();
        assert!(
            bytes.len() <= RECORD_LIMIT,
            "worst-case 126,000-tick 2P Life Force generation ({} bytes) exceeded RECORD_LIMIT ({RECORD_LIMIT})",
            bytes.len()
        );
        assert!(
            bytes.len() <= crate::remote::wire::MAX_FRAME_BYTES,
            "worst-case 2P Life Force generation exceeded remote wire frame bound"
        );

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("1.json");
        write(&path, &record, RECORD_LIMIT).unwrap();
        let loaded: Generation = read(&path, RECORD_LIMIT).unwrap();
        for replay in [&loaded.current, &loaded.best, &loaded.last_finished] {
            replay.validate_replay().unwrap();
            assert_eq!(replay.lf_controls, lf_controls);
            assert_eq!(replay.lf_p2_controls, lf_p2_controls);
        }
    }
}
