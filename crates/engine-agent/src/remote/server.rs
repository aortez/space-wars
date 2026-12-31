//! Headless TCP server hosting a live Clock duck `Trainer` (and/or a catalog
//! of watched background & saved runs) for multiple independent remote UI heads.
//!
//! Each connected client carries its own `subscribed_run`, so two attached
//! heads (for example, Garden's display and a workstation) can view completely
//! different runs simultaneously without interfering with one another.

use super::{
    catalog::{CatalogEntry, RunCatalog, classify_probe_state},
    discovery::{MdnsPublisher, default_host_name},
    queue::{
        QueueItem, QueueJobSpec, QueueJobStatus, QueueSnapshot, QueueStopConditions,
        evaluate_stop_reason, safe_slug,
    },
    wire::{
        ClientMsg, EditPatch, MAX_WIRE_HISTORY, PROTOCOL_VERSION, RemoteEditOutcome,
        RemoteRunState, ResponsePayload, RunCardSummary, RunSeedSource, ServerCapabilities,
        ServerMsg, SnapshotPayload, compact_wire_history, encode_frame, read_message,
    },
};
use crate::{
    duck_analysis::{self, ANALYSIS_CANCELLED, AnalysisConfig, AnalysisReport, AnalysisSuite},
    trainer::{
        EditOutcome, Generation, GenerationSummary, LatestVisit, Replay, Trainer, TrainerConfig,
        TrainerContract,
    },
    training_workers::{
        EpisodePool, HostSampler, SystemMetrics, WorkerConfig, WorkerControl, available_workers,
    },
};
use spacewars_ai::c3::C3Genome;
use std::{
    collections::{BTreeSet, HashMap, VecDeque},
    fs,
    io::{ErrorKind, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender, SyncSender, TrySendError},
    },
    thread::{self, JoinHandle},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const CLIENT_QUEUE_CAPACITY: usize = 64;
const LIVE_GENOME_CACHE_LIMIT: usize = 16;
const STATUS_TICK: Duration = Duration::from_secs(1);
const ACCEPT_POLL: Duration = Duration::from_millis(100);
const CLIENT_READ_TIMEOUT: Duration = Duration::from_millis(500);
const CLIENT_WRITE_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone)]
pub struct ServeOptions {
    pub bind: String,
    pub host_name: Option<String>,
    pub advertise_mdns: bool,
    pub read_only: bool,
}

