//! Persistent strict-FIFO training job queue owned by `ManagedServer`.
//!
//! Stores ordered training and resume jobs in `<root>/queue.json` using atomic
//! rename writes so power outages or daemon restarts pick up the active job
//! from its last checkpoint and continue draining the queue automatically.

use super::wire::RunSeedSource;
use crate::trainer::{MAX_GENERATIONS, TrainerConfig};
use engine_common::CreatureTask;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub const QUEUE_VERSION: u32 = 1;
pub const QUEUE_FILENAME: &str = "queue.json";
const MAX_QUEUED_ITEMS: usize = 128;
const MAX_HISTORY_ITEMS: usize = 64;
const MAX_LABEL_LEN: usize = 64;
const MAX_RUN_NAME_LEN: usize = 256;
const MAX_WALL_MINUTES: u32 = 30 * 24 * 60;

/// Optional early-stop triggers evaluated at every generation boundary on top
/// of a job's hard generation cap.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueueStopConditions {
    /// Stop early once accumulated active wall-clock time reaches this many minutes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_minutes: Option<u32>,
    /// Stop early if generations since the last champion promotion reach this limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stagnation_limit: Option<u32>,
    /// Stop early once `curriculum_tier` reaches at least this tier index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_tier: Option<u8>,
}

impl QueueStopConditions {
    pub fn validate(&self) -> Result<(), String> {
        if let Some(m) = self.max_minutes
            && !(1..=MAX_WALL_MINUTES).contains(&m)
        {
            return Err(format!(
                "Queue max_minutes must be 1–{MAX_WALL_MINUTES}, got {m}"
            ));
        }
        if let Some(s) = self.stagnation_limit
            && !(1..=MAX_GENERATIONS).contains(&s)
        {
            return Err(format!(
                "Queue stagnation_limit must be 1–{MAX_GENERATIONS}, got {s}"
            ));
        }
        if let Some(t) = self.target_tier
            && t > 15
        {
            return Err(format!("Queue target_tier must be 0–15, got {t}"));
        }
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.max_minutes.is_none() && self.stagnation_limit.is_none() && self.target_tier.is_none()
    }

    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if let Some(m) = self.max_minutes {
            if m >= 60 && m % 60 == 0 {
                parts.push(format!("{}h", m / 60));
            } else {
                parts.push(format!("{m}m"));
            }
        }
        if let Some(s) = self.stagnation_limit {
            parts.push(format!("stag {s}g"));
        }
        if let Some(t) = self.target_tier {
            parts.push(format!("→T{t}"));
        }
        parts.join(" · ")
    }
}

/// What a queued job runs when it reaches the head of the FIFO queue.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum QueueJobSpec {
    /// Start a fresh (or seeded) managed run under the server root.
    Train {
        config: TrainerConfig,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seed: Option<RunSeedSource>,
    },
    /// Resume an existing saved run (by catalog run name or server path),
    /// optionally extending its generation cap.
    Resume {
        run_name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target_generations: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        add_generations: Option<u32>,
    },
}

