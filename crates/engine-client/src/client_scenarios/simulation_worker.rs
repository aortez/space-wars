//! A scenario's fixed updates on a dedicated simulation thread.
//!
//! The worker owns the simulation and runs the host's fixed updates with the
//! host's catch-up rule: owed updates run back to back, at most
//! `MAX_FIXED_STEPS_PER_TICK` per wake, and any remaining backlog is dropped.
//! The UI thread queues commands and reads what the simulation last
//! published, so long updates no longer delay presentation.

use std::any::Any;
use std::io;
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::host::MAX_FIXED_STEPS_PER_TICK;

/// Updates that ran on the UI thread get as much stack here as the tests give
/// them (RUST_MIN_STACK=16777216). A thread's default is 2 MiB, less than the
/// UI thread's, and running out aborts the client.
const STACK_BYTES: usize = 16 * 1024 * 1024;

/// What a worker advances, and what it shows the UI thread.
pub(crate) trait Simulation: Send + 'static {
    /// A UI request, applied at an update boundary without advancing time.
    type Command: Send + 'static;
    /// What the UI thread reads between updates.
    type Published: Send + 'static;

    /// Names the thread and a failure, such as "Pizza".
    const NAME: &'static str;

    /// What the UI thread reads before the first update or command.
    fn first_publication(&mut self) -> Self::Published;

    /// One fixed update.
    fn update(&mut self, dt: Duration);

    fn apply(&mut self, command: Self::Command);

    /// Shows the UI thread the state after an update or a batch of commands.
    /// Long work, such as building a frame, belongs before taking the lock.
    fn publish(&mut self, published: &Mutex<Self::Published>, after: Boundary);

    /// True once updates can no longer change the simulation, such as after a
    /// round ends. The worker then waits for commands as if paused.
    fn finished(&self) -> bool {
        false
    }
}

/// What a simulation publishes after.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Boundary {
    /// An update advanced time.
    Update,
    /// Commands applied without advancing time.
    Commands,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Paused,
    Running,
    Stopped,
}

struct Control<C> {
    mode: Mode,
    commands: Vec<C>,
    /// Commands accepted and applied; synchronous requests wait on these.
    queued: u64,
    applied: u64,
    /// An update is advancing time. Pausing waits for its boundary.
    updating: bool,
    error: Option<String>,
    /// Test pacing: updates run only when requested, never by the clock.
    #[cfg(test)]
    manual_updates: Option<u64>,
}

struct Shared<S: Simulation> {
    control: Mutex<Control<S::Command>>,
    changed: Condvar,
    published: Mutex<S::Published>,
    updates: AtomicU64,
    dropped_backlogs: AtomicU64,
}

pub(crate) struct SimulationWorker<S: Simulation> {
    shared: Arc<Shared<S>>,
    thread: Option<JoinHandle<Option<S>>>,
}

impl<S: Simulation> SimulationWorker<S> {
    /// Starts paused; the host resumes it on its first tick.
    pub(crate) fn spawn(mut simulation: S, dt: Duration) -> io::Result<Self> {
        let shared = Arc::new(Shared {
            control: Mutex::new(Control {
                mode: Mode::Paused,
                commands: Vec::new(),
                queued: 0,
                applied: 0,
                updating: false,
                error: None,
                #[cfg(test)]
                manual_updates: None,
            }),
            changed: Condvar::new(),
            published: Mutex::new(simulation.first_publication()),
            updates: AtomicU64::new(0),
            dropped_backlogs: AtomicU64::new(0),
        });
        let worker_shared = Arc::clone(&shared);
        let thread = thread::Builder::new()
            .name(format!("{}-simulation", S::NAME.to_lowercase()))
            .stack_size(STACK_BYTES)
            .spawn(move || {
                let mut simulation = simulation;
                let result = panic::catch_unwind(AssertUnwindSafe(|| {
                    run(&mut simulation, &worker_shared, dt);
                }));
                match result {
                    Ok(()) => Some(simulation),
                    Err(payload) => {
                        let mut control = lock(&worker_shared.control);
                        control.error = Some(format!(
                            "{} simulation stopped: {}",
                            S::NAME,
                            panic_message(&*payload)
                        ));
                        control.mode = Mode::Stopped;
                        control.updating = false;
                        worker_shared.changed.notify_all();
                        None
                    }
                }
            })?;
        Ok(Self {
            shared,
            thread: Some(thread),
        })
    }

