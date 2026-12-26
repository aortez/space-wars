//! Shared material-release lifecycle. Owns loose samples and their body handles;
//! borrows the caller's terrain and canonical world, and never steps a solver.
use super::*;
use engine_terrain::{DetachedCell, MaterialId, TerrainEdit, TerrainError};
use std::collections::BTreeMap;

mod deposition;
pub use deposition::{
    DepositCommit, PackingAttempt, PackingGrain, PackingInspection, PackingObstacle, PackingPatch,
    PackingSnapshot, SettlingDiagnostics, SettlingWork,
};
mod slumping;
pub use slumping::{SlumpCommit, SlumpingConfig, SlumpingDiagnostics};
mod cohesion;
pub use cohesion::{CohesionConfig, CohesionDiagnostics};
mod impact;
pub use impact::{
    ImpactFractureConfig, ImpactFractureDiagnostics, Landing, RockBatch, RockCollision, RockFace,
    RockPinch,
};
mod preset;
pub use preset::DirtStrength;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LooseTerrainConfig {
    pub max_grains: usize,
    pub shape: GrainShape,
    pub friction: f32,
    pub restitution: f32,
    /// Optional local surface-yield prototype. Undisturbed terrain is retained.
    pub slumping: Option<SlumpingConfig>,
    /// Optional failure of short, still-connected overhangs near edits.
    pub cohesion: Option<CohesionConfig>,
    /// Optional local chipping of dynamic clumps after a hard collision.
    pub impact_fracture: Option<ImpactFractureConfig>,
}

impl Default for LooseTerrainConfig {
    fn default() -> Self {
        Self {
            max_grains: 192,
            shape: GrainShape::Round,
            friction: 0.6,
            restitution: 0.0,
            slumping: None,
            cohesion: None,
            impact_fracture: None,
        }
    }
}

/// An unpublished field edit. Preparing cannot change the source or its world.
#[derive(Debug, Clone)]
pub struct PreparedRelease {
    source: Terrain,
    terrain: Terrain,
    grains: Vec<DetachedCell>,
    detached: Vec<DetachedTerrain>,
    changed_cells: u64,
    discarded_cells: u64,
}

/// Whether departing cells become physical material or leave the simulation
/// (for example, mining). Ordering is retained until the field is split.
#[derive(Debug, Clone, Copy)]
pub enum MaterialEdit {
    Release(TerrainEdit),
    Discard(TerrainEdit),
}

impl PreparedRelease {
    pub fn new(source: &Terrain, edits: &[TerrainEdit]) -> Result<Self, TerrainError> {
        Self::from_edits(source, edits.iter().copied().map(MaterialEdit::Release))
    }

    pub fn from_edits(
        source: &Terrain,
        edits: impl IntoIterator<Item = MaterialEdit>,
    ) -> Result<Self, TerrainError> {
        let _span = crate::profile::span("release_prepare");
        let mut terrain = source.clone();
        let mut grains = Vec::new();
        let mut changed_cells = 0;
        let mut discarded_cells = 0;
        for edit in edits {
            let result = match edit {
                MaterialEdit::Release(edit) => {
                    let result = terrain.apply_releasing(edit)?;
                    grains.extend(result.cells);
                    result.edit
                }
                MaterialEdit::Discard(edit) => {
                    let result = terrain.apply(edit)?;
                    discarded_cells += result
                        .removed
                        .iter()
                        .map(|m| u64::from(m.cells))
                        .sum::<u64>();
                    result
                }
            };
            changed_cells += u64::from(result.changed_cells);
        }
        let detached = if grains.is_empty() && discarded_cells == 0 {
            Vec::new()
        } else {
            terrain.detach_disconnected()?
        };
        Ok(Self {
            source: source.clone(),
            terrain,
            grains,
            detached,
            changed_cells,
            discarded_cells,
        })
    }
    /// Transfer each group of cells into its own cropped bodies. The original
    /// field retains its coordinates and its largest remaining island. The
    /// caller can join the bodies along the new faces before the next step.
    /// As with a normal cut, no cells or bodies change until commit.
    pub fn partition(
        source: &Terrain,
        groups: impl IntoIterator<Item = Vec<engine_terrain::CellCoord>>,
    ) -> Result<Self, TerrainError> {
        let mut terrain = source.clone();
        let mut detached = Vec::new();
        for coordinates in groups {
            detached.extend(terrain.extract_cells(&coordinates)?);
        }
        detached.extend(terrain.detach_disconnected()?);
        let changed_cells = detached
            .iter()
            .map(|p| {
                p.terrain
                    .cells()
                    .iter()
                    .filter(|c| c.material != MaterialId::VOID)
                    .count() as u64
            })
            .sum();
        Ok(Self {
            source: source.clone(),
            terrain,
            grains: Vec::new(),
            detached,
            changed_cells,
            discarded_cells: 0,
        })
    }

