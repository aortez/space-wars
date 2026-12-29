//! One ledger and one light publication for the whole field. Local coordinates
//! on two fragments can be identical, so both planning and payment name a body.
use super::*;
use transfer::{body, vector};

#[derive(Clone, Copy)]
pub(super) struct Habitat<'a, 'b, 'w> {
    pub land: Land<'w>,
    pub hill: Option<moss::Hill>,
    landing_up: Option<[i32; 2]>,
    light: Option<&'a PlantLight<'b, 'w>>,
    current: &'a [Tissue],
    pub carriers: &'a Carriers,
    pub(super) grove: Option<&'a evergreen::Grove>,
}

impl<'a, 'w> Habitat<'a, '_, 'w> {
    pub(super) fn new(land: Land<'w>, carriers: &'a Carriers) -> Self {
        Self {
            land,
            hill: None,
            carriers,
            grove: None,
            light: None,
            current: &[],
            landing_up: None,
        }
    }

    fn landing(self, grass: &Grass) -> Self {
        Self {
            landing_up: Some(grass.up),
            ..self
        }
    }

    fn up(&self, s: Support) -> Option<[i32; 2]> {
        let gravity = self.land.world.gravity();
        if let Some(r) = self.land.field(s.body) {
            return local_up(&r, gravity).ok();
        }
        let v = (-gravity).rotate_radians(-self.land.world.motion(body(s))?.angle);
        Some(if v.x.abs() > v.y.abs() {
            [v.x.signum() as i32, 0]
        } else {
            [0, v.y.signum() as i32]
        })
    }
}

impl Environment for Habitat<'_, '_, '_> {
    fn support_valid(&self, support: Option<Support>, cell: [i32; 2]) -> bool {
        let Some(s) = support else { return false };
        // The seed's blade cell must still be above its root in this frame.
        if let Some(up) = self.landing_up
            && self.up(s) != Some(up)
        {
            return false;
        }
        if let Some(r) = self.land.field(s.body) {
            r.support_valid(support, cell)
        } else {
            self.land.grain(s.body) == support
        }
    }

    fn exposure(&self, t: &Tissue) -> Exposure {
        let mut exposure = Exposure::default();
        if matches!(t.role, Role::Shoot | Role::Moss)
            && let Some(light) = self.light
        {
            exposure.light = light
                .diagnostic(t, light.tick())
                .expect("matching receiver")
                .intensity
                .floor() as u16;
            if t.role == Role::Shoot {
                return exposure;
            }
        }
        if let Some(s) = t.support {
            if t.role == Role::Moss {
                let Some(face) = self.carriers.mats.get(&t.id) else {
                    return exposure;
                };
                let base = face.source(t.cell);
                if face.loose {
                    if base == [0, 0]
                        && self.land.grain_of(s.body, face.material) == Some(s)
                        && t.health > 0
                    {
                        exposure.surface_contact = true;
                        exposure.nutrients = 1000;
                        exposure.water = 1000;
                    }
                } else if !face.buried
                    && let Some(r) = self.land.field(s.body)
                    && moss::material(&r, base) == Some(face.material)
                {
                    return Exposure {
                        light: exposure.light,
                        ..r.exposure(t)
                    };
                }
                return exposure;
            }
            if let Some(r) = self.land.field(s.body) {
                return r.exposure(t);
            }
            // A grain is a single real cell, even when it is rolling.
            if t.role == Role::Root && t.cell == [0, 0] && self.land.grain(s.body) == Some(s) {
                return Exposure {
                    dirt_contact: true,
                    nutrients: 1000,
                    water: 1000,
                    ..Default::default()
                };
            }
        }
        exposure
    }

    fn space_available(&self, cell: [i32; 2], role: Role, size: u16) -> bool {
        if role == Role::Moss {
            return self.space_available_on(self.hill.map(|h| h.support), cell, role, size);
        }
        let Some(root) = self.land.field(GROUND.value()) else {
            return false;
        };
        self.space_available_on(Some(root.assembly.plant_support()), cell, role, size)
    }

    fn space_available_on(
        &self,
        support: Option<Support>,
        cell: [i32; 2],
        role: Role,
        size: u16,
    ) -> bool {
        let Some(s) = support else { return false };
        let field = self.land.field(s.body);
        if let (Some(grove), Some(r)) = (self.grove, field.as_ref())
            && grove.occupies(r, cell)
        {
            return false;
        }
        if role == Role::Moss {
            return size == plants::moss::TISSUE_SIZE
                && self.hill.is_some_and(|hill| {
                    // A cropped field is authorized only by a living mat
                    // that followed an actual transfer to that support.
                    let natural = if s.body == GROUND.value() {
                        hill.support == s
                    } else {
                        self.current
                            .iter()
                            .any(|t| t.role == Role::Moss && t.health > 0 && t.support == support)
                    };
                    natural
                        && field.is_some_and(|r| moss::Hill { support: s, ..hill }.fits(&r, cell))
                });
        }
        if role != Role::Shoot {
            return field.is_some_and(|r| {
                GrassEnvironment {
                    roots: &r,
                    physiology: &r,
                }
                .space_available(cell, role, size)
            });
        }
        let Some(axis) = self
            .current
            .iter()
            .find(|t| t.support == support && t.cell == cell && t.role == Role::Shoot)
            .and_then(|t| self.carriers.attached.get(&t.id).map(|a| a.offset))
            .or_else(|| self.up(s))
        else {
            return false;
        };
        let base = [cell[0] - axis[0], cell[1] - axis[1]];
        let up = vector(axis);
        let half = CELL_SIZE * 0.5;
        let at = if let Some(r) = field {
            // A fragment is cropped tightly. The air just beyond its last
            // row can still hold a blade with its foot on surviving dirt.
            let coord = CellCoord::new(base[0], base[1]);
            let top = r.terrain.cell_center(coord) + up * half;
            if r.soil(base).is_none()
                || r.geometry.source_cell(r.terrain, top + up * half).is_some()
            {
                return false;
            }
            r.geometry
                .project_source_surface(r.terrain, coord, top, up)
                .map_or(top, |p| p.0)
        } else if base == [0, 0] && self.land.grain(s.body) == Some(s) {
            up * half
        } else {
            return false;
        };
        let world = self.land.world;
        let Some(m) = world.motion(body(s)) else {
            return false;
        };
        let height = half * f32::from(size);
        let extent = if axis[0] == 0 {
            Vec2::new(half, height)
        } else {
            Vec2::new(height, half)
        };
        size > 0
            && world.current_cuboid_is_clear(
                m.position + (at + up * height).rotate_radians(m.angle),
                m.angle,
                extent,
                CollisionGroups::ALL,
                &[body(s).entity],
            )
    }
}

