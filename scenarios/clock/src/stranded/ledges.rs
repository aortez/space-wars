//! A digit only needs one solid square, even when both a pilot and its
//! work rest there. The wood can outlast the visit.
use super::*;
use crate::{
    arena::{ClockArena, Owner},
    evergreen::Evergreen,
};
use engine_rapier::world::{JointId, JointRole};

/// Only a split-off end can own this seam. Tree limbs have their
/// own range of identities and keep their original hinges.
pub(super) fn seam(wood: BodyId) -> JointId {
    JointId::new(wood.entity, JointRole::PRIMARY)
}

pub(super) fn supports(world: &PhysicsWorld, entity: PhysicsId, wood: BodyId) -> bool {
    let solid = ColliderId::new(wood.entity, ColliderRole::PRIMARY, 0);
    world
        .surface_contacts(solid)
        .any(|c| c.collider.entity == entity && c.normal.y > 0.8)
}

/// A weld replaces the contact between the two timbers. When it
/// breaks, only a new load-bearing contact can support the upper one.
pub(super) fn stacked(world: &PhysicsWorld, lower: BodyId, upper: BodyId) -> bool {
    world.connection(seam(upper)).is_some_and(|joint| {
        joint.failure.is_none() && joint.root_body == lower && joint.body == upper
    }) || supports(world, lower.entity, upper)
}

impl Block {
    pub(super) fn ledge(self) -> PhysicsId {
        let (slot, cell) = self.spot();
        PhysicsId::new(canonical::WOOD_LEDGES.start + (slot * GRID_CELLS + bit(cell)) as u64)
    }

    pub(super) fn anchor(self) -> JointId {
        JointId::new(self.ledge(), JointRole::PRIMARY)
    }

    /// A spring anchor can carry the step even while water lifts
    /// the underside clear of the cell by a few millimeters.
    pub(super) fn braced(self, world: &PhysicsWorld, step: BodyId) -> bool {
        self.bracing_cleat(world, step).is_some()
    }

    pub(super) fn bracing_cleat(self, world: &PhysicsWorld, step: BodyId) -> Option<BodyId> {
        let joint = world.connection(seam(step))?;
        let peg = world.connection(self.anchor())?;
        (joint.failure.is_none()
            && joint.body == step
            && peg.failure.is_none()
            && peg.body == joint.root_body
            && peg.root_body.entity == self.ledge())
        .then_some(peg.body)
    }

    fn cell(self, pitch: f32, entity: PhysicsId) -> ColliderSpec {
        let half = CELL_HALF * pitch;
        let mut cell = ColliderSpec::cuboid(
            ColliderId::new(entity, ColliderRole::PRIMARY, 0),
            half,
            half,
        );
        cell.friction = PERCH_FRICTION;
        cell.restitution = 0.0;
        cell.collision_groups = crate::arena::FRAME;
        cell
    }

    fn support(self, pitch: f32) -> BodySpec {
        BodySpec {
            kind: BodyKind::Fixed,
            position: self.feet - Vec2::Y * (CELL_HALF * pitch),
            ..BodySpec::default()
        }
    }

    pub(super) fn insert(self, world: &mut PhysicsWorld, pitch: f32, entity: PhysicsId) {
        assert!(world.insert_body(
            BodyId::new(entity, BodyRole::PRIMARY),
            self.support(pitch),
            &[self.cell(pitch, entity)],
        ));
    }

    /// Hand off a new fastening from the occupied perch to the same
    /// cell's persistent body. Only the perch supplies collisions here.
    pub(super) fn keep_anchor(self, world: &mut PhysicsWorld, pitch: f32) {
        let fixed = BodyId::new(self.ledge(), BodyRole::PRIMARY);
        assert!(world.insert_body(fixed, self.support(pitch), &[]));
        world
            .rebind_connection(self.anchor(), fixed)
            .expect("new cleat on this perch");
    }

    /// A loaded square stays solid when the pilot takes off.
    pub(super) fn holds_wood(self, world: &PhysicsWorld, grove: &[Evergreen], pitch: f32) -> bool {
        grove
            .iter()
            .flat_map(Evergreen::offcuts)
            .any(|piece| self.overlaps(world, piece.body, pitch))
    }

    pub(super) fn overlaps(self, world: &PhysicsWorld, wood: BodyId, pitch: f32) -> bool {
        self.wood_top(world, wood, pitch).is_some()
    }

