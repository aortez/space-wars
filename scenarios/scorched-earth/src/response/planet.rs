//! Controlled planetary bombardment. The carrier moves as in a material
//! Spacewars world. Only the launch is scripted. All stops, cuts and returns
//! go through the same mechanics as the flat terrain trial.
use super::*;
use crate::material::Ground;
use engine_core::constants::GRAVITY as G;
use engine_gravity::{GravityConfig, GravityId, GravityParticipant, sample_acceleration};
use engine_material::Section;
use engine_rapier::{
    terrain::TerrainGrain,
    world::{
        BodyMotion,
        weapon::{Reachable, Recipients, ShotContact},
    },
};
use engine_terrain::{CellCoord, TerrainError};

mod arena;
mod quarry;

pub use arena::{Arena, MoonTank};
pub use quarry::{Block, Gallery, GalleryReport};

#[cfg(test)]
mod tests;

/// Nominal radius in metres. Leave room on the grid to deposit outside it.
pub const RADIUS: f32 = 12.25;
const SIDE: u32 = 65;
const DRIFT: Vec2 = Vec2::new(0.7, -0.3);
const SUBSTEPS: usize = 2;
const ROUND: BodyId = BodyId::new(PhysicsId::new(2), BodyRole::PRIMARY);

pub(super) fn gravity(center: Vec2, at: Vec2) -> Vec2 {
    gravity_at(center, at, RADIUS)
}

pub(super) fn gravity_at(center: Vec2, at: Vec2, radius: f32) -> Vec2 {
    let source = GravityParticipant::spherical_source(
        GravityId::new(1),
        center,
        GRAVITY * radius * radius / G,
        radius,
    );
    sample_acceleration(
        at,
        &[source],
        GravityConfig {
            interaction_scale: G,
            ..Default::default()
        },
    )
}

// A narrow ridge at the north and a shallow basin on each flank.
fn profile(p: Vec2) -> f32 {
    let x = p.x.abs();
    let rise = if p.y > 0. {
        (2.25 - x * 1.2).max(0.) - (1.25 - (x - 3.75).abs() * 0.72).max(0.)
    } else {
        0.
    };
    RADIUS + rise - p.length()
}

fn crust(world: &mut PhysicsWorld) -> TerrainFragment {
    let terrain = Terrain::generate(
        SIDE,
        SIDE,
        CELL_SIZE,
        vec![Material {
            id: DIRT,
            hardness: HARDNESS,
        }],
        |c| {
            let offset = |n: i32| (n - SIDE as i32 / 2) as f32 * CELL_SIZE;
            if profile(Vec2::new(offset(c.x), offset(c.y))) >= 0. {
                DIRT
            } else {
                MaterialId::VOID
            }
        },
    )
    .unwrap()
    .with_surface_distances(profile)
    .unwrap();
    carrier(world, terrain)
}

fn carrier(world: &mut PhysicsWorld, terrain: Terrain) -> TerrainFragment {
    let surface = TerrainSurface::Interpolated;
    let geometry = TerrainGeometry::with_surface(&terrain, surface);
    let assembly = TerrainAssembly::insert(
        world,
        GROUND,
        BodySpec {
            kind: BodyKind::KinematicPosition,
            can_sleep: false,
            ..Default::default()
        },
        &terrain,
        &geometry,
        TerrainSpec {
            surface,
            ..Default::default()
        },
    )
    .unwrap();
    TerrainFragment {
        id: GROUND,
        hash: terrain.hash(),
        terrain,
        assembly,
        geometry,
        edited_chunks: Vec::new(),
    }
}

impl Recipients for Surfaces<'_> {
    fn shot_contact(&self, body: BodyId) -> ShotContact {
        self.contact(body)
    }
    fn near(&self, _: Vec2, _: f32) -> Vec<Reachable> {
        Vec::new()
    }
    fn region(&self, _: u64) -> Option<(Region, Section)> {
        None
    }
    fn absorb(&mut self, _: u64, _: f32) {}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Crust,
    Fragment,
    Clod,
}

/// World-space stop and the work spent there by the last shot.
pub struct Impact {
    pub position: Vec2,
    pub target: Target,
    pub report: ResponseReport,
}

/// An isolated moving planet, with one physical round in flight at a time.
pub struct PlanetTrial {
    world: PhysicsWorld,
    terrain: Vec<TerrainFragment>,
    loose: LooseTerrain,
    dust: dust::Dust,
    next_id: u64,
    initial: u64,
    spin: f32,
    weapons: Weapons,
    shots: u64,
    tick: u64,
    impact: Option<Impact>,
    gallery: Option<quarry::Masonry>,
}