    /// Queues a command; with `wait`, returns once it has been applied.
    pub(crate) fn submit(&self, command: S::Command, wait: bool) {
        let mut control = lock(&self.shared.control);
        if control.mode == Mode::Stopped {
            return;
        }
        control.commands.push(command);
        control.queued += 1;
        let ticket = control.queued;
        self.shared.changed.notify_all();
        while wait && control.applied < ticket && control.mode != Mode::Stopped {
            control = wait_on(&self.shared.changed, control);
        }
    }

    /// Once pausing returns, no update is in progress or can start.
    pub(crate) fn set_paused(&self, paused: bool) {
        let mut control = lock(&self.shared.control);
        if control.mode == Mode::Stopped {
            return;
        }
        let mode = if paused { Mode::Paused } else { Mode::Running };
        if control.mode != mode {
            control.mode = mode;
            self.shared.changed.notify_all();
        }
        while paused && control.updating {
            control = wait_on(&self.shared.changed, control);
        }
    }

    /// What the simulation last published. Hold it only to copy from it: the
    /// worker waits on the same lock to publish.
    pub(crate) fn published(&self) -> MutexGuard<'_, S::Published> {
        lock(&self.shared.published)
    }

    pub(crate) fn updates(&self) -> u64 {
        self.shared.updates.load(Ordering::Relaxed)
    }

    pub(crate) fn dropped_backlogs(&self) -> u64 {
        self.shared.dropped_backlogs.load(Ordering::Relaxed)
    }

    pub(crate) fn error(&self) -> Option<String> {
        lock(&self.shared.control).error.clone()
    }

    /// Stops after any update in progress and returns the simulation, unless
    /// it failed.
    pub(crate) fn stop(&mut self) -> Option<S> {
        {
            let mut control = lock(&self.shared.control);
            control.mode = Mode::Stopped;
            self.shared.changed.notify_all();
        }
        self.thread.take()?.join().ok().flatten()
    }

    #[cfg(test)]
    pub(crate) fn use_manual_pacing(&self) {
        lock(&self.shared.control).manual_updates = Some(0);
    }

    /// Runs `updates` more updates under manual pacing and waits for them. A
    /// finished simulation runs none of them.
    #[cfg(test)]
    pub(crate) fn advance(&self, updates: u64) {
        let mut control = lock(&self.shared.control);
        *control
            .manual_updates
            .as_mut()
            .expect("advance requires manual pacing") += updates;
        self.shared.changed.notify_all();
        while control.mode == Mode::Running
            && (control.manual_updates != Some(0) || control.updating)
        {
            control = wait_on(&self.shared.changed, control);
        }
    }
}

impl<S: Simulation> Drop for SimulationWorker<S> {
    fn drop(&mut self) {
        self.stop();
    }
}

enum Next {
    Commands,
    Update { paced: bool },
}

fn run<S: Simulation>(simulation: &mut S, shared: &Shared<S>, dt: Duration) {
    let mut pacer = Pacer::new(dt, Instant::now());
    let mut running = false;
    // Updates left in the current wake's batch, and that batch's size.
    let mut remaining = 0;
    let mut batch = 0;
    loop {
        let mut control = lock(&shared.control);
        let next = loop {
            if control.mode == Mode::Stopped {
                return;
            }
            if !control.commands.is_empty() {
                break Next::Commands;
            }
            if control.mode == Mode::Paused {
                running = false;
                control = wait_on(&shared.changed, control);
                continue;
            }
            if simulation.finished() {
                running = false;
                #[cfg(test)]
                if control
                    .manual_updates
                    .is_some_and(|requested| requested != 0)
                {
                    control.manual_updates = Some(0);
                    shared.changed.notify_all();
                }
                control = wait_on(&shared.changed, control);
                continue;
            }
            #[cfg(test)]
            if let Some(requested) = control.manual_updates {
                if requested == 0 {
                    control = wait_on(&shared.changed, control);
                    continue;
                }
                control.manual_updates = Some(requested - 1);
                break Next::Update { paced: false };
            }
            let now = Instant::now();
            if !running {
                // Like the host, a resumed run owes nothing for the pause.
                running = true;
                pacer.restart(now);
                remaining = 0;
            }
            if remaining == 0 {
                let due = pacer.next_due();
                if now < due {
                    control = wait_timeout_on(&shared.changed, control, due - now);
                    continue;
                }
                batch = pacer.take_due(now);
                remaining = batch;
                if remaining == 0 {
                    continue;
                }
            }
            break Next::Update { paced: true };
        };

        match next {
            Next::Commands => {
                let commands = std::mem::take(&mut control.commands);
                drop(control);
                let count = commands.len() as u64;
                for command in commands {
                    simulation.apply(command);
                }
                simulation.publish(&shared.published, Boundary::Commands);
                let mut control = lock(&shared.control);
                control.applied += count;
                shared.changed.notify_all();
            }
            Next::Update { paced } => {
                control.updating = true;
                drop(control);
                simulation.update(dt);
                shared.updates.fetch_add(1, Ordering::Relaxed);
                simulation.publish(&shared.published, Boundary::Update);
                if paced {
                    pacer.complete();
                    remaining -= 1;
                    if remaining == 0 && pacer.finish(batch) {
                        shared.dropped_backlogs.fetch_add(1, Ordering::Relaxed);
                    }
                }
                let mut control = lock(&shared.control);
                control.updating = false;
                shared.changed.notify_all();
            }
        }
    }
}

