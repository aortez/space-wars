//! One production slot per outpost. The slot keeps the original payment.
//! The physical tank alone owns elapsed work, support, damage and activation.

use super::*;
use crate::{
    bases::{
        BaseId,
        stores::{ENERGY_CAPACITY, MINERAL_CAPACITY, Shortage, TankCost},
    },
    tanks::{AssemblyStatus, TankDamageCause, TankPhase, TankSite},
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
    Occupied,
    Unsupported,
    OutOfReach,
    SearchLimit,
    Quota,
    Capacity,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TankLossReason {
    BaseDestroyed,
    TankDestroyed,
    Retired,
}

/// The job is the immutable receipt. Ownership comes from the live tank
/// even if its outpost has changed hands or its original base is gone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum TankProduction {
    Waiting {
        recipe: TankRecipe,
        reason: TankWait,
    },
    Building {
        job: TankJob,
        owner: PlayerId,
        elapsed: Duration,
    },
    Paused {
        job: TankJob,
        owner: Option<PlayerId>,
        elapsed: Duration,
        reason: AssemblyStatus,
    },
    Ready {
        job: TankJob,
        owner: PlayerId,
    },
    Assigned {
        job: TankJob,
        owner: PlayerId,
    },
    Lost {
        job: TankJob,
        reason: TankLossReason,
    },
}

impl TankProduction {
    /// A loss is a one-step report. It no longer holds the slot.
    pub fn occupant(self) -> Option<TankJob> {
        match self {
            Self::Waiting { .. } | Self::Lost { .. } => None,
            Self::Building { job, .. }
            | Self::Paused { job, .. }
            | Self::Ready { job, .. }
            | Self::Assigned { job, .. } => Some(job),
        }
    }
}

#[derive(Clone)]
pub(super) struct Production {
    recipe: TankRecipe,
    slots: Vec<Slot>,
}

#[derive(Clone, Copy)]
struct Slot {
    purchase: Result<TankJob, TankWait>,
    // A single receipt keeps loss feedback readable across a quick restart.
    last_loss: Option<ProductionLoss>,
}

#[derive(Clone, Copy)]
pub(super) struct ProductionLoss {
    pub job: TankJob,
    pub tick: u64,
    pub reason: TankLossReason,
}

impl SurfaceSortieState {
    /// Normal matches select the default recipe at setup. Later tuning
    /// applies only to future purchases.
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
                slots: vec![
                    Slot {
                        purchase: Err(TankWait::Base),
                        last_loss: None
                    };
                    self.claims.len()
                ],
            });
        }
    }

    pub fn tank_production(&self, home: usize) -> Option<TankProduction> {
        use TankProduction::*;
        let production = self.production.as_ref()?;
        let slot = production.slots.get(home)?;
        if let Some(loss) = slot.last_loss.filter(|l| l.tick == self.tick()) {
            return Some(Lost {
                job: loss.job,
                reason: loss.reason,
            });
        }
        Some(match slot.purchase {
            Err(reason) => Waiting {
                recipe: production.recipe,
                reason,
            },
            Ok(job) => self.paid_tank(job),
        })
    }

    pub(super) fn last_production_loss(&self, home: usize) -> Option<ProductionLoss> {
        self.production.as_ref()?.slots.get(home)?.last_loss
    }

    fn paid_tank(&self, job: TankJob) -> TankProduction {
        use TankProduction::*;
        let tanks = &self.world.physics.tanks;
        let Some(phase) = tanks.phase(job.id) else {
            return Lost {
                job,
                reason: self.tank_loss_reason(job),
            };
        };
        let Some(Allegiance::Player(owner)) = tanks.allegiance(job.id) else {
            unreachable!("only player outposts buy tanks")
        };
        let TankPhase::Assembling(build) = phase else {
            return Assigned { job, owner };
        };
        if build.ready() {
            Ready { job, owner }
        } else if build.status == AssemblyStatus::Working {
            Building {
                job,
                owner,
                elapsed: build.elapsed,
            }
        } else {
            Paused {
                job,
                owner: (build.status != AssemblyStatus::Neutral).then_some(owner),
                elapsed: build.elapsed,
                reason: build.status,
            }
        }
    }

    fn tank_loss_reason(&self, job: TankJob) -> TankLossReason {
        let site = TankSite {
            home: job.home,
            base: job.base,
        };
        let loss = self.tank_losses().iter().find(|loss| {
            loss.id == job.id && loss.phase.site() == Some(site) && loss.damage.tick == self.tick()
        });
        match loss.map(|l| l.damage.cause) {
            Some(TankDamageCause::BaseDestroyed) => TankLossReason::BaseDestroyed,
            Some(_) => TankLossReason::TankDestroyed,
            None => TankLossReason::Retired,
        }
    }

    /// Called once by the construction step, after income and pilot care.
    pub(super) fn update_tank_production(&mut self) {
        let Some(mut production) = self.production.take() else {
            return;
        };
        let tick = self.tick();
        for (home, slot) in production.slots.iter_mut().enumerate() {
            if let Ok(job) = slot.purchase {
                // An explicit host retirement may have no damage record.
                // Only removal from the canonical actor table is terminal.
                if self.world.physics.tanks.phase(job.id).is_none() {
                    slot.last_loss = Some(ProductionLoss {
                        job,
                        tick,
                        reason: self.tank_loss_reason(job),
                    });
                    slot.purchase = Err(TankWait::Base);
                }
            } else if self.match_outcome().is_none()
                && slot.last_loss.is_none_or(|l| l.tick != tick)
            {
                slot.purchase = self.buy_tank(home, production.recipe);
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
        if (0..self.player_count()).any(|seat| {
            self.world.same_side(seat, owner.index())
                && self.base_service(project, seat).is_some_and(|s| {
                    matches!(s.status, CareStatus::Healing | CareStatus::WaitingForEnergy)
                })
        }) {
            return Err(TankWait::Healing);
        }

        let paid = self.world.physics.bases.live[&home]
            .stores
            .after_tank_purchase(recipe.cost)
            .map_err(TankWait::Resources)?;
        let id = self
            .admit_tank(base, owner, recipe.duration)
            .map_err(|error| {
                use TankAdmissionError::*;
                let error = if error == RetryLater {
                    self.tank_search(home)
                        .and_then(|s| s.failure)
                        .unwrap_or(error)
                } else {
                    error
                };
                match error {
                    AtCapacity => TankWait::Capacity,
                    AlreadyAssigned => TankWait::Quota,
                    BaseUnavailable => TankWait::Base,
                    Occupied => TankWait::Occupied,
                    Unsupported => TankWait::Unsupported,
                    OutOfReach => TankWait::OutOfReach,
                    WorkLimit => TankWait::SearchLimit,
                    QueriesStale | RetryLater => TankWait::Site,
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
