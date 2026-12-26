//! Reconnecting TCP client for attaching a Training UI head (or tool) to a
//! remote `engine-agent` Clock duck trainer.

use super::{
    queue::{QueueJobSpec, QueueScheduleMode, QueueSnapshot, QueueStopConditions},
    wire::{
        ClientMsg, EditPatch, PROTOCOL_VERSION, RemoteEditOutcome, RemoteRunState, ResponsePayload,
        RunCardSummary, RunSeedSource, ServerCapabilities, ServerMsg, encode_frame, read_message,
    },
};
use crate::{
    creature_task::CreatureCase,
    duck_analysis::{ANALYSIS_CANCELLED, AnalysisConfig, AnalyzedRunBundle},
    trainer::{
        Champion, EditOutcome, Generation, GenerationSummary, Replay, Trainer, TrainerConfig,
        TrainerContract,
    },
    training_workers::{SystemMetrics, WorkerConfig, WorkerSnapshot},
};
use spacewars_ai::c3::C3Genome;
use std::{
    collections::HashMap,
    io::{ErrorKind, Write},
    net::{SocketAddr, TcpStream, ToSocketAddrs},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(4);
const READ_TIMEOUT: Duration = Duration::from_millis(250);
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);
const PING_INTERVAL: Duration = Duration::from_secs(5);
const RPC_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, Clone)]
pub struct RemoteWelcome {
    pub host_name: String,
    pub contract_match: bool,
    pub server_contract: TrainerContract,
    pub capabilities: ServerCapabilities,
    pub effective_read_only: bool,
    pub available_workers: usize,
}

#[derive(Debug, Clone)]
pub struct RemoteSnapshot {
    pub state: RemoteRunState,
    pub run_id: Option<String>,
    pub config: Option<TrainerConfig>,
    pub pending: Option<(TrainerConfig, u32)>,
    pub completed: u32,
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

#[derive(Debug, Clone)]
pub enum RemoteEvent {
    Connecting {
        address: String,
        attempt: u32,
        last_error: Option<String>,
    },
    Welcome(RemoteWelcome),
    Snapshot(Box<RemoteSnapshot>),
    StateChanged {
        state: RemoteRunState,
        error: Option<String>,
    },
    Scoring {
        generation: u32,
        config: TrainerConfig,
        worker_snapshot: WorkerSnapshot,
    },
    Status {
        worker_snapshot: Option<WorkerSnapshot>,
        host_cpu_percent: Option<f64>,
        host_system: SystemMetrics,
        latest_visit: Option<Box<Replay>>,
    },
    GenerationFinished(Box<Generation>),
    PendingChanged(Option<(TrainerConfig, u32)>),
    Runs(Vec<RunCardSummary>),
    Queue(QueueSnapshot),
    Disconnected(String),
}

struct Shared {
    address: String,
    stop: AtomicBool,
    read_only: AtomicBool,
    next_request_id: AtomicU64,
    outbound: Mutex<Option<Sender<Vec<u8>>>>,
    pending_rpcs: Mutex<HashMap<u64, Sender<ResponsePayload>>>,
    genome_cache: Mutex<HashMap<String, Arc<C3Genome>>>,
    known_run: Mutex<(Option<String>, u32)>,
    welcome: Mutex<Option<RemoteWelcome>>,
}

impl Shared {
    fn fail_all_pending(&self, reason: &str) {
        let mut map = self.pending_rpcs.lock().unwrap();
        for (_, tx) in map.drain() {
            let _ = tx.send(ResponsePayload::Error {
                message: reason.to_string(),
            });
        }
    }

    fn send_msg(&self, msg: &ClientMsg) -> Result<(), String> {
        let frame = encode_frame(msg).map_err(|e| e.to_string())?;
        let tx = self.outbound.lock().unwrap().clone();
        let Some(tx) = tx else {
            return Err("Not connected to remote trainer".into());
        };
        tx.send(frame)
            .map_err(|_| "Remote trainer connection closed".to_string())
    }

