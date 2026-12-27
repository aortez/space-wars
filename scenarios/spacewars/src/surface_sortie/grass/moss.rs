//! Mixed planetary habitat. The host owns placement and surface identity.
//! The shared moss policy owns every subsequent growth decision.
use super::*;
use plants::moss::{self, Moss};

const STREAM: u64 = 0x4d4f_5353_5f53_0001;
pub(super) const PATCHES: usize = 3;
const AGE: u64 = 8;
const FACES: [[i32; 2]; 4] = [[1, 0], [-1, 0], [0, 1], [0, -1]];
const WIDTH: usize = 65;
const CANDIDATES: usize = FACES.len() * WIDTH;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MossPatch {
    pub planet: usize,
    pub origin: [i32; 2],
    pub up: [i32; 2],
    pub material: u8,
    pub tissues: Vec<u64>,
    pub reserves: plants::Resources,
    pub age: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MossSurface {
    pub buried: bool,
    pub tissue: u64,
    pub source: [i32; 2],
    pub material: u8,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct MossObservation {
    pub policy: u64,
    pub interval: u16,
    pub limit: usize,
    pub patches: Vec<MossPatch>,
    pub skipped_materials: Vec<u8>,
    pub unsuitable_surface: usize,
    pub obstructed: usize,
    pub surfaces: Vec<MossSurface>,
    pub offered: plants::Resources,
    pub accepted: plants::Resources,
    pub simultaneous: u64,
    pub neighbor_checks: usize,
}

/// Fixed in the material frame. A crop changes the coordinates of both
/// points, but never changes the offset or selects a replacement neighbor.
#[derive(Clone, Copy)]
pub(super) struct Anchor {
    pub loose: bool,
    pub buried: bool,
    pub up: [i32; 2],
    pub material: MaterialId,
}

impl Anchor {
    pub fn reach(self) -> f32 {
        if self.up.contains(&0) {
            0.5
        } else {
            std::f32::consts::FRAC_1_SQRT_2
        }
    }

    /// A rotating grain packs back into the receiving grid. Select the
    /// nearest of its eight faces by direction, never by free space.
    pub fn pack(&mut self, normal: Vec2) {
        self.up = FACES
            .into_iter()
            .chain([[1, 1], [-1, 1], [1, -1], [-1, -1]])
            .max_by(|&a, &b| {
                vector(a)
                    .normalized()
                    .dot(normal)
                    .total_cmp(&vector(b).normalized().dot(normal))
            })
            .unwrap();
    }

    pub fn source(self, cell: [i32; 2]) -> [i32; 2] {
        [cell[0] - self.up[0], cell[1] - self.up[1]]
    }
}

pub(super) fn material(r: &RootUptake<'_>, cell: [i32; 2]) -> Option<MaterialId> {
    let c = CellCoord::new(cell[0], cell[1]);
    let source = r
        .geometry
        .source_cell(r.terrain, r.terrain.cell_center(c))?;
    let id = r.terrain.cell(source)?.material;
    (source == c && [ROCK, ORE, SOIL.id].contains(&id)).then_some(id)
}

/// Only the host's planet terrain can establish new sites. A colliding
/// actor, loose object or placed rock with the same material cannot.
pub(super) fn anchor(r: &RootUptake<'_>, cell: [i32; 2]) -> Option<Anchor> {
    physics::planet_index(r.assembly.body().entity)?;
    surface(r, cell)
}

/// Growth can also reach a cropped field through a parent that followed
/// a committed split. Its air cell may lie one step outside that crop.
pub(super) fn surface(r: &RootUptake<'_>, cell: [i32; 2]) -> Option<Anchor> {
    let p = r.terrain.cell_center(CellCoord::new(cell[0], cell[1]));
    // Prefer the outward face. At a convex step the shared moss contract
    // allows one diagonal contact, never a second supply.
    for directions in [FACES, [[1, 1], [-1, 1], [1, -1], [-1, -1]]] {
        let mut best = None;
        let mut score = f32::NEG_INFINITY;
        for up in directions {
            let dot = vector(up).dot(p);
            if dot > score
                && let Some(material) = material(r, [cell[0] - up[0], cell[1] - up[1]])
            {
                best = Some(Anchor {
                    up,
                    material,
                    buried: false,
                    loose: false,
                });
                score = dot;
            }
        }
        if best.is_some() {
            return best;
        }
    }
    None
}

#[derive(Clone)]
pub(super) struct HabitatState {
    pub policy: Option<Moss>,
    pub anchors: BTreeMap<u64, Anchor>,
    pub report: MossObservation,
}

impl HabitatState {
    pub fn observe(&self, o: &plants::Observation) -> MossObservation {
        let mut report = self.report.clone();
        for t in &o.tissues {
            if let Some(a) = self.anchors.get(&t.id)
                && t.support.is_some()
            {
                report.surfaces.push(MossSurface {
                    tissue: t.id,
                    buried: a.buried,
                    source: a.source(t.cell),
                    material: a.material.0,
                });
            }
        }
        for supply in o.ledger.surfaces.values() {
            for i in 0..3 {
                report.offered[i] += supply.offered[i];
                report.accepted[i] += supply.accepted[i];
            }
        }
        report
    }
}

fn pair([x, y]: [i32; 2], reserves: plants::Resources) -> plants::Established {
    let tissue = |cell| plants::EstablishedTissue {
        role: Role::Moss,
        cell,
        size: moss::TISSUE_SIZE,
        health: 100,
        stores: reserves.map(|n| n / 2),
        development: [0; 3],
        invested: [0; 3],
        shortage_ticks: 0,
        shade_ticks: 0,
        bare_ticks: 0,
        allocation: 0,
    };
    plants::Established {
        policy: moss::POLICY,
        age: AGE,
        tissues: vec![tissue([0, 0]), tissue([y, -x])],
        connections: vec![[1, 0]],
    }
}

#[derive(Clone, Copy)]
struct Ground {
    planet: usize,
    grass: Site,
    flag: Option<Vec2>,
    garrison: Option<Vec2>,
}

impl Ground {
    fn in_match(game: &SurfaceSortieState, patch: &InitialPatch) -> Self {
        let planet = patch.planet;
        Self {
            planet,
            grass: Site {
                origin: CellCoord::new(patch.origin[0], patch.origin[1]),
                up: patch.up,
            },
            flag: game.local_flag_position(planet),
            garrison: game.planned_garrison_ground(planet),
        }
    }
}

impl Bed {
    pub(super) fn establish_moss(&mut self, world: &SpacewarsState, grass: Site) {
        let ground = Ground {
            planet: 0,
            grass,
            flag: None,
            garrison: None,
        };
        self.establish_pairs(
            world,
            [SOIL.id, ORE, ROCK].map(|material| (ground, material)),
        );
    }

    pub(super) fn match_moss(&mut self, game: &SurfaceSortieState, beds: &[InitialPatch]) {
        // The bed ends are already soil. Never carve a shelf just for moss.
        // Use both planted planets when available, even in larger rosters.
        let a = Ground::in_match(game, &beds[0]);
        let b = Ground::in_match(game, beds.last().unwrap());
        // The +X face is the service approach. Prefer the other bed
        // for the soil pair if this one faces the landing lane.
        let soil = if b.grass.up == [1, 0] { a } else { b };
        self.establish_pairs(&game.world, [(soil, SOIL.id), (a, ROCK), (b, ROCK)]);
    }

    fn establish_pairs(
        &mut self,
        world: &SpacewarsState,
        targets: [(Ground, MaterialId); PATCHES],
    ) {
        let traits = moss::Traits {
            max_tissues: MAX_TISSUES,
            ..Default::default()
        };
        let mut report = MossObservation {
            policy: moss::POLICY,
            interval: traits.growth_interval_ticks,
            limit: traits.max_tissues,
            ..Default::default()
        };
        let mut rng = seeded_rng(world.seed ^ STREAM);
        let mut policy = None;
        for (ground, wanted) in targets {
            let Ground {
                planet,
                grass,
                flag,
                garrison,
            } = ground;
            let radius = world.planets[planet].radius * BODY_BOUNDS_RADIUS_SCALE;
            let r = field(
                world,
                physics::planet_entity(planet).value(),
                self.availability,
            )
            .unwrap();
            let support = r.assembly.plant_support();
            let motion = r.world.motion(r.assembly.body()).unwrap();
            let count = if wanted == SOIL.id { 2 } else { CANDIDATES };
            let first = random_range_f32(&mut rng, 0., count as f32) as usize;
            let mut placed = false;
            for i in 0..count {
                let index = (first + i) % count;
                let site = if wanted == SOIL.id {
                    Site {
                        origin: grass.cell([-3, 2][index], 0),
                        ..grass
                    }
                } else {
                    // Project a bounded set of rim candidates. The projection
                    // never decides material, contact or placement clearance.
                    let up = FACES[index / WIDTH];
                    let d = (index % WIDTH) as i32 - (WIDTH / 2) as i32;
                    if d.unsigned_abs() as f32 >= radius {
                        report.unsuitable_surface += 1;
                        continue;
                    }
                    let h = (radius * radius - (d * d) as f32).sqrt().floor();
                    let face = Site {
                        origin: r.terrain.local_to_cell(vector(up) * h).unwrap(),
                        up,
                    };
                    Site {
                        origin: face.cell(d, 0),
                        up,
                    }
                };
                let air = site.cell(0, 1);
                let cell = [air.x, air.y];
                let p = r.terrain.cell_center(air);
                if !(0..2).all(|j| {
                    let c = site.cell(j, 0);
                    material(&r, [c.x, c.y]) == Some(wanted)
                }) || biological_up(world, &r, cell) != Some(site.up)
                {
                    report.unsuitable_surface += 1;
                    continue;
                }
                // Keep the landing approach and both boarding points clear.
                if (site.up == [1, 0] && p.y.abs() < 15.)
                    || report.patches.iter().any(|other| {
                        let [x, y] = other.origin;
                        planet == other.planet
                            && p.distance_to(r.terrain.cell_center(CellCoord::new(x, y))) < 12.
                    })
                    || (0..2).any(|j| {
                        let c = site.cell(j, 1);
                        let local =
                            projected_local(&r, [c.x, c.y], site.up, r.terrain.cell_center(c));
                        let point = motion.position + local.rotate_radians(motion.angle);
                        flag.is_some_and(|f| f.distance_to(local) < 3.)
                            || garrison.is_some_and(|g| g.distance_to(point) < 7.)
                            || world
                                .ships
                                .iter()
                                .any(|s| (s.position + SHIP_PIVOT).distance_to(point) < 9.)
                            || world.is_world_point_wet(planet, point, 0.5)
                    })
                {
                    report.obstructed += 1;
                    continue;
                }
                let pair = pair(site.up, traits.starting_reserves);
                let Ok(admitted) =
                    self.plants
                        .admit(&pair, cell, Some(support), &Habitat(&r, None))
                else {
                    report.obstructed += 1;
                    continue;
                };
                policy.get_or_insert_with(|| Moss::new(traits.clone(), cell, support).unwrap());
                report.patches.push(MossPatch {
                    planet,
                    origin: cell,
                    up: site.up,
                    material: wanted.0,
                    tissues: admitted.tissues,
                    reserves: admitted.reserves,
                    age: pair.age,
                });
                placed = true;
                break;
            }
            if !placed {
                report.skipped_materials.push(wanted.0);
            }
        }
        self.moss = Some(Box::new(HabitatState {
            policy,
            anchors: BTreeMap::new(),
            report,
        }));
    }
}
