//! The sprung tank from Scorched Earth, also used by Clock's hosted duel.
//! The host chooses collision groups and placement. The rover assembly
//! supplies the wheel joints, suspension and motors.

use crate::{rover::RoverSpec, world::CollisionGroups};

/// Tangential speed at the rim of a fully powered wheel, in m/s.
pub const DRIVE_SPEED: f32 = 2.5;

const WHEEL_RADIUS: f32 = 0.65;

/// The stock 3.7 m tank. Dimensions and densities are at world scale.
pub fn spec(collision_groups: CollisionGroups) -> RoverSpec {
    RoverSpec {
        chassis_half_width: 1.6,
        chassis_half_height: 0.45,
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
