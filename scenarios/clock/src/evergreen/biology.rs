use super::*;
use crate::grass::{
    ClockPlants, SoilHabitat,
    residents::{OpticalScene, OpticalWorld, optical_polygons},
};
use engine_core::{
    lighting::{LightId, MAX_RECEIVERS, Receiver},
    plants::{Environment, Exposure, Intent, tree::Senses},
};

pub(super) struct Habitat {
    support: Support,
    plate: Frame,
    dirt: Frame,
    bare: BTreeSet<u64>,
    supply: [u16; 2],
    light: BTreeMap<u64, u16>,
    probes: BTreeMap<[i32; 2], u16>,
    mechanics: tree::Mechanics,
}
impl Habitat {
    pub(super) fn at_rest(support: Support) -> Self {
        Self {
            support,
            plate: Frame {
                at: Vec2::ZERO,
                angle: 0.,
            },
            dirt: Frame {
                at: OFFSET,
                angle: 0.,
            },
            bare: BTreeSet::new(),
            supply: [0; 2],
            light: BTreeMap::new(),
            probes: BTreeMap::new(),
            mechanics: tree::Mechanics::default(),
        }
    }
}

impl Environment for Habitat {
    fn exposure(&self, t: &Tissue) -> Exposure {
        let dirt_contact =
            t.role == Role::Root && !self.bare.contains(&t.id) && self.soil(t.cell).is_some();
        Exposure {
            dirt_contact,
            nutrients: if dirt_contact { self.supply[0] } else { 0 },
            water: if dirt_contact { self.supply[1] } else { 0 },
            light: self.light.get(&t.id).copied().unwrap_or(0),
            ..Default::default()
        }
    }
    fn support_valid(&self, support: Option<Support>, _: [i32; 2]) -> bool {
        support == Some(self.support)
    }
    fn space_available(&self, c: [i32; 2], role: Role, _: u16) -> bool {
        match role {
            Role::Root => self.soil(c).is_some(),
            Role::Wood | Role::Shoot | Role::Cone => c[1] > 0 && self.soil(c).is_none(),
            _ => false,
        }
    }
}
impl Senses for Habitat {
    fn soil(&self, c: [i32; 2]) -> Option<[u16; 2]> {
        physics::inside(self.dirt.local(self.plate.point(cell(c)))).then_some(self.supply)
    }
    fn light(&self, c: [i32; 2]) -> Option<u16> {
        self.probes.get(&c).copied()
    }
    fn balance(&self, id: u64) -> Option<tree::Balance> {
        self.mechanics.balance.get(&id).copied()
    }
    fn hold(&self, id: u64) -> Option<tree::Hold> {
        self.mechanics.holds.get(&id).copied()
    }
}

impl Evergreen {
    /// Tips travel with the branch that carries them. Their silhouettes
    /// shade both the crown and the grass on the floor below.
    pub(crate) fn foliage(&self, world: &PhysicsWorld) -> Vec<(LightId, Vec<Vec2>)> {
        let mut polygons = Vec::new();
        for b in self.wood.values() {
            let frame = b.frame(world);
            for t in &b.foliage {
                polygons.push((
                    LightId(self.tree.support.body, t.id),
                    render::spray(b, frame, t),
                ));
            }
        }
        polygons
    }

    fn habitat(&self, world: &PhysicsWorld, o: &Observation, supply: [u16; 2]) -> Habitat {
        Habitat {
            plate: Frame::of(world, self.plate()),
            dirt: self.soil(world),
            bare: self.pulled.clone(),
            supply,
            mechanics: self.mechanics(world, o),
            ..Habitat::at_rest(self.tree.support)
        }
    }

    /// Full light at every tip and full supply wherever roots actually
    /// touch soil. The conifer must still pay for and support every part.
    pub(super) fn grow_tick(&mut self, world: &mut PhysicsWorld) {
        let o = self.plants.observe();
        let mut env = self.habitat(world, &o, [1000; 2]);
        for c in self.tree.probes(&o, &env) {
            env.probes.insert(c, 1000);
        }
        for t in &o.tissues {
            if t.role == Role::Shoot && t.health > 0 {
                env.light.insert(t.id, 1000);
            }
        }
        self.develop(world, o, env);
    }

