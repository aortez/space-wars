//! The sprung tank from Scorched Earth and the armor all three games share.
//! The host chooses collision groups and placement. The rover assembly
//! supplies the wheel joints, suspension and motors.

use crate::{
    rover::{ROVER_CHASSIS_BODY_ROLE, RoverSpec},
    world::{BodyRole, CollisionGroups},
};
use engine_material::{Material, Region, Section};

mod frame;
pub use frame::{Frame, FrameLoad, FrameSupport, FrameWindow};

/// Health is the percentage of the tank's one armor region still intact.
pub const FULL_HEALTH: f32 = 100.0;
pub const ARMOR: Material = engine_material::ARMOR;
/// Thickness into the screen and plate depth behind a struck face, in meters.
pub const ARMOR_SECTION: Section = Section::new(2.0, 0.2);

const WHEEL_RADIUS: f32 = 0.65;
const WHEEL_OFFSET: f32 = 1.2;
const WHEEL_WIDTH: f32 = 0.8;
const CHASSIS_WIDTH: f32 = 3.2;
const CHASSIS_HEIGHT: f32 = 0.8;
const TURRET_RADIUS: f32 = engine_core::tank::TURRET_RADIUS;
/// Exact hollow shell area of the 3.2 by 0.8 m chassis wall of depth `d`
/// (without double-counting corners).
const CHASSIS_SHELL_AREA: f32 = CHASSIS_WIDTH * CHASSIS_HEIGHT
    - (CHASSIS_WIDTH - 2.0 * ARMOR_SECTION.depth) * (CHASSIS_HEIGHT - 2.0 * ARMOR_SECTION.depth);
/// Armor plate of the hollow 3.2 by 0.8 m chassis plus the hemispherical
/// turret dome (`2 * pi * r^2 * depth`).
pub const ARMOR_VOLUME: f32 = CHASSIS_SHELL_AREA * ARMOR_SECTION.thickness
    + 2.0 * std::f32::consts::PI * TURRET_RADIUS * TURRET_RADIUS * ARMOR_SECTION.depth;
/// Chassis mass is its armor plate's mass (`ARMOR_VOLUME * ARMOR.density`),
/// spread over the 2D chassis box.
const CHASSIS_DENSITY: f32 = ARMOR_VOLUME * ARMOR.density / (CHASSIS_WIDTH * CHASSIS_HEIGHT);
/// Each wheel axle carries two 0.4 m treads (`WHEEL_WIDTH`) in hull alloy.
const WHEEL_DENSITY: f32 = engine_material::HULL.density * WHEEL_WIDTH;

/// Contact radius at a hull corner.
pub const HULL_RADIUS: f32 = 0.5;

/// Ground-to-chassis-center height when settled on level ground at
/// [`crate::SURFACE_GRAVITY`].
pub const SETTLED_CHASSIS_HEIGHT: f32 = 1.1;

/// The chassis meets the ground at a corner. Each wheel meets it on its rim.
pub fn contact_radius(role: BodyRole, wheel_radius: f32) -> f32 {
    if role == ROVER_CHASSIS_BODY_ROLE {
        HULL_RADIUS
    } else {
        wheel_radius
    }
}

/// The chassis and both wheels draw on the same region.
pub fn armor() -> Region {
    Region::new(ARMOR, ARMOR_VOLUME).expect("valid tank armor")
}

/// Tangential speed at the rim of a fully powered wheel, in m/s.
pub const DRIVE_SPEED: f32 = 2.5;

