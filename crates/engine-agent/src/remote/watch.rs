//! Non-invasive remote watcher server (`engine-agent watch <PATH>...`).
//! Streams any existing Clock duck run directory — whether an already-running
//! background `engine-agent train` job or an old saved/completed run — without
//! acquiring `worker.lock` or disturbing the running trainer.

use super::{
    discovery::default_host_name,
    server::{NetworkRuntime, RemoteHub, ServeOptions},
    wire::{RemoteRunState, ServerCapabilities, WatchableRun},
};
use crate::trainer::{Trainer, WatchedRunState};
use std::{
    collections::BTreeSet,
    fs,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::Ordering,
        mpsc::{self, Receiver, Sender},
    },
    thread::{self, JoinHandle},
    time::{Duration, SystemTime},
};

const WATCH_POLL: Duration = Duration::from_secs(1);

#[derive(Debug, Clone)]
pub struct WatchServeOptions {
    /// One or more run directories or parent folders containing run subdirectories.
    pub paths: Vec<PathBuf>,
    pub serve: ServeOptions,
}

#[derive(Debug, Clone)]
struct DiscoveredRun {
    name: String,
    dir: PathBuf,
    probe: WatchedRunState,
    mtime: SystemTime,
}

/// Non-invasive TCP server that tails live background runs and serves old saved runs.
pub struct WatchServer {
    hub: Arc<RemoteHub>,
    net: NetworkRuntime,
    watch_thread: Option<JoinHandle<()>>,
}

impl WatchServer {
    pub fn start(options: WatchServeOptions) -> Result<Self, String> {
        if options.paths.is_empty() {
            return Err("Provide at least one run directory or parent folder to watch".into());
        }
        let host_name = options
            .serve
            .host_name
            .clone()
            .unwrap_or_else(default_host_name);
        // Watching never owns `worker.lock` so lifecycle Start/Pause/Stop are disabled,
        // while cross-process `pending-edit.json` edits stay available on live runs
        // unless `--read-only` is set.
        let capabilities = ServerCapabilities {
            can_start_run: false,
            can_control_lifecycle: false,
            can_edit: true,
        };
        let (select_tx, select_rx) = mpsc::channel();
        let hub = RemoteHub::new_with_select(
            host_name,
            capabilities,
            options.serve.read_only,
            Some(select_tx),
        );

        // Perform initial scan synchronously so the first client sees the run immediately.
        let initial_runs = discover_runs(&options.paths);
        let mut selected_name = initial_runs.first().map(|r| r.name.clone());
        sync_runs_and_selection(&hub, &initial_runs, &mut selected_name, true);

        let net = NetworkRuntime::start(&hub, &options.serve)?;
        let poll_hub = Arc::clone(&hub);
        let paths = options.paths;
        let watch_thread = thread::Builder::new()
            .name("remote-trainer-watch".into())
            .spawn(move || watch_loop(poll_hub, paths, selected_name, select_rx))
            .map_err(|e| format!("Failed to spawn watch poller thread: {e}"))?;

        Ok(Self {
            hub,
            net,
            watch_thread: Some(watch_thread),
        })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.net.local_addr
    }

    pub fn host_name(&self) -> &str {
        &self.hub.host_name
    }

    pub fn wait(mut self) {
        if let Some(handle) = self.watch_thread.take() {
            let _ = handle.join();
        }
        self.net.shutdown(&self.hub);
    }

    pub fn shutdown(mut self) {
        self.hub.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.watch_thread.take() {
            let _ = handle.join();
        }
        self.net.shutdown(&self.hub);
    }
}

impl Drop for WatchServer {
    fn drop(&mut self) {
        self.hub.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.watch_thread.take() {
            let _ = handle.join();
        }
        self.net.shutdown(&self.hub);
    }
}