    fn rpc(
        &self,
        make_msg: impl FnOnce(u64) -> ClientMsg,
        timeout: Duration,
    ) -> Result<ResponsePayload, String> {
        let id = self.next_request_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel();
        self.pending_rpcs.lock().unwrap().insert(id, tx);
        if let Err(err) = self.send_msg(&make_msg(id)) {
            self.pending_rpcs.lock().unwrap().remove(&id);
            return Err(err);
        }
        match rx.recv_timeout(timeout) {
            Ok(payload) => Ok(payload),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                self.pending_rpcs.lock().unwrap().remove(&id);
                Err("Timed out waiting for remote trainer response".into())
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                self.pending_rpcs.lock().unwrap().remove(&id);
                Err("Remote trainer disconnected".into())
            }
        }
    }

    fn cache_genome(&self, genome_id: String, genome: Arc<C3Genome>) {
        let mut cache = self.genome_cache.lock().unwrap();
        if cache.len() >= 128 {
            cache.clear();
        }
        cache.insert(genome_id, genome);
    }
}

/// Cloneable thread-safe handle for RPCs and genome reads against a remote trainer.
#[derive(Clone)]
pub struct RemoteHandle {
    shared: Arc<Shared>,
}

impl RemoteHandle {
    pub fn address(&self) -> &str {
        &self.shared.address
    }

    pub fn welcome(&self) -> Option<RemoteWelcome> {
        self.shared.welcome.lock().unwrap().clone()
    }

    pub fn is_read_only(&self) -> bool {
        self.shared.welcome.lock().unwrap().as_ref().map_or_else(
            || self.shared.read_only.load(Ordering::Relaxed),
            |w| w.effective_read_only,
        )
    }

    pub fn set_read_only(&self, read_only: bool) -> Result<(), String> {
        self.shared.read_only.store(read_only, Ordering::Relaxed);
        self.shared.send_msg(&ClientMsg::SetReadOnly { read_only })
    }

    pub fn start(&self, config: TrainerConfig) -> Result<(), String> {
        self.start_seeded(config, None)
    }

    pub fn start_seeded(
        &self,
        config: TrainerConfig,
        seed: Option<RunSeedSource>,
    ) -> Result<(), String> {
        self.start_seeded_with_options(config, seed, QueueStopConditions::default(), false)
    }

    pub fn start_seeded_with_options(
        &self,
        config: TrainerConfig,
        seed: Option<RunSeedSource>,
        stop: QueueStopConditions,
        auto_analyze: bool,
    ) -> Result<(), String> {
        match self.shared.rpc(
            |request_id| ClientMsg::Start {
                request_id,
                config,
                seed,
                stop,
                auto_analyze,
            },
            RPC_TIMEOUT,
        )? {
            ResponsePayload::Ok => Ok(()),
            ResponsePayload::Error { message } => Err(message),
            other => Err(format!("Unexpected Start response: {other:?}")),
        }
    }

    pub fn pause(&self) -> Result<(), String> {
        match self
            .shared
            .rpc(|request_id| ClientMsg::Pause { request_id }, RPC_TIMEOUT)?
        {
            ResponsePayload::Ok => Ok(()),
            ResponsePayload::Error { message } => Err(message),
            other => Err(format!("Unexpected Pause response: {other:?}")),
        }
    }

    pub fn resume(&self) -> Result<(), String> {
        match self
            .shared
            .rpc(|request_id| ClientMsg::Resume { request_id }, RPC_TIMEOUT)?
        {
            ResponsePayload::Ok => Ok(()),
            ResponsePayload::Error { message } => Err(message),
            other => Err(format!("Unexpected Resume response: {other:?}")),
        }
    }

    pub fn stop(&self) -> Result<(), String> {
        match self
            .shared
            .rpc(|request_id| ClientMsg::Stop { request_id }, RPC_TIMEOUT)?
        {
            ResponsePayload::Ok => Ok(()),
            ResponsePayload::Error { message } => Err(message),
            other => Err(format!("Unexpected Stop response: {other:?}")),
        }
    }

    pub fn modify_edit(
        &self,
        patch: EditPatch,
    ) -> Result<(EditOutcome, Option<(TrainerConfig, u32)>), String> {
        match self.shared.rpc(
            |request_id| ClientMsg::ModifyEdit { request_id, patch },
            RPC_TIMEOUT,
        )? {
            ResponsePayload::EditApplied { outcome, pending } => Ok((outcome.into(), pending)),
            ResponsePayload::Error { message } => Err(message),
            other => Err(format!("Unexpected ModifyEdit response: {other:?}")),
        }
    }

