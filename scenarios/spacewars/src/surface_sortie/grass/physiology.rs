//! A single physiology tick for every support and clipping. The selected
//! growth site is local to one support. Intake is always local to each tissue.
use super::*;

struct Patch<'a> {
    world: &'a SpacewarsState,
    availability: [u16; 2],
    light: &'a Sunlight,
    target: Option<Support>,
    moss: Option<&'a moss::HabitatState>,
}

impl Environment for Patch<'_> {
    fn exposure(&self, t: &Tissue) -> Exposure {
        Exposure {
            light: self.light.intensity(t.id),
            ..transfer::exposure(self.world, t, self.availability, self.moss)
        }
    }

    fn support_valid(&self, support: Option<Support>, cell: [i32; 2]) -> bool {
        let Some(target) = self.target else {
            return false;
        };
        if support != Some(target) {
            return false;
        }
        if let Some(r) = field(self.world, target.body, self.availability) {
            r.support_valid(support, cell)
        } else {
            transfer::grain(self.world, target.body) == support
        }
    }

    fn space_available(&self, cell: [i32; 2], role: Role, size: u16) -> bool {
        let Some(target) = self.target else {
            return false;
        };
        if let Some(r) = field(self.world, target.body, self.availability) {
            return Habitat(&r, Some(self.light)).space_available(cell, role, size);
        }
        // A single loose grain owns one soil cell. Only a shoot can grow
        // outside it. Development and placement still require actor clearance.
        if role != Role::Shoot || cell == [0, 0] {
            return false;
        }
        let body = physics::primary_body(PhysicsId::new(target.body));
        let physics = &self.world.physics.world;
        let Some(m) = physics.motion(body) else {
            return false;
        };
        physics.current_cuboid_is_clear(
            m.position + vector(cell).rotate_radians(m.angle),
            m.angle,
            Vec2::splat(0.5),
            CollisionGroups::ALL,
            &[body.entity],
        )
    }
}

impl Bed {
    pub(in crate::surface_sortie) fn advance(&mut self, world: &SpacewarsState, dt: f32) {
        if !self.clips.is_empty() {
            let sources = terrain::loose::material_sources(world);
            let config = planetary_water::spacewars_gravity_config(world.config.delta_time());
            for clip in &mut self.clips {
                clip.advance(world, &mut self.poses, dt, |p| {
                    engine_gravity::sample_acceleration(p, &sources, config)
                });
            }
        }
        self.refresh_poses(world);
        if !world.tick.is_multiple_of(TICKS_PER_SECOND) {
            return;
        }
        let before = self.plants.observe();
        #[cfg(feature = "plant-qualification")]
        let start = std::time::Instant::now();
        let light = self.sunlight.insert(Sunlight::measure(
            world,
            &self.poses,
            &before.tissues,
            before.config.max_tissues,
        ));
        #[cfg(feature = "plant-qualification")]
        self.profile.record_light(light, start.elapsed());
        // Rejecting a light batch supplies no energy. The cost of staying
        // alive and the cleanup clock still advance through heavy debris.
        let allow_growth = !matches!(
            light.status,
            SunStatus::Capacity | SunStatus::InvalidGeometry
        );
        let mut env = Patch {
            world,
            availability: self.availability,
            light,
            target: None,
            moss: self.moss.as_deref(),
        };
        let mut plan = plants::Plan::default();
        let mut seen = BTreeSet::new();
        let roots: Vec<_> = before
            .tissues
            .iter()
            .filter(|t| t.health > 0 && t.role == Role::Root)
            .filter_map(|t| Some((t.support?, t.cell, t.organism)))
            .filter(|(s, _, _)| seen.insert(s.body))
            .collect();
        // Rotate first choice while retaining the world-wide one-intent cap.
        for i in 0..roots.len() {
            if !allow_growth {
                break;
            }
            let (support, cell, organism) = roots[(before.tick as usize + i) % roots.len()];
            let mut policy = self.policies[&organism].clone();
            if support != policy.support {
                policy.support = support;
                policy.origin = cell;
            }
            if let Some(r) = field(world, support.body, self.availability) {
                let Some(up) = biological_up(world, &r, cell) else {
                    continue;
                };
                policy.up = up;
            }
            env.target = Some(support);
            plan = policy.plan(&before, &env);
            self.rejected_growth += plan
                .decisions
                .iter()
                .filter(|d| {
                    matches!(
                        d.limit,
                        plants::Limit::Space | plants::Limit::Population | plants::Limit::Work
                    )
                })
                .count();
            if !plan.intents.is_empty() {
                break;
            }
        }
        // Both brains see the same pre-tick occupancy and stores. Moss
        // has first choice on its sparse cadence. Only the chosen intent
        // reaches admission, so a deferred proposal never spends anything.
        let mut simultaneous = false;
        let mut checks = 0;
        if allow_growth && let Some(policy) = env.moss.and_then(|m| m.policy.as_ref()) {
            let grass_target = env.target;
            env.target = Some(policy.support);
            let spread = policy.plan(&before, &env);
            checks = spread.decisions.len();
            if spread.intents.is_empty() {
                env.target = grass_target;
            } else {
                simultaneous = !plan.intents.is_empty();
                plan = spread;
            }
        }
        self.plants
            .tick(before.tick, false, 1, &plan.intents, &env)
            .expect("one bounded plant update");
        if let Some(m) = self.moss.as_mut() {
            m.report.neighbor_checks = checks;
            m.report.simultaneous += u64::from(simultaneous);
        }
        self.rejected_growth += self
            .plants
            .observe()
            .ledger
            .results
            .iter()
            .filter(|result| result.is_err())
            .count();
        let expired = self.cleanup.advance(&mut self.plants);
        self.retired += expired.len();
        for id in expired {
            self.poses.remove(&id);
            if let Some(m) = self.moss.as_mut() {
                m.anchors.remove(&id);
            }
            for clip in &mut self.clips {
                if clip.members[0] == id {
                    clip.clear_rest();
                }
                clip.members.retain(|&m| m != id);
            }
            self.clips.retain(|c| !c.members.is_empty());
        }
        self.refresh_poses(world);
    }
}
