//! Bounded 2-thread deterministic fork-join helper.
//!
//! Uses at most one lazily spawned helper thread plus the calling thread (2 cores
//! max) so the simulation never saturates a 4-core Raspberry Pi 4 and leaves CPU
//! headroom for rendering, audio, and OS services. When idle, the helper blocks
//! on a condition variable at 0% CPU. Nested or concurrent `join` calls execute
//! inline on the calling thread rather than blocking or spawning extra threads.
//!
//! Set `SPACEWARS_PARALLEL_WORKERS=1` to disable the helper thread completely.
//! Multi-sim processes (such as `engine-agent`) can call
//! [`set_default_single_threaded`] at startup or [`disable_on_current_thread`]
//! on worker-pool threads so independent simulations never spawn or contend for
//! the per-simulation helper thread.

use std::any::Any;
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

const STATUS_RUNNING: u8 = 0;
const STATUS_DONE_OK: u8 = 1;
const STATUS_DONE_PANIC: u8 = 2;

struct Job {
    func: fn(*mut ()),
    data: *mut (),
}

// SAFETY: `Job` is created solely inside `join` for a `Send` closure and always
// runs to completion before `join` returns or unwinds.
unsafe impl Send for Job {}

struct WorkerState {
    job: Option<Job>,
    done: bool,
    panic: Option<Box<dyn Any + Send>>,
}

struct Worker {
    busy: AtomicBool,
    status: AtomicU8,
    state: Mutex<WorkerState>,
    wake_worker: Condvar,
    wake_caller: Condvar,
}

impl Worker {
    fn spawn() -> Arc<Self> {
        let worker = Arc::new(Self {
            busy: AtomicBool::new(false),
            status: AtomicU8::new(STATUS_DONE_OK),
            state: Mutex::new(WorkerState {
                job: None,
                done: true,
                panic: None,
            }),
            wake_worker: Condvar::new(),
            wake_caller: Condvar::new(),
        });
        let bg = Arc::clone(&worker);
        std::thread::Builder::new()
            .name("sw-worker-1".into())
            .spawn(move || {
                loop {
                    let job = {
                        let mut st = bg.state.lock().unwrap_or_else(|e| e.into_inner());
                        while st.job.is_none() {
                            st = bg.wake_worker.wait(st).unwrap_or_else(|e| e.into_inner());
                        }
                        st.job.take().unwrap()
                    };
                    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        (job.func)(job.data);
                    }));
                    let mut st = bg.state.lock().unwrap_or_else(|e| e.into_inner());
                    let code = match res {
                        Ok(()) => STATUS_DONE_OK,
                        Err(payload) => {
                            st.panic = Some(payload);
                            STATUS_DONE_PANIC
                        }
                    };
                    st.done = true;
                    bg.status.store(code, Ordering::Release);
                    bg.wake_caller.notify_one();
                }
            })
            .expect("spawn bounded simulation worker");
        worker
    }

    fn wait_done(&self) -> Option<Box<dyn Any + Send>> {
        // Brief spin absorbs tiny imbalances without a futex syscall; longer
        // waits sleep on the condition variable at 0% CPU.
        for _ in 0..64 {
            let s = self.status.load(Ordering::Acquire);
            if s == STATUS_DONE_OK {
                return None;
            }
            if s == STATUS_DONE_PANIC {
                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                return st.panic.take();
            }
            std::hint::spin_loop();
        }
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        while !st.done {
            st = self.wake_caller.wait(st).unwrap_or_else(|e| e.into_inner());
        }
        st.panic.take()
    }
}

static DEFAULT_SINGLE_THREADED: AtomicBool = AtomicBool::new(false);
static MAX_THREADS: OnceLock<usize> = OnceLock::new();
static WORKER: OnceLock<Arc<Worker>> = OnceLock::new();

thread_local! {
    static THREAD_DISABLED: Cell<bool> = const { Cell::new(false) };
}

/// Default this process to 1 thread per simulation when
/// `SPACEWARS_PARALLEL_WORKERS` is not explicitly set. Call early in startup
/// for headless multi-sim binaries (such as `engine-agent`).
pub fn set_default_single_threaded() {
    DEFAULT_SINGLE_THREADED.store(true, Ordering::Relaxed);
}

