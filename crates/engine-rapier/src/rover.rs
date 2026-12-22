//! Domain assembly helpers for a wheeled rover on circular terrain.

use engine_core::Vec2;
use rapier2d::prelude::{JointAxesMask, JointAxis, MotorModel, PinSlotJointBuilder, Vector};
use serde::{Deserialize, Serialize};

use crate::world::{
    BodyId, BodyKind, BodyMotion, BodyRole, BodySpec, ColliderId, ColliderRole, ColliderSpec,
    CollisionGroups, ContactPoint, JointId, JointRole, PhysicsId, PhysicsWorld,
};

const PLANET_BODY_ROLE: BodyRole = BodyRole::new(10);
const PLANET_SURFACE_ROLE: ColliderRole = ColliderRole::new(10);
pub(crate) const ROVER_CHASSIS_BODY_ROLE: BodyRole = BodyRole::new(20);
const ROVER_LEFT_WHEEL_BODY_ROLE: BodyRole = BodyRole::new(21);
const ROVER_RIGHT_WHEEL_BODY_ROLE: BodyRole = BodyRole::new(22);
const ROVER_CHASSIS_COLLIDER_ROLE: ColliderRole = ColliderRole::new(20);
const ROVER_WHEEL_COLLIDER_ROLE: ColliderRole = ColliderRole::new(21);
const ROVER_LEFT_SUSPENSION_ROLE: JointRole = JointRole::new(20);
const ROVER_RIGHT_SUSPENSION_ROLE: JointRole = JointRole::new(21);
const MIN_SUPPORT_ALIGNMENT: f32 = 0.25;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlanetSpec {
    pub center: Vec2,
    pub radius: f32,
    pub angle: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BumpSpec {
    /// Counter-clockwise surface angle, where zero points along world +X.
    pub surface_angle: f32,
    /// Half-width of the bump where it meets the planet surface.
    pub half_width: f32,
    /// Half of the bump's height above the planet surface.
    pub half_height: f32,
}

impl BumpSpec {
    const EMBED_RATIO: f32 = 0.35;

    /// Local-space trapezoid used by collision and presentation.
    pub fn local_vertices(self) -> [Vec2; 4] {
        let top_half_width = self.half_width * 0.1;
        [
            Vec2::new(-self.half_width, -self.half_height),
            Vec2::new(self.half_width, -self.half_height),
            Vec2::new(top_half_width, self.half_height),
            Vec2::new(-top_half_width, self.half_height),
        ]
    }

    pub fn radial_center_distance(self, planet_radius: f32) -> f32 {
        planet_radius + self.half_height * (1.0 - Self::EMBED_RATIO)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RoverSpec {
    /// Counter-clockwise surface angle, where zero points along world +X.
    pub surface_angle: f32,
    pub chassis_half_width: f32,
    pub chassis_half_height: f32,
    pub chassis_density: f32,
    pub wheel_radius: f32,
    pub wheel_density: f32,
    pub wheel_offset: f32,
    pub suspension_anchor_height: f32,
    pub suspension_rest_length: f32,
    pub suspension_travel: f32,
    pub suspension_stiffness: f32,
    pub suspension_damping: f32,
    pub suspension_max_force: f32,
    pub wheel_target_speed: f32,
    pub wheel_motor_torque: f32,
    pub wheel_brake_torque: f32,
    /// Velocity-error damping for the force-based drive motor.
    pub wheel_motor_damping: f32,
    /// Optional brake damping override; otherwise inherits drive damping.
    pub wheel_brake_damping: Option<f32>,
    pub collision_groups: CollisionGroups,
}

impl Default for RoverSpec {
    fn default() -> Self {
        Self {
            surface_angle: std::f32::consts::FRAC_PI_2,
            chassis_half_width: 2.2,
            chassis_half_height: 0.6,
            chassis_density: 1.0,
            wheel_radius: 0.75,
            wheel_density: 0.8,
            wheel_offset: 1.45,
            suspension_anchor_height: -0.35,
            suspension_rest_length: 0.85,
            suspension_travel: 0.35,
            suspension_stiffness: 240.0,
            suspension_damping: 24.0,
            suspension_max_force: 300.0,
            wheel_target_speed: 7.0,
            wheel_motor_torque: 80.0,
            wheel_brake_torque: 100.0,
            wheel_motor_damping: 1.0,
            wheel_brake_damping: None,
            collision_groups: CollisionGroups::ALL,
        }
    }
}

/// Initial placement for a rover assembly independent of terrain or gravity.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RoverSpawnPose {
    /// Midpoint between the two wheel centers.
    pub wheel_center: Vec2,
    /// Direction from the wheel line toward the chassis, in radians.
    pub up_angle: f32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RoverControl {
    pub throttle: f32,
    pub brake: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RoverSnapshot {
    pub chassis: BodyMotion,
    pub wheels: [BodyMotion; 2],
    pub suspension_anchors: [Vec2; 2],
    pub suspension_lengths: [f32; 2],
    pub grounded_wheels: [bool; 2],
    pub support_normal: Option<Vec2>,
    pub max_support_impulse: f32,
    pub contacts: Vec<ContactPoint>,
}

impl RoverSnapshot {
    pub fn grounded_wheel_count(&self) -> usize {
        self.grounded_wheels
            .into_iter()
            .filter(|grounded| *grounded)
            .count()
    }

    pub fn is_grounded(&self) -> bool {
        self.grounded_wheels.into_iter().any(|grounded| grounded)
    }
}

struct RoverSupportState {
    grounded_wheels: [bool; 2],
    normal: Option<Vec2>,
    max_impulse: f32,
    wheel_contacts: Vec<ContactPoint>,
}

/// Stable description of one kinematic circular planet assembly.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanetAssembly {
    entity: PhysicsId,
    body: BodyId,
}

impl PlanetAssembly {
    pub fn insert(
        physics: &mut PhysicsWorld,
        entity: PhysicsId,
        spec: PlanetSpec,
        bumps: &[BumpSpec],
    ) -> Option<Self> {
        if physics.contains_entity(entity)
            || !valid_planet_spec(spec)
            || bumps.iter().copied().any(|bump| !valid_bump_spec(bump))
        {
            return None;
        }

        let body = BodyId::new(entity, PLANET_BODY_ROLE);
        let mut surface =
            ColliderSpec::ball(ColliderId::new(entity, PLANET_SURFACE_ROLE, 0), spec.radius);
        surface.friction = 1.25;
        surface.restitution = 0.0;
        if !physics.insert_body(
            body,
            BodySpec {
                kind: BodyKind::KinematicPosition,
                position: spec.center,
                angle: spec.angle,
                ..BodySpec::default()
            },
            &[surface],
        ) {
            return None;
        }

        for (index, bump) in bumps.iter().copied().enumerate() {
            let normal = Vec2::new(
                libm::cosf(bump.surface_angle),
                libm::sinf(bump.surface_angle),
            );
            let mut collider = ColliderSpec::convex_polygon(
                ColliderId::new(entity, PLANET_SURFACE_ROLE, u16::try_from(index + 1).ok()?),
                bump.local_vertices().to_vec(),
            );
            collider.local_position = normal * bump.radial_center_distance(spec.radius);
            collider.local_angle = bump.surface_angle - std::f32::consts::FRAC_PI_2;
            collider.friction = 1.25;
            collider.restitution = 0.0;
            if !physics.insert_collider(body, &collider) {
                physics.remove_entity(entity);
                return None;
            }
        }

        Some(Self { entity, body })
    }

    pub fn entity(&self) -> PhysicsId {
        self.entity
    }

    pub fn body(&self) -> BodyId {
        self.body
    }

    pub fn set_next_pose(&self, physics: &mut PhysicsWorld, center: Vec2, angle: f32) -> bool {
        physics.set_next_kinematic_pose(self.body, center, angle)
    }
}

/// Stable IDs and controller parameters for one articulated rover.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoverAssembly {
    entity: PhysicsId,
    chassis: BodyId,
    wheels: [BodyId; 2],
    chassis_collider: ColliderId,
    wheel_colliders: [ColliderId; 2],
    suspension_joints: [JointId; 2],
    suspension_anchors: [Vec2; 2],
    target_wheel_speed: f32,
    motor_torque: f32,
    brake_torque: f32,
    #[serde(default = "default_motor_damping")]
    motor_damping: f32,
    #[serde(default = "default_motor_damping")]
    brake_damping: f32,
}

fn default_motor_damping() -> f32 {
    1.0
}

impl RoverAssembly {
    pub fn insert(
        physics: &mut PhysicsWorld,
        entity: PhysicsId,
        planet: &PlanetAssembly,
        planet_spec: PlanetSpec,
        spec: RoverSpec,
    ) -> Option<Self> {
        if entity == planet.entity() || !physics.contains_body(planet.body()) {
            return None;
        }

        let normal = Vec2::new(
            libm::cosf(spec.surface_angle),
            libm::sinf(spec.surface_angle),
        );
        let wheel_surface_distance = planet_spec.radius + spec.wheel_radius + 0.03;
        let wheel_center = planet_spec.center + normal * wheel_surface_distance;
        Self::insert_at(
            physics,
            entity,
            RoverSpawnPose {
                wheel_center,
                up_angle: spec.surface_angle,
            },
            spec,
        )
    }

    /// Insert the articulated assembly at an arbitrary world pose.
    ///
    /// No terrain or gravity source is required. This keeps rover mechanics
    /// reusable for free-space vehicles and for worlds whose attractors are
    /// created independently from their collision geometry.
    pub fn insert_at(
        physics: &mut PhysicsWorld,
        entity: PhysicsId,
        pose: RoverSpawnPose,
        spec: RoverSpec,
    ) -> Option<Self> {
        if physics.contains_entity(entity)
            || !pose.wheel_center.x.is_finite()
            || !pose.wheel_center.y.is_finite()
            || !pose.up_angle.is_finite()
            || !valid_rover_spec(spec)
        {
            return None;
        }

        let normal = Vec2::new(libm::cosf(pose.up_angle), libm::sinf(pose.up_angle));
        let tangent_angle = pose.up_angle - std::f32::consts::FRAC_PI_2;
        let wheel_center = pose.wheel_center;
        let anchor_to_center = spec.suspension_rest_length - spec.suspension_anchor_height;
        let chassis_center = wheel_center + normal * anchor_to_center;

        let chassis = BodyId::new(entity, ROVER_CHASSIS_BODY_ROLE);
        let chassis_collider = ColliderId::new(entity, ROVER_CHASSIS_COLLIDER_ROLE, 0);
        let mut chassis_shape = ColliderSpec::cuboid(
            chassis_collider,
            spec.chassis_half_width,
            spec.chassis_half_height,
        );
        chassis_shape.density = spec.chassis_density;
        chassis_shape.friction = 0.7;
        chassis_shape.restitution = 0.0;
        chassis_shape.collision_groups = spec.collision_groups;
        chassis_shape.solver_groups = spec.collision_groups;
        if !physics.insert_body(
            chassis,
            BodySpec {
                position: chassis_center,
                angle: tangent_angle,
                linear_damping: 0.05,
                angular_damping: 0.25,
                ccd_enabled: true,
                additional_solver_iterations: 4,
                ..BodySpec::default()
            },
            &[chassis_shape],
        ) {
            return None;
        }

        let suspension_anchors = [
            Vec2::new(-spec.wheel_offset, spec.suspension_anchor_height),
            Vec2::new(spec.wheel_offset, spec.suspension_anchor_height),
        ];
        let tangent = Vec2::new(libm::cosf(tangent_angle), libm::sinf(tangent_angle));
        let wheels = [
            BodyId::new(entity, ROVER_LEFT_WHEEL_BODY_ROLE),
            BodyId::new(entity, ROVER_RIGHT_WHEEL_BODY_ROLE),
        ];
        let wheel_colliders = [
            ColliderId::new(entity, ROVER_WHEEL_COLLIDER_ROLE, 0),
            ColliderId::new(entity, ROVER_WHEEL_COLLIDER_ROLE, 1),
        ];
        let suspension_joints = [
            JointId::new(entity, ROVER_LEFT_SUSPENSION_ROLE),
            JointId::new(entity, ROVER_RIGHT_SUSPENSION_ROLE),
        ];

        for index in 0..2 {
            let side = if index == 0 { -1.0 } else { 1.0 };
            let mut wheel_shape = ColliderSpec::ball(wheel_colliders[index], spec.wheel_radius);
            wheel_shape.density = spec.wheel_density;
            wheel_shape.friction = 1.6;
            wheel_shape.restitution = 0.0;
            wheel_shape.collision_groups = spec.collision_groups;
            wheel_shape.solver_groups = spec.collision_groups;
            if !physics.insert_body(
                wheels[index],
                BodySpec {
                    position: wheel_center + tangent * (side * spec.wheel_offset),
                    angle: tangent_angle,
                    linear_damping: 0.02,
                    angular_damping: 0.01,
                    ccd_enabled: true,
                    additional_solver_iterations: 4,
                    ..BodySpec::default()
                },
                &[wheel_shape],
            ) {
                physics.remove_entity(entity);
                return None;
            }

            let mut suspension = PinSlotJointBuilder::new(Vector::new(0.0, -1.0))
                .local_anchor1(Vector::new(
                    suspension_anchors[index].x,
                    suspension_anchors[index].y,
                ))
                .local_anchor2(Vector::ZERO)
                .limits([
                    spec.suspension_rest_length - spec.suspension_travel,
                    spec.suspension_rest_length + spec.suspension_travel,
                ])
                .motor_position(
                    spec.suspension_rest_length,
                    spec.suspension_stiffness,
                    spec.suspension_damping,
                )
                .motor_max_force(spec.suspension_max_force)
                .contacts_enabled(false)
                .build();
            suspension
                .data
                .set_motor_model(JointAxis::LinX, MotorModel::ForceBased);
            if !physics.insert_raw_joint(
                suspension_joints[index],
                chassis,
                wheels[index],
                suspension.into(),
            ) {
                physics.remove_entity(entity);
                return None;
            }
        }

        Some(Self {
            entity,
            chassis,
            wheels,
            chassis_collider,
            wheel_colliders,
            suspension_joints,
            suspension_anchors,
            target_wheel_speed: spec.wheel_target_speed,
            motor_torque: spec.wheel_motor_torque,
            brake_torque: spec.wheel_brake_torque,
            motor_damping: spec.wheel_motor_damping,
            brake_damping: spec.wheel_brake_damping.unwrap_or(spec.wheel_motor_damping),
        })
    }

    pub fn entity(&self) -> PhysicsId {
        self.entity
    }

    pub fn bodies(&self) -> [BodyId; 3] {
        [self.chassis, self.wheels[0], self.wheels[1]]
    }

    pub fn chassis_collider(&self) -> ColliderId {
        self.chassis_collider
    }

    pub fn wheel_colliders(&self) -> [ColliderId; 2] {
        self.wheel_colliders
    }

    /// Leave the three bodies in place with their own velocities but
    /// release both springs and motors. The wheels overlap the chassis
    /// in side view. Keep them in the same collision piece so the overlap
    /// cannot launch the wreck when the joints go away.
    pub fn release_wheels(&self, physics: &mut PhysicsWorld, piece: u64) {
        physics.join_piece(self.entity, piece);
        for joint in self.suspension_joints {
            physics.remove_joint(joint);
        }
    }

    pub fn set_control(&self, physics: &mut PhysicsWorld, control: RoverControl) -> bool {
        let throttle = if control.throttle.is_finite() {
            control.throttle.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        for joint_id in self.suspension_joints {
            let Some(joint) = physics.impulse_joint_mut(joint_id) else {
                return false;
            };
            if control.brake {
                joint
                    .data
                    .set_motor_velocity(JointAxis::AngX, 0.0, self.brake_damping)
                    .set_motor_max_force(JointAxis::AngX, self.brake_torque);
                joint
                    .data
                    .set_motor_model(JointAxis::AngX, MotorModel::ForceBased);
            } else if throttle.abs() > f32::EPSILON {
                joint
                    .data
                    .set_motor_velocity(
                        JointAxis::AngX,
                        -throttle * self.target_wheel_speed,
                        self.motor_damping,
                    )
                    .set_motor_max_force(JointAxis::AngX, self.motor_torque);
                joint
                    .data
                    .set_motor_model(JointAxis::AngX, MotorModel::ForceBased);
            } else {
                joint.data.motor_axes.remove(JointAxesMask::ANG_X);
            }
        }
        true
    }

    pub fn apply_acceleration_field(
        &self,
        physics: &mut PhysicsWorld,
        acceleration_at: impl Fn(Vec2) -> Vec2,
    ) -> bool {
        for body in self.bodies() {
            let Some(motion) = physics.motion(body) else {
                return false;
            };
            let acceleration = acceleration_at(motion.position);
            if !physics.apply_acceleration(body, acceleration, true) {
                return false;
            }
        }
        true
    }

    /// Apply one mass-independent takeoff velocity to the complete assembly.
    ///
    /// The direction is the average supporting wheel-contact normal aligned
    /// with the chassis' local up axis. Applying the same velocity change to
    /// all three bodies preserves their relative motion and leaves Rapier's
    /// suspension joints authoritative.
    pub fn apply_jump_velocity(&self, physics: &mut PhysicsWorld, speed: f32) -> Option<Vec2> {
        if !speed.is_finite()
            || speed <= 0.0
            || self
                .bodies()
                .into_iter()
                .any(|body| !physics.contains_body(body))
        {
            return None;
        }

        let chassis = physics.motion(self.chassis)?;
        let direction = self.support_state(physics, chassis).normal?;
        let delta_velocity = direction * speed;
        for body in self.bodies() {
            if !physics.apply_velocity_delta(body, delta_velocity, true) {
                return None;
            }
        }
        Some(direction)
    }

    pub fn snapshot(&self, physics: &PhysicsWorld) -> Option<RoverSnapshot> {
        self.snapshot_with_budget(physics, None)
    }

    /// Bounded presentation snapshot. Impulse events are omitted to avoid a
    /// global event scan; existing rover/Scorched snapshots retain that metric.
    pub fn snapshot_bounded(&self, physics: &PhysicsWorld, budget: usize) -> Option<RoverSnapshot> {
        self.snapshot_with_budget(physics, Some(budget))
    }

    fn snapshot_with_budget(
        &self,
        physics: &PhysicsWorld,
        budget: Option<usize>,
    ) -> Option<RoverSnapshot> {
        let chassis = physics.motion(self.chassis)?;
        let wheels = [
            physics.motion(self.wheels[0])?,
            physics.motion(self.wheels[1])?,
        ];
        let suspension_anchors = self
            .suspension_anchors
            .map(|anchor| chassis.position + anchor.rotate_radians(chassis.angle));
        let suspension_lengths =
            [0, 1].map(|index| suspension_anchors[index].distance_to(wheels[index].position));
        let remaining = std::cell::Cell::new(budget.unwrap_or(0));
        let support = if budget.is_some() {
            let mut grounded_wheels = [false; 2];
            let mut normal_sum = Vec2::ZERO;
            let mut wheel_contacts = Vec::new();
            for (index, collider) in self.wheel_colliders.into_iter().enumerate() {
                for contact in physics.surface_contacts_bounded(collider, &remaining) {
                    let support_normal = contact.normal.normalized();
                    if support_normal.dot(Vec2::Y.rotate_radians(chassis.angle))
                        >= MIN_SUPPORT_ALIGNMENT
                    {
                        grounded_wheels[index] = true;
                        normal_sum += support_normal;
                    }
                    wheel_contacts.push(ContactPoint {
                        position: contact.position,
                        normal: -contact.normal,
                    });
                }
            }
            RoverSupportState {
                grounded_wheels,
                normal: (normal_sum.length_squared() > f32::EPSILON)
                    .then(|| normal_sum.normalized()),
                max_impulse: 0.0,
                wheel_contacts,
            }
        } else {
            self.support_state(physics, chassis)
        };
        let mut contacts = support.wheel_contacts;
        if budget.is_some() {
            contacts.extend(
                physics
                    .surface_contacts_bounded(self.chassis_collider, &remaining)
                    .map(|contact| ContactPoint {
                        position: contact.position,
                        normal: -contact.normal,
                    }),
            );
        } else {
            contacts.extend(physics.contact_points(self.chassis_collider));
        }
        Some(RoverSnapshot {
            chassis,
            wheels,
            suspension_anchors,
            suspension_lengths,
            grounded_wheels: support.grounded_wheels,
            support_normal: support.normal,
            max_support_impulse: support.max_impulse,
            contacts,
        })
    }

    pub fn remove(self, physics: &mut PhysicsWorld) -> bool {
        physics.remove_entity(self.entity)
    }

    fn support_state(&self, physics: &PhysicsWorld, chassis: BodyMotion) -> RoverSupportState {
        let chassis_up = Vec2::Y.rotate_radians(chassis.angle);
        let mut grounded_wheels = [false; 2];
        let mut normal_sum = Vec2::ZERO;
        let mut wheel_contacts = Vec::new();

        for (index, collider) in self.wheel_colliders.into_iter().enumerate() {
            for contact in physics.contact_points(collider) {
                let support_normal = -contact.normal.normalized();
                if support_normal.dot(chassis_up) >= MIN_SUPPORT_ALIGNMENT {
                    grounded_wheels[index] = true;
                    normal_sum += support_normal;
                }
                wheel_contacts.push(contact);
            }
        }

        let normal = (normal_sum.length_squared() > f32::EPSILON).then(|| normal_sum.normalized());
        let mut max_impulse = 0.0_f32;
        for event in physics.contact_events() {
            for collider in self.wheel_colliders {
                let support_normal = if event.collider_a == collider {
                    -event.normal
                } else if event.collider_b == collider {
                    event.normal
                } else {
                    continue;
                };
                if support_normal.normalized().dot(chassis_up) >= MIN_SUPPORT_ALIGNMENT {
                    max_impulse = max_impulse.max(event.impulse_magnitude);
                }
            }
        }

        RoverSupportState {
            grounded_wheels,
            normal,
            max_impulse,
            wheel_contacts,
        }
    }
}

fn valid_planet_spec(spec: PlanetSpec) -> bool {
    spec.center.x.is_finite()
        && spec.center.y.is_finite()
        && spec.radius.is_finite()
        && spec.radius > 0.0
        && spec.angle.is_finite()
}

fn valid_bump_spec(spec: BumpSpec) -> bool {
    spec.surface_angle.is_finite()
        && spec.half_width.is_finite()
        && spec.half_width > 0.0
        && spec.half_height.is_finite()
        && spec.half_height > 0.0
}

fn valid_rover_spec(spec: RoverSpec) -> bool {
    [
        spec.surface_angle,
        spec.chassis_half_width,
        spec.chassis_half_height,
        spec.chassis_density,
        spec.wheel_radius,
        spec.wheel_density,
        spec.wheel_offset,
        spec.suspension_rest_length,
        spec.suspension_travel,
        spec.suspension_stiffness,
        spec.suspension_damping,
        spec.suspension_max_force,
        spec.wheel_target_speed,
        spec.wheel_motor_torque,
        spec.wheel_brake_torque,
        spec.wheel_motor_damping,
    ]
    .into_iter()
    .all(|value| value.is_finite() && value > 0.0)
        && spec
            .wheel_brake_damping
            .is_none_or(|value| value.is_finite() && value > 0.0)
        && spec.suspension_anchor_height.is_finite()
        && spec.suspension_travel < spec.suspension_rest_length
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::{PhysicsWorld, PhysicsWorldConfig};

    const PLANET: PhysicsId = PhysicsId::new(1);
    const ROVER: PhysicsId = PhysicsId::new(2);

    #[test]
    fn configurable_mass_and_motor_damping_validate_and_round_trip() {
        let mut physics = PhysicsWorld::new(PhysicsWorldConfig::default());
        let pose = RoverSpawnPose {
            wheel_center: Vec2::Y,
            up_angle: std::f32::consts::FRAC_PI_2,
        };
        for spec in [
            RoverSpec {
                chassis_density: 0.0,
                ..Default::default()
            },
            RoverSpec {
                wheel_density: f32::NAN,
                ..Default::default()
            },
            RoverSpec {
                wheel_motor_damping: -1.0,
                ..Default::default()
            },
            RoverSpec {
                wheel_brake_damping: Some(f32::NAN),
                ..Default::default()
            },
        ] {
            assert!(RoverAssembly::insert_at(&mut physics, ROVER, pose, spec).is_none());
            assert!(!physics.contains_entity(ROVER));
        }
        let spec = RoverSpec {
            chassis_density: 10.0,
            wheel_density: 2.2,
            wheel_motor_damping: 80.0,
            wheel_brake_damping: Some(800.0),
            ..Default::default()
        };
        let rover = RoverAssembly::insert_at(&mut physics, ROVER, pose, spec).unwrap();
        assert!(physics.body_mass(rover.bodies()[0]).unwrap() > 50.0);
        let bytes = bincode::serialize(&rover).unwrap();
        let decoded: RoverAssembly = bincode::deserialize(&bytes).unwrap();
        assert_eq!(bincode::serialize(&decoded).unwrap(), bytes);
        let mut replay = physics.clone();
        for brake in [false, true] {
            let control = RoverControl {
                throttle: 1.0,
                brake,
            };
            for _ in 0..30 {
                rover.set_control(&mut physics, control);
                decoded.set_control(&mut replay, control);
                physics.step(1.0 / 60.0);
                replay.step(1.0 / 60.0);
            }
        }
        assert_eq!(
            physics.snapshot_bytes().unwrap(),
            replay.snapshot_bytes().unwrap()
        );
    }

    fn gravity(position: Vec2) -> Vec2 {
        let inward = -position;
        if inward.length_squared() > f32::EPSILON {
            inward.normalized() * 18.0
        } else {
            Vec2::ZERO
        }
    }

    fn test_world() -> (PhysicsWorld, PlanetSpec, PlanetAssembly, RoverAssembly) {
        test_world_with_bumps(&[])
    }

    fn test_world_with_bumps(
        bumps: &[BumpSpec],
    ) -> (PhysicsWorld, PlanetSpec, PlanetAssembly, RoverAssembly) {
        let mut physics = PhysicsWorld::new(PhysicsWorldConfig {
            solver_iterations: 8,
            internal_stabilization_iterations: 2,
            max_ccd_substeps: 2,
            collect_events: true,
            ..PhysicsWorldConfig::default()
        });
        let planet_spec = PlanetSpec {
            center: Vec2::ZERO,
            radius: 20.0,
            angle: 0.0,
        };
        let planet = PlanetAssembly::insert(&mut physics, PLANET, planet_spec, bumps).unwrap();
        let rover = RoverAssembly::insert(
            &mut physics,
            ROVER,
            &planet,
            planet_spec,
            RoverSpec::default(),
        )
        .unwrap();
        (physics, planet_spec, planet, rover)
    }

    fn step_rover(physics: &mut PhysicsWorld, rover: &RoverAssembly, control: RoverControl) {
        physics.clear_forces();
        assert!(rover.set_control(physics, control));
        assert!(rover.apply_acceleration_field(physics, gravity));
        physics.step(1.0 / 60.0);
    }

    fn settle_rover(physics: &mut PhysicsWorld, rover: &RoverAssembly) {
        for _ in 0..240 {
            step_rover(physics, rover, RoverControl::default());
        }
    }

    fn driven_suspension_excursion(
        mut physics: PhysicsWorld,
        rover: &RoverAssembly,
    ) -> (f32, RoverSnapshot) {
        settle_rover(&mut physics, rover);
        let mut minimum_length = f32::INFINITY;
        let mut maximum_length = 0.0_f32;
        for _ in 0..900 {
            step_rover(
                &mut physics,
                rover,
                RoverControl {
                    throttle: 0.7,
                    brake: false,
                },
            );
            let snapshot = rover.snapshot(&physics).unwrap();
            for length in snapshot.suspension_lengths {
                minimum_length = minimum_length.min(length);
                maximum_length = maximum_length.max(length);
            }
        }
        (
            maximum_length - minimum_length,
            rover.snapshot(&physics).unwrap(),
        )
    }

    #[test]
    fn assembly_uses_the_canonical_world_and_settles() {
        let (mut physics, _, _, rover) = test_world();
        settle_rover(&mut physics, &rover);
        let snapshot = rover.snapshot(&physics).unwrap();
        let bounded = rover.snapshot_bounded(&physics, 128).unwrap();
        assert_eq!(bounded.chassis, snapshot.chassis);
        assert_eq!(bounded.wheels, snapshot.wheels);
        assert_eq!(bounded.grounded_wheels, snapshot.grounded_wheels);
        assert_eq!(bounded.support_normal, snapshot.support_normal);
        let exhausted = rover.snapshot_bounded(&physics, 0).unwrap();
        assert!(exhausted.contacts.is_empty());
        assert!(!exhausted.is_grounded());
        assert_eq!(exhausted.chassis, snapshot.chassis);
        assert!(!snapshot.contacts.is_empty());
        assert!(snapshot.is_grounded());
        assert!(snapshot.support_normal.is_some());
        assert!(snapshot.chassis.position.length() > 20.0);
    }

    #[test]
    fn jump_uses_surface_support_and_preserves_articulated_motion() {
        let (mut physics, planet_spec, _, rover) = test_world();
        settle_rover(&mut physics, &rover);
        let before = rover
            .bodies()
            .map(|body| physics.motion(body).unwrap().linear_velocity);

        let jump_speed = 8.0;
        let direction = rover
            .apply_jump_velocity(&mut physics, jump_speed)
            .expect("a settled rover must have a supporting contact");
        let after = rover
            .bodies()
            .map(|body| physics.motion(body).unwrap().linear_velocity);
        let radial_up =
            (rover.snapshot(&physics).unwrap().chassis.position - planet_spec.center).normalized();

        assert!(direction.dot(radial_up) > 0.95);
        for index in 0..3 {
            let applied = after[index] - before[index];
            assert!((applied - direction * jump_speed).length() < 1.0e-4);
        }
    }

    #[test]
    fn wheel_motors_drive_around_the_curved_surface() {
        let (mut physics, _, _, rover) = test_world();
        settle_rover(&mut physics, &rover);
        let start = rover.snapshot(&physics).unwrap().chassis.position;
        let start_angle = libm::atan2f(start.y, start.x);

        for _ in 0..600 {
            step_rover(
                &mut physics,
                &rover,
                RoverControl {
                    throttle: 0.7,
                    brake: false,
                },
            );
        }

        let end = rover.snapshot(&physics).unwrap().chassis.position;
        let angular_travel = (libm::atan2f(end.y, end.x) - start_angle).abs();
        assert!(
            angular_travel > 0.35,
            "rover only traveled {angular_travel} radians"
        );
        assert!(
            (20.0..25.0).contains(&end.length()),
            "rover radius was {}",
            end.length()
        );
    }

    #[test]
    fn suspension_compresses_and_recovers_over_a_surface_bump() {
        let bump = BumpSpec {
            surface_angle: 1.08,
            half_width: 1.25,
            half_height: 0.32,
        };
        let (flat_physics, _, _, flat_rover) = test_world();
        let (bump_physics, _, _, bump_rover) = test_world_with_bumps(&[bump]);
        let (flat_excursion, _) = driven_suspension_excursion(flat_physics, &flat_rover);
        let (bump_excursion, snapshot) = driven_suspension_excursion(bump_physics, &bump_rover);

        assert!(
            bump_excursion > flat_excursion + 0.04,
            "bump excursion {bump_excursion} was too close to flat excursion {flat_excursion}"
        );
        assert!((20.0..25.0).contains(&snapshot.chassis.position.length()));
    }

    #[test]
    fn rover_completes_a_bumped_circumference_without_escaping() {
        let bump = BumpSpec {
            surface_angle: 1.08,
            half_width: 1.25,
            half_height: 0.32,
        };
        let (mut physics, _, _, rover) = test_world_with_bumps(&[bump]);
        settle_rover(&mut physics, &rover);

        let start = rover.snapshot(&physics).unwrap().chassis.position;
        let mut previous_angle = libm::atan2f(start.y, start.x);
        let mut accumulated_angle = 0.0_f32;
        for _ in 0..3600 {
            step_rover(
                &mut physics,
                &rover,
                RoverControl {
                    throttle: 0.7,
                    brake: false,
                },
            );
            let position = rover.snapshot(&physics).unwrap().chassis.position;
            assert!(
                (20.0..25.0).contains(&position.length()),
                "rover radius was {}",
                position.length()
            );
            let angle = libm::atan2f(position.y, position.x);
            let delta = (angle - previous_angle + std::f32::consts::PI)
                .rem_euclid(std::f32::consts::TAU)
                - std::f32::consts::PI;
            accumulated_angle += delta;
            previous_angle = angle;
        }

        assert!(
            accumulated_angle.abs() > std::f32::consts::TAU,
            "rover only traveled {accumulated_angle} radians"
        );
    }

    #[test]
    fn assembly_ids_remain_valid_across_world_snapshot_restore() {
        let (mut physics, _, _, rover) = test_world();
        for _ in 0..60 {
            physics.clear_forces();
            rover.apply_acceleration_field(&mut physics, gravity);
            physics.step(1.0 / 60.0);
        }
        let bytes = physics.snapshot_bytes().unwrap();
        let mut restored = PhysicsWorld::from_snapshot_bytes(&bytes).unwrap();

        for _ in 0..60 {
            physics.clear_forces();
            restored.clear_forces();
            rover.apply_acceleration_field(&mut physics, gravity);
            rover.apply_acceleration_field(&mut restored, gravity);
            physics.step(1.0 / 60.0);
            restored.step(1.0 / 60.0);
        }
        assert_eq!(rover.snapshot(&physics), rover.snapshot(&restored));
    }

    #[test]
    fn assembly_can_operate_without_a_planet_or_gravity() {
        let mut physics = PhysicsWorld::new(PhysicsWorldConfig::default());
        let rover = RoverAssembly::insert_at(
            &mut physics,
            ROVER,
            RoverSpawnPose {
                wheel_center: Vec2::new(12.0, -4.0),
                up_angle: 0.35,
            },
            RoverSpec::default(),
        )
        .unwrap();
        assert!(rover.set_control(
            &mut physics,
            RoverControl {
                throttle: 0.8,
                brake: false,
            },
        ));
        let initial_wheel_angle = rover.snapshot(&physics).unwrap().wheels[0].angle;

        for _ in 0..120 {
            physics.step(1.0 / 60.0);
        }

        let snapshot = rover.snapshot(&physics).unwrap();
        assert!(snapshot.contacts.is_empty());
        assert!(snapshot.chassis.position.x.is_finite());
        assert!(snapshot.chassis.position.y.is_finite());
        assert_ne!(snapshot.wheels[0].angle, initial_wheel_angle);
    }
}
