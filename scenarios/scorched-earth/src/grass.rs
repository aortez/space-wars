//! Opt-in standalone hill experiment. Plant coordinates belong to the original
//! hill assembly. No grass collider, substitute soil or second physics world.
use super::*;
use engine_core::{
    lighting::LightingPublisher,
    plants::{
        self, Environment, Exposure, Plants, Role, Support, Tissue,
        grass::{Grass, Traits, transfer::Cleanup},
    },
    rng::{random_unit_f32, seeded_rng},
};
use engine_rapier::{
    grass::{GrassEnvironment, detach_invalid, local_up},
    plant_light::{PlantLight, full_sun},
    root_uptake::RootUptake,
    world::CollisionGroups,
};
use engine_terrain::CellCoord;
use std::collections::BTreeMap;

mod inspection;
#[cfg(test)]
mod tests;

const PATCHES: usize = 3;
pub(super) const RADIUS: u16 = 4;
const CAPACITY: usize = engine_core::lighting::MAX_RECEIVERS;
const GRASS_STREAM: u64 = 0x5343_4752_4153_5301;
const OPTICAL_NAMESPACE: u64 = u64::MAX - 309;

#[derive(Clone)]
pub struct Trial {
    plants: Plants,
    patches: Vec<(plants::OrganismId, Grass)>,
    placement: Placement,
    ground: Option<(Support, u64)>,
    cleanup: Cleanup,
    light: LightingPublisher,
    last: Option<inspection::Sample>,
    refused: u64,
    retired: usize,
}

impl ScorchedState {
    /// A normal seeded hill field, with both weapons held while the grass
    /// grows. Select and drive either tank to change the shade.
    pub fn grass_trial(shape: GrainShape, seed: u64) -> Self {
        let mut state = Self::new(
            ScorchedConfig {
                shape,
                cpu_driving: false,
                ..Default::default()
            },
            seed,
        );
        state.duel.firing = false;
        state.grass = Some(Box::new(Trial::new(&state.duel, &state.physics)));
        state
    }

    pub fn grass(&self) -> Option<&Trial> {
        self.grass.as_deref()
    }
}

// Only the standalone duel can supply this view. Material IDs are local to
// that host (e.g. the same number denotes rock on a Spacewars planet).
pub(super) fn ground<'a>(duel: &'a Duel, world: &'a PhysicsWorld) -> Option<RootUptake<'a>> {
    let hill = duel
        .terrain
        .iter()
        .find(|f| f.id == duel.placement.ground())?;
    if !world.contains_body(hill.assembly.body()) {
        return None;
    }
    Some(RootUptake {
        world,
        assembly: &hill.assembly,
        terrain: &hill.terrain,
        geometry: &hill.geometry,
        dirt: hill.terrain.material(DIRT)?.id,
        rates: [1000; 2],
        availability: [1000; 2],
        tick_ms: 1000,
    })
}

fn world_point(soil: &RootUptake<'_>, local: Vec2) -> Vec2 {
    soil.world
        .body_point_to_world(soil.assembly.body(), local)
        .expect("live hill body")
}

// The hill surface runs between cell centers. Use the same actual foot
// for clearance, the optical receiver and drawing, including on a slope.
pub(super) fn foot(soil: &RootUptake<'_>, [x, y]: [i32; 2]) -> Vec2 {
    let base = CellCoord::new(x, y - 1);
    let top = soil.terrain.cell_center(base) + Vec2::Y * (0.5 * soil.terrain.cell_size());
    let local = soil
        .geometry
        .project_source_surface(soil.terrain, base, top, Vec2::Y)
        .map_or(top, |(point, _)| point);
    world_point(soil, local)
}

struct Habitat<'a, E> {
    cells: GrassEnvironment<'a, E>,
    // Actors block admission and growth. Parking over an existing shoot
    // shades it, even when a terrain edit triggers a support check.
    check_actors: bool,
}

impl<E: Environment> Environment for Habitat<'_, E> {
    fn support_valid(&self, support: Option<Support>, cell: [i32; 2]) -> bool {
        self.cells.support_valid(support, cell)
    }
    fn exposure(&self, t: &Tissue) -> Exposure {
        self.cells.exposure(t)
    }
    fn space_available(&self, cell: [i32; 2], role: Role, size: u16) -> bool {
        if !self.cells.space_available(cell, role, size) {
            return false;
        }
        if role != Role::Shoot {
            return true;
        }
        if !self
            .cells
            .space_available([cell[0], cell[1] - 1], Role::Runner, 1)
        {
            return false;
        }
        if !self.check_actors {
            return true;
        }
        let soil = self.cells.roots;
        let half = soil.terrain.cell_size() * 0.5;
        let height = half * f32::from(size);
        soil.world.current_cuboid_is_clear(
            foot(soil, cell) + Vec2::Y * height,
            0.,
            Vec2::new(half, height),
            CollisionGroups::ALL,
            &[soil.assembly.body().entity],
        )
    }
}

#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize)]
struct Placement {
    attempts: usize,
    no_shelf: usize,
    occupied: usize,
    refused: usize,
}

impl Trial {
    fn new(duel: &Duel, world: &PhysicsWorld) -> Self {
        let config = plants::Config {
            max_organisms: PATCHES,
            max_tissues: CAPACITY,
            max_intents: PATCHES,
            ..plants::grass::physiology()
        };
        let mut trial = Self {
            plants: Plants::new(config, duel.seed ^ GRASS_STREAM).unwrap(),
            patches: Vec::new(),
            placement: Placement::default(),
            ground: None,
            light: LightingPublisher::default(),
            last: None,
            refused: 0,
            retired: 0,
            cleanup: Cleanup::default(),
        };
        if let Some(soil) = ground(duel, world) {
            trial.ground = Some((soil.assembly.plant_support(), soil.terrain.revision()));
            trial.plant(duel, &soil);
        }
        trial
    }