impl QueueJobSpec {
    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::Train { config, seed } => {
                config.validate()?;
                if let Some(RunSeedSource::Run { run_name, .. }) = seed {
                    validate_run_name(run_name, "Seed run name")?;
                }
                Ok(())
            }
            Self::Resume {
                run_name,
                target_generations,
                add_generations,
            } => {
                validate_run_name(run_name, "Resume run name")?;
                if target_generations.is_some() && add_generations.is_some() {
                    return Err(
                        "Specify either target_generations or add_generations for a resume job, not both"
                            .into(),
                    );
                }
                if let Some(g) = target_generations
                    && !(1..=MAX_GENERATIONS).contains(g)
                {
                    return Err(format!(
                        "Resume target_generations must be 1–{MAX_GENERATIONS}, got {g}"
                    ));
                }
                if let Some(g) = add_generations
                    && !(1..=MAX_GENERATIONS).contains(g)
                {
                    return Err(format!(
                        "Resume add_generations must be 1–{MAX_GENERATIONS}, got {g}"
                    ));
                }
                Ok(())
            }
        }
    }

    pub fn initial_task(&self) -> Option<CreatureTask> {
        match self {
            Self::Train { config, .. } => Some(config.task),
            Self::Resume { .. } => None,
        }
    }

    pub fn initial_target_generations(&self) -> u32 {
        match self {
            Self::Train { config, .. } => config.generations,
            Self::Resume {
                target_generations,
                add_generations,
                ..
            } => target_generations.or(*add_generations).unwrap_or(0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueueJobStatus {
    Queued,
    Running,
    Completed,
    StoppedEarly,
    Skipped,
    Cancelled,
    Failed,
}

impl QueueJobStatus {
    pub const fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Completed | Self::StoppedEarly | Self::Skipped | Self::Cancelled | Self::Failed
        )
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Queued => "Queued",
            Self::Running => "Live",
            Self::Completed => "Done",
            Self::StoppedEarly => "Early",
            Self::Skipped => "Skipped",
            Self::Cancelled => "Stopped",
            Self::Failed => "Failed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueueItem {
    pub id: u64,
    pub label: String,
    pub spec: QueueJobSpec,
    #[serde(default)]
    pub stop: QueueStopConditions,
    #[serde(default)]
    pub auto_analyze: bool,
    pub status: QueueJobStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<CreatureTask>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_dir_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at_unix: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at_unix: Option<u64>,
    #[serde(default)]
    pub elapsed_seconds: u64,
    #[serde(default)]
    pub completed_generations: u32,
    #[serde(default)]
    pub target_generations: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curriculum_tier: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report_path: Option<String>,
}

/// Complete FIFO queue state persisted in `<root>/queue.json` and broadcast
/// over the remote training wire protocol.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueueSnapshot {
    pub version: u32,
    pub next_id: u64,
    #[serde(default)]
    pub pause_after_current: bool,
    #[serde(default)]
    pub items: Vec<QueueItem>,
}

impl Default for QueueSnapshot {
    fn default() -> Self {
        Self {
            version: QUEUE_VERSION,
            next_id: 1,
            pause_after_current: false,
            items: Vec::new(),
        }
    }
}

impl QueueSnapshot {
    pub fn file_path(root: &Path) -> PathBuf {
        root.join(QUEUE_FILENAME)
    }

    /// Loads `<root>/queue.json`, returning an empty queue if missing or unreadable.
    pub fn load(root: &Path) -> Self {
        let path = Self::file_path(root);
        let Ok(bytes) = fs::read(&path) else {
            return Self::default();
        };
        match serde_json::from_slice::<Self>(&bytes) {
            Ok(mut q) if q.version == QUEUE_VERSION => {
                let max_id = q.items.iter().map(|i| i.id).max().unwrap_or(0);
                if q.next_id <= max_id {
                    q.next_id = max_id + 1;
                }
                q
            }
            Ok(other) => {
                eprintln!(
                    "Ignoring unsupported queue version {} in {}",
                    other.version,
                    path.display()
                );
                Self::default()
            }
            Err(err) => {
                eprintln!("Ignoring corrupt queue file {}: {err}", path.display());
                Self::default()
            }
        }
    }

    /// Atomically persists the queue snapshot to `<root>/queue.json`.
    pub fn save(&self, root: &Path) -> Result<(), String> {
        fs::create_dir_all(root).map_err(|e| format!("Failed to create queue root: {e}"))?;
        let payload = serde_json::to_vec_pretty(self)
            .map_err(|e| format!("Failed to encode queue.json: {e}"))?;
        let mut tmp = tempfile::NamedTempFile::new_in(root)
            .map_err(|e| format!("Failed to create temp queue file: {e}"))?;
        tmp.write_all(&payload)
            .map_err(|e| format!("Failed to write temp queue file: {e}"))?;
        tmp.as_file()
            .sync_all()
            .map_err(|e| format!("Failed to sync temp queue file: {e}"))?;
        tmp.persist(Self::file_path(root))
            .map_err(|e| format!("Failed to persist queue.json: {e}"))?;
        Ok(())
    }

    pub fn queued_count(&self) -> usize {
        self.items
            .iter()
            .filter(|i| i.status == QueueJobStatus::Queued)
            .count()
    }

    pub fn running_id(&self) -> Option<u64> {
        self.items
            .iter()
            .find(|i| i.status == QueueJobStatus::Running)
            .map(|i| i.id)
    }

    /// Indices of all active (`Running`) and pending (`Queued`) items in their
    /// exact unified FIFO order.
    pub fn active_and_queued_indices(&self) -> Vec<usize> {
        self.items
            .iter()
            .enumerate()
            .filter_map(|(idx, item)| {
                matches!(
                    item.status,
                    QueueJobStatus::Running | QueueJobStatus::Queued
                )
                .then_some(idx)
            })
            .collect()
    }

    /// ID of the job currently at the front (slot 0) of the active+pending list.
    pub fn front_active_or_queued_id(&self) -> Option<u64> {
        self.items
            .iter()
            .find(|i| matches!(i.status, QueueJobStatus::Running | QueueJobStatus::Queued))
            .map(|i| i.id)
    }

    /// True when a `Running` job has been pushed below slot 0 by a reorder and
    /// is yielding to whichever `Queued` job now sits at slot 0.
    pub fn is_yielding(&self) -> bool {
        matches!(
            (self.running_id(), self.front_active_or_queued_id()),
            (Some(running), Some(front)) if running != front
        )
    }

    pub fn next_queued_id(&self) -> Option<u64> {
        self.items
            .iter()
            .find(|i| i.status == QueueJobStatus::Queued)
            .map(|i| i.id)
    }

    pub fn item(&self, id: u64) -> Option<&QueueItem> {
        self.items.iter().find(|i| i.id == id)
    }

    pub fn item_mut(&mut self, id: u64) -> Option<&mut QueueItem> {
        self.items.iter_mut().find(|i| i.id == id)
    }

    /// Inserts a newly started `Running` job at slot 0 of the active+pending
    /// list so runs started via `New run`, `Resume`, or server auto-start are
    /// tracked as first-class queue entries alongside FIFO-queued jobs.
    #[allow(clippy::too_many_arguments)]
    pub fn insert_running_front(
        &mut self,
        label: Option<String>,
        spec: QueueJobSpec,
        stop: QueueStopConditions,
        auto_analyze: bool,
        task: CreatureTask,
        run_dir_name: String,
        completed: u32,
        target: u32,
        tier: Option<u8>,
    ) -> Result<u64, String> {
        spec.validate()?;
        stop.validate()?;
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        let label = normalize_label(label.as_deref(), &spec, id)?;
        let insert_at = self
            .active_and_queued_indices()
            .first()
            .copied()
            .unwrap_or(self.items.len());
        self.items.insert(
            insert_at,
            QueueItem {
                id,
                label,
                spec,
                stop,
                auto_analyze,
                status: QueueJobStatus::Running,
                task: Some(task),
                run_dir_name: Some(run_dir_name),
                started_at_unix: Some(now_unix()),
                finished_at_unix: None,
                elapsed_seconds: 0,
                completed_generations: completed,
                target_generations: target,
                curriculum_tier: tier,
                reason: None,
                report_path: None,
            },
        );
        Ok(id)
    }

    pub fn enqueue(
        &mut self,
        label: Option<String>,
        spec: QueueJobSpec,
        stop: QueueStopConditions,
        auto_analyze: bool,
    ) -> Result<u64, String> {
        spec.validate()?;
        stop.validate()?;
        if self.queued_count() >= MAX_QUEUED_ITEMS {
            return Err(format!(
                "Queue is full (maximum {MAX_QUEUED_ITEMS} pending jobs)"
            ));
        }
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        let label = normalize_label(label.as_deref(), &spec, id)?;
        let task = spec.initial_task();
        let target_generations = spec.initial_target_generations();
        self.items.push(QueueItem {
            id,
            label,
            spec,
            stop,
            auto_analyze,
            status: QueueJobStatus::Queued,
            task,
            run_dir_name: None,
            started_at_unix: None,
            finished_at_unix: None,
            elapsed_seconds: 0,
            completed_generations: 0,
            target_generations,
            curriculum_tier: None,
            reason: None,
            report_path: None,
        });
        Ok(id)
    }

    pub fn remove(&mut self, id: u64) -> Result<(), String> {
        let Some(pos) = self.items.iter().position(|i| i.id == id) else {
            return Err(format!("Queue job #{id} not found"));
        };
        if self.items[pos].status != QueueJobStatus::Queued {
            return Err(format!(
                "Queue job #{id} is {} and cannot be removed (use Skip for the active job)",
                self.items[pos].status.label()
            ));
        }
        self.items.remove(pos);
        Ok(())
    }

    /// Reorders any active (`Running`) or pending (`Queued`) item across the
    /// unified active+pending FIFO list (`delta < 0` moves earlier, `delta > 0`
    /// moves later). Moving a `Queued` item ahead of `Running` (or moving
    /// `Running` down) schedules a graceful yield at the generation boundary;
    /// moving `Running` back to slot 0 cancels the pending yield.
    pub fn move_item(&mut self, id: u64, delta: i32) -> Result<(), String> {
        if delta == 0 {
            return Ok(());
        }
        let active_indices = self.active_and_queued_indices();
        let Some(pos) = active_indices
            .iter()
            .position(|&idx| self.items[idx].id == id)
        else {
            return Err(format!("Active or queued job #{id} not found"));
        };
        let target_pos = (pos as isize + delta as isize)
            .clamp(0, active_indices.len().saturating_sub(1) as isize)
            as usize;
        if target_pos == pos {
            return Ok(());
        }
        let mut cursor = pos;
        if target_pos < pos {
            while cursor > target_pos {
                self.items
                    .swap(active_indices[cursor], active_indices[cursor - 1]);
                cursor -= 1;
            }
        } else {
            while cursor < target_pos {
                self.items
                    .swap(active_indices[cursor], active_indices[cursor + 1]);
                cursor += 1;
            }
        }
        Ok(())
    }

    /// Moves a yielding `Running` job back to slot 0 so it continues uninterrupted.
    pub fn cancel_yield(&mut self) -> Result<(), String> {
        let Some(rid) = self.running_id() else {
            return Ok(());
        };
        let active_indices = self.active_and_queued_indices();
        let Some(pos) = active_indices
            .iter()
            .position(|&idx| self.items[idx].id == rid)
        else {
            return Ok(());
        };
        if pos == 0 {
            return Ok(());
        }
        self.move_item(rid, -(pos as i32))
    }

    /// Parks a yielding `Running` job back to `Queued` in its exact current
    /// slot, preserving its saved run directory, generation count, and
    /// accumulated active runtime so it resumes cleanly later.
    pub fn park_running(&mut self, id: u64) {
        if let Some(item) = self.item_mut(id)
            && item.status == QueueJobStatus::Running
        {
            item.status = QueueJobStatus::Queued;
            item.reason = None;
        }
    }

    pub fn clear_queued(&mut self) -> usize {
        let before = self.items.len();
        self.items.retain(|i| i.status != QueueJobStatus::Queued);
        before - self.items.len()
    }

    pub fn mark_running(
        &mut self,
        id: u64,
        task: CreatureTask,
        run_dir_name: String,
        completed: u32,
        target: u32,
        tier: Option<u8>,
    ) {
        if let Some(item) = self.item_mut(id) {
            item.status = QueueJobStatus::Running;
            item.task = Some(task);
            item.run_dir_name = Some(run_dir_name);
            if item.started_at_unix.is_none() {
                item.started_at_unix = Some(now_unix());
            }
            item.completed_generations = completed;
            item.target_generations = target;
            item.curriculum_tier = tier;
            item.reason = None;
        }
    }

    pub fn update_progress(
        &mut self,
        id: u64,
        completed: u32,
        target: u32,
        add_elapsed_secs: u64,
        tier: Option<u8>,
    ) {
        if let Some(item) = self.item_mut(id) {
            item.completed_generations = completed;
            item.target_generations = target;
            item.elapsed_seconds = item.elapsed_seconds.saturating_add(add_elapsed_secs);
            item.curriculum_tier = tier;
        }
    }

    pub fn mark_finished(
        &mut self,
        id: u64,
        status: QueueJobStatus,
        reason: Option<String>,
        report_path: Option<String>,
    ) {
        if let Some(item) = self.item_mut(id) {
            item.status = status;
            item.finished_at_unix = Some(now_unix());
            item.reason = reason;
            if report_path.is_some() {
                item.report_path = report_path;
            }
        }
        self.trim_history();
    }

    /// Resolves a seed or resume run name that may reference an earlier queued
    /// job's `label` (returning that job's created `run_dir_name` if present).
    pub fn resolve_prior_job_run_name(&self, name: &str) -> Option<String> {
        self.items
            .iter()
            .rev()
            .find(|item| item.label == name && item.run_dir_name.is_some())
            .and_then(|item| item.run_dir_name.clone())
    }

    fn trim_history(&mut self) {
        let terminal_count = self.items.iter().filter(|i| i.status.is_terminal()).count();
        if terminal_count <= MAX_HISTORY_ITEMS {
            return;
        }
        let mut to_drop = terminal_count - MAX_HISTORY_ITEMS;
        self.items.retain(|i| {
            if to_drop > 0 && i.status.is_terminal() {
                to_drop -= 1;
                false
            } else {
                true
            }
        });
    }
}

/// Evaluates hard generation limit and composable optional early-stop triggers
/// at a generation boundary.
pub fn evaluate_stop_reason(
    item: &QueueItem,
    completed: u32,
    effective_generations: u32,
    since_improvement: u32,
    curriculum_tier: Option<u8>,
) -> Option<(QueueJobStatus, String)> {
    if completed >= effective_generations {
        return Some((
            QueueJobStatus::Completed,
            format!("Reached {effective_generations} generations"),
        ));
    }
    if let Some(target_tier) = item.stop.target_tier
        && curriculum_tier.is_some_and(|tier| tier >= target_tier)
    {
        return Some((
            QueueJobStatus::StoppedEarly,
            format!("Reached curriculum tier T{target_tier}"),
        ));
    }
    if let Some(max_minutes) = item.stop.max_minutes
        && item.elapsed_seconds >= u64::from(max_minutes) * 60
    {
        return Some((
            QueueJobStatus::StoppedEarly,
            format!("Reached {max_minutes}m wall-clock budget"),
        ));
    }
    if let Some(limit) = item.stop.stagnation_limit
        && since_improvement >= limit
    {
        return Some((
            QueueJobStatus::StoppedEarly,
            format!("Stagnated {since_improvement} gens without improvement"),
        ));
    }
    None
}

/// Produces a filesystem-safe slug fragment from a queue job label.
pub fn safe_slug(label: &str) -> String {
    let mut out = String::new();
    let mut last_dash = true;
    for ch in label.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if ch == '_' {
            out.push('_');
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
        if out.len() >= 36 {
            break;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() { "job".into() } else { out }
}

fn validate_run_name(name: &str, field: &str) -> Result<(), String> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_RUN_NAME_LEN || trimmed.bytes().any(|b| b == 0) {
        return Err(format!("{field} must be 1–{MAX_RUN_NAME_LEN} valid bytes"));
    }
    Ok(())
}

fn normalize_label(raw: Option<&str>, spec: &QueueJobSpec, id: u64) -> Result<String, String> {
    if let Some(text) = raw.map(str::trim).filter(|s| !s.is_empty()) {
        if text.len() > MAX_LABEL_LEN || text.bytes().any(|b| b.is_ascii_control()) {
            return Err(format!(
                "Queue label must be 1–{MAX_LABEL_LEN} printable characters"
            ));
        }
        return Ok(text.to_owned());
    }
    let auto = match spec {
        QueueJobSpec::Train { config, .. } => {
            let short = match config.task {
                CreatureTask::ClockDuck => "duck",
                CreatureTask::ClockCrow => "crow",
                CreatureTask::ClockTank => "tank",
                CreatureTask::SpacelingFlat => "spaceling",
                CreatureTask::SpacelingPlanet => "planet",
            };
            format!("{short}-g{}-s{}", config.generations, config.seed)
        }
        QueueJobSpec::Resume {
            run_name,
            target_generations,
            add_generations,
        } => {
            let base = Path::new(run_name)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(run_name);
            let suffix = if let Some(g) = target_generations {
                format!("g{g}")
            } else if let Some(g) = add_generations {
                format!("+{g}g")
            } else {
                format!("q{id}")
            };
            let mut combined = format!("resume-{base}-{suffix}");
            combined.truncate(MAX_LABEL_LEN);
            combined
        }
    };
    Ok(auto)
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fifo_enqueue_reorder_remove_clear_and_persist_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let mut q = QueueSnapshot::load(dir.path());
        assert_eq!(q.queued_count(), 0);

        let id1 = q
            .enqueue(
                Some("crow-first".into()),
                QueueJobSpec::Train {
                    config: TrainerConfig::clock_crow(),
                    seed: None,
                },
                QueueStopConditions {
                    max_minutes: Some(120),
                    ..Default::default()
                },
                true,
            )
            .unwrap();
        let id2 = q
            .enqueue(
                Some("tank-second".into()),
                QueueJobSpec::Train {
                    config: TrainerConfig::clock_tank(),
                    seed: None,
                },
                QueueStopConditions {
                    stagnation_limit: Some(500),
                    target_tier: Some(1),
                    ..Default::default()
                },
                false,
            )
            .unwrap();
        let id3 = q
            .enqueue(
                None,
                QueueJobSpec::Resume {
                    run_name: "crow-first".into(),
                    target_generations: None,
                    add_generations: Some(2000),
                },
                QueueStopConditions::default(),
                false,
            )
            .unwrap();

        assert_eq!(q.next_queued_id(), Some(id1));
        assert_eq!(q.queued_count(), 3);

        // Move #2 ahead of #1 in FIFO order.
        q.move_item(id2, -1).unwrap();
        assert_eq!(q.next_queued_id(), Some(id2));
        // Move #2 back down.
        q.move_item(id2, 1).unwrap();
        assert_eq!(q.next_queued_id(), Some(id1));

        // Mark #1 running and verify it cannot be removed, and #3 resolves prior label.
        q.mark_running(
            id1,
            CreatureTask::ClockCrow,
            "run-crow-1".into(),
            0,
            100,
            Some(0),
        );
        assert!(q.remove(id1).is_err());
        assert_eq!(
            q.resolve_prior_job_run_name("crow-first").as_deref(),
            Some("run-crow-1")
        );

        // Save atomically and reload cleanly.
        q.save(dir.path()).unwrap();
        let mut reloaded = QueueSnapshot::load(dir.path());
        assert_eq!(reloaded, q);

        // Remove #3 and clear remaining queued (#2), leaving running #1 intact.
        reloaded.remove(id3).unwrap();
        assert_eq!(reloaded.queued_count(), 1);
        assert_eq!(reloaded.clear_queued(), 1);
        assert_eq!(reloaded.queued_count(), 0);
        assert_eq!(reloaded.running_id(), Some(id1));
    }

    #[test]
    fn stop_conditions_evaluate_all_four_triggers() {
        let mut q = QueueSnapshot::default();
        let id = q
            .enqueue(
                Some("stops".into()),
                QueueJobSpec::Train {
                    config: TrainerConfig::clock_tank(),
                    seed: None,
                },
                QueueStopConditions {
                    max_minutes: Some(10),
                    stagnation_limit: Some(50),
                    target_tier: Some(2),
                },
                false,
            )
            .unwrap();
        q.mark_running(id, CreatureTask::ClockTank, "run-1".into(), 0, 100, Some(0));

        // Nothing triggered yet.
        assert_eq!(
            evaluate_stop_reason(q.item(id).unwrap(), 10, 100, 5, Some(0)),
            None
        );
        // Target tier hit.
        assert_eq!(
            evaluate_stop_reason(q.item(id).unwrap(), 10, 100, 5, Some(2)).map(|(s, _)| s),
            Some(QueueJobStatus::StoppedEarly)
        );
        // Stagnation hit.
        assert_eq!(
            evaluate_stop_reason(q.item(id).unwrap(), 60, 100, 50, Some(1)).map(|(s, _)| s),
            Some(QueueJobStatus::StoppedEarly)
        );
        // Wall-clock budget hit.
        q.update_progress(id, 20, 100, 600, Some(1));
        assert_eq!(
            evaluate_stop_reason(q.item(id).unwrap(), 20, 100, 5, Some(1)).map(|(s, _)| s),
            Some(QueueJobStatus::StoppedEarly)
        );
        // Hard generation cap always reports Completed.
        assert_eq!(
            evaluate_stop_reason(q.item(id).unwrap(), 100, 100, 0, Some(0)).map(|(s, _)| s),
            Some(QueueJobStatus::Completed)
        );
    }

    #[test]
    fn unified_reorder_supports_preempt_yield_cancel_and_park_resume() {
        let mut q = QueueSnapshot::default();
        let id1 = q
            .enqueue(
                Some("tank-a".into()),
                QueueJobSpec::Train {
                    config: TrainerConfig::clock_tank(),
                    seed: None,
                },
                QueueStopConditions {
                    max_minutes: Some(120),
                    ..Default::default()
                },
                false,
            )
            .unwrap();
        let id2 = q
            .enqueue(
                Some("crow-b".into()),
                QueueJobSpec::Train {
                    config: TrainerConfig::clock_crow(),
                    seed: None,
                },
                QueueStopConditions::default(),
                false,
            )
            .unwrap();
        let id3 = q
            .enqueue(
                Some("duck-c".into()),
                QueueJobSpec::Train {
                    config: TrainerConfig::curriculum_2d(),
                    seed: None,
                },
                QueueStopConditions::default(),
                false,
            )
            .unwrap();

        q.mark_running(
            id1,
            CreatureTask::ClockTank,
            "run-tank-a".into(),
            12,
            2000,
            Some(0),
        );
        q.update_progress(id1, 12, 2000, 640, Some(0));
        assert!(!q.is_yielding());
        assert_eq!(q.front_active_or_queued_id(), Some(id1));

        // Promote #2 ahead of LIVE #1 -> enters yielding state.
        q.move_item(id2, -1).unwrap();
        assert!(q.is_yielding());
        assert_eq!(q.front_active_or_queued_id(), Some(id2));
        assert_eq!(q.next_queued_id(), Some(id2));

        // Cancel yield moves LIVE #1 back to slot 0 cleanly.
        q.cancel_yield().unwrap();
        assert!(!q.is_yielding());
        assert_eq!(q.front_active_or_queued_id(), Some(id1));

        // Push LIVE #1 down two slots behind both #2 and #3, then park it.
        q.move_item(id1, 2).unwrap();
        assert!(q.is_yielding());
        assert_eq!(
            q.active_and_queued_indices()
                .into_iter()
                .map(|idx| q.items[idx].id)
                .collect::<Vec<_>>(),
            vec![id2, id3, id1]
        );
        q.park_running(id1);
        assert!(!q.is_yielding());
        let parked = q.item(id1).unwrap();
        assert_eq!(parked.status, QueueJobStatus::Queued);
        assert_eq!(parked.run_dir_name.as_deref(), Some("run-tank-a"));
        assert_eq!(parked.completed_generations, 12);
        assert_eq!(parked.elapsed_seconds, 640);
        // FIFO now launches #2, then #3, and finally resumes parked #1.
        assert_eq!(q.next_queued_id(), Some(id2));
    }
}