/// The host's fixed-step accounting, applied on the worker's own wakes.
#[derive(Debug)]
struct Pacer {
    dt: Duration,
    owed: Duration,
    last: Instant,
}

impl Pacer {
    fn new(dt: Duration, now: Instant) -> Self {
        Self {
            dt,
            owed: Duration::ZERO,
            last: now,
        }
    }

    fn restart(&mut self, now: Instant) {
        self.owed = Duration::ZERO;
        self.last = now;
    }

    fn next_due(&self) -> Instant {
        self.last + self.dt.saturating_sub(self.owed)
    }

    /// Adds the time since the previous wake and returns the updates to run.
    fn take_due(&mut self, now: Instant) -> usize {
        self.owed += now.saturating_duration_since(self.last);
        self.last = now;
        let due = self.owed.as_nanos() / self.dt.as_nanos();
        due.min(MAX_FIXED_STEPS_PER_TICK as u128) as usize
    }

    fn complete(&mut self) {
        self.owed = self.owed.saturating_sub(self.dt);
    }

    /// Ends a batch. After a full batch the host forgets the remaining
    /// backlog; returns whether that dropped at least one update.
    fn finish(&mut self, batch: usize) -> bool {
        if batch < MAX_FIXED_STEPS_PER_TICK {
            return false;
        }
        let dropped = self.owed >= self.dt;
        self.owed = Duration::ZERO;
        dropped
    }
}

fn panic_message(payload: &(dyn Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|message| (*message).to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown panic".into())
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

fn wait_on<'a, T>(condvar: &Condvar, guard: MutexGuard<'a, T>) -> MutexGuard<'a, T> {
    condvar
        .wait(guard)
        .unwrap_or_else(|error| error.into_inner())
}

