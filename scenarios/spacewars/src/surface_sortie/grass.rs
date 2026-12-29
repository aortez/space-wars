//! Support-local grass for the Orbit fixture and opt-in material matches.
//! The terrain owns the soil. Only the shared plant runtime owns growth and stores.
use super::*;
use engine_common::{DirtMode, MatchClimate};
use engine_core::plants::{
    self, Environment, Exposure, Plants, Role, Support, Tissue,
    grass::{Grass, Traits},
};
use engine_rapier::{
    grass::{GrassEnvironment, local_up},
    root_uptake::RootUptake,
    world::CollisionGroups,
};
use engine_terrain::{CellCoord, MaterialId, Terrain, TerrainError};
use terrain::{ORE, ROCK, SOIL};

mod climate;
pub use climate::HabitatSample;
use engine_rapier::grass::clipping;
mod damage;
pub use damage::GrassDamage;
pub(crate) use damage::{Damage, Vehicles};
mod draw;
mod moisture;
mod moss;
pub use moss::{MossObservation, MossPatch, MossSurface};
mod physiology;
mod recovery;
pub use recovery::RootAttempt;
mod planting;
#[cfg(feature = "plant-qualification")]
pub mod qualification;
use planting::PATCH_LIMIT;
pub use planting::{BarrenSite, InitialPatch, MatchPlanting};
mod transfer;
use clipping::Clipping;
pub use clipping::Pose;
use transfer::field;
mod sowing;
mod sunlight;
pub use sunlight::{ShootLight, SunStatus, Sunlight};
#[cfg(test)]
mod tests;

const BED_SEED: u64 = 0x4752_4153_535f_0001;
const HALF_WIDTH: i32 = 3;
const MAX_TISSUES: usize = 3 * (2 * HALF_WIDTH as usize + 1);
const TICKS_PER_SECOND: u64 = 60;

// Both blade flex and seed drift follow the same signed flow along the slope.
fn crosswind(air: &atmosphere::AtmosphereField, support: Option<Support>, pose: Pose) -> f32 {
    if let Some(support) = support
        && let Some(planet) = physics::planet_index(PhysicsId::new(support.body))
        && let Some(layer) = air.layers().iter().find(|l| l.planet.index() == planet)
        && layer.wind_m_s != 0.
    {
        let foot = pose.position - pose.up * 0.5;
        let radial = (foot - layer.center).normalized();
        return -radial.dot(pose.up) * layer.flow_at(radial) / atmosphere::MAX_WIND_M_S;
    }
    0.
}

// Local +X is the ship's landing site and contains the three service footings.
// The other three faces of this 60 m fixture have a flat strip at the rim.
const FACES: [[i32; 2]; 3] = [[-1, 0], [0, 1], [0, -1]];
const OFFSETS: [i32; 7] = [0, 1, -1, 2, -2, 3, -3];

#[derive(Clone, Copy, Debug)]
struct Site {
    origin: CellCoord,
    up: [i32; 2],
}

fn vector([x, y]: [i32; 2]) -> Vec2 {
    Vec2::new(x as f32, y as f32)
}

impl Site {
    fn cell(self, across: i32, height: i32) -> CellCoord {
        let [x, y] = self.up;
        CellCoord::new(
            self.origin.x + across * y + height * x,
            self.origin.y - across * x + height * y,
        )
    }

    fn policy(self, support: Support) -> Grass {
        Grass::new(
            Traits {
                radius: HALF_WIDTH as u16,
                max_tissues: MAX_TISSUES,
                ..Traits::default()
            },
            [self.origin.x, self.origin.y],
            self.up,
            support,
        )
        .expect("cardinal bed")
    }

