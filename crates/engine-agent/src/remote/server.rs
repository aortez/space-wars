//! Headless TCP server hosting a live Clock duck `Trainer` for one or more
//! remote attached UI heads. Supports both persistent managed mode
//! (`engine-agent serve`) and ad-hoc attached CLI mode (`train/resume --serve`).

use super::{
    discovery::{MdnsPublisher, default_host_name},
    wire::{
        ClientMsg, EditPatch, PROTOCOL_VERSION, RemoteEditOutcome, RemoteRunState, ResponsePayload,
        ServerCapabilities, ServerMsg, SnapshotPayload, WatchableRun, encode_frame, read_message,
    },
};
use crate::{
    duck_analysis::{self, ANALYSIS_CANCELLED, AnalysisConfig, AnalysisReport},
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
}

struct HubState {
    run_state: RemoteRunState,
    run_dir: Option<PathBuf>,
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
    runs: Vec<WatchableRun>,
    clients: Vec<ClientSink>,
}

impl Default for HubState {
    fn default() -> Self {
        Self {
            run_state: RemoteRunState::Idle,
            run_dir: None,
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
            runs: Vec::new(),
            clients: Vec::new(),
        }
    }
}

impl HubState {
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

    fn build_snapshot(&self, known_run_id: Option<&str>, since_generation: u32) -> ServerMsg {
        let same_run = known_run_id.is_some() && known_run_id == self.run_id.as_deref();
        let (history_from, history) = if same_run && since_generation > 0 {
            let slice: Vec<GenerationSummary> = self
                .history
                .iter()
                .filter(|g| g.generation > since_generation)
                .cloned()
                .collect();
            (since_generation, slice)
        } else {
            (0, self.history.clone())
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

    fn broadcast(&mut self, message: &ServerMsg, droppable: bool) {
        let Ok(frame) = encode_frame(message) else {
            return;
        };
        let frame = Arc::new(frame);
        self.clients.retain(|client| {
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
}

enum OwnerCmd {
    Start {
        config: TrainerConfig,
        reply: Sender<Result<(), String>>,
    },
    Pause {
        reply: Sender<Result<(), String>>,
    },
    Resume {
        reply: Sender<Result<(), String>>,
    },
    Stop {
        reply: Sender<Result<(), String>>,
    },
    Shutdown,
}

#[derive(Default)]
struct AttachedGate {
    pause_requested: bool,
    stop_requested: bool,
    paused: bool,
}

pub(super) type SelectRunRequest = (String, Sender<Result<(), String>>);

pub(super) struct RemoteHub {
    pub(super) host_name: String,
    capabilities: ServerCapabilities,
    server_read_only: bool,
    pub(super) stop: Arc<AtomicBool>,
    next_client_id: AtomicU64,
    state: Mutex<HubState>,
    owner_tx: Mutex<Option<Sender<OwnerCmd>>>,
    select_run_tx: Mutex<Option<Sender<SelectRunRequest>>>,
    attached_gate: Mutex<AttachedGate>,
    attached_cv: Condvar,
    insights_cancels: Mutex<HashMap<(u64, u64), Arc<AtomicBool>>>,
}

impl RemoteHub {
    pub(super) fn new_with_select(
        host_name: String,
        capabilities: ServerCapabilities,
        server_read_only: bool,
        select_run_tx: Option<Sender<SelectRunRequest>>,
    ) -> Arc<Self> {
        Arc::new(Self {
            host_name,
            capabilities,
            server_read_only,
            stop: Arc::new(AtomicBool::new(false)),
            next_client_id: AtomicU64::new(1),
            state: Mutex::new(HubState::default()),
            owner_tx: Mutex::new(None),
            select_run_tx: Mutex::new(select_run_tx),
            attached_gate: Mutex::new(AttachedGate::default()),
            attached_cv: Condvar::new(),
            insights_cancels: Mutex::new(HashMap::new()),
        })
    }

    fn new(
        host_name: String,
        capabilities: ServerCapabilities,
        server_read_only: bool,
        owner_tx: Option<Sender<OwnerCmd>>,
    ) -> Arc<Self> {
        Arc::new(Self {
            host_name,
            capabilities,
            server_read_only,
            stop: Arc::new(AtomicBool::new(false)),
            next_client_id: AtomicU64::new(1),
            state: Mutex::new(HubState::default()),
            owner_tx: Mutex::new(owner_tx),
            select_run_tx: Mutex::new(None),
            attached_gate: Mutex::new(AttachedGate::default()),
            attached_cv: Condvar::new(),
            insights_cancels: Mutex::new(HashMap::new()),
        })
    }

    pub(super) fn set_runs(&self, runs: Vec<WatchableRun>) {
        let mut hub = self.state.lock().unwrap();
        if hub.runs == runs {
            return;
        }
        hub.runs = runs.clone();
        hub.broadcast(&ServerMsg::Runs { runs }, false);
    }

    pub(super) fn set_watched_snapshot(
        &self,
        dir: PathBuf,
        probe: &crate::trainer::WatchedRunState,
        history: Vec<GenerationSummary>,
        latest: Option<Generation>,
        state: RemoteRunState,
    ) {
        let mut hub = self.state.lock().unwrap();
        hub.run_state = state;
        hub.run_dir = Some(dir);
        hub.run_id = Some(probe.run_id.clone());
        hub.config = Some(probe.config.clone());
        hub.pending = probe.pending.clone();
        hub.completed = probe.completed;
        hub.history = history;
        hub.latest_generation = latest.map(Arc::new);
        hub.live_genomes.clear();
        if let Some(latest_rec) = hub.latest_generation.clone() {
            hub.cache_generation_genomes(&latest_rec);
        }
        hub.scoring_generation = probe.active_generation;
        hub.workers = None;
        hub.latest_visit_source = None;
        hub.last_live_replay = None;
        hub.error = None;
        let snapshot = hub.build_snapshot(None, 0);
        hub.broadcast(&snapshot, false);
    }

    pub(super) fn update_watched_progress(
        &self,
        probe: &crate::trainer::WatchedRunState,
        new_summaries: Vec<GenerationSummary>,
        latest: Option<Generation>,
        state: RemoteRunState,
    ) {
        let mut hub = self.state.lock().unwrap();
        let prev_state = hub.run_state;
        let prev_pending = hub.pending.clone();
        hub.run_state = state;
        hub.config = Some(probe.config.clone());
        hub.pending = probe.pending.clone();
        hub.scoring_generation = probe.active_generation;
        for rec in new_summaries {
            if hub
                .history
                .last()
                .is_none_or(|last| last.generation < rec.generation)
            {
                hub.history.push(rec);
            }
        }
        if let Some(gen_rec) = latest {
            hub.completed = gen_rec.generation;
            hub.cache_generation_genomes(&gen_rec);
            hub.latest_generation = Some(Arc::new(gen_rec.clone()));
            hub.broadcast(
                &ServerMsg::GenerationFinished {
                    generation: Box::new(gen_rec),
                },
                false,
            );
        } else {
            hub.completed = probe.completed;
        }
        if hub.pending != prev_pending {
            let pending = hub.pending.clone();
            hub.broadcast(&ServerMsg::PendingChanged { pending }, false);
        }
        if hub.run_state != prev_state {
            let next_state = hub.run_state;
            hub.broadcast(
                &ServerMsg::StateChanged {
                    state: next_state,
                    error: None,
                },
                false,
            );
        }
    }

    pub(super) fn clear_watched(&self, message: Option<String>) {
        let mut hub = self.state.lock().unwrap();
        let changed = hub.run_dir.is_some() || hub.error != message;
        hub.run_state = RemoteRunState::Idle;
        hub.run_dir = None;
        hub.run_id = None;
        hub.config = None;
        hub.pending = None;
        hub.completed = 0;
        hub.history.clear();
        hub.latest_generation = None;
        hub.scoring_generation = None;
        hub.error = message;
        if changed {
            let snapshot = hub.build_snapshot(None, 0);
            hub.broadcast(&snapshot, false);
        }
    }

    pub(super) fn current_watched_state(&self) -> (Option<PathBuf>, u32, Option<String>) {
        let hub = self.state.lock().unwrap();
        (hub.run_dir.clone(), hub.completed, hub.run_id.clone())
    }

    fn effective_capabilities(&self, client_read_only: bool) -> ServerCapabilities {
        if self.server_read_only || client_read_only {
            ServerCapabilities {
                can_start_run: false,
                can_control_lifecycle: false,
                can_edit: false,
            }
        } else {
            self.capabilities
        }
    }

    fn set_loaded_trainer(&self, trainer: &Trainer, state: RemoteRunState) -> Result<(), String> {
        let history = trainer.history()?;
        let mut hub = self.state.lock().unwrap();
        hub.run_state = state;
        hub.run_dir = Some(trainer.directory().to_path_buf());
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
        let snapshot = hub.build_snapshot(None, 0);
        hub.broadcast(&snapshot, false);
        Ok(())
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
        hub.broadcast(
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
        hub.broadcast(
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
        hub.broadcast(&ServerMsg::StateChanged { state, error }, false);
    }

    fn tick_status(&self, sampler: &mut HostSampler) {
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
        let msg = ServerMsg::Status {
            worker_snapshot,
            host_cpu_percent: cpu_pct,
            host_system: sys,
            latest_visit: latest_visit.map(|r| Box::new((*r).clone())),
        };
        hub.broadcast(&msg, true);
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

    fn handle_modify_edit(&self, patch: EditPatch) -> ResponsePayload {
        let run_dir = self.state.lock().unwrap().run_dir.clone();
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
                if let Some(ref p) = pending {
                    let mut hub = self.state.lock().unwrap();
                    hub.pending = Some(p.clone());
                    hub.broadcast(
                        &ServerMsg::PendingChanged {
                            pending: Some(p.clone()),
                        },
                        false,
                    );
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
        config: WorkerConfig,
        persist_edit: bool,
    ) -> ResponsePayload {
        let (workers, run_dir) = {
            let hub = self.state.lock().unwrap();
            (hub.workers.clone(), hub.run_dir.clone())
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
        if let Some(ref p) = pending {
            let mut hub = self.state.lock().unwrap();
            hub.pending = Some(p.clone());
            hub.broadcast(
                &ServerMsg::PendingChanged {
                    pending: Some(p.clone()),
                },
                false,
            );
        }
        ResponsePayload::EditApplied { outcome, pending }
    }

    fn handle_get_genome(&self, genome_id: &str) -> ResponsePayload {
        let (cached, run_dir) = {
            let hub = self.state.lock().unwrap();
            (hub.find_live_genome(genome_id), hub.run_dir.clone())
        };
        if let Some(genome) = cached {
            return match genome_to_wire_json(&genome) {
                Ok(genome_json) => ResponsePayload::Genome {
                    genome_id: genome_id.to_string(),
                    genome_json,
                },
                Err(message) => ResponsePayload::Error { message },
            };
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

    fn handle_get_champion(&self) -> ResponsePayload {
        let run_dir = self.state.lock().unwrap().run_dir.clone();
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

    fn handle_get_archive(&self) -> ResponsePayload {
        let run_dir = self.state.lock().unwrap().run_dir.clone();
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

    fn handle_get_replay(&self, generation: Option<u32>) -> ResponsePayload {
        let run_dir = self.state.lock().unwrap().run_dir.clone();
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
        let run_dir = self.state.lock().unwrap().run_dir.clone();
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
    // First message must be `ClientMsg::Hello` within ~5 seconds.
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
    let effective_read_only = hub.server_read_only || client_read_only;
    let welcome = ServerMsg::Welcome {
        protocol: PROTOCOL_VERSION,
        host_name: hub.host_name.clone(),
        contract_match,
        server_contract,
        capabilities: hub.effective_capabilities(client_read_only),
        effective_read_only,
        available_workers: available_workers(),
    };
    if !send_critical(&tx, &welcome) {
        return;
    }
    {
        let mut state = hub.state.lock().unwrap();
        let snapshot = state.build_snapshot(known_run_id.as_deref(), since_generation);
        if !send_critical(&tx, &snapshot) {
            return;
        }
        if !state.runs.is_empty()
            && !send_critical(
                &tx,
                &ServerMsg::Runs {
                    runs: state.runs.clone(),
                },
            )
        {
            return;
        }
        state.clients.push(ClientSink {
            id: client_id,
            tx: tx.clone(),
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
                let effective = hub.server_read_only || client_read_only;
                let _ = send_critical(
                    &tx,
                    &ServerMsg::Welcome {
                        protocol: PROTOCOL_VERSION,
                        host_name: hub.host_name.clone(),
                        contract_match,
                        server_contract: Trainer::current_contract(),
                        capabilities: hub.effective_capabilities(client_read_only),
                        effective_read_only: effective,
                        available_workers: available_workers(),
                    },
                );
            }
            ClientMsg::Ping => {
                if !send_critical(&tx, &ServerMsg::Pong) {
                    break;
                }
            }
            ClientMsg::Start { request_id, config } => {
                if !hub.effective_capabilities(client_read_only).can_start_run {
                    send_response(
                        &tx,
                        request_id,
                        ResponsePayload::Error {
                            message: "Starting a new run is disabled on this connection".into(),
                        },
                    );
                    continue;
                }
                let payload = dispatch_owner_cmd(hub, |reply| OwnerCmd::Start { config, reply });
                send_response(&tx, request_id, payload);
            }
            ClientMsg::Pause { request_id } => {
                if !hub
                    .effective_capabilities(client_read_only)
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
                    let is_scoring = hub.state.lock().unwrap().scoring_generation.is_some();
                    if is_scoring {
                        hub.set_state(RemoteRunState::Pausing, None, false);
                        let (reply_tx, _reply_rx) = mpsc::channel();
                        if owner_tx.send(OwnerCmd::Pause { reply: reply_tx }).is_ok() {
                            ResponsePayload::Ok
                        } else {
                            ResponsePayload::Error {
                                message: "Trainer owner stopped".into(),
                            }
                        }
                    } else {
                        dispatch_owner_cmd(hub, |reply| OwnerCmd::Pause { reply })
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
                if !hub
                    .effective_capabilities(client_read_only)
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
                if !hub
                    .effective_capabilities(client_read_only)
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
                    let is_scoring = hub.state.lock().unwrap().scoring_generation.is_some();
                    if is_scoring {
                        hub.set_state(RemoteRunState::Stopping, None, false);
                        let (reply_tx, _reply_rx) = mpsc::channel();
                        if owner_tx.send(OwnerCmd::Stop { reply: reply_tx }).is_ok() {
                            ResponsePayload::Ok
                        } else {
                            ResponsePayload::Error {
                                message: "Trainer owner stopped".into(),
                            }
                        }
                    } else {
                        dispatch_owner_cmd(hub, |reply| OwnerCmd::Stop { reply })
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
                if !hub.effective_capabilities(client_read_only).can_edit {
                    send_response(
                        &tx,
                        request_id,
                        ResponsePayload::Error {
                            message: "Connection is read-only".into(),
                        },
                    );
                    continue;
                }
                let payload = hub.handle_modify_edit(patch);
                send_response(&tx, request_id, payload);
            }
            ClientMsg::ConfigureWorkers {
                request_id,
                config,
                persist_edit,
            } => {
                if !hub.effective_capabilities(client_read_only).can_edit {
                    send_response(
                        &tx,
                        request_id,
                        ResponsePayload::Error {
                            message: "Connection is read-only".into(),
                        },
                    );
                    continue;
                }
                let payload = hub.handle_configure_workers(config, persist_edit);
                send_response(&tx, request_id, payload);
            }
            ClientMsg::GetGenome {
                request_id,
                genome_id,
            } => {
                let payload = hub.handle_get_genome(&genome_id);
                send_response(&tx, request_id, payload);
            }
            ClientMsg::GetChampion { request_id } => {
                let payload = hub.handle_get_champion();
                send_response(&tx, request_id, payload);
            }
            ClientMsg::GetArchive { request_id } => {
                let payload = hub.handle_get_archive();
                send_response(&tx, request_id, payload);
            }
            ClientMsg::GetReplay {
                request_id,
                generation,
            } => {
                let payload = hub.handle_get_replay(generation);
                send_response(&tx, request_id, payload);
            }
            ClientMsg::StartInsights { request_id, config } => {
                hub.spawn_insights(client_id, request_id, config, tx.clone());
            }
            ClientMsg::CancelInsights { request_id } => {
                hub.cancel_insights(client_id, request_id);
            }
            ClientMsg::SelectRun { request_id, name } => {
                let payload = dispatch_select_run(hub, name);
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

fn dispatch_select_run(hub: &Arc<RemoteHub>, name: String) -> ResponsePayload {
    let tx = hub.select_run_tx.lock().unwrap().clone();
    let Some(tx) = tx else {
        return ResponsePayload::Error {
            message: "Server does not expose selectable runs".into(),
        };
    };
    let (reply_tx, reply_rx) = mpsc::channel();
    if tx.send((name, reply_tx)).is_err() {
        return ResponsePayload::Error {
            message: "Watch poller stopped".into(),
        };
    }
    match reply_rx.recv_timeout(Duration::from_secs(10)) {
        Ok(Ok(())) => ResponsePayload::Ok,
        Ok(Err(message)) => ResponsePayload::Error { message },
        Err(_) => ResponsePayload::Error {
            message: "Timed out switching watched run".into(),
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
                while !tick_hub.stop.load(Ordering::Relaxed) {
                    tick_hub.tick_status(&mut sampler);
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
        };
        let hub = RemoteHub::new(host_name, capabilities, options.read_only, None);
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
        };
        let (owner_tx, owner_rx) = mpsc::channel();
        let hub = RemoteHub::new(
            host_name,
            capabilities,
            options.serve.read_only,
            Some(owner_tx),
        );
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
    delete_stale_runs(&root);

    let mut active: Option<Trainer> = None;
    let mut directory: Option<PathBuf> = None;
    let mut running = false;

    if let Ok(id) = fs::read_to_string(&pointer) {
        let trimmed = id.trim();
        if Path::new(trimmed).components().count() == 1
            && trimmed.starts_with("run-")
            && root.join(trimmed).is_dir()
        {
            let path = root.join(trimmed);
            match Trainer::resume(path.clone()) {
                Ok(trainer) => {
                    let complete = trainer.completed() >= trainer.config().generations;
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

    if directory.is_none() && auto_start {
        match create_managed_run(&root, &pointer, default_config) {
            Ok((trainer, path)) => {
                if let Err(err) = hub.set_loaded_trainer(&trainer, RemoteRunState::Running) {
                    hub.set_state(RemoteRunState::Failed, Some(err), true);
                } else {
                    directory = Some(path);
                    active = Some(trainer);
                    running = true;
                }
            }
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
                OwnerCmd::Start { config, reply } => {
                    if running {
                        let _ = reply.send(Err(
                            "Pause or stop the active run before starting a new one".into(),
                        ));
                        continue;
                    }
                    let res = config
                        .validate()
                        .and_then(|()| create_managed_run(&root, &pointer, config))
                        .and_then(|(trainer, path)| {
                            hub.set_loaded_trainer(&trainer, RemoteRunState::Running)?;
                            Ok((trainer, path))
                        });
                    match res {
                        Ok((trainer, path)) => {
                            active = Some(trainer);
                            directory = Some(path);
                            running = true;
                            let _ = reply.send(Ok(()));
                        }
                        Err(err) => {
                            let _ = reply.send(Err(err));
                        }
                    }
                }
                OwnerCmd::Pause { reply } => {
                    running = false;
                    let complete = active
                        .as_ref()
                        .is_some_and(|t| t.completed() >= t.config().generations);
                    if complete {
                        active = None;
                        hub.set_state(RemoteRunState::Completed, None, true);
                    } else if active.is_some() || directory.is_some() {
                        hub.set_state(RemoteRunState::Paused, None, true);
                    }
                    let _ = reply.send(Ok(()));
                }
                OwnerCmd::Stop { reply } => {
                    running = false;
                    let complete = active
                        .as_ref()
                        .is_some_and(|t| t.completed() >= t.config().generations);
                    active = None;
                    if complete {
                        hub.set_state(RemoteRunState::Completed, None, true);
                    } else if directory.is_some() {
                        hub.set_state(RemoteRunState::Stopped, None, true);
                    }
                    let _ = reply.send(Ok(()));
                }
                OwnerCmd::Resume { reply } => {
                    if active.is_none()
                        && let Some(path) = &directory
                    {
                        match Trainer::resume(path.clone()) {
                            Ok(trainer) => {
                                if let Err(err) =
                                    hub.set_loaded_trainer(&trainer, RemoteRunState::Running)
                                {
                                    let _ = reply.send(Err(err));
                                    continue;
                                }
                                active = Some(trainer);
                            }
                            Err(err) => {
                                hub.set_state(RemoteRunState::Failed, Some(err.clone()), true);
                                let _ = reply.send(Err(err));
                                continue;
                            }
                        }
                    }
                    if active.is_some() {
                        running = true;
                        hub.set_state(RemoteRunState::Running, None, false);
                        let _ = reply.send(Ok(()));
                    } else {
                        let _ = reply.send(Err("No saved run to resume".into()));
                    }
                }
            }
            continue;
        }

        let Some(trainer) = active.as_mut() else {
            running = false;
            continue;
        };
        if trainer.completed() >= trainer.config().generations {
            running = false;
            active = None;
            hub.set_state(RemoteRunState::Completed, None, true);
            continue;
        }

        let workers = trainer.worker_control();
        let scoring_hub = Arc::clone(&hub);
        match trainer.run_generation_live(|generation, settings, latest| {
            scoring_hub.on_scoring(generation, settings.clone(), workers.clone(), latest);
        }) {
            Ok(generation) => {
                hub.on_finished(&generation);
            }
            Err(err) => {
                running = false;
                active = None;
                hub.set_state(RemoteRunState::Failed, Some(err), true);
            }
        }
    }
}

fn delete_stale_runs(root: &Path) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().starts_with("run-") && entry.path().is_dir() {
            let _ = Trainer::delete_if_stale(&entry.path());
        }
    }
}

fn create_managed_run(
    root: &Path,
    pointer: &Path,
    config: TrainerConfig,
) -> Result<(Trainer, PathBuf), String> {
    fs::create_dir_all(root).map_err(|e| e.to_string())?;
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    let id = format!("run-{nonce}");
    let path = root.join(&id);
    let trainer = Trainer::new(config, path.clone())?;
    let mut latest = tempfile::NamedTempFile::new_in(root).map_err(|e| e.to_string())?;
    latest.write_all(id.as_bytes()).map_err(|e| e.to_string())?;
    latest.persist(pointer).map_err(|e| e.to_string())?;
    Ok((trainer, path))
}
