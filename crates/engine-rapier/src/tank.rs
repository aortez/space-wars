//! The sprung tank from Scorched Earth and the armor all three games share.
//! The host chooses collision groups and placement. The rover assembly
//! supplies the wheel joints, suspension and motors.

use crate::{
    rover::{ROVER_CHASSIS_BODY_ROLE, RoverSpec},
    world::{BodyRole, CollisionGroups},
};
use engine_material::{Material, Region, Section};

mod frame;
pub use frame::Frame;

/// Health is the percentage of the tank's one armor region still intact.
pub const FULL_HEALTH: f32 = 100.0;
pub const ARMOR: Material = engine_material::ARMOR;
/// Thickness into the screen and plate depth behind a struck face, in meters.
pub const ARMOR_SECTION: Section = Section::new(2.0, 0.2);
/// Scorched's original 9.36 m hull perimeter sets the amount of plate.
/// Changing the running gear or collision outline leaves that amount alone.
pub const ARMOR_VOLUME: f32 = 9.36 * ARMOR_SECTION.depth * ARMOR_SECTION.thickness;

/// Contact radius at a corner, from Scorched's 0.4 by 0.5 m chamfer.
pub const HULL_RADIUS: f32 = 0.5;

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

const WHEEL_RADIUS: f32 = 0.65;
const CHASSIS_HEIGHT: f32 = 0.9;

/// The stock 3.7 m tank. Dimensions and densities are at world scale.
pub fn spec(collision_groups: CollisionGroups) -> RoverSpec {
    RoverSpec {
        chassis_half_width: 1.6,
        chassis_half_height: CHASSIS_HEIGHT * 0.5,
        chassis_density: 10.0,
        wheel_radius: WHEEL_RADIUS,
        wheel_density: 2.2,
        wheel_offset: 1.2,
        suspension_anchor_height: -0.1,
        suspension_rest_length: 0.55,
        suspension_travel: 0.22,
        suspension_stiffness: 3_500.0,
        suspension_damping: 300.0,
        suspension_max_force: 2_400.0,
        wheel_target_speed: DRIVE_SPEED / WHEEL_RADIUS,
        wheel_motor_torque: 300.0,
        wheel_brake_torque: 120.0,
        wheel_motor_damping: 240.0,
        wheel_brake_damping: None,
        collision_groups,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        rover::{RoverAssembly, RoverSpawnPose},
        world::{PhysicsId, PhysicsWorld},
    };
    use engine_core::Vec2;

    #[test]
    fn armor_health_tracks_the_work_left_in_one_region() {
        let mut region = armor();
        assert_eq!(region.normalized_health(), FULL_HEALTH);
        assert_eq!(region.capacity(), 37_440.0);
        assert_eq!(region.absorb(9_360.0).unwrap(), 0.0);
        assert_eq!(region.normalized_health(), 75.0);
        assert_eq!(region.absorb(28_081.0).unwrap(), 1.0);
        assert!(region.failed());
    }

    #[test]
    fn assembled_tank_has_the_scorched_wheel_span_and_mass() {
        let mut world = PhysicsWorld::new(Default::default());
        let spec = spec(CollisionGroups::ALL);
        let tank = RoverAssembly::insert_at(
            &mut world,
            PhysicsId::new(1),
            RoverSpawnPose {
                wheel_center: Vec2::ZERO,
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
        assert!((mass(chassis) - 28.8).abs() < 0.001);
        assert_eq!(mass(left), mass(right));
        assert!((mass(chassis) + mass(left) + mass(right) - 34.64).abs() < 0.01);
        assert_eq!(spec.wheel_target_speed * spec.wheel_radius, DRIVE_SPEED);
    }
}
