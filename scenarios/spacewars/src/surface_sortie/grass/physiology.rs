//! A single physiology tick for every support and clipping. The selected
//! growth site is local to one support. Intake is always local to each tissue.
use super::*;

#[derive(Clone, Copy)]
struct Patch<'a> {
    world: &'a SpacewarsState,
    availability: [u16; 2],
    light: &'a Sunlight,
    habitat: &'a [HabitatSample],
    sites: Option<&'a climate::Sites<'a>>,
    grass_up: Option<[i32; 2]>,
    target: Option<Support>,
    moss: Option<&'a moss::HabitatState>,
}

// Follow the interpolated terrain just as the renderer does. Test both
// the center and the contact, including the diagonal feet of corner moss.
pub(super) fn exposed_point(
    world: &SpacewarsState,
    r: &RootUptake<'_>,
    cell: [i32; 2],
    up: [i32; 2],
) -> Option<Vec2> {
    let local = r.terrain.cell_center(CellCoord::new(cell[0], cell[1]));
    let center = projected_local(r, cell, up, local);
    let body = r.assembly.body();
    let point = r.world.body_point_to_world(body, center)?;
    if world.planetary_water.is_some() {
        let foot = r
            .world
            .body_point_to_world(body, center - vector(up) * 0.5)?;
        if world.is_point_submerged(point) || world.is_point_submerged(foot) {
            return None;
        }
    }
    Some(point)
}

impl Environment for Patch<'_> {
    fn exposure(&self, t: &Tissue) -> Exposure {
        let mut availability = self.availability;
        if let Some(site) = self.habitat.iter().find(|s| s.tissue == t.id) {
            availability[1] = availability[1].min(site.water);
        }
        Exposure {
            light: self.light.intensity(t.id),
            ..transfer::exposure(self.world, t, availability, self.moss)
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
            let habitat = Habitat(&r, Some(self.light));
            if role == Role::Moss {
                // Only a traced living parent can select a fragment. A
                // crop trims empty border cells, not the reachable surface.
                if size != plants::moss::TISSUE_SIZE
                    || r.assembly.plant_support() != target
                    || engine_rapier::moss::contact(r.terrain, r.geometry, cell)
                        != engine_rapier::root_uptake::ContactReason::Eligible
                    || !habitat.actor_clear(cell)
                {
                    return false;
                }
                let Some(anchor) = moss::surface(&r, cell) else {
                    return false;
                };
                let Some(point) = exposed_point(self.world, &r, cell, anchor.up) else {
                    return false;
                };
                return self
                    .sites
                    .as_ref()
                    .is_none_or(|s| s.can_spread(target, cell, point, Some(anchor)));
            }
            if !habitat.space_available(cell, role, size) {
                return false;
            }
            return match role {
                Role::Root | Role::Runner => self
                    .sites
                    .as_ref()
                    .is_none_or(|s| s.can_spread(target, cell, position(&r, cell), None)),
                Role::Shoot => self
                    .grass_up
                    .is_some_and(|up| exposed_point(self.world, &r, cell, up).is_some()),
                _ => true,
            };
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
        let point = m.position + vector(cell).rotate_radians(m.angle);
        let Some(up) = self.grass_up else {
            return false;
        };
        let foot = point - vector(up).rotate_radians(m.angle) * 0.5;
        !self.world.is_point_submerged(point)
            && !self.world.is_point_submerged(foot)
            && physics.current_cuboid_is_clear(
                point,
                m.angle,
                Vec2::splat(0.5),
                CollisionGroups::ALL,
                &[body.entity],
            )
    }
}