    fn plant(&mut self, duel: &Duel, soil: &RootUptake<'_>) {
        let Ok(up) = local_up(soil, soil.world.gravity()) else {
            return;
        };
        let stock = plants::grass::established_patch(up);
        let support = soil.assembly.plant_support();
        let env = Habitat {
            cells: GrassEnvironment {
                roots: soil,
                physiology: soil,
            },
            check_actors: true,
        };
        let mut rng = seeded_rng(duel.seed ^ GRASS_STREAM);
        let width = soil.terrain.width() as i32;
        let margin = i32::from(RADIUS) + 1;
        // One seeded starting column in each third. Visit each interior
        // column at most once, leaving disjoint growth radii at the seams.
        for sector in 0..PATCHES as i32 {
            let first = sector * width / PATCHES as i32 + margin;
            let span = (sector + 1) * width / PATCHES as i32 - margin - first;
            let start = (random_unit_f32(&mut rng) * span as f32) as i32;
            for n in 0..span {
                self.placement.attempts += 1;
                let x = first + (start + n) % span;
                let y = (0..soil.terrain.height() as i32).rev().find(|&y| {
                    soil.terrain
                        .cell(CellCoord::new(x, y))
                        .is_some_and(|c| c.material != MaterialId::VOID)
                });
                let Some(y) = y else {
                    self.placement.no_shelf += 1;
                    continue;
                };
                let fits = |col| {
                    env.cells.space_available([col, y], Role::Runner, 1)
                        && env.cells.space_available([col, y + 1], Role::Shoot, 2)
                };
                if !((x - 1)..=(x + 1)).all(fits) || !(fits(x - 2) || fits(x + 2)) {
                    self.placement.no_shelf += 1;
                    continue;
                }
                let center = foot(soil, [x, y + 1]);
                if duel.tanks.iter().enumerate().any(|(i, tank)| {
                    let body = soil.world.motion(tank.body).unwrap();
                    (body.position.x - center.x).abs() < 4.0
                        || duel.barrel(soil.world, i).muzzle.distance_to(center) < 3.0
                }) {
                    self.placement.occupied += 1;
                    continue;
                }
                let traits = Traits {
                    radius: RADIUS,
                    max_tissues: CAPACITY,
                    ..Traits::default()
                };
                let policy = Grass::new(traits, [x, y], up, support).unwrap();
                match self
                    .plants
                    .admit(&stock, policy.origin, Some(support), &env)
                {
                    Ok(batch) => {
                        self.patches.push((batch.organism, policy));
                        break;
                    }
                    Err(_) => self.placement.refused += 1,
                }
            }
        }
    }

    pub fn observe(&self) -> plants::Observation {
        self.plants.observe()
    }

    // After the canonical physics step and material commits, before the next
    // frame. A missing cell is retired here. Fragment transfer belongs to #310.
    pub(super) fn advance(&mut self, duel: &Duel, world: &PhysicsWorld) {
        let Some(soil) = ground(duel, world) else {
            if self.ground.take().is_some() {
                let ids: Vec<_> = self.observe().tissues.iter().map(|t| t.id).collect();
                self.plants.remove_many(&ids).unwrap();
                self.retired += ids.len();
                self.last = None;
            }
            return;
        };
        let current = Some((soil.assembly.plant_support(), soil.terrain.revision()));
        if self.ground != current {
            let env = Habitat {
                cells: GrassEnvironment {
                    roots: &soil,
                    physiology: &soil,
                },
                check_actors: false,
            };
            self.retired += detach_invalid(&mut self.plants, &env).unwrap();
            self.last = None;
            self.ground = current;
        }
        if duel.tick.is_multiple_of(u64::from(FIXED_HZ)) {
            self.tick(&soil, duel.tick);
        }
    }

    fn tick(&mut self, soil: &RootUptake<'_>, tick: u64) {
        let before = self.observe();
        let center = |t: &Tissue| {
            (t.role == Role::Shoot)
                .then(|| foot(soil, t.cell) + Vec2::Y * (0.5 * soil.terrain.cell_size()))
        };
        let Ok(light) = PlantLight::publish_terrain(
            &mut self.light,
            tick,
            full_sun(Vec2::Y),
            soil,
            &before.tissues,
            OPTICAL_NAMESPACE,
            &center,
        ) else {
            // An invalid publication is neither sunlight nor a shade tick.
            self.last = None;
            self.refused += 1;
            return;
        };
        let env = Habitat {
            cells: GrassEnvironment {
                roots: soil,
                physiology: light.environment(tick).unwrap(),
            },
            check_actors: true,
        };
        let mut intents = Vec::new();
        let mut plans = BTreeMap::new();
        for (id, policy) in &self.patches {
            let plan = policy.plan_for(*id, &before, &env);
            intents.extend_from_slice(&plan.intents);
            plans.insert(*id, plan);
        }
        self.last = Some(inspection::Sample::new(&light, &before, plans));
        self.plants
            .tick(before.tick, false, 1, &intents, &env)
            .expect("one fresh sample per plant tick");
        self.retired += self.cleanup.advance(&mut self.plants).len();
    }
}
