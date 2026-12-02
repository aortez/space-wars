//! Work done on a thread of its own, a quota of steps at a time.
//!
//! A [`Background`] runs work that advances one step at a time, such as a
//! search for a move, on a thread of its own. Each call to
//! [`Background::advance`] sets another quota going and reports what the
//! work had found by the last quota taken, without waiting for the thread. A
//! caller that advances once a frame reads each report a frame after its
//! quota began, so the work runs while the frame is drawn. Should the caller
//! advance twice in a frame, the thread takes the two quotas one after the
//! other, and a later call reads their reports.
//!
//! [`Background::wait`] waits for every quota set going to be taken. After
//! the same number of calls to `advance`, it reports the same on any machine,
//! as if the caller had taken the steps itself.
//!
//! [`Background::stop`] ends the work after the step in hand and returns what
//! it had found. Dropping a `Background` ends the work the same way without
//! waiting for it.

use std::panic;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread::{self, JoinHandle};

/// Work that advances one step at a time and can say after any step what it
/// has found so far.
pub trait Steps: Send + 'static {
    /// What the work finds.
    type Output: Send + 'static;

    /// Takes one step. A step should be short, since the work can only stop
    /// between steps.
    fn step(&mut self);
    /// Whether the work has nothing left to do.
    fn is_finished(&self) -> bool;
    /// What the work has found so far, which is its result once it has
    /// finished.
    fn output(&self) -> Self::Output;
}

/// What the work had found at the end of a quota.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Report<O> {
    pub output: O,
    /// How many steps the work has taken in all.
    pub steps: u64,
    /// Whether the work has finished, so that `output` is its result.
    pub finished: bool,
}

impl<O> Report<O> {
    fn of<W: Steps<Output = O>>(work: &W, steps: u64) -> Self {
        Self {
            output: work.output(),
            steps,
            finished: work.is_finished(),
        }
    }
}

/// Work running on a thread of its own. See the [module documentation](self).
pub struct Background<W: Steps> {
    /// How many steps each quota takes.
    quota: u64,
    /// The report of the last quota read.
    last: Report<W::Output>,
    runner: Runner<W>,
}

enum Runner<W: Steps> {
    Thread(Worker<W>),
    /// The work needed no thread, or none could be made, and the caller
    /// takes each quota set going as it next advances or waits. The work is
    /// boxed, so that a `Background` is small whatever its work.
    Caller {
        work: Box<W>,
        /// Whether a quota has been set going that the caller has yet to
        /// take.
        in_hand: bool,
    },
}

impl<W: Steps> Background<W> {
    /// Sets `work` going on a thread of its own, `quota` steps at a time,
    /// with the first quota under way. A quota is at least one step.
    ///
    /// Work that has already finished needs no thread. Should no thread be
    /// made, the caller takes each quota set going as it next advances or
    /// waits instead. Its reports are then those of a thread that takes each
    /// quota before the caller advances again.
    pub fn start(work: W, quota: u64) -> Self {
        let quota = quota.max(1);
        let last = Report::of(&work, 0);
        let runner = if last.finished {
            Runner::Caller {
                work: Box::new(work),
                in_hand: false,
            }
        } else {
            match Worker::spawn(work) {
                Ok(mut worker) => {
                    worker.order(quota);
                    Runner::Thread(worker)
                }
                Err(work) => Runner::Caller {
                    work: Box::new(work),
                    in_hand: true,
                },
            }
        };
        Self {
            quota,
            last,
            runner,
        }
    }

    /// Reads the reports that the work has given, without waiting for any,
    /// and sets another quota going if there is more to do. Returns the
    /// newest report, which may be some quotas behind those set going. Once
    /// the work has finished, returns its result each time.
    ///
    /// A panic in the work reaches the caller here once the thread has
    /// ended, or as it waits.
    pub fn advance(&mut self) -> &Report<W::Output> {
        self.read(false);
        if !self.last.finished {
            match &mut self.runner {
                Runner::Thread(worker) => worker.order(self.quota),
                Runner::Caller { in_hand, .. } => *in_hand = true,
            }
        }
        &self.last
    }

    /// The newest report read, by the last advance or wait, without reading
    /// any more.
    pub fn last(&self) -> &Report<W::Output> {
        &self.last
    }

    /// Waits for every quota set going to be taken and returns what the work
    /// had found by then. After the same number of calls to
    /// [`advance`](Self::advance), that is the same on any machine. Sets no
    /// quota going.
    ///
    /// A panic in the work reaches the caller here.
    pub fn wait(&mut self) -> &Report<W::Output> {
        self.read(true);
        &self.last
    }