    pub fn configure_workers(
        &self,
        config: WorkerConfig,
        persist_edit: bool,
    ) -> Result<(EditOutcome, Option<(TrainerConfig, u32)>), String> {
        match self.shared.rpc(
            |request_id| ClientMsg::ConfigureWorkers {
                request_id,
                config,
                persist_edit,
            },
            RPC_TIMEOUT,
        )? {
            ResponsePayload::EditApplied { outcome, pending } => Ok((outcome.into(), pending)),
            ResponsePayload::Error { message } => Err(message),
            other => Err(format!("Unexpected ConfigureWorkers response: {other:?}")),
        }
    }

    pub fn get_genome(&self, genome_id: &str) -> Result<Arc<C3Genome>, String> {
        if let Some(cached) = self.shared.genome_cache.lock().unwrap().get(genome_id) {
            return Ok(Arc::clone(cached));
        }
        let id = genome_id.to_string();
        match self.shared.rpc(
            |request_id| ClientMsg::GetGenome {
                request_id,
                genome_id: id,
            },
            RPC_TIMEOUT,
        )? {
            ResponsePayload::Genome {
                genome_id,
                genome_json,
            } => {
                let genome = C3Genome::from_json(genome_json.as_bytes())
                    .map_err(|e| format!("Invalid remote genome {genome_id}: {e}"))?;
                if genome.id() != genome_id {
                    return Err(format!(
                        "Remote genome content ID mismatch: expected {genome_id}, got {}",
                        genome.id()
                    ));
                }
                let arc = Arc::new(genome);
                self.shared.cache_genome(genome_id, Arc::clone(&arc));
                Ok(arc)
            }
            ResponsePayload::Error { message } => Err(message),
            other => Err(format!("Unexpected GetGenome response: {other:?}")),
        }
    }

    pub fn get_champion(&self) -> Result<Arc<C3Genome>, String> {
        match self.shared.rpc(
            |request_id| ClientMsg::GetChampion { request_id },
            RPC_TIMEOUT,
        )? {
            ResponsePayload::Genome {
                genome_id,
                genome_json,
            } => {
                let genome = C3Genome::from_json(genome_json.as_bytes())
                    .map_err(|e| format!("Invalid remote genome {genome_id}: {e}"))?;
                if genome.id() != genome_id {
                    return Err(format!(
                        "Remote genome content ID mismatch: expected {genome_id}, got {}",
                        genome.id()
                    ));
                }
                let arc = Arc::new(genome);
                self.shared.cache_genome(genome_id, Arc::clone(&arc));
                Ok(arc)
            }
            ResponsePayload::Error { message } => Err(message),
            other => Err(format!("Unexpected GetChampion response: {other:?}")),
        }
    }

    pub fn get_archive(&self) -> Result<Vec<Champion>, String> {
        match self.shared.rpc(
            |request_id| ClientMsg::GetArchive { request_id },
            RPC_TIMEOUT,
        )? {
            ResponsePayload::Archive { entries } => Ok(entries),
            ResponsePayload::Error { message } => Err(message),
            other => Err(format!("Unexpected GetArchive response: {other:?}")),
        }
    }

    pub fn get_replay(&self, generation: Option<u32>) -> Result<Generation, String> {
        match self.shared.rpc(
            |request_id| ClientMsg::GetReplay {
                request_id,
                generation,
            },
            RPC_TIMEOUT,
        )? {
            ResponsePayload::Replay { generation } => Ok(*generation),
            ResponsePayload::Error { message } => Err(message),
            other => Err(format!("Unexpected GetReplay response: {other:?}")),
        }
    }

    pub fn select_run(&self, name: String) -> Result<(), String> {
        match self.shared.rpc(
            |request_id| ClientMsg::SelectRun { request_id, name },
            RPC_TIMEOUT,
        )? {
            ResponsePayload::Ok => Ok(()),
            ResponsePayload::Error { message } => Err(message),
            other => Err(format!("Unexpected SelectRun response: {other:?}")),
        }
    }

