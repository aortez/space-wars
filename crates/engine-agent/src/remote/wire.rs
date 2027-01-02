//! Length-prefixed JSON wire protocol for attaching remote Training heads to a
//! headless `engine-agent` Clock duck trainer.

use super::queue::{QueueJobSpec, QueueScheduleMode, QueueSnapshot, QueueStopConditions};
use crate::{
    creature_task::CreatureCase,
    duck_analysis::{AnalysisConfig, AnalysisReport},
    trainer::{
        Champion, EditOutcome, Generation, GenerationSummary, Phase, Replay, RunSeedMode,
        SmbSimBackend, TrainerConfig, TrainerContract,
    },
    training_workers::{SystemMetrics, WorkerConfig, WorkerSnapshot},
};
use engine_common::{CoursePattern, CreatureTask};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::io::{self, ErrorKind, Read, Write};

pub const PROTOCOL_VERSION: u16 = 3;
pub const DEFAULT_PORT: u16 = 7878;
pub const MDNS_SERVICE: &str = "_spacewars-trainer._tcp";
/// 32 MiB accommodates a large history snapshot while still bounding
/// allocations against malformed length prefixes.
pub const MAX_FRAME_BYTES: usize = 32 * 1024 * 1024;
/// Maximum `GenerationSummary` entries packed into a single wire `Snapshot` or
/// `RunHistory` frame (~9 MiB JSON worst-case), keeping 25k–100k-generation
/// runs well below [`MAX_FRAME_BYTES`] and Greenhouse's governor probe cap.
/// Disk `generations.jsonl` remains 100% lossless.
pub const MAX_WIRE_HISTORY: usize = 4_000;

/// Compacts a generation history slice to at most `max_entries` entries for
/// wire transport while preserving:
/// 1. The first generation and the most recent verbatim tail (up to 500 gens,
///    keeping `100g` scope and recent telemetry exact),
/// 2. Every champion promotion, curriculum graduation, and tier/mix transition,
/// 3. Evenly spaced samples across the remaining older history.
///
/// Histories with `len() <= max_entries` are returned unchanged.
pub fn compact_wire_history(
    history: &[GenerationSummary],
    max_entries: usize,
) -> Vec<GenerationSummary> {
    let n = history.len();
    if n <= max_entries || max_entries < 4 {
        return history.to_vec();
    }
    let mut keep = vec![false; n];
    let tail_len = (max_entries / 4).min(500).min(n - 1);
    let tail_start = n - tail_len;
    keep[0] = true;
    for slot in &mut keep[tail_start..n] {
        *slot = true;
    }
    let mut kept = 1 + tail_len;

    // Preserve milestones in the older prefix (promotions, graduations, mix/tier shifts).
    let mut milestones = Vec::new();
    for i in 1..tail_start {
        let g = &history[i];
        let prev = &history[i - 1];
        let is_promotion = g.robust.as_ref().is_some_and(|r| r.promoted);
        let is_graduation = g.curriculum_graduation.is_some();
        let is_mix_or_tier_change =
            g.curriculum_tier != prev.curriculum_tier || g.config.case_mix != prev.config.case_mix;
        if is_promotion || is_graduation || is_mix_or_tier_change {
            milestones.push(i);
        }
    }
    let milestone_budget = max_entries.saturating_sub(kept);
    if milestones.len() <= milestone_budget {
        for idx in milestones {
            keep[idx] = true;
            kept += 1;
        }
    } else if milestone_budget > 0 {
        for k in 0..milestone_budget {
            let m_idx = (k * milestones.len()) / milestone_budget;
            let idx = milestones[m_idx];
            if !keep[idx] {
                keep[idx] = true;
                kept += 1;
            }
        }
    }

    // Fill remaining budget with evenly spaced samples across `1..tail_start`.
    let remaining = max_entries.saturating_sub(kept);
    let older_span = tail_start.saturating_sub(1);
    if remaining > 0 && older_span > 0 {
        for k in 0..remaining {
            let idx = 1 + (k * older_span) / remaining;
            if idx < tail_start && !keep[idx] {
                keep[idx] = true;
                kept += 1;
            }
        }
        // If milestone collisions left a few slots unused, fill sequentially from evenly spaced offsets.
        if kept < max_entries {
            let stride = (older_span / (max_entries - kept).max(1)).max(1);
            let mut idx = 1;
            while kept < max_entries && idx < tail_start {
                if !keep[idx] {
                    keep[idx] = true;
                    kept += 1;
                }
                idx += stride;
            }
        }
    }

    history
        .iter()
        .enumerate()
        .filter_map(|(i, g)| keep[i].then(|| g.clone()))
        .collect()
}