    pub(super) fn wood_top(self, world: &PhysicsWorld, wood: BodyId, pitch: f32) -> Option<f32> {
        let half = pitch * CELL_HALF;
        let (lo, hi) = world.body_solid_bounds(wood)?;
        (lo.x < self.feet.x + half
            && hi.x > self.feet.x - half
            && hi.y > self.feet.y
            && lo.y < self.feet.y + pitch)
            .then_some(hi.y)
    }

    fn anchored(self, surfaces: &[DigitSurface], layout: Layout) -> bool {
        surfaces.iter().any(|s| {
            s.id == self.surface
                && s.source == SurfaceSource::Anchored
                && !s.departing
                && s.footprint == Footprint::CELL
                && s.angle == 0.
                && s.scale == layout.pitch
                && cell_at(layout, s.origin) == Some(self.spot())
        })
    }
}

impl Scene {
    /// Keep a square for an offcut that actually reached the perch. The
    /// wood may bob above it, or slide clear of the edge and fall. A new
    /// glyph at the same coordinates cannot inherit the old surface.
    pub(crate) fn tend_ledges(
        &mut self,
        world: &mut PhysicsWorld,
        layout: Layout,
        surfaces: &[DigitSurface],
        grove: &[Evergreen],
    ) {
        if let Some(block) = self.spaceling.as_ref().and_then(|p| p.perch)
            && !self.ledges.iter().any(|b| b.surface == block.surface)
            && grove
                .iter()
                .flat_map(Evergreen::offcuts)
                .any(|piece| supports(world, perch(), piece.body))
        {
            self.ledges.push(block);
        }
        self.ledges.retain(|block| {
            if block.anchored(surfaces, layout) && block.holds_wood(world, grove, layout.pitch) {
                return true;
            }
            world.remove_entity(block.ledge());
            false
        });
    }

    /// Transfer support after the pilot has moved its perch and before
    /// the solver runs. Never move the wood or change its velocity.
    pub(crate) fn drive_ledges(
        &self,
        arena: &mut ClockArena,
        layout: Layout,
        spider: Option<&crate::spider::SpiderFixture>,
    ) {
        if self.ledges.is_empty() {
            return;
        }
        let world = arena
            .held_mut(Owner::Evergreen)
            .expect("a ledge belongs to the grove");
        let here = self
            .spaceling
            .as_ref()
            .and_then(|p| p.perch)
            .map(|b| b.surface);
        for &block in &self.ledges {
            let id = block.ledge();
            // A shared Aquarium supplies the whole face. The spider
            // supplies only the individual cells it has proxies for.
            let shared = here == Some(block.surface)
                || spider.is_some_and(|s| s.proxy_for(block.surface).is_some())
                || world.contains_entity(PhysicsId::new(canonical::AQUARIUM_DIGITS.start));
            let body = BodyId::new(id, BodyRole::PRIMARY);
            let solid = ColliderId::new(id, ColliderRole::PRIMARY, 0);
            if shared {
                if !world.contains_joint(block.anchor()) {
                    world.remove_entity(id);
                } else if world.collider_body(solid).is_some() {
                    // Keep the root of the joint. The visiting owner
                    // supplies the only solid square until it leaves.
                    assert!(world.replace_colliders(body, ColliderRole::PRIMARY, &[]));
                }
            } else if !world.contains_body(body) {
                block.insert(world, layout.pitch, id);
            } else if world.collider_body(solid).is_none() {
                assert!(world.insert_collider(body, &block.cell(layout.pitch, id)));
            }
        }
    }

    /// The inlay on each joint follows the solver, even if the
    /// unmoored pair has fallen or its builder has left.
    pub(crate) fn fastenings<'a>(
        &'a self,
        world: &'a PhysicsWorld,
        grove: &'a [Evergreen],
    ) -> impl Iterator<Item = (Vec2, f32)> + 'a {
        self.ledges
            .iter()
            .map(|b| b.anchor())
            .chain(
                grove
                    .iter()
                    .flat_map(Evergreen::offcuts)
                    .map(|w| seam(w.body)),
            )
            .filter_map(|id| world.connection_pose(id))
    }

    pub(crate) fn clear_ledges(&mut self, world: &mut PhysicsWorld) {
        for block in self.ledges.drain(..) {
            world.remove_entity(block.ledge());
        }
    }
}