    fn fits(self, world: &SpacewarsState, planet: usize, field: &Terrain) -> bool {
        for across in -HALF_WIDTH..=HALF_WIDTH {
            for (height, material) in [(-1, ROCK), (0, ROCK), (1, MaterialId::VOID)] {
                if field.cell(self.cell(across, height)).map(|c| c.material) != Some(material) {
                    return false;
                }
            }
        }
        let body = world.physics.planet_body(planet);
        let pose = world.physics.world.motion(body).unwrap();
        let center = pose.position + field.cell_center(self.origin).rotate_radians(pose.angle);
        let half = if self.up[0] == 0 {
            Vec2::new(HALF_WIDTH as f32 + 0.5, 1.5)
        } else {
            Vec2::new(1.5, HALF_WIDTH as f32 + 0.5)
        };
        world.physics.world.current_cuboid_is_clear(
            center,
            pose.angle,
            half,
            CollisionGroups::ALL,
            &[body.entity],
        )
    }
}

fn choose_site(world: &SpacewarsState, field: &Terrain) -> Result<(Site, usize), TerrainError> {
    let mut rng = seeded_rng(world.seed ^ BED_SEED);
    let first = random_range_f32(&mut rng, 0., FACES.len() as f32) as usize;
    let rim = (world.planets[0].radius * BODY_BOUNDS_RADIUS_SCALE).floor();
    let mut rejected = 0;
    for i in 0..FACES.len() {
        let up = FACES[(first + i) % FACES.len()];
        let face = Site {
            origin: field.local_to_cell(vector(up) * rim).unwrap(),
            up,
        };
        for offset in OFFSETS {
            let site = Site {
                origin: face.cell(offset, 0),
                up,
            };
            if site.fits(world, 0, field) {
                return Ok((site, rejected));
            }
            rejected += 1;
        }
    }
    Err(TerrainError(
        "no clear grass bed with two layers of ordinary rock",
    ))
}

impl SurfaceSortieScenario {
    /// Create the complete fixture or return nothing. No planting API mutates an
    /// in-progress match. Ground admission precedes claims and loose material.
    pub fn init_grass_fixture(
        seed: u64,
        dirt: Option<DirtMode>,
    ) -> Result<SurfaceSortieState, TerrainError> {
        Self::plant_fixture(seed, dirt, false)
    }

    /// Mixed habitat on the grass fixture's unchanged planet.
    pub fn init_moss_fixture(
        seed: u64,
        dirt: Option<DirtMode>,
    ) -> Result<SurfaceSortieState, TerrainError> {
        Self::plant_fixture(seed, dirt, true)
    }

    fn plant_fixture(
        seed: u64,
        dirt: Option<DirtMode>,
        mixed: bool,
    ) -> Result<SurfaceSortieState, TerrainError> {
        let mut state = Self::init(SurfaceMotionPreset::Orbit, seed);
        state.outposts.clear();
        state.world.terrain.legacy_services = false;
        let base = terrain::generate_field(state.world.planets[0].radius, seed)?;
        let (site, rejected) = choose_site(&state.world, &base)?;
        let from = site.cell(-HALF_WIDTH, -1);
        let to = site.cell(HALF_WIDTH, 0);
        let field = Terrain::generate(
            base.width(),
            base.height(),
            base.cell_size(),
            vec![
                base.material(ROCK).unwrap(),
                base.material(ORE).unwrap(),
                SOIL,
            ],
            |c| {
                if (from.x.min(to.x)..=from.x.max(to.x)).contains(&c.x)
                    && (from.y.min(to.y)..=from.y.max(to.y)).contains(&c.y)
                {
                    SOIL.id
                } else {
                    base.cell(c).unwrap().material
                }
            },
        )?;
        state.world.install_planet_field(0, field)?;
        let mut state = Self::finish_material_surface(state, 1);
        state.grass = Some(Box::new(Bed::plant(&state.world, site, rejected, mixed)?));
        if let Some(mode) = dirt {
            state.enable_dirt_mode(mode);
        }
        Ok(state)
    }
}

