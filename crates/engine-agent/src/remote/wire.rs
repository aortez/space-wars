//! Length-prefixed JSON wire protocol for attaching remote Training heads to a
//! headless `engine-agent` Clock duck trainer.

use crate::{
    creature_task::CreatureCase,
    duck_analysis::{AnalysisConfig, AnalysisReport},
    trainer::{
        Champion, EditOutcome, Generation, GenerationSummary, Phase, Replay, TrainerConfig,
        TrainerContract,
    },
    training_workers::{SystemMetrics, WorkerConfig, WorkerSnapshot},
};
use engine_common::{CoursePattern, CreatureTask};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::io::{self, ErrorKind, Read, Write};

pub const PROTOCOL_VERSION: u16 = 1;
pub const DEFAULT_PORT: u16 = 7878;
pub const MDNS_SERVICE: &str = "_spacewars-trainer._tcp";
/// 32 MiB accommodates a 10,000-generation history snapshot while still
/// bounding allocations against malformed length prefixes.
pub const MAX_FRAME_BYTES: usize = 32 * 1024 * 1024;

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
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EditPatch {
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
}

impl EditPatch {
    pub fn apply(&self, config: &mut TrainerConfig) {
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
            sigma: Some(0.03),
            islands: Some(3),
            ..Default::default()
        };
        patch.apply(&mut cfg);
        assert_eq!(cfg.population, orig_pop);
        assert_eq!(cfg.sigma, 0.03);
        assert_eq!(cfg.islands, 3);
    }
}
