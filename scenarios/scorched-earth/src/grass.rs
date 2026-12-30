//! Living grass on standalone hills. The current hill, fragment or grain
//! owns each attachment. A loose clipping has no load-bearing collider.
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
    grass::{GrassEnvironment, local_up},
    plant_light::{PlantLight, full_sun},
    root_uptake::RootUptake,
    world::CollisionGroups,
};
use engine_terrain::CellCoord;
use std::collections::BTreeMap;

mod cuts;
mod damage;
pub(crate) mod evergreen;
mod inspection;
mod moss;
mod physiology;
mod recovery;
mod transfer;
pub(super) use moss::ImpactSite;
use physiology::Habitat;
use transfer::Carriers;
pub(super) use transfer::Land;
#[cfg(test)]
mod tests;

/// Ordinary play and the inspection trial share the same sparse habitat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    /// Grass and moss without pines. The headless comparison keeps this bed.
    Living,
    /// Playable duel with up to two established pines on the mixed hills.
    Pines,
    /// The same duel and grass lifecycle without the three starter mats.
    GrassOnly,
    /// The clipping recovery comparison, before seed dispersal.
    Recovering,
    /// The original three patches without clipping recovery, for comparisons.
    Sparse,
    /// Bare hills for controlled physics and aiming comparisons.
    Bare,
    /// Begin with both guns parked and the enlarged plant views.
    Trial,
    /// Mixed grass and moss habitat with enlarged views, cuts and live fire.
    Moss,
    /// Ordinary mixed hills with parked guns and two established tree sites.
    Evergreen,
}

const PATCHES: usize = 3;
pub(super) const RADIUS: u16 = 4;
const CAPACITY: usize = engine_core::lighting::MAX_RECEIVERS;
const GRASS_STREAM: u64 = 0x5343_4752_4153_5301;
const OPTICAL_NAMESPACE: u64 = u64::MAX - 309;

fn traits() -> Traits {
    Traits {
        radius: RADIUS,
        max_tissues: CAPACITY,
        ..Traits::default()
    }
}

#[derive(Clone)]
pub struct Trial {
    plants: Plants,
    pub(crate) grove: Option<evergreen::Grove>,
    moss: Option<moss::Bed>,
    flowering: bool,
    patches: Vec<(plants::OrganismId, Grass)>,
    placement: Placement,
    carriers: Carriers,
    recovery: Option<recovery::Rooting>,
    pub(super) damage: Option<engine_rapier::grass::damage::Damage>,
    hits: damage::Hits,
    cut: Option<cuts::Cut>,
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
        Self::plant_trial(shape, seed, Preset::Trial)
    }

    /// Add small surface mats after the same grass has been planted.
    pub fn moss_trial(shape: GrainShape, seed: u64) -> Self {
        Self::plant_trial(shape, seed, Preset::Moss)
    }

    pub fn evergreen_trial(shape: GrainShape, seed: u64) -> Self {
        Self::plant_trial(shape, seed, Preset::Evergreen)
    }

    fn plant_trial(shape: GrainShape, seed: u64, grass: Preset) -> Self {
        Self::new(
            ScorchedConfig {
                shape,
                grass,
                cpu_driving: false,
                ..Default::default()
            },
            seed,
        )
    }

    /// Called once after the terrain and tank positions are final. Keep the
    /// preset across lab visits so returning to the duel plants fresh hills.
    pub(super) fn plant_hills(&mut self) {
        let c = self.config;
        if c.grass == Preset::Bare
            || c.course.is_some()
            || c.bombardment_seconds > 0
            || c.undercut
            || c.drop_height.is_some()
            || c.hillside
            || c.roof
        {
            return;
        }
        self.duel.loose.track_release_origins(true);
        let mut grass = Trial::new(&self.duel, &self.physics);
        if matches!(c.grass, Preset::Pines | Preset::Evergreen) {
            grass.grove = Some(evergreen::Grove::plant(
                &self.duel,
                &mut self.physics,
                &grass,
            ));
        }
        if matches!(c.grass, Preset::Trial | Preset::Moss | Preset::Evergreen) {
            self.duel.firing = false;
        } else {
            grass.enable_damage();
        }
        self.duel.grass = Some(Box::new(grass));
    }

    pub fn grass(&self) -> Option<&Trial> {
        self.grass.as_deref()
    }
}

impl Duel {
    pub(crate) fn grass_experiment(&self) -> Option<&Trial> {
        self.grass.as_deref().filter(|_| {
            matches!(
                self.config.grass,
                Preset::Trial | Preset::Moss | Preset::Evergreen
            )
        })
    }
}

