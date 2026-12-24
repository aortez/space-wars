//! A refillable propellant tank whose real mass and rotational inertia update
//! live in Rapier as propellant is loaded from feedstock or burned by a
//! thruster.
use crate::{
    tree::LooseWood,
    world::{
        BodyId, BodyKind, BodyMotion, BodyRole, BodySpec, ColliderId, ColliderMassProperties,
        ColliderRole, ColliderSpec, PhysicsId, PhysicsWorld,
    },
};
use engine_core::Vec2;

/// Empty pressure-vessel mass in tonnes (12.5 kg).
pub const DRY_MASS: f32 = 0.0125;
/// Maximum propellant load in tonnes (22.5 kg = two 11.25 kg workshop
/// floorboards). Full gross mass is 35.0 kg, carryable by the armored suit.
pub const CAPACITY: f32 = 0.0225;
/// Mass burn rate in tonnes per second (7.5 kg/s at 1.8 kN -> v_e = 240 m/s,
/// 1.5 s per floorboard, 3.0 s for a full tank).
pub const BURN_RATE: f32 = 0.0075;
/// Half extents matching the 0.50 m nose-board width (`FLOORBOARD_HALF.y`) so
/// the tank seats directly on `LaunchCradle` with zero damping in vacuum.
pub const HALF: Vec2 = Vec2::new(0.08, 0.25);

/// Uniform cuboid rotational inertia about the tank center for `mass` (t*m^2).
pub fn inertia(mass: f32) -> f32 {
    mass * (HALF.x * HALF.x + HALF.y * HALF.y) / 3.0
}

#[derive(Debug, Clone)]
pub struct PropellantTank {
    body: BodyId,
    fuel: f64,
}

impl PropellantTank {
    pub fn insert(
        world: &mut PhysicsWorld,
        entity: PhysicsId,
        motion: BodyMotion,
        initial_fuel: f32,
    ) -> Option<Self> {
        if !initial_fuel.is_finite() || initial_fuel < 0.0 || initial_fuel > CAPACITY {
            return None;
        }
        let body = BodyId::new(entity, BodyRole::PRIMARY);
        let collider = ColliderId::new(entity, ColliderRole::PRIMARY, 0);
        let mass = DRY_MASS + initial_fuel;
        let mut casing = ColliderSpec::cuboid(collider, HALF.x, HALF.y);
        casing.friction = 0.65;
        casing.mass_properties = Some(ColliderMassProperties {
            center: Vec2::ZERO,
            mass,
            inertia: inertia(mass),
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
            fuel: f64::from(initial_fuel),
        })
    }

    pub fn body(&self) -> BodyId {
        self.body
    }

    pub fn collider(&self) -> ColliderId {
        ColliderId::new(self.body.entity, ColliderRole::PRIMARY, 0)
    }

    /// Expose the tank's cuboid geometry for `LaunchCradle` clamping without
    /// altering its live mass properties.
    pub fn as_payload(&self) -> LooseWood {
        LooseWood {
            body: self.body,
            half: HALF,
            rounded: false,
        }
    }

    /// Current propellant mass in tonnes.
    pub fn fuel(&self) -> f32 {
        self.fuel as f32
    }

    pub fn capacity(&self) -> f32 {
        CAPACITY
    }

    pub fn remaining_capacity(&self) -> f32 {
        (f64::from(CAPACITY) - self.fuel).max(0.0) as f32
    }

    pub fn fraction(&self) -> f32 {
        (self.fuel / f64::from(CAPACITY)).clamp(0.0, 1.0) as f32
    }

    /// Total live mass (dry shell + propellant) in tonnes.
    pub fn mass(&self) -> f32 {
        (f64::from(DRY_MASS) + self.fuel) as f32
    }

    /// Remaining full-thrust burn duration from tank propellant alone, in seconds.
    pub fn burn_seconds(&self) -> f32 {
        self.burn_seconds_f64() as f32
    }

    pub(super) fn burn_seconds_f64(&self) -> f64 {
        (self.fuel / f64::from(BURN_RATE)).max(0.0)
    }

    /// Load up to `mass` tonnes of real propellant into the tank and
    /// immediately update its Rapier mass and inertia. Returns the exact mass
    /// added, or `0.0` if full, invalid, or absent from the physics world.
    pub fn load(&mut self, world: &mut PhysicsWorld, mass: f32) -> f32 {
        if !mass.is_finite() || mass <= 0.0 {
            return 0.0;
        }
        let room = (f64::from(CAPACITY) - self.fuel).max(0.0);
        let added = f64::from(mass).min(room);
        if added <= 0.0 {
            return 0.0;
        }
        let next = (self.fuel + added).min(f64::from(CAPACITY));
        if !self.sync_mass(world, next) {
            return 0.0;
        }
        self.fuel = next;
        added as f32
    }

    /// Draw propellant for up to `dt` seconds of full-thrust burning and
    /// immediately update Rapier mass and inertia. Returns the burn seconds
    /// actually supplied.
    pub(super) fn consume_seconds(&mut self, world: &mut PhysicsWorld, dt: f64) -> f64 {
        if !dt.is_finite()
            || dt <= 0.0
            || self.fuel <= 0.0
            || world.body_kind(self.body) != Some(BodyKind::Dynamic)
        {
            return 0.0;
        }
        let spent = (dt * f64::from(BURN_RATE)).min(self.fuel);
        let next = (self.fuel - spent).max(0.0);
        // Snap tiny rounding dust to empty so gauges and checks see exact 0.0.
        let next = if next < 1e-9 { 0.0 } else { next };
        if !self.sync_mass(world, next) {
            return 0.0;
        }
        let burned = self.fuel - next;
        self.fuel = next;
        burned / f64::from(BURN_RATE)
    }

    fn sync_mass(&self, world: &mut PhysicsWorld, next_fuel: f64) -> bool {
        let mass = (f64::from(DRY_MASS) + next_fuel) as f32;
        world.set_collider_mass_properties(
            self.collider(),
            ColliderMassProperties {
                center: Vec2::ZERO,
                mass,
                inertia: inertia(mass),
            },
        )
    }
}
