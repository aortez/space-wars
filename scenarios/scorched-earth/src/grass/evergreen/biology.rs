//! The plate maps a tree cell to meters. Uptake then samples the actual
//! half-meter source cell. Needles follow the wood carrying their mass.
use super::*;
use engine_core::lighting::{LightId, Receiver};
use engine_rapier::world::TranslucentFootprint;

pub(super) struct Habitat<'a, 'w> {
    land: Land<'w>,
    pub(super) support: Support,
    pub(super) frame: Frame,
    bed: &'a Carriers,
    grips: BTreeMap<u64, [u16; 2]>,
    own: Vec<PhysicsId>,
    mechanics: tree::Mechanics,
    light: BTreeMap<u64, u16>,
    probes: BTreeMap<[i32; 2], u16>,
}

impl<'a, 'w> Habitat<'a, 'w> {
    pub(super) fn new(land: Land<'w>, plate: BodyId, frame: Frame, bed: &'a Carriers) -> Self {
        Self {
            land,
            support: Support {
                body: plate.entity.value(),
                generation: 0,
            },
            frame,
            bed,
            grips: BTreeMap::new(),
            own: Vec::new(),
            mechanics: Default::default(),
            light: BTreeMap::new(),
            probes: BTreeMap::new(),
        }
    }
    // A proposed root must land inside an eligible solid cell. A rolling
    // grain can carry an existing grip, but cannot found a new one.
    fn source(&self, c: [i32; 2]) -> Option<(PhysicsId, Vec2, [u16; 2])> {
        let at = self.frame.point(cell(c));
        self.land.fields.iter().find_map(|f| {
            let p = Frame::of(self.land.world, f.assembly.body()).local(at);
            let source = f.geometry.source_cell(&f.terrain, p)?;
            let rates = self.land.field(f.id.value())?.soil([source.x, source.y])?;
            Some((f.id, f.terrain.cell_center(source), rates))
        })
    }
}