fn watch_loop(
    hub: Arc<RemoteHub>,
    paths: Vec<PathBuf>,
    mut selected_name: Option<String>,
    select_rx: Receiver<(String, Sender<Result<(), String>>)>,
) {
    while !hub.stop.load(Ordering::Relaxed) {
        let mut force_switch = false;
        let deadline = std::time::Instant::now() + WATCH_POLL;
        while std::time::Instant::now() < deadline && !hub.stop.load(Ordering::Relaxed) {
            let wait = deadline
                .saturating_duration_since(std::time::Instant::now())
                .min(Duration::from_millis(100));
            match select_rx.recv_timeout(wait) {
                Ok((name, reply)) => {
                    let discovered = discover_runs(&paths);
                    if discovered.iter().any(|r| r.name == name) {
                        selected_name = Some(name);
                        sync_runs_and_selection(&hub, &discovered, &mut selected_name, true);
                        let _ = reply.send(Ok(()));
                    } else {
                        let _ = reply.send(Err(format!("Watched run '{name}' not found")));
                    }
                    force_switch = true;
                    break;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        }
        if hub.stop.load(Ordering::Relaxed) {
            break;
        }
        if !force_switch {
            let discovered = discover_runs(&paths);
            sync_runs_and_selection(&hub, &discovered, &mut selected_name, false);
        }
    }
}

fn sync_runs_and_selection(
    hub: &Arc<RemoteHub>,
    discovered: &[DiscoveredRun],
    selected_name: &mut Option<String>,
    force_reload: bool,
) {
    if discovered.is_empty() {
        *selected_name = None;
        hub.set_runs(Vec::new());
        hub.clear_watched(Some(
            "No Clock duck runs found in watched directory yet".into(),
        ));
        return;
    }

    if selected_name
        .as_deref()
        .is_none_or(|name| !discovered.iter().any(|r| r.name == name))
    {
        *selected_name = Some(discovered[0].name.clone());
    }
    let active_name = selected_name.as_deref().unwrap();
    let runs_wire: Vec<WatchableRun> = discovered
        .iter()
        .map(|r| WatchableRun {
            name: r.name.clone(),
            run_id: r.probe.run_id.clone(),
            completed: r.probe.completed,
            generations: r.probe.config.generations,
            is_live: r.probe.is_live,
            is_managed: false,
            selected: r.name == active_name,
        })
        .collect();
    hub.set_runs(runs_wire);

    let Some(chosen) = discovered.iter().find(|r| r.name == active_name) else {
        return;
    };
    let state = classify_watched_state(&chosen.probe);
    let (cur_dir, cur_completed, cur_run_id) = hub.current_watched_state();
    let same_run = !force_reload
        && cur_dir.as_deref() == Some(chosen.dir.as_path())
        && cur_run_id.as_deref() == Some(chosen.probe.run_id.as_str());

    if !same_run {
        if let Ok((probe, history, latest)) = Trainer::read_watched_state(&chosen.dir) {
            let st = classify_watched_state(&probe);
            hub.set_watched_snapshot(chosen.dir.clone(), &probe, history, latest, st);
        }
        return;
    }

    if chosen.probe.completed > cur_completed {
        if let Ok((probe, history, latest)) = Trainer::read_watched_state(&chosen.dir) {
            let new_summaries = history
                .into_iter()
                .filter(|s| s.generation > cur_completed)
                .collect();
            let st = classify_watched_state(&probe);
            hub.update_watched_progress(&probe, new_summaries, latest, st);
        }
    } else {
        hub.update_watched_progress(&chosen.probe, Vec::new(), None, state);
    }
}

fn classify_watched_state(probe: &WatchedRunState) -> RemoteRunState {
    if probe.is_live {
        RemoteRunState::Running
    } else if probe.completed >= probe.config.generations {
        RemoteRunState::Completed
    } else {
        RemoteRunState::Stopped
    }
}

fn discover_runs(paths: &[PathBuf]) -> Vec<DiscoveredRun> {
    let mut seen_dirs: BTreeSet<PathBuf> = BTreeSet::new();
    let mut candidates: Vec<PathBuf> = Vec::new();
    for raw in paths {
        if raw.join("checkpoint.json").is_file() {
            push_unique(raw, &mut seen_dirs, &mut candidates);
        } else if let Ok(entries) = fs::read_dir(raw) {
            for entry in entries.flatten() {
                let child = entry.path();
                if child.is_dir() && child.join("checkpoint.json").is_file() {
                    push_unique(&child, &mut seen_dirs, &mut candidates);
                }
            }
        }
    }

    let mut found = Vec::new();
    let mut used_names: BTreeSet<String> = BTreeSet::new();
    for dir in candidates {
        let Ok(probe) = Trainer::probe_run(&dir) else {
            continue;
        };
        let mtime = fs::metadata(dir.join("checkpoint.json"))
            .and_then(|m| m.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        let base_name = dir
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("run")
            .to_string();
        let name = unique_name(base_name, &mut used_names);
        found.push(DiscoveredRun {
            name,
            dir,
            probe,
            mtime,
        });
    }
    found.sort_by(|a, b| {
        b.probe
            .is_live
            .cmp(&a.probe.is_live)
            .then_with(|| b.mtime.cmp(&a.mtime))
            .then_with(|| a.name.cmp(&b.name))
    });
    found
}

fn push_unique(path: &Path, seen: &mut BTreeSet<PathBuf>, out: &mut Vec<PathBuf>) {
    let key = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if seen.insert(key) {
        out.push(path.to_path_buf());
    }
}

fn unique_name(base: String, used: &mut BTreeSet<String>) -> String {
    if used.insert(base.clone()) {
        return base;
    }
    for suffix in 2..=999 {
        let candidate = format!("{base}-{suffix}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
    }
    base
}
