//! One reusable episode pool per training job. Scheduling never participates in
//! a task manifest, random stream, or fitness reduction. Callers reduce results
//! in input order and must not recursively submit work to this pool.

use crate::evolution::EvolutionError;
use serde::{Deserialize, Serialize};
use std::{
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

mod cpu;
#[cfg(test)]
mod tests;

pub use cpu::SystemMetrics;

/// Samples host CPU utilization and health metrics independently of an active worker pool.
pub struct HostSampler(cpu::Sampler);

impl Default for HostSampler {
    fn default() -> Self {
        Self::new()
    }
}

impl HostSampler {
    pub fn new() -> Self {
        Self(cpu::Sampler::new())
    }

    pub fn sample(&mut self) -> (Option<f64>, SystemMetrics) {
        self.0.sample()
    }
}

const SAMPLE_INTERVAL: Duration = Duration::from_secs(2);
const MAX_WORKERS: usize = 64;

/// Process CPU capacity used to size reusable worker pools. Uses the Linux
/// affinity/cpuset count when available so a process launched inside a
/// temporarily throttled cgroup v2 slice still scales up when quota is raised.
pub fn available_workers() -> usize {
    cpu::cpuset_parallelism()
        .or_else(|| std::thread::available_parallelism().ok().map(usize::from))
        .unwrap_or(1)
        .clamp(1, MAX_WORKERS)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum WorkerConfig {
    /// A soft target for total machine CPU use, including other applications.
    /// Zero max_workers uses the detected process capacity (at most 64).
    Auto {
        target_cpu_percent: u8,
        max_workers: usize,
    },
    Fixed {
        workers: usize,
    },
}

impl Default for WorkerConfig {
    fn default() -> Self {
        Self::Auto {
            target_cpu_percent: 75,
            max_workers: 0,
        }
    }
}

impl WorkerConfig {
    fn check(self) -> Result<(), EvolutionError> {
        match self {
            Self::Auto { target_cpu_percent: 1..=100, max_workers: 0..=MAX_WORKERS }
            | Self::Fixed { workers: 1..=MAX_WORKERS } => Ok(()),
            _ => Err(EvolutionError("CPU target must be 1–100%; worker limit must be 1–64 (Auto also accepts 0 for detected capacity)".into())),
        }
    }

    fn limit(self, capacity: usize) -> usize {
        let requested = match self {
            Self::Auto { max_workers: 0, .. } => capacity,
            Self::Auto { max_workers, .. } => max_workers,
            Self::Fixed { workers } => workers,
        };
        requested.min(capacity).max(1)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkerSnapshot {
    pub config: WorkerConfig,
    pub capacity: usize,
    pub allowed: usize,
    pub active: usize,
    pub queued: usize,
    /// None means unavailable or not yet sampled, never an assumed idle CPU.
    pub machine_cpu_percent: Option<f64>,
    /// Lightweight host health metrics sampled on the worker cadence.
    pub system: SystemMetrics,
    pub completed_episodes: u64,
    /// Returned tasks in this batch; remains at the final count until the next batch starts.
    pub batch_completed: usize,
    /// Tasks in this batch; remains until the next batch starts.
    pub batch_size: usize,
    /// Completed episodes / time spent in pool batches; excludes pauses/setup.
    pub episodes_per_second: f64,
}

struct State {
    config: WorkerConfig,
    capacity: usize,
    cgroup_cap: Option<usize>,
    allowed: usize,
    active: usize,
    next: usize,
    total: usize,
    completed: u64,
    batch_completed: usize,
    batch_size: usize,
    elapsed: Duration,
    started: Option<Instant>,
    last_end: Instant,
    sampler: cpu::Sampler,
    last_sample: Instant,
    cpu_percent: Option<f64>,
    system: SystemMetrics,
}

impl State {
    fn effective_limit(&self) -> usize {
        let base = self.config.limit(self.capacity);
        self.cgroup_cap.map_or(base, |cap| base.min(cap).max(1))
    }

    fn apply_cgroup_cap(&mut self, cap: Option<usize>) {
        self.cgroup_cap = cap;
        let limit = self.effective_limit();
        match self.config {
            WorkerConfig::Fixed { .. } => self.allowed = limit,
            WorkerConfig::Auto { .. } => self.allowed = self.allowed.clamp(1, limit),
        }
    }

    fn observe(&mut self, percent: Option<f64>) {
        self.cpu_percent = percent.filter(|p| p.is_finite() && (0.0..=100.0).contains(p));
        let limit = self.effective_limit();
        let WorkerConfig::Auto {
            target_cpu_percent, ..
        } = self.config
        else {
            self.allowed = limit;
            return;
        };
        let Some(percent) = self.cpu_percent else {
            // Missing metrics must not silently grow to all CPUs. Fixed remains
            // available on platforms without a machine CPU sampler.
            self.allowed = 1;
            return;
        };
        let target = f64::from(target_cpu_percent);
        if percent > target + 5.0 {
            self.allowed = self.allowed.saturating_sub(1).clamp(1, limit);
        } else if percent < target - 5.0 && self.next < self.total {
            self.allowed = (self.allowed + 1).min(limit);
        } else {
            self.allowed = self.allowed.clamp(1, limit);
        }
    }

    fn sample(&mut self) {
        if self.started.is_some() && self.last_sample.elapsed() >= SAMPLE_INTERVAL {
            self.last_sample = Instant::now();
            let (percent, system) = self.sampler.sample();
            self.system = system;
            self.apply_cgroup_cap(self.sampler.cgroup_worker_cap());
            self.observe(percent);
        }
    }
}

struct Shared {
    state: Mutex<State>,
    wake: Condvar,
}

/// Safe to poll or configure from a UI while episodes are running.
#[derive(Clone)]
pub struct WorkerControl(Arc<Shared>);

impl WorkerControl {
    pub fn configure(&self, config: WorkerConfig) -> Result<(), EvolutionError> {
        config.check()?;
        let mut s = self.0.state.lock().unwrap();
        if s.config != config {
            let was_auto = matches!(s.config, WorkerConfig::Auto { .. });
            let is_auto = matches!(config, WorkerConfig::Auto { .. });
            s.config = config;
            let limit = s.effective_limit();
            s.allowed = match config {
                WorkerConfig::Auto { .. } if was_auto => s.allowed.clamp(1, limit),
                WorkerConfig::Auto { .. } => 1,
                WorkerConfig::Fixed { .. } => limit,
            };
            if !(was_auto && is_auto) {
                s.sampler.reset_counters();
                s.cpu_percent = None;
                s.last_sample = Instant::now();
            }
        }
        self.0.wake.notify_all();
        Ok(())
    }

    pub fn wake(&self) {
        self.0.wake.notify_all();
    }

    pub fn snapshot(&self) -> WorkerSnapshot {
        let mut s = self.0.state.lock().unwrap();
        // Sampling stays on evaluation workers; UI polling does no /proc I/O
        // and cannot change the scheduler's sampling cadence.
        if s.started.is_none() && s.last_end.elapsed() >= SAMPLE_INTERVAL {
            s.cpu_percent = None;
            s.system = SystemMetrics::default();
        }
        let elapsed = s.elapsed + s.started.map_or(Duration::ZERO, |t| t.elapsed());
        WorkerSnapshot {
            config: s.config,
            capacity: s.capacity,
            allowed: s.allowed,
            active: s.active,
            queued: s.total - s.next,
            machine_cpu_percent: s.cpu_percent,
            system: s.system,
            completed_episodes: s.completed,
            batch_completed: s.batch_completed,
            batch_size: s.batch_size,
            episodes_per_second: if elapsed.is_zero() {
                0.0
            } else {
                s.completed as f64 / elapsed.as_secs_f64()
            },
        }
    }
}

pub struct EpisodePool {
    workers: rayon::ThreadPool,
    control: WorkerControl,
    // A single budget/queue, even when multiple callers share the pool.
    batch: Mutex<()>,
}

impl EpisodePool {
    pub fn new(config: WorkerConfig) -> Result<Self, EvolutionError> {
        Self::with_sampler(config, available_workers(), cpu::Sampler::new())
    }

    #[cfg(test)]
    fn with_capacity(config: WorkerConfig, capacity: usize) -> Result<Self, EvolutionError> {
        Self::with_sampler(config, capacity, cpu::Sampler::new_without_cgroup())
    }

    fn with_sampler(
        config: WorkerConfig,
        capacity: usize,
        sampler: cpu::Sampler,
    ) -> Result<Self, EvolutionError> {
        config.check()?;
        let workers = rayon::ThreadPoolBuilder::new()
            .num_threads(capacity)
            .thread_name(|i| format!("training-episode-{i}"))
            .start_handler(|_| engine_core::parallel::disable_on_current_thread())
            .stack_size(16 * 1024 * 1024)
            .build()
            .map_err(|e| EvolutionError(format!("training workers: {e}")))?;
        let system = sampler.sample_system();
        let cgroup_cap = sampler.cgroup_worker_cap();
        let base_limit = config.limit(capacity);
        let effective_limit = cgroup_cap.map_or(base_limit, |cap| base_limit.min(cap).max(1));
        let control = WorkerControl(Arc::new(Shared {
            state: Mutex::new(State {
                config,
                capacity,
                cgroup_cap,
                allowed: match config {
                    WorkerConfig::Auto { .. } => 1,
                    WorkerConfig::Fixed { .. } => effective_limit,
                },
                active: 0,
                next: 0,
                total: 0,
                completed: 0,
                batch_completed: 0,
                batch_size: 0,
                elapsed: Duration::ZERO,
                started: None,
                last_end: Instant::now(),
                sampler,
                last_sample: Instant::now(),
                cpu_percent: None,
                system,
            }),
            wake: Condvar::new(),
        }));
        Ok(Self {
            workers,
            control,
            batch: Mutex::new(()),
        })
    }

    pub fn control(&self) -> WorkerControl {
        self.control.clone()
    }

    pub(crate) fn reset_statistics(&self) {
        let _batch = self.batch.lock().unwrap_or_else(|e| e.into_inner());
        let mut s = self.control.0.state.lock().unwrap();
        s.completed = 0;
        s.batch_completed = 0;
        s.batch_size = 0;
        s.elapsed = Duration::ZERO;
    }

    /// Independent episodes only. Panics propagate after all workers finish;
    /// errors can be collected in input order by the caller. No result is ever
    /// replaced by a score when an evaluator fails.
    pub fn map<T: Sync, R: Send>(&self, items: &[T], evaluate: impl Fn(&T) -> R + Sync) -> Vec<R> {
        self.map_with_start(items, || {}, evaluate)
    }

    /// Publish the initialized queue to observers before dispatching the first task.
    pub(crate) fn map_with_start<T: Sync, R: Send>(
        &self,
        items: &[T],
        on_start: impl FnOnce(),
        evaluate: impl Fn(&T) -> R + Sync,
    ) -> Vec<R> {
        self.map_with_start_cancellable(items, None, on_start, evaluate)
            .expect("uncancellable worker batch always completes")
    }

    /// Like [`Self::map_with_start`], but stops claiming new items once `cancel`
    /// becomes `true` and returns `None` after active episodes finish cleanly.
    pub(crate) fn map_with_start_cancellable<T: Sync, R: Send>(
        &self,
        items: &[T],
        cancel: Option<&AtomicBool>,
        on_start: impl FnOnce(),
        evaluate: impl Fn(&T) -> R + Sync,
    ) -> Option<Vec<R>> {
        let _batch = self.batch.lock().unwrap_or_else(|e| e.into_inner());
        {
            let mut s = self.control.0.state.lock().unwrap();
            let cgroup_cap = s.sampler.cgroup_worker_cap();
            s.apply_cgroup_cap(cgroup_cap);
            if s.last_end.elapsed() >= SAMPLE_INTERVAL {
                s.sampler.reset_counters();
                s.cpu_percent = None;
                s.system = s.sampler.sample_system();
                s.last_sample = Instant::now();
                if matches!(s.config, WorkerConfig::Auto { .. }) {
                    s.allowed = 1;
                }
            }
            s.started = Some(Instant::now());
            s.next = 0;
            s.total = items.len();
            s.batch_completed = 0;
            s.batch_size = items.len();
        }
        let _finish = Batch(&self.control.0);
        on_start();
        let results: Vec<_> = items.iter().map(|_| Mutex::new(None)).collect();
        self.workers.scope(|scope| {
            for _ in 0..self.workers.current_num_threads().min(items.len()) {
                scope.spawn(|_| {
                    while let Some((index, mut permit)) = self.claim(cancel) {
                        let result = evaluate(&items[index]);
                        *results[index].lock().unwrap() = Some(result);
                        permit.completed = true;
                    }
                });
            }
        });
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            return None;
        }
        results
            .into_iter()
            .map(|r| r.into_inner().unwrap())
            .collect()
    }

    fn claim(&self, cancel: Option<&AtomicBool>) -> Option<(usize, Permit<'_>)> {
        let shared = &self.control.0;
        let mut s = shared.state.lock().unwrap();
        loop {
            s.sample();
            if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) || s.next == s.total {
                return None;
            }
            if s.active < s.allowed {
                let index = s.next;
                s.next += 1;
                s.active += 1;
                shared.wake.notify_all();
                return Some((
                    index,
                    Permit {
                        shared,
                        completed: false,
                    },
                ));
            }
            s = shared
                .wake
                .wait_timeout(s, Duration::from_millis(250))
                .unwrap()
                .0;
        }
    }
}

struct Permit<'a> {
    shared: &'a Shared,
    completed: bool,
}
impl Drop for Permit<'_> {
    fn drop(&mut self) {
        let mut s = self.shared.state.lock().unwrap();
        s.active -= 1;
        s.completed += u64::from(self.completed);
        s.batch_completed += usize::from(self.completed);
        s.sample();
        self.shared.wake.notify_all();
    }
}

struct Batch<'a>(&'a Shared);
impl Drop for Batch<'_> {
    fn drop(&mut self) {
        let mut s = self.0.state.lock().unwrap();
        let elapsed = s.started.take().unwrap().elapsed();
        s.elapsed += elapsed;
        s.next = 0;
        s.total = 0;
        s.last_end = Instant::now();
        debug_assert_eq!(s.active, 0);
    }
}
