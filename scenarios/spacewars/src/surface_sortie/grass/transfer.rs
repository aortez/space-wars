//! Trace living material across Spacewars' existing, single edit boundary.
use super::*;
use engine_core::plants::grass::transfer::Destination;
use engine_rapier::grass::transfer::{Sample, Transfers, body_support};

pub(super) fn field(
    world: &SpacewarsState,
    body: u64,
    availability: [u16; 2],
) -> Option<RootUptake<'_>> {
    let (assembly, terrain, geometry) = if let Some(f) = world.terrain.fragments.get(&body) {
        (&f.assembly, &f.terrain, &f.geometry)
    } else {
        let p = world
            .terrain
            .planets
            .get(&physics::planet_index(PhysicsId::new(body))?)?;
        (&p.assembly, &p.field, &p.geometry)
    };
    Some(RootUptake {
        world: &world.physics.world,
        assembly,
        terrain,
        geometry,
        dirt: SOIL.id,
        rates: [1000; 2],
        availability,
        tick_ms: 1000,
    })
}

pub(super) fn grain(world: &SpacewarsState, id: u64) -> Option<Support> {
    grain_of(world, id, SOIL.id)
}

fn grain_of(world: &SpacewarsState, id: u64, material: MaterialId) -> Option<Support> {
    let grain = world
        .loose_terrain()?
        .iter()
        .find(|g| g.id().value() == id)?;
    if grain.cell().material != material {
        return None;
    }
    body_support(&world.physics.world, grain.body())
}

pub(super) fn local_position(world: &SpacewarsState, support: Support, cell: [i32; 2]) -> Vec2 {
    world
        .terrain
        .field(PhysicsId::new(support.body))
        .map_or_else(
            || vector(cell),
            |f| f.cell_center(CellCoord::new(cell[0], cell[1])),
        )
}

pub(super) fn exposure(
    world: &SpacewarsState,
    t: &Tissue,
    availability: [u16; 2],
    moss: Option<&moss::HabitatState>,
) -> Exposure {
    let Some(support) = t.support else {
        return Exposure::default();
    };
    if let Some(r) = field(world, support.body, availability) {
        if t.role == Role::Moss {
            let Some(anchor) = moss.and_then(|m| m.anchors.get(&t.id)) else {
                return Exposure::default();
            };
            if moss::material(&r, anchor.source(t.cell)) != Some(anchor.material) {
                return Exposure::default();
            }
        }
        return r.exposure(t);
    }
    // A loose proxy owns exactly its one released cell. It can sustain
    // an existing surface, never admit a new patch or multiply supply.
    let contact = match t.role {
        Role::Root if t.cell == [0, 0] => grain(world, support.body),
        Role::Moss => moss
            .and_then(|m| m.anchors.get(&t.id))
            .filter(|a| a.source(t.cell) == [0, 0])
            .and_then(|a| grain_of(world, support.body, a.material)),
        _ => None,
    };
    if t.health > 0 && contact == Some(support) {
        Exposure {
            dirt_contact: t.role == Role::Root,
            surface_contact: t.role == Role::Moss,
            nutrients: availability[0],
            water: availability[1],
            ..Default::default()
        }
    } else {
        Exposure::default()
    }
}

fn destination(
    world: &SpacewarsState,
    sample: &Sample,
    offset: [i32; 2],
    surface: bool,
) -> Destination {
    let id = sample.body.value();
    if sample.loose {
        return grain_of(world, id, sample.material)
            .map_or(Destination::Free, |s| Destination::Attached(s, offset));
    }
    let Some(r) = field(world, id, [1000; 2]) else {
        return Destination::Free;
    };
    let Some(base) = r.terrain.local_to_cell(sample.local) else {
        return Destination::Free;
    };
    let cell = [base.x + offset[0], base.y + offset[1]];
    let survives = if surface {
        moss::material(&r, [base.x, base.y]) == Some(sample.material)
    } else {
        r.soil([base.x, base.y]).is_some()
    };
    if !survives {
        return Destination::Free;
    }
    if !surface
        && offset != [0, 0]
        && r.geometry
            .source_cell(
                r.terrain,
                r.terrain.cell_center(CellCoord::new(cell[0], cell[1])),
            )
            .is_some()
    {
        return Destination::Crushed;
    }
    Destination::Attached(r.assembly.plant_support(), cell)
}