/// The stock 3.7 m tank, standing ~1.5 m to the chassis top when settled.
/// Dimensions and densities are at world scale and derived from material laws.
pub fn spec(collision_groups: CollisionGroups) -> RoverSpec {
    RoverSpec {
        chassis_half_width: CHASSIS_WIDTH * 0.5,
        chassis_half_height: CHASSIS_HEIGHT * 0.5,
        chassis_density: CHASSIS_DENSITY,
        wheel_radius: WHEEL_RADIUS,
        wheel_density: WHEEL_DENSITY,
        wheel_offset: WHEEL_OFFSET,
        suspension_anchor_height: 0.0,
        suspension_rest_length: 0.52,
        suspension_travel: 0.25,
        suspension_stiffness: 3_500.0,
        suspension_damping: 300.0,
        suspension_max_force: 2_400.0,
        wheel_target_speed: DRIVE_SPEED / WHEEL_RADIUS,
        wheel_motor_torque: 300.0,
        wheel_brake_torque: 120.0,
        wheel_motor_damping: 240.0,
        wheel_brake_damping: Some(600.0),
        collision_groups,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        SURFACE_GRAVITY,
        rover::{RoverAssembly, RoverSpawnPose},
        world::{
            BodyId, BodyKind, BodyRole, BodySpec, ColliderId, ColliderRole, ColliderSpec,
            PhysicsId, PhysicsWorld, PhysicsWorldConfig,
        },
    };
    use engine_core::Vec2;

    #[test]
    fn armor_health_tracks_the_work_left_in_one_region() {
        let mut region = armor();
        assert_eq!(region.normalized_health(), FULL_HEALTH);
        let capacity = region.capacity();
        assert!((capacity - 34_109.3).abs() < 1.0, "capacity={capacity}");
        assert_eq!(region.absorb(capacity * 0.25).unwrap(), 0.0);
        assert!((region.normalized_health() - 75.0).abs() < 1.0e-4);
        let excess = region.absorb(region.remaining() + 1.0).unwrap();
        assert!((excess - 1.0).abs() < 1.0e-2, "excess={excess}");
        assert!(region.failed());
    }

    #[test]
    fn assembled_tank_has_the_shared_span_stance_and_material_mass() {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: Vec2::new(0.0, -SURFACE_GRAVITY),
            solver_iterations: 8,
            ..Default::default()
        });
        assert!(world.insert_body(
            BodyId::new(PhysicsId::new(10), BodyRole::PRIMARY),
            BodySpec {
                position: Vec2::new(0.0, -1.0),
                kind: BodyKind::Fixed,
                ..Default::default()
            },
            &[ColliderSpec::cuboid(
                ColliderId::new(PhysicsId::new(10), ColliderRole::PRIMARY, 0),
                10.0,
                1.0,
            )],
        ));
        let spec = spec(CollisionGroups::ALL);
        let tank = RoverAssembly::insert_at(
            &mut world,
            PhysicsId::new(1),
            RoverSpawnPose {
                wheel_center: Vec2::new(0.0, spec.wheel_radius + 0.01),
                up_angle: std::f32::consts::FRAC_PI_2,
            },
            spec,
        )
        .unwrap();
        let [chassis, left, right] = tank.bodies();
        assert_eq!(contact_radius(chassis.role, spec.wheel_radius), HULL_RADIUS);
        for wheel in [left, right] {
            assert_eq!(
                contact_radius(wheel.role, spec.wheel_radius),
                spec.wheel_radius
            );
        }
        let wheelbase = world
            .motion(left)
            .unwrap()
            .position
            .distance_to(world.motion(right).unwrap().position);
        assert!((wheelbase + 2.0 * spec.wheel_radius - 3.7).abs() < 1.0e-5);
        let mass = |body| world.body_mass(body).unwrap();
        let expected_chassis = ARMOR_VOLUME * ARMOR.density;
        assert!((mass(chassis) - expected_chassis).abs() < 0.001);
        assert_eq!(mass(left), mass(right));
        let total = mass(chassis) + mass(left) + mass(right);
        assert!((total - 33.02).abs() < 0.02, "total={total}");
        assert_eq!(spec.wheel_target_speed * spec.wheel_radius, DRIVE_SPEED);

        for _ in 0..90 {
            world.step(1.0 / 60.0);
        }
        let center_y = world.motion(chassis).unwrap().position.y;
        let top_y = center_y + spec.chassis_half_height;
        assert!(
            (center_y - SETTLED_CHASSIS_HEIGHT).abs() < 0.03,
            "settled center={center_y}"
        );
        assert!((top_y - 1.50).abs() < 0.03, "settled top={top_y}");
    }
}