    /// Ends the work after the step in hand and returns what it had found.
    /// That may include steps of a quota that no report has shown.
    pub fn stop(self) -> W::Output {
        match self.runner {
            Runner::Thread(worker) => worker.stop().output(),
            Runner::Caller { work, .. } => work.output(),
        }
    }

    /// Reads the reports of the quotas set going: every one, waiting for
    /// each, if `wait` is set, and otherwise those that the thread has given.
    fn read(&mut self, wait: bool) {
        match &mut self.runner {
            Runner::Thread(worker) => {
                if let Some(report) = worker.collect(wait) {
                    self.last = report;
                }
            }
            Runner::Caller { work, in_hand } => {
                if std::mem::take(in_hand) {
                    let taken = take(work.as_mut(), self.quota, &AtomicBool::new(false));
                    self.last = Report::of(work.as_ref(), self.last.steps + taken);
                }
            }
        }
    }
}

/// The thread that a `Background` runs its work on, and the means of
/// talking to it.
struct Worker<W: Steps> {
    /// Quotas for the thread to take. Without this the thread ends when it
    /// next waits for a quota.
    quotas: Option<Sender<u64>>,
    reports: Receiver<Report<W::Output>>,
    /// Asks the thread to end after its step in hand.
    stopping: Arc<AtomicBool>,
    thread: Option<JoinHandle<W>>,
    /// How many quotas have been ordered whose reports are still to be read.
    in_hand: u64,
}

impl<W: Steps> Worker<W> {
    /// Makes the thread and hands it `work`, or gives `work` back if no
    /// thread could be made.
    fn spawn(work: W) -> Result<Self, W> {
        let (hand_over, handed) = mpsc::sync_channel(1);
        let (quotas, ordered) = mpsc::channel();
        let (reporter, reports) = mpsc::channel();
        let stopping = Arc::new(AtomicBool::new(false));
        let asked = Arc::clone(&stopping);
        let spawned = thread::Builder::new()
            .name("background".into())
            .spawn(move || {
                let work = handed
                    .recv()
                    .expect("the work is handed over once the thread is made");
                run(work, &ordered, &reporter, &asked)
            });
        match spawned {
            Ok(thread) => {
                hand_over.send(work).expect("the thread waits for its work");
                Ok(Self {
                    quotas: Some(quotas),
                    reports,
                    stopping,
                    thread: Some(thread),
                    in_hand: 0,
                })
            }
            // The closure is gone, and the receiver with it, but the work
            // was never sent.
            Err(_) => Err(work),
        }
    }

    fn order(&mut self, quota: u64) {
        let quotas = self.quotas.as_ref().expect("a running worker has quotas");
        // A thread that has panicked takes no quota, and the next collect
        // says why.
        let _ = quotas.send(quota);
        self.in_hand += 1;
    }

    /// Reads the reports of the quotas ordered, waiting for each if `wait` is
    /// set and otherwise reading those that the thread has given, and returns
    /// the newest. Raises a panic in the work again.
    fn collect(&mut self, wait: bool) -> Option<Report<W::Output>> {
        let mut newest = None;
        while self.in_hand > 0 {
            let report = if wait {
                self.reports.recv().map_err(|_| TryRecvError::Disconnected)
            } else {
                self.reports.try_recv()
            };
            match report {
                Ok(report) => {
                    // Once the work has finished, the thread ends and takes
                    // none of the quotas ordered since.
                    self.in_hand = if report.finished { 0 } else { self.in_hand - 1 };
                    newest = Some(report);
                }
                Err(TryRecvError::Empty) => break,
                // While its worker lives, only a panic ends a thread with a
                // quota in hand.
                Err(TryRecvError::Disconnected) => match self.thread.take().map(JoinHandle::join) {
                    Some(Err(payload)) => panic::resume_unwind(payload),
                    _ => unreachable!("the thread ended without a report or a panic"),
                },
            }
        }
        newest
    }

    /// Asks the thread to end after its step in hand, waits for it and
    /// returns the work.
    fn stop(mut self) -> W {
        self.stopping.store(true, Ordering::Relaxed);
        self.quotas = None;
        let thread = self.thread.take().expect("a running worker has its thread");
        match thread.join() {
            Ok(work) => work,
            Err(payload) => panic::resume_unwind(payload),
        }
    }
}

impl<W: Steps> Drop for Worker<W> {
    fn drop(&mut self) {
        // The thread ends after its step in hand, or as soon as it waits for
        // a quota that cannot come, and drops the work itself.
        self.stopping.store(true, Ordering::Relaxed);
    }
}