impl Default for ServeOptions {
    fn default() -> Self {
        Self {
            bind: format!("0.0.0.0:{}", super::wire::DEFAULT_PORT),
            host_name: None,
            advertise_mdns: true,
            read_only: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ManagedServeOptions {
    pub root: PathBuf,
    /// Optional additional run directories or parent folders exposed in the
    /// Runs Dashboard alongside the managed run.
    pub watch_dirs: Vec<PathBuf>,
    pub serve: ServeOptions,
    pub auto_start: bool,
    pub default_config: TrainerConfig,
}

enum Outbound {
    Critical(Arc<Vec<u8>>),
    Droppable(Arc<Vec<u8>>),
    Close,
}

struct ClientSink {
    id: u64,
    tx: SyncSender<Outbound>,
    /// `None` tracks the server's managed run (or the first catalog run in watch mode).
    subscribed_run: Option<String>,
    /// Last completed generation pushed to this client when following an external catalog run.
    watched_completed: u32,
    watched_state: Option<RemoteRunState>,
    watched_pending: Option<(TrainerConfig, u32)>,
    read_only: bool,
    contract_match: bool,
}

#[derive(Clone)]
enum ResolvedTarget {
    Managed,
    Catalog(Box<CatalogEntry>),
    None,
}

struct HubState {
    has_managed_owner: bool,
    run_state: RemoteRunState,
    run_dir: Option<PathBuf>,
    managed_run_name: Option<String>,
    run_id: Option<String>,
    config: Option<TrainerConfig>,
    pending: Option<(TrainerConfig, u32)>,
    completed: u32,
    history: Vec<GenerationSummary>,
    latest_generation: Option<Arc<Generation>>,
    scoring_generation: Option<u32>,
    workers: Option<WorkerControl>,
    latest_visit_source: Option<LatestVisit>,
    last_live_replay: Option<Arc<Replay>>,
    live_genomes: VecDeque<(String, Arc<C3Genome>)>,
    host_cpu_percent: Option<f64>,
    host_system: SystemMetrics,
    error: Option<String>,
    catalog_entries: Vec<CatalogEntry>,
    last_cards_signature: Vec<RunCardSummary>,
    queue: QueueSnapshot,
    clients: Vec<ClientSink>,
}

impl HubState {
    fn new(has_managed_owner: bool, queue: QueueSnapshot) -> Self {
        Self {
            has_managed_owner,
            run_state: RemoteRunState::Idle,
            run_dir: None,
            managed_run_name: None,
            run_id: None,
            config: None,
            pending: None,
            completed: 0,
            history: Vec::new(),
            latest_generation: None,
            scoring_generation: None,
            workers: None,
            latest_visit_source: None,
            last_live_replay: None,
            live_genomes: VecDeque::new(),
            host_cpu_percent: None,
            host_system: SystemMetrics::default(),
            error: None,
            catalog_entries: Vec::new(),
            last_cards_signature: Vec::new(),
            queue,
            clients: Vec::new(),
        }
    }

    fn managed_name(&self) -> Option<&str> {
        self.managed_run_name.as_deref().or_else(|| {
            self.catalog_entries
                .iter()
                .find(|e| e.is_managed)
                .map(|e| e.name.as_str())
        })
    }

    fn resolve_target(&self, subscribed_run: Option<&str>) -> ResolvedTarget {
        match subscribed_run {
            None => {
                if self.has_managed_owner {
                    ResolvedTarget::Managed
                } else if let Some(first) = self.catalog_entries.first() {
                    ResolvedTarget::Catalog(Box::new(first.clone()))
                } else {
                    ResolvedTarget::None
                }
            }
            Some(name) => {
                if self.has_managed_owner && self.managed_name() == Some(name) {
                    ResolvedTarget::Managed
                } else if let Some(entry) = self.catalog_entries.iter().find(|e| e.name == name) {
                    ResolvedTarget::Catalog(Box::new(entry.clone()))
                } else if self.has_managed_owner {
                    ResolvedTarget::Managed
                } else if let Some(first) = self.catalog_entries.first() {
                    ResolvedTarget::Catalog(Box::new(first.clone()))
                } else {
                    ResolvedTarget::None
                }
            }
        }
    }

    fn active_run_name_for(&self, subscribed_run: Option<&str>) -> Option<String> {
        match self.resolve_target(subscribed_run) {
            ResolvedTarget::Managed => self.managed_name().map(str::to_string),
            ResolvedTarget::Catalog(entry) => Some(entry.name),
            ResolvedTarget::None => None,
        }
    }

    fn personalized_runs(&self, subscribed_run: Option<&str>) -> Vec<RunCardSummary> {
        let active = self.active_run_name_for(subscribed_run);
        self.catalog_entries
            .iter()
            .map(|e| {
                let mut card = e.card.clone();
                card.selected = active.as_deref() == Some(card.name.as_str());
                card
            })
            .collect()
    }

    fn cache_live_genome(&mut self, genome_id: &str, genome: Arc<C3Genome>) {
        if self.live_genomes.iter().any(|(id, _)| id == genome_id) {
            return;
        }
        if self.live_genomes.len() >= LIVE_GENOME_CACHE_LIMIT {
            self.live_genomes.pop_front();
        }
        self.live_genomes.push_back((genome_id.to_string(), genome));
    }

    fn cache_generation_genomes(&mut self, generation: &Generation) {
        for replay in [
            &generation.current,
            &generation.best,
            &generation.last_finished,
        ] {
            if let Some(genome) = replay.live_genome() {
                self.cache_live_genome(&replay.genome_id, genome);
            }
        }
    }

    fn find_live_genome(&self, genome_id: &str) -> Option<Arc<C3Genome>> {
        self.live_genomes
            .iter()
            .find(|(id, _)| id == genome_id)
            .map(|(_, g)| Arc::clone(g))
    }

    fn build_managed_snapshot(
        &self,
        known_run_id: Option<&str>,
        since_generation: u32,
    ) -> ServerMsg {
        let same_run = known_run_id.is_some() && known_run_id == self.run_id.as_deref();
        let (history_from, history) = if same_run && since_generation > 0 {
            let slice: Vec<GenerationSummary> = self
                .history
                .iter()
                .filter(|g| g.generation > since_generation)
                .cloned()
                .collect();
            (
                since_generation,
                compact_wire_history(&slice, MAX_WIRE_HISTORY),
            )
        } else {
            (0, compact_wire_history(&self.history, MAX_WIRE_HISTORY))
        };
        ServerMsg::Snapshot(Box::new(SnapshotPayload {
            state: self.run_state,
            run_id: self.run_id.clone(),
            config: self.config.clone(),
            pending: self.pending.clone(),
            completed: self.completed,
            history_from,
            history,
            latest_generation: self
                .latest_generation
                .as_ref()
                .map(|g| Box::new((**g).clone())),
            scoring_generation: self.scoring_generation,
            worker_snapshot: self.workers.as_ref().map(WorkerControl::snapshot),
            host_cpu_percent: self.host_cpu_percent,
            host_system: self.host_system,
            latest_visit: self
                .last_live_replay
                .as_ref()
                .map(|r| Box::new((**r).clone())),
            error: self.error.clone(),
        }))
    }

    /// Broadcasts `message` only to clients currently subscribed to the managed run.
    fn broadcast_managed(&mut self, message: &ServerMsg, droppable: bool) {
        let Ok(frame) = encode_frame(message) else {
            return;
        };
        let frame = Arc::new(frame);
        let managed_name = self.managed_name().map(str::to_string);
        let has_managed = self.has_managed_owner;
        self.clients.retain(|client| {
            let follows_managed = match client.subscribed_run.as_deref() {
                None => has_managed,
                Some(name) => has_managed && managed_name.as_deref() == Some(name),
            };
            if !follows_managed {
                return true;
            }
            let item = if droppable {
                Outbound::Droppable(Arc::clone(&frame))
            } else {
                Outbound::Critical(Arc::clone(&frame))
            };
            match client.tx.try_send(item) {
                Ok(()) => true,
                Err(TrySendError::Full(_)) if droppable => true,
                Err(_) => false,
            }
        });
    }

    /// Broadcasts host-level status (CPU/thermal health) to clients viewing non-managed runs.
    fn broadcast_host_status_to_external(&mut self, message: &ServerMsg) {
        let Ok(frame) = encode_frame(message) else {
            return;
        };
        let frame = Arc::new(frame);
        let managed_name = self.managed_name().map(str::to_string);
        let has_managed = self.has_managed_owner;
        self.clients.retain(|client| {
            let follows_managed = match client.subscribed_run.as_deref() {
                None => has_managed,
                Some(name) => has_managed && managed_name.as_deref() == Some(name),
            };
            if follows_managed {
                return true;
            }
            match client.tx.try_send(Outbound::Droppable(Arc::clone(&frame))) {
                Ok(()) | Err(TrySendError::Full(_)) => true,
                Err(_) => false,
            }
        });
    }

    /// Broadcasts a critical host-wide update (such as `ServerMsg::Queue`) to
    /// every connected client regardless of which run it is viewing.
    fn broadcast_all(&mut self, message: &ServerMsg) {
        let Ok(frame) = encode_frame(message) else {
            return;
        };
        let frame = Arc::new(frame);
        self.clients.retain(|client| {
            client
                .tx
                .try_send(Outbound::Critical(Arc::clone(&frame)))
                .is_ok()
        });
    }
}

const TARGET_NONE: u64 = 0;
const TARGET_UNQUEUED: u64 = u64::MAX;

fn encode_queue_target(qid: Option<u64>) -> u64 {
    qid.unwrap_or(TARGET_UNQUEUED)
}

fn take_matching_target(atom: &AtomicU64, active_qid: Option<u64>) -> bool {
    let expected = encode_queue_target(active_qid);
    atom.compare_exchange(expected, TARGET_NONE, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
}

fn clear_matching_target(atom: &AtomicU64, expected_qid: Option<u64>) {
    let expected = encode_queue_target(expected_qid);
    let _ = atom.compare_exchange(expected, TARGET_NONE, Ordering::AcqRel, Ordering::Acquire);
}

fn canonical_or_owned(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

enum OwnerCmd {
    Start {
        config: TrainerConfig,
        seed_source: Option<RunSeedSource>,
        seeds: Vec<C3Genome>,
        stop: QueueStopConditions,
        auto_analyze: bool,
        reply: Sender<Result<(), String>>,
    },
    Pause {
        expected_queue_id: Option<u64>,
        reply: Sender<Result<(), String>>,
    },
    Resume {
        reply: Sender<Result<(), String>>,
    },
    Stop {
        expected_queue_id: Option<u64>,
        reply: Sender<Result<(), String>>,
    },
    QueueWake,
    QueueSkip {
        expected_queue_id: Option<u64>,
    },
    QueueCheckYield,
    Shutdown,
}

#[derive(Default)]
struct AttachedGate {
    pause_requested: bool,
    stop_requested: bool,
    paused: bool,
}

pub(super) struct RemoteHub {
    pub(super) host_name: String,
    managed_capabilities: ServerCapabilities,
    server_read_only: bool,
    watch_paths: Vec<PathBuf>,
    queue_root: Option<PathBuf>,
    pub(super) stop: Arc<AtomicBool>,
    skip_target_queue_id: AtomicU64,
    stop_target_queue_id: AtomicU64,
    pause_target_queue_id: AtomicU64,
    abort_generation_requested: AtomicBool,
    next_client_id: AtomicU64,
    state: Mutex<HubState>,
    owner_tx: Mutex<Option<Sender<OwnerCmd>>>,
    attached_gate: Mutex<AttachedGate>,
    attached_cv: Condvar,
    insights_cancels: Mutex<HashMap<(u64, u64), Arc<AtomicBool>>>,
}

impl RemoteHub {
    pub(super) fn new_watcher(
        host_name: String,
        server_read_only: bool,
        watch_paths: Vec<PathBuf>,
    ) -> Arc<Self> {
        let hub = Arc::new(Self {
            host_name,
            managed_capabilities: ServerCapabilities {
                can_start_run: false,
                can_control_lifecycle: false,
                can_edit: true,
                can_queue: false,
            },
            server_read_only,
            watch_paths,
            queue_root: None,
            stop: Arc::new(AtomicBool::new(false)),
            skip_target_queue_id: AtomicU64::new(TARGET_NONE),
            stop_target_queue_id: AtomicU64::new(TARGET_NONE),
            pause_target_queue_id: AtomicU64::new(TARGET_NONE),
            abort_generation_requested: AtomicBool::new(false),
            next_client_id: AtomicU64::new(1),
            state: Mutex::new(HubState::new(false, QueueSnapshot::default())),
            owner_tx: Mutex::new(None),
            attached_gate: Mutex::new(AttachedGate::default()),
            attached_cv: Condvar::new(),
            insights_cancels: Mutex::new(HashMap::new()),
        });
        let mut catalog = RunCatalog::new();
        hub.refresh_catalog(&mut catalog);
        hub
    }

    fn new_managed(
        host_name: String,
        capabilities: ServerCapabilities,
        server_read_only: bool,
        watch_paths: Vec<PathBuf>,
        queue_root: Option<PathBuf>,
        owner_tx: Option<Sender<OwnerCmd>>,
    ) -> Arc<Self> {
        let queue = queue_root
            .as_deref()
            .map(QueueSnapshot::load)
            .unwrap_or_default();
        Arc::new(Self {
            host_name,
            managed_capabilities: capabilities,
            server_read_only,
            watch_paths,
            queue_root,
            stop: Arc::new(AtomicBool::new(false)),
            skip_target_queue_id: AtomicU64::new(TARGET_NONE),
            stop_target_queue_id: AtomicU64::new(TARGET_NONE),
            pause_target_queue_id: AtomicU64::new(TARGET_NONE),
            abort_generation_requested: AtomicBool::new(false),
            next_client_id: AtomicU64::new(1),
            state: Mutex::new(HubState::new(true, queue)),
            owner_tx: Mutex::new(owner_tx),
            attached_gate: Mutex::new(AttachedGate::default()),
            attached_cv: Condvar::new(),
            insights_cancels: Mutex::new(HashMap::new()),
        })
    }

    fn queue_snapshot(&self) -> QueueSnapshot {
        self.state.lock().unwrap().queue.clone()
    }

    fn mutate_queue<T>(
        &self,
        f: impl FnOnce(&mut QueueSnapshot) -> Result<T, String>,
    ) -> Result<(T, QueueSnapshot), String> {
        let Some(root) = &self.queue_root else {
            return Err("Training queue is only available on a managed server".into());
        };
        let mut state = self.state.lock().unwrap();
        let mut draft = state.queue.clone();
        let result = f(&mut draft)?;
        draft.save(root)?;
        state.queue = draft.clone();
        state.broadcast_all(&ServerMsg::Queue {
            snapshot: draft.clone(),
        });
        Ok((result, draft))
    }

    fn notify_owner(&self, cmd: OwnerCmd) {
        if let Some(tx) = self.owner_tx.lock().unwrap().clone() {
            let _ = tx.send(cmd);
        }
    }

    fn wake_workers(&self) {
        if let Some(workers) = self.state.lock().unwrap().workers.clone() {
            workers.wake();
        }
    }

    fn clear_abort_if_not_switching(&self, snap: &QueueSnapshot) {
        if !snap.is_yielding()
            && !snap.is_slice_due()
            && self.skip_target_queue_id.load(Ordering::Acquire) == TARGET_NONE
        {
            self.abort_generation_requested
                .store(false, Ordering::Release);
        }
    }

    fn on_generation_aborted(&self) {
        let mut state = self.state.lock().unwrap();
        state.scoring_generation = None;
        state.workers = None;
        state.latest_visit_source = None;
    }

    fn capabilities_for_target(
        &self,
        target: &ResolvedTarget,
        client_read_only: bool,
    ) -> ServerCapabilities {
        if self.server_read_only || client_read_only {
            return ServerCapabilities {
                can_start_run: false,
                can_control_lifecycle: false,
                can_edit: false,
                can_queue: false,
            };
        }
        match target {
            ResolvedTarget::Managed => self.managed_capabilities,
            ResolvedTarget::Catalog(entry) => ServerCapabilities {
                can_start_run: false,
                can_control_lifecycle: false,
                can_edit: entry.probe.is_live,
                can_queue: self.managed_capabilities.can_queue,
            },
            ResolvedTarget::None => ServerCapabilities {
                can_start_run: self.managed_capabilities.can_start_run,
                can_control_lifecycle: false,
                can_edit: false,
                can_queue: self.managed_capabilities.can_queue,
            },
        }
    }

    fn welcome_msg(
        &self,
        target: &ResolvedTarget,
        contract_match: bool,
        client_read_only: bool,
    ) -> ServerMsg {
        ServerMsg::Welcome {
            protocol: PROTOCOL_VERSION,
            host_name: self.host_name.clone(),
            contract_match,
            server_contract: Trainer::current_contract(),
            capabilities: self.capabilities_for_target(target, client_read_only),
            effective_read_only: self.server_read_only || client_read_only,
            available_workers: available_workers(),
        }
    }

    fn set_loaded_trainer(&self, trainer: &Trainer, state: RemoteRunState) -> Result<(), String> {
        let history = trainer.history()?;
        self.apply_loaded_trainer(trainer, history, state);
        Ok(())
    }

    fn apply_loaded_trainer(
        &self,
        trainer: &Trainer,
        history: Vec<GenerationSummary>,
        state: RemoteRunState,
    ) {
        let new_dir = trainer.directory().to_path_buf();
        let new_canon = canonical_or_owned(&new_dir);
        let mut hub = self.state.lock().unwrap();

        let prev_name = hub.managed_name().map(str::to_string);
        let new_name = hub
            .catalog_entries
            .iter()
            .find(|e| canonical_or_owned(&e.dir) == new_canon)
            .map(|e| e.name.clone())
            .unwrap_or_else(|| {
                new_dir
                    .file_name()
                    .and_then(|s| s.to_str())
                    .filter(|s| !s.is_empty())
                    .unwrap_or("run")
                    .to_string()
            });
        let run_changed = prev_name.as_deref() != Some(new_name.as_str());

        // Capture a coherent snapshot for any client pinned to the departing managed
        // run before overwriting HubState with the incoming managed trainer.
        let departed_state = if matches!(
            hub.run_state,
            RemoteRunState::Running | RemoteRunState::Pausing | RemoteRunState::Stopping
        ) {
            RemoteRunState::Paused
        } else {
            hub.run_state
        };
        let departed_completed = hub.completed;
        let departed_pending = hub.pending.clone();
        let departed_snapshot = if run_changed && prev_name.is_some() {
            let prev_state_saved = hub.run_state;
            let prev_scoring_saved = hub.scoring_generation;
            let prev_workers_saved = hub.workers.take();
            let prev_visit_saved = hub.last_live_replay.take();
            hub.run_state = departed_state;
            hub.scoring_generation = None;
            let snap = hub.build_managed_snapshot(None, 0);
            hub.run_state = prev_state_saved;
            hub.scoring_generation = prev_scoring_saved;
            hub.workers = prev_workers_saved;
            hub.last_live_replay = prev_visit_saved;
            Some(snap)
        } else {
            None
        };

        hub.run_state = state;
        hub.run_dir = Some(new_dir);
        hub.managed_run_name = Some(new_name.clone());
        hub.run_id = Some(trainer.run_id().to_string());
        hub.config = Some(trainer.config().clone());
        hub.pending = trainer.pending().cloned().zip(trainer.pending_generation());
        hub.completed = trainer.completed();
        hub.history = history;
        hub.latest_generation = trainer.latest().cloned().map(Arc::new);
        if let Some(latest) = hub.latest_generation.clone() {
            hub.cache_generation_genomes(&latest);
        }
        hub.scoring_generation = None;
        hub.workers = None;
        hub.latest_visit_source = None;
        hub.last_live_replay = None;
        hub.error = None;

        // Synchronize catalog managed flags immediately so routing and Runs cards
        // never lag behind `set_loaded_trainer()` until the next catalog tick.
        for entry in &mut hub.catalog_entries {
            let is_m = canonical_or_owned(&entry.dir) == new_canon;
            entry.is_managed = is_m;
            entry.card.is_managed = is_m;
            if is_m {
                entry.card.state = state;
                entry.card.is_live = matches!(
                    state,
                    RemoteRunState::Running | RemoteRunState::Pausing | RemoteRunState::Stopping
                );
            } else if entry.card.is_live
                || matches!(
                    entry.card.state,
                    RemoteRunState::Running | RemoteRunState::Pausing | RemoteRunState::Stopping
                )
            {
                entry.card.state = departed_state;
                entry.card.is_live = false;
            }
        }
        if run_changed {
            hub.last_cards_signature = hub.catalog_entries.iter().map(|e| e.card.clone()).collect();
        }

        let new_snapshot = hub.build_managed_snapshot(None, 0);
        let departed_entry = prev_name
            .as_deref()
            .and_then(|pn| hub.catalog_entries.iter().find(|e| e.name == pn).cloned());
        let catalog_snapshot = hub.catalog_entries.clone();
        let has_managed = hub.has_managed_owner;

        let mut clients = std::mem::take(&mut hub.clients);
        clients.retain_mut(|client| {
            let sub = client.subscribed_run.as_deref();
            let now_managed = match sub {
                None => has_managed,
                Some(name) => has_managed && name == new_name,
            };
            let was_pinned_departed = run_changed && sub.is_some() && sub == prev_name.as_deref();
            let was_pinned_entered = run_changed && sub == Some(new_name.as_str());

            if now_managed {
                if was_pinned_entered {
                    let welcome = self.welcome_msg(
                        &ResolvedTarget::Managed,
                        client.contract_match,
                        client.read_only,
                    );
                    if !send_critical(&client.tx, &welcome) {
                        return false;
                    }
                }
                if !send_critical(&client.tx, &new_snapshot) {
                    return false;
                }
                if run_changed && !catalog_snapshot.is_empty() {
                    let runs: Vec<RunCardSummary> = catalog_snapshot
                        .iter()
                        .map(|e| {
                            let mut card = e.card.clone();
                            card.selected = card.name == new_name;
                            card
                        })
                        .collect();
                    if !send_critical(&client.tx, &ServerMsg::Runs { runs }) {
                        return false;
                    }
                }
                true
            } else if was_pinned_departed {
                client.watched_completed = departed_completed;
                client.watched_state = Some(departed_state);
                client.watched_pending = departed_pending.clone();
                let target = departed_entry.as_ref().map_or(ResolvedTarget::None, |e| {
                    ResolvedTarget::Catalog(Box::new(e.clone()))
                });
                let welcome = self.welcome_msg(&target, client.contract_match, client.read_only);
                if !send_critical(&client.tx, &welcome) {
                    return false;
                }
                if let Some(ref dep_snap) = departed_snapshot
                    && !send_critical(&client.tx, dep_snap)
                {
                    return false;
                }
                if !catalog_snapshot.is_empty() {
                    let selected_name = prev_name.as_deref();
                    let runs: Vec<RunCardSummary> = catalog_snapshot
                        .iter()
                        .map(|e| {
                            let mut card = e.card.clone();
                            card.selected = selected_name == Some(card.name.as_str());
                            card
                        })
                        .collect();
                    if !send_critical(&client.tx, &ServerMsg::Runs { runs }) {
                        return false;
                    }
                }
                true
            } else {
                true
            }
        });
        hub.clients = clients;
    }

    fn on_scoring(
        &self,
        generation: u32,
        config: TrainerConfig,
        workers: WorkerControl,
        visits: LatestVisit,
    ) {
        let snap = workers.snapshot();
        let mut hub = self.state.lock().unwrap();
        if !matches!(
            hub.run_state,
            RemoteRunState::Pausing | RemoteRunState::Stopping
        ) {
            hub.run_state = RemoteRunState::Running;
        }
        hub.config = Some(config.clone());
        if hub.pending.as_ref().is_some_and(|(_, g)| *g <= generation) {
            hub.pending = None;
        }
        hub.scoring_generation = Some(generation);
        hub.workers = Some(workers);
        hub.latest_visit_source = Some(visits);
        hub.error = None;
        hub.broadcast_managed(
            &ServerMsg::Scoring {
                generation,
                config,
                worker_snapshot: Box::new(snap),
            },
            false,
        );
    }

    fn on_finished(&self, generation: &Generation) {
        let mut hub = self.state.lock().unwrap();
        hub.completed = generation.generation;
        hub.config = Some(generation.config.clone());
        if hub
            .pending
            .as_ref()
            .is_some_and(|(_, g)| *g <= generation.generation)
        {
            hub.pending = None;
        }
        if hub
            .history
            .last()
            .is_none_or(|last| last.generation < generation.generation)
        {
            hub.history.push(generation.summary().clone());
        }
        hub.cache_generation_genomes(generation);
        hub.latest_generation = Some(Arc::new(generation.clone()));
        hub.scoring_generation = None;
        hub.latest_visit_source = None;
        hub.broadcast_managed(
            &ServerMsg::GenerationFinished {
                generation: Box::new(generation.clone()),
            },
            false,
        );
    }

    fn set_state(&self, state: RemoteRunState, error: Option<String>, clear_workers: bool) {
        let mut hub = self.state.lock().unwrap();
        hub.run_state = state;
        hub.error = error.clone();
        if clear_workers {
            hub.workers = None;
            hub.scoring_generation = None;
            hub.latest_visit_source = None;
        }
        hub.broadcast_managed(&ServerMsg::StateChanged { state, error }, false);
    }

    /// Scans the unified run catalog, updates per-client watched run streams
    /// lazily (only reading disk replays for external runs that at least one
    /// client is actively watching), and pushes updated `Runs` cards.
    fn refresh_catalog(&self, catalog: &mut RunCatalog) {
        let (managed_dir, managed_state) = {
            let hub = self.state.lock().unwrap();
            (
                hub.has_managed_owner.then(|| hub.run_dir.clone()).flatten(),
                hub.has_managed_owner.then_some(hub.run_state),
            )
        };
        if managed_dir.is_none() && self.watch_paths.is_empty() {
            return;
        }
        let mut entries = catalog.scan(managed_dir.as_deref(), managed_state, &self.watch_paths);

        // Determine which external catalog runs currently have subscribers needing live updates.
        let mut external_updates: Vec<(String, PathBuf)> = Vec::new();
        let runs_changed;
        {
            let mut hub = self.state.lock().unwrap();
            // If the owner swapped `hub.run_dir` while `catalog.scan` was reading disk,
            // reconcile managed flags against the live `hub.run_dir` so stale scan
            // results never revert managed identity.
            if hub.has_managed_owner {
                if let Some(live_dir) = hub.run_dir.clone() {
                    let live_canon = canonical_or_owned(&live_dir);
                    let live_state = hub.run_state;
                    let mut matched_name = None;
                    for entry in &mut entries {
                        let is_m = canonical_or_owned(&entry.dir) == live_canon;
                        entry.is_managed = is_m;
                        entry.card.is_managed = is_m;
                        if is_m {
                            entry.card.state = live_state;
                            entry.card.is_live = matches!(
                                live_state,
                                RemoteRunState::Running
                                    | RemoteRunState::Pausing
                                    | RemoteRunState::Stopping
                            );
                            matched_name = Some(entry.name.clone());
                        }
                    }
                    if let Some(name) = matched_name {
                        hub.managed_run_name = Some(name);
                    }
                } else {
                    for entry in &mut entries {
                        entry.is_managed = false;
                        entry.card.is_managed = false;
                    }
                }
            }
            let new_sig: Vec<RunCardSummary> = entries.iter().map(|e| e.card.clone()).collect();
            runs_changed = hub.last_cards_signature != new_sig;
            hub.catalog_entries = entries;
            if runs_changed {
                hub.last_cards_signature = new_sig;
            }
            for client in &hub.clients {
                if let ResolvedTarget::Catalog(entry) =
                    hub.resolve_target(client.subscribed_run.as_deref())
                {
                    let needs_gen = entry.probe.completed > client.watched_completed;
                    let st = classify_probe_state(&entry.probe);
                    let needs_meta = client.watched_state != Some(st)
                        || client.watched_pending != entry.probe.pending;
                    if (needs_gen || needs_meta)
                        && !external_updates.iter().any(|(n, _)| *n == entry.name)
                    {
                        external_updates.push((entry.name, entry.dir));
                    }
                }
            }
        }

        // Load newly completed generations outside the lock.
        type LoadedExternal = (
            crate::trainer::WatchedRunState,
            Vec<GenerationSummary>,
            Option<Generation>,
        );
        let mut loaded: HashMap<String, LoadedExternal> = HashMap::new();
        for (name, dir) in external_updates {
            if let Ok((probe, hist, latest)) = Trainer::read_watched_state(&dir) {
                loaded.insert(name, (probe, hist, latest));
            }
        }

        let mut hub = self.state.lock().unwrap();
        let host_cpu = hub.host_cpu_percent;
        let host_sys = hub.host_system;
        let snapshot_entries = hub.catalog_entries.clone();
        let has_managed = hub.has_managed_owner;
        let managed_name = hub.managed_name().map(str::to_string);
        let resolve_for = |sub: Option<&str>| -> ResolvedTarget {
            match sub {
                None => {
                    if has_managed {
                        ResolvedTarget::Managed
                    } else {
                        snapshot_entries
                            .first()
                            .cloned()
                            .map_or(ResolvedTarget::None, |e| {
                                ResolvedTarget::Catalog(Box::new(e))
                            })
                    }
                }
                Some(name) => {
                    if has_managed && managed_name.as_deref() == Some(name) {
                        ResolvedTarget::Managed
                    } else if let Some(entry) = snapshot_entries.iter().find(|e| e.name == name) {
                        ResolvedTarget::Catalog(Box::new(entry.clone()))
                    } else if has_managed {
                        ResolvedTarget::Managed
                    } else {
                        snapshot_entries
                            .first()
                            .cloned()
                            .map_or(ResolvedTarget::None, |e| {
                                ResolvedTarget::Catalog(Box::new(e))
                            })
                    }
                }
            }
        };

        for client in &mut hub.clients {
            if let ResolvedTarget::Catalog(entry) = resolve_for(client.subscribed_run.as_deref())
                && let Some((probe, hist, latest)) = loaded.get(&entry.name)
            {
                let next_state = classify_probe_state(probe);
                if probe.completed > client.watched_completed {
                    if probe.completed == client.watched_completed.saturating_add(1)
                        && let Some(gen_rec) = latest
                    {
                        client.watched_completed = gen_rec.generation;
                        let _ = send_critical(
                            &client.tx,
                            &ServerMsg::GenerationFinished {
                                generation: Box::new(gen_rec.clone()),
                            },
                        );
                    } else {
                        let since = client.watched_completed;
                        let slice: Vec<GenerationSummary> = hist
                            .iter()
                            .filter(|s| s.generation > since)
                            .cloned()
                            .collect();
                        let slice = compact_wire_history(&slice, MAX_WIRE_HISTORY);
                        client.watched_completed = probe.completed;
                        let _ = send_critical(
                            &client.tx,
                            &ServerMsg::Snapshot(Box::new(SnapshotPayload {
                                state: next_state,
                                run_id: Some(probe.run_id.clone()),
                                config: Some(probe.config.clone()),
                                pending: probe.pending.clone(),
                                completed: probe.completed,
                                history_from: since,
                                history: slice,
                                latest_generation: latest.clone().map(Box::new),
                                scoring_generation: probe.active_generation,
                                worker_snapshot: None,
                                host_cpu_percent: host_cpu,
                                host_system: host_sys,
                                latest_visit: None,
                                error: None,
                            })),
                        );
                    }
                }
                if client.watched_pending != probe.pending {
                    client.watched_pending = probe.pending.clone();
                    let _ = send_critical(
                        &client.tx,
                        &ServerMsg::PendingChanged {
                            pending: probe.pending.clone(),
                        },
                    );
                }
                if client.watched_state != Some(next_state) {
                    client.watched_state = Some(next_state);
                    let _ = send_critical(
                        &client.tx,
                        &ServerMsg::StateChanged {
                            state: next_state,
                            error: None,
                        },
                    );
                    let _ = send_critical(
                        &client.tx,
                        &self.welcome_msg(
                            &ResolvedTarget::Catalog(entry.clone()),
                            client.contract_match,
                            client.read_only,
                        ),
                    );
                }
            }
            if runs_changed {
                let active_name = match resolve_for(client.subscribed_run.as_deref()) {
                    ResolvedTarget::Managed => managed_name.clone(),
                    ResolvedTarget::Catalog(e) => Some(e.name),
                    ResolvedTarget::None => None,
                };
                let runs: Vec<RunCardSummary> = snapshot_entries
                    .iter()
                    .map(|e| {
                        let mut c = e.card.clone();
                        c.selected = active_name.as_deref() == Some(c.name.as_str());
                        c
                    })
                    .collect();
                let _ = send_critical(&client.tx, &ServerMsg::Runs { runs });
            }
        }
    }

    fn tick_status(&self, sampler: &mut HostSampler, catalog: &mut RunCatalog) {
        self.refresh_catalog(catalog);
        let (cpu_pct, sys) = sampler.sample();
        let mut hub = self.state.lock().unwrap();
        hub.host_cpu_percent = cpu_pct;
        hub.host_system = sys;
        let latest_visit = hub.latest_visit_source.as_ref().and_then(LatestVisit::take);
        if let Some(ref replay) = latest_visit {
            if let Some(genome) = replay.live_genome() {
                hub.cache_live_genome(&replay.genome_id, genome);
            }
            hub.last_live_replay = Some(Arc::clone(replay));
        }
        if hub.clients.is_empty() {
            return;
        }
        let worker_snapshot = hub.workers.as_ref().map(|w| Box::new(w.snapshot()));
        let managed_msg = ServerMsg::Status {
            worker_snapshot,
            host_cpu_percent: cpu_pct,
            host_system: sys,
            latest_visit: latest_visit.map(|r| Box::new((*r).clone())),
        };
        hub.broadcast_managed(&managed_msg, true);
        let ext_msg = ServerMsg::Status {
            worker_snapshot: None,
            host_cpu_percent: cpu_pct,
            host_system: sys,
            latest_visit: None,
        };
        hub.broadcast_host_status_to_external(&ext_msg);
    }

    fn unregister_client(&self, id: u64) {
        self.state.lock().unwrap().clients.retain(|c| c.id != id);
        let mut cancels = self.insights_cancels.lock().unwrap();
        cancels.retain(|(cid, _), flag| {
            if *cid == id {
                flag.store(true, Ordering::Relaxed);
                false
            } else {
                true
            }
        });
    }

    fn close_all_clients(&self) {
        let mut hub = self.state.lock().unwrap();
        for client in hub.clients.drain(..) {
            let _ = client.tx.try_send(Outbound::Close);
        }
        for flag in self.insights_cancels.lock().unwrap().values() {
            flag.store(true, Ordering::Relaxed);
        }
    }

    fn client_target_and_dir(&self, client_id: u64) -> (ResolvedTarget, Option<PathBuf>) {
        let hub = self.state.lock().unwrap();
        let sub = hub
            .clients
            .iter()
            .find(|c| c.id == client_id)
            .and_then(|c| c.subscribed_run.as_deref());
        let target = hub.resolve_target(sub);
        let dir = match &target {
            ResolvedTarget::Managed => hub.run_dir.clone(),
            ResolvedTarget::Catalog(entry) => Some(entry.dir.clone()),
            ResolvedTarget::None => None,
        };
        (target, dir)
    }

    fn resolve_named_run_dir(&self, run_name: &str) -> Option<(PathBuf, bool)> {
        let hub = self.state.lock().unwrap();
        if let Some(entry) = hub.catalog_entries.iter().find(|e| e.name == run_name) {
            return Some((entry.dir.clone(), entry.is_managed && hub.has_managed_owner));
        }
        if hub.has_managed_owner
            && let Some(dir) = &hub.run_dir
            && dir.file_name().and_then(|s| s.to_str()) == Some(run_name)
        {
            return Some((dir.clone(), true));
        }
        None
    }

    fn build_snapshot_for_target(
        &self,
        target: &ResolvedTarget,
        known_run_id: Option<&str>,
        since_generation: u32,
    ) -> (
        ServerMsg,
        u32,
        Option<RemoteRunState>,
        Option<(TrainerConfig, u32)>,
    ) {
        match target {
            ResolvedTarget::Managed => {
                let hub = self.state.lock().unwrap();
                let snap = hub.build_managed_snapshot(known_run_id, since_generation);
                (
                    snap,
                    hub.completed,
                    Some(hub.run_state),
                    hub.pending.clone(),
                )
            }
            ResolvedTarget::Catalog(entry) => {
                let (cpu, sys) = {
                    let hub = self.state.lock().unwrap();
                    (hub.host_cpu_percent, hub.host_system)
                };
                match Trainer::read_watched_state(&entry.dir) {
                    Ok((probe, history, latest)) => {
                        let st = classify_probe_state(&probe);
                        let same_run =
                            known_run_id.is_some() && known_run_id == Some(probe.run_id.as_str());
                        let (history_from, slice) = if same_run && since_generation > 0 {
                            let filtered: Vec<GenerationSummary> = history
                                .into_iter()
                                .filter(|g| g.generation > since_generation)
                                .collect();
                            (
                                since_generation,
                                compact_wire_history(&filtered, MAX_WIRE_HISTORY),
                            )
                        } else {
                            (0, compact_wire_history(&history, MAX_WIRE_HISTORY))
                        };
                        let completed = probe.completed;
                        let pending = probe.pending.clone();
                        let snap = ServerMsg::Snapshot(Box::new(SnapshotPayload {
                            state: st,
                            run_id: Some(probe.run_id),
                            config: Some(probe.config),
                            pending: probe.pending,
                            completed,
                            history_from,
                            history: slice,
                            latest_generation: latest.map(Box::new),
                            scoring_generation: probe.active_generation,
                            worker_snapshot: None,
                            host_cpu_percent: cpu,
                            host_system: sys,
                            latest_visit: None,
                            error: None,
                        }));
                        (snap, completed, Some(st), pending)
                    }
                    Err(err) => {
                        let snap = ServerMsg::Snapshot(Box::new(SnapshotPayload {
                            state: RemoteRunState::Failed,
                            run_id: Some(entry.probe.run_id.clone()),
                            config: Some(entry.probe.config.clone()),
                            pending: None,
                            completed: entry.probe.completed,
                            history_from: 0,
                            history: Vec::new(),
                            latest_generation: None,
                            scoring_generation: None,
                            worker_snapshot: None,
                            host_cpu_percent: cpu,
                            host_system: sys,
                            latest_visit: None,
                            error: Some(err),
                        }));
                        (snap, 0, Some(RemoteRunState::Failed), None)
                    }
                }
            }
            ResolvedTarget::None => {
                let (cpu, sys, err) = {
                    let hub = self.state.lock().unwrap();
                    (
                        hub.host_cpu_percent,
                        hub.host_system,
                        if hub.has_managed_owner {
                            hub.error.clone()
                        } else {
                            Some("No Clock duck runs found in watched directory yet".into())
                        },
                    )
                };
                let snap = ServerMsg::Snapshot(Box::new(SnapshotPayload {
                    state: RemoteRunState::Idle,
                    run_id: None,
                    config: None,
                    pending: None,
                    completed: 0,
                    history_from: 0,
                    history: Vec::new(),
                    latest_generation: None,
                    scoring_generation: None,
                    worker_snapshot: None,
                    host_cpu_percent: cpu,
                    host_system: sys,
                    latest_visit: None,
                    error: err,
                }));
                (snap, 0, Some(RemoteRunState::Idle), None)
            }
        }
    }

    fn handle_select_run(
        &self,
        client_id: u64,
        name: String,
        tx: &SyncSender<Outbound>,
    ) -> ResponsePayload {
        let (target, contract_match, client_read_only, runs) = {
            let mut hub = self.state.lock().unwrap();
            let Some(_chosen) = hub.catalog_entries.iter().find(|e| e.name == name).cloned() else {
                return ResponsePayload::Error {
                    message: format!("Run '{name}' not found in catalog"),
                };
            };
            let is_managed_target =
                hub.has_managed_owner && hub.managed_name() == Some(name.as_str());
            let Some(client) = hub.clients.iter_mut().find(|c| c.id == client_id) else {
                return ResponsePayload::Error {
                    message: "Client session closed".into(),
                };
            };
            client.subscribed_run = if is_managed_target {
                None
            } else {
                Some(name.clone())
            };
            let contract_match = client.contract_match;
            let ro = client.read_only;
            let sub_ref = client.subscribed_run.clone();
            let target = hub.resolve_target(sub_ref.as_deref());
            let runs = hub.personalized_runs(sub_ref.as_deref());
            (target, contract_match, ro, runs)
        };

        let (snapshot, completed, st, pending) = self.build_snapshot_for_target(&target, None, 0);
        {
            let mut hub = self.state.lock().unwrap();
            if let Some(client) = hub.clients.iter_mut().find(|c| c.id == client_id) {
                client.watched_completed = completed;
                client.watched_state = st;
                client.watched_pending = pending;
            }
        }
        let welcome = self.welcome_msg(&target, contract_match, client_read_only);
        let _ = send_critical(tx, &welcome);
        let _ = send_critical(tx, &snapshot);
        if !runs.is_empty() {
            let _ = send_critical(tx, &ServerMsg::Runs { runs });
        }
        ResponsePayload::Ok
    }

    fn handle_get_run_history(&self, run_name: &str) -> ResponsePayload {
        let Some((dir, is_managed)) = self.resolve_named_run_dir(run_name) else {
            return ResponsePayload::Error {
                message: format!("Run '{run_name}' not found"),
            };
        };
        if is_managed {
            let hub = self.state.lock().unwrap();
            if hub.run_dir.as_deref() == Some(dir.as_path()) {
                return ResponsePayload::RunHistory {
                    run_name: run_name.to_string(),
                    history: compact_wire_history(&hub.history, MAX_WIRE_HISTORY),
                };
            }
        }
        match Trainer::read_history(&dir) {
            Ok(history) => ResponsePayload::RunHistory {
                run_name: run_name.to_string(),
                history: compact_wire_history(&history, MAX_WIRE_HISTORY),
            },
            Err(message) => ResponsePayload::Error { message },
        }
    }

    fn handle_get_run_champion(&self, run_name: &str) -> ResponsePayload {
        let Some((dir, _)) = self.resolve_named_run_dir(run_name) else {
            return ResponsePayload::Error {
                message: format!("Run '{run_name}' not found"),
            };
        };
        let rom_identity = Trainer::read_config(&dir)
            .ok()
            .and_then(|cfg| cfg.rom_identity);
        match Trainer::read_champion_with_case(&dir).and_then(
            |(generation, genome, sample_case)| {
                let genome_id = genome.id().to_string();
                let genome_json = genome_to_wire_json(&genome)?;
                Ok((generation, genome_id, genome_json, sample_case))
            },
        ) {
            Ok((generation, genome_id, genome_json, sample_case)) => ResponsePayload::RunChampion {
                run_name: run_name.to_string(),
                generation,
                genome_id,
                genome_json,
                sample_case,
                rom_identity,
            },
            Err(message) => ResponsePayload::Error { message },
        }
    }

    fn handle_modify_edit(&self, client_id: u64, patch: EditPatch) -> ResponsePayload {
        let (target, run_dir) = self.client_target_and_dir(client_id);
        let Some(dir) = run_dir else {
            return ResponsePayload::Error {
                message: "No active training run to edit".into(),
            };
        };
        match Trainer::try_modify_edit(&dir, |cfg| {
            patch.apply(cfg);
            Ok(())
        }) {
            Ok(outcome) => {
                let pending = match outcome {
                    EditOutcome::Scheduled(gen_num) => {
                        Trainer::read_config(&dir).ok().map(|cfg| (cfg, gen_num))
                    }
                    EditOutcome::NoFutureGeneration => None,
                };
                if let Some(ref p) = pending
                    && matches!(target, ResolvedTarget::Managed)
                {
                    let mut hub = self.state.lock().unwrap();
                    hub.pending = Some(p.clone());
                    hub.broadcast_managed(
                        &ServerMsg::PendingChanged {
                            pending: Some(p.clone()),
                        },
                        false,
                    );
                    // Raising `generations` on a completed run re-opens it for Resume.
                    if hub.run_state == RemoteRunState::Completed && p.0.generations > hub.completed
                    {
                        hub.run_state = RemoteRunState::Stopped;
                        hub.broadcast_managed(
                            &ServerMsg::StateChanged {
                                state: RemoteRunState::Stopped,
                                error: None,
                            },
                            false,
                        );
                    }
                }
                ResponsePayload::EditApplied {
                    outcome: outcome.into(),
                    pending,
                }
            }
            Err(message) => ResponsePayload::Error { message },
        }
    }

    fn handle_configure_workers(
        &self,
        client_id: u64,
        config: WorkerConfig,
        persist_edit: bool,
    ) -> ResponsePayload {
        let (target, run_dir) = self.client_target_and_dir(client_id);
        let workers = if matches!(target, ResolvedTarget::Managed) {
            self.state.lock().unwrap().workers.clone()
        } else {
            None
        };
        let mut outcome = RemoteEditOutcome::NoFutureGeneration;
        let mut pending = None;
        if persist_edit && let Some(dir) = run_dir {
            match Trainer::try_modify_edit(&dir, |cfg| {
                match config {
                    WorkerConfig::Auto {
                        target_cpu_percent, ..
                    } => {
                        cfg.workers = 0;
                        cfg.target_cpu_percent = target_cpu_percent;
                    }
                    WorkerConfig::Fixed { workers } => {
                        cfg.workers = workers;
                    }
                }
                Ok(())
            }) {
                Ok(o) => {
                    outcome = o.into();
                    if let EditOutcome::Scheduled(gen_num) = o {
                        pending = Trainer::read_config(&dir).ok().map(|c| (c, gen_num));
                    }
                }
                Err(message) => return ResponsePayload::Error { message },
            }
        }
        if let Some(pool) = workers
            && let Err(e) = pool.configure(config)
        {
            return ResponsePayload::Error {
                message: e.to_string(),
            };
        }
        if let Some(ref p) = pending
            && matches!(target, ResolvedTarget::Managed)
        {
            let mut hub = self.state.lock().unwrap();
            hub.pending = Some(p.clone());
            hub.broadcast_managed(
                &ServerMsg::PendingChanged {
                    pending: Some(p.clone()),
                },
                false,
            );
        }
        ResponsePayload::EditApplied { outcome, pending }
    }

    fn handle_get_genome(&self, client_id: u64, genome_id: &str) -> ResponsePayload {
        let (target, run_dir) = self.client_target_and_dir(client_id);
        if matches!(target, ResolvedTarget::Managed) {
            let cached = self.state.lock().unwrap().find_live_genome(genome_id);
            if let Some(genome) = cached {
                return match genome_to_wire_json(&genome) {
                    Ok(genome_json) => ResponsePayload::Genome {
                        genome_id: genome_id.to_string(),
                        genome_json,
                    },
                    Err(message) => ResponsePayload::Error { message },
                };
            }
        }
        let Some(dir) = run_dir else {
            return ResponsePayload::Error {
                message: "No active training run".into(),
            };
        };
        match Trainer::read_genome(&dir, genome_id).and_then(|g| genome_to_wire_json(&g)) {
            Ok(genome_json) => ResponsePayload::Genome {
                genome_id: genome_id.to_string(),
                genome_json,
            },
            Err(message) => ResponsePayload::Error { message },
        }
    }

    fn handle_get_champion(&self, client_id: u64) -> ResponsePayload {
        let (_, run_dir) = self.client_target_and_dir(client_id);
        let Some(dir) = run_dir else {
            return ResponsePayload::Error {
                message: "No active training run".into(),
            };
        };
        match Trainer::read_champion(&dir).and_then(|g| {
            let id = g.id().to_string();
            let json = genome_to_wire_json(&g)?;
            Ok((id, json))
        }) {
            Ok((genome_id, genome_json)) => ResponsePayload::Genome {
                genome_id,
                genome_json,
            },
            Err(message) => ResponsePayload::Error { message },
        }
    }

    fn handle_get_archive(&self, client_id: u64) -> ResponsePayload {
        let (_, run_dir) = self.client_target_and_dir(client_id);
        let Some(dir) = run_dir else {
            return ResponsePayload::Error {
                message: "No active training run".into(),
            };
        };
        match Trainer::read_archive_entries(&dir) {
            Ok(entries) => ResponsePayload::Archive { entries },
            Err(message) => ResponsePayload::Error { message },
        }
    }

    fn handle_get_replay(&self, client_id: u64, generation: Option<u32>) -> ResponsePayload {
        let (_, run_dir) = self.client_target_and_dir(client_id);
        let Some(dir) = run_dir else {
            return ResponsePayload::Error {
                message: "No active training run".into(),
            };
        };
        match Trainer::read_replay(&dir, generation) {
            Ok((record, _)) => ResponsePayload::Replay {
                generation: Box::new(record),
            },
            Err(message) => ResponsePayload::Error { message },
        }
    }

    fn spawn_insights(
        self: &Arc<Self>,
        client_id: u64,
        request_id: u64,
        config: AnalysisConfig,
        tx: SyncSender<Outbound>,
    ) {
        let (_, run_dir) = self.client_target_and_dir(client_id);
        let Some(dir) = run_dir else {
            send_response(
                &tx,
                request_id,
                ResponsePayload::Error {
                    message: "No active training run to analyze".into(),
                },
            );
            return;
        };
        let clamped = clamp_analysis_config(config);
        let cancel = Arc::new(AtomicBool::new(false));
        self.insights_cancels
            .lock()
            .unwrap()
            .insert((client_id, request_id), Arc::clone(&cancel));
        let hub = Arc::clone(self);
        let _ = thread::Builder::new()
            .name(format!("remote-insights-{client_id}-{request_id}"))
            .spawn(move || {
                let payload = if cancel.load(Ordering::Relaxed) {
                    ResponsePayload::Error {
                        message: ANALYSIS_CANCELLED.into(),
                    }
                } else {
                    match EpisodePool::new(WorkerConfig::Fixed { workers: 2 })
                        .map_err(|e| e.to_string())
                        .and_then(|pool| {
                            duck_analysis::analyze_runs_cancellable(
                                &[dir],
                                &clamped,
                                Some(&pool),
                                Some(&cancel),
                            )
                        }) {
                        Ok(bundle) => {
                            let needed = referenced_insight_genome_ids(&bundle.report);
                            let genomes = needed
                                .into_iter()
                                .filter_map(|id| {
                                    bundle.genomes.get(&id).and_then(|g| {
                                        genome_to_wire_json(g).ok().map(|json| (id, json))
                                    })
                                })
                                .collect();
                            ResponsePayload::Insights {
                                report: Box::new(bundle.report),
                                genomes,
                            }
                        }
                        Err(message) => ResponsePayload::Error { message },
                    }
                };
                hub.insights_cancels
                    .lock()
                    .unwrap()
                    .remove(&(client_id, request_id));
                send_response(&tx, request_id, payload);
            });
    }

    fn cancel_insights(&self, client_id: u64, request_id: u64) {
        if let Some(flag) = self
            .insights_cancels
            .lock()
            .unwrap()
            .remove(&(client_id, request_id))
        {
            flag.store(true, Ordering::Relaxed);
        }
    }

    fn request_attached_pause(&self) -> Result<(), String> {
        let mut gate = self.attached_gate.lock().unwrap();
        if gate.stop_requested {
            return Err("Run is already stopping".into());
        }
        gate.pause_requested = true;
        drop(gate);
        let is_scoring = self.state.lock().unwrap().scoring_generation.is_some();
        if is_scoring {
            self.set_state(RemoteRunState::Pausing, None, false);
        }
        self.attached_cv.notify_all();
        Ok(())
    }

    fn request_attached_resume(&self) -> Result<(), String> {
        let mut gate = self.attached_gate.lock().unwrap();
        if gate.stop_requested {
            return Err("Run has already been stopped".into());
        }
        gate.pause_requested = false;
        gate.paused = false;
        drop(gate);
        self.set_state(RemoteRunState::Running, None, false);
        self.attached_cv.notify_all();
        Ok(())
    }

    fn request_attached_stop(&self) -> Result<(), String> {
        let mut gate = self.attached_gate.lock().unwrap();
        gate.stop_requested = true;
        gate.pause_requested = false;
        drop(gate);
        let is_scoring = self.state.lock().unwrap().scoring_generation.is_some();
        if is_scoring {
            self.set_state(RemoteRunState::Stopping, None, false);
        }
        self.attached_cv.notify_all();
        Ok(())
    }
}

fn clamp_analysis_config(mut config: AnalysisConfig) -> AnalysisConfig {
    config.cases_per_pattern = config.cases_per_pattern.clamp(1, 16);
    config.population_sample = config.population_sample.min(64);
    config.archive_points = config.archive_points.min(20);
    config.untrained_count = config.untrained_count.clamp(1, 8);
    config.probe_observations = config.probe_observations.clamp(8, 256);
    config
}

fn genome_to_wire_json(genome: &C3Genome) -> Result<String, String> {
    let bytes = genome.to_json().map_err(|e| e.to_string())?;
    String::from_utf8(bytes).map_err(|e| e.to_string())
}

fn referenced_insight_genome_ids(report: &AnalysisReport) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    for run in &report.runs {
        if let Some(ref cid) = run.champion_genome_id {
            ids.insert(cid.clone());
        }
        if let Some(ref arch) = run.archetypes {
            for entry in &arch.entries {
                ids.insert(entry.genome_id.clone());
            }
            if let Some(ref pair) = arch.most_distinct_pair {
                ids.insert(pair.a_genome_id.clone());
                ids.insert(pair.b_genome_id.clone());
            }
        }
    }
    ids
}

fn send_response(tx: &SyncSender<Outbound>, request_id: u64, payload: ResponsePayload) {
    let msg = ServerMsg::Response {
        request_id,
        payload,
    };
    if let Ok(frame) = encode_frame(&msg) {
        let _ = tx.try_send(Outbound::Critical(Arc::new(frame)));
    }
}

fn send_critical(tx: &SyncSender<Outbound>, msg: &ServerMsg) -> bool {
    match encode_frame(msg) {
        Ok(frame) => tx.try_send(Outbound::Critical(Arc::new(frame))).is_ok(),
        Err(_) => false,
    }
}

fn spawn_client_session(hub: Arc<RemoteHub>, stream: TcpStream) {
    let client_id = hub.next_client_id.fetch_add(1, Ordering::Relaxed);
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(CLIENT_READ_TIMEOUT));
    let _ = stream.set_write_timeout(Some(CLIENT_WRITE_TIMEOUT));
    let Ok(mut writer_stream) = stream.try_clone() else {
        return;
    };
    let mut reader_stream = stream;
    let (tx, rx) = mpsc::sync_channel::<Outbound>(CLIENT_QUEUE_CAPACITY);

    let writer_handle = thread::Builder::new()
        .name(format!("remote-tx-{client_id}"))
        .spawn(move || {
            for item in rx {
                match item {
                    Outbound::Critical(bytes) | Outbound::Droppable(bytes) => {
                        if writer_stream.write_all(&bytes).is_err()
                            || writer_stream.flush().is_err()
                        {
                            break;
                        }
                    }
                    Outbound::Close => break,
                }
            }
            let _ = writer_stream.shutdown(std::net::Shutdown::Both);
        });
    if writer_handle.is_err() {
        return;
    }

    let _ = thread::Builder::new()
        .name(format!("remote-rx-{client_id}"))
        .spawn(move || {
            client_reader_loop(&hub, client_id, &mut reader_stream, tx);
            hub.unregister_client(client_id);
        });
}

fn client_reader_loop(
    hub: &Arc<RemoteHub>,
    client_id: u64,
    stream: &mut TcpStream,
    tx: SyncSender<Outbound>,
) {
    let hello = read_initial_hello(hub, stream);
    let Some((protocol, client_contract, known_run_id, since_generation, mut client_read_only)) =
        hello
    else {
        let _ = tx.try_send(Outbound::Close);
        return;
    };
    if protocol != PROTOCOL_VERSION {
        send_response(
            &tx,
            0,
            ResponsePayload::Error {
                message: format!(
                    "Unsupported remote protocol v{protocol} (server speaks v{PROTOCOL_VERSION})"
                ),
            },
        );
        let _ = tx.try_send(Outbound::Close);
        return;
    }
    let server_contract = Trainer::current_contract();
    let contract_match = client_contract == server_contract;

    // Resolve initial target (`None` follows managed run, or first catalog run in watch mode).
    let (initial_target, initial_sub, initial_runs, initial_queue) = {
        let state = hub.state.lock().unwrap();
        let target = state.resolve_target(None);
        let sub = match &target {
            ResolvedTarget::Catalog(e) => Some(e.name.clone()),
            _ => None,
        };
        let runs = state.personalized_runs(sub.as_deref());
        let queue = state.queue.clone();
        (target, sub, runs, queue)
    };

    let welcome = hub.welcome_msg(&initial_target, contract_match, client_read_only);
    if !send_critical(&tx, &welcome) {
        return;
    }
    let (snapshot, completed, st, pending) =
        hub.build_snapshot_for_target(&initial_target, known_run_id.as_deref(), since_generation);
    if !send_critical(&tx, &snapshot) {
        return;
    }
    if !initial_runs.is_empty() && !send_critical(&tx, &ServerMsg::Runs { runs: initial_runs }) {
        return;
    }
    if hub.managed_capabilities.can_queue
        && !send_critical(
            &tx,
            &ServerMsg::Queue {
                snapshot: initial_queue,
            },
        )
    {
        return;
    }
    {
        let mut state = hub.state.lock().unwrap();
        state.clients.push(ClientSink {
            id: client_id,
            tx: tx.clone(),
            subscribed_run: initial_sub,
            watched_completed: completed,
            watched_state: st,
            watched_pending: pending,
            read_only: client_read_only,
            contract_match,
        });
    }

    while !hub.stop.load(Ordering::Relaxed) {
        let msg: ClientMsg = match read_message(stream) {
            Ok(msg) => msg,
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                continue;
            }
            Err(_) => break,
        };
        match msg {
            ClientMsg::Hello { .. } => {
                send_response(
                    &tx,
                    0,
                    ResponsePayload::Error {
                        message: "Duplicate Hello frame".into(),
                    },
                );
            }
            ClientMsg::SetReadOnly { read_only } => {
                client_read_only = read_only;
                let target = {
                    let mut state = hub.state.lock().unwrap();
                    if let Some(c) = state.clients.iter_mut().find(|c| c.id == client_id) {
                        c.read_only = read_only;
                    }
                    let sub = state
                        .clients
                        .iter()
                        .find(|c| c.id == client_id)
                        .and_then(|c| c.subscribed_run.as_deref());
                    state.resolve_target(sub)
                };
                let _ = send_critical(
                    &tx,
                    &hub.welcome_msg(&target, contract_match, client_read_only),
                );
            }
            ClientMsg::Ping => {
                if !send_critical(&tx, &ServerMsg::Pong) {
                    break;
                }
            }
            ClientMsg::Start {
                request_id,
                mut config,
                seed,
                stop,
                auto_analyze,
            } => {
                let (target, _) = hub.client_target_and_dir(client_id);
                if !hub
                    .capabilities_for_target(&target, client_read_only)
                    .can_start_run
                {
                    send_response(
                        &tx,
                        request_id,
                        ResponsePayload::Error {
                            message: "Starting a new run is disabled on this connection".into(),
                        },
                    );
                    continue;
                }
                if let Err(message) = stop.validate() {
                    send_response(&tx, request_id, ResponsePayload::Error { message });
                    continue;
                }
                let seed_source = seed.clone();
                let seeds = match seed {
                    None => Vec::new(),
                    Some(RunSeedSource::Run { run_name, mode }) => {
                        let Some((dir, _)) = hub.resolve_named_run_dir(&run_name) else {
                            send_response(
                                &tx,
                                request_id,
                                ResponsePayload::Error {
                                    message: format!("Seed run '{run_name}' not found"),
                                },
                            );
                            continue;
                        };
                        match Trainer::load_seed_from_run(&dir, mode, config.population) {
                            Ok(seed_data) => {
                                Trainer::apply_run_seed_tier(&mut config, &seed_data, mode);
                                seed_data.genomes
                            }
                            Err(message) => {
                                send_response(&tx, request_id, ResponsePayload::Error { message });
                                continue;
                            }
                        }
                    }
                };
                let payload = dispatch_owner_cmd(hub, |reply| OwnerCmd::Start {
                    config,
                    seed_source,
                    seeds,
                    stop,
                    auto_analyze,
                    reply,
                });
                send_response(&tx, request_id, payload);
            }
            ClientMsg::Pause { request_id } => {
                let (target, _) = hub.client_target_and_dir(client_id);
                if !hub
                    .capabilities_for_target(&target, client_read_only)
                    .can_control_lifecycle
                {
                    send_response(
                        &tx,
                        request_id,
                        ResponsePayload::Error {
                            message: "Connection is read-only".into(),
                        },
                    );
                    continue;
                }
                let payload = if let Some(owner_tx) = hub.owner_tx.lock().unwrap().clone() {
                    let (is_scoring, target_qid) = {
                        let st = hub.state.lock().unwrap();
                        (st.scoring_generation.is_some(), st.queue.running_id())
                    };
                    if is_scoring {
                        hub.pause_target_queue_id
                            .store(encode_queue_target(target_qid), Ordering::Release);
                        hub.set_state(RemoteRunState::Pausing, None, false);
                        let (reply_tx, _reply_rx) = mpsc::channel();
                        if owner_tx
                            .send(OwnerCmd::Pause {
                                expected_queue_id: target_qid,
                                reply: reply_tx,
                            })
                            .is_ok()
                        {
                            ResponsePayload::Ok
                        } else {
                            clear_matching_target(&hub.pause_target_queue_id, target_qid);
                            ResponsePayload::Error {
                                message: "Trainer owner stopped".into(),
                            }
                        }
                    } else {
                        dispatch_owner_cmd(hub, |reply| OwnerCmd::Pause {
                            expected_queue_id: target_qid,
                            reply,
                        })
                    }
                } else {
                    match hub.request_attached_pause() {
                        Ok(()) => ResponsePayload::Ok,
                        Err(message) => ResponsePayload::Error { message },
                    }
                };
                send_response(&tx, request_id, payload);
            }
            ClientMsg::Resume { request_id } => {
                let (target, _) = hub.client_target_and_dir(client_id);
                if !hub
                    .capabilities_for_target(&target, client_read_only)
                    .can_control_lifecycle
                {
                    send_response(
                        &tx,
                        request_id,
                        ResponsePayload::Error {
                            message: "Connection is read-only".into(),
                        },
                    );
                    continue;
                }
                let payload = if hub.owner_tx.lock().unwrap().is_some() {
                    dispatch_owner_cmd(hub, |reply| OwnerCmd::Resume { reply })
                } else {
                    match hub.request_attached_resume() {
                        Ok(()) => ResponsePayload::Ok,
                        Err(message) => ResponsePayload::Error { message },
                    }
                };
                send_response(&tx, request_id, payload);
            }
            ClientMsg::Stop { request_id } => {
                let (target, _) = hub.client_target_and_dir(client_id);
                if !hub
                    .capabilities_for_target(&target, client_read_only)
                    .can_control_lifecycle
                {
                    send_response(
                        &tx,
                        request_id,
                        ResponsePayload::Error {
                            message: "Connection is read-only".into(),
                        },
                    );
                    continue;
                }
                let payload = if let Some(owner_tx) = hub.owner_tx.lock().unwrap().clone() {
                    let (is_scoring, target_qid) = {
                        let st = hub.state.lock().unwrap();
                        (st.scoring_generation.is_some(), st.queue.running_id())
                    };
                    if is_scoring {
                        hub.stop_target_queue_id
                            .store(encode_queue_target(target_qid), Ordering::Release);
                        hub.set_state(RemoteRunState::Stopping, None, false);
                        let (reply_tx, _reply_rx) = mpsc::channel();
                        if owner_tx
                            .send(OwnerCmd::Stop {
                                expected_queue_id: target_qid,
                                reply: reply_tx,
                            })
                            .is_ok()
                        {
                            ResponsePayload::Ok
                        } else {
                            clear_matching_target(&hub.stop_target_queue_id, target_qid);
                            ResponsePayload::Error {
                                message: "Trainer owner stopped".into(),
                            }
                        }
                    } else {
                        dispatch_owner_cmd(hub, |reply| OwnerCmd::Stop {
                            expected_queue_id: target_qid,
                            reply,
                        })
                    }
                } else {
                    match hub.request_attached_stop() {
                        Ok(()) => ResponsePayload::Ok,
                        Err(message) => ResponsePayload::Error { message },
                    }
                };
                send_response(&tx, request_id, payload);
            }
            ClientMsg::ModifyEdit { request_id, patch } => {
                let (target, _) = hub.client_target_and_dir(client_id);
                if !hub
                    .capabilities_for_target(&target, client_read_only)
                    .can_edit
                {
                    send_response(
                        &tx,
                        request_id,
                        ResponsePayload::Error {
                            message: "Connection is read-only".into(),
                        },
                    );
                    continue;
                }
                let payload = hub.handle_modify_edit(client_id, patch);
                send_response(&tx, request_id, payload);
            }
            ClientMsg::ConfigureWorkers {
                request_id,
                config,
                persist_edit,
            } => {
                let (target, _) = hub.client_target_and_dir(client_id);
                if !hub
                    .capabilities_for_target(&target, client_read_only)
                    .can_edit
                {
                    send_response(
                        &tx,
                        request_id,
                        ResponsePayload::Error {
                            message: "Connection is read-only".into(),
                        },
                    );
                    continue;
                }
                let payload = hub.handle_configure_workers(client_id, config, persist_edit);
                send_response(&tx, request_id, payload);
            }
            ClientMsg::GetGenome {
                request_id,
                genome_id,
            } => {
                let payload = hub.handle_get_genome(client_id, &genome_id);
                send_response(&tx, request_id, payload);
            }
            ClientMsg::GetChampion { request_id } => {
                let payload = hub.handle_get_champion(client_id);
                send_response(&tx, request_id, payload);
            }
            ClientMsg::GetArchive { request_id } => {
                let payload = hub.handle_get_archive(client_id);
                send_response(&tx, request_id, payload);
            }
            ClientMsg::GetReplay {
                request_id,
                generation,
            } => {
                let payload = hub.handle_get_replay(client_id, generation);
                send_response(&tx, request_id, payload);
            }
            ClientMsg::StartInsights { request_id, config } => {
                hub.spawn_insights(client_id, request_id, config, tx.clone());
            }
            ClientMsg::CancelInsights { request_id } => {
                hub.cancel_insights(client_id, request_id);
            }
            ClientMsg::SelectRun { request_id, name } => {
                let payload = hub.handle_select_run(client_id, name, &tx);
                send_response(&tx, request_id, payload);
            }
            ClientMsg::GetRunHistory {
                request_id,
                run_name,
            } => {
                let payload = hub.handle_get_run_history(&run_name);
                send_response(&tx, request_id, payload);
            }
            ClientMsg::GetRunChampion {
                request_id,
                run_name,
            } => {
                let payload = hub.handle_get_run_champion(&run_name);
                send_response(&tx, request_id, payload);
            }
            ClientMsg::GetQueue { request_id } => {
                send_response(
                    &tx,
                    request_id,
                    ResponsePayload::Queue {
                        snapshot: hub.queue_snapshot(),
                    },
                );
            }
            ClientMsg::QueueEnqueue {
                request_id,
                label,
                spec,
                stop,
                auto_analyze,
            } => {
                let (target, _) = hub.client_target_and_dir(client_id);
                if !hub
                    .capabilities_for_target(&target, client_read_only)
                    .can_queue
                {
                    send_response(
                        &tx,
                        request_id,
                        ResponsePayload::Error {
                            message: "Queue mutations are disabled on this connection".into(),
                        },
                    );
                    continue;
                }
                let payload = match hub.mutate_queue(|q| q.enqueue(label, spec, stop, auto_analyze))
                {
                    Ok((_, snapshot)) => {
                        hub.notify_owner(OwnerCmd::QueueWake);
                        ResponsePayload::Queue { snapshot }
                    }
                    Err(message) => ResponsePayload::Error { message },
                };
                send_response(&tx, request_id, payload);
            }
            ClientMsg::QueueRemove { request_id, id } => {
                let (target, _) = hub.client_target_and_dir(client_id);
                if !hub
                    .capabilities_for_target(&target, client_read_only)
                    .can_queue
                {
                    send_response(
                        &tx,
                        request_id,
                        ResponsePayload::Error {
                            message: "Queue mutations are disabled on this connection".into(),
                        },
                    );
                    continue;
                }
                let payload = match hub.mutate_queue(|q| q.remove(id)) {
                    Ok((_, snapshot)) => {
                        hub.clear_abort_if_not_switching(&snapshot);
                        if snapshot.running_id().is_none()
                            && snapshot.has_runnable_queued_in_window()
                        {
                            hub.notify_owner(OwnerCmd::QueueWake);
                        }
                        ResponsePayload::Queue { snapshot }
                    }
                    Err(message) => ResponsePayload::Error { message },
                };
                send_response(&tx, request_id, payload);
            }
            ClientMsg::QueueMove {
                request_id,
                id,
                delta,
            } => {
                let (target, _) = hub.client_target_and_dir(client_id);
                if !hub
                    .capabilities_for_target(&target, client_read_only)
                    .can_queue
                {
                    send_response(
                        &tx,
                        request_id,
                        ResponsePayload::Error {
                            message: "Queue mutations are disabled on this connection".into(),
                        },
                    );
                    continue;
                }
                let payload = match hub.mutate_queue(|q| q.move_item(id, delta)) {
                    Ok((_, snapshot)) => {
                        hub.clear_abort_if_not_switching(&snapshot);
                        if snapshot.is_yielding() {
                            hub.notify_owner(OwnerCmd::QueueCheckYield);
                        } else if snapshot.running_id().is_none()
                            && snapshot.has_runnable_queued_in_window()
                        {
                            hub.notify_owner(OwnerCmd::QueueWake);
                        }
                        ResponsePayload::Queue { snapshot }
                    }
                    Err(message) => ResponsePayload::Error { message },
                };
                send_response(&tx, request_id, payload);
            }
            ClientMsg::QueueCancelYield { request_id } => {
                let (target, _) = hub.client_target_and_dir(client_id);
                if !hub
                    .capabilities_for_target(&target, client_read_only)
                    .can_queue
                {
                    send_response(
                        &tx,
                        request_id,
                        ResponsePayload::Error {
                            message: "Queue mutations are disabled on this connection".into(),
                        },
                    );
                    continue;
                }
                let payload = match hub.mutate_queue(|q| q.cancel_yield()) {
                    Ok((_, snapshot)) => {
                        hub.clear_abort_if_not_switching(&snapshot);
                        ResponsePayload::Queue { snapshot }
                    }
                    Err(message) => ResponsePayload::Error { message },
                };
                send_response(&tx, request_id, payload);
            }
            ClientMsg::QueueSwitchNow { request_id } => {
                let (target, _) = hub.client_target_and_dir(client_id);
                if !hub
                    .capabilities_for_target(&target, client_read_only)
                    .can_queue
                {
                    send_response(
                        &tx,
                        request_id,
                        ResponsePayload::Error {
                            message: "Queue mutations are disabled on this connection".into(),
                        },
                    );
                    continue;
                }
                let snapshot = hub.queue_snapshot();
                if !snapshot.is_yielding()
                    && !snapshot.is_slice_due()
                    && hub.skip_target_queue_id.load(Ordering::Acquire) == TARGET_NONE
                {
                    send_response(
                        &tx,
                        request_id,
                        ResponsePayload::Error {
                            message:
                                "No switch pending — reorder, pause, or end the live job first"
                                    .into(),
                        },
                    );
                    continue;
                }
                hub.abort_generation_requested
                    .store(true, Ordering::Release);
                hub.wake_workers();
                hub.notify_owner(OwnerCmd::QueueCheckYield);
                send_response(&tx, request_id, ResponsePayload::Queue { snapshot });
            }
            ClientMsg::QueueSkipActive { request_id } => {
                let (target, _) = hub.client_target_and_dir(client_id);
                if !hub
                    .capabilities_for_target(&target, client_read_only)
                    .can_queue
                {
                    send_response(
                        &tx,
                        request_id,
                        ResponsePayload::Error {
                            message: "Queue mutations are disabled on this connection".into(),
                        },
                    );
                    continue;
                }
                let (is_scoring, target_qid, has_active_run) = {
                    let st = hub.state.lock().unwrap();
                    (
                        st.scoring_generation.is_some(),
                        st.queue.running_id(),
                        st.queue.running_id().is_some() || st.run_dir.is_some(),
                    )
                };
                if has_active_run {
                    hub.skip_target_queue_id
                        .store(encode_queue_target(target_qid), Ordering::Release);
                    if is_scoring {
                        hub.set_state(RemoteRunState::Stopping, None, false);
                    }
                    hub.notify_owner(OwnerCmd::QueueSkip {
                        expected_queue_id: target_qid,
                    });
                }
                send_response(
                    &tx,
                    request_id,
                    ResponsePayload::Queue {
                        snapshot: hub.queue_snapshot(),
                    },
                );
            }
            ClientMsg::QueueSetPauseAfterCurrent {
                request_id,
                pause_after_current,
            } => {
                let (target, _) = hub.client_target_and_dir(client_id);
                if !hub
                    .capabilities_for_target(&target, client_read_only)
                    .can_queue
                {
                    send_response(
                        &tx,
                        request_id,
                        ResponsePayload::Error {
                            message: "Queue mutations are disabled on this connection".into(),
                        },
                    );
                    continue;
                }
                let payload = match hub.mutate_queue(|q| {
                    q.pause_after_current = pause_after_current;
                    Ok(())
                }) {
                    Ok((_, snapshot)) => {
                        if !pause_after_current {
                            hub.notify_owner(OwnerCmd::QueueWake);
                        }
                        ResponsePayload::Queue { snapshot }
                    }
                    Err(message) => ResponsePayload::Error { message },
                };
                send_response(&tx, request_id, payload);
            }
            ClientMsg::QueueSetSchedule {
                request_id,
                active_slots,
                slice_seconds,
                schedule_mode,
            } => {
                let (target, _) = hub.client_target_and_dir(client_id);
                if !hub
                    .capabilities_for_target(&target, client_read_only)
                    .can_queue
                {
                    send_response(
                        &tx,
                        request_id,
                        ResponsePayload::Error {
                            message: "Queue mutations are disabled on this connection".into(),
                        },
                    );
                    continue;
                }
                let payload = match hub
                    .mutate_queue(|q| q.set_schedule(active_slots, slice_seconds, schedule_mode))
                {
                    Ok((_, snapshot)) => {
                        hub.clear_abort_if_not_switching(&snapshot);
                        if snapshot.is_yielding() || snapshot.is_slice_due() {
                            hub.notify_owner(OwnerCmd::QueueCheckYield);
                        } else if snapshot.running_id().is_none()
                            && snapshot.has_runnable_queued_in_window()
                        {
                            hub.notify_owner(OwnerCmd::QueueWake);
                        }
                        ResponsePayload::Queue { snapshot }
                    }
                    Err(message) => ResponsePayload::Error { message },
                };
                send_response(&tx, request_id, payload);
            }
            ClientMsg::QueueSetJobPaused {
                request_id,
                id,
                paused,
            } => {
                let (target, _) = hub.client_target_and_dir(client_id);
                if !hub
                    .capabilities_for_target(&target, client_read_only)
                    .can_queue
                {
                    send_response(
                        &tx,
                        request_id,
                        ResponsePayload::Error {
                            message: "Queue mutations are disabled on this connection".into(),
                        },
                    );
                    continue;
                }
                let payload = match hub.mutate_queue(|q| q.set_job_paused(id, paused)) {
                    Ok((_, snapshot)) => {
                        hub.clear_abort_if_not_switching(&snapshot);
                        if snapshot.is_yielding() {
                            hub.notify_owner(OwnerCmd::QueueCheckYield);
                        } else if !paused
                            && snapshot.running_id().is_none()
                            && snapshot.has_runnable_queued_in_window()
                        {
                            hub.notify_owner(OwnerCmd::QueueWake);
                        }
                        ResponsePayload::Queue { snapshot }
                    }
                    Err(message) => ResponsePayload::Error { message },
                };
                send_response(&tx, request_id, payload);
            }
            ClientMsg::QueueClear { request_id } => {
                let (target, _) = hub.client_target_and_dir(client_id);
                if !hub
                    .capabilities_for_target(&target, client_read_only)
                    .can_queue
                {
                    send_response(
                        &tx,
                        request_id,
                        ResponsePayload::Error {
                            message: "Queue mutations are disabled on this connection".into(),
                        },
                    );
                    continue;
                }
                let payload = match hub.mutate_queue(|q| {
                    q.clear_queued();
                    Ok(())
                }) {
                    Ok((_, snapshot)) => {
                        hub.clear_abort_if_not_switching(&snapshot);
                        if snapshot.running_id().is_none()
                            && snapshot.has_runnable_queued_in_window()
                        {
                            hub.notify_owner(OwnerCmd::QueueWake);
                        }
                        ResponsePayload::Queue { snapshot }
                    }
                    Err(message) => ResponsePayload::Error { message },
                };
                send_response(&tx, request_id, payload);
            }
            ClientMsg::QueuePrune { request_id } => {
                let (target, _) = hub.client_target_and_dir(client_id);
                if !hub
                    .capabilities_for_target(&target, client_read_only)
                    .can_queue
                {
                    send_response(
                        &tx,
                        request_id,
                        ResponsePayload::Error {
                            message: "Queue mutations are disabled on this connection".into(),
                        },
                    );
                    continue;
                }
                let payload = match hub.mutate_queue(|q| {
                    q.prune_terminal();
                    Ok(())
                }) {
                    Ok((_, snapshot)) => ResponsePayload::Queue { snapshot },
                    Err(message) => ResponsePayload::Error { message },
                };
                send_response(&tx, request_id, payload);
            }
        }
    }
    let _ = tx.try_send(Outbound::Close);
}

fn read_initial_hello(
    hub: &Arc<RemoteHub>,
    stream: &mut TcpStream,
) -> Option<(u16, TrainerContract, Option<String>, u32, bool)> {
    for _ in 0..10 {
        if hub.stop.load(Ordering::Relaxed) {
            return None;
        }
        match read_message::<_, ClientMsg>(stream) {
            Ok(ClientMsg::Hello {
                protocol,
                contract,
                known_run_id,
                since_generation,
                read_only,
            }) => {
                return Some((
                    protocol,
                    contract,
                    known_run_id,
                    since_generation,
                    read_only,
                ));
            }
            Ok(_) => return None,
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => continue,
            Err(_) => return None,
        }
    }
    None
}

fn dispatch_owner_cmd(
    hub: &Arc<RemoteHub>,
    make: impl FnOnce(Sender<Result<(), String>>) -> OwnerCmd,
) -> ResponsePayload {
    let tx = hub.owner_tx.lock().unwrap().clone();
    let Some(tx) = tx else {
        return ResponsePayload::Error {
            message: "Server does not manage run lifecycle".into(),
        };
    };
    let (reply_tx, reply_rx) = mpsc::channel();
    if tx.send(make(reply_tx)).is_err() {
        return ResponsePayload::Error {
            message: "Trainer owner stopped".into(),
        };
    }
    match reply_rx.recv_timeout(Duration::from_secs(10)) {
        Ok(Ok(())) => ResponsePayload::Ok,
        Ok(Err(message)) => ResponsePayload::Error { message },
        Err(_) => ResponsePayload::Error {
            message: "Timed out waiting for trainer owner".into(),
        },
    }
}

pub(super) struct NetworkRuntime {
    pub(super) local_addr: SocketAddr,
    _mdns: Option<MdnsPublisher>,
    accept_thread: Option<JoinHandle<()>>,
    ticker_thread: Option<JoinHandle<()>>,
}

impl NetworkRuntime {
    pub(super) fn start(hub: &Arc<RemoteHub>, options: &ServeOptions) -> Result<Self, String> {
        let listener = TcpListener::bind(&options.bind)
            .map_err(|e| format!("Failed to bind remote trainer on '{}': {e}", options.bind))?;
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("Failed to configure listener: {e}"))?;
        let local_addr = listener
            .local_addr()
            .map_err(|e| format!("Failed to inspect bound address: {e}"))?;
        let mdns = if options.advertise_mdns {
            MdnsPublisher::start(&hub.host_name, local_addr.port())
        } else {
            None
        };

        let accept_hub = Arc::clone(hub);
        let accept_thread = thread::Builder::new()
            .name("remote-trainer-accept".into())
            .spawn(move || {
                while !accept_hub.stop.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, _peer)) => {
                            spawn_client_session(Arc::clone(&accept_hub), stream);
                        }
                        Err(e) if e.kind() == ErrorKind::WouldBlock => {
                            thread::sleep(ACCEPT_POLL);
                        }
                        Err(_) => {
                            thread::sleep(ACCEPT_POLL);
                        }
                    }
                }
            })
            .map_err(|e| format!("Failed to spawn accept thread: {e}"))?;

        let tick_hub = Arc::clone(hub);
        let ticker_thread = thread::Builder::new()
            .name("remote-trainer-status".into())
            .spawn(move || {
                let mut sampler = HostSampler::new();
                let mut catalog = RunCatalog::new();
                while !tick_hub.stop.load(Ordering::Relaxed) {
                    tick_hub.tick_status(&mut sampler, &mut catalog);
                    for _ in 0..10 {
                        if tick_hub.stop.load(Ordering::Relaxed) {
                            return;
                        }
                        thread::sleep(STATUS_TICK / 10);
                    }
                }
            })
            .map_err(|e| format!("Failed to spawn status ticker thread: {e}"))?;

        Ok(Self {
            local_addr,
            _mdns: mdns,
            accept_thread: Some(accept_thread),
            ticker_thread: Some(ticker_thread),
        })
    }

    pub(super) fn wait_for_stop(&mut self) {
        if let Some(handle) = self.ticker_thread.take() {
            let _ = handle.join();
        }
    }

    pub(super) fn shutdown(&mut self, hub: &Arc<RemoteHub>) {
        hub.stop.store(true, Ordering::Relaxed);
        hub.attached_cv.notify_all();
        hub.close_all_clients();
        if let Some(handle) = self.accept_thread.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.ticker_thread.take() {
            let _ = handle.join();
        }
        self._mdns = None;
    }
}