    /// Split newly disconnected islands along pre-existing joints. Group
    /// keys refer to the source grid, before either crop. Adjoining cells
    /// sharing a key stay together. No bodies are published before commit.
    pub fn split_detached<K: Ord>(
        mut self,
        mut key: impl FnMut(engine_terrain::CellCoord) -> K,
    ) -> Result<Self, TerrainError> {
        use engine_terrain::CellCoord;
        let mut pieces = Vec::new();
        for mut island in self.detached {
            let mut groups = BTreeMap::<K, Vec<CellCoord>>::new();
            let field = &island.terrain;
            for (i, cell) in field.cells().iter().enumerate() {
                if cell.material == MaterialId::VOID {
                    continue;
                }
                let w = field.width() as usize;
                let at = CellCoord::new((i % w) as i32, (i / w) as i32);
                let source = self
                    .source
                    .local_to_cell(island.parent_offset + field.cell_center(at))
                    .ok_or(TerrainError("crop outside source"))?;
                groups.entry(key(source)).or_default().push(at);
            }
            if groups.len() <= 1 {
                pieces.push(island);
                continue;
            }
            for group in groups.into_values() {
                for mut piece in island.terrain.extract_cells(&group)? {
                    piece.parent_offset += island.parent_offset;
                    pieces.push(piece);
                }
            }
        }
        self.detached = pieces;
        Ok(self)
    }

    pub fn grain_count(&self) -> usize {
        self.grains.len()
    }
    pub fn fragment_count(&self) -> usize {
        self.detached.len()
    }
    pub fn changed_cells(&self) -> u64 {
        self.changed_cells
    }
    pub fn discarded_cells(&self) -> u64 {
        self.discarded_cells
    }
    pub fn source_empty(&self) -> bool {
        self.terrain
            .cells()
            .iter()
            .all(|c| c.material == MaterialId::VOID)
    }
}

pub struct TerrainBodyMut<'a> {
    pub terrain: &'a mut Terrain,
    pub geometry: &'a mut TerrainGeometry,
    pub assembly: &'a mut TerrainAssembly,
}

#[derive(Debug)]
pub struct ReleaseCommit {
    /// Parent-local centers in insertion order, fragments first, then grains.
    /// Empty unless the host tracks material samples.
    pub parent_offsets: Vec<Vec2>,
    /// The caller registers these as ordinary terrain fields, so subsequent
    /// mining/impacts and scenario support rules use its existing field registry.
    pub fragments: Vec<TerrainFragment>,
    pub dirty_chunks: Vec<ChunkId>,
    pub rebuilt_chunks: usize,
    pub new_grains: usize,
}

/// Admission snapshot, before a release changes the pool. Scenario diagnostics
/// may retain a rejected request; querying it never changes material or motion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct ReleaseCapacity {
    pub requested: usize,
    pub available: usize,
}

impl ReleaseCapacity {
    pub fn fits(self) -> bool {
        self.requested <= self.available
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReleaseError {
    Capacity,
    Invalid(TerrainError),
}
impl std::fmt::Display for ReleaseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Capacity => f.write_str("loose material limit"),
            Self::Invalid(e) => e.fmt(f),
        }
    }
}
impl std::error::Error for ReleaseError {}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaterialQuantity {
    pub material: MaterialId,
    pub cells: u64,
    /// Nominal unit-depth square-cell quantity; contact proxies have pore space.
    pub area: f64,
}

