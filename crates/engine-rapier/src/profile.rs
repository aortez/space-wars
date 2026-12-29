//! Opt-in, thread-local wall timings for development runners. Spans are
//! inclusive: for example, packing is part of settling, not additional work.
//! Disabled spans do not read a clock. These diagnostics are never state inputs.
use std::{
    cell::RefCell,
    collections::BTreeMap,
    marker::PhantomData,
    rc::Rc,
    time::{Duration, Instant},
};

#[derive(Debug, Clone, Copy, Default, serde::Serialize)]
pub struct Sample {
    pub calls: u64,
    pub total_ms: f64,
    pub max_ms: f64,
}

#[derive(Default)]
pub struct Profile {
    enabled: bool,
    samples: BTreeMap<&'static str, Sample>,
}

impl Profile {
    /// Accumulate only this caller's work. A live client shares its thread
    /// with unrelated scenes and may return to the launcher at any time.
    pub fn measure<R>(&mut self, run: impl FnOnce() -> R) -> R {
        struct Restore<'a>(&'a mut Profile);
        impl Drop for Restore<'_> {
            fn drop(&mut self) {
                PROFILE.with_borrow_mut(|p| std::mem::swap(p, self.0));
            }
        }
        self.enabled = true;
        PROFILE.with_borrow_mut(|p| std::mem::swap(p, self));
        let _restore = Restore(self);
        run()
    }

    pub fn samples(&self) -> &BTreeMap<&'static str, Sample> {
        &self.samples
    }

    pub fn record(&mut self, name: &'static str, duration: Duration) {
        let elapsed = duration.as_secs_f64() * 1000.0;
        let sample = self.samples.entry(name).or_default();
        sample.calls += 1;
        sample.total_ms += elapsed;
        sample.max_ms = sample.max_ms.max(elapsed);
    }
}

thread_local! {
    static PROFILE: RefCell<Profile> = RefCell::default();
}

/// Enable or disable collection on this thread, clearing earlier samples.
/// Call only between spans (normally before a benchmark's first tick).
pub fn set_enabled(enabled: bool) {
    PROFILE.with_borrow_mut(|profile| {
        profile.enabled = enabled;
        profile.samples.clear();
    });
}

/// Drain completed spans outside the timed update, usually once per tick.
pub fn take() -> BTreeMap<&'static str, Sample> {
    PROFILE.with_borrow_mut(|profile| std::mem::take(&mut profile.samples))
}

#[must_use]
pub struct Span {
    name: &'static str,
    started: Option<Instant>,
    // A span must finish on the thread whose collector it started in.
    thread: PhantomData<Rc<()>>,
}

pub fn span(name: &'static str) -> Span {
    Span {
        name,
        started: PROFILE.with_borrow(|profile| profile.enabled.then(Instant::now)),
        thread: PhantomData,
    }
}

impl Drop for Span {
    fn drop(&mut self) {
        if let Some(started) = self.started {
            PROFILE.with_borrow_mut(|profile| profile.record(self.name, started.elapsed()));
        }
    }
}

#[test]
fn a_scoped_profile_accumulates_across_updates_and_restores_the_outer_collector() {
    set_enabled(true);
    let mut scene = Profile::default();
    for _ in 0..2 {
        scene.measure(|| drop(span("step")));
        drop(span("outside"));
    }
    assert_eq!(scene.samples()["step"].calls, 2);
    assert_eq!(scene.samples().len(), 1);
    let outer = take();
    assert_eq!(outer["outside"].calls, 2);
    assert_eq!(outer.len(), 1);
    set_enabled(false);
    scene.measure(|| drop(span("step")));
    drop(span("disabled"));
    assert!(take().is_empty());
    assert_eq!(scene.samples()["step"].calls, 3);
}