/// A single plant clock and tissue namespace for the whole world, even
/// when a patch splits across moving bodies. Each organism keeps its policy.
#[derive(Clone)]
pub(super) struct Bed {
    #[cfg(feature = "plant-qualification")]
    pub(super) profile: qualification::Profile,
    support_limit: usize,
    policies: BTreeMap<plants::OrganismId, Grass>,
    plants: Plants,
    moss: Option<Box<moss::HabitatState>>,
    sunlight: Option<Sunlight>,
    habitat: Vec<HabitatSample>,
    availability: [u16; 2],
    poses: BTreeMap<u64, Pose>,
    clips: Vec<Clipping>,
    recovery: Option<recovery::Ground>,
    cleanup: plants::grass::transfer::Cleanup,
    crushed: usize,
    crush_loss: plants::Resources,
    severed: usize,
    retired: usize,
    rejected_sites: usize,
    rejected_growth: usize,
    detached: usize,
    stale_support: u64,
}

fn uptake(world: &SpacewarsState, availability: [u16; 2]) -> Option<RootUptake<'_>> {
    field(world, physics::planet_entity(0).value(), availability)
}

fn position(roots: &RootUptake<'_>, cell: [i32; 2]) -> Vec2 {
    let local = roots.terrain.cell_center(CellCoord::new(cell[0], cell[1]));
    roots
        .world
        .body_point_to_world(roots.assembly.body(), local)
        .unwrap()
}

// The interpolated rim can pass through either half of a cell. Check
// shoreline clearance at the same position used for light, damage and drawing.
fn projected_local(r: &RootUptake<'_>, cell: [i32; 2], up: [i32; 2], local: Vec2) -> Vec2 {
    let offset = vector(up) * 0.5;
    r.geometry
        .project_source_surface(
            r.terrain,
            CellCoord::new(cell[0] - up[0], cell[1] - up[1]),
            local - offset,
            vector(up),
        )
        .map_or(local, |(foot, _)| foot + offset)
}

fn biological_up(
    world: &SpacewarsState,
    roots: &RootUptake<'_>,
    origin: [i32; 2],
) -> Option<[i32; 2]> {
    let gravity = engine_gravity::sample_acceleration(
        position(roots, origin),
        &terrain::loose::material_sources(world),
        planetary_water::spacewars_gravity_config(world.config.delta_time()),
    );
    local_up(roots, gravity).ok()
}

/// The shared habitat tests terrain. The host checks additional bodies only
/// for new placements, so walking through a tuft cannot uproot it.
struct Habitat<'a>(&'a RootUptake<'a>, Option<&'a Sunlight>);

impl Environment for Habitat<'_> {
    fn exposure(&self, t: &Tissue) -> Exposure {
        Exposure {
            light: self.1.map_or(0, |s| s.intensity(t.id)),
            ..self.0.exposure(t)
        }
    }

    fn support_valid(&self, support: Option<Support>, cell: [i32; 2]) -> bool {
        self.0.support_valid(support, cell)
    }

    fn space_available(&self, cell: [i32; 2], role: Role, size: u16) -> bool {
        let ground = GrassEnvironment {
            roots: self.0,
            physiology: self.0,
        };
        let above_crop = role == Role::Shoot
            && self
                .0
                .terrain
                .cell(CellCoord::new(cell[0], cell[1]))
                .is_none();
        if !above_crop && !ground.space_available(cell, role, size) {
            return false;
        }
        if role == Role::Moss && moss::anchor(self.0, cell).is_none() {
            return false;
        }
        self.actor_clear(cell)
    }
}

impl Habitat<'_> {
    fn actor_clear(&self, cell: [i32; 2]) -> bool {
        let body = self.0.assembly.body();
        self.0.world.current_cuboid_is_clear(
            position(self.0, cell),
            self.0.world.motion(body).unwrap().angle,
            Vec2::splat(self.0.terrain.cell_size() * 0.5),
            CollisionGroups::ALL,
            &[body.entity],
        )
    }
}