impl PlanetTrial {
    /// Angular speed in radians per second, positive counterclockwise.
    /// Panics outside the trial's range of -1 to 1 rad/s.
    pub fn new(spin: f32) -> Self {
        Self::build(spin, None)
    }

    pub fn quarry(spin: f32, layout: Gallery) -> Self {
        Self::build(spin, Some(layout))
    }

    fn build(spin: f32, layout: Option<Gallery>) -> Self {
        assert!(spin.is_finite() && spin.abs() <= 1.);
        let mut world = ScorchedState::mechanics();
        world.set_gravity(Vec2::ZERO);
        let (field, gallery) = match layout {
            Some(site) => {
                let (rock, parts) = site.parts();
                (carrier(&mut world, rock), Some((site, parts)))
            }
            None => (crust(&mut world), None),
        };
        let initial = count(&field);
        let dust = dust::Dust::on_planet(field.assembly.body());
        let mut state = Self {
            world,
            terrain: vec![field],
            loose: LooseTerrain::new(LooseTerrainConfig {
                max_grains: 384,
                shape: GrainShape::Hexagon,
                ..Default::default()
            })
            .unwrap(),
            dust,
            next_id: 100,
            initial,
            spin,
            weapons: Weapons::new(),
            shots: 0,
            tick: 0,
            impact: None,
            gallery: None,
        };
        if let Some((site, parts)) = gallery {
            state.build_gallery(site, parts);
        }
        state
    }

    fn materials(&mut self) -> (Ground<'_>, &mut PhysicsWorld, &mut dust::Dust) {
        (
            Ground {
                grass: None,
                terrain: &mut self.terrain,
                loose: &mut self.loose,
                next_id: &mut self.next_id,
                ids_end: u64::MAX,
            },
            &mut self.world,
            &mut self.dust,
        )
    }

    pub fn pose(&self) -> BodyMotion {
        self.world.motion(self.terrain[0].assembly.body()).unwrap()
    }

    pub fn fields(&self) -> impl Iterator<Item = (BodyMotion, &TerrainFragment)> {
        self.terrain
            .iter()
            .map(|f| (self.world.motion(f.assembly.body()).unwrap(), f))
    }

    pub fn clods(&self) -> impl Iterator<Item = (BodyMotion, &TerrainGrain)> {
        self.loose
            .iter()
            .map(|g| (self.world.motion(g.body()).unwrap(), g))
    }