/// Compact dashboard summary of one discoverable run on a remote or local host.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunCardSummary {
    pub name: String,
    pub run_id: String,
    #[serde(default)]
    pub task: CreatureTask,
    pub completed: u32,
    pub generations: u32,
    pub is_live: bool,
    pub is_managed: bool,
    pub selected: bool,
    pub state: RemoteRunState,
    pub seed: u64,
    pub population: usize,
    pub cases_per_generation: usize,
    pub islands: usize,
    pub adaptive_mutation: bool,
    pub auto_curriculum: bool,
    #[serde(default)]
    pub curriculum_tier: Option<u8>,
    pub mix_label: String,
    #[serde(default)]
    pub phase: Option<Phase>,
    #[serde(default)]
    pub champion_generation: Option<u32>,
    pub champion_worse_exits: u32,
    pub champion_better_exits: u32,
    pub episodes_per_second: f64,
    #[serde(default)]
    pub left_exit_rate: Option<f32>,
    #[serde(default)]
    pub right_exit_rate: Option<f32>,
    #[serde(default)]
    pub fall_rate: Option<f32>,
    #[serde(default)]
    pub run_rate: Option<f32>,
    /// Compact 0..=100 continuous progress sparkline (<= 36 points).
    #[serde(default)]
    pub progress_sparkline: Vec<u8>,
}

