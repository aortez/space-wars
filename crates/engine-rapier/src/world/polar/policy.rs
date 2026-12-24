//! Polar inputs measured in body lengths and seconds, in the observing actor's frame.
use super::*;

mod creature;
pub use creature::{
    CREATURE_OBJECT_WIDTH, CREATURE_SELF_FEATURES, CreatureBody, CreatureContext, CreatureLandmark,
    CreatureObservation, SELF_DIVE_RECHARGING_INDEX, SELF_DIVE_RESERVE_INDEX, SELF_GOAL_RANGE,
    SELF_LEDGE_GRIP_INDEX, SELF_PREV_CTRL_RANGE, SELF_SUBMERGED_INDEX, SELF_TOUCH_RANGE,
    SELF_WATER_RANGE,
};

pub const BAND_EDGES_BODY_LENGTHS: [f32; 24] = [
    0., 0.25, 0.5, 0.75, 1., 1.375, 1.75, 2.25, 2.875, 3.625, 4.5, 5.5, 6.75, 8.25, 10., 12.,
    14.25, 16.75, 19.5, 22.5, 25.75, 29.25, 33.25, 37.5,
];
/// Local distance, speed and acceleration scales in body lengths and seconds.
pub const DISTANCE_SCALE: f32 = BAND_EDGES_BODY_LENGTHS[23];
pub const SPEED_SCALE: f32 = 8.75;
pub const ACCELERATION_SCALE: f32 = 5.625;
pub const SPIN_SCALE: f32 = 1.8;
pub const TIME_SCALE: f32 = 30.;
pub const OBJECT_CAPACITY: usize = 32;

/// Columns 1 through 4 also occur in the saved flight schema. New kinds
/// extend the creature vocabulary after them. Column zero is presence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum ObjectKind {
    Planet = 1,
    Sun,
    EnclosingEdge,
    OtherSolid,
    ClockEntrance,
    ClockExit,
}

impl PolarConfig {
    pub fn body_relative(body_length: f32) -> Self {
        Self {
            sectors: 64,
            radial_edges: BAND_EDGES_BODY_LENGTHS
                .iter()
                .map(|edge| edge * body_length)
                .collect(),
            angular_samples: 2,
            radial_samples: 2,
        }
    }
}

impl PolarSensor {
    /// Prepare once per body size. The conservative overlap margin scales with
    /// the geometry, too. At an eight-unit hull it is the original 0.001.
    pub fn for_body_length(body_length: f32) -> Result<Self, &'static str> {
        Self::with_margin(
            PolarConfig::body_relative(body_length),
            body_length * 0.000125,
        )
    }

    /// Returns a cached, immutable `Arc<PolarSensor>` for `body_length`,
    /// avoiding repeated construction of 5,888 convex hull subcells across
    /// training episodes of the same body size.
    pub fn shared_for_body_length(body_length: f32) -> Result<std::sync::Arc<Self>, &'static str> {
        use std::{
            cell::RefCell,
            sync::{Arc, Mutex, OnceLock},
        };

        if !body_length.is_finite() || body_length <= 0.0 {
            return Err("invalid or excessive polar configuration");
        }
        let key = body_length.to_bits();
        thread_local! {
            static LOCAL: RefCell<Option<(u32, Arc<PolarSensor>)>> = const { RefCell::new(None) };
        }
        if let Some(hit) = LOCAL.with(|slot| {
            slot.borrow()
                .as_ref()
                .filter(|(k, _)| *k == key)
                .map(|(_, sensor)| Arc::clone(sensor))
        }) {
            return Ok(hit);
        }

        type SensorCache = Vec<(u32, Arc<PolarSensor>)>;
        const MAX_CACHED: usize = 16;
        static GLOBAL: OnceLock<Mutex<SensorCache>> = OnceLock::new();
        let cache = GLOBAL.get_or_init(|| Mutex::new(Vec::new()));
        if let Some(hit) = cache
            .lock()
            .unwrap()
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, sensor)| Arc::clone(sensor))
        {
            LOCAL.with(|slot| *slot.borrow_mut() = Some((key, Arc::clone(&hit))));
            return Ok(hit);
        }

        let built = Arc::new(Self::for_body_length(body_length)?);
        let shared = {
            let mut guard = cache.lock().unwrap();
            if let Some((_, existing)) = guard.iter().find(|(k, _)| *k == key) {
                Arc::clone(existing)
            } else {
                if guard.len() >= MAX_CACHED {
                    guard.remove(0);
                }
                guard.push((key, Arc::clone(&built)));
                built
            }
        };
        LOCAL.with(|slot| *slot.borrow_mut() = Some((key, Arc::clone(&shared))));
        Ok(shared)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Observer {
    pub origin: Vec2,
    pub origin_velocity: Vec2,
    /// Rotation taking local +x to world space.
    pub angle: f32,
    pub body_length: f32,
}

impl Observer {
    pub fn upright_angle(gravity: Vec2) -> f32 {
        if gravity == Vec2::ZERO {
            0.0
        } else {
            libm::atan2f(gravity.x, -gravity.y)
        }
    }

