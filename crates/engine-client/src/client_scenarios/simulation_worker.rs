//! A scenario's fixed updates on a dedicated simulation thread.
//!
//! The worker owns the simulation and runs the host's fixed updates with the
//! host's catch-up rule: owed updates run back to back, at most
//! `MAX_FIXED_STEPS_PER_TICK` per wake, and any remaining backlog is dropped.
//! The UI thread queues commands and reads what the simulation last
//! published, so long updates no longer delay presentation.
//!
//! When the UI thread reports taking each picture, the worker also keeps its
//! updates in step with those takes (see `Alignment`), so that every update
//! has a whole display refresh to finish its picture in. After publishing an
//! update, the worker lets the simulation do ahead what it can of the next
//! (see `Simulation::prepare`), so that work no longer holds back a picture.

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

/// An update starts this long after the screen's punctual take, so that the
/// screen has taken the last picture before the update ends.
const TAKE_OFFSET_NS: f64 = 500_000.0;

/// The share of a phase error that one update corrects.
const PHASE_GAIN: f64 = 0.1;

/// The most one update moves the worker's clock, in nanoseconds. Game time
/// stays within 1.5% of the fixed step's pace while the worker settles into
/// step.
const MAX_SHIFT_NS: f64 = 250_000.0;

/// A take this close to the punctual time, in nanoseconds, refines it. One
/// further away strays: a slow UI frame delayed it, or the UI thread's timer
/// fired before the refresh.
const PUNCTUAL_RANGE_NS: f64 = 1_000_000.0;

/// The share of a punctual take's deviation that refines the punctual time.
const PUNCTUAL_GAIN: f64 = 0.1;

/// When this many takes in a row stray, the alignment starts over from the
/// latest, as when it began with a stray take.
const MAX_STRAYS: u32 = 16;

/// Takes further than this share from the fixed step's period come from
/// another refresh rate, which the worker's updates do not follow.
const LOCK_RANGE: f64 = 0.005;

/// Takes come from another refresh rate when more than this share of them
/// stray, even though some fall on the fixed step's grid, as every fifth take
/// at 50 Hz does.
const MAX_STRAY_SHARE: f64 = 0.5;

/// The refreshes a run of punctual takes must span before the worker follows
/// them, so that the period it measures is close enough to judge.
const MIN_LOCK_REFRESHES: u32 = 60;

/// The most refreshes between two punctual takes of one run.
const MAX_GAP_REFRESHES: u32 = 60;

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

    /// Work toward the next update that reads only what the last one left.
    /// The worker calls it after publishing an update and applying any
    /// requests made meanwhile, when it would otherwise wait for the next
    /// update. The next update must come out as it would without it.
    fn prepare(&mut self) {}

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
    /// An update, or the preparation after it, is under way. Pausing waits
    /// for both to end.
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
    /// When the screen last took a picture: nanoseconds after `epoch`, plus
    /// one, or zero before the first.
    taken: AtomicU64,
    epoch: Instant,
    /// The alignment's state after the latest update, for diagnostics.
    display_phase: Mutex<Option<DisplayPhase>>,
}