/// Server handle attached to an ad-hoc CLI `train` or `resume` loop.
pub struct AttachedServer {
    hub: Arc<RemoteHub>,
    net: NetworkRuntime,
}

impl AttachedServer {
    pub fn start(options: ServeOptions) -> Result<Self, String> {
        let host_name = options.host_name.clone().unwrap_or_else(default_host_name);
        let capabilities = ServerCapabilities {
            can_start_run: false,
            can_control_lifecycle: true,
            can_edit: true,
            can_queue: false,
        };
        let hub = RemoteHub::new_managed(
            host_name,
            capabilities,
            options.read_only,
            Vec::new(),
            None,
            None,
        );
        let net = NetworkRuntime::start(&hub, &options)?;
        Ok(Self { hub, net })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.net.local_addr
    }

    pub fn host_name(&self) -> &str {
        &self.hub.host_name
    }

    pub fn attach_trainer(&self, trainer: &Trainer) -> Result<(), String> {
        self.hub
            .set_loaded_trainer(trainer, RemoteRunState::Running)
    }

    pub fn on_scoring(
        &self,
        generation: u32,
        config: TrainerConfig,
        workers: WorkerControl,
        visits: LatestVisit,
    ) {
        self.hub.on_scoring(generation, config, workers, visits);
    }

