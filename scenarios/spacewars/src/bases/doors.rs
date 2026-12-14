//! The gate is a contact between a particular pilot and a side opening.
//! It shares the frame's transform and retires with the frame.
use super::*;

// A 24 cm vertical sill is taller than the pilot's foot radius. Bring
// the walkable surface down to the pad baseline on either side.
pub(super) fn ramp(side: f32) -> [Vec2; 4] {
    let top = Vec2::new(side * (WIDTH * 0.5 - 0.02), FLOOR);
    let toe = Vec2::new(side * (WIDTH * 0.5 + RAMP_RUN), BOTTOM - 0.04);
    let thickness = Vec2::Y * 0.06;
    [top, toe, toe - thickness, top - thickness]
}

impl Base {
    pub(crate) fn set_doors(&mut self, world: &mut PhysicsWorld, blocked: u32) {
        if self.door_filter == Some(blocked) {
            return;
        }
        let groups = physics::door_groups(blocked);
        for (index, x) in [-JAMB_X, JAMB_X].into_iter().enumerate() {
            let id = self.id.collider(PARTS.len() + index);
            if self.door_filter.is_some() {
                assert!(world.set_collision_groups(id, groups));
            } else {
                let part = Part::beam(x, FLOOR, BEAM, CEILING - LINTEL - FLOOR);
                let mut door = ColliderSpec::cuboid(id, part.half.x, part.half.y);
                door.local_position = part.center;
                door.density = 0.;
                door.friction = 0.;
                door.collision_groups = groups;
                door.solver_groups = physics::base_groups();
                assert!(world.insert_collider(self.id.body(), &door));
                let mut slope = ColliderSpec::convex_polygon(
                    self.id.collider(PARTS.len() + 2 + index),
                    ramp(x.signum()).to_vec(),
                );
                slope.density = 0.;
                slope.collision_groups =
                    physics::door_groups(physics::spaceling_collision_groups().memberships);
                slope.solver_groups = physics::base_groups();
                assert!(world.insert_collider(self.id.body(), &slope));
            }
        }
        self.door_filter = Some(blocked);
    }

    /// Keep an open door clear until the trailing edge of the capsule
    /// leaves. Ordinary penetration against a closed door from outside
    /// must never count as permission to cross it.
    pub(crate) fn needs_exit(&self, frame: BodyMotion, pilot: BodyMotion, bit: u32) -> bool {
        let local = (pilot.position - frame.position).rotate_radians(-frame.angle);
        let arm = Vec2::new(0., pilot::HALF_SEGMENT).rotate_radians(pilot.angle - frame.angle);
        let reach = arm.y.abs() + pilot::RADIUS;
        if local.y + reach < FLOOR || local.y - reach > CEILING {
            return false;
        }
        let closed = self.door_filter.is_some_and(|mask| mask & bit != 0);
        let limit = if closed {
            JAMB_X
        } else {
            WIDTH / 2. + arm.x.abs() + pilot::RADIUS
        };
        local.x.abs() < limit
    }
}