/// Keep all simulation work on the current thread strictly single-threaded
/// without spawning or contending for the shared helper thread.
pub fn disable_on_current_thread() {
    THREAD_DISABLED.with(|flag| flag.set(true));
}

/// Configured thread cap (`1` or `2`). Defaults to `2` when the host reports at
/// least two hardware threads (unless [`set_default_single_threaded`] was
/// called before first use); `SPACEWARS_PARALLEL_WORKERS=1` forces 1 thread.
#[inline]
pub fn max_threads() -> usize {
    *MAX_THREADS.get_or_init(|| {
        let host = std::thread::available_parallelism()
            .map(usize::from)
            .unwrap_or(1);
        let default = if DEFAULT_SINGLE_THREADED.load(Ordering::Relaxed) {
            1
        } else {
            2
        };
        let requested = std::env::var("SPACEWARS_PARALLEL_WORKERS")
            .ok()
            .and_then(|v| v.trim().parse::<usize>().ok())
            .unwrap_or(default);
        requested.clamp(1, host.clamp(1, 2))
    })
}

/// Returns `true` when bounded 2-thread execution is enabled for the current
/// thread.
#[inline]
pub fn enabled() -> bool {
    max_threads() >= 2 && !THREAD_DISABLED.with(Cell::get)
}

/// Run `a` on the calling thread and `b` on the bounded helper thread ONLY when
/// the helper thread was actually claimed to execute `b` concurrently.
///
/// Returns `Err((a, b))` without running either closure if single-threaded or
/// if the helper is currently occupied. Use this for lock-step barrier loops
/// that must fall back to a sequential path rather than deadlocking inline.
pub fn try_join<A, B, RA, RB>(a: A, b: B) -> Result<(RA, RB), (A, B)>
where
    A: FnOnce() -> RA + Send,
    B: FnOnce() -> RB + Send,
    RA: Send,
    RB: Send,
{
    if !enabled() {
        return Err((a, b));
    }
    let worker = WORKER.get_or_init(Worker::spawn);
    if worker
        .busy
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        return Err((a, b));
    }
    Ok(run_on_claimed_worker(worker, a, b))
}

/// Run `a` on the calling thread and `b` on the bounded helper thread (or both
/// sequentially if single-threaded or the helper is already occupied).
pub fn join<A, B, RA, RB>(a: A, b: B) -> (RA, RB)
where
    A: FnOnce() -> RA + Send,
    B: FnOnce() -> RB + Send,
    RA: Send,
    RB: Send,
{
    match try_join(a, b) {
        Ok(res) => res,
        Err((a, b)) => (a(), b()),
    }
}

fn run_on_claimed_worker<A, B, RA, RB>(worker: &Worker, a: A, b: B) -> (RA, RB)
where
    A: FnOnce() -> RA + Send,
    B: FnOnce() -> RB + Send,
    RA: Send,
    RB: Send,
{
    struct Slot<F, R> {
        func: Option<F>,
        result: Option<R>,
    }
    fn run_slot<F: FnOnce() -> R, R>(ptr: *mut ()) {
        // SAFETY: `ptr` points to the caller's live stack `Slot<F, R>`, which
        // remains alive until `WaitGuard` observes completion before returning
        // or unwinding.
        let slot = unsafe { &mut *(ptr as *mut Slot<F, R>) };
        let f = slot.func.take().expect("worker job runs once");
        slot.result = Some(f());
    }

    // Declared BEFORE `guard` so on panic `guard` drops first and waits for the
    // helper thread to finish touching `slot` before `slot` is popped.
    let mut slot = Slot {
        func: Some(b),
        result: None,
    };

    struct WaitGuard<'a> {
        worker: &'a Worker,
        released: bool,
    }
    impl Drop for WaitGuard<'_> {
        fn drop(&mut self) {
            if !self.released {
                let _ = self.worker.wait_done();
                self.worker.busy.store(false, Ordering::Release);
            }
        }
    }

    worker.status.store(STATUS_RUNNING, Ordering::Relaxed);
    {
        let mut st = worker.state.lock().unwrap_or_else(|e| e.into_inner());
        st.done = false;
        st.panic = None;
        st.job = Some(Job {
            func: run_slot::<B, RB>,
            data: (&mut slot as *mut Slot<B, RB>).cast::<()>(),
        });
        worker.wake_worker.notify_one();
    }

    let mut guard = WaitGuard {
        worker,
        released: false,
    };
    let ra = a();
    let panic_b = worker.wait_done();
    worker.busy.store(false, Ordering::Release);
    guard.released = true;

    if let Some(payload) = panic_b {
        std::panic::resume_unwind(payload);
    }
    (ra, slot.result.take().expect("worker produced result"))
}