    pub fn on_finished(&self, generation: &Generation) {
        self.hub.on_finished(generation);
    }

    pub fn on_complete(&self) {
        self.hub.set_state(RemoteRunState::Completed, None, true);
    }

    pub fn on_failed(&self, error: String) {
        self.hub
            .set_state(RemoteRunState::Failed, Some(error), true);
    }

    /// Blocks while paused by an attached head; returns `false` if stopped.
    pub fn wait_between_generations(&self) -> bool {
        let mut gate = self.hub.attached_gate.lock().unwrap();
        loop {
            if self.hub.stop.load(Ordering::Relaxed) || gate.stop_requested {
                drop(gate);
                self.hub.set_state(RemoteRunState::Stopped, None, true);
                return false;
            }
            if gate.pause_requested {
                if !gate.paused {
                    gate.paused = true;
                    drop(gate);
                    self.hub.set_state(RemoteRunState::Paused, None, true);
                    gate = self.hub.attached_gate.lock().unwrap();
                    continue;
                }
                gate = self.hub.attached_cv.wait(gate).unwrap();
                continue;
            }
            return true;
        }
    }

    pub fn shutdown(mut self) {
        self.net.shutdown(&self.hub);
    }
}

impl Drop for AttachedServer {
    fn drop(&mut self) {
        self.net.shutdown(&self.hub);
    }
}