    pub fn fines(&self) -> impl Iterator<Item = (BodyMotion, bool)> + '_ {
        self.dust
            .packets
            .iter()
            .map(|p| (self.world.motion(p.grain.body()).unwrap(), p.resting()))
    }

    /// Local centers of the still-solid cells made from returning fines.
    pub fn deposits(&self) -> impl Iterator<Item = Vec2> + '_ {
        self.dust
            .deposits
            .iter()
            .map(|&(x, y)| self.terrain[0].terrain.cell_center(CellCoord::new(x, y)))
    }

    pub fn dust_report(&self) -> DustReport {
        self.dust.report()
    }

    pub fn round(&self) -> Option<BodyMotion> {
        self.world.motion(ROUND)
    }

    /// Fines can stop a shell mechanically without triggering its fuse.
    /// This diagnostic never changes contacts or the shared shot lifetime.
    pub fn round_on_dust(&self) -> bool {
        let Some(round) = self.round() else {
            return false;
        };
        let up = (round.position - self.pose().position).normalized();
        let collider = ColliderId::new(ROUND.entity, ColliderRole::PRIMARY, 0);
        self.world.surface_contacts(collider).any(|c| {
            self.dust.contains(c.collider.entity)
                && c.normal.dot(up) > 0.25
                && c.separation <= 0.005
                && c.velocity.distance_to(round.linear_velocity) < 0.22
        })
    }

    pub fn impact(&self) -> Option<&Impact> {
        self.impact.as_ref()
    }

    pub fn launch_radius(&self) -> f32 {
        RADIUS + if self.gallery.is_some() { 11. } else { 6. }
    }

    /// Aim at a local longitude in radians clockwise from north. Lead the
    /// moving site by giving the shell its tangential velocity at launch.
    /// There is no correction in flight.
    pub fn fire(&mut self, longitude: f32, speed: f32) -> bool {
        if self.round().is_some()
            || !longitude.is_finite()
            || !(cannon::MIN_POWER..=cannon::MAX_POWER).contains(&speed)
        {
            return false;
        }
        self.shots += 1;
        let pose = self.pose();
        let up = Vec2::Y.rotate_radians(pose.angle - longitude);
        let tangent = Vec2::new(-up.y, up.x);
        let position = pose.position + up * self.launch_radius();
        let velocity = DRIFT + tangent * (RADIUS * self.spin) - up * speed;
        duel::insert_round(&mut self.world, ROUND, position, velocity, 1.);
        self.weapons
            .launch(
                &self.world,
                armor::shot_spec(self.shots, None, ROUND, 1., SHELL_LIFETIME_TICKS, true),
            )
            .unwrap();
        self.impact = None;
        true
    }

    /// Advance one 60 Hz tick. Both substeps use the same moving source for every body.
    pub fn step(&mut self) {
        self.tick += 1;
        let dt = DT / SUBSTEPS as f32;
        for i in 1..=SUBSTEPS {
            let t = ((self.tick - 1) as f32 + i as f32 / SUBSTEPS as f32) * DT;
            let center = self.pose().position;
            self.world.set_next_kinematic_pose(
                self.terrain[0].assembly.body(),
                DRIFT * t,
                self.spin * t,
            );
            self.world.clear_forces();
            let round = self.round().map(|_| ROUND);
            for id in self
                .terrain
                .iter()
                .skip(1)
                .map(|f| f.assembly.body())
                .chain(self.loose.iter().map(|g| g.body()))
                .chain(self.dust.packets.iter().map(|p| p.grain.body()))
                .chain(round)
            {
                let at = if self.gallery.is_some() {
                    self.world.center_of_mass(id).unwrap()
                } else {
                    self.world.motion(id).unwrap().position
                };
                self.world.apply_acceleration(id, gravity(center, at), true);
            }
            let prepared = round.map(|_| self.weapons.prepare(&self.world, dt));
            if let Some(q) = &mut self.gallery {
                q.contacts.bind_masonry(&mut self.world, &self.terrain);
            }
            self.world.step(dt);
            let impacts = self
                .gallery
                .as_mut()
                .map(|q| q.contacts.masonry_impacts(&mut self.world, &self.terrain));
            if let Some(prepared) = prepared {
                self.resolve(prepared, dt);
            }
            if let Some(hits) = impacts {
                self.land(hits);
            }
        }
        let center = self.pose().position;
        let tick = self.tick;
        let (mut ground, world, dust) = self.materials();
        ground.settle(world, |_, p| gravity(center, p));
        dust.settle(world, &mut ground.terrain[0], tick);
        if self.gallery.is_some() {
            self.load_gallery();
        }
    }

    fn resolve(&mut self, prepared: Prepared, dt: f32) {
        let mut surfaces = Surfaces {
            terrain: &self.terrain,
            loose: &self.loose,
            dust: &self.dust,
        };
        self.weapons
            .settle(prepared, &mut self.world, dt, &mut surfaces);
        let events = self.weapons.take_events();
        if events.is_empty() {
            return;
        }
        let bodies = self
            .terrain
            .iter()
            .map(|f| f.assembly.body())
            .chain(self.loose.iter().map(|g| g.body()))
            .collect();
        let Some(summary) = armor::summarize_events(&events, 1., &bodies).remove(&self.shots)
        else {
            return;
        };
        let Some((collider, contact)) = summary.stopped else {
            return;
        };
        let target = if collider.entity == GROUND {
            Target::Crust
        } else if self.loose.iter().any(|g| g.id() == collider.entity) {
            Target::Clod
        } else {
            Target::Fragment
        };
        let mut report = ResponseReport::default();
        if let Some((body, work)) = summary
            .intercepted
            .into_iter()
            .find(|(b, _)| b.entity == collider.entity)
        {
            report.work = work;
            let (mut ground, world, dust) = self.materials();
            report.refused = ground
                .displace(world, dust, body, contact, &mut report, None)
                .is_err();
        }
        self.impact = Some(Impact {
            position: contact.position,
            target,
            report,
        });
    }

    pub fn audit(&self) -> Result<MaterialBalance, TerrainError> {
        self.loose.audit(&self.world)?;
        self.dust.audit(&self.world, &self.terrain[0].terrain)?;
        if let Some(r) = self.gallery_report() {
            seam::audit_materials(r.initial, &self.terrain, &self.loose, &self.dust)?;
        }
        let mut solid = 0;
        for (_, f) in self.fields() {
            if !f.geometry.is_current(&f.terrain) || f.hash != f.terrain.hash() {
                return Err(TerrainError("stale terrain geometry"));
            }
            solid += count(f);
        }
        let loose = (self.loose.len() + self.dust.cells()) as u64;
        if solid + loose != self.initial {
            return Err(TerrainError("material conservation failed"));
        }
        Ok(MaterialBalance {
            initial: self.initial,
            stored: 0,
            solid,
            loose,
        })
    }
}

fn count(f: &TerrainFragment) -> u64 {
    f.terrain
        .cells()
        .iter()
        .filter(|c| c.material != MaterialId::VOID)
        .count() as u64
}
