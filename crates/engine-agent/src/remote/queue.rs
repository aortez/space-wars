//! Persistent training job queue owned by `ManagedServer`.
//!
//! Supports both strict FIFO (`active_slots = 1`) and top-N wall-clock
//! round-robin time-slicing (`active_slots > 1`) with per-job pause/resume.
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
pub const DEFAULT_ACTIVE_SLOTS: u8 = 1;
pub const MAX_ACTIVE_SLOTS: u8 = 16;
pub const DEFAULT_SLICE_SECONDS: u32 = 15 * 60;
pub const MAX_SLICE_SECONDS: u32 = 24 * 60 * 60;
const MAX_QUEUED_ITEMS: usize = 128;
const MAX_HISTORY_ITEMS: usize = 64;
const MAX_LABEL_LEN: usize = 64;
const MAX_RUN_NAME_LEN: usize = 256;
const MAX_WALL_MINUTES: u32 = 30 * 24 * 60;

/// How wall-clock time is divided among runnable jobs inside `0..active_slots`
/// when `active_slots > 1`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueueScheduleMode {
    /// Equal round-robin turns (`slice_seconds` each).
    #[default]
    Equal,
    /// Priority-weighted turns by active-window rank:
    /// 1 runnable = 100%; 2 runnable = 75% / 25%;
    /// 3+ runnable = 50% / 25% / remaining 25% split evenly.
    /// Total cycle stays `k * slice_seconds` (same average slice as `Equal`).
    Priority,
}

impl QueueScheduleMode {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Equal => "Equal",
            Self::Priority => "Priority",
        }
    }

    pub const fn slug(self) -> &'static str {
        match self {
            Self::Equal => "equal",
            Self::Priority => "priority",
        }
    }

    pub const fn toggle(self) -> Self {
        match self {
            Self::Equal => Self::Priority,
            Self::Priority => Self::Equal,
        }
    }
}

fn default_active_slots() -> u8 {
    DEFAULT_ACTIVE_SLOTS
}

fn default_slice_seconds() -> u32 {
    DEFAULT_SLICE_SECONDS
}

fn is_false(value: &bool) -> bool {
    !*value
}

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
    /// When true, this non-terminal job is held in place and skipped by the
    /// scheduler until unpaused (pausing a live job yields at the gen boundary).
    #[serde(default, skip_serializing_if = "is_false")]
    pub paused: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<CreatureTask>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_dir_name: Option<String>,
    /// Canonical filesystem path of the opened run directory so absolute-path
    /// resumes survive restarts and slice rotations without basename ambiguity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_dir_path: Option<String>,
    /// Saved checkpoint `run_id` verified when reopening a parked or resumed run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at_unix: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at_unix: Option<u64>,
    #[serde(default)]
    pub elapsed_seconds: u64,
    /// Active generation time in milliseconds (lossless for sub-second gens).
    #[serde(default)]
    pub elapsed_ms: u64,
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

/// Complete training queue state persisted in `<root>/queue.json` and broadcast
/// over the remote training wire protocol.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueueSnapshot {
    pub version: u32,
    pub next_id: u64,
    #[serde(default)]
    pub pause_after_current: bool,
    /// Number of top non-terminal queue slots participating in round-robin
    /// time-slicing (`1` = strict FIFO, `2..=16` = rotate among top N slots).
    #[serde(default = "default_active_slots")]
    pub active_slots: u8,
    /// How time is divided across runnable jobs in `0..active_slots`.
    #[serde(default)]
    pub schedule_mode: QueueScheduleMode,
    /// Wall-clock slice duration in seconds per turn when more than one
    /// runnable job sits inside `0..active_slots` (or average slice in `Priority` mode).
    #[serde(default = "default_slice_seconds")]
    pub slice_seconds: u32,
    /// Active generation seconds accumulated in the live job's current slice.
    #[serde(default)]
    pub current_slice_elapsed_seconds: u64,
    /// Active generation milliseconds accumulated in the live job's current slice.
    #[serde(default)]
    pub current_slice_elapsed_ms: u64,
    #[serde(default)]
    pub items: Vec<QueueItem>,
}

impl Default for QueueSnapshot {
    fn default() -> Self {
        Self {
            version: QUEUE_VERSION,
            next_id: 1,
            pause_after_current: false,
            active_slots: DEFAULT_ACTIVE_SLOTS,
            schedule_mode: QueueScheduleMode::Equal,
            slice_seconds: DEFAULT_SLICE_SECONDS,
            current_slice_elapsed_seconds: 0,
            current_slice_elapsed_ms: 0,
            items: Vec::new(),
        }
    }
}