// Only the standalone duel can supply this view. Material IDs are local to
// that host (e.g. the same number denotes rock on a Spacewars planet).
pub(super) fn ground<'a>(duel: &'a Duel, world: &'a PhysicsWorld) -> Option<RootUptake<'a>> {
    Land::new(duel, world).field(duel.placement.ground().value())
}

fn world_point(soil: &RootUptake<'_>, local: Vec2) -> Vec2 {
    soil.world
        .body_point_to_world(soil.assembly.body(), local)
        .expect("live hill body")
}

// The hill surface runs between cell centers. Use the same actual foot
// for clearance, the optical receiver and drawing, including on a slope.
pub(super) fn foot(soil: &RootUptake<'_>, [x, y]: [i32; 2]) -> Vec2 {
    surface(soil, [x, y - 1], Vec2::Y)
}

fn surface(soil: &RootUptake<'_>, [x, y]: [i32; 2], up: Vec2) -> Vec2 {
    let base = CellCoord::new(x, y);
    let top = soil.terrain.cell_center(base) + up * (0.5 * soil.terrain.cell_size());
    let local = soil
        .geometry
        .project_source_surface(soil.terrain, base, top, up)
        .map_or(top, |(point, _)| point);
    world_point(soil, local)
}

/// Follow the two endpoints in the material frame, even if the parent
/// was cut after shedding. Never draw a resting kernel on missing dirt.
pub(super) fn seed_position(
    state: &ScorchedState,
    seed: &plants::grass::Seed,
    tick: u64,
    fraction: f32,
) -> Option<Vec2> {
    let g = &seed.grass;
    let soil = Land::new(&state.duel, &state.physics).field(g.support.body)?;
    if soil.assembly.plant_support() != g.support {
        return None;
    }
    let up = transfer::vector(g.up);
    let motion = state.physics.motion(soil.assembly.body())?;
    let axis = up.rotate_radians(motion.angle) * CELL_SIZE;
    let base = [seed.from[0] - g.up[0], seed.from[1] - g.up[1]];
    let tip = surface(&soil, base, up) + axis * f32::from(seed.shoot_size);
    let at = surface(&soil, g.origin, up) + axis * 0.15;
    if seed.flight(tick, fraction) >= 1. && soil.soil(g.origin).is_none() {
        return None;
    }
    Some(seed.position(tick, fraction, tip, at, axis))
}

#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize)]
struct Placement {
    attempts: usize,
    no_shelf: usize,
    occupied: usize,
    refused: usize,
}

impl Trial {
    pub(crate) fn exposed_runner(&self, t: &Tissue) -> bool {
        t.role == Role::Runner
            && self
                .recovery
                .as_ref()
                .is_some_and(|r| t.support.is_none() || r.offsets.contains_key(&t.id))
    }

    fn new(duel: &Duel, world: &PhysicsWorld) -> Self {
        let flowering = matches!(
            duel.config.grass,
            Preset::Living | Preset::Pines | Preset::GrassOnly | Preset::Evergreen
        );
        let mixed = matches!(
            duel.config.grass,
            Preset::Living | Preset::Pines | Preset::Moss | Preset::Evergreen
        );
        let config = plants::Config {
            max_organisms: PATCHES
                + usize::from(mixed) * PATCHES
                + if flowering {
                    plants::grass::MAX_OFFSPRING
                } else {
                    0
                },
            max_tissues: CAPACITY,
            max_intents: PATCHES + usize::from(mixed),
            ..plants::grass::physiology()
        };
        let mut trial = Self {
            plants: Plants::new(config, duel.seed ^ GRASS_STREAM).unwrap(),
            grove: None,
            moss: None,
            patches: Vec::new(),
            placement: Placement::default(),
            carriers: Carriers::default(),
            flowering,
            recovery: (flowering || duel.config.grass == Preset::Recovering).then(Default::default),
            damage: None,
            hits: Default::default(),
            cut: None,
            light: LightingPublisher::default(),
            last: None,
            refused: 0,
            retired: 0,
            cleanup: Cleanup::default(),
        };
        if let Some(soil) = ground(duel, world) {
            trial.plant(duel, &soil);
            if mixed {
                trial.establish_moss(duel, &soil, None);
            }
            trial.bind(Land::new(duel, world));
        }
        trial
    }

    fn plant(&mut self, duel: &Duel, soil: &RootUptake<'_>) {
        let Ok(up) = local_up(soil, soil.world.gravity()) else {
            return;
        };
        let stock = plants::grass::established_patch(up);
        let support = soil.assembly.plant_support();
        let env = Habitat::new(Land::new(duel, soil.world), &self.carriers);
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
                    env.space_available([col, y], Role::Runner, 1)
                        && env.space_available([col, y + 1], Role::Shoot, 2)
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
                let policy = Grass::new(traits(), [x, y], up, support).unwrap();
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
}
