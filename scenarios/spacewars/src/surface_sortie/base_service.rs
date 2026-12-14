//! Side access is decided before the solve. Healing uses the resulting
//! pose, after damage, ownership, support and this step's local production.
use super::*;
use crate::bases::BaseId;

pub const HEALING_PER_SECOND: f64 = 5.;
pub const ENERGY_PER_HEALTH: f64 = 1.;

#[derive(Clone, Default)]
pub(super) struct PilotCare {
    pub(super) tagged: bool,
    // Vitals are f32. Carry the difference from paid health across steps
    // so sixty small payments buy the same health as one large payment.
    roundoff: f64,
    last: Option<(BaseId, f64)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CareStatus {
    Inactive,
    OwnerOnly,
    Aboard,
    Outside,
    FullHealth,
    Healing,
    WaitingForEnergy,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct BaseService {
    pub can_enter: bool,
    pub inside: bool,
    pub status: CareStatus,
    pub restored_health: f64,
}

impl SurfaceSortieState {
    /// A pilot in a grounded room still counts against an opponent's claim.
    /// A structure in free fall cannot confer its home planet's support.
    pub(super) fn supporting_base_planet(&self, snapshot: SpacelingSnapshot) -> Option<usize> {
        self.construction.as_ref()?;
        let p = &self.world.physics;
        p.bases.live.iter().find_map(|(&home, b)| {
            let motion = snapshot.motion;
            let on_frame = snapshot
                .support
                .is_some_and(|s| s.collider.entity == b.id.entity());
            if !on_frame
                && !self
                    .base(home)?
                    .contains_pilot(motion.position, motion.angle)
            {
                return None;
            }
            b.touches_planet(&p.world, home).then_some(home)
        })
    }

    pub(super) fn update_base_doors(&mut self) {
        if self.construction.is_none() || self.world.physics.bases.live.is_empty() {
            return;
        }
        for pilot in &mut self.pilots {
            if !pilot.care.tagged
                && let Some(body) = pilot.body()
            {
                // Every admission (ship, pod or tank) creates a fresh capsule.
                assert!(
                    self.world
                        .physics
                        .world
                        .set_collision_groups(body.collider(), physics::pilot_groups(pilot.owner))
                );
                pilot.care.tagged = true;
            }
        }
        for home in 0..self.claims.len() {
            let Some(base) = self.base(home) else {
                continue;
            };
            let project = self.base_project(home).unwrap();
            let operational_side = (project.phase == BasePhase::Operational)
                .then(|| {
                    project
                        .owner
                        .map(|owner| self.world.seat_side(owner.index()))
                })
                .flatten();
            let sides = &self.world.sides;
            let p = &mut self.world.physics;
            let frame = p.bases.live.get_mut(&home).unwrap();
            let mut blocked = 0;
            for pilot in &self.pilots {
                let Some(body) = pilot.body() else { continue };
                if operational_side == Some(seat_side_in(sides, pilot.owner.index()))
                    && pilot.vitals.is_some_and(match_rules::PilotVitals::alive)
                {
                    continue;
                }
                let bit = physics::pilot_bit(pilot.owner);
                if !frame.needs_exit(base.motion, p.world.motion(body.body()).unwrap(), bit) {
                    blocked |= bit;
                }
            }
            frame.set_doors(&mut p.world, blocked);
        }
    }

    pub(super) fn base_service(&self, project: BaseProject, player: usize) -> Option<BaseService> {
        let id = project.id?;
        let pilot = self.pilots.get(player)?;
        let vitals = pilot.vitals?;
        let inside = pilot.body().is_some_and(|body| {
            let motion = self.world.physics.world.motion(body.body()).unwrap();
            self.base(project.home)
                .unwrap()
                .contains_pilot(motion.position, motion.angle)
        });
        let active = self.match_outcome().is_none()
            && project.phase == BasePhase::Operational
            && vitals.alive();
        let can_enter =
            active && pilot.on_foot() && self.base_operational_for(project, pilot.owner);
        let restored_health = pilot
            .care
            .last
            .filter(|(source, _)| *source == id)
            .map_or(0., |(_, restored)| restored);
        let status = if !active {
            CareStatus::Inactive
        } else if !project
            .owner
            .is_some_and(|owner| self.world.same_side(owner.index(), pilot.owner.index()))
        {
            CareStatus::OwnerOnly
        } else if !pilot.on_foot() {
            CareStatus::Aboard
        } else if !inside {
            CareStatus::Outside
        } else if vitals.health >= match_rules::PILOT_HEALTH {
            CareStatus::FullHealth
        } else if restored_health > 0. {
            CareStatus::Healing
        } else {
            CareStatus::WaitingForEnergy
        };
        Some(BaseService {
            can_enter,
            inside,
            status,
            restored_health,
        })
    }

    pub(super) fn heal_base_occupants(&mut self, dt: Duration) {
        for pilot in &mut self.pilots {
            pilot.care.last = None;
        }
        if self.match_outcome().is_some() || self.world.physics.bases.live.is_empty() {
            return;
        }
        for player in 0..self.pilots.len() {
            let pilot = &self.pilots[player];
            let Some(vitals) = pilot.vitals else { continue };
            if !pilot.on_foot() || !vitals.alive() || vitals.health >= match_rules::PILOT_HEALTH {
                continue;
            }
            let owner = pilot.owner;
            let health = f64::from(vitals.health) + pilot.care.roundoff;
            let missing = f64::from(match_rules::PILOT_HEALTH) - health;
            let request = missing.min(dt.as_secs_f64() * HEALING_PER_SECOND) * ENERGY_PER_HEALTH;
            let motion = self
                .world
                .physics
                .world
                .motion(pilot.body().unwrap().body())
                .unwrap();
            // A pilot can receive at most one payment. The debit checks
            // ownership and usability again at this exact step boundary.
            let Some(id) = self.world.physics.bases.live.keys().find_map(|&home| {
                let base = self.base(home)?;
                base.contains_pilot(motion.position, motion.angle)
                    .then_some(base.id)
            }) else {
                continue;
            };
            let Some(paid) = self
                .operational_ledger(id, owner)
                .and_then(|l| l.heal(request))
            else {
                continue;
            };
            if paid > 0. {
                let restored = paid / ENERGY_PER_HEALTH;
                let new = health + restored;
                let pilot = &mut self.pilots[player];
                let vitals = pilot.vitals.as_mut().unwrap();
                vitals.health = new as f32;
                pilot.care.roundoff = new - f64::from(vitals.health);
                pilot.care.last = Some((id, restored));
            }
        }
    }
}
