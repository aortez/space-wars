//! A digit only needs one solid square, even when both a pilot and its
//! work rest there. The wood can outlast the visit.
use super::*;
use crate::{
    arena::{ClockArena, Owner},
    evergreen::Evergreen,
};

pub(super) fn supports(world: &PhysicsWorld, entity: PhysicsId, wood: BodyId) -> bool {
    let solid = ColliderId::new(wood.entity, ColliderRole::PRIMARY, 0);
    world
        .surface_contacts(solid)
        .any(|c| c.collider.entity == entity && c.normal.y > 0.8)
}

impl Block {
    pub(super) fn ledge(self) -> PhysicsId {
        let (slot, cell) = self.spot();
        PhysicsId::new(canonical::WOOD_LEDGES.start + (slot * GRID_CELLS + bit(cell)) as u64)
    }

    pub(super) fn insert(self, world: &mut PhysicsWorld, pitch: f32, entity: PhysicsId) {
        let half = CELL_HALF * pitch;
        let mut cell = ColliderSpec::cuboid(
            ColliderId::new(entity, ColliderRole::PRIMARY, 0),
            half,
            half,
        );
        cell.friction = PERCH_FRICTION;
        cell.restitution = 0.0;
        cell.collision_groups = crate::arena::FRAME;
        assert!(world.insert_body(
            BodyId::new(entity, BodyRole::PRIMARY),
            BodySpec {
                kind: BodyKind::Fixed,
                position: self.feet - Vec2::new(0.0, half),
                ..BodySpec::default()
            },
            &[cell],
        ));
    }

    pub(super) fn overlaps(self, world: &PhysicsWorld, wood: BodyId, pitch: f32) -> bool {
        let half = pitch * CELL_HALF;
        world.body_solid_bounds(wood).is_some_and(|(lo, hi)| {
            lo.x < self.feet.x + half
                && hi.x > self.feet.x - half
                && hi.y > self.feet.y
                && lo.y < self.feet.y + pitch
        })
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
        let pieces = || grove.iter().flat_map(Evergreen::offcuts);
        if let Some(block) = self.spaceling.as_ref().and_then(|p| p.perch)
            && !self.ledges.iter().any(|b| b.surface == block.surface)
            && pieces().any(|piece| supports(world, perch(), piece.body))
        {
            self.ledges.push(block);
        }
        self.ledges.retain(|block| {
            if block.anchored(surfaces, layout)
                && pieces().any(|piece| block.overlaps(world, piece.body, layout.pitch))
            {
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
            if here == Some(block.surface)
                || spider.is_some_and(|s| s.proxy_for(block.surface).is_some())
                || world.contains_entity(PhysicsId::new(canonical::AQUARIUM_DIGITS.start))
            {
                world.remove_entity(id);
            } else if !world.contains_entity(id) {
                block.insert(world, layout.pitch, id);
            }
        }
    }

    pub(crate) fn clear_ledges(&mut self, world: &mut PhysicsWorld) {
        for block in self.ledges.drain(..) {
            world.remove_entity(block.ledge());
        }
    }
}
