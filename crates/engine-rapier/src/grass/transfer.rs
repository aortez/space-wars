//! Follow only the material samples carrying plants. Coordinates are in the
//! source field's local frame until a committed crop, release or deposit
//! supplies the destination. No nearest-body searches or world pose matching.
use crate::{
    terrain::{DepositCommit, ReleaseCommit, TerrainFragment, TerrainGrain},
    world::{BodyId, PhysicsId, PhysicsWorld},
};
use engine_core::{
    Vec2,
    plants::{Support, TissueId},
};
use engine_terrain::{MaterialId, Terrain};

#[derive(Clone, Copy, Debug)]
pub struct Sample {
    pub tissue: TissueId,
    /// Trace a proposed root separately from its parent contact.
    pub tip: bool,
    pub body: PhysicsId,
    pub local: Vec2,
    pub material: MaterialId,
    pub loose: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Transfers(pub Vec<Sample>);

impl Transfers {
    pub fn fragment(&mut self, source: PhysicsId, offset: Vec2, piece: &TerrainFragment) {
        for t in self.0.iter_mut().filter(|t| t.body == source) {
            let p = t.local - offset;
            if piece
                .terrain
                .local_to_cell(p)
                .and_then(|c| piece.terrain.cell(c))
                .is_some_and(|c| c.material == t.material)
            {
                t.body = piece.id;
                t.local = p;
            }
        }
    }

    pub fn release<'a>(
        &mut self,
        source: PhysicsId,
        commit: &ReleaseCommit,
        grains: impl Iterator<Item = &'a TerrainGrain>,
    ) {
        let mut origins = commit.parent_offsets.iter().copied();
        for (piece, offset) in commit.fragments.iter().zip(&mut origins) {
            self.fragment(source, offset, piece);
        }
        for (grain, offset) in grains.zip(origins) {
            for t in self
                .0
                .iter_mut()
                .filter(|t| t.body == source && t.material == grain.cell().material)
            {
                if (t.local - offset).length_squared() < (0.5 * grain.cell_size()).powi(2) {
                    t.body = grain.id();
                    t.local = Vec2::ZERO;
                    t.loose = true;
                }
            }
        }
    }

    pub fn deposit(&mut self, commit: &DepositCommit, field: &Terrain) {
        for (&grain, &cell) in commit.retired_grains.iter().zip(&commit.cells) {
            for t in self.0.iter_mut().filter(|t| t.body == grain && t.loose) {
                t.body = commit.body.entity;
                t.local = field.cell_center(cell);
                t.loose = false;
            }
        }
    }
}

/// Loose material has no terrain assembly. Bind to the same body lifetime
/// as an assembly, and separately check membership and material in the pool.
pub fn body_support(world: &PhysicsWorld, body: BodyId) -> Option<Support> {
    let (index, generation) = world.body_handle(body)?.into_raw_parts();
    Some(Support {
        body: body.entity.value(),
        generation: (u64::from(index) << 32) | u64::from(generation),
    })
}