impl Trial {
    fn tick(&mut self, land: Land<'_>, tick: u64, soil: &RootUptake<'_>) {
        let _span = engine_rapier::profile::span("grass_biology");
        let before = self.observe();
        let light_span = engine_rapier::profile::span("grass_light");
        let (canopy, requests) = self
            .grove
            .as_ref()
            .map(|g| g.canopy(soil, &self.carriers))
            .unwrap_or_default();
        let Ok(light) = PlantLight::publish_terrain_with_canopy(
            &mut self.light,
            tick,
            full_sun(Vec2::Y),
            soil,
            &before.tissues,
            OPTICAL_NAMESPACE,
            &|t| self.carriers.poses.get(&t.id).map(|p| p.position),
            &canopy,
        ) else {
            self.last = None;
            self.refused += 1;
            if let Some(roots) = &mut self.recovery {
                roots.policy = Default::default();
            }
            return;
        };
        drop(light_span);
        let env = Habitat {
            light: Some(&light),
            hill: self.moss.as_ref().map(|m| m.hill),
            current: &before.tissues,
            grove: self.grove.as_ref(),
            ..Habitat::new(land, &self.carriers)
        };
        let mut intents = Vec::new();
        let mut plans = BTreeMap::new();
        let traits = traits();
        let mut ready = self
            .recovery
            .as_ref()
            .and_then(|r| r.policy.ready(&traits, before.tick / 2))
            .and_then(|(parent, _)| {
                let t = before.tissues.iter().find(|t| t.id == parent)?;
                Some((parent, t.organism))
            });
        for (id, founder) in &self.patches {
            // Rotate the first opportunity among surviving supports. Splitting
            // a patch never increases its one-action-per-second budget.
            let mut seen = std::collections::BTreeSet::new();
            let mut roots: Vec<_> = before
                .tissues
                .iter()
                .filter(|t| t.organism == *id && t.health > 0 && t.role == Role::Root)
                .filter_map(|t| Some((t.support?, t.cell)))
                .filter(|(s, _)| seen.insert(s.body))
                .map(|(s, cell)| {
                    (
                        s,
                        if s == founder.support {
                            founder.origin
                        } else {
                            cell
                        },
                    )
                })
                .collect();
            if let Some(r) = &self.recovery {
                // A clipping may settle beyond its founder's reach, even
                // on the same hill. Its paid foothold is a new local origin.
                for t in before.tissues.iter().filter(|t| {
                    t.organism == *id
                        && t.health > 0
                        && t.role != Role::Shoot
                        && r.offsets.contains_key(&t.id)
                }) {
                    if let Some(s) = t.support {
                        roots.push((s, t.cell));
                    }
                }
            }
            for i in 0..roots.len() {
                let (s, origin) = roots[(before.tick as usize + i) % roots.len()];
                let mut policy = founder.clone();
                policy.support = s;
                policy.origin = origin;
                let Some(up) = env.up(s) else { continue };
                policy.up = up;
                let plan = policy.plan_for(*id, &before, &env);
                let proposed = !plan.intents.is_empty();
                if proposed && ready.is_some_and(|(_, owner)| owner == *id) {
                    // Share this patch's single turn with the ready clipping.
                    if before.tick.is_multiple_of(2) {
                        break;
                    }
                    ready = None;
                }
                intents.extend_from_slice(&plan.intents);
                plans.insert(*id, plan);
                if proposed {
                    break;
                }
            }
        }
        // Keep three turns across the whole field, including offspring.
        // A waiting kernel costs no turn until it can actually germinate.
        if self.flowering {
            let germinating = self
                .plants
                .grass_seed_ready_at(|g| env.landing(g), CAPACITY);
            let slots = PATCHES - usize::from(ready.is_some()) - usize::from(germinating);
            if intents.len() > slots {
                let start = before.tick as usize % intents.len();
                intents.rotate_left(start);
                intents.truncate(slots);
            }
        }
        if let Some(bed) = &mut self.moss {
            bed.plan(&before, &env, &light, &mut intents);
        }
        self.last = Some(inspection::Sample::new(&light, &before, plans));
        if let Some(r) = &mut self.recovery {
            let chosen = ready.map(|(parent, _)| parent);
            let groups = r
                .policy
                .tick_on(&mut self.plants, &traits, &intents, &env, &r.points, chosen)
                .expect("one complete contact interval and light batch");
            if self.flowering {
                // A shoot can be on a cropped slab, far from the founder.
                // Launch in its current material frame. Scorched has no wind.
                let child = self.plants.reproduce_grass_at(
                    |g| env.landing(g),
                    CAPACITY,
                    |t| {
                        let support = t.support?;
                        let up = env.up(support)?;
                        if self.carriers.attached.get(&t.id)?.offset != up {
                            return None;
                        }
                        let mut policy = self
                            .patches
                            .iter()
                            .find(|(id, _)| *id == t.organism)?
                            .1
                            .clone();
                        policy.support = support;
                        policy.up = up;
                        Some((policy, 0.))
                    },
                );
                if let Some(patch) = child {
                    self.patches.push(patch);
                }
            }
            for group in groups {
                r.attach(
                    land,
                    &mut self.carriers,
                    &group,
                    chosen.unwrap(),
                    before.tick + 1,
                );
            }
        } else {
            self.plants
                .tick(before.tick, false, 1, &intents, &env)
                .expect("one fresh sample per plant tick");
        }
        self.retired += self.cleanup.advance(&mut self.plants).len();
        self.bind(land);
        if let Some(grove) = &mut self.grove {
            // The bed has first claim on new space. Both layers paid using
            // the same light from before either one grew.
            grove.tick(soil, &self.carriers, requests, &light);
        }
    }
}

