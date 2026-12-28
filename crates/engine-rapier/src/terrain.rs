//! Chunk geometry binding. Terrain remains scenario-owned; this adapter only
//! replaces derived shapes in the canonical mechanics world.

use engine_core::Vec2;
use engine_terrain::{
    ChunkGeometry, ChunkId, DetachedTerrain, SolidPolygon, SolidRect, Terrain, TerrainGeometry,
    TerrainSurface,
};

use crate::world::{
    BodyId, BodyMotion, BodyRole, BodySpec, ColliderId, ColliderMassProperties, ColliderRole,
    ColliderShape, ColliderSpec, CollisionGroups, CompoundChild, PhysicsId, PhysicsWorld,
};
use std::sync::Arc;

pub mod bending;
pub mod cutter;
pub mod fines;
mod grain;
pub mod pulse;
pub use grain::{GrainRotation, GrainSeed, GrainShape, TerrainGrain};
mod loose;
pub use loose::{
    CohesionConfig, CohesionDiagnostics, DepositCommit, DirtStrength, ImpactFractureConfig,
    ImpactFractureDiagnostics, Landing, LooseTerrain, LooseTerrainConfig, MaterialEdit,
    MaterialQuantity, PackingAttempt, PackingGrain, PackingInspection, PackingObstacle,
    PackingPatch, PackingSnapshot, PreparedRelease, RadialImpulse, ReleaseCapacity, ReleaseCommit,
    ReleaseError, RockBatch, RockCollision, RockFace, RockPinch, SettlingDiagnostics, SettlingWork,
    SlumpCommit, SlumpingConfig, SlumpingDiagnostics, TerrainBodyMut,
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TerrainColliders {
    Separate,
    #[default]
    ChunkCompound,
}

#[derive(Debug, Clone, Copy)]
pub struct TerrainSpec {
    pub surface: TerrainSurface,
    pub colliders: TerrainColliders,
    /// Reserve one consecutive role per chunk; other roles may hold sensors.
    pub first_chunk_role: u32,
    pub friction: f32,
    pub restitution: f32,
    pub collision_groups: CollisionGroups,
    pub collect_events: bool,
}

impl Default for TerrainSpec {
    fn default() -> Self {
        Self {
            surface: TerrainSurface::Blocks,
            colliders: TerrainColliders::default(),
            first_chunk_role: 1000,
            friction: 0.9,
            restitution: 0.0,
            collision_groups: CollisionGroups::ALL,
            collect_events: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct TerrainAssembly {
    body: BodyId,
    incarnation: (u32, u32),
    spec: TerrainSpec,
    revisions: Vec<Option<u64>>,
    // Unchanged terrain needs no geometry allocation when forking a world.
    // The first collider rebuild detaches this cache from other branches.
    shapes: Arc<Vec<(Vec<SolidRect>, Vec<SolidPolygon>)>>,
}

impl TerrainAssembly {
    pub fn insert(
        world: &mut PhysicsWorld,
        id: PhysicsId,
        body_spec: BodySpec,
        terrain: &Terrain,
        geometry: &TerrainGeometry,
        spec: TerrainSpec,
    ) -> Option<Self> {
        spec.first_chunk_role
            .checked_add(terrain.chunk_count() as u32)?;
        if !spec.friction.is_finite()
            || spec.friction < 0.0
            || !spec.restitution.is_finite()
            || !(0.0..=1.0).contains(&spec.restitution)
        {
            return None;
        }
        let body = BodyId::new(id, BodyRole::PRIMARY);
        // An assembly exclusively owns its entity; this makes failed insertion
        // cleanup safe without touching preexisting bodies or sensors.
        if world.contains_entity(id) || !world.insert_body(body, body_spec, &[]) {
            return None;
        }
        let mut assembly = Self {
            body,
            incarnation: world.body_handle(body)?.into_raw_parts(),
            spec,
            revisions: vec![None; terrain.chunk_count()],
            shapes: Arc::new(vec![(Vec::new(), Vec::new()); terrain.chunk_count()]),
        };
        if assembly.synchronize(world, terrain, geometry).is_none() {
            world.remove_entity(id);
            return None;
        }
        // BodySpec velocities describe the completed body's center of mass.
        world.set_velocity(
            body,
            body_spec.linear_velocity,
            body_spec.angular_velocity,
            true,
        );
        Some(assembly)
    }

    /// Plant attachment identity for this exact canonical body incarnation.
    pub fn plant_support(&self) -> engine_core::plants::Support {
        engine_core::plants::Support {
            body: self.body.entity.value(),
            generation: (u64::from(self.incarnation.0) << 32) | u64::from(self.incarnation.1),
        }
    }

    pub(crate) fn plant_current(
        &self,
        world: &PhysicsWorld,
        terrain: &Terrain,
        geometry: &TerrainGeometry,
    ) -> bool {
        world.body_handle(self.body).map(|h| h.into_raw_parts()) == Some(self.incarnation)
            && geometry.is_current(terrain)
            && geometry.surface() == self.spec.surface
            && self
                .revisions
                .iter()
                .zip(geometry.chunks())
                .all(|(r, c)| *r == Some(c.generation))
    }

    pub fn body(&self) -> BodyId {
        self.body
    }

    /// Expected physical identities, independent of the number of child shapes.
    pub fn chunk_collider_ids(&self, chunk: &ChunkGeometry) -> impl Iterator<Item = ColliderId> {
        let count = match self.spec.colliders {
            TerrainColliders::Separate => chunk.shape_count(),
            TerrainColliders::ChunkCompound => usize::from(chunk.shape_count() > 0),
        };
        let body = self.body;
        let role = ColliderRole::new(self.spec.first_chunk_role + chunk.id.0);
        (0..count).map(move |part| ColliderId::new(body.entity, role, part as u16))
    }

    /// Change only the material of existing solid cells. A compound has one
    /// collider per occupied chunk and uniform physical properties. Even if
    /// a new color splits a rectangle, its solid volume and mass are unchanged.
    /// Keep solver contacts and handles, including those of resting machines.
    pub fn replace_compound_material(
        &mut self,
        world: &PhysicsWorld,
        terrain: &mut Terrain,
        geometry: &mut TerrainGeometry,
        cells: &[engine_terrain::CellCoord],
        material: engine_terrain::MaterialId,
    ) -> Result<usize, engine_terrain::TerrainError> {
        if self.spec.colliders != TerrainColliders::ChunkCompound
            || !self.plant_current(world, terrain, geometry)
        {
            return Err(engine_terrain::TerrainError(
                "expected a current compound terrain",
            ));
        }
        let changed = terrain.replace_material(cells, material)?;
        for id in geometry.refresh(terrain) {
            let index = id.0 as usize;
            let chunk = &geometry.chunks()[index];
            self.record_chunk(chunk);
        }
        Ok(changed)
    }

    fn record_chunk(&mut self, chunk: &ChunkGeometry) {
        let index = chunk.id.0 as usize;
        self.revisions[index] = Some(chunk.generation);
        let shapes = &mut Arc::make_mut(&mut self.shapes)[index];
        shapes.0.clone_from(&chunk.rectangles);
        shapes.1.clone_from(&chunk.polygons);
    }

    /// Reconcile only changed chunks. An empty chunk removes its previous shapes.
    /// The geometry cache must have been refreshed from this terrain first.
    pub fn synchronize(
        &mut self,
        world: &mut PhysicsWorld,
        terrain: &Terrain,
        geometry: &TerrainGeometry,
    ) -> Option<usize> {
        let _span = crate::profile::span("collider_sync");
        if !world.contains_body(self.body)
            || self.revisions.len() != terrain.chunk_count()
            || geometry.chunks().len() != terrain.chunk_count()
            || !geometry.is_current(terrain)
            || geometry.surface() != self.spec.surface
        {
            return None;
        }
        let motion = world.motion(self.body)?;
        let old_center = world.center_of_mass(self.body)?;
        let mut dirty_indices = Vec::new();
        for chunk in geometry.chunks() {
            let index = chunk.id.0 as usize;
            if self.revisions[index] == Some(chunk.generation) {
                continue;
            }
            // Durability is material state, not a collider change. Keep existing
            // handles and solver contacts when the derived shapes are unchanged.
            if self.shapes[index].0 == chunk.rectangles && self.shapes[index].1 == chunk.polygons {
                self.revisions[index] = Some(chunk.generation);
                continue;
            }
            dirty_indices.push(index);
        }

        let collect_events = world.collects_events();
        let build_chunk_colliders = |chunk: &ChunkGeometry| {
            let role = ColliderRole::new(self.spec.first_chunk_role + chunk.id.0);
            let mut colliders: Vec<_> = chunk
                .rectangles
                .iter()
                .enumerate()
                .map(|(part, rect)| {
                    let half = rect.half_extents(terrain);
                    let mut collider = ColliderSpec::cuboid(
                        ColliderId::new(self.body.entity, role, part as u16),
                        half.x,
                        half.y,
                    );
                    collider.local_position = rect.local_center(terrain);
                    collider.friction = self.spec.friction;
                    collider.restitution = self.spec.restitution;
                    collider.collision_groups = self.spec.collision_groups;
                    collider.solver_groups = self.spec.collision_groups;
                    collider.collect_events = self.spec.collect_events;
                    collider
                })
                .collect();
            for polygon in &chunk.polygons {
                let mut collider = ColliderSpec::convex_polygon(
                    ColliderId::new(self.body.entity, role, u16::try_from(colliders.len()).ok()?),
                    polygon.vertices.clone(),
                );
                collider.friction = self.spec.friction;
                collider.restitution = self.spec.restitution;
                collider.collision_groups = self.spec.collision_groups;
                collider.solver_groups = self.spec.collision_groups;
                collider.collect_events = self.spec.collect_events;
                collider.density = 0.0;
                if polygon.owns_cell {
                    let area = terrain.cell_size().powi(2);
                    collider.mass_properties = Some(ColliderMassProperties {
                        center: terrain.cell_center(polygon.source),
                        mass: area,
                        inertia: area * area / 6.0,
                    });
                }
                colliders.push(collider);
            }
            if self.spec.colliders == TerrainColliders::ChunkCompound && colliders.len() > 1 {
                let mut compound = colliders[0].clone();
                let mass = chunk_mass(terrain, chunk);
                compound.local_position = mass.center;
                compound.local_angle = 0.0;
                compound.density = 0.0;
                compound.mass_properties = Some(ColliderMassProperties {
                    center: Vec2::ZERO,
                    ..mass
                });
                compound.shape = ColliderShape::Compound {
                    children: colliders
                        .into_iter()
                        .map(|mut c| {
                            // Keep GJK's small convex shapes near their own
                            // origins instead of subtracting planet-sized
                            // coordinates when resolving thin surface patches.
                            if let ColliderShape::ConvexPolygon { vertices } = &mut c.shape {
                                let center =
                                    vertices.iter().copied().fold(Vec2::ZERO, |a, b| a + b)
                                        / vertices.len() as f32;
                                for vertex in vertices {
                                    *vertex -= center;
                                }
                                c.local_position += center.rotate_radians(c.local_angle);
                            }
                            CompoundChild {
                                shape: c.shape,
                                position: c.local_position - mass.center,
                                angle: c.local_angle,
                            }
                        })
                        .collect(),
                };
                colliders = vec![compound];
            }
            let builders = PhysicsWorld::build_role_colliders(
                self.body.entity,
                role,
                &colliders,
                collect_events,
            )?;
            Some((role, builders))
        };

        let chunks = geometry.chunks();
        let built: Vec<_> = if dirty_indices.len() >= 2 && engine_core::parallel::enabled() {
            let mid = dirty_indices.len() / 2;
            let (left_idx, right_idx) = dirty_indices.split_at(mid);
            let (mut left, right) = engine_core::parallel::join(
                || {
                    left_idx
                        .iter()
                        .map(|&index| (index, build_chunk_colliders(&chunks[index])))
                        .collect::<Vec<_>>()
                },
                || {
                    right_idx
                        .iter()
                        .map(|&index| (index, build_chunk_colliders(&chunks[index])))
                        .collect::<Vec<_>>()
                },
            );
            left.extend(right);
            left
        } else {
            dirty_indices
                .iter()
                .map(|&index| (index, build_chunk_colliders(&chunks[index])))
                .collect()
        };

        let mut rebuilt = 0;
        for (index, built_chunk) in built {
            let (role, builders) = built_chunk?;
            let chunk = &chunks[index];
            if !world.replace_built_colliders(self.body, role, builders) {
                return None;
            }
            self.record_chunk(chunk);
            rebuilt += 1;
        }
        if rebuilt > 0 {
            world.refresh_mass_properties(self.body);
            let offset = world.center_of_mass(self.body)? - old_center;
            // A cut carries away its share of momentum. Preserve the velocity
            // of every surviving point when the body's center of mass changes.
            let velocity = motion.linear_velocity
                + engine_core::Vec2::new(-offset.y, offset.x) * motion.angular_velocity;
            world.set_velocity(self.body, velocity, motion.angular_velocity, true);
        }
        Some(rebuilt)
    }
}

fn chunk_mass(terrain: &Terrain, chunk: &ChunkGeometry) -> ColliderMassProperties {
    let cell_area = f64::from(terrain.cell_size()).powi(2);
    let parts = || {
        chunk
            .rectangles
            .iter()
            .map(|rect| {
                let half = rect.half_extents(terrain);
                let mass = f64::from(rect.width) * f64::from(rect.height) * cell_area;
                (
                    rect.local_center(terrain),
                    mass,
                    mass * (f64::from(half.x).powi(2) + f64::from(half.y).powi(2)) / 3.0,
                )
            })
            .chain(chunk.polygons.iter().filter(|p| p.owns_cell).map(|p| {
                (
                    terrain.cell_center(p.source),
                    cell_area,
                    cell_area * cell_area / 6.0,
                )
            }))
    };
    let (mass, x, y) = parts().fold((0.0, 0.0, 0.0), |(mass, x, y), (p, m, _)| {
        (mass + m, x + f64::from(p.x) * m, y + f64::from(p.y) * m)
    });
    let center = Vec2::new((x / mass) as f32, (y / mass) as f32);
    let inertia = parts()
        .map(|(p, m, i)| {
            i + m
                * ((f64::from(p.x) - f64::from(center.x)).powi(2)
                    + (f64::from(p.y) - f64::from(center.y)).powi(2))
        })
        .sum::<f64>();
    ColliderMassProperties {
        center,
        mass: mass as f32,
        inertia: inertia as f32,
    }
}

/// Scenario-owned detached material and its derived caches. Both labs and game
/// scenarios use this path so a split preserves the same point velocities, mass,
/// cropped coordinates, and CCD behavior.
#[derive(Debug, Clone)]
pub struct TerrainFragment {
    pub id: PhysicsId,
    pub terrain: Terrain,
    pub geometry: TerrainGeometry,
    pub assembly: TerrainAssembly,
    pub hash: u64,
    pub edited_chunks: Vec<ChunkId>,
}

impl TerrainFragment {
    pub fn id(&self) -> PhysicsId {
        self.id
    }
    pub fn terrain(&self) -> &Terrain {
        &self.terrain
    }

    pub fn insert(
        world: &mut PhysicsWorld,
        id: PhysicsId,
        detached: DetachedTerrain,
        parent: BodyMotion,
        parent_center: Vec2,
        spec: TerrainSpec,
    ) -> Option<Self> {
        let terrain = detached.terrain;
        let geometry = TerrainGeometry::with_surface(&terrain, spec.surface);
        let assembly = TerrainAssembly::insert(
            world,
            id,
            BodySpec {
                position: parent.position + detached.parent_offset.rotate_radians(parent.angle),
                angle: parent.angle,
                ccd_enabled: true,
                ..BodySpec::default()
            },
            &terrain,
            &geometry,
            spec,
        )?;
        let offset = world.center_of_mass(assembly.body())? - parent_center;
        let velocity =
            parent.linear_velocity + Vec2::new(-offset.y, offset.x) * parent.angular_velocity;
        world.set_velocity(assembly.body(), velocity, parent.angular_velocity, true);
        Some(Self {
            id,
            hash: terrain.hash(),
            terrain,
            geometry,
            assembly,
            edited_chunks: Vec::new(),
        })
    }
}

#[cfg(test)]
mod tests;