impl Senses for Habitat<'_, '_> {
    fn soil(&self, c: [i32; 2]) -> Option<[u16; 2]> {
        self.source(c).map(|(_, _, rates)| rates)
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

impl Environment for Habitat<'_, '_> {
    fn exposure(&self, t: &Tissue) -> Exposure {
        if t.role == Role::Root
            && t.health > 0
            && let Some(&[nutrients, water]) = self.grips.get(&t.id)
        {
            return Exposure {
                dirt_contact: true,
                nutrients,
                water,
                ..Default::default()
            };
        }
        Exposure {
            light: self.light.get(&t.id).copied().unwrap_or(0),
            ..Default::default()
        }
    }

    fn support_valid(&self, support: Option<Support>, _: [i32; 2]) -> bool {
        support == Some(self.support)
    }

    fn space_available(&self, c: [i32; 2], role: Role, size: u16) -> bool {
        // A conifer's trunk grows up, its branches grow out. Check the
        // segment between the two cells. A hill can clear the end cell
        // while still crossing the lower half of the trunk.
        let radius = 0.25 * f32::from(size).sqrt();
        let (center, half) = match role {
            Role::Root if self.soil(c).is_some() => (cell(c), Vec2::new(radius, radius)),
            Role::Wood if c[1] > 0 && c[0] == 0 => {
                (cell(c) - Vec2::Y * 0.5, Vec2::new(radius, 0.5))
            }
            Role::Wood if c[1] > 0 => (
                cell(c) - Vec2::X * (0.5 * c[0].signum() as f32),
                Vec2::new(0.5, radius),
            ),
            Role::Shoot | Role::Cone if c[1] > 0 => (cell(c), Vec2::new(radius, radius)),
            _ => return false,
        };
        let at = self.frame.point(center);
        // Keep both crowns in their own half. Include the space already
        // occupied by grass and moss, which have no physical colliders.
        if at.x * self.frame.at.x.signum() < half.x
            || self.bed.poses.values().any(|p| {
                let d = (p.position - at).rotate_radians(-self.frame.angle);
                d.x.abs() < half.x + CELL_SIZE * 0.5 && d.y.abs() < half.y + CELL_SIZE * 0.5
            })
        {
            return false;
        }
        if role == Role::Root {
            return true;
        }
        // Overlap within the tree is expected at its hinges. Only the
        // trunk foot can overlap the hill.
        let mut excluded = self.own.clone();
        if c == [0, 1]
            && role == Role::Wood
            && let Some((id, _, _)) = self.source([0, 0])
        {
            excluded.push(id);
        }
        self.land.world.current_cuboid_is_clear(
            at,
            self.frame.angle,
            half,
            CollisionGroups::ALL,
            &excluded,
        )
    }
}

// The order of these addresses is also the order of the shared light samples.
pub(in crate::grass) enum Address {
    Needle(u64),
    Probe([i32; 2]),
}

impl Grove {
    pub(in crate::grass) fn occupies(&self, soil: &RootUptake<'_>, c: [i32; 2]) -> bool {
        let at = world_point(soil, soil.terrain.cell_center(CellCoord::new(c[0], c[1])));
        self.trees.iter().any(|p| {
            p.roots.iter().any(|t| {
                p.root_position(soil.world, t).distance_to(at)
                    < CELL_SIZE * 0.5 + 0.25 * f32::from(t.size).sqrt()
            }) || p.wood.values().any(|b| {
                b.foliage
                    .iter()
                    .any(|t| b.tip(soil.world, t).distance_to(at) < 0.65)
            })
        })
    }

    pub(in crate::grass) fn canopy(
        &self,
        land: Land<'_>,
        bed: &Carriers,
    ) -> (TerrainCanopy, Vec<Vec<Address>>) {
        let mut canopy = TerrainCanopy::default();
        let mut requests = Vec::new();
        for (i, p) in self.trees.iter().enumerate() {
            let o = p.plants.observe();
            let env = p.habitat(land, bed, &o);
            let mut entries = Vec::new();
            for b in p.wood.values() {
                for t in b.foliage.iter().filter(|t| t.role == Role::Shoot) {
                    let center = b.tip(land.world, t);
                    let radius = needle_radius(t);
                    let id = LightId(OPTICAL_NAMESPACE - i as u64 - 1, t.id);
                    canopy.disks.push(TranslucentFootprint {
                        id,
                        center,
                        radius,
                        transmits: p.tree.transmits(t),
                    });
                    if t.health > 0
                        && o.tissues
                            .iter()
                            .any(|leaf| leaf.id == t.id && leaf.health > 0)
                    {
                        entries.push(Address::Needle(t.id));
                        canopy.receivers.push(Receiver {
                            position: center + Vec2::Y * radius,
                            surface: Some(id),
                        });
                    }
                }
            }
            for c in p.tree.probes(&o, &env) {
                entries.push(Address::Probe(c));
                canopy.receivers.push(Receiver {
                    position: env.frame.point(cell(c)),
                    surface: None,
                });
            }
            requests.push(entries);
        }
        (canopy, requests)
    }

    pub(in crate::grass) fn tick(
        &mut self,
        land: Land<'_>,
        bed: &Carriers,
        requests: Vec<Vec<Address>>,
        light: &PlantLight<'_, '_>,
    ) {
        let mut samples = light.canopy.iter();
        for (p, entries) in self.trees.iter_mut().zip(requests) {
            let o = p.plants.observe();
            let mut env = p.habitat(land, bed, &o);
            let queries = entries.len();
            for address in entries {
                let intensity = samples
                    .next()
                    .expect("matching canopy receiver")
                    .intensity
                    .floor() as u16;
                match address {
                    Address::Needle(id) => {
                        env.light.insert(id, intensity);
                    }
                    Address::Probe(c) => {
                        env.probes.insert(c, intensity);
                    }
                }
            }
            let shaded = env
                .light
                .values()
                .filter(|&&value| value < o.config.local_light_threshold)
                .count();
            // A dead organism can no longer decide to shed its trunk.
            // Its joints and its remaining grip still belong to the solver.
            let mut intents = if p.tree.own(&o).any(|t| t.health > 0) {
                p.tree.plan(&o, &env, &env, &mut p.brain).intents
            } else {
                Vec::new()
            };
            let deferred = p.reserve_growth(&mut intents);
            p.plants
                .tick(o.tick, false, 1, &intents, &env)
                .expect("one paid tree tick");
            p.queries = queries;
            p.shaded = shaded;
            p.deferred += deferred;
            let after = p.plants.observe();
            p.trace_growth(&env, &after);
            for (total, cost) in p.spent.iter_mut().zip(after.ledger.growth) {
                *total = total.saturating_add(cost);
            }
            if p.breaks > 0 {
                let fragments = after
                    .tissues
                    .iter()
                    .map(|t| t.organism)
                    .filter(|&id| id != p.imported.organism);
                let (_, gone) = tree::withered_fragments(&after, fragments);
                if !gone.is_empty() {
                    p.plants.remove_many(&gone).unwrap();
                }
            }
        }
        debug_assert!(samples.next().is_none());
    }
}

impl Pine {
    pub(super) fn habitat<'a, 'w>(
        &self,
        land: Land<'w>,
        bed: &'a Carriers,
        o: &plants::Observation,
    ) -> Habitat<'a, 'w> {
        let mut env = Habitat::new(land, self.plate, Frame::of(land.world, self.plate), bed);
        for sample in &self.trace.0 {
            if let Some(rates) = super::support::uptake(land, sample) {
                env.grips.insert(sample.tissue, rates);
            }
        }
        env.mechanics = self.mechanics(land.world, o);
        env.own = self
            .tree
            .own(o)
            .filter_map(|t| self.wood.get(&t.id).map(|b| b.body.entity))
            .collect();
        env
    }

    // Capture the cell verified at admission or during a paid growth
    // tick. An old root, even one lying back in dirt, never tries again.
    pub(super) fn trace_growth(&mut self, env: &Habitat<'_, '_>, o: &plants::Observation) {
        for t in o.tissues.iter().filter(|t| t.role == Role::Root) {
            if !self.roots.iter().any(|r| r.id == t.id) {
                let (body, local, _) = env.source(t.cell).expect("admitted root in soil");
                self.trace.0.push(Sample {
                    tissue: t.id,
                    tip: false,
                    body,
                    local,
                    material: DIRT,
                    loose: false,
                });
            }
        }
    }

    // Retained wood, including branches dropped by the brain, still costs
    // a body slot. Development on an existing branch needs no new slot.
    pub(super) fn reserve_growth(&self, intents: &mut Vec<Intent>) -> u64 {
        let mut wood = MAX_WOOD - self.wood.len();
        let mut roots = MAX_ROOTS - self.roots.len();
        let mut foliage = MAX_FOLIAGE - self.foliage_count();
        let mut deferred = 0;
        intents.retain(|intent| match intent {
            Intent::Release { .. } => false,
            // The plate cannot shed a conducting section out from under
            // another root, or discard intact anchored wood at death.
            // Leave ordinary pruning of live or unheld tips to the conifer.
            Intent::Shed { tissue } => {
                !self.root_links.iter().any(|(parent, _)| parent == tissue)
                    && !(self.anchors.contains_key(tissue)
                        && self.roots.iter().any(|r| r.id == *tissue && r.health == 0))
            }
            Intent::Grow { role, .. } => {
                let left = match role {
                    Role::Wood => &mut wood,
                    Role::Root => &mut roots,
                    _ => &mut foliage,
                };
                if *left == 0 {
                    deferred += 1;
                    false
                } else {
                    *left -= 1;
                    true
                }
            }
            _ => true,
        });
        deferred
    }
}