impl Bed {
    pub(in crate::surface_sortie) fn advance(
        &mut self,
        world: &mut SpacewarsState,
        dt: f32,
        planting: Option<&MatchPlanting>,
    ) {
        if !self.clips.is_empty() {
            let sources = terrain::loose::material_sources(world);
            let config = planetary_water::spacewars_gravity_config(world.config.delta_time());
            for clip in &mut self.clips {
                let reach = self
                    .moss
                    .as_ref()
                    .and_then(|m| m.anchors.get(&clip.members[0]))
                    .map_or(0., |a| a.reach());
                clip.advance(
                    &world.physics.world,
                    |id| field(world, id, [0; 2]),
                    &mut self.poses,
                    dt,
                    reach,
                    planting.is_some() && reach == 0.,
                    |p| engine_gravity::sample_acceleration(p, &sources, config),
                );
            }
        }
        self.refresh_poses(world);
        if let Some(setup) = planting {
            self.advance_contacts(world, setup, dt);
        }
        if !world.tick.is_multiple_of(TICKS_PER_SECOND) {
            return;
        }
        let mut traits = self.primary().traits.clone();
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
        let valid_light = !matches!(
            light.status,
            SunStatus::Capacity | SunStatus::InvalidGeometry
        );
        let sites =
            planting.map(|setup| climate::Sites::new(world, setup, &before, &self.poses, light));
        let claims = sites
            .as_ref()
            .map(|sites| sites.sample(self.moss.as_deref(), &mut self.habitat));
        let base = Patch {
            sites: sites.as_ref(),
            grass_up: None,
            habitat: &self.habitat,
            world,
            availability: self.availability,
            light,
            target: None,
            moss: self.moss.as_deref(),
        };
        let landing = |g: &Grass| {
            let target = field(world, g.support.body, self.availability).and_then(|r| {
                (r.assembly.plant_support() == g.support
                    && biological_up(world, &r, g.origin)? == g.up)
                    .then_some(g.support)
            });
            Patch {
                target,
                grass_up: Some(g.up),
                ..base
            }
        };
        let mut env = base;
        // A viable landing takes this second's one growth opportunity.
        // A dry or soaking seed leaves the turn to the rooted plants.
        let allow_growth =
            valid_light && !self.plants.grass_seed_ready_at(landing, self.support_limit);
        // A crossing can outlast the entire founding growth burst. Keep a
        // root and a blade free per delivery within the existing world cap.
        // A loose seed may still take root on the way over.
        let deliveries = before.grass_seeds.deliveries();
        let reserved =
            2 * deliveries + usize::from(deliveries != 0 && before.grass_seeds.pending.is_some());
        let free = before
            .config
            .max_tissues
            .saturating_sub(before.tissues.len());
        let seedlings: BTreeSet<_> = before
            .parents
            .keys()
            .copied()
            .filter(|id| {
                let mut members = before.tissues.iter().filter(|t| t.organism == *id);
                members
                    .next()
                    .is_some_and(|t| t.role == Role::Root && t.health > 0)
                    && members.next().is_none()
            })
            .collect();
        // Each policy already counts its own cells. Reserve the space
        // occupied by the other species on the same moving surface too.
        let limit = |support, policy, organism: Option<plants::OrganismId>| {
            if free <= reserved + seedlings.len()
                && !organism.is_some_and(|id| seedlings.contains(&id))
            {
                return 0;
            }
            let other = before
                .tissues
                .iter()
                .filter(|t| t.support == Some(support) && t.policy != policy)
                .count();
            MAX_TISSUES.min(self.support_limit.saturating_sub(other))
        };
        let mut plan = plants::Plan::default();
        let mut seen = BTreeSet::new();
        let roots: Vec<_> = before
            .tissues
            .iter()
            .filter(|t| t.health > 0 && t.role == Role::Root)
            .filter_map(|t| Some((t.support?, t.cell, t.organism)))
            .filter(|(s, _, organism)| seen.insert((s.body, *organism)))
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
            policy.traits.max_tissues = limit(support, plants::grass::POLICY, Some(organism));
            env.target = Some(support);
            env.grass_up = Some(policy.up);
            plan = policy.plan_for(organism, &before, &env);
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
        let mut moss_turn = false;
        let mut simultaneous = false;
        let mut checks = 0;
        if allow_growth
            && let Some(m) = env.moss
            && let Some(policy) = &m.policy
            && m.anchors.len() < policy.traits.max_tissues
            && before
                .tick
                .is_multiple_of(u64::from(policy.traits.growth_interval_ticks))
        {
            let grass_target = env.target;
            // Share the same population and four-neighbor limit even if
            // every surviving moss cell rides a different body.
            let mut seen = BTreeSet::new();
            let carriers: Vec<_> = before
                .tissues
                .iter()
                .filter(|t| t.role == Role::Moss && t.health > 0)
                .filter_map(|t| t.support)
                .filter(|s| {
                    seen.insert(s.body) && world.terrain.field(PhysicsId::new(s.body)).is_some()
                })
                .collect();
            let turn = before.tick / u64::from(policy.traits.growth_interval_ticks);
            for i in 0..carriers.len() {
                let mut local = policy.clone();
                local.support = carriers[(turn as usize + i) % carriers.len()];
                local.traits.max_tissues = limit(local.support, plants::moss::POLICY, None);
                env.target = Some(local.support);
                let spread = local.plan_with_light(&before, &env, |id| {
                    !m.anchors[&id].buried
                        && env.light.intensity(id) >= before.config.moss_light_threshold
                });
                checks += spread.decisions.len();
                if !spread.intents.is_empty() {
                    moss_turn = true;
                    simultaneous = !plan.intents.is_empty();
                    plan = spread;
                    break;
                }
                env.target = grass_target;
            }
        }
        if let Some(ground) = &mut self.recovery {
            // Keep the seed and sparse moss turns. Alternate ready clippings
            // with established grass while both want the one available slot.
            let ready = ground.policy.ready(&traits, before.tick / 2).filter(|_| {
                allow_growth
                    && !moss_turn
                    && (plan.intents.is_empty() || before.tick.is_multiple_of(2))
            });
            if let Some((_, site)) = ready {
                traits.max_tissues = limit(site.support, plants::grass::POLICY, None);
                env.target = Some(site.support);
                env.grass_up = Some(site.up);
                plan.intents.clear();
            }
            let groups = ground
                .policy
                .tick_on(
                    &mut self.plants,
                    &traits,
                    &plan.intents,
                    &env,
                    &ground.points,
                    ready.map(|(id, _)| id),
                )
                .expect("one bounded plant update");
            ground.attach(world, &mut self.clips, &self.poses, groups);
        } else {
            self.plants
                .tick(before.tick, false, 1, &plan.intents, &env)
                .expect("one bounded plant update");
        }
        if planting.is_some() {
            // Keep the original observation anchor even after a complete
            // excavation. Retire other policies with their last tissue.
            let anchor = *self.policies.first_key_value().unwrap().0;
            self.policies
                .retain(|id, _| *id == anchor || before.tissues.iter().any(|t| t.organism == *id));
            if let Some((id, grass)) =
                self.plants
                    .reproduce_grass_at(landing, self.support_limit, |t| {
                        let grass = self.policies.get(&t.organism)?.clone();
                        let wind = env
                            .sites
                            .as_ref()
                            .and_then(|s| s.air.as_ref())
                            .map_or(0., |air| crosswind(air, t.support, self.poses[&t.id]));
                        Some((grass, wind))
                    })
            {
                self.policies.insert(id, grass);
            }
        }
        if let Some(m) = self.moss.as_mut() {
            m.report.neighbor_checks = checks;
            m.report.simultaneous += u64::from(simultaneous);
        }
        let after = self.plants.observe();
        if let Some(head) = &before.grass_seeds.head
            && !after.tissues.iter().any(|t| t.id == head.shoot)
        {
            self.poses.remove(&head.shoot);
            self.retired += 1;
        }
        let ledger = after.ledger;
        if let Some(claims) = claims {
            claims.settle(world, &ledger);
        }
        self.rejected_growth += ledger
            .results
            .iter()
            .filter(|result| result.is_err())
            .count();
        let expired = self.cleanup.advance(&mut self.plants);
        self.retired += expired.len();
        for id in expired {
            self.poses.remove(&id);
            if let Some(ground) = &mut self.recovery {
                ground.remove(id);
            }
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
