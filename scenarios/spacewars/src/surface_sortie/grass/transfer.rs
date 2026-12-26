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
    let grain = world
        .loose_terrain()?
        .iter()
        .find(|g| g.id().value() == id)?;
    if grain.cell().material != SOIL.id {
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
    if t.health > 0
        && t.role == Role::Root
        && t.cell == [0, 0]
        && grain(world, support.body) == Some(support)
    {
        Exposure {
            dirt_contact: true,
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
        if surface {
            return Destination::Free;
        }
        return grain(world, id).map_or(Destination::Free, |s| Destination::Attached(s, offset));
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
    if offset != [0, 0]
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
                continue;
            }
            let (material, cell) = if t.role == Role::Moss {
                let anchor = self.moss.as_ref().unwrap().anchors[&t.id];
                (anchor.material, anchor.source(t.cell))
            } else {
                (SOIL.id, t.cell)
            };
            trace.0.push(Sample {
                tissue: t.id,
                body,
                material,
                local: local_position(world, s, cell),
                loose: world.terrain.field(body).is_none(),
            });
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
    ) {
        let trace = world.terrain.plant_transfers.take().unwrap();
        let mut stale = false;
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
                    self.moss.as_ref().unwrap().anchors[&t.id].up
                } else {
                    [t.cell[0] - anchor.cell[0], t.cell[1] - anchor.cell[1]]
                };
                return destination(world, sample, offset, t.role == Role::Moss);
            }
            if let Some(r) = field(world, support.body, [1000; 2]) {
                if r.assembly.plant_support() != support {
                    stale = true;
                } else if world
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
            if let Some(m) = self.moss.as_mut() {
                m.anchors.remove(&id);
            }
            self.crushed += 1;
            self.detached += 1;
        }
        for group in changes.released {
            self.detached += group.len();
            self.clips.push(Clipping::new(group));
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
                m.anchors
                    .entry(t.id)
                    .or_insert_with(|| {
                        let r = field(world, s.body, self.availability).unwrap();
                        moss::anchor(&r, t.cell).expect("just admitted on a natural surface")
                    })
                    .up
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
            // An interpolated planet's actual rim can pass through either
            // half of a cell. Light, hits and drawing share this same foot.
            let local = if matches!(t.role, Role::Shoot | Role::Moss)
                && let Some(r) = field(world, s.body, self.availability)
                && let Some((foot, _)) = r.geometry.project_source_surface(
                    r.terrain,
                    CellCoord::new(t.cell[0] - up[0], t.cell[1] - up[1]),
                    local - vector(up) * 0.5,
                    vector(up),
                ) {
                foot + vector(up) * 0.5
            } else {
                local
            };
            let position = motion.position + local.rotate_radians(motion.angle);
            self.poses.insert(
                t.id,
                Pose {
                    position,
                    up: vector(up).normalized().rotate_radians(motion.angle),
                    velocity: physics.velocity_at_point(body, position).unwrap(),
                    spin: motion.angular_velocity,
                },
            );
        }
    }
}