/// Non-generic fork-join callback suitable for registering with crates that do
/// not depend on `engine-core` (such as vendored `rapier2d`).
pub fn join_dyn(a: &mut (dyn FnMut() + Send), b: &mut (dyn FnMut() + Send)) {
    join(|| a(), || b());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn join_splits_borrowed_slices_and_handles_nesting() {
        let mut data: Vec<u32> = (0..1024).collect();
        let (left, right) = data.split_at_mut(512);
        let (sum_l, sum_r) = join(
            || {
                let (ll, lr) = left.split_at_mut(256);
                let (a, b) = join(
                    || {
                        ll.iter_mut()
                            .map(|x| {
                                *x *= 2;
                                *x as u64
                            })
                            .sum::<u64>()
                    },
                    || {
                        lr.iter_mut()
                            .map(|x| {
                                *x *= 2;
                                *x as u64
                            })
                            .sum::<u64>()
                    },
                );
                a + b
            },
            || {
                right
                    .iter_mut()
                    .map(|x| {
                        *x *= 2;
                        *x as u64
                    })
                    .sum::<u64>()
            },
        );
        let expected: u64 = (0..1024u64).map(|x| x * 2).sum();
        assert_eq!(sum_l + sum_r, expected);
        assert!(data.iter().enumerate().all(|(i, &v)| v == (i as u32) * 2));
    }

    #[test]
    fn join_dyn_and_panic_recovery_leave_worker_healthy() {
        let res_b =
            std::panic::catch_unwind(|| join(|| 1u32, || -> u32 { panic!("worker panic test") }));
        assert!(res_b.is_err());

        let res_a = std::panic::catch_unwind(|| {
            let mut touched = 0u32;
            join(
                || -> u32 { panic!("caller panic test") },
                || {
                    touched = 42;
                    touched
                },
            )
        });
        assert!(res_a.is_err());

        let mut x = 0;
        let mut y = 0;
        join_dyn(&mut || x = 7, &mut || y = 11);
        assert_eq!((x, y), (7, 11));
    }

    #[test]
    fn concurrent_callers_never_deadlock() {
        std::thread::scope(|s| {
            for t in 0..8u64 {
                s.spawn(move || {
                    for iter in 0..50u64 {
                        let (a, b) = join(|| t * 100 + iter, || t * 1000 + iter);
                        assert_eq!(a, t * 100 + iter);
                        assert_eq!(b, t * 1000 + iter);
                    }
                });
            }
        });
    }

    #[test]
    fn disable_on_current_thread_runs_inline_without_affecting_other_threads() {
        let outer_enabled = enabled();
        std::thread::spawn(|| {
            disable_on_current_thread();
            assert!(!enabled());
            let caller_id = std::thread::current().id();
            let (id_a, id_b) = join(
                || std::thread::current().id(),
                || std::thread::current().id(),
            );
            assert_eq!(id_a, caller_id);
            assert_eq!(id_b, caller_id);
        })
        .join()
        .unwrap();
        assert_eq!(enabled(), outer_enabled);
    }

    #[test]
    fn try_join_rejects_nested_call_without_deadlock() {
        let mut claimed = None;
        for _ in 0..10_000 {
            match try_join(
                || {
                    let nested = try_join(|| 1u32, || 2u32);
                    assert!(nested.is_err());
                    10u32
                },
                || 20u32,
            ) {
                Ok(pair) => {
                    claimed = Some(pair);
                    break;
                }
                Err(_) if !enabled() => break,
                Err(_) => std::thread::yield_now(),
            }
        }
        if enabled() {
            assert_eq!(claimed, Some((10, 20)));
        }
    }
}