impl Bed {
    fn plant(
        world: &SpacewarsState,
        site: Site,
        rejected_sites: usize,
        mixed: bool,
    ) -> Result<Self, TerrainError> {
        let availability = [1000; 2];
        let roots = uptake(world, availability).unwrap();
        let origin = [site.origin.x, site.origin.y];
        if biological_up(world, &roots, origin) != Some(site.up) {
            return Err(TerrainError("grass site faces away from local up"));
        }
        let grass = site.policy(roots.assembly.plant_support());
        let mut bed = if mixed {
            Self::empty(world.seed, PATCH_LIMIT, 1 + moss::PATCHES)
        } else {
            Self::empty(world.seed, 1, 1)
        };
        grass
            .plant(&mut bed.plants, &Habitat(&roots, None))
            .map_err(|_| TerrainError("grass seed rejected by the habitat"))?;
        bed.policies
            .insert(bed.plants.observe().tissues[0].organism, grass);
        bed.rejected_sites = rejected_sites;
        if mixed {
            bed.establish_moss(world, site);
        }
        bed.refresh_poses(world);
        Ok(bed)
    }

    fn primary(&self) -> &Grass {
        self.policies.values().next().expect("an admitted patch")
    }

    fn empty(seed: u64, capacity: usize, organisms: usize) -> Self {
        let plants = Plants::new(
            plants::Config {
                max_tissues: capacity * MAX_TISSUES,
                max_organisms: organisms,
                max_intents: 1,
                ..plants::grass::physiology()
            },
            seed ^ BED_SEED,
        )
        .unwrap();
        Self {
            #[cfg(feature = "plant-qualification")]
            profile: Default::default(),
            support_limit: capacity * MAX_TISSUES,
            policies: BTreeMap::new(),
            plants,
            moss: None,
            sunlight: None,
            habitat: Vec::new(),
            availability: [1000; 2],
            poses: BTreeMap::new(),
            clips: Vec::with_capacity(capacity * MAX_TISSUES),
            recovery: None,
            cleanup: Default::default(),
            crush_loss: [0; 3],
            crushed: 0,
            severed: 0,
            retired: 0,
            rejected_sites: 0,
            rejected_growth: 0,
            detached: 0,
            stale_support: 0,
        }
    }
}

/// The seed keeps its lineage and reserves. Its old flight, soil contact
/// and timer only apply while it is loose on the original surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct CarriedSeed {
    pub parent: plants::OrganismId,
    pub reserves: plants::Resources,
}

impl Bed {
    /// The hand and the renderer follow exactly the same point in the
    /// rotating surface's frame, including the arc before touchdown.
    pub(super) fn loose_seed_position(&self, world: &SpacewarsState, tick: u64) -> Option<Vec2> {
        let (seed, plant_tick) = self.plants.loose_grass_seed()?;
        let r = field(world, seed.grass.support.body, self.availability)?;
        if r.assembly.plant_support() != seed.grass.support {
            return None;
        }
        let motion = r.world.motion(r.assembly.body())?;
        let up = vector(seed.grass.up).rotate_radians(motion.angle);
        let foot = |cell: [i32; 2]| {
            let local = r.terrain.cell_center(CellCoord::new(cell[0], cell[1]));
            let center = projected_local(&r, cell, seed.grass.up, local);
            motion.position + center.rotate_radians(motion.angle) - up * 0.5
        };
        let landing = std::array::from_fn(|i| seed.grass.origin[i] + seed.grass.up[i]);
        Some(seed.position(
            plant_tick,
            (tick % TICKS_PER_SECOND) as f32 / TICKS_PER_SECOND as f32,
            foot(seed.from) + up * (0.34 + 0.18 * f32::from(seed.shoot_size)),
            foot(landing) + up * 0.1,
            up,
        ))
    }

