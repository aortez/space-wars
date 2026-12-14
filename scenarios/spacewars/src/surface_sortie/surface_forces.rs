//! Completed-step surface membership, separate from eligibility to work a flag.
//! Contacts establish membership; proximity and gravity selection never do.
use super::*;
use engine_rapier::world::{BodyId, ColliderId};
use std::collections::BTreeMap;

/// Covers a short hop or lost wheel contact without retaining a flying force.
pub const SURFACE_CONTACT_GRACE: Duration = Duration::from_secs(1);
/// Measured from the last supported body position in the planet's moving frame.
pub const SURFACE_DEPARTURE_DISTANCE: f32 = 8.0;
pub const MAX_GROUND_FORCES: usize = 32;
pub const MAX_FORCE_COLLIDERS: usize = 4;
// Every live tank registers, so the registry must be able to hold them all.
const _: () = assert!(crate::tanks::MAX_TANKS <= MAX_GROUND_FORCES);

/// Counts reveal why a claim is blocked without supplying target positions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct SurfaceOpposition {
    pub pilots: u16,
    pub ships: u16,
    pub ground_units: u16,
}

impl SurfaceOpposition {
    pub fn is_empty(&self) -> bool {
        self.pilots == 0 && self.ships == 0 && self.ground_units == 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceForceId {
    Pilot(u64),
    Ship(usize),
    Ground(PhysicsId),
}

/// A live ground actor's native assembly. The gate registers each tank in
/// `Tanks` on every update, so a tank counts until it leaves `Tanks`. Any other
/// actor registers itself, and must unregister on retirement or destruction if
/// a physical wreck remains. Missing native bodies are also pruned at the
/// completed-step boundary.
#[derive(Debug, Clone)]
pub struct GroundSurfaceForce {
    pub body: BodyId,
    pub colliders: Vec<ColliderId>,
    pub allegiance: Option<Allegiance>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct SurfaceForceObservation {
    pub id: SurfaceForceId,
    pub allegiance: Allegiance,
    pub planet: usize,
    pub contact_gap_seconds: f32,
}

#[derive(Debug, Clone, Copy)]
struct Membership {
    planet: usize,
    local_position: Vec2,
    contact_gap: Duration,
}

#[derive(Debug, Clone, Copy)]
struct Presence {
    allegiance: Allegiance,
    membership: Membership,
}

#[derive(Clone, Default)]
pub(crate) struct SurfaceForces {
    present: BTreeMap<SurfaceForceId, Presence>,
    ground: BTreeMap<PhysicsId, GroundSurfaceForce>,
    #[cfg(test)]
    pub(super) reverse_samples: bool,
}

struct ForceSample {
    id: SurfaceForceId,
    allegiance: Allegiance,
    position: Vec2,
    support: Option<usize>,
    retain_contact_gap: bool,
}

impl SurfaceForces {
    fn ground_support(
        &self,
        world: &SpacewarsState,
        id: PhysicsId,
        colliders: &[ColliderId],
        position: Vec2,
    ) -> (Option<usize>, bool) {
        // A contact supports a unit only where it holds the unit up, as
        // a pilot stands. Native support refreshes its membership, and
        // support from anything else, such as a detached fragment, ends it
        // at once. A touch from the side or from above does neither.
        let kept = self
            .present
            .get(&SurfaceForceId::Ground(id))
            .map(|presence| presence.membership.planet)
            .filter(|&p| p < world.planets.len());
        let mut foreign_support = false;
        let support = colliders
            .iter()
            .flat_map(|&collider| world.physics.world.surface_contacts(collider))
            .filter(|c| c.separation <= 0.04 && c.collider.entity != id)
            .filter_map(|c| {
                let planet = physics::planet_surface_support_index(c.collider)
                    .filter(|&p| p < world.planets.len());
                // Up points away from the planet touched or, for anything
                // else, from the planet the unit belongs to. A unit that
                // belongs to none has no grace to end.
                let frame = motion::SurfaceFrame::read(&world.physics, planet.or(kept)?);
                let up = (position - frame.position).normalized();
                if c.normal.dot(up) <= 0.2 {
                    return None;
                }
                foreign_support |= planet.is_none();
                planet
            })
            .min();
        (support, foreign_support)
    }

    /// Sample a dying crew's final contacts while the colliders still exist.
    /// A landing counts, a detached platform ends membership and a free fall
    /// leaves the old gap clock for the ordinary completed-step update.
    pub(crate) fn record_crew_support(&mut self, world: &SpacewarsState, pilots: &[SurfacePilot]) {
        for tank in pilots.iter().filter_map(SurfacePilot::tank) {
            if world.physics.tanks.health(tank) != Some(0.0) {
                continue;
            }
            let entity = PhysicsId::new(tank.entity());
            let Some((body, colliders, allegiance)) = world
                .physics
                .tanks
                .ground_forces()
                .find(|(body, _, _)| body.entity == entity)
            else {
                continue;
            };
            let Some(motion) = world.physics.world.motion(body) else {
                continue;
            };
            let id = SurfaceForceId::Ground(entity);
            let (support, foreign) =
                self.ground_support(world, entity, &colliders, motion.position);
            if let Some(planet) = support {
                let frame = motion::SurfaceFrame::read(&world.physics, planet);
                let membership = Membership {
                    planet,
                    local_position: (motion.position - frame.position).rotate_radians(-frame.angle),
                    contact_gap: Duration::ZERO,
                };
                self.present.insert(
                    id,
                    Presence {
                        allegiance,
                        membership,
                    },
                );
            } else if foreign {
                self.present.remove(&id);
            }
        }
    }

    /// Transfer actual contact history before sampling the newly external
    /// pilot. The same gap clock and distance limit still run on this tick.
    pub(super) fn release_crew(&mut self, tank: TankId, pilot: &SurfacePilot, sides: &[SideId]) {
        let entity = PhysicsId::new(tank.entity());
        self.ground.remove(&entity);
        if let Some(presence) = self.present.remove(&SurfaceForceId::Ground(entity))
            && !presence.allegiance.opposes_in(pilot.owner, sides)
            && pilot.vitals.is_none_or(match_rules::PilotVitals::alive)
        {
            self.present
                .insert(SurfaceForceId::Pilot(pilot.id.0), presence);
        }
    }

    pub(super) fn observations(&self) -> Vec<SurfaceForceObservation> {
        self.present
            .iter()
            .map(|(&id, p)| SurfaceForceObservation {
                id,
                allegiance: p.allegiance,
                planet: p.membership.planet,
                contact_gap_seconds: p.membership.contact_gap.as_secs_f32(),
            })
            .collect()
    }

    #[cfg(test)]
    pub(super) fn opposition(&self, planet: usize, player: PlayerId) -> SurfaceOpposition {
        self.opposition_in(planet, player, &SideId::ALL)
    }

    pub(super) fn opposition_in(
        &self,
        planet: usize,
        player: PlayerId,
        sides: &[SideId],
    ) -> SurfaceOpposition {
        let mut counts = SurfaceOpposition::default();
        for (&id, p) in &self.present {
            if p.membership.planet != planet || !p.allegiance.opposes_in(player, sides) {
                continue;
            }
            match id {
                SurfaceForceId::Pilot(_) => counts.pilots += 1,
                SurfaceForceId::Ship(_) => counts.ships += 1,
                SurfaceForceId::Ground(_) => counts.ground_units += 1,
            }
        }
        counts
    }

    fn update(&mut self, samples: &[ForceSample], frames: &[motion::SurfaceFrame], dt: Duration) {
        self.present
            .retain(|id, _| samples.iter().any(|s| s.id == *id));
        for sample in samples {
            let local = |planet: usize| {
                (sample.position - frames[planet].position).rotate_radians(-frames[planet].angle)
            };
            let membership = if let Some(planet) = sample.support.filter(|&p| p < frames.len()) {
                Some(Membership {
                    planet,
                    local_position: local(planet),
                    contact_gap: Duration::ZERO,
                })
            } else {
                self.present.get(&sample.id).and_then(|previous| {
                    let mut m = previous.membership;
                    m.contact_gap = m.contact_gap.saturating_add(dt);
                    (sample.retain_contact_gap
                        && sample.allegiance == previous.allegiance
                        && m.planet < frames.len()
                        && m.contact_gap < SURFACE_CONTACT_GRACE
                        && local(m.planet).distance_to(m.local_position)
                            <= SURFACE_DEPARTURE_DISTANCE)
                        .then_some(m)
                })
            };
            if let Some(membership) = membership {
                self.present.insert(
                    sample.id,
                    Presence {
                        allegiance: sample.allegiance,
                        membership,
                    },
                );
            } else {
                self.present.remove(&sample.id);
            }
        }
    }
}

impl SurfaceSortieState {
    /// A tank already in the world needs a place when it arms, even
    /// while its unfinished chassis is absent from the capture gate.
    pub(super) fn ground_force_slots_used(&self) -> usize {
        let unregistered = self
            .world
            .tank_ids()
            .filter(|id| {
                !self
                    .surface_forces
                    .ground
                    .contains_key(&PhysicsId::new(id.entity()))
            })
            .count();
        self.surface_forces.ground.len() + unregistered
    }

    pub(super) fn room_for_ground_force(&self) -> bool {
        self.ground_force_slots_used() < MAX_GROUND_FORCES
    }

    /// Registers a ground actor, as every operational tank is registered.
    /// Registration cannot fabricate support or duplicate a
    /// pilot/ship; the next completed step samples real contacts.
    pub fn register_ground_surface_force(&mut self, force: GroundSurfaceForce) -> bool {
        let id = force.body.entity;
        let tank = self.world.physics.tanks.by_entity(id.value());
        if tank.is_some_and(|id| !self.world.physics.tanks.operational(id))
            || force.colliders.is_empty()
            || force.colliders.len() > MAX_FORCE_COLLIDERS
            || self.world.physics.world.motion(force.body).is_none()
            || force
                .colliders
                .iter()
                .any(|&c| c.entity != id || self.world.physics.world.collider_body(c).is_none())
            || self.pilots.iter().any(|p| {
                pilot_physics_id(p.owner) == id
                    || self.world.physics.ship_body(p.vehicle.0).entity == id
            })
            || (!self.surface_forces.ground.contains_key(&id)
                && (self.surface_forces.ground.len() >= MAX_GROUND_FORCES
                    || (tank.is_none() && !self.room_for_ground_force())))
        {
            return false;
        }
        // Updating ownership never refreshes contact history. Replacing the
        // assembly clears it; an airborne new actor cannot inherit an old seat.
        if self
            .surface_forces
            .ground
            .get(&id)
            .is_some_and(|old| old.body != force.body || old.colliders != force.colliders)
        {
            self.surface_forces
                .present
                .remove(&SurfaceForceId::Ground(id));
        }
        self.surface_forces.ground.insert(id, force);
        true
    }

    pub fn unregister_ground_surface_force(&mut self, id: PhysicsId) {
        self.surface_forces.ground.remove(&id);
        self.surface_forces
            .present
            .remove(&SurfaceForceId::Ground(id));
    }

    pub fn surface_force_observations(&self) -> Vec<SurfaceForceObservation> {
        self.surface_forces.observations()
    }

    pub(super) fn prune_ground_forces(&mut self) {
        self.surface_forces
            .ground
            .retain(|_, force| self.world.physics.world.motion(force.body).is_some());
    }

    pub(super) fn update_surface_forces(&mut self, dt: Duration) {
        // Every operational tank registers under its own allegiance on
        // the first step it is seen, including one just activated.
        let unregistered: Vec<_> = self
            .world
            .physics
            .tanks
            .ground_forces()
            .filter(|(body, colliders, allegiance)| {
                self.surface_forces
                    .ground
                    .get(&body.entity)
                    .is_none_or(|force| {
                        force.body != *body
                            || force.colliders != colliders
                            || force.allegiance != Some(*allegiance)
                    })
            })
            .map(|(body, colliders, allegiance)| GroundSurfaceForce {
                body,
                colliders: colliders.to_vec(),
                allegiance: Some(allegiance),
            })
            .collect();
        for force in unregistered {
            let registered = self.register_ground_surface_force(force);
            debug_assert!(registered, "the gate holds every live tank");
        }
        let mut samples =
            Vec::with_capacity(self.player_count() * 2 + self.surface_forces.ground.len());
        for (seat, pilot) in self.pilots.iter().enumerate() {
            if pilot.vitals.is_none_or(match_rules::PilotVitals::alive)
                && let Some(snapshot) = self.spaceling_snapshot(seat)
            {
                samples.push(ForceSample {
                    id: SurfaceForceId::Pilot(pilot.id.0),
                    allegiance: Allegiance::Player(pilot.owner),
                    position: snapshot.motion.position,
                    support: self.pilot_surface_planet(snapshot),
                    // Foreign support (including detached material) ends the
                    // old association instead of borrowing its source planet.
                    retain_contact_gap: snapshot.support.is_none(),
                });
            }
            let vehicle = pilot.vehicle.0;
            let ship = &self.world.ships[vehicle];
            let id = SurfaceForceId::Ship(vehicle);
            if ship.dead
                || ship.life <= 0.0
                || ship.thrust > 0.0
                || samples.iter().any(|s| s.id == id)
            {
                continue;
            }
            let Some(owner) = PlayerId::from_index(ship.owner_id) else {
                continue;
            };
            let Some(motion) = self
                .world
                .physics
                .world
                .motion(self.world.physics.ship_body(vehicle))
            else {
                continue;
            };
            samples.push(ForceSample {
                id,
                allegiance: Allegiance::Player(owner),
                position: motion.position,
                support: self.ship_support_planet(seat),
                // Ships need live landing contact. Takeoff and flight never
                // acquire the ground-unit grace interval or an orbital zone.
                retain_contact_gap: false,
            });
        }
        for (&id, force) in &self.surface_forces.ground {
            let Some(allegiance) = force.allegiance else {
                continue;
            };
            if let Allegiance::Player(owner) = allegiance
                && self
                    .world
                    .side_eliminated(self.world.seat_side(owner.index()))
            {
                continue;
            }
            let body = self
                .world
                .physics
                .world
                .motion(force.body)
                .expect("retained live body");
            let (support, foreign_support) = self.surface_forces.ground_support(
                &self.world,
                id,
                &force.colliders,
                body.position,
            );
            samples.push(ForceSample {
                id: SurfaceForceId::Ground(id),
                allegiance,
                position: body.position,
                support,
                retain_contact_gap: !foreign_support,
            });
        }
        let frames: Vec<_> = (0..self.world.planets.len())
            .map(|p| motion::SurfaceFrame::read(&self.world.physics, p))
            .collect();
        #[cfg(test)]
        if self.surface_forces.reverse_samples {
            samples.reverse();
        }
        self.surface_forces.update(&samples, &frames, dt);
    }
}

#[cfg(test)]
mod tests;
