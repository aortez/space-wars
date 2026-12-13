//! The base's local inventory. Economic units have no physical counterpart.
//! One billionth of a unit per increment keeps credits exact at the game's
//! integer rates and the simulation clock's nanosecond resolution.

use serde::Serialize;
use std::time::Duration;

pub const ENERGY_CAPACITY: u64 = 100;
pub const MINERAL_CAPACITY: u64 = 100;
pub const ENERGY_PER_SECOND: u32 = 1;
pub const MINERALS_PER_SECOND: u32 = 1;
const SCALE: u64 = 1_000_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resource {
    Energy,
    Minerals,
}

/// Read-only amounts in game units for one resource over this base's life.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Store {
    pub amount: f64,
    pub capacity: f64,
    /// Current available rate, zero while paused or full.
    pub income_per_second: f64,
    pub credited: f64,
    pub spent: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct BaseStores {
    pub energy: Store,
    pub minerals: Store,
}

#[derive(Clone, Debug, Default)]
struct Balance {
    amount: u64,
    // One bounded credit per tick, for at most u64::MAX ticks.
    credited: u128,
}

impl Balance {
    fn credit(&mut self, dt: Duration, rate: u32, capacity: u64) {
        let room = capacity * SCALE - self.amount;
        let added = (dt.as_nanos() * u128::from(rate)).min(u128::from(room));
        self.amount += added as u64;
        self.credited += added;
    }

    fn debit(&mut self, requested: f64) -> Option<f64> {
        if !requested.is_finite() || requested < 0.0 {
            return None;
        }
        // Truncate partial increments. Consumers receive only what was paid.
        let paid = if requested >= self.amount as f64 / SCALE as f64 {
            self.amount
        } else {
            (requested * SCALE as f64) as u64
        };
        self.amount -= paid;
        Some(paid as f64 / SCALE as f64)
    }

    fn read(&self, active: bool, rate: u32, capacity: u64) -> Store {
        Store {
            amount: self.amount as f64 / SCALE as f64,
            capacity: capacity as f64,
            income_per_second: if active && self.amount < capacity * SCALE {
                f64::from(rate)
            } else {
                0.0
            },
            credited: self.credited as f64 / SCALE as f64,
            spent: (self.credited - u128::from(self.amount)) as f64 / SCALE as f64,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Ledger {
    energy: Balance,
    minerals: Balance,
}

impl Ledger {
    pub(crate) fn produce(&mut self, dt: Duration) {
        self.energy.credit(dt, ENERGY_PER_SECOND, ENERGY_CAPACITY);
        self.minerals
            .credit(dt, MINERALS_PER_SECOND, MINERAL_CAPACITY);
    }

    pub(crate) fn debit(&mut self, resource: Resource, requested: f64) -> Option<f64> {
        match resource {
            Resource::Energy => self.energy.debit(requested),
            Resource::Minerals => self.minerals.debit(requested),
        }
    }

    pub(crate) fn read(&self, active: bool) -> BaseStores {
        BaseStores {
            energy: self.energy.read(active, ENERGY_PER_SECOND, ENERGY_CAPACITY),
            minerals: self
                .minerals
                .read(active, MINERALS_PER_SECOND, MINERAL_CAPACITY),
        }
    }
}
