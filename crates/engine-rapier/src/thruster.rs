//! A removable auxiliary jet. Thrust is along the positive local X axis.
//! A host owns its mount, the firing command and the world step.
pub mod tank;
pub use tank::{PropellantTank, TankSpec};

use crate::world::{
    BodyId, BodyKind, BodyMotion, BodyRole, BodySpec, ColliderId, ColliderMassProperties,
    ColliderRole, ColliderSpec, CollisionGroups, PhysicsId, PhysicsWorld,
};
use engine_core::Vec2;

/// Physical specification of a rocket thruster casing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThrusterSpec {
    /// Dry (or sealed-charge) casing mass in tonnes.
    pub mass: f32,
    /// Half extents (`x` along thrust axis, `y` across it), in meters.
    pub half: Vec2,
    /// Clear exhaust path required behind the nozzle bell, in meters.
    pub exhaust_length: f32,
    /// Half-width of the exhaust plume at the nozzle exit, in meters.
    pub nozzle_radius: f32,
    /// Full thrust in kN.
    pub thrust: f32,
    /// Maximum internal sealed burn duration, in seconds.
    pub burn_seconds: f32,
    /// Maximum mechanical nozzle gimbal angle during tank-fed burns (rad).
    pub max_gimbal: f32,
    /// Mechanical angular-rate damping gain (rad per rad/s).
    pub gimbal_rate_gain: f32,
}

impl ThrusterSpec {
    /// Tier-1 hand-carryable salvaged thruster (37.5 kg, 1.8 kN).
    pub const SALVAGED: Self = Self {
        mass: MASS,
        half: HALF,
        exhaust_length: EXHAUST_LENGTH,
        nozzle_radius: NOZZLE_RADIUS,
        thrust: THRUST,
        burn_seconds: BURN_SECONDS,
        max_gimbal: MAX_GIMBAL,
        gimbal_rate_gain: GIMBAL_RATE_GAIN,
    };

    /// Tier-2 heavy crew-rated booster (135 kg dry -> 2.46 kN > suit 2.2 kN
    /// grip ceiling so it must roll on a sled/gantry; 14.4 kN = 8x Tier-1
    /// thrust with ±5 deg nozzle gimbal for rate damping and pilot steering).
    pub const HEAVY: Self = Self {
        mass: 0.135,
        half: Vec2::new(0.32, 0.24),
        exhaust_length: 2.0,
        nozzle_radius: 0.14,
        thrust: 14.4,
        burn_seconds: 0.0,
        max_gimbal: 0.087,
        gimbal_rate_gain: 0.14,
    };

    pub const fn inertia(self) -> f32 {
        self.mass * (self.half.x * self.half.x + self.half.y * self.half.y) / 3.0
    }
}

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
/// Maximum mechanical nozzle gimbal deflection (radians, ~3 deg) active only
/// during sustained tank-fed burns. Uses pure angular-rate damping (no target
/// attitude reference) and applies real angled thrust at the nozzle bell.
pub const MAX_GIMBAL: f32 = 0.052;
const GIMBAL_RATE_GAIN: f32 = 0.12;
const GIMBAL_STEER_AUTHORITY: f32 = 0.65;

#[derive(Debug, Clone)]
pub struct Thruster {
    body: BodyId,
    spec: ThrusterSpec,
    remaining: f64,
    last_gimbal: f32,
}

impl Thruster {
    pub fn insert(world: &mut PhysicsWorld, entity: PhysicsId, motion: BodyMotion) -> Option<Self> {
        Self::insert_with_charge(world, entity, motion, BURN_SECONDS)
    }

    /// Insert a Tier-1 thruster with a specific remaining internal charge in
    /// `0.0..=BURN_SECONDS` (for example `0.0` for a spent salvaged motor).
    pub fn insert_with_charge(
        world: &mut PhysicsWorld,
        entity: PhysicsId,
        motion: BodyMotion,
        remaining_seconds: f32,
    ) -> Option<Self> {
        Self::insert_with_spec(
            world,
            entity,
            motion,
            ThrusterSpec::SALVAGED,
            remaining_seconds,
        )
    }