    pub fn get_queue(&self) -> Result<QueueSnapshot, String> {
        match self
            .shared
            .rpc(|request_id| ClientMsg::GetQueue { request_id }, RPC_TIMEOUT)?
        {
            ResponsePayload::Queue { snapshot } => Ok(snapshot),
            ResponsePayload::Error { message } => Err(message),
            other => Err(format!("Unexpected GetQueue response: {other:?}")),
        }
    }

    pub fn queue_enqueue(
        &self,
        label: Option<String>,
        spec: QueueJobSpec,
        stop: QueueStopConditions,
        auto_analyze: bool,
    ) -> Result<QueueSnapshot, String> {
        match self.shared.rpc(
            |request_id| ClientMsg::QueueEnqueue {
                request_id,
                label,
                spec,
                stop,
                auto_analyze,
            },
            RPC_TIMEOUT,
        )? {
            ResponsePayload::Queue { snapshot } => Ok(snapshot),
            ResponsePayload::Error { message } => Err(message),
            other => Err(format!("Unexpected QueueEnqueue response: {other:?}")),
        }
    }

    pub fn queue_remove(&self, id: u64) -> Result<QueueSnapshot, String> {
        match self.shared.rpc(
            |request_id| ClientMsg::QueueRemove { request_id, id },
            RPC_TIMEOUT,
        )? {
            ResponsePayload::Queue { snapshot } => Ok(snapshot),
            ResponsePayload::Error { message } => Err(message),
            other => Err(format!("Unexpected QueueRemove response: {other:?}")),
        }
    }

    pub fn queue_move(&self, id: u64, delta: i32) -> Result<QueueSnapshot, String> {
        match self.shared.rpc(
            |request_id| ClientMsg::QueueMove {
                request_id,
                id,
                delta,
            },
            RPC_TIMEOUT,
        )? {
            ResponsePayload::Queue { snapshot } => Ok(snapshot),
            ResponsePayload::Error { message } => Err(message),
            other => Err(format!("Unexpected QueueMove response: {other:?}")),
        }
    }

    pub fn queue_cancel_yield(&self) -> Result<QueueSnapshot, String> {
        match self.shared.rpc(
            |request_id| ClientMsg::QueueCancelYield { request_id },
            RPC_TIMEOUT,
        )? {
            ResponsePayload::Queue { snapshot } => Ok(snapshot),
            ResponsePayload::Error { message } => Err(message),
            other => Err(format!("Unexpected QueueCancelYield response: {other:?}")),
        }
    }

    pub fn queue_switch_now(&self) -> Result<QueueSnapshot, String> {
        match self.shared.rpc(
            |request_id| ClientMsg::QueueSwitchNow { request_id },
            RPC_TIMEOUT,
        )? {
            ResponsePayload::Queue { snapshot } => Ok(snapshot),
            ResponsePayload::Error { message } => Err(message),
            other => Err(format!("Unexpected QueueSwitchNow response: {other:?}")),
        }
    }

    pub fn queue_skip_active(&self) -> Result<QueueSnapshot, String> {
        match self.shared.rpc(
            |request_id| ClientMsg::QueueSkipActive { request_id },
            RPC_TIMEOUT,
        )? {
            ResponsePayload::Queue { snapshot } => Ok(snapshot),
            ResponsePayload::Error { message } => Err(message),
            other => Err(format!("Unexpected QueueSkipActive response: {other:?}")),
        }
    }

    pub fn queue_set_pause_after_current(
        &self,
        pause_after_current: bool,
    ) -> Result<QueueSnapshot, String> {
        match self.shared.rpc(
            |request_id| ClientMsg::QueueSetPauseAfterCurrent {
                request_id,
                pause_after_current,
            },
            RPC_TIMEOUT,
        )? {
            ResponsePayload::Queue { snapshot } => Ok(snapshot),
            ResponsePayload::Error { message } => Err(message),
            other => Err(format!(
                "Unexpected QueueSetPauseAfterCurrent response: {other:?}"
            )),
        }
    }

    pub fn queue_set_schedule(
        &self,
        active_slots: Option<u8>,
        slice_seconds: Option<u32>,
        schedule_mode: Option<QueueScheduleMode>,
    ) -> Result<QueueSnapshot, String> {
        match self.shared.rpc(
            |request_id| ClientMsg::QueueSetSchedule {
                request_id,
                active_slots,
                slice_seconds,
                schedule_mode,
            },
            RPC_TIMEOUT,
        )? {
            ResponsePayload::Queue { snapshot } => Ok(snapshot),
            ResponsePayload::Error { message } => Err(message),
            other => Err(format!("Unexpected QueueSetSchedule response: {other:?}")),
        }
    }