/// How the worker's updates follow the screen's takes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct DisplayPhase {
    /// Whether the takes come at the fixed step's pace, so updates follow them.
    pub(crate) locked: bool,
    /// The display's period, measured between punctual takes, in
    /// microseconds.
    pub(crate) take_period_us: Option<f64>,
    /// Mean size of the phase error before each correction, in microseconds.
    pub(crate) error_us: f64,
    /// The share of recent takes far from the punctual time, in percent.
    pub(crate) stray_percent: f64,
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
            taken: AtomicU64::new(0),
            epoch: Instant::now(),
            display_phase: Mutex::new(None),
        });
        // SPACEWARS_WORKER_DISPLAY_PHASE=0 leaves the worker's clock free of
        // the screen's, for comparisons.
        let aligned = std::env::var("SPACEWARS_WORKER_DISPLAY_PHASE").as_deref() != Ok("0");
        let worker_shared = Arc::clone(&shared);
        let thread = thread::Builder::new()
            .name(format!("{}-simulation", S::NAME.to_lowercase()))
            .stack_size(STACK_BYTES)
            .spawn(move || {
                let mut simulation = simulation;
                let result = panic::catch_unwind(AssertUnwindSafe(|| {
                    run(&mut simulation, &worker_shared, dt, aligned);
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

    /// Queues a command and waits until it has been applied or `deadline`
    /// elapses. Returns `true` if applied before `deadline`, `false` if the
    /// deadline elapsed first (or the worker stopped before applying it).
    pub(crate) fn submit_before(&self, command: S::Command, deadline: Instant) -> bool {
        let mut control = lock(&self.shared.control);
        if control.mode == Mode::Stopped || Instant::now() >= deadline {
            return false;
        }
        control.commands.push(command);
        control.queued += 1;
        let ticket = control.queued;
        self.shared.changed.notify_all();
        while control.applied < ticket && control.mode != Mode::Stopped {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return false;
            }
            control = wait_timeout_on(&self.shared.changed, control, remaining);
        }
        control.applied >= ticket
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

    /// The screen has just taken a published picture to draw it. Call it only
    /// for the picture a refresh takes, not one the screen asked for and
    /// waited on.
    pub(crate) fn picture_taken(&self) {
        let since = self.shared.epoch.elapsed().as_nanos();
        let since = u64::try_from(since).unwrap_or(u64::MAX - 1);
        self.shared.taken.store(since + 1, Ordering::Relaxed);
    }

    /// How the updates follow the screen's takes, once the worker has
    /// compared them; `None` when it does not.
    pub(crate) fn display_phase(&self) -> Option<DisplayPhase> {
        *lock(&self.shared.display_phase)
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

fn run<S: Simulation>(simulation: &mut S, shared: &Shared<S>, dt: Duration, aligned: bool) {
    let mut pacer = Pacer::new(dt, Instant::now());
    let mut alignment = aligned.then(|| Alignment::new(dt));
    // The take the alignment last observed, as `Shared::taken` holds it.
    let mut seen_take = 0;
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
                apply(simulation, shared, commands);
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
                    if remaining == 0 {
                        if pacer.finish(batch) {
                            shared.dropped_backlogs.fetch_add(1, Ordering::Relaxed);
                        }
                        let taken = shared.taken.load(Ordering::Relaxed);
                        if let Some(alignment) = &mut alignment
                            && taken != 0
                        {
                            if taken != seen_take {
                                seen_take = taken;
                                alignment.observe(shared.epoch + Duration::from_nanos(taken - 1));
                            }
                            pacer.shift(alignment.correction(pacer.next_due(), Instant::now()));
                            *lock(&shared.display_phase) = Some(alignment.report());
                        }
                    }
                }
                prepare(simulation, shared);
                let mut control = lock(&shared.control);
                control.updating = false;
                shared.changed.notify_all();
            }
        }
    }
}

/// Applies `commands` in order and publishes after them.
fn apply<S: Simulation>(simulation: &mut S, shared: &Shared<S>, commands: Vec<S::Command>) {
    let count = commands.len() as u64;
    for command in commands {
        simulation.apply(command);
    }
    simulation.publish(&shared.published, Boundary::Commands);
    let mut control = lock(&shared.control);
    control.applied += count;
    shared.changed.notify_all();
}

/// After an update, has the simulation do ahead what it can of the next. The
/// screen may be waiting on a request made during the update, so requests
/// are applied first.
fn prepare<S: Simulation>(simulation: &mut S, shared: &Shared<S>) {
    let commands = {
        let mut control = lock(&shared.control);
        if control.mode == Mode::Stopped {
            return;
        }
        std::mem::take(&mut control.commands)
    };
    if !commands.is_empty() {
        apply(simulation, shared, commands);
    }
    if !simulation.finished() {
        simulation.prepare();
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

    /// Moves the next update `nanos` later, or earlier when negative, without
    /// changing the updates owed so far.
    fn shift(&mut self, nanos: i64) {
        let by = Duration::from_nanos(nanos.unsigned_abs());
        if nanos >= 0 {
            self.last += by;
        } else if let Some(last) = self.last.checked_sub(by) {
            self.last = last;
        }
    }
}

/// Keeps the worker's updates just after the screen's takes.
///
/// The screen takes each new picture shortly after a display refresh, but the
/// worker's clock drifts against the display's: on the Pi 4 cabinet by about
/// 70 ppm, a whole refresh every four minutes. Left free, an update's start
/// wanders through the whole refresh. Where it starts late in the refresh, an
/// update a few milliseconds longer than usual finishes its picture after the
/// next take; where an update ends just before a take, a simulation that
/// builds a picture only once the screen has taken the last, as the match
/// does, publishes it a refresh late, and its next update builds none. Either
/// way refreshes pass without a new picture. Held just after each take, every
/// update ends after it and has nearly a whole refresh for its update and
/// picture. Game time then follows the display's pace, which must be within
/// `LOCK_RANGE` of the fixed step's.
///
/// Most takes come at about the same time after a refresh. Some stray: a slow
/// UI frame delays one, and the UI thread's timer sometimes fires just before
/// the refresh. The alignment follows the punctual takes and ignores strays.
#[derive(Debug)]
struct Alignment {
    dt: Duration,
    /// The latest take observed.
    taken: Option<Instant>,
    /// When the screen takes a picture on time, at a recent refresh.
    punctual: Option<Instant>,
    /// The punctual takes that measure the display's period.
    run: Option<Run>,
    /// Takes in a row that strayed.
    strays: u32,
    /// The share of recent takes that strayed.
    stray_share: f64,
    /// Mean size of the phase error, in nanoseconds.
    error: f64,
}

/// Punctual takes without a long gap between them, and the refreshes from the
/// first to the latest.
#[derive(Clone, Copy, Debug)]
struct Run {
    first: Instant,
    latest: Instant,
    refreshes: u32,
}

impl Run {
    fn new(taken: Instant) -> Self {
        Self {
            first: taken,
            latest: taken,
            refreshes: 0,
        }
    }
}

impl Alignment {
    fn new(dt: Duration) -> Self {
        Self {
            dt,
            taken: None,
            punctual: None,
            run: None,
            strays: 0,
            // Until takes show otherwise, they all stray.
            stray_share: 1.0,
            error: 0.0,
        }
    }

    /// Notes a take. One near the punctual time refines it and extends the
    /// run; one that strays leaves both, unless `MAX_STRAYS` stray in a row,
    /// as when the alignment began with a stray, and then it starts over.
    fn observe(&mut self, taken: Instant) {
        self.taken = Some(taken);
        let Some(punctual) = self.punctual else {
            self.start_over(taken);
            return;
        };
        let period = self.period().unwrap_or(self.dt.as_nanos() as f64);
        let since = nanos_between(punctual, taken) as f64;
        let refreshes = (since / period).round();
        let predicted = shifted(punctual, refreshes * period);
        let deviation = since - refreshes * period;
        let strayed = deviation.abs() > PUNCTUAL_RANGE_NS;
        self.stray_share += (f64::from(u8::from(strayed)) - self.stray_share) / 32.0;
        if !strayed {
            self.punctual = Some(shifted(predicted, deviation * PUNCTUAL_GAIN));
            self.strays = 0;
            self.extend_run(taken);
        } else if self.strays + 1 < MAX_STRAYS {
            self.punctual = Some(predicted);
            self.strays += 1;
        } else {
            self.start_over(taken);
        }
    }

    fn start_over(&mut self, taken: Instant) {
        self.punctual = Some(taken);
        self.run = Some(Run::new(taken));
        self.strays = 0;
    }

    /// Counts the refreshes since the run's latest take by rounding. A gap of
    /// more than `MAX_GAP_REFRESHES`, such as a pause, starts a new run.
    fn extend_run(&mut self, taken: Instant) {
        let dt = self.dt.as_secs_f64();
        match &mut self.run {
            Some(run) => {
                let interval = taken.saturating_duration_since(run.latest).as_secs_f64();
                let refreshes = (interval / dt).round();
                if (1.0..=f64::from(MAX_GAP_REFRESHES)).contains(&refreshes) {
                    run.latest = taken;
                    run.refreshes += refreshes as u32;
                } else {
                    *run = Run::new(taken);
                }
            }
            None => self.run = Some(Run::new(taken)),
        }
    }

    /// The display's period over the run, in nanoseconds, once the run is
    /// long enough to measure it.
    fn period(&self) -> Option<f64> {
        let run = self.run?;
        (run.refreshes >= MIN_LOCK_REFRESHES)
            .then(|| (run.latest - run.first).as_nanos() as f64 / f64::from(run.refreshes))
    }

    fn locked(&self) -> bool {
        let dt = self.dt.as_nanos() as f64;
        self.stray_share <= MAX_STRAY_SHARE
            && self
                .period()
                .is_some_and(|period| (period / dt - 1.0).abs() <= LOCK_RANGE)
    }

    /// How far to move the update due at `due`, in nanoseconds: positive is
    /// later. Nothing until the takes keep the fixed step's pace, nor after
    /// several refreshes without one.
    fn correction(&mut self, due: Instant, now: Instant) -> i64 {
        let (Some(taken), Some(punctual), Some(period)) =
            (self.taken, self.punctual, self.period())
        else {
            return 0;
        };
        if !self.locked() || now.saturating_duration_since(taken) > self.dt * 4 {
            return 0;
        }
        // Takes come once a refresh, so only the remainder is an error.
        let after = nanos_between(shifted(punctual, TAKE_OFFSET_NS), due) as f64;
        let error = after - (after / period).round() * period;
        self.error += (error.abs() - self.error) / 32.0;
        (-error * PHASE_GAIN).clamp(-MAX_SHIFT_NS, MAX_SHIFT_NS) as i64
    }

    fn report(&self) -> DisplayPhase {
        DisplayPhase {
            locked: self.locked(),
            take_period_us: self.period().map(|period| period / 1000.0),
            error_us: self.error / 1000.0,
            stray_percent: self.stray_share * 100.0,
        }
    }
}

/// The time from `earlier` to `later` in nanoseconds, negative if `later`
/// comes first.
fn nanos_between(earlier: Instant, later: Instant) -> i128 {
    if later >= earlier {
        (later - earlier).as_nanos() as i128
    } else {
        -((earlier - later).as_nanos() as i128)
    }
}

/// `instant` moved `nanos` later, or earlier when negative.
fn shifted(instant: Instant, nanos: f64) -> Instant {
    let by = Duration::from_nanos(nanos.abs() as u64);
    if nanos >= 0.0 {
        instant + by
    } else {
        instant.checked_sub(by).unwrap_or(instant)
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
    use std::sync::mpsc;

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
    fn a_request_made_during_an_update_is_applied_before_the_preparation() {
        /// Logs its calls; each update waits for the test's release.
        struct Ordered {
            log: Vec<&'static str>,
            started: mpsc::Sender<()>,
            release: mpsc::Receiver<()>,
        }
        impl Simulation for Ordered {
            type Command = ();
            type Published = ();
            const NAME: &'static str = "Ordered";
            fn first_publication(&mut self) {}
            fn update(&mut self, _dt: Duration) {
                self.log.push("update");
                self.started.send(()).unwrap();
                self.release.recv().unwrap();
            }
            fn apply(&mut self, _command: ()) {
                self.log.push("apply");
            }
            fn publish(&mut self, _published: &Mutex<()>, _after: Boundary) {}
            fn prepare(&mut self) {
                self.log.push("prepare");
            }
        }
        let (started, update_started) = mpsc::channel();
        let (release_update, release) = mpsc::channel();
        let mut worker = SimulationWorker::spawn(
            Ordered {
                log: Vec::new(),
                started,
                release,
            },
            DT,
        )
        .unwrap();
        worker.use_manual_pacing();
        worker.set_paused(false);
        // A request made while the update runs, which then finishes.
        let requester = &worker;
        thread::scope(|scope| {
            scope.spawn(move || {
                update_started.recv().unwrap();
                requester.submit((), false);
                release_update.send(()).unwrap();
            });
            worker.advance(1);
        });
        assert_eq!(worker.stop().unwrap().log, ["update", "apply", "prepare"]);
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

    /// The screen in `play`: the display refreshes every `period` from `first`,
    /// and `latency(refresh)` microseconds after each refresh, or before it
    /// when negative, the screen takes the published picture if it is new.
    struct Screen<L> {
        period: Duration,
        first: Instant,
        latency: L,
        next: usize,
        /// When the picture the screen has not taken was published.
        waiting: Option<Instant>,
        /// The latest take.
        latest: Option<Instant>,
        /// Refreshes without a new picture after the first take, by index.
        missed: Vec<usize>,
    }

    impl<L: Fn(usize) -> i64> Screen<L> {
        fn take_at(&self, refresh: usize) -> Instant {
            let refreshed = self.first + self.period * refresh as u32;
            shifted(refreshed, (self.latency)(refresh) as f64 * 1000.0)
        }

        /// Runs the screen's takes up to `until`.
        fn run(&mut self, until: Instant) {
            while self.take_at(self.next) <= until {
                let take = self.take_at(self.next);
                match self.waiting {
                    Some(published) if published <= take => {
                        self.waiting = None;
                        self.latest = Some(take);
                    }
                    _ if self.latest.is_some() => self.missed.push(self.next),
                    _ => {}
                }
                self.next += 1;
            }
        }
    }

    /// What `play` saw.
    struct Model {
        /// Refreshes without a new picture after the first take, by index.
        missed: Vec<usize>,
        /// Each update's start after the refresh before it, in nanoseconds.
        starts: Vec<i128>,
        /// The alignment's report after each batch.
        reports: Vec<DisplayPhase>,
    }

    impl Model {
        fn missed_from(&self, refresh: usize) -> usize {
            self.missed
                .iter()
                .filter(|&&missed| missed >= refresh)
                .count()
        }
    }

    /// How long a picture takes to build after an update.
    const BUILD: Duration = Duration::from_millis(2);

    /// A model of the worker and the screen, without threads. The worker runs
    /// the updates the pacer says are due back to back, each lasting
    /// `update(index)`. As the match does, it builds a picture after an update
    /// only if the screen has taken the last, and publishes it `BUILD` later.
    /// With `aligned`, the alignment moves the pacer after each batch, as the
    /// run loop does. The display's first refresh comes 5 ms after the worker
    /// starts.
    fn play(
        period: Duration,
        updates: usize,
        aligned: bool,
        update: impl Fn(usize) -> Duration,
        latency: impl Fn(usize) -> i64,
    ) -> Model {
        let origin = Instant::now();
        let mut screen = Screen {
            period,
            first: origin + Duration::from_millis(5),
            latency,
            next: 0,
            waiting: None,
            latest: None,
            missed: Vec::new(),
        };
        let mut pacer = Pacer::new(DT, origin);
        let mut alignment = Alignment::new(DT);
        let mut seen = None;
        let mut clock = origin;
        let mut remaining = 0;
        let mut batch = 0;
        let mut starts = Vec::new();
        let mut reports = Vec::new();
        for index in 0..updates {
            if remaining == 0 {
                clock = clock.max(pacer.next_due());
                batch = pacer.take_due(clock);
                assert!(batch > 0);
                remaining = batch;
            }
            let after = nanos_between(screen.first, clock);
            starts.push(after.rem_euclid(period.as_nanos() as i128));
            clock += update(index);
            screen.run(clock);
            if screen.waiting.is_none() {
                clock += BUILD;
                screen.waiting = Some(clock);
            }
            screen.run(clock);
            pacer.complete();
            remaining -= 1;
            if remaining == 0 {
                pacer.finish(batch);
                if aligned && let Some(take) = screen.latest {
                    if seen != Some(take) {
                        seen = Some(take);
                        alignment.observe(take);
                    }
                    pacer.shift(alignment.correction(pacer.next_due(), clock));
                    reports.push(alignment.report());
                }
            }
        }
        Model {
            missed: screen.missed,
            starts,
            reports,
        }
    }

    /// The Pi 4 cabinet's display refreshes about 70 ppm faster than 60 Hz.
    const CABINET_REFRESH: Duration = Duration::from_nanos(16_665_500);

    /// Every 15th update is as long as a bot's ground survey on the cabinet.
    fn surveys(update: usize) -> Duration {
        if update.is_multiple_of(15) {
            Duration::from_millis(13)
        } else {
            Duration::from_millis(6)
        }
    }

    /// The screen takes each picture 0.3 ms after the refresh.
    fn on_time(_refresh: usize) -> i64 {
        300
    }

    #[test]
    fn updates_held_after_the_takes_miss_no_refresh() {
        // Two whole cycles of the worker's clock slipping against the display.
        let free = play(CABINET_REFRESH, 30_000, false, surveys, on_time);
        assert!(
            free.missed_from(600) > 1_000,
            "{} missed",
            free.missed_from(600)
        );
        let aligned = play(CABINET_REFRESH, 30_000, true, surveys, on_time);
        assert_eq!(aligned.missed_from(600), 0);
        let last = aligned.reports.last().unwrap();
        assert!(last.locked);
        assert!(
            (last.take_period_us.unwrap() - 16_665.5).abs() < 0.1,
            "{last:?}"
        );
        // Each update starts 0.5 ms after the refresh's take.
        for &start in &aligned.starts[600..] {
            assert!((750_000..=900_000).contains(&start), "{start}");
        }
    }

    #[test]
    fn stray_takes_barely_move_the_updates() {
        // A slow UI frame delays every fifth take by 9 ms, and the UI timer
        // takes every seventh picture 1.5 ms before the refresh.
        let strays = |refresh: usize| match refresh {
            _ if refresh.is_multiple_of(5) => 9_000,
            _ if refresh.is_multiple_of(7) => -1_500,
            _ => on_time(refresh),
        };
        let aligned = play(CABINET_REFRESH, 6_000, true, surveys, strays);
        let last = aligned.reports.last().unwrap();
        assert!(last.locked);
        assert!((25.0..40.0).contains(&last.stray_percent), "{last:?}");
        for &start in &aligned.starts[600..] {
            assert!((750_000..=900_000).contains(&start), "{start}");
        }
    }

    #[test]
    fn a_display_at_another_rate_leaves_the_clock_free() {
        let at_50_hz = Duration::from_millis(20);
        let aligned = play(at_50_hz, 3_000, true, surveys, on_time);
        assert!(aligned.reports.iter().all(|report| !report.locked));
        let free = play(at_50_hz, 3_000, false, surveys, on_time);
        assert_eq!(aligned.starts, free.starts);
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