impl Bed {
    pub(in crate::surface_sortie) fn track(
        &mut self,
        world: &mut SpacewarsState,
    ) -> plants::Observation {
        #[cfg(feature = "plant-qualification")]
        let start = std::time::Instant::now();
        let o = self.plants.observe();
        let mut trace = Transfers::default();
        if let Some(pool) = world.terrain.loose.as_mut() {
            pool.track_release_origins(true);
        }
        for t in &o.tissues {
            let Some(s) = t.support else { continue };
            if t.role == Role::Shoot {
                continue;
            }
            let body = PhysicsId::new(s.body);
            if body_support(&world.physics.world, physics::primary_body(body)) != Some(s) {
                let rebuilt = physics::planet_index(body)
                    .and_then(|i| world.terrain.planets.get(&i))
                    .is_some_and(|p| p.rebuilt_from == Some(s));
                if t.role != Role::Moss || !rebuilt {
                    continue;
                }
            }
            let (material, cell) = if t.role == Role::Moss {
                let anchor = self.moss.as_ref().unwrap().anchors[&t.id];
                (anchor.material, anchor.source(t.cell))
            } else {
                (SOIL.id, t.cell)
            };
            trace.0.push(Sample {
                tissue: t.id,
                tip: false,
                body,
                material,
                local: local_position(world, s, cell),
                loose: world.terrain.field(body).is_none(),
            });
        }
        if let Some(ground) = &self.recovery {
            ground.trace(world, &mut trace);
        }
        // Identical reinstalls before this boundary share one origin.
        // The next boundary starts with the newly reconciled handles.
        if self.moss.is_some() {
            for p in world.terrain.planets.values_mut() {
                p.rebuilt_from = None;
            }
        }
        world.terrain.plant_transfers = Some(trace);
        #[cfg(feature = "plant-qualification")]
        self.profile.begin(start.elapsed());
        o
    }

    pub(in crate::surface_sortie) fn reconcile(
        &mut self,
        world: &mut SpacewarsState,
        before: plants::Observation,
        planting: Option<&MatchPlanting>,
    ) {
        let trace = world.terrain.plant_transfers.take().unwrap();
        if let Some(ground) = &mut self.recovery {
            ground.reconcile(world, &trace, &mut self.clips);
        }
        let mut stale = false;
        let mut arrivals = BTreeSet::new();
        let changes = self.plants.transfer_ground_plants(|t| {
            let support = t.support.unwrap();
            let body = PhysicsId::new(support.body);
            // A blade occupies air and rides its parent cell even if that
            // cell is now the last row of a tightly cropped fragment.
            let anchor = if t.role == Role::Shoot {
                before
                    .connections
                    .iter()
                    .find(|(_, b)| *b == t.id)
                    .and_then(|(a, _)| before.tissues.iter().find(|p| p.id == *a))
            } else {
                Some(t)
            };
            let Some(anchor) = anchor else {
                return Destination::Free;
            };
            if let Some(sample) = trace.0.iter().find(|m| m.tissue == anchor.id) {
                let offset = if t.role == Role::Moss {
                    let a = self.moss.as_mut().unwrap().anchors.get_mut(&t.id).unwrap();
                    if !sample.loose
                        && sample.body != body
                        && a.loose
                        && let Some(pose) = world
                            .physics
                            .world
                            .motion(physics::primary_body(sample.body))
                    {
                        a.pack(self.poses[&t.id].up.rotate_radians(-pose.angle));
                    }
                    a.up
                } else {
                    [t.cell[0] - anchor.cell[0], t.cell[1] - anchor.cell[1]]
                };
                let next = destination(world, sample, offset, t.role == Role::Moss);
                // A grain can pack beside an occupied cushion, or two can
                // arrive together. Terrain has already committed. Preserve
                // the resident and release the newcomer without replanting.
                if self.moss.is_some()
                    && !sample.loose
                    && sample.body != body
                    && let Destination::Attached(to, cell) = next
                    && (before
                        .tissues
                        .iter()
                        .any(|other| other.support == Some(to) && other.cell == cell)
                        || !arrivals.insert((to.body, cell)))
                {
                    return Destination::Free;
                }
                return next;
            }
            if let Some(r) = field(world, support.body, [1000; 2]) {
                if r.assembly.plant_support() != support {
                    stale = true;
                } else if t.role != Role::Moss
                    && world
                        .terrain
                        .field(body)
                        .and_then(|f| f.cell(CellCoord::new(t.cell[0], t.cell[1])))
                        .is_some_and(|c| c.material != MaterialId::VOID)
                {
                    return Destination::Crushed;
                }
            }
            Destination::Free
        });
        self.stale_support += u64::from(stale);
        self.severed += changes.severed;
        for (sum, lost) in self.crush_loss.iter_mut().zip(changes.lost) {
            *sum += lost;
        }
        for id in changes.crushed {
            self.poses.remove(&id);
            if let Some(ground) = &mut self.recovery {
                ground.remove(id);
            }
            if let Some(m) = self.moss.as_mut() {
                m.anchors.remove(&id);
            }
            self.crushed += 1;
            self.detached += 1;
        }
        let mut air = None;
        for group in changes.released {
            if let (Some(ground), Some(setup)) = (&mut self.recovery, planting) {
                for &id in &group {
                    ground.remove(id);
                    if let Some(t) = before
                        .tissues
                        .iter()
                        .find(|t| t.id == id && t.role == Role::Root)
                    {
                        let mut rates = self.availability;
                        let lit = self.habitat.iter().any(|s| s.tissue == id && s.sunlit);
                        rates[1] = rates[1].min(climate::ambient_water(
                            world,
                            air.get_or_insert_with(|| world.atmosphere_field(0.).ok())
                                .as_ref(),
                            setup,
                            t.support.unwrap(),
                            self.poses[&id].position,
                            lit,
                        ));
                        ground.policy.release(t, rates);
                    }
                }
            }
            self.detached += group.len();
            let frame = self.recovery.as_ref().and_then(|_| {
                let t = before.tissues.iter().find(|t| t.id == group[0])?;
                let s = t.support.filter(|_| t.policy == plants::grass::POLICY)?;
                let body = physics::primary_body(PhysicsId::new(s.body));
                Some((
                    s,
                    world
                        .physics
                        .world
                        .world_point_to_body(body, self.poses[&t.id].position)?,
                ))
            });
            self.clips.push(Clipping::new(group, frame));
        }
        debug_assert!(self.clips.len() <= before.config.max_tissues);
    }

