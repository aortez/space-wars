//! A removable auxiliary jet. Thrust is along the positive local X axis.
//! A host owns its mount, the firing command and the world step.
use crate::world::{
    BodyId, BodyKind, BodyMotion, BodyRole, BodySpec, ColliderId, ColliderMassProperties,
    ColliderRole, ColliderSpec, CollisionGroups, PhysicsId, PhysicsWorld,
};
use engine_core::Vec2;

/// Gross mass in tonnes, including the small sealed charge. As for the
/// suit's jetpack, firing uses up burn time at constant body mass.
pub const MASS: f32 = 0.0375;
pub const HALF: Vec2 = Vec2::new(0.18, 0.12);
/// The clear path needed behind the nozzle for a bench test.
pub const EXHAUST_LENGTH: f32 = 1.5;
pub const NOZZLE_RADIUS: f32 = 0.10;
pub const INERTIA: f32 = MASS * (HALF.x * HALF.x + HALF.y * HALF.y) / 3.;
/// Full thrust in kN.
pub const THRUST: f32 = 1.8;
pub const BURN_SECONDS: f32 = 1.0;

#[derive(Debug, Clone)]
pub struct Thruster {
    body: BodyId,
    remaining: f64,
}

impl Thruster {
    pub fn insert(world: &mut PhysicsWorld, entity: PhysicsId, motion: BodyMotion) -> Option<Self> {
        let body = BodyId::new(entity, BodyRole::PRIMARY);
        let id = ColliderId::new(entity, ColliderRole::PRIMARY, 0);
        let mut casing = ColliderSpec::cuboid(id, HALF.x, HALF.y);
        casing.friction = 0.65;
        casing.mass_properties = Some(ColliderMassProperties {
            center: Vec2::ZERO,
            mass: MASS,
            inertia: INERTIA,
        });
        let spec = BodySpec {
            position: motion.position,
            angle: motion.angle,
            linear_velocity: motion.linear_velocity,
            angular_velocity: motion.angular_velocity,
            ccd_enabled: true,
            ..Default::default()
        };
        world.insert_body(body, spec, &[casing]).then_some(Self {
            body,
            remaining: f64::from(BURN_SECONDS),
        })
    }

    pub fn body(&self) -> BodyId {
        self.body
    }

    pub fn collider(&self) -> ColliderId {
        ColliderId::new(self.body.entity, ColliderRole::PRIMARY, 0)
    }

    pub fn remaining(&self) -> f32 {
        self.remaining as f32
    }

    /// Test the whole jet behind the actual bell, including solids inserted
    /// since the last step. Only the casing itself is exempt.
    pub fn exhaust_clear(&self, world: &PhysicsWorld) -> bool {
        let Some(pose) = world.motion(self.body) else {
            return false;
        };
        let half = EXHAUST_LENGTH * 0.5;
        world.current_cuboid_is_clear(
            pose.position - Vec2::from_radians(pose.angle) * (HALF.x + half),
            pose.angle,
            Vec2::new(half, NOZZLE_RADIUS),
            CollisionGroups::ALL,
            &[self.body.entity],
        )
    }

    /// Apply this step's thrust to the casing. The nozzle points through
    /// its center of mass. Only the mount can transmit thrust to a vehicle.
    /// Return the burn time in seconds. As with suit inputs, the host must
    /// clear the body's forces after the step, including the final pulse.
    pub fn fire(&mut self, world: &mut PhysicsWorld, dt: f32) -> f32 {
        if !dt.is_finite()
            || dt <= 0.
            || self.remaining <= 0.
            || world.body_kind(self.body) != Some(BodyKind::Dynamic)
        {
            return 0.;
        }
        let Some(pose) = world.motion(self.body) else {
            return 0.;
        };
        let duration = f64::from(dt).min(self.remaining);
        // Feed every solver substep so that the joint sees a sustained
        // load. Average a partial last pulse over the integration step.
        let force = Vec2::from_radians(pose.angle) * (THRUST * (duration as f32 / dt));
        if !world.apply_force(self.body, force, true) {
            return 0.;
        }
        self.remaining -= duration;
        duration as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SURFACE_GRAVITY, world::PhysicsWorldConfig};

    fn loose() -> (PhysicsWorld, Thruster) {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: -Vec2::Y * SURFACE_GRAVITY,
            ..Default::default()
        });
        let jet = Thruster::insert(
            &mut world,
            PhysicsId::new(1),
            BodyMotion {
                position: Vec2::ZERO,
                angle: 0.7,
                linear_velocity: Vec2::new(3., -2.),
                angular_velocity: 0.,
            },
        )
        .unwrap();
        (world, jet)
    }

    #[test]
    fn a_free_jet_spends_its_charge_in_its_own_direction_and_coasts() {
        let (mut world, mut jet) = loose();
        let from = world.motion(jet.body()).unwrap();
        let axis = Vec2::from_radians(from.angle);
        // The last 0.1 s of fuel must not buy a fourth full pulse.
        let dt = 0.3;
        for expected in [0.3, 0.3, 0.3, 0.1, 0.] {
            assert!((jet.fire(&mut world, dt) - expected).abs() < 1e-6);
            world.step(dt);
            world.clear_body_forces(jet.body());
        }
        let end = world.motion(jet.body()).unwrap();
        let dv = end.linear_velocity - from.linear_velocity - world.gravity() * (5. * dt);
        assert!(
            dv.distance_to(axis * (THRUST * BURN_SECONDS / MASS)) < 1e-4,
            "{dv:?}"
        );
        assert_eq!(end.angular_velocity, 0.);
        assert_eq!(jet.remaining(), 0.);
    }

    #[test]
    fn a_failed_command_does_not_spend_propellant() {
        let (mut world, mut jet) = loose();
        for dt in [0., -1., f32::NAN, f32::INFINITY] {
            assert_eq!(jet.fire(&mut world, dt), 0.);
        }
        assert!(world.set_body_kind(jet.body(), BodyKind::Fixed, true));
        assert_eq!(jet.fire(&mut world, 0.25), 0.);
        assert!(world.remove_entity(jet.body().entity));
        assert_eq!(jet.fire(&mut world, 0.25), 0.);
        assert_eq!(jet.remaining(), BURN_SECONDS);
    }
}