    pub fn queue_set_job_paused(&self, id: u64, paused: bool) -> Result<QueueSnapshot, String> {
        match self.shared.rpc(
            |request_id| ClientMsg::QueueSetJobPaused {
                request_id,
                id,
                paused,
            },
            RPC_TIMEOUT,
        )? {
            ResponsePayload::Queue { snapshot } => Ok(snapshot),
            ResponsePayload::Error { message } => Err(message),
            other => Err(format!("Unexpected QueueSetJobPaused response: {other:?}")),
        }
    }

    pub fn queue_clear(&self) -> Result<QueueSnapshot, String> {
        match self.shared.rpc(
            |request_id| ClientMsg::QueueClear { request_id },
            RPC_TIMEOUT,
        )? {
            ResponsePayload::Queue { snapshot } => Ok(snapshot),
            ResponsePayload::Error { message } => Err(message),
            other => Err(format!("Unexpected QueueClear response: {other:?}")),
        }
    }

    pub fn queue_prune(&self) -> Result<QueueSnapshot, String> {
        match self.shared.rpc(
            |request_id| ClientMsg::QueuePrune { request_id },
            RPC_TIMEOUT,
        )? {
            ResponsePayload::Queue { snapshot } => Ok(snapshot),
            ResponsePayload::Error { message } => Err(message),
            other => Err(format!("Unexpected QueuePrune response: {other:?}")),
        }
    }

    /// Statelessly fetches the full generation history for any run in the
    /// server's catalog without changing this client's active stream.
    pub fn get_run_history(&self, run_name: &str) -> Result<Vec<GenerationSummary>, String> {
        let name = run_name.to_string();
        match self.shared.rpc(
            |request_id| ClientMsg::GetRunHistory {
                request_id,
                run_name: name,
            },
            RPC_TIMEOUT,
        )? {
            ResponsePayload::RunHistory { history, .. } => Ok(history),
            ResponsePayload::Error { message } => Err(message),
            other => Err(format!("Unexpected GetRunHistory response: {other:?}")),
        }
    }

    /// Statelessly fetches the latest champion genome and a representative
    /// course case for any run in the server's catalog.
    pub fn get_run_champion(
        &self,
        run_name: &str,
    ) -> Result<(u32, Arc<C3Genome>, Option<CreatureCase>), String> {
        let (generation, arc, sample_case, _) = self.get_run_champion_with_rom(run_name)?;
        Ok((generation, arc, sample_case))
    }

    /// Statelessly fetches the latest champion genome, representative course
    /// case, and recorded external ROM identity (if any) for a catalog run.
    pub fn get_run_champion_with_rom(
        &self,
        run_name: &str,
    ) -> Result<(u32, Arc<C3Genome>, Option<CreatureCase>, Option<String>), String> {
        let name = run_name.to_string();
        match self.shared.rpc(
            |request_id| ClientMsg::GetRunChampion {
                request_id,
                run_name: name,
            },
            RPC_TIMEOUT,
        )? {
            ResponsePayload::RunChampion {
                generation,
                genome_id,
                genome_json,
                sample_case,
                rom_identity,
                ..
            } => {
                let genome = C3Genome::from_json(genome_json.as_bytes())
                    .map_err(|e| format!("Invalid remote genome {genome_id}: {e}"))?;
                if genome.id() != genome_id {
                    return Err(format!(
                        "Remote genome content ID mismatch: expected {genome_id}, got {}",
                        genome.id()
                    ));
                }
                let arc = Arc::new(genome);
                self.shared.cache_genome(genome_id, Arc::clone(&arc));
                Ok((generation, arc, sample_case, rom_identity))
            }
            ResponsePayload::Error { message } => Err(message),
            other => Err(format!("Unexpected GetRunChampion response: {other:?}")),
        }
    }

