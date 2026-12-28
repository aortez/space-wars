//! One hand, attached to the point it caught. Both bodies keep their
//! colliders and the load can swing freely about that point.
use super::*;
use crate::world::{JointId, JointRole, NearbyOptions, RayCastOptions, from_rapier, to_rapier};
use rapier2d::prelude::{
    ColliderHandle, GenericJointBuilder, JointAxesMask, JointAxis, MotorModel,
};
use serde::Serialize;

mod pull;
pub(super) use pull::Pull;
pub use pull::{GripMotion, Haul};

// Distances from the capsule center in meters. A little give after closing
// the hand lets a branch snag briefly without dropping it immediately.
pub(super) const REACH: f32 = 0.65;
const SLIP: f32 = 0.76;
/// Horizontal distance in meters from the center of the suit to a relaxed hand.
pub const HAND_OFFSET: f32 = 0.40;
const HAND: Vec2 = Vec2::new(HAND_OFFSET, 0.06);
/// Maximum pull on each suit axis, kN. A 0.15 t log weighs 2.7 kN on the ground.
pub const MAX_FORCE: f32 = 2.2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[repr(u8)]
pub enum GripLoss {
    Slipped = 1,
    Removed,
    KnockedDown,
}

impl GripLoss {
    pub fn label(self) -> &'static str {
        match self {
            Self::Slipped => "Grip slipped",
            Self::Removed => "Material gone",
            Self::KnockedDown => "Dropped on impact",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct GripSnapshot {
    pub collider: ColliderId,
    /// Which side of the suit reached out, even when walking backwards.
    pub side: f32,
    pub point: Vec2,
    /// Stronger of the two motor forces in the solver's last substep, kN.
    pub force: f32,
    /// Movement along the requested walk direction relative to the footing.
    pub motion: GripMotion,
}

/// Ordinary player controls for moving material. The host owns button edges.
#[derive(Default, Debug, Clone, Copy, PartialEq)]
pub struct HandAction {
    pub walk: f32,
    pub jump_held: bool,
    /// Press grip for one tick to catch or release.
    pub toggle: bool,
}

/// One reachable point or one actual hold. Object numbers are stable entity
/// identities, with no access to the physics world.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub enum HandObservation {
    Reachable {
        object: u64,
        point: Vec2,
    },
    Holding {
        object: u64,
        point: Vec2,
        side: f32,
        force: f32,
        motion: GripMotion,
    },
    Lost(GripLoss),
    Missed,
}

// Like a spider's foothold, a grip is tied to one instance of a collider.
// Terrain edits can replace the shape without changing its logical ID.
#[derive(Clone, Copy)]
pub(super) struct Hold {
    collider: ColliderId,
    handle: ColliderHandle,
}

impl Hold {
    fn still_attached(&mut self, world: &PhysicsWorld, point: Vec2) -> bool {
        let Some(handle) = world.collider_handle(self.collider) else {
            return false;
        };
        if self.handle == handle {
            return true;
        }
        // Only recheck a replacement. A point on an angular face can
        // project slightly inside the shape as it turns.
        self.handle = handle;
        world
            .nearest_boundary_point(self.collider, point)
            .is_some_and(|(surface, inside)| inside || surface.distance_to(point) <= 0.01)
    }
}

impl SpacelingAssembly {
    fn grip_id(&self) -> JointId {
        JointId::new(self.body.entity, JointRole::new(30))
    }

    /// Pass no targets while queries are unavailable. A live grip and its
    /// loss remain observable even then.
    pub fn observe_hand(
        &self,
        world: &PhysicsWorld,
        facing: f32,
        targets: Option<impl Fn(ColliderId) -> bool>,
    ) -> Option<HandObservation> {
        if let Some(grip) = self.grip(world) {
            return Some(HandObservation::Holding {
                object: grip.collider.entity.value(),
                point: grip.point,
                side: grip.side,
                force: grip.force,
                motion: grip.motion,
            });
        }
        if let Some(loss) = self.grip_loss() {
            return Some(HandObservation::Lost(loss));
        }
        let (id, point) = self.grip_target(world, facing, targets?)?;
        Some(HandObservation::Reachable {
            object: id.entity.value(),
            point,
        })
    }