#[derive(Debug, Clone)]
pub struct LooseTerrain {
    track_origins: bool,
    grain_rotation: GrainRotation,
    config: LooseTerrainConfig,
    grains: Vec<TerrainGrain>,
    settling: BTreeMap<PhysicsId, deposition::SettlingState>,
    deposited_cells: u64,
    settling_diagnostics: SettlingDiagnostics,
    // Last classification in pool order, so a transfer between settling
    // passes can retire just its own diagnostic count.
    settling_reasons: Vec<deposition::Reason>,
    settling_work: SettlingWork,
    // Pure failure memoization: clearing it changes work, not simulation state.
    failed_packing: BTreeMap<PhysicsId, deposition::Failure>,
    slumping: slumping::SlumpingState,
    cohesion: cohesion::CohesionState,
    impact: impact::ImpactState,
}

impl LooseTerrain {
    pub fn new(config: LooseTerrainConfig) -> Result<Self, TerrainError> {
        if !(1..=4096).contains(&config.max_grains)
            || !config.friction.is_finite()
            || config.friction < 0.0
            || !config.restitution.is_finite()
            || !(0.0..=1.0).contains(&config.restitution)
            || config.slumping.is_some_and(|c| !c.valid())
            || config.cohesion.is_some_and(|c| !c.valid())
            || config.impact_fracture.is_some_and(|c| !c.valid())
        {
            return Err(TerrainError("invalid loose material configuration"));
        }
        Ok(Self {
            track_origins: false,
            grain_rotation: GrainRotation::default(),
            config,
            grains: Vec::new(),
            settling: BTreeMap::new(),
            deposited_cells: 0,
            settling_diagnostics: SettlingDiagnostics::default(),
            settling_reasons: Vec::new(),
            settling_work: SettlingWork::default(),
            failed_packing: BTreeMap::new(),
            slumping: slumping::SlumpingState::default(),
            cohesion: cohesion::CohesionState::default(),
            impact: impact::ImpactState::default(),
        })
    }
    pub fn track_release_origins(&mut self, enabled: bool) {
        self.track_origins = enabled;
    }

    pub fn set_grain_rotation(&mut self, rotation: GrainRotation) {
        self.grain_rotation = rotation;
    }

    pub fn grain_rotation(&self) -> GrainRotation {
        self.grain_rotation
    }

    pub fn config(&self) -> LooseTerrainConfig {
        self.config
    }
    pub fn len(&self) -> usize {
        self.grains.len()
    }
    pub fn is_empty(&self) -> bool {
        self.grains.is_empty()
    }
    pub fn iter(&self) -> impl Iterator<Item = &TerrainGrain> {
        self.grains.iter()
    }
    pub fn can_admit(&self, additional: usize) -> bool {
        self.release_capacity(additional).fits()
    }
    pub fn release_capacity(&self, requested: usize) -> ReleaseCapacity {
        ReleaseCapacity {
            requested,
            available: self.config.max_grains.saturating_sub(self.len()),
        }
    }
    /// Introduce a cell from a separate material store, with the same physical
    /// properties and settling path as an excavated grain. The caller checks
    /// clearance and debits the store only once insertion succeeds.
    pub fn launch_cell(
        &mut self,
        world: &mut PhysicsWorld,
        id: PhysicsId,
        cell: engine_terrain::Cell,
        cell_size: f32,
        motion: BodyMotion,
    ) -> Result<BodyId, ReleaseError> {
        if !self.can_admit(1) {
            return Err(ReleaseError::Capacity);
        }
        let grain = TerrainGrain::insert_with_shape(
            world,
            id,
            GrainSeed {
                cell,
                cell_size,
                parent_offset: Vec2::ZERO,
            },
            motion,
            motion.position,
            TerrainSpec {
                friction: self.config.friction,
                restitution: self.config.restitution,
                ..Default::default()
            },
            self.config.shape,
        )
        .ok_or(ReleaseError::Invalid(TerrainError(
            "invalid incoming grain",
        )))?;
        let body = grain.body();
        self.grains.push(grain);
        self.settling_diagnostics.waiting += 1;
        Ok(body)
    }