fn wait_timeout_on<'a, T>(
    condvar: &Condvar,
    guard: MutexGuard<'a, T>,
    timeout: Duration,
) -> MutexGuard<'a, T> {
    condvar
        .wait_timeout(guard, timeout)
        .unwrap_or_else(|error| error.into_inner())
        .0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Counts its updates and stops changing at `limit`.
    struct Counter {
        updates: u64,
        limit: u64,
    }

    enum Command {
        Add(u64),
        Panic,
    }

    #[derive(Debug, Default, PartialEq, Eq)]
    struct Shown {
        updates: u64,
        after_updates: u64,
        after_commands: u64,
    }

    impl Simulation for Counter {
        type Command = Command;
        type Published = Shown;

        const NAME: &'static str = "Counter";

        fn first_publication(&mut self) -> Shown {
            Shown::default()
        }

        fn update(&mut self, _dt: Duration) {
            self.updates += 1;
        }

        fn apply(&mut self, command: Command) {
            match command {
                Command::Add(updates) => self.updates += updates,
                Command::Panic => panic!("requested by test"),
            }
        }

        fn publish(&mut self, published: &Mutex<Shown>, after: Boundary) {
            let mut shown = lock(published);
            shown.updates = self.updates;
            match after {
                Boundary::Update => shown.after_updates += 1,
                Boundary::Commands => shown.after_commands += 1,
            }
        }

        fn finished(&self) -> bool {
            self.updates >= self.limit
        }
    }

    const DT: Duration = Duration::from_nanos(16_666_667);

    fn manual_worker(limit: u64) -> SimulationWorker<Counter> {
        let worker = SimulationWorker::spawn(Counter { updates: 0, limit }, DT).unwrap();
        worker.use_manual_pacing();
        worker.set_paused(false);
        worker
    }

    #[test]
    fn the_worker_thread_is_named_for_its_simulation() {
        struct Named;
        impl Simulation for Named {
            type Command = ();
            type Published = Option<String>;
            const NAME: &'static str = "Counter";
            fn first_publication(&mut self) -> Option<String> {
                None
            }
            fn update(&mut self, _dt: Duration) {}
            fn apply(&mut self, _command: ()) {}
            fn publish(&mut self, published: &Mutex<Option<String>>, _after: Boundary) {
                *lock(published) = thread::current().name().map(str::to_owned);
            }
        }
        let worker = SimulationWorker::spawn(Named, DT).unwrap();
        worker.submit((), true);
        assert_eq!(worker.published().as_deref(), Some("counter-simulation"));
    }

    #[test]
    fn updates_and_commands_publish_at_their_own_boundaries() {
        let worker = manual_worker(u64::MAX);
        worker.advance(3);
        worker.submit(Command::Add(10), true);
        assert_eq!(
            *worker.published(),
            Shown {
                updates: 13,
                after_updates: 3,
                after_commands: 1,
            }
        );
        assert_eq!(worker.updates(), 3);
    }

    #[test]
    fn a_finished_simulation_runs_no_update_and_still_takes_commands() {
        let mut worker = manual_worker(2);
        worker.advance(5);
        assert_eq!(worker.updates(), 2);
        worker.submit(Command::Add(1), true);
        assert_eq!(worker.published().updates, 3);
        assert_eq!(worker.published().after_commands, 1);
        assert_eq!(worker.stop().unwrap().updates, 3);
    }

    #[test]
    fn a_finished_real_time_simulation_stops_at_its_last_update() {
        let worker = SimulationWorker::spawn(
            Counter {
                updates: 0,
                limit: 3,
            },
            DT,
        )
        .unwrap();
        worker.set_paused(false);
        let started = Instant::now();
        while worker.updates() < 3 {
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "worker did not run"
            );
            thread::sleep(Duration::from_millis(5));
        }
        thread::sleep(Duration::from_millis(100));
        assert_eq!(worker.updates(), 3);
    }

    #[test]
    fn catch_up_runs_at_most_five_updates_and_then_drops_the_backlog() {
        let start = Instant::now();
        let dt = Duration::from_millis(10);
        let mut pacer = Pacer::new(dt, start);
        assert_eq!(pacer.next_due(), start + dt);
        let wake = start + Duration::from_millis(25);
        assert_eq!(pacer.take_due(wake), 2);
        pacer.complete();
        pacer.complete();
        assert!(!pacer.finish(2));
        assert_eq!(pacer.next_due(), wake + Duration::from_millis(5));

        let late = wake + Duration::from_millis(100);
        assert_eq!(pacer.take_due(late), MAX_FIXED_STEPS_PER_TICK);
        for _ in 0..MAX_FIXED_STEPS_PER_TICK {
            pacer.complete();
        }
        assert!(pacer.finish(MAX_FIXED_STEPS_PER_TICK));
        assert_eq!(pacer.next_due(), late + dt);

        pacer.restart(late);
        assert_eq!(pacer.take_due(late + Duration::from_millis(50)), 5);
        for _ in 0..5 {
            pacer.complete();
        }
        // Exactly five owed updates leave no backlog to drop.
        assert!(!pacer.finish(5));
    }

    #[test]
    fn a_failed_command_is_reported_and_releases_waiting_callers() {
        let mut worker = manual_worker(u64::MAX);
        worker.submit(Command::Panic, true);
        let error = worker.error().unwrap();
        assert_eq!(error, "Counter simulation stopped: requested by test");
        worker.set_paused(false);
        worker.submit(Command::Add(1), true);
        assert!(worker.stop().is_none());
    }
}