    pub(super) fn collect_seed(&mut self) -> Option<CarriedSeed> {
        let seed = self.plants.take_grass_seed()?;
        Some(CarriedSeed {
            parent: seed.parent,
            reserves: seed.grass.traits.starting_reserves,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SownSeed {
    pub seed: CarriedSeed,
    pub support: u64,
    pub cell: [i32; 2],
    pub moist_ticks: u8,
    pub planted_at: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GrassObservation {
    pub tick: u64,
    pub origin: [i32; 2],
    pub position: Vec2,
    pub up: Vec2,
    pub tissues: Vec<GrassTissue>,
    /// Only the loose seed is available to collect.
    pub seed_reserves: plants::Resources,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sown_seeds: Vec<SownSeed>,
    pub seeds_sprouted: u64,
    pub seeds_expired: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub moss: Option<MossObservation>,
    pub sunlight: Option<Sunlight>,
    /// Last physiology tick, keyed by tissue ID. No samples in Orbit fixtures.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub habitat: Vec<HabitatSample>,
    pub energy: u64,
    pub contacts: usize,
    pub connections: Vec<(u64, u64)>,
    pub clippings: usize,
    pub landed: usize,
    pub recovered: u64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rooting: Vec<RootAttempt>,
    pub retired: usize,
    pub severed: usize,
    pub crushed: usize,
    pub crush_loss: plants::Resources,
    pub damage: GrassDamage,
    pub loss: plants::Resources,
    pub offered: plants::Resources,
    pub accepted: plants::Resources,
    pub growth: plants::Resources,
    pub rejected_sites: usize,
    pub rejected_growth: usize,
    pub detached: usize,
    pub stale_support: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GrassTissue {
    pub id: u64,
    pub organism: plants::OrganismId,
    pub parent: Option<plants::OrganismId>,
    pub cell: [i32; 2],
    pub role: Role,
    pub size: u16,
    pub health: u16,
    pub pose: Pose,
    pub support: Option<u64>,
    pub shortage_seconds: u32,
    pub shade_seconds: u32,
    pub stores: plants::Resources,
}

impl SurfaceSortieState {
    /// Last completed physiology ledger, alongside the current attachment.
    pub fn grass_observation(&self) -> Option<GrassObservation> {
        let bed = self.grass.as_ref()?;
        let roots = field(&self.world, bed.primary().support.body, bed.availability)?;
        let motion = roots.world.motion(roots.assembly.body())?;
        let o = bed.plants.observe();
        let totals = |offered: bool| {
            std::array::from_fn(|i| {
                o.ledger
                    .roots
                    .values()
                    .map(|r| if offered { r.offered[i] } else { r.accepted[i] })
                    .sum()
            })
        };
        Some(GrassObservation {
            tick: o.tick,
            seed_reserves: o
                .grass_seeds
                .pending
                .as_ref()
                .map_or([0; 3], |seed| seed.grass.traits.starting_reserves),
            sown_seeds: o
                .grass_seeds
                .sown
                .iter()
                .map(|s| SownSeed {
                    seed: CarriedSeed {
                        parent: s.parent,
                        reserves: s.grass.traits.starting_reserves,
                    },
                    support: s.grass.support.body,
                    cell: s.grass.origin,
                    moist_ticks: s.moist_ticks,
                    planted_at: s.released,
                })
                .collect(),
            seeds_sprouted: o.grass_seeds.sprouted,
            seeds_expired: o.grass_seeds.expired,
            origin: bed.primary().origin,
            position: position(&roots, bed.primary().origin),
            up: vector(bed.primary().up).rotate_radians(motion.angle),
            tissues: o
                .tissues
                .iter()
                .map(|t| GrassTissue {
                    id: t.id,
                    organism: t.organism,
                    parent: o.parents.get(&t.organism).copied(),
                    cell: t.cell,
                    role: t.role,
                    size: t.size,
                    health: t.health,
                    pose: bed.poses[&t.id],
                    support: t.support.map(|s| s.body),
                    shortage_seconds: t.shortage_ticks,
                    shade_seconds: t.shade_ticks,
                    stores: t.stores,
                })
                .collect(),
            moss: bed.moss.as_ref().map(|m| m.observe(&o)),
            sunlight: bed.sunlight.clone(),
            habitat: bed.habitat.clone(),
            energy: o.ledger.intake[2],
            connections: o.connections.clone(),
            clippings: bed.clips.len(),
            landed: bed.clips.iter().filter(|c| c.landed()).count(),
            recovered: bed.recovery.as_ref().map_or(0, |r| r.committed),
            rooting: bed.recovery.as_ref().map_or_else(Vec::new, |r| r.observe()),
            retired: bed.retired,
            severed: bed.severed,
            crushed: bed.crushed,
            crush_loss: bed.crush_loss,
            damage: self
                .world
                .grass_damage
                .as_ref()
                .map_or(GrassDamage::default(), |d| d.stats),
            loss: o.ledger.loss,
            contacts: o
                .tissues
                .iter()
                .filter(|t| {
                    t.role == Role::Root
                        && transfer::exposure(&self.world, t, bed.availability, None).dirt_contact
                })
                .count(),
            offered: totals(true),
            accepted: totals(false),
            growth: o.ledger.growth,
            rejected_sites: bed.rejected_sites,
            rejected_growth: bed.rejected_growth,
            detached: bed.detached,
            stale_support: bed.stale_support,
        })
    }

    fn fixture_bed(&self) -> Option<&Bed> {
        self.grass.as_deref().filter(|_| self.planting.is_none())
    }

    /// Excavate the original root and its neighbors at the next terrain
    /// boundary. Only the controlled fixture accepts this diagnostic action.
    pub fn cut_grass_bed(&mut self) -> Result<(), TerrainError> {
        let bed = self
            .fixture_bed()
            .ok_or(TerrainError("not the grass fixture"))?;
        let [x, y] = bed.primary().origin;
        self.world.queue_planet_edit(
            0,
            engine_terrain::TerrainEdit {
                brush: engine_terrain::Brush::Circle {
                    center: CellCoord::new(x, y),
                    radius: 1,
                },
                mode: engine_terrain::EditMode::Remove,
            },
        )
    }

    /// Isolate three columns of the fixture on a free chunk. The center
    /// column is excavated and the opposite bank stays on the planet.
    pub fn split_grass_bed(&mut self) -> Result<(), TerrainError> {
        let bed = self
            .fixture_bed()
            .ok_or(TerrainError("not the grass fixture"))?;
        let [x, y] = bed.primary().origin;
        let site = Site {
            origin: CellCoord::new(x, y),
            up: bed.primary().up,
        };
        for ((a, b), (c, d)) in [((0, 0), (0, -2)), ((0, -2), (4, -2)), ((4, -2), (4, 1))] {
            self.world.queue_planet_edit(
                0,
                engine_terrain::TerrainEdit {
                    brush: engine_terrain::Brush::Capsule {
                        start: site.cell(a, b),
                        end: site.cell(c, d),
                        radius: 0,
                    },
                    mode: engine_terrain::EditMode::Remove,
                },
            )?;
        }
        Ok(())
    }
}

impl SurfaceSortieState {
    /// Place a normal physical, manually commanded tank on the fixture's
    /// ground. The offset is metres clockwise of the bed's center.
    pub fn place_grass_tank(&mut self, across: f32) -> Option<TankId> {
        self.fixture_bed()?;
        let o = self.grass_observation()?;
        let right = Vec2::new(o.up.y, -o.up.x);
        self.world.place_tank(
            o.position + o.up * 5. + right * across,
            -o.up,
            Allegiance::INITIAL_GOVERNMENT,
        )
    }

    /// Supply one frame of ordinary tank controls in the grass fixture.
    pub fn command_grass_tank(&mut self, tank: TankId, input: tanks::TankCommand) -> bool {
        self.fixture_bed().is_some() && self.world.command_tank(tank, input)
    }
}