    /// Debit a loose cell in place. On breakthrough the caller owns the
    /// remaining material and must already have reserved its destination.
    /// Reject missing bodies or a stale reading without changing the pool.
    pub fn abrade_grain(
        &mut self,
        world: &mut PhysicsWorld,
        id: PhysicsId,
        expected: engine_terrain::Cell,
        damage: u8,
    ) -> bool {
        let Some(index) = self.grains.iter().position(|g| g.id() == id) else {
            return false;
        };
        let grain = &mut self.grains[index];
        if damage == 0
            || damage > expected.durability
            || grain.cell() != expected
            || !world.contains_body(grain.body())
        {
            return false;
        }
        if damage < expected.durability {
            grain.cell.durability -= damage;
        } else {
            if !world.remove_entity(id) {
                return false;
            }
            self.grains.remove(index);
            self.retire_settling(index, id);
        }
        true
    }

    pub fn quantities(&self) -> Vec<MaterialQuantity> {
        let mut amounts = BTreeMap::<MaterialId, (u64, f64)>::new();
        for grain in self.iter() {
            let quantity = amounts.entry(grain.cell().material).or_default();
            quantity.0 += 1;
            quantity.1 += f64::from(grain.cell_size()).powi(2);
        }
        amounts
            .into_iter()
            .map(|(material, (cells, area))| MaterialQuantity {
                material,
                cells,
                area,
            })
            .collect()
    }

    /// Commit between solver steps. Capacity/staleness/identity failures leave
    /// field, existing bodies, pool and allocator unchanged. New destinations
    /// are inserted before publishing the field edit; failed insertion removes
    /// only those unpublished destinations. No mining/destruction is credited.
    ///
    /// For an event spanning several fields, prepare all plans and admit their
    /// aggregate grain/fragment count before committing any plan. The caller
    /// supplies its allocator to share identity ordering with solid fragments.
    pub fn commit(
        &mut self,
        world: &mut PhysicsWorld,
        source: TerrainBodyMut<'_>,
        plan: PreparedRelease,
        next_id: &mut u64,
    ) -> Result<ReleaseCommit, ReleaseError> {
        let _span = crate::profile::span("release_commit");
        let invalid = |s| ReleaseError::Invalid(TerrainError(s));
        if *source.terrain != plan.source
            || !source.geometry.is_current(source.terrain)
            || source.geometry.surface() != source.assembly.spec.surface
        {
            return Err(invalid("stale material release source"));
        }
        if !self.can_admit(plan.grain_count()) {
            return Err(ReleaseError::Capacity);
        }
        let parent = world
            .motion(source.assembly.body())
            .ok_or(invalid("missing material body"))?;
        let center = world
            .center_of_mass(source.assembly.body())
            .ok_or(invalid("missing material center"))?;
        let count = plan.grain_count() + plan.fragment_count();
        let end = next_id
            .checked_add(count as u64)
            .ok_or(invalid("material identity exhausted"))?;
        if (*next_id..end).any(|id| world.contains_entity(PhysicsId::new(id))) {
            return Err(invalid("material identity already exists"));
        }
        let new_grains = plan.grain_count();
        let disturbed: Vec<_> = if self.config.slumping.is_some() || self.config.cohesion.is_some()
        {
            plan.grains
                .iter()
                .filter_map(|g| source.terrain.local_to_cell(g.parent_offset))
                .collect()
        } else {
            Vec::new()
        };
        let parent_offsets = if self.track_origins {
            plan.detached
                .iter()
                .map(|p| p.parent_offset)
                .chain(plan.grains.iter().map(|g| g.parent_offset))
                .collect()
        } else {
            Vec::new()
        };
        let mut fragments = Vec::new();
        let mut grains = Vec::new();
        let mut id = *next_id;
        let inserted = (|| {
            for piece in plan.detached {
                fragments.push(TerrainFragment::insert(
                    world,
                    PhysicsId::new(id),
                    piece,
                    parent,
                    center,
                    TerrainSpec {
                        collect_events: true,
                        ..source.assembly.spec
                    },
                )?);
                id += 1;
            }
            let grain_spec = TerrainSpec {
                friction: self.config.friction,
                restitution: self.config.restitution,
                collect_events: true,
                ..source.assembly.spec
            };
            for seed in plan.grains {
                let (seed, parent) = self.grain_rotation.project(seed, parent);
                grains.push(TerrainGrain::insert_with_shape(
                    world,
                    PhysicsId::new(id),
                    seed,
                    parent,
                    center,
                    grain_spec,
                    self.config.shape,
                )?);
                id += 1;
            }
            Some(())
        })();
        if inserted.is_none() {
            for id in *next_id..id {
                world.remove_entity(PhysicsId::new(id));
            }
            return Err(invalid("material destination insertion failed"));
        }
        // Existing valid assembly + a valid edit of its same field dimensions.
        // This is the same synchronous geometry boundary used by terrain edits.
        *source.terrain = plan.terrain;
        let dirty_chunks = source.geometry.refresh(source.terrain);
        let rebuilt_chunks = source
            .assembly
            .synchronize(world, source.terrain, source.geometry)
            .expect("validated material source and geometry");
        self.grains.extend(grains);
        self.settling_diagnostics.waiting += new_grains;
        *next_id = end;
        self.disturb(source.assembly.body(), source.terrain, disturbed);
        Ok(ReleaseCommit {
            parent_offsets,
            fragments,
            dirty_chunks,
            rebuilt_chunks,
            new_grains,
        })
    }

