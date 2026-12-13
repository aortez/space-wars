//! One hand, attached to the point it caught. Both bodies keep their
//! colliders and the load can swing freely about that point.
use super::*;
use crate::world::{JointId, JointRole, RayCastOptions, from_rapier, to_rapier};
use rapier2d::prelude::{GenericJointBuilder, JointAxesMask, JointAxis, MotorModel};

// Distances from the capsule center in meters. A little give after closing
// the hand lets a branch snag briefly without dropping it immediately.
const REACH: f32 = 0.65;
const SLIP: f32 = 0.76;
const HAND: Vec2 = Vec2::new(0.40, 0.06);
/// Maximum pull on each suit axis, kN. A 0.15 t log weighs 2.7 kN on the ground.
pub const MAX_FORCE: f32 = 2.2;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GripSnapshot {
    pub collider: ColliderId,
    /// Which side of the suit reached out, even when walking backwards.
    pub side: f32,
    pub point: Vec2,
    /// Stronger of the two motor forces in the solver's last substep, kN.
    pub force: f32,
}

impl SpacelingAssembly {
    fn grip_id(&self) -> JointId {
        JointId::new(self.body.entity, JointRole::new(30))
    }

    /// The host chooses which solids are handles. Query between steps,
    /// before moving anything, so the sight line and the shape agree.
    pub fn grip_point(
        &self,
        world: &PhysicsWorld,
        collider: ColliderId,
        facing: f32,
    ) -> Option<Vec2> {
        if self.balance != SpacelingBalance::Balanced
            || collider.entity == self.body.entity
            || !facing.is_finite()
            || facing == 0.0
            || self.grip(world).is_some()
        {
            return None;
        }
        let motion = world.motion(self.body)?;
        let forward = Vec2::from_radians(motion.angle) * facing.signum();
        let shoulder = motion.position + forward * self.spec.radius;
        let (point, _) = world.nearest_boundary_point(collider, shoulder)?;
        let offset = point - motion.position;
        let distance = offset.length();
        if distance > REACH || offset.dot(forward) <= 0.0 {
            return None;
        }
        // Requiring a hit also rejects sensors and incompatible groups.
        let hit = world.cast_ray(
            motion.position,
            offset,
            RayCastOptions {
                exclude_entity: Some(self.body.entity),
                collision_groups: self.spec.collision_groups,
                max_distance: distance + 0.001,
                ..Default::default()
            },
        )?;
        (hit.collider == collider).then_some(hit.point)
    }

    /// Close once on a reachable surface. The shoulder follows the body,
    /// including when upside down. No axis is locked and contacts stay on.
    pub fn try_grip(
        &mut self,
        world: &mut PhysicsWorld,
        collider: ColliderId,
        facing: f32,
    ) -> bool {
        let Some(point) = self.grip_point(world, collider, facing) else {
            return false;
        };
        let Some(body) = world.collider_body(collider) else {
            return false;
        };
        let Some(local) = world.world_point_to_body(body, point) else {
            return false;
        };
        let mut joint = GenericJointBuilder::new(JointAxesMask::empty())
            .contacts_enabled(true)
            .local_anchor1(to_rapier(Vec2::new(HAND.x * facing.signum(), HAND.y)))
            .local_anchor2(to_rapier(local));
        for axis in [JointAxis::LinX, JointAxis::LinY] {
            joint = joint
                .motor_model(axis, MotorModel::ForceBased)
                .motor_position(axis, 0.0, 55.0, 3.0)
                .motor_max_force(axis, MAX_FORCE);
        }
        if !world.insert_raw_joint(self.grip_id(), self.body, body, joint.build()) {
            return false;
        }
        self.held = Some(collider);
        true
    }

    pub fn grip(&self, world: &PhysicsWorld) -> Option<GripSnapshot> {
        let collider = self.held?;
        let body = world.collider_body(collider)?;
        let joint = &world.impulse_joint(self.grip_id())?.data;
        let point = world.body_point_to_world(body, from_rapier(joint.local_anchor2()))?;
        let params = &world.raw.integration_parameters;
        let impulse = joint
            .motor(JointAxis::LinX)?
            .impulse
            .abs()
            .max(joint.motor(JointAxis::LinY)?.impulse.abs());
        Some(GripSnapshot {
            collider,
            side: joint.local_anchor1().x.signum(),
            point,
            force: impulse * params.num_solver_iterations.max(1) as f32 / params.dt,
        })
    }

    pub fn release_grip(&mut self, world: &mut PhysicsWorld) -> bool {
        self.held.take().is_some() && world.remove_joint(self.grip_id())
    }

    pub(super) fn check_reach(&mut self, world: &mut PhysicsWorld, center: Vec2) {
        if self
            .grip(world)
            .is_none_or(|grip| grip.point.distance_to(center) > SLIP)
        {
            self.release_grip(world);
        }
    }
}