    /// Insert a thruster from an explicit [`ThrusterSpec`] (for example
    /// [`ThrusterSpec::HEAVY`] for the crew-rated booster).
    pub fn insert_with_spec(
        world: &mut PhysicsWorld,
        entity: PhysicsId,
        motion: BodyMotion,
        spec: ThrusterSpec,
        remaining_seconds: f32,
    ) -> Option<Self> {
        if !spec.mass.is_finite()
            || spec.mass <= 0.0
            || !spec.half.x.is_finite()
            || !spec.half.y.is_finite()
            || spec.half.x <= 0.0
            || spec.half.y <= 0.0
            || !spec.exhaust_length.is_finite()
            || spec.exhaust_length <= 0.0
            || !spec.nozzle_radius.is_finite()
            || spec.nozzle_radius <= 0.0
            || !spec.thrust.is_finite()
            || spec.thrust <= 0.0
            || !spec.burn_seconds.is_finite()
            || spec.burn_seconds < 0.0
            || !spec.max_gimbal.is_finite()
            || spec.max_gimbal < 0.0
            || !spec.gimbal_rate_gain.is_finite()
            || spec.gimbal_rate_gain < 0.0
            || !remaining_seconds.is_finite()
            || remaining_seconds < 0.0
            || remaining_seconds > spec.burn_seconds
        {
            return None;
        }
        let body = BodyId::new(entity, BodyRole::PRIMARY);
        let id = ColliderId::new(entity, ColliderRole::PRIMARY, 0);
        let mut casing = ColliderSpec::cuboid(id, spec.half.x, spec.half.y);
        casing.friction = 0.65;
        casing.mass_properties = Some(ColliderMassProperties {
            center: Vec2::ZERO,
            mass: spec.mass,
            inertia: spec.inertia(),
        });
        let body_spec = BodySpec {
            position: motion.position,
            angle: motion.angle,
            linear_velocity: motion.linear_velocity,
            angular_velocity: motion.angular_velocity,
            ccd_enabled: true,
            additional_solver_iterations: if spec.mass > 0.05 { 8 } else { 0 },
            ..Default::default()
        };
        world
            .insert_body(body, body_spec, &[casing])
            .then_some(Self {
                body,
                spec,
                remaining: f64::from(remaining_seconds),
                last_gimbal: 0.0,
            })
    }

    pub fn body(&self) -> BodyId {
        self.body
    }

    pub fn spec(&self) -> ThrusterSpec {
        self.spec
    }

    pub fn collider(&self) -> ColliderId {
        ColliderId::new(self.body.entity, ColliderRole::PRIMARY, 0)
    }

    pub fn remaining(&self) -> f32 {
        self.remaining as f32
    }

    /// Most recent nozzle gimbal angle applied during a tank-fed burn (rad).
    pub fn last_gimbal(&self) -> f32 {
        self.last_gimbal
    }

    /// Test the whole jet behind the actual bell, including solids inserted
    /// since the last step. Only the casing itself is exempt.
    pub fn exhaust_clear(&self, world: &PhysicsWorld) -> bool {
        self.plume_clear(world, self.spec.exhaust_length)
    }

    /// Test immediate clearance directly behind the nozzle bell (`<= 0.12 m`)
    /// during active flight so a choked or grounded bell (including resting on
    /// solid rock `0.10 m` below an unexcavated sled) cuts thrust immediately,
    /// without letting the open-throat sled runners or launchpad hardware
    /// below an airborne rocket flame out the climb as a planet rotates.
    pub fn nozzle_clear(&self, world: &PhysicsWorld) -> bool {
        self.plume_clear(world, self.spec.exhaust_length.min(0.12))
    }

    fn plume_clear(&self, world: &PhysicsWorld, length: f32) -> bool {
        let Some(pose) = world.motion(self.body) else {
            return false;
        };
        let half = length * 0.5;
        world.current_cuboid_is_clear(
            pose.position - Vec2::from_radians(pose.angle) * (self.spec.half.x + half),
            pose.angle,
            Vec2::new(half, self.spec.nozzle_radius),
            CollisionGroups::ALL,
            &[self.body.entity],
        )
    }

