//! Opt-in production match diagnostics. No counters drive simulation.
//! Use a fresh client for each run. The UI and worker share process totals.
use super::SurfaceSortieState;
use std::{
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

pub fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("SPACEWARS_AIR_PROFILE").as_deref() == Ok("1"))
}

pub struct DrawCost {
    calls: AtomicU64,
    nanos: AtomicU64,
}

pub static BANDS: DrawCost = DrawCost::new();
pub static RASTER: DrawCost = DrawCost::new();

impl DrawCost {
    pub(crate) const fn new() -> Self {
        Self {
            calls: AtomicU64::new(0),
            nanos: AtomicU64::new(0),
        }
    }

    pub fn start(&self) -> Option<DrawTimer<'_>> {
        enabled().then(|| DrawTimer(self, Instant::now()))
    }

    pub fn totals(&self) -> (u64, u64) {
        (
            self.calls.load(Ordering::Relaxed),
            self.nanos.load(Ordering::Relaxed),
        )
    }
}

pub struct DrawTimer<'a>(&'a DrawCost, Instant);
impl Drop for DrawTimer<'_> {
    fn drop(&mut self) {
        let ns = self.1.elapsed().as_nanos() as u64;
        self.0.nanos.fetch_add(ns, Ordering::Relaxed);
        self.0.calls.fetch_add(1, Ordering::Relaxed);
    }
}

pub struct Workload {
    pub bodies: usize,
    pub debris: usize,
    pub loose: usize,
    pub fragments: usize,
    pub removed: u64,
    pub deposited: u64,
}

impl SurfaceSortieState {
    /// Read counters only. The full terrain audit scans every material cell.
    pub fn air_workload(&self) -> Workload {
        let terrain = &self.world.terrain;
        Workload {
            bodies: self.world.physics.world.body_count(),
            debris: self.world.debris.len(),
            loose: terrain.loose.as_ref().map_or(0, |pool| pool.len()),
            fragments: terrain.fragments.len(),
            removed: terrain.removed_cells,
            deposited: terrain
                .loose
                .as_ref()
                .map_or(0, |pool| pool.deposited_cells()),
        }
    }
}