/// Persistent managed headless trainer daemon (`engine-agent serve`).
pub struct ManagedServer {
    hub: Arc<RemoteHub>,
    net: NetworkRuntime,
    owner_thread: Option<JoinHandle<()>>,
}

impl ManagedServer {
    pub fn start(options: ManagedServeOptions) -> Result<Self, String> {
        let host_name = options
            .serve
            .host_name
            .clone()
            .unwrap_or_else(default_host_name);
        let capabilities = ServerCapabilities {
            can_start_run: true,
            can_control_lifecycle: true,
            can_edit: true,
            can_queue: true,
        };
        let (owner_tx, owner_rx) = mpsc::channel();
        // Scan `root` (for past same-build `run-*` sessions) plus any `--watch-dir` folders.
        let mut watch_paths = vec![options.root.clone()];
        watch_paths.extend(options.watch_dirs.clone());
        let hub = RemoteHub::new_managed(
            host_name,
            capabilities,
            options.serve.read_only,
            watch_paths,
            Some(options.root.clone()),
            Some(owner_tx),
        );
        let mut initial_catalog = RunCatalog::new();
        hub.refresh_catalog(&mut initial_catalog);
        let net = NetworkRuntime::start(&hub, &options.serve)?;
        let owner_hub = Arc::clone(&hub);
        let owner_thread = thread::Builder::new()
            .name("remote-trainer-owner".into())
            .stack_size(16 * 1024 * 1024)
            .spawn(move || {
                managed_owner_loop(
                    owner_hub,
                    options.root,
                    options.auto_start,
                    options.default_config,
                    owner_rx,
                );
            })
            .map_err(|e| format!("Failed to spawn managed trainer owner: {e}"))?;
        Ok(Self {
            hub,
            net,
            owner_thread: Some(owner_thread),
        })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.net.local_addr
    }