    /// Apply this step's thrust to the casing. The nozzle points through
    /// its center of mass. Only the mount can transmit thrust to a vehicle.
    /// Return the burn time in seconds. As with suit inputs, the host must
    /// clear the body's forces after the step, including the final pulse.
    pub fn fire(&mut self, world: &mut PhysicsWorld, dt: f32) -> f32 {
        self.fire_with_tank_and_gimbal(world, None, 0.0, dt)
    }

    /// Fire using propellant from an attached [`PropellantTank`] first
    /// (updating the tank's live Rapier mass and inertia), then falling back
    /// to any remaining sealed internal charge once the tank runs dry.
    pub fn fire_with_tank(
        &mut self,
        world: &mut PhysicsWorld,
        tank: Option<&mut PropellantTank>,
        dt: f32,
    ) -> f32 {
        self.fire_with_tank_and_gimbal(world, tank, 0.0, dt)
    }

    /// Same as [`Self::fire_with_tank`], plus an optional normalized pilot
    /// gimbal command `steer` in `[-1.0, 1.0]` (`+1` pitches clockwise / right,
    /// `-1` pitches counterclockwise / left), combined with mechanical rate
    /// damping and clamped to `±spec.max_gimbal`. Produces zero torque when
    /// no tank propellant is burning.
    pub fn fire_with_tank_and_gimbal(
        &mut self,
        world: &mut PhysicsWorld,
        tank: Option<&mut PropellantTank>,
        steer: f32,
        dt: f32,
    ) -> f32 {
        self.last_gimbal = 0.0;
        if !dt.is_finite() || dt <= 0. || world.body_kind(self.body) != Some(BodyKind::Dynamic) {
            return 0.;
        }
        let Some(pose) = world.motion(self.body) else {
            return 0.;
        };
        let dt_f64 = f64::from(dt);
        let tank_available = tank
            .as_deref()
            .filter(|t| world.body_kind(t.body()) == Some(BodyKind::Dynamic))
            .map_or(0.0, PropellantTank::burn_seconds_f64);
        let from_tank = dt_f64.min(tank_available);
        let from_internal = (dt_f64 - from_tank).min(self.remaining);
        let planned = from_tank + from_internal;
        if planned <= 0.0 {
            return 0.;
        }
        let actual_tank = if from_tank > 0.0 {
            tank.map_or(0.0, |t| t.consume_seconds(world, from_tank))
        } else {
            0.0
        };
        let duration = actual_tank + from_internal;
        if duration <= 0.0 {
            return 0.;
        }
        // Feed every solver substep so that the joint sees a sustained
        // load. Average a partial last pulse over the integration step.
        // Under tank-fed thrust, a real mechanical gimbal deflects the thrust
        // vector at the nozzle bell (with real cosine loss and lateral force;
        // no target attitude reference, zero force when off).
        let thrust_mag = self.spec.thrust * (duration as f32 / dt);
        let gimbal = if actual_tank > 0.0 && self.spec.max_gimbal > 0.0 {
            let cmd = if steer.is_finite() {
                steer.clamp(-1.0, 1.0) * self.spec.max_gimbal * GIMBAL_STEER_AUTHORITY
            } else {
                0.0
            };
            (self.spec.gimbal_rate_gain * pose.angular_velocity + cmd)
                .clamp(-self.spec.max_gimbal, self.spec.max_gimbal)
        } else {
            0.0
        };
        let force = Vec2::from_radians(pose.angle + gimbal) * thrust_mag;
        if !world.apply_force(self.body, force, true) {
            return 0.;
        }
        if gimbal != 0.0 {
            let torque = -self.spec.half.x * thrust_mag * libm::sinf(gimbal);
            let _ = world.apply_torque(self.body, torque, true);
        }
        self.last_gimbal = gimbal;
        self.remaining = (self.remaining - from_internal).max(0.0);
        if self.remaining < 1e-9 {
            self.remaining = 0.0;
        }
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

    #[test]
    fn tank_fed_spent_thruster_matches_tsiolkovsky_delta_v_and_drops_live_mass() {
        use crate::world::{ConnectionSpec, JointId, JointRole};
        use engine_material::{Beam, Connection, WOOD};

        let mut world = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: Vec2::ZERO,
            ..Default::default()
        });
        let mut jet = Thruster::insert_with_charge(
            &mut world,
            PhysicsId::new(1),
            BodyMotion {
                position: Vec2::ZERO,
                angle: 0.0,
                linear_velocity: Vec2::ZERO,
                angular_velocity: 0.0,
            },
            0.0,
        )
        .unwrap();
        let mut tank = PropellantTank::insert(
            &mut world,
            PhysicsId::new(2),
            BodyMotion {
                position: Vec2::new(HALF.x + tank::HALF.x, 0.0),
                angle: 0.0,
                linear_velocity: Vec2::ZERO,
                angular_velocity: 0.0,
            },
            tank::CAPACITY,
        )
        .unwrap();
        world
            .insert_connection(
                JointId::new(PhysicsId::new(1), JointRole::PRIMARY),
                ConnectionSpec {
                    root_body: tank.body(),
                    body: jet.body(),
                    root: Vec2::new(HALF.x, 0.0),
                    axis: Vec2::X,
                    connection: Connection::new(WOOD, Beam::new(0.10, HALF.y, HALF.x)).unwrap(),
                    bends: false,
                },
            )
            .unwrap();

