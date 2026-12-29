//! Sparse soil, grass and moss. This pass runs once, after starting actors, water and
//! structures are in place. It has its own random stream and never moves them.
use super::*;

pub(super) const PATCH_LIMIT: usize = 2;
const SPARSE_V1: u64 = 0x5350_4152_5345_0001;
const FACES: [[i32; 2]; 4] = [[1, 0], [-1, 0], [0, 1], [0, -1]];
const OFFSETS: usize = 25;
const DEPTH: i32 = 2;

/// A prepared strip without a founding organism. These coordinates describe
/// the initial terrain. Excavation and deposition can change it during play.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct BarrenSite {
    pub planet: usize,
    pub origin: [i32; 2],
    pub up: [i32; 2],
    pub terrain_hash: u64,
}

/// The initial endowment, independent of subsequent intake, spending or loss.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct InitialPatch {
    pub planet: usize,
    pub origin: [i32; 2],
    pub up: [i32; 2],
    pub reserves: plants::Resources,
    pub sizes: [u64; 6],
    pub terrain_hash: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MatchPlanting {
    pub climate: MatchClimate,
    /// Resolved by planet index, including planets without a bed.
    pub planet_climates: Vec<MatchClimate>,
    pub patches: Vec<InitialPatch>,
    pub barren: Vec<BarrenSite>,
    pub moss: Vec<MossPatch>,
    pub moss_rejected_sites: usize,
    pub skipped_planets: Vec<usize>,
    pub rejected_sites: usize,
    pub policy: u64,
    pub hash: u64,
}

impl MatchPlanting {
    fn fingerprint(&self, seed: u64) -> u64 {
        let mut hash = 0xcbf29ce484222325_u64;
        let mut add = |value: u64| {
            for b in value.to_le_bytes() {
                hash = (hash ^ u64::from(b)).wrapping_mul(0x100000001b3);
            }
        };
        for value in [
            SPARSE_V1,
            seed,
            self.policy,
            plants::grass::physiology().identity,
            PATCH_LIMIT as u64,
            MAX_TISSUES as u64,
            HALF_WIDTH as u64,
            DEPTH as u64,
            u64::from(SOIL.id.0),
            u64::from(SOIL.hardness),
            self.patches.len() as u64,
        ] {
            add(value);
        }
        for patch in &self.patches {
            add(patch.planet as u64);
            add(patch.terrain_hash);
            for v in patch.origin.into_iter().chain(patch.up) {
                add(v as u64);
            }
            for v in patch.reserves.into_iter().chain(patch.sizes) {
                add(v);
            }
        }
        // Empty ground affects terrain and water, but adds no plant stores.
        if !self.barren.is_empty() {
            add(self.barren.len() as u64);
            for site in &self.barren {
                add(site.planet as u64);
                add(site.terrain_hash);
                for v in site.origin.into_iter().chain(site.up) {
                    add(v as u64);
                }
            }
        }
        if !self.moss.is_empty() {
            add(plants::moss::POLICY);
            add(self.moss.len() as u64);
            for patch in &self.moss {
                add(patch.planet as u64);
                add(patch.material as u64);
                add(patch.age);
                for v in patch.origin.into_iter().chain(patch.up) {
                    add(v as u64);
                }
                for v in patch.reserves {
                    add(v);
                }
            }
        }
        hash
    }
}

// Three root/shoot pairs joined by two runners. Health is 100 and each
// unit of size brings six units of each reserve, once, at world creation.
fn established(up: [i32; 2]) -> plants::Established {
    let [x, y] = up;
    let tissue = |role, size: u16, across: i32, height: i32| plants::EstablishedTissue {
        role,
        size,
        cell: [across * y + height * x, -across * x + height * y],
        health: 100,
        stores: [6 * u64::from(size); 3],
        development: [0; 3],
        invested: [0; 3],
        shade_ticks: 0,
        shortage_ticks: 0,
        bare_ticks: 0,
        allocation: 0,
    };
    plants::Established {
        policy: plants::grass::POLICY,
        age: 0,
        tissues: vec![
            tissue(Role::Root, 2, 0, 0),
            tissue(Role::Shoot, 2, 0, 1),
            tissue(Role::Runner, 1, 1, 0),
            tissue(Role::Root, 2, 1, -1),
            tissue(Role::Shoot, 2, 1, 1),
            tissue(Role::Runner, 1, -1, 0),
            tissue(Role::Root, 2, -1, -1),
            tissue(Role::Shoot, 2, -1, 1),
        ],
        connections: vec![[1, 0], [2, 0], [3, 2], [4, 2], [5, 0], [6, 5], [7, 5]],
    }
}