    pub fn host_name(&self) -> &str {
        &self.hub.host_name
    }

    /// Blocks until the owner thread exits or shutdown is signaled.
    pub fn wait(mut self) {
        if let Some(handle) = self.owner_thread.take() {
            let _ = handle.join();
        }
        self.net.shutdown(&self.hub);
    }

    pub fn shutdown(mut self) {
        self.hub.stop.store(true, Ordering::Relaxed);
        self.hub
            .abort_generation_requested
            .store(true, Ordering::Release);
        self.hub.wake_workers();
        if let Some(tx) = self.hub.owner_tx.lock().unwrap().take() {
            let _ = tx.send(OwnerCmd::Shutdown);
        }
        if let Some(handle) = self.owner_thread.take() {
            let _ = handle.join();
        }
        self.net.shutdown(&self.hub);
    }
}

impl Drop for ManagedServer {
    fn drop(&mut self) {
        self.hub.stop.store(true, Ordering::Relaxed);
        self.hub
            .abort_generation_requested
            .store(true, Ordering::Release);
        self.hub.wake_workers();
        if let Some(tx) = self.hub.owner_tx.lock().unwrap().take() {
            let _ = tx.send(OwnerCmd::Shutdown);
        }
        if let Some(handle) = self.owner_thread.take() {
            let _ = handle.join();
        }
        self.net.shutdown(&self.hub);
    }
}

