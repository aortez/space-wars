//! One production slot per outpost. The slot keeps the original payment.
//! The physical tank alone owns elapsed work, support, damage and activation.

use super::*;
use crate::{
    bases::{
        BaseId,
        stores::{ENERGY_CAPACITY, MINERAL_CAPACITY, Shortage, TankCost},
    },
    tanks::{AssemblyStatus, TankPhase},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct TankRecipe {
    pub cost: TankCost,
    pub duration: Duration,
}

impl Default for TankRecipe {
    fn default() -> Self {
        Self {
            cost: TankCost {
                minerals: 50,
                energy: 25,
            },
            duration: Duration::from_secs(20),
        }
    }
}

/// A receipt for one physical actor, including after it becomes a defender.
/// The payer is historical. Only the current owner can finish a build.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct TankJob {
    pub id: TankId,
    pub home: usize,
    pub base: BaseId,
    pub payer: PlayerId,
    pub started: u64,
    pub recipe: TankRecipe,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TankWait {
    Base,
    Healing,
    Resources(Shortage),
    Site,
    Quota,
    Capacity,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum TankProduction {
    Waiting {
        recipe: TankRecipe,
        reason: TankWait,
    },
    Building {
        job: TankJob,
        elapsed: Duration,
    },
    Paused {
        job: TankJob,
        elapsed: Duration,
        reason: AssemblyStatus,
    },
    Ready {
        job: TankJob,
    },
    Assigned {
        job: TankJob,
    },
    Lost {
        job: TankJob,
    },
}

impl TankProduction {
    /// A loss is a one-step report. It no longer holds the slot.
    pub fn occupant(self) -> Option<TankJob> {
        match self {
            Self::Waiting { .. } | Self::Lost { .. } => None,
            Self::Building { job, .. }
            | Self::Paused { job, .. }
            | Self::Ready { job }
            | Self::Assigned { job } => Some(job),
        }
    }
}

#[derive(Clone)]
pub(super) struct Production {
    recipe: TankRecipe,
    slots: Vec<Slot>,
}

#[derive(Clone, Copy)]
enum Slot {
    Waiting(TankWait),
    Paid(TankJob),
    Lost { job: TankJob, tick: u64 },
}

impl Slot {
    fn retire(&mut self, id: TankId, tick: u64) {
        if let Self::Paid(job) = *self
            && job.id == id
        {
            *self = Self::Lost { job, tick };
        }
    }
}

impl SurfaceSortieState {
    /// Opt in at match setup. Later tuning applies only to future purchases.
    pub fn enable_tank_production(&mut self, recipe: TankRecipe) {
        assert!(self.construction.is_some());
        assert!(!recipe.duration.is_zero());
        assert!((1..=ENERGY_CAPACITY).contains(&u64::from(recipe.cost.energy)));
        assert!((1..=MINERAL_CAPACITY).contains(&u64::from(recipe.cost.minerals)));
        if let Some(production) = &mut self.production {
            production.recipe = recipe;
        } else {
            assert_eq!(self.tick(), 0);
            self.production = Some(Production {
                recipe,
                slots: vec![Slot::Waiting(TankWait::Base); self.claims.len()],
            });
        }
    }

    pub fn tank_production(&self, home: usize) -> Option<TankProduction> {
        use TankProduction::*;
        let production = self.production.as_ref()?;
        Some(match *production.slots.get(home)? {
            Slot::Waiting(reason) => Waiting {
                recipe: production.recipe,
                reason,
            },
            Slot::Lost { job, .. } => Lost { job },
            Slot::Paid(job) => match self.world.physics.tanks.phase(job.id) {
                None => Lost { job },
                Some(TankPhase::Operational { .. }) => Assigned { job },
                Some(TankPhase::Assembling(build)) => {
                    let elapsed = build.elapsed;
                    if build.status != AssemblyStatus::Working {
                        Paused {
                            job,
                            elapsed,
                            reason: build.status,
                        }
                    } else if build.ready() {
                        Ready { job }
                    } else {
                        Building { job, elapsed }
                    }
                }
            },
        })
    }

    /// Called once by the construction step, after income and pilot care.
    pub(super) fn update_tank_production(&mut self) {
        let Some(mut production) = self.production.take() else {
            return;
        };
        let tick = self.tick();
        for loss in self.tank_losses() {
            if let Some(site) = loss.phase.site()
                && self.world.physics.tanks.phase(loss.id).is_none()
            {
                production.slots[site.home].retire(loss.id, tick);
            }
        }
        for (home, slot) in production.slots.iter_mut().enumerate() {
            match *slot {
                Slot::Paid(job) => {
                    // An explicit host retirement may have no damage record.
                    // Only removal from the canonical actor table is terminal.
                    if self.world.physics.tanks.phase(job.id).is_none() {
                        slot.retire(job.id, tick);
                    }
                    continue;
                }
                Slot::Lost { tick: lost, .. } if lost == tick => continue,
                _ => {}
            }
            if self.match_outcome().is_none() {
                *slot = match self.buy_tank(home, production.recipe) {
                    Ok(job) => Slot::Paid(job),
                    Err(reason) => Slot::Waiting(reason),
                };
            }
        }
        self.production = Some(production);
    }

    fn buy_tank(&mut self, home: usize, recipe: TankRecipe) -> Result<TankJob, TankWait> {
        let project = self.base_project(home).ok_or(TankWait::Base)?;
        let base = project.id.ok_or(TankWait::Base)?;
        let owner = project
            .owner
            .filter(|&p| project.operational_for(p))
            .ok_or(TankWait::Base)?;
        if self
            .base_service(project, owner.index())
            .is_some_and(|s| matches!(s.status, CareStatus::Healing | CareStatus::WaitingForEnergy))
        {
            return Err(TankWait::Healing);
        }

        let paid = self.world.physics.bases.live[&home]
            .stores
            .after_tank_purchase(recipe.cost)
            .map_err(TankWait::Resources)?;
        let id =
            self.admit_tank(base, owner, recipe.duration)
                .map_err(|error| {
                    use TankAdmissionError::*;
                    match error {
                        AtCapacity => TankWait::Capacity,
                        AlreadyAssigned => TankWait::Quota,
                        BaseUnavailable => TankWait::Base,
                        Occupied | Unsupported | OutOfReach | WorkLimit | QueriesStale
                        | RetryLater => TankWait::Site,
                        InvalidDuration | AutomaticProduction => {
                            unreachable!("scheduler uses a validated recipe")
                        }
                    }
                })?;
        // Admission only inserts the tank. No other ledger user or base
        // transition can run between preparing the payment and this commit.
        self.world.physics.bases.live.get_mut(&home).unwrap().stores = paid;
        Ok(TankJob {
            id,
            home,
            base,
            payer: owner,
            started: self.tick(),
            recipe,
        })
    }
}
