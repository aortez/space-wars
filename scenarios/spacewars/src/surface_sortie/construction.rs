//! Construction follows the completed physics and claim step. The planet
//! owns the site, the physical scaffold owns its progress, and only the
//! flag can grant or withdraw access.

use super::*;
use crate::bases::{
    self, BaseId, Support,
    stores::{BaseStores, Ledger, Resource},
};

pub const BASE_BUILD_TIME: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BasePhase {
    WaitingForClaim,
    WaitingForSite(SiteStatus),
    Destroyed,
    Neutral,
    Unsupported,
    Settling,
    Building,
    ClearanceBlocked,
    Operational,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct BaseProject {
    pub home: usize,
    pub id: Option<BaseId>,
    pub owner: Option<PlayerId>,
    pub phase: BasePhase,
    pub support: Option<Support>,
    pub integrity: Option<f32>,
    pub complete: bool,
    pub elapsed_seconds: f64,
    pub required_seconds: f64,
    pub last_loss_tick: Option<u64>,
    pub stores: Option<BaseStores>,
}

impl BaseProject {
    pub fn operational_for(self, player: PlayerId) -> bool {
        self.phase == BasePhase::Operational && self.owner == Some(player)
    }

    pub fn progress(self) -> f32 {
        (self.elapsed_seconds / self.required_seconds) as f32
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BaseChange {
    Started,
    Ownership { previous: Option<PlayerId> },
    Completed,
    Destroyed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct BaseEvent {
    pub tick: u64,
    pub home: usize,
    pub id: BaseId,
    pub owner: Option<PlayerId>,
    pub change: BaseChange,
}

#[derive(Clone, Default)]
struct History {
    // Only for detecting transitions. Permission always reads the claim.
    previous_owner: Option<PlayerId>,
    last_loss_tick: Option<u64>,
    tank_search: Option<TankSearch>,
}

#[derive(Clone)]
pub(super) struct Construction {
    required: Duration,
    history: Vec<History>,
    events: Vec<BaseEvent>,
    last_tick: Option<u64>,
}

impl SurfaceSortieState {
    /// Opt in at setup. Historic trials and frozen comparison layouts keep
    /// their old rules unless the caller selects construction explicitly.
    pub fn enable_base_construction(&mut self, required: Duration) {
        assert_eq!(self.tick(), 0);
        assert!(!required.is_zero());
        assert!(self.round.is_some() && !self.claims.is_empty() && self.has_material_ground());
        assert!(self.base_sites.is_empty() && self.world.physics.bases.live.is_empty());
        self.construction = Some(Construction {
            required,
            history: vec![History::default(); self.claims.len()],
            events: Vec::new(),
            last_tick: None,
        });
    }

    /// Changes during the last advancing step. Loss details live in base_losses().
    pub fn base_events(&self) -> &[BaseEvent] {
        self.construction
            .as_ref()
            .filter(|c| c.last_tick == Some(self.tick()))
            .map_or(&[], |c| c.events.as_slice())
    }

    /// The last actual search, including a failed pass. No site is cached.
    pub fn tank_search(&self, home: usize) -> Option<TankSearch> {
        self.construction.as_ref()?.history.get(home)?.tank_search
    }

    pub(super) fn record_tank_search(&mut self, home: usize, pass: TankSearch) {
        self.construction.as_mut().unwrap().history[home].tank_search = Some(pass);
    }

    pub fn base_project(&self, home: usize) -> Option<BaseProject> {
        let c = self.construction.as_ref()?;
        let history = c.history.get(home)?;
        let owner = self.committed_owner(home);
        let live = self.base(home);
        let elapsed = live.map_or(Duration::ZERO, |b| b.elapsed);
        let phase = match live {
            None if history.last_loss_tick == Some(self.tick()) => BasePhase::Destroyed,
            None if owner.is_none() => BasePhase::WaitingForClaim,
            None => BasePhase::WaitingForSite(self.base_search(home).unwrap_or_default().status),
            Some(_) if owner.is_none() => BasePhase::Neutral,
            Some(b) => match b.support {
                Support::Settling => BasePhase::Settling,
                Support::Tilted | Support::Moving | Support::Unsupported => BasePhase::Unsupported,
                Support::Usable if !b.scaffold => BasePhase::Operational,
                Support::Usable if elapsed == c.required => BasePhase::ClearanceBlocked,
                Support::Usable => BasePhase::Building,
            },
        };
        Some(BaseProject {
            home,
            id: live.map(|b| b.id),
            owner,
            phase,
            support: live.map(|b| b.support),
            integrity: live.map(|b| b.integrity),
            complete: live.is_some_and(|b| !b.scaffold),
            elapsed_seconds: elapsed.as_secs_f64(),
            required_seconds: c.required.as_secs_f64(),
            last_loss_tick: history.last_loss_tick,
            stores: self.world.physics.bases.live.get(&home).map(|b| {
                b.stores
                    .read(phase == BasePhase::Operational && self.match_outcome().is_none())
            }),
        })
    }

    /// Withdraw up to the requested amount from a particular live base.
    /// A valid but empty store pays zero. A stale ID, inactive base, wrong
    /// owner or invalid amount refuses the request without changing either store.
    pub fn spend_base_resource(
        &mut self,
        id: BaseId,
        owner: PlayerId,
        resource: Resource,
        requested: f64,
    ) -> Option<f64> {
        self.operational_ledger(id, owner)?
            .debit(resource, requested)
    }

    pub(super) fn base_operational_for(&self, project: BaseProject, player: PlayerId) -> bool {
        project.phase == BasePhase::Operational
            && project
                .owner
                .is_some_and(|owner| self.world.same_side(owner.index(), player.index()))
    }

    pub(super) fn base_needs_minerals_for(&self, home: usize, player: PlayerId) -> bool {
        self.base_project(home).is_some_and(|project| {
            self.base_operational_for(project, player)
                && project.stores.is_some_and(|stores| {
                    stores.minerals.amount + 1e-6 < crate::bases::stores::MINERAL_CAPACITY as f64
                })
        })
    }

    /// Whether `home` has an operational friendly `Base` currently stalled on
    /// minerals to manufacture a defending tank (`TankWait::Resources` with
    /// `Shortage::Minerals | Shortage::Both`, or — if automatic tank
    /// production is disabled in a standalone fixture — mineral stores below a
    /// tank's 50-mineral build cost).
    pub(super) fn base_waiting_for_minerals_for(&self, home: usize, player: PlayerId) -> bool {
        let Some(project) = self.base_project(home) else {
            return false;
        };
        if !self.base_operational_for(project, player) {
            return false;
        }
        if let Some(prod) = self.tank_production(home) {
            matches!(
                prod,
                TankProduction::Waiting {
                    reason: TankWait::Resources(
                        crate::bases::stores::Shortage::Minerals
                            | crate::bases::stores::Shortage::Both
                    ),
                    ..
                }
            )
        } else {
            project.stores.is_some_and(|stores| {
                stores.minerals.amount + 1e-6 < f64::from(TankRecipe::default().cost.minerals)
            })
        }
    }

    /// Credit mineral units smelted at a live Field Foundry into the planet's
    /// operational friendly base ledger. Returns the units actually stored.
    pub fn credit_base_minerals(&mut self, home: usize, player: PlayerId, units: u32) -> f64 {
        let Some(project) = self.base_project(home) else {
            return 0.0;
        };
        if !self.base_operational_for(project, player) {
            return 0.0;
        }
        self.world
            .physics
            .bases
            .live
            .get_mut(&home)
            .map_or(0.0, |base| base.stores.credit_minerals(units))
    }

    pub(super) fn operational_ledger(
        &mut self,
        id: BaseId,
        owner: PlayerId,
    ) -> Option<&mut Ledger> {
        if self.match_outcome().is_some() {
            return None;
        }
        let (&home, _) = self
            .world
            .physics
            .bases
            .live
            .iter()
            .find(|(_, b)| b.id == id)?;
        let project = self.base_project(home)?;
        if !self.base_operational_for(project, owner) {
            return None;
        }
        Some(&mut self.world.physics.bases.live.get_mut(&home)?.stores)
    }

    /// Production follows the final claim and construction decisions. The
    /// interval ending in completion or a handoff earned no income.
    fn produce_base_resources(&mut self, dt: Duration) {
        if self.match_outcome().is_some() || self.world.physics.bases.live.is_empty() {
            return;
        }
        for home in 0..self.claims.len() {
            if self.base_events().iter().any(|e| e.home == home) {
                continue;
            }
            if self
                .base_project(home)
                .is_some_and(|p| p.phase == BasePhase::Operational)
            {
                self.world
                    .physics
                    .bases
                    .live
                    .get_mut(&home)
                    .unwrap()
                    .stores
                    .produce(dt);
            }
        }
    }

    pub(super) fn update_construction(&mut self, dt: Duration) {
        if self
            .construction
            .as_ref()
            .is_some_and(|c| c.last_tick == Some(self.tick()))
        {
            return;
        }
        if let Some(mut construction) = self.construction.take() {
            construction.advance(self, dt);
            self.construction = Some(construction);
            self.produce_base_resources(dt);
            self.heal_base_occupants(dt);
            self.update_tank_production();
        } else if self.match_outcome().is_none() {
            self.update_base_sites(|_, _| {});
        }
    }
}

impl Construction {
    fn advance(&mut self, state: &mut SurfaceSortieState, dt: Duration) {
        let tick = state.tick();
        self.last_tick = Some(tick);
        self.events.clear();

        // Physical loss is final even when pilot death ends this step.
        for loss in state.base_losses() {
            let home = loss.home;
            if loss.last_hit.tick == tick && state.base(home).is_none() {
                self.history[home].last_loss_tick = Some(tick);
                self.events.push(BaseEvent {
                    tick,
                    home,
                    id: loss.last_hit.id,
                    owner: state.committed_owner(home),
                    change: BaseChange::Destroyed,
                });
            }
        }
        if state.match_outcome().is_some() {
            return;
        }

        for (home, history) in self.history.iter_mut().enumerate() {
            let owner = state.committed_owner(home);
            let previous = std::mem::replace(&mut history.previous_owner, owner);
            let Some(base) = state.base(home) else {
                // Never admit a replacement on the destruction step.
                if owner.is_some() && history.last_loss_tick != Some(tick) {
                    state.start_base_search(home);
                } else {
                    state.base_sites.remove(&home);
                }
                continue;
            };
            if previous == owner
                && owner.is_some()
                && !base.scaffold
                && base.support == Support::Usable
                && let Some(search) = &mut history.tank_search
            {
                search.retry_in = search.retry_in.saturating_sub(dt);
            }
            let change = if previous != owner {
                // Never count the neutral interval ending in a claim.
                state.world.change_build_owner(base, owner);
                BaseChange::Ownership { previous }
            } else if owner.is_some() && base.scaffold && base.support == Support::Usable {
                let p = &mut state.world.physics;
                let building = p.bases.live.get_mut(&home).unwrap();
                building.elapsed = building.elapsed.saturating_add(dt).min(self.required);
                if building.elapsed < self.required || !completion_clear(&p.world, base) {
                    continue;
                }
                building.scaffold = false;
                BaseChange::Completed
            } else {
                continue;
            };
            self.events.push(BaseEvent {
                tick,
                home,
                id: base.id,
                owner,
                change,
            });
        }
        state.update_base_sites(|home, id| {
            self.events.push(BaseEvent {
                tick,
                home,
                id,
                owner: self.history[home].previous_owner,
                change: BaseChange::Started,
            });
        });
    }
}

/// The finished room stays open. Recheck the six existing solids, leaving
/// one centimetre of contact skin so a resting pad or boot can touch a face.
fn completion_clear(
    world: &engine_rapier::world::PhysicsWorld,
    base: bases::BaseObservation,
) -> bool {
    let m = base.motion;
    bases::PARTS.iter().all(|part| {
        world.current_cuboid_is_clear(
            m.position + part.center.rotate_radians(m.angle),
            m.angle,
            part.half - Vec2::new(0.01, 0.01),
            physics::base_groups(),
            &[base.id.entity()],
        )
    })
}
