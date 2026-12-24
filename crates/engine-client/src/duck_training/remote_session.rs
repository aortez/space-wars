//! Active remote training connection state held by the Duck Training view.

use super::State;
use engine_agent::{
    remote::{
        EditPatch, RemoteClient, RemoteHandle, RemoteRunState, ServerCapabilities, WatchableRun,
    },
    trainer::TrainerConfig,
    training_workers::{SystemMetrics, WorkerSnapshot, available_workers},
};

pub(super) struct RemoteSession {
    pub client: RemoteClient,
    pub handle: RemoteHandle,
    pub address: String,
    pub host_name: String,
    pub connected: bool,
    pub contract_match: bool,
    pub capabilities: ServerCapabilities,
    pub requested_read_only: bool,
    pub effective_read_only: bool,
    pub server_locked_read_only: bool,
    pub available_workers: usize,
    pub available_runs: Vec<WatchableRun>,
    pub last_worker_snapshot: Option<WorkerSnapshot>,
    pub last_host_cpu: Option<f64>,
    pub last_host_system: SystemMetrics,
}

impl RemoteSession {
    pub fn connect(address: String, host_name: String, read_only: bool) -> Self {
        let client = RemoteClient::connect(address.clone(), read_only);
        let handle = client.handle();
        Self {
            client,
            handle,
            address,
            host_name,
            connected: false,
            contract_match: true,
            capabilities: ServerCapabilities {
                can_start_run: false,
                can_control_lifecycle: false,
                can_edit: false,
                can_queue: false,
            },
            requested_read_only: read_only,
            effective_read_only: read_only,
            server_locked_read_only: false,
            available_workers: available_workers(),
            available_runs: Vec::new(),
            last_worker_snapshot: None,
            last_host_cpu: None,
            last_host_system: SystemMetrics::default(),
        }
    }

    pub fn active_run(&self) -> Option<&WatchableRun> {
        self.available_runs
            .iter()
            .find(|r| r.selected)
            .or_else(|| self.available_runs.first())
    }

    pub fn can_control(&self) -> bool {
        self.connected && !self.effective_read_only && self.capabilities.can_control_lifecycle
    }

    pub fn can_edit(&self) -> bool {
        self.connected && !self.effective_read_only && self.capabilities.can_edit
    }

    pub fn can_start(&self) -> bool {
        self.connected && !self.effective_read_only && self.capabilities.can_start_run
    }
}

pub(super) fn map_remote_state(state: RemoteRunState) -> State {
    match state {
        RemoteRunState::Idle => State::RemoteIdle,
        RemoteRunState::Running => State::Running,
        RemoteRunState::Pausing => State::Pausing,
        RemoteRunState::Paused => State::Paused,
        RemoteRunState::Stopping => State::Stopping,
        RemoteRunState::Stopped => State::Stopped,
        RemoteRunState::Completed => State::Completed,
        RemoteRunState::Failed => State::Failed,
    }
}

pub(super) fn field_to_edit_patch(field: usize, config: &TrainerConfig) -> EditPatch {
    match field {
        0 => EditPatch {
            population: Some(config.population),
            ..Default::default()
        },
        1 => EditPatch {
            perturbations: Some(config.perturbations),
            ..Default::default()
        },
        2 => EditPatch {
            sigma: Some(config.sigma),
            ..Default::default()
        },
        3 => EditPatch {
            tournament: Some(config.tournament),
            ..Default::default()
        },
        4 => EditPatch {
            case_mix: Some(config.case_mix.clone()),
            auto_curriculum: Some(config.auto_curriculum),
            ..Default::default()
        },
        5 => EditPatch {
            workers: Some(config.workers),
            target_cpu_percent: Some(config.target_cpu_percent),
            ..Default::default()
        },
        _ => EditPatch {
            generations: Some(config.generations),
            ..Default::default()
        },
    }
}