    pub(super) fn refresh_poses(&mut self, world: &SpacewarsState) {
        let physics = &world.physics.world;
        let o = self.plants.observe();
        for t in &o.tissues {
            let Some(s) = t.support else { continue };
            let body = physics::primary_body(PhysicsId::new(s.body));
            let local = local_position(world, s, t.cell);
            let motion = physics.motion(body).expect("reconciled grass support");
            // A new shoot can grow on a different face after a fragment
            // rolls. Its own parent link records that local direction.
            let up = if t.role == Role::Moss {
                let m = self.moss.as_mut().unwrap();
                let ground = field(world, s.body, self.availability);
                let a = m.anchors.entry(t.id).or_insert_with(|| {
                    moss::surface(ground.as_ref().unwrap(), t.cell)
                        .expect("just admitted on a natural surface")
                });
                a.loose = ground.is_none();
                a.buried =
                    ground.is_some_and(|r| r.geometry.source_cell(r.terrain, local).is_some());
                a.up
            } else if t.role == Role::Shoot {
                o.connections
                    .iter()
                    .find(|(_, b)| *b == t.id)
                    .and_then(|(a, _)| o.tissues.iter().find(|p| p.id == *a))
                    .map(|p| [t.cell[0] - p.cell[0], t.cell[1] - p.cell[1]])
                    .unwrap_or(self.policies[&t.organism].up)
            } else {
                self.policies[&t.organism].up
            };
            let local = if matches!(t.role, Role::Shoot | Role::Moss)
                && let Some(r) = field(world, s.body, self.availability)
            {
                projected_local(&r, t.cell, up, local)
            } else {
                local
            };
            let (local, up) = self
                .recovery
                .as_ref()
                .and_then(|ground| ground.offsets.get(&t.id))
                .map_or((local, vector(up).normalized()), |&(offset, direction)| {
                    (local_position(world, s, t.cell) + offset, direction)
                });
            let position = motion.position + local.rotate_radians(motion.angle);
            self.poses.insert(
                t.id,
                Pose {
                    position,
                    up: up.rotate_radians(motion.angle),
                    velocity: physics.velocity_at_point(body, position).unwrap(),
                    spin: motion.angular_velocity,
                },
            );
        }
    }
}