    /// All trees share the same view of the room at the start of this
    /// step. A new branch cannot shade its neighbours until the next one.
    pub(crate) fn tick_grove(
        grove: &mut [Self],
        world: &mut PhysicsWorld,
        host: &mut ClockPlants,
        soil: Option<&SoilHabitat>,
        grass_shade: Vec<(LightId, Vec<Vec2>)>,
    ) {
        let mut polygons = optical_polygons(
            host.host_polygons
                .iter()
                .cloned()
                .chain(soil.into_iter().flat_map(|s| s.quads()).map(|q| q.to_vec())),
        );
        polygons.extend(grass_shade);
        for tree in grove.iter() {
            polygons.extend(tree.foliage(world));
        }
        let geometry = world.query_snapshot();
        let transparent: Vec<_> = world
            .collider_ids()
            .filter(|id| needle_catcher(*id))
            .collect();
        let scene = OpticalScene {
            footprints: &[],
            polygons: &polygons,
            geometry: Some(OpticalWorld::Room(&geometry)),
            transparent: &transparent,
        };
        for tree in grove {
            tree.tick(world, host, &scene);
        }
    }

    fn tick(&mut self, world: &mut PhysicsWorld, host: &mut ClockPlants, scene: &OpticalScene<'_>) {
        let o = self.plants.observe();
        let mut env = self.habitat(world, &o, host.availability);
        let probes = self.tree.probes(&o, &env);
        let living: BTreeSet<_> = o
            .tissues
            .iter()
            .filter(|t| t.role == Role::Shoot && t.health > 0)
            .map(|t| t.id)
            .collect();
        let mut receivers: Vec<_> = scene
            .polygons
            .iter()
            .filter(|(id, _)| id.0 == self.tree.support.body && living.contains(&id.1))
            .map(|(id, p)| Receiver {
                position: p[1],
                surface: Some(*id),
            })
            .collect();
        let leaves = receivers.len();
        receivers.extend(probes.iter().map(|&c| Receiver {
            position: env.plate.point(cell(c)),
            surface: None,
        }));
        self.queries = receivers.len();
        debug_assert!(self.queries <= MAX_LIGHT_QUERIES);
        for (batch, chunk) in receivers.chunks(MAX_RECEIVERS).enumerate() {
            let Ok(samples) = scene.query_light_with_lamps(
                o.tick,
                host.intensity,
                &host.apertures,
                &host.lamps,
                chunk,
            ) else {
                host.optical_refusals += 1;
                continue;
            };
            for (i, e) in samples.into_iter().enumerate() {
                let index = batch * MAX_RECEIVERS + i;
                let light = e.intensity.floor() as u16;
                if let Some(id) = receivers[index].surface {
                    env.light.insert(id.1, light);
                } else {
                    env.probes.insert(probes[index - leaves], light);
                }
            }
        }
        self.develop(world, o, env);
    }

    fn develop(&mut self, world: &mut PhysicsWorld, o: Observation, env: Habitat) {
        let mut intents = self.tree.plan(&o, &env, &env, &mut self.brain).intents;
        let mut wood = MAX_WOOD - self.wood.len() - self.fallen;
        let mut roots = MAX_ROOTS - self.roots.len();
        let mut foliage = MAX_FOLIAGE - self.wood.values().map(|b| b.foliage.len()).sum::<usize>();
        intents.retain(|i| match i {
            // This host has one place. It cannot admit a second seed.
            Intent::Release { .. } => false,
            Intent::Grow { role, .. } => {
                let left = match role {
                    Role::Wood => &mut wood,
                    Role::Root => &mut roots,
                    _ => &mut foliage,
                };
                if *left == 0 {
                    return false;
                }
                *left -= 1;
                true
            }
            _ => true,
        });
        self.plants
            .tick(o.tick, false, 1, &intents, &env)
            .expect("one paid evergreen boundary");
        let after = self.plants.observe();
        for (sum, spent) in self.growth.iter_mut().zip(after.ledger.growth) {
            *sum = sum.saturating_add(spent);
        }
        if self.breaks > 0 {
            // A fragment lives on its own reserves until it withers.
            // Its rigid wood stays where it fell, but its old cells on
            // the tree can host new growth, just as in Garden Lab.
            let fragments = after
                .tissues
                .iter()
                .map(|t| t.organism)
                .filter(|&id| id != self.imported.organism);
            let (_, gone) = tree::withered_fragments(&after, fragments);
            if !gone.is_empty() {
                self.plants.remove_many(&gone).unwrap();
            }
        }
        self.sync(world);
    }
}