/// Backward-friendly alias while callers adopt the richer card summary.
pub type WatchableRun = RunCardSummary;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteRunState {
    Idle,
    Running,
    Pausing,
    Paused,
    Stopping,
    Stopped,
    Completed,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServerCapabilities {
    /// True for a managed `engine-agent serve` daemon that can create new runs.
    /// False for an ad-hoc `train --serve` / `resume --serve` session.
    pub can_start_run: bool,
    /// True when attached heads (not in read-only mode) may pause/resume/stop.
    pub can_control_lifecycle: bool,
    /// True when attached heads (not in read-only mode) may edit settings or workers.
    pub can_edit: bool,
    /// True for a managed daemon that supports the persistent FIFO job queue.
    #[serde(default)]
    pub can_queue: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EditPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generations: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub population: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub perturbations: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sigma: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adaptive_mutation: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tournament: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub case_mix: Option<Vec<CoursePattern>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cases_per_generation: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_curriculum: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub islands: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workers: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_cpu_percent: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub smb_sim: Option<SmbSimBackend>,
}

impl EditPatch {
    pub fn apply(&self, config: &mut TrainerConfig) {
        if let Some(v) = self.generations {
            config.generations = v;
        }
        if let Some(v) = self.population {
            config.population = v;
        }
        if let Some(v) = self.perturbations {
            config.perturbations = v;
        }
        if let Some(v) = self.resets {
            config.resets = v;
        }
        if let Some(v) = self.sigma {
            config.sigma = v;
        }
        if let Some(v) = self.adaptive_mutation {
            config.adaptive_mutation = v;
        }
        if let Some(v) = self.tournament {
            config.tournament = v;
        }
        if let Some(v) = &self.case_mix {
            config.case_mix = v.clone();
        }
        if let Some(v) = self.cases_per_generation {
            config.cases_per_generation = v;
        }
        if let Some(v) = self.auto_curriculum {
            config.auto_curriculum = v;
        }
        if let Some(v) = self.islands {
            config.islands = v;
        }
        if let Some(v) = self.workers {
            config.workers = v;
        }
        if let Some(v) = self.target_cpu_percent {
            config.target_cpu_percent = v;
        }
        if let Some(v) = self.smb_sim {
            config.smb_sim = v;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", content = "generation", rename_all = "snake_case")]
pub enum RemoteEditOutcome {
    Scheduled(u32),
    NoFutureGeneration,
}

impl From<EditOutcome> for RemoteEditOutcome {
    fn from(value: EditOutcome) -> Self {
        match value {
            EditOutcome::Scheduled(generation) => Self::Scheduled(generation),
            EditOutcome::NoFutureGeneration => Self::NoFutureGeneration,
        }
    }
}

impl From<RemoteEditOutcome> for EditOutcome {
    fn from(value: RemoteEditOutcome) -> Self {
        match value {
            RemoteEditOutcome::Scheduled(generation) => Self::Scheduled(generation),
            RemoteEditOutcome::NoFutureGeneration => Self::NoFutureGeneration,
        }
    }
}

/// Optional genome seeding directive sent with [`ClientMsg::Start`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RunSeedSource {
    /// Seed from a named run currently exposed by the host's catalog (managed or watched/archived).
    Run { run_name: String, mode: RunSeedMode },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum ClientMsg {
    /// First message on every connection. `known_run_id` and `since_generation`
    /// enable incremental history catch-up across reconnects.
    Hello {
        protocol: u16,
        contract: TrainerContract,
        #[serde(default)]
        known_run_id: Option<String>,
        #[serde(default)]
        since_generation: u32,
        #[serde(default)]
        read_only: bool,
    },
    SetReadOnly {
        read_only: bool,
    },
    Ping,
    Start {
        request_id: u64,
        config: TrainerConfig,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seed: Option<RunSeedSource>,
        #[serde(default)]
        stop: QueueStopConditions,
        #[serde(default)]
        auto_analyze: bool,
    },
    Pause {
        request_id: u64,
    },
    Resume {
        request_id: u64,
    },
    Stop {
        request_id: u64,
    },
    ModifyEdit {
        request_id: u64,
        patch: EditPatch,
    },
    ConfigureWorkers {
        request_id: u64,
        config: WorkerConfig,
        persist_edit: bool,
    },
    GetGenome {
        request_id: u64,
        genome_id: String,
    },
    GetChampion {
        request_id: u64,
    },
    GetArchive {
        request_id: u64,
    },
    GetReplay {
        request_id: u64,
        generation: Option<u32>,
    },
    StartInsights {
        request_id: u64,
        config: AnalysisConfig,
    },
    CancelInsights {
        request_id: u64,
    },
    /// Switch which discovered/saved run THIS client session is watching.
    SelectRun {
        request_id: u64,
        name: String,
    },
    /// Statelessly fetch full generation history for any run in the catalog
    /// (used for multi-run overlay race charts without switching active view).
    GetRunHistory {
        request_id: u64,
        run_name: String,
    },
    /// Statelessly fetch a run's latest champion genome + representative course
    /// case (used for side-by-side Run A vs Run B champion playback).
    GetRunChampion {
        request_id: u64,
        run_name: String,
    },
    /// Fetch the managed server's current FIFO training queue snapshot.
    GetQueue {
        request_id: u64,
    },
    /// Append a new training or resume job to the managed server's FIFO queue.
    QueueEnqueue {
        request_id: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        spec: QueueJobSpec,
        #[serde(default)]
        stop: QueueStopConditions,
        #[serde(default)]
        auto_analyze: bool,
    },
    /// Remove a pending `Queued` job by ID.
    QueueRemove {
        request_id: u64,
        id: u64,
    },
    /// Reorder any active or pending job in the unified FIFO list (`delta < 0` moves earlier, `delta > 0` moves later).
    QueueMove {
        request_id: u64,
        id: u64,
        delta: i32,
    },
    /// Move a yielding active job back to slot 0 so it keeps running uninterrupted.
    QueueCancelYield {
        request_id: u64,
    },
    /// Abort the in-progress generation cleanly between episodes when a yield or end-live switch is pending.
    QueueSwitchNow {
        request_id: u64,
    },
    /// Gracefully end/skip the active run after its current generation and advance FIFO.
    QueueSkipActive {
        request_id: u64,
    },
    /// Toggle whether the queue pauses after the active job completes instead of auto-advancing.
    QueueSetPauseAfterCurrent {
        request_id: u64,
        pause_after_current: bool,
    },
    /// Configure top-N active window size (`active_slots`, `1` = strict FIFO),
    /// wall-clock rotation quantum (`slice_seconds`), and time-sharing mode
    /// (`schedule_mode`: `equal` or `priority`).
    QueueSetSchedule {
        request_id: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        active_slots: Option<u8>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        slice_seconds: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        schedule_mode: Option<QueueScheduleMode>,
    },
    /// Pause or unpause an individual non-terminal job in place (`paused = true`
    /// skips it in rotation; pausing the live job yields at the generation boundary).
    QueueSetJobPaused {
        request_id: u64,
        id: u64,
        paused: bool,
    },
    /// Remove all pending `Queued` jobs without stopping the active run.
    QueueClear {
        request_id: u64,
    },
    /// Remove all terminal (`Completed`, `Stopped`, `Skipped`, `Cancelled`, `Failed`)
    /// jobs from queue history without affecting active or queued jobs.
    QueuePrune {
        request_id: u64,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnapshotPayload {
    pub state: RemoteRunState,
    pub run_id: Option<String>,
    pub config: Option<TrainerConfig>,
    pub pending: Option<(TrainerConfig, u32)>,
    pub completed: u32,
    /// `0` when `history` is a complete history (new run or first attach),
    /// or the last generation already held by the client when incremental.
    pub history_from: u32,
    pub history: Vec<GenerationSummary>,
    pub latest_generation: Option<Box<Generation>>,
    pub scoring_generation: Option<u32>,
    pub worker_snapshot: Option<WorkerSnapshot>,
    pub host_cpu_percent: Option<f64>,
    pub host_system: SystemMetrics,
    pub latest_visit: Option<Box<Replay>>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum ServerMsg {
    Welcome {
        protocol: u16,
        host_name: String,
        contract_match: bool,
        server_contract: TrainerContract,
        capabilities: ServerCapabilities,
        effective_read_only: bool,
        available_workers: usize,
    },
    Snapshot(Box<SnapshotPayload>),
    StateChanged {
        state: RemoteRunState,
        error: Option<String>,
    },
    Scoring {
        generation: u32,
        config: TrainerConfig,
        worker_snapshot: Box<WorkerSnapshot>,
    },
    Status {
        worker_snapshot: Option<Box<WorkerSnapshot>>,
        host_cpu_percent: Option<f64>,
        host_system: SystemMetrics,
        latest_visit: Option<Box<Replay>>,
    },
    GenerationFinished {
        generation: Box<Generation>,
    },
    PendingChanged {
        pending: Option<(TrainerConfig, u32)>,
    },
    Runs {
        runs: Vec<RunCardSummary>,
    },
    Queue {
        snapshot: QueueSnapshot,
    },
    Response {
        request_id: u64,
        payload: ResponsePayload,
    },
    Pong,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", content = "data", rename_all = "snake_case")]
pub enum ResponsePayload {
    Ok,
    EditApplied {
        outcome: RemoteEditOutcome,
        pending: Option<(TrainerConfig, u32)>,
    },
    Genome {
        genome_id: String,
        genome_json: String,
    },
    Archive {
        entries: Vec<Champion>,
    },
    Replay {
        generation: Box<Generation>,
    },
    Insights {
        report: Box<AnalysisReport>,
        /// Distinct genomes referenced by `report` watch buttons (`(id, canonical_json)`).
        genomes: Vec<(String, String)>,
    },
    RunHistory {
        run_name: String,
        history: Vec<GenerationSummary>,
    },
    RunChampion {
        run_name: String,
        generation: u32,
        genome_id: String,
        genome_json: String,
        sample_case: Option<CreatureCase>,
        #[serde(default)]
        rom_identity: Option<String>,
    },
    Queue {
        snapshot: QueueSnapshot,
    },
    Error {
        message: String,
    },
}

/// Encodes a message into a single `[u32 big-endian length][UTF-8 JSON]` frame.
pub fn encode_frame<T: Serialize>(message: &T) -> io::Result<Vec<u8>> {
    let payload =
        serde_json::to_vec(message).map_err(|e| io::Error::new(ErrorKind::InvalidData, e))?;
    if payload.len() > MAX_FRAME_BYTES {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            format!(
                "Remote training frame ({} bytes) exceeds limit ({MAX_FRAME_BYTES})",
                payload.len()
            ),
        ));
    }
    let len = u32::try_from(payload.len())
        .map_err(|_| io::Error::new(ErrorKind::InvalidData, "Frame length overflow"))?;
    let mut frame = Vec::with_capacity(4 + payload.len());
    frame.extend_from_slice(&len.to_be_bytes());
    frame.extend_from_slice(&payload);
    Ok(frame)
}

pub fn send_message<W: Write, T: Serialize>(writer: &mut W, message: &T) -> io::Result<()> {
    let frame = encode_frame(message)?;
    writer.write_all(&frame)?;
    writer.flush()
}

pub fn read_message<R: Read, T: DeserializeOwned>(reader: &mut R) -> io::Result<T> {
    let mut header = [0_u8; 4];
    // Allow idle read timeouts only before the first byte of a frame arrives.
    match reader.read(&mut header[..1])? {
        0 => return Err(io::Error::from(ErrorKind::UnexpectedEof)),
        1 => {}
        _ => unreachable!(),
    }
    read_exact_resuming(reader, &mut header[1..])?;
    let len = u32::from_be_bytes(header) as usize;
    if len == 0 || len > MAX_FRAME_BYTES {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            format!("Invalid remote training frame length: {len}"),
        ));
    }
    let mut payload = vec![0_u8; len];
    read_exact_resuming(reader, &mut payload)?;
    serde_json::from_slice(&payload).map_err(|e| io::Error::new(ErrorKind::InvalidData, e))
}

fn read_exact_resuming<R: Read>(reader: &mut R, mut buf: &mut [u8]) -> io::Result<()> {
    let mut idle_retries = 0_u32;
    while !buf.is_empty() {
        match reader.read(buf) {
            Ok(0) => return Err(io::Error::from(ErrorKind::UnexpectedEof)),
            Ok(n) => {
                idle_retries = 0;
                buf = &mut buf[n..];
            }
            Err(e) if matches!(e.kind(), ErrorKind::Interrupted) => continue,
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                idle_retries += 1;
                if idle_retries > 40 {
                    return Err(e);
                }
            }
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// Normalizes a user-supplied host or `host:port` target, defaulting to [`DEFAULT_PORT`].
pub fn normalize_remote_addr(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed
            .bytes()
            .any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
    {
        return Err("Remote address must be host or host:port without whitespace".into());
    }
    if let Some(rest) = trimmed.strip_prefix('[') {
        let Some((host, tail)) = rest.split_once(']') else {
            return Err(format!("Malformed IPv6 remote address '{trimmed}'"));
        };
        if host.is_empty() {
            return Err(format!("Empty IPv6 host in '{trimmed}'"));
        }
        if tail.is_empty() {
            return Ok(format!("[{host}]:{DEFAULT_PORT}"));
        }
        let Some(port_str) = tail.strip_prefix(':') else {
            return Err(format!("Expected :port after ']' in '{trimmed}'"));
        };
        let port = parse_port(port_str, trimmed)?;
        return Ok(format!("[{host}]:{port}"));
    }
    if let Some((host, port_str)) = trimmed.rsplit_once(':') {
        if host.contains(':') {
            // Bare IPv6 literal without brackets.
            return Ok(format!("[{trimmed}]:{DEFAULT_PORT}"));
        }
        if host.is_empty() {
            return Err(format!("Missing host before ':' in '{trimmed}'"));
        }
        let port = parse_port(port_str, trimmed)?;
        return Ok(format!("{host}:{port}"));
    }
    Ok(format!("{trimmed}:{DEFAULT_PORT}"))
}

fn parse_port(port_str: &str, original: &str) -> Result<u16, String> {
    let port: u16 = port_str
        .parse()
        .map_err(|_| format!("Invalid port '{port_str}' in '{original}'"))?;
    if port == 0 {
        return Err(format!("Port must be 1–65535 in '{original}'"));
    }
    Ok(port)
}

/// Validates a short display/service name advertised over mDNS or stored in config.
pub fn valid_host_label(name: &str) -> bool {
    (1..=48).contains(&name.len())
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_. ".contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn frame_round_trip_and_bounds_checks() {
        let msg = ClientMsg::Hello {
            protocol: PROTOCOL_VERSION,
            contract: TrainerContract::default(),
            known_run_id: Some("run-123".into()),
            since_generation: 42,
            read_only: true,
        };
        let frame = encode_frame(&msg).unwrap();
        let mut cursor = Cursor::new(frame);
        let decoded: ClientMsg = read_message(&mut cursor).unwrap();
        match decoded {
            ClientMsg::Hello {
                protocol,
                known_run_id,
                since_generation,
                read_only,
                ..
            } => {
                assert_eq!(protocol, PROTOCOL_VERSION);
                assert_eq!(known_run_id.as_deref(), Some("run-123"));
                assert_eq!(since_generation, 42);
                assert!(read_only);
            }
            other => panic!("unexpected decoded message: {other:?}"),
        }

        // Zero-length and oversized frames are rejected before allocating.
        let mut zero = Cursor::new(0_u32.to_be_bytes());
        assert!(read_message::<_, ClientMsg>(&mut zero).is_err());
        let mut huge = Cursor::new(((MAX_FRAME_BYTES as u32) + 1).to_be_bytes());
        assert!(read_message::<_, ClientMsg>(&mut huge).is_err());
    }

    #[test]
    fn normalize_remote_addr_handles_hostnames_ports_and_ipv6() {
        assert_eq!(
            normalize_remote_addr("framework.local").unwrap(),
            "framework.local:7878"
        );
        assert_eq!(
            normalize_remote_addr("192.168.1.50:9000").unwrap(),
            "192.168.1.50:9000"
        );
        assert_eq!(normalize_remote_addr("[::1]:7878").unwrap(), "[::1]:7878");
        assert_eq!(normalize_remote_addr("[::1]").unwrap(), "[::1]:7878");
        assert_eq!(normalize_remote_addr("::1").unwrap(), "[::1]:7878");
        assert!(normalize_remote_addr("").is_err());
        assert!(normalize_remote_addr("framework:0").is_err());
        assert!(normalize_remote_addr("framework:bad").is_err());
        assert!(normalize_remote_addr("bad host:7878").is_err());
    }

    #[test]
    fn edit_patch_only_updates_specified_fields() {
        let mut cfg = TrainerConfig::default();
        let orig_pop = cfg.population;
        let patch = EditPatch {
            generations: Some(25_000),
            sigma: Some(0.03),
            islands: Some(3),
            ..Default::default()
        };
        patch.apply(&mut cfg);
        assert_eq!(cfg.generations, 25_000);
        assert_eq!(cfg.population, orig_pop);
        assert_eq!(cfg.sigma, 0.03);
        assert_eq!(cfg.islands, 3);
    }

    #[test]
    fn compact_wire_history_bounds_large_runs_and_preserves_milestones_and_tail() {
        use crate::duck_recipe::Fitness;
        use crate::trainer::{CurriculumGraduation, Mutation, RobustCheck};

        let base_cfg = TrainerConfig::curriculum_2d();
        let make_gen = |gen_num: u32, tier: u8, promoted: bool, graduated: bool| {
            let mut cfg = base_cfg.clone();
            cfg.case_mix = vec![CoursePattern::from_task_tier(cfg.task, tier).unwrap()];
            GenerationSummary {
                run_id: "run-compact".into(),
                generation: gen_num,
                config: cfg,
                phase: Phase::Normal,
                mutation: Mutation {
                    perturbations: 200,
                    resets: 10,
                    sigma: 0.05,
                },
                best_terms: [0.0; 6],
                mean_terms: [0.0; 6],
                spread_terms: [0.0; 6],
                door_exits: [[0, 6]; 2],
                champion: Champion {
                    genome: "a".repeat(64),
                    generation: 1,
                    fitness: Fitness::default(),
                },
                robust: promoted.then(|| RobustCheck {
                    tank: None,
                    genome: "b".repeat(64),
                    samples: vec![Fitness::default(); 3],
                    fitness: Fitness::default(),
                    promoted: true,
                }),
                episodes_per_second: 250.0,
                elapsed_seconds: 3.0,
                behavior: None,
                curriculum_tier: Some(tier),
                curriculum_graduation: graduated.then(|| CurriculumGraduation {
                    from_tier: tier.saturating_sub(1),
                    to_tier: tier,
                    rebaselined: Fitness::default(),
                }),
                mutation_stats: None,
            }
        };

        let full: Vec<GenerationSummary> = (1..=25_000)
            .map(|g| {
                let tier = if g >= 5_000 { 1 } else { 0 };
                make_gen(g, tier, g == 777 || g == 12_345, g == 5_000)
            })
            .collect();
        let compacted = compact_wire_history(&full, MAX_WIRE_HISTORY);
        assert!(compacted.len() <= MAX_WIRE_HISTORY);
        assert_eq!(compacted.first().unwrap().generation, 1);
        assert_eq!(compacted.last().unwrap().generation, 25_000);
        // Strictly ascending without duplicates.
        assert!(
            compacted
                .windows(2)
                .all(|w| w[0].generation < w[1].generation)
        );
        // Milestones and exact 500-gen verbatim tail are preserved.
        for must_keep in [1, 777, 5_000, 12_345, 24_501, 24_901, 25_000] {
            assert!(
                compacted.iter().any(|g| g.generation == must_keep),
                "expected generation {must_keep} in compacted wire history"
            );
        }
        // Serialized frame stays well under MAX_FRAME_BYTES.
        let frame = encode_frame(&ServerMsg::Response {
            request_id: 1,
            payload: ResponsePayload::RunHistory {
                run_name: "run-compact".into(),
                history: compacted,
            },
        })
        .unwrap();
        assert!(
            frame.len() < MAX_FRAME_BYTES / 2,
            "compacted 25k RunHistory frame too large: {} bytes",
            frame.len()
        );
    }

    #[test]
    fn client_start_seed_round_trips_and_defaults_to_none() {
        let seeded = ClientMsg::Start {
            request_id: 7,
            config: TrainerConfig::default(),
            seed: Some(RunSeedSource::Run {
                run_name: "run-42".into(),
                mode: RunSeedMode::Population,
            }),
            stop: QueueStopConditions {
                max_minutes: Some(120),
                ..Default::default()
            },
            auto_analyze: true,
        };
        let frame = encode_frame(&seeded).unwrap();
        let mut cursor = Cursor::new(frame);
        let decoded: ClientMsg = read_message(&mut cursor).unwrap();
        match decoded {
            ClientMsg::Start {
                request_id: 7,
                seed:
                    Some(RunSeedSource::Run {
                        run_name,
                        mode: RunSeedMode::Population,
                    }),
                ..
            } => assert_eq!(run_name, "run-42"),
            other => panic!("unexpected decoded Start: {other:?}"),
        }
    }
}