impl Site {
    fn clear_start(
        self,
        world: &SpacewarsState,
        planet: usize,
        roots: &RootUptake<'_>,
        garrison: Option<Vec2>,
    ) -> bool {
        if !self.fits(world, planet, roots.terrain) {
            return false;
        }
        let origin = [self.origin.x, self.origin.y];
        let center = position(roots, origin);
        // Allow for the bed half-width and the approaching vehicle.
        if garrison.is_some_and(|p| p.distance_to(center) < 7.)
            || world
                .ships
                .iter()
                .any(|s| (s.position + SHIP_PIVOT).distance_to(center) < 9.)
            || biological_up(world, roots, origin) != Some(self.up)
        {
            return false;
        }
        (-HALF_WIDTH..=HALF_WIDTH).all(|a| {
            let c = self.cell(a, 0);
            !world.is_world_point_wet(planet, position(roots, [c.x, c.y]), 0.5)
        })
    }

    fn install_soil(self, world: &mut SpacewarsState, planet: usize, bare: bool) -> u64 {
        let cells: Vec<_> = (-HALF_WIDTH..=HALF_WIDTH)
            .flat_map(|a| (0..DEPTH).map(move |d| self.cell(a, -d)))
            .collect();
        let ground = world.terrain.planets.get_mut(&planet).unwrap();
        ground
            .field
            .register_material(SOIL)
            .expect("reserved soil material");
        // Keep the original founding pass intact. Adding bare soil to
        // another planet must not reorder existing launch-pad contacts.
        if bare
            && world.terrain.colliders == engine_rapier::terrain::TerrainColliders::ChunkCompound
        {
            let changed = ground
                .assembly
                .replace_compound_material(
                    &world.physics.world,
                    &mut ground.field,
                    &mut ground.geometry,
                    &cells,
                    SOIL.id,
                )
                .expect("current planet terrain");
            assert_eq!(changed, cells.len());
            ground.hash = ground.field.hash();
            return ground.hash;
        }
        let changed = ground
            .field
            .replace_material(&cells, SOIL.id)
            .expect("new bed");
        assert_eq!(changed, cells.len());
        terrain::refresh_planet_terrain(world, planet);
        world.terrain.planets[&planet].hash
    }
}

