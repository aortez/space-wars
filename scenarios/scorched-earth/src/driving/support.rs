use super::*;
use engine_rapier::world::SurfaceContact;

#[derive(Clone, Copy)]
pub(crate) struct SupportContext {
    up: Vec2,
    angle: f32,
    allowed: bool,
    min_up: f32,
    separation: f32,
}

impl SupportContext {
    pub(crate) fn accepts(self, contact: SurfaceContact) -> bool {
        self.allowed
            && contact.separation <= self.separation
            && contact.normal.dot(self.up) > 0.0
            && contact.normal.dot(self.up) >= self.min_up
            && contact.normal.rotate_radians(-self.angle).y >= 0.5
    }
}

impl Duel {
    pub(crate) fn reference_support_context(
        &self,
        physics: &PhysicsWorld,
        player: usize,
    ) -> SupportContext {
        SupportContext {
            up: self.up(self
                .motion(physics, self.tanks[player].body)
                .unwrap()
                .position),
            angle: self.motion(physics, self.tanks[player].body).unwrap().angle,
            allowed: true,
            separation: 0.03 * self.placement.scale,
            min_up: libm::cosf(40.0_f32.to_radians()),
        }
    }

    pub(crate) fn support_context(&self, physics: &PhysicsWorld, player: usize) -> SupportContext {
        let mut context = self.reference_support_context(physics, player);
        let [_, left, right] = self.running_gear[player].bodies();
        let span = self.motion(physics, right).unwrap().position
            - self.motion(physics, left).unwrap().position;
        // Cell corners may have 45° contact normals on a shallow hill.
        // Limit the grade across the actual wheelbase instead, and retain
        // live contacts below an upright chassis. Neither proximity rays
        // nor the chassis alone can authorize airborne propulsion.
        let span = Vec2::new(
            span.x * context.up.y - span.y * context.up.x,
            span.dot(context.up),
        );
        context.allowed = span.x > 0.0
            && span.y.abs() <= span.x * libm::tanf(40.0_f32.to_radians())
            && Vec2::Y.rotate_radians(context.angle).dot(context.up)
                >= libm::cosf(40.0_f32.to_radians());
        context.min_up = 0.0;
        context
    }

    fn support_colliders(&self, player: usize) -> [ColliderId; 2] {
        self.running_gear[player].wheel_colliders()
    }

    fn has_support_with_context(
        &self,
        physics: &PhysicsWorld,
        player: usize,
        context: SupportContext,
    ) -> bool {
        self.support_colliders(player).into_iter().any(|collider| {
            physics
                .surface_contacts(collider)
                .any(|c| context.accepts(c))
        })
    }

    pub(crate) fn has_track_support(&self, physics: &PhysicsWorld, player: usize) -> bool {
        self.has_support_with_context(physics, player, self.support_context(physics, player))
    }

    /// Retained solely for exact diagnostic prefixes and same-state controls.
    pub(crate) fn has_reference_track_support(
        &self,
        physics: &PhysicsWorld,
        player: usize,
    ) -> bool {
        self.has_support_with_context(
            physics,
            player,
            self.reference_support_context(physics, player),
        )
    }
}

impl ScorchedState {
    pub(crate) fn reference_support_context(&self, player: usize) -> SupportContext {
        self.duel.reference_support_context(&self.physics, player)
    }
    pub(crate) fn support_context(&self, player: usize) -> SupportContext {
        self.duel.support_context(&self.physics, player)
    }

    pub(crate) fn has_track_support(&self, player: usize) -> bool {
        self.duel.has_track_support(&self.physics, player)
    }
    #[cfg(test)]
    pub(crate) fn has_reference_track_support(&self, player: usize) -> bool {
        self.duel.has_reference_track_support(&self.physics, player)
    }
}
