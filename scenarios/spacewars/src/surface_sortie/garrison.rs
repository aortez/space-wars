//! A government garrison: one tank of the initial government, placed once on
//! a planet where no seat starts, as early in the match as its world allows,
//! and held there by its guard. Nothing replaces it once it is lost.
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

/// How far above the planet's radius the search for the ground at a site
/// begins, clear of all the planet's material.
const SEARCH_HEIGHT: f32 = 20.0;

/// How far above the ground the tank is placed from, well within the 20 units
/// that placing casts.
const DROP_HEIGHT: f32 = 6.0;

/// The query work admission's placements may spend in all, shared by the
/// sites it tries so that however many refuse the tank, the step that places
/// it spends no more. The casts that find each site's ground cost little and
/// aren't counted. Off the world's axes, placing a tank on the smallest
/// generated planets takes up to about 10,400 units, more than the 8192 a
/// placement made on demand may spend, and a site that refuses one up to
/// about 7,200.
const ADMISSION_WORK: usize = 32_768;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Garrison {
    planet: Option<usize>,
    /// Each site's way out from the planet in the planet's own frame, the
    /// farthest from both seats' ships first.
    sites: Vec<Vec2>,
    /// The query work admission may spend in all.
    pub(super) work: usize,
    status: GarrisonStatus,
}

/// What became of a match's garrison.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GarrisonStatus {
    /// Waiting for a step whose material queries are still settled at the
    /// point in it where the tank is placed: the match's second, unless
    /// something earlier in a step leaves them stale anywhere in the world,
    /// as a ship's hull does while its wings move or the ground does as it is
    /// dug or blasted. Nothing limits the wait, so a seat whose wings never
    /// rest holds the garrison off until they do. A round that ends before
    /// then leaves it planned.
    Planned,
    /// The tank was placed at the site ranked `site`, 0 being the farthest
    /// from both seats' ships, and its guard took it. `tick` is the first
    /// whose world holds it. Nothing replaces the tank once it is lost, and
    /// the status still reads admitted then.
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
    /// No site took the tank: none had ground level enough for it, clear of
    /// everything else.
    NoSite,
    /// Admission ran out of the query work it may spend before a site took
    /// the tank, so the ground at the site it was trying, or at those it
    /// hadn't tried, might have held it.
    WorkLimit,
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
    /// placed once the world allows, as [`GarrisonStatus::Planned`] tells, and
    /// held there by its guard. Its site is the first that takes it of 16
    /// evenly spaced round the planet and ranked as the match begins, the
    /// farthest from both seats' ships first, so a seed ranks them alike in
    /// every run, and a garrison placed late keeps to that ranking wherever
    /// the seats have gone.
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
            work: ADMISSION_WORK,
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

    /// Reserve the first dry approach while the garrison is waiting for
    /// the initial physics step to make placement queries available.
    pub(super) fn planned_garrison_ground(&self, planet: usize) -> Option<Vec2> {
        let garrison = self
            .garrison
            .as_ref()
            .filter(|g| g.planet == Some(planet))?;
        let p = self.world.planets[planet];
        garrison
            .sites
            .iter()
            .map(|out| {
                p.position
                    + out.rotate_radians(p.wrapper_angle) * (p.radius * BODY_BOUNDS_RADIUS_SCALE)
            })
            .find(|&point| !self.world.is_world_point_wet(planet, point, 0.5))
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
}

impl Garrison {
    /// Places the planned tank at the first site in rank whose ground takes
    /// it. A site that refuses it adds nothing to the world, so the next is
    /// tried. The world step calls this after the step's controls and just
    /// before its physics, which settle the queries the placement leaves
    /// stale. A step that has already left them stale, as one where a seat's
    /// wings move does, can't place a tank, so admission waits for the next.
    pub(crate) fn admit(&mut self, world: &mut SpacewarsState) {
        let (GarrisonStatus::Planned, Some(index)) = (self.status, self.planet) else {
            return;
        };
        if world.physics.material_queries_dirty {
            return;
        }
        if world.tank_ids().count() >= MAX_TANKS {
            self.status = GarrisonStatus::Refused(GarrisonRefusal::TankLimit);
            return;
        }
        // The planet's state already holds where this step's physics will
        // take it, so the sites are found on its ground where the world's
        // queries hold it now.
        let body = world.physics.planet_body(index);
        let Some(pose) = world.physics.world.motion(body) else {
            self.status = GarrisonStatus::Refused(GarrisonRefusal::NoSite);
            return;
        };
        let reach = world.planets[index].radius + SEARCH_HEIGHT;
        let options = RayCastOptions {
            max_distance: reach,
            collision_groups: physics::tank_material_groups(),
            ..Default::default()
        };
        let government = Allegiance::INITIAL_GOVERNMENT;
        let mut left = self.work;
        for (site, out) in self.sites.iter().enumerate() {
            let up = out.rotate_radians(pose.angle);
            let from = pose.position + up * reach;
            let mut exhausted = false;
            let placed = world
                .physics
                .world
                .cast_ray(from, -up, options)
                .filter(|hit| !world.is_world_point_wet(index, hit.point, 0.5))
                .and_then(|hit| {
                    let origin = hit.point + up * DROP_HEIGHT;
                    let tank = world.place_tank_within(origin, -up, government, left);
                    let work = world.tank_admission_work();
                    left -= work.traversal;
                    exhausted = work.exhausted;
                    tank
                });
            if exhausted {
                self.status = GarrisonStatus::Refused(GarrisonRefusal::WorkLimit);
                return;
            }
            let Some(tank) = placed else {
                continue;
            };
            // The brake holds the tank where it was put until its guard
            // first plans. Neither refuses a tank just placed.
            let brake = TankCommand {
                brake: true,
                ..TankCommand::default()
            };
            let braked = world.command_tank(tank, brake);
            let guarded = world.guard_tank(tank);
            debug_assert!(
                braked && guarded,
                "garrison tank {tank:?} refused its orders"
            );
            // The step under way ends on the next tick.
            self.status = GarrisonStatus::Admitted {
                tank,
                site,
                tick: world.tick + 1,
            };
            return;
        }
        self.status = GarrisonStatus::Refused(GarrisonRefusal::NoSite);
    }
}
