//! Decoupled `Best` / `Random` pane source and non-blocking off-thread champion
//! cache for watching champions from other active or archived trainings
//! alongside the live `Latest` pane.

use super::runs_dashboard::DashboardBackend;
use engine_agent::{creature_task::CreatureCase, trainer::Trainer};
use engine_common::{CoursePattern, CreatureTask};
use spacewars_ai::c3::C3Genome;
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

const ERROR_RETRY_BACKOFF: Duration = Duration::from_secs(4);
const FALLBACK_REFRESH_INTERVAL: Duration = Duration::from_secs(20);

/// Which run drives the Right (`Best` / `Challenge` / `Random` / `Swim`) replay pane.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) enum BestSource {
    /// Match whichever run is currently selected for `Latest` and charts.
    #[default]
    FollowSelected,
    /// Rotate across the champions of all started jobs in the queue's active
    /// window each time a replay completes (or when `Next` is clicked).
    AllActive,
    /// Pin the `Best` pane to a specific run by catalog name (active or saved).
    PinnedRun(String),
}

#[derive(Debug, Clone)]
pub(super) struct CachedRunChampion {
    pub run_name: String,
    pub completed_hint: u32,
    pub champion_gen: u32,
    pub genome: Arc<C3Genome>,
    pub case: CreatureCase,
    pub task: CreatureTask,
    pub pattern: CoursePattern,
    pub rom_identity: Option<String>,
    pub local_rom_path: Option<PathBuf>,
    pub fetched_at: Instant,
}

type FetchMsg = (
    u64,
    String,
    u32,
    CreatureTask,
    Result<
        (
            u32,
            Arc<C3Genome>,
            Option<CreatureCase>,
            Option<String>,
            Option<PathBuf>,
        ),
        String,
    >,
);

pub(super) struct BestShowcaseCache {
    epoch: u64,
    entries: HashMap<String, CachedRunChampion>,
    in_flight: HashSet<String>,
    failed_until: HashMap<String, Instant>,
    tx: Sender<FetchMsg>,
    rx: Receiver<FetchMsg>,
}

impl Default for BestShowcaseCache {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            epoch: 0,
            entries: HashMap::new(),
            in_flight: HashSet::new(),
            failed_until: HashMap::new(),
            tx,
            rx,
        }
    }
}

impl BestShowcaseCache {
    pub fn clear(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.entries.clear();
        self.in_flight.clear();
        self.failed_until.clear();
    }

    /// Drains any completed off-thread champion fetches. Returns `true` when at
    /// least one cached entry changed.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok((epoch, run_name, completed_hint, fallback_task, res)) = self.rx.try_recv() {
            if epoch != self.epoch {
                continue;
            }
            self.in_flight.remove(&run_name);
            match res {
                Ok((champion_gen, genome, maybe_case, rom_identity, local_rom_path)) => {
                    self.failed_until.remove(&run_name);
                    let case = maybe_case
                        .unwrap_or_else(|| CreatureCase::default_for_task(fallback_task, 1));
                    let task = case.task();
                    let pattern = case.pattern();
                    let next = CachedRunChampion {
                        run_name: run_name.clone(),
                        completed_hint: completed_hint.max(champion_gen),
                        champion_gen,
                        genome,
                        case,
                        task,
                        pattern,
                        rom_identity,
                        local_rom_path,
                        fetched_at: Instant::now(),
                    };
                    self.entries.insert(run_name, next);
                    changed = true;
                }
                Err(_) => {
                    self.failed_until
                        .insert(run_name, Instant::now() + ERROR_RETRY_BACKOFF);
                }
            }
        }
        changed
    }

    pub fn get(&self, run_name: &str) -> Option<&CachedRunChampion> {
        self.entries.get(run_name)
    }

    /// Ensures `run_name`'s latest champion is fetched off-thread if missing or
    /// stale compared to `completed_hint`.
    pub fn request_if_needed(
        &mut self,
        run_name: &str,
        completed_hint: u32,
        fallback_task: CreatureTask,
        backend: DashboardBackend,
        local_dir: Option<PathBuf>,
    ) {
        if self.in_flight.contains(run_name) {
            return;
        }
        if self
            .failed_until
            .get(run_name)
            .is_some_and(|until| Instant::now() < *until)
        {
            return;
        }
        let fresh = self.entries.get(run_name).is_some_and(|cached| {
            if completed_hint > 0 {
                cached.completed_hint >= completed_hint
            } else {
                cached.fetched_at.elapsed() < FALLBACK_REFRESH_INTERVAL
            }
        });
        if fresh {
            return;
        }
        let name = run_name.to_string();
        self.in_flight.insert(name.clone());
        let epoch = self.epoch;
        let tx = self.tx.clone();
        let _ = thread::Builder::new()
            .name("best-showcase-fetch".into())
            .spawn(move || {
                let res = match &backend {
                    DashboardBackend::Remote(handle) => {
                        handle.get_run_champion_with_rom(&name).map(
                            |(gen_num, genome, case, rom_id)| (gen_num, genome, case, rom_id, None),
                        )
                    }
                    DashboardBackend::Local => match local_dir {
                        Some(dir) => {
                            Trainer::read_champion_with_case(&dir).map(|(gen_num, genome, case)| {
                                let cfg = Trainer::read_config(&dir).ok();
                                let rom_id = cfg.as_ref().and_then(|c| c.rom_identity.clone());
                                let rom_path = cfg.and_then(|c| c.rom_path);
                                (gen_num, Arc::new(genome), case, rom_id, rom_path)
                            })
                        }
                        None => Err(format!("Local run '{name}' directory not found")),
                    },
                };
                let _ = tx.send((epoch, name, completed_hint, fallback_task, res));
            });
    }
}
