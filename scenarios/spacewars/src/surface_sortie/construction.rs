//! Construction follows the completed physics and claim step. The planet
//! owns the site, the physical scaffold owns its progress, and only the
//! flag can grant or withdraw access.

use super::*;
use crate::bases::{self, BaseId, Support};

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
        })
    }

    pub(super) fn update_construction(&mut self, dt: Duration) {
        if let Some(mut construction) = self.construction.take() {
            construction.advance(self, dt);
            self.construction = Some(construction);
        } else if self.match_outcome().is_none() {
            self.update_base_sites(|_, _| {});
        }
    }
}

impl Construction {
    fn advance(&mut self, state: &mut SurfaceSortieState, dt: Duration) {
        let tick = state.tick();
        if self.last_tick == Some(tick) {
            return;
        }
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
            let change = if previous != owner {
                // Never count the neutral interval ending in a claim.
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