fn managed_owner_loop(
    hub: Arc<RemoteHub>,
    root: PathBuf,
    auto_start: bool,
    default_config: TrainerConfig,
    commands: Receiver<OwnerCmd>,
) {
    let pointer = root.join("last-run");
    let default_workers = default_config.workers;
    let queue_file_existed = QueueSnapshot::file_exists(&root);
    delete_stale_runs(&root);

    let mut active: Option<Trainer> = None;
    let mut directory: Option<PathBuf> = None;
    let mut active_queue_id: Option<u64> = None;
    let mut running = false;
    let mut slice_elapsed_ms: u64 = 0;

    // 1. Power-outage / restart recovery: if queue.json recorded an active job,
    // recover that exact run first (honoring `paused`, absolute paths, and `run_id`).
    if let Some(qid) = hub.queue_snapshot().running_id() {
        let q = hub.queue_snapshot();
        if let Some(item) = q.item(qid).cloned() {
            if item.paused {
                if let Err(err) = hub.mutate_queue(|q| {
                    q.park_running(qid);
                    Ok(())
                }) {
                    hub.set_state(RemoteRunState::Failed, Some(err), true);
                }
            } else {
                let resolved = resolve_item_run_dir(&hub, &root, &q, &item);
                match resolved
                    .ok_or_else(|| "Queued run directory no longer exists".to_string())
                    .and_then(|dir| {
                        let trainer = Trainer::resume(dir)?;
                        verify_expected_run_id(&item, trainer.run_id())?;
                        Ok(trainer)
                    }) {
                    Ok(trainer) => {
                        let path = trainer.directory().to_path_buf();
                        let complete = trainer.completed() >= trainer.effective_generations();
                        if complete {
                            drop(trainer);
                            let report_path = item
                                .auto_analyze
                                .then(|| run_auto_analyze(&root, &path, &item))
                                .flatten();
                            if let Err(err) = hub.mutate_queue(|q| {
                                q.mark_finished(
                                    qid,
                                    QueueJobStatus::Completed,
                                    Some("Already completed on disk".into()),
                                    report_path,
                                );
                                Ok(())
                            }) {
                                hub.set_state(RemoteRunState::Failed, Some(err), true);
                            }
                        } else {
                            let initial_state = if auto_start {
                                RemoteRunState::Running
                            } else {
                                RemoteRunState::Paused
                            };
                            if let Err(err) = hub.set_loaded_trainer(&trainer, initial_state) {
                                hub.set_state(RemoteRunState::Failed, Some(err.clone()), true);
                                let _ = hub.mutate_queue(|q| {
                                    q.mark_finished(qid, QueueJobStatus::Failed, Some(err), None);
                                    Ok(())
                                });
                            } else {
                                directory = Some(path);
                                active = Some(trainer);
                                active_queue_id = Some(qid);
                                running = auto_start;
                                slice_elapsed_ms = q.effective_current_slice_elapsed_ms();
                            }
                        }
                    }
                    Err(err) => {
                        if let Err(save_err) = hub.mutate_queue(|q| {
                            q.mark_finished(
                                qid,
                                QueueJobStatus::Failed,
                                Some(format!("Could not recover active job: {err}")),
                                None,
                            );
                            Ok(())
                        }) {
                            hub.set_state(RemoteRunState::Failed, Some(save_err), true);
                        }
                    }
                }
            }
        }
    }

    // 2. Legacy pointer recovery ONLY when no persisted queue.json exists yet.
    // Once a queue exists, its paused and terminal statuses are authoritative.
    if !queue_file_existed
        && active.is_none()
        && let Ok(id) = fs::read_to_string(&pointer)
    {
        let trimmed = id.trim();
        if Path::new(trimmed).components().count() == 1
            && trimmed.starts_with("run-")
            && root.join(trimmed).is_dir()
        {
            let path = root.join(trimmed);
            match Trainer::resume(path.clone()) {
                Ok(trainer) => {
                    let complete = trainer.completed() >= trainer.effective_generations();
                    let initial_state = if complete {
                        RemoteRunState::Completed
                    } else if auto_start {
                        RemoteRunState::Running
                    } else {
                        RemoteRunState::Paused
                    };
                    if let Err(err) = hub.set_loaded_trainer(&trainer, initial_state) {
                        hub.set_state(RemoteRunState::Failed, Some(err), true);
                    } else {
                        directory = Some(path);
                        if !complete {
                            running = auto_start;
                            active = Some(trainer);
                        }
                    }
                }
                Err(err) => {
                    hub.set_state(
                        RemoteRunState::Failed,
                        Some(format!("Could not restore {trimmed}: {err}")),
                        true,
                    );
                }
            }
        }
    }

    // 3. If idle and runnable queued jobs are waiting in the active window, launch one.
    let allow_default_autostart = {
        let q = hub.queue_snapshot();
        !queue_file_existed || (q.items.is_empty() && !q.pause_after_current)
    };
    if active.is_none()
        && auto_start
        && launch_next_queued(
            &hub,
            &root,
            &pointer,
            default_workers,
            &mut active,
            &mut directory,
            &mut active_queue_id,
            &mut running,
            &mut slice_elapsed_ms,
            0,
            false,
        )
    {
        // Started directly from queue.
    } else if directory.is_none()
        && active.is_none()
        && auto_start
        && allow_default_autostart
        && hub.queue_snapshot().queued_count() == 0
    {
        let auto_cfg = default_config;
        match create_managed_run_without_pointer(&root, auto_cfg.clone(), Vec::new()) {
            Ok((trainer, path)) => match trainer.history() {
                Ok(history) => {
                    let dir_name = path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("run")
                        .to_string();
                    let canon_path = canonical_or_owned(&path).to_string_lossy().into_owned();
                    let run_id = trainer.run_id().to_string();
                    let tier = trainer_active_tier(&trainer);
                    match hub.mutate_queue(|q| {
                        let qid = q.insert_running_front(
                            None,
                            QueueJobSpec::Train {
                                config: auto_cfg,
                                seed: None,
                            },
                            QueueStopConditions::default(),
                            false,
                            trainer.config().task,
                            dir_name.clone(),
                            trainer.completed(),
                            trainer.effective_generations(),
                            tier,
                        )?;
                        q.set_run_identity(qid, Some(canon_path), Some(run_id));
                        Ok(qid)
                    }) {
                        Ok((qid, _)) => {
                            let _ = write_pointer(&root, &pointer, &dir_name);
                            hub.apply_loaded_trainer(&trainer, history, RemoteRunState::Running);
                            active_queue_id = Some(qid);
                            directory = Some(path);
                            active = Some(trainer);
                            running = true;
                            slice_elapsed_ms = 0;
                        }
                        Err(err) => {
                            drop(trainer);
                            let _ = fs::remove_dir_all(&path);
                            hub.set_state(RemoteRunState::Failed, Some(err), true);
                        }
                    }
                }
                Err(err) => {
                    drop(trainer);
                    let _ = fs::remove_dir_all(&path);
                    hub.set_state(RemoteRunState::Failed, Some(err), true);
                }
            },
            Err(err) => {
                hub.set_state(RemoteRunState::Failed, Some(err), true);
            }
        }
    }

    while !hub.stop.load(Ordering::Relaxed) {
        let cmd = if running {
            match commands.try_recv() {
                Ok(c) => Some(c),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => return,
            }
        } else {
            match commands.recv_timeout(Duration::from_millis(200)) {
                Ok(c) => Some(c),
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        };

        if let Some(cmd) = cmd {
            match cmd {
                OwnerCmd::Shutdown => return,
                OwnerCmd::Start {
                    mut config,
                    seed_source,
                    seeds,
                    stop,
                    auto_analyze,
                    reply,
                } => {
                    if running {
                        let _ = reply.send(Err(
                            "Pause or stop the active run before starting a new one".into(),
                        ));
                        continue;
                    }
                    if config.workers == 0 && default_workers > 0 {
                        config.workers = default_workers;
                    }
                    let spec_cfg = config.clone();
                    let prepared = config
                        .validate()
                        .and_then(|()| stop.validate())
                        .and_then(|()| create_managed_run_without_pointer(&root, config, seeds))
                        .and_then(|(trainer, path)| match trainer.history() {
                            Ok(history) => Ok((trainer, path, history)),
                            Err(err) => {
                                drop(trainer);
                                let _ = fs::remove_dir_all(&path);
                                Err(err)
                            }
                        });
                    match prepared {
                        Ok((trainer, path, history)) => {
                            let dir_name = path
                                .file_name()
                                .and_then(|s| s.to_str())
                                .unwrap_or("run")
                                .to_string();
                            let canon_path =
                                canonical_or_owned(&path).to_string_lossy().into_owned();
                            let run_id = trainer.run_id().to_string();
                            let tier = trainer_active_tier(&trainer);
                            let prev_qid = active_queue_id;
                            match hub.mutate_queue(|q| {
                                if let Some(prev) = prev_qid {
                                    q.mark_finished(
                                        prev,
                                        QueueJobStatus::Cancelled,
                                        Some("Replaced by manual Start".into()),
                                        None,
                                    );
                                }
                                let qid = q.insert_running_front(
                                    None,
                                    QueueJobSpec::Train {
                                        config: spec_cfg,
                                        seed: seed_source,
                                    },
                                    stop,
                                    auto_analyze,
                                    trainer.config().task,
                                    dir_name.clone(),
                                    trainer.completed(),
                                    trainer.effective_generations(),
                                    tier,
                                )?;
                                q.set_run_identity(qid, Some(canon_path), Some(run_id));
                                Ok(qid)
                            }) {
                                Ok((qid, _)) => {
                                    let _ = write_pointer(&root, &pointer, &dir_name);
                                    hub.apply_loaded_trainer(
                                        &trainer,
                                        history,
                                        RemoteRunState::Running,
                                    );
                                    hub.skip_target_queue_id
                                        .store(TARGET_NONE, Ordering::Release);
                                    hub.stop_target_queue_id
                                        .store(TARGET_NONE, Ordering::Release);
                                    hub.pause_target_queue_id
                                        .store(TARGET_NONE, Ordering::Release);
                                    hub.abort_generation_requested
                                        .store(false, Ordering::Release);
                                    active_queue_id = Some(qid);
                                    active = Some(trainer);
                                    directory = Some(path);
                                    running = true;
                                    slice_elapsed_ms = 0;
                                    let _ = reply.send(Ok(()));
                                }
                                Err(err) => {
                                    drop(trainer);
                                    let _ = fs::remove_dir_all(&path);
                                    let _ = reply.send(Err(err));
                                }
                            }
                        }
                        Err(err) => {
                            let _ = reply.send(Err(err));
                        }
                    }
                }
                OwnerCmd::Pause {
                    expected_queue_id,
                    reply,
                } => {
                    clear_matching_target(&hub.pause_target_queue_id, expected_queue_id);
                    if expected_queue_id != active_queue_id {
                        let _ = reply.send(Ok(()));
                        continue;
                    }
                    running = false;
                    let complete = active
                        .as_ref()
                        .is_some_and(|t| t.completed() >= t.effective_generations());
                    if complete {
                        active = None;
                        if let Some(qid) = active_queue_id.take() {
                            if let Err(err) = finish_queue_item(
                                &hub,
                                &root,
                                qid,
                                directory.as_deref(),
                                QueueJobStatus::Completed,
                                "Completed".into(),
                                true,
                            ) {
                                hub.set_state(RemoteRunState::Failed, Some(err.clone()), true);
                                let _ = reply.send(Err(err));
                                continue;
                            }
                        }
                        hub.set_state(RemoteRunState::Completed, None, true);
                    } else if active.is_some() || directory.is_some() {
                        hub.set_state(RemoteRunState::Paused, None, true);
                    }
                    let _ = reply.send(Ok(()));
                }
                OwnerCmd::Stop {
                    expected_queue_id,
                    reply,
                } => {
                    clear_matching_target(&hub.stop_target_queue_id, expected_queue_id);
                    if expected_queue_id != active_queue_id {
                        let _ = reply.send(Ok(()));
                        continue;
                    }
                    running = false;
                    clear_matching_target(&hub.skip_target_queue_id, active_queue_id);
                    clear_matching_target(&hub.pause_target_queue_id, active_queue_id);
                    hub.abort_generation_requested
                        .store(false, Ordering::Release);
                    let complete = active
                        .as_ref()
                        .is_some_and(|t| t.completed() >= t.effective_generations());
                    active = None;
                    if let Some(qid) = active_queue_id.take() {
                        let (status, reason) = if complete {
                            (QueueJobStatus::Completed, "Completed".to_string())
                        } else {
                            (QueueJobStatus::Cancelled, "Stopped by user".to_string())
                        };
                        let report_path = if complete
                            && let Some(dir) = directory.as_deref()
                            && let Some(item) = hub.queue_snapshot().item(qid).cloned()
                            && item.auto_analyze
                        {
                            run_auto_analyze(&root, dir, &item)
                        } else {
                            None
                        };
                        if let Err(err) = hub.mutate_queue(|q| {
                            q.mark_finished(qid, status, Some(reason), report_path);
                            if q.queued_count() > 0 {
                                q.pause_after_current = true;
                            }
                            Ok(())
                        }) {
                            hub.set_state(RemoteRunState::Failed, Some(err.clone()), true);
                            let _ = reply.send(Err(err));
                            continue;
                        }
                    } else if hub.queue_snapshot().queued_count() > 0
                        && let Err(err) = hub.mutate_queue(|q| {
                            q.pause_after_current = true;
                            Ok(())
                        })
                    {
                        hub.set_state(RemoteRunState::Failed, Some(err.clone()), true);
                        let _ = reply.send(Err(err));
                        continue;
                    }
                    if complete {
                        hub.set_state(RemoteRunState::Completed, None, true);
                    } else if directory.is_some() {
                        hub.set_state(RemoteRunState::Stopped, None, true);
                    }
                    let _ = reply.send(Ok(()));
                }
                OwnerCmd::Resume { reply } => {
                    if active.is_some() {
                        running = true;
                        hub.set_state(RemoteRunState::Running, None, false);
                        let _ = reply.send(Ok(()));
                    } else if hub.queue_snapshot().queued_count() > 0 {
                        if let Err(err) = hub.mutate_queue(|q| {
                            q.pause_after_current = false;
                            Ok(())
                        }) {
                            let _ = reply.send(Err(err));
                            continue;
                        }
                        if launch_next_queued(
                            &hub,
                            &root,
                            &pointer,
                            default_workers,
                            &mut active,
                            &mut directory,
                            &mut active_queue_id,
                            &mut running,
                            &mut slice_elapsed_ms,
                            0,
                            false,
                        ) {
                            let _ = reply.send(Ok(()));
                        } else if !hub.queue_snapshot().has_runnable_queued_in_window() {
                            let _ = reply.send(Err(
                                "All jobs in the active window are paused or waiting on dependencies"
                                    .into(),
                            ));
                        } else {
                            let _ = reply.send(Err("No queued run could be started".into()));
                        }
                    } else if let Some(path) = directory.clone() {
                        match Trainer::resume(path.clone()).and_then(|trainer| {
                            let history = trainer.history()?;
                            Ok((trainer, history))
                        }) {
                            Ok((trainer, history)) => {
                                let dir_name = path
                                    .file_name()
                                    .and_then(|s| s.to_str())
                                    .unwrap_or("run")
                                    .to_string();
                                let canon_path =
                                    canonical_or_owned(&path).to_string_lossy().into_owned();
                                let run_id = trainer.run_id().to_string();
                                let tier = trainer_active_tier(&trainer);
                                match hub.mutate_queue(|q| {
                                    let qid = q.insert_running_front(
                                        None,
                                        QueueJobSpec::Resume {
                                            run_name: canon_path.clone(),
                                            target_generations: None,
                                            add_generations: None,
                                        },
                                        QueueStopConditions::default(),
                                        false,
                                        trainer.config().task,
                                        dir_name.clone(),
                                        trainer.completed(),
                                        trainer.effective_generations(),
                                        tier,
                                    )?;
                                    q.set_run_identity(qid, Some(canon_path), Some(run_id));
                                    Ok(qid)
                                }) {
                                    Ok((qid, _)) => {
                                        hub.apply_loaded_trainer(
                                            &trainer,
                                            history,
                                            RemoteRunState::Running,
                                        );
                                        hub.abort_generation_requested
                                            .store(false, Ordering::Release);
                                        active_queue_id = Some(qid);
                                        active = Some(trainer);
                                        running = true;
                                        slice_elapsed_ms = 0;
                                        let _ = reply.send(Ok(()));
                                    }
                                    Err(err) => {
                                        let _ = reply.send(Err(err));
                                    }
                                }
                            }
                            Err(err) => {
                                hub.set_state(RemoteRunState::Failed, Some(err.clone()), true);
                                let _ = reply.send(Err(err));
                            }
                        }
                    } else {
                        let _ = reply.send(Err("No saved run to resume".into()));
                    }
                }
                OwnerCmd::QueueWake => {
                    if !running && active.is_none() {
                        launch_next_queued(
                            &hub,
                            &root,
                            &pointer,
                            default_workers,
                            &mut active,
                            &mut directory,
                            &mut active_queue_id,
                            &mut running,
                            &mut slice_elapsed_ms,
                            0,
                            false,
                        );
                    }
                }
                OwnerCmd::QueueCheckYield => {
                    if !running && active.is_some() {
                        let snap = hub.queue_snapshot();
                        if snap.is_yielding() || snap.is_slice_due() {
                            hub.abort_generation_requested
                                .store(false, Ordering::Release);
                            active = None;
                            directory = None;
                            slice_elapsed_ms = 0;
                            if let Some(qid) = active_queue_id.take() {
                                if let Err(err) = hub.mutate_queue(|q| {
                                    q.park_running(qid);
                                    Ok(())
                                }) {
                                    hub.set_state(RemoteRunState::Failed, Some(err), true);
                                    continue;
                                }
                            }
                            hub.set_state(RemoteRunState::Paused, None, true);
                        }
                    }
                }
                OwnerCmd::QueueSkip { expected_queue_id } => {
                    if expected_queue_id != active_queue_id {
                        clear_matching_target(&hub.skip_target_queue_id, expected_queue_id);
                        continue;
                    }
                    // Only skip if the post-generation check has not already
                    // consumed this skip request (prevents double-skipping).
                    if !take_matching_target(&hub.skip_target_queue_id, active_queue_id) {
                        continue;
                    }
                    clear_matching_target(&hub.stop_target_queue_id, active_queue_id);
                    clear_matching_target(&hub.pause_target_queue_id, active_queue_id);
                    hub.abort_generation_requested
                        .store(false, Ordering::Release);
                    let had_active = active.take().is_some();
                    running = false;
                    slice_elapsed_ms = 0;
                    let start_slot = active_queue_id.map_or(0, |qid| {
                        hub.queue_snapshot().rotation_start_slot_after_finish(qid)
                    });
                    if let Some(qid) = active_queue_id.take()
                        && let Err(err) = finish_queue_item(
                            &hub,
                            &root,
                            qid,
                            directory.as_deref(),
                            QueueJobStatus::Skipped,
                            "Ended by user".into(),
                            false,
                        )
                    {
                        hub.set_state(RemoteRunState::Failed, Some(err), true);
                        continue;
                    }
                    if !launch_next_queued(
                        &hub,
                        &root,
                        &pointer,
                        default_workers,
                        &mut active,
                        &mut directory,
                        &mut active_queue_id,
                        &mut running,
                        &mut slice_elapsed_ms,
                        start_slot,
                        false,
                    ) && had_active
                    {
                        hub.set_state(RemoteRunState::Stopped, None, true);
                    }
                }
            }
            continue;
        }

        // Honor a pending yield (pause or pushed outside active window) or
        // expired wall-clock time slice before starting the next generation so
        // no extra generation is wasted after startup recovery or quick swaps.
        if running && active.is_some() && active_queue_id.is_some() {
            let snap = hub.queue_snapshot();
            if snap.is_yielding() || snap.is_slice_due() {
                hub.abort_generation_requested
                    .store(false, Ordering::Release);
                running = false;
                active = None;
                slice_elapsed_ms = 0;
                let start_slot =
                    active_queue_id.map_or(0, |qid| snap.rotation_start_slot_after_park(qid));
                if let Some(qid) = active_queue_id.take()
                    && let Err(err) = hub.mutate_queue(|q| {
                        q.park_running(qid);
                        Ok(())
                    })
                {
                    hub.set_state(RemoteRunState::Failed, Some(err), true);
                    continue;
                }
                if !launch_next_queued(
                    &hub,
                    &root,
                    &pointer,
                    default_workers,
                    &mut active,
                    &mut directory,
                    &mut active_queue_id,
                    &mut running,
                    &mut slice_elapsed_ms,
                    start_slot,
                    true,
                ) {
                    hub.set_state(RemoteRunState::Paused, None, true);
                }
                continue;
            }
        }

        let Some(trainer) = active.as_mut() else {
            running = false;
            continue;
        };
        if trainer.completed() >= trainer.effective_generations() {
            running = false;
            active = None;
            slice_elapsed_ms = 0;
            let stop_now = take_matching_target(&hub.stop_target_queue_id, active_queue_id);
            let pause_now = take_matching_target(&hub.pause_target_queue_id, active_queue_id);
            clear_matching_target(&hub.skip_target_queue_id, active_queue_id);
            let start_slot = active_queue_id.map_or(0, |qid| {
                hub.queue_snapshot().rotation_start_slot_after_finish(qid)
            });
            if let Some(qid) = active_queue_id.take()
                && let Err(err) = finish_queue_item(
                    &hub,
                    &root,
                    qid,
                    directory.as_deref(),
                    QueueJobStatus::Completed,
                    "Completed".into(),
                    true,
                )
            {
                hub.set_state(RemoteRunState::Failed, Some(err), true);
                continue;
            }
            if stop_now && hub.queue_snapshot().queued_count() > 0 {
                let _ = hub.mutate_queue(|q| {
                    q.pause_after_current = true;
                    Ok(())
                });
            }
            if stop_now
                || pause_now
                || !launch_next_queued(
                    &hub,
                    &root,
                    &pointer,
                    default_workers,
                    &mut active,
                    &mut directory,
                    &mut active_queue_id,
                    &mut running,
                    &mut slice_elapsed_ms,
                    start_slot,
                    false,
                )
            {
                hub.set_state(RemoteRunState::Completed, None, true);
            }
            continue;
        }

        let workers = trainer.worker_control();
        let scoring_hub = Arc::clone(&hub);
        match trainer.run_generation_live_cancellable(
            &hub.abort_generation_requested,
            |generation, settings, latest| {
                scoring_hub.on_scoring(generation, settings.clone(), workers.clone(), latest);
            },
        ) {
            Ok(Some(generation)) => {
                hub.on_finished(&generation);
                let completed = trainer.completed();
                let effective_gens = trainer.effective_generations();
                let since_improvement = generation
                    .generation
                    .saturating_sub(generation.champion.generation);
                let elapsed_add_ms = (generation.elapsed_seconds.max(0.0) * 1000.0).round() as u64;
                slice_elapsed_ms = slice_elapsed_ms.saturating_add(elapsed_add_ms);
                let effective_tier = generation
                    .curriculum_graduation
                    .as_ref()
                    .map(|grad| grad.to_tier)
                    .or(generation.curriculum_tier);

                if let Some(qid) = active_queue_id {
                    let updated = hub.mutate_queue(|q| {
                        q.update_progress_ms(
                            qid,
                            completed,
                            effective_gens,
                            elapsed_add_ms,
                            effective_tier,
                        );
                        q.set_current_slice_elapsed_ms(slice_elapsed_ms);
                        Ok(())
                    });
                    let skip_now = take_matching_target(&hub.skip_target_queue_id, Some(qid));
                    let stop_now = take_matching_target(&hub.stop_target_queue_id, Some(qid));
                    let pause_now = take_matching_target(&hub.pause_target_queue_id, Some(qid));
                    let natural_stop = match &updated {
                        Ok((_, snap)) => snap.item(qid).and_then(|item| {
                            evaluate_stop_reason(
                                item,
                                completed,
                                effective_gens,
                                since_improvement,
                                effective_tier,
                            )
                        }),
                        Err(_) => None,
                    };
                    if let Err(err) = updated {
                        hub.abort_generation_requested
                            .store(false, Ordering::Release);
                        running = false;
                        active = None;
                        active_queue_id = None;
                        slice_elapsed_ms = 0;
                        hub.set_state(RemoteRunState::Failed, Some(err), true);
                    } else if stop_now {
                        hub.abort_generation_requested
                            .store(false, Ordering::Release);
                        running = false;
                        active = None;
                        active_queue_id = None;
                        slice_elapsed_ms = 0;
                        let (status, reason, allow_analyze) = match natural_stop {
                            Some((st, why)) => (
                                st,
                                why,
                                matches!(
                                    st,
                                    QueueJobStatus::Completed | QueueJobStatus::StoppedEarly
                                ),
                            ),
                            None => (
                                QueueJobStatus::Cancelled,
                                "Stopped by user".to_string(),
                                false,
                            ),
                        };
                        let report_path = if allow_analyze
                            && let Some(dir) = directory.as_deref()
                            && let Some(item) = hub.queue_snapshot().item(qid).cloned()
                            && item.auto_analyze
                        {
                            run_auto_analyze(&root, dir, &item)
                        } else {
                            None
                        };
                        if let Err(err) = hub.mutate_queue(|q| {
                            q.mark_finished(qid, status, Some(reason), report_path);
                            if q.queued_count() > 0 {
                                q.pause_after_current = true;
                            }
                            Ok(())
                        }) {
                            hub.set_state(RemoteRunState::Failed, Some(err), true);
                        } else {
                            let final_state = match status {
                                QueueJobStatus::Completed | QueueJobStatus::StoppedEarly => {
                                    RemoteRunState::Completed
                                }
                                _ => RemoteRunState::Stopped,
                            };
                            hub.set_state(final_state, None, true);
                        }
                    } else if pause_now {
                        hub.abort_generation_requested
                            .store(false, Ordering::Release);
                        running = false;
                        if let Some((status, reason)) = natural_stop {
                            active = None;
                            active_queue_id = None;
                            slice_elapsed_ms = 0;
                            if let Err(err) = finish_queue_item(
                                &hub,
                                &root,
                                qid,
                                directory.as_deref(),
                                status,
                                reason,
                                matches!(
                                    status,
                                    QueueJobStatus::Completed | QueueJobStatus::StoppedEarly
                                ),
                            ) {
                                hub.set_state(RemoteRunState::Failed, Some(err), true);
                            } else {
                                hub.set_state(RemoteRunState::Completed, None, true);
                            }
                        } else {
                            hub.set_state(RemoteRunState::Paused, None, true);
                        }
                    } else {
                        let stop_decision = if skip_now {
                            Some((QueueJobStatus::Skipped, "Ended by user".to_string()))
                        } else {
                            natural_stop
                        };
                        if let Some((status, reason)) = stop_decision {
                            hub.abort_generation_requested
                                .store(false, Ordering::Release);
                            running = false;
                            active = None;
                            active_queue_id = None;
                            slice_elapsed_ms = 0;
                            let start_slot =
                                hub.queue_snapshot().rotation_start_slot_after_finish(qid);
                            if let Err(err) = finish_queue_item(
                                &hub,
                                &root,
                                qid,
                                directory.as_deref(),
                                status,
                                reason,
                                matches!(
                                    status,
                                    QueueJobStatus::Completed | QueueJobStatus::StoppedEarly
                                ),
                            ) {
                                hub.set_state(RemoteRunState::Failed, Some(err), true);
                            } else if !launch_next_queued(
                                &hub,
                                &root,
                                &pointer,
                                default_workers,
                                &mut active,
                                &mut directory,
                                &mut active_queue_id,
                                &mut running,
                                &mut slice_elapsed_ms,
                                start_slot,
                                false,
                            ) {
                                let final_state = match status {
                                    QueueJobStatus::Completed | QueueJobStatus::StoppedEarly => {
                                        RemoteRunState::Completed
                                    }
                                    QueueJobStatus::Failed => RemoteRunState::Failed,
                                    _ => RemoteRunState::Stopped,
                                };
                                hub.set_state(final_state, None, true);
                            }
                        } else {
                            let snap = hub.queue_snapshot();
                            if snap.is_yielding() || snap.is_slice_due() {
                                hub.abort_generation_requested
                                    .store(false, Ordering::Release);
                                running = false;
                                active = None;
                                active_queue_id = None;
                                slice_elapsed_ms = 0;
                                let start_slot = snap.rotation_start_slot_after_park(qid);
                                if let Err(err) = hub.mutate_queue(|q| {
                                    q.park_running(qid);
                                    Ok(())
                                }) {
                                    hub.set_state(RemoteRunState::Failed, Some(err), true);
                                } else if !launch_next_queued(
                                    &hub,
                                    &root,
                                    &pointer,
                                    default_workers,
                                    &mut active,
                                    &mut directory,
                                    &mut active_queue_id,
                                    &mut running,
                                    &mut slice_elapsed_ms,
                                    start_slot,
                                    true,
                                ) {
                                    hub.set_state(RemoteRunState::Paused, None, true);
                                }
                            }
                        }
                    }
                } else {
                    let skip_now = take_matching_target(&hub.skip_target_queue_id, None);
                    let stop_now = take_matching_target(&hub.stop_target_queue_id, None);
                    let pause_now = take_matching_target(&hub.pause_target_queue_id, None);
                    if stop_now {
                        hub.abort_generation_requested
                            .store(false, Ordering::Release);
                        running = false;
                        active = None;
                        slice_elapsed_ms = 0;
                        if hub.queue_snapshot().queued_count() > 0 {
                            let _ = hub.mutate_queue(|q| {
                                q.pause_after_current = true;
                                Ok(())
                            });
                        }
                        let final_state = if completed >= effective_gens {
                            RemoteRunState::Completed
                        } else {
                            RemoteRunState::Stopped
                        };
                        hub.set_state(final_state, None, true);
                    } else if pause_now {
                        hub.abort_generation_requested
                            .store(false, Ordering::Release);
                        running = false;
                        if completed >= effective_gens {
                            active = None;
                            slice_elapsed_ms = 0;
                            hub.set_state(RemoteRunState::Completed, None, true);
                        } else {
                            hub.set_state(RemoteRunState::Paused, None, true);
                        }
                    } else if skip_now || completed >= effective_gens {
                        hub.abort_generation_requested
                            .store(false, Ordering::Release);
                        running = false;
                        active = None;
                        slice_elapsed_ms = 0;
                        if !launch_next_queued(
                            &hub,
                            &root,
                            &pointer,
                            default_workers,
                            &mut active,
                            &mut directory,
                            &mut active_queue_id,
                            &mut running,
                            &mut slice_elapsed_ms,
                            0,
                            false,
                        ) {
                            let final_state = if skip_now {
                                RemoteRunState::Stopped
                            } else {
                                RemoteRunState::Completed
                            };
                            hub.set_state(final_state, None, true);
                        }
                    }
                }
            }
            Ok(None) => {
                hub.abort_generation_requested
                    .store(false, Ordering::Release);
                hub.on_generation_aborted();
                if hub.stop.load(Ordering::Relaxed) {
                    break;
                }
                let skip_now = take_matching_target(&hub.skip_target_queue_id, active_queue_id);
                if skip_now {
                    clear_matching_target(&hub.stop_target_queue_id, active_queue_id);
                    clear_matching_target(&hub.pause_target_queue_id, active_queue_id);
                    running = false;
                    active = None;
                    slice_elapsed_ms = 0;
                    let start_slot = active_queue_id.map_or(0, |qid| {
                        hub.queue_snapshot().rotation_start_slot_after_finish(qid)
                    });
                    if let Some(qid) = active_queue_id.take()
                        && let Err(err) = finish_queue_item(
                            &hub,
                            &root,
                            qid,
                            directory.as_deref(),
                            QueueJobStatus::Skipped,
                            "Ended by user".into(),
                            false,
                        )
                    {
                        hub.set_state(RemoteRunState::Failed, Some(err), true);
                        continue;
                    }
                    if !launch_next_queued(
                        &hub,
                        &root,
                        &pointer,
                        default_workers,
                        &mut active,
                        &mut directory,
                        &mut active_queue_id,
                        &mut running,
                        &mut slice_elapsed_ms,
                        start_slot,
                        false,
                    ) {
                        hub.set_state(RemoteRunState::Stopped, None, true);
                    }
                } else {
                    let snap = hub.queue_snapshot();
                    if (snap.is_yielding() || snap.is_slice_due())
                        && let Some(qid) = active_queue_id.take()
                    {
                        running = false;
                        active = None;
                        slice_elapsed_ms = 0;
                        let start_slot = snap.rotation_start_slot_after_park(qid);
                        if let Err(err) = hub.mutate_queue(|q| {
                            q.park_running(qid);
                            Ok(())
                        }) {
                            hub.set_state(RemoteRunState::Failed, Some(err), true);
                            continue;
                        }
                        if !launch_next_queued(
                            &hub,
                            &root,
                            &pointer,
                            default_workers,
                            &mut active,
                            &mut directory,
                            &mut active_queue_id,
                            &mut running,
                            &mut slice_elapsed_ms,
                            start_slot,
                            true,
                        ) {
                            hub.set_state(RemoteRunState::Paused, None, true);
                        }
                    }
                }
            }
            Err(err) => {
                hub.abort_generation_requested
                    .store(false, Ordering::Release);
                running = false;
                active = None;
                slice_elapsed_ms = 0;
                if let Some(qid) = active_queue_id.take() {
                    let start_slot = hub.queue_snapshot().rotation_start_slot_after_finish(qid);
                    if let Err(save_err) = finish_queue_item(
                        &hub,
                        &root,
                        qid,
                        directory.as_deref(),
                        QueueJobStatus::Failed,
                        err.clone(),
                        false,
                    ) {
                        hub.set_state(RemoteRunState::Failed, Some(save_err), true);
                    } else if !launch_next_queued(
                        &hub,
                        &root,
                        &pointer,
                        default_workers,
                        &mut active,
                        &mut directory,
                        &mut active_queue_id,
                        &mut running,
                        &mut slice_elapsed_ms,
                        start_slot,
                        false,
                    ) {
                        hub.set_state(RemoteRunState::Failed, Some(err), true);
                    }
                } else {
                    hub.set_state(RemoteRunState::Failed, Some(err), true);
                }
            }
        }
    }
}

fn trainer_active_tier(trainer: &Trainer) -> Option<u8> {
    trainer
        .latest()
        .and_then(|g| {
            g.curriculum_graduation
                .as_ref()
                .map(|grad| grad.to_tier)
                .or(g.curriculum_tier)
        })
        .or_else(|| {
            trainer
                .config()
                .case_mix
                .first()
                .and_then(|p| p.curriculum_tier())
        })
}

fn finish_queue_item(
    hub: &Arc<RemoteHub>,
    root: &Path,
    qid: u64,
    run_dir: Option<&Path>,
    status: QueueJobStatus,
    reason: String,
    allow_analyze: bool,
) -> Result<(), String> {
    let report_path = if allow_analyze
        && let Some(dir) = run_dir
        && let Some(item) = hub.queue_snapshot().item(qid).cloned()
        && item.auto_analyze
    {
        run_auto_analyze(root, dir, &item)
    } else {
        None
    };
    hub.mutate_queue(|q| {
        q.mark_finished(qid, status, Some(reason), report_path);
        Ok(())
    })?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn launch_next_queued(
    hub: &Arc<RemoteHub>,
    root: &Path,
    pointer: &Path,
    default_workers: usize,
    active: &mut Option<Trainer>,
    directory: &mut Option<PathBuf>,
    active_queue_id: &mut Option<u64>,
    running: &mut bool,
    slice_elapsed_ms: &mut u64,
    start_slot: usize,
    bypass_pause: bool,
) -> bool {
    while !hub.stop.load(Ordering::Relaxed) {
        let q = hub.queue_snapshot();
        if q.pause_after_current && !bypass_pause {
            return false;
        }
        let Some(qid) = q.next_runnable_in_window(start_slot) else {
            return false;
        };
        let Some(item) = q.item(qid).cloned() else {
            return false;
        };
        match start_queue_item(hub, root, default_workers, &q, &item) {
            Ok((trainer, path, dir_name, newly_created)) => {
                let history = match trainer.history() {
                    Ok(h) => h,
                    Err(err) => {
                        drop(trainer);
                        if newly_created {
                            let _ = fs::remove_dir_all(&path);
                        }
                        if let Err(save_err) = hub.mutate_queue(|q| {
                            q.mark_finished(qid, QueueJobStatus::Failed, Some(err), None);
                            Ok(())
                        }) {
                            hub.set_state(RemoteRunState::Failed, Some(save_err), true);
                            return false;
                        }
                        continue;
                    }
                };
                let task = trainer.config().task;
                let completed = trainer.completed();
                let target = trainer.effective_generations();
                let tier = trainer_active_tier(&trainer);
                let canon_path = canonical_or_owned(&path).to_string_lossy().into_owned();
                let run_id = trainer.run_id().to_string();
                if let Err(err) = hub.mutate_queue(|q| {
                    q.mark_running(qid, task, dir_name.clone(), completed, target, tier);
                    q.set_run_identity(qid, Some(canon_path), Some(run_id));
                    Ok(())
                }) {
                    drop(trainer);
                    if newly_created {
                        let _ = fs::remove_dir_all(&path);
                    }
                    hub.set_state(RemoteRunState::Failed, Some(err), true);
                    return false;
                }
                if path.parent() == Some(root) && dir_name.starts_with("run-") {
                    let _ = write_pointer(root, pointer, &dir_name);
                }
                hub.apply_loaded_trainer(&trainer, history, RemoteRunState::Running);
                hub.skip_target_queue_id
                    .store(TARGET_NONE, Ordering::Release);
                hub.stop_target_queue_id
                    .store(TARGET_NONE, Ordering::Release);
                hub.pause_target_queue_id
                    .store(TARGET_NONE, Ordering::Release);
                hub.abort_generation_requested
                    .store(false, Ordering::Release);
                *active = Some(trainer);
                *directory = Some(path);
                *active_queue_id = Some(qid);
                *running = true;
                *slice_elapsed_ms = 0;
                return true;
            }
            Err(err) => {
                if let Err(save_err) = hub.mutate_queue(|q| {
                    q.mark_finished(qid, QueueJobStatus::Failed, Some(err), None);
                    Ok(())
                }) {
                    hub.set_state(RemoteRunState::Failed, Some(save_err), true);
                    return false;
                }
            }
        }
    }
    false
}

fn verify_expected_run_id(item: &QueueItem, actual_run_id: &str) -> Result<(), String> {
    if let Some(expected) = item.run_id.as_deref()
        && expected != actual_run_id
    {
        return Err(format!(
            "Saved run identity mismatch (expected {expected}, found {actual_run_id})"
        ));
    }
    Ok(())
}

fn resolve_item_run_dir(
    hub: &Arc<RemoteHub>,
    root: &Path,
    queue: &QueueSnapshot,
    item: &QueueItem,
) -> Option<PathBuf> {
    if let Some(path_str) = item.run_dir_path.as_deref() {
        let p = PathBuf::from(path_str);
        return p.is_dir().then_some(p);
    }
    item.run_dir_name
        .as_deref()
        .and_then(|name| resolve_queue_run_dir(hub, root, queue, name))
}

fn start_queue_item(
    hub: &Arc<RemoteHub>,
    root: &Path,
    default_workers: usize,
    queue: &QueueSnapshot,
    item: &QueueItem,
) -> Result<(Trainer, PathBuf, String, bool), String> {
    // If this job already started earlier and was parked/preempted by a reorder
    // or time-slice, reopen its exact directory (preferring persisted `run_dir_path`)
    // and verify `run_id` so basename collisions cannot load another run.
    if item.run_dir_path.is_some() || item.run_dir_name.is_some() {
        let display_ref = item
            .run_dir_path
            .as_deref()
            .or(item.run_dir_name.as_deref())
            .unwrap_or("run");
        let dir = resolve_item_run_dir(hub, root, queue, item)
            .ok_or_else(|| format!("Parked run '{display_ref}' no longer exists"))?;
        let trainer = Trainer::resume(dir.clone())?;
        verify_expected_run_id(item, trainer.run_id())?;
        if trainer.completed() >= trainer.effective_generations() {
            return Err(format!(
                "Run '{display_ref}' already reached {} generations",
                trainer.completed()
            ));
        }
        let dir_name = dir
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(display_ref)
            .to_string();
        return Ok((trainer, dir, dir_name, false));
    }
    match &item.spec {
        QueueJobSpec::Train { config, seed } => {
            let mut config = config.clone();
            if config.workers == 0 && default_workers > 0 {
                config.workers = default_workers;
            }
            config.validate()?;
            let seeds = match seed {
                None => Vec::new(),
                Some(RunSeedSource::Run { run_name, mode }) => {
                    let dir = resolve_queue_run_dir(hub, root, queue, run_name)
                        .ok_or_else(|| format!("Seed run '{run_name}' not found"))?;
                    let seed_data = Trainer::load_seed_from_run(&dir, *mode, config.population)?;
                    Trainer::apply_run_seed_tier(&mut config, &seed_data, *mode);
                    seed_data.genomes
                }
            };
            let slug = safe_slug(&item.label);
            let (trainer, path, dir_name) =
                create_named_managed_run_without_pointer(root, &slug, config, seeds)?;
            Ok((trainer, path, dir_name, true))
        }
        QueueJobSpec::Resume {
            run_name,
            target_generations,
            add_generations,
        } => {
            let dir = resolve_queue_run_dir(hub, root, queue, run_name)
                .ok_or_else(|| format!("Resume run '{run_name}' not found"))?;
            let probe = Trainer::probe_run(&dir)?;
            let desired = match (target_generations, add_generations) {
                (Some(target), _) => Some(*target),
                (None, Some(add)) => Some(
                    probe
                        .completed
                        .saturating_add(*add)
                        .min(crate::trainer::MAX_GENERATIONS),
                ),
                (None, None) => None,
            };
            if let Some(target) = desired {
                if target <= probe.completed {
                    return Err(format!(
                        "Run '{run_name}' already reached {} generations (requested target {target})",
                        probe.completed
                    ));
                }
                let current_cap = probe
                    .pending
                    .as_ref()
                    .map_or(probe.config.generations, |(c, _)| c.generations);
                if target != current_cap {
                    Trainer::try_modify_edit(&dir, |cfg| {
                        cfg.generations = target;
                        Ok(())
                    })?;
                }
            }
            let trainer = Trainer::resume(dir.clone())?;
            if trainer.completed() >= trainer.effective_generations() {
                return Err(format!(
                    "Run '{run_name}' already reached {} generations",
                    trainer.completed()
                ));
            }
            let dir_name = dir
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(run_name)
                .to_string();
            Ok((trainer, dir, dir_name, false))
        }
    }
}

fn resolve_queue_run_dir(
    hub: &Arc<RemoteHub>,
    root: &Path,
    queue: &QueueSnapshot,
    run_name: &str,
) -> Option<PathBuf> {
    let trimmed = run_name.trim();
    if let Some(prior) = queue.resolve_prior_job_run_name(trimmed)
        && let Some(dir) = resolve_direct_run_dir(hub, root, &prior)
    {
        return Some(dir);
    }
    resolve_direct_run_dir(hub, root, trimmed)
}

fn resolve_direct_run_dir(hub: &Arc<RemoteHub>, root: &Path, name: &str) -> Option<PathBuf> {
    if let Some((dir, _)) = hub.resolve_named_run_dir(name)
        && dir.is_dir()
    {
        return Some(dir);
    }
    let path = Path::new(name);
    if path.is_absolute() && path.is_dir() {
        return Some(path.to_path_buf());
    }
    if path.components().count() == 1 {
        let candidate = root.join(name);
        if candidate.is_dir() {
            return Some(candidate);
        }
    }
    None
}

fn run_auto_analyze(root: &Path, run_dir: &Path, item: &QueueItem) -> Option<String> {
    let reports_dir = root.join("reports");
    if fs::create_dir_all(&reports_dir).is_err() {
        return None;
    }
    let pool = EpisodePool::new(WorkerConfig::default()).ok();
    let cases_per_pattern = if item.task == Some(engine_common::CreatureTask::NesSmbGym) {
        8
    } else {
        4
    };
    let config = AnalysisConfig {
        suite: AnalysisSuite::Auto,
        seed: 1,
        cases_per_pattern,
        population_sample: 12,
        archive_points: 4,
        untrained_count: 3,
        probe_observations: 64,
        include_lesions: true,
    };
    let report = match duck_analysis::analyze_runs(&[run_dir.to_path_buf()], &config, pool.as_ref())
    {
        Ok(report) => report,
        Err(err) => {
            eprintln!("Auto-analyze failed for queue job #{}: {err}", item.id);
            return None;
        }
    };
    let stem = format!("{}-q{}", safe_slug(&item.label), item.id);
    let md_path = reports_dir.join(format!("{stem}.md"));
    let json_path = reports_dir.join(format!("{stem}.json"));
    let md = duck_analysis::format::render_markdown(&report);
    if fs::write(&md_path, md).is_err() {
        return None;
    }
    if let Ok(json) = serde_json::to_vec_pretty(&report) {
        let _ = fs::write(&json_path, json);
    }
    Some(format!("reports/{stem}.md"))
}

fn delete_stale_runs(root: &Path) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if entry.file_name().to_string_lossy().starts_with("run-")
            && path.is_dir()
            && let Ok(Some(why)) = Trainer::delete_if_stale_with_reason(&path)
        {
            eprintln!(
                "Removed stale run '{}' during roll-forward startup: {why}",
                entry.file_name().to_string_lossy().escape_default()
            );
        }
    }
}