    pub fn run_insights_cancellable(
        &self,
        config: AnalysisConfig,
        cancel: Option<&AtomicBool>,
    ) -> Result<AnalyzedRunBundle, String> {
        let request_id = self.shared.next_request_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel();
        self.shared
            .pending_rpcs
            .lock()
            .unwrap()
            .insert(request_id, tx);
        if let Err(err) = self
            .shared
            .send_msg(&ClientMsg::StartInsights { request_id, config })
        {
            self.shared.pending_rpcs.lock().unwrap().remove(&request_id);
            return Err(err);
        }

        let deadline = Instant::now() + Duration::from_secs(180);
        loop {
            if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                self.shared.pending_rpcs.lock().unwrap().remove(&request_id);
                let _ = self
                    .shared
                    .send_msg(&ClientMsg::CancelInsights { request_id });
                return Err(ANALYSIS_CANCELLED.into());
            }
            if Instant::now() >= deadline {
                self.shared.pending_rpcs.lock().unwrap().remove(&request_id);
                let _ = self
                    .shared
                    .send_msg(&ClientMsg::CancelInsights { request_id });
                return Err("Timed out waiting for remote Insights analysis".into());
            }
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(ResponsePayload::Insights { report, genomes }) => {
                    let mut map = HashMap::with_capacity(genomes.len());
                    for (id, json) in genomes {
                        if let Ok(g) = C3Genome::from_json(json.as_bytes())
                            && g.id() == id
                        {
                            let arc = Arc::new(g);
                            self.shared.cache_genome(id.clone(), Arc::clone(&arc));
                            map.insert(id, arc);
                        }
                    }
                    return Ok(AnalyzedRunBundle {
                        report: *report,
                        genomes: map,
                    });
                }
                Ok(ResponsePayload::Error { message }) => return Err(message),
                Ok(other) => return Err(format!("Unexpected Insights response: {other:?}")),
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err("Remote trainer disconnected during Insights".into());
                }
            }
        }
    }
}

/// Owns the background reconnect/reader thread for an attached remote session.
/// Dropping detaches cleanly without stopping training on the remote server.
pub struct RemoteClient {
    shared: Arc<Shared>,
    events: Receiver<RemoteEvent>,
    thread: Option<JoinHandle<()>>,
}

impl RemoteClient {
    pub fn connect(address: String, read_only: bool) -> Self {
        let shared = Arc::new(Shared {
            address,
            stop: AtomicBool::new(false),
            read_only: AtomicBool::new(read_only),
            next_request_id: AtomicU64::new(1),
            outbound: Mutex::new(None),
            pending_rpcs: Mutex::new(HashMap::new()),
            genome_cache: Mutex::new(HashMap::new()),
            known_run: Mutex::new((None, 0)),
            welcome: Mutex::new(None),
        });
        let (event_tx, event_rx) = mpsc::channel();
        let worker_shared = Arc::clone(&shared);
        let thread = thread::Builder::new()
            .name("remote-trainer-client".into())
            .spawn(move || client_loop(worker_shared, event_tx))
            .ok();
        Self {
            shared,
            events: event_rx,
            thread,
        }
    }

    pub fn handle(&self) -> RemoteHandle {
        RemoteHandle {
            shared: Arc::clone(&self.shared),
        }
    }

    pub fn events(&self) -> &Receiver<RemoteEvent> {
        &self.events
    }