    #[inline]
    pub fn local(self, vector: Vec2) -> Vec2 {
        if self.angle == 0.0 {
            vector
        } else {
            vector.rotate_radians(-self.angle)
        }
    }

    pub fn displacement(self, delta: Vec2) -> Vec2 {
        self.local(delta) / (DISTANCE_SCALE * self.body_length)
    }

    pub fn speed(self, velocity: Vec2) -> Vec2 {
        self.local(velocity) / (SPEED_SCALE * self.body_length)
    }

    pub fn motion_inputs(self, motion: PolicyMotion) -> [f32; 16] {
        let goal = self.displacement(motion.goal - motion.center);
        let approach = self.speed(motion.goal_velocity - motion.center_velocity);
        let velocity = self.speed(motion.center_velocity);
        let origin_velocity = self.speed(self.origin_velocity);
        let offset = self.displacement(motion.center - self.origin);
        let gravity = self.local(motion.gravity) / (ACCELERATION_SCALE * self.body_length);
        let frame_velocity = self.speed(motion.frame_velocity);
        [
            goal.x,
            goal.y,
            approach.x,
            approach.y,
            velocity.x,
            velocity.y,
            origin_velocity.x,
            origin_velocity.y,
            offset.x,
            offset.y,
            motion.spin / SPIN_SCALE,
            gravity.x,
            gravity.y,
            frame_velocity.x,
            frame_velocity.y,
            motion.frame_spin / SPIN_SCALE,
        ]
    }

    pub fn object_inputs(
        self,
        world: &PhysicsWorld,
        record: BodyMotionRecord,
        extent: ObjectExtent,
    ) -> Result<[f32; 11], &'static str> {
        let is_fixed = world.body_kind(record.id) == Some(BodyKind::Fixed);
        self.object_inputs_with_kind(world, record, is_fixed, extent)
    }

    pub(super) fn object_inputs_with_kind(
        self,
        world: &PhysicsWorld,
        record: BodyMotionRecord,
        is_fixed: bool,
        extent: ObjectExtent,
    ) -> Result<[f32; 11], &'static str> {
        let motion = record.motion;
        let position = self.local(motion.position - self.origin) / extent.distance_scale;
        let velocity = if is_fixed {
            Vec2::ZERO
        } else {
            world
                .velocity_at_point(record.id, motion.position)
                .ok_or("missing object origin velocity")?
        };
        let velocity = self.speed(velocity - self.origin_velocity);
        let angle = motion.angle - self.angle;
        let (sin_a, cos_a) = if angle == 0.0 {
            (0.0, 1.0)
        } else {
            libm::sincosf(angle)
        };
        Ok([
            position.x,
            position.y,
            velocity.x,
            velocity.y,
            sin_a,
            cos_a,
            motion.angular_velocity / SPIN_SCALE,
            extent.radius / extent.distance_scale,
            extent.hazard_radius / extent.distance_scale,
            f32::from(extent.hazard_enabled),
            f32::from(extent.active_frame),
        ])
    }

    pub fn observe(
        self,
        world: &PhysicsWorld,
        sensor: &PolarSensor,
        filter: PolarFilter<'_>,
    ) -> Result<PolicyGeometry, &'static str> {
        let mut out = PolicyGeometry::default();
        self.observe_into(world, sensor, filter, &mut out)?;
        Ok(out)
    }

    pub fn observe_into(
        self,
        world: &PhysicsWorld,
        sensor: &PolarSensor,
        filter: PolarFilter<'_>,
        out: &mut PolicyGeometry,
    ) -> Result<(), &'static str> {
        if !finite_vec2(self.origin_velocity) || !sensor.matches_body_length(self.body_length) {
            return Err("incompatible observer or polar sensor scale");
        }
        sensor.observe_policy_into(world, self, filter, out)
    }
}

/// World-space facts at one completed step. Frame motion is the motion of
/// the support or control frame at the actor, including its angular velocity.
pub struct PolicyMotion {
    pub center: Vec2,
    pub center_velocity: Vec2,
    pub spin: f32,
    pub gravity: Vec2,
    pub frame_velocity: Vec2,
    pub frame_spin: f32,
    pub goal: Vec2,
    pub goal_velocity: Vec2,
}

pub struct ObjectExtent {
    /// The legacy flight export uses the world radius for object positions
    /// and extents. Creatures use the same scale as their local geometry.
    pub distance_scale: f32,
    pub radius: f32,
    pub hazard_radius: f32,
    pub hazard_enabled: bool,
    pub active_frame: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PolicyGeometry {
    pub cells: Vec<[f32; 2]>,
    /// Optional per-cell water coverage (`0.0..=1.0`, matching `cells.len()`).
    /// Left empty when no enterable water pools overlap the sensor so dry
    /// ticks skip water sampling and convolution with bit-identical outputs.
    pub water_cells: Vec<f32>,
    pub rays: Vec<[f32; 4]>,
    pub nearest: [f32; 6],
    /// Source identities for replay diagnostics, outside the network inputs.
    pub ray_sources: Vec<Option<ColliderId>>,
    pub nearest_source: Option<ColliderId>,
}
