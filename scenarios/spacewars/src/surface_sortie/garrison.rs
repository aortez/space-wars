//! A government garrison: one tank of the initial government, placed once in
//! a match's first step on a planet where no seat starts, and held there by
//! its guard. Nothing replaces it once it is lost.
use super::*;
use crate::{
    Allegiance,
    tanks::{MAX_TANKS, TankCommand, TankId},
};
use engine_rapier::world::RayCastOptions;
use std::f32::consts::TAU;

/// The sites round the garrison's planet that may take its tank, evenly
/// spaced.
pub const GARRISON_SITES: usize = 16;

/// The steps admission waits for the world's material queries to settle, as
/// each completed step settles them, before it gives the garrison up.
const ADMISSION_STEPS: u32 = 60;

/// How far above the planet's radius the search for the ground at a site
/// begins, clear of all the planet's material.
const SEARCH_HEIGHT: f32 = 20.0;

/// How far above the ground the tank is placed from, well within the 20 units
/// that placing casts.
const DROP_HEIGHT: f32 = 6.0;

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Garrison {
    planet: Option<usize>,
    /// Each site's way out from the planet in the planet's own frame, the
    /// farthest from both seats' ships first.
    sites: Vec<Vec2>,
    /// The steps admission has waited for the material queries to settle.
    waited: u32,
    status: GarrisonStatus,
}

/// What became of a match's garrison.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GarrisonStatus {
    /// Waiting for a completed step, before which no tank may be placed.
    Planned,
    /// The tank was placed on `tick` at the site ranked `site`, 0 being the
    /// farthest from both seats' ships. Its guard holds it, and nothing
    /// replaces it once it is lost.
    Admitted {
        tank: TankId,
        site: usize,
        tick: u64,
    },
    /// No tank was placed, for this reason.
    Refused(GarrisonRefusal),
}

/// Why a match that asked for a garrison has none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GarrisonRefusal {
    /// A seat starts on every planet.
    NoFreePlanet,
    /// The world already held as many tanks as it may.
    TankLimit,
    /// The world's material queries didn't settle within the steps admission
    /// waits.
    Unsettled,
    /// No site had ground a tank could stand on, clear of everything else.
    NoSite,
}

/// A match's garrison, as diagnostics and tests read it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GarrisonObservation {
    /// The planet it holds: the first where no seat starts.
    pub planet: Option<usize>,
    pub status: GarrisonStatus,
}

impl SurfaceSortieState {
    /// Select once at initialization, like the match's rules. The first
    /// planet where no seat starts takes one tank of the initial government,
    /// placed after the match's first step at the site with ground for it
    /// that lies farthest from both seats' ships, and held there by its guard.
    /// The sites are evenly spaced round the planet and ranked as the match
    /// begins, so a seed always places its garrison at the same site.
    pub fn enable_garrisons(&mut self) {
        assert_eq!(self.world.tick, 0, "select garrisons before stepping");
        let planet = (0..self.world.planets.len())
            .find(|&index| self.pilots.iter().all(|pilot| pilot.planet != index));
        let (sites, status) = match planet {
            Some(index) => (self.garrison_sites(index), GarrisonStatus::Planned),
            None => (
                Vec::new(),
                GarrisonStatus::Refused(GarrisonRefusal::NoFreePlanet),
            ),
        };
        self.garrison = Some(Garrison {
            planet,
            sites,
            waited: 0,
            status,
        });
    }

    /// The match's garrison, if it asked for one.
    pub fn garrison(&self) -> Option<GarrisonObservation> {
        let garrison = self.garrison.as_ref()?;
        Some(GarrisonObservation {
            planet: garrison.planet,
            status: garrison.status,
        })
    }

    /// The sites round planet `index`, each as its way out in the planet's
    /// frame, ranked by how far the ground there lies from the nearer seat's
    /// ship, the farthest first. Sites as far keep their order round the
    /// planet.
    fn garrison_sites(&self, index: usize) -> Vec<Vec2> {
        let planet = self.world.planets[index];
        let ships: Vec<Vec2> = self
            .pilots
            .iter()
            .map(|pilot| self.world.ships[pilot.vehicle.0].position)
            .collect();
        let mut sites: Vec<(f32, Vec2)> = (0..GARRISON_SITES)
            .map(|site| {
                let out = Vec2::Y.rotate_radians(site as f32 * TAU / GARRISON_SITES as f32);
                let ground =
                    planet.position + out.rotate_radians(planet.wrapper_angle) * planet.radius;
                let clearance = ships
                    .iter()
                    .map(|ship| ship.distance_to(ground))
                    .fold(f32::INFINITY, f32::min);
                (clearance, out)
            })
            .collect();
        sites.sort_by(|a, b| b.0.total_cmp(&a.0));
        sites.into_iter().map(|(_, out)| out).collect()
    }

    /// Places the planned garrison's tank once a completed step has settled
    /// the world's material queries: at the first site, in rank, whose ground
    /// takes it. A site that doesn't changes nothing, so the next is tried.
    pub(super) fn admit_garrison(&mut self) {
        let Some(garrison) = self.garrison.as_mut() else {
            return;
        };
        let (GarrisonStatus::Planned, Some(index)) = (garrison.status, garrison.planet) else {
            return;
        };
        if self.world.physics.material_queries_dirty {
            garrison.waited += 1;
            if garrison.waited >= ADMISSION_STEPS {
                garrison.status = GarrisonStatus::Refused(GarrisonRefusal::Unsettled);
            }
            return;
        }
        if self.world.tank_ids().count() >= MAX_TANKS {
            garrison.status = GarrisonStatus::Refused(GarrisonRefusal::TankLimit);
            return;
        }
        let planet = self.world.planets[index];
        let reach = planet.radius + SEARCH_HEIGHT;
        let options = RayCastOptions {
            max_distance: reach,
            collision_groups: physics::tank_material_groups(),
            ..Default::default()
        };
        for (site, out) in garrison.sites.iter().enumerate() {
            let up = out.rotate_radians(planet.wrapper_angle);
            let from = planet.position + up * reach;
            let Some(hit) = self.world.physics.world.cast_ray(from, -up, options) else {
                continue;
            };
            let origin = hit.point + up * DROP_HEIGHT;
            let government = Allegiance::INITIAL_GOVERNMENT;
            let Some(tank) = self.world.place_tank(origin, -up, government) else {
                continue;
            };
            // The brake holds the tank where it was put until its guard
            // first plans.
            let brake = TankCommand {
                brake: true,
                ..TankCommand::default()
            };
            assert!(self.world.command_tank(tank, brake));
            assert!(self.world.guard_tank(tank));
            garrison.status = GarrisonStatus::Admitted {
                tank,
                site,
                tick: self.world.tick,
            };
            return;
        }
        garrison.status = GarrisonStatus::Refused(GarrisonRefusal::NoSite);
    }
}