    pub fn audit(&self, world: &PhysicsWorld) -> Result<(), TerrainError> {
        if self.len() > self.config.max_grains {
            return Err(TerrainError("loose material over capacity"));
        }
        for grain in self.iter() {
            let m = world
                .motion(grain.body())
                .ok_or(TerrainError("missing loose body"))?;
            let mass = world
                .body_mass(grain.body())
                .ok_or(TerrainError("missing loose mass"))?;
            let expected = grain.cell_size().powi(2);
            if ![
                m.position.x,
                m.position.y,
                m.angle,
                m.linear_velocity.x,
                m.linear_velocity.y,
                m.angular_velocity,
                mass,
            ]
            .into_iter()
            .all(f32::is_finite)
                || (mass - expected).abs() > expected * 0.0001
            {
                return Err(TerrainError("invalid loose material motion or mass"));
            }
        }
        Ok(())
    }
}

/// A bounded radial velocity change, not a calibrated pressure/energy model.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RadialImpulse {
    pub center: Vec2,
    pub radius: f32,
    pub speed: f32,
}
impl RadialImpulse {
    /// The velocity change this gives a body whose center of mass is at
    /// `center`: outward, falling off linearly to nothing at the radius. It is
    /// zero outside the radius, at the center itself, and for an impulse that
    /// is not finite, has no radius or has a negative speed.
    pub fn velocity_change(self, center: Vec2) -> Vec2 {
        if ![self.center.x, self.center.y, self.radius, self.speed]
            .into_iter()
            .all(f32::is_finite)
            || self.radius <= 0.0
            || self.speed < 0.0
        {
            return Vec2::ZERO;
        }
        let offset = center - self.center;
        let distance = offset.length();
        if !(distance > 0.0001 && distance < self.radius) {
            return Vec2::ZERO;
        }
        let delta = offset / distance * (self.speed * (1.0 - distance / self.radius));
        if delta.x.is_finite() && delta.y.is_finite() {
            delta
        } else {
            Vec2::ZERO
        }
    }

    pub fn apply(
        self,
        world: &mut PhysicsWorld,
        bodies: impl IntoIterator<Item = BodyId>,
    ) -> usize {
        let mut moved = 0;
        for body in bodies {
            let Some(center) = world.center_of_mass(body) else {
                continue;
            };
            let delta = self.velocity_change(center);
            if delta.length_squared() > 0.0 && world.apply_velocity_delta(body, delta, true) {
                moved += 1;
            }
        }
        moved
    }
}

#[cfg(test)]
mod tests;