    /// Connects to `address` and waits until the initial `Welcome` handshake
    /// completes (or `timeout` expires), returning the connected client and
    /// server welcome metadata. Ideal for short-lived CLI commands.
    pub fn connect_blocking(
        address: String,
        read_only: bool,
        timeout: Duration,
    ) -> Result<(Self, RemoteWelcome), String> {
        let client = Self::connect(address.clone(), read_only);
        let deadline = Instant::now() + timeout;
        let mut last_error: Option<String> = None;
        loop {
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                let detail = last_error.unwrap_or_else(|| "timed out".into());
                return Err(format!("Could not connect to '{address}': {detail}"));
            };
            match client.events.recv_timeout(remaining) {
                Ok(RemoteEvent::Welcome(welcome)) => return Ok((client, welcome)),
                Ok(RemoteEvent::Connecting {
                    last_error: Some(err),
                    ..
                }) => {
                    last_error = Some(err);
                }
                Ok(RemoteEvent::Disconnected(err)) => {
                    last_error = Some(err);
                }
                Ok(_) => {}
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    let detail = last_error.unwrap_or_else(|| "timed out".into());
                    return Err(format!("Could not connect to '{address}': {detail}"));
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(format!("Connection thread for '{address}' stopped"));
                }
            }
        }
    }

    pub fn disconnect(mut self) {
        self.stop_inner();
    }

    fn stop_inner(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        *self.shared.outbound.lock().unwrap() = None;
        self.shared.fail_all_pending("Detached from remote trainer");
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for RemoteClient {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

fn client_loop(shared: Arc<Shared>, events: Sender<RemoteEvent>) {
    let mut attempt: u32 = 0;
    let mut last_error: Option<String> = None;

    while !shared.stop.load(Ordering::Relaxed) {
        attempt = attempt.saturating_add(1);
        let _ = events.send(RemoteEvent::Connecting {
            address: shared.address.clone(),
            attempt,
            last_error: last_error.clone(),
        });

        let stream = match connect_address(&shared.address) {
            Ok(s) => s,
            Err(err) => {
                last_error = Some(err);
                sleep_backoff(&shared.stop, attempt);
                continue;
            }
        };

        let _ = stream.set_nodelay(true);
        let _ = stream.set_read_timeout(Some(READ_TIMEOUT));
        let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));

        let Ok(mut write_stream) = stream.try_clone() else {
            last_error = Some("Failed to clone TCP socket".into());
            sleep_backoff(&shared.stop, attempt);
            continue;
        };
        let mut read_stream = stream;

        let (out_tx, out_rx) = mpsc::channel::<Vec<u8>>();
        *shared.outbound.lock().unwrap() = Some(out_tx);

        let writer_handle = thread::Builder::new()
            .name("remote-client-tx".into())
            .spawn(move || {
                for frame in out_rx {
                    if write_stream.write_all(&frame).is_err() || write_stream.flush().is_err() {
                        break;
                    }
                }
                let _ = write_stream.shutdown(std::net::Shutdown::Both);
            });
        if writer_handle.is_err() {
            *shared.outbound.lock().unwrap() = None;
            last_error = Some("Failed to spawn writer thread".into());
            sleep_backoff(&shared.stop, attempt);
            continue;
        }

        let (known_run_id, since_generation) = shared.known_run.lock().unwrap().clone();
        let hello = ClientMsg::Hello {
            protocol: PROTOCOL_VERSION,
            contract: Trainer::current_contract(),
            known_run_id,
            since_generation,
            read_only: shared.read_only.load(Ordering::Relaxed),
        };
        if let Err(err) = shared.send_msg(&hello) {
            *shared.outbound.lock().unwrap() = None;
            if let Ok(h) = writer_handle {
                let _ = h.join();
            }
            last_error = Some(err);
            sleep_backoff(&shared.stop, attempt);
            continue;
        }

        let mut last_ping = Instant::now();
        let mut disconnected_reason = String::from("Connection closed");
        let mut connected_once = false;

        while !shared.stop.load(Ordering::Relaxed) {
            if last_ping.elapsed() >= PING_INTERVAL {
                if shared.send_msg(&ClientMsg::Ping).is_err() {
                    disconnected_reason = "Send failed".into();
                    break;
                }
                last_ping = Instant::now();
            }
            match read_message::<_, ServerMsg>(&mut read_stream) {
                Ok(msg) => {
                    if !connected_once {
                        connected_once = true;
                        attempt = 0;
                    }
                    handle_server_msg(&shared, &events, msg);
                }
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    continue;
                }
                Err(e) => {
                    disconnected_reason = e.to_string();
                    break;
                }
            }
        }

        *shared.outbound.lock().unwrap() = None;
        let _ = read_stream.shutdown(std::net::Shutdown::Both);
        if let Ok(h) = writer_handle {
            let _ = h.join();
        }
        shared.fail_all_pending(&disconnected_reason);
        if shared.stop.load(Ordering::Relaxed) {
            break;
        }
        last_error = Some(disconnected_reason.clone());
        let _ = events.send(RemoteEvent::Disconnected(disconnected_reason));
        sleep_backoff(&shared.stop, attempt.max(1));
    }
}