impl Bed {
    fn prepare_planet(
        &mut self,
        world: &mut SpacewarsState,
        planet: usize,
        garrison: Option<Vec2>,
        planting: &mut MatchPlanting,
    ) -> Option<()> {
        let body = physics::planet_entity(planet).value();
        let mut roots = field(world, body, self.availability)?;
        // Preflight any founders against the rock we will convert. A refused
        // planting still tries the next shelf before changing the terrain.
        roots.dirt = ROCK;
        let support = roots.assembly.plant_support();
        let radius = world.planets[planet].radius * BODY_BOUNDS_RADIUS_SCALE;
        let mut rng = seeded_rng(world.seed ^ SPARSE_V1 ^ (planet as u64 + 1));
        let first = random_range_f32(&mut rng, 0., FACES.len() as f32) as usize;
        let start = random_range_f32(&mut rng, 0., OFFSETS as f32) as usize;
        // Each face's outermost strip may be a single cell. Search the
        // adjacent shelf as well, without cutting a platform to make it fit.
        for i in 0..FACES.len() {
            let up = FACES[(first + i) % FACES.len()];
            let face = Site {
                origin: roots.terrain.local_to_cell(vector(up) * radius.floor())?,
                up,
            };
            for j in 0..OFFSETS {
                let offset = ((start + j) % OFFSETS) as i32 - OFFSETS as i32 / 2;
                for height in [0, -1] {
                    let site = Site {
                        origin: face.cell(offset, height),
                        up,
                    };
                    // Keep the three standard +X service footings clear.
                    if (up == [1, 0] && offset.abs() <= HALF_WIDTH + 3)
                        || !site.clear_start(world, planet, &roots, garrison)
                    {
                        self.rejected_sites += 1;
                        continue;
                    }
                    // Keep the original founding order. Once those slots are
                    // taken, the same dry, clear shelves can still hold soil.
                    if planting.patches.len() == PATCH_LIMIT {
                        planting.barren.push(BarrenSite {
                            planet,
                            origin: [site.origin.x, site.origin.y],
                            up,
                            terrain_hash: site.install_soil(world, planet, true),
                        });
                        return Some(());
                    }
                    let policy = site.policy(support);
                    let Ok(admitted) = self.plants.admit(
                        &established(up),
                        policy.origin,
                        Some(support),
                        &Habitat(&roots, None),
                    ) else {
                        self.rejected_sites += 1;
                        continue;
                    };
                    let origin = policy.origin;
                    self.policies.insert(admitted.organism, policy);
                    planting.patches.push(InitialPatch {
                        planet,
                        origin,
                        up,
                        reserves: admitted.reserves,
                        sizes: admitted.sizes,
                        terrain_hash: site.install_soil(world, planet, false),
                    });
                    return Some(());
                }
            }
        }
        None
    }
}

impl SurfaceSortieState {
    /// Opt in only on a fresh material match, after its other setup choices.
    pub fn enable_match_plants(&mut self) {
        self.enable_match_plants_with_climate(MatchClimate::Varied);
    }

    pub fn enable_match_plants_with_climate(&mut self, climate: MatchClimate) {
        self.plant_match(true, climate);
    }

    pub(super) fn plant_match(&mut self, mixed: bool, climate: MatchClimate) {
        assert_eq!(self.world.tick, 0, "plant before stepping a match");
        assert!(self.round.is_some() && self.has_material_ground());
        if self.planting.is_some() {
            return;
        }
        // Offspring need identities, but share the existing 42 tissue
        // slots, one growth opportunity and one sunlight batch.
        let organisms =
            PATCH_LIMIT + plants::grass::MAX_OFFSPRING + if mixed { moss::PATCHES } else { 0 };
        let mut bed = Bed::empty(self.world.seed, PATCH_LIMIT, organisms);
        bed.support_limit = MAX_TISSUES;
        bed.recovery = Some(Default::default());
        let mut planting = MatchPlanting {
            climate,
            planet_climates: crate::climate::assignments(
                self.world.seed,
                self.world.planets.len(),
                climate,
            ),
            patches: Vec::new(),
            barren: Vec::new(),
            moss: Vec::new(),
            moss_rejected_sites: 0,
            skipped_planets: Vec::new(),
            rejected_sites: 0,
            policy: plants::grass::POLICY,
            hash: 0,
        };
        let count = self.world.planets.len();
        let mut rng = seeded_rng(self.world.seed ^ SPARSE_V1);
        let first = random_range_f32(&mut rng, 0., count as f32) as usize;
        for i in 0..count {
            let planet = (first + i) % count;
            let garrison = self.planned_garrison_ground(planet);
            if bed
                .prepare_planet(&mut self.world, planet, garrison, &mut planting)
                .is_none()
            {
                planting.skipped_planets.push(planet);
            }
        }
        planting.rejected_sites = bed.rejected_sites;
        if !planting.patches.is_empty() {
            if mixed {
                bed.match_moss(self, &planting.patches);
                let report = &bed.moss.as_ref().unwrap().report;
                planting.moss = report.patches.clone();
                planting.moss_rejected_sites = report.obstructed + report.unsuitable_surface;
            }
            bed.refresh_poses(&self.world);
            self.grass = Some(Box::new(bed));
        }
        planting.hash = planting.fingerprint(self.world.seed);
        self.planting = Some(Box::new(planting));
    }

    /// Present even if all candidate planets were rejected.
    pub fn match_planting(&self) -> Option<&MatchPlanting> {
        self.planting.as_deref()
    }
}