fn write_pointer(root: &Path, pointer: &Path, id: &str) -> Result<(), String> {
    let mut latest = tempfile::NamedTempFile::new_in(root).map_err(|e| e.to_string())?;
    latest.write_all(id.as_bytes()).map_err(|e| e.to_string())?;
    latest.persist(pointer).map_err(|e| e.to_string())?;
    Ok(())
}

fn create_managed_run_without_pointer(
    root: &Path,
    config: TrainerConfig,
    seeds: Vec<C3Genome>,
) -> Result<(Trainer, PathBuf), String> {
    fs::create_dir_all(root).map_err(|e| e.to_string())?;
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    let id = format!("run-{nonce}");
    let path = root.join(&id);
    let trainer = if seeds.is_empty() {
        Trainer::new(config, path.clone())?
    } else {
        Trainer::seeded(config, path.clone(), seeds)?
    };
    Ok((trainer, path))
}

fn create_named_managed_run_without_pointer(
    root: &Path,
    slug: &str,
    config: TrainerConfig,
    seeds: Vec<C3Genome>,
) -> Result<(Trainer, PathBuf, String), String> {
    fs::create_dir_all(root).map_err(|e| e.to_string())?;
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_secs();
    let mut id = format!("run-{slug}-{secs}");
    if root.join(&id).exists() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_nanos();
        id = format!("run-{slug}-{nanos}");
    }
    let path = root.join(&id);
    let trainer = if seeds.is_empty() {
        Trainer::new(config, path.clone())?
    } else {
        Trainer::seeded(config, path.clone(), seeds)?
    };
    Ok((trainer, path, id))
}