fn handle_server_msg(shared: &Shared, events: &Sender<RemoteEvent>, msg: ServerMsg) {
    match msg {
        ServerMsg::Welcome {
            host_name,
            contract_match,
            server_contract,
            capabilities,
            effective_read_only,
            available_workers,
            ..
        } => {
            let welcome = RemoteWelcome {
                host_name,
                contract_match,
                server_contract,
                capabilities,
                effective_read_only,
                available_workers,
            };
            *shared.welcome.lock().unwrap() = Some(welcome.clone());
            let _ = events.send(RemoteEvent::Welcome(welcome));
        }
        ServerMsg::Snapshot(snap) => {
            let max_gen = snap
                .history
                .last()
                .map_or(snap.completed, |g| g.generation)
                .max(snap.completed);
            *shared.known_run.lock().unwrap() = (snap.run_id.clone(), max_gen);
            let _ = events.send(RemoteEvent::Snapshot(Box::new(RemoteSnapshot {
                state: snap.state,
                run_id: snap.run_id,
                config: snap.config,
                pending: snap.pending,
                completed: snap.completed,
                history_from: snap.history_from,
                history: snap.history,
                latest_generation: snap.latest_generation,
                scoring_generation: snap.scoring_generation,
                worker_snapshot: snap.worker_snapshot,
                host_cpu_percent: snap.host_cpu_percent,
                host_system: snap.host_system,
                latest_visit: snap.latest_visit,
                error: snap.error,
            })));
        }
        ServerMsg::StateChanged { state, error } => {
            let _ = events.send(RemoteEvent::StateChanged { state, error });
        }
        ServerMsg::Scoring {
            generation,
            config,
            worker_snapshot,
        } => {
            let _ = events.send(RemoteEvent::Scoring {
                generation,
                config,
                worker_snapshot: *worker_snapshot,
            });
        }
        ServerMsg::Status {
            worker_snapshot,
            host_cpu_percent,
            host_system,
            latest_visit,
        } => {
            let _ = events.send(RemoteEvent::Status {
                worker_snapshot: worker_snapshot.map(|w| *w),
                host_cpu_percent,
                host_system,
                latest_visit,
            });
        }
        ServerMsg::GenerationFinished { generation } => {
            {
                let mut known = shared.known_run.lock().unwrap();
                known.0 = Some(generation.run_id.clone());
                known.1 = generation.generation;
            }
            let _ = events.send(RemoteEvent::GenerationFinished(generation));
        }
        ServerMsg::PendingChanged { pending } => {
            let _ = events.send(RemoteEvent::PendingChanged(pending));
        }
        ServerMsg::Runs { runs } => {
            let _ = events.send(RemoteEvent::Runs(runs));
        }
        ServerMsg::Queue { snapshot } => {
            let _ = events.send(RemoteEvent::Queue(snapshot));
        }
        ServerMsg::Response {
            request_id,
            payload,
        } => {
            if let Some(tx) = shared.pending_rpcs.lock().unwrap().remove(&request_id) {
                let _ = tx.send(payload);
            }
        }
        ServerMsg::Pong => {}
    }
}

fn connect_address(address: &str) -> Result<TcpStream, String> {
    let addrs: Vec<SocketAddr> = address
        .to_socket_addrs()
        .map_err(|e| format!("Could not resolve '{address}': {e}"))?
        .collect();
    if addrs.is_empty() {
        return Err(format!("No addresses resolved for '{address}'"));
    }
    let mut last_err = None;
    for addr in addrs {
        match TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) {
            Ok(stream) => return Ok(stream),
            Err(err) => last_err = Some(err),
        }
    }
    Err(format!(
        "Could not connect to '{address}': {}",
        last_err
            .map(|e| e.to_string())
            .unwrap_or_else(|| "unknown error".into())
    ))
}

fn sleep_backoff(stop: &AtomicBool, attempt: u32) {
    let secs = match attempt {
        0..=1 => 1,
        2 => 2,
        _ => 5,
    };
    for _ in 0..(secs * 10) {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        thread::sleep(Duration::from_millis(100));
    }
}

// Keep `RemoteEditOutcome` referenced for callers importing from `client`.
#[allow(dead_code)]
fn _assert_edit_outcome(o: RemoteEditOutcome) -> EditOutcome {
    o.into()
}