    fn nearby_handles(
        &self,
        world: &PhysicsWorld,
        center: Vec2,
        radius: f32,
        eligible: impl Fn(ColliderId) -> bool,
    ) -> Vec<ColliderId> {
        world
            .colliders_within(
                center,
                radius,
                NearbyOptions {
                    collision_groups: self.spec.collision_groups,
                    exclude_entity: Some(self.body.entity),
                    max_visited: 128,
                    max_found: 32,
                },
                eligible,
            )
            .colliders
    }

    /// Scan both sides from eye level. Ineligible solids still block sight.
    /// Like grip_target, query a completed physics step.
    pub fn visible_material(
        &self,
        world: &PhysicsWorld,
        eligible: impl Fn(ColliderId) -> bool,
    ) -> Vec<(u64, Vec2)> {
        const RANGE: f32 = 2.;
        let Some(pose) = world.motion(self.body) else {
            return Vec::new();
        };
        let eye = pose.position + Vec2::Y.rotate_radians(pose.angle) * self.spec.half_segment;
        // Nearby handles are nearest first. A broken patch of terrain
        // can have many colliders. Keep its first visible surface once.
        let mut seen = Vec::new();
        for id in self.nearby_handles(world, eye, RANGE, eligible) {
            let object = id.entity.value();
            if seen.iter().any(|(other, _)| *other == object) {
                continue;
            }
            let Some((surface, _)) = world.nearest_boundary_point(id, pose.position) else {
                continue;
            };
            let hit = world.cast_ray(
                eye,
                surface - eye,
                RayCastOptions {
                    collision_groups: self.spec.collision_groups,
                    exclude_entity: Some(self.body.entity),
                    max_distance: RANGE,
                    ..Default::default()
                },
            );
            if let Some(hit) = hit
                && hit.collider == id
            {
                seen.push((object, hit.point));
            }
        }
        seen
    }

    /// The closest reachable point among the solids this world lets a hand
    /// catch. Only query a completed physics step, as with `grip_point`.
    pub fn grip_target(
        &self,
        world: &PhysicsWorld,
        facing: f32,
        eligible: impl Fn(ColliderId) -> bool,
    ) -> Option<(ColliderId, Vec2)> {
        let center = world.motion(self.body)?.position;
        self.nearby_handles(world, center, REACH, eligible)
            .into_iter()
            .filter_map(|id| self.grip_point(world, id, facing).map(|p| (id, p)))
            .min_by(|(a, p), (b, q)| {
                p.distance_to(center)
                    .total_cmp(&q.distance_to(center))
                    .then(a.cmp(b))
            })
    }

    /// While dragging, back away without turning the suit away from its load.
    /// The host owns button edges and which objects are available.
    pub fn control_grip(
        &mut self,
        world: &mut PhysicsWorld,
        facing: &mut f32,
        walk: f32,
        toggle: bool,
        eligible: impl Fn(ColliderId) -> bool,
    ) {
        if let Some(grip) = self.grip(world) {
            *facing = grip.side;
            if toggle {
                self.release_grip(world);
            }
            return;
        }
        turn_with_walk(facing, walk);
        if toggle && let Some((collider, point)) = self.grip_target(world, *facing, eligible) {
            self.close_grip(world, collider, point, *facing);
        }
    }

    /// The host chooses which solids are handles. Query between steps,
    /// before moving anything, so the sight line and the shape agree.
    pub fn grip_point(
        &self,
        world: &PhysicsWorld,
        collider: ColliderId,
        facing: f32,
    ) -> Option<Vec2> {
        self.reachable_surface(world, collider, facing, None)
    }

    fn free_hand(&self, world: &PhysicsWorld, facing: f32) -> Option<(Vec2, Vec2)> {
        if self.balance != SpacelingBalance::Balanced
            || !facing.is_finite()
            || facing == 0.0
            || self.harness(world).is_some()
            || self.grip(world).is_some()
        {
            return None;
        }
        let motion = world.motion(self.body)?;
        let forward = Vec2::from_radians(motion.angle) * facing.signum();
        Some((motion.position, forward))
    }

