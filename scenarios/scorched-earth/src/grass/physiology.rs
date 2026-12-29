//! One ledger and one light publication for the whole field. Local coordinates
//! on two fragments can be identical, so both planning and payment name a body.
use super::*;
use transfer::{body, vector};

pub(super) struct Habitat<'a, 'b, 'w> {
    pub land: Land<'w>,
    pub light: Option<&'a PlantLight<'b, 'w>>,
    pub current: &'a [Tissue],
    pub carriers: &'a Carriers,
}

impl Habitat<'_, '_, '_> {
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
        if let Some(r) = self.land.field(s.body) {
            r.support_valid(support, cell)
        } else {
            self.land.grain(s.body) == support
        }
    }

    fn exposure(&self, t: &Tissue) -> Exposure {
        if t.role == Role::Shoot
            && let Some(light) = self.light
        {
            return Exposure {
                light: light
                    .diagnostic(t, light.tick())
                    .expect("matching blade")
                    .intensity
                    .floor() as u16,
                ..Default::default()
            };
        }
        if let Some(s) = t.support {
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
        Exposure::default()
    }

    fn space_available(&self, cell: [i32; 2], role: Role, size: u16) -> bool {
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
        let Ok(light) = PlantLight::publish_terrain(
            &mut self.light,
            tick,
            full_sun(Vec2::Y),
            soil,
            &before.tissues,
            OPTICAL_NAMESPACE,
            &|t| self.carriers.poses.get(&t.id).map(|p| p.position),
        ) else {
            self.last = None;
            self.refused += 1;
            return;
        };
        drop(light_span);
        let env = Habitat {
            land,
            light: Some(&light),
            current: &before.tissues,
            carriers: &self.carriers,
        };
        let mut intents = Vec::new();
        let mut plans = BTreeMap::new();
        for (id, founder) in &self.patches {
            // Rotate the first opportunity among surviving supports. Splitting
            // a patch never increases its one-action-per-second budget.
            let mut seen = std::collections::BTreeSet::new();
            let roots: Vec<_> = before
                .tissues
                .iter()
                .filter(|t| t.organism == *id && t.health > 0 && t.role == Role::Root)
                .filter_map(|t| Some((t.support?, t.cell)))
                .filter(|(s, _)| seen.insert(s.body))
                .collect();
            for i in 0..roots.len() {
                let (s, cell) = roots[(before.tick as usize + i) % roots.len()];
                let mut policy = founder.clone();
                if s != policy.support {
                    policy.support = s;
                    policy.origin = cell;
                }
                let Some(up) = env.up(s) else { continue };
                policy.up = up;
                let plan = policy.plan_for(*id, &before, &env);
                let ready = !plan.intents.is_empty();
                intents.extend_from_slice(&plan.intents);
                plans.insert(*id, plan);
                if ready {
                    break;
                }
            }
        }
        self.last = Some(inspection::Sample::new(&light, &before, plans));
        self.plants
            .tick(before.tick, false, 1, &intents, &env)
            .expect("one fresh sample per plant tick");
        self.retired += self.cleanup.advance(&mut self.plants).len();
        self.bind(land);
    }
}

impl Duel {
    pub(crate) fn advance_grass(&mut self, world: &mut PhysicsWorld) {
        self.chip_slice(world);
        let Some(g) = &mut self.grass else { return };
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
        if self.tick.is_multiple_of(u64::from(FIXED_HZ))
            && let Some(soil) = soil
        {
            g.tick(land, self.tick, &soil);
        }
    }
}