impl QueueItem {
    /// Accumulated active runtime in milliseconds, falling back to whole seconds
    /// for snapshots saved before millisecond tracking existed.
    pub fn effective_elapsed_ms(&self) -> u64 {
        if self.elapsed_ms > 0 {
            self.elapsed_ms
        } else {
            self.elapsed_seconds.saturating_mul(1000)
        }
    }
}

impl QueueSnapshot {
    pub fn file_path(root: &Path) -> PathBuf {
        root.join(QUEUE_FILENAME)
    }

    pub fn file_exists(root: &Path) -> bool {
        Self::file_path(root).is_file()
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
                q.active_slots = q.active_slots.clamp(1, MAX_ACTIVE_SLOTS);
                q.slice_seconds = q.slice_seconds.clamp(1, MAX_SLICE_SECONDS);
                if q.current_slice_elapsed_ms == 0 && q.current_slice_elapsed_seconds > 0 {
                    q.current_slice_elapsed_ms =
                        q.current_slice_elapsed_seconds.saturating_mul(1000);
                }
                for item in &mut q.items {
                    if item.elapsed_ms == 0 && item.elapsed_seconds > 0 {
                        item.elapsed_ms = item.elapsed_seconds.saturating_mul(1000);
                    }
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

    pub fn effective_active_slots(&self) -> usize {
        (self.active_slots as usize).clamp(1, MAX_ACTIVE_SLOTS as usize)
    }

    pub fn effective_slice_seconds(&self) -> u64 {
        u64::from(self.slice_seconds.clamp(1, MAX_SLICE_SECONDS))
    }

    pub fn set_schedule(
        &mut self,
        active_slots: Option<u8>,
        slice_seconds: Option<u32>,
        schedule_mode: Option<QueueScheduleMode>,
    ) -> Result<(), String> {
        if let Some(slots) = active_slots
            && !(1..=MAX_ACTIVE_SLOTS).contains(&slots)
        {
            return Err(format!(
                "Queue active_slots must be 1–{MAX_ACTIVE_SLOTS}, got {slots}"
            ));
        }
        if let Some(secs) = slice_seconds
            && !(1..=MAX_SLICE_SECONDS).contains(&secs)
        {
            return Err(format!(
                "Queue slice_seconds must be 1–{MAX_SLICE_SECONDS}, got {secs}"
            ));
        }
        if let Some(slots) = active_slots {
            self.active_slots = slots;
        }
        if let Some(secs) = slice_seconds {
            self.slice_seconds = secs;
        }
        if let Some(mode) = schedule_mode {
            self.schedule_mode = mode;
        }
        Ok(())
    }

    pub fn set_job_paused(&mut self, id: u64, paused: bool) -> Result<(), String> {
        let Some(item) = self.item_mut(id) else {
            return Err(format!("Queue job #{id} not found"));
        };
        if item.status.is_terminal() {
            return Err(format!(
                "Queue job #{id} is {} and cannot be {}",
                item.status.label(),
                if paused { "paused" } else { "resumed" }
            ));
        }
        item.paused = paused;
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
    /// exact unified order.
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

    /// Indices of non-terminal jobs currently inside the top-N active window.
    pub fn active_window_indices(&self) -> Vec<usize> {
        let all = self.active_and_queued_indices();
        let limit = self.effective_active_slots().min(all.len());
        all[..limit].to_vec()
    }

    /// 0-based position of `id` inside the unified active+pending list.
    pub fn slot_position(&self, id: u64) -> Option<usize> {
        self.active_and_queued_indices()
            .iter()
            .position(|&idx| self.items[idx].id == id)
    }

    /// True if `id` is non-terminal and currently sits inside `0..active_slots`.
    pub fn in_active_window(&self, id: u64) -> bool {
        self.slot_position(id)
            .is_some_and(|pos| pos < self.effective_active_slots())
    }

    /// If `item` has not started yet and depends on an unfinished earlier job's
    /// label (via `--start-from-run` / `--start-from-champion` or `Resume`),
    /// returns that blocking job's label so time-slicing skips it until ready.
    pub fn blocking_dependency(&self, item: &QueueItem) -> Option<String> {
        if item.run_dir_name.is_some() {
            return None;
        }
        let target = match &item.spec {
            QueueJobSpec::Train {
                seed: Some(RunSeedSource::Run { run_name, .. }),
                ..
            } => run_name.as_str(),
            QueueJobSpec::Resume { run_name, .. } => run_name.as_str(),
            _ => return None,
        };
        self.items
            .iter()
            .find(|other| {
                other.id != item.id && !other.status.is_terminal() && other.label == target
            })
            .map(|other| other.label.clone())
    }

    /// True when `item` is `Queued`, not paused, and not blocked on an unfinished
    /// earlier job's label dependency.
    pub fn is_item_runnable(&self, item: &QueueItem) -> bool {
        item.status == QueueJobStatus::Queued
            && !item.paused
            && self.blocking_dependency(item).is_none()
    }

    /// Ordered IDs of runnable jobs inside `0..active_slots` (either live and
    /// unpaused, or queued, unpaused, and unblocked).
    pub fn runnable_in_window_ids(&self) -> Vec<u64> {
        self.active_window_indices()
            .into_iter()
            .filter_map(|idx| {
                let item = &self.items[idx];
                ((item.status == QueueJobStatus::Running && !item.paused)
                    || self.is_item_runnable(item))
                .then_some(item.id)
            })
            .collect()
    }

    /// Number of non-terminal jobs inside `0..active_slots` that can currently
    /// run (either live and unpaused, or queued, unpaused, and unblocked).
    pub fn runnable_in_window_count(&self) -> usize {
        self.runnable_in_window_ids().len()
    }

    /// Exact rational `(numerator, denominator)` wall-clock share for a runnable
    /// job inside `0..active_slots`. Returns `None` for paused, blocked, terminal,
    /// or backlog jobs.
    pub fn share_fraction_for(&self, id: u64) -> Option<(u64, u64)> {
        let runnable = self.runnable_in_window_ids();
        let rank = runnable.iter().position(|&rid| rid == id)?;
        let count = runnable.len() as u64;
        if count <= 1 {
            return Some((1, 1));
        }
        match self.schedule_mode {
            QueueScheduleMode::Equal => Some((1, count)),
            QueueScheduleMode::Priority => match count {
                2 => Some((if rank == 0 { 3 } else { 1 }, 4)),
                _ => match rank {
                    0 => Some((1, 2)),
                    1 => Some((1, 4)),
                    _ => Some((1, 4 * (count - 2))),
                },
            },
        }
    }

    /// Percentage share (`0.0..=100.0`) of active wall-clock time for `id`.
    pub fn share_percent_for(&self, id: u64) -> Option<f64> {
        let (num, den) = self.share_fraction_for(id)?;
        Some((num as f64) * 100.0 / (den as f64))
    }

    /// Wall-clock slice budget in milliseconds for a single turn of `id`.
    /// In `Priority` mode, total rotation cycle remains `k * slice_seconds`
    /// so average turn length matches `Equal` mode.
    pub fn slice_budget_ms_for(&self, id: u64) -> u64 {
        let base_ms = self.effective_slice_seconds().saturating_mul(1000);
        let k = self.runnable_in_window_ids().len() as u64;
        if k <= 1 {
            return base_ms;
        }
        match self.schedule_mode {
            QueueScheduleMode::Equal => base_ms,
            QueueScheduleMode::Priority => {
                let Some((num, den)) = self.share_fraction_for(id) else {
                    return base_ms;
                };
                let cycle_ms = u128::from(base_ms).saturating_mul(u128::from(k));
                let budget = (cycle_ms.saturating_mul(u128::from(num)) + u128::from(den) / 2)
                    / u128::from(den);
                budget.clamp(1, u128::from(u64::MAX)) as u64
            }
        }
    }

    /// Wall-clock slice budget in whole seconds (rounded, >= 1) for UI/CLI display.
    pub fn slice_budget_seconds_for(&self, id: u64) -> u64 {
        ((self.slice_budget_ms_for(id) + 500) / 1000).max(1)
    }

    pub fn effective_current_slice_elapsed_ms(&self) -> u64 {
        if self.current_slice_elapsed_ms > 0 {
            self.current_slice_elapsed_ms
        } else {
            self.current_slice_elapsed_seconds.saturating_mul(1000)
        }
    }

    pub fn effective_slice_budget_ms_for_running(&self) -> u64 {
        self.running_id().map_or_else(
            || self.effective_slice_seconds().saturating_mul(1000),
            |rid| self.slice_budget_ms_for(rid),
        )
    }

    /// True when at least one `Queued` job inside `0..active_slots` is unpaused
    /// and unblocked.
    pub fn has_runnable_queued_in_window(&self) -> bool {
        self.active_window_indices()
            .into_iter()
            .any(|idx| self.is_item_runnable(&self.items[idx]))
    }

    /// Scans the active window (`0..active_slots`) circularly starting at
    /// `start_slot` and returns the first runnable `Queued` job ID.
    pub fn next_runnable_in_window(&self, start_slot: usize) -> Option<u64> {
        let window = self.active_window_indices();
        let len = window.len();
        if len == 0 {
            return None;
        }
        let start = start_slot % len;
        for offset in 0..len {
            let idx = window[(start + offset) % len];
            let item = &self.items[idx];
            if self.is_item_runnable(item) {
                return Some(item.id);
            }
        }
        None
    }

    /// ID of the job currently at the front (slot 0) of the active+pending list.
    pub fn front_active_or_queued_id(&self) -> Option<u64> {
        self.items
            .iter()
            .find(|i| matches!(i.status, QueueJobStatus::Running | QueueJobStatus::Queued))
            .map(|i| i.id)
    }

    /// True when the `Running` job must yield at the generation boundary — either
    /// because it was individually paused or because it sits outside `0..active_slots`.
    pub fn is_yielding(&self) -> bool {
        let Some(rid) = self.running_id() else {
            return false;
        };
        let Some(item) = self.item(rid) else {
            return false;
        };
        if item.paused {
            return true;
        }
        self.slot_position(rid)
            .is_some_and(|pos| pos >= self.effective_active_slots())
    }

    /// True when wall-clock time-slicing (`active_slots > 1`) is due to rotate
    /// at the generation boundary because the live job met its slice budget and
    /// another runnable job is waiting inside `0..active_slots`.
    pub fn is_slice_due(&self) -> bool {
        self.effective_active_slots() > 1
            && self.running_id().is_some()
            && !self.is_yielding()
            && self.effective_current_slice_elapsed_ms()
                >= self.effective_slice_budget_ms_for_running()
            && self.has_runnable_queued_in_window()
    }

    /// Starting slot for `next_runnable_in_window` after parking `id` (moving
    /// to the slot right after `id` inside the window, or slot 0 if `id` sat
    /// outside the active window).
    pub fn rotation_start_slot_after_park(&self, id: u64) -> usize {
        match self.slot_position(id) {
            Some(pos) if pos < self.effective_active_slots() => pos + 1,
            _ => 0,
        }
    }

    /// Starting slot for `next_runnable_in_window` after `id` finishes and leaves
    /// the non-terminal list (the item after `id` shifts into `pos`).
    pub fn rotation_start_slot_after_finish(&self, id: u64) -> usize {
        match self.slot_position(id) {
            Some(pos) if pos < self.effective_active_slots() => pos,
            _ => 0,
        }
    }

    /// Predicts which queued job inside `0..active_slots` will take the next
    /// turn (either on yield, slice expiry, or starting from idle).
    pub fn next_rotation_target_id(&self) -> Option<u64> {
        if let Some(rid) = self.running_id() {
            let start = self.rotation_start_slot_after_park(rid);
            self.next_runnable_in_window(start)
        } else {
            self.next_runnable_in_window(0)
        }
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
                paused: false,
                task: Some(task),
                run_dir_name: Some(run_dir_name),
                run_dir_path: None,
                run_id: None,
                started_at_unix: Some(now_unix()),
                finished_at_unix: None,
                elapsed_seconds: 0,
                elapsed_ms: 0,
                completed_generations: completed,
                target_generations: target,
                curriculum_tier: tier,
                reason: None,
                report_path: None,
            },
        );
        self.current_slice_elapsed_seconds = 0;
        self.current_slice_elapsed_ms = 0;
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
            paused: false,
            task,
            run_dir_name: None,
            run_dir_path: None,
            run_id: None,
            started_at_unix: None,
            finished_at_unix: None,
            elapsed_seconds: 0,
            elapsed_ms: 0,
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

    /// Cancels a pending yield on the `Running` job by unpausing it and moving
    /// it back inside `0..active_slots` if it had been pushed into the backlog.
    pub fn cancel_yield(&mut self) -> Result<(), String> {
        let Some(rid) = self.running_id() else {
            return Ok(());
        };
        if let Some(item) = self.item_mut(rid) {
            item.paused = false;
        }
        let slots = self.effective_active_slots();
        let Some(pos) = self.slot_position(rid) else {
            return Ok(());
        };
        if pos < slots {
            return Ok(());
        }
        let target = if slots <= 1 { 0 } else { slots - 1 };
        self.move_item(rid, -((pos - target) as i32))
    }

    /// Parks a yielding or slice-rotating `Running` job back to `Queued` in its
    /// exact current slot, preserving its saved run directory, `paused` flag,
    /// generation count, and accumulated active runtime so it resumes cleanly later.
    pub fn park_running(&mut self, id: u64) {
        if let Some(item) = self.item_mut(id)
            && item.status == QueueJobStatus::Running
        {
            item.status = QueueJobStatus::Queued;
            item.reason = None;
            self.current_slice_elapsed_seconds = 0;
            self.current_slice_elapsed_ms = 0;
        }
    }

    pub fn clear_queued(&mut self) -> usize {
        let before = self.items.len();
        self.items.retain(|i| i.status != QueueJobStatus::Queued);
        before - self.items.len()
    }

    /// Removes all finished, stopped, skipped, cancelled, and failed jobs from
    /// queue history while leaving running and pending queued jobs untouched.
    pub fn prune_terminal(&mut self) -> usize {
        let before = self.items.len();
        self.items.retain(|i| !i.status.is_terminal());
        before - self.items.len()
    }

    pub fn terminal_count(&self) -> usize {
        self.items.iter().filter(|i| i.status.is_terminal()).count()
    }

    pub fn set_run_identity(
        &mut self,
        id: u64,
        run_dir_path: Option<String>,
        run_id: Option<String>,
    ) {
        if let Some(item) = self.item_mut(id) {
            item.run_dir_path = run_dir_path;
            item.run_id = run_id;
        }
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
            item.paused = false;
            item.task = Some(task);
            item.run_dir_name = Some(run_dir_name);
            if item.started_at_unix.is_none() {
                item.started_at_unix = Some(now_unix());
            }
            item.completed_generations = completed;
            item.target_generations = target;
            item.curriculum_tier = tier;
            item.reason = None;
            self.current_slice_elapsed_seconds = 0;
            self.current_slice_elapsed_ms = 0;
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
        self.update_progress_ms(
            id,
            completed,
            target,
            add_elapsed_secs.saturating_mul(1000),
            tier,
        );
    }

    pub fn update_progress_ms(
        &mut self,
        id: u64,
        completed: u32,
        target: u32,
        add_elapsed_ms: u64,
        tier: Option<u8>,
    ) {
        if let Some(item) = self.item_mut(id) {
            item.completed_generations = completed;
            item.target_generations = target;
            let next_ms = item.effective_elapsed_ms().saturating_add(add_elapsed_ms);
            item.elapsed_ms = next_ms;
            item.elapsed_seconds = next_ms / 1000;
            item.curriculum_tier = tier;
        }
        if self.running_id() == Some(id) {
            let next_slice_ms = self
                .effective_current_slice_elapsed_ms()
                .saturating_add(add_elapsed_ms);
            self.current_slice_elapsed_ms = next_slice_ms;
            self.current_slice_elapsed_seconds = next_slice_ms / 1000;
        }
    }

    pub fn set_current_slice_elapsed(&mut self, elapsed_secs: u64) {
        self.set_current_slice_elapsed_ms(elapsed_secs.saturating_mul(1000));
    }

    pub fn set_current_slice_elapsed_ms(&mut self, elapsed_ms: u64) {
        self.current_slice_elapsed_ms = elapsed_ms;
        self.current_slice_elapsed_seconds = elapsed_ms / 1000;
    }

    pub fn mark_finished(
        &mut self,
        id: u64,
        status: QueueJobStatus,
        reason: Option<String>,
        report_path: Option<String>,
    ) {
        let was_running = self.running_id() == Some(id);
        if let Some(item) = self.item_mut(id) {
            item.status = status;
            item.paused = false;
            item.finished_at_unix = Some(now_unix());
            item.reason = reason;
            if report_path.is_some() {
                item.report_path = report_path;
            }
        }
        if was_running {
            self.current_slice_elapsed_seconds = 0;
            self.current_slice_elapsed_ms = 0;
        }
        self.trim_history();
    }

    /// Resolves a seed or resume run name that may reference an earlier queued
    /// job's `label` (preferring its persisted `run_dir_path` over basename).
    pub fn resolve_prior_job_run_name(&self, name: &str) -> Option<String> {
        self.items
            .iter()
            .rev()
            .find(|item| {
                item.label == name && (item.run_dir_path.is_some() || item.run_dir_name.is_some())
            })
            .and_then(|item| {
                item.run_dir_path
                    .clone()
                    .or_else(|| item.run_dir_name.clone())
            })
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
        && item.effective_elapsed_ms() >= u64::from(max_minutes).saturating_mul(60_000)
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

/// Formats a slice duration compactly (`45s`, `15m`, `1h`, `1h30m`).
pub fn format_slice_duration(seconds: u64) -> String {
    if seconds < 60 {
        format!("{seconds}s")
    } else if seconds % 3600 == 0 {
        format!("{}h", seconds / 3600)
    } else if seconds % 60 == 0 {
        let mins = seconds / 60;
        if mins >= 60 {
            format!("{}h{}m", mins / 60, mins % 60)
        } else {
            format!("{mins}m")
        }
    } else {
        format!("{}m{}s", seconds / 60, seconds % 60)
    }
}

/// Formats a priority/equal time share compactly (`100%`, `75%`, `50%`, `12.5%`, `8.3%`).
pub fn format_share_percent(percent: f64) -> String {
    let rounded = (percent * 10.0).round() / 10.0;
    if (rounded - rounded.round()).abs() < 1e-6 {
        format!("{}%", rounded.round() as u64)
    } else {
        format!("{rounded:.1}%")
    }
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
                CreatureTask::Spaceling => "spaceling",
                CreatureTask::SpacewarsShip => "ship",
                CreatureTask::NesFalling => "falling",
                CreatureTask::NesSmb => "smb",
                CreatureTask::NesSmbGym => "smb-gym",
                CreatureTask::NesContra => "contra",
                CreatureTask::NesSmb2 => "smb2",
                CreatureTask::NesBubbleBobble => "bb",
                CreatureTask::NesSmb3 => "smb3",
                CreatureTask::NesLifeForce => "lifeforce",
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
            let combined = format!("resume-{base}-{suffix}");
            truncate_utf8_bytes(&combined, MAX_LABEL_LEN)
        }
    };
    Ok(auto)
}

fn truncate_utf8_bytes(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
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

    #[test]
    fn time_slice_active_window_pause_resume_and_dependency_blocking() {
        let mut q = QueueSnapshot::default();
        q.set_schedule(Some(3), Some(900), None).unwrap();
        assert_eq!(q.effective_active_slots(), 3);
        assert_eq!(q.effective_slice_seconds(), 900);
        assert!(q.set_schedule(Some(0), None, None).is_err());
        assert!(
            q.set_schedule(Some(MAX_ACTIVE_SLOTS + 1), None, None)
                .is_err()
        );
        assert!(q.set_schedule(None, Some(0), None).is_err());

        let id_a = q
            .enqueue(
                Some("tank-a".into()),
                QueueJobSpec::Train {
                    config: TrainerConfig::clock_tank(),
                    seed: None,
                },
                QueueStopConditions::default(),
                false,
            )
            .unwrap();
        let id_b = q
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
        let id_c = q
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
        let id_d = q
            .enqueue(
                Some("space-d".into()),
                QueueJobSpec::Train {
                    config: TrainerConfig::spaceling(),
                    seed: None,
                },
                QueueStopConditions::default(),
                false,
            )
            .unwrap();

        assert!(q.in_active_window(id_a));
        assert!(q.in_active_window(id_b));
        assert!(q.in_active_window(id_c));
        assert!(!q.in_active_window(id_d));

        // Start A in slot 0 and spend a full 15m slice.
        q.mark_running(
            id_a,
            CreatureTask::ClockTank,
            "run-a".into(),
            10,
            200,
            Some(0),
        );
        q.update_progress(id_a, 15, 200, 900, Some(0));
        assert!(!q.is_yielding());
        assert!(q.is_slice_due());
        assert_eq!(q.next_rotation_target_id(), Some(id_b));

        // Pause both B and C inside the active window: D stays in backlog and
        // A runs solo without rotating.
        q.set_job_paused(id_b, true).unwrap();
        q.set_job_paused(id_c, true).unwrap();
        assert_eq!(q.runnable_in_window_count(), 1);
        assert!(!q.has_runnable_queued_in_window());
        assert!(!q.is_slice_due());
        assert_eq!(q.next_rotation_target_id(), None);
        assert!(!q.in_active_window(id_d));

        // Unpause B and C: because A already spent >= 900s, slice rotation is
        // immediately due toward B.
        q.set_job_paused(id_b, false).unwrap();
        q.set_job_paused(id_c, false).unwrap();
        assert!(q.is_slice_due());
        assert_eq!(q.next_rotation_target_id(), Some(id_b));

        // Park A and start B in slot 1: running in slot 1 is inside Top 3, so NOT yielding.
        let next_slot = q.rotation_start_slot_after_park(id_a);
        assert_eq!(next_slot, 1);
        q.park_running(id_a);
        assert_eq!(q.next_runnable_in_window(next_slot), Some(id_b));
        q.mark_running(
            id_b,
            CreatureTask::ClockCrow,
            "run-b".into(),
            0,
            200,
            Some(0),
        );
        assert!(!q.is_yielding());
        assert_eq!(q.next_rotation_target_id(), Some(id_c));

        // Pausing live B enters yielding toward C; cancel_yield unpauses B.
        q.set_job_paused(id_b, true).unwrap();
        assert!(q.is_yielding());
        assert_eq!(q.next_rotation_target_id(), Some(id_c));
        q.cancel_yield().unwrap();
        assert!(!q.is_yielding());
        assert!(!q.item(id_b).unwrap().paused);

        // Moving live B out into backlog slot 3 enters yielding; cancel_yield
        // brings it back inside Top 3 (slot 2).
        q.move_item(id_b, 2).unwrap();
        assert!(q.is_yielding());
        assert!(!q.in_active_window(id_b));
        q.cancel_yield().unwrap();
        assert!(!q.is_yielding());
        assert!(q.in_active_window(id_b));

        // Completing B slides backlog D up into the active window.
        let finish_slot = q.rotation_start_slot_after_finish(id_b);
        q.mark_finished(id_b, QueueJobStatus::Completed, None, None);
        assert!(q.in_active_window(id_d));
        assert!(q.next_runnable_in_window(finish_slot).is_some());

        // Seeded job depending on an unfinished job's label is blocked until
        // that dependency finishes.
        let id_dep = q
            .enqueue(
                Some("tank-ft".into()),
                QueueJobSpec::Train {
                    config: TrainerConfig::clock_tank(),
                    seed: Some(RunSeedSource::Run {
                        run_name: "tank-a".into(),
                        mode: crate::trainer::RunSeedMode::Population,
                    }),
                },
                QueueStopConditions::default(),
                false,
            )
            .unwrap();
        assert_eq!(
            q.blocking_dependency(q.item(id_dep).unwrap()).as_deref(),
            Some("tank-a")
        );
        assert!(!q.is_item_runnable(q.item(id_dep).unwrap()));
        q.mark_finished(id_a, QueueJobStatus::Completed, None, None);
        assert_eq!(q.blocking_dependency(q.item(id_dep).unwrap()), None);
        assert!(q.is_item_runnable(q.item(id_dep).unwrap()));

        // Legacy v1 queue.json without schedule/paused fields loads with safe defaults.
        let legacy = r#"{"version":1,"next_id":2,"pause_after_current":false,"items":[]}"#;
        let decoded: QueueSnapshot = serde_json::from_str(legacy).unwrap();
        assert_eq!(decoded.active_slots, DEFAULT_ACTIVE_SLOTS);
        assert_eq!(decoded.schedule_mode, QueueScheduleMode::Equal);
        assert_eq!(decoded.slice_seconds, DEFAULT_SLICE_SECONDS);
        assert_eq!(decoded.current_slice_elapsed_seconds, 0);
    }

    #[test]
    fn priority_schedule_mode_shares_slices_and_utf8_resume_labels() {
        let mut q = QueueSnapshot::default();
        q.set_schedule(Some(6), Some(900), Some(QueueScheduleMode::Priority))
            .unwrap();
        assert_eq!(q.schedule_mode, QueueScheduleMode::Priority);

        let mk = |q: &mut QueueSnapshot, name: &str| {
            q.enqueue(
                Some(name.into()),
                QueueJobSpec::Train {
                    config: TrainerConfig::clock_crow(),
                    seed: None,
                },
                QueueStopConditions::default(),
                false,
            )
            .unwrap()
        };

        // 1 runnable -> 100%
        let id1 = mk(&mut q, "job-1");
        assert_eq!(q.share_fraction_for(id1), Some((1, 1)));
        assert_eq!(q.slice_budget_seconds_for(id1), 900);

        // 2 runnable -> 75% / 25% over 2 * 900s = 1800s -> 1350s / 450s
        let id2 = mk(&mut q, "job-2");
        assert_eq!(q.share_fraction_for(id1), Some((3, 4)));
        assert_eq!(q.share_fraction_for(id2), Some((1, 4)));
        assert_eq!(q.slice_budget_seconds_for(id1), 1350);
        assert_eq!(q.slice_budget_seconds_for(id2), 450);

        // 3 runnable -> 50% / 25% / 25% over 2700s -> 1350s / 675s / 675s
        let id3 = mk(&mut q, "job-3");
        assert_eq!(q.share_fraction_for(id1), Some((1, 2)));
        assert_eq!(q.share_fraction_for(id2), Some((1, 4)));
        assert_eq!(q.share_fraction_for(id3), Some((1, 4)));
        assert_eq!(q.slice_budget_seconds_for(id1), 1350);
        assert_eq!(q.slice_budget_seconds_for(id2), 675);
        assert_eq!(q.slice_budget_seconds_for(id3), 675);

        // 4 runnable -> 50% / 25% / 12.5% / 12.5% over 3600s -> 1800s / 900s / 450s / 450s
        let id4 = mk(&mut q, "job-4");
        assert_eq!(q.share_fraction_for(id1), Some((1, 2)));
        assert_eq!(q.share_fraction_for(id2), Some((1, 4)));
        assert_eq!(q.share_fraction_for(id3), Some((1, 8)));
        assert_eq!(q.share_fraction_for(id4), Some((1, 8)));
        assert_eq!(q.slice_budget_seconds_for(id1), 1800);
        assert_eq!(q.slice_budget_seconds_for(id2), 900);
        assert_eq!(q.slice_budget_seconds_for(id3), 450);
        assert_eq!(q.slice_budget_seconds_for(id4), 450);

        // Pausing #2 drops runnable count to 3 -> #1 50%, #3 25%, #4 25%
        q.set_job_paused(id2, true).unwrap();
        assert_eq!(q.share_fraction_for(id2), None);
        assert_eq!(q.share_fraction_for(id1), Some((1, 2)));
        assert_eq!(q.share_fraction_for(id3), Some((1, 4)));
        assert_eq!(q.share_fraction_for(id4), Some((1, 4)));

        // Sub-second millisecond accumulation triggers wall-clock budget and slice due cleanly.
        q.set_schedule(Some(4), Some(1), Some(QueueScheduleMode::Priority))
            .unwrap();
        q.mark_running(
            id1,
            CreatureTask::ClockCrow,
            "run-1".into(),
            0,
            100,
            Some(0),
        );
        // 3 runnable at 1s base => 3000ms cycle => #1 gets 1500ms.
        for _ in 0..4 {
            q.update_progress_ms(id1, 1, 100, 350, Some(0));
        }
        assert_eq!(q.effective_current_slice_elapsed_ms(), 1400);
        assert!(!q.is_slice_due());
        q.update_progress_ms(id1, 5, 100, 150, Some(0));
        assert!(q.is_slice_due());

        // Unicode multi-byte resume basename must truncate at a UTF-8 boundary, not panic.
        let unicode_base = "é".repeat(30);
        let id_u = q
            .enqueue(
                None,
                QueueJobSpec::Resume {
                    run_name: unicode_base,
                    target_generations: Some(50),
                    add_generations: None,
                },
                QueueStopConditions::default(),
                false,
            )
            .unwrap();
        assert!(q.item(id_u).unwrap().label.len() <= MAX_LABEL_LEN);

        // Pruning terminal history removes finished/failed/skipped items while keeping active/queued.
        q.mark_finished(
            id1,
            QueueJobStatus::Failed,
            Some("stale build".into()),
            None,
        );
        q.mark_running(
            id3,
            CreatureTask::ClockCrow,
            "run-3".into(),
            0,
            100,
            Some(0),
        );
        assert_eq!(q.terminal_count(), 1);
        assert_eq!(q.prune_terminal(), 1);
        assert_eq!(q.terminal_count(), 0);
        assert!(q.item(id1).is_none());
        assert!(q.item(id3).is_some());
        assert!(q.item(id2).is_some());
        assert!(q.item(id4).is_some());
    }
}