    fn hand_ray(&self, distance: f32) -> RayCastOptions {
        RayCastOptions {
            exclude_entity: Some(self.body.entity),
            collision_groups: self.spec.collision_groups,
            max_distance: distance,
            ..Default::default()
        }
    }

    /// Reach a small object without a collider, such as a falling seed.
    /// A solid anywhere between the suit and the object blocks the hand.
    pub fn can_reach_point(&self, world: &PhysicsWorld, facing: f32, point: Vec2) -> bool {
        let Some((center, forward)) = self.free_hand(world, facing) else {
            return false;
        };
        let offset = point - center;
        let distance = offset.length();
        distance <= REACH
            && offset.dot(forward) > 0.0
            && world
                .cast_ray(center, offset, self.hand_ray(distance))
                .is_none()
    }

    /// Aim at the work itself when a particular spot on the surface
    /// matters. For an ordinary grip, reach from the near shoulder.
    pub(super) fn reachable_surface(
        &self,
        world: &PhysicsWorld,
        collider: ColliderId,
        facing: f32,
        target: Option<Vec2>,
    ) -> Option<Vec2> {
        if collider.entity == self.body.entity {
            return None;
        }
        let (center, forward) = self.free_hand(world, facing)?;
        let shoulder = center + forward * self.spec.radius;
        let (point, _) = world.nearest_boundary_point(collider, target.unwrap_or(shoulder))?;
        let offset = point - center;
        let distance = offset.length();
        if distance > REACH || offset.dot(forward) <= 0.0 {
            return None;
        }
        // Requiring a hit also rejects sensors and incompatible groups.
        // Cast out to REACH so broad-phase AABBs on moving bodies at 1 m
        // length_unit and shallow grazing rays at planetary coordinates still
        // reach narrow-phase without losing sightline or reach bounds.
        let hit = world.cast_ray(center, offset, self.hand_ray(REACH))?;
        (hit.collider == collider && hit.distance <= REACH).then_some(hit.point)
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
        self.close_grip(world, collider, point, facing)
    }

    fn close_grip(
        &mut self,
        world: &mut PhysicsWorld,
        collider: ColliderId,
        point: Vec2,
        facing: f32,
    ) -> bool {
        let (Some(body), Some(handle)) = (
            world.collider_body(collider),
            world.collider_handle(collider),
        ) else {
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
        self.held = Some(Hold { collider, handle });
        self.pull = Pull::default();
        self.lost_grip = None;
        true
    }

    pub fn grip(&self, world: &PhysicsWorld) -> Option<GripSnapshot> {
        let collider = self.held?.collider;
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
            motion: self.pull.motion,
        })
    }

    pub fn release_grip(&mut self, world: &mut PhysicsWorld) -> bool {
        self.pull = Pull::default();
        self.held.take().is_some() && world.remove_joint(self.grip_id())
    }

    /// Brief feedback on an involuntary release. An intentional release is silent.
    pub fn grip_loss(&self) -> Option<GripLoss> {
        self.lost_grip.map(|(cause, _)| cause)
    }

    pub(super) fn lose_grip(&mut self, world: &mut PhysicsWorld, cause: GripLoss) {
        self.release_grip(world);
        self.lost_grip = Some((cause, 1.0));
    }

    pub(super) fn check_grip(
        &mut self,
        world: &mut PhysicsWorld,
        snapshot: &SpacelingSnapshot,
        walk: f32,
        dt: f32,
    ) {
        if let Some((cause, left)) = self.lost_grip {
            self.lost_grip = (left > dt).then_some((cause, left - dt));
        }
        let grip = self.grip(world);
        let Some(held) = &mut self.held else {
            return;
        };
        let Some(grip) = grip.filter(|grip| held.still_attached(world, grip.point)) else {
            self.lose_grip(world, GripLoss::Removed);
            return;
        };
        if grip.point.distance_to(snapshot.motion.position) > SLIP {
            self.lose_grip(world, GripLoss::Slipped);
            return;
        }
        self.pull = self
            .measure_pull(world, snapshot, grip.collider, walk, dt)
            .unwrap_or_default();
    }
}