/// Takes each quota ordered and reports on it, until the work has finished,
/// its `Background` has gone or it is asked to stop. Returns the work.
fn run<W: Steps>(
    mut work: W,
    quotas: &Receiver<u64>,
    reports: &Sender<Report<W::Output>>,
    stopping: &AtomicBool,
) -> W {
    let mut steps = 0;
    while let Ok(quota) = quotas.recv() {
        steps += take(&mut work, quota, stopping);
        if stopping.load(Ordering::Relaxed) {
            break;
        }
        let report = Report::of(&work, steps);
        let finished = report.finished;
        if reports.send(report).is_err() || finished {
            break;
        }
    }
    work
}

/// Takes up to `quota` steps of `work`, fewer if it finishes or is asked to
/// stop, and returns how many it took.
fn take<W: Steps>(work: &mut W, quota: u64, stopping: &AtomicBool) -> u64 {
    let mut taken = 0;
    while taken < quota && !work.is_finished() && !stopping.load(Ordering::Relaxed) {
        work.step();
        taken += 1;
    }
    taken
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::RecvTimeoutError;
    use std::thread::ThreadId;
    use std::time::Duration;

    /// Long enough for any thread to get on with its work, and short enough
    /// to fail a test that hangs.
    const PATIENCE: Duration = Duration::from_secs(10);

    /// Counts its steps and keeps a hash of the count at each, so that a step
    /// taken twice or missed shows.
    #[derive(Default)]
    struct Probe {
        taken: u64,
        hash: u64,
        /// The step to finish at, or none to go on for ever.
        end: Option<u64>,
        /// The step to panic at.
        panic_at: Option<u64>,
        /// The step to hold until told to go on, and where it is told.
        hold_at: Option<(u64, Receiver<()>)>,
        /// The step to tell of, and where to tell the thread it was taken on.
        tell_at: Option<(u64, Sender<ThreadId>)>,
        /// Dropped with the probe, which closes its channel.
        _dropped: Option<Sender<()>>,
    }

    impl Probe {
        fn ending(end: u64) -> Self {
            Self {
                end: Some(end),
                ..Self::default()
            }
        }

        /// The output of a probe after `steps` steps.
        fn output_after(steps: u64) -> (u64, u64) {
            let mut probe = Self::default();
            (0..steps).for_each(|_| probe.step());
            probe.output()
        }
    }

    impl Steps for Probe {
        type Output = (u64, u64);

        fn step(&mut self) {
            self.taken += 1;
            self.hash = (self.hash ^ self.taken).wrapping_mul(0x0100_0000_01b3);
            if self.panic_at == Some(self.taken) {
                panic!("the probe panics at step {}", self.taken);
            }
            if let Some((step, go_on)) = &self.hold_at
                && *step == self.taken
            {
                go_on
                    .recv_timeout(PATIENCE)
                    .expect("the probe is told to go on");
            }
            if let Some((step, tell)) = &self.tell_at
                && *step == self.taken
            {
                let _ = tell.send(thread::current().id());
            }
        }

        fn is_finished(&self) -> bool {
            self.end.is_some_and(|end| self.taken >= end)
        }

        fn output(&self) -> (u64, u64) {
            (self.taken, self.hash)
        }
    }

    /// The reports of waiting for the first quota and then, after each call
    /// to advance, for one more, until the work of 500 steps has finished,
    /// and once more.
    fn reports(mut background: Background<Probe>) -> Vec<Report<(u64, u64)>> {
        let mut reports = vec![*background.wait()];
        for _ in 0..500 {
            let finished = reports.last().is_some_and(|report| report.finished);
            background.advance();
            reports.push(*background.wait());
            if finished {
                break;
            }
        }
        reports
    }

    #[test]
    fn waiting_reports_what_the_work_gives_after_a_quota_for_each_call_wherever_it_runs() {
        for quota in [1, 7, 64, 1000] {
            let expected: Vec<_> = (1..)
                .map(|quotas: u64| (quotas * quota).min(500))
                .take_while(|&steps| steps < 500)
                .chain([500, 500])
                .map(|steps| Report {
                    output: Probe::output_after(steps),
                    steps,
                    finished: steps == 500,
                })
                .collect();

            let threaded = Background::start(Probe::ending(500), quota);
            assert!(matches!(threaded.runner, Runner::Thread(_)));
            assert_eq!(reports(threaded), expected, "{quota} steps a quota");

            // As `start` leaves it should no thread be made.
            let on_caller = Background {
                quota,
                last: Report::of(&Probe::ending(500), 0),
                runner: Runner::Caller {
                    work: Box::new(Probe::ending(500)),
                    in_hand: true,
                },
            };
            assert_eq!(reports(on_caller), expected, "{quota} steps a quota");
        }
    }

    #[test]
    fn advancing_never_waits_and_the_thread_takes_each_quota_set_going_in_turn() {
        // The probe holds its 15th step, in the second quota, until told to
        // go on. Were the caller to wait for that quota, the probe would
        // panic instead of holding for ever.
        let (go_on, held) = mpsc::channel();
        let (tell, told) = mpsc::channel();
        let probe = Probe {
            hold_at: Some((15, held)),
            tell_at: Some((40, tell)),
            ..Probe::default()
        };
        let mut background = Background::start(probe, 10);
        assert_eq!(background.wait().steps, 10);
        for _ in 0..3 {
            assert_eq!(background.advance().steps, 10);
        }

        // The thread takes the four quotas set going one after the other,
        // without the caller.
        go_on.send(()).expect("the probe waits to go on");
        let thread = told
            .recv_timeout(PATIENCE)
            .expect("the thread took the quotas set going");
        assert_ne!(thread, thread::current().id());
        assert_eq!(background.wait().steps, 40);
        assert_eq!(background.stop(), Probe::output_after(40));
    }

    #[test]
    fn stopping_ends_a_quota_in_hand_and_returns_what_the_work_had_found() {
        let (tell, told) = mpsc::channel();
        let probe = Probe {
            tell_at: Some((1000, tell)),
            ..Probe::default()
        };
        let background = Background::start(probe, u64::MAX);
        told.recv_timeout(PATIENCE).expect("the quota is under way");

        let (give, given) = mpsc::channel();
        thread::spawn(move || give.send(background.stop()));
        let (taken, hash) = given
            .recv_timeout(PATIENCE)
            .expect("the work stopped partway through its quota");
        assert!(taken >= 1000);
        assert_eq!((taken, hash), Probe::output_after(taken));
    }

    #[test]
    fn dropping_ends_the_work_partway_through_a_quota() {
        let (tell, told) = mpsc::channel();
        let (dropped, gone) = mpsc::channel::<()>();
        let probe = Probe {
            tell_at: Some((1000, tell)),
            _dropped: Some(dropped),
            ..Probe::default()
        };
        let background = Background::start(probe, u64::MAX);
        told.recv_timeout(PATIENCE).expect("the quota is under way");
        drop(background);
        assert_eq!(
            gone.recv_timeout(PATIENCE),
            Err(RecvTimeoutError::Disconnected),
            "the thread dropped the work"
        );
    }

    #[test]
    fn stopping_or_dropping_ends_the_work_between_quotas() {
        for drops in [false, true] {
            let (dropped, gone) = mpsc::channel::<()>();
            let probe = Probe {
                _dropped: Some(dropped),
                ..Probe::default()
            };
            let mut background = Background::start(probe, 10);
            let Runner::Thread(worker) = &mut background.runner else {
                panic!("unfinished work has a thread");
            };
            // With the first report read and no quota ordered, the thread
            // waits for one.
            assert_eq!(worker.collect(true).map(|report| report.steps), Some(10));
            if drops {
                drop(background);
            } else {
                let (give, given) = mpsc::channel();
                thread::spawn(move || give.send(background.stop()));
                assert_eq!(
                    given.recv_timeout(PATIENCE),
                    Ok(Probe::output_after(10)),
                    "the waiting thread stopped"
                );
            }
            assert_eq!(
                gone.recv_timeout(PATIENCE),
                Err(RecvTimeoutError::Disconnected),
                "the thread dropped the work"
            );
        }
    }

    #[test]
    fn finished_work_takes_no_more_steps_and_needs_no_thread_if_finished_at_the_start() {
        // Six quotas of 10 set going for work of 25 steps.
        let mut background = Background::start(Probe::ending(25), 10);
        for _ in 0..5 {
            background.advance();
        }
        let result = Report {
            output: Probe::output_after(25),
            steps: 25,
            finished: true,
        };
        assert_eq!(*background.wait(), result);
        assert_eq!(*background.advance(), result);
        assert_eq!(background.stop(), Probe::output_after(25));

        let mut finished = Background::start(Probe::ending(0), 10);
        assert!(matches!(finished.runner, Runner::Caller { .. }));
        assert_eq!(
            *finished.advance(),
            Report {
                output: (0, 0),
                steps: 0,
                finished: true,
            }
        );
    }

    #[test]
    #[should_panic(expected = "the probe panics at step 5")]
    fn a_panic_in_the_work_reaches_the_caller_as_it_waits() {
        let probe = Probe {
            panic_at: Some(5),
            ..Probe::default()
        };
        Background::start(probe, 10).wait();
    }
}