impl Duel {
    pub(crate) fn advance_grass(&mut self, world: &mut PhysicsWorld) {
        self.chip_slice(world);
        let Some(g) = &mut self.grass else { return };
        if let Some(grove) = &mut g.grove {
            grove.after_step(world);
        }
        if self.config.grass == Preset::Moss
            && let Some(bed) = &mut g.moss
        {
            if let Some(hit) = self.impact_events.last() {
                bed.impact = Some(ImpactSite {
                    point: hit.point,
                    last_tissue: g.carriers.poses.keys().next_back().copied().unwrap_or(0),
                    displaced: std::mem::take(&mut bed.displaced),
                });
            } else {
                bed.displaced.clear();
            }
        }
        let land = Land {
            world,
            fields: &self.terrain,
            loose: &self.loose,
        };
        let soil = land.field(GROUND.value());
        let current = soil
            .as_ref()
            .map(|r| (r.assembly.plant_support(), r.terrain.revision()));
        if current != g.carriers.ground {
            g.reconcile(land);
        }
        if let Some(roots) = &mut g.recovery {
            roots.advance(land, &g.carriers, &g.plants, self.tick);
        }
        if self.tick.is_multiple_of(u64::from(FIXED_HZ))
            && let Some(soil) = soil
        {
            g.tick(land, self.tick, &soil);
            if let Some(grove) = &mut g.grove {
                grove.sync(world);
            }
        }
    }
}
