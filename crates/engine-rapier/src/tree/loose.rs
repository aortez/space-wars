//! Bare pieces of wood. The host chooses where the piece starts and supplies
//! gravity. New stock runs along local X with depth equal to its width.
//! Sawing can shorten either axis while preserving the stock's depth.
//! Use the body's mass for an existing piece.
use crate::world::{BodyId, BodySpec, ColliderId, ColliderRole, ColliderSpec, PhysicsWorld};
use engine_core::Vec2;

#[derive(Debug, Clone, Copy)]
pub struct LooseWood {
    pub body: BodyId,
    pub half: Vec2,
    pub rounded: bool,
}

impl LooseWood {
    pub fn insert(self, physics: &mut PhysicsWorld, body: BodySpec) -> bool {
        let id = ColliderId::new(self.body.entity, ColliderRole::PRIMARY, 0);
        let mut shape = if self.rounded {
            let mut shape = ColliderSpec::capsule(id, self.half.x - self.half.y, self.half.y);
            shape.local_angle = std::f32::consts::FRAC_PI_2;
            shape
        } else {
            ColliderSpec::cuboid(id, self.half.x, self.half.y)
        };
        shape.density = engine_material::WOOD.density * self.half.y * 2.0;
        physics.insert_body(self.body, body, &[shape])
    }
}