        let m0 = MASS + tank::DRY_MASS + tank::CAPACITY;
        let mf = MASS + tank::DRY_MASS;
        assert!(
            (world.body_mass(tank.body()).unwrap() - (tank::DRY_MASS + tank::CAPACITY)).abs()
                < 1e-6
        );
        assert_eq!(jet.remaining(), 0.0);

        let dt = 1.0 / 60.0;
        let mut burned = 0.0_f64;
        for _ in 0..200 {
            let step = jet.fire_with_tank(&mut world, Some(&mut tank), dt);
            burned += f64::from(step);
            world.step(dt);
            world.clear_body_forces(jet.body());
        }
        assert!(
            (burned - 3.0).abs() < 1e-4,
            "expected 3.0 s burn, got {burned}"
        );
        assert_eq!(tank.fuel(), 0.0);
        assert!((world.body_mass(tank.body()).unwrap() - tank::DRY_MASS).abs() < 1e-6);
        assert!(
            (world.dynamic_body_inertia(tank.body()).unwrap() - tank::inertia(tank::DRY_MASS))
                .abs()
                < 1e-6
        );

        let ve = THRUST / tank::BURN_RATE;
        let expected_dv = ve * libm::logf(m0 / mf);
        let actual_dv = world.motion(jet.body()).unwrap().linear_velocity.x;
        assert!(
            (actual_dv - expected_dv).abs() < 0.5,
            "expected Tsiolkovsky dv ~{expected_dv:.2} m/s, got {actual_dv:.2} m/s"
        );
    }

    #[test]
    fn tank_feed_spends_zero_propellant_on_invalid_or_blocked_command() {
        let mut world = PhysicsWorld::new(PhysicsWorldConfig {
            gravity: Vec2::ZERO,
            ..Default::default()
        });
        let mut jet = Thruster::insert_with_charge(
            &mut world,
            PhysicsId::new(1),
            BodyMotion {
                position: Vec2::ZERO,
                angle: 0.0,
                linear_velocity: Vec2::ZERO,
                angular_velocity: 0.0,
            },
            0.0,
        )
        .unwrap();
        let mut tank = PropellantTank::insert(
            &mut world,
            PhysicsId::new(2),
            BodyMotion {
                position: Vec2::new(HALF.x + tank::HALF.x, 0.0),
                angle: 0.0,
                linear_velocity: Vec2::ZERO,
                angular_velocity: 0.0,
            },
            tank::CAPACITY * 0.5,
        )
        .unwrap();
        let initial_fuel = tank.fuel();
        for dt in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert_eq!(jet.fire_with_tank(&mut world, Some(&mut tank), dt), 0.0);
        }
        assert!(world.set_body_kind(jet.body(), BodyKind::Fixed, true));
        assert_eq!(jet.fire_with_tank(&mut world, Some(&mut tank), 0.25), 0.0);
        assert_eq!(tank.fuel(), initial_fuel);
    }

    #[test]
    fn tank_fed_gimbal_damps_small_mount_offset_and_saturates_under_eccentric_ballast() {
        use crate::world::{ConnectionSpec, JointId, JointRole};
        use engine_material::{Beam, Connection, WOOD};

        let run_offset = |tank_dy: f32| -> f32 {
            let mut world = PhysicsWorld::new(PhysicsWorldConfig {
                gravity: Vec2::ZERO,
                ..Default::default()
            });
            let mut jet = Thruster::insert_with_charge(
                &mut world,
                PhysicsId::new(1),
                BodyMotion {
                    position: Vec2::ZERO,
                    angle: 0.0,
                    linear_velocity: Vec2::ZERO,
                    angular_velocity: 0.0,
                },
                0.0,
            )
            .unwrap();
            let mut tank = PropellantTank::insert(
                &mut world,
                PhysicsId::new(2),
                BodyMotion {
                    position: Vec2::new(HALF.x + tank::HALF.x, tank_dy),
                    angle: 0.0,
                    linear_velocity: Vec2::ZERO,
                    angular_velocity: 0.0,
                },
                tank::CAPACITY,
            )
            .unwrap();
            world
                .insert_connection(
                    JointId::new(PhysicsId::new(1), JointRole::PRIMARY),
                    ConnectionSpec {
                        root_body: tank.body(),
                        body: jet.body(),
                        root: Vec2::new(HALF.x, 0.0),
                        axis: Vec2::X,
                        connection: Connection::new(WOOD, Beam::new(0.10, HALF.y, HALF.x)).unwrap(),
                        bends: false,
                    },
                )
                .unwrap();
            let dt = 1.0 / 60.0;
            for _ in 0..180 {
                let _ = jet.fire_with_tank(&mut world, Some(&mut tank), dt);
                world.step(dt);
                world.clear_body_forces(jet.body());
            }
            world.motion(jet.body()).unwrap().angle.abs()
        };

        // Normal 3 mm mounting tolerance stays gently guided over the full 3.0 s burn.
        let small = run_offset(0.003);
        assert!(
            small < 0.25,
            "expected 3 mm mount offset damped over 3 s burn, got {small:.3} rad"
        );
        // Gross 5 cm lateral misalignment saturates the ±3 deg gimbal and tumbles.
        let gross = run_offset(0.05);
        assert!(
            gross > 1.5,
            "expected 5 cm gross offset to saturate gimbal and tumble, got {gross:.3} rad"
        );
    }

    #[test]
    fn heavy_booster_with_harnessed_spaceling_matches_tsiolkovsky_and_gimbal_steers() {
        use crate::{
            spaceling::{SpacelingAssembly, SpacelingControl, SpacelingSpec},
            world::{ConnectionSpec, JointId, JointRole},
        };
        use engine_material::{Beam, Connection, HULL};

        let run_burn = |steer: f32| -> (f32, f32, f32, f32) {
            let mut world = PhysicsWorld::new(PhysicsWorldConfig {
                gravity: Vec2::ZERO,
                ..Default::default()
            });
            let mut booster = Thruster::insert_with_spec(
                &mut world,
                PhysicsId::new(1),
                BodyMotion {
                    position: Vec2::ZERO,
                    angle: 0.0,
                    linear_velocity: Vec2::ZERO,
                    angular_velocity: 0.0,
                },
                ThrusterSpec::HEAVY,
                0.0,
            )
            .unwrap();
            let mut tank = PropellantTank::insert_with_spec(
                &mut world,
                PhysicsId::new(2),
                BodyMotion {
                    position: Vec2::new(ThrusterSpec::HEAVY.half.x + TankSpec::HEAVY.half.x, 0.0),
                    angle: 0.0,
                    linear_velocity: Vec2::ZERO,
                    angular_velocity: 0.0,
                },
                TankSpec::HEAVY,
                TankSpec::HEAVY.capacity,
            )
            .unwrap();
            let spec = SpacelingSpec::default();
            let pilot_x =
                ThrusterSpec::HEAVY.half.x + 2.0 * TankSpec::HEAVY.half.x + spec.half_height();
            let mut pilot = SpacelingAssembly::insert(
                &mut world,
                PhysicsId::new(3),
                Vec2::new(pilot_x, 0.0),
                -std::f32::consts::FRAC_PI_2,
                spec,
            )
            .unwrap();
            let clamp_id = JointId::new(PhysicsId::new(1), JointRole::PRIMARY);
            world
                .insert_connection(
                    clamp_id,
                    ConnectionSpec {
                        root_body: tank.body(),
                        body: booster.body(),
                        root: Vec2::new(ThrusterSpec::HEAVY.half.x, 0.0),
                        axis: Vec2::X,
                        connection: Connection::new(HULL, Beam::new(0.20, 0.44, 0.32)).unwrap(),
                        bends: false,
                    },
                )
                .unwrap();
            let harness_id = JointId::new(PhysicsId::new(3), JointRole::PRIMARY);
            world
                .insert_connection(
                    harness_id,
                    ConnectionSpec {
                        root_body: tank.body(),
                        body: pilot.body(),
                        root: Vec2::new(
                            ThrusterSpec::HEAVY.half.x + 2.0 * TankSpec::HEAVY.half.x,
                            0.0,
                        ),
                        axis: Vec2::X,
                        connection: Connection::new(HULL, Beam::new(0.18, 0.30, 0.25)).unwrap(),
                        bends: false,
                    },
                )
                .unwrap();
            assert!(pilot.attach_harness(&mut world, harness_id));

            let pilot_mass = world.body_mass(pilot.body()).unwrap();
            let dt = 1.0 / 60.0;
            let mut burned = 0.0_f64;
            for _ in 0..200 {
                pilot.apply_control(
                    &mut world,
                    SpacelingControl {
                        walk: 1.0,
                        jump_held: true,
                    },
                    Vec2::ZERO,
                    dt,
                );
                let step =
                    booster.fire_with_tank_and_gimbal(&mut world, Some(&mut tank), steer, dt);
                burned += f64::from(step);
                world.step(dt);
                world.clear_body_forces(booster.body());
            }
            assert!(pilot.harness(&world).is_some());
            assert_eq!(tank.fuel(), 0.0);
            let pose = world.motion(pilot.body()).unwrap();
            let booster_pose = world.motion(booster.body()).unwrap();
            (
                burned as f32,
                pose.linear_velocity.length(),
                booster_pose.angle,
                pilot_mass,
            )
        };

        let (burned, dv, angle, pilot_mass) = run_burn(0.0);
        assert!(
            (burned - 3.0).abs() < 1e-3,
            "expected 3.0 s burn, got {burned}"
        );
        let m_dry = ThrusterSpec::HEAVY.mass + TankSpec::HEAVY.dry_mass + pilot_mass;
        let m_wet = m_dry + TankSpec::HEAVY.capacity;
        let ve = ThrusterSpec::HEAVY.thrust / TankSpec::HEAVY.burn_rate;
        let expected_dv = ve * libm::logf(m_wet / m_dry);
        assert!(
            (dv - expected_dv).abs() < 0.8,
            "expected Tsiolkovsky dv ~{expected_dv:.2} m/s with {pilot_mass:.4} t pilot, got {dv:.2} m/s"
        );
        assert!(angle.abs() < 1e-3, "straight burn drifted {angle}");

        // Pilot gimbal command pitches clockwise for +1 and counterclockwise for -1.
        let (_, _, right_angle, _) = run_burn(1.0);
        let (_, _, left_angle, _) = run_burn(-1.0);
        assert!(
            right_angle < -0.5 && left_angle > 0.5,
            "expected gimbal steering angles, got right={right_angle:.3}, left={left_angle:.3}"
        );
    }
}
